package io.github.georgexie2333.usque

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test

class NetworkSettingsPublicationTest {
    private val epoch = "00000000-0000-4000-8000-00000000000a"

    private fun full(sequence: Long): String =
        """{"source_epoch":"$epoch","sequence":$sequence,"operation_id":"saved","persisted":true,""" +
            """"persisted_operation_ids":["saved"],"applied_profile":{"sequence":9},"target":null}"""

    private fun acknowledgement(sequence: Long): String =
        """{"unchanged":true,"source_epoch":"$epoch","sequence":$sequence}"""

    @Test
    fun sequenceOnlyTicksKeepTheNewestFullResultForRebindingWithoutPublishing() {
        val publication = NetworkSettingsPublication()
        val first = full(9)
        assertSame(first, publication.accept(first, passive = true))
        repeat(59) { index ->
            val previous = requireNotNull(publication.previous)
            assertEquals(9L + index, previous.sequence)
            assertNull(publication.accept(acknowledgement(10L + index), true, previous))
        }
        val latest = requireNotNull(publication.current())
        assertEquals(full(68), latest)
        assertEquals(59L, publication.acknowledgements)
        assertNull(publication.previous)
        val decoded = NetworkSettingsFields.decode(latest)
        assertFalse(decoded.containsKey("target"))
        assertEquals(listOf("saved"), decoded["persisted_operation_ids"])
        assertEquals(9, JSONObject(latest).getJSONObject("applied_profile").getInt("sequence"))
        assertEquals(full(69), publication.accept(full(69), passive = true))
        assertEquals(69L, publication.previous?.sequence)
        publication.clear()
        assertNull(publication.current())
        assertNull(publication.previous)
    }

    @Test
    fun failedDeliveryRequestsTheNextCompleteEventEvenWithAnAcknowledgementInFlight() {
        val publication = NetworkSettingsPublication()
        publication.accept(full(9), passive = true)
        val pending = publication.previous
        publication.retryDelivery()
        assertNull(publication.previous)
        assertEquals(full(10), publication.accept(acknowledgement(10), true, pending))
        assertEquals(full(10), publication.current())
        publication.retryDelivery()
        assertNull(publication.previous)
        assertEquals(full(11), publication.accept(full(11), passive = true))
        assertEquals(11L, publication.previous?.sequence)
    }

    @Test
    fun staleMalformedOrUnrequestedAcknowledgementsCannotReplaceTheFullBody() {
        for (invalid in listOf(
            acknowledgement(11),
            acknowledgement(10).replace(epoch, "different"),
            acknowledgement(10).replace("true", "false"),
        )) {
            val publication = NetworkSettingsPublication()
            publication.accept(full(9), passive = true)
            assertNull(publication.accept(invalid, true, publication.previous))
            assertEquals(full(9), publication.current())
            assertNull(publication.previous)
        }
        val publication = NetworkSettingsPublication()
        publication.accept(full(9), passive = true)
        val old = publication.previous
        val receipt = full(10).replace("saved", "new")
        assertSame(receipt, publication.accept(receipt))
        assertNull(publication.previous)
        assertNull(publication.accept(acknowledgement(10), true, old))
        assertSame(receipt, publication.current())
        publication.clear()
        assertNull(publication.accept(acknowledgement(10), true, old))
        assertNull(publication.current())
    }

    @Test
    fun activeRepliesUnknownLayoutsAndSequenceOverflowRequireFullObservations() {
        val publication = NetworkSettingsPublication()
        val active = full(9)
        assertSame(active, publication.accept(active))
        assertNull(publication.previous)
        val reordered = """{"sequence":10,"source_epoch":"$epoch","target":null}"""
        assertSame(reordered, publication.accept(reordered, passive = true))
        assertNull(publication.previous)
        val saturated = full(Long.MAX_VALUE)
        assertSame(saturated, publication.accept(saturated, passive = true))
        assertNull(publication.previous)
    }
}
