package dev.basa.android.editor

import java.io.IOException
import java.util.Base64
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class UploadStageTest {
    @get:Rule val temporary = TemporaryFolder()

    private val bytes = ByteArray(10_000) { (it * 31).toByte() }
    private val encoded = Base64.getEncoder().encodeToString(bytes)

    @Test
    fun piecesCutOnFourCharacterBoundariesRebuildTheFile() {
        val stage = UploadStage(temporary.root)
        stage.begin("import-1")
        for (piece in encoded.chunked(1_024)) stage.append("import-1", piece)
        assertArrayEquals(bytes, stage.file("import-1")!!.readBytes())
    }

    @Test
    fun aFileOverTheLimitIsDiscarded() {
        val stage = UploadStage(temporary.root, limit = 1_000)
        stage.begin("import-1")
        assertThrows(IOException::class.java) { stage.append("import-1", encoded) }
        assertNull(stage.file("import-1"))
        assertThrows(IOException::class.java) { stage.append("import-1", "AAAA") }
    }
}
