package io.github.georgexie2333.usque

import org.json.JSONObject

/** A confirmed session can survive ordinary settings edits, but a previous
 * exit or a revoked inbound grant cannot authorize a new connection. */
internal object RecoveryProfilePolicy {
    fun permitsStart(
        saved: String,
        vpnRequired: Boolean,
        hasPermission: () -> Boolean,
    ): Boolean =
        runCatching {
            if (VpnReconfigure.tunnelFrontendEnabled(saved)) hasPermission() else !vpnRequired
        }.getOrDefault(false)

    fun retained(
        confirmed: String?,
        target: String,
    ): String? =
        confirmed?.takeIf {
            runCatching { compatible(JSONObject(it), JSONObject(target)) }.getOrDefault(false)
        }

    private fun compatible(
        previous: JSONObject,
        target: JSONObject,
    ): Boolean {
        if (!NetworkSettingsFields.sameGroupRouting(previous, target)) return false
        val regional = ChainProfileFields.regionEnabled(previous) || ChainProfileFields.regionEnabled(target)
        val inbound = previous.optBoolean("mesh_inbound", false)
        if (!regional && !inbound) return true
        if (previous.optString("id").isBlank() || previous.optString("id") != target.optString("id")) return false
        if (inbound && target.opt("mesh_inbound") != true) return false
        return !regional || ChainProfileFields.selection(previous) == ChainProfileFields.selection(target)
    }

    // Read the catalog inside the connection admission lock. The process can
    // die between committing a new setting and retiring the old recovery JSON.
    fun canRestart(
        profile: JSONObject,
        catalog: JSONObject,
    ): Boolean {
        val id = profile.optString("id")
        if (id != catalog.optString("active_profile_id")) return false
        val current = CurrentAccountProfile.find(catalog, id) ?: return false
        return compatible(profile, current)
    }
}
