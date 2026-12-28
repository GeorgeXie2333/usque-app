package io.github.georgexie2333.usque

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.util.zip.ZipInputStream

class TunDiagnosticsTest {
    private val connection = "123e4567-e89b-42d3-a456-426614174000"
    private val metrics =
        mapOf(
            "tun_effective_mtu" to 1420,
            "tun_read_buffer_size" to 1280,
            "malformed_packet_drop_count" to 2,
            "packet_direction" to "tun_outbound",
            "packet_rejection_reason" to "length_mismatch",
            "packet_ip_version" to 6,
            "packet_actual_length" to 1280,
            "packet_declared_length" to 1400,
        )

    private fun native(source: Map<String, Any?>): Map<String, Any?> {
        val raw =
            JSONObject()
                .put("schema_version", 1)
                .put("connection_instance_id", connection)
                .put("retained", true)
                .put("events", org.json.JSONArray())
                .put("metrics", JSONObject(source))
        return requireNotNull(NativeTimelineFields.decode(raw.toString()))
    }

    private fun archive(
        timeline: Map<String, Any?>,
        snapshot: Map<String, Any?>,
    ): JSONObject {
        val output = ByteArrayOutputStream()
        AndroidMaintenance.writeDiagnosticArchive(
            snapshot = snapshot,
            diagnosticSession = null,
            connectionTimeline = timeline,
            capturedLogs = AndroidLogStore.Snapshot("", emptyMap()),
            metadata = {
                AndroidMaintenance.DiagnosticArchiveMetadata("0.0.0-test", false, null, 36, listOf("arm64-v8a"))
            },
            openOutput = { output },
        )
        ZipInputStream(output.toByteArray().inputStream()).use { zip ->
            while (true) {
                val entry = zip.nextEntry ?: error("Missing timeline")
                if (entry.name == "connection-timeline.json") {
                    return JSONObject(zip.readBytes().toString(Charsets.UTF_8))
                }
            }
        }
    }

    @Test
    fun retainedCountersReachTheArchiveWithoutContentAndStaleCapturesOmitThem() {
        val decoded =
            native(
                metrics +
                    mapOf(
                        "packet_payload" to "private.example",
                        "source_ip" to "192.0.2.5",
                        "packet_app" to "private-app",
                        "access_token" to "private-token",
                    ),
            )
        assertFalse(JSONObject(decoded).toString().contains("private"))
        val retained = archive(decoded, mapOf("phase" to "error"))
        assertTrue(retained.getBoolean("retained"))
        val safe = retained.getJSONObject("metrics")
        assertEquals(metrics.keys, safe.keys().asSequence().toSet())
        for ((key, value) in metrics) assertEquals(value.toString(), safe.get(key).toString())
        val stale = archive(decoded, mapOf("connection_instance_id" to "123e4567-e89b-42d3-a456-426614174001"))
        assertEquals("stale", stale.getString("availability"))
        assertEquals(0, stale.getJSONObject("metrics").length())
    }

    @Test
    fun absentAndZeroDifferAndInvalidPacketMetadataIsRejected() {
        fun safe(source: Map<String, Any?>) =
            AndroidMaintenance.sanitizeConnectionTimeline(native(source)).getJSONObject("metrics")

        assertEquals(0, safe(emptyMap()).length())
        val zero = safe(metrics + ("malformed_packet_drop_count" to 0))
        assertEquals(0, zero.getInt("malformed_packet_drop_count"))
        assertFalse(zero.has("packet_direction"))
        for ((key, value) in listOf(
            "tun_effective_mtu" to 1279,
            "tun_read_buffer_size" to 9001,
            "malformed_packet_drop_count" to -1,
            "packet_direction" to "token",
            "packet_rejection_reason" to "192.0.2.1",
            "packet_ip_version" to 5,
            "packet_actual_length" to 1.5,
            "packet_declared_length" to 65576,
        )) {
            assertFalse(key, safe(metrics + (key to value)).has(key))
        }
    }

    @Test
    fun transportFailureDirectionAndReasonMustAgreeWithTheCodeAndStage() {
        fun failure(
            inbound: Boolean,
            direction: String,
            reason: String,
        ): JSONObject {
            val input =
                mapOf(
                    "code" to if (inbound) "PACKET_RECEIVE_FAILED" else "PACKET_SEND_FAILED",
                    "stage" to if (inbound) "packet_receive" else "packet_send",
                    "packet_direction" to direction,
                    "packet_rejection_reason" to reason,
                    "sanitized_detail" to "private.example",
                )
            val event = mapOf("event_type" to "reconnect_scheduled", "failure" to input)
            val timeline = mapOf("schema_version" to 1, "events" to listOf(event))
            val decoded = requireNotNull(NativeTimelineFields.decode(JSONObject(timeline).toString()))
            val export = AndroidMaintenance.sanitizeConnectionTimeline(decoded)
            assertFalse(export.toString().contains("private.example"))
            return export.getJSONArray("events").getJSONObject(0).getJSONObject("failure")
        }
        assertEquals("peer_inbound", failure(true, "peer_inbound", "malformed_ip").getString("packet_direction"))
        for (reason in listOf("malformed_ip", "h3_datagram_too_large")) {
            assertEquals(reason, failure(false, "transport_outbound", reason).getString("packet_rejection_reason"))
        }
        assertFalse(failure(false, "peer_inbound", "malformed_ip").has("packet_direction"))
        assertFalse(failure(true, "peer_inbound", "h3_datagram_too_large").has("packet_rejection_reason"))
        assertFalse(failure(false, "transport_outbound", "secret-token").has("packet_rejection_reason"))
    }
}
