package io.github.georgexie2333.usque

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class NetworkSettingsObservationTest {
    @Test
    fun flagsAreReusedOnlyForTheSameProfileInstanceInTheSameGeneration() {
        val flags = NetworkSettingsFlags()
        val confirmed = """{"mode":"vpn","kill_switch":true}"""
        val requested = """{"mode":"vpn","frontends":{"tunnel":false},"kill_switch":false}"""
        val first = requireNotNull(flags.read(7, confirmed))
        assertTrue(first.tunnel)
        assertTrue(first.killSwitch)
        assertSame(first, flags.read(7, confirmed))
        val pending = requireNotNull(flags.read(7, requested))
        assertFalse(pending.tunnel)
        assertFalse(pending.killSwitch)
        val rolledBack = requireNotNull(flags.read(7, confirmed))
        assertTrue(rolledBack.tunnel)
        assertTrue(rolledBack.killSwitch)
        assertNotSame(rolledBack, flags.read(8, confirmed))
        val active = flags.read(8, confirmed)
        assertNotSame(active, flags.read(8, String(confirmed.toCharArray())))
        assertNull(flags.read(9, null))
    }

    @Test
    fun aBlockedObservationKeepsOnlyTheNewestIdenticalTailAndRespectsAllBarriers() {
        val executor = NetworkSettingsExecutor()
        val running = CountDownLatch(1)
        val release = CountDownLatch(1)
        val drained = CountDownLatch(1)
        val order = mutableListOf<String>()
        val profile = """{"id":"stable"}"""
        try {
            executor.observe(7, profile) {
                order += "running"
                running.countDown()
                release.await()
            }
            assertTrue(running.await(5, TimeUnit.SECONDS))
            repeat(24) { index -> executor.observe(7, profile) { order += "pending-$index" } }
            executor.execute { order += "save" }
            executor.observe(7, profile) { order += "after-save" }
            executor.barrier()
            executor.observe(7, profile) { order += "after-reconfigure" }
            executor.observe(7, null) { order += "failed" }
            executor.execute { order += "reset" }
            executor.observe(7, profile) { order += "after-reset" }
            executor.observe(8, profile) { order += "replacement-session" }
            executor.observe(8, String(profile.toCharArray())) { order += "replacement-profile" }
            executor.execute { drained.countDown() }
            release.countDown()
            assertTrue(drained.await(5, TimeUnit.SECONDS))
            assertEquals(31L, executor.observations)
            assertEquals(23L, executor.coalesced)
            assertEquals(
                listOf(
                    "running",
                    "pending-23",
                    "save",
                    "after-save",
                    "after-reconfigure",
                    "failed",
                    "reset",
                    "after-reset",
                    "replacement-session",
                    "replacement-profile",
                ),
                order,
            )
        } finally {
            release.countDown()
            executor.shutdownNow()
        }
    }

    @Test
    fun observationCommandsCarryPriorVersionOnlyForConfirmedRuntimeProfiles() {
        val version = NetworkSettingsPublication.Version("epoch", 22)
        val profile = """{"name":"quoted \"network\"","routing":{"rules":[]}}"""

        fun command(
            raw: String? = profile,
            failed: String? = null,
            unconfirmed: Boolean = false,
        ) = JSONObject(NetworkSettingsObservation(7, raw, failed, unconfirmed, version).command())

        val observe = command()
        assertEquals("observe", observe.getString("command"))
        assertEquals("7", observe.getString("session_id"))
        assertEquals("quoted \"network\"", observe.getJSONObject("profile").getString("name"))
        assertFalse(observe.getBoolean("applying"))
        assertFalse(observe.getBoolean("unconfirmed"))
        assertEquals(22L, observe.getJSONObject("previous_observation").getLong("sequence"))
        assertFalse(command(unconfirmed = true).has("previous_observation"))
        val stopped = command(raw = null)
        assertTrue(stopped.isNull("profile"))
        assertFalse(stopped.has("previous_observation"))
        val failed = command(failed = "op")
        assertEquals("failed", failed.getString("command"))
        assertEquals("op", failed.getString("operation_id"))
        assertFalse(failed.has("previous_observation"))
        assertFalse(failed.has("profile"))
    }

    @Test
    fun aVersionHintCannotPushAnOtherwiseValidObservationPastTheJniLimit() {
        val version = NetworkSettingsPublication.Version("00000000-0000-4000-8000-00000000000a", 22)
        val empty = NetworkSettingsObservation(7, """{"name":""}""", null, false, null).command()
        val room = LargeIpcPayload.MAX_PROFILE_BYTES - empty.toByteArray().size
        for (unit in listOf("a", "測")) {
            val name = unit.repeat(room / unit.toByteArray().size)
            val profile = """{"name":"$name"}"""
            val request = NetworkSettingsObservation(7, profile, null, false, version).command()
            assertTrue(request.toByteArray().size <= LargeIpcPayload.MAX_PROFILE_BYTES)
            assertFalse(JSONObject(request).has("previous_observation"))
        }
    }

    @Test
    fun newSavesAndCancellationsInvalidatePassiveCompletions() {
        val tracker = NetworkSettingsApplicationTracker()
        val idle = tracker.latestToken
        val token = tracker.begin(7)
        assertFalse(tracker.isLatest(idle))
        tracker.finish(token, 7)
        assertTrue(tracker.isLatest(token))
        tracker.cancel()
        assertFalse(tracker.isLatest(token))
    }
}
