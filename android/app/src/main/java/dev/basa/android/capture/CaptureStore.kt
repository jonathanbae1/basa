package dev.basa.android.capture

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

internal data class CaptureScan(
    val receipts: List<CaptureReceipt>,
    val unreadable: List<File>,
    val delivered: List<CaptureReceipt>,
)

/**
 * Durable local receipts under `captures/<id>/`. One writer serializes the whole record
 * file with a temp-file fsync and same-directory rename; slots rename the same way before
 * the record that names them is replaced.
 */
internal class CaptureStore(private val root: File) {
    private val lock = Any()

    fun exists(id: String): Boolean {
        if (!validCaptureId(id)) return false
        return recordFile(id).isFile
    }

    fun recordFile(id: String): File = File(captureDir(id), RECORD_NAME)

    fun slotFile(id: String, index: Int): File {
        require(index >= 0) { "Invalid slot" }
        return File(captureDir(id), "slot-$index.bin")
    }

    fun partFile(id: String, index: Int, token: Long): File {
        require(index >= 0) { "Invalid slot" }
        return File(captureDir(id), "slot-$index-$token.part")
    }

    fun listPartFiles(id: String, index: Int): List<File> {
        val dir = captureDir(id)
        return dir.listFiles()?.filter { it.isFile && it.name.startsWith("slot-$index-") && it.name.endsWith(".part") }.orEmpty()
    }

    private fun captureDir(id: String): File {
        require(validCaptureId(id)) { "Invalid capture id" }
        return File(root, id)
    }

    private fun ensureDir(dir: File) {
        if (!dir.isDirectory && !dir.mkdirs() && !dir.isDirectory) {
            throw IOException("Cannot create capture directory")
        }
    }

    fun createDraft(record: CaptureReceipt) {
        require(record.status == CaptureStatus.Draft) { "Not a draft" }
        synchronized(lock) {
            val existing = readRecordFile(recordFile(record.id))
            if (existing != null && existing.status != CaptureStatus.Draft) {
                throw IllegalStateException("Capture already frozen")
            }
            writeRecord(record)
        }
    }

    /** Draft updates stay drafts; a ready record may only return to draft for a missing parent. */
    fun writeDraft(record: CaptureReceipt) {
        require(record.status == CaptureStatus.Draft) { "Not a draft" }
        synchronized(lock) {
            val existing = readRecordFile(recordFile(record.id))
            if (existing != null) {
                if (existing.status == CaptureStatus.Delivered) {
                    throw IllegalStateException("Capture already delivered")
                }
                if (existing.status == CaptureStatus.Ready && record.problem != CaptureProblem.MissingParent) {
                    throw IllegalStateException("Ready capture cannot become a draft")
                }
            }
            writeRecord(record)
        }
    }

    fun freeze(record: CaptureReceipt) {
        require(record.status == CaptureStatus.Ready) { "Not ready" }
        require(record.vault != null) { "Missing vault" }
        require(record.title != null) { "Missing title" }
        require(record.nowMs != null) { "Missing timestamp" }
        require(record.problem == null) { "Ready capture has a problem" }
        require(record.text.contains('\u0000').not()) { "Invalid text" }
        require(!(record.text.isBlank() && record.parts.isEmpty())) { "Missing text" }
        require(record.parts.all { it.complete && it.problem == null }) { "Incomplete parts" }
        require(validShape(record)) { "Invalid capture" }
        synchronized(lock) {
            val existing = readRecordFile(recordFile(record.id))
            if (existing?.status == CaptureStatus.Delivered) {
                throw IllegalStateException("Capture already delivered")
            }
            if (existing?.status == CaptureStatus.Ready) {
                // Re-freezing a queued receipt keeps its identity and frozen fields.
                if (existing != record) throw IllegalStateException("Capture already ready")
            }
            for (part in record.parts) {
                if (!slotFile(record.id, part.index).isFile) throw IOException("Missing staged file")
            }
            writeRecord(record)
        }
    }

    /** ready -> delivered. Replaying an already delivered receipt returns its tombstone. */
    fun acknowledge(id: String): CaptureReceipt {
        synchronized(lock) {
            val directory = captureDir(id)
            val existing = readRecordFile(recordFile(id)) ?: throw IOException("Missing capture record")
            if (existing.status == CaptureStatus.Delivered) return existing
            if (existing.status != CaptureStatus.Ready) throw IllegalStateException("Capture is not ready")
            val delivered = existing.copy(status = CaptureStatus.Delivered)
            writeRecord(delivered)
            return delivered
        }
    }

    fun readReconciled(id: String): CaptureReceipt? {
        if (!validCaptureId(id)) return null
        synchronized(lock) {
            val directory = captureDir(id)
            val record = try {
                decodeRecord(recordFile(id).readText(Charsets.UTF_8), directory)
            } catch (_: JSONException) {
                return null
            } catch (_: IOException) {
                return null
            }
            if (!validShape(record)) return null
            if (!recordDirectorySafe(directory)) return null
            return when (record.status) {
                CaptureStatus.Draft -> reconcileDraft(record, directory)
                CaptureStatus.Ready -> if (validReady(record, directory)) record else null
                CaptureStatus.Delivered -> record
            }
        }
    }

    fun scan(keepPart: (File) -> Boolean = { false }): CaptureScan {
        synchronized(lock) {
            val receipts = ArrayList<CaptureReceipt>()
            val unreadable = ArrayList<File>()
            val delivered = ArrayList<CaptureReceipt>()
            val dirs = root.listFiles()?.filter { it.isDirectory }?.sortedBy { it.name }.orEmpty()
            for (dir in dirs) {
                if (!validCaptureId(dir.name)) continue
                if (!recordDirectorySafe(dir)) continue
                val recordFile = File(dir, RECORD_NAME)
                if (!recordFile.isFile) {
                    if (dir.listFiles()?.isNotEmpty() == true) unreadable.add(dir)
                    continue
                }
                val record = try {
                    decodeRecord(recordFile.readText(Charsets.UTF_8), dir)
                } catch (error: JSONException) {
                    unreadable.add(dir)
                    continue
                } catch (error: IOException) {
                    unreadable.add(dir)
                    continue
                }
                if (record.id != dir.name) {
                    unreadable.add(dir)
                    continue
                }
                if (!validShape(record)) {
                    unreadable.add(dir)
                    continue
                }
                when (record.status) {
                    CaptureStatus.Delivered -> delivered.add(record)
                    CaptureStatus.Draft -> {
                        dir.listFiles()?.forEach { file ->
                            if (file.isFile && file.name.endsWith(".part") && !keepPart(file)) file.delete()
                        }
                        receipts.add(reconcileDraft(record, dir))
                    }
                    CaptureStatus.Ready -> {
                        if (validReady(record, dir)) {
                            receipts.add(record)
                        } else {
                            unreadable.add(dir)
                        }
                    }
                }
            }
            receipts.sortWith(compareBy<CaptureReceipt>({ it.createdMs }, { it.id }))
            return CaptureScan(receipts, unreadable, delivered)
        }
    }

    /** Deletes a delivered record's staging. The record file goes last so a failure retries. */
    fun cleanup(id: String): Boolean {
        synchronized(lock) {
            val dir = captureDir(id)
            if (!dir.exists()) return true
            val files = dir.listFiles() ?: return false
            for (file in files) {
                if (file.name == RECORD_NAME) continue
                if (file.isDirectory) {
                    if (!file.deleteRecursively()) return false
                } else if (!file.delete()) {
                    return false
                }
            }
            val record = File(dir, RECORD_NAME)
            if (record.exists() && !record.delete()) return false
            return !dir.exists() || dir.delete()
        }
    }

    /** Explicit discard drops the record first so an interrupted delete is never reopened. */
    fun discard(id: String): Boolean {
        synchronized(lock) {
            val dir = captureDir(id)
            if (!dir.exists()) return true
            val record = File(dir, RECORD_NAME)
            var clean = true
            if (record.exists() && !record.delete()) clean = false
            val files = dir.listFiles() ?: return false
            for (file in files) {
                if (file.isDirectory) {
                    if (!file.deleteRecursively()) clean = false
                } else if (!file.delete()) {
                    clean = false
                }
            }
            if (dir.exists() && !dir.delete()) clean = false
            return clean
        }
    }

    private fun reconcileDraft(record: CaptureReceipt, dir: File): CaptureReceipt {
        val parts = record.parts.map { part ->
            val bin = File(dir, "slot-${part.index}.bin")
            val complete = bin.isFile && confined(bin, dir)
            if (complete) {
                part.copy(bytes = bin.length(), complete = true, problem = null)
            } else {
                val problem = when (part.problem) {
                    null, CaptureProblem.LostAccess, CaptureProblem.Unreadable,
                    CaptureProblem.Interrupted, CaptureProblem.StorageFailed,
                    CaptureProblem.DeliveryFailed, CaptureProblem.Unavailable -> CaptureProblem.Interrupted
                    else -> part.problem
                }
                part.copy(bytes = 0, complete = false, problem = problem)
            }
        }
        return record.copy(parts = parts)
    }

    private fun validReady(record: CaptureReceipt, dir: File): Boolean {
        val vault = record.vault
        val title = record.title
        val now = record.nowMs
        if (vault.isNullOrBlank() || title.isNullOrBlank()) return false
        if (now == null || !now.isFinite() || now <= 0.0) return false
        if (record.problem != null) return false
        if (record.parts.any { !it.complete || it.problem != null }) return false
        if (record.text.isBlank() && record.parts.isEmpty()) return false
        return record.parts.all { part ->
            val bin = File(dir, "slot-${part.index}.bin")
            bin.isFile && confined(bin, dir) && bin.length() == part.bytes
        }
    }

    private fun recordDirectorySafe(dir: File): Boolean {
        return try {
            val canonicalRoot = root.canonicalFile
            val canonicalDir = dir.canonicalFile
            canonicalDir.parentFile == canonicalRoot && validCaptureId(canonicalDir.name)
        } catch (_: IOException) {
            false
        }
    }

    private fun confined(file: File, dir: File): Boolean {
        return try {
            file.canonicalFile.parentFile == dir.canonicalFile
        } catch (_: IOException) {
            false
        }
    }

    private fun validShape(record: CaptureReceipt): Boolean {
        if (!validCaptureId(record.id)) return false
        if (record.text.contains('\u0000') || record.originalText.contains('\u0000')) return false
        if (record.parts.size > CAPTURE_MAX_PARTS) return false
        val seen = HashSet<Int>()
        for (part in record.parts) {
            if (part.index < 0 || part.index >= CAPTURE_MAX_PARTS) return false
            if (!seen.add(part.index)) return false
            if (part.displayName.isBlank() || part.displayName.length > 512) return false
            if (part.bytes < 0 || (part.totalBytes != null && part.totalBytes < 0)) return false
        }
        return true
    }

    private fun readRecordFile(file: File): CaptureReceipt? {
        if (!file.isFile) return null
        return try {
            val record = decodeRecord(file.readText(Charsets.UTF_8), file.parentFile)
            if (validShape(record) && record.id == file.parentFile?.name) record else null
        } catch (_: JSONException) {
            null
        } catch (_: IOException) {
            null
        }
    }

    private fun writeRecord(record: CaptureReceipt) {
        val dir = captureDir(record.id)
        ensureDir(dir)
        val bytes = encodeRecord(record).toString().toByteArray(Charsets.UTF_8)
        val temp = File(dir, "$RECORD_NAME.tmp")
        try {
            FileOutputStream(temp).use { out ->
                out.write(bytes)
                out.fd.sync()
            }
            Files.move(
                temp.toPath(),
                File(dir, RECORD_NAME).toPath(),
                StandardCopyOption.ATOMIC_MOVE,
                StandardCopyOption.REPLACE_EXISTING,
            )
        } catch (error: Throwable) {
            temp.delete()
            throw error
        }
    }

    private fun encodeRecord(record: CaptureReceipt): JSONObject {
        val json = JSONObject()
        json.put("version", VERSION)
        json.put("id", record.id)
        json.put("status", record.status.name.lowercase())
        json.put("incoming", record.incoming)
        json.put("task", record.task)
        json.put("originalText", record.originalText)
        json.put("text", record.text)
        json.put("parentId", record.parentId ?: JSONObject.NULL)
        json.put("vault", record.vault ?: JSONObject.NULL)
        json.put("title", record.title ?: JSONObject.NULL)
        json.put("nowMs", record.nowMs ?: JSONObject.NULL)
        json.put("createdMs", record.createdMs)
        json.put("problem", record.problem?.name ?: JSONObject.NULL)
        val parts = JSONArray()
        for (part in record.parts) {
            parts.put(
                JSONObject()
                    .put("index", part.index)
                    .put("displayName", part.displayName)
                    .put("bytes", part.bytes)
                    .put("totalBytes", part.totalBytes ?: JSONObject.NULL)
                    .put("complete", part.complete)
                    .put("problem", part.problem?.name ?: JSONObject.NULL),
            )
        }
        json.put("parts", parts)
        return json
    }

    private fun decodeRecord(text: String, directory: File?): CaptureReceipt {
        val json = JSONObject(text)
        if (json.optInt("version", -1) != VERSION) throw JSONException("Unknown capture version")
        val id = json.getString("id")
        if (!validCaptureId(id)) throw JSONException("Invalid capture id")
        val status = when (json.getString("status")) {
            "draft" -> CaptureStatus.Draft
            "ready" -> CaptureStatus.Ready
            "delivered" -> CaptureStatus.Delivered
            else -> throw JSONException("Invalid capture status")
        }
        val partsJson = json.getJSONArray("parts")
        if (partsJson.length() > CAPTURE_MAX_PARTS) throw JSONException("Too many parts")
        val parts = ArrayList<CapturePart>(partsJson.length())
        for (i in 0 until partsJson.length()) {
            val part = partsJson.getJSONObject(i)
            val problem = nullableEnum<CaptureProblem>(part, "problem")
            parts.add(
                CapturePart(
                    index = part.getInt("index"),
                    displayName = part.getString("displayName"),
                    bytes = part.getLong("bytes"),
                    totalBytes = if (part.isNull("totalBytes")) null else part.getLong("totalBytes"),
                    complete = part.getBoolean("complete"),
                    problem = problem,
                ),
            )
        }
        val record = CaptureReceipt(
            id = id,
            status = status,
            incoming = json.getBoolean("incoming"),
            task = json.getBoolean("task"),
            originalText = json.getString("originalText"),
            text = json.getString("text"),
            parentId = if (json.isNull("parentId")) null else json.getString("parentId"),
            vault = if (json.isNull("vault")) null else json.getString("vault"),
            title = if (json.isNull("title")) null else json.getString("title"),
            nowMs = if (json.isNull("nowMs")) null else json.getDouble("nowMs"),
            createdMs = json.getLong("createdMs"),
            parts = parts,
            problem = nullableEnum<CaptureProblem>(json, "problem"),
        )
        if (directory != null && record.id != directory.name) throw JSONException("Capture id mismatch")
        return record
    }

    private inline fun <reified T : Enum<T>> nullableEnum(json: JSONObject, key: String): T? {
        if (json.isNull(key)) return null
        val name = json.getString(key)
        return enumValues<T>().firstOrNull { it.name == name } ?: throw JSONException("Invalid $key")
    }

    private companion object {
        const val RECORD_NAME = "record.json"
        const val VERSION = 1
    }
}
