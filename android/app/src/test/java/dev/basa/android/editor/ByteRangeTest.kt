package dev.basa.android.editor

import java.io.File
import java.nio.charset.StandardCharsets
import java.nio.file.Files
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class ByteRangeTest {
    private lateinit var root: File

    @Before
    fun setUp() {
        root = Files.createTempDirectory("basa-range-test").toFile()
    }

    @After
    fun tearDown() {
        root.deleteRecursively()
    }

    @Test
    fun parsesForwardOpenAndSuffixRanges() {
        assertEquals(ByteRange.Part(2, 5), parseRange("bytes=2-5", 10))
        assertEquals(ByteRange.Part(4, 9), parseRange("bytes=4-", 10))
        assertEquals(ByteRange.Part(5, 9), parseRange("bytes=-5", 10))
        assertEquals(ByteRange.Part(0, 9), parseRange("bytes=-50", 10))
        assertEquals(ByteRange.Full, parseRange("bytes=5-4", 10))
        assertEquals(ByteRange.Unsatisfiable, parseRange("bytes=10-12", 10))
        assertEquals(ByteRange.Unsatisfiable, parseRange("bytes=-0", 10))
        assertEquals(ByteRange.Unsatisfiable, parseRange("bytes=0-", 0))
        assertEquals(ByteRange.Unsatisfiable, parseRange("bytes=-4", 0))
        assertEquals(ByteRange.Full, parseRange("bytes=0-1,3-4", 10))
        assertEquals(ByteRange.Full, parseRange("items=0-1", 10))
        assertEquals(ByteRange.Full, parseRange("bytes=abc", 10))
        assertEquals(ByteRange.Full, parseRange("bytes=1-2-3", 10))
        assertEquals(ByteRange.Full, parseRange(null, 10))
    }

    @Test
    fun capsForwardOpenRangesAtEightMebibytes() {
        val size = 20L * 1024L * 1024L
        assertEquals(ByteRange.Part(0, MAX_RANGE_BYTES - 1), parseRange("bytes=0-", size))
        assertEquals(
            ByteRange.Part(4L * 1024 * 1024, 4L * 1024 * 1024 + MAX_RANGE_BYTES - 1),
            parseRange("bytes=4194304-99999999", size),
        )
        assertEquals(ByteRange.Part(4L * 1024 * 1024, 5243903), parseRange("bytes=4194304-5243903", size))
        assertEquals(ByteRange.Part(size - 3, size - 1), parseRange("bytes=-3", size))
        assertEquals(ByteRange.Part(1024, 1024), parseRange("bytes=1024-1024", size))
    }

    @Test
    fun servesBoundedOpenAndSuffixSlicesWithHeaders() {
        val bytes = ByteArray(4096) { (it % 251).toByte() }
        val file = File(root, "video.mp4").apply { writeBytes(bytes) }
        val server = server(file.name)

        val bounded = server.serve(get("/$FILES_TOKEN/${file.name}", headers = mapOf("Range" to "bytes=10-19")))
        assertEquals(206, bounded.status)
        assertEquals("bytes 10-19/4096", bounded.headers["Content-Range"])
        assertEquals("10", bounded.headers["Content-Length"])
        assertEquals("bytes", bounded.headers["Accept-Ranges"])
        val boundedBytes = bounded.stream.use { it.readBytes() }
        assertEquals(bytes.copyOfRange(10, 20).toList(), boundedBytes.toList())

        val open = server.serve(get("/$FILES_TOKEN/${file.name}", headers = mapOf("Range" to "bytes=4090-")))
        assertEquals(206, open.status)
        assertEquals("bytes 4090-4095/4096", open.headers["Content-Range"])
        assertEquals(6, open.stream.use { it.readBytes() }.size)

        val suffix = server.serve(get("/$FILES_TOKEN/${file.name}", headers = mapOf("Range" to "bytes=-4")))
        assertEquals(206, suffix.status)
        assertEquals("bytes 4092-4095/4096", suffix.headers["Content-Range"])
        assertEquals("4", suffix.headers["Content-Length"])
        assertEquals(bytes.copyOfRange(4092, 4096).toList(), suffix.stream.use { it.readBytes() }.toList())
    }

    @Test
    fun servesFullAndHeadWithoutAllocatingOrConsumingTheBody() {
        val bytes = ByteArray(1234) { it.toByte() }
        val file = File(root, "image.png").apply { writeBytes(bytes) }
        val server = server(file.name)

        val full = server.serve(get("/$FILES_TOKEN/${file.name}"))
        assertEquals(200, full.status)
        assertEquals("1234", full.headers["Content-Length"])
        assertEquals("bytes", full.headers["Accept-Ranges"])
        assertEquals("image/png", full.mimeType)
        assertEquals(null, full.encoding)
        assertEquals("https://editor.basa.invalid", full.headers["Access-Control-Allow-Origin"])
        assertEquals("Origin", full.headers["Vary"])
        assertEquals("Content-Range, Accept-Ranges", full.headers["Access-Control-Expose-Headers"])
        assertEquals("nosniff", full.headers["X-Content-Type-Options"])
        assertEquals("no-store", full.headers["Cache-Control"])
        assertEquals("default-src 'none'; sandbox; frame-ancestors 'none'", full.headers["Content-Security-Policy"])

        val head = server.serve(get("/$FILES_TOKEN/${file.name}", method = "HEAD"))
        assertEquals(200, head.status)
        assertEquals("1234", head.headers["Content-Length"])
        assertEquals(0, head.stream.use { it.readBytes() }.size)

        val headRange = server.serve(get("/$FILES_TOKEN/${file.name}", method = "HEAD", headers = mapOf("Range" to "bytes=5-8")))
        assertEquals(206, headRange.status)
        assertEquals("bytes 5-8/1234", headRange.headers["Content-Range"])
        assertEquals(0, headRange.stream.use { it.readBytes() }.size)
    }

    @Test
    fun answers416PastEofAndEmptyFileAndIgnoresMalformedRanges() {
        val file = File(root, "clip.mp4").apply { writeBytes(ByteArray(8) { it.toByte() }) }
        val empty = File(root, "empty.mp4").apply { writeBytes(ByteArray(0)) }
        val server = server(file.name)

        val past = server.serve(get("/$FILES_TOKEN/${file.name}", headers = mapOf("Range" to "bytes=8-9")))
        assertEquals(416, past.status)
        assertEquals("bytes */8", past.headers["Content-Range"])
        assertEquals(past.headers["Content-Length"], past.stream.use { it.readBytes() }.size.toString())

        val emptyRange = server.serve(get("/$FILES_TOKEN/${empty.name}", headers = mapOf("Range" to "bytes=0-")))
        assertEquals(416, emptyRange.status)
        assertEquals("bytes */0", emptyRange.headers["Content-Range"])
        assertEquals(emptyRange.stream.use { it.readBytes() }.size.toString(), emptyRange.headers["Content-Length"])

        val malformed = server.serve(get("/$FILES_TOKEN/${file.name}", headers = mapOf("Range" to "bytes=oops")))
        assertEquals(200, malformed.status)
        assertEquals(8, malformed.stream.use { it.readBytes() }.size)
    }

    @Test
    fun boundedStreamSupportsSkipEofAndClose() {
        val bytes = ByteArray(100) { it.toByte() }
        var closed = false
        val source = object : java.io.ByteArrayInputStream(bytes) {
            override fun close() {
                closed = true
                super.close()
            }
        }
        val bounded = BoundedInputStream(source, 10)
        assertEquals(4, bounded.skip(4))
        assertEquals(4, bounded.read())
        val buffer = ByteArray(10)
        assertEquals(5, bounded.read(buffer, 1, 5))
        assertEquals(listOf<Byte>(5, 6, 7, 8, 9), buffer.asList().subList(1, 6))
        assertEquals(-1, bounded.read())
        assertEquals(0, bounded.skip(100))
        bounded.close()
        assertTrue(closed)
    }

    private fun get(path: String, method: String = "GET", headers: Map<String, String> = emptyMap()) =
        ResourceRequest("https", FILES_HOST, path, method, false, headers)

    private fun server(name: String) = ResourceServer(
        root = root,
        filesToken = FILES_TOKEN,
        embedToken = EMBED_TOKEN,
        tempMarker = { ".morrow-tmp-" },
        mimeLookup = { null },
    )

    private companion object {
        const val FILES_TOKEN = "files-capability"
        const val EMBED_TOKEN = "embed-capability"
    }
}
