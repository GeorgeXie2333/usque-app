package io.github.georgexie2333.usque

import org.json.JSONObject

internal object CurrentAccountProfile {
    // Worker only. A tile's last connection can predate a saved edit or an
    // account switch. Never fall back to it if the current catalog is absent.
    fun diagnostic(
        running: String?,
        loadCatalog: () -> String?,
    ): String? = running ?: runCatching { loadCatalog()?.let(::read) }.getOrNull()

    fun read(catalogJson: String): String? {
        val catalog = JSONObject(catalogJson)
        return find(catalog, catalog.optString("active_profile_id"))?.toString()
    }

    fun find(
        catalog: JSONObject,
        id: String,
    ): JSONObject? {
        if (id.isEmpty()) return null
        val profiles = catalog.optJSONArray("profiles") ?: return null
        for (index in 0 until profiles.length()) {
            val profile = profiles.getJSONObject(index)
            if (profile.optString("id") != id) continue
            val shared = catalog.optJSONObject("shared_network_profile")
            val merged = JSONObject(profile.toString())
            for (field in listOf("routing", "group_routing")) {
                if (!merged.has(field)) {
                    shared?.optJSONObject(field)?.let { merged.put(field, it) }
                }
            }
            return merged
        }
        return null
    }
}
