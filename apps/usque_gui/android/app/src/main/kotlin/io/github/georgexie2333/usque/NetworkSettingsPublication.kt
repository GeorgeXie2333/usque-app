package io.github.georgexie2333.usque

import org.json.JSONObject

/**
 * Main-thread state for service events and new registrations. Keep one full result.
 * A compact JNI reply advances its sequence only. Never forward that reply over IPC.
 */
internal class NetworkSettingsPublication {
    data class Version(
        val epoch: String,
        val sequence: Long,
    ) {
        fun request(): JSONObject = JSONObject().put("source_epoch", epoch).put("sequence", sequence)

        fun header(): String = """{"source_epoch":"$epoch","sequence":$sequence,"""

        fun acknowledgement(): String = """{"unchanged":true,"source_epoch":"$epoch","sequence":$sequence}"""
    }

    private var full: String? = null
    private var original: Version? = null
    private var latest: Version? = null
    private var retry = false
    var acknowledgements = 0L
        private set

    val previous: Version?
        get() {
            val first = original ?: return null
            // Other catalogue writers and failed client-side reads may be invisible
            // to this service. Periodically deliver a full event on the existing beat.
            return latest?.takeUnless {
                retry || it.sequence == Long.MAX_VALUE || it.sequence - first.sequence >= MAX_SILENT_OBSERVATIONS
            }
        }

    fun clear() {
        full = null
        original = null
        latest = null
        retry = false
        acknowledgements = 0
    }

    fun retryDelivery() {
        retry = true
    }

    /** Rebuild only for a new binding or a failed delivery, including digit-width changes. */
    fun current(): String? {
        val body = full ?: return null
        val first = original ?: return body
        val version = latest ?: return body
        if (first == version) return body
        return buildString(body.length + 20) {
            append(version.header())
            append(body, first.header().length, body.length)
        }
    }

    fun accept(
        json: String,
        passive: Boolean = false,
        expected: Version? = null,
    ): String? {
        if (json.startsWith("""{"unchanged":""")) {
            if (!passive || expected == null || expected != latest || expected.sequence == Long.MAX_VALUE) {
                retryDelivery()
                return null
            }
            val next = expected.copy(sequence = expected.sequence + 1)
            if (json != next.acknowledgement()) {
                retryDelivery()
                return null
            }
            latest = next
            acknowledgements++
            if (!retry) return null
            // An event client could have failed to bind while this acknowledgement was in flight.
            retry = false
            return current()
        }
        full = json
        original = if (passive) readVersion(json) else null
        latest = original
        retry = false
        return json
    }

    private companion object {
        const val MAX_SILENT_OBSERVATIONS = 59L

        // Bounded prefix agreed with SettingsResponse in usque-android. Unknown
        // layouts remain full notifications. Never scan or decode nested rules.
        val header = Regex("""^\{"source_epoch":"([0-9a-f-]{36})","sequence":(0|[1-9][0-9]{0,18}),""")

        fun readVersion(json: String): Version? {
            val match = header.find(json) ?: return null
            val sequence = match.groupValues[2].toLongOrNull() ?: return null
            return Version(match.groupValues[1], sequence)
        }
    }
}
