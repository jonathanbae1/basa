package dev.basa.android.settings

import java.io.File
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class ThemeLibraryTest {
    private fun themeDirectory(): File {
        var directory: File? = File(System.getProperty("user.dir") ?: ".").absoluteFile
        while (directory != null) {
            val candidate = File(directory, "resources/Themes")
            if (candidate.isDirectory) return candidate
            directory = directory.parentFile
        }
        error("resources/Themes was not found")
    }

    private fun readTheme(id: String): JSONObject =
        JSONObject(File(themeDirectory(), "$id.json").readText(Charsets.UTF_8))

    private fun importable(id: String): JSONObject = readTheme(id).put("id", "custom-theme")

    private fun bundledThemes(): List<Palette> =
        buildBundledThemes(
            themeDirectory().listFiles { file -> file.isFile && file.name.endsWith(".json") }
                .orEmpty()
                .sortedBy { it.name }
                .map { JSONObject(it.readText(Charsets.UTF_8)) },
        )

    private fun expectError(block: () -> Unit): ThemeValidationException {
        try {
            block()
        } catch (error: ThemeValidationException) {
            return error
        }
        fail("Expected ThemeValidationException")
        throw AssertionError("unreachable")
    }

    @Test
    fun bundledThemesParseAndPassContrast() {
        val bundled = bundledThemes()
        assertEquals(19, bundled.size)
        assertTrue(bundled.any { it.id == "banana-smoothie" })
        assertTrue(bundled.any { it.id == "seoul-blossom" })
        val families = bundled.map { it.origin?.get("name") ?: "" }
        assertEquals(families.sorted(), families)
        for (theme in bundled) {
            assertTrue(theme.bundled)
            assertNotNull(theme.origin)
            assertEquals(62, theme.tokens.size)
            assertEquals(emptyList<String>(), contrastWarnings(theme))
            val editor = theme.editorJson()
            assertEquals(setOf("id", "name", "appearance", "tokens"), editor.keys().asSequence().toSet())
            assertFalse(editor.has("shell"))
            assertFalse(editor.has("origin"))
        }
        for (index in 0 until bundled.size - 1) {
            val left = bundled[index]
            val right = bundled[index + 1]
            if (left.origin?.get("name") == right.origin?.get("name")) {
                assertFalse(left.appearance == "dark" && right.appearance == "light")
            }
        }
    }

    @Test
    fun missingTokenIsRejected() {
        val bundled = bundledThemes()
        val json = importable("dracula")
        json.getJSONObject("tokens").remove("text")
        val error = expectError { parseTheme(json, bundled) }
        assertEquals(ThemeProblem.MISSING_TOKEN, error.problem)
        assertEquals("text", error.detail)
    }

    @Test
    fun extraTokenIsRejected() {
        val bundled = bundledThemes()
        val json = importable("dracula")
        json.getJSONObject("tokens").put("not-a-token", "#ffffff")
        val error = expectError { parseTheme(json, bundled) }
        assertEquals(ThemeProblem.UNKNOWN_TOKEN, error.problem)
        assertEquals("not-a-token", error.detail)
    }

    @Test
    fun invalidShadowIsRejected() {
        val bundled = bundledThemes()
        val json = importable("dracula")
        json.getJSONObject("tokens").put("shadow-popover", "url(https://example.org)")
        val error = expectError { parseTheme(json, bundled) }
        assertEquals(ThemeProblem.SHADOW, error.problem)
    }

    @Test
    fun shapeAndBundledIdAreRejected() {
        val bundled = bundledThemes()
        assertEquals(ThemeProblem.BUNDLED_ID, expectError { parseTheme(readTheme("dracula"), bundled) }.problem)

        val badId = readTheme("dracula").put("id", "My Theme")
        assertEquals(ThemeProblem.ID, expectError { parseTheme(badId, bundled) }.problem)

        val badFormat = readTheme("dracula").put("id", "custom-theme").put("format", 2)
        assertEquals(ThemeProblem.FORMAT, expectError { parseTheme(badFormat, bundled) }.problem)

        val badAppearance = readTheme("dracula").put("id", "custom-theme").put("appearance", "dim")
        assertEquals(ThemeProblem.APPEARANCE, expectError { parseTheme(badAppearance, bundled) }.problem)

        val badName = readTheme("dracula").put("id", "custom-theme").put("name", "  ")
        assertEquals(ThemeProblem.NAME, expectError { parseTheme(badName, bundled) }.problem)

        val badShell = readTheme("dracula").put("id", "custom-theme")
        badShell.getJSONObject("shell").put("sidebar", "not-a-color")
        val shellError = expectError { parseTheme(badShell, bundled) }
        assertEquals(ThemeProblem.SHELL, shellError.problem)
        assertEquals("sidebar", shellError.detail)

        val badColor = readTheme("dracula").put("id", "custom-theme")
        badColor.getJSONObject("tokens").put("text", "#12345")
        val colorError = expectError { parseTheme(badColor, bundled) }
        assertEquals(ThemeProblem.COLOR, colorError.problem)
        assertEquals("text", colorError.detail)
    }

    @Test
    fun colorsExpandAndUnknownMetadataIsStripped() {
        val bundled = bundledThemes()
        val json = importable("banana-smoothie")
        json.put("ignored", "value")
        val shell = json.getJSONObject("shell")
        shell.put("sidebar", "#123")
        shell.put("unknown-role", "#ffffff")
        val tokens = json.getJSONObject("tokens")
        tokens.put("accent", "#abc")
        tokens.put("hover", "#12345678")
        val origin = json.getJSONObject("origin")
        origin.put("extra", "drop")
        val palette = parseTheme(json, bundled)
        assertEquals("#112233", palette.shell["sidebar"])
        assertFalse(palette.shell.containsKey("unknown-role"))
        assertEquals("#aabbcc", palette.tokens["accent"])
        assertEquals("#12345678", palette.tokens["hover"])
        assertEquals(setOf("name", "url", "license", "copyright"), palette.origin?.keys)
    }

    @Test
    fun alphaChannelIsLastInContrast() {
        val bundled = bundledThemes()
        val json = importable("dracula")
        val tokens = json.getJSONObject("tokens")
        tokens.put("c-red-chip", "#ff000000")
        tokens.put("c-red-chip-text", "#ffffff00")
        val palette = parseTheme(json, bundled)
        assertEquals(
            listOf("c-red-chip-text / c-red-chip: 4.00:1 < 4.5:1"),
            contrastWarnings(palette),
        )
    }

    @Test
    fun invalidImportLeavesSelectionAndFailedReplacementKeepsOldTheme() {
        val bundled = bundledThemes()
        val first = parseTheme(importable("dracula"), bundled)
        val before = Look(mode = "light", active = first, themes = bundled + first)
        val missing = importable("dracula")
        missing.getJSONObject("tokens").remove("text")
        expectError { before.importedTheme(missing, bundled) }
        assertEquals(first, before.active)

        val replacementJson = importable("dracula").put("name", "Custom Night")
        val (after, _) = before.importedTheme(replacementJson, bundled)
        assertEquals("Custom Night", after.active?.name)
        assertEquals(first.id, after.active?.id)
        assertEquals(1, after.themes.count { it.id == first.id })
    }

    @Test
    fun reportsAtMostTwoFailedPairs() {
        val bundled = bundledThemes()
        val json = importable("dracula")
        val tokens = json.getJSONObject("tokens")
        val page = tokens.getString("surface-page")
        tokens.put("text", page)
        tokens.put("text-2", page)
        tokens.put("text-3", page)
        val warnings = contrastWarnings(parseTheme(json, bundled))
        assertEquals(2, warnings.size)
        assertTrue(warnings[0].startsWith("text / surface-page:"))
        assertTrue(warnings[1].startsWith("text-2 / surface-page:"))
    }
}
