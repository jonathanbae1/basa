package dev.basa.android

import android.system.Os
import android.view.View
import android.view.ViewGroup
import android.view.inspector.WindowInspector
import android.webkit.WebView
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.basa.android.editor.storeAttachment
import dev.basa.android.shell.Route
import dev.basa.android.shell.Sheet
import dev.basa.android.shell.Tab
import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.json.JSONTokener
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Editing boundaries that need only the foundation: title and body persist when leaving at once, and a refused
 * save keeps the live draft on the page until the same retry succeeds. The page lives in a unique folder under
 * the isolated `.test` workspace, so the only directory whose mode is changed is that folder, never a shared root.
 */
@RunWith(AndroidJUnit4::class)
class EditorBoundaryTest {
    private val journey = Journey()

    @Before
    fun launch() {
        requireIsolated()
        journey.launch()
        val id = runBlocking { journey.application.createWorkspace("Editor ${journey.token}") }
        runBlocking { journey.application.switchWorkspace(id) }
        journey.waitFor("the fresh editor workspace") {
            journey.onMain { journey.application.workspace?.workspaceId == id }
        }
        journey.close()
        journey.launch()
        journey.onMain {
            journey.workspace.navigator.dismiss()
            journey.workspace.navigator.closeDrawer()
            journey.workspace.navigator.searchQuery = ""
            journey.workspace.navigator.select(Tab.Home)
        }
        journey.waitFor("the editor test home") {
            journey.currentRoute() == Route.Home && journey.currentSheet() == null
        }
        journey.awaitText(journey.string(R.string.foundation_tab_home))
    }

    @After
    fun close() = journey.close()

    @Test
    fun refusedLeave() {
        val token = journey.token
        val initialTitle = "Boundary $token"
        val folderTitle = "Boundary folder $token"
        val folderId = journey.createFolder(folderTitle)
        val pageId = journey.createBlankPage(initialTitle, folderId)
        journey.openPage(pageId)
        journey.waitForEditorReady()
        awaitTitle(initialTitle)
        awaitBody("")

        // Edit title and body, then leave at once. Both are on disk when the page pops.
        val savedTitle = "$initialTitle one"
        focusTitleAtEnd()
        type(" one")
        awaitTitle(savedTitle)
        focusBodyAtEnd()
        type("Body $token")
        awaitBody("Body $token")
        leavePage()
        assertEquals("the title was lost on immediate leave", savedTitle, journey.pageTitle(pageId))
        assertEquals("the body was lost on immediate leave", "Body $token\n", journey.markdown(pageId))

        // Reopen from disk: one copy of each edit.
        journey.openPage(pageId)
        journey.waitForEditorReady()
        awaitTitle(savedTitle)
        awaitBody("Body $token")
        assertEquals("the reopened body duplicated its text", 1, occurrences(bodyText(), "Body $token"))

        // A real refused save: remove write permission from this page's own folder, edit, and fail to leave.
        val root = journey.workspace.root.canonicalFile
        val pageFile = File(root, journey.pagePath(pageId)).canonicalFile
        val parent = pageFile.parentFile?.canonicalFile ?: error("The page has no parent folder")
        val rootPrefix = root.path + File.separator
        assertTrue("refusing to chmod a directory outside the workspace", parent.path.startsWith(rootPrefix))
        assertTrue("refusing to chmod the shared workspace root", parent != root && parent.parentFile == root)
        assertTrue("the page's folder is missing", parent.isDirectory)

        val refusedBody = "Body $token Refused $token"
        val originalMode = runBlocking(Dispatchers.IO) { Os.stat(parent.path).st_mode }
        val writeBits = 0x92 // owner, group and other write bits (0222)
        runBlocking(Dispatchers.IO) { Os.chmod(parent.path, originalMode and writeBits.inv()) }
        try {
            focusBodyAtEnd()
            type(" Refused $token")
            awaitBody(refusedBody)
            val retry = journey.string(R.string.foundation_save_retry)
            journey.waitForEditor("the refused save error") { journey.hasText(retry) }
            assertEquals("a refused save must not change the stored body", "Body $token\n", journey.markdown(pageId))

            // One Back must not pop the page while the draft is refused.
            blurAndBack()
            val ok = journey.string(R.string.foundation_ok)
            journey.awaitText(ok, 15_000L)
            assertTrue("Back left the page after a refused save", journey.currentRoute() == Route.Page(pageId))
            assertEquals("the refused page opened another surface", null, journey.currentSheet())
            journey.tapText(ok)
            journey.waitFor("the error dialog to close") { !journey.hasText(ok) }
            awaitBody(refusedBody)
            assertEquals("the stored body changed while refused", "Body $token\n", journey.markdown(pageId))
        } finally {
            runBlocking(Dispatchers.IO) { Os.chmod(parent.path, originalMode) }
        }

        // Retry with writability restored, then leave with one Back and reopen to the final edit once.
        val retry = journey.string(R.string.foundation_save_retry)
        journey.tapText(retry)
        journey.waitForEditor("the retried save") {
            runCatching { journey.markdown(pageId) == "$refusedBody\n" }.getOrDefault(false)
        }
        journey.waitFor("the save error to clear") { !journey.hasText(retry) }
        blurAndBack()
        journey.waitForEditor("Back to leave the page") { journey.currentRoute() == Route.Home }
        journey.openPage(pageId)
        journey.waitForEditorReady()
        awaitTitle(savedTitle)
        awaitBody(refusedBody)
        assertEquals("the reopened final edit appeared more than once", 1, occurrences(bodyText(), refusedBody))
        assertEquals("the final edit did not persist", "$refusedBody\n", journey.markdown(pageId))
    }

    @Test
    fun attachmentPreview() {
        val token = journey.token
        val htmlName = "preview$token.html"
        val cssName = "style$token.css"
        val controlName = "control$token.txt"
        val wavName = "tone$token.wav"
        val html = """
            <!doctype html>
            <html><head><meta charset="utf-8"><link rel="stylesheet" href="$cssName"></head>
            <body><h1 id="local">Local preview</h1><audio id="media" src="$wavName" preload="auto"></audio></body></html>
        """.trimIndent()
        val css = "#local { color: rgb(1, 2, 3); }"
        val wav = wavBytes()
        val htmlId: String
        val root = journey.workspace.root
        runBlocking {
            htmlId = journey.workspace.storeAttachment(htmlName, html.toByteArray()).getString("id")
            journey.workspace.storeAttachment(cssName, css.toByteArray())
            journey.workspace.storeAttachment(controlName, "0123456789".toByteArray())
            journey.workspace.storeAttachment(wavName, wav)
        }
        val otherDir = File(root, "other").apply { mkdirs() }
        val sibling = File(otherDir, "private$token.txt").apply { writeText("OUTSIDE-$token") }
        val attachments = File(root, htmlId.substringBeforeLast('/'))
        val hidden = File(attachments, ".hidden$token.txt").apply { writeText("HIDDEN-$token") }
        val temp = File(attachments, "temp$token.morrow-tmp-1").apply { writeText("TEMP-$token") }
        val note = journey.createBlankPage("Secret$token")
        journey.waitForEditor("the secret note later") { journey.workspace.page(note) != null }
        val secretNote = File(root, journey.pagePath(note))
        assertTrue(secretNote.isFile)

        journey.onMain { journey.workspace.navigator.show(Sheet.Document(htmlId)) }
        val webView = awaitPreviewWebView()
        eval(webView, "window.__preview = null; true")
        journey.waitFor("the local HTML preview to load", 30_000L) {
            eval(webView, "document.readyState === 'complete' && !!document.getElementById('local')") == true
        }
        val color = eval(webView, "getComputedStyle(document.getElementById('local')).color")
        assertEquals("relative CSS was not applied", "rgb(1, 2, 3)", color)
        val bridge = eval(webView, "typeof window.basa + ',' + typeof window.basaHost")
        assertEquals("the preview must not expose the editor bridge", "undefined,undefined", bridge)

        // Preview CSP must refuse page script's own network requests to the files origin.
        eval(webView, "window.__blocked = null; fetch(location.href).then(() => { window.__blocked = 'allowed'; }, () => { window.__blocked = 'blocked'; }); true")
        journey.waitForEditor("the preview fetch policy") { eval(webView, "!!window.__blocked") == true }
        assertEquals("preview script could fetch its own URL", "blocked", eval(webView, "window.__blocked"))

        // Media in the preview is served with ranges and can seek.
        eval(
            webView,
            """(() => {
              window.__media = null;
              const audio = document.getElementById('media');
              if (!audio) { window.__media = { error: 'no audio' }; return true; }
              const finish = () => {
                const seeked = new Promise((resolve) => audio.addEventListener('seeked', resolve, { once: true }));
                audio.currentTime = Math.min(0.1, audio.duration / 2);
                Promise.race([seeked, new Promise((resolve) => setTimeout(resolve, 5000))]).then(() => {
                  window.__media = { duration: audio.duration, at: audio.currentTime };
                });
              };
              if (audio.readyState >= 1) finish();
              else {
                audio.addEventListener('loadedmetadata', finish, { once: true });
                setTimeout(() => { if (!window.__media) window.__media = { error: 'metadata timeout' }; }, 6000);
              }
              return true;
            })()""",
        )
        journey.waitForEditor("the preview media to seek") { eval(webView, "!!window.__media") == true }
        val media = org.json.JSONObject(eval(webView, "JSON.stringify(window.__media)") as String)
        assertFalse("media metadata failed: $media", media.has("error"))
        assertTrue("audio duration is not positive", media.getDouble("duration") > 0.0)
        assertEquals("the audio did not seek", 0.1, media.getDouble("at"), 0.06)

        journey.pressBack()
        journey.waitFor("document preview to close") { journey.currentSheet() == null }

        // The editor's files origin is the allowed local-file boundary: check ranges and containment there.
        val controlRel = root.walkTopDown().first { it.isFile && it.name == controlName }
            .relativeTo(root).invariantSeparatorsPath
            .split('/').joinToString("/") { java.net.URLEncoder.encode(it, "UTF-8").replace("+", "%20") }
        val noteRel = journey.pagePath(note)
        journey.openPage(note)
        journey.waitForEditorReady()
        val editorView = awaitEditorWebView()
        val filesBase = eval(editorView, "window.basaResourceBases && window.basaResourceBases.files") as? String
            ?: error("the editor WebView exposed no files origin")
        eval(editorView, "window.__fetches = null; true")
        eval(
            editorView,
            """(() => {
              const base = ${org.json.JSONObject.quote(filesBase)};
              const out = {};
              const get = async (key, url, range) => {
                try {
                  const response = await fetch(url, range ? { headers: { Range: range } } : {});
                  const text = await response.text();
                  out[key] = {
                    status: response.status,
                    text: text,
                    contentRange: response.headers.get('Content-Range'),
                  };
                } catch (error) {
                  out[key] = { status: -1, text: String(error) };
                }
              };
              const run = async () => {
                await get('full', base + ${org.json.JSONObject.quote(controlRel)}, null);
                await get('partial', base + ${org.json.JSONObject.quote(controlRel)}, 'bytes=2-5');
                await get('past', base + ${org.json.JSONObject.quote(controlRel)}, 'bytes=10-');
                await get('encodedParent', base + '%2e%2e/other/private$token.txt');
                await get('plainParent', base + '../other/private$token.txt');
                await get('hidden', base + ${org.json.JSONObject.quote(controlRel.substringBeforeLast('/') + "/.hidden$token.txt")});
                await get('temp', base + ${org.json.JSONObject.quote(controlRel.substringBeforeLast('/') + "/temp$token.morrow-tmp-1")});
                await get('vault', base + ${org.json.JSONObject.quote(noteRel.split('/').joinToString("/") { java.net.URLEncoder.encode(it, "UTF-8").replace("+", "%20") })});
                window.__fetches = out;
              };
              run();
              return true;
            })()""",
        )
        journey.waitForEditor("the editor file fetches to settle") { eval(editorView, "!!window.__fetches") == true }
        val json = org.json.JSONObject(eval(editorView, "JSON.stringify(window.__fetches)") as String)
        val partial = json.getJSONObject("partial")
        assertEquals("the local file did not answer a byte range", 206, partial.getInt("status"))
        assertEquals("unexpected partial answer: $partial full=${json.opt("full")}", "2345", partial.getString("text"))
        assertEquals("bytes 2-5/10", partial.getString("contentRange"))
        val past = json.getJSONObject("past")
        assertEquals("an unsatisfiable range must answer 416: $past", 416, past.getInt("status"))
        assertEquals("bytes */10", past.getString("contentRange"))
        for (name in listOf("encodedParent", "plainParent", "hidden", "temp", "vault")) {
            val entry = json.getJSONObject(name)
            val status = entry.getInt("status")
            assertTrue("$name was served (status $status)", status < 0 || status >= 400)
            val text = entry.optString("text")
            for (secret in listOf("OUTSIDE-$token", "HIDDEN-$token", "TEMP-$token", "Secret$token", "Secret")) {
                assertFalse("$name leaked $secret", text.contains(secret))
            }
        }
        // Keep fixtures referenced so release shrinking cannot remove them in tests.
        assertTrue(sibling.isFile && hidden.isFile && temp.isFile)
    }

    private fun awaitEditorWebView(): WebView {
        var found: WebView? = null
        journey.waitFor("the editor WebView") {
            found = journey.onMain { activity ->
                findVisibleWebViews(activity.window.decorView).firstOrNull { it.javaClass.name.endsWith("EditorWebView") }
            }
            found != null
        }
        return checkNotNull(found)
    }

    private fun findVisibleWebViews(view: View): List<WebView> = when (view) {
        is WebView -> if (view.visibility == View.VISIBLE && view.isAttachedToWindow) listOf(view) else emptyList()
        is ViewGroup -> (0 until view.childCount).flatMap { findVisibleWebViews(view.getChildAt(it)) }
        else -> emptyList()
    }

    private fun wavBytes(): ByteArray {
        val sampleRate = 8000
        val samples = (sampleRate * 0.3).toInt()
        val data = ByteBuffer.allocate(44 + samples * 2).order(ByteOrder.LITTLE_ENDIAN)
        data.put("RIFF".toByteArray()).putInt(36 + samples * 2).put("WAVE".toByteArray())
        data.put("fmt ".toByteArray()).putInt(16).putShort(1).putShort(1).putInt(sampleRate).putInt(sampleRate * 2)
        data.putShort(2).putShort(16).put("data".toByteArray()).putInt(samples * 2)
        for (i in 0 until samples) {
            val value = (kotlin.math.sin(2 * Math.PI * 440 * i / sampleRate) * 8000).toInt()
            data.putShort(value.toShort())
        }
        return data.array()
    }

    private fun awaitPreviewWebView(): WebView {
        var found: WebView? = null
        journey.waitFor("the document preview WebView") {
            // The preview is a sheet, which has a window of its own.
            found = journey.onMain { WindowInspector.getGlobalWindowViews().firstNotNullOfOrNull(::findPreviewWebView) }
            found != null
        }
        return checkNotNull(found)
    }

    private fun findPreviewWebView(view: View): WebView? = when (view) {
        is WebView -> view.takeIf { it.visibility == View.VISIBLE && it.isAttachedToWindow }
        is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { findPreviewWebView(view.getChildAt(it)) }
        else -> null
    }

    private fun eval(view: WebView, script: String): Any? {
        val raw = AtomicReference<String?>()
        val done = CountDownLatch(1)
        journey.runOnMain {
            view.evaluateJavascript(script) { value ->
                raw.set(value)
                done.countDown()
            }
        }
        assertTrue("preview script timed out", done.await(10, TimeUnit.SECONDS))
        val text = raw.get()
        if (text.isNullOrBlank() || text == "null" || text == "undefined") return null
        return runCatching { JSONTokener(text).nextValue() }.getOrDefault(text)
    }

    private fun occurrences(haystack: String, needle: String): Int {
        if (needle.isEmpty()) return 0
        var count = 0
        var index = haystack.indexOf(needle)
        while (index >= 0) {
            count += 1
            index = haystack.indexOf(needle, index + needle.length)
        }
        return count
    }

    private fun awaitTitle(wanted: String) {
        journey.waitForEditor("title “$wanted”") { titleValue() == wanted }
    }

    private fun awaitBody(wanted: String) {
        journey.waitForEditor("body “$wanted”") { bodyText() == wanted }
    }

    private fun titleValue(): String? =
        journey.js(
            "(() => { const t = document.querySelector('textarea.page-title'); return t ? t.value : null; })()",
        ) as? String

    private fun bodyText(): String =
        journey.js("(() => { const r = document.querySelector('.ProseMirror'); return r ? r.textContent : null; })()") as? String
            ?: ""

    private fun focusTitleAtEnd() {
        val placed = journey.js(
            """(() => {
              const t = document.querySelector('textarea.page-title');
              if (!t) return false;
              t.focus();
              t.setSelectionRange(t.value.length, t.value.length);
              return true;
            })()""",
        )
        assertTrue("no title field to focus", placed == true)
        journey.waitForEditor("the title caret at the end") {
            journey.js(
                """(() => {
                  const t = document.activeElement;
                  return !!t && t.matches && t.matches('textarea.page-title') &&
                    t.selectionStart === t.value.length && t.selectionEnd === t.value.length;
                })()""",
            ) == true
        }
    }

    private fun focusBodyAtEnd() {
        val placed = journey.js(
            """(() => {
              const root = document.querySelector('.ProseMirror');
              if (!root) return false;
              root.focus();
              const blocks = root.querySelectorAll('p, li, td, th, h1, h2, h3, h4, h5, h6');
              const last = blocks.length ? blocks[blocks.length - 1] : root;
              const selection = window.getSelection();
              if (!selection) return false;
              selection.removeAllRanges();
              const range = document.createRange();
              const text = last.lastChild && last.lastChild.nodeType === 3 ? last.lastChild : null;
              if (text) range.setStart(text, text.data.length);
              else range.setStart(last, last.childNodes.length);
              range.collapse(true);
              selection.addRange(range);
              return true;
            })()""",
        )
        assertTrue("no editor body to focus", placed == true)
        journey.waitForEditor("the body caret") {
            journey.js(
                """(() => {
                  const root = document.querySelector('.ProseMirror');
                  const selection = window.getSelection();
                  if (!root || !selection || selection.rangeCount === 0 || !selection.isCollapsed) return false;
                  const node = selection.anchorNode;
                  return !!node && (node === root || root.contains(node));
                })()""",
            ) == true
        }
    }

    private fun type(text: String) {
        val connection = journey.inputConnection()
        journey.onInput(connection) { connection.commitText(text, 1) }
    }

    private fun blurAndBack() {
        journey.js("(() => { if (document.activeElement && document.activeElement.blur) document.activeElement.blur(); return true; })()")
        val view = runCatching { journey.editor() }.getOrNull()
        if (view != null) journey.runOnMain { view.clearFocus() }
        // Hide the IME explicitly before the Back under test, so a lingering keyboard cannot consume it.
        journey.onMain { activity ->
            val imm = activity.getSystemService(android.view.inputmethod.InputMethodManager::class.java)
            imm?.hideSoftInputFromWindow(activity.window.decorView.windowToken, 0)
        }
        journey.sleep(800)
        journey.pressBack()
    }

    private fun leavePage() {
        blurAndBack()
        try {
            journey.waitForEditor("Back to leave the page") { journey.currentRoute() == Route.Home }
        } catch (error: AssertionError) {
            throw AssertionError(
                "after Back: route=${journey.currentRoute()} sheet=${journey.currentSheet()} keyboard=${journey.keyboardVisible()} texts=${journey.screenTexts()}",
                error,
            )
        }
    }
}
