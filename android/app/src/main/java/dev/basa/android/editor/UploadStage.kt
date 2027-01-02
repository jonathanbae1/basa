package dev.basa.android.editor

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.util.Base64
import java.util.concurrent.ConcurrentHashMap

/**
 * Files the editor sends in pieces, collected on disk. The web view can hand over bytes only as base64 text, so a large
 * file crosses the bridge as a series of small messages instead of one string that has to be parsed and decoded in memory.
 * All calls touch the disk and belong on an I/O thread; one stage receives its pieces one after another.
 */
internal class UploadStage(
    private val directory: File,
    private val limit: Long = MAX_ATTACHMENT_BYTES,
) {
    private val files = ConcurrentHashMap<String, File>()

    /** Starts an empty stage under `id`, the import the host counts while the pieces arrive. */
    fun begin(id: String) {
        if (!directory.isDirectory && !directory.mkdirs()) throw IOException("cannot create the upload folder")
        val file = File(directory, id)
        FileOutputStream(file).close()
        files[id] = file
    }

    /**
     * Appends one piece, whose base64 length is a multiple of four unless it is the last. A stage that would pass the
     * attachment limit is discarded.
     */
    fun append(id: String, encoded: String) {
        val file = files[id] ?: throw IOException("unknown upload")
        val bytes = Base64.getDecoder().decode(encoded)
        if (file.length() + bytes.size > limit) {
            discard(id)
            throw IOException("upload exceeds the attachment limit")
        }
        FileOutputStream(file, true).use { it.write(bytes) }
    }

    fun file(id: String): File? = files[id]

    fun discard(id: String) {
        files.remove(id)?.delete()
    }

    fun clear() {
        for (id in files.keys.toList()) discard(id)
    }
}
