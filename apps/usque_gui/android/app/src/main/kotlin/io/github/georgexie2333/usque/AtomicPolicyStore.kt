package io.github.georgexie2333.usque

import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.RandomAccessFile
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.util.concurrent.ConcurrentHashMap

/** Non-secret policy. Every read and patch shares a stable cross-process lock. */
internal class AtomicPolicyStore(
    private val file: File,
    private val migrate: () -> Map<String, Any?> = { emptyMap() },
) {
    private data class State(
        val revision: Long,
        val values: Map<String, Any?>,
    )

    private fun <T> locked(action: (RandomAccessFile) -> T): T {
        val path = file.canonicalPath
        return synchronized(locks.computeIfAbsent(path) { Any() }) {
            val parent = requireNotNull(file.parentFile)
            check(parent.isDirectory || parent.mkdirs()) { "Policy directory unavailable" }
            RandomAccessFile(File(parent, "${file.name}.lock"), "rw").use { lockFile ->
                lockFile.channel.lock().use { action(lockFile) }
            }
        }
    }

    private fun readLocked(): State {
        if (!file.exists()) {
            val initial = State(1, migrate())
            writeLocked(initial)
            return initial
        }
        check(file.length() <= 4 * 1024 * 1024) { "Policy exceeds size limit" }
        val json = JSONObject(file.readText(Charsets.UTF_8))
        check(json.getInt("schema") == 1) { "Unsupported policy schema" }
        val revision = json.getLong("revision")
        check(revision >= 0) { "Invalid policy revision" }
        val values = json.getJSONObject("values")
        return State(
            revision,
            values.keys().asSequence().associateWith { key ->
                when (val value = values.get(key)) {
                    is JSONArray -> {
                        (0 until value.length())
                            .map {
                                val item = value.get(it)
                                check(item is String) { "Policy set contains a non-string value" }
                                item
                            }.toSet()
                    }

                    JSONObject.NULL -> {
                        null
                    }

                    else -> {
                        value
                    }
                }
            },
        )
    }

    private fun writeLocked(state: State) {
        val values = JSONObject()
        state.values.forEach { (key, value) ->
            values.put(key, if (value is Set<*>) JSONArray(value.toList()) else value)
        }
        val bytes =
            JSONObject()
                .put("schema", 1)
                .put("revision", state.revision)
                .put("values", values)
                .toString()
                .toByteArray(Charsets.UTF_8)
        check(bytes.size <= 4 * 1024 * 1024) { "Policy exceeds size limit" }
        val pending = File(file.parentFile, "${file.name}.new")
        try {
            FileOutputStream(pending).use { output ->
                output.write(bytes)
                output.fd.sync()
            }
            // Android minSdk 26 and Windows host tests support java.nio. Never
            // fall back to a non-atomic overwrite if the filesystem rejects it.
            Files.move(
                pending.toPath(),
                file.toPath(),
                StandardCopyOption.ATOMIC_MOVE,
                StandardCopyOption.REPLACE_EXISTING,
            )
        } finally {
            if (pending.exists() && !pending.delete()) throw IOException("Policy temporary cleanup failed")
        }
    }

    // A separate tombstone also covers failure to open the policy lock.
    // Only a confirmed user start can remove it, after the new JSON is durable.
    private val stopped = File(file.parentFile, "${file.name}.stopped")

    private fun markStopped() {
        FileOutputStream(stopped).use { output ->
            output.write(1)
            output.fd.sync()
        }
    }

    fun checkedRecoveryProfile(key: String): String? =
        locked { lock ->
            if (lock.length() == 0L && Files.notExists(stopped.toPath())) {
                readLocked().values[key] as String?
            } else {
                null
            }
        }

    fun recoveryProfile(key: String): String? = runCatching { checkedRecoveryProfile(key) }.getOrNull()

    // The saved recovery target may still be A while the service starts B.
    // The same cross-process lock orders native admission and account deletion.
    fun <T> whileProfileIdle(
        key: String,
        profileId: String,
        action: () -> T,
    ): T? =
        locked {
            val values = readLocked().values
            val active = (values[key] as String?)?.let { json -> JSONObject(json).getString("id") }
            val owners = values[OWNERS] as Set<*>?
            val id = canonicalId(profileId)
            if (active?.let(::canonicalId) == id || owners?.contains(id) == true) null else action()
        }

    fun revokeRecovery(
        key: String,
        holdOwners: Boolean = false,
    ): Boolean {
        try {
            markStopped()
        } catch (_: IOException) {
            // The independent lock marker and atomic erase are still attempted.
        }
        return try {
            locked { lock ->
                try {
                    lock.setLength(1)
                    lock.fd.sync()
                } catch (_: IOException) {
                    // Still erase even on a full filesystem.
                }
                val current = readLocked()
                val next = (current.values - key).toMutableMap()
                if (holdOwners) {
                    val previous = (current.values[key] as? String)?.let { JSONObject(it).optString("id") }
                    if (!previous.isNullOrBlank()) {
                        next[OWNERS] = ownerIds(current.values) + canonicalId(previous)
                    }
                } else {
                    next.remove(OWNERS)
                }
                writeLocked(State(Math.addExact(current.revision, 1), next))
            }
            true
        } catch (_: Exception) {
            false
        }
    }

    fun finishStop(): Boolean =
        runCatching {
            locked { lock ->
                if (lock.length() == 0L && Files.notExists(stopped.toPath())) return@locked
                val current = readLocked()
                if (current.values.containsKey(OWNERS)) {
                    writeLocked(State(Math.addExact(current.revision, 1), current.values - OWNERS))
                }
            }
            true
        }.getOrDefault(false)

    fun snapshot(): Map<String, Any?> = locked { readLocked().values.toMap() }

    fun revision(): Long = locked { readLocked().revision }

    fun contains(key: String): Boolean = locked { readLocked().values.containsKey(key) }

    fun getString(
        key: String,
        fallback: String?,
    ): String? =
        locked {
            val value = readLocked().values[key]
            check(value == null || value is String) { "Policy value is not a string" }
            value ?: fallback
        }

    fun getBoolean(
        key: String,
        fallback: Boolean,
    ): Boolean =
        locked {
            val value = readLocked().values[key]
            check(value == null || value is Boolean) { "Policy value is not a boolean" }
            value ?: fallback
        }

    fun getStringSet(
        key: String,
        fallback: Set<String>?,
    ): Set<String>? =
        locked {
            val value = readLocked().values[key]
            check(value == null || value is Set<*>) { "Policy value is not a string set" }
            value
                ?.map {
                    require(it is String)
                    it
                }?.toSet() ?: fallback
        }

    fun edit(): Editor = Editor()

    fun edit(action: Editor.() -> Unit) {
        val editor = edit()
        editor.action()
        check(editor.commit()) { "Policy commit failed" }
    }

    inner class Editor {
        private val patch = linkedMapOf<String, Any?>()
        private var clear = false

        fun putString(
            key: String,
            value: String?,
        ): Editor = apply { patch[key] = value }

        fun putBoolean(
            key: String,
            value: Boolean,
        ): Editor = apply { patch[key] = value }

        fun putStringSet(
            key: String,
            value: Set<String>?,
        ): Editor = apply { patch[key] = value?.toSet() }

        fun remove(key: String): Editor = apply { patch[key] = null }

        fun clear(): Editor = apply { clear = true }

        private fun applyLocked(admission: Boolean = false) {
            // An explicit full reset does not need the previous JSON contents.
            // All partial edits still require a valid prior state.
            val current =
                if (clear && !admission) {
                    runCatching { readLocked() }.getOrElse { State(0, emptyMap()) }
                } else {
                    readLocked()
                }
            val next = if (clear) mutableMapOf() else current.values.toMutableMap()
            patch.forEach { (key, value) -> if (value == null) next.remove(key) else next[key] = value }
            if (admission && OWNERS in patch) {
                // Consecutive starts may overtake an asynchronous stop. Only a
                // confirmed stop or stable handoff may shrink this set.
                next[OWNERS] = ownerIds(current.values) + ownerIds(next)
            }
            val revision = if (clear && current.revision == Long.MAX_VALUE) 1L else Math.addExact(current.revision, 1)
            writeLocked(State(revision, next))
        }

        fun protectProfiles(vararg profiles: String?): Editor =
            putStringSet(
                OWNERS,
                profiles.filterNotNull().map { canonicalId(JSONObject(it).getString("id")) }.toSet(),
            )

        fun commitForConnection(
            explicit: Boolean = true,
            admit: () -> Boolean = { true },
        ): Boolean =
            try {
                locked { lock ->
                    val disabled = lock.length() != 0L || !Files.notExists(stopped.toPath())
                    if ((!explicit && disabled) || !admit()) return@locked false
                    if (disabled) markStopped()
                    applyLocked(admission = true)
                    if (disabled) {
                        lock.setLength(0)
                        lock.fd.sync()
                        Files.delete(stopped.toPath())
                    }
                    true
                }
            } catch (_: Exception) {
                false
            }

        fun commit(): Boolean =
            try {
                locked { applyLocked() }
                true
            } catch (_: IOException) {
                false
            }
    }

    companion object {
        private const val OWNERS = "connection_owner_ids"

        private fun ownerIds(values: Map<String, Any?>): Set<String> =
            (values[OWNERS] as Set<*>?)?.map { it as String }?.toSet().orEmpty()

        // Keep the compact spelling used by earlier recovery files.
        private fun canonicalId(value: String): String = compactAccountUuid(value) ?: value.trim().lowercase()

        private val locks = ConcurrentHashMap<String, Any>()
    }
}
