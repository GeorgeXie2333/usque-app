package io.github.georgexie2333.usque

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ServiceForegroundStateTest {
    private val calls = mutableListOf<String>()

    private fun state(refuseEnter: Boolean = false) =
        ServiceForegroundState(
            enter = { status ->
                if (refuseEnter) throw IllegalStateException("foreground start not allowed")
                calls += "enter:$status"
            },
            leave = { calls += "leave" },
        )

    @Test
    fun idleRejectedStartEntersForegroundBeforeLeaving() {
        val foreground = state()

        foreground.acknowledgeStart { "Usque VPN" }

        assertEquals(listOf("enter:Usque VPN", "leave"), calls)
        assertFalse(foreground.active)
    }

    @Test
    fun liveSessionNotificationIsNeitherReplacedNorRemoved() {
        val foreground = state()
        foreground.promote("Connected")
        calls.clear()

        foreground.acknowledgeStart { error("A foreground session needs no acknowledgement") }

        assertEquals(emptyList<String>(), calls)
        assertTrue(foreground.active)
    }

    @Test
    fun refusedPlainStartPromotionLeavesServiceIdle() {
        val foreground = state(refuseEnter = true)

        foreground.acknowledgeStart { "Usque VPN" }

        assertEquals(emptyList<String>(), calls)
        assertFalse(foreground.active)
    }

    @Test
    fun demotedSessionMustAcknowledgeTheNextStartAgain() {
        val foreground = state()
        foreground.promote("Preparing")
        foreground.demote()
        calls.clear()

        foreground.acknowledgeStart { "Disconnecting" }

        assertEquals(listOf("enter:Disconnecting", "leave"), calls)
        assertFalse(foreground.active)
    }
}
