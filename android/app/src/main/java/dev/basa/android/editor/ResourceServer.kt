package dev.basa.android.editor

import android.content.Context
import android.webkit.MimeTypeMap
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import dev.basa.android.R
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileInputStream
import java.io.FileNotFoundException
import java.io.IOException
import java.io.InputStream
import java.io.SequenceInputStream
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.nio.charset.StandardCharsets
import java.nio.file.Files
import java.security.SecureRandom
import java.util.Base64
import java.util.Collections
import java.util.concurrent.ConcurrentHashMap
import uniffi.basa_ffi.legacyTempMarker

internal const val EDITOR_HOST = "editor.basa.invalid"
internal const val PREVIEW_HOST = "preview.basa.invalid"
internal const val FILES_HOST = "files.basa.invalid"
internal const val EMBED_HOST = "embed.basa.invalid"
internal const val EDITOR_ORIGIN = "https://$EDITOR_HOST"

internal const val EDITOR_CSP = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; " +
    "style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; " +
    "media-src 'self' blob: https://files.basa.invalid; frame-src https://embed.basa.invalid; " +
    "font-src 'self' data:; connect-src 'self' https://files.basa.invalid; " +
    "object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"

internal const val PREVIEW_CSP = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; " +
    "style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; media-src 'self' blob:; " +
    "font-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; " +
    "form-action 'none'; frame-ancestors 'none'"

private const val PICK_SEGMENT = ".pick"
private const val EMBED_HEIGHT_REPORTER = """

<script>(function () {
  // the viewer of an .html file shows the page as the top document: nobody is above it to tell
  if (window.parent === window) return;
  var last = -1;
  function report() {
    var height = Math.ceil(document.documentElement.getBoundingClientRect().height);
    if (!Number.isFinite(height) || height < 0) return;
    height = Math.min(height, 10000);
    if (height !== last) { last = height; parent.postMessage({type: 'embed-height', height: height}, '*'); }
  }
  new ResizeObserver(report).observe(document.documentElement);
  addEventListener('load', report);
  report();
})();</script>
"""

internal typealias MimeLookup = (String) -> String?

internal val MIME_OVERRIDES: Map<String, String> = mapOf(
    "html" to "text/html",
    "htm" to "text/html",
    "js" to "text/javascript",
    "mjs" to "text/javascript",
    "css" to "text/css",
    "json" to "application/json",
    "map" to "application/json",
    "wasm" to "application/wasm",
    "svg" to "image/svg+xml",
    "m4a" to "audio/mp4",
    "mp3" to "audio/mpeg",
    "wav" to "audio/wav",
    "mp4" to "video/mp4",
    "png" to "image/png",
    "jpg" to "image/jpeg",
    "jpeg" to "image/jpeg",
    "gif" to "image/gif",
    "webp" to "image/webp",
    "woff2" to "font/woff2",
    "woff" to "font/woff",
    "md" to "text/markdown",
    "markdown" to "text/markdown",
    "zip" to "application/zip",
    "txt" to "text/plain",
)

internal fun mimeForName(name: String, lookup: MimeLookup): String {
    val ext = name.substringAfterLast('.', "").lowercase()
    MIME_OVERRIDES[ext]?.let { return it }
    if (ext.isNotEmpty()) lookup(ext)?.let { return it }
    return "application/octet-stream"
}

internal fun encodingForMime(mime: String): String? {
    val base = mime.substringBefore(';').trim().lowercase()
    return when {
        base.startsWith("text/") -> "utf-8"
        base == "application/json" || base == "application/xml" || base == "image/svg+xml" -> "utf-8"
        else -> null
    }
}

internal fun androidMimeType(ext: String): String? {
    if (ext.isEmpty()) return null
    return MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext.lowercase())
}

private val secureRandom = SecureRandom()

internal fun randomToken(bytes: Int = 16): String {
    val data = ByteArray(bytes)
    secureRandom.nextBytes(data)
    return Base64.getUrlEncoder().withoutPadding().encodeToString(data)
}

private const val HEX_DIGITS = "0123456789ABCDEF"

internal fun encodePathSegment(value: String): String {
    val bytes = value.toByteArray(StandardCharsets.UTF_8)
    val out = StringBuilder(bytes.size)
    for (byte in bytes) {
        val valueInt = byte.toInt() and 0xFF
        val ch = valueInt.toChar()
        if (ch in 'A'..'Z' || ch in 'a'..'z' || ch in '0'..'9' || ch == '-' || ch == '_' || ch == '.' || ch == '~') {
            out.append(ch)
        } else {
            out.append('%')
            out.append(HEX_DIGITS[valueInt shr 4])
            out.append(HEX_DIGITS[valueInt and 0x0F])
        }
    }
    return out.toString()
}

/** The confinement rules for vault files shared by the resource server and the native file API. */
internal object VaultPaths {
    @Volatile
    private var marker: String? = null

    /** Reads the legacy temporary-file marker lazily; only ever called off the main thread. */
    fun tempMarker(): String = marker ?: synchronized(this) {
        marker ?: legacyTempMarker().also { marker = it }
    }
}

private fun hexValue(c: Char): Int = when (c) {
    in '0'..'9' -> c - '0'
    in 'a'..'f' -> c - 'a' + 10
    in 'A'..'F' -> c - 'A' + 10
    else -> -1
}

/**
 * Decodes one percent-encoded path segment once, preserving a literal `+`. Returns null for a malformed escape or
 * bytes that are not valid UTF-8.
 */
internal fun decodeEncodedSegment(encoded: String): String? {
    val bytes = ByteArrayOutputStream(encoded.length)
    var i = 0
    while (i < encoded.length) {
        val c = encoded[i]
        if (c == '%') {
            if (i + 2 >= encoded.length) return null
            val high = hexValue(encoded[i + 1])
            val low = hexValue(encoded[i + 2])
            if (high < 0 || low < 0) return null
            bytes.write((high shl 4) or low)
            i += 3
        } else {
            val codePoint: Int
            if (Character.isHighSurrogate(c)) {
                if (i + 1 >= encoded.length || !Character.isLowSurrogate(encoded[i + 1])) return null
                codePoint = Character.toCodePoint(c, encoded[i + 1])
                i += 2
            } else if (Character.isLowSurrogate(c)) {
                return null
            } else {
                codePoint = c.code
                i += 1
            }
            bytes.write(String(Character.toChars(codePoint)).toByteArray(StandardCharsets.UTF_8))
        }
    }
    val decoder = StandardCharsets.UTF_8.newDecoder()
        .onMalformedInput(CodingErrorAction.REPORT)
        .onUnmappableCharacter(CodingErrorAction.REPORT)
    return try {
        decoder.decode(ByteBuffer.wrap(bytes.toByteArray())).toString()
    } catch (_: CharacterCodingException) {
        null
    }
}

/** Decodes a whole link once, keeping separators; returns null for malformed escapes or invalid UTF-8. */
internal fun percentDecode(raw: String): String? {
    val bytes = ByteArrayOutputStream(raw.length)
    var i = 0
    while (i < raw.length) {
        val c = raw[i]
        if (c == '%') {
            if (i + 2 >= raw.length) return null
            val high = hexValue(raw[i + 1])
            val low = hexValue(raw[i + 2])
            if (high < 0 || low < 0) return null
            bytes.write((high shl 4) or low)
            i += 3
        } else {
            val codePoint: Int
            if (Character.isHighSurrogate(c)) {
                if (i + 1 >= raw.length || !Character.isLowSurrogate(raw[i + 1])) return null
                codePoint = Character.toCodePoint(c, raw[i + 1])
                i += 2
            } else if (Character.isLowSurrogate(c)) {
                return null
            } else {
                codePoint = c.code
                i += 1
            }
            bytes.write(String(Character.toChars(codePoint)).toByteArray(StandardCharsets.UTF_8))
        }
    }
    val decoder = StandardCharsets.UTF_8.newDecoder()
        .onMalformedInput(CodingErrorAction.REPORT)
        .onUnmappableCharacter(CodingErrorAction.REPORT)
    return try {
        decoder.decode(ByteBuffer.wrap(bytes.toByteArray())).toString()
    } catch (_: CharacterCodingException) {
        null
    }
}

private fun validSegment(segment: String): Boolean {
    if (segment.isEmpty() || segment == "." || segment == ".." || segment.startsWith(".")) return false
    for (c in segment) {
        if (c == '/' || c == '\\' || c == ':' || c == '\u0000' || c.code < 0x20 || c.code == 0x7F) return false
    }
    return true
}

/** Whether a vault-relative path names a note, canvas, hidden/own file or an interrupted-write temp file. */
internal fun vaultInternal(relative: String, tempMarker: String): Boolean {
    val parts = relative.split('/').filter { it.isNotEmpty() }
    if (parts.isEmpty()) return false
    if (parts.any { it.startsWith(".") }) return true
    val name = parts.last().lowercase()
    if (name.endsWith(".md") || name.endsWith(".markdown") || name.endsWith(".canvas")) return true
    return tempMarker.isNotEmpty() && parts.last().contains(tempMarker)
}

/** Splits an already-decoded vault-relative path into safe segments, or null when it is not a plain attachment. */
internal fun plainSegments(path: String): List<String>? {
    if (path.isEmpty() || path.startsWith('/')) return null
    val parts = path.split('/')
    if (parts.any { !validSegment(it) }) return null
    return parts
}

internal fun decodeEncodedSegments(encoded: List<String>, tempMarker: String): List<String>? {
    if (encoded.isEmpty()) return null
    val out = ArrayList<String>(encoded.size)
    for (segment in encoded) {
        val decoded = decodeEncodedSegment(segment) ?: return null
        if (!validSegment(decoded)) return null
        out.add(decoded)
    }
    if (vaultInternal(out.joinToString("/"), tempMarker)) return null
    return out
}

internal sealed interface Confined {
    data class Found(val file: File, val relative: String) : Confined
    data class Missing(val relative: String) : Confined
    data class Forbidden(val relative: String?) : Confined
}

/**
 * Resolves [segments] below [root], refusing dot files, internal files, symbolic links and anything that leaves the
 * canonical root. Absent paths are [Confined.Missing]; policy refusals are [Confined.Forbidden].
 */
internal fun confine(root: File, segments: List<String>, tempMarker: String): Confined {
    if (segments.isEmpty()) return Confined.Forbidden(null)
    val requested = segments.joinToString("/")
    if (vaultInternal(requested, tempMarker)) return Confined.Forbidden(requested)
    val canonicalRoot = try {
        root.canonicalFile
    } catch (_: IOException) {
        return Confined.Forbidden(requested)
    }
    var current = canonicalRoot
    for ((index, segment) in segments.withIndex()) {
        val child = File(current, segment)
        val path = child.toPath()
        if (Files.isSymbolicLink(path)) return Confined.Forbidden(requested)
        if (!Files.exists(path)) return Confined.Missing(requested)
        if (index < segments.size - 1) {
            if (!Files.isDirectory(path)) return Confined.Missing(requested)
        }
        current = child
    }
    val canonical = try {
        current.canonicalFile
    } catch (_: IOException) {
        return Confined.Forbidden(requested)
    }
    val prefix = canonicalRoot.path + File.separator
    if (!canonical.path.startsWith(prefix)) return Confined.Forbidden(requested)
    val resolved = canonical.path.removePrefix(prefix).replace(File.separatorChar, '/')
    if (vaultInternal(resolved, tempMarker)) return Confined.Forbidden(requested)
    val path = canonical.toPath()
    if (!Files.isRegularFile(path) || !Files.isReadable(path)) return Confined.Forbidden(requested)
    return Confined.Found(canonical, resolved)
}

/** Resolves a directory below [root] with the same rules as [confine]; an empty [segments] is the root itself. */
internal fun confineFolder(root: File, segments: List<String>, tempMarker: String): Confined {
    val canonicalRoot = try {
        root.canonicalFile
    } catch (_: IOException) {
        return Confined.Forbidden(null)
    }
    if (segments.isEmpty()) {
        if (!Files.exists(canonicalRoot.toPath()) || !Files.isDirectory(canonicalRoot.toPath())) {
            return Confined.Missing("")
        }
        if (!Files.isReadable(canonicalRoot.toPath())) return Confined.Forbidden("")
        return Confined.Found(canonicalRoot, "")
    }
    val requested = segments.joinToString("/")
    if (vaultInternal(requested, tempMarker)) return Confined.Forbidden(requested)
    var current = canonicalRoot
    for (segment in segments) {
        val child = File(current, segment)
        val path = child.toPath()
        if (Files.isSymbolicLink(path)) return Confined.Forbidden(requested)
        if (!Files.exists(path)) return Confined.Missing(requested)
        if (!Files.isDirectory(path)) return Confined.Forbidden(requested)
        current = child
    }
    val canonical = try {
        current.canonicalFile
    } catch (_: IOException) {
        return Confined.Forbidden(requested)
    }
    val prefix = canonicalRoot.path + File.separator
    if (!canonical.path.startsWith(prefix)) return Confined.Forbidden(requested)
    val resolved = canonical.path.removePrefix(prefix).replace(File.separatorChar, '/')
    if (vaultInternal(resolved, tempMarker)) return Confined.Forbidden(requested)
    if (!Files.isReadable(canonical.toPath())) return Confined.Forbidden(requested)
    return Confined.Found(canonical, resolved)
}

private val EMBED_ID = Regex("^[A-Za-z0-9_-][A-Za-z0-9_.-]{0,127}$")
private val PICK_TOKEN = Regex("^[A-Za-z0-9_-]{16,64}$")
private val DENIED_DESTINATIONS = setOf("document", "iframe", "frame", "embed", "object", "fencedframe")

internal fun isValidEmbedId(id: String): Boolean = EMBED_ID.matches(id)

internal data class ResourceRequest(
    val scheme: String,
    val host: String,
    val encodedPath: String,
    val method: String,
    val forMainFrame: Boolean = false,
    val headers: Map<String, String> = emptyMap(),
)

internal fun WebResourceRequest.toResourceRequest(): ResourceRequest {
    val uri = url
    return ResourceRequest(
        scheme = uri.scheme?.lowercase().orEmpty(),
        host = uri.host?.lowercase().orEmpty(),
        encodedPath = uri.encodedPath ?: uri.path.orEmpty(),
        method = method?.uppercase() ?: "GET",
        forMainFrame = isForMainFrame,
        headers = requestHeaders.orEmpty(),
    )
}

internal class ServedResource(
    val status: Int,
    val reason: String,
    val mimeType: String,
    val encoding: String?,
    val headers: Map<String, String>,
    val stream: InputStream,
    /** A safe but absent vault path that a native caller may download and then ask again. */
    val missingDownload: String? = null,
) {
    fun toWebResourceResponse(): WebResourceResponse {
        val range = if (status == 206) parseContentRange(headers["Content-Range"]) else null
        val body = if (range != null) {
            val length = headers["Content-Length"]?.toLongOrNull() ?: range.length
            WebViewRangeStream(stream, before = range.start, rangeLength = length, totalSize = range.total)
        } else {
            stream
        }
        return WebResourceResponse(mimeType, encoding, status, reason, headers, body)
    }
}

internal data class ContentRange(val start: Long, val end: Long, val total: Long) {
    val length: Long get() = end - start + 1L
}

internal fun parseContentRange(value: String?): ContentRange? {
    val match = Regex("""^bytes (\d+)-(\d+)/(\d+)$""").matchEntire(value ?: return null) ?: return null
    val start = match.groupValues[1].toLongOrNull() ?: return null
    val end = match.groupValues[2].toLongOrNull() ?: return null
    val total = match.groupValues[3].toLongOrNull() ?: return null
    if (start < 0 || end < start || total < end + 1L) return null
    return ContentRange(start, end, total)
}

/**
 * WebView applies a range request's start offset a second time to a `shouldInterceptRequest` response, skipping
 * that many bytes of the returned stream even when the server already answered from the requested offset. This
 * wrapper reports the skipped prefix as virtual bytes so WebView's skip leaves the real range stream untouched; a
 * reader that never skips still starts at the range's first byte.
 */
internal class WebViewRangeStream(
    private val source: InputStream,
    private var before: Long,
    private var rangeLength: Long,
    private val totalSize: Long,
) : InputStream() {
    override fun read(): Int {
        if (rangeLength <= 0L) return -1
        val value = source.read()
        if (value < 0) {
            rangeLength = 0L
            return -1
        }
        rangeLength -= 1L
        return value
    }

    override fun read(b: ByteArray, off: Int, len: Int): Int {
        if (len == 0) return 0
        if (rangeLength <= 0L) return -1
        val read = source.read(b, off, minOf(len.toLong(), rangeLength).toInt())
        if (read < 0) {
            rangeLength = 0L
            return -1
        }
        rangeLength -= read.toLong()
        return read
    }

    override fun skip(n: Long): Long {
        if (n <= 0L) return 0L
        var left = n
        var skipped = 0L
        if (before > 0L) {
            val virtual = minOf(left, before)
            before -= virtual
            left -= virtual
            skipped += virtual
        }
        if (left > 0L && rangeLength > 0L) {
            val actual = minOf(left, rangeLength)
            val skippedSource = source.skip(actual)
            if (skippedSource > 0L) {
                rangeLength -= skippedSource
                skipped += skippedSource
            }
        }
        return skipped
    }

    override fun available(): Int = minOf(Int.MAX_VALUE.toLong(), maxOf(totalSize, before + rangeLength)).toInt()

    override fun close() {
        source.close()
    }
}

private fun emptyStream(): InputStream = ByteArrayInputStream(ByteArray(0))

internal class DeleteOnCloseInputStream(
    private val source: InputStream,
    private val file: File,
) : InputStream() {
    private var closed = false

    override fun read(): Int = source.read()

    override fun read(b: ByteArray, off: Int, len: Int): Int = source.read(b, off, len)

    override fun skip(n: Long): Long = source.skip(n)

    override fun available(): Int = source.available()

    override fun close() {
        if (closed) return
        closed = true
        try {
            source.close()
        } finally {
            file.delete()
        }
    }
}

internal class BoundedInputStream(
    private val source: InputStream,
    private var remaining: Long,
) : InputStream() {
    override fun read(): Int {
        if (remaining <= 0L) return -1
        val value = source.read()
        if (value < 0) {
            remaining = 0L
            return -1
        }
        remaining -= 1L
        return value
    }

    override fun read(b: ByteArray, off: Int, len: Int): Int {
        if (len == 0) return 0
        if (remaining <= 0L) return -1
        val chunk = minOf(len.toLong(), remaining).toInt()
        val read = source.read(b, off, chunk)
        if (read < 0) {
            remaining = 0L
            return -1
        }
        remaining -= read.toLong()
        return read
    }

    override fun skip(n: Long): Long {
        if (n <= 0L || remaining <= 0L) return 0L
        val want = minOf(n, remaining)
        var skipped = 0L
        while (skipped < want) {
            val step = source.skip(want - skipped)
            if (step <= 0L) break
            skipped += step
        }
        remaining -= skipped
        return skipped
    }

    override fun available(): Int = minOf(source.available().toLong(), remaining).toInt().coerceAtLeast(0)

    override fun close() = source.close()
}

private class PickEntry(val file: File, val name: String, val mimeType: String, val expiresAt: Long)

/**
 * The private in-app origins over which the editor reads vault attachments and sandboxed HTML embeds. Every
 * request is resolved against an immutable snapshot of the vault root and validated before touching the disk.
 */
internal class ResourceServer(
    private val root: File?,
    val filesToken: String,
    val embedToken: String,
    private val tempMarker: () -> String = { VaultPaths.tempMarker() },
    private val mimeLookup: MimeLookup = { null },
    private val embedsOnly: Boolean = false,
    private val now: () -> Long = System::currentTimeMillis,
) {
    val filesBase: String = "https://$FILES_HOST/$filesToken/"
    val embedBase: String = "https://$EMBED_HOST/$embedToken/"

    private val embedsLock = Any()
    private val contentEmbeds = HashMap<String, String>()
    private val folderEmbeds = HashMap<String, String>()
    private val picks = ConcurrentHashMap<String, PickEntry>()

    fun serve(request: ResourceRequest): ServedResource {
        if (request.method != "GET" && request.method != "HEAD") {
            return plain(405, "Method Not Allowed", headers = baseErrorHeaders(request.host))
        }
        if (request.scheme != "https") return plain(404, "Not Found", headers = baseErrorHeaders(request.host))
        return when (request.host) {
            FILES_HOST -> if (embedsOnly) plain(404, "Not Found", filesPlainHeaders()) else serveFiles(request)
            EMBED_HOST -> serveEmbed(request)
            else -> plain(404, "Not Found", headers = baseErrorHeaders(request.host))
        }
    }

    fun registerEmbedContent(id: String, html: String): Boolean {
        if (!isValidEmbedId(id)) return false
        synchronized(embedsLock) {
            contentEmbeds[id]?.let { return it == html }
            if (folderEmbeds.containsKey(id)) return false
            contentEmbeds[id] = html
        }
        return true
    }

    fun registerEmbedFolder(id: String, folder: String): Boolean {
        if (!isValidEmbedId(id)) return false
        val normalized = normalizeFolder(folder) ?: return false
        val rootDir = root ?: return false
        val marker = tempMarker()
        val segments = if (normalized.isEmpty()) emptyList() else normalized.split('/')
        val outcome = confineFolder(rootDir, segments, marker)
        if (outcome !is Confined.Found) return false
        synchronized(embedsLock) {
            folderEmbeds[id]?.let { return it == normalized }
            if (contentEmbeds.containsKey(id)) return false
            folderEmbeds[id] = normalized
        }
        return true
    }

    fun allowsFrame(encodedPath: String): Boolean {
        val prefix = "/$embedToken/"
        if (!encodedPath.startsWith(prefix)) return false
        val rest = encodedPath.substring(prefix.length)
        if (rest.isEmpty()) return false
        val parts = rest.split('/')
        val id = decodeEncodedSegment(parts[0]) ?: return false
        if (!isValidEmbedId(id)) return false
        if (parts.size == 1) {
            return synchronized(embedsLock) { contentEmbeds.containsKey(id) }
        }
        var last = ""
        for (raw in parts.drop(1)) {
            val decoded = decodeEncodedSegment(raw) ?: return false
            if (!validSegment(decoded)) return false
            last = decoded
        }
        val lower = last.lowercase()
        if (lower.endsWith(".md") || lower.endsWith(".markdown") || lower.endsWith(".canvas")) return false
        return synchronized(embedsLock) { folderEmbeds.containsKey(id) }
    }

    fun clearEmbeds() {
        synchronized(embedsLock) {
            contentEmbeds.clear()
            folderEmbeds.clear()
        }
    }

    /** The address under which the editor reads the vault file at `relative`, streamed by [serve]. */
    fun fileUrl(relative: String): String = filesBase + relative.split('/').joinToString("/", transform = ::encodePathSegment)

    fun registerPick(file: File, name: String, mimeType: String, ttlMs: Long = 60_000L): String? {
        prunePicks()
        if (!file.isFile || !file.canRead()) return null
        val token = randomToken()
        picks[token] = PickEntry(file, name.ifEmpty { "file" }, mimeType.ifEmpty { "application/octet-stream" }, now() + ttlMs)
        return "$filesBase$PICK_SEGMENT/$token/${encodePathSegment(name.ifEmpty { "file" })}"
    }

    fun clearPicks() {
        val entries = picks.values.toList()
        picks.clear()
        for (entry in entries) {
            entry.file.delete()
        }
    }

    private fun prunePicks() {
        val current = now()
        for ((token, entry) in picks.entries.toList()) {
            if (entry.expiresAt <= current && picks.remove(token, entry)) {
                entry.file.delete()
            }
        }
    }

    private fun baseErrorHeaders(host: String): Map<String, String> =
        if (host == FILES_HOST) filesHeaders() else embedHeaders(null)

    private fun filesPlainHeaders(): Map<String, String> = filesHeaders()

    private fun filesHeaders(): Map<String, String> = mapOf(
        "Access-Control-Allow-Origin" to EDITOR_ORIGIN,
        "Vary" to "Origin",
        "Access-Control-Expose-Headers" to "Content-Range, Accept-Ranges",
        "X-Content-Type-Options" to "nosniff",
        "Cache-Control" to "no-store",
        "Content-Security-Policy" to "default-src 'none'; sandbox; frame-ancestors 'none'",
        "Referrer-Policy" to "no-referrer",
    )

    private fun embedHeaders(folderPrefix: String?): Map<String, String> = mapOf(
        "Content-Security-Policy" to embedPolicy(folderPrefix),
        "Cache-Control" to "no-store",
        "X-Content-Type-Options" to "nosniff",
        "Referrer-Policy" to "no-referrer",
    )

    private fun serveFiles(request: ResourceRequest): ServedResource {
        val prefix = "/$filesToken/"
        if (!request.encodedPath.startsWith(prefix)) return plain(404, "Not Found", filesHeaders())
        if (refusesFileRequest(request)) return plain(403, "Forbidden", filesHeaders())
        val marker = tempMarker()
        val remainder = request.encodedPath.substring(prefix.length)
        if (remainder == PICK_SEGMENT || remainder.startsWith("$PICK_SEGMENT/")) {
            return servePick(request, remainder)
        }
        val rawParts = if (remainder.isEmpty()) emptyList() else remainder.split('/')
        val segments = decodeEncodedSegments(rawParts, marker) ?: return plain(403, "Forbidden", filesHeaders())
        val rootDir = root ?: return plain(404, "Not Found", filesHeaders())
        return when (val outcome = confine(rootDir, segments, marker)) {
            is Confined.Forbidden -> plain(403, "Forbidden", filesHeaders())
            // A HEAD only asks for headers, so it never starts an on-demand download of the whole file.
            is Confined.Missing -> plain(404, "Not Found", filesHeaders(), missingDownload = outcome.relative.takeIf { request.method == "GET" })
            is Confined.Found -> serveFile(outcome.file, request, null, filesHeaders(), null)
        }
    }

    private fun servePick(request: ResourceRequest, remainder: String): ServedResource {
        val parts = remainder.split('/')
        // `.pick/<token>` or `.pick/<token>/<name>`
        if (parts.size < 2 || parts.size > 3 || parts[0] != PICK_SEGMENT) {
            return plain(404, "Not Found", filesHeaders())
        }
        val token = parts[1]
        if (!PICK_TOKEN.matches(token)) return plain(404, "Not Found", filesHeaders())
        val entry = picks[token] ?: return plain(404, "Not Found", filesHeaders())
        if (entry.expiresAt <= now()) {
            picks.remove(token, entry)
            entry.file.delete()
            return plain(404, "Not Found", filesHeaders())
        }
        if (!entry.file.isFile || !entry.file.canRead()) {
            picks.remove(token, entry)
            entry.file.delete()
            return plain(404, "Not Found", filesHeaders())
        }
        if (request.method == "HEAD") {
            return serveFile(entry.file, request, entry.mimeType, filesHeaders(), null)
        }
        // One-shot: a GET consumes the grant and deletes the staged copy when its stream closes.
        if (!picks.remove(token, entry)) return plain(404, "Not Found", filesHeaders())
        return serveFile(entry.file, request, entry.mimeType, filesHeaders(), entry.file)
    }

    private fun serveEmbed(request: ResourceRequest): ServedResource {
        val prefix = "/$embedToken/"
        if (!request.encodedPath.startsWith(prefix)) return embedNotFound()
        val remainder = request.encodedPath.substring(prefix.length)
        if (remainder.isEmpty()) return embedNotFound()
        val rawParts = remainder.split('/')
        val id = decodeEncodedSegment(rawParts[0]) ?: return embedNotFound()
        if (!isValidEmbedId(id)) return embedNotFound()
        val marker = tempMarker()
        if (rawParts.size == 1) {
            val html = synchronized(embedsLock) { contentEmbeds[id] } ?: return embedNotFound()
            val cleaned = if (html.startsWith("\uFEFF")) html.substring(1) else html
            val bytes = cleaned.toByteArray(StandardCharsets.UTF_8)
            return embedDocument(ByteArrayInputStream(bytes), bytes.size.toLong(), request, embedHeaders(null))
        }
        val relativeRaw = rawParts.drop(1)
        val relative = decodeEncodedSegments(relativeRaw, marker) ?: return embedNotFound()
        val folder = synchronized(embedsLock) { folderEmbeds[id] } ?: return embedNotFound()
        val rootDir = root ?: return embedNotFound()
        val folderSegments = if (folder.isEmpty()) emptyList() else folder.split('/')
        val folderOutcome = confineFolder(rootDir, folderSegments, marker)
        if (folderOutcome !is Confined.Found) return embedNotFound()
        val requestedRelative = if (folder.isEmpty()) relative.joinToString("/") else folder + "/" + relative.joinToString("/")
        if (vaultInternal(requestedRelative, marker)) return embedNotFound()
        return when (val outcome = confine(folderOutcome.file, relative, marker)) {
            is Confined.Forbidden -> embedNotFound()
            is Confined.Missing -> embedNotFound()
            is Confined.Found -> {
                if (vaultInternal(outcome.relative, marker)) return embedNotFound()
                val headers = embedHeaders("$embedBase$id/")
                val ext = outcome.file.name.substringAfterLast('.', "").lowercase()
                if (ext == "html" || ext == "htm") return embedHtmlFile(outcome.file, request, headers)
                serveFile(outcome.file, request, null, headers, null)
            }
        }
    }

    private fun embedNotFound(): ServedResource = plain(404, "Not Found", embedHeaders(null))

    /** Streams an HTML file inside the embed wrapper; the file is never held in memory, whatever its size. */
    private fun embedHtmlFile(file: File, request: ResourceRequest, headers: Map<String, String>): ServedResource {
        val handle = try {
            FileInputStream(file)
        } catch (_: FileNotFoundException) {
            return embedNotFound()
        }
        return try {
            val channel = handle.channel
            val head = ByteBuffer.allocate(3)
            while (head.hasRemaining() && channel.read(head, head.position().toLong()) > 0) Unit
            val hasBom = head.position() == 3 && head[0] == 0xEF.toByte() && head[1] == 0xBB.toByte() && head[2] == 0xBF.toByte()
            val skip = if (hasBom) 3L else 0L
            channel.position(skip)
            val length = channel.size() - skip
            embedDocument(BoundedInputStream(handle, length), length, request, headers)
        } catch (_: IOException) {
            closeQuietly(handle)
            plain(500, "Internal Server Error", embedHeaders(null))
        }
    }

    private fun embedDocument(
        content: InputStream,
        contentLength: Long,
        request: ResourceRequest,
        headers: Map<String, String>,
    ): ServedResource {
        val doctype = "<!doctype html>\n".toByteArray(StandardCharsets.UTF_8)
        val reporter = EMBED_HEIGHT_REPORTER.toByteArray(StandardCharsets.UTF_8)
        val out = headers.toMutableMap()
        out["Content-Length"] = (doctype.size + contentLength + reporter.size).toString()
        val stream = if (request.method == "HEAD") {
            closeQuietly(content)
            emptyStream()
        } else {
            SequenceInputStream(Collections.enumeration(listOf(ByteArrayInputStream(doctype), content, ByteArrayInputStream(reporter))))
        }
        return ServedResource(200, "OK", "text/html", "utf-8", out, stream)
    }

    private fun serveFile(
        file: File,
        request: ResourceRequest,
        mimeOverride: String?,
        headers: Map<String, String>,
        deleteOnClose: File?,
    ): ServedResource {
        val mime = mimeOverride ?: mimeForName(file.name, mimeLookup)
        val encoding = encodingForMime(mime)
        val out = headers.toMutableMap()
        out["Accept-Ranges"] = "bytes"
        val handle = try {
            FileInputStream(file)
        } catch (_: FileNotFoundException) {
            deleteOnClose?.delete()
            return plain(404, "Not Found", headers)
        } catch (_: IOException) {
            return plain(500, "Internal Server Error", headers)
        }
        val size = try {
            handle.channel.size()
        } catch (_: IOException) {
            closeQuietly(handle)
            deleteOnClose?.delete()
            return plain(500, "Internal Server Error", headers)
        }
        when (val range = parseRange(header(request, "Range"), size)) {
            ByteRange.Unsatisfiable -> {
                closeQuietly(handle)
                deleteOnClose?.delete()
                val message = "Range Not Satisfiable".toByteArray(StandardCharsets.UTF_8)
                out["Content-Range"] = "bytes */$size"
                out["Content-Length"] = message.size.toString()
                return ServedResource(
                    416,
                    "Range Not Satisfiable",
                    "text/plain",
                    "utf-8",
                    out,
                    java.io.ByteArrayInputStream(message),
                )
            }
            ByteRange.Full -> {
                out["Content-Length"] = size.toString()
                val stream = if (request.method == "HEAD") {
                    closeQuietly(handle)
                    deleteOnClose?.delete()
                    emptyStream()
                } else {
                    wrapClose(handle, deleteOnClose)
                }
                return ServedResource(200, "OK", mime, encoding, out, stream)
            }
            is ByteRange.Part -> {
                val length = range.end - range.start + 1L
                try {
                    handle.channel.position(range.start)
                } catch (_: IOException) {
                    closeQuietly(handle)
                    deleteOnClose?.delete()
                    return plain(500, "Internal Server Error", headers)
                }
                out["Content-Range"] = "bytes ${range.start}-${range.end}/$size"
                out["Content-Length"] = length.toString()
                val stream = if (request.method == "HEAD") {
                    closeQuietly(handle)
                    deleteOnClose?.delete()
                    emptyStream()
                } else {
                    BoundedInputStream(wrapClose(handle, deleteOnClose), length)
                }
                return ServedResource(206, "Partial Content", mime, encoding, out, stream)
            }
        }
    }

    private fun wrapClose(source: InputStream, deleteOnClose: File?): InputStream =
        if (deleteOnClose != null) DeleteOnCloseInputStream(source, deleteOnClose) else source

    private fun plain(
        status: Int,
        reason: String,
        headers: Map<String, String>,
        missingDownload: String? = null,
    ): ServedResource {
        val out = headers.toMutableMap()
        out["Content-Length"] = "0"
        out["X-Content-Type-Options"] = "nosniff"
        return ServedResource(status, reason, "text/plain", "utf-8", out, emptyStream(), missingDownload)
    }

    private fun normalizeFolder(folder: String): String? {
        if (folder.isEmpty()) return ""
        if (folder.startsWith('/')) return null
        val parts = folder.split('/')
        if (parts.any { !validSegment(it) }) return null
        val joined = parts.joinToString("/")
        if (vaultInternal(joined, tempMarker())) return null
        return joined
    }
}

private fun header(request: ResourceRequest, name: String): String? =
    request.headers.entries.firstOrNull { it.key.equals(name, ignoreCase = true) }?.value

internal fun refusesFileRequest(request: ResourceRequest): Boolean {
    if (request.forMainFrame) return true
    val origin = header(request, "Origin")?.trim()?.lowercase()
    if (origin != null && origin.isNotEmpty()) {
        if (origin == "null" || origin != EDITOR_ORIGIN) return true
    }
    val referer = header(request, "Referer")?.trim()?.lowercase()
    if (!referer.isNullOrEmpty()) {
        if (!(referer == EDITOR_ORIGIN || referer.startsWith("$EDITOR_ORIGIN/"))) return true
    }
    val destination = header(request, "Sec-Fetch-Dest")?.trim()?.lowercase()
    if (destination != null && destination in DENIED_DESTINATIONS) return true
    val mode = header(request, "Sec-Fetch-Mode")?.trim()?.lowercase()
    if (mode == "navigate") return true
    return false
}

internal fun embedPolicy(folderPrefix: String? = null): String {
    val scripts = if (folderPrefix != null) "'unsafe-inline' $folderPrefix" else "'unsafe-inline'"
    val styles = if (folderPrefix != null) "'unsafe-inline' $folderPrefix" else "'unsafe-inline'"
    val images = if (folderPrefix != null) "data: $folderPrefix" else "data:"
    val fonts = if (folderPrefix != null) "data: $folderPrefix" else "data:"
    val media = if (folderPrefix != null) "media-src $folderPrefix; " else ""
    return "sandbox allow-scripts; default-src 'none'; script-src $scripts; style-src $styles; " +
        "img-src $images; font-src $fonts; ${media}connect-src 'none'; frame-src 'none'; " +
        "object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors $EDITOR_ORIGIN"
}

internal fun resolveAssetPath(encodedPath: String): String? {
    if (encodedPath.isEmpty() || encodedPath == "/") return "index.html"
    if (!encodedPath.startsWith("/")) return null
    val parts = encodedPath.substring(1).split('/')
    val out = ArrayList<String>(parts.size)
    for (part in parts) {
        val decoded = decodeEncodedSegment(part) ?: return null
        if (!validSegment(decoded)) return null
        out.add(decoded)
    }
    return out.joinToString("/")
}

private fun closeQuietly(stream: InputStream) {
    try {
        stream.close()
    } catch (_: IOException) {
        // The descriptor is already being discarded; nothing is left to close.
    }
}

/**
 * Serves the editor's bundled assets from the app's `editor/` asset folder for both the editor origin and the
 * preview origin. Preview gets the restrictive policy and never any vault or embed origin.
 */
fun editorAsset(context: Context, request: WebResourceRequest, preview: Boolean): WebResourceResponse {
    val url = request.url
    val expectedHost = if (preview) PREVIEW_HOST else EDITOR_HOST
    if (url.scheme?.lowercase() != "https" || url.host?.lowercase() != expectedHost) {
        return assetError(404, "Not Found")
    }
    val method = request.method?.uppercase() ?: "GET"
    if (method != "GET" && method != "HEAD") return assetError(405, "Method Not Allowed")
    val relative = resolveAssetPath(url.encodedPath ?: url.path ?: "/") ?: return assetError(404, "Not Found")
    val stream = try {
        context.assets.open("editor/$relative")
    } catch (_: IOException) {
        return assetError(404, "Not Found")
    }
    val mime = mimeForName(relative, ::androidMimeType)
    val encoding = encodingForMime(mime)
    val headers = mapOf(
        "Content-Security-Policy" to if (preview) PREVIEW_CSP else EDITOR_CSP,
        "Cache-Control" to "no-store",
        "X-Content-Type-Options" to "nosniff",
        "Referrer-Policy" to "no-referrer",
    )
    if (method == "HEAD") {
        closeQuietly(stream)
        return WebResourceResponse(mime, encoding, 200, "OK", headers, emptyStream())
    }
    return WebResourceResponse(mime, encoding, 200, "OK", headers, stream)
}

private fun assetError(status: Int, reason: String): WebResourceResponse = WebResourceResponse(
    "text/plain",
    "utf-8",
    status,
    reason,
    mapOf("Content-Length" to "0", "X-Content-Type-Options" to "nosniff", "Cache-Control" to "no-store"),
    emptyStream(),
)
