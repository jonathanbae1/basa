package dev.basa.android

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.UiDevice
import java.io.File
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ComposeSurvivalTest {
    private val journey = Journey()

    @After
    fun close() = journey.close()

    private fun openBlank(label: String): String {
        requireIsolated()
        journey.launch()
        val pageId = journey.createBlankPage("$label ${journey.token}")
        journey.openPage(pageId)
        journey.waitForEditorReady()
        waitForPositiveViewport()
        journey.waitForEditor("the editor to accept text") {
            journey.js(
                "typeof window.basa === 'object' && typeof window.basa.receive === 'function' && " +
                    "!!document.querySelector('.ProseMirror')",
            ) == true
        }
        return pageId
    }

    private fun waitForPositiveViewport() {
        journey.waitForEditor("a positive editor viewport") {
            val view = journey.editor()
            view.width > 0 && view.height > 0 && journey.js(
                """(() => {
                  const root = document.querySelector('.ProseMirror');
                  if (!root) return false;
                  const rect = root.getBoundingClientRect();
                  if (window.innerWidth <= 0 || window.innerHeight <= 0 || rect.width <= 0 || rect.height <= 0) return false;
                  const viewport = window.visualViewport;
                  return !viewport || (viewport.width > 0 && viewport.height > 0);
                })()""",
            ) == true
        }
    }

    private fun bodyContains(fragment: String): Boolean = journey.js(
        """(() => {
          const root = document.querySelector('.ProseMirror');
          return !!root && (root.textContent || '').includes(${JSONObject.quote(fragment)});
        })()""",
    ) == true

    @Test
    fun activityDestroyedInBackgroundKeepsTypedText() {
        val pageId = openBlank("Destroy")
        val relative = journey.pagePath(pageId)
        val file = File(journey.workspace.root, relative)
        journey.runOnMain { journey.editor().requestFocus() }
        journey.js("(() => { const r = document.querySelector('.ProseMirror'); if (r) r.focus(); return true; })()")
        Thread.sleep(500)
        val connection = journey.inputConnection()
        val marker = "BgDestroy${journey.token.take(5)}"
        journey.onInput(connection) { connection.commitText(marker, 1) }
        UiDevice.getInstance(InstrumentationRegistry.getInstrumentation()).pressHome()
        Thread.sleep(300)
        journey.close()
        val deadline = System.nanoTime() + 8_000_000_000L
        var saved = false
        while (System.nanoTime() < deadline) {
            if (runCatching { file.readText().contains(marker) }.getOrDefault(false)) {
                saved = true
                break
            }
            Thread.sleep(50)
        }
        assertTrue("the typed text was lost when the background activity was destroyed", saved)
    }

    @Test
    fun rotationWhileComposingKeepsTheSyllable() {
        val pageId = openBlank("Rotate")
        journey.runOnMain { journey.editor().requestFocus() }
        val connection = journey.inputConnection()
        journey.onInput(connection) { connection.setComposingText("ㅎ", 1) }
        journey.waitForEditor("the composed syllable") { bodyContains("ㅎ") }
        val device = UiDevice.getInstance(InstrumentationRegistry.getInstrumentation())
        device.setOrientationLeft()
        try {
            Thread.sleep(600)
            journey.waitForEditor("the syllable after rotation") { bodyContains("ㅎ") }
            journey.onInput(connection) { connection.commitText("한", 1) }
            journey.waitForEditor("the committed syllable") { bodyContains("한") }
            journey.flush()
            journey.waitForEditor("the saved syllable") {
                runCatching { journey.markdown(pageId).contains("한") }.getOrDefault(false)
            }
            assertTrue("the syllable was lost", journey.markdown(pageId).contains("한"))
        } finally {
            device.setOrientationNatural()
            Thread.sleep(300)
        }
    }

    private fun caretAtEndOfText(text: String) {
        val placed = journey.js(
            """(() => {
              const root = document.querySelector('.ProseMirror');
              if (!root) return false;
              const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
              for (let node; (node = walker.nextNode());) {
                if (node.data !== ${JSONObject.quote(text)}) continue;
                root.focus();
                const selection = window.getSelection();
                if (!selection) return false;
                selection.removeAllRanges();
                const range = document.createRange();
                range.setStart(node, node.data.length);
                range.collapse(true);
                selection.addRange(range);
                return true;
              }
              return false;
            })()""",
        )
        assertTrue("no text \"$text\" to place the caret in", placed == true)
    }

    @Test
    fun anOutsideChangeWhileComposingKeepsTheSyllable() {
        val pageId = openBlank("Compose")
        val baseline = "First paragraph.\n\nSecond paragraph.\n\nThird paragraph.\n"
        val insert = JSONObject()
            .put("type", "insertMarkdown")
            .put("pageId", pageId)
            .put("markdown", baseline)
            .toString()
        journey.js(
            """(() => {
              window.__insertDone = false;
              Promise.resolve(window.basa.receive($insert)).then(() => { window.__insertDone = true; }, () => { window.__insertDone = true; });
              return true;
            })()""",
        )
        journey.waitForEditor("the baseline paragraphs") {
            journey.js("window.__insertDone === true && (document.querySelector('.ProseMirror')?.textContent || '').includes('Third paragraph.')") == true
        }
        journey.flush()
        journey.waitForEditor("the baseline to save") {
            runCatching { journey.markdown(pageId).contains("Third paragraph.") }.getOrDefault(false)
        }
        val relative = journey.pagePath(pageId)
        val ready = File(journey.application.cacheDir, "compose-ready")
        ready.delete()
        caretAtEndOfText("Second paragraph.")
        val connection = journey.inputConnection()
        journey.onInput(connection) { connection.setComposingText("ㅎ", 1) }
        journey.waitForEditor("the composed syllable") { bodyContains("ㅎ") }
        ready.writeText(relative)
        journey.waitForEditor("the outside writer's change") {
            runCatching { File(journey.workspace.root, relative).readText().contains("ExternalEdit") }
                .getOrDefault(false)
        }
        Thread.sleep(1500)
        runCatching {
            journey.onInput(connection) { connection.commitText("한", 1) }
        }
        journey.waitForEditor("the editor to merge the outside change") {
            journey.js(
                """(() => {
                  const root = document.querySelector('.ProseMirror');
                  const text = root ? root.textContent || '' : '';
                  return text.includes('한') && text.includes('ExternalEdit');
                })()""",
            ) == true
        }
        journey.flush()
        journey.waitForEditor("both the syllable and the outside change") {
            runCatching {
                val text = journey.markdown(pageId)
                text.contains("한") && text.contains("ExternalEdit")
            }.getOrDefault(false)
        }
        val saved = journey.markdown(pageId)
        assertTrue("the syllable was lost: $saved", saved.contains("한"))
        assertTrue("the outside change was lost: $saved", saved.contains("ExternalEdit"))
    }
}
