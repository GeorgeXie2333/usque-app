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
    private val SOURCES = listOf("ipv6", "proton", "vpngate", "openvpn", "wireguard", "socks5")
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
        return linkedMapOf(
            "searching" to searching,
            "target_country" to target,
            "attempts" to attempts,
            "max_attempts" to maxAttempts,
            "deadline_unix_ms" to deadline,
            "sources" to sources,
            "verified_country" to verified,
            "source" to winner,
        )
    }

    fun encode(source: JSONObject?): String? = status(source)?.let { JSONObject(it).toString() }

    fun decode(value: String?): Map<String, Any>? {
        if (value == null || value.length > MAX_JSON_BYTES || value.toByteArray(Charsets.UTF_8).size > MAX_JSON_BYTES) {
            return null
        }
        return status(runCatching { JSONObject(value) }.getOrNull())
    }
}
