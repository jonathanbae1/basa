package dev.basa.android.home

internal enum class HomePlace(val token: String) {
    LEFT("left"),
    MIDDLE("middle"),
    RIGHT("right"),
    FULL("full");

    companion object {
        fun fromToken(token: String): HomePlace? = entries.firstOrNull { it.token == token }
    }
}

internal enum class HomeMetric(val token: String) {
    EDITED("edited"),
    CREATED("created"),
    NOTES("notes");

    companion object {
        fun fromToken(token: String): HomeMetric? = entries.firstOrNull { it.token == token }
    }
}

internal data class HomeOptions(
    val place: HomePlace,
    val limit: Int,
    val bars: Boolean,
    val metric: HomeMetric,
)

internal enum class HomeSection(val id: String) {
    CONTINUE("continue"),
    TODAY("today"),
    WEEK("week"),
    UPCOMING("upcoming"),
    PINNED("pinned"),
    TASKS("tasks"),
    PAGES("pages"),
    ACTIVITY("activity"),
    ON_THIS_DAY("onThisDay"),
    BALANCE("balance"),
    DAILY("daily"),
    BRIEF("brief"),
    RHYTHM("rhythm"),
    FOCUS("focus"),
    OUTLOOK("outlook"),
    BOARD("board");

    val defaultShown: Boolean
        get() = ordinal <= ON_THIS_DAY.ordinal

    val defaultPlace: HomePlace
        get() = when (this) {
            CONTINUE, BOARD -> HomePlace.FULL
            TODAY, UPCOMING, TASKS, DAILY, BRIEF, FOCUS, OUTLOOK -> HomePlace.LEFT
            else -> HomePlace.RIGHT
        }

    val limits: List<Int>
        get() = when (this) {
            CONTINUE -> listOf(3, 5, 6)
            PINNED -> listOf(3, 6)
            TODAY, UPCOMING, TASKS, BRIEF, FOCUS, OUTLOOK, BOARD -> listOf(3, 6, 12)
            else -> emptyList()
        }

    val isChart: Boolean
        get() = this == WEEK || this == BALANCE || this == PAGES || this == RHYTHM

    val hasMetric: Boolean
        get() = this == PAGES || this == RHYTHM

    val defaults: HomeOptions
        get() = HomeOptions(place = defaultPlace, limit = 6, bars = false, metric = HomeMetric.EDITED)

    fun applyToken(options: HomeOptions, token: String): Pair<HomeOptions, Boolean> {
        when (token) {
            "full" -> return options.copy(place = HomePlace.FULL) to true
            "left" -> return options.copy(place = HomePlace.LEFT) to true
            "middle" -> return options.copy(place = HomePlace.MIDDLE) to true
            "right" -> return options.copy(place = HomePlace.RIGHT) to true
        }
        if (token == "bars" && isChart) return options.copy(bars = true) to true
        if (hasMetric) {
            HomeMetric.fromToken(token)?.let { return options.copy(metric = it) to true }
        }
        if (token.length >= 2 && token[0] == 'n') {
            val limit = token.substring(1).toIntOrNull() ?: return options to false
            return if (limit in limits) options.copy(limit = limit) to true else options to false
        }
        return options to false
    }

    fun tokens(options: HomeOptions): List<String> {
        val defaults = defaults
        val tokens = ArrayList<String>(4)
        if (options.place != defaults.place) tokens.add(options.place.token)
        if (options.limit != defaults.limit) tokens.add("n${options.limit}")
        if (options.bars != defaults.bars) tokens.add("bars")
        if (options.metric != defaults.metric) tokens.add(options.metric.token)
        return tokens
    }

    companion object {
        private val byId: Map<String, HomeSection> = values().associateBy { it.id }
        fun fromId(id: String): HomeSection? = byId[id]
    }
}

internal enum class HomeTemplate(val id: String) {
    NOTEBOOK("notebook"),
    DESK("desk"),
    HORIZON("horizon");

    val marker: String get() = "template_$id"

    private fun visibleBuilders(): List<String> = when (this) {
        NOTEBOOK -> listOf(
            "daily", "continue", "pinned", "brief", "balance", "rhythm",
            "continue_right_n5", "pinned_full", "balance_middle_bars", "rhythm_bars",
        )
        DESK -> listOf(
            "focus", "continue", "outlook", "pinned", "pages",
            "continue_right_n5", "outlook_n3",
        )
        HORIZON -> listOf(
            "board", "continue", "pages", "pinned", "balance",
            "continue_left_n5", "pinned_left", "balance_bars",
        )
    }

    fun seed(): List<String> {
        val sections = visibleBuilders()
        val list = ArrayList<String>()
        list.add(marker)
        list.addAll(sections)
        for (section in HomeSection.values()) {
            if (section.defaultShown && section.id !in sections) list.add("-${section.id}")
        }
        return HomeLayoutCodec.encode(HomeLayoutCodec.resolveEntries(list), list)
    }

    /** Replace known choices only; keep newer sections and option tokens from other builds. */
    fun apply(stored: List<String>): List<String> {
        val list = ArrayList(seed())
        for (raw in stored) {
            val id = raw.trimStart('-')
            val knownSection = HomeSection.fromId(id)
            val knownTemplate = id.startsWith("template_") &&
                values().any { it.id == id.removePrefix("template_") }
            if (knownSection != null || knownTemplate) continue
            val underscore = raw.indexOf('_')
            val section = if (underscore > 0) HomeSection.fromId(raw.substring(0, underscore)) else null
            if (section != null) {
                val unknown = raw.substring(underscore + 1).split('_').filter { token ->
                    !section.applyToken(section.defaults, token).second
                }
                if (unknown.isNotEmpty()) list.add("${section.id}_${unknown.joinToString("_")}")
            } else {
                list.add(raw)
            }
        }
        return list
    }

    companion object {
        fun current(stored: List<String>): HomeTemplate? {
            if (stored.isEmpty()) return NOTEBOOK
            for (raw in stored) {
                val name = raw.removePrefix("template_")
                if (name == raw) continue
                values().firstOrNull { it.id == name }?.let { return it }
            }
            return null
        }
    }
}

internal data class HomeEntry(val section: HomeSection, val shown: Boolean)

internal class HomeLayout internal constructor(
    val entries: List<HomeEntry>,
    private val stored: List<String>,
    private val sourceRaw: List<String>,
    private val explicitEmpty: Boolean,
) {
    val visible: List<HomeSection> = entries.filter { it.shown }.map { it.section }

    val template: HomeTemplate? get() = if (explicitEmpty) HomeTemplate.NOTEBOOK else HomeTemplate.current(HomeLayoutCodec.effective(stored))

    val custom: Boolean get() = template == null

    val isDefault: Boolean get() = template == HomeTemplate.NOTEBOOK && sourceRaw.isEmpty()

    fun options(section: HomeSection): HomeOptions = HomeLayoutCodec.options(stored, section)

    /** The configured line count when it differs from the section default, otherwise null. */
    fun explicitLimit(section: HomeSection): Int? {
        var explicit = false
        for (raw in HomeLayoutCodec.effective(stored)) {
            val tokens = HomeLayoutCodec.optionsOf(raw, section) ?: continue
            for (token in tokens.split('_')) {
                if (token.length >= 2 && token[0] == 'n' && section.applyToken(section.defaults, token).second) {
                    explicit = true
                }
            }
        }
        return if (explicit) options(section).limit else null
    }

    fun encode(): List<String> {
        if (explicitEmpty) return emptyList()
        val encoded = HomeLayoutCodec.encode(entries, stored)
        val base = HomeLayoutCodec.encode(
            HomeLayoutCodec.resolveEntries(HomeLayoutCodec.effective(sourceRaw)),
            sourceRaw,
        )
        return if (encoded == base) sourceRaw else encoded
    }

    fun valid(): Boolean = HomeLayoutCodec.valid(encode())

    fun toggled(section: HomeSection): HomeLayout {
        val next = entries.map { if (it.section == section) it.copy(shown = !it.shown) else it }
        return copy(entries = next)
    }

    fun withShown(section: HomeSection, shown: Boolean): HomeLayout {
        val next = entries.map { if (it.section == section) it.copy(shown = shown) else it }
        return copy(entries = next)
    }

    fun moved(section: HomeSection, target: HomeSection): HomeLayout =
        copy(entries = HomeLayoutCodec.placed(entries, section, target))

    fun neighbour(section: HomeSection, later: Boolean, placeOf: (HomeSection) -> HomePlace): HomeSection? =
        HomeLayoutCodec.neighbour(entries, section, later, placeOf)

    fun configured(section: HomeSection, options: HomeOptions): HomeLayout =
        copy(stored = HomeLayoutCodec.configure(stored, section, options))

    fun using(template: HomeTemplate): HomeLayout {
        val next = template.apply(stored)
        return HomeLayout(
            entries = HomeLayoutCodec.resolveEntries(next),
            stored = next,
            sourceRaw = sourceRaw,
            explicitEmpty = false,
        )
    }

    fun reset(): HomeLayout {
        return if (!HomeLayoutCodec.hasUnknowns(HomeLayoutCodec.effective(stored))) {
            HomeLayout(
                entries = HomeLayoutCodec.resolveEntries(HomeTemplate.NOTEBOOK.seed()),
                stored = emptyList(),
                sourceRaw = sourceRaw,
                explicitEmpty = true,
            )
        } else {
            HomeLayout(
                entries = HomeLayoutCodec.resolveEntries(HomeTemplate.NOTEBOOK.apply(stored)),
                stored = HomeTemplate.NOTEBOOK.apply(stored),
                sourceRaw = sourceRaw,
                explicitEmpty = false,
            )
        }
    }

    private fun copy(entries: List<HomeEntry> = this.entries, stored: List<String> = this.stored): HomeLayout =
        HomeLayout(entries, stored, sourceRaw, false)
}

internal fun resolveHome(raw: List<String>): HomeLayout {
    val effective = HomeLayoutCodec.effective(raw)
    return HomeLayout(
        entries = HomeLayoutCodec.resolveEntries(effective),
        stored = raw,
        sourceRaw = raw,
        explicitEmpty = false,
    )
}

internal object HomeLayoutCodec {
    fun effective(stored: List<String>): List<String> =
        if (stored.isEmpty()) HomeTemplate.NOTEBOOK.seed() else stored

    fun resolveEntries(stored: List<String>): List<HomeEntry> {
        val result = ArrayList<HomeEntry>(HomeSection.values().size)
        val seen = BooleanArray(HomeSection.values().size)
        for (raw in effective(stored)) {
            val hidden = raw.startsWith("-")
            val id = if (hidden) raw.substring(1) else raw
            val section = HomeSection.fromId(id) ?: continue
            if (seen[section.ordinal]) continue
            seen[section.ordinal] = true
            result.add(HomeEntry(section, !hidden))
        }
        for (section in HomeSection.values()) {
            if (!seen[section.ordinal]) result.add(HomeEntry(section, section.defaultShown))
        }
        return result
    }

    fun encode(entries: List<HomeEntry>, stored: List<String>): List<String> {
        val effectiveStored = effective(stored)
        val list = ArrayList<String>()
        for (entry in entries) {
            val section = entry.section
            val keep = entry.shown || section.defaultShown || section == HomeSection.BALANCE ||
                effectiveStored.any { it.trimStart('-') == section.id }
            if (!keep) continue
            list.add(if (entry.shown) section.id else "-${section.id}")
        }
        for (raw in effectiveStored) {
            val id = raw.trimStart('-')
            if (id.isNotEmpty() && HomeSection.fromId(id) == null && raw !in list) list.add(raw)
        }
        return list
    }

    fun optionsOf(raw: String, section: HomeSection): String? {
        if (!raw.startsWith(section.id)) return null
        val rest = raw.substring(section.id.length)
        if (!rest.startsWith("_")) return null
        return rest.substring(1)
    }

    fun options(stored: List<String>, section: HomeSection): HomeOptions {
        var options = section.defaults
        for (raw in effective(stored)) {
            val tokens = optionsOf(raw, section) ?: continue
            for (token in tokens.split('_')) {
                options = section.applyToken(options, token).first
            }
        }
        return options
    }

    fun configure(stored: List<String>, section: HomeSection, options: HomeOptions): List<String> {
        val tokens = section.tokens(options).toMutableList()
        val list = ArrayList<String>(stored.size + 1)
        for (raw in effective(stored)) {
            val old = optionsOf(raw, section)
            if (old != null) {
                for (token in old.split('_')) {
                    if (!section.applyToken(section.defaults, token).second) tokens.add(token)
                }
            } else {
                list.add(raw)
            }
        }
        if (tokens.isNotEmpty()) list.add("${section.id}_${tokens.joinToString("_")}")
        return list
    }

    fun placed(entries: List<HomeEntry>, section: HomeSection, target: HomeSection): List<HomeEntry> {
        val from = entries.indexOfFirst { it.section == section }
        val to = entries.indexOfFirst { it.section == target }
        if (from < 0 || to < 0 || from == to) return entries
        val next = entries.toMutableList()
        if (from < to) {
            for (index in from until to) next[index] = next[index + 1]
            next[to] = entries[from]
        } else {
            for (index in from downTo to + 1) next[index] = next[index - 1]
            next[to] = entries[from]
        }
        return next
    }

    fun neighbour(
        entries: List<HomeEntry>,
        section: HomeSection,
        later: Boolean,
        placeOf: (HomeSection) -> HomePlace,
    ): HomeSection? {
        val at = entries.indexOfFirst { it.section == section }
        if (at < 0) return null
        val own = placeOf(section)
        fun meets(entry: HomeEntry): Boolean {
            if (!entry.shown) return false
            val other = placeOf(entry.section)
            return own == other || own == HomePlace.FULL || other == HomePlace.FULL
        }
        if (later) {
            for (index in at + 1 until entries.size) if (meets(entries[index])) return entries[index].section
        } else {
            for (index in at - 1 downTo 0) if (meets(entries[index])) return entries[index].section
        }
        return null
    }

    fun hasUnknowns(stored: List<String>): Boolean {
        for (raw in stored) {
            val id = raw.trimStart('-')
            if (id.isEmpty()) return true
            if (HomeSection.fromId(id) != null) continue
            if (id.startsWith("template_") && HomeTemplate.values().any { it.id == id.removePrefix("template_") }) {
                continue
            }
            val underscore = raw.indexOf('_')
            val section = if (underscore > 0) HomeSection.fromId(raw.substring(0, underscore)) else null
            if (section != null) {
                val tokens = raw.substring(underscore + 1).split('_')
                if (tokens.any { !section.applyToken(section.defaults, it).second }) return true
            } else {
                return true
            }
        }
        return false
    }

    fun valid(list: List<String>): Boolean {
        if (list.size > 32) return false
        val seen = HashSet<String>(list.size)
        for (raw in list) {
            val id = if (raw.startsWith("-")) raw.substring(1) else raw
            if (id.isEmpty() || id.length > 64) return false
            for (char in id) {
                if (!(char in 'a'..'z' || char in 'A'..'Z' || char in '0'..'9' || char == '_')) return false
            }
            if (!seen.add(id)) return false
        }
        return true
    }
}
