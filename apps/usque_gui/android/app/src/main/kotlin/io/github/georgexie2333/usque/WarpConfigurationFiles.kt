package io.github.georgexie2333.usque

import android.content.ContentResolver
import android.net.Uri
import android.provider.OpenableColumns
import java.io.InputStream

/**
 * One bounded, single-use read of a user-selected upstream `config.json`.
 *
 * The reply carries the display name and the bytes, or an error code; a path or
 * URI permission is never retained and no exception detail leaves this object.
 * The limit matches the Rust parser, which rejects anything larger itself.
 */
internal object WarpConfigurationFiles {
    const val MAX_BYTES = 32 * 1024
    const val MAX_COVER_BYTES = 64 * 1024

    fun read(
        resolver: ContentResolver,
        uri: Uri,
        rules: Boolean = false,
        cover: Boolean = false,
    ): Map<String, Any> {
        val name =
            try {
                resolver
                    .query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                    ?.use { cursor ->
                        if (cursor.moveToFirst()) cursor.getString(0) else null
                    }.orEmpty()
                    .substringAfterLast('/')
                    .substringAfterLast('\\')
            } catch (_: Exception) {
                ""
            }
        return read(name, rules, cover) { resolver.openInputStream(uri) }
    }

    internal fun read(
        name: String,
        rules: Boolean = false,
        cover: Boolean = false,
        open: () -> InputStream?,
    ): Map<String, Any> {
        val limit =
            when {
                rules -> 16 * 1024 * 1024
                cover -> MAX_COVER_BYTES
                else -> MAX_BYTES
            }
        val buffer = ByteArray(limit + 1)
        try {
            val count =
                open()?.use { input ->
                    var total = 0
                    while (total < buffer.size) {
                        val read = input.read(buffer, total, buffer.size - total)
                        if (read < 0) break
                        require(read > 0)
                        total += read
                    }
                    total
                } ?: error("File unavailable")
            if (count > limit) {
                val error =
                    when {
                        rules -> "MRS_LIMIT"
                        cover -> "REGION_COVER_TOO_LARGE"
                        else -> "IMPORT_CONFIG_TOO_LARGE"
                    }
                return mapOf("name" to name, "error" to error)
            }
            require(count > 0)
            return mapOf("name" to name, "bytes" to buffer.copyOf(count))
        } catch (_: Exception) {
            return mapOf("name" to name, "error" to "IMPORT_FILE_READ_FAILED")
        } finally {
            buffer.fill(0)
        }
    }

    fun clear(file: Map<String, Any>) {
        (file["bytes"] as? ByteArray)?.fill(0)
    }
}
