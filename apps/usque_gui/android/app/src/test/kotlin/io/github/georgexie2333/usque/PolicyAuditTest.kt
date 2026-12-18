package io.github.georgexie2333.usque

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

class PolicyAuditTest {
    @Test
    fun canonicalAccountIdsUseTheSameCredentialKey() {
        val id = "12345678-abcd-4def-8abc-abcdef123456"
        assertEquals(id, canonicalAccountId(id.uppercase()))
        assertEquals(id, canonicalAccountId(id.uppercase().replace("-", "")))
        assertEquals(id, canonicalAccountId("urn:uuid:$id"))
        assertEquals(id, canonicalAccountId("{$id}"))
        assertEquals("service-Key", canonicalAccountId("service-Key"))
        assertEquals(id.replace("-", ""), compactAccountUuid(" URN:UUID:$id "))
        assertEquals(null, compactAccountUuid("service-Key"))
    }

    @Test
    fun audit3KeepPreviousOwnerUntilOldStopConfirms() {
        val root = Files.createTempDirectory("audit3-stop").toFile()
        try {
            val policy = AtomicPolicyStore(File(root, "recovery.json"))
            val a = """{"id":"first"}"""
            val b = """{"id":"next"}"""
            val key = "profile"
            assertTrue(
                policy
                    .edit()
                    .putString(key, a)
                    .protectProfiles(a)
                    .commitForConnection(),
            )
            assertTrue(policy.revokeRecovery(key, holdOwners = true))
            assertEquals(null, policy.whileProfileIdle(key, "first") { "deleted" })
            val admitted =
                policy
                    .edit()
                    .putString(key, b)
                    .protectProfiles(null, b, b)
                    .commitForConnection()
            assertTrue(admitted)
            assertEquals(null, policy.whileProfileIdle(key, "first") { "deleted" })
            // A late callback from A must not retire the newer owners.
            assertTrue(policy.finishStop())
            assertEquals(null, policy.whileProfileIdle(key, "first") { "deleted" })
            assertEquals(null, policy.whileProfileIdle(key, "next") { "deleted" })
            assertTrue(policy.edit().protectProfiles(b).commit())
            assertEquals("deleted", policy.whileProfileIdle(key, "first") { "deleted" })
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun audit3ConfirmedResetCanReplaceMalformedPolicy() {
        val root = Files.createTempDirectory("audit3-policy").toFile()
        try {
            val file = File(root, "recovery.json")
            file.writeText("{")
            val policy = AtomicPolicyStore(file)
            assertEquals(null, policy.recoveryProfile("profile"))
            assertTrue(policy.edit().clear().commit())
            assertTrue(policy.snapshot().isEmpty())
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun protectedHandoffOwnsBothAccountsUntilConfirmation() {
        val root = Files.createTempDirectory("handoff").toFile()
        try {
            val policy = AtomicPolicyStore(File(root, "recovery.json"))
            val a = """{"id":"first"}"""
            val b = """{"id":"next"}"""
            val key = "profile"
            assertTrue(
                policy
                    .edit()
                    .putString(key, a)
                    .protectProfiles(a, b)
                    .commitForConnection(),
            )
            for (id in listOf("first", "next")) {
                assertEquals(null, policy.whileProfileIdle(key, id) { "deleted" })
            }
            assertTrue(
                policy
                    .edit()
                    .putString(key, b)
                    .protectProfiles(b)
                    .commit(),
            )
            assertEquals("deleted", policy.whileProfileIdle(key, "first") { "deleted" })
            assertTrue(policy.revokeRecovery(key, holdOwners = true))
            assertEquals(null, policy.whileProfileIdle(key, "next") { "deleted" })
            assertTrue(policy.finishStop())
            assertEquals("deleted", policy.whileProfileIdle(key, "next") { "deleted" })
            assertFalse(policy.edit().putString(key, b).commitForConnection(explicit = false))
            assertFalse(policy.edit().putString(key, b).commitForConnection { false })
            assertEquals(null, policy.recoveryProfile(key))
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun unreadablePolicyIsUnknownForTileAndFailsClosedForRestart() {
        val root = Files.createTempDirectory("broken-policy").toFile()
        try {
            val file = File(root, "recovery.json")
            file.writeText("{")
            val policy = AtomicPolicyStore(file)
            val tile = TileControlPolicy.recoveryPresentation { policy.checkedRecoveryProfile("key") != null }
            assertEquals(QuickSettingsTileState.pending("checking"), tile)
            assertEquals(null, policy.recoveryProfile("key"))
            assertFalse(policy.revokeRecovery("key"))
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun recheckEquivalentProfileIdMustNotPassIdleGuard() {
        val root = Files.createTempDirectory("id-check").toFile()
        try {
            val store = AtomicPolicyStore(File(root, "recovery.json"))
            val key = "active_profile_json"
            val id = "8c30b771-9ebd-457a-b67b-bbc74a1ddba6"
            assertTrue(store.edit().putString(key, """{"id":"$id"}""").commitForConnection())
            assertEquals(null, store.whileProfileIdle(key, id.uppercase()) { "deleted" })
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun recheckLockUnavailableDuringStop() {
        val root = Files.createTempDirectory("stop-check").toFile()
        try {
            val file = File(root, "recovery.json")
            val store = AtomicPolicyStore(file)
            val key = "active_profile_json"
            assertTrue(store.edit().putString(key, "first").commitForConnection())
            val lock = File(root, "recovery.json.lock")
            assertTrue(lock.delete())
            assertTrue(lock.mkdir())
            assertFalse(store.revokeRecovery(key))
            assertTrue(lock.delete())
            assertEquals(null, AtomicPolicyStore(file).recoveryProfile(key))
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun deletionRequiresAnIdleAccount() {
        val root = Files.createTempDirectory("active-account").toFile()
        try {
            val store = AtomicPolicyStore(File(root, "recovery.json"))
            val key = "active_profile_json"
            assertTrue(store.edit().putString(key, """{"id":"active"}""").commitForConnection())
            assertEquals(null, store.whileProfileIdle(key, "active") { "deleted" })
            assertEquals("deleted", store.whileProfileIdle(key, "other") { "deleted" })
            assertTrue(store.revokeRecovery(key))
            assertEquals("deleted", store.whileProfileIdle(key, "active") { "deleted" })
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun failedRevocationBlocksRecoveryUntilConfirmedReconnect() {
        val root = Files.createTempDirectory("recovery-stop").toFile()
        try {
            val file = File(root, "recovery.json")
            val store = AtomicPolicyStore(file)
            val key = "active_profile_json"
            assertTrue(store.edit().putString(key, "first").commitForConnection())
            assertEquals("first", store.recoveryProfile(key))
            val stage = File(root, "recovery.json.new")
            assertTrue(stage.mkdir())
            assertFalse(store.revokeRecovery(key))
            val restarted = AtomicPolicyStore(file)
            assertTrue(restarted.contains(key))
            assertEquals(null, restarted.recoveryProfile(key))
            assertTrue(restarted.edit().putString(key, "late").commit())
            assertEquals(null, restarted.recoveryProfile(key))
            assertTrue(stage.mkdir())
            assertFalse(restarted.edit().putString(key, "failed").commitForConnection())
            assertEquals(null, restarted.recoveryProfile(key))
            assertTrue(restarted.revokeRecovery(key))
            assertFalse(restarted.contains(key))
            assertTrue(restarted.edit().putString(key, "new").commitForConnection())
            assertEquals("new", AtomicPolicyStore(file).recoveryProfile(key))
        } finally {
            root.deleteRecursively()
        }
    }

    @Test
    fun failedWriteKeepsPreviousRecoveryIntent() {
        val root = Files.createTempDirectory("policy-state-audit").toFile()
        try {
            val file = File(root, "recovery.json")
            val store = AtomicPolicyStore(file)
            val key = "active_profile_json"
            assertTrue(store.edit().putString(key, "simulated-profile").commit())
            val prior = store.revision()
            // Block the staging write in our temporary directory.
            val pending = File(root, "recovery.json.new")
            assertTrue(pending.mkdir())
            val succeeded = store.edit().remove(key).commit()
            val reopened = AtomicPolicyStore(file)
            assertFalse(succeeded)
            assertTrue(reopened.contains(key))
            assertEquals(prior, reopened.revision())
            assertTrue(reopened.edit().remove(key).commit())
            assertFalse(AtomicPolicyStore(file).contains(key))
        } finally {
            root.deleteRecursively()
        }
    }
}
