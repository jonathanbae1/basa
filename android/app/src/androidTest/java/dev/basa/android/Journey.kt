package dev.basa.android

import android.content.Context
import android.graphics.Bitmap
import android.os.Bundle
import android.os.SystemClock
import android.graphics.Rect
import android.view.WindowInsets
import android.view.accessibility.AccessibilityNodeInfo
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.lifecycle.Lifecycle
import androidx.test.core.app.ActivityScenario
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import dev.basa.android.app.BasaApplication
import dev.basa.android.app.MainActivity
import dev.basa.android.app.Workspace
import dev.basa.android.app.applyCommands
import dev.basa.android.app.command
import dev.basa.android.app.createFolder
import dev.basa.android.app.newPageId
import dev.basa.android.editor.EditorWebView
import dev.basa.android.shell.Route
import dev.basa.android.shell.Sheet
import java.io.File
import java.io.FileOutputStream
import java.util.UUID
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.json.JSONObject
import org.json.JSONTokener

private const val SHELL_TIMEOUT_MS = 8_000L
private const val EDITOR_TIMEOUT_MS = 15_000L
private const val POLL_MS = 50L
private const val JS_TIMEOUT_MS = 10_000L
private val SEGMENT = Regex("[A-Za-z0-9._-]{1,64}")

/** Reads an androidTest asset from the test APK, never from the app under test. */
internal fun testAsset(name: String): String {
    val context = InstrumentationRegistry.getInstrumentation().context
    return context.assets.open(name).use { it.readBytes().toString(Charsets.UTF_8) }
}

/**
 * Proves the instrumentation runs inside the isolated `.test` target with its own private workspace: the runner
 * package, target package, process name, distinct UIDs, package, process name, canonical data/files directories and active workspace root
 * must all agree. Refuses daily `.dev`/release packages, redirected storage, shared user ids and external paths.
 */
internal fun requireIsolated(): Context {
    val instrumentation = InstrumentationRegistry.getInstrumentation()
    val runner = instrumentation.context
    val target = instrumentation.targetContext
    check(runner.packageName == ISOLATED_RUNNER_PACKAGE) {
        "Refusing runner package ${runner.packageName}; expected $ISOLATED_RUNNER_PACKAGE"
    }
    requireIsolatedApplicationContext(target)
    val runnerInfo = runner.applicationInfo
    val targetInfo = target.applicationInfo
    check(runnerInfo.uid != targetInfo.uid) { "The test package shares a UID with the isolated target" }
    check(android.os.Process.myUid() == targetInfo.uid) { "This process is not the isolated target's UID" }
    val processName = try {
        File("/proc/self/cmdline").readBytes().toString(Charsets.UTF_8).substringBefore('\u0000')
    } catch (_: java.io.IOException) {
        null
    }
    check(processName == ISOLATED_TARGET_PACKAGE || processName?.startsWith("$ISOLATED_TARGET_PACKAGE:") == true) {
        "This process ($processName) is not the isolated target package"
    }
    val runnerFiles = try {
        runner.filesDir.canonicalFile
    } catch (_: Exception) {
        null
    }
    check(runnerFiles == null || runnerFiles != target.filesDir.canonicalFile) {
        "The test package and the isolated target resolve to the same files directory"
    }
    return target
}

/**
 * Shared harness for the instrumentation journeys. All UI work hops to the main thread; polling waits off main with
 * a monotonic deadline and re-resolves views and UiAutomator objects after every change.
 */
internal class Journey : AutoCloseable {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val device: UiDevice = UiDevice.getInstance(instrumentation)
    private val args: Bundle = InstrumentationRegistry.getArguments()

    private var scenario: ActivityScenario<MainActivity>? = null
    private var appRef: BasaApplication? = null
    private var workspaceRef: Workspace? = null

    val application: BasaApplication
        get() = appRef ?: error("Journey.launch() has not run")
    val workspace: Workspace
        get() = workspaceRef ?: error("Journey.launch() has not run")

    /** A short ASCII token, shared by every side of a driver run, and fresh for a direct test run. */
    val token: String by lazy {
        val supplied = args.getString("token") ?: args.getString("run")
        if (supplied != null && SEGMENT.matches(supplied)) {
            supplied
        } else {
            UUID.randomUUID().toString().replace("-", "").take(10)
        }
    }

    val runToken: String?
        get() = args.getString("run")?.takeIf { SEGMENT.matches(it) }
    val preset: String?
        get() = args.getString("preset")?.takeIf { SEGMENT.matches(it) }

    fun destroyActivity() {
        val active = scenario ?: error("Journey.launch() has not run")
        active.moveToState(Lifecycle.State.DESTROYED)
        scenario = null
    }

    fun recreateActivity() {
        val active = scenario ?: error("Journey.launch() has not run")
        active.recreate()
    }

    fun pauseActivity() {
        val active = scenario ?: error("Journey.launch() has not run")
        active.moveToState(Lifecycle.State.STARTED)
    }

    fun launch(): ActivityScenario<MainActivity> {
        val target = requireIsolated()
        scenario?.close()
        scenario = null
        appRef = null
        workspaceRef = null
        val next = ActivityScenario.launch(MainActivity::class.java)
        scenario = next
        next.onActivity { activity ->
            val app = activity.application as? BasaApplication
                ?: throw IllegalStateException("MainActivity is not hosted by BasaApplication")
            appRef = app
        }
        val app = application
        val opened = try {
            runBlocking { withTimeout(20_000L) { app.awaitWorkspace() } }
        } catch (error: Throwable) {
            next.close()
            scenario = null
            throw error
        }
        verifyWorkspaceRoot(opened.root, target)
        workspaceRef = opened
        // The first-run introduction would cover the screens the journeys drive.
        onMain {
            app.takeGuidePending()
            if (opened.navigator.sheet == Sheet.Guide) opened.navigator.dismiss()
        }
        return next
    }

    private fun verifyWorkspaceRoot(root: File, target: Context) {
        val canonical = root.canonicalFile
        val files = target.filesDir.canonicalFile
        val defaultRoot = File(files, "workspace").canonicalFile
        val workspaces = File(files, "workspaces").canonicalFile
        val inside = canonical == defaultRoot || canonical.parentFile == workspaces
        check(inside) { "The active workspace is outside the isolated package's storage: $canonical" }
        val state = File(files, "state").canonicalFile
        check(state.parentFile == files) { "The workspace state directory escapes the isolated package: $state" }
    }

    fun <T> onMain(block: (MainActivity) -> T): T {
        val active = scenario ?: error("Journey.launch() has not run")
        var result: Result<T>? = null
        active.onActivity { activity -> result = runCatching { block(activity) } }
        return checkNotNull(result) { "The activity did not run the main-thread block" }.getOrThrow()
    }

    fun runOnMain(block: () -> Unit) {
        instrumentation.runOnMainSync(block)
    }

    /** The visible editor view right now; never cached across recreation or page changes. */
    fun editor(): EditorWebView = onMain { activity ->
        findEditor(activity.window.decorView) ?: error("No visible editor view is attached")
    }

    private fun findEditor(root: View): EditorWebView? = when {
        root is EditorWebView -> root.takeIf { it.isAttachedToWindow && it.visibility == View.VISIBLE }
        root is ViewGroup -> {
            var found: EditorWebView? = null
            for (index in 0 until root.childCount) {
                found = findEditor(root.getChildAt(index))
                if (found != null) break
            }
            found
        }
        else -> null
    }

    fun js(script: String): Any? {
        val view = editor()
        val raw = CompletableFuture<String?>()
        runOnMain { view.evaluateJavascript(script) { value -> raw.complete(value) } }
        val text = try {
            raw.get(JS_TIMEOUT_MS, TimeUnit.MILLISECONDS)
        } catch (error: java.util.concurrent.TimeoutException) {
            throw AssertionError("The editor did not answer a script within ${JS_TIMEOUT_MS}ms", error)
        }
        if (text.isNullOrBlank() || text == "null" || text == "undefined") return null
        return try {
            JSONTokener(text).nextValue()
        } catch (error: Exception) {
            text
        }
    }

    fun waitFor(label: String, timeoutMs: Long = SHELL_TIMEOUT_MS, predicate: () -> Boolean) = await(label, timeoutMs, predicate)

    fun waitForEditor(label: String, predicate: () -> Boolean) = await(label, EDITOR_TIMEOUT_MS, predicate)

    private fun await(label: String, timeoutMs: Long, predicate: () -> Boolean) {
        val deadline = SystemClock.elapsedRealtime() + timeoutMs
        var last: Throwable? = null
        while (true) {
            val ok = try {
                predicate()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                last = error
                false
            }
            if (ok) return
            if (SystemClock.elapsedRealtime() >= deadline) {
                throw AssertionError("Timed out after ${timeoutMs}ms waiting for $label", last)
            }
            Thread.sleep(POLL_MS)
        }
    }

    fun createBlankPage(title: String, parentId: String? = null): String {
        val id = newPageId()
        runBlocking {
            workspace.perform { vault ->
                vault.applyCommands(
                    listOf(
                        command(
                            "page.create",
                            JSONObject()
                                .put("id", id)
                                .put("parentId", parentId ?: JSONObject.NULL)
                                .put("title", title),
                        ),
                    ),
                )
            }
            workspace.refresh()
        }
        return id
    }

    fun createFolder(title: String, parentId: String? = null): String {
        val id = runBlocking {
            val folder = workspace.perform { vault -> vault.createFolder(title, parentId) }
            workspace.refresh()
            folder
        }
        return id
    }

    fun pagePath(pageId: String): String = runBlocking {
        workspace.perform { vault ->
            vault.pageTree().firstOrNull { it.id == pageId }?.path
                ?: error("Page $pageId is not in the page tree")
        }
    }

    fun markdown(pageId: String): String = runBlocking { workspace.perform { it.pageMarkdown(pageId) } }

    fun flush() = runBlocking { workspace.flushEditor() }

    fun pageTitle(pageId: String): String = runBlocking { workspace.perform { it.readPage(pageId).title } }

    fun openPage(pageId: String) {
        onMain { workspace.navigator.open(pageId) }
        waitForEditor("page $pageId to open") {
            currentRoute() == Route.Page(pageId) && workspace.editorPageId == pageId
        }
    }

    fun currentRoute(): Route = onMain { workspace.navigator.route }

    fun currentSheet(): dev.basa.android.shell.Sheet? = onMain { workspace.navigator.sheet }

    fun waitForEditorReady() {
        waitForEditor("the editor document to be ready") {
            workspace.editorPageId != null && js("!!document.querySelector('.ProseMirror')") == true
        }
    }

    fun tapEditor(hideKeyboard: Boolean = false) {
        val view = editor()
        val location = IntArray(2)
        var width = 0
        var height = 0
        runOnMain {
            view.getLocationOnScreen(location)
            width = view.width
            height = view.height
        }
        check(width > 0 && height > 0) { "The editor has no laid-out size to tap" }
        device.click(location[0] + width / 2, location[1] + height * 3 / 4)
        waitForEditor("the editor to take focus after a tap") { view.hasFocus() }
        if (hideKeyboard) hideKeyboard()
    }

    fun inputConnection(): InputConnection {
        val view = editor()
        val deadline = SystemClock.elapsedRealtime() + 5_000L
        var created: InputConnection? = null
        while (created == null && SystemClock.elapsedRealtime() < deadline) {
            runOnMain {
                view.requestFocusFromTouch()
                if (view.isFocused) created = view.onCreateInputConnection(EditorInfo())
            }
            if (created == null) SystemClock.sleep(80)
        }
        if (created == null) {
            tapEditor()
            runOnMain { created = view.onCreateInputConnection(EditorInfo()) }
        }
        return created ?: error(
            "The editor has no input connection " +
                "(focusable=${view.isFocusable}, touch=${view.isFocusableInTouchMode}, focused=${view.hasFocus()}, " +
                "window=${view.hasWindowFocus()}, enabled=${view.isEnabled}, visible=${view.visibility}, " +
                "textEditor=${view.onCheckIsTextEditor()}, attached=${view.isAttachedToWindow})",
        )
    }

    /** Calls an InputConnection method on its own handler (or the main thread), then waits for completion off main. */
    fun onInput(connection: InputConnection, work: () -> Unit) {
        val handler = connection.handler
        if (handler == null) {
            runOnMain(work)
            return
        }
        val done = CountDownLatch(1)
        val failure = AtomicReference<Throwable?>(null)
        handler.post {
            try {
                work()
            } catch (error: Throwable) {
                failure.set(error)
            } finally {
                done.countDown()
            }
        }
        if (!done.await(10, TimeUnit.SECONDS)) throw AssertionError("The editor input connection did not answer")
        failure.get()?.let { throw it }
    }


    // ---- native field, keyboard and accessibility state helpers ----

    fun field(index: Int = 0, timeoutMs: Long = SHELL_TIMEOUT_MS): UiObject2 {
        var found: UiObject2? = null
        await("text field $index", timeoutMs) {
            val fields = device.findObjects(By.clazz("android.widget.EditText").pkg(ISOLATED_TARGET_PACKAGE))
            if (fields.size > index) {
                found = fields[index]
                true
            } else false
        }
        return checkNotNull(found)
    }

    fun fill(value: String, index: Int = 0, timeoutMs: Long = SHELL_TIMEOUT_MS) {
        val target = field(index, timeoutMs)
        target.click()
        target.text = value
    }

    fun pressEnter() {
        device.pressEnter()
    }

    fun keyboardVisible(): Boolean = onMain { activity ->
        activity.window.decorView.rootWindowInsets?.isVisible(WindowInsets.Type.ime()) == true
    }

    fun awaitKeyboard(visible: Boolean, timeoutMs: Long = SHELL_TIMEOUT_MS) =
        await("keyboard ${if (visible) "shown" else "hidden"}", timeoutMs) { keyboardVisible() == visible }

    fun hideKeyboard() {
        if (keyboardVisible()) {
            device.pressBack()
            awaitKeyboard(false)
        }
    }

    /** Lets the IME settle after a field edit, then closes it without leaving the screen. */
    fun finishInput() {
        device.waitForIdle(500)
        hideKeyboard()
    }

    data class ControlState(val enabled: Boolean, val checked: Boolean?, val selected: Boolean)

    fun controlState(label: String, timeoutMs: Long = SHELL_TIMEOUT_MS): ControlState {
        var found: ControlState? = null
        await("control “$label”", timeoutMs) {
            found = findControlState(label)
            found != null
        }
        return checkNotNull(found)
    }

    private fun findControlState(label: String): ControlState? {
        val root = instrumentation.uiAutomation.rootInActiveWindow ?: return null
        var result: ControlState? = null
        fun walk(node: AccessibilityNodeInfo, inheritedEnabled: Boolean, inheritedChecked: Boolean?, inheritedSelected: Boolean) {
            if (result != null) return
            val enabled = inheritedEnabled && node.isEnabled
            val checked = if (node.isCheckable) node.isChecked else inheritedChecked
            val selected = inheritedSelected || node.isSelected
            if (node.text?.toString() == label || node.contentDescription?.toString() == label) {
                result = ControlState(enabled, checked, selected)
                return
            }
            val childEnabled = if (node.isClickable || node.isCheckable) enabled else inheritedEnabled
            for (index in 0 until node.childCount) {
                val child = node.getChild(index) ?: continue
                walk(child, childEnabled, checked, selected)
                if (result != null) return
            }
        }
        walk(root, true, null, false)
        return result
    }

    fun stateDescription(desc: String, timeoutMs: Long = SHELL_TIMEOUT_MS): String? {
        var found: String? = null
        await("description “$desc”", timeoutMs) {
            val root = instrumentation.uiAutomation.rootInActiveWindow ?: return@await false
            var nodeDesc: String? = null
            fun walk(node: AccessibilityNodeInfo) {
                if (nodeDesc != null) return
                if (node.contentDescription?.toString() == desc) {
                    nodeDesc = node.stateDescription?.toString() ?: ""
                    return
                }
                for (index in 0 until node.childCount) {
                    node.getChild(index)?.let { walk(it) }
                    if (nodeDesc != null) return
                }
            }
            walk(root)
            found = nodeDesc
            nodeDesc != null
        }
        return found
    }

    fun tapTextBeside(title: String, action: String, timeoutMs: Long = SHELL_TIMEOUT_MS) {
        var chosen: UiObject2? = null
        await("$action beside $title", timeoutMs) {
            val titleObject = device.findObjects(textSelector(title)).firstOrNull { it.visibleBounds.height() > 0 } ?: return@await false
            val titleRect = titleObject.visibleBounds
            val actionObjects = device.findObjects(textSelector(action))
            chosen = actionObjects.minByOrNull { action ->
                val rect = action.visibleBounds
                kotlin.math.abs((rect.top + rect.bottom) / 2 - (titleRect.top + titleRect.bottom) / 2)
            }
            chosen != null
        }
        device.waitForIdle(800)
        checkNotNull(chosen).click()
    }

    fun awaitTextGone(text: String, timeoutMs: Long = SHELL_TIMEOUT_MS) =
        await("text “$text” to disappear", timeoutMs) { !hasText(text) }

    fun awaitTextScrolled(text: String, timeoutMs: Long = SHELL_TIMEOUT_MS): UiObject2 =
        findScrolling(textSelector(text), timeoutMs) ?: throw AssertionError("No visible text “$text”")

    fun awaitTextScrolledGone(text: String, timeoutMs: Long = SHELL_TIMEOUT_MS) =
        await("scrolled text “$text” to disappear", timeoutMs) { findScrolling(textSelector(text), 500) == null }

    fun awaitDescGone(desc: String, timeoutMs: Long = SHELL_TIMEOUT_MS) =
        await("description “$desc” to disappear", timeoutMs) { !hasDesc(desc) }

    // ---- UiAutomator, scoped to the isolated target and reacquired after every change ----

    private fun textSelector(text: String): BySelector =
        By.text(text).clazz("android.widget.TextView").pkg(ISOLATED_TARGET_PACKAGE)

    private fun descSelector(desc: String): BySelector = By.desc(desc).pkg(ISOLATED_TARGET_PACKAGE)

    fun hasText(text: String): Boolean = device.findObject(textSelector(text)) != null

    fun hasDesc(desc: String): Boolean = device.findObject(descSelector(desc)) != null

    fun awaitText(text: String, timeoutMs: Long = SHELL_TIMEOUT_MS): UiObject2 {
        val selector = textSelector(text)
        var found: UiObject2? = null
        await("text “$text”", timeoutMs) {
            found = device.findObject(selector)
            found != null
        }
        return checkNotNull(found)
    }

    fun awaitDesc(desc: String, timeoutMs: Long = SHELL_TIMEOUT_MS): UiObject2 {
        val selector = descSelector(desc)
        var found: UiObject2? = null
        await("description “$desc”", timeoutMs) {
            found = device.findObject(selector)
            found != null
        }
        return checkNotNull(found)
    }

    /** The left edge of a visible text on screen, or null while it is not there. */
    fun textLeft(text: String): Int? = device.findObject(textSelector(text))?.visibleBounds?.left

    fun tapText(text: String, timeoutMs: Long = SHELL_TIMEOUT_MS) {
        device.waitForIdle(500)
        val target = findScrolling(textSelector(text), timeoutMs)
            ?: throw AssertionError("No visible text “$text”")
        target.click()
    }

    fun tapDesc(desc: String, timeoutMs: Long = SHELL_TIMEOUT_MS) {
        device.waitForIdle(500)
        val target = findScrolling(descSelector(desc), timeoutMs)
            ?: throw AssertionError("No visible description “$desc”")
        target.click()
    }

    /** Finds an item on screen, scrolling down then back up until it is visible; returns the fresh object. */
    fun findScrolling(selector: BySelector, timeoutMs: Long = SHELL_TIMEOUT_MS): UiObject2? {
        val deadline = SystemClock.elapsedRealtime() + timeoutMs
        device.findObject(selector)?.let { return it }
        val width = device.displayWidth
        val height = device.displayHeight
        val center = width / 2
        var swipes = 0
        while (SystemClock.elapsedRealtime() < deadline && swipes < 6) {
            device.swipe(center, (height * 0.72).toInt(), center, (height * 0.32).toInt(), 12)
            device.waitForIdle(400)
            device.findObject(selector)?.let { return it }
            swipes += 1
        }
        var reverse = 0
        while (SystemClock.elapsedRealtime() < deadline && reverse < swipes) {
            device.swipe(center, (height * 0.32).toInt(), center, (height * 0.72).toInt(), 12)
            device.waitForIdle(400)
            device.findObject(selector)?.let { return it }
            reverse += 1
        }
        return device.findObject(selector)
    }

    fun pressBack() {
        device.pressBack()
    }

    fun sleep(millis: Long) = SystemClock.sleep(millis)

    fun screenTexts(): List<String> =
        device.findObjects(By.clazz("android.widget.TextView").pkg(ISOLATED_TARGET_PACKAGE))
            .mapNotNull { it.text?.takeIf(String::isNotBlank) }

    fun string(resource: Int): String = application.getString(resource)

    fun checkpoint(id: String) {
        check(Regex("[A-Za-z0-9._:-]{1,100}").matches(id)) { "Bad checkpoint id: $id" }
        val bundle = Bundle()
        bundle.putString("checkpoint", id)
        bundle.putString("row", args.getString("row") ?: "")
        instrumentation.sendStatus(0, bundle)
    }

    /**
     * Saves a PNG of the current screen only when the driver passed a run token and preset. Missing driver
     * arguments make this a no-op; screenshots never leave the isolated target's cache without the driver.
     */
    fun shot(row: String, step: String) {
        val run = runToken ?: return
        val currentPreset = preset ?: return
        require(SEGMENT.matches(row)) { "Bad row segment: $row" }
        require(SEGMENT.matches(step)) { "Bad step segment: $step" }
        val requestedRow = args.getString("row")
        if (requestedRow != null) require(requestedRow == row) { "Row argument $requestedRow does not match $row" }
        val target = requireIsolated()
        device.waitForIdle(2_000)
        check(device.currentPackageName == ISOLATED_TARGET_PACKAGE) {
            "Refusing a screenshot while ${device.currentPackageName} is in front"
        }
        val image = instrumentation.uiAutomation.takeScreenshot() ?: error("The screen could not be captured")
        try {
            val cache = target.cacheDir.canonicalFile
            val directory = File(cache, "parity/$run/$currentPreset/$row").canonicalFile
            check(directory.path.startsWith(cache.path + File.separator)) { "Screenshot path escapes the cache" }
            if (!directory.isDirectory && !directory.mkdirs()) error("Could not create $directory")
            val file = File(directory, "$step.png")
            FileOutputStream(file).use { output ->
                check(image.compress(Bitmap.CompressFormat.PNG, 100, output)) { "Could not encode the screenshot" }
            }
            if (file.length() <= 0L) error("The screenshot is empty")
        } finally {
            image.recycle()
        }
    }

    override fun close() {
        val active = scenario
        scenario = null
        appRef = null
        workspaceRef = null
        active?.close()
    }
}
