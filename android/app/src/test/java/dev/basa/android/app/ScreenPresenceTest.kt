package dev.basa.android.app

import org.junit.Assert.assertEquals
import org.junit.Test

class ScreenPresenceTest {
    private var entered = 0
    private var left = 0

    @Test
    fun aProcessWithoutAScreenNeverEntersTheForeground() {
        val presence = ScreenPresence()
        presence.ifShown { entered++ }
        assertEquals(0, entered)
    }

    @Test
    fun activationFinishingAfterTheUserLeftStaysInTheBackground() {
        val presence = ScreenPresence()
        presence.started()
        presence.stopped()
        presence.ifShown { entered++ }
        assertEquals(0, entered)
    }

    @Test
    fun aDepartureThatFinishesAfterTheUserReturnedLeavesNothing() {
        val presence = ScreenPresence()
        presence.started()
        presence.stopped()
        presence.started()
        presence.ifHidden { left++ }
        presence.ifShown { entered++ }
        assertEquals(0, left)
        assertEquals(1, entered)
    }
}
