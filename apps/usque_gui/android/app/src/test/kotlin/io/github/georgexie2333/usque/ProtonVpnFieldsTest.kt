package io.github.georgexie2333.usque

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ProtonVpnFieldsTest {
    @Test
    fun smartCountsCarryOnlyCountriesAndBoundedTotals() {
        fun decode(counts: String) = ProtonVpnFields.response("""{"region_counts":$counts}""".toByteArray())
        assertEquals(mapOf("US" to 5), decode("""{"US":5}""")["region_counts"])
        for (invalid in listOf("""{"user_id":2}""", """{"US":-1}""", """{"DE":"2"}""")) {
            assertTrue(runCatching { decode(invalid) }.isFailure)
        }
    }

    @Test
    fun ordinaryCommandsRejectCredentialFields() {
        assertEquals("get", JSONObject(ProtonVpnFields.command("""{"action":"get"}""")).getString("action"))
        for (field in listOf("password", "username", "token", "url", "sensitive_input")) {
            assertTrue(
                runCatching {
                    ProtonVpnFields.command(
                        """{"action":"login","$field":"synthetic-private"}""",
                    )
                }.isFailure,
            )
        }
    }

    @Test
    fun localForgetUsesOnlyProfileMetadata() {
        val request = ProtonVpnFields.command("""{"action":"forget","profile_id":"proton-profile"}""")
        assertEquals("forget", JSONObject(request).getString("action"))
        assertEquals("proton-profile", JSONObject(request).getString("profile_id"))
    }

    @Test
    fun metadataIgnoresRawAuthenticationMaterialAtEveryLevel() {
        val source =
            """
            {"job":{"id":"job","state":"waiting_verification","phase":"credentialless",
              "url":"synthetic-private-url","token":"synthetic-private-token",
              "nodes":[{"id":"node","name":"Free","country":"JP","city":"","load":1,
                "private_key":"synthetic-private-key"}]},
             "profiles":[{"id":"profile","name":"Proton","identity":"guest","node_name":"Free",
               "country":"JP","expires_at":1,"needs_login":false,"uid":"synthetic-private-uid"}],
             "password":"synthetic-private-password"}
            """.trimIndent()
        val metadata = ProtonVpnFields.response(source.toByteArray())
        assertFalse(metadata.toString().contains("synthetic-private"))
        assertEquals("waiting_verification", (metadata["job"] as Map<*, *>)["state"])
        assertEquals(1, (metadata["profiles"] as List<*>).size)
    }

    @Test
    fun pagedCatalogueExposesOnlyLogicalMetadataWithinTheBridgeBudget() {
        val id = "00000000-0000-4000-8000-000000000001"
        val page = org.json.JSONArray()
        repeat(128) {
            page.put(
                JSONObject()
                    .put(
                        "id",
                        "logical-$it",
                    ).put(
                        "name",
                        "Server $it",
                    ).put("country", "IS")
                    .put("city", "")
                    .put("load", 10)
                    .put("access_token", "synthetic-private"),
            )
        }
        val source =
            JSONObject()
                .put(
                    "servers",
                    page,
                ).put("server_offset", 128)
                .put("server_total", 600)
                .put("server_revision", id)
                .put(
                    "profiles",
                    org.json.JSONArray().put(
                        JSONObject()
                            .put(
                                "id",
                                id,
                            ).put(
                                "related_ids",
                                org.json.JSONArray().put(id),
                            ).put("server_count", 600)
                            .put("cleanup_pending", true),
                    ),
                )
        val result = ProtonVpnFields.response(source.toString().toByteArray())
        assertEquals(128, (result["servers"] as List<*>).size)
        assertEquals(600L, result["server_total"])
        assertFalse(result.toString().contains("synthetic-private"))
        page.put(JSONObject().put("id", "overflow"))
        assertTrue(runCatching { ProtonVpnFields.response(source.toString().toByteArray()) }.isFailure)
        source.put("servers", org.json.JSONArray()).put("server_total", 20001)
        assertTrue(runCatching { ProtonVpnFields.response(source.toString().toByteArray()) }.isFailure)
        assertEquals(
            128,
            JSONObject(
                ProtonVpnFields.command("""{"action":"servers","profile_id":"$id","offset":128}"""),
            ).getInt("offset"),
        )
        assertEquals(
            "choose_server",
            JSONObject(
                ProtonVpnFields.command("""{"action":"choose_server","profile_id":"$id","node_id":null}"""),
            ).getString("action"),
        )
    }
}
