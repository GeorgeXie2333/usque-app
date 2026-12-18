package io.github.georgexie2333.usque

import android.annotation.SuppressLint
import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import android.util.Base64
import java.io.File
import java.io.RandomAccessFile
import java.nio.ByteBuffer
import java.nio.file.Files
import java.security.KeyStore
import java.security.MessageDigest
import java.util.concurrent.ConcurrentHashMap
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private val uuidText = Regex("[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")

internal fun compactAccountUuid(value: String): String? {
    val raw =
        value
            .trim()
            .lowercase()
            .removePrefix("urn:uuid:")
            .removeSurrounding("{", "}")
    return when {
        uuidText.matches(raw) -> raw.replace("-", "")
        raw.length == 32 && raw.all { it in '0'..'9' || it in 'a'..'f' } -> raw
        else -> null
    }
}

internal fun canonicalAccountId(value: String): String {
    val raw = compactAccountUuid(value) ?: return value
    return listOf(
        raw.take(8),
        raw.substring(8, 12),
        raw.substring(12, 16),
        raw.substring(16, 20),
        raw.substring(20),
    ).joinToString("-")
}

/**
 * Encrypted storage for identity material. Ciphertexts live in private app
 * preferences while the non-exportable AES key remains in Android Keystore.
 *
 * Operational access is intentionally not authentication-gated: the dedicated
 * VPN process must reconnect in the background. A future reveal/copy UI must
 * independently require BiometricPrompt or device credentials.
 *
 * Identity migrations and wipes use synchronous commits so they are durable
 * before their callers continue.
 */
internal class SecureIdentityStore(
    context: Context,
) {
    internal enum class Record(
        val key: String,
    ) {
        WARP_SECRET("warp-secret"),
        MASQUE_PRIVATE_KEY("masque-private-key"),
        ACCESS_TOKEN("access-token"),
        DEVICE_ID("device-id"),
        LICENSE("license"),
        PENDING_CLEANUP_SECRET("pending-cleanup-secret"),
        PENDING_LICENSE_REGISTRATION("pending-license-registration"),
        RELEASE_ACK("release-ack"),
        PENDING_REPLACEMENT_IDENTITY("pending-replacement-identity"),
        ENDPOINT_PIN("endpoint-pin"),
        IDENTITY_METADATA("identity-metadata"),
        PROXY_PASSWORD("proxy-password"),
        INITIAL_IDENTITY_CANDIDATE("initial-identity-candidate"),
    }

    // Old encrypted filenames and authenticated data used the caller's
    // spelling. Prefer canonical names, then migrate legacy aliases on read.
    private fun targets(
        profileId: String,
        record: Record,
    ): Set<String> {
        val canonical = canonicalAccountId(profileId)
        val ids = linkedSetOf(canonical, profileId)
        if (uuidText.matches(canonical)) {
            val compact = canonical.replace("-", "")
            ids.addAll(listOf(canonical.uppercase(), compact, compact.uppercase()))
        }
        return ids.mapTo(linkedSetOf()) { target(it, record) }
    }

    private val legacyPreferences =
        context.applicationContext.getSharedPreferences(PREFERENCES_NAME, Context.MODE_PRIVATE)
    private val identityDirectory =
        File(context.applicationContext.noBackupFilesDir, IDENTITY_DIRECTORY).apply {
            check(isDirectory || mkdirs()) { "Encrypted identity directory could not be created" }
        }

    fun <T> withProxyLock(action: () -> T): T {
        val file = File(identityDirectory, "proxy-auth.lock")
        return synchronized(proxyLocks.computeIfAbsent(file.canonicalPath) { Any() }) {
            RandomAccessFile(file, "rw").use { stream -> stream.channel.lock().use { action() } }
        }
    }

    @SuppressLint("ApplySharedPref", "UseKtx")
    fun put(
        profileId: String,
        record: Record,
        value: ByteArray,
    ) {
        require(validProfileId(profileId)) { "Invalid profile ID" }
        require(value.isNotEmpty() && value.size <= MAX_SECRET_BYTES) {
            "Secret size is outside the allowed range"
        }

        val target = target(canonicalAccountId(profileId), record)
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        cipher.updateAAD(target.toByteArray(Charsets.UTF_8))
        val ciphertext = cipher.doFinal(value)
        try {
            val encoded =
                ByteBuffer
                    .allocate(2 + cipher.iv.size + ciphertext.size)
                    .put(FORMAT_VERSION)
                    .put(cipher.iv.size.toByte())
                    .put(cipher.iv)
                    .put(ciphertext)
                    .array()
            try {
                val atomic = AtomicFile(recordFile(target))
                val output = atomic.startWrite()
                try {
                    output.write(encoded)
                    output.fd.sync()
                    atomic.finishWrite(output)
                } catch (error: Exception) {
                    atomic.failWrite(output)
                    throw error
                }
                // AtomicFile can log a failed rename without throwing.
                val visible = atomic.readFully()
                try {
                    check(MessageDigest.isEqual(encoded, visible)) { "Identity write not confirmed" }
                } finally {
                    visible.fill(0)
                }
                val editor = legacyPreferences.edit()
                for (alias in targets(profileId, record)) {
                    if (alias != target) eraseRecord(recordFile(alias))
                    editor.remove(alias)
                }
                check(editor.commit()) { "Legacy identity removal not confirmed" }
            } finally {
                encoded.fill(0)
            }
        } finally {
            ciphertext.fill(0)
        }
    }

    /**
     * The caller owns the returned plaintext and must overwrite it immediately
     * after transferring it to the Rust engine.
     */
    fun get(
        profileId: String,
        record: Record,
    ): ByteArray? {
        require(validProfileId(profileId)) { "Invalid profile ID" }
        val names = targets(profileId, record)

        // Older AtomicFile versions can leave just the backup after a crash.
        fun hasFile(file: File) = file.isFile || File(file.path + ".bak").isFile
        val target = names.firstOrNull { hasFile(recordFile(it)) || legacyPreferences.contains(it) } ?: return null
        val file = recordFile(target)
        val legacy = !hasFile(file)
        val encoded =
            if (legacy) {
                val encodedText = legacyPreferences.getString(target, null) ?: return null
                Base64.decode(encodedText, Base64.NO_WRAP)
            } else {
                AtomicFile(file).readFully()
            }
        try {
            require(encoded.size >= 2 + GCM_IV_BYTES + GCM_TAG_BYTES) {
                "Encrypted identity record is truncated"
            }
            val buffer = ByteBuffer.wrap(encoded)
            require(buffer.get() == FORMAT_VERSION) { "Unsupported identity record version" }
            val ivLength = buffer.get().toInt() and 0xff
            require(ivLength == GCM_IV_BYTES && buffer.remaining() > GCM_TAG_BYTES) {
                "Encrypted identity record has an invalid IV"
            }
            val iv = ByteArray(ivLength)
            buffer.get(iv)
            val ciphertext = ByteArray(buffer.remaining())
            buffer.get(ciphertext)
            val plaintext =
                try {
                    val cipher = Cipher.getInstance(TRANSFORMATION)
                    cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(GCM_TAG_BITS, iv))
                    cipher.updateAAD(target.toByteArray(Charsets.UTF_8))
                    cipher.doFinal(ciphertext)
                } finally {
                    iv.fill(0)
                    ciphertext.fill(0)
                }
            if (legacy || target != names.first()) {
                try {
                    put(profileId, record, plaintext)
                } catch (error: Exception) {
                    plaintext.fill(0)
                    throw error
                }
            }
            return plaintext
        } finally {
            encoded.fill(0)
        }
    }

    private fun eraseRecord(file: File) {
        AtomicFile(file).delete()
        // AtomicFile.delete has no success result. Do not retire a journal
        // until both the main record and recovery copies are gone.
        for (suffix in listOf("", ".bak", ".new")) {
            check(Files.notExists(File(file.path + suffix).toPath())) {
                "Encrypted identity record deletion is unconfirmed"
            }
        }
    }

    @SuppressLint("ApplySharedPref", "UseKtx")
    fun delete(
        profileId: String,
        record: Record,
    ) {
        require(validProfileId(profileId)) { "Invalid profile ID" }
        val editor = legacyPreferences.edit()
        for (alias in targets(profileId, record)) {
            eraseRecord(recordFile(alias))
            editor.remove(alias)
        }
        check(editor.commit())
    }

    @SuppressLint("ApplySharedPref", "UseKtx")
    fun deleteIdentity(profileId: String) {
        require(validProfileId(profileId)) { "Invalid profile ID" }
        val editor = legacyPreferences.edit()
        Record.entries.forEach { record ->
            for (alias in targets(profileId, record)) {
                eraseRecord(recordFile(alias))
                editor.remove(alias)
            }
        }
        check(editor.commit()) { "Identity cleanup could not be confirmed" }
    }

    @SuppressLint("ApplySharedPref", "UseKtx")
    fun clearAll() {
        checkNotNull(identityDirectory.listFiles()).forEach { file ->
            if (file.isFile && file.name != "proxy-auth.lock") eraseRecord(file)
        }
        check(legacyPreferences.edit().clear().commit()) {
            "Encrypted identity preferences could not be cleared"
        }
        val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        if (keyStore.containsAlias(KEY_ALIAS)) {
            keyStore.deleteEntry(KEY_ALIAS)
        }
    }

    private fun key(): SecretKey {
        val keyStore = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        (keyStore.getKey(KEY_ALIAS, null) as? SecretKey)?.let { return it }

        val generator =
            KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        generator.init(
            KeyGenParameterSpec
                .Builder(
                    KEY_ALIAS,
                    KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
                ).setKeySize(256)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setRandomizedEncryptionRequired(true)
                .setUserAuthenticationRequired(false)
                .build(),
        )
        return generator.generateKey()
    }

    private fun target(
        profileId: String,
        record: Record,
    ): String = "$TARGET_PREFIX/$profileId/${record.key}"

    private fun recordFile(target: String): File {
        val digest = MessageDigest.getInstance("SHA-256").digest(target.toByteArray(Charsets.UTF_8))
        val name =
            digest.joinToString(separator = "") { byte ->
                "%02x".format(byte.toInt() and 0xff)
            }
        digest.fill(0)
        return File(identityDirectory, "$name.bin")
    }

    private fun validProfileId(value: String): Boolean =
        value.length in 1..64 &&
            value.all { character ->
                character.isLetterOrDigit() || character == '-' || character == '_' || character == '.'
            }

    private companion object {
        val proxyLocks = ConcurrentHashMap<String, Any>()
        const val ANDROID_KEYSTORE = "AndroidKeyStore"
        const val KEY_ALIAS = "io.github.georgexie2333.usque.identity.v1"
        const val PREFERENCES_NAME = "usque_identity_v1"
        const val IDENTITY_DIRECTORY = "usque_identity_v1"
        const val TARGET_PREFIX = "identity"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val MAX_SECRET_BYTES = 128 * 1024
        const val GCM_IV_BYTES = 12
        const val GCM_TAG_BITS = 128
        const val GCM_TAG_BYTES = GCM_TAG_BITS / 8
        const val FORMAT_VERSION: Byte = 1
    }
}

internal data class IdentityReplacementRollback(
    val identity: ByteArray?,
    val metadata: ByteArray?,
    val license: ByteArray?,
) {
    fun clear() {
        identity?.fill(0)
        metadata?.fill(0)
        license?.fill(0)
    }
}

/**
 * One encrypted rollback record couples every Android identity component. The
 * profile-store journal decides whether this old record or the live records are
 * authoritative after a process interruption.
 */
internal object IdentityReplacementRollbackCodec {
    private const val VERSION: Byte = 1
    private const val MAX_BYTES = 128 * 1024

    fun encode(
        identity: ByteArray?,
        metadata: ByteArray?,
        license: ByteArray?,
    ): ByteArray {
        val values = listOf(identity, metadata, license)
        val size = 1 + values.size * Int.SIZE_BYTES + values.sumOf { it?.size ?: 0 }
        require(size <= MAX_BYTES) { "Identity replacement rollback record is too large" }
        return ByteBuffer
            .allocate(size)
            .put(VERSION)
            .also { buffer ->
                for (value in values) {
                    if (value == null) {
                        buffer.putInt(-1)
                    } else {
                        buffer.putInt(value.size).put(value)
                    }
                }
            }.array()
    }

    fun decode(encoded: ByteArray): IdentityReplacementRollback {
        require(encoded.size in (1 + 3 * Int.SIZE_BYTES)..MAX_BYTES) {
            "Identity replacement rollback record has an invalid size"
        }
        val buffer = ByteBuffer.wrap(encoded)
        require(buffer.get() == VERSION) {
            "Identity replacement rollback record has an unsupported version"
        }
        var identity: ByteArray? = null
        var metadata: ByteArray? = null
        var license: ByteArray? = null
        try {
            fun readValue(): ByteArray? {
                require(buffer.remaining() >= Int.SIZE_BYTES) {
                    "Identity replacement rollback record is truncated"
                }
                val length = buffer.getInt()
                if (length == -1) return null
                require(length > 0 && length <= buffer.remaining()) {
                    "Identity replacement rollback record has an invalid field"
                }
                return ByteArray(length).also(buffer::get)
            }
            identity = readValue()
            metadata = readValue()
            license = readValue()
            require(!buffer.hasRemaining()) {
                "Identity replacement rollback record has trailing data"
            }
            return IdentityReplacementRollback(identity, metadata, license)
        } catch (error: Exception) {
            identity?.fill(0)
            metadata?.fill(0)
            license?.fill(0)
            throw error
        }
    }
}
