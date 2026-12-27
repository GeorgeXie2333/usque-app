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
        return objectMap(left) == objectMap(right)
    }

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
