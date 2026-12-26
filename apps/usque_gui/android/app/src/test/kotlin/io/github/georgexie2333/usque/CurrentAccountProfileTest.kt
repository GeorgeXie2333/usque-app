package io.github.georgexie2333.usque

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CurrentAccountProfileTest {
    @Test
    fun idleDiagnosticsUseSavedChangesBeforeTheNextConnectionAndNeverReuseDeletedAccounts() {
        val active = """{"id":"a","endpoint":"old"}"""
        var saved: String? = """{"active_profile_id":"a","profiles":[{"id":"a","endpoint":"reset"}]}"""

        fun read() = CurrentAccountProfile.diagnostic(null) { saved }

        assertEquals(active, CurrentAccountProfile.diagnostic(active) { error("live session must win") })
        assertEquals("reset", JSONObject(read()!!).getString("endpoint"))
        saved = """{"active_profile_id":"a","profiles":[{"id":"b"}]}"""
        assertNull(read())
        saved = null
        assertNull(read())
        saved = "invalid"
        assertNull(read())
    }

    @Test
    fun sharedRulesAreRestoredForConnectRetryAndBoot() {
        val catalog = """{"active_profile_id":"b","profiles":[{"id":"a"},{"id":"b","auto_connect":true}],
            "shared_network_profile":{"routing":{"ads_enabled":true,"rules":[{"target":"example.com"}]}}}"""
        val profiles =
            listOf(
                CurrentAccountProfile.read(catalog),
                NetworkSettingsFields.savedProfile("""{"id":"b"}""", catalog),
                BootConnectPolicy.profile(catalog),
            )
        for (profile in profiles) {
            val rules = JSONObject(requireNotNull(profile)).getJSONObject("routing")
            assertEquals(true, rules.getBoolean("ads_enabled"))
            assertEquals("example.com", rules.getJSONArray("rules").getJSONObject(0).getString("target"))
        }
    }

    @Test
    fun manualRetryUsesCurrentActiveAccountRegardlessOfAutoConnect() {
        val catalog = """{"active_profile_id":"b","profiles":[
            {"id":"a","auto_connect":true},{"id":"b","auto_connect":false}]}"""
        assertEquals("b", JSONObject(CurrentAccountProfile.read(catalog)!!).getString("id"))
        assertNull(
            CurrentAccountProfile.read(
                catalog.replace("\"active_profile_id\":\"b\"", "\"active_profile_id\":\"deleted\""),
            ),
        )
    }
}
