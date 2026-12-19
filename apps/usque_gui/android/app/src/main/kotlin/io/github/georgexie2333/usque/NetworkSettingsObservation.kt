package io.github.georgexie2333.usque

import org.json.JSONObject
import java.lang.ref.WeakReference

/** Main-thread cache. Never keep a retired profile or a parsed rules tree alive. */
internal class NetworkSettingsFlags {
    class Flags(
        val tunnel: Boolean,
        val killSwitch: Boolean,
    )

    private var generation = 0L
    private var source: WeakReference<String>? = null
    private var flags: Flags? = null

    fun read(
        generation: Long,
        profile: String?,
    ): Flags? {
        if (profile == null) return null
        if (generation == this.generation && source?.get() === profile) return flags
        val parsed = JSONObject(profile)
        val result = Flags(VpnReconfigure.tunnelFrontendEnabled(parsed), parsed.optBoolean("kill_switch"))
        this.generation = generation
        source = WeakReference(profile)
        flags = result
        return result
    }
}

/** Queue only immutable inputs. Build the nested JSON after the settings worker is available. */
internal class NetworkSettingsObservation(
    private val generation: Long,
    private val profile: String?,
    private val failedOperation: String?,
    private val unconfirmed: Boolean,
    private val previous: NetworkSettingsPublication.Version?,
) {
    fun command(): String {
        val request = JSONObject().put("session_id", generation.toString())
        if (failedOperation != null) {
            request.put("command", "failed").put("operation_id", failedOperation)
        } else {
            request
                .put("command", "observe")
                .put("profile", profile?.let { JSONObject(it) } ?: JSONObject.NULL)
                .put("applying", false)
                .put("unconfirmed", unconfirmed)
            if (previous != null && !unconfirmed && profile != null) {
                request.put("previous_observation", previous.request())
                val compactRequest = request.toString()
                if (fitsRequestLimit(compactRequest)) return compactRequest
                // Keep the original request admissible at the JNI byte limit.
                request.remove("previous_observation")
            }
        }
        return request.toString()
    }

    /** Conservative UTF-8 bound without allocating a second multi-MiB copy. */
    private fun fitsRequestLimit(json: String): Boolean {
        var spare = LargeIpcPayload.MAX_PROFILE_BYTES - json.length
        if (spare < 0) return false
        for (index in json.indices) {
            // At most three bytes per UTF-16 code unit, even for surrogate pairs.
            if (spare >= 2 * (json.length - index)) return true
            val code = json[index].code
            if (code > 0x7f) {
                spare -= if (code <= 0x7ff) 1 else 2
                if (spare < 0) return false
            }
        }
        return true
    }
}
