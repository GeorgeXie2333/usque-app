package io.github.georgexie2333.usque

import org.json.JSONArray
import org.json.JSONObject

internal object NetworkSettingsFields {
    const val VPN_PERMISSION_REQUIRED = "VPN_PERMISSION_REQUIRED"

    fun enablesVpn(request: JSONObject): Boolean {
        val changed = request.optJSONArray("changed_fields") ?: return false
        return (0 until changed.length()).any { changed.optString(it) == "frontends.tunnel" } &&
            request.optJSONObject("values")?.optJSONObject("frontends")?.opt("tunnel") == true
    }

    /** A UI-process configuration read is not an observation of the VPN owner. */
    fun persistedOnly(value: String): Map<String, Any?> {
        require(value.length <= LargeIpcPayload.MAX_SETTINGS_CHARS)
        val source = JSONObject(value)
        val projected = JSONObject().put("runtime_observed", false)
        for (key in listOf("stored_profile", "shared_network_profile")) {
            source.optJSONObject(key)?.let { projected.put(key, it) }
        }
        return objectMap(projected)
    }

    fun decodeObject(
        value: String,
        stripPrivate: Boolean = true,
        maxChars: Int = LargeIpcPayload.MAX_SUBSCRIPTION_CHARS,
    ): Map<String, Any?> {
        require(value.length <= maxChars)
        val source = JSONObject(value)
        if (stripPrivate) {
            source.remove("target")
            source.remove("preview_target")
            source.remove("network_settings")
        }
        return objectMap(source)
    }

    fun decode(value: String): Map<String, Any?> {
        require(value.length <= LargeIpcPayload.MAX_SETTINGS_CHARS)
        val source = JSONObject(value)
        require(source.getString("source_epoch").isNotBlank())
        require(source.getLong("sequence") >= 0)
        source.remove("target")
        return objectMap(source)
    }

    fun savedProfile(
        requested: String,
        catalog: String,
    ): String {
        val id = JSONObject(requested).getString("id")
        return CurrentAccountProfile.find(JSONObject(catalog), id)?.toString()
            ?: error("The saved account is unavailable")
    }

    // Field order in JSON objects is immaterial. Array order controls rule
    // precedence and backup priority. A matching revision alone is insufficient.
    fun sameGroupRouting(
        previous: JSONObject,
        current: JSONObject,
    ): Boolean {
        val key = "group_routing"
        if (previous.isNull(key) || current.isNull(key)) return previous.isNull(key) && current.isNull(key)
        val left = previous.optJSONObject(key) ?: return false
        val right = current.optJSONObject(key) ?: return false
        val old = routingMap(left) ?: return false
        val saved = routingMap(right) ?: return false
        if (old != saved) return false
        if (left.opt("enabled") != true) return true
        // Home, pre-existing overrides and the group must describe one grant.
        // A matching group revision alone cannot restore a previous bypass.
        if (previous.optString("id").isBlank() || previous.optString("id") != current.optString("id")) return false
        if (ChainProfileFields.selection(previous) != ChainProfileFields.selection(current)) return false
        val fields =
            listOf("routing", "geo_direct_countries", "allow_lan", "disable_quic", "kill_switch", "private_network")
        return fields.all {
            convert(previous.opt(it)) == convert(current.opt(it))
        }
    }

    // Use only serde defaults shared by the engine and the recovery writer.
    // Never sort an array or discard a nonempty field during normalization.
    private fun routingMap(plan: JSONObject): Map<String, Any?>? {
        val result = objectMap(plan).toMutableMap()
        if (result["enabled"] !is Boolean || result.keys.any { it !in planFields }) return null
        if ("revision" !in result) result["revision"] = 0
        if ("dns" !in result) result["dns"] = "selective"
        if ("preconnect" !in result) result["preconnect"] = false
        if ("block_unidentified" !in result) result["block_unidentified"] = false
        if ("real_ip_domains" !in result) result["real_ip_domains"] = emptyList<Any>()
        val groups = plan.optJSONArray("groups")
        if (groups != null) {
            result["groups"] =
                (0 until groups.length()).map {
                    val row = objectMap(groups.optJSONObject(it) ?: return null).toMutableMap()
                    if ("backups" !in row) row["backups"] = emptyList<Any>()
                    if ("require_udp" !in row) row["require_udp"] = false
                    row
                }
        }
        if (plan.isNull("options")) {
            result.remove("options")
        } else {
            val options = objectMap(plan.optJSONObject("options") ?: return null).toMutableMap()
            if (options.remove("version") != 2 || options.keys.any { it !in optionFields }) return null
            for ((field, value) in options.toMap()) {
                if (field == "service_dns") {
                    if (value !is Map<*, *>) return null
                    if (value.isEmpty()) options.remove(field)
                } else {
                    if (value !is List<*>) return null
                    if (value.isEmpty()) options.remove(field)
                }
            }
            if (options.isEmpty()) result.remove("options") else result["options"] = options
        }
        return result
    }

    private val planFields =
        setOf(
            "revision",
            "enabled",
            "preconnect",
            "dns",
            "block_unidentified",
            "real_ip_domains",
            "groups",
            "domains",
            "ips",
            "options",
        )
    private val optionFields =
        setOf(
            "targets",
            "filters",
            "dns_rules",
            "service_dns",
            "policies",
            "bundles",
            "paused_groups",
            "paused_updates",
            "block_quic",
            "pinned",
        )

    private fun objectMap(source: JSONObject): Map<String, Any?> =
        source.keys().asSequence().associateWith { convert(source.get(it)) }

    private fun convert(value: Any?): Any? =
        when (value) {
            null, JSONObject.NULL -> null
            is JSONObject -> objectMap(value)
            is JSONArray -> (0 until value.length()).map { convert(value.get(it)) }
            else -> value
        }
}
