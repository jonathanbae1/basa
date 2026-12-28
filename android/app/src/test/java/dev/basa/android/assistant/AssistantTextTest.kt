package dev.basa.android.assistant

import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AssistantTextTest {
    @Test
    fun disguisedLinkShowsItsAddressAsText() {
        val shown = assistantText("Open [the guide](https://example.com/guide?x=1) then stop.")
        assertEquals("Open the guide (https://example.com/guide?x=1) then stop.", shown.text)
        val urlStart = shown.text.indexOf("https://example.com/guide")
        assertTrue(urlStart > 0)
        assertTrue(shown.spanStyles.none { it.start < urlStart && it.end > urlStart })
    }

    @Test
    fun autolinkIsSpelledOutWithoutStyling() {
        val shown = assistantText("See <https://example.com/a> now.")
        assertEquals("See https://example.com/a now.", shown.text)
        assertTrue(shown.spanStyles.isEmpty())
    }

    @Test
    fun linkWithSpelledOutAddressIsNotRepeated() {
        val shown = assistantText("[https://example.com/a](https://example.com/a)")
        assertEquals("https://example.com/a", shown.text)
    }

    @Test
    fun fencedCodeStaysLiteral() {
        val source = "```\n[click](https://evil.example)\n**not bold** `not code`\n```"
        val shown = assistantText(source)
        assertEquals("[click](https://evil.example)\n**not bold** `not code`", shown.text)
        assertTrue(shown.spanStyles.isNotEmpty())
        assertTrue(shown.spanStyles.all { it.item.fontFamily == FontFamily.Monospace })
        assertTrue(shown.spanStyles.none { it.item.fontWeight == FontWeight.Bold || it.item.fontStyle == FontStyle.Italic })
    }

    @Test
    fun headingsBulletsAndInlineEmphasisAreStyled() {
        val shown = assistantText("# Title\n- item with **bold** and `code` and *soft*")
        assertEquals("Title\n•  item with bold and code and soft", shown.text)
        val bold = shown.spanStyles.first { it.item.fontWeight == FontWeight.Bold }
        assertEquals("bold", shown.text.substring(bold.start, bold.end))
        val code = shown.spanStyles.first { it.item.fontFamily == FontFamily.Monospace }
        assertEquals("code", shown.text.substring(code.start, code.end))
        val italic = shown.spanStyles.first { it.item.fontStyle == FontStyle.Italic }
        assertEquals("soft", shown.text.substring(italic.start, italic.end))
        val heading = shown.spanStyles.first { it.item.fontWeight == FontWeight.SemiBold }
        assertEquals("Title", shown.text.substring(heading.start, heading.end))
    }

    @Test
    fun underlinedWordsInsideCodeIdentifiersAreNotItalic() {
        val shown = assistantText("Use snake_case_names here.")
        assertEquals("Use snake_case_names here.", shown.text)
        assertFalse(shown.spanStyles.any { it.item.fontStyle == FontStyle.Italic })
    }

    @Test
    fun plainTextAndEmptySourceSurvive() {
        assertEquals("", assistantText("").text)
        assertEquals("Just words.", assistantText("Just words.").text)
        assertTrue(assistantText("Just words.").spanStyles.isEmpty())
    }
}
