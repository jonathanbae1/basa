package dev.basa.android.settings

import java.util.Locale
import kotlin.math.pow
import org.json.JSONObject

data class Palette(
    val id: String, val name: String, val appearance: String,
    val tokens: Map<String, String>, val shell: Map<String, String>,
    val origin: Map<String, String>?, val bundled: Boolean
)

data class Look(
    val mode: String = "system",
    val active: Palette? = null,
    val themes: List<Palette> = emptyList(),
)

internal fun Look.importedTheme(json: JSONObject, bundled: List<Palette>): Pair<Look, List<String>> {
    val palette = parseTheme(json, bundled)
    val imports = themes.filter { !it.bundled && it.id != palette.id } + palette
    return Look(mode, palette, bundled + imports) to contrastWarnings(palette)
}

fun Palette.editorJson(): JSONObject = JSONObject()
    .put("id", id)
    .put("name", name)
    .put("appearance", appearance)
    .put("tokens", JSONObject().apply { tokens.forEach { (key, value) -> put(key, value) } })

internal fun Palette.storeJson(): JSONObject = JSONObject()
    .put("format", 1)
    .put("id", id)
    .put("name", name)
    .put("appearance", appearance)
    .apply {
        origin?.let { fields ->
            put("origin", JSONObject().apply { fields.forEach { (key, value) -> put(key, value) } })
        }
        put("shell", JSONObject().apply { shell.forEach { (key, value) -> put(key, value) } })
        put("tokens", JSONObject().apply { tokens.forEach { (key, value) -> put(key, value) } })
    }

internal enum class ThemeProblem {
    FORMAT, ID, BUNDLED_ID, NAME, APPEARANCE, SHELL, ORIGIN, TOKENS, MISSING_TOKEN, UNKNOWN_TOKEN, SHADOW, COLOR
}

internal class ThemeValidationException(val problem: ThemeProblem, val detail: String?) : Exception()

private val SHELL_COLORS = listOf(
    "sidebar", "panel", "sidebar-selection", "primary-action", "secondary-action",
    "toolbar", "chart-current", "chart-recent", "chart-upcoming",
)
private val ORIGIN_FIELDS = listOf("name", "url", "license", "copyright")
private val ID_PATTERN = Regex("[a-z0-9][a-z0-9-]{0,63}")
private const val SHADOW_CHARS = " .,()%-"

fun parseTheme(json: JSONObject, bundled: List<Palette>): Palette {
    val vocabulary = bundled.firstOrNull()?.tokens?.keys
        ?: throw IllegalArgumentException("Bundled theme tokens are required")
    val bundledIds = bundled.mapTo(HashSet()) { it.id }
    return validateTheme(json, vocabulary, bundledIds, bundled = false)
}

internal fun buildBundledThemes(items: List<JSONObject>): List<Palette> {
    val first = items.firstOrNull() ?: throw IllegalArgumentException("No bundled themes")
    val vocabulary = first.optJSONObject("tokens")?.keys()?.asSequence()?.toSet().orEmpty()
    if (vocabulary.isEmpty()) throw IllegalArgumentException("No bundled theme tokens")
    val themes = items.map { validateTheme(it, vocabulary, emptySet(), bundled = true) }
    return themes.sortedWith(themeOrder)
}

private val themeOrder = Comparator<Palette> { left, right ->
    val family = (left.origin?.get("name") ?: "").compareTo(right.origin?.get("name") ?: "")
    when {
        family != 0 -> family
        left.appearance != right.appearance -> (left.appearance == "dark").compareTo(right.appearance == "dark")
        else -> luminance(right.tokens["surface-page"]).orZero().compareTo(luminance(left.tokens["surface-page"]).orZero())
    }
}

private fun Double?.orZero(): Double = this ?: 0.0

private fun validateTheme(
    item: JSONObject,
    vocabulary: Set<String>,
    bundledIds: Set<String>,
    bundled: Boolean,
): Palette {
    val format = item.opt("format")
    if (format !is Number || format.toDouble() != 1.0) {
        throw ThemeValidationException(ThemeProblem.FORMAT, null)
    }
    val id = item.opt("id") as? String
        ?: throw ThemeValidationException(ThemeProblem.ID, null)
    if (!ID_PATTERN.matches(id)) throw ThemeValidationException(ThemeProblem.ID, id)
    if (id in bundledIds) throw ThemeValidationException(ThemeProblem.BUNDLED_ID, id)

    val name = (item.opt("name") as? String)?.trim()
    if (name.isNullOrEmpty()) throw ThemeValidationException(ThemeProblem.NAME, null)

    val appearance = item.opt("appearance") as? String
    if (appearance != "light" && appearance != "dark") {
        throw ThemeValidationException(ThemeProblem.APPEARANCE, null)
    }

    val shellObject = item.optJSONObject("shell")
        ?: throw ThemeValidationException(ThemeProblem.SHELL, "sidebar")
    val shell = LinkedHashMap<String, String>()
    val sidebar = normalizeColor(shellObject.opt("sidebar"))
        ?: throw ThemeValidationException(ThemeProblem.SHELL, "sidebar")
    shell["sidebar"] = sidebar
    for (key in SHELL_COLORS) {
        if (key == "sidebar" || !shellObject.has(key)) continue
        val color = normalizeColor(shellObject.opt(key))
            ?: throw ThemeValidationException(ThemeProblem.SHELL, key)
        shell[key] = color
    }

    var origin: Map<String, String>? = null
    if (item.has("origin")) {
        val originObject = item.opt("origin") as? JSONObject
            ?: throw ThemeValidationException(ThemeProblem.ORIGIN, "name")
        val fields = LinkedHashMap<String, String>()
        for (field in ORIGIN_FIELDS) {
            val value = originObject.opt(field) as? String
                ?: throw ThemeValidationException(ThemeProblem.ORIGIN, field)
            fields[field] = value
        }
        origin = fields
    }

    val tokenObject = item.optJSONObject("tokens")
        ?: throw ThemeValidationException(ThemeProblem.TOKENS, null)
    for (key in vocabulary) {
        if (!tokenObject.has(key) || tokenObject.isNull(key)) {
            throw ThemeValidationException(ThemeProblem.MISSING_TOKEN, key)
        }
    }
    val tokens = LinkedHashMap<String, String>()
    for (key in tokenObject.keys()) {
        if (key !in vocabulary) throw ThemeValidationException(ThemeProblem.UNKNOWN_TOKEN, key)
        val raw = tokenObject.opt(key) as? String
        if (key == "shadow-popover") {
            if (raw == null || !validShadow(raw)) throw ThemeValidationException(ThemeProblem.SHADOW, null)
            tokens[key] = raw
        } else {
            val color = normalizeColor(raw) ?: throw ThemeValidationException(ThemeProblem.COLOR, key)
            tokens[key] = color
        }
    }

    return Palette(id, name, appearance, tokens, shell, origin, bundled)
}

private fun validShadow(value: String): Boolean =
    value.length in 1..200 && value.all {
        it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' || it in SHADOW_CHARS
    }

private fun normalizeColor(value: Any?): String? {
    val text = value as? String ?: return null
    if (text.length < 2 || text[0] != '#') return null
    val hex = text.substring(1)
    if (hex.any { it !in '0'..'9' && it !in 'a'..'f' && it !in 'A'..'F' }) return null
    return when (hex.length) {
        3 -> buildString {
            append('#')
            for (char in hex.lowercase()) {
                append(char)
                append(char)
            }
        }
        6, 8 -> "#" + hex.lowercase()
        else -> null
    }
}

private fun cssColor(value: String?): Long? {
    if (value == null || value.length < 2 || value[0] != '#') return null
    val hex = value.substring(1)
    if (hex.any { it !in '0'..'9' && it !in 'a'..'f' && it !in 'A'..'F' }) return null
    val number = hex.toLongOrNull(16) ?: return null
    return when (hex.length) {
        3 -> {
            val red = ((number shr 8) and 0xF) * 17
            val green = ((number shr 4) and 0xF) * 17
            val blue = (number and 0xF) * 17
            (red shl 24) or (green shl 16) or (blue shl 8) or 0xFF
        }
        6 -> (number shl 8) or 0xFF
        8 -> number
        else -> null
    }
}

private fun luminance(value: String?): Double? {
    val rgba = cssColor(value) ?: return null
    fun channel(shift: Int): Double {
        val x = ((rgba ushr shift) and 0xFF) / 255.0
        return if (x <= 0.03928) x / 12.92 else ((x + 0.055) / 1.055).pow(2.4)
    }
    return 0.2126 * channel(24) + 0.7152 * channel(16) + 0.0722 * channel(8)
}

fun contrastWarnings(theme: Palette): List<String> {
    val problems = ArrayList<String>(2)
    fun brightness(key: String): Double? =
        luminance(if (key in SHELL_COLORS) theme.shell[key] else theme.tokens[key])

    fun pair(text: String, background: String, minimum: Double = 4.5) {
        if (problems.size >= 2) return
        val lighter = brightness(text) ?: return
        val darker = brightness(background) ?: return
        val ratio = (maxOf(lighter, darker) + 0.05) / (minOf(lighter, darker) + 0.05)
        if (ratio < minimum) {
            problems += String.format(Locale.ROOT, "%s / %s: %.2f:1 < %.1f:1", text, background, ratio, minimum)
        }
    }

    for (background in listOf("surface-page", "surface-raised", "surface-control", "surface-code", "sidebar")) {
        pair("text", background)
        pair("text-2", background)
        pair("text-3", background, 3.0)
    }
    pair("accent-ink", "surface-page")
    pair("danger", "surface-page")
    for (key in theme.tokens.keys) {
        if (key.startsWith("hl-")) pair(key, "surface-code")
        if (key.startsWith("c-") && key.endsWith("-text")) {
            val background = if (key.endsWith("-chip-text")) key.removeSuffix("-text") else "surface-page"
            pair(key, background)
        }
    }
    pair("on-fill", "accent")

    val shellBackgrounds = listOf(
        "panel" to listOf("text" to 4.5, "text-2" to 4.5, "text-3" to 3.0, "accent-ink" to 4.5),
        "toolbar" to listOf("text" to 4.5, "text-2" to 4.5),
        "sidebar-selection" to listOf("text" to 4.5, "text-2" to 4.5),
        "primary-action" to listOf("on-fill" to 4.5),
        "secondary-action" to listOf("text" to 4.5),
    )
    for ((background, inks) in shellBackgrounds) {
        if (!theme.shell.containsKey(background)) continue
        for ((ink, minimum) in inks) pair(ink, background, minimum)
    }
    return problems
}
