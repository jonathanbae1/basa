package dev.basa.android.editor

import java.io.File
import java.net.URI
import java.nio.file.Files
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

class ResourceServerTest {
    private lateinit var root: File
    private lateinit var outside: File
    private lateinit var server: ResourceServer

    @Before
    fun setUp() {
        root = Files.createTempDirectory("basa-resource-test").toFile()
        outside = Files.createTempDirectory("basa-resource-outside").toFile()
        write("attachments/사진 파일.png", byteArrayOf(1, 2, 3, 4, 5, 6))
        write("attachments/style.css", ".chart { color: red; }".toByteArray())
        write("attachments/스크립트.js", "console.log('chart');".toByteArray())
        write("attachments/a+b.txt", "plus".toByteArray())
        write("attachments/page.html", "<p>chart</p>".toByteArray())
        write("attachments/note.md", "secret".toByteArray())
        write("attachments/bad.morrow-tmp-1", "temp".toByteArray())
        write(".hidden/x.txt", "hidden".toByteArray())
        write("notes/Page.md", "---\nid: p1\n---\nbody".toByteArray())
        val secret = File(outside, "secret.txt").apply { writeText("outside") }
        val link = File(root, "attachments/leak.txt")
        Files.createSymbolicLink(link.toPath(), secret.toPath())
        server = ResourceServer(
            root = root,
            filesToken = FILES_TOKEN,
            embedToken = EMBED_TOKEN,
            tempMarker = { TEMP_MARKER },
            mimeLookup = { null },
        )
    }

    @After
    fun tearDown() {
        root.deleteRecursively()
        outside.deleteRecursively()
    }

    @Test
    fun servesKoreanAttachmentPlusNamesAndSiblingCssWithEditorHeaders() {
        val korean = filesRaw(
            "/$FILES_TOKEN/" + encodePathSegment("attachments") + "/" + encodePathSegment("사진 파일.png"),
            headers = mapOf("Origin" to "https://editor.basa.invalid"),
        )
        val image = server.serve(korean)
        assertEquals(200, image.status)
        assertEquals("image/png", image.mimeType)
        assertNull(image.encoding)
        assertEquals("6", image.headers["Content-Length"])
        assertEquals("https://editor.basa.invalid", image.headers["Access-Control-Allow-Origin"])
        assertEquals("Origin", image.headers["Vary"])
        assertEquals("Content-Range, Accept-Ranges", image.headers["Access-Control-Expose-Headers"])
        assertEquals("nosniff", image.headers["X-Content-Type-Options"])
        assertEquals("no-store", image.headers["Cache-Control"])
        assertEquals("default-src 'none'; sandbox; frame-ancestors 'none'", image.headers["Content-Security-Policy"])
        assertArrayEquals(byteArrayOf(1, 2, 3, 4, 5, 6), image.stream.use { it.readBytes() })

        val css = server.serve(files("attachments/style.css"))
        assertEquals(200, css.status)
        assertEquals("text/css", css.mimeType)
        assertEquals("utf-8", css.encoding)
        assertEquals(".chart { color: red; }", css.stream.use { it.readBytes() }.decodeToString())

        val plus = server.serve(files("attachments/a+b.txt"))
        assertEquals(200, plus.status)
        assertEquals("plus", plus.stream.use { it.readBytes() }.decodeToString())
        val encodedPlus = server.serve(files("attachments/a%2Bb.txt"))
        assertEquals(200, encodedPlus.status)
        assertEquals("plus", encodedPlus.stream.use { it.readBytes() }.decodeToString())

        val ranged = server.serve(files("attachments/사진 파일.png", headers = mapOf("Range" to "bytes=1-3")))
        assertEquals(206, ranged.status)
        assertEquals("bytes 1-3/6", ranged.headers["Content-Range"])
        assertArrayEquals(byteArrayOf(2, 3, 4), ranged.stream.use { it.readBytes() })
    }

    @Test
    fun rejectsEscapedInternalSymlinkAndMalformedPathsWithoutOfferingADownload() {
        val rejected = listOf(
            "notes/Page.md",
            "attachments/note.md",
            "attachments/bad.morrow-tmp-1",
            ".hidden/x.txt",
            "attachments/%2E%2E/notes/Page.md",
            "attachments/a%2Fb.txt",
            "attachments/a%5Cb.txt",
            "attachments/%ZZ.png",
            "/attachments/style.css",
            "attachments/leak.txt",
        )
        for (path in rejected) {
            val served = server.serve(files(path))
            assertEquals(path, 403, served.status)
            assertNull(path, served.missingDownload)
        }
        val missing = server.serve(files("attachments/missing.png"))
        assertEquals(404, missing.status)
        assertEquals("attachments/missing.png", missing.missingDownload)
        val escapedMissing = server.serve(files("attachments/%2E%2E/missing.png"))
        assertEquals(403, escapedMissing.status)
        assertNull(escapedMissing.missingDownload)
        val post = server.serve(files("attachments/style.css", method = "POST"))
        assertEquals(405, post.status)
    }

    @Test
    fun refusesForeignOriginsReferersNavigationAndMissingTokens() {
        val nullOrigin = server.serve(files("attachments/style.css", headers = mapOf("Origin" to "null")))
        assertEquals(403, nullOrigin.status)
        val foreign = server.serve(files("attachments/style.css", headers = mapOf("Origin" to "https://evil.example")))
        assertEquals(403, foreign.status)
        val embedOrigin = server.serve(
            files("attachments/style.css", headers = mapOf("Origin" to "https://embed.basa.invalid")),
        )
        assertEquals(403, embedOrigin.status)
        val embedReferer = server.serve(
            files(
                "attachments/style.css",
                headers = mapOf("Referer" to "https://embed.basa.invalid/$EMBED_TOKEN/f1/page.html"),
            ),
        )
        assertEquals(403, embedReferer.status)
        val mainFrame = server.serve(files("attachments/style.css", forMainFrame = true))
        assertEquals(403, mainFrame.status)
        val subdocument = server.serve(files("attachments/style.css", headers = mapOf("Sec-Fetch-Dest" to "iframe")))
        assertEquals(403, subdocument.status)
        val navigation = server.serve(files("attachments/style.css", headers = mapOf("Sec-Fetch-Mode" to "navigate")))
        assertEquals(403, navigation.status)

        val editor = server.serve(
            files(
                "attachments/style.css",
                headers = mapOf(
                    "Origin" to "https://editor.basa.invalid",
                    "Referer" to "https://editor.basa.invalid/index.html",
                    "Sec-Fetch-Dest" to "image",
                ),
            ),
        )
        assertEquals(200, editor.status)
        val noToken = server.serve(
            ResourceRequest("https", FILES_HOST, "/attachments/style.css", "GET"),
        )
        assertEquals(404, noToken.status)
        val wrongToken = server.serve(
            ResourceRequest("https", FILES_HOST, "/wrong-token/attachments/style.css", "GET"),
        )
        assertEquals(404, wrongToken.status)
        val http = server.serve(ResourceRequest("http", FILES_HOST, "/$FILES_TOKEN/attachments/style.css", "GET"))
        assertEquals(404, http.status)
    }

    @Test
    fun servesSandboxedEmbedContentAndFolderResourcesWithExactPolicy() {
        assertTrue(server.registerEmbedContent("e1", "\uFEFF<meta charset=\"utf-8\"><p>chart</p>"))
        assertFalse(server.registerEmbedContent("e1", "<p>other</p>"))
        assertTrue(server.registerEmbedContent("e1", "\uFEFF<meta charset=\"utf-8\"><p>chart</p>"))
        assertFalse(server.registerEmbedFolder("e1", "attachments"))
        assertFalse(server.registerEmbedContent(".bad", "<p>x</p>"))
        assertFalse(server.registerEmbedContent("bad id", "<p>x</p>"))
        assertFalse(server.registerEmbedFolder("bad/id", "attachments"))

        val content = server.serve(embed("e1"))
        assertEquals(200, content.status)
        assertEquals("text/html", content.mimeType)
        assertEquals("utf-8", content.encoding)
        val contentBytes = content.stream.use { it.readBytes() }
        assertEquals(contentBytes.size.toString(), content.headers["Content-Length"])
        val body = contentBytes.decodeToString()
        assertTrue(body.startsWith("<!doctype html>\n<meta charset=\"utf-8\"><p>chart</p>"))
        assertTrue(body.contains("ResizeObserver"))
        assertTrue(body.contains("embed-height"))
        val contentPolicy =
            "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; " +
                "img-src data:; font-src data:; connect-src 'none'; frame-src 'none'; object-src 'none'; " +
                "base-uri 'none'; form-action 'none'; frame-ancestors https://editor.basa.invalid"
        assertEquals(contentPolicy, content.headers["Content-Security-Policy"])
        assertFalse(content.headers["Content-Security-Policy"]!!.contains("https://embed.basa.invalid"))
        assertEquals("no-store", content.headers["Cache-Control"])
        assertEquals("nosniff", content.headers["X-Content-Type-Options"])

        val head = server.serve(embed("e1", method = "HEAD"))
        assertEquals(200, head.status)
        assertEquals(content.headers["Content-Length"], head.headers["Content-Length"])
        assertEquals(0, head.stream.use { it.readBytes() }.size)
        val rangedHtml = server.serve(embed("e1", headers = mapOf("Range" to "bytes=0-3")))
        assertEquals(200, rangedHtml.status)
        assertEquals(content.headers["Content-Length"], rangedHtml.headers["Content-Length"])

        assertTrue(server.registerEmbedFolder("f1", "attachments"))
        assertTrue(server.registerEmbedFolder("f1", "attachments"))
        assertFalse(server.registerEmbedFolder("f1", "notes"))
        assertFalse(server.registerEmbedFolder("f2", ".hidden"))
        assertFalse(server.registerEmbedFolder("f3", "missing-folder"))
        assertFalse(server.registerEmbedFolder("f4", "../outside"))

        val siblingCss = server.serve(embed("f1/style.css"))
        assertEquals(200, siblingCss.status)
        assertEquals("text/css", siblingCss.mimeType)
        assertEquals(".chart { color: red; }", siblingCss.stream.use { it.readBytes() }.decodeToString())
        val css = server.serve(embed("f1/스크립트.js"))
        assertEquals(200, css.status)
        assertEquals("text/javascript", css.mimeType)
        assertEquals("utf-8", css.encoding)
        assertEquals("console.log('chart');", css.stream.use { it.readBytes() }.decodeToString())
        val folderPolicy = css.headers["Content-Security-Policy"]!!
        val prefix = "https://embed.basa.invalid/$EMBED_TOKEN/f1/"
        assertTrue(folderPolicy.contains("sandbox allow-scripts;"))
        assertTrue(folderPolicy.contains("script-src 'unsafe-inline' ${prefix};"))
        assertTrue(folderPolicy.contains("style-src 'unsafe-inline' ${prefix};"))
        assertTrue(folderPolicy.contains("img-src data: ${prefix};"))
        assertTrue(folderPolicy.contains("font-src data: ${prefix};"))
        assertTrue(folderPolicy.contains("media-src $prefix;"))
        assertTrue(folderPolicy.endsWith("frame-ancestors https://editor.basa.invalid"))
        assertFalse(folderPolicy.contains(" https:;"))
        assertNull(css.headers["Access-Control-Allow-Origin"])
        assertEquals("no-store", css.headers["Cache-Control"])
        assertEquals("nosniff", css.headers["X-Content-Type-Options"])

        val html = server.serve(embed("f1/page.html"))
        assertEquals(200, html.status)
        val htmlBody = html.stream.use { it.readBytes() }.decodeToString()
        assertTrue(htmlBody.startsWith("<!doctype html>\n<p>chart</p>"))
        assertTrue(htmlBody.contains("embed-height"))

        for (path in listOf(
            "f1/note.md",
            "f1/%2E%2E/notes/Page.md",
            "f1/leak.txt",
            "f1/%ZZ.css",
            "unknown/style.css",
        )) {
            assertEquals(path, 404, server.serve(embed(path)).status)
        }
        assertEquals(404, server.serve(embed("missing")).status)
        assertEquals(404, server.serve(ResourceRequest("https", EMBED_HOST, "/wrong/$EMBED_TOKEN/e1", "GET")).status)
        assertEquals(405, server.serve(embed("e1", method = "POST")).status)
    }

    @Test
    fun servesOneShotPickRouteAndCleansUp() {
        val staged = File(outside, "picked.txt").apply { writeBytes("picked".toByteArray()) }
        val url = server.registerPick(staged, "picked name.txt", "text/plain")
        assertNotNull(url)
        assertTrue(url!!.startsWith(server.filesBase + ".pick/"))
        val path = URI(url).rawPath
        val nullOrigin = server.serve(ResourceRequest("https", FILES_HOST, path, "GET", headers = mapOf("Origin" to "null")))
        assertEquals(403, nullOrigin.status)
        assertTrue(staged.exists())
        val first = server.serve(
            ResourceRequest("https", FILES_HOST, path, "GET", headers = mapOf("Origin" to "https://editor.basa.invalid")),
        )
        assertEquals(200, first.status)
        assertEquals("text/plain", first.mimeType)
        assertEquals("utf-8", first.encoding)
        assertEquals("https://editor.basa.invalid", first.headers["Access-Control-Allow-Origin"])
        assertEquals("default-src 'none'; sandbox; frame-ancestors 'none'", first.headers["Content-Security-Policy"])
        assertEquals("picked", first.stream.use { it.readBytes() }.decodeToString())
        assertFalse(staged.exists())
        val second = server.serve(ResourceRequest("https", FILES_HOST, path, "GET"))
        assertEquals(404, second.status)

        val headFile = File(outside, "head.txt").apply { writeBytes("head".toByteArray()) }
        val headUrl = server.registerPick(headFile, "head.txt", "text/plain")!!
        val headPath = URI(headUrl).rawPath
        val head = server.serve(ResourceRequest("https", FILES_HOST, headPath, "HEAD"))
        assertEquals(200, head.status)
        assertEquals("4", head.headers["Content-Length"])
        assertEquals(0, head.stream.use { it.readBytes() }.size)
        assertTrue(headFile.exists())
        val afterHead = server.serve(ResourceRequest("https", FILES_HOST, headPath, "GET"))
        assertEquals(200, afterHead.status)
        assertEquals("head", afterHead.stream.use { it.readBytes() }.decodeToString())
        assertFalse(headFile.exists())

        val cleared = File(outside, "cleared.txt").apply { writeBytes("x".toByteArray()) }
        val clearedUrl = server.registerPick(cleared, "cleared.txt", "text/plain")!!
        server.clearPicks()
        assertFalse(cleared.exists())
        val afterClear = server.serve(ResourceRequest("https", FILES_HOST, URI(clearedUrl).rawPath, "GET"))
        assertEquals(404, afterClear.status)
    }

    @Test
    fun allowsOnlyRegisteredEmbedFrames() {
        server.registerEmbedFolder("f1", "attachments")
        server.registerEmbedContent("e1", "<p>x</p>")
        assertTrue(server.allowsFrame("/$EMBED_TOKEN/f1/page.html"))
        assertTrue(server.allowsFrame("/$EMBED_TOKEN/e1"))
        assertFalse(server.allowsFrame("/$EMBED_TOKEN/f1"))
        assertFalse(server.allowsFrame("/$EMBED_TOKEN/e1/extra"))
        assertFalse(server.allowsFrame("/$EMBED_TOKEN/unknown/page.html"))
        assertFalse(server.allowsFrame("/$EMBED_TOKEN/f1/../notes/Page.md"))
        assertFalse(server.allowsFrame("/$FILES_TOKEN/attachments/style.css"))
        assertFalse(server.allowsFrame("/wrong/f1/page.html"))
        server.clearEmbeds()
        assertFalse(server.allowsFrame("/$EMBED_TOKEN/f1/page.html"))
    }

    @Test
    fun validatesBundledAssetPaths() {
        assertEquals("index.html", resolveAssetPath("/"))
        assertEquals("index.html", resolveAssetPath(""))
        assertEquals("assets/App-B_nMZDpc.js", resolveAssetPath("/assets/App-B_nMZDpc.js"))
        assertNull(resolveAssetPath("/../secret"))
        assertNull(resolveAssetPath("/%2e%2e/secret"))
        assertNull(resolveAssetPath("/assets/a%2Fb.js"))
        assertNull(resolveAssetPath("/assets/%ZZ.js"))
        assertNull(resolveAssetPath("/.hidden/app.js"))
        assertNull(resolveAssetPath("assets/app.js"))
    }

    @Test
    fun aHeadForAMissingAttachmentNeverAsksForADownload() {
        val head = server.serve(files("attachments/missing.png", method = "HEAD"))
        assertEquals(404, head.status)
        assertNull(head.missingDownload)
    }

    @Test
    fun theAddressOfAVaultFileStreamsItsBytes() {
        write("attachments/100% done #1?.bin", byteArrayOf(9, 8, 7))
        val url = server.fileUrl("attachments/100% done #1?.bin")
        val served = server.serve(filesRaw(url.removePrefix("https://$FILES_HOST")))
        assertEquals(200, served.status)
        assertTrue(byteArrayOf(9, 8, 7).contentEquals(served.stream.use { it.readBytes() }))
    }

    @Test
    fun anHtmlFileIsWrappedWithoutItsByteOrderMarkAndTheLengthMatches() {
        write("attachments/bom.html", byteArrayOf(0xEF.toByte(), 0xBB.toByte(), 0xBF.toByte()) + "<p>한글</p>".toByteArray())
        assertTrue(server.registerEmbedFolder("f1", "attachments"))

        val served = server.serve(embed("f1/bom.html"))
        val body = served.stream.use { it.readBytes() }
        val text = body.decodeToString()

        assertTrue(text.startsWith("<!doctype html>\n<p>한글</p>"))
        assertEquals(body.size.toString(), served.headers["Content-Length"])
        val head = server.serve(embed("f1/bom.html", method = "HEAD"))
        assertEquals(served.headers["Content-Length"], head.headers["Content-Length"])
        assertEquals(0, head.stream.use { it.readBytes() }.size)
    }

    private fun write(path: String, bytes: ByteArray) {
        val file = File(root, path)
        file.parentFile?.mkdirs()
        file.writeBytes(bytes)
    }

    private fun files(path: String, method: String = "GET", headers: Map<String, String> = emptyMap(), forMainFrame: Boolean = false) =
        filesRaw("/$FILES_TOKEN/$path", method, headers, forMainFrame)

    private fun filesRaw(path: String, method: String = "GET", headers: Map<String, String> = emptyMap(), forMainFrame: Boolean = false) =
        ResourceRequest("https", FILES_HOST, path, method, forMainFrame, headers)

    private fun embed(path: String, method: String = "GET", headers: Map<String, String> = emptyMap()) =
        ResourceRequest("https", EMBED_HOST, "/$EMBED_TOKEN/$path", method, false, headers)

    private companion object {
        const val FILES_TOKEN = "files-capability"
        const val EMBED_TOKEN = "embed-capability"
        const val TEMP_MARKER = ".morrow-tmp-"
    }
}
