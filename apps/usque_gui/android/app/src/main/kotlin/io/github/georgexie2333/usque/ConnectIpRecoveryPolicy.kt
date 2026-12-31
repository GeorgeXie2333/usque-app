package io.github.georgexie2333.usque

import org.json.JSONObject

/** Failure eligibility only; the service owns profile, TUN, generation and cleanup admission. */
internal object ConnectIpRecoveryPolicy {
    private val networkFailures =
        setOf(
            "PHYSICAL_IPV4_UNAVAILABLE",
            "PHYSICAL_IPV6_UNAVAILABLE",
            "PHYSICAL_DNS_UNAVAILABLE",
            "PHYSICAL_NETWORK_CHANGED",
            "SOCKET_AFFINITY_INVALID",
            "H3_UDP_UNREACHABLE",
            "H3_HANDSHAKE_TIMEOUT",
            "H3_PROTOCOL_ERROR",
            "H3_DATAGRAM_UNAVAILABLE",
            "H3_CONNECTION_CLOSED",
            "PMTU_REVALIDATION_EXHAUSTED",
            "H2_TCP_CONNECT_FAILED",
            "H2_TLS_FAILED",
            "H2_STREAM_CLOSED",
            "H2_CONNECT_REJECTED",
            "H2_GOAWAY",
            "ALL_TRANSPORTS_FAILED",
            "PACKET_SEND_TIMEOUT",
            "PACKET_RECEIVE_STALLED",
            "L4_SESSION_UNAVAILABLE",
        )

    private val retryableGates = setOf<Any?>("transport", "directory_unavailable")

    /** Unknown, missing, inconsistent or terminal failures never authorize a restart. */
    fun canRecoverFailure(
        failure: ServiceSnapshotState.FailureFields?,
        errorCode: String?,
    ): Boolean =
        failure != null && failure.retryable && failure.code == errorCode && failure.code in networkFailures &&
            !isBoundedBindFailure(failure)

    private fun isBoundedBindFailure(failure: ServiceSnapshotState.FailureFields): Boolean =
        failure.code == "SOCKET_AFFINITY_INVALID" &&
            (failure.sanitizedDetail == "socket_bind_failed" || failure.sanitizedDetail == "socket_bind_exhausted")

    /** A failed protected socket is discarded; an established session may retry on a newer network. */
    fun canRecoverOnNetworkChange(
        failure: ServiceSnapshotState.FailureFields?,
        errorCode: String?,
        establishedSession: Boolean,
    ): Boolean = establishedSession && requiresNewNetwork(failure, errorCode)

    fun requiresNewNetwork(
        failure: ServiceSnapshotState.FailureFields?,
        errorCode: String?,
    ): Boolean {
        if (failure == null || failure.code != errorCode) return false
        return when (errorCode) {
            "SOCKET_PROTECTION_FAILED" -> {
                failure.stage == "socket_protection"
            }

            "SOCKET_AFFINITY_INVALID" -> {
                failure.stage == "socket_connect" && !failure.retryable &&
                    failure.sanitizedDetail == "socket_bind_exhausted"
            }

            else -> {
                false
            }
        }
    }

    /** Only continue a previously admitted recovery; this cannot authorize an initial restart. */
    fun canRecoverStartup(
        code: String?,
        failure: ServiceSnapshotState.FailureFields? = null,
    ): Boolean =
        if (failure != null) {
            canRecoverFailure(failure, code)
        } else {
            code == "ANDROID_WAITING_FOR_PHYSICAL_NETWORK"
        }

    /** Source-independent eligibility; the service separately validates the full profile and TUN. */
    fun canRecoverProfile(profile: JSONObject?): Boolean =
        profile != null &&
            when (ChainProfileFields.runtimeDataPlane(profile)) {
                "connect_ip" -> true
                "l4_proxy" -> ChainProfileFields.enabled(profile)
                else -> false
            }

    /** A chain may have an underlay failure, or the shared final gate's precise transport failure. */
    fun canRecoverChainFailure(
        failure: ServiceSnapshotState.FailureFields?,
        errorCode: String?,
        gateStatus: JSONObject?,
    ): Boolean {
        if (failure == null || !failure.retryable || failure.code != errorCode ||
            isBoundedBindFailure(failure) || !recoverableGate(gateStatus)
        ) {
            return false
        }
        val proton = protonRecovery(gateStatus)
        if (proton != null) {
            return gateStatus?.optString("stage") == "error" && failure.code == proton
        }
        // L4 maps only H3 reachability, handshake, closure and PMTU errors to this code.
        if (failure.code in networkFailures || failure.code == "L4_SESSION_UNAVAILABLE") return true
        // Transport and an unreachable node list map to this code for every chain source.
        // A generic packet error without the gate's typed reason is not sufficient.
        return failure.code == "PACKET_RECEIVE_FAILED" &&
            gateStatus != null && gateStatus.opt("failure") in retryableGates && gateStatus.opt("stage") == "error"
    }

    /** Continue only an already admitted chain recovery, using the current attempt's native evidence. */
    fun canRecoverChainStartup(
        code: String?,
        failure: ServiceSnapshotState.FailureFields?,
        gateStatus: JSONObject?,
    ): Boolean =
        if (code == "ANDROID_WAITING_FOR_PHYSICAL_NETWORK") {
            // This exact service-side wait precedes native startup, so it has no native failure body.
            failure == null && recoverableGate(gateStatus)
        } else {
            canRecoverChainFailure(failure, code, gateStatus)
        }

    private fun recoverableGate(gateStatus: JSONObject?): Boolean {
        val reason = gateStatus?.opt("failure")
        return reason == null || reason == JSONObject.NULL || reason in retryableGates ||
            protonRecovery(gateStatus) != null
    }

    private fun protonRecovery(gateStatus: JSONObject?): String? {
        if (gateStatus?.optJSONObject("current_profile")?.optString("source") != "proton_vpn") return null
        val failure = gateStatus.optJSONObject("failure")?.optJSONObject("proton") ?: return null
        return when (failure.optString("kind")) {
            "reconnect" -> "PROTON_RECONNECT_REQUIRED"
            "transport" -> "PROTON_TRANSPORT_FAILED"
            "restricted" -> "PROTON_SERVER_RESTRICTED"
            else -> null
        }
    }
}
