package io.github.georgexie2333.usque

import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream

/**
 * Encoded bytes are stored only as an encrypted vault record, never in the profile journal.
 *
 * [endpoints] is what completes the operation besides the identity: a Zero Trust
 * account's registered `endpoint_ipv4/6` (both or neither), or the optional
 * `consumer_endpoint_ipv4/6` of an imported Consumer `config.json` (either family
 * may be missing). The two kinds share the encoded slots; the method tells them apart.
 */
internal class InitialIdentityCandidate(
    val request: InitialIdentityCoordinator.Request,
    val identity: ByteArray,
    val metadata: ByteArray,
    val license: ByteArray?,
    val endpoints: JSONObject,
) : AutoCloseable {
    private fun endpointSlot(family: String): String =
        endpoints.optString("endpoint_$family").ifEmpty { endpoints.optString("consumer_endpoint_$family") }

    fun encode(): ByteArray {
        val bytes = ByteArrayOutputStream()
        DataOutputStream(bytes).use { stream ->
            stream.writeInt(1)
            for (value in listOf(
                request.operationId,
                request.profileId,
                request.method,
                request.organization.orEmpty(),
                endpointSlot("ipv4"),
                endpointSlot("ipv6"),
            )) {
                stream.writeUTF(value)
            }
            for (value in listOf(identity, metadata, license)) {
                require(value == null || value.size <= MAX_FIELD_BYTES)
                stream.writeInt(value?.size ?: -1)
                value?.let(stream::write)
            }
        }
        return bytes.toByteArray()
    }

    override fun close() {
        identity.fill(0)
        metadata.fill(0)
        license?.fill(0)
    }

    companion object {
        private const val MAX_FIELD_BYTES = 256 * 1024
        private const val MAX_IPV4_TEXT = 15
        private const val MAX_IPV6_TEXT = 45

        fun decode(bytes: ByteArray): InitialIdentityCandidate {
            require(bytes.size <= 3 * MAX_FIELD_BYTES + 4096)
            val fields = mutableListOf<ByteArray?>()
            try {
                DataInputStream(ByteArrayInputStream(bytes)).use { stream ->
                    require(stream.readInt() == 1)
                    val operation = stream.readUTF()
                    val profile = stream.readUTF()
                    val method = stream.readUTF()
                    val organization = stream.readUTF().takeIf { it.isNotEmpty() }
                    val ipv4 = stream.readUTF()
                    val ipv6 = stream.readUTF()
                    repeat(3) {
                        val length = stream.readInt()
                        require(length in -1..MAX_FIELD_BYTES)
                        fields.add(if (length == -1) null else ByteArray(length).also(stream::readFully))
                    }
                    require(
                        stream.available() == 0 && fields[0]?.isNotEmpty() == true && fields[1]?.isNotEmpty() == true,
                    )
                    require(ipv4.length <= MAX_IPV4_TEXT && ipv6.length <= MAX_IPV6_TEXT)
                    val endpoints = JSONObject()
                    if (method == "zeroTrust") {
                        require(ipv4.isEmpty() == ipv6.isEmpty())
                        if (ipv4.isNotEmpty()) endpoints.put("endpoint_ipv4", ipv4).put("endpoint_ipv6", ipv6)
                    } else {
                        if (ipv4.isNotEmpty()) endpoints.put("consumer_endpoint_ipv4", ipv4)
                        if (ipv6.isNotEmpty()) endpoints.put("consumer_endpoint_ipv6", ipv6)
                    }
                    return InitialIdentityCandidate(
                        InitialIdentityCoordinator.Request(operation, profile, method, organization),
                        fields[0]!!,
                        fields[1]!!,
                        fields[2],
                        endpoints,
                    )
                }
            } catch (error: Exception) {
                fields.forEach { it?.fill(0) }
                throw error
            }
        }
    }
}
