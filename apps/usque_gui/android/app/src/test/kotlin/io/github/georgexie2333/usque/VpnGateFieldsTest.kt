package io.github.georgexie2333.usque

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class VpnGateFieldsTest {
    @Test
    fun regionCountsSurviveTheDirectoryBridgeWithoutExtraMetadata() {
        val country =
            JSONObject()
                .put("country_code", "US")
                .put("server_count", 179)
                .put("verified_count", 26)
                .put("private_key", "hidden")
        val wire =
            VpnGateFields.directory(
                JSONObject()
                    .put("servers", JSONArray())
                    .put("region_ipv6_available", true)
                    .put("countries", JSONArray().put(country))
                    .toString(),
            )
        val summary = (wire["countries"] as List<*>).single() as Map<*, *>
        assertEquals("US", summary["country_code"])
        assertEquals(179, summary["server_count"])
        assertEquals(26, summary["verified_count"])
        assertEquals(true, wire["region_ipv6_available"])
        assertFalse(wire.toString().contains("hidden"))
    }

    @Test
    fun waitingForFinalNetworkPublishesOnlyProgressAndNeverReadiness() {
        val gate =
            JSONObject()
                .put("current_profile", JSONObject().put("name", "private"))
                .put("network", JSONObject().put("ipv4", "10.8.0.2"))
                .put("failure_source", "warp")
        val snapshot = JSONObject().put("phase", "preparing").put("vpn_gate", gate)
        for ((stage, warp) in listOf(
            "connecting_warp" to "connecting",
            "connecting_server" to "connected",
            "negotiating" to "connected",
            "reconnecting" to "reconnecting",
            "reconnecting" to "connected",
            "configuring_network" to "connected",
        )) {
            gate.put("stage", stage).put("warp_stage", warp)
            val progress = JSONObject(requireNotNull(VpnGateFields.startupProgress(snapshot)))
            assertEquals(2, progress.length())
            assertEquals(stage, progress.getString("stage"))
            assertEquals(warp, progress.getString("warp_stage"))
        }
        gate.put("attempt_count", 2).put("candidate_count", 8)
        val counted = JSONObject(requireNotNull(VpnGateFields.startupProgress(snapshot)))
        assertEquals(4, counted.length())
        assertEquals(2, counted.getInt("attempt_count"))
        assertEquals(8, counted.getInt("candidate_count"))
        for ((attempt, total) in listOf(0 to 8, 9 to 8, 1 to 65, "private" to "private")) {
            gate.put("attempt_count", attempt).put("candidate_count", total)
            assertEquals(2, JSONObject(requireNotNull(VpnGateFields.startupProgress(snapshot))).length())
        }
        for (stage in listOf("connected", "disabled", "error", "private")) {
            gate.put("stage", stage)
            assertNull(VpnGateFields.startupProgress(snapshot))
        }
        gate.put("stage", "negotiating").put("warp_stage", "private")
        assertNull(VpnGateFields.startupProgress(snapshot))
        gate.put("warp_stage", "connected")
        assertNull(VpnGateFields.startupProgress(snapshot.put("phase", "error")))
    }

    @Test
    fun stoppedFailureCannotKeepThePreviousWarpConnectionOrAssignmentVisible() {
        val source =
            JSONObject()
                .put("stage", "connected")
                .put("warp_stage", "connected")
                .put("generation", 19)
                .put("failure", "authentication")
                .put("failure_source", "proxy_node")
                .put("current_server", JSONObject().put("id", "saved-node"))
                .put("network", JSONObject().put("ipv4", "10.8.0.2"))
        val stopped = VpnGateFields.decodeStatus(VpnGateFields.stoppedStatus(source))!!
        assertEquals("error", stopped["stage"])
        assertEquals("disconnected", stopped["warp_stage"])
        assertEquals("authentication", stopped["failure"])
        assertEquals("proxy_node", stopped["failure_source"])
        assertEquals("saved-node", (stopped["current_server"] as Map<*, *>)["id"])
        assertNull(stopped["network"])
        assertNull(VpnGateFields.stoppedStatus(JSONObject().put("stage", "disabled")))
        for (value in listOf("hidden", JSONObject().put("secret", "hidden"))) {
            assertFalse(VpnGateFields.status(source.put("failure_source", value))!!.containsKey("failure_source"))
        }
    }

    @Test
    fun countryFailuresReachTheInterface() {
        for (reason in listOf("no_nodes", "directory_unavailable", "unreachable")) {
            assertEquals(reason, VpnGateFields.status(JSONObject().put("failure", reason))!!["failure"])
        }
        assertNull(VpnGateFields.status(JSONObject().put("failure", "private"))!!["failure"])
    }

    @Test
    fun poolAndFavoriteMetadataAreAllowlistedIndependently() {
        val node =
            JSONObject()
                .put(
                    "id",
                    "node",
                ).put("protocol", "udp")
                .put(
                    "pool",
                    JSONObject()
                        .put("vpn_status", "verified")
                        .put("tcp_status", "reachable")
                        .put("config", "hidden")
                        .put(
                            "scheduled_probe",
                            JSONObject().put("status", "verified").put("https_ms", 900).put("config_sha256", "hidden"),
                        ),
                ).put(
                    "favorite",
                    JSONObject().put("config_sha256", "saved-hash").put("openvpn_config_base64", "hidden"),
                )
        val wire =
            VpnGateFields.directory(
                JSONObject()
                    .put("servers", JSONArray().put(node))
                    .put("countries", JSONArray())
                    .put("favorite_count", 1)
                    .put("source_fetched_at", "2026-09-13T00:00:00.000Z")
                    .put(
                        "node_progress",
                        JSONObject().put("operation_id", "operation").put("stage", "preparing").put("config", "hidden"),
                    ).toString(),
            )
        val server = (wire["servers"] as List<*>).single() as Map<*, *>
        assertEquals("udp", server["protocol"])
        assertEquals(
            mapOf(
                "vpn_status" to "verified",
                "scheduled_probe" to mapOf("status" to "verified", "https_ms" to 900),
                "sweep_probe" to null,
            ),
            server["pool"],
        )
        assertEquals(mapOf("config_sha256" to "saved-hash"), server["favorite"])
        assertEquals(1, wire["favorite_count"])
        assertEquals(mapOf("operation_id" to "operation", "stage" to "preparing"), wire["node_progress"])
    }

    @Test
    fun directoryOnlyExportsMetadataAndRetainsMissingMetrics() {
        val server =
            JSONObject()
                .put("id", "v1:one")
                .put("ip", "203.0.113.1")
                .put("config_sha256", "hash")
                .put("ping_ms", JSONObject.NULL)
                .put("openvpn_config_base64", "must-not-cross-bridge")
        val wire =
            VpnGateFields.directory(
                JSONObject()
                    .put("servers", JSONArray().put(server))
                    .put("countries", JSONArray())
                    .put("saved_server", server)
                    .put("cached", true)
                    .toString(),
            )
        val node = (wire["servers"] as List<*>).single() as Map<*, *>
        assertFalse(node.containsKey("openvpn_config_base64"))
        assertEquals("hash", node["config_sha256"])
        assertNull(node["ping_ms"])
        assertEquals(node, wire["saved_server"])
        assertEquals(true, wire["cached"])
    }

    @Test
    fun statusRoundTripKeepsIndependentStagesAndIpv4OnlyNetwork() {
        val raw =
            JSONObject()
                .put("stage", "configuring_network")
                .put("warp_stage", "connected")
                .put("generation", 19)
                .put("secret", "hidden")
                .put(
                    "network",
                    JSONObject()
                        .put("ipv4", "10.8.0.2")
                        .put("ipv6", JSONObject.NULL)
                        .put("mtu", 1400)
                        .put("dns_servers", JSONArray().put("1.1.1.1")),
                )
        val snapshot = ServiceSnapshotState()
        snapshot.applyNativeSnapshot(JSONObject().put("phase", "reconnecting").put("vpn_gate", raw))
        val decoded = VpnGateFields.decodeStatus(snapshot.vpnGateJson)!!
        assertEquals("connected", decoded["warp_stage"])
        assertEquals("configuring_network", decoded["stage"])
        assertEquals(19, decoded["generation"])
        assertFalse(decoded.containsKey("secret"))
        assertNull((decoded["network"] as Map<*, *>)["ipv6"])
        snapshot.reset("disconnected")
        assertNull(snapshot.vpnGateJson)
    }

    @Test
    fun malformedOrOversizedStatusIsRejected() {
        assertNull(VpnGateFields.decodeStatus("{"))
        assertNull(VpnGateFields.decodeStatus(" ".repeat(16 * 1024 + 1)))
        assertTrue(
            runCatching {
                val nodes = JSONArray()
                repeat(101) { nodes.put(JSONObject()) }
                VpnGateFields.directory(JSONObject().put("servers", nodes).put("countries", JSONArray()).toString())
            }.isFailure,
        )
    }

    @Test
    fun protonReasonSurvivesBothBridgeDirectionsWithoutRemoteDescriptions() {
        val reason =
            JSONObject()
                .put(
                    "kind",
                    "certificate",
                ).put("code", 86102)
                .put("http_status", JSONObject.NULL)
                .put("description", "private token")
        val source = JSONObject().put("stage", "error").put("failure", JSONObject().put("proton", reason))
        val bridged = VpnGateFields.status(source)!!
        val restored = VpnGateFields.decodeStatus(JSONObject(bridged).toString())!!
        val publicReason = ((restored["failure"] as Map<*, *>)["proton"] as Map<*, *>)
        assertEquals("certificate", publicReason["kind"])
        assertEquals(86102L, publicReason["code"])
        assertFalse(publicReason.containsKey("description"))
        assertFalse(JSONObject(restored).toString().contains("private token"))
        for (invalid in listOf(-1, 4294967296L, 1.5, "86102")) {
            reason.put("code", invalid)
            assertNull(VpnGateFields.status(source)!!["failure"])
        }
        reason.put("code", 86102).put("http_status", 700)
        assertNull(VpnGateFields.status(source)!!["failure"])
    }
}
