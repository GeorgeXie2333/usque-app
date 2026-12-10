package io.github.georgexie2333.usque

import org.json.JSONObject

internal object BootConnectPolicy {
    fun profile(catalogJson: String): String? {
        val catalog = JSONObject(catalogJson)
        return CurrentAccountProfile
            .find(catalog, catalog.optString("active_profile_id"))
            ?.takeIf { it.optBoolean("auto_connect", false) }
            ?.toString()
    }
}
