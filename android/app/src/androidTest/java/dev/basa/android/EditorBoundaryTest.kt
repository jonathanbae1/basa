package dev.basa.android

import android.system.Os
import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.basa.android.shell.Route
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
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
            val retry = journey.string(R.string.foundation_retry)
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
        val retry = journey.string(R.string.foundation_retry)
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
        journey.pressBack()
    }

    private fun leavePage() {
        blurAndBack()
        journey.waitForEditor("Back to leave the page") { journey.currentRoute() == Route.Home }
    }
}
