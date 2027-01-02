package dev.basa.android.app

import org.junit.Assert.assertEquals
import org.junit.Test

class WorkspaceActionsTest {
    private fun summary(hasFile: Boolean, vararg commands: org.json.JSONObject) =
        withPageFiles(commands.toList()) { hasFile }.map { command ->
            command.getString("type") + if (command.has("folder")) ":" + command.getBoolean("folder") else ""
        }

    @Test
    fun aFolderWithoutAPageFileGetsOneBeforeItsFieldsAreWritten() {
        assertEquals(listOf("page.setFolder:true", "page.setIcon"), summary(false, iconCommand("a", "x")))
        assertEquals(listOf("page.setFolder:true", "page.setFolder:false"), summary(false, folderCommand("a", false)))
        assertEquals(
            listOf("page.setFolder:true", "page.setCover", "page.setFavorite"),
            summary(false, coverCommand("a", null), favoriteCommand("a", true)),
        )
    }

    @Test
    fun pagesWithAFileAndBatchesThatAlreadyCreateItAreLeftAlone() {
        assertEquals(listOf("page.setIcon"), summary(true, iconCommand("a", "x")))
        assertEquals(
            listOf("page.setFolder:true", "page.setCover"),
            summary(false, folderCommand("a", true), coverCommand("a", "y")),
        )
    }
}
