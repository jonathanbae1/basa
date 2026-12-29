package dev.basa.android

import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.basa.android.shell.Route
import dev.basa.android.shell.Tab
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class DailyUseTest {
    private val journey = Journey()

    private val token get() = journey.token

    @Before
    fun launch() {
        requireIsolated()
        journey.launch()
        val id = runBlocking { journey.application.createWorkspace("Daily ${journey.token}") }
        runBlocking { journey.application.switchWorkspace(id) }
        journey.waitFor("the fresh test workspace") {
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
        journey.waitFor("the home tab") {
            journey.currentRoute() == Route.Home && journey.currentSheet() == null
        }
    }

    @After
    fun close() = journey.close()

    private fun openDrawer() {
        journey.tapDesc(journey.string(R.string.foundation_accessibility_menu))
        journey.waitFor("drawer open") { journey.hasDesc(journey.string(R.string.foundation_accessibility_close_menu)) }
        // A touch on the moving drawer holds it instead of pressing a row, so wait until it rests.
        var left: Int? = null
        var since = 0L
        journey.waitFor("drawer at rest") {
            val now = journey.textLeft(journey.string(R.string.home_drawer_calendar))
            if (now == null || now != left) since = SystemClock.elapsedRealtime()
            left = now
            now != null && SystemClock.elapsedRealtime() - since > 700L
        }
        journey.awaitText(journey.string(R.string.home_drawer_templates))
    }

    private fun openCapture() {
        journey.tapDesc(journey.string(R.string.foundation_accessibility_capture))
        journey.awaitText(journey.string(R.string.assist_quick_capture))
    }

    private fun saveCapture() {
        journey.waitFor("capture save enabled") { journey.controlState(journey.string(R.string.assist_save)).enabled }
        journey.tapText(journey.string(R.string.assist_save))
        journey.awaitText(journey.string(R.string.assist_capture_save_title))
        journey.tapText(journey.string(R.string.assist_save))
        journey.waitForEditor("capture saved") {
            !journey.hasText(journey.string(R.string.assist_quick_capture)) &&
                !journey.hasText(journey.string(R.string.assist_capture_save_title))
        }
    }

    private fun tab(label: String, expected: String) {
        journey.tapText(label)
        journey.awaitText(expected)
    }

    private fun pageTree() = runBlocking { journey.workspace.perform { it.pageTree() } }

    private fun closeSettingsSheet() {
        val done = journey.string(R.string.foundation_done)
        var tries = 0
        while (tries++ < 4) {
            if (journey.hasText(done)) {
                journey.tapText(done)
                journey.waitFor("settings closed") {
                    !journey.hasText(journey.string(R.string.settings_title)) && !journey.hasDesc("Close sheet")
                }
                return
            }
            journey.pressBack()
            runCatching { journey.awaitText(done, 1_500L) }
        }
        error("Settings sheet has no Done control")
    }

    @Test
    fun disconnected() {
        openDrawer()
        journey.tapText(journey.string(R.string.settings_title))
        journey.awaitText(journey.string(R.string.settings_search))
        journey.fill("Assistant")
        journey.finishInput()
        journey.tapTextBeside(journey.string(R.string.settings_assistant_not_set_up), journey.string(R.string.settings_assistant))
        journey.awaitText(journey.string(R.string.assist_choose_service_title))
        journey.tapText(journey.string(R.string.assist_service_other_title))
        journey.awaitText(journey.string(R.string.assist_check_connection))
        assertFalse("blank address leaves Check connection enabled", journey.controlState(journey.string(R.string.assist_check_connection)).enabled)
        assertFalse("blank address leaves Save enabled", journey.controlState(journey.string(R.string.assist_save)).enabled)

        // Leave Assistant settings, close the sheet, and check the meeting consent gate.
        closeSettingsSheet()
        openDrawer()
        journey.tapText(journey.string(R.string.home_drawer_meetings))
        journey.waitFor("Meetings route") { journey.currentRoute() == Route.Meetings }
        journey.awaitText(journey.string(R.string.meetings_record_a_meeting))
        for (round in 0 until 2) {
            journey.tapText(journey.string(R.string.meetings_record_a_meeting))
            journey.awaitText(journey.string(R.string.meetings_consent))
            val consent = journey.controlState(journey.string(R.string.meetings_consent))
            assertEquals("consent must start off", false, consent.checked)
            assertFalse("record must be disabled without consent", journey.controlState(journey.string(R.string.meetings_start)).enabled)
            journey.pressBack()
            journey.awaitTextGone(journey.string(R.string.meetings_consent))
        }
        journey.tapText(journey.string(R.string.foundation_tab_home))
        journey.waitFor("Home tab") {
            journey.currentRoute() == Route.Home && !journey.onMain { journey.workspace.navigator.navigating }
        }

        openDrawer()
        journey.tapText(journey.string(R.string.home_drawer_assistant))
        journey.waitFor("assistant sheet") { journey.currentSheet() is dev.basa.android.shell.Sheet.Assistant }
        journey.awaitText(journey.string(R.string.assist_choose_model))
        assertFalse("no microphone prompt just visiting", journey.hasText("While using the app"))
        journey.pressBack()
        journey.awaitTextGone(journey.string(R.string.assist_choose_model))
    }

    @Test
    fun personalToday() {
        val title = "Check draft $token"
        journey.tapText(journey.string(R.string.foundation_tab_tasks))
        journey.awaitText(journey.string(R.string.tasks_quick_hint))
        journey.fill("$title today")
        journey.pressEnter()
        val complete = journey.string(R.string.tasks_complete_task).let { journey.application.getString(R.string.tasks_complete_task, title) }
        journey.awaitDesc(complete)
        journey.awaitText(title)

        journey.close()
        journey.launch()
        openDrawer()
        journey.tapText(journey.string(R.string.home_drawer_calendar))
        journey.awaitDesc(complete)
        journey.awaitText(title)

        journey.tapDesc(complete)
        journey.awaitDescGone(complete)
        journey.tapText(journey.string(R.string.tasks_undo))
        journey.awaitDesc(complete)
        journey.tapText(title)
        journey.awaitText(journey.string(R.string.tasks_edit_task))
        assertEquals(title, journey.field(0).text)
        journey.pressBack()
    }

    @Test
    fun reschedulePageTask() {
        val name = "Bring map $token"
        openCapture()
        journey.tapText(journey.string(R.string.assist_task))
        journey.fill(name)
        saveCapture()
        journey.tapText(journey.string(R.string.foundation_tab_tasks))
        journey.awaitText(journey.string(R.string.tasks_title))
        journey.tapDesc(journey.string(R.string.tasks_search))
        journey.fill(name)
        val complete = journey.application.getString(R.string.tasks_complete_task, name)
        journey.awaitDesc(complete)
        journey.tapTextBeside(name, journey.string(R.string.tasks_schedule))
        journey.awaitText(journey.string(R.string.tasks_date_tomorrow))
        journey.tapText(journey.string(R.string.tasks_date_tomorrow))
        journey.awaitText(journey.string(R.string.foundation_done))
        journey.tapText(journey.string(R.string.foundation_done))
        journey.awaitTextGone(journey.string(R.string.foundation_done))
        journey.tapDesc(journey.string(R.string.tasks_close_search))
        journey.awaitDesc(complete)

        journey.tapDesc(complete)
        journey.awaitDescGone(complete)
        journey.tapText(journey.string(R.string.tasks_undo))
        journey.awaitDesc(complete)
        journey.tapDesc(complete)
        journey.awaitDescGone(complete)
        journey.tapDesc(journey.string(R.string.tasks_show))
        journey.tapText(journey.string(R.string.tasks_scope_completed))
        journey.awaitDesc(journey.application.getString(R.string.tasks_reopen_task, name))

        // The same task is a checkbox in the page that owns it.
        val pageId = journey.onMain { journey.workspace.tasks.firstOrNull { it.text.contains(name) }?.pageId }
        assertNotNull("captured task has no source page", pageId)
        journey.openPage(pageId!!)
        journey.waitForEditorReady()
        journey.waitForEditor("the task checkbox in the source page") {
            journey.js("!!document.querySelector('.ProseMirror input[type=checkbox]')") == true
        }
        val clicked = journey.js(
            """(() => {
              const box = document.querySelector('.ProseMirror input[type=checkbox]');
              if (!box) return false;
              box.click();
              return true;
            })()""",
        )
        assertEquals(true, clicked)
        journey.waitForEditor("the source task to complete") {
            runCatching { journey.markdown(pageId).contains("[x]", ignoreCase = true) }.getOrDefault(false)
        }
    }

    @Test
    fun starter() {
        openDrawer()
        journey.tapText(journey.string(R.string.home_drawer_templates))
        journey.awaitText(journey.string(R.string.library_starter_all_categories))
        journey.awaitText(journey.string(R.string.library_starter_project_brief))
        val before = journey.onMain { journey.workspace.pages.map { it.id }.toSet() }
        val generation = journey.onMain { journey.workspace.generation }
        journey.tapText(journey.string(R.string.library_starter_project_brief))
        journey.awaitText(journey.string(R.string.library_starter_create))
        journey.tapDesc(journey.string(R.string.library_close))
        journey.awaitText(journey.string(R.string.library_starter_all_categories))
        journey.awaitText(journey.string(R.string.library_starter_project_brief))
        assertEquals("closing a starter preview changed pages", before, journey.onMain { journey.workspace.pages.map { it.id }.toSet() })
        assertEquals("closing a starter preview wrote to the vault", generation, journey.onMain { journey.workspace.generation })

        journey.tapText(journey.string(R.string.library_starter_project_brief))
        journey.awaitText(journey.string(R.string.library_starter_create))
        journey.tapText(journey.string(R.string.library_starter_create))
        journey.waitForEditor("created starter editor") {
            val current = journey.onMain { journey.workspace.editorPageId }
            current != null && current !in before
        }
        journey.waitForEditorReady()
        val created = journey.onMain { journey.workspace.editorPageId }!!
        val after = journey.onMain { journey.workspace.pages.map { it.id }.toSet() }
        assertEquals("create must add the starter's three pages", before.size + 3, after.size)
        journey.waitForEditor("the created page has resolved content") {
            journey.js(
                """(() => {
                  const root = document.querySelector('.ProseMirror');
                  const text = root ? root.textContent || '' : '';
                  return text.trim().length > 20 && !text.includes('{{date');
                })()""",
            ) == true
        }
        val markdown = journey.markdown(created)
        assertTrue("the created page body is empty", markdown.isNotBlank())
        assertFalse("the created page kept an unresolved date token", markdown.contains("{{date"))

        journey.tapDesc(journey.string(R.string.foundation_accessibility_back))
        journey.awaitText(journey.string(R.string.library_starter_all_categories))
        journey.awaitText(journey.string(R.string.library_starter_project_brief))
        journey.openPage(created)
        journey.waitForEditorReady()
        journey.waitForEditor("the reopened starter page keeps its content") {
            journey.js("(() => { const r = document.querySelector('.ProseMirror'); return !!r && (r.textContent || '').trim().length > 20; })()") == true
        }
        assertFalse("reopened page kept an unresolved date token", journey.markdown(created).contains("{{date"))
    }

    @Test
    fun captureAndFind() {
        openCapture()
        assertFalse("blank capture can be saved", journey.controlState(journey.string(R.string.assist_save)).enabled)
        val text = "Blue heron $token"
        journey.fill(text)
        saveCapture()

        journey.close()
        journey.launch()
        journey.tapDesc(journey.string(R.string.foundation_tab_search))
        journey.awaitText(journey.string(R.string.home_search_placeholder))
        assertFalse("Search auto-focused its field", journey.keyboardVisible())
        journey.fill(text)
        journey.finishInput()
        journey.awaitText(text)
        assertTrue("expected one search match", journey.hasText(journey.string(R.string.home_search_match_one)))
        journey.tapText(text)
        journey.waitForEditorReady()
        journey.waitForEditor("the opened note body") {
            journey.js(
                "(() => { const r = document.querySelector('.ProseMirror'); return !!r && (r.textContent || '').includes(${org.json.JSONObject.quote(text)}); })()",
            ) == true
        }
        assertFalse("opening a saved note raised the keyboard", journey.keyboardVisible())
    }

    @Test
    fun nestedCapture() {
        val parentTitle = "Folder $token"
        val childTitle = "Nested $token"
        openCapture()
        journey.fill(parentTitle)
        saveCapture()
        val parentId = pageTree().firstOrNull { it.title == parentTitle }?.id
        assertNotNull("parent page was not created", parentId)

        openCapture()
        val saveIn = journey.string(R.string.assist_save_in) + ", " + journey.string(R.string.assist_top_level)
        journey.tapDesc(saveIn)
        journey.awaitText(journey.string(R.string.assist_save_in))
        journey.fill(parentTitle, 0)
        journey.finishInput()
        journey.awaitText(parentTitle)
        journey.tapText(parentTitle)
        journey.awaitDesc(journey.string(R.string.assist_save_in) + ", " + parentTitle)
        journey.fill(childTitle, 0)
        saveCapture()
        journey.tapText(journey.string(R.string.assist_open))

        journey.waitForEditor("the child page to open") { journey.workspace.editorPageId != null }
        journey.waitForEditorReady()
        val child = pageTree().firstOrNull { it.title == childTitle }
        assertNotNull("child page was not created", child)
        assertEquals("child is not inside the chosen parent", parentId, child!!.parentId)

        journey.pressBack()
        journey.awaitDesc(journey.string(R.string.foundation_accessibility_menu))
        openDrawer()
        val expand = journey.application.getString(R.string.home_drawer_expand, parentTitle)
        val collapse = journey.application.getString(R.string.home_drawer_collapse, parentTitle)
        journey.awaitDesc(expand)
        assertEquals(journey.string(R.string.home_drawer_collapsed), journey.stateDescription(expand))
        journey.tapDesc(expand)
        journey.awaitDesc(collapse)
        journey.tapDesc(collapse)
        journey.awaitDesc(expand)
        journey.pressBack()
        journey.awaitDescGone(expand)
        openDrawer()
        journey.awaitDesc(expand)
        assertEquals("drawer reopened expanded", journey.string(R.string.home_drawer_collapsed), journey.stateDescription(expand))
    }

    @Test
    fun searchAndBack() {
        val query = "Compass $token"
        val title = "$query body"
        openCapture()
        journey.fill(title)
        saveCapture()
        journey.tapDesc(journey.string(R.string.foundation_tab_search))
        journey.awaitText(journey.string(R.string.home_search_placeholder))

        assertFalse("Search auto-focused its field", journey.keyboardVisible())
        journey.fill(query)
        journey.finishInput()
        journey.awaitText(title)
        journey.tapText(title)
        journey.waitForEditorReady()
        journey.pressBack()
        journey.awaitText(title)
        assertEquals(query, journey.field(0).text)
        journey.tapText(title)
        journey.waitForEditorReady()
        journey.pressBack()
        journey.awaitText(title)
        journey.awaitKeyboard(false)

        // Tabs work both ways and the Inbox filter operates.
        journey.tapText(journey.string(R.string.foundation_tab_home))
        journey.awaitText(journey.string(R.string.foundation_drawer_home))
        journey.tapText(journey.string(R.string.foundation_tab_tasks))
        journey.awaitText(journey.string(R.string.tasks_quick_hint))
        journey.tapText(journey.string(R.string.foundation_tab_inbox))
        journey.awaitText(journey.string(R.string.inbox_cleared))
        journey.tapText(journey.string(R.string.inbox_cleared))
        journey.awaitText(journey.string(R.string.inbox_no_cleared))
        journey.tapText(journey.string(R.string.inbox_unread))
        journey.awaitText(journey.string(R.string.inbox_all_caught_up))
        journey.tapDesc(journey.string(R.string.foundation_tab_search))
        journey.awaitText(title)

        // Keyboard Done restores the tabs and capture button.
        journey.field(0).click()
        journey.awaitKeyboard(true)
        journey.pressEnter()
        journey.awaitKeyboard(false)
        journey.awaitText(journey.string(R.string.foundation_tab_tasks))
        journey.awaitDesc(journey.string(R.string.foundation_accessibility_capture))

        // Settings search narrows to Trash, and dismissing returns to the retained Search screen.
        openDrawer()
        journey.tapText(journey.string(R.string.settings_title))
        journey.awaitText(journey.string(R.string.settings_search))
        journey.fill(journey.string(R.string.settings_trash))
        journey.finishInput()
        journey.awaitText(journey.string(R.string.settings_trash))
        assertFalse("Files still matches a Trash search", journey.hasText(journey.string(R.string.settings_files)))
        closeSettingsSheet()
        journey.awaitText(title)
        assertEquals("the Search screen did not retain its query", query, journey.field(0).text)
        assertFalse("Search refocused after closing Settings", journey.keyboardVisible())
    }
}
