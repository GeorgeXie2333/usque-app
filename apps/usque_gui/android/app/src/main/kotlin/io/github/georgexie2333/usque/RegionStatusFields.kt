package io.github.georgexie2333.usque

import org.json.JSONArray
import org.json.JSONObject

/**
 * WARP exit region progress for the local UI. Only allowlisted kinds, country
 * codes and bounded counters cross the bridge: never a server address, name,
 * identifier, credential or account.
 */
internal object RegionStatusFields {
    private const val MAX_JSON_BYTES = 2 * 1024
    private const val MAX_ATTEMPTS = 16
    private val SOURCES = listOf("ipv6", "proton", "vpngate", "openvpn", "wireguard", "socks5", "firefox")
    private val stages =
        setOf("", "bootstrap", "config", "helper", "quic", "migration", "verify", "unconfirmed", "verified")
    private val outcomes = setOf("refreshing", "updated", "failed", "cancelled")
    private val counters =
        setOf("round", "ipv6_candidates", "proton_candidates", "gate_candidates", "gate_age_seconds")
    val exitDetails =
        setOf(
            "exit_region_no_verified_nodes",
            "exit_region_directory_unavailable",
            "exit_region_missing_helper",
            "exit_region_helper_unavailable",
            "exit_region_config",
            "exit_region_quic_silent",
            "exit_region_handshake",
            "exit_region_migration",
            "exit_region_unverified",
            "exit_region_warp_unavailable",
            "exit_region_wrong_country",
            "exit_region_timeout",
            "exit_region_cleanup",
        )

    fun shouldRecordRecovery(
        previous: String?,
        current: String?,
        phase: String,
        phaseChanged: Boolean,
    ): Boolean = phase == "reconnecting" && current != null && (phaseChanged || previous != current)

    /** The export excludes both target and measured countries and all helper IDs. */
    fun recovery(source: Map<*, *>?): Map<String, Any> {
        if (source == null) return emptyMap()
        val facts = mutableMapOf<String, Any>()
        for (key in counters) {
            val value = source[key]
            if (value !is Int && value !is Long) continue
            val number = (value as Number).toLong()
            val limit =
                when (key) {
                    "round" -> 4_294_967_295L
                    "gate_age_seconds" -> 253_402_300_799L
                    else -> MAX_ATTEMPTS.toLong()
                }
            if (number in 0..limit) facts[key] = number
        }
        for (key in listOf("trigger", "last_failure")) {
            (source[key] as? String)?.takeIf(DiagnosticsContract.failureCodes::contains)?.let { facts[key] = it }
        }
        for (key in listOf("gate_refresh", "proton_refresh")) {
            (source[key] as? String)?.takeIf(outcomes::contains)?.let { facts[key] = it }
        }
        return facts
    }

    private val COUNTRY = Regex("^[A-Z]{2}$")

    private fun country(value: Any?): String? =
        when (value) {
            null -> ""
            is String -> value.takeIf { it.isEmpty() || COUNTRY.matches(it) }
            else -> null
        }

    private fun count(value: Any?): Int? = (value as? Number)?.toLong()?.takeIf { it in 0..MAX_ATTEMPTS }?.toInt()

    /** Returns null for anything outside the contract instead of a partial status. */
    fun status(source: JSONObject?): Map<String, Any>? {
        if (source == null) return null
        val searching = source.opt("searching") as? Boolean ?: return null
        val target = country(source.opt("target_country")) ?: return null
        val verified = country(source.opt("verified_country")) ?: return null
        val maxAttempts = count(source.opt("max_attempts"))?.takeIf { it > 0 } ?: return null
        val attempts = count(source.opt("attempts"))?.takeIf { it <= maxAttempts } ?: return null
        val deadline = (source.opt("deadline_unix_ms") as? Number)?.toLong()?.takeIf { it >= 0 } ?: return null
        val winner = (source.opt("source") ?: "") as? String ?: return null
        if (winner.isNotEmpty() && winner !in SOURCES) return null
        val kinds = source.optJSONArray("sources") ?: JSONArray()
        if (kinds.length() > SOURCES.size) return null
        val sources = mutableListOf<String>()
        for (index in 0 until kinds.length()) {
            val kind = kinds.opt(index) as? String ?: return null
            if (kind !in SOURCES || kind in sources) return null
            sources += kind
        }
        val retryAt = source.opt("retry_at_unix_ms")
        if (retryAt != null && retryAt !is Int && retryAt !is Long) return null
        val retry = (retryAt as? Number)?.toLong() ?: 0L
        if (retry !in 0..253_402_300_799_999L) return null
        // Firefox is only valid in a Smart country round.
        if (winner == "firefox" || "firefox" in sources) {
            if (target.isEmpty() || "firefox" !in sources) return null
            if (sources.any { it !in setOf("ipv6", "proton", "vpngate", "firefox") }) return null
            if (winner.isNotEmpty() && winner !in sources) return null
        }
        val stage = source.opt("stage") ?: ""
        if (stage !is String || stage !in stages) return null
        val dnsFailed = source.opt("dns_failed") ?: false
        if (dnsFailed !is Boolean) return null
        val systemDns = source.opt("system_dns") ?: ""
        if (systemDns !is String || systemDns !in setOf("", "ok", "failed")) return null
        val viaH2Relay = source.opt("via_h2_relay") ?: false
        if (viaH2Relay !is Boolean) return null
        val facts = recovery(source.keys().asSequence().associateWith { source.opt(it) })
        return linkedMapOf<String, Any>(
            "stage" to stage,
            "dns_failed" to dnsFailed,
            "system_dns" to systemDns,
            "retry_at_unix_ms" to retry,
            "refreshing" to (facts.values.contains("refreshing")),
            "searching" to searching,
            "target_country" to target,
            "attempts" to attempts,
            "max_attempts" to maxAttempts,
            "deadline_unix_ms" to deadline,
            "sources" to sources,
            "verified_country" to verified,
            "source" to winner,
            "via_h2_relay" to viaH2Relay,
        ) + facts
    }

    fun encode(source: JSONObject?): String? = status(source)?.let { JSONObject(it).toString() }

    fun decode(value: String?): Map<String, Any>? {
        if (value == null || value.length > MAX_JSON_BYTES || value.toByteArray(Charsets.UTF_8).size > MAX_JSON_BYTES) {
            return null
        }
        return status(runCatching { JSONObject(value) }.getOrNull())
    }
}
