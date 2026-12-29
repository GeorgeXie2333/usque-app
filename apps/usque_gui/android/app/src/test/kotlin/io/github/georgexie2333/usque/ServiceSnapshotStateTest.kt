package io.github.georgexie2333.usque

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class ServiceSnapshotStateTest {
    @Test
    fun clearRoutesEachCallbackAndRetiresReentrantStartsOnlyAfterAcknowledgement() {
        val snapshot = state()
        assertNull(snapshot.busyReply(UsqueVpnService.MSG_CONNECT))
        assertNull(snapshot.busyReply(UsqueVpnService.MSG_RETRY))
        snapshot.beginClear()
        assertFalse(snapshot.clearAcknowledged)
        val dedicated =
            listOf(
                UsqueVpnService.MSG_ENDPOINT_SUBSCRIPTIONS,
                UsqueVpnService.MSG_DIAGNOSTIC_PROBE,
                UsqueVpnService.MSG_VPN_GATE,
                UsqueVpnService.MSG_PROTON_VPN,
            )
        for (type in dedicated) {
            assertEquals(type, snapshot.busyReply(type))
        }
        assertEquals(UsqueVpnService.MSG_SNAPSHOT, snapshot.busyReply(UsqueVpnService.MSG_CONNECT))
        assertEquals(UsqueVpnService.MSG_SNAPSHOT, snapshot.busyReply(UsqueVpnService.MSG_RETRY))
        snapshot.acknowledgeClear()
        assertTrue(snapshot.clearAcknowledged)
        assertTrue(snapshot.clearing)
        assertEquals("disconnected", snapshot.phase)
    }

    @Test
    fun failedClearReleasesAdmissionAndAllowsAnExplicitRetry() {
        val snapshot = state()
        for (code in listOf("NATIVE_STOP_UNCONFIRMED", "POLICY_CLEAR_FAILED", "CLEAR_ALL_FAILED")) {
            snapshot.beginClear()
            snapshot.phase = "disconnecting"
            assertTrue(snapshot.clearing)
            snapshot.failClear(ConnectionFailure(code, "retry"))
            assertFalse(snapshot.clearing)
            assertEquals("error", snapshot.phase)
            assertEquals(code, snapshot.errorCode)
        }
    }

    @Test
    fun nativeMergeDefersQualityWhileApplyingPhaseAndFailureFields() {
        val snapshot = state()
        snapshot.killSwitchEnabled = true
        val id = "123e4567-e89b-42d3-a456-426614174000"

        fun sample(
            phase: String,
            count: Int,
        ): ServiceSnapshotState.NativeSnapshotFields {
            val quality = JSONObject().put("connection_instance_id", id).put("sampled_at_unix_ms", count + 1)
            val native =
                JSONObject()
                    .put("phase", phase)
                    .put("reconnect_count", count)
                    .put("network_quality", quality.put("unknown_field", "private"))
            if (phase == "error") {
                native.put("error_code", "H3_CONNECTION_CLOSED")
                native.put(
                    "failure",
                    JSONObject()
                        .put("code", "H3_CONNECTION_CLOSED")
                        .put("stage", "packet_receive")
                        .put("retryable", true),
                )
            }
            return ServiceSnapshotState.fromOwnedNativeJson(native)
        }

        val first = sample("connected", 0)
        snapshot.applyNativeSnapshot(first)
        val retry = sample("reconnecting", 1)
        assertTrue(snapshot.applyNativeSnapshot(retry).phaseChanged)
        assertEquals("reconnecting", snapshot.phase)
        assertEquals(1, snapshot.reconnectCount)
        val error = sample("error", 2)
        assertTrue(snapshot.applyNativeSnapshot(error).enteredError)
        assertEquals("H3_CONNECTION_CLOSED", snapshot.errorCode)
        assertTrue(requireNotNull(snapshot.failure).retryable)
        snapshot.resetForRecovery()
        assertTrue(snapshot.killSwitchEnabled)
        assertNull(snapshot.connectionInstanceId)
        assertNull(snapshot.networkQualityJson)
        for (fields in listOf(first, retry, error)) assertFalse(requireNotNull(fields.quality).isInitialized())

        val recovered = sample("connected", 3)
        snapshot.applyNativeSnapshot(recovered)
        assertFalse(requireNotNull(recovered.quality).isInitialized())
        assertTrue(snapshot.markBroadcastIfChanged(platform()))
        val json = requireNotNull(snapshot.networkQualityJson)
        assertEquals(4L, JSONObject(json).getLong("sampled_at_unix_ms"))
        assertFalse(json.contains("private"))
        assertEquals(id, snapshot.connectionInstanceId)
        assertSame(json, snapshot.wireEntries(platform())[ServiceSnapshotState.WireKeys.NETWORK_QUALITY])
        assertFalse(snapshot.markBroadcastIfChanged(platform()))

        snapshot.applyNativeSnapshot(ServiceSnapshotState.fromOwnedNativeJson(JSONObject().put("phase", "connected")))
        assertNull(snapshot.networkQualityJson)
        assertNull(snapshot.connectionInstanceId)
    }

    @Test
    fun oversizedQualityCannotSupplyAnIdentityToRecoveryLogs() {
        // Fill allowlisted counters: adding arbitrary padding would be filtered before the byte check.
        val fields =
            requireNotNull(
                NetworkQualityFields.decode(
                    """{"queues":[{"kind":"directDns","backpressure":{}}],"direct_gateway":{}}""",
                ),
            )
        val template = (fields["queues"] as List<*>).single() as Map<*, *>

        fun counters(source: Any?): JSONObject =
            JSONObject((source as Map<*, *>).keys.associate { it.toString() to Long.MAX_VALUE })

        val queues =
            listOf(
                "tunToTransport",
                "proxyToTransport",
                "transportOutgoing",
                "h3DatagramSend",
                "h3WireSend",
                "transportToTun",
                "transportToProxy",
                "directDns",
            ).map { kind ->
                val pressure = counters(template["backpressure"]).put("buckets", JSONArray(List(32) { Long.MAX_VALUE }))
                counters(template).put("kind", kind).put("backpressure", pressure)
            }
        val sample =
            JSONObject()
                .put("sequence", 1L)
                .put("sampled_at_unix_ms", 1234567890123L)
                .put("monotonic_millis", 1000L)
                .put("uploaded_bytes", Long.MAX_VALUE)
                .put("downloaded_bytes", Long.MAX_VALUE)
                .put("rtt_ms", Long.MAX_VALUE)
                .put("loss_basis_points", 10000)
        val quality =
            JSONObject()
                .put("connection_instance_id", "123e4567-e89b-42d3-a456-426614174000")
                .put("metrics", counters(fields["metrics"]))
                .put("direct_gateway", counters(fields["direct_gateway"]))
                .put("queues", JSONArray(queues))
                .put("samples", JSONArray(List(16) { sample }))
        val snapshot = state()
        val native = JSONObject().put("phase", "connected").put("network_quality", quality)
        snapshot.applyNativeSnapshot(ServiceSnapshotState.fromOwnedNativeJson(native))
        assertNull(snapshot.connectionInstanceId)
        assertNull(snapshot.networkQualityJson)
        assertEquals("connected", snapshot.phase)
    }

    @Test
    fun borrowedQualityIsIsolatedAndLogIdentityCannotBypassValidation() {
        val snapshot = state()
        val quality = JSONObject().put("connection_instance_id", "not-a-uuid").put("level", "good")
        val source = JSONObject().put("phase", "connected").put("network_quality", quality)
        snapshot.applyNativeSnapshot(source)
        quality.put("level", "poor")
        assertEquals("good", JSONObject(requireNotNull(snapshot.networkQualityJson)).getString("level"))
        assertNull(snapshot.connectionInstanceId)
        snapshot.applyNativeSnapshot(ServiceSnapshotState.fromOwnedNativeJson(source))
        assertNull(snapshot.connectionInstanceId)
        assertEquals("poor", JSONObject(requireNotNull(snapshot.networkQualityJson)).getString("level"))
    }

    @Test
    fun nativeStartupFailureReplacesProgressAndRetainsTheFailedHopOnTheWire() {
        for (hop in listOf("warp", "proxy_node")) {
            val snapshot = state()
            snapshot.reset("connectingH3")
            val gate = JSONObject().put("stage", "connecting_warp").put("warp_stage", "connecting")
            val native = JSONObject().put("phase", "preparing").put("vpn_gate", gate)
            snapshot.vpnGateJson = VpnGateFields.startupProgress(native)
            assertEquals("connectingH3", snapshot.phase)
            assertNull(snapshot.connectedAt)

            val failure = JSONObject().put("code", "AUTHENTICATION_FAILED").put("stage", "tls_handshake")
            native.put("phase", "error").put("error_code", "AUTHENTICATION_FAILED").put("failure", failure)
            gate.put("stage", "error").put("failure", "authentication").put("failure_source", hop)
            val reason = ConnectionFailure.fromNativeStartResult(NativeEngine.ERROR_TRANSPORT_FAILURE, native)
            assertNotNull(reason.details)
            val stopped = VpnGateFields.stoppedStatus(JSONObject(requireNotNull(reason.gateStatus)))
            snapshot.retainFailure(reason.copy(gateStatus = stopped))
            val wire = snapshot.wireEntries(platform())
            val decoded = VpnGateFields.decodeStatus(wire[ServiceSnapshotState.WireKeys.VPN_GATE] as String)!!
            assertEquals("error", wire[ServiceSnapshotState.WireKeys.PHASE])
            assertEquals("disconnected", decoded["warp_stage"])
            assertEquals("authentication", decoded["failure"])
            assertEquals(hop, decoded["failure_source"])
        }
    }

    @Test
    fun manualHelperLocationIsSessionOnlyAndIndependentOfTheWarpExit() {
        val snapshot = state()
        val key = ServiceSnapshotState.WireKeys.REGION_HELPER_COUNTRY
        val source = JSONObject().put("phase", "connected").put("exit_country_code", "US")
        for (value in listOf("CA", "", "unknown", "us")) {
            snapshot.applyNativeSnapshot(source.put(key, value))
            assertEquals(value.takeIf { it == "CA" || it.isEmpty() }, snapshot.wireEntries(platform())[key])
        }
        snapshot.applyNativeSnapshot(source.put(key, "DE").put("phase", "reconnecting"))
        assertNull(snapshot.wireEntries(platform())[key])
    }

    @Test
    fun recoveryCauseIsRecordedWhenProgressPrecedesThePhase() {
        val progress = """{"trigger":"PACKET_RECEIVE_STALLED"}"""
        assertFalse(RegionStatusFields.shouldRecordRecovery(null, progress, "connected", false))
        assertTrue(RegionStatusFields.shouldRecordRecovery(progress, progress, "reconnecting", true))
        assertFalse(RegionStatusFields.shouldRecordRecovery(progress, progress, "reconnecting", false))
        assertTrue(RegionStatusFields.shouldRecordRecovery(progress, "{}", "reconnecting", false))
        assertFalse(RegionStatusFields.shouldRecordRecovery(progress, null, "reconnecting", true))
    }

    @Test
    fun regionProgressCarriesOnlyKindsAndLastsUntilTheSessionStops() {
        val snapshot = state()
        val key = ServiceSnapshotState.WireKeys.REGION

        fun region() =
            JSONObject()
                .put("searching", true)
                .put("target_country", "JP")
                .put("attempts", 2)
                .put("max_attempts", 5)
                .put("deadline_unix_ms", 1_800_000_000_000)
                .put("sources", JSONArray(listOf("ipv6", "proton", "vpngate")))
                .put("verified_country", "")
                .put("source", "")
        snapshot.applyNativeSnapshot(JSONObject().put("phase", "connecting_h3").put("region", region()))
        val decoded = RegionStatusFields.decode(snapshot.wireEntries(platform())[key] as String)!!
        assertEquals(true, decoded["searching"])
        assertNull(RegionStatusFields.status(region().put("stage", "untrusted")))
        assertNull(RegionStatusFields.status(region().put("dns_failed", "yes")))
        val checking = RegionStatusFields.status(region().put("stage", "quic"))!!
        assertEquals("quic", checking["stage"])
        assertEquals(false, checking["dns_failed"])
        assertEquals("JP", decoded["target_country"])
        assertEquals(2, decoded["attempts"])
        assertEquals(5, decoded["max_attempts"])
        assertEquals(1_800_000_000_000, decoded["deadline_unix_ms"])
        assertEquals(listOf("ipv6", "proton", "vpngate"), decoded["sources"])
        val admitted = region().put("searching", false).put("verified_country", "JP").put("source", "proton")
        snapshot.applyNativeSnapshot(JSONObject().put("phase", "connected").put("region", admitted))
        val connected = RegionStatusFields.decode(snapshot.wireEntries(platform())[key] as String)!!
        assertEquals("JP", connected["verified_country"])
        assertEquals("proton", connected["source"])
        snapshot.systemDns = "failed"
        val warned = RegionStatusFields.decode(snapshot.wireEntries(platform())[key] as String)!!
        assertEquals("failed", warned["system_dns"])
        assertEquals(false, warned["dns_failed"])
        assertEquals("JP", warned["verified_country"])
        assertNull(RegionStatusFields.status(region().put("system_dns", "invalid")))
        snapshot.reset("connectingH3")
        assertEquals("", snapshot.systemDns)
        val smart =
            region()
                .put("sources", JSONArray(listOf("proton", "firefox", "vpngate")))
                .put("searching", false)
                .put("source", "firefox")
                .put("credential", "fixture")
        val pooled = RegionStatusFields.status(smart)!!
        assertEquals("firefox", pooled["source"])
        assertFalse(pooled.containsKey("credential"))
        assertNull(RegionStatusFields.status(smart.put("target_country", "")))
        assertNull(RegionStatusFields.status(region().put("sources", JSONArray(listOf("firefox", "socks5")))))
        assertNull(RegionStatusFields.status(region().put("source", "firefox")))
        val retry =
            region()
                .put("round", 3)
                .put("retry_at_unix_ms", 1_800_000_010_000L)
                .put("gate_refresh", "refreshing")
        val waiting = RegionStatusFields.decode(RegionStatusFields.encode(retry))!!
        assertEquals(3L, waiting["round"])
        assertEquals(true, waiting["refreshing"])
        assertEquals(1_800_000_010_000L, waiting["retry_at_unix_ms"])
        assertNull(RegionStatusFields.status(retry.put("retry_at_unix_ms", -1)))
        // Anything outside the contract is dropped as a whole.
        for (bad in listOf(
            region().put("target_country", "jp"),
            region().put("verified_country", "Japan"),
            region().put("source", "server.example"),
            region().put("sources", JSONArray(listOf("vpngate", "vpngate"))),
            region().put("sources", JSONArray(listOf("203.0.113.1"))),
            region().put("attempts", 6),
            region().put("max_attempts", 0),
            region().put("deadline_unix_ms", -1),
            region().put("searching", "yes"),
        )) {
            snapshot.applyNativeSnapshot(JSONObject().put("phase", "connected").put("region", bad))
            assertNull(snapshot.wireEntries(platform())[key])
        }
        assertNull(RegionStatusFields.decode("{" + " ".repeat(4096) + "}"))
        snapshot.applyNativeSnapshot(JSONObject().put("phase", "error").put("region", admitted))
        assertNotNull(snapshot.wireEntries(platform())[key])
        snapshot.applyNativeSnapshot(JSONObject().put("phase", "disconnected").put("region", admitted))
        assertNull(snapshot.wireEntries(platform())[key])
        snapshot.applyNativeSnapshot(JSONObject().put("phase", "connected").put("region", admitted))
        snapshot.reset("disconnected")
        assertNull(snapshot.regionJson)
    }

    @Test
    fun presetEndpointSourceIsObservedAllowlistedAndCleared() {
        val snapshot = state()
        for (source in listOf("preset_ipv6", "manual_ipv4_fallback")) {
            snapshot.applyNativeSnapshot(JSONObject().put("phase", "connected").put("endpoint_source", source))
            assertEquals(source, snapshot.endpointSource)
            assertEquals(source, snapshot.wireEntries(platform())[ServiceSnapshotState.WireKeys.ENDPOINT_SOURCE])
        }
        snapshot.applyNativeSnapshot(JSONObject().put("endpoint_source", "untrusted"))
        assertNull(snapshot.endpointSource)
        snapshot.endpointSource = "preset_ipv6"
        snapshot.reset("disconnected")
        assertNull(snapshot.endpointSource)
    }

    @Test
    fun adsRevisionIsObservedValidatedAndCleared() {
        val snapshot = state()
        val revision = "a".repeat(64)
        snapshot.applyNativeSnapshot(JSONObject().put("phase", "connected").put("ads_rule_revision", revision))
        assertEquals(revision, snapshot.adsRuleRevision)
        snapshot.applyNativeSnapshot(JSONObject().put("phase", "connected").put("ads_rule_revision", "invalid"))
        assertNull(snapshot.adsRuleRevision)
        snapshot.adsRuleRevision = revision
        snapshot.reset("disconnected")
        assertNull(snapshot.adsRuleRevision)
    }

    @Test
    fun failedGateDisconnectClearsProtectionAndLiveDataButPreservesTheError() {
        for (stage in listOf("connecting_server", "negotiating", "configuring_network", "connected")) {
            val snapshot = state()
            snapshot.phase = "error"
            snapshot.killSwitchEnabled = true
            snapshot.transport = "h3"
            snapshot.activeFrontends = listOf("vpn", "socks5", "http")
            snapshot.activeListeners = listOf("127.0.0.1:1080")
            snapshot.tunnelIpv4Available = true
            snapshot.downloadBytesPerSecond = 123
            snapshot.exitIpv4 = "203.0.113.7"
            val gate =
                JSONObject()
                    .put("stage", stage)
                    .put("warp_stage", "connected")
                    .put("generation", 4)
                    .put("current_server", JSONObject().put("id", "saved-node").put("config_sha256", "saved-hash"))
                    .put("network", JSONObject().put("ipv4", "10.8.0.2"))
            val details = ServiceSnapshotState.FailureFields("PACKET_RECEIVE_FAILED", "packet_receive")
            snapshot.resetForDisconnect(
                ConnectionFailure(
                    "PACKET_RECEIVE_FAILED",
                    "VPN Gate connection failed (Transport)",
                    VpnGateFields.stoppedStatus(gate),
                    details,
                ),
            )
            val flags = platform(tunnelOpen = false, activeMode = null, platformLockdown = true, alwaysOn = true)
            val fields = snapshot.snapshotFields(flags)
            assertEquals("error", fields.phase)
            assertEquals("PACKET_RECEIVE_FAILED", fields.errorCode)
            assertEquals("VPN Gate connection failed (Transport)", fields.warning)
            assertEquals(details, fields.failure)
            assertEquals("notApplicable", fields.killSwitchState)
            assertTrue(fields.activeFrontends.isEmpty())
            assertTrue(fields.activeListeners.isEmpty())
            assertFalse(fields.tunnelIpv4Available)
            assertNull(fields.transport)
            assertNull(fields.exitIpv4)
            assertEquals(0L, fields.downloadBytesPerSecond)
            assertTrue(fields.platformLockdown)
            assertTrue(fields.alwaysOn)
            val stopped = VpnGateFields.decodeStatus(fields.vpnGateJson)!!
            assertEquals("disconnected", stopped["warp_stage"])
            assertEquals("error", stopped["stage"])
            assertEquals("saved-hash", (stopped["current_server"] as Map<*, *>)["config_sha256"])
            assertNull(stopped["network"])

            // The same explicit Disconnect path clears an earlier failure.
            snapshot.resetForDisconnect()
            assertEquals("disconnected", snapshot.phase)
            assertNull(snapshot.warning)
            assertNull(snapshot.errorCode)
            assertNull(snapshot.vpnGateJson)
        }
    }

    @Test
    fun pendingNativeCleanupCannotClaimThatTheRuntimeStopped() {
        val snapshot = ServiceSnapshotState()
        snapshot.resetForDisconnect(
            ConnectionFailure("PACKET_RECEIVE_FAILED", "VPN Gate connection failed (Transport)"),
        )
        val pending =
            ServiceSnapshotState.PlatformFlags(
                tunnelOpen = false,
                activeMode = null,
                platformLockdown = false,
                alwaysOn = false,
                nativeRuntimeActive = false,
                pendingCleanup = true,
            )
        assertEquals("unknown", snapshot.wireEntries(pending)["native_runtime_state"])
        assertEquals(true, snapshot.wireEntries(pending)["pending_cleanup"])
        assertEquals("stopped", snapshot.wireEntries(pending.copy(pendingCleanup = false))["native_runtime_state"])
    }

    private fun state(): ServiceSnapshotState = ServiceSnapshotState()

    @Test
    fun physicalNetworkChangeDefersMigrationOrReconnectChoiceToNative() {
        val snapshot = state()
        snapshot.phase = "connected"
        snapshot.noteUnderlyingNetworkChange(networkPresent = true)
        assertEquals("connected", snapshot.phase)
        assertNull(snapshot.warning)
        snapshot.noteUnderlyingNetworkChange(networkPresent = false)
        assertEquals("reconnecting", snapshot.phase)
        assertNull(snapshot.warning)
        snapshot.noteUnderlyingNetworkChange(networkPresent = true)
        assertEquals("reconnecting", snapshot.phase)
        assertNull(snapshot.warning)
    }

    @Test
    fun initialOfflineNetworkKeepsConnectingWithoutWarning() {
        val snapshot = state()
        snapshot.phase = "connectingH3"
        repeat(1_800) { snapshot.noteUnderlyingNetworkChange(networkPresent = false) }
        assertEquals("connectingH3", snapshot.phase)
        assertNull(snapshot.warning)
        assertNull(snapshot.errorCode)
    }

    @Test
    fun physicalNetworkChangesPreserveTerminalFailureEvidence() {
        val snapshot = state()
        snapshot.phase = "error"
        snapshot.errorCode = "SOCKET_PROTECTION_FAILED"
        snapshot.warning = "Socket protection was rejected."
        val failure = ServiceSnapshotState.FailureFields("SOCKET_PROTECTION_FAILED", "socket_protection")
        snapshot.failure = failure
        for (present in listOf(false, true, false, true)) {
            snapshot.noteUnderlyingNetworkChange(present)
            assertEquals("error", snapshot.phase)
            assertEquals("SOCKET_PROTECTION_FAILED", snapshot.errorCode)
            assertEquals("Socket protection was rejected.", snapshot.warning)
            assertEquals(failure, snapshot.failure)
        }
    }

    private fun platform(
        tunnelOpen: Boolean = true,
        activeMode: String? = "vpn",
        platformLockdown: Boolean = false,
        alwaysOn: Boolean = false,
    ): ServiceSnapshotState.PlatformFlags =
        ServiceSnapshotState.PlatformFlags(
            tunnelOpen = tunnelOpen,
            activeMode = activeMode,
            platformLockdown = platformLockdown,
            alwaysOn = alwaysOn,
        )

    @Test
    fun snapshotFieldsMapEveryMessengerKey() {
        val snapshot = state()
        snapshot.phase = "connected"
        snapshot.warning = "degraded path"
        snapshot.errorCode = null
        snapshot.transport = "h3"
        snapshot.addressFamily = "dual"
        snapshot.connectedAt = "2024-01-01T00:00:00Z"
        snapshot.downloadBytesPerSecond = 11
        snapshot.uploadBytesPerSecond = 22
        snapshot.downloadedBytes = 33
        snapshot.uploadedBytes = 44
        snapshot.reconnectCount = 2
        snapshot.activeListeners = listOf("127.0.0.1:1080", "[::1]:1080")
        snapshot.activeSocks5Listeners = listOf("[::1]:1080")
        snapshot.activeHttpListeners = listOf("127.0.0.1:1080")
        snapshot.activeFrontends = listOf("socks5", "http")
        snapshot.tunnelIpv4Available = true
        snapshot.tunnelIpv6Available = true
        snapshot.exitIpv4 = "1.1.1.1"
        snapshot.exitIpv6 = "2606:4700::1"
        snapshot.exitCity = "Lisbon"
        snapshot.exitCountry = "Portugal"
        snapshot.exitCountryCode = "PT"
        snapshot.exitFlagSvg = "<svg/>"
        snapshot.killSwitchEnabled = true

        val fields = snapshot.snapshotFields(platform(tunnelOpen = true, alwaysOn = true))

        assertEquals("connected", fields.phase)
        assertEquals("degraded path", fields.warning)
        assertNull(fields.errorCode)
        assertEquals("h3", fields.transport)
        assertEquals("dual", fields.addressFamily)
        assertEquals("2024-01-01T00:00:00Z", fields.connectedAt)
        assertEquals(11L, fields.downloadBytesPerSecond)
        assertEquals(22L, fields.uploadBytesPerSecond)
        assertEquals(33L, fields.downloadedBytes)
        assertEquals(44L, fields.uploadedBytes)
        assertEquals(2, fields.reconnectCount)
        assertEquals(listOf("127.0.0.1:1080", "[::1]:1080"), fields.activeListeners)
        assertEquals(listOf("[::1]:1080"), fields.activeSocks5Listeners)
        assertEquals(listOf("127.0.0.1:1080"), fields.activeHttpListeners)
        assertEquals(listOf("socks5", "http"), fields.activeFrontends)
        assertEquals(true, fields.tunnelIpv4Available)
        assertEquals(true, fields.tunnelIpv6Available)
        assertEquals("1.1.1.1", fields.exitIpv4)
        assertEquals("2606:4700::1", fields.exitIpv6)
        assertEquals("Lisbon", fields.exitCity)
        assertEquals("Portugal", fields.exitCountry)
        assertEquals("PT", fields.exitCountryCode)
        assertEquals("<svg/>", fields.exitFlagSvg)
        assertEquals("active", fields.killSwitchState)
        assertEquals(false, fields.platformLockdown)
        assertEquals(true, fields.alwaysOn)
    }

    @Test
    fun wireEntriesLockEveryMessengerBundleKeyNameAndValue() {
        val snapshot = state()
        snapshot.phase = "connected"
        snapshot.warning = "degraded path"
        snapshot.errorCode = "E_TEST"
        snapshot.failure =
            ServiceSnapshotState.FailureFields(
                code = "H3_HANDSHAKE_TIMEOUT",
                stage = "quic_handshake",
                transport = "h3",
                addressFamily = "ipv6",
                retryable = true,
                fallbackAllowed = true,
                severity = "warning",
                remediationKey = "try_http2",
                sanitizedDetail = "attempt 2",
                causeCode = "H2_TCP_CONNECT_FAILED",
                causeStage = "socket_connect",
            )
        snapshot.transport = "h3"
        snapshot.addressFamily = "dual"
        snapshot.connectedAt = "2024-01-01T00:00:00Z"
        snapshot.downloadBytesPerSecond = 11
        snapshot.uploadBytesPerSecond = 22
        snapshot.downloadedBytes = 33
        snapshot.uploadedBytes = 44
        snapshot.reconnectCount = 2
        snapshot.activeListeners = listOf("127.0.0.1:1080", "[::1]:1080")
        snapshot.activeSocks5Listeners = listOf("[::1]:1080")
        snapshot.activeHttpListeners = listOf("127.0.0.1:1080")
        snapshot.activeFrontends = listOf("socks5", "http")
        snapshot.tunnelIpv4Available = true
        snapshot.tunnelIpv6Available = true
        snapshot.exitIpv4 = "1.1.1.1"
        snapshot.exitIpv6 = "2606:4700::1"
        snapshot.exitCity = "Lisbon"
        snapshot.exitCountry = "Portugal"
        snapshot.exitCountryCode = "PT"
        snapshot.exitFlagSvg = "<svg/>"
        snapshot.killSwitchEnabled = true

        val keys = ServiceSnapshotState.WireKeys
        val wire =
            snapshot.wireEntries(
                platform(
                    tunnelOpen = true,
                    activeMode = "vpn",
                    platformLockdown = true,
                    alwaysOn = true,
                ),
            )

        assertEquals(
            setOf(
                keys.PHASE,
                keys.WARNING,
                keys.ERROR_CODE,
                keys.FAILURE_CODE,
                keys.FAILURE_STAGE,
                keys.FAILURE_TRANSPORT,
                keys.FAILURE_ADDRESS_FAMILY,
                keys.FAILURE_RETRYABLE,
                keys.FAILURE_FALLBACK_ALLOWED,
                keys.FAILURE_SEVERITY,
                keys.FAILURE_REMEDIATION_KEY,
                keys.FAILURE_SANITIZED_DETAIL,
                keys.FAILURE_CAUSE_CODE,
                keys.FAILURE_CAUSE_STAGE,
                keys.TRANSPORT,
                keys.ADDRESS_FAMILY,
                keys.CONNECTED_AT,
                keys.DOWNLOAD_BYTES_PER_SECOND,
                keys.UPLOAD_BYTES_PER_SECOND,
                keys.DOWNLOADED_BYTES,
                keys.UPLOADED_BYTES,
                keys.RECONNECT_COUNT,
                keys.ACTIVE_LISTENERS,
                keys.ACTIVE_SOCKS5_LISTENERS,
                keys.ACTIVE_HTTP_LISTENERS,
                keys.ACTIVE_FRONTENDS,
                keys.TUNNEL_IPV4_AVAILABLE,
                keys.TUNNEL_IPV6_AVAILABLE,
                keys.EXIT_IPV4,
                keys.EXIT_IPV6,
                keys.EXIT_CITY,
                keys.EXIT_COUNTRY,
                keys.EXIT_COUNTRY_CODE,
                keys.EXIT_FLAG_SVG,
                keys.KILL_SWITCH_STATE,
                keys.PLATFORM_LOCKDOWN,
                keys.ALWAYS_ON,
                keys.VPN_SERVICE_STATE,
                keys.VPN_PROCESS_STATE,
                keys.TUN_FD_VALID,
                keys.TUN_INTERFACE_PRESENT,
                keys.UNDERLYING_NETWORK_PRESENT,
                keys.UNDERLYING_FAMILY_MASK,
                keys.NETWORK_GENERATION,
                keys.DNS_SERVER_COUNT,
                keys.NATIVE_RUNTIME_STATE,
                keys.FOREGROUND_NOTIFICATION_STATE,
                keys.PENDING_CLEANUP,
                keys.NETWORK_QUALITY,
                keys.SESSION_CONGESTION_CONTROL,
                keys.ADS_RULE_REVISION,
                keys.ENDPOINT_SOURCE,
                keys.REGION_HELPER_COUNTRY,
                keys.REGION,
                keys.DATA_PLANE,
                keys.L4,
                keys.VPN_GATE,
            ),
            wire.keys,
        )
        // Exact snake_case strings MainActivity.snapshotFromBundle reads.
        assertEquals("phase", keys.PHASE)
        assertEquals("network_quality_json", keys.NETWORK_QUALITY)
        assertEquals("session_congestion_control", keys.SESSION_CONGESTION_CONTROL)
        assertEquals("data_plane", keys.DATA_PLANE)
        assertEquals("l4_json", keys.L4)
        assertEquals("vpn_gate_json", keys.VPN_GATE)
        assertEquals("region_json", keys.REGION)
        assertNull(wire[keys.REGION])
        assertNull(wire[keys.VPN_GATE])
        assertNull(wire[keys.SESSION_CONGESTION_CONTROL])
        assertEquals("warning", keys.WARNING)
        assertEquals("error_code", keys.ERROR_CODE)
        assertEquals("failure_code", keys.FAILURE_CODE)
        assertEquals("failure_stage", keys.FAILURE_STAGE)
        assertEquals("failure_transport", keys.FAILURE_TRANSPORT)
        assertEquals("failure_address_family", keys.FAILURE_ADDRESS_FAMILY)
        assertEquals("failure_retryable", keys.FAILURE_RETRYABLE)
        assertEquals("failure_fallback_allowed", keys.FAILURE_FALLBACK_ALLOWED)
        assertEquals("failure_severity", keys.FAILURE_SEVERITY)
        assertEquals("failure_remediation_key", keys.FAILURE_REMEDIATION_KEY)
        assertEquals("failure_sanitized_detail", keys.FAILURE_SANITIZED_DETAIL)
        assertEquals("failure_cause_code", keys.FAILURE_CAUSE_CODE)
        assertEquals("failure_cause_stage", keys.FAILURE_CAUSE_STAGE)
        assertEquals("transport", keys.TRANSPORT)
        assertEquals("address_family", keys.ADDRESS_FAMILY)
        assertEquals("connected_at", keys.CONNECTED_AT)
        assertEquals("download_bytes_per_second", keys.DOWNLOAD_BYTES_PER_SECOND)
        assertEquals("upload_bytes_per_second", keys.UPLOAD_BYTES_PER_SECOND)
        assertEquals("downloaded_bytes", keys.DOWNLOADED_BYTES)
        assertEquals("uploaded_bytes", keys.UPLOADED_BYTES)
        assertEquals("reconnect_count", keys.RECONNECT_COUNT)
        assertEquals("active_listeners", keys.ACTIVE_LISTENERS)
        assertEquals("active_socks5_listeners", keys.ACTIVE_SOCKS5_LISTENERS)
        assertEquals("active_http_listeners", keys.ACTIVE_HTTP_LISTENERS)
        assertEquals("active_frontends", keys.ACTIVE_FRONTENDS)
        assertEquals("tunnel_ipv4_available", keys.TUNNEL_IPV4_AVAILABLE)
        assertEquals("tunnel_ipv6_available", keys.TUNNEL_IPV6_AVAILABLE)
        assertEquals("exit_ipv4", keys.EXIT_IPV4)
        assertEquals("exit_ipv6", keys.EXIT_IPV6)
        assertEquals("exit_city", keys.EXIT_CITY)
        assertEquals("exit_country", keys.EXIT_COUNTRY)
        assertEquals("exit_country_code", keys.EXIT_COUNTRY_CODE)
        assertEquals("exit_flag_svg", keys.EXIT_FLAG_SVG)
        assertEquals("kill_switch_state", keys.KILL_SWITCH_STATE)
        assertEquals("platform_lockdown", keys.PLATFORM_LOCKDOWN)
        assertEquals("always_on", keys.ALWAYS_ON)
        assertEquals("vpn_service_state", keys.VPN_SERVICE_STATE)
        assertEquals("vpn_process_state", keys.VPN_PROCESS_STATE)
        assertEquals("tun_fd_valid", keys.TUN_FD_VALID)
        assertEquals("tun_interface_present", keys.TUN_INTERFACE_PRESENT)
        assertEquals("underlying_network_present", keys.UNDERLYING_NETWORK_PRESENT)
        assertEquals("underlying_family_mask", keys.UNDERLYING_FAMILY_MASK)
        assertEquals("network_generation", keys.NETWORK_GENERATION)
        assertEquals("dns_server_count", keys.DNS_SERVER_COUNT)
        assertEquals("native_runtime_state", keys.NATIVE_RUNTIME_STATE)
        assertEquals("foreground_notification_state", keys.FOREGROUND_NOTIFICATION_STATE)
        assertEquals("pending_cleanup", keys.PENDING_CLEANUP)

        assertEquals("connected", wire[keys.PHASE])
        assertEquals("degraded path", wire[keys.WARNING])
        assertEquals("E_TEST", wire[keys.ERROR_CODE])
        assertEquals("H3_HANDSHAKE_TIMEOUT", wire[keys.FAILURE_CODE])
        assertEquals("quic_handshake", wire[keys.FAILURE_STAGE])
        assertEquals("h3", wire[keys.FAILURE_TRANSPORT])
        assertEquals("ipv6", wire[keys.FAILURE_ADDRESS_FAMILY])
        assertEquals(true, wire[keys.FAILURE_RETRYABLE])
        assertEquals(true, wire[keys.FAILURE_FALLBACK_ALLOWED])
        assertEquals("warning", wire[keys.FAILURE_SEVERITY])
        assertEquals("try_http2", wire[keys.FAILURE_REMEDIATION_KEY])
        assertEquals("attempt 2", wire[keys.FAILURE_SANITIZED_DETAIL])
        assertEquals("H2_TCP_CONNECT_FAILED", wire[keys.FAILURE_CAUSE_CODE])
        assertEquals("socket_connect", wire[keys.FAILURE_CAUSE_STAGE])
        assertEquals("h3", wire[keys.TRANSPORT])
        assertEquals("dual", wire[keys.ADDRESS_FAMILY])
        assertEquals("2024-01-01T00:00:00Z", wire[keys.CONNECTED_AT])
        assertEquals(11L, wire[keys.DOWNLOAD_BYTES_PER_SECOND])
        assertEquals(22L, wire[keys.UPLOAD_BYTES_PER_SECOND])
        assertEquals(33L, wire[keys.DOWNLOADED_BYTES])
        assertEquals(44L, wire[keys.UPLOADED_BYTES])
        assertEquals(2, wire[keys.RECONNECT_COUNT])
        assertEquals(arrayListOf("127.0.0.1:1080", "[::1]:1080"), wire[keys.ACTIVE_LISTENERS])
        assertEquals(arrayListOf("[::1]:1080"), wire[keys.ACTIVE_SOCKS5_LISTENERS])
        assertEquals(arrayListOf("127.0.0.1:1080"), wire[keys.ACTIVE_HTTP_LISTENERS])
        assertEquals(arrayListOf("socks5", "http"), wire[keys.ACTIVE_FRONTENDS])
        assertEquals(true, wire[keys.TUNNEL_IPV4_AVAILABLE])
        assertEquals(true, wire[keys.TUNNEL_IPV6_AVAILABLE])
        assertEquals("1.1.1.1", wire[keys.EXIT_IPV4])
        assertEquals("2606:4700::1", wire[keys.EXIT_IPV6])
        assertEquals("Lisbon", wire[keys.EXIT_CITY])
        assertEquals("Portugal", wire[keys.EXIT_COUNTRY])
        assertEquals("PT", wire[keys.EXIT_COUNTRY_CODE])
        assertEquals("<svg/>", wire[keys.EXIT_FLAG_SVG])
        assertEquals("active", wire[keys.KILL_SWITCH_STATE])
        assertEquals(true, wire[keys.PLATFORM_LOCKDOWN])
        assertEquals(true, wire[keys.ALWAYS_ON])
        assertEquals("running", wire[keys.VPN_SERVICE_STATE])
        assertEquals("reachable", wire[keys.VPN_PROCESS_STATE])
        assertEquals(true, wire[keys.TUN_FD_VALID])
        assertEquals(true, wire[keys.TUN_INTERFACE_PRESENT])
        assertEquals(false, wire[keys.UNDERLYING_NETWORK_PRESENT])
        assertEquals(0, wire[keys.UNDERLYING_FAMILY_MASK])
        assertEquals(0L, wire[keys.NETWORK_GENERATION])
        assertEquals(0, wire[keys.DNS_SERVER_COUNT])
        assertEquals("stopped", wire[keys.NATIVE_RUNTIME_STATE])
        assertEquals("inactive", wire[keys.FOREGROUND_NOTIFICATION_STATE])
        assertEquals(false, wire[keys.PENDING_CLEANUP])

        // Fingerprint dedup path shares the same wire map source as toBundle.
        assertTrue(snapshot.markBroadcastIfChanged(platform(tunnelOpen = true, alwaysOn = true)))
        assertFalse(snapshot.markBroadcastIfChanged(platform(tunnelOpen = true, alwaysOn = true)))
    }

    @Test
    fun applyNativeSnapshotMergesJsonFields() {
        val snapshot = state()
        val source =
            ServiceSnapshotState.NativeSnapshotFields(
                phase = "connected",
                warning = null,
                errorCode = null,
                failure =
                    ServiceSnapshotState.FailureFields(
                        code = "H3_HANDSHAKE_TIMEOUT",
                        stage = "quic_handshake",
                        transport = "h3",
                        addressFamily = "ipv4",
                        retryable = true,
                        fallbackAllowed = true,
                        severity = "warning",
                        remediationKey = "try_http2",
                    ),
                transport = "h3",
                addressFamily = "ipv4",
                downloadBytesPerSecond = 100,
                uploadBytesPerSecond = 50,
                downloadedBytes = 1000,
                uploadedBytes = 500,
                reconnectCount = 1,
                activeListeners = listOf("127.0.0.1:8080"),
                exitIpv4 = "203.0.113.10",
                exitIpv6 = null,
                exitCity = "Austin",
                exitCountry = "United States",
                exitCountryCode = "US",
                exitFlagSvg = "<svg id='us'/>",
            )

        val merge = snapshot.applyNativeSnapshot(source)

        assertEquals("connected", snapshot.phase)
        assertEquals("h3", snapshot.transport)
        assertEquals("ipv4", snapshot.addressFamily)
        assertEquals("H3_HANDSHAKE_TIMEOUT", snapshot.failure?.code)
        assertEquals("quic_handshake", snapshot.failure?.stage)
        assertEquals(100L, snapshot.downloadBytesPerSecond)
        assertEquals(50L, snapshot.uploadBytesPerSecond)
        assertEquals(1000L, snapshot.downloadedBytes)
        assertEquals(500L, snapshot.uploadedBytes)
        assertEquals(1, snapshot.reconnectCount)
        assertEquals(listOf("127.0.0.1:8080"), snapshot.activeListeners)
        assertEquals("203.0.113.10", snapshot.exitIpv4)
        assertNull(snapshot.exitIpv6)
        assertEquals("Austin", snapshot.exitCity)
        assertEquals("United States", snapshot.exitCountry)
        assertEquals("US", snapshot.exitCountryCode)
        assertEquals("<svg id='us'/>", snapshot.exitFlagSvg)
        assertNotNull(snapshot.connectedAt)
        assertTrue(merge.phaseChanged)
        assertEquals(
            ServiceSnapshotState.FlagCacheWrite("US", "<svg id='us'/>"),
            merge.cacheWrite,
        )

        val fields = snapshot.snapshotFields(platform())
        assertEquals("connected", fields.phase)
        assertEquals("h3", fields.transport)
        assertEquals("ipv4", fields.addressFamily)
        assertEquals("try_http2", fields.failure?.remediationKey)
        assertEquals(100L, fields.downloadBytesPerSecond)
        assertEquals(listOf("127.0.0.1:8080"), fields.activeListeners)
        assertEquals("203.0.113.10", fields.exitIpv4)
        assertEquals("US", fields.exitCountryCode)
        assertEquals("<svg id='us'/>", fields.exitFlagSvg)
    }

    @Test
    fun fingerprintDeduplicatesUnchangedBroadcasts() {
        val snapshot = state()
        snapshot.phase = "connected"
        snapshot.transport = "h3"
        val flags = platform()

        val firstFingerprint = snapshot.fingerprint(flags)
        assertTrue(snapshot.markBroadcastIfChanged(flags))
        assertEquals(firstFingerprint, snapshot.lastBroadcastFingerprintForTest())
        assertFalse(snapshot.markBroadcastIfChanged(flags))

        snapshot.downloadBytesPerSecond = 9
        val secondFingerprint = snapshot.fingerprint(flags)
        assertNotEquals(firstFingerprint, secondFingerprint)
        assertTrue(snapshot.markBroadcastIfChanged(flags))
        assertEquals(secondFingerprint, snapshot.lastBroadcastFingerprintForTest())
    }

    @Test
    fun killSwitchStateCoversActiveInactiveAndNotApplicable() {
        val snapshot = state()

        snapshot.phase = "connected"
        snapshot.killSwitchEnabled = true
        assertEquals("active", snapshot.killSwitchState(tunnelOpen = true, activeMode = "vpn"))

        // KS enabled but tunnel down (e.g. establishing / torn down) must not report active.
        snapshot.killSwitchEnabled = true
        assertEquals("inactive", snapshot.killSwitchState(tunnelOpen = false, activeMode = "vpn"))

        snapshot.killSwitchEnabled = false
        assertEquals("inactive", snapshot.killSwitchState(tunnelOpen = true, activeMode = "vpn"))

        assertEquals(
            "notApplicable",
            snapshot.killSwitchState(tunnelOpen = false, activeMode = "socks5"),
        )
    }

    @Test
    fun resetLeavesFingerprintForDedup() {
        val snapshot = state()
        snapshot.phase = "connected"
        snapshot.transport = "h3"
        val flags = platform()
        assertTrue(snapshot.markBroadcastIfChanged(flags))

        snapshot.reset("disconnected")

        // Fingerprint retained: identical post-reset broadcast is still deduped until state moves.
        assertNotNull(snapshot.lastBroadcastFingerprintForTest())
    }

    @Test
    fun notificationTextMatchesConnectionPhases() {
        val snapshot = state()

        snapshot.phase = "preparing"
        assertEquals("Preparing secure tunnel", snapshot.notificationText())

        snapshot.phase = "connectingH3"
        assertEquals("Connecting with HTTP/3", snapshot.notificationText())

        snapshot.phase = "connectingH2"
        assertEquals("Connecting with HTTP/2", snapshot.notificationText())

        snapshot.phase = "connected"
        snapshot.transport = "h3"
        assertEquals("Connected via H3", snapshot.notificationText())

        snapshot.phase = "degraded"
        assertEquals(
            "Connected, but some Internet access is limited. Open Usque for details.",
            snapshot.notificationText(),
        )
        snapshot.tunnelIpv4Available = true
        assertEquals("IPv6", snapshot.unavailableIpVersion())
        assertEquals("Connected, but IPv6 is unavailable. Open Usque for details.", snapshot.notificationText())
        snapshot.tunnelIpv4Available = false
        snapshot.tunnelIpv6Available = true
        assertEquals("IPv4", snapshot.unavailableIpVersion())
        assertEquals("Connected, but IPv4 is unavailable. Open Usque for details.", snapshot.notificationText())
        snapshot.tunnelIpv4Available = true
        assertEquals(null, snapshot.unavailableIpVersion())

        snapshot.phase = "reconnecting"
        assertEquals("Reconnecting securely", snapshot.notificationText())

        snapshot.phase = "error"
        assertEquals("Network service stopped after an error", snapshot.notificationText())

        snapshot.phase = "disconnecting"
        assertEquals("Disconnecting", snapshot.notificationText())

        snapshot.phase = "disconnected"
        assertEquals("Usque VPN", snapshot.notificationText())
    }

    @Test
    fun resetClearsCountersAndIdentityFields() {
        val snapshot = state()
        snapshot.phase = "connected"
        snapshot.warning = "x"
        snapshot.transport = "h3"
        snapshot.downloadBytesPerSecond = 5
        snapshot.exitCountryCode = "PT"
        snapshot.killSwitchEnabled = true

        snapshot.reset("disconnected")

        val fields = snapshot.snapshotFields(platform(tunnelOpen = false, activeMode = null))
        assertEquals("disconnected", fields.phase)
        assertNull(fields.warning)
        assertNull(fields.transport)
        assertEquals(0L, fields.downloadBytesPerSecond)
        assertNull(fields.exitCountryCode)
        assertEquals("notApplicable", fields.killSwitchState)
    }

    @Test
    fun recoveryResetPreservesKillSwitchIntentWithoutAdvertisingOldRuntimeData() {
        for (enabled in listOf(false, true)) {
            val snapshot = state()
            snapshot.killSwitchEnabled = enabled
            snapshot.phase = "connected"
            snapshot.transport = "h3"
            snapshot.errorCode = "PACKET_RECEIVE_FAILED"
            snapshot.warning = "The old chain stopped."
            snapshot.failure = ServiceSnapshotState.FailureFields("PACKET_RECEIVE_FAILED", "packet_receive")
            snapshot.activeFrontends = listOf("vpn", "socks5")
            snapshot.activeListeners = listOf("127.0.0.1:1080")
            snapshot.activeSocks5Listeners = snapshot.activeListeners
            snapshot.tunnelIpv4Available = true
            snapshot.tunnelIpv6Available = true
            snapshot.downloadBytesPerSecond = 123
            snapshot.uploadedBytes = 456
            snapshot.exitIpv4 = "203.0.113.7"
            snapshot.vpnGateJson = JSONObject().put("stage", "connected").toString()

            snapshot.resetForRecovery()

            val fields = snapshot.snapshotFields(platform())
            assertEquals("reconnecting", fields.phase)
            assertEquals(enabled, snapshot.killSwitchEnabled)
            assertEquals(if (enabled) "active" else "inactive", fields.killSwitchState)
            assertNull(fields.transport)
            assertNull(fields.warning)
            assertNull(fields.errorCode)
            assertNull(fields.failure)
            assertNull(fields.exitIpv4)
            assertNull(fields.vpnGateJson)
            assertTrue(fields.activeFrontends.isEmpty())
            assertTrue(fields.activeListeners.isEmpty())
            assertTrue(fields.activeSocks5Listeners.isEmpty())
            assertFalse(fields.tunnelIpv4Available)
            assertFalse(fields.tunnelIpv6Available)
            assertEquals(0L, fields.downloadBytesPerSecond)
            assertEquals(0L, fields.uploadedBytes)
        }
    }

    @Test
    fun retainedChainFailureKeepsProtectionAndErrorEvidenceForEverySourceAndFailureReason() {
        val sources =
            listOf("openvpn_custom", "wireguard_custom", "warp_wireguard", "vpn_gate", "http_proxy", "socks5_proxy")
        val reasons =
            mapOf(
                "transport" to "PACKET_RECEIVE_FAILED",
                "authentication" to "AUTHENTICATION_FAILED",
                "certificate" to "ENDPOINT_PIN_MISMATCH",
                "configuration" to "CONFIGURATION_INVALID",
                "protocol" to "CONFIGURATION_INVALID",
                "address_changed" to "ADDRESS_ASSIGNMENT_INVALID",
                "cleanup" to "CONFIGURATION_INVALID",
            )
        for (source in sources) {
            for ((gateReason, code) in reasons) {
                val snapshot = state()
                snapshot.killSwitchEnabled = true
                snapshot.phase = "connected"
                snapshot.transport = "h3"
                snapshot.activeFrontends = listOf("vpn", "socks5")
                snapshot.tunnelIpv4Available = true
                snapshot.exitIpv4 = "203.0.113.7"
                val gate =
                    JSONObject()
                        .put("stage", "error")
                        .put("failure", gateReason)
                        .put("current_profile", JSONObject().put("source", source))
                val details = ServiceSnapshotState.FailureFields(code, "packet_receive")
                val reason = ConnectionFailure(code, "The chain failed.", VpnGateFields.stoppedStatus(gate), details)

                snapshot.retainFailure(reason)

                val fields = snapshot.snapshotFields(platform())
                assertEquals("error", fields.phase)
                assertEquals("active", fields.killSwitchState)
                assertTrue(snapshot.killSwitchEnabled)
                assertEquals(code, fields.errorCode)
                assertEquals("The chain failed.", fields.warning)
                assertEquals(details, fields.failure)
                assertNull(fields.transport)
                assertNull(fields.exitIpv4)
                assertTrue(fields.activeFrontends.isEmpty())
                assertFalse(fields.tunnelIpv4Available)
                val stoppedGate = VpnGateFields.decodeStatus(fields.vpnGateJson)!!
                assertEquals("error", stoppedGate["stage"])
                assertEquals(gateReason, stoppedGate["failure"])
                assertEquals(source, (stoppedGate["current_profile"] as Map<*, *>)["source"])

                snapshot.resetForDisconnect()

                assertEquals("disconnected", snapshot.phase)
                assertFalse(snapshot.killSwitchEnabled)
                assertNull(snapshot.errorCode)
                assertNull(snapshot.warning)
                assertNull(snapshot.failure)
                assertNull(snapshot.vpnGateJson)
                assertEquals("notApplicable", snapshot.snapshotFields(platform(false, null)).killSwitchState)
            }
        }
    }

    @Test
    fun retainedFailureDoesNotArmADisabledKillSwitchOrChangeExplicitDisconnectSemantics() {
        val reason = ConnectionFailure("ENDPOINT_PIN_MISMATCH", "The endpoint identity was rejected.")
        val retained = state()
        retained.killSwitchEnabled = false
        retained.retainFailure(reason)
        assertFalse(retained.killSwitchEnabled)
        assertEquals("inactive", retained.snapshotFields(platform()).killSwitchState)
        assertEquals(reason.code, retained.errorCode)

        val disconnected = state()
        disconnected.killSwitchEnabled = true
        disconnected.resetForDisconnect(reason)
        assertFalse(disconnected.killSwitchEnabled)
        assertEquals("error", disconnected.phase)
        assertEquals(reason.code, disconnected.errorCode)
        assertEquals("notApplicable", disconnected.snapshotFields(platform(false, null)).killSwitchState)
    }
}
