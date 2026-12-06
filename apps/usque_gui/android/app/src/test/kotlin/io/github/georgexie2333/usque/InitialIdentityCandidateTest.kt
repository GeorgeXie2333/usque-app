package io.github.georgexie2333.usque

import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class InitialIdentityCandidateTest {
    @Test
    fun encryptedRecordPayloadRoundTripsAndClearsDecodedSecrets() {
        val request =
            InitialIdentityCoordinator.Request(
                "00000000-0000-4000-8000-000000000001",
                "00000000-0000-4000-8000-000000000002",
                "zeroTrust",
                "example-team",
            )
        val candidate =
            InitialIdentityCandidate(
                request,
                byteArrayOf(1, 2),
                byteArrayOf(3, 4),
                null,
                JSONObject().put("endpoint_ipv4", "162.159.197.2").put("endpoint_ipv6", "2606:4700:102::2"),
            )
        val encoded = candidate.encode()
        val decoded = InitialIdentityCandidate.decode(encoded)
        assertEquals(request, decoded.request)
        assertArrayEquals(candidate.identity, decoded.identity)
        assertEquals("162.159.197.2", decoded.endpoints.getString("endpoint_ipv4"))
        decoded.close()
        assertTrue(decoded.identity.all { it == 0.toByte() })
        assertTrue(decoded.metadata.all { it == 0.toByte() })
        encoded.fill(0)
        candidate.close()
    }

    @Test
    fun importedConsumerPairsRoundTripWithEitherFamilyMissing() {
        val request =
            InitialIdentityCoordinator.Request(
                "00000000-0000-4000-8000-000000000001",
                "00000000-0000-4000-8000-000000000002",
                "register",
                null,
            )
        for ((v4, v6) in listOf(
            "198.51.100.7" to "2001:db8::7",
            "198.51.100.7" to null,
            null to "2001:db8::7",
            null to null,
        )) {
            val endpoints = JSONObject()
            v4?.let { endpoints.put("consumer_endpoint_ipv4", it) }
            v6?.let { endpoints.put("consumer_endpoint_ipv6", it) }
            val candidate = InitialIdentityCandidate(request, byteArrayOf(1), byteArrayOf(2), null, endpoints)
            val encoded = candidate.encode()
            val decoded = InitialIdentityCandidate.decode(encoded)
            assertEquals(request, decoded.request)
            assertEquals(v4, decoded.endpoints.optString("consumer_endpoint_ipv4").ifEmpty { null })
            assertEquals(v6, decoded.endpoints.optString("consumer_endpoint_ipv6").ifEmpty { null })
            // A Consumer pair is never mistaken for a Zero Trust account's registered pair.
            assertFalse(decoded.endpoints.has("endpoint_ipv4"))
            assertFalse(decoded.endpoints.has("endpoint_ipv6"))
            decoded.close()
            encoded.fill(0)
            candidate.close()
        }
    }

    @Test
    fun aZeroTrustPairIsBothFamiliesOrNeitherAndAnOversizedAddressIsRejected() {
        val zeroTrust =
            InitialIdentityCoordinator.Request(
                "00000000-0000-4000-8000-000000000001",
                "00000000-0000-4000-8000-000000000002",
                "zeroTrust",
                "example-team",
            )
        for (endpoints in listOf(
            JSONObject().put("endpoint_ipv4", "162.159.197.2"),
            JSONObject().put("endpoint_ipv6", "2606:4700:102::2"),
            JSONObject().put("endpoint_ipv4", "1".repeat(16)).put("endpoint_ipv6", "2606:4700:102::2"),
        )) {
            val encoded =
                InitialIdentityCandidate(zeroTrust, byteArrayOf(1), byteArrayOf(2), null, endpoints).encode()
            assertTrue(runCatching { InitialIdentityCandidate.decode(encoded) }.isFailure)
        }
        val consumer = zeroTrust.copy(method = "register", organization = null)
        val encoded =
            InitialIdentityCandidate(
                consumer,
                byteArrayOf(1),
                byteArrayOf(2),
                null,
                JSONObject().put("consumer_endpoint_ipv6", "1".repeat(46)),
            ).encode()
        assertTrue(runCatching { InitialIdentityCandidate.decode(encoded) }.isFailure)
    }

    @Test
    fun malformedOrTruncatedCandidateCannotBeRecovered() {
        for (bytes in listOf(byteArrayOf(), byteArrayOf(0, 0, 0, 1), ByteArray(3 * 256 * 1024 + 4097))) {
            assertTrue(runCatching { InitialIdentityCandidate.decode(bytes) }.isFailure)
        }
    }
}
