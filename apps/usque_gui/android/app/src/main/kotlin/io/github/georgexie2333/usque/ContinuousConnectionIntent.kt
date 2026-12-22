package io.github.georgexie2333.usque

import org.json.JSONObject

internal object ContinuousConnectionIntent {
    fun continuous(
        requested: String,
        current: String?,
    ): Boolean {
        val source = JSONObject(requested)
        return if (source.has("continuous")) {
            source.optBoolean("continuous")
        } else {
            current?.let { JSONObject(it).optBoolean("continuous") } == true
        }
    }

    fun inherit(
        requested: String,
        current: String?,
    ): String = JSONObject(requested).put("continuous", continuous(requested, current)).toString()

    /** Only a restart of the exit that already connected may retry it without a limit. */
    fun native(
        profile: String,
        recovering: Boolean,
    ): String = if (recovering) JSONObject(profile).put("recovering", true).toString() else profile

    fun ready(
        phase: String,
        nativeActive: Boolean,
        tunnelEnabled: Boolean,
        tunAttached: Boolean,
        reconfiguring: Boolean,
    ): Boolean =
        nativeActive && !reconfiguring && phase in setOf("connected", "degraded") &&
            (!tunnelEnabled || tunAttached)
}
