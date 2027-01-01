package io.github.georgexie2333.usque

import org.json.JSONObject

/** Bounded native/Messenger/Flutter bridge. Unknown keys and raw text never cross it. */
internal object NetworkQualityFields {
    const val MAX_JSON_BYTES = 16 * 1024
    const val MAX_CAPABILITIES_JSON_BYTES = 16 * 1024
    private val availability = setOf("unknown", "available", "unsupported", "notReady", "stale")
    private val levels = setOf("unknown", "good", "fair", "poor", "limitedData", "disconnected")
    private val queueKinds =
        setOf(
            "tunToTransport",
            "proxyToTransport",
            "transportOutgoing",
            "h3DatagramSend",
            "h3WireSend",
            "transportToTun",
            "transportToProxy",
            "directDns",
        )
    private val pmtuPhases = setOf("unsupported", "unknown", "probing", "stable", "revalidating", "degraded")
    private val migrationPhases =
        setOf("idle", "preparing_socket", "probing", "validated", "promoting", "stable", "aborted")
    private val migrationReasons =
        setOf(
            "family_unavailable",
            "socket_protect_failed",
            "generation_changed_during_setup",
            "peer_cid_unavailable",
            "local_cid_unavailable",
            "path_probe_rejected",
            "path_validation_timeout",
            "superseded",
            "promotion_failed",
            "connection_closed",
            "unsupported",
        )
    private val dnsPhases = setOf("system", "connecting", "ready", "degraded", "disabled")
    private val dnsModes = setOf("unknown", "physicalSystem", "doh", "dot")
    private val dnsReasons = setOf("timeout", "query_failed", "network_changed", "unsupported")
    private val instanceId =
        Regex("^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-4[0-9a-fA-F]{3}-[89abAB][0-9a-fA-F]{3}-[0-9a-fA-F]{12}$")
    private val metricNumbers =
        setOf(
            "latest_rtt_milliseconds",
            "smoothed_rtt_milliseconds",
            "minimum_rtt_milliseconds",
            "rtt_variance_milliseconds",
            "interval_loss_basis_points",
            "congestion_window_bytes",
            "bytes_in_flight",
            "send_rate_bits_per_second",
            "packets_lost",
            "local_quic_packets_lost_observed",
            "local_quic_pto_count_observed",
            "bytes_lost",
            "tun_sink_drop_count",
            "quic_datagram_drop_count",
            "queue_oldest_age_milliseconds",
            "current_pmtu_bytes",
            "migration_attempt_count",
            "migration_success_count",
            "migration_failure_count",
            "last_migration_duration_milliseconds",
            "udp_send_syscall_count",
            "udp_recv_syscall_count",
            "udp_datagram_sent_count",
            "udp_datagram_received_count",
            "packet_buffer_pool_hit_count",
            "packet_buffer_pool_miss_count",
            "h2_flow_control_stall_count",
            "h2_flow_control_stall_total_milliseconds",
            "h2_flow_control_stall_max_milliseconds",
            "h2_stream_receive_window_bytes",
            "h2_connection_receive_window_bytes",
            "direct_dns_success_count",
            "direct_dns_failure_count",
            "direct_dns_timeout_count",
            "direct_dns_last_rtt_milliseconds",
            "pmtu_change_count",
            "pmtu_revalidation_failure_count",
            "pmtu_send_too_large_count",
        )
    private val metricAvailability =
        setOf(
            "latest_rtt_availability",
            "smoothed_rtt_availability",
            "minimum_rtt_availability",
            "rtt_variance_availability",
            "interval_loss_availability",
            "congestion_window_availability",
            "bytes_in_flight_availability",
            "send_rate_availability",
        )
    private val queueNumbers =
        setOf(
            "current_items",
            "capacity_items",
            "current_bytes",
            "capacity_bytes",
            "high_water_items",
            "high_water_bytes",
            "drop_items",
            "drop_bytes",
            "oldest_age_milliseconds",
            "enqueue_count",
            "dequeue_count",
        )
    private val directGatewayCounters =
        setOf(
            "fallback_total",
            "fallback_unavailable",
            "fallback_worker_failed",
            "fallback_flow_capacity",
            "fallback_setup_failed",
            "fallback_unsupported_target",
            "fallback_rewrite_failed",
            "flow_failures",
            "return_queue_drop_packets",
            "return_queue_drop_bytes",
        )

    /** Keep the log identity tied to the exact payload admitted to Messenger. */
    class Encoded private constructor(
        val json: String,
        val connectionInstanceId: String?,
    ) {
        companion object {
            fun from(source: JSONObject): Encoded? {
                val fields = sanitize(source)
                val json = JSONObject(fields).toString()
                if (json.toByteArray(Charsets.UTF_8).size > MAX_JSON_BYTES) return null
                return Encoded(json, fields["connection_instance_id"] as? String)
            }
        }
    }

    fun encode(source: JSONObject?): String? = source?.let { Encoded.from(it)?.json }

    fun decode(value: String?): Map<String, Any?>? {
        if (value == null || value.length > MAX_JSON_BYTES ||
            value.toByteArray(Charsets.UTF_8).size > MAX_JSON_BYTES
        ) {
            return null
        }
        return runCatching { sanitize(JSONObject(value)) }.getOrNull()
    }

    fun capabilityObject(value: String?): JSONObject? =
        if (value != null && value.length <= MAX_CAPABILITIES_JSON_BYTES &&
            value.toByteArray(Charsets.UTF_8).size <= MAX_CAPABILITIES_JSON_BYTES
        ) {
            runCatching { JSONObject(value) }.getOrNull()
        } else {
            null
        }

    fun capabilities(value: String?): Map<String, Boolean> {
        val source = capabilityObject(value)
        return listOf(
            "network_settings_application",
            "connection_scenarios",
            "network_quality",
            "encrypted_direct_dns",
            "encrypted_warp_dns",
            "warp_ipv4_only",
            "quic_migration",
            "automatic_pmtu",
            "l4_tcp",
            "l4_tun_tcp",
            "l4_dns_conversion",
            "l4_masque_connections",
            "vpn_gate_tcp",
            "vpn_gate_pool_favorites",
            "vpn_gate_epoch_requests",
            "vpn_gate_country",
            "chain_profile_import",
            "chain_openvpn_udp",
            "chain_wireguard",
            "chain_warp_wireguard",
            "chain_proton_vpn",
            "proton_account_warp_fallback",
            "proton_server_switching",
            "chain_http_proxy",
            "chain_socks5_proxy",
            "chain_proxy_encrypted_dns",
            "custom_bypass",
            "routing_rules",
            "live_ads_rules",
            "chain_openvpn_multi_endpoint",
            "application_quic_blocking",
            "account_metadata_mutations",
            "shared_proxy_auth_application",
            "automatic_endpoints",
            "endpoint_presets",
            "zero_trust_endpoint_editing",
            "zero_trust_private_network",
            "mesh_inbound",
            "exit_region",
            "exit_region_restricted_network",
            "group_routing",
            "group_runtime",
            "group_preconnect",
            "firefox_ip_protection",
            "endpoint_subscriptions",
            "endpoint_subscription_domain_endpoints",
            "endpoint_subscription_probe",
            "endpoint_subscription_connected_tun_probe",
            "warp_config_import",
            "p384_device_keys",
        ).associateWith {
            source?.opt(it) ==
                true
        }
    }

    /** Export only the existing typed allowlist; strip instance identifiers and
     * legacy zero-filled loss fields. Local QUIC loss is NOT downstream loss. */
    fun diagnostic(
        value: Any?,
        l4: Boolean,
    ): JSONObject? {
        val source =
            when (value) {
                is Map<*, *> -> JSONObject(value).toString()
                is String -> value
                else -> return null
            }
        val result = JSONObject(decode(source) ?: return null)
        result.remove("connection_instance_id")
        result.put("loss_scope", "local_quic_sender_not_peer_downlink")
        val metrics = result.optJSONObject("metrics")
        metrics?.remove("packets_lost")
        metrics?.remove("bytes_lost")
        if (l4 && metrics != null) {
            metrics.remove("quic_datagram_drop_count")
            metrics
                .keys()
                .asSequence()
                .filter { it.startsWith("h2_") }
                .toList()
                .forEach(metrics::remove)
        }
        return result
    }

    private fun sanitize(source: JSONObject): Map<String, Any?> {
        val metrics = numbers(source.optJSONObject("metrics"), metricNumbers).toMutableMap()
        for (key in metricAvailability) {
            metrics[key] =
                token(source.optJSONObject("metrics"), key, availability, "unknown")
        }
        val queues = source.optJSONArray("queues")
        val queueOutput =
            (0 until minOf(queues?.length() ?: 0, queueKinds.size))
                .mapNotNull { index ->
                    val value = queues?.optJSONObject(index) ?: return@mapNotNull null
                    val kind = token(value, "kind", queueKinds, "")
                    if (kind.isEmpty()) return@mapNotNull null
                    numbers(value, queueNumbers) +
                        mapOf(
                            "kind" to kind,
                            "availability" to token(value, "availability", availability, "unknown"),
                            "closed" to (value.opt("closed") == true),
                            "cancelled" to (value.opt("cancelled") == true),
                            "backpressure" to value.optJSONObject("backpressure")?.let { backpressure(it) },
                        )
                }.distinctBy { it["kind"] }
        val pmtu = source.optJSONObject("pmtu")
        val migration = source.optJSONObject("migration")
        val dns = source.optJSONObject("direct_dns")
        val samples = source.optJSONArray("samples")
        val sampleOutput =
            (0 until minOf(samples?.length() ?: 0, 16)).mapNotNull { index ->
                val sample = samples?.optJSONObject(index) ?: return@mapNotNull null
                val sequence = number(sample, "sequence") ?: return@mapNotNull null
                val at = number(sample, "sampled_at_unix_ms") ?: return@mapNotNull null
                val monotonic = number(sample, "monotonic_millis") ?: return@mapNotNull null
                if (sequence <= 0 || at <= 0 || at > 8_640_000_000_000_000L ||
                    monotonic > 8_640_000_000_000_000L
                ) {
                    return@mapNotNull null
                }
                numbers(sample, setOf("downloaded_bytes", "uploaded_bytes", "rtt_ms")) +
                    mapOf(
                        "sequence" to sequence,
                        "sampled_at_unix_ms" to at,
                        "monotonic_millis" to monotonic,
                        "loss_basis_points" to number(sample, "loss_basis_points")?.takeIf { it <= 10_000 },
                    )
            }
        return mapOf(
            "udp_socket_receive" to
                source.optJSONObject("udp_socket_receive")?.let { socket ->
                    val observation = L4StatusFields.receive(socket.optJSONObject("observation"))?.toMutableMap()
                    // H3 CONNECT-IP uses DATAGRAM, not the L4 body/TUN bridge series.
                    observation?.remove("history")
                    observation?.remove("history_dropped")
                    numbers(socket, setOf("receive_buffer_bytes", "send_buffer_bytes")) +
                        mapOf("observation" to observation)
                },
            "transport_performance" to source.optJSONObject("transport_performance")?.let { performance(it) },
            "direct_gateway" to source.optJSONObject("direct_gateway")?.let { directGateway(it) },
            "samples" to sampleOutput,
            "sampled_at_unix_ms" to number(source, "sampled_at_unix_ms"),
            "connection_instance_id" to (source.opt("connection_instance_id") as? String)?.takeIf(instanceId::matches),
            "level" to token(source, "level", levels, "unknown"),
            "metrics" to metrics,
            "queues" to queueOutput,
            "pmtu" to
                (
                    numbers(
                        pmtu,
                        setOf(
                            "outer_pmtu_bytes",
                            "effective_connect_ip_payload_bytes",
                            "change_count",
                            "revalidation_failure_count",
                            "send_too_large_count",
                        ),
                    ) +
                        mapOf(
                            "availability" to token(pmtu, "availability", availability, "unknown"),
                            "effective_payload_availability" to
                                token(pmtu, "effective_payload_availability", availability, "unknown"),
                            "phase_code" to token(pmtu, "phase_code", pmtuPhases, "unknown"),
                        )
                ),
            "migration" to
                (
                    numbers(
                        migration,
                        setOf("attempt_count", "success_count", "failure_count", "last_duration_milliseconds"),
                    ) +
                        mapOf(
                            "phase_code" to token(migration, "phase_code", migrationPhases, "idle"),
                            "last_reason_code" to token(migration, "last_reason_code", migrationReasons, ""),
                        )
                ),
            "direct_dns" to
                (
                    numbers(dns, setOf("success_count", "failure_count", "timeout_count", "last_rtt_milliseconds")) +
                        mapOf(
                            "mode" to token(dns, "mode", dnsModes, "unknown"),
                            "phase_code" to token(dns, "phase_code", dnsPhases, "disabled"),
                            "last_reason_code" to token(dns, "last_reason_code", dnsReasons, ""),
                        )
                ),
        )
    }

    private fun buckets(
        source: JSONObject,
        key: String,
        limit: Int,
    ): List<Long?> {
        val array = source.optJSONArray(key) ?: return emptyList()
        return (0 until minOf(array.length(), limit)).map { index -> counter(array.opt(index)) }
    }

    /** Native counters saturate at Long.MAX_VALUE before crossing JNI. Reject
     * coercions so malformed input cannot become a measured zero or a wrapped count. */
    private fun directGateway(source: JSONObject): Map<String, Long?> =
        directGatewayCounters.associateWith { key ->
            val raw = source.opt(key)
            val value =
                if (raw is Long) {
                    raw
                } else if (raw is Int) {
                    raw.toLong()
                } else if (raw is Short) {
                    raw.toLong()
                } else if (raw is Byte) {
                    raw.toLong()
                } else {
                    null
                }
            value?.takeIf { it >= 0 }
        }

    private fun backpressure(source: JSONObject): Map<String, Any?> =
        numbers(
            source,
            setOf("waits", "active", "completed", "cancelled", "closed", "errors", "total_us", "max_us"),
        ) +
            mapOf("buckets" to buckets(source, "buckets", 32))

    private fun performance(source: JSONObject): Map<String, Any?> =
        numbers(source, setOf("incoming_copy_bytes", "send_timeouts")) +
            mapOf(
                "h2" to
                    source.optJSONObject("h2")?.let {
                        numbers(
                            it,
                            setOf(
                                "data_frames",
                                "data_bytes",
                                "assembly_copy_bytes",
                                "batches",
                                "packets",
                                "packet_bytes",
                            ),
                        )
                    },
                "h3" to
                    source.optJSONObject("h3")?.let {
                        numbers(
                            it,
                            setOf(
                                "application_batches",
                                "application_packets",
                                "application_bytes",
                                "encode_pool_exhausted",
                                "datagram_queue_full",
                                "pmtu_deferred",
                                "wire_queue_full",
                                "quantum_limited",
                                "quic_no_progress_with_backlog",
                                "udp_would_block",
                                "udp_partial_sends",
                                "udp_message_too_large",
                            ),
                        )
                    },
                "h2_batch_sizes" to buckets(source, "h2_batch_sizes", 7),
                "h3_batch_sizes" to buckets(source, "h3_batch_sizes", 7),
            )

    private fun numbers(
        source: JSONObject?,
        keys: Set<String>,
    ): Map<String, Any?> =
        keys.associateWith {
            number(source, it)
        }

    private fun number(
        source: JSONObject?,
        key: String,
    ): Long? = counter(source?.opt(key))

    private fun counter(raw: Any?): Long? {
        val value = raw as? Number ?: return null
        val floating = value.toDouble()
        if (!floating.isFinite() || floating < 0 || floating % 1.0 != 0.0) return null
        return value.toLong().takeIf { it >= 0 }
    }

    private fun token(
        source: JSONObject?,
        key: String,
        allowed: Set<String>,
        fallback: String,
    ): String = (source?.opt(key) as? String)?.takeIf(allowed::contains) ?: fallback
}
