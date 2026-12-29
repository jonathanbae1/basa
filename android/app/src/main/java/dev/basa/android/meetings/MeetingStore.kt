package dev.basa.android.meetings

import android.content.Context
import dev.basa.android.R
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.AtomicMoveNotSupportedException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.SecureRandom
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Base64
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

data class Line(val startFrame: Long, val text: String)

data class Source(val blockId: String, val clock: String)

data class Digest(
    val summary: String,
    val decisions: String,
    val actions: String,
    val questions: String,
    val provenance: Map<String, Map<String, List<Source>>> = emptyMap(),
)

data class Draft(
    val id: String,
    val vaultKey: String,
    val startedMs: Long,
    val language: String,
    val title: String,
    val frames: Long,
    val lines: List<Line>?,
    val digest: Digest?,
    val stale: Boolean,
)

/**
 * Unsaved meeting audio and its metadata, kept outside the vault and backups so it never syncs.
 * Audio is raw signed PCM16 little-endian mono at 16 kHz: 32,000 bytes per second.
 */
class MeetingStore internal constructor(
    val directory: File,
    val vaultKey: String,
    private val titleFor: (Long) -> String,
) {
    constructor(context: Context, vaultKey: String) : this(
        File(context.noBackupFilesDir, "meetings/${safeKey(vaultKey)}"),
        vaultKey,
        { startedMs -> context.getString(R.string.meetings_title_format, stamp(startedMs)) },
    )

    fun newDraft(language: String, nowMs: Long = System.currentTimeMillis()): Draft = Draft(
        id = newId(),
        vaultKey = vaultKey,
        startedMs = nowMs,
        language = language,
        title = titleFor(nowMs),
        frames = 0L,
        lines = null,
        digest = null,
        stale = false,
    )

    fun audio(id: String): File = File(directory, "$id.pcm")

    fun checkpoint(id: String): File = File(directory, "$id.checkpoint.json")

    private fun record(id: String): File = File(directory, "$id.json")

    private fun tempRecord(id: String): File = File(directory, "$id.json.tmp")

    /**
     * Reconciles the union of audio and metadata files. The active recording is excluded; interrupted drafts
     * are returned as pending and never restart the microphone. Frames always come from the audio file when it
     * exists, so stale metadata can't hide a longer recording. Damaged metadata is moved aside, never replaced,
     * and its audio is still offered under the original ID.
     */
    suspend fun pending(excludeId: String? = null): List<Draft> = withContext(Dispatchers.IO) {
        if (!directory.exists()) return@withContext emptyList()
        if (!directory.isDirectory) throw IOException("Meeting store is not a directory")
        val files = directory.listFiles() ?: return@withContext emptyList()
        val audioById = HashMap<String, File>()
        val recordById = HashMap<String, File>()
        for (file in files) {
            val name = file.name
            when {
                name.endsWith(".pcm") && name.length > 4 -> audioById[name.dropLast(4)] = file
                name.endsWith(".json") &&
                    !name.endsWith(".bad.json") &&
                    !name.endsWith(".checkpoint.json") &&
                    name.length > 5 -> recordById[name.dropLast(5)] = file
            }
        }
        val drafts = ArrayList<Draft>(recordById.size + audioById.size)
        for ((id, record) in recordById) {
            if (id == excludeId) continue
            val parsed = try {
                readRecord(record, id)
            } catch (error: JSONException) {
                isolate(record)
                null
            } catch (error: IOException) {
                isolate(record)
                null
            }
            val audio = audioById[id]
            if (parsed != null) {
                val frames = if (audio != null && audio.exists()) audio.length() / 2 else parsed.frames
                drafts.add(parsed.copy(frames = frames.coerceAtLeast(0)))
            } else if (audio != null && audio.exists()) {
                drafts.add(orphan(id, audio))
            }
        }
        for ((id, audio) in audioById) {
            if (id == excludeId || recordById.containsKey(id)) continue
            if (audio.exists()) drafts.add(orphan(id, audio))
        }
        drafts.sortWith(compareByDescending<Draft> { it.startedMs }.thenByDescending { it.id })
        drafts
    }

    private fun orphan(id: String, audio: File): Draft {
        val started = audio.lastModified().takeIf { it > 0L } ?: System.currentTimeMillis()
        return Draft(
            id = id,
            vaultKey = vaultKey,
            startedMs = started,
            language = "",
            title = titleFor(started),
            frames = (audio.length() / 2).coerceAtLeast(0),
            lines = null,
            digest = null,
            stale = false,
        )
    }

    /** Writes metadata through a flushed, synced same-directory temp file and an atomic rename. */
    suspend fun save(draft: Draft) = withContext(Dispatchers.IO) { saveNow(draft) }

    internal fun saveNow(draft: Draft) {
        ensureDirectory()
        val target = record(draft.id)
        val temp = tempRecord(draft.id)
        val bytes = encode(draft).toByteArray(Charsets.UTF_8)
        try {
            FileOutputStream(temp, false).use { out ->
                out.write(bytes)
                out.flush()
                out.fd.sync()
            }
            moveAtomically(temp, target)
        } catch (error: Throwable) {
            if (!(error is CancellationException)) temp.delete()
            throw error
        }
    }

    private fun ensureDirectory() {
        if (directory.exists()) {
            if (!directory.isDirectory) throw IOException("Meeting store is not a directory")
            return
        }
        if (!directory.mkdirs() && !directory.isDirectory) throw IOException("Could not create meeting store")
    }

    private fun moveAtomically(from: File, to: File) {
        try {
            Files.move(from.toPath(), to.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
        } catch (error: AtomicMoveNotSupportedException) {
            Files.move(from.toPath(), to.toPath(), StandardCopyOption.REPLACE_EXISTING)
        }
    }

    /**
     * Audio first, then checkpoints, metadata last. A failure leaves the metadata in place so the row stays
     * visible and deletion can be retried; it never pretends the recording is gone.
     */
    suspend fun delete(id: String) = withContext(Dispatchers.IO) {
        val audio = audio(id)
        deleteOrThrow(audio)
        deleteOrThrow(checkpoint(id))
        val record = record(id)
        deleteOrThrow(record)
        for (bad in badRecords(id)) deleteOrThrow(bad)
        tempRecord(id).delete()
    }

    private fun deleteOrThrow(file: File) {
        try {
            Files.deleteIfExists(file.toPath())
        } catch (error: IOException) {
            throw IOException("Could not delete ${file.name}", error)
        }
    }

    private fun badRecords(id: String): List<File> {
        val files = directory.listFiles() ?: return emptyList()
        return files.filter { it.name.startsWith("$id.") && it.name.endsWith(".bad.json") }
    }

    private fun isolate(record: File): File? {
        val base = File(record.parentFile, record.name.replace(Regex("\\.json$"), ".bad.json"))
        var target = base
        var index = 1
        while (target.exists()) {
            target = File(record.parentFile, "${base.nameWithoutExtension}.$index.bad.json")
            index += 1
        }
        return try {
            Files.move(record.toPath(), target.toPath())
            target
        } catch (_: IOException) {
            null
        }
    }

    private fun readRecord(file: File, id: String): Draft {
        val text = file.readText(Charsets.UTF_8)
        val json = JSONObject(text)
        val version = json.optInt("version", -1)
        if (version != 1) throw JSONException("Unsupported meeting record version")
        val storedId = json.getString("id")
        if (storedId != id) throw JSONException("Meeting record id mismatch")
        val storedVault = json.optString("vaultKey", vaultKey)
        if (storedVault != vaultKey) throw JSONException("Meeting record belongs to another workspace")
        val startedMs = json.getLong("startedMs")
        val language = json.optString("language", "")
        val title = json.optString("title", titleFor(startedMs))
        val frames = json.optLong("frames", 0L).coerceAtLeast(0L)
        val lines = if (json.isNull("lines")) null else {
            val array = json.getJSONArray("lines")
            List(array.length()) { index ->
                val item = array.getJSONObject(index)
                Line(item.getLong("startFrame"), item.getString("text"))
            }
        }
        val digest = if (json.isNull("digest")) null else parseDigest(json.getJSONObject("digest"))
        val stale = json.optBoolean("stale", false)
        if (json.has("language") && json.get("language") !is String) throw JSONException("Invalid language")
        if (json.has("title") && json.get("title") !is String) throw JSONException("Invalid title")
        return Draft(id, vaultKey, startedMs, language, title, frames, lines, digest, stale)
    }

    private fun parseDigest(json: JSONObject): Digest {
        val summary = json.optString("summary", "")
        val decisions = json.optString("decisions", "")
        val actions = json.optString("actions", "")
        val questions = json.optString("questions", "")
        val provenance = LinkedHashMap<String, Map<String, List<Source>>>()
        val raw = json.optJSONObject("provenance")
        if (raw != null) {
            for (section in raw.keys()) {
                val points = raw.optJSONObject(section) ?: continue
                val byText = LinkedHashMap<String, List<Source>>()
                for (text in points.keys()) {
                    val array = points.optJSONArray(text) ?: continue
                    val sources = ArrayList<Source>(array.length())
                    for (index in 0 until array.length()) {
                        val item = array.optJSONObject(index) ?: continue
                        val blockId = item.optString("blockId", "")
                        val clock = item.optString("clock", "")
                        if (blockId.isNotEmpty() && clock.isNotEmpty()) sources.add(Source(blockId, clock))
                    }
                    byText[text] = sources
                }
                provenance[section] = byText
            }
        }
        return Digest(summary, decisions, actions, questions, provenance)
    }

    private fun encode(draft: Draft): String {
        val json = JSONObject()
        json.put("version", 1)
        json.put("id", draft.id)
        json.put("vaultKey", draft.vaultKey)
        json.put("startedMs", draft.startedMs)
        json.put("language", draft.language)
        json.put("title", draft.title)
        json.put("frames", draft.frames)
        json.put("stale", draft.stale)
        if (draft.lines == null) {
            json.put("lines", JSONObject.NULL)
        } else {
            val array = JSONArray()
            for (line in draft.lines) {
                array.put(JSONObject().put("startFrame", line.startFrame).put("text", line.text))
            }
            json.put("lines", array)
        }
        if (draft.digest == null) {
            json.put("digest", JSONObject.NULL)
        } else {
            val digest = JSONObject()
            digest.put("summary", draft.digest.summary)
            digest.put("decisions", draft.digest.decisions)
            digest.put("actions", draft.digest.actions)
            digest.put("questions", draft.digest.questions)
            val provenance = JSONObject()
            for ((section, byText) in draft.digest.provenance) {
                val points = JSONObject()
                for ((text, sources) in byText) {
                    val array = JSONArray()
                    for (source in sources) {
                        array.put(JSONObject().put("blockId", source.blockId).put("clock", source.clock))
                    }
                    points.put(text, array)
                }
                provenance.put(section, points)
            }
            digest.put("provenance", provenance)
            json.put("digest", digest)
        }
        return json.toString()
    }

    private companion object {
        val safeKeyPattern = Regex("[^A-Za-z0-9._-]")
        val stampFormatter: DateTimeFormatter = DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm", Locale.ROOT)
        val random = SecureRandom()

        fun safeKey(vaultKey: String): String {
            val safe = vaultKey.replace(safeKeyPattern, "_")
            return if (safe.isEmpty() || safe == "." || safe == "..") "_" else safe
        }

        fun newId(): String {
            val bytes = ByteArray(12)
            random.nextBytes(bytes)
            return Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)
        }

        fun stamp(startedMs: Long): String =
            stampFormatter.format(Instant.ofEpochMilli(startedMs).atZone(ZoneId.systemDefault()))
    }
}

/** Seeks clamp to the audio the file actually holds; the last playable frame is total - 1. */
internal fun clampSeekFrame(frame: Long, totalFrames: Long): Long =
    frame.coerceIn(0L, totalFrames.coerceAtLeast(0L))

/** Actual written audio, floored to whole seconds and whole frames. */
/** Local wall-clock time for a meeting. Korean day periods stay Korean even on images with English time symbols. */
internal fun formatMeetingTime(millis: Long, locale: Locale): String {
    val at = Instant.ofEpochMilli(millis).atZone(ZoneId.systemDefault())
    if (locale.language == "ko") {
        val hour = at.hour
        val twelve = when {
            hour == 0 -> 12
            hour > 12 -> hour - 12
            else -> hour
        }
        val minute = at.minute.toString().padStart(2, '0')
        return (if (hour < 12) "오전 " else "오후 ") + "$twelve:$minute"
    }
    return android.icu.text.DateFormat.getTimeInstance(android.icu.text.DateFormat.SHORT, locale).format(java.util.Date(millis))
}

fun meetingClock(frames: Long): String {
    val total = (if (frames > 0L) frames else 0L) / 16_000L
    val hours = total / 3600L
    val minutes = (total / 60L) % 60L
    val seconds = total % 60L
    return if (hours > 0L) String.format(Locale.ROOT, "%d:%02d:%02d", hours, minutes, seconds)
    else String.format(Locale.ROOT, "%d:%02d", minutes, seconds)
}
