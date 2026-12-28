package dev.basa.android.tasks

import java.nio.charset.StandardCharsets
import java.security.MessageDigest
import java.util.Base64
import org.json.JSONArray
import org.json.JSONObject

internal enum class AlarmMode(val wire: String) {
    Exact("exact"),
    Approx("approx");

    companion object {
        fun fromWire(value: String): AlarmMode? = entries.firstOrNull { it.wire == value }
    }
}

internal sealed interface ReminderTarget {
    data class Own(val id: String, val due: String?, val reminder: Long) : ReminderTarget
    data class Page(
        val pageId: String,
        val index: UInt,
        val text: String,
        val due: String,
        val time: String,
    ) : ReminderTarget

    data class Mention(val pageId: String, val date: String, val at: Long, val id: String) : ReminderTarget
}

internal data class LedgerEntry(
    val token: String,
    val target: ReminderTarget,
    val stamp: Long,
    val mode: AlarmMode,
)

internal data class ReminderLedger(
    val pending: List<LedgerEntry> = emptyList(),
    val delivered: List<LedgerEntry> = emptyList(),
)

internal data class LiveOccurrence(
    val target: ReminderTarget,
    val stamp: Long,
    val title: String = "",
    val body: String = "",
    val checked: Boolean = false,
)

internal data class SideRead(
    val readable: Boolean,
    val occurrences: List<LiveOccurrence> = emptyList(),
) {
    companion object {
        val Unreadable = SideRead(false)
        fun of(occurrences: List<LiveOccurrence>): SideRead = SideRead(true, occurrences)
    }
}

internal sealed interface TargetMatch {
    data class One(val occurrence: LiveOccurrence) : TargetMatch
    data class Ambiguous(val occurrences: List<LiveOccurrence>) : TargetMatch
    data object None : TargetMatch
}

internal data class PlannedDelivery(val entry: LedgerEntry, val occurrence: LiveOccurrence)

internal data class ReminderPlan(
    val ledger: ReminderLedger,
    val alarmsToCancel: List<String>,
    val alarmsToSet: List<LedgerEntry>,
    val notificationsToCancel: List<String>,
    val deliveries: List<PlannedDelivery> = emptyList(),
)

/** A stable opaque token for one occurrence; the intent URI and notification tag carry only this. */
internal fun reminderToken(stateKey: String, target: ReminderTarget): String {
    val material = buildString {
        append(stateKey)
        append('\u0000')
        when (target) {
            is ReminderTarget.Own -> {
                append("own\u0000").append(target.id).append('\u0000')
                append(target.due.orEmpty()).append('\u0000').append(target.reminder)
            }
            is ReminderTarget.Page -> {
                append("page\u0000").append(target.pageId).append('\u0000')
                append(target.text).append('\u0000').append(target.due).append('\u0000')
                append(target.time).append('\u0000').append(target.index)
            }
            is ReminderTarget.Mention -> {
                append("mention\u0000").append(target.pageId).append('\u0000')
                append(target.date).append('\u0000').append(target.at).append('\u0000').append(target.id)
            }
        }
    }
    val digest = MessageDigest.getInstance("SHA-256").digest(material.toByteArray(StandardCharsets.UTF_8))
    return Base64.getUrlEncoder().withoutPadding().encodeToString(digest.copyOf(16))
}

internal fun contentKey(target: ReminderTarget): String = when (target) {
    is ReminderTarget.Own ->
        "own\u0000${target.id}\u0000${target.due.orEmpty()}\u0000${target.reminder}"
    is ReminderTarget.Page ->
        "page\u0000${target.pageId}\u0000${target.text}\u0000${target.due}\u0000${target.time}"
    is ReminderTarget.Mention ->
        "mention\u0000${target.pageId}\u0000${target.date}\u0000${target.at}"
}

private fun discriminator(target: ReminderTarget): String = when (target) {
    is ReminderTarget.Own -> ""
    is ReminderTarget.Page -> target.index.toString()
    is ReminderTarget.Mention -> target.id
}

private fun stableKey(target: ReminderTarget): String = when (target) {
    is ReminderTarget.Own -> "own.${target.id}"
    is ReminderTarget.Page -> "page.${target.pageId}.${target.index}"
    is ReminderTarget.Mention -> "mention.${target.pageId}.${target.date}.${target.at}"
}

private fun compareDiscriminator(a: ReminderTarget, b: ReminderTarget): Int = when {
    a is ReminderTarget.Page && b is ReminderTarget.Page -> a.index.compareTo(b.index)
    else -> discriminator(a).compareTo(discriminator(b))
}

/**
 * A moved page task matches by its words, day and time; the original position breaks ties only.
 * Completed rows are part of the history: an already-finished row is not retargeted to an
 * identical checkbox that took another position, and duplicates with no original row are refused.
 */
internal fun matchOccurrence(target: ReminderTarget, occurrences: List<LiveOccurrence>): TargetMatch {
    val key = contentKey(target)
    val candidates = occurrences.filter { contentKey(it.target) == key }
    if (candidates.isEmpty()) return TargetMatch.None
    if (target is ReminderTarget.Own) return TargetMatch.One(candidates.first())
    val sameSpot = candidates.filter { discriminator(it.target) == discriminator(target) }
    if (sameSpot.size == 1) {
        val only = sameSpot.first()
        return if (only.checked) TargetMatch.None else TargetMatch.One(only)
    }
    if (sameSpot.size > 1) return TargetMatch.Ambiguous(candidates)
    if (candidates.size != 1) return TargetMatch.Ambiguous(candidates)
    val only = candidates.first()
    return if (only.checked) TargetMatch.None else TargetMatch.One(only)
}

internal fun planReminders(
    ledger: ReminderLedger,
    stateKey: String,
    page: SideRead,
    personal: SideRead,
    mentions: SideRead,
    now: Long,
    exactAllowed: Boolean,
    force: Boolean = false,
    cap: Int = 60,
    enabled: Boolean = true,
    allowed: Boolean = true,
): ReminderPlan {
    if (!allowed) {
        return ReminderPlan(
            ledger = ReminderLedger(),
            alarmsToCancel = ledger.pending.map { it.token },
            alarmsToSet = emptyList(),
            notificationsToCancel = ledger.delivered.map { it.token },
            deliveries = emptyList(),
        )
    }
    // Task and personal reminders follow the opt-in; date mentions in editor preferences only need notifications.
    val taskPage = if (enabled) page else SideRead.of(emptyList())
    val taskPersonal = if (enabled) personal else SideRead.of(emptyList())
    fun sideFor(target: ReminderTarget): SideRead = when (target) {
        is ReminderTarget.Own -> taskPersonal
        is ReminderTarget.Page -> taskPage
        is ReminderTarget.Mention -> mentions
    }

    val mode = if (exactAllowed) AlarmMode.Exact else AlarmMode.Approx
    val alarmsToCancel = mutableListOf<String>()
    val alarmsToSet = mutableListOf<LedgerEntry>()
    val notificationsToCancel = mutableListOf<String>()
    val deliveries = mutableListOf<PlannedDelivery>()

    // Drain previously armed tokens that are due now, or cancel them when their subject is gone.
    val remainingPending = mutableListOf<LedgerEntry>()
    for (entry in ledger.pending) {
        if (entry.stamp > now) {
            remainingPending.add(entry)
            continue
        }
        val side = sideFor(entry.target)
        if (!side.readable) {
            remainingPending.add(entry)
            continue
        }
        when (val match = matchOccurrence(entry.target, side.occurrences)) {
            is TargetMatch.None, is TargetMatch.Ambiguous -> alarmsToCancel.add(entry.token)
            is TargetMatch.One -> {
                val occurrence = match.occurrence
                if (occurrence.stamp > now) {
                    remainingPending.add(entry)
                } else {
                    val shown = ledger.delivered.any { it.token == entry.token && it.stamp == occurrence.stamp }
                    if (!shown) {
                        val updated = entry.copy(target = occurrence.target, stamp = occurrence.stamp)
                        deliveries.add(PlannedDelivery(updated, occurrence))
                    }
                }
            }
        }
    }

    // Remove shown notifications whose subject disappeared or whose trigger time moved.
    val keptDelivered = mutableListOf<LedgerEntry>()
    for (record in ledger.delivered) {
        val side = sideFor(record.target)
        if (!side.readable) {
            keptDelivered.add(record)
            continue
        }
        when (val match = matchOccurrence(record.target, side.occurrences)) {
            is TargetMatch.None -> notificationsToCancel.add(record.token)
            is TargetMatch.Ambiguous -> keptDelivered.add(record)
            is TargetMatch.One -> {
                val occurrence = match.occurrence
                if (occurrence.stamp != record.stamp) {
                    notificationsToCancel.add(record.token)
                } else {
                    keptDelivered.add(record.copy(target = occurrence.target))
                }
            }
        }
    }

    // The next future occurrences of the readable sides, sorted by stamp then stable key.
    val future = mutableListOf<LiveOccurrence>()
    if (taskPage.readable) future.addAll(taskPage.occurrences.filter { !it.checked && it.stamp > now && it.target is ReminderTarget.Page })
    if (taskPersonal.readable) future.addAll(taskPersonal.occurrences.filter { !it.checked && it.stamp > now && it.target is ReminderTarget.Own })
    if (mentions.readable) future.addAll(mentions.occurrences.filter { !it.checked && it.stamp > now && it.target is ReminderTarget.Mention })
    future.sortWith(compareBy<LiveOccurrence> { it.stamp }.thenBy { stableKey(it.target) })
    val desired = if (future.size > cap) future.subList(0, cap).toList() else future

    val newPending = mutableListOf<LedgerEntry>()

    // Sides that could not be read keep their pending registrations unchanged.
    val readablePending = mutableListOf<LedgerEntry>()
    for (entry in remainingPending) {
        if (!sideFor(entry.target).readable) {
            val updated = entry.copy(mode = mode)
            newPending.add(updated)
            if (force || entry.mode != mode) alarmsToSet.add(updated)
        } else {
            readablePending.add(entry)
        }
    }

    // Match pending registrations to the new future set: exact position first, then identical groups in order.
    val recordMatch = mutableMapOf<Int, Int>()
    val occurrenceTaken = BooleanArray(desired.size)
    for ((index, record) in readablePending.withIndex()) {
        val key = contentKey(record.target)
        val spot = desired.indices.firstOrNull { i ->
            !occurrenceTaken[i] && contentKey(desired[i].target) == key && discriminator(desired[i].target) == discriminator(record.target)
        }
        if (spot != null) {
            recordMatch[index] = spot
            occurrenceTaken[spot] = true
        }
    }
    val unmatchedByKey = readablePending.withIndex()
        .filter { it.index !in recordMatch }
        .groupBy { contentKey(it.value.target) }
    for ((key, records) in unmatchedByKey) {
        val spots = desired.indices.filter { !occurrenceTaken[it] && contentKey(desired[it].target) == key }
        if (spots.size != records.size || records.isEmpty()) continue
        val sortedRecords = records.sortedWith { a, b -> compareDiscriminator(a.value.target, b.value.target) }
        val sortedSpots = spots.sortedWith { a, b -> compareDiscriminator(desired[a].target, desired[b].target) }
        for (i in sortedRecords.indices) {
            recordMatch[sortedRecords[i].index] = sortedSpots[i]
            occurrenceTaken[sortedSpots[i]] = true
        }
    }

    for ((index, record) in readablePending.withIndex()) {
        val spot = recordMatch[index]
        if (spot != null) {
            val occurrence = desired[spot]
            val updated = record.copy(target = occurrence.target, stamp = occurrence.stamp, mode = mode)
            newPending.add(updated)
            if (force || record.stamp != occurrence.stamp || record.mode != mode) alarmsToSet.add(updated)
            continue
        }
        // The armed token's subject is still live but no longer inside the window; deliver it once if it is now past.
        val side = sideFor(record.target)
        val live = when (val match = matchOccurrence(record.target, side.occurrences)) {
            is TargetMatch.One -> match.occurrence
            else -> null
        }
        if (live != null && live.stamp <= now && ledger.delivered.none { it.token == record.token && it.stamp == live.stamp }) {
            val updated = record.copy(target = live.target, stamp = live.stamp)
            deliveries.add(PlannedDelivery(updated, live))
        } else {
            alarmsToCancel.add(record.token)
        }
    }

    val usedTokens = (ledger.pending.map { it.token } + ledger.delivered.map { it.token }).toMutableSet()
    for (spot in desired.indices) {
        if (occurrenceTaken[spot]) continue
        val occurrence = desired[spot]
        var token = reminderToken(stateKey, occurrence.target)
        if (!usedTokens.add(token)) {
            var salt = 1
            while (true) {
                token = reminderToken("$stateKey\u0000$salt", occurrence.target)
                if (usedTokens.add(token)) break
                salt++
            }
        }
        val entry = LedgerEntry(token, occurrence.target, occurrence.stamp, mode)
        newPending.add(entry)
        alarmsToSet.add(entry)
    }

    val delivered = keptDelivered
        .filter { old -> deliveries.none { it.entry.token == old.token } }
        .toMutableList()
    for (delivery in deliveries) delivered.add(delivery.entry)

    return ReminderPlan(
        ledger = ReminderLedger(pending = newPending, delivered = delivered),
        alarmsToCancel = alarmsToCancel,
        alarmsToSet = alarmsToSet,
        notificationsToCancel = notificationsToCancel,
        deliveries = deliveries,
    )
}

internal fun encodeLedger(ledger: ReminderLedger): String {
    fun entries(list: List<LedgerEntry>) = JSONArray().apply { list.forEach { put(encodeEntry(it)) } }
    return JSONObject()
        .put("pending", entries(ledger.pending))
        .put("delivered", entries(ledger.delivered))
        .toString()
}

internal fun decodeLedger(text: String?): ReminderLedger {
    if (text.isNullOrBlank()) return ReminderLedger()
    val root = JSONObject(text)
    return ReminderLedger(
        pending = decodeEntries(root.optJSONArray("pending")),
        delivered = decodeEntries(root.optJSONArray("delivered")),
    )
}

private fun encodeEntry(entry: LedgerEntry): JSONObject = JSONObject()
    .put("token", entry.token)
    .put("stamp", entry.stamp)
    .put("mode", entry.mode.wire)
    .put("target", encodeTarget(entry.target))

private fun encodeTarget(target: ReminderTarget): JSONObject = when (target) {
    is ReminderTarget.Own -> JSONObject()
        .put("kind", "own")
        .put("id", target.id)
        .put("due", target.due ?: JSONObject.NULL)
        .put("reminder", target.reminder)
    is ReminderTarget.Page -> JSONObject()
        .put("kind", "page")
        .put("pageId", target.pageId)
        .put("index", target.index.toLong())
        .put("text", target.text)
        .put("due", target.due)
        .put("time", target.time)
    is ReminderTarget.Mention -> JSONObject()
        .put("kind", "mention")
        .put("pageId", target.pageId)
        .put("date", target.date)
        .put("at", target.at)
        .put("id", target.id)
}

private fun decodeEntries(array: JSONArray?): List<LedgerEntry> {
    if (array == null) return emptyList()
    val result = ArrayList<LedgerEntry>(array.length())
    for (i in 0 until array.length()) {
        val item = array.optJSONObject(i) ?: throw IllegalArgumentException("bad ledger entry")
        val token = item.getString("token")
        if (token.isBlank()) throw IllegalArgumentException("bad ledger token")
        val stamp = item.getLong("stamp")
        val mode = AlarmMode.fromWire(item.getString("mode")) ?: throw IllegalArgumentException("bad ledger mode")
        val target = decodeTarget(item.getJSONObject("target"))
        result.add(LedgerEntry(token, target, stamp, mode))
    }
    return result
}

private fun decodeTarget(value: JSONObject): ReminderTarget = when (val kind = value.getString("kind")) {
    "own" -> ReminderTarget.Own(
        id = value.getString("id"),
        due = if (value.isNull("due")) null else value.getString("due"),
        reminder = value.getLong("reminder"),
    )
    "page" -> {
        val index = value.getLong("index")
        require(index in 0L..UInt.MAX_VALUE.toLong()) { "bad page index" }
        ReminderTarget.Page(
            pageId = value.getString("pageId"),
            index = index.toUInt(),
            text = value.getString("text"),
            due = value.getString("due"),
            time = value.getString("time"),
        )
    }
    "mention" -> ReminderTarget.Mention(
        pageId = value.getString("pageId"),
        date = value.getString("date"),
        at = value.getLong("at"),
        id = value.getString("id"),
    )
    else -> throw IllegalArgumentException("bad reminder kind: $kind")
}
