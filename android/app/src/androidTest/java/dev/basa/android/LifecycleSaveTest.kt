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
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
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

    @Test(timeout = 40_000)
    fun twoWaitersOnDifferentSeatsFinishWithoutBlockingMain() {
        requireIsolated()
        journey.launch()
        val target = journey.createBlankPage("WaitTarget ${journey.token}")
        val source = journey.createBlankPage("WaitSource ${journey.token}")
        journey.openPage(source)
        journey.waitForEditorReady()
        journey.waitForEditor("the first editor to be ready") {
            journey.js("typeof window.basa === 'object' && !!document.querySelector('.ProseMirror')") == true
        }
        lateinit var seatA: dev.basa.android.editor.EditorSeat
        lateinit var servicesA: dev.basa.android.editor.MediaServices
        var importA = ""
        journey.runOnMain {
            seatA = journey.workspace.editor as dev.basa.android.editor.EditorSeat
            servicesA = seatA.services as dev.basa.android.editor.MediaServices
            importA = servicesA.beginImport(seatA.host.viewGeneration)
        }
        val firstDone = CountDownLatch(1)
        val firstError = AtomicReference<Throwable?>()
        Thread({
            try {
                runBlocking { journey.workspace.flushEditor() }
            } catch (error: Throwable) {
                firstError.set(error)
            } finally {
                firstDone.countDown()
            }
        }, "waiter-a").start()
        Thread.sleep(300)
        journey.destroyActivity()
        rewriteCurrentPage(target)
        journey.launch()
        journey.waitForEditor("the second seat's page") {
            journey.currentRoute().toString().contains(target) && journey.workspace.editorPageId == target
        }
        journey.waitForEditorReady()
        lateinit var seatB: dev.basa.android.editor.EditorSeat
        lateinit var servicesB: dev.basa.android.editor.MediaServices
        var importB = ""
        journey.runOnMain {
            seatB = journey.workspace.editor as dev.basa.android.editor.EditorSeat
            servicesB = seatB.services as dev.basa.android.editor.MediaServices
            importB = servicesB.beginImport(seatB.host.viewGeneration)
        }
        val secondDone = CountDownLatch(1)
        val thirdDone = CountDownLatch(1)
        val waiterError = AtomicReference<Throwable?>()
        fun startWaiter(done: CountDownLatch) {
            Thread({
                try {
                    runBlocking { journey.workspace.flushEditor() }
                } catch (error: Throwable) {
                    waiterError.compareAndSet(null, error)
                } finally {
                    done.countDown()
                }
            }, "waiter-b").start()
        }
        startWaiter(secondDone)
        startWaiter(thirdDone)
        Thread.sleep(350)
        val started = System.currentTimeMillis()
        var mainRan = false
        journey.runOnMain { mainRan = true }
        val elapsed = System.currentTimeMillis() - started
        assertTrue("the main thread did not respond while waiters were pending", mainRan && elapsed < 2_000L)
        assertTrue("a waiter finished while both imports were pending", secondDone.count == 1L && thirdDone.count == 1L)
        journey.runOnMain {
            servicesA.endImport(importA)
            servicesB.endImport(importB)
        }
        assertTrue("the first waiter did not finish", firstDone.await(10, TimeUnit.SECONDS))
        assertTrue("the second waiter did not finish", secondDone.await(10, TimeUnit.SECONDS))
        assertTrue("the third waiter did not finish", thirdDone.await(10, TimeUnit.SECONDS))
        firstError.get()?.let { throw AssertionError("the first waiter failed", it) }
        waiterError.get()?.let { throw AssertionError("a second waiter failed", it) }
    }

    @Test(timeout = 60_000)
    fun aLostMergedAcknowledgementIsRedeliveredWithItsPatchAndLaterTypingIsKept() {
        val pageId = openBlank("MergedAck")
        val baseline = "One.\n\nTwo.\n"
        val insert = JSONObject()
            .put("type", "insertMarkdown")
            .put("pageId", pageId)
            .put("markdown", baseline)
            .toString()
        journey.js(
            """(() => {
              window.__baselineInserted = false;
              Promise.resolve(window.basa.receive($insert)).then(
                () => { window.__baselineInserted = true; },
                () => { window.__baselineInserted = true; });
              return true;
            })()""",
        )
        journey.waitForEditor("the baseline text") {
            journey.js(
                "window.__baselineInserted === true && (document.querySelector('.ProseMirror')?.textContent || '').includes('Two.')",
            ) == true
        }
        journey.flush()
        journey.waitForEditor("the baseline to save") {
            runCatching { journey.markdown(pageId).contains("Two.") }.getOrDefault(false)
        }
        journey.js(
            """(() => {
              window.__mergedRejected = false;
              window.__ackOutcomes = [];
              window.__patches = 0;
              const originalReceive = window.basa.receive;
              window.basa.receive = function (message) {
                if (message && message.type === 'patch') window.__patches += 1;
                if (message && message.type === 'ack') {
                  window.__ackOutcomes.push(message.outcome);
                  if (message.outcome === 'merged' && !window.__mergedRejected) {
                    window.__mergedRejected = true;
                    return Promise.reject(new Error('merged acknowledgement lost'));
                  }
                }
                return originalReceive.apply(this, arguments);
              };
              return true;
            })()""",
        )
        val first = "FirstEdit${journey.token.take(5)}"
        val second = "SecondEdit${journey.token.take(5)}"
        val third = "LaterEdit${journey.token.take(5)}"
        typeIntoBlock("One.", first)
        val file = File(journey.workspace.root, journey.pagePath(pageId))
        var saved = ""
        val firstDeadline = System.currentTimeMillis() + 10_000L
        while (System.currentTimeMillis() < firstDeadline) {
            saved = runCatching { file.readText() }.getOrDefault("")
            if (saved.contains("One.$first")) break
            Thread.sleep(50)
        }
        assertTrue("the first edit did not save: $saved", saved.contains("One.$first"))
        val externalState = File(journey.application.filesDir, "state")
        val other = uniffi.basa_ffi.VaultHandle.openIn(journey.workspace.root.path, externalState.path)
        val otherSession = other.openPage(pageId)
        val loaded = JSONObject(otherSession.load())
        val generation = loaded.getLong("generation")
        val base = loaded.getString("revision")
        val node = JSONObject()
            .put("type", "paragraph")
            .put(
                "content",
                org.json.JSONArray().put(JSONObject().put("type", "text").put("text", "One.External")),
            )
        val externalMessage = JSONObject()
            .put("type", "write")
            .put("requestId", "external-1")
            .put("pageId", pageId)
            .put("baseRevision", base)
            .put(
                "blocks",
                org.json.JSONArray().put(
                    JSONObject().put("id", "b${generation}-0").put("node", node),
                ),
            )
            .toString()
        journey.tapEditor(hideKeyboard = true)
        val secondConnection = journey.inputConnection()
        journey.hideKeyboard()
        placeCaretAtEnd("Two.")
        journey.onInput(secondConnection) { secondConnection.commitText(second, 1) }
        journey.waitForEditor("typing in Two.") { bodyContains("Two.$second") }
        var externalAck: JSONObject? = null
        journey.runOnMain {
            Thread.sleep(500)
            val replies = otherSession.write(externalMessage)
            externalAck = JSONObject(replies.first())
        }
        assertTrue(
            "the external edit was not applied: $externalAck",
            externalAck?.optString("outcome") == "applied",
        )
        runCatching { (otherSession as AutoCloseable).close() }
        runCatching { other.close() }
        try {
            journey.waitForEditor("the merged acknowledgement to be rejected") {
                journey.js("window.__mergedRejected === true") == true
            }
        } catch (error: AssertionError) {
            val state = journey.js(
                "JSON.stringify({writes: window.__writes, outcomes: window.__ackOutcomes, rejected: window.__mergedRejected})",
            )
            throw AssertionError("$error state=$state", error)
        }
        journey.waitForEditor("the lost merged ack to show a save failure") {
            (journey.workspace.editor as? dev.basa.android.editor.EditorSeat)?.host?.saveFailure != null
        }
        typeIntoBlock("Two.$second", third)
        journey.onMain {
            (journey.workspace.editor as? dev.basa.android.editor.EditorSeat)?.host?.retrySave()
        }
        var finalSaved = ""
        val deadline = System.currentTimeMillis() + 15_000L
        while (System.currentTimeMillis() < deadline) {
            finalSaved = runCatching { file.readText() }.getOrDefault("")
            if (finalSaved.contains(first) && finalSaved.contains(second + third)) break
            Thread.sleep(50)
        }
        assertTrue(
            "merged and later text was not saved: $finalSaved",
            finalSaved.contains("One.External") && finalSaved.contains(second + third),
        )
        val inEditor = journey.js(
            "(document.querySelector('.ProseMirror')?.textContent || '').includes('One.External') && " +
                "(document.querySelector('.ProseMirror')?.textContent || '').includes(${JSONObject.quote(second + third)})",
        )
        assertTrue("the merged text is not in the editor", inEditor == true)
        val patches = (journey.js("window.__patches") as? Number)?.toInt() ?: 0
        assertTrue("the merged acknowledgement did not redeliver its patch", patches >= 1)
    }

    private fun typeIntoBlock(block: String, text: String) {
        journey.tapEditor(hideKeyboard = true)
        val connection = journey.inputConnection()
        journey.hideKeyboard()
        placeCaretAtEnd(block)
        journey.onInput(connection) { connection.commitText(text, 1) }
        journey.waitForEditor("typing in $block") { bodyContains(block + text) }
    }

    private fun placeCaretAtEnd(text: String) {
        val placed = journey.js(
            """(() => {
              const root = document.querySelector('.ProseMirror');
              if (!root) return false;
              const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
              let found = null;
              for (let node; (node = walker.nextNode());) {
                if (node.data === ${JSONObject.quote(text)}) found = node;
              }
              if (!found) return false;
              const view = root.pmViewDesc && root.pmViewDesc.view;
              if (view) {
                const pos = view.posAtDOM(found, found.data.length);
                const Selection = view.state.selection.constructor;
                if (Selection && typeof Selection.create === 'function') {
                  view.dispatch(view.state.tr.setSelection(Selection.create(view.state.doc, pos)));
                  view.focus();
                  return true;
                }
              }
              root.focus();
              const selection = window.getSelection();
              if (!selection) return false;
              selection.removeAllRanges();
              const range = document.createRange();
              range.setStart(found, found.data.length);
              range.collapse(true);
              selection.addRange(range);
              return true;
            })()""",
        )
        assertTrue("could not place the caret at $text", placed == true)
    }

    @Test(timeout = 40_000)
    fun pausingThenDestroyingTheReplacementSeatWhileTheOldSeatFlushesStillSaves() {
        requireIsolated()
        journey.launch()
        val target = journey.createBlankPage("SeatTarget ${journey.token}")
        val source = journey.createBlankPage("SeatSource ${journey.token}")
        journey.openPage(source)
        journey.waitForEditorReady()
        journey.waitForEditor("the first editor to be ready") {
            journey.js("typeof window.basa === 'object' && !!document.querySelector('.ProseMirror')") == true
        }
        lateinit var servicesA: dev.basa.android.editor.MediaServices
        lateinit var seatA: dev.basa.android.editor.EditorSeat
        var importA = ""
        journey.runOnMain {
            seatA = journey.workspace.editor as dev.basa.android.editor.EditorSeat
            servicesA = seatA.services as dev.basa.android.editor.MediaServices
            importA = servicesA.beginImport(seatA.host.viewGeneration)
        }
        val flushADone = CountDownLatch(1)
        val flushAFailure = AtomicReference<Throwable?>()
        Thread({
            try {
                runBlocking { journey.workspace.flushEditor() }
            } catch (error: Throwable) {
                flushAFailure.set(error)
            } finally {
                flushADone.countDown()
            }
        }, "flush-seat-a").start()
        Thread.sleep(350)
        journey.destroyActivity()
        rewriteCurrentPage(target)
        journey.launch()
        journey.waitForEditor("the replacement activity's page") {
            journey.currentRoute().toString().contains(target) && journey.workspace.editorPageId == target
        }
        journey.waitForEditorReady()
        journey.tapEditor(hideKeyboard = true)
        val connection = journey.inputConnection()
        journey.hideKeyboard()
        val marker = "SeatB${journey.token.take(6)}"
        journey.onInput(connection) { connection.commitText(marker, 1) }
        journey.waitForEditor("the replacement activity's text") { bodyContains(marker) }
        lateinit var servicesB: dev.basa.android.editor.MediaServices
        lateinit var seatB: dev.basa.android.editor.EditorSeat
        var importB = ""
        journey.runOnMain {
            seatB = journey.workspace.editor as dev.basa.android.editor.EditorSeat
            servicesB = seatB.services as dev.basa.android.editor.MediaServices
            importB = servicesB.beginImport(seatB.host.viewGeneration)
        }
        journey.pauseActivity()
        Thread.sleep(350)
        journey.destroyActivity()
        Thread.sleep(300)
        assertTrue("seat A's flush should still be running", flushADone.count == 1L)
        journey.runOnMain { servicesB.endImport(importB) }
        val file = File(journey.workspace.root, journey.pagePath(target))
        var saved = ""
        val deadline = System.currentTimeMillis() + 15_000L
        while (System.currentTimeMillis() < deadline) {
            saved = runCatching { file.readText() }.getOrDefault("")
            if (saved.contains(marker)) break
            Thread.sleep(50)
        }
        assertTrue("the destroyed replacement activity's text was lost: $saved", saved.contains(marker))
        assertTrue("seat A should still have been flushing while seat B was destroyed", flushADone.count == 1L)
        journey.runOnMain { servicesA.endImport(importA) }
        assertTrue("seat A's flush did not finish", flushADone.await(10, TimeUnit.SECONDS))
        flushAFailure.get()?.let { throw AssertionError("seat A's flush failed", it) }
    }

    private fun rewriteCurrentPage(pageId: String) {
        val navigator = journey.workspace.navigator
        val bundle = navigator.save()
        val prefix = bundle.getString("tab")!!.lowercase()
        val ids = bundle.getStringArrayList("${prefix}_ids") ?: error("no visit ids")
        val kinds = bundle.getStringArrayList("${prefix}_kinds") ?: error("no visit kinds")
        val first = bundle.getStringArrayList("${prefix}_a1") ?: error("no visit page ids")
        val second = bundle.getStringArrayList("${prefix}_a2") ?: error("no visit find")
        val third = bundle.getStringArrayList("${prefix}_a3") ?: error("no visit anchor")
        val index = ids.size - 1
        if (index < 0) error("the navigator has no page visit")
        kinds[index] = "page"
        first[index] = pageId
        second[index] = ""
        third[index] = ""
        bundle.putStringArrayList("${prefix}_kinds", kinds)
        bundle.putStringArrayList("${prefix}_a1", first)
        bundle.putStringArrayList("${prefix}_a2", second)
        bundle.putStringArrayList("${prefix}_a3", third)
        navigator.restore(bundle)
        assertTrue(
            "could not point the navigator at $pageId",
            (navigator.route as? dev.basa.android.shell.Route.Page)?.pageId == pageId,
        )
    }

    @Test
    fun aFlushProbesAgainWhenAnImportChangesDuringItsReply() {
        val pageId = openBlank("StaleImport")
        journey.js(
            """(() => {
              const original = window.basa.receive;
              window.__flushCalls = 0;
              window.basa.receive = function (message) {
                if (message && message.type === 'flush') window.__flushCalls += 1;
                return original.apply(this, arguments);
              };
              setTimeout(function () {
                var end = Date.now() + 3000;
                while (Date.now() < end) {}
              }, 0);
              return true;
            })()""",
        )
        Thread.sleep(120)
        lateinit var services: dev.basa.android.editor.MediaServices
        lateinit var seat: dev.basa.android.editor.EditorSeat
        journey.runOnMain {
            seat = journey.workspace.editor as dev.basa.android.editor.EditorSeat
            services = seat.services as dev.basa.android.editor.MediaServices
        }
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
        }, "stale-import-flush").start()
        Thread.sleep(1400)
        var importId = ""
        journey.runOnMain { importId = services.beginImport(seat.host.viewGeneration) }
        Thread.sleep(150)
        journey.runOnMain { services.endImport(importId) }
        assertTrue("the flush did not finish", done.await(15, TimeUnit.SECONDS))
        failure.get()?.let { throw AssertionError("the flush failed", it) }
        val calls = (journey.js("window.__flushCalls") as? Number)?.toInt() ?: 0
        assertTrue("the flush reused the pre-import reply; flush calls=$calls", calls >= 2)
    }

    @Test
    fun theSeatKeepsItsFileServicesUntilItsLastHoldEnds() {
        requireIsolated()
        journey.launch()
        val pageId = journey.createBlankPage("ServiceSeat ${journey.token}")
        journey.openPage(pageId)
        journey.waitForEditorReady()
        journey.waitForEditor("the editor to accept messages") {
            journey.js("typeof window.basa === 'object' && !!document.querySelector('.ProseMirror')") == true
        }
        lateinit var seat: dev.basa.android.editor.EditorSeat
        lateinit var services: dev.basa.android.editor.MediaServices
        var importId = ""
        journey.runOnMain {
            seat = journey.workspace.editor as dev.basa.android.editor.EditorSeat
            services = seat.services as dev.basa.android.editor.MediaServices
            importId = services.beginImport(seat.host.viewGeneration)
        }
        val done = CountDownLatch(1)
        Thread({
            try {
                runBlocking { journey.workspace.flushEditor() }
            } catch (_: Throwable) {
            } finally {
                done.countDown()
            }
        }, "flush-services").start()
        Thread.sleep(300)
        journey.destroyActivity()
        Thread.sleep(300)
        assertTrue("the held seat closed its file services during its pause flush", !services.closed)
        journey.runOnMain { services.endImport(importId) }
        assertTrue("the held flush did not finish", done.await(10, TimeUnit.SECONDS))
        val deadline = System.currentTimeMillis() + 5_000L
        while (!services.closed && System.currentTimeMillis() < deadline) Thread.sleep(50)
        assertTrue("the seat did not close its file services after its last hold", services.closed)
    }

    @Test
    fun retryDeliversALostAcknowledgementAndSavesLaterText() {
        val pageId = openBlank("LostAck")
        journey.tapEditor(hideKeyboard = true)
        val connection = journey.inputConnection()
        journey.hideKeyboard()
        journey.js(
            """(() => {
              const original = window.basa.receive;
              let rejected = false;
              window.__ackRejected = false;
              window.basa.receive = function (message) {
                if (message && message.type === 'ack' && !rejected) {
                  rejected = true;
                  window.__ackRejected = true;
                  return Promise.reject(new Error('acknowledgement lost'));
                }
                return original.apply(this, arguments);
              };
              return true;
            })()""",
        )
        val first = "AckOne${journey.token.take(5)}"
        val second = "AckTwo${journey.token.take(5)}"
        journey.onInput(connection) { connection.commitText(first, 1) }
        journey.waitForEditor("the first write to reach ack delivery") {
            journey.js("window.__ackRejected === true") == true
        }
        journey.waitForEditor("the lost ack to show a save failure") {
            (journey.workspace.editor as? dev.basa.android.editor.EditorSeat)?.host?.saveFailure != null
        }
        journey.onInput(connection) { connection.commitText(second, 1) }
        journey.waitForEditor("text typed after the lost ack") { bodyContains(first + second) }
        journey.onMain {
            (journey.workspace.editor as? dev.basa.android.editor.EditorSeat)?.host?.retrySave()
        }
        val file = File(journey.workspace.root, journey.pagePath(pageId))
        var saved = ""
        val deadline = System.currentTimeMillis() + 10_000L
        while (System.currentTimeMillis() < deadline) {
            saved = runCatching { file.readText() }.getOrDefault("")
            if (saved.contains(first + second)) break
            Thread.sleep(50)
        }
        assertTrue("Retry did not save text typed after the lost ack: $saved", saved.contains(first + second))
    }

    @Test(timeout = 40_000)
    fun cancellingTheFirstFlushCallerDoesNotCancelThePauseFlush() {
        val pageId = openBlank("CancelFlush")
        journey.js(
            """(() => {
              const original = window.setTimeout;
              window.__heldCommit = null;
              window.setTimeout = function (fn, delay) {
                if (delay === 250) {
                  window.__heldCommit = fn;
                  return 0;
                }
                return original.apply(this, arguments);
              };
              return true;
            })()""",
        )
        journey.tapEditor(hideKeyboard = true)
        val connection = journey.inputConnection()
        journey.hideKeyboard()
        val marker = "CancelSafe${journey.token.take(6)}"
        journey.onInput(connection) { connection.commitText(marker, 1) }
        journey.waitForEditor("the typed text in the editor") { bodyContains(marker) }
        lateinit var seat: dev.basa.android.editor.EditorSeat
        lateinit var services: dev.basa.android.editor.MediaServices
        var importId = ""
        journey.runOnMain {
            seat = journey.workspace.editor as dev.basa.android.editor.EditorSeat
            services = seat.services as dev.basa.android.editor.MediaServices
            importId = services.beginImport(seat.host.viewGeneration)
        }
        val callerScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
        callerScope.launch {
            try {
                journey.workspace.flushEditor()
            } catch (_: Throwable) {
            }
        }
        journey.runOnMain { }
        Thread.sleep(400)
        journey.pauseActivity()
        Thread.sleep(300)
        callerScope.cancel()
        Thread.sleep(200)
        journey.destroyActivity()
        Thread.sleep(200)
        journey.runOnMain { services.endImport(importId) }
        val file = File(journey.workspace.root, journey.pagePath(pageId))
        var saved = ""
        val deadline = System.currentTimeMillis() + 15_000L
        while (System.currentTimeMillis() < deadline) {
            saved = runCatching { file.readText() }.getOrDefault("")
            if (saved.contains(marker)) break
            Thread.sleep(50)
        }
        assertTrue("the pause flush was cancelled with the first caller: $saved", saved.contains(marker))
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
