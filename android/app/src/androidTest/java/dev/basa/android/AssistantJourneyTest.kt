package dev.basa.android

import android.os.Bundle
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.basa.android.assistant.AssistantEditMode
import dev.basa.android.assistant.KeyChoice
import dev.basa.android.shell.Sheet
import dev.basa.android.shell.Tab
import java.io.DataInputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.basa_ffi.FfiAssistantConfig
import uniffi.basa_ffi.FfiAssistantEditState
import uniffi.basa_ffi.FfiAssistantOperation
import uniffi.basa_ffi.FfiAssistantProvider

/** Drive the installed companion and its JNI library, without any provider or device account. */
@RunWith(AndroidJUnit4::class)
class AssistantJourneyTest {
    private val journey = Journey()

    @After
    fun close() = journey.close()

    private fun switchTo(id: String) {
        runBlocking { journey.application.switchWorkspace(id) }
        journey.waitFor("isolated workspace") { journey.onMain { journey.application.workspace?.workspaceId == id } }
        journey.close()
        journey.launch()
        journey.onMain {
            journey.workspace.navigator.dismiss()
            journey.workspace.navigator.closeDrawer()
            journey.workspace.navigator.select(Tab.Home)
        }
    }

    private fun tap(resource: Int) = journey.tapText(journey.string(resource))

    // UiAutomator waits for idle before each lookup. The running assistant intentionally
    // keeps drawing, so address its live controls through the isolated accessibility tree.
    private fun liveControl(matches: (AccessibilityNodeInfo) -> Boolean): AccessibilityNodeInfo? {
        val root = InstrumentationRegistry.getInstrumentation().uiAutomation.rootInActiveWindow ?: return null
        if (root.packageName?.toString() != ISOLATED_TARGET_PACKAGE) return null
        fun find(node: AccessibilityNodeInfo): AccessibilityNodeInfo? {
            if (node.isVisibleToUser && node.isEnabled && matches(node)) return node
            for (index in 0 until node.childCount) {
                val child = node.getChild(index) ?: continue
                find(child)?.let { return it }
            }
            return null
        }
        return find(root)
    }

    private fun openReview(title: String, status: Int, action: Int) {
        journey.tapText(title)
        // The card and detail share the action label. Wait for the detail and its loaded diff.
        journey.awaitText(journey.string(status))
        val label = journey.string(action)
        journey.waitFor("enabled review action: $label") { journey.controlState(label).enabled }
        journey.tapText(label)
    }

    private fun send(prompt: String, confirm: Int) {
        journey.fill(prompt)
        journey.hideKeyboard()
        journey.tapDesc(journey.string(R.string.assist_send))
        val label = journey.string(confirm)
        journey.waitFor("context calculated and consent enabled") { journey.controlState(label).enabled }
        journey.tapText(label)
    }

    @Test
    fun stopThenReviewAndRestoreFromReopenedInbox() {
        requireIsolated()
        journey.launch()
        val target = runBlocking { journey.application.createWorkspace("Assistant ${journey.token}") }
        switchTo(target)
        val title = "Soup ${journey.token}"
        val id = journey.createBlankPage(title)
        val original = journey.markdown(id)
        val path = journey.pagePath(id)
        val workspace = journey.workspace
        val session = workspace.assistant
        val nextDraft = "다음 질문\n${journey.token}"
        ServerSocket(0, 2, InetAddress.getByName("127.0.0.1")).use { server ->
            server.soTimeout = 25000
            val config = FfiAssistantConfig(FfiAssistantProvider.OPEN_AI_COMPATIBLE,
                "http://127.0.0.1:${server.localPort}/v1", "local-test")
            runBlocking { withContext(Dispatchers.Main) { session.settings.commit(config, KeyChoice.Remove, false) } }
            journey.onMain { workspace.askAssistant(id) }
            journey.waitFor("assistant opened") { journey.currentSheet() is Sheet.Assistant }
            journey.field()
            val received = CountDownLatch(1)
            val release = CountDownLatch(1)
            runBlocking {
                val stopped = async(Dispatchers.IO) {
                    server.accept().use { socket ->
                        val body = socket.readRequest()
                        received.countDown()
                        check(release.await(20, TimeUnit.SECONDS))
                        body
                    }
                }
                try {
                    send("Explain this recipe.", R.string.assist_send_read_only)
                    assertTrue(received.await(10, TimeUnit.SECONDS))
                    val input = Bundle().apply {
                        putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, nextDraft)
                    }
                    journey.waitFor("editable composer during request") {
                        liveControl { it.isEditable }?.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, input) == true
                    }
                    journey.waitFor("type-ahead committed") { journey.onMain { session.current.draft == nextDraft } }
                    val stop = journey.string(R.string.assist_stop)
                    journey.waitFor("visible Stop control during request") {
                        var button = liveControl { it.text?.toString() == stop }
                        while (button != null && !button.isClickable) button = button.parent
                        button?.isEnabled == true && button.performAction(AccessibilityNodeInfo.ACTION_CLICK)
                    }
                } finally {
                    release.countDown()
                }
                assertTrue(stopped.await().contains("Explain this recipe."))
            }
            journey.waitFor("stop without a mutation") { journey.onMain { !session.busy && !workspace.working } }
            assertEquals(original, journey.markdown(id))
            assertEquals(nextDraft, journey.onMain { session.current.draft })
            journey.onMain {
                session.newChat()
                session.setEditMode(AssistantEditMode.REVIEW)
            }
            runBlocking {
                val proposal = async(Dispatchers.IO) {
                    server.accept().use { socket ->
                        val body = socket.readRequest()
                        val action = JSONObject().put("kind", "trash").put("page_id", id)
                        val content = JSONObject().put("type", "propose").put("actions", JSONArray().put(action))
                            .put("text", "Review moving it to Trash.")
                        socket.reply(content.toString())
                        body
                    }
                }
                send("Move the page I have open to Trash.", R.string.assist_send_suggestions)
                assertTrue(proposal.await().contains(id))
            }
            journey.waitFor("a proposed Trash card") {
                journey.onMain { !session.busy && session.review.items.any {
                    it.operation == FfiAssistantOperation.TRASH && it.state == FfiAssistantEditState.PROPOSED
                } }
            }
            assertEquals(original, journey.markdown(id))
            val proposal = journey.onMain { session.review.items.single { it.operation == FfiAssistantOperation.TRASH } }
            val exchange = journey.onMain { session.current.exchanges.last() }
            assertTrue("Proposal missing from chat: ${exchange.outcome}", proposal.id in exchange.editIds)
            journey.shot("assistant", "proposal")
            openReview(title, R.string.assist_edit_proposed, R.string.assist_op_trash)
            journey.awaitText(journey.string(R.string.assist_trash_title))
            journey.shot("assistant", "confirm")
            tap(R.string.assist_op_trash)
            journey.awaitTextGone(journey.string(R.string.assist_trash_title))
            journey.waitFor("page moved to Trash") {
                journey.onMain { !session.review.busy && workspace.page(id) == null }
            }
        }
        // Force a fresh vault/session rather than reusing chat state or a transient notice.
        val other = runBlocking { journey.application.createWorkspace("Other ${journey.token}") }
        switchTo(other)
        switchTo(target)
        runBlocking { withContext(Dispatchers.Main) { journey.workspace.assistant.load() } }
        journey.onMain {
            val recovered = journey.workspace.assistant
            assertTrue((recovered.earlier + recovered.current).any { it.draft == nextDraft && !it.searchWorkspace })
            journey.workspace.navigator.select(Tab.Inbox)
        }
        journey.waitFor("one durable Trash receipt") {
            journey.onMain { journey.workspace.reviewFeed.count { it.action?.operation == FfiAssistantOperation.TRASH } == 1 }
        }
        journey.awaitText(title)
        journey.shot("assistant", "inbox")
        openReview(title, R.string.assist_trashed, R.string.assist_restore)
        journey.awaitText(journey.string(R.string.assist_restore_title))
        tap(R.string.assist_restore)
        journey.waitFor("exact page restored") {
            journey.onMain {
                val reopened = journey.workspace
                !reopened.assistant.review.busy && reopened.page(id) != null &&
                    reopened.reviewFeed.any { it.action?.operation == FfiAssistantOperation.TRASH &&
                        it.action?.state == FfiAssistantEditState.UNDONE }
            }
        }
        journey.shot("assistant", "restored")
        assertEquals(path, journey.pagePath(id))
        assertEquals(original, journey.markdown(id))
    }

    private fun Socket.readRequest(): String {
        soTimeout = 10000
        val input = DataInputStream(getInputStream().buffered())
        fun line(): String = buildString {
            while (true) {
                val byte = input.readUnsignedByte()
                if (byte == 10) break
                if (byte != 13) append(byte.toChar())
            }
        }
        check(line().startsWith("POST "))
        var length: Int? = null
        var chunked = false
        while (true) {
            val header = line()
            if (header.isEmpty()) break
            if (header.startsWith("Content-Length:", true)) length = header.substringAfter(':').trim().toInt()
            if (header.startsWith("Transfer-Encoding:", true)) chunked = header.contains("chunked", true)
        }
        if (!chunked) return ByteArray(requireNotNull(length)).also { input.readFully(it) }.decodeToString()
        val out = java.io.ByteArrayOutputStream()
        while (true) {
            val size = line().substringBefore(';').toInt(16)
            if (size == 0) break
            out.write(ByteArray(size).also { input.readFully(it) })
            check(line().isEmpty())
        }
        return out.toByteArray().decodeToString()
    }

    private fun Socket.reply(content: String) {
        val choice = JSONObject().put("message", JSONObject().put("role", "assistant").put("content", content))
        val bytes = JSONObject().put("choices", JSONArray().put(choice)).toString().encodeToByteArray()
        val header = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n"
        getOutputStream().apply { write(header.encodeToByteArray()); write(bytes); flush() }
    }
}
