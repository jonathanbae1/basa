package dev.basa.android.folders

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PictureFrameTest {
    private fun framesEqual(expected: Framing, actual: Framing) {
        assertEquals(expected.fit, actual.fit)
        assertEquals(expected.zoom, actual.zoom, 0.0001f)
        assertEquals(expected.x, actual.x, 0.0001f)
        assertEquals(expected.y, actual.y, 0.0001f)
    }

    @Test
    fun fillCoversAndContainFitsTheBox() {
        val fill = placement(400f, 100f, Framing(fit = PictureFit.Fill), 480f, 153.6f)
        assertEquals(614.4f, fill.width, 0.01f)
        assertEquals(153.6f, fill.height, 0.01f)
        assertEquals((480f - 614.4f) * 0.5f, fill.left, 0.01f)
        assertEquals(0f, fill.top, 0.01f)

        val fit = placement(400f, 100f, Framing(fit = PictureFit.Contain), 480f, 153.6f)
        assertEquals(480f, fit.width, 0.01f)
        assertEquals(120f, fit.height, 0.01f)
        assertEquals(0f, fit.left, 0.01f)
        assertEquals((153.6f - 120f) * 0.5f, fit.top, 0.01f)
    }

    @Test
    fun zoomScalesAroundTheSameFractions() {
        val framed = Framing(fit = PictureFit.Fill, zoom = 2f, x = 0.25f, y = 0.75f)
        val placed = placement(400f, 100f, framed, 480f, 153.6f)
        assertEquals(1228.8f, placed.width, 0.01f)
        assertEquals(307.2f, placed.height, 0.01f)
        assertEquals((480f - 1228.8f) * 0.25f, placed.left, 0.01f)
        assertEquals((153.6f - 307.2f) * 0.75f, placed.top, 0.01f)
    }

    @Test
    fun dragClampsWithNegativeSlack() {
        val base = Framing(fit = PictureFit.Fill)
        // The image is wider than the box, so horizontal slack is negative: dragging right moves it right.
        val right = framingMoved(base, 400, 100, 1000f, 0f)
        assertEquals(0f, right.x, 0.0001f)
        val left = framingMoved(base, 400, 100, -1000f, 0f)
        assertEquals(1f, left.x, 0.0001f)
        // Vertically the Fill image exactly covers the box, so there is no room to move.
        val taller = framingMoved(base, 400, 100, 0f, 500f)
        assertEquals(0.5f, taller.y, 0.0001f)
        // Zooming creates vertical overflow again and dragging clamps in both directions.
        val zoomed = base.copy(zoom = 1.25f)
        assertEquals(0f, framingMoved(zoomed, 400, 100, 0f, 1000f).y, 0.0001f)
        assertEquals(1f, framingMoved(zoomed, 400, 100, 0f, -1000f).y, 0.0001f)
        // A small drag moves by the exact fraction of the slack.
        val moved = framingMoved(base, 400, 100, 33.6f, 0f)
        assertEquals(0.25f, moved.x, 0.0001f)
    }

    @Test
    fun containLeavesSlackOnBothSidesAndNudgeUses24PreviewPixels() {
        val base = Framing(fit = PictureFit.Contain)
        // Fit width fills the box so x has no slack; height has 33.6 preview pixels.
        assertEquals(0.5f, framingMoved(base, 400, 100, 100f, 0f).x, 0.0001f)
        val nudgedUp = framingNudged(base, 400, 100, 0f, -1f)
        assertEquals(0f, nudgedUp.y, 0.0001f)
        val clamped = framingNudged(base, 400, 100, 0f, 10f)
        assertEquals(1f, clamped.y, 0.0001f)
        // A square picture in Fit mode has horizontal slack, so a nudge moves exactly 24 preview pixels.
        val nudgedRight = framingNudged(Framing(fit = PictureFit.Contain), 100, 100, 1f, 0f)
        assertEquals(0.5f + 24f / 326.4f, nudgedRight.x, 0.0001f)
        assertEquals(0.5f, nudgedRight.y, 0.0001f)
    }

    @Test
    fun zoomClampsBetweenOneAndFour() {
        framesEqual(Framing(zoom = 1f), framingZoomed(Framing(zoom = 1f), -0.25f))
        assertEquals(1.25f, framingZoomed(Framing(), 0.25f).zoom, 0.0001f)
        assertEquals(4f, framingZoomed(Framing(zoom = 4f), 0.25f).zoom, 0.0001f)
        assertEquals(2.75f, framingZoomed(Framing(zoom = 3f), -0.25f).zoom, 0.0001f)
    }

    @Test
    fun bakedFrameHasTheStoredAspect() {
        val placed = placement(4000f, 3000f, Framing(fit = PictureFit.Fill, zoom = 1.5f, x = 0f, y = 1f), OUT_W.toFloat(), OUT_H.toFloat())
        assertEquals(2250f, placed.width, 0.01f)
        assertEquals(1687.5f, placed.height, 0.01f)
        assertEquals(0f, placed.left, 0.01f)
        assertEquals(480f - 1687.5f, placed.top, 0.01f)
        assertTrue(placed.left <= 0f && placed.top <= 0f)
    }
}
