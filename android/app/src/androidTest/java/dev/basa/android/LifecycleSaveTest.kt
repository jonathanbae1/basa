package dev.basa.android

import android.content.ContentValues
import android.os.Environment
import android.provider.MediaStore
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.Until
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class LifecycleSaveTest {
    private val journey = Journey()

    @After
    fun close() = journey.close()

    private fun openBlank(label: String): String {
        requireIsolated()
        journey.launch()
        val pageId = journey.createBlankPage("$label ${journey.token}")
        journey.openPage(pageId)
        journey.waitForEditorReady()
        journey.waitForEditor("the editor to accept text") {
            journey.js(
                "typeof window.basa === 'object' && typeof window.basa.receive === 'function' && " +
                    "!!document.querySelector('.ProseMirror')",
            ) == true
        }
        return pageId
    }

    private fun bodyContains(fragment: String): Boolean = journey.js(
        """(() => {
          const root = document.querySelector('.ProseMirror');
          return !!root && (root.textContent || '').includes(${JSONObject.quote(fragment)});
        })()""",
    ) == true

    @Test
    fun navigatingRightAfterPickingAFileWaitsForItsInsertion() {
        requireIsolated()
        journey.launch()
        val target = journey.createBlankPage("PickTarget ${journey.token}")
        val source = journey.createBlankPage("PickSource ${journey.token}")
        journey.openPage(source)
        journey.waitForEditorReady()
        journey.waitForEditor("the editor to accept text") {
            journey.js(
                "typeof window.basa === 'object' && typeof window.basa.receive === 'function' && " +
                    "!!document.querySelector('.ProseMirror')",
            ) == true
        }
        val filename = "basa-pick-${journey.token}.txt"
        val content = "Picked${journey.token.take(6)}"
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val resolver = journey.application.contentResolver
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, filename)
            put(MediaStore.Downloads.MIME_TYPE, "text/plain")
            put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS)
        }
        val fileUri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
            ?: throw AssertionError("could not create the picker test file")
        resolver.openOutputStream(fileUri)?.use { it.write(content.toByteArray()) }
            ?: throw AssertionError("could not write the picker test file")
        Thread.sleep(500)
        journey.runOnMain { journey.editor().requestFocus() }
        val connection = journey.inputConnection()
        journey.onInput(connection) { connection.commitText("/file", 1) }
        journey.waitForEditor("the slash command text") {
            journey.js("document.querySelector('.ProseMirror')?.textContent?.includes('/file') == true") == true
        }
        Thread.sleep(600)
        val clicked = journey.js(
            """(() => {
              for (const item of document.querySelectorAll('button,[role="option"],[data-suggestion],.slash-item')) {
                const label = (item.textContent || '').trim();
                if (label.startsWith('File') || label.includes('Attach any file')) { item.click(); return true; }
              }
              return false;
            })()""",
        )
        assertTrue("the slash file item was not found", clicked == true)
        val device = UiDevice.getInstance(instrumentation)
        val found = device.wait(Until.hasObject(By.text(filename)), 6_000)
        val fileRow = device.findObject(By.text(filename))
        if (!found && fileRow == null) {
            device.findObject(By.text("Show roots"))?.click()
            val downloads = device.wait(Until.findObject(By.text("Downloads")), 4_000)
            downloads?.click()
        }
        val row = device.wait(Until.findObject(By.text(filename)), 8_000)
            ?: throw AssertionError("the test file was not shown in the picker")
        row.click()
        journey.waitForEditor("the picker import to be pending") {
            (journey.workspace.editor as? dev.basa.android.editor.EditorSeat)?.services?.pendingImports?.let { it > 0 } == true
        }
        journey.onMain { journey.workspace.navigator.open(target) }
        journey.waitForEditor("the target page to open") { journey.currentRoute().toString().contains(target) }
        val saved = journey.markdown(source)
        assertTrue("the picked file was not inserted before leaving: $saved", saved.contains(filename))
    }

    @Test
    fun destroyingTheActivityWhileAFlushWaitsStillSavesTypedText() {
        val pageId = openBlank("DestroyFlush")
        journey.runOnMain { journey.editor().requestFocus() }
        val connection = journey.inputConnection()
        val marker = "FlushWait${journey.token.take(6)}"
        journey.onInput(connection) { connection.commitText(marker, 1) }
        journey.waitForEditor("the typed text in the editor") { bodyContains(marker) }
        journey.js(
            """(() => {
              setTimeout(function () {
                var end = Date.now() + 2500;
                while (Date.now() < end) {}
              }, 0);
              return true;
            })()""",
        )
        Thread.sleep(120)
        val failure = AtomicReference<Throwable?>()
        val done = CountDownLatch(1)
        Thread({
            try {
                runBlocking { journey.workspace.flushEditor() }
            } catch (error: Throwable) {
                failure.set(error)
            } finally {
                done.countDown()
            }
        }, "pause-flush").start()
        Thread.sleep(350)
        journey.destroyActivity()
        assertTrue("the flush did not finish after the activity was destroyed", done.await(20, TimeUnit.SECONDS))
        failure.get()?.let { throw AssertionError("the flush failed", it) }
        val file = File(journey.workspace.root, journey.pagePath(pageId))
        var saved = ""
        val deadline = System.currentTimeMillis() + 5_000L
        while (System.currentTimeMillis() < deadline) {
            saved = runCatching { file.readText() }.getOrDefault("")
            if (saved.contains(marker)) break
            Thread.sleep(50)
        }
        assertTrue("the typed text was lost: $saved", saved.contains(marker))
    }
}
