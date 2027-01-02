package dev.basa.android.library

import java.io.ByteArrayInputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import uniffi.basa_ffi.FfiLargeFile
import uniffi.basa_ffi.FfiPageRef
import uniffi.basa_ffi.FfiVaultFile

class FilesTest {
    private fun ref(id: String, title: String): FfiPageRef =
        FfiPageRef(id = id, title = title, icon = null, path = emptyList(), updatedAt = 0.0)

    private fun disk(path: String, size: ULong, links: List<FfiPageRef> = emptyList()): FfiVaultFile =
        FfiVaultFile(path = path, size = size, modifiedAt = 0.0, linkedFrom = links)

    private fun large(path: String, size: ULong, downloaded: Boolean): FfiLargeFile =
        FfiLargeFile(path = path, size = size, downloaded = downloaded)

    @Test
    fun managedAndDiskRowsSharingAPathKeepLinksAndEvictionRules() {
        val linked = ref("page-1", "Photos")
        val rows = joinFiles(
            large = listOf(
                large("assets/diagram.png", 2_000uL, downloaded = false),
                large("assets/offline.pdf", 5_000uL, downloaded = true),
            ),
            disk = listOf(
                disk("assets/diagram.png", 2_000uL, listOf(linked)),
                disk("assets/local-only.txt", 40uL, listOf(ref("page-2", "Note"))),
            ),
            largeOnly = false,
        )

        val diagram = rows.single { it.path == "assets/diagram.png" }
        assertEquals(listOf(linked), diagram.links)
        assertFalse(diagram.local)
        assertFalse(diagram.removable)

        val offline = rows.single { it.path == "assets/offline.pdf" }
        assertTrue(offline.local)
        assertTrue(offline.removable)

        val unmanaged = rows.single { it.path == "assets/local-only.txt" }
        assertEquals("local-only.txt", unmanaged.name)
        assertEquals("assets", unmanaged.folder)
        assertTrue(unmanaged.local)
        assertFalse(unmanaged.removable)
    }

    @Test
    fun largeOnlyLeavesOutUnmanagedDiskRows() {
        val rows = joinFiles(
            large = listOf(large("assets/diagram.png", 2_000uL, downloaded = false)),
            disk = listOf(
                disk("assets/diagram.png", 2_000uL, listOf(ref("page-1", "Photos"))),
                disk("assets/local-only.txt", 40uL),
            ),
            largeOnly = true,
        )

        assertEquals(listOf("assets/diagram.png"), rows.map { it.path })
    }

    @Test
    fun filterMatchesAnyPartOfThePathIgnoringCase() {
        val rows = joinFiles(
            large = emptyList(),
            disk = listOf(
                disk("Assets/Diagram.PNG", 2_000uL),
                disk("notes/Readme.md", 10uL),
            ),
            largeOnly = false,
        )

        assertEquals(listOf("Assets/Diagram.PNG"), filterFiles(rows, "DIAGRAM").map { it.path })
        assertEquals(listOf("notes/Readme.md"), filterFiles(rows, "notes/").map { it.path })
        assertEquals(rows, filterFiles(rows, "  "))
    }

    @Test
    fun naturalNameSortCountsNumbersAndSizeSortBreaksTiesByName() {
        val rows = joinFiles(
            large = emptyList(),
            disk = listOf(
                disk("a/photo10.jpg", 1_000uL),
                disk("a/photo2.jpg", 3_000uL),
                disk("b/photo2.jpg", 3_000uL),
            ),
            largeOnly = false,
        )

        assertEquals(
            listOf("a/photo2.jpg", "b/photo2.jpg", "a/photo10.jpg"),
            sortFiles(rows, bySize = false).map { it.path },
        )
        assertEquals(
            listOf("a/photo2.jpg", "b/photo2.jpg", "a/photo10.jpg"),
            sortFiles(rows, bySize = true).map { it.path },
        )
    }

    @Test
    fun sizeSortPutsLargerFilesFirstAndUsesNaturalNameForEqualSizes() {
        val rows = joinFiles(
            large = emptyList(),
            disk = listOf(
                disk("a/file10.txt", 10uL),
                disk("a/file2.txt", 10uL),
                disk("a/large.bin", 90uL),
            ),
            largeOnly = false,
        )

        assertEquals(
            listOf("a/large.bin", "a/file2.txt", "a/file10.txt"),
            sortFiles(rows, bySize = true).map { it.path },
        )
    }

    @Test
    fun importNameValidationRejectsPathsAndDotNamesButAllowsMissingNamesToBeGenerated() {
        assertNull(validateImportName(null))
        assertNull(validateImportName("   "))
        assertEquals(ImportNameResult.Safe("photo.jpg"), validateImportName(" photo.jpg "))

        for (bad in listOf("../secret.txt", "a/b.txt", "a\\b.txt", "bad\u0000name.txt", ".", "..", ".hidden")) {
            assertTrue(
                "expected $bad to be rejected",
                validateImportName(bad) is ImportNameResult.Invalid,
            )
        }
    }

    @Test
    fun pageImportPathAlwaysEndsWithMarkdownExtension() {
        assertEquals("notes.md", pageImportPath("notes.md"))
        assertEquals("notes.md", pageImportPath("notes.markdown"))
        assertEquals("notes.md", pageImportPath("notes.txt"))
        assertEquals("Notes.md", pageImportPath("Notes.MD"))
        assertEquals("a.b.md", pageImportPath("a.b.Md"))
    }

    @Test
    fun strictUtf8RejectsMalformedBytes() {
        assertEquals("안녕\n", decodeStrictUtf8("안녕\n".toByteArray(Charsets.UTF_8)))
        assertNull(decodeStrictUtf8(byteArrayOf(0xC3.toByte(), 0x28)))
    }

    @Test
    fun attachmentReadBoundsActualBytesEvenWithoutADeclaredSize() {
        val data = ByteArray(9_000) { (it % 251).toByte() }
        val bytes = readAttachmentBytes(ByteArrayInputStream(data), declaredSize = null)
        assertTrue(data.contentEquals(bytes))

        try {
            readAttachmentBytes(ByteArrayInputStream(ByteArray(2_048)), declaredSize = null, limit = 1_024)
            fail("expected the actual byte count to be capped")
        } catch (_: ImportLimitException) {
            // Expected: the bound follows the stream, not the declared size.
        }

        try {
            readAttachmentBytes(ByteArrayInputStream(ByteArray(0)), declaredSize = 2_048, limit = 1_024)
            fail("expected the declared size to be checked before reading")
        } catch (_: ImportLimitException) {
            // Expected.
        }
    }
}
