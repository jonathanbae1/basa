package dev.basa.android.folders

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FolderArtTest {
    private fun packedString(art: FolderArt, cols: Int, rows: Int): String {
        val cells = coverCells(art, cols, rows)
        return cells.joinToString(",") { cell ->
            "${cellLevel(cell)}${cellTone(cell).ordinal}"
        }
    }

    @Test
    fun encodeAndParseRoundTripForEverySceneAndInk() {
        for (ink in FolderInk.entries) {
            for (scene in FolderScene.entries) {
                val art = FolderArt(scene, ink, 0x0a1b2c3du)
                val encoded = art.encode()
                assertEquals(art, FolderArt.parse(encoded))
                assertEquals(art, FolderArt.parseLayoutEntry("cover_$encoded"))
                assertEquals("cover_$encoded", art.layoutEntry())
            }
        }
        assertNull(FolderArt.parseLayoutEntry("cover_ridge_pixel_1_2"))
        assertNull(FolderArt.parseLayoutEntry("cover_cave_pixel_00000001"))
        assertNull(FolderArt.parseLayoutEntry("pages"))
        assertNotNull(FolderArt.parseLayoutEntry("cover_weave_text_0A1B2C3D"))
    }

    @Test
    fun automaticFollowsTheFolderIdLikeTheDesktop() {
        val first = FolderArt.automatic("folder-1")
        assertEquals(FolderScene.Weave, first.scene)
        assertEquals(FolderInk.Pixel, first.ink)
        assertEquals(0x0dfd1a33u, first.seed)
        val second = FolderArt.automatic("notes")
        assertEquals(FolderScene.Shore, second.scene)
        assertEquals(0x83815ecau, second.seed)
        assertEquals(first, FolderArt.automatic("folder-1"))
        assertEquals(FolderInk.Pixel, FolderArt.automatic("notes").ink)
    }

    @Test
    fun pixelRidgeMatchesDesktopCells() {
        val art = FolderArt(FolderScene.Ridge, FolderInk.Pixel, 0xb08ab118u)
        val expected = "00,00,00,00,00,00,00,00,00,00,00,00,00,00,00,00,00,74,74,00,00,00,00,00,71,71,71,71,71,71,71,71,71,00,72,01,03,72,72,72,03,73,72,72,02,72,02,72"
        assertEquals(expected, packedString(art, 12, 4))
    }

    @Test
    fun characterOrbitMatchesDesktopCells() {
        val art = FolderArt(FolderScene.Orbit, FolderInk.Character, 0x6c8b23bau)
        val expected = "00,00,00,00,00,00,00,00,00,00,00,00,00,00,54,53,53,42,00,00,00,00,00,00,00,00,00,54,52,32,54,00,00,30,00,00,00,00,00,00,00,00,00,00,00,00,00,00"
        assertEquals(expected, packedString(art, 12, 4))
    }

    @Test
    fun pixelShoreMatchesDesktopCells() {
        val art = FolderArt(FolderScene.Shore, FolderInk.Pixel, 0xe0a623beu)
        val expected = "00,00,00,00,00,00,00,74,00,00,00,00,00,00,00,00,00,00,00,00,00,00,00,00,71,71,71,01,71,01,71,01,71,71,71,71,02,02,02,02,02,72,72,74,02,72,72,72"
        assertEquals(expected, packedString(art, 12, 4))
    }

    @Test
    fun everySceneDrawsAtEveryVisibleSize() {
        for (ink in FolderInk.entries) {
            for (scene in FolderScene.entries) {
                val art = FolderArt(scene, ink, mix(scene.ordinal.toUInt() * 31u + 7u))
                for ((cols, rows) in listOf(75 to 24, 50 to 16, 183 to 30, 36 to 12)) {
                    val cells = coverCells(art, cols, rows)
                    assertEquals(cols * rows, cells.size)
                    val drawn = cells.count { cellLevel(it) > 0 }
                    val share = drawn.toFloat() / cells.size
                    assertTrue("${art.encode()} $cols x $rows: $share", share in 0.04f..0.9f)
                }
            }
        }
    }

    @Test
    fun offersRestoreOpenedArtOnlyAtBatchZero() {
        val folder = "folder-1"
        val automatic = FolderArt.automatic(folder)
        val opened = FolderArt(FolderScene.Skyline, FolderInk.Character, 0x11223344u)
        val first = FolderArt.offers(folder, FolderInk.Character, 0u, opened)
        assertEquals(7, first.size)
        assertEquals(opened, first[FolderScene.Skyline.ordinal])
        assertEquals(FolderInk.Character, first[FolderScene.Ridge.ordinal].ink)
        val automaticFirst = FolderArt.offers(folder, FolderInk.Pixel, 0u, null)
        assertEquals(automatic, automaticFirst[automatic.scene.ordinal])
        val shuffled = FolderArt.offers(folder, FolderInk.Pixel, 2u, automatic)
        assertEquals(FolderArt.choices(FolderInk.Pixel, automatic.seed, 2u), shuffled)
    }
}
