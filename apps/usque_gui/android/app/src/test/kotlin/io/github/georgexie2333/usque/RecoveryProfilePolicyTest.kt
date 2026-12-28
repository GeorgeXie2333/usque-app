package io.github.georgexie2333.usque

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class RecoveryProfilePolicyTest {
    @get:Rule
    val temporary = TemporaryFolder()

    private fun profile(
        country: String? = null,
        mesh: Boolean = false,
    ): JSONObject =
        JSONObject()
            .put("id", "account")
            .put("mesh_inbound", mesh)
            .put("exit_region", country?.let { JSONObject().put("enabled", true).put("country", it) })

    private fun catalog(target: JSONObject): JSONObject =
        JSONObject().put("active_profile_id", "account").put("profiles", JSONArray().put(target))

    @Test
    fun systemStartRequiresStoredVpnAndCurrentPermission() {
        val vpn = """{"frontends":{"tunnel":true}}"""
        val proxy = """{"mode":"vpn","frontends":{"tunnel":false}}"""
        assertTrue(RecoveryProfilePolicy.permitsStart(vpn, true) { true })
        assertFalse(RecoveryProfilePolicy.permitsStart(vpn, true) { false })
        assertFalse(RecoveryProfilePolicy.permitsStart(vpn, false) { false })
        assertFalse(RecoveryProfilePolicy.permitsStart(vpn, true) { error("no permission information") })
        assertFalse(RecoveryProfilePolicy.permitsStart(proxy, true) { true })
        assertTrue(RecoveryProfilePolicy.permitsStart(proxy, false) { error("unneeded") })
        assertFalse(RecoveryProfilePolicy.permitsStart("{", true) { true })
    }

    @Test
    fun automaticRestartCannotReapplyStaleGroupsOrRuleOrder() {
        fun grouped(plan: String) = profile().put("group_routing", JSONObject(plan))
        val approved = grouped("""{"revision":4,"domains":["A","B"],"enabled":true}""")
        val same = grouped("""{"enabled":true,"revision":4,"domains":["A","B"]}""")
        assertTrue(RecoveryProfilePolicy.canRestart(approved, catalog(same)))
        val shared = catalog(profile()).put("shared_network_profile", same)
        assertTrue(RecoveryProfilePolicy.canRestart(approved, shared))
        for (changed in listOf(
            profile(),
            grouped("""{"revision":5,"domains":["A","B"],"enabled":true}"""),
            grouped("""{"revision":4,"domains":["B","A"],"enabled":true}"""),
            grouped("""{"revision":4,"domains":["A","B"],"enabled":false}"""),
            profile().put("group_routing", "bad"),
        )) {
            assertFalse(RecoveryProfilePolicy.canRestart(approved, catalog(changed)))
            assertFalse(RecoveryProfilePolicy.canRestart(changed, catalog(approved)))
            assertNull(RecoveryProfilePolicy.retained(approved.toString(), changed.toString()))
        }
    }

    @Test
    fun ruleMoveReceiptsSurviveWithoutExposingPrivateSettings() {
        val payload =
            JSONObject()
                .put("target", "sensitive settings")
                .put("network_settings", JSONObject())
                .put("rule", JSONObject().put("target", "work.example"))
                .put("destination", JSONObject().put("value", "work.example"))
        val parsed = NetworkSettingsFields.decodeObject(payload.toString())
        assertFalse(parsed.containsKey("target"))
        assertFalse(parsed.containsKey("network_settings"))
        assertEquals("work.example", (parsed["rule"] as Map<*, *>)["target"])
        assertEquals("work.example", (parsed["destination"] as Map<*, *>)["value"])
    }

    @Test
    fun groupedRecoveryNormalizesOnlyKnownDefaultsAndKeepsAuthorization() {
        val saved = JSONObject("""{"revision":3,"enabled":true,"groups":[{"id":"a"}]}""")
        val legacy = profile().put("group_routing", saved)
        val current = JSONObject(legacy.toString())
        val group = current.getJSONObject("group_routing")
        group.put("dns", "selective").put("preconnect", false).put("real_ip_domains", JSONArray())
        val row = group.getJSONArray("groups").getJSONObject(0)
        row.put("require_udp", false).put("backups", JSONArray())
        group.put("options", JSONObject("""{"version":2,"filters":[],"service_dns":{}}"""))
        assertTrue(RecoveryProfilePolicy.canRestart(legacy, catalog(current)))
        val local = JSONObject(current.toString()).put("allow_lan", true)
        val other = JSONObject(current.toString()).put("id", "other")
        assertFalse(RecoveryProfilePolicy.canRestart(legacy, catalog(local)))
        assertNull(RecoveryProfilePolicy.retained(legacy.toString(), other.toString()))
        for (options in listOf(
            """{"version":2,"filters":[{"kind":"lite"}]}""",
            """{"version":2,"block_quic":["a"]}""",
            """{"version":2,"service_dns":{"a":"real"}}""",
            """{"version":2,"filters":false}""",
            """{"version":2,"unknown":[]}""",
            """{"version":3}""",
        )) {
            group.put("options", JSONObject(options))
            assertFalse(RecoveryProfilePolicy.canRestart(legacy, catalog(current)))
        }
        assertFalse(RecoveryProfilePolicy.canRestart(current, catalog(current)))
    }

    @Test
    fun oldRegionAndRevokedMeshCannotRestartEvenBeforeRecoveryWrite() {
        val japan = profile("JP")
        val canada = profile("CA")
        for ((previous, target) in listOf(
            japan to canada,
            japan to profile(),
            profile() to canada,
            profile(mesh = true) to profile(),
            profile("JP", mesh = true) to japan,
        )) {
            assertNull(RecoveryProfilePolicy.retained(previous.toString(), target.toString()))
            assertFalse(RecoveryProfilePolicy.canRestart(previous, catalog(target)))
            assertTrue(RecoveryProfilePolicy.canRestart(target, catalog(target)))
        }
        assertFalse(RecoveryProfilePolicy.canRestart(japan, catalog(japan).put("active_profile_id", "other")))
        assertFalse(RecoveryProfilePolicy.canRestart(japan, catalog(japan).put("profiles", JSONArray())))
        assertNull(RecoveryProfilePolicy.retained(japan.toString(), "{"))
    }

    @Test
    fun changingManualHelperOrAccessRequiresNewConfirmation() {
        fun manual(
            revision: String = "a",
            direct: Boolean = false,
            port: Int = 1080,
        ): JSONObject {
            val helper =
                JSONObject()
                    .put("source", "socks5_proxy")
                    .put("profile_id", "helper")
                    .put("revision", revision)
                    .put("endpoint_override", JSONObject().put("host", "proxy.example").put("port", port))
            val region = JSONObject().put("enabled", true).put("direct", direct).put("custom", helper)
            return profile().put("exit_region", region)
        }
        val previous = manual()
        for (target in listOf(manual(revision = "b"), manual(direct = true), manual(port = 1081), profile("CA"))) {
            assertFalse(RecoveryProfilePolicy.canRestart(previous, catalog(target)))
        }
        val updated = manual().put("mtu", 1340)
        assertTrue(RecoveryProfilePolicy.canRestart(previous, catalog(updated)))
        assertEquals(previous.toString(), RecoveryProfilePolicy.retained(previous.toString(), updated.toString()))
    }

    @Test
    fun crashDuringHandoffRetainsCleanupOwnersButNoOldAuthorization() {
        val file = File(temporary.root, "recovery.json")
        val previous = profile("JP").toString()
        val target = profile("CA").toString()
        val key = UsqueVpnService.RECOVERY_PROFILE
        val last = UsqueVpnService.LAST_PROFILE
        val store = AtomicPolicyStore(file)
        assertTrue(
            store
                .edit()
                .protectProfiles(previous)
                .putString(key, previous)
                .commitForConnection(),
        )
        val recovery = RecoveryProfilePolicy.retained(previous, target)
        assertTrue(
            store
                .edit()
                .protectProfiles(previous, target, recovery)
                .putString(key, recovery)
                .putString(last, target)
                .commitForConnection(explicit = false),
        )
        val reopened = AtomicPolicyStore(file)
        assertNull(reopened.checkedRecoveryProfile(key))
        assertEquals(target, reopened.getString(last, null))
        assertNull(reopened.whileProfileIdle(key, "account") { "deleted" })
        // A native rejection can keep the old session alive, but must not
        // reinstate that session as a restart target.
        val retained = RecoveryProfilePolicy.retained(previous, target)
        assertTrue(
            reopened
                .edit()
                .protectProfiles(previous)
                .putString(key, retained)
                .commit(),
        )
        assertNull(AtomicPolicyStore(file).checkedRecoveryProfile(key))
        assertFalse(
            reopened
                .edit()
                .putString(key, previous)
                .commitForConnection(explicit = false) {
                    RecoveryProfilePolicy.canRestart(JSONObject(previous), catalog(JSONObject(target)))
                },
        )
        assertNull(reopened.checkedRecoveryProfile(key))
        assertTrue(
            reopened
                .edit()
                .protectProfiles(target)
                .putString(key, target)
                .commit(),
        )
        assertEquals(target, AtomicPolicyStore(file).checkedRecoveryProfile(key))
        assertTrue(reopened.revokeRecovery(key, holdOwners = true))
        assertTrue(reopened.finishStop())
        assertEquals("deleted", reopened.whileProfileIdle(key, "account") { "deleted" })
    }
}
