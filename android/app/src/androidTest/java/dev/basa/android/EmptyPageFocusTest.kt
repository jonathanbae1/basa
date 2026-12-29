package dev.basa.android

import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Tapping the body of an empty page must give the editor real keyboard focus and show the native formatting bar.
 * Appearing of that bar must not clear the web view's focus, or typing with the keyboard goes nowhere.
 */
@RunWith(AndroidJUnit4::class)
class EmptyPageFocusTest {
    private val journey = Journey()

    @After
    fun close() = journey.close()

    @Test
    fun tappingAnEmptyPageKeepsFocusAndAcceptsTypedText() {
        requireIsolated()
        journey.launch()
        val pageId = journey.createBlankPage("Empty focus ${journey.token}")
        journey.openPage(pageId)
        journey.waitForEditorReady()
        journey.waitForEditor("the editor to accept text") {
            journey.js("typeof window.basa === 'object' && !!document.querySelector('.ProseMirror')") == true
        }
        journey.tapEditor()
        journey.waitForEditor("the tapped empty body to have keyboard focus") {
            journey.js(
                "document.hasFocus() && " +
                    "document.querySelector('.ProseMirror')?.classList.contains('ProseMirror-focused') === true",
            ) == true
        }
        journey.awaitText(
            androidx.test.platform.app.InstrumentationRegistry.getInstrumentation().targetContext
                .getString(R.string.foundation_format_insert),
        )
        val connection = journey.inputConnection()
        journey.onInput(connection) { connection.commitText("Typed into the empty page", 1) }
        journey.waitForEditor("the typed text to appear in the empty page") {
            journey.js(
                "(document.querySelector('.ProseMirror')?.textContent || '').includes('Typed into the empty page')",
            ) == true
        }
        journey.flush()
        assertEquals("Typed into the empty page", journey.markdown(pageId).trim())
    }
}
