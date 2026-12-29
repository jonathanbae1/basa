package dev.basa.android

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class WriteSurvivalTest {
    private val journey = Journey()

    @After
    fun close() = journey.close()

    @Test
    fun aQueuedWriteSurvivesRendererTermination() {
        requireIsolated()
        journey.launch()
        val pageId = journey.createBlankPage("Renderer ${journey.token}")
        journey.openPage(pageId)
        journey.waitForEditorReady()
        journey.waitForEditor("the editor to accept messages") {
            journey.js("typeof window.basa === 'object' && typeof window.basa.receive === 'function' && !!document.querySelector('.ProseMirror')") == true
        }
        val marker = "RendererWrite${journey.token}"
        val insert = JSONObject()
            .put("type", "insertMarkdown")
            .put("pageId", pageId)
            .put("markdown", marker)
            .toString()
        val flush = JSONObject().put("type", "flush").put("pageId", pageId).toString()
        journey.js(
            """(() => {
              const handler = window.webkit.messageHandlers.basa;
              if (!window.__origPost) {
                window.__origPost = handler.postMessage;
                handler.postMessage = function (body) {
                  if (body && body.type === 'write') {
                    window.__writeAccepted = false;
                    const reply = window.__origPost.call(handler, body);
                    Promise.resolve(reply).then(() => { window.__writeAccepted = true; }, () => {});
                    return reply;
                  }
                  return window.__origPost.call(handler, body);
                };
              }
              return true;
            })()""",
        )
        journey.runOnMain {
            val host = journey.workspace.editor ?: error("No editor is attached")
            repeat(2000) { host.reconcile() }
        }
        journey.js("(() => { window.basa.receive($insert); window.basa.receive($flush); return true; })()")
        journey.waitForEditor("the queued write to be accepted") {
            journey.js("window.__writeAccepted === true") == true
        }
        val terminated = journey.onMain {
            val process = journey.editor().getWebViewRenderProcess() ?: return@onMain false
            process.terminate()
        }
        assertTrue("the renderer process was not terminated", terminated)
        journey.waitForEditor("the queued write to reach the page") {
            runCatching { journey.markdown(pageId).contains(marker) }.getOrDefault(false)
        }
        assertTrue("the typed text is missing from the page", journey.markdown(pageId).contains(marker))
    }
}
