package io.github.georgexie2333.usque

import android.content.ServiceConnection
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.io.IOException
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

class AndroidEngineMethodHandlerTest {
    @Test
    fun fullNativeCapabilitiesReachFlutterWithoutEnablingUnknownFieldsOrStartingVpn() {
        engineBridge.capabilitiesJson = expandedNativeCapabilities()
        val result = RecordingResult()
        handler.handle(MethodCall("getCapabilities", null), result)
        val capabilities = result.successValue as Map<*, *>
        assertEquals(listOf("cubic", "reno", "bbr", "bbr3"), capabilities["h3_congestion_control_algorithms"])
        assertEquals(listOf("default", "chrome155"), capabilities["tls_fingerprints"])
        assertEquals(8, capabilities["max_masque_connections"])
        assertEquals(4096, capabilities["max_routing_rules_per_kind"])
        assertEquals(384 * 1024, capabilities["max_routing_target_bytes"])
        for (key in listOf("l4_masque_connections", "connection_scenarios", "network_settings_application")) {
            assertEquals(true, capabilities[key])
        }
        assertFalse(capabilities.containsKey("future_capability"))
        assertEquals(1, result.completionCount)
        assertEquals(0, activityCommands.connectCount)
        assertTrue(endpoint.whats.isEmpty())
        assertTrue(engineBridge.commands.isEmpty())
    }

    @Test
    fun legacyAndInvalidNativeCapabilityDocumentsCannotEnableTheNewControls() {
        for (native in listOf(
            null,
            "{}",
            "invalid",
            """{"max_masque_connections":"6","l4_masque_connections":"true"}""",
        )) {
            engineBridge.capabilitiesJson = native
            val result = RecordingResult()
            handler.handle(MethodCall("getCapabilities", null), result)
            val capabilities = result.successValue as Map<*, *>
            assertEquals(0, capabilities["max_masque_connections"])
            assertEquals(0, capabilities["max_routing_rules_per_kind"])
            assertEquals(false, capabilities["l4_masque_connections"])
            assertEquals(emptyList<String>(), capabilities["h3_congestion_control_algorithms"])
        }
    }

    @Test
    fun protonServerSwitchingCapabilityReachesFlutterOnlyWithExplicitNativeSupport() {
        val cases =
            listOf(
                """{"chain_proton_vpn":true,"proton_server_switching":true,"unknown_capability":true}""" to true,
                """{"chain_proton_vpn":true,"proton_account_warp_fallback":true}""" to false,
                """{"proton_server_switching":false}""" to false,
                """{"proton_server_switching":"true"}""" to false,
                """{"proton_server_switching":1}""" to false,
                "invalid" to false,
                null to false,
            )
        for ((native, supported) in cases) {
            engineBridge.capabilitiesJson = native
            val result = RecordingResult()
            handler.handle(MethodCall("getCapabilities", null), result)
            val capabilities = result.successValue as Map<*, *>
            assertEquals(supported, capabilities["proton_server_switching"])
            assertFalse(capabilities.containsKey("unknown_capability"))
            assertEquals(1, result.completionCount)
        }
        assertEquals(0, activityCommands.connectCount)
        assertTrue(endpoint.whats.isEmpty())
        assertTrue(engineBridge.commands.isEmpty())
    }

    @Test
    fun recentsSettingStaysLocalAndRejectsMalformedArguments() {
        for (enabled in listOf(true, false)) {
            val result = RecordingResult()
            handler.handle(MethodCall("setHideFromRecents", mapOf("enabled" to enabled)), result)
            assertEquals(enabled, activityCommands.recentsHidden)
            assertNull(result.errorCode)
            assertEquals(1, result.completionCount)
        }
        for (arguments in listOf(
            null,
            true,
            emptyMap<String, Any>(),
            mapOf("enabled" to "true"),
            mapOf("enabled" to 1),
        )) {
            val result = RecordingResult()
            handler.handle(MethodCall("setHideFromRecents", arguments), result)
            assertEquals("INVALID_ARGUMENT", result.errorCode)
            assertEquals(1, result.completionCount)
        }
        val preferences = RecordingResult()
        handler.handle(MethodCall("platformPreferences", null), preferences)
        assertEquals(false, (preferences.successValue as Map<*, *>)["hide_from_recents"])
        assertEquals(0, activityCommands.connectCount)
        assertTrue(endpoint.whats.isEmpty())
        assertTrue(engineBridge.commands.isEmpty())
    }

    @Test
    fun recentsFailuresHaveStructuredErrorsWithoutPrivateDetails() {
        activityCommands.failRecents = true
        for (call in listOf(
            MethodCall("setHideFromRecents", mapOf("enabled" to true)),
            MethodCall("platformPreferences", null),
        )) {
            val result = RecordingResult()
            handler.handle(call, result)
            assertEquals("RECENTS_SETTINGS_FAILED", result.errorCode)
            assertNull(result.errorDetails)
            assertFalse(result.errorMessage.orEmpty().contains("private"))
            assertEquals(1, result.completionCount)
        }
        assertTrue(endpoint.whats.isEmpty())
        assertTrue(engineBridge.commands.isEmpty())
    }

    @Test
    fun protonAccountFallbackCapabilityReachesFlutterOnlyWithExplicitNativeSupport() {
        val cases =
            listOf(
                """{"chain_proton_vpn":true,"proton_account_warp_fallback":true,"unknown_capability":true}""" to true,
                """{"chain_proton_vpn":true}""" to false,
                """{"proton_account_warp_fallback":false}""" to false,
                """{"proton_account_warp_fallback":"true"}""" to false,
                "invalid" to false,
                null to false,
            )
        for ((native, supported) in cases) {
            engineBridge.capabilitiesJson = native
            val result = RecordingResult()
            handler.handle(MethodCall("getCapabilities", null), result)
            val capabilities = result.successValue as Map<*, *>
            assertEquals(supported, capabilities["proton_account_warp_fallback"])
            assertFalse(capabilities.containsKey("unknown_capability"))
            assertEquals(1, result.completionCount)
        }
    }

    @Test
    fun onboardingPermissionPreparationDoesNotRequireNativeEngineOrConnect() {
        engineBridge.ready = false
        engineBridge.linked = false
        val result = RecordingResult()
        handler.handle(MethodCall("prepareOnboardingPermissions", null), result)
        assertEquals(1, activityCommands.permissionPrepareCount)
        assertEquals(0, activityCommands.connectCount)
        assertTrue(endpoint.whats.isEmpty())
        assertTrue(engineBridge.commands.isEmpty())
        assertEquals(1, result.completionCount)
    }

    @Test
    fun initialIdentityStateQueryDoesNotQueueBehindRegistration() {
        val directory =
            java.nio.file.Files
                .createTempDirectory("usque-initial-identity-test")
        try {
            var pending: Runnable? = null
            val independent =
                AndroidEngineMethodHandler(
                    profileConfigPath = directory.resolve("profiles-v2.json").toString(),
                    identityStore = identityStore,
                    identityExecutor = Executor { pending = it },
                    initialIdentityStateExecutor = Executor { it.run() },
                    mainScheduler = scheduler,
                    controlClient = controlClient,
                    activityCommands = activityCommands,
                    engineBridge = engineBridge,
                    maintenanceBridge = maintenance,
                    warpSecretOkCode = 0,
                )
            val profileId = "00000000-0000-4000-8000-000000000002"
            engineBridge.profileCatalogJson = """{"active_profile_id":"$profileId","profiles":[{"id":"$profileId"}]}"""
            independent.handle(
                MethodCall(
                    "initializeIdentity",
                    mapOf(
                        "operation_id" to "00000000-0000-4000-8000-000000000001",
                        "profile_id" to profileId,
                        "method" to "register",
                        "terms_accepted" to true,
                    ),
                ),
                RecordingResult(),
            )
            assertTrue(pending != null)
            val result = RecordingResult()
            independent.handle(MethodCall("getInitialIdentityState", mapOf("profile_id" to profileId)), result)
            assertEquals(1, result.completionCount)
            assertEquals("idle", (result.successValue as Map<*, *>)["phase"])
            assertEquals(1, engineBridge.commands.size)
            assertTrue(engineBridge.commands.single().contains("get_initial_identity_state"))
            assertTrue(endpoint.whats.isEmpty())
        } finally {
            java.nio.file.Files
                .deleteIfExists(directory.resolve("profiles-v2.initial-identity.lock"))
            java.nio.file.Files
                .deleteIfExists(directory)
        }
    }

    @Test
    fun accountDeletionCannotRaceAFirstIdentityLease() {
        val guarded =
            AndroidEngineMethodHandler(
                profileConfigPath = "/tmp/profiles-v2.json",
                initialIdentityLease = { null },
                identityStore = identityStore,
                identityExecutor = Executor { it.run() },
                mainScheduler = scheduler,
                controlClient = controlClient,
                activityCommands = activityCommands,
                engineBridge = engineBridge,
                maintenanceBridge = maintenance,
            )
        val result = RecordingResult()
        guarded.handle(MethodCall("deleteProfile", mapOf("profile_id" to "p1")), result)
        assertEquals("PROFILE_STORE_FAILED", result.errorCode)
        assertTrue(engineBridge.commands.isEmpty())
    }

    @Test
    fun firstInitializationReusesAValidStoredAccount() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        engineBridge.profileCatalogJson = """{"active_profile_id":"$profileId","profiles":[{"id":"$profileId"}]}"""
        identityStore.put(profileId, SecureIdentityStore.Record.WARP_SECRET, byteArrayOf(1, 2, 3))
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "initializeIdentity",
                mapOf(
                    "operation_id" to "00000000-0000-4000-8000-000000000001",
                    "profile_id" to profileId,
                    "method" to "register",
                    "terms_accepted" to true,
                ),
            ),
            result,
        )
        assertEquals("completed", (result.successValue as Map<*, *>)["phase"])
        assertEquals(true, (result.successValue as Map<*, *>)["reused"])
        assertEquals(0, engineBridge.consumerRegistrationCount)
        assertEquals(1, identityStore.putCount)
        assertTrue(engineBridge.commands.none { it.contains("replacement") || it.contains("begin_initial_identity") })
    }

    @Test
    fun dataResetDuringLicensedRegistrationUnbindsNewIdentityWithoutSavingIt() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        engineBridge.profileCatalogJson = """{"active_profile_id":"$profileId","profiles":[{"id":"$profileId"}]}"""
        engineBridge.afterLicensedRegistration = {
            handler.handle(MethodCall("clearAllData", mapOf("confirmed" to true)), RecordingResult())
        }
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "initializeIdentity",
                mapOf(
                    "operation_id" to "00000000-0000-4000-8000-000000000001",
                    "profile_id" to profileId,
                    "method" to "registerWithLicense",
                    "license_key" to "test-key",
                    "terms_accepted" to true,
                ),
            ),
            result,
        )
        assertEquals("failed", (result.successValue as Map<*, *>)["phase"])
        assertEquals(1, engineBridge.unbindCount)
        assertNull(identityStore.get(profileId, SecureIdentityStore.Record.WARP_SECRET))
        assertNull(identityStore.get(profileId, SecureIdentityStore.Record.LICENSE))
        assertEquals(1, result.completionCount)
    }

    @Test
    fun resumeOnlyWithoutJournalCannotStartRemoteRegistration() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        engineBridge.profileCatalogJson = """{"active_profile_id":"$profileId","profiles":[{"id":"$profileId"}]}"""
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "initializeIdentity",
                mapOf(
                    "operation_id" to "00000000-0000-4000-8000-000000000001",
                    "profile_id" to profileId,
                    "method" to "register",
                    "terms_accepted" to true,
                    "resume_only" to true,
                ),
            ),
            result,
        )
        assertEquals("idle", (result.successValue as Map<*, *>)["phase"])
        assertEquals(0, engineBridge.consumerRegistrationCount)
        assertEquals(0, identityStore.putCount)
        assertTrue(engineBridge.commands.none { it.contains("begin_initial_identity") })
    }

    @Test
    fun interruptedZeroTrustCandidateCompletesWithoutRemoteRegistration() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        val request =
            InitialIdentityCoordinator.Request(
                "00000000-0000-4000-8000-000000000001",
                profileId,
                "zeroTrust",
                "example-team",
            )
        engineBridge.profileCatalogJson = """{"active_profile_id":"$profileId","profiles":[{"id":"$profileId"}]}"""
        engineBridge.applyProfileCommand("unused", request.json("begin_initial_identity").toString())
        val candidate =
            InitialIdentityCandidate(
                request,
                byteArrayOf(1, 2, 3),
                """{"version":1,"provider":"zero_trust","organization":"example-team"}""".toByteArray(),
                null,
                JSONObject().put("endpoint_ipv4", "162.159.197.2").put("endpoint_ipv6", "2606:4700:102::2"),
            )
        val encoded = candidate.encode()
        identityStore.put(profileId, SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE, encoded)
        encoded.fill(0)
        candidate.close()
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "initializeIdentity",
                mapOf(
                    "operation_id" to request.operationId,
                    "profile_id" to profileId,
                    "method" to "zeroTrust",
                    "team_name" to "example-team",
                    "terms_accepted" to true,
                    "resume_only" to true,
                ),
            ),
            result,
        )
        assertEquals("completed", (result.successValue as Map<*, *>)["phase"])
        assertEquals(0, engineBridge.zeroTrustRegistrationCount)
        assertNull(identityStore.get(profileId, SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE))
        assertTrue(
            JSONObject(
                engineBridge.profileCatalogJson,
            ).getJSONArray("profiles").getJSONObject(0).optString("identity_provider") ==
                "zero_trust",
        )
    }

    @Test
    fun changedProfileFencePreventsCandidateVaultWritesAndReleasesLicense() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        engineBridge.profileCatalogJson = """{"active_profile_id":"$profileId","profiles":[{"id":"$profileId"}]}"""
        engineBridge.afterLicensedRegistration =
            { engineBridge.profileCatalogJson = """{"active_profile_id":"other","profiles":[{"id":"$profileId"}]}""" }
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "initializeIdentity",
                mapOf(
                    "operation_id" to "00000000-0000-4000-8000-000000000001",
                    "profile_id" to profileId,
                    "method" to "registerWithLicense",
                    "license_key" to "test-key",
                    "terms_accepted" to true,
                ),
            ),
            result,
        )
        assertEquals("failed", (result.successValue as Map<*, *>)["phase"])
        assertEquals(0, identityStore.putCount)
        assertEquals(1, engineBridge.unbindCount)
    }

    @Test
    fun uncertainCommitKeepsCandidateAndReconcilesWithoutRegisteringAgain() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        engineBridge.profileCatalogJson = """{"active_profile_id":"$profileId","profiles":[{"id":"$profileId"}]}"""
        engineBridge.failCommitReply = true
        val arguments =
            mapOf(
                "operation_id" to "00000000-0000-4000-8000-000000000001",
                "profile_id" to profileId,
                "method" to "registerWithLicense",
                "use_p384" to true,
                "license_key" to "test-key",
                "terms_accepted" to true,
            )
        val result = RecordingResult()
        handler.handle(MethodCall("initializeIdentity", arguments), result)
        assertEquals("pending", (result.successValue as Map<*, *>)["phase"])
        assertEquals(0, engineBridge.unbindCount)
        assertTrue(identityStore.get(profileId, SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE) != null)
        engineBridge.failInitialStateReads = false
        val resumed = RecordingResult()
        handler.handle(MethodCall("initializeIdentity", arguments - "license_key"), resumed)
        assertEquals("completed", (resumed.successValue as Map<*, *>)["phase"])
        assertEquals(1, engineBridge.licensedRegistrationCount)
        assertTrue(engineBridge.lastLicensedP384)
        assertNull(identityStore.get(profileId, SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE))
        assertTrue(engineBridge.commands.none { it.contains("test-key") })
    }

    @Test
    fun cleanupFailureRetainsEncryptedCredentialAndNeverReportsClearSuccess() {
        identityStore.put("p1", SecureIdentityStore.Record.PENDING_CLEANUP_SECRET, byteArrayOf(4, 5, 6))
        engineBridge.unbindResult = false
        val result = RecordingResult()
        handler.handle(MethodCall("clearAllData", mapOf("confirmed" to true)), result)
        controlClient.deliverSnapshotReply(
            endpoint.messages.last().second,
            null,
            null,
            mapOf("phase" to "disconnected"),
        )
        assertEquals("INITIAL_IDENTITY_CLEANUP_REQUIRED", result.errorCode)
        assertEquals(0, identityStore.clearAllCount)
        assertTrue(identityStore.get("p1", SecureIdentityStore.Record.PENDING_CLEANUP_SECRET) != null)
        assertTrue(engineBridge.commands.none { it.contains("clear_all_data") })
        assertEquals(1, result.completionCount)
    }

    @Test
    fun candidateForAnotherIntentCannotBeAdoptedOrOverwritten() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        val request =
            InitialIdentityCoordinator.Request(
                "00000000-0000-4000-8000-000000000001",
                profileId,
                "register",
                null,
            )
        engineBridge.profileCatalogJson = """{"active_profile_id":"$profileId","profiles":[{"id":"$profileId"}]}"""
        engineBridge.applyProfileCommand("unused", request.json("begin_initial_identity").toString())
        val candidate =
            InitialIdentityCandidate(
                request,
                byteArrayOf(1, 2),
                """{"version":1,"provider":"consumer"}""".toByteArray(),
                null,
                JSONObject(),
            )
        val encoded = candidate.encode()
        identityStore.put(profileId, SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE, encoded)
        encoded.fill(0)
        candidate.close()
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "initializeIdentity",
                mapOf(
                    "operation_id" to "00000000-0000-4000-8000-000000000003",
                    "profile_id" to profileId,
                    "method" to "register",
                    "terms_accepted" to true,
                ),
            ),
            result,
        )
        assertEquals("INITIAL_IDENTITY_REPAIR_REQUIRED", result.errorCode)
        assertEquals(0, engineBridge.consumerRegistrationCount)
        assertEquals(1, identityStore.putCount)
        assertNull(identityStore.get(profileId, SecureIdentityStore.Record.WARP_SECRET))
    }

    @Test
    fun disconnectInvalidatesPendingProfileValidation() {
        var pending: Runnable? = null
        engineBridge.profileCatalogJson =
            """{"profiles":[{"id":"p1","mode":"socks5","frontends":{"tunnel":false,"socks5":true,"http":false}}]}"""
        val delayed =
            AndroidEngineMethodHandler(
                profileConfigPath = "/tmp/profiles-v2.json",
                initialIdentityLease = { AutoCloseable { } },
                identityStore = identityStore,
                identityExecutor = Executor { pending = it },
                mainScheduler = scheduler,
                controlClient = controlClient,
                activityCommands = activityCommands,
                engineBridge = engineBridge,
                maintenanceBridge = maintenance,
                warpSecretOkCode = 0,
            )
        val result = RecordingResult()
        delayed.handle(MethodCall("connect", mapOf("id" to "p1", "mode" to "vpn")), result)
        delayed.handle(MethodCall("disconnect", null), RecordingResult())
        pending!!.run()
        assertEquals("ENGINE_REQUEST_CANCELLED", result.errorCode)
        assertEquals(0, activityCommands.connectCount)
        assertEquals(1, result.completionCount)
    }

    private lateinit var scheduler: ImmediateScheduler
    private lateinit var controlClient: VpnControlClient
    private lateinit var endpoint: RecordingEndpoint
    private lateinit var activityCommands: RecordingActivityCommands
    private lateinit var engineBridge: FakeEngineBridge
    private lateinit var maintenance: RecordingMaintenance
    private lateinit var identityStore: RecordingIdentityStore
    private lateinit var handler: AndroidEngineMethodHandler

    @Before
    fun setUp() {
        scheduler = ImmediateScheduler()
        endpoint = RecordingEndpoint()
        controlClient =
            VpnControlClient(
                scheduler = scheduler,
                serviceBinder = { _: ServiceConnection, _: Boolean -> true },
                serviceUnbinder = { },
                endpointFromBinder = { _, _ -> error("unused") },
            )
        controlClient.attachEndpointForTest(endpoint)
        activityCommands = RecordingActivityCommands()
        engineBridge = FakeEngineBridge()
        maintenance = RecordingMaintenance()
        identityStore = RecordingIdentityStore()
        handler =
            AndroidEngineMethodHandler(
                profileConfigPath = "/tmp/profiles-v2.json",
                initialIdentityLease = { AutoCloseable { } },
                identityStore = identityStore,
                identityExecutor = Executor { it.run() },
                mainScheduler = scheduler,
                controlClient = controlClient,
                activityCommands = activityCommands,
                engineBridge = engineBridge,
                maintenanceBridge = maintenance,
                warpSecretOkCode = 0,
            )
        controlClient.clearAllAcknowledgedListener =
            VpnControlClient.ClearAllAcknowledgedListener { result ->
                handler.finishClearAllData(result)
            }
    }

    @Test
    fun tierSensitiveRequestsMirrorAndClearConsumerEntitlements() {
        engineBridge.profileCatalogJson =
            """{"active_profile_id":"p1","profiles":[""" +
            """{"id":"p1","identity_provider":"consumer","consumer_entitlement":"warp_plus"},""" +
            """{"id":"p2","identity_provider":"consumer","consumer_entitlement":"free"}]}"""
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.IDENTITY_METADATA,
            """{"version":1,"provider":"consumer","entitlement":"free"}""".toByteArray(),
        )
        identityStore.put(
            "p2",
            SecureIdentityStore.Record.IDENTITY_METADATA,
            """{"version":2,"provider":"consumer","entitlement":"free"}""".toByteArray(),
        )

        handler.handle(MethodCall("saveNetworkSettings", mapOf("command" to "save")), RecordingResult())

        val updates =
            engineBridge.commands
                .map(::JSONObject)
                .filter { it.optString("command") == "set_consumer_entitlement" }
                .associate { it.getString("profile_id") to it.opt("entitlement") }
        // A downgrade is mirrored, and an unverifiable identity loses its tier.
        assertEquals("free", updates["p1"])
        assertEquals(JSONObject.NULL, updates["p2"])
    }

    @Test
    fun dispatchesSnapshotToControlClient() {
        val result = RecordingResult()
        handler.handle(MethodCall("snapshot", null), result)
        assertEquals(listOf(UsqueVpnService.MSG_SNAPSHOT), endpoint.whats)
        assertNull(result.errorCode)
    }

    private fun passiveHandler(
        executor: Executor =
            Executor {
                it.run()
            },
        mainScheduler: VpnControlClient.MainScheduler = scheduler,
        bindService: (ServiceConnection, Boolean) -> Boolean = { _, creating ->
            assertFalse(creating)
            false
        },
        processAbsent: () -> Boolean = { false },
    ): Pair<AndroidEngineMethodHandler, VpnControlClient> {
        val local =
            VpnControlClient(
                mainScheduler,
                bindService,
                {},
                { _, _ -> error("No live service") },
                controlServiceProcessAbsent = processAbsent,
            )
        return AndroidEngineMethodHandler(
            profileConfigPath = "/tmp/profiles-v2.json",
            initialIdentityLease = { AutoCloseable {} },
            identityStore = identityStore,
            identityExecutor = executor,
            mainScheduler = mainScheduler,
            controlClient = local,
            activityCommands = activityCommands,
            engineBridge = engineBridge,
            maintenanceBridge = maintenance,
        ) to local
    }

    @Test
    fun absentSettingsAndSceneReadsUseOnlyPersistedMetadataWithoutStartingService() {
        engineBridge.persistedSettingsJson =
            """{"source_epoch":"ui-owner","sequence":7,"stored_profile":{"id":"saved"},"applied_profile":{"id":"live"},"persisted":true,"persisted_operation_ids":["op"]}"""
        engineBridge.persistedScenariosJson =
            """{"source_epoch":"ui-owner","scenarios":[{"id":"saved"}],"applied_scene_confirmed":true,"persisted_operation_id":"op"}"""
        val (local, client) = passiveHandler()
        val settings = RecordingResult()
        local.handle(MethodCall("getNetworkSettingsState", null), settings)
        val settingsValue = settings.successValue as Map<*, *>
        assertEquals(false, settingsValue["runtime_observed"])
        assertFalse(settingsValue.containsKey("source_epoch"))
        assertFalse(settingsValue.containsKey("persisted_operation_ids"))
        val scenes = RecordingResult()
        local.handle(MethodCall("scenarioCommand", mapOf("action" to "list", "known_revision" to "cached")), scenes)
        val scenesValue = scenes.successValue as Map<*, *>
        assertEquals(false, scenesValue["runtime_observed"])
        assertEquals(listOf(mapOf("id" to "saved")), scenesValue["scenarios"])
        assertFalse(scenesValue.containsKey("persisted_operation_id"))
        assertEquals(2, engineBridge.persistedReadCount)
        assertFalse(client.isBound)
    }

    @Test
    fun coldStartWithoutTheVpnProcessReadsSavedSettingsAndScenesWithoutABindDeadline() {
        engineBridge.persistedSettingsJson =
            """{"source_epoch":"old-owner","sequence":7,"stored_profile":{"id":"saved"},"applied_profile":{"id":"live"},"persisted":true,"persisted_operation_ids":["op"]}"""
        engineBridge.persistedScenariosJson =
            """{"source_epoch":"old-owner","scenarios":[{"id":"saved","name":"Daily"}],"current_account_id":"saved","applied_scene_confirmed":true,"persisted_operation_id":"op"}"""
        val flags = mutableListOf<Boolean>()
        // Android accepts the observation, but no process exists to answer it.
        val (local, client) =
            passiveHandler(
                bindService = { _, creating ->
                    flags += creating
                    true
                },
                processAbsent = { true },
            )
        client.setUiVisible(true)
        val settings = RecordingResult()
        val scenes = RecordingResult()
        local.handle(MethodCall("getNetworkSettingsState", null), settings)
        local.handle(MethodCall("scenarioCommand", mapOf("action" to "list")), scenes)
        for (result in listOf(settings, scenes)) {
            assertEquals(1, result.completionCount)
            assertNull(result.errorCode)
            val value = result.successValue as Map<*, *>
            assertEquals(false, value["runtime_observed"])
            assertFalse(value.containsKey("source_epoch"))
            assertFalse(value.containsKey("applied_profile"))
            assertFalse(value.containsKey("persisted_operation_id"))
            assertFalse(value.containsKey("persisted_operation_ids"))
        }
        assertEquals(mapOf("id" to "saved"), (settings.successValue as Map<*, *>)["stored_profile"])
        assertEquals(
            listOf(mapOf("id" to "saved", "name" to "Daily")),
            (scenes.successValue as Map<*, *>)["scenarios"],
        )
        assertEquals(2, engineBridge.persistedReadCount)
        assertTrue(flags.isNotEmpty())
        assertTrue(flags.none { it })
        assertFalse(client.hasEndpoint)
        assertEquals(0, activityCommands.connectCount)
        client.destroy()
        assertFalse(client.isBound)
    }

    @Test
    fun coldStartAndRestartReadSavedSettingsAndScenesWithoutConnectingAfterPassiveBindDeadline() {
        engineBridge.persistedSettingsJson =
            """{"source_epoch":"old-owner","sequence":7,"stored_profile":{"id":"saved"},"applied_profile":{"id":"live"},"persisted":true,"persisted_operation_ids":["op"]}"""
        engineBridge.persistedScenariosJson =
            """{"source_epoch":"old-owner","scenarios":[{"id":"saved","name":"Daily"}],"current_account_id":"saved","applied_scene_confirmed":true,"persisted_operation_id":"op"}"""
        // Each launch gets a new UI/control client and reads the same saved data.
        // Android can accept the observation without a callback, or deliver null.
        for (nullBinding in listOf(false, true)) {
            val deadlines = linkedMapOf<Any, Pair<Long, () -> Unit>>()
            val launchScheduler =
                object : VpnControlClient.MainScheduler {
                    override fun post(action: () -> Unit) = action()

                    override fun postDelayed(
                        delayMillis: Long,
                        token: Any,
                        action: () -> Unit,
                    ) {
                        deadlines[token] = delayMillis to action
                    }

                    override fun cancel(token: Any) {
                        deadlines.remove(token)
                    }
                }
            val connections = mutableListOf<ServiceConnection>()
            val flags = mutableListOf<Boolean>()
            val (local, client) =
                passiveHandler(mainScheduler = launchScheduler, bindService = { connection, creating ->
                    connections += connection
                    flags += creating
                    true
                })
            client.setUiVisible(true)
            val settings = RecordingResult()
            val scenes = RecordingResult()
            local.handle(MethodCall("getNetworkSettingsState", null), settings)
            local.handle(MethodCall("scenarioCommand", mapOf("action" to "list")), scenes)
            assertEquals(0, settings.completionCount)
            assertEquals(0, scenes.completionCount)
            if (nullBinding) connections.single().onNullBinding(null)
            val reads = deadlines.filterKeys { it.toString().startsWith("settings-") }
            assertEquals(2, reads.size)
            for ((token, deadline) in reads) {
                assertEquals(10_000L, deadline.first)
                deadlines.remove(token)
                deadline.second()
            }
            for (result in listOf(settings, scenes)) {
                assertEquals(1, result.completionCount)
                assertNull(result.errorCode)
                val value = result.successValue as Map<*, *>
                assertEquals(false, value["runtime_observed"])
                assertFalse(value.containsKey("source_epoch"))
                assertFalse(value.containsKey("applied_profile"))
                assertFalse(value.containsKey("persisted_operation_id"))
                assertFalse(value.containsKey("persisted_operation_ids"))
            }
            val settingsValue = settings.successValue as Map<*, *>
            assertEquals(mapOf("id" to "saved"), settingsValue["stored_profile"])
            val scenesValue = scenes.successValue as Map<*, *>
            assertEquals(listOf(mapOf("id" to "saved", "name" to "Daily")), scenesValue["scenarios"])
            assertEquals("saved", scenesValue["current_account_id"])
            assertTrue(deadlines.keys.none { it.toString().startsWith("settings-") })
            assertTrue(flags.isNotEmpty())
            assertTrue(flags.none { it })
            assertFalse(client.hasEndpoint)
            assertEquals(0, activityCommands.connectCount)
            client.destroy()
            assertFalse(client.isBound)
        }
        assertEquals(4, engineBridge.persistedReadCount)
    }

    @Test
    fun aLiveSettingsReplyKeepsItsRealEpochAndReceipt() {
        val result = RecordingResult()
        handler.handle(MethodCall("getNetworkSettingsState", null), result)
        controlClient.deliverSettingsReply(
            endpoint.messages.single().second,
            """{"source_epoch":"live-owner","sequence":4,"persisted":true,"persisted_operation_ids":["op"]}""",
        )
        val value = result.successValue as Map<*, *>
        assertEquals("live-owner", value["source_epoch"])
        assertEquals(listOf("op"), value["persisted_operation_ids"])
        assertEquals(0, engineBridge.persistedReadCount)
    }

    @Test
    fun aPersistedReadCannotCompleteAfterItsUiOwnerIsDestroyed() {
        val tasks = mutableListOf<Runnable>()
        engineBridge.persistedSettingsJson = """{"stored_profile":{"id":"saved"}}"""
        val (local, client) = passiveHandler(Executor { tasks += it })
        val result = RecordingResult()
        local.handle(MethodCall("getNetworkSettingsState", null), result)
        assertEquals(0, result.completionCount)
        client.destroy()
        tasks.single().run()
        assertEquals("ENGINE_REQUEST_CANCELLED", result.errorCode)
        assertEquals(1, result.completionCount)
        assertEquals(0, engineBridge.persistedReadCount)
    }

    @Test
    fun dispatchesDisconnectAndCancelsVpnPermission() {
        val result = RecordingResult()
        handler.handle(MethodCall("disconnect", null), result)
        assertEquals(1, activityCommands.cancelCount)
        assertEquals("VPN_PERMISSION_CANCELLED", activityCommands.lastCancelCode)
        assertEquals(listOf(UsqueVpnService.MSG_DISCONNECT), endpoint.whats)
    }

    @Test
    fun dispatchesRetryToControlClient() {
        val profileId = "00000000-0000-0000-0000-000000000001"
        engineBridge.profileCatalogJson =
            """{"active_profile_id":"$profileId","profiles":[{"id":"$profileId","mode":"socks5","frontends":{"tunnel":false,"socks5":true,"http":false}}]}"""
        val result = RecordingResult()
        handler.handle(MethodCall("retry", null), result)
        assertEquals(1, activityCommands.retryCount)
        assertEquals("socks5", activityCommands.lastRetryMode)
        assertEquals(listOf(UsqueVpnService.MSG_RETRY), endpoint.whats)
        assertNull(result.errorCode)
    }

    @Test
    fun retryFailsClosedWhenSavedProfileCannotBeLoaded() {
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1"}]}"""
        val result = RecordingResult()
        handler.handle(MethodCall("retry", mapOf("continuous" to true)), result)
        assertEquals("PROFILE_STORE_FAILED", result.errorCode)
        assertEquals(0, activityCommands.retryCount)
        assertTrue(endpoint.whats.isEmpty())
    }

    @Test
    fun onlyAnExplicitTunnelEnableNeedsVpnPreflight() {
        val values = JSONObject().put("frontends", JSONObject().put("tunnel", true))
        val request = JSONObject().put("values", values)
        assertFalse(NetworkSettingsFields.enablesVpn(request))
        request.put("changed_fields", JSONArray().put("frontends.http"))
        assertFalse(NetworkSettingsFields.enablesVpn(request))
        request.getJSONArray("changed_fields").put("frontends.tunnel")
        assertTrue(NetworkSettingsFields.enablesVpn(request))
        values.getJSONObject("frontends").put("tunnel", false)
        assertFalse(NetworkSettingsFields.enablesVpn(request))
    }

    @Test
    fun vpnSettingsDenialNeverSubmitsAMutationAndGrantResubmitsOnlyOnce() {
        val call =
            MethodCall(
                "saveNetworkSettings",
                mapOf(
                    "changed_fields" to listOf("frontends.tunnel"),
                    "values" to mapOf("frontends" to mapOf("tunnel" to true)),
                    "operation_id" to "unchanged",
                ),
            )
        val denied = RecordingResult()
        activityCommands.denyRetryPermission = true
        handler.handle(call, denied)
        val preflight = endpoint.messages.single()
        assertEquals(UsqueVpnService.MSG_SAVE_SETTINGS, preflight.first)
        controlClient.deliverSettingsReply(preflight.second, null, NetworkSettingsFields.VPN_PERMISSION_REQUIRED)
        assertEquals("VPN_PERMISSION_DENIED", denied.errorCode)
        assertEquals(1, denied.completionCount)
        assertEquals(1, endpoint.messages.size)
        assertEquals("vpn", activityCommands.lastRetryMode)

        activityCommands.denyRetryPermission = false
        val granted = RecordingResult()
        handler.handle(call, granted)
        val firstRequest = endpoint.lastExtras
        val required = NetworkSettingsFields.VPN_PERMISSION_REQUIRED
        controlClient.deliverSettingsReply(endpoint.messages.last().second, null, required)
        assertEquals(3, endpoint.messages.size)
        assertEquals(firstRequest, endpoint.lastExtras)
        assertEquals(0, granted.completionCount)
        controlClient.deliverSettingsReply(endpoint.messages.last().second, null, required)
        assertEquals(required, granted.errorCode)
        assertEquals(1, granted.completionCount)
        assertEquals(3, endpoint.messages.size)
        assertEquals(2, activityCommands.retryCount)
    }

    @Test
    fun retryValidatesVpnPermissionForSavedVpnProfile() {
        val profileId = "00000000-0000-0000-0000-000000000010"
        engineBridge.profileCatalogJson =
            """{"active_profile_id":"$profileId","profiles":[{"id":"$profileId","mode":"vpn","frontends":{"tunnel":true,"socks5":false,"http":false}}]}"""
        activityCommands.denyRetryPermission = true
        val denied = RecordingResult()
        handler.handle(MethodCall("retry", mapOf("continuous" to true)), denied)
        assertEquals(1, activityCommands.retryCount)
        assertEquals("vpn", activityCommands.lastRetryMode)
        assertEquals("VPN_PERMISSION_DENIED", denied.errorCode)
        assertTrue(endpoint.whats.isEmpty())

        activityCommands.denyRetryPermission = false
        val granted = RecordingResult()
        handler.handle(MethodCall("retry", mapOf("continuous" to true)), granted)
        assertEquals(2, activityCommands.retryCount)
        assertEquals("vpn", activityCommands.lastRetryMode)
        assertEquals(listOf(UsqueVpnService.MSG_RETRY), endpoint.whats)
        assertNull(granted.errorCode)
    }

    @Test
    fun setPerAppProxyPersistsAndNotifiesVpnService() {
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "setPerAppProxy",
                mapOf(
                    "enabled" to true,
                    "package_names" to listOf("com.example.app"),
                ),
            ),
            result,
        )
        assertEquals(listOf(UsqueVpnService.MSG_APPLY_PER_APP), endpoint.whats)
        val saved = result.successValue as Map<*, *>
        assertEquals(true, saved["enabled"])
        assertEquals("include", saved["mode"])
        assertEquals(listOf("com.example.app"), saved["package_names"])
        assertNull(result.errorCode)
    }

    @Test
    fun setPerAppProxyPassesTheExcludeModeAndItsOwnList() {
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "setPerAppProxy",
                mapOf(
                    "enabled" to false,
                    "mode" to "exclude",
                    "package_names" to listOf("com.bank.app"),
                    "bypass_package_names" to listOf("com.game.app"),
                ),
            ),
            result,
        )
        assertNull(result.errorCode)
        assertEquals(listOf(UsqueVpnService.MSG_APPLY_PER_APP), endpoint.whats)
        assertEquals(
            PerAppProxySettings(
                mode = PerAppMode.EXCLUDE,
                packageNames = listOf("com.bank.app"),
                bypassPackageNames = listOf("com.game.app"),
            ),
            activityCommands.savedPerApp,
        )
        val saved = result.successValue as Map<*, *>
        assertEquals("exclude", saved["mode"])
        assertEquals(false, saved["enabled"])
    }

    @Test
    fun setPerAppProxyRejectsUnknownModeOrMalformedBypassList() {
        for (arguments in listOf(
            mapOf("mode" to "everything", "package_names" to emptyList<String>()),
            mapOf("mode" to "exclude", "package_names" to emptyList<String>(), "bypass_package_names" to listOf(1)),
            mapOf("mode" to "exclude", "package_names" to emptyList<String>(), "bypass_package_names" to "x"),
        )) {
            val result = RecordingResult()
            handler.handle(MethodCall("setPerAppProxy", arguments), result)
            assertEquals("INVALID_ARGUMENT", result.errorCode)
        }
        assertTrue(endpoint.whats.isEmpty())
        assertNull(activityCommands.savedPerApp)
    }

    @Test
    fun setPerAppProxyRejectsMalformedPackageList() {
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "setPerAppProxy",
                mapOf(
                    "enabled" to true,
                    "package_names" to listOf(1),
                ),
            ),
            result,
        )
        assertEquals("INVALID_ARGUMENT", result.errorCode)
        assertTrue(endpoint.whats.isEmpty())
    }

    @Test
    fun selectedAccountIsPersistedBeforeTheServiceDecidesProtectedReplacement() {
        engineBridge.profileCatalogJson = """{"active_profile_id":"p2","profiles":[{"id":"p2"}]}"""
        val result = RecordingResult()
        handler.handle(MethodCall("setActiveProfile", mapOf("profile_id" to "p2")), result)
        assertTrue(engineBridge.commands.single().contains("set_active_profile"))
        assertEquals(listOf(UsqueVpnService.MSG_RECONFIGURE), endpoint.whats)
        assertEquals(true, endpoint.lastExtras?.get("account_selection"))
        assertEquals(
            "p2",
            JSONObject(endpoint.lastExtras?.get(UsqueVpnService.EXTRA_PROFILE_JSON) as String).getString("id"),
        )
        assertEquals(0, activityCommands.connectCount)
        assertEquals(0, result.completionCount)
    }

    @Test
    fun selectionRestoresOnlyTheSelectedAccountsVerifiedEntitlementBeforeReconfigure() {
        for (id in listOf("p1", "p2")) {
            identityStore.put(
                id,
                SecureIdentityStore.Record.IDENTITY_METADATA,
                """{"version":1,"provider":"consumer","entitlement":"warp_plus"}""".toByteArray(),
            )
        }
        engineBridge.profileCatalogJson = """{"active_profile_id":"p2","profiles":[{"id":"p1"},{"id":"p2"}]}"""

        val result = RecordingResult()
        handler.handle(MethodCall("setActiveProfile", mapOf("profile_id" to "p2")), result)

        val requests = engineBridge.commands.map { JSONObject(it) }
        assertEquals(listOf("set_active_profile", "set_consumer_entitlement"), requests.map { it.getString("command") })
        assertEquals("p2", requests.last().getString("profile_id"))
        assertEquals(listOf(UsqueVpnService.MSG_RECONFIGURE), endpoint.whats)
        val profile = JSONObject(endpoint.lastExtras?.get(UsqueVpnService.EXTRA_PROFILE_JSON) as String)
        assertEquals("warp_plus", profile.getString("consumer_entitlement"))
        assertNull(result.errorCode)
    }

    @Test
    fun rapidAccountChangesDoNotDispatchTheSupersededSelection() {
        val pending = mutableListOf<Runnable>()
        val delayed =
            AndroidEngineMethodHandler(
                profileConfigPath = "/tmp/profiles-v2.json",
                initialIdentityLease = { AutoCloseable { } },
                identityStore = identityStore,
                identityExecutor = Executor { pending.add(it) },
                mainScheduler = scheduler,
                controlClient = controlClient,
                activityCommands = activityCommands,
                engineBridge = engineBridge,
                maintenanceBridge = maintenance,
                warpSecretOkCode = 0,
            )
        val b = RecordingResult()
        delayed.handle(MethodCall("setActiveProfile", mapOf("profile_id" to "b")), b)
        delayed.handle(MethodCall("setActiveProfile", mapOf("profile_id" to "c")), RecordingResult())
        engineBridge.profileCatalogJson = """{"active_profile_id":"b","profiles":[{"id":"b"}]}"""
        pending.removeAt(0).run()
        assertEquals(1, b.completionCount)
        assertTrue(endpoint.whats.isEmpty())
        engineBridge.profileCatalogJson = """{"active_profile_id":"c","profiles":[{"id":"c"}]}"""
        pending.removeAt(0).run()
        assertEquals(listOf(UsqueVpnService.MSG_RECONFIGURE), endpoint.whats)
        assertEquals(
            "c",
            JSONObject(endpoint.lastExtras?.get(UsqueVpnService.EXTRA_PROFILE_JSON) as String).getString("id"),
        )
    }

    @Test
    fun accountSelectionCancelsAnOlderPendingConnectContinuation() {
        val pending = mutableListOf<Runnable>()
        val delayed =
            AndroidEngineMethodHandler(
                profileConfigPath = "/tmp/profiles-v2.json",
                initialIdentityLease = { AutoCloseable { } },
                identityStore = identityStore,
                identityExecutor = Executor { pending.add(it) },
                mainScheduler = scheduler,
                controlClient = controlClient,
                activityCommands = activityCommands,
                engineBridge = engineBridge,
                maintenanceBridge = maintenance,
                warpSecretOkCode = 0,
            )
        engineBridge.profileCatalogJson =
            """{"active_profile_id":"a","profiles":[{"id":"a","mode":"socks5","frontends":{"tunnel":false}}]}"""
        val oldConnect = RecordingResult()
        delayed.handle(MethodCall("connect", mapOf("id" to "a", "mode" to "socks5")), oldConnect)
        delayed.handle(MethodCall("setActiveProfile", mapOf("profile_id" to "b")), RecordingResult())
        pending.removeAt(0).run()
        assertEquals("ENGINE_REQUEST_CANCELLED", oldConnect.errorCode)
        assertEquals(0, activityCommands.connectCount)
    }

    @Test
    fun reconfigureActiveProfilePersistsAndNotifiesTheVpnServiceWithoutConnect() {
        engineBridge.profileCatalogJson =
            """{"profiles":[{"id":"p1"}]}"""
        val result = RecordingResult()
        val profile =
            mapOf(
                "id" to "p1",
                "mode" to "vpn",
                "frontends" to mapOf("tunnel" to true, "socks5" to true, "http" to true),
            )
        handler.handle(MethodCall("reconfigureActiveProfile", profile), result)
        assertEquals(1, engineBridge.commands.size)
        assertTrue(engineBridge.commands.single().contains("reconfigure_active_profile"))
        assertEquals(listOf(UsqueVpnService.MSG_RECONFIGURE), endpoint.whats)
        val extrasJson = endpoint.lastExtras?.get(UsqueVpnService.EXTRA_PROFILE_JSON) as String
        assertTrue(extrasJson.contains("\"id\":\"p1\""))
        assertEquals(0, activityCommands.connectCount)
        assertNull(result.errorCode)
    }

    @Test
    fun reconfigureActiveProfileQueuesWhenUnboundInsteadOfReportingSuccess() {
        engineBridge.profileCatalogJson =
            """{"profiles":[{"id":"p1"}]}"""
        controlClient.detachEndpointForTest()
        val result = RecordingResult()
        val profile =
            mapOf(
                "id" to "p1",
                "mode" to "vpn",
                "frontends" to mapOf("tunnel" to true, "socks5" to true, "http" to true),
            )

        handler.handle(MethodCall("reconfigureActiveProfile", profile), result)

        assertEquals(1, engineBridge.commands.size)
        assertEquals(0, result.completionCount)
        assertNull(result.errorCode)
        assertSame(result, controlClient.pendingReconfigureForTest())
        assertTrue(endpoint.whats.isEmpty())

        controlClient.attachEndpointForTest(endpoint)

        assertEquals(listOf(UsqueVpnService.MSG_RECONFIGURE), endpoint.whats)
        assertNull(controlClient.pendingReconfigureForTest())
        assertEquals(0, result.completionCount)
        assertEquals(0, activityCommands.connectCount)
    }

    @Test
    fun reconfigureActiveProfileSendsTunnelOffWithLegacyVpnMode() {
        engineBridge.profileCatalogJson =
            """{"profiles":[{"id":"p1"}]}"""
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "reconfigureActiveProfile",
                mapOf(
                    "id" to "p1",
                    "mode" to "vpn",
                    "frontends" to mapOf("tunnel" to false, "socks5" to true, "http" to true),
                ),
            ),
            result,
        )
        assertEquals(listOf(UsqueVpnService.MSG_RECONFIGURE), endpoint.whats)
        val extras = endpoint.lastExtras ?: error("MSG_RECONFIGURE extras missing")
        val extrasJson = extras[UsqueVpnService.EXTRA_PROFILE_JSON] as String
        assertTrue(extrasJson.contains("\"mode\":\"socks5\""))
        assertTrue(extrasJson.contains("\"tunnel\":false"))
        assertTrue(VpnReconfigure.shouldTearDownTun(endpoint.whats.single(), extrasJson))
        assertNull(result.errorCode)
    }

    @Test
    fun clearAllDataRequiresConfirmation() {
        val result = RecordingResult()
        handler.handle(MethodCall("clearAllData", mapOf("confirmed" to false)), result)
        assertEquals("CONFIRMATION_REQUIRED", result.errorCode)
        assertTrue(endpoint.whats.isEmpty())
    }

    @Test
    fun clearAllDataDispatchesWhenConfirmed() {
        val result = RecordingResult()
        handler.handle(MethodCall("clearAllData", mapOf("confirmed" to true)), result)
        assertEquals(1, activityCommands.cancelCount)
        assertEquals(listOf(UsqueVpnService.MSG_CLEAR_ALL_DATA), endpoint.whats)
        assertEquals(true, endpoint.lastExtras?.get("confirmed"))
    }

    @Test
    fun connectValidatesEngineReadyAndMode() {
        engineBridge.ready = false
        val unavailable = RecordingResult()
        handler.handle(
            MethodCall("connect", mapOf("mode" to "vpn", "id" to "p1")),
            unavailable,
        )
        assertEquals("ENGINE_UNAVAILABLE", unavailable.errorCode)

        engineBridge.ready = true
        val badMode = RecordingResult()
        handler.handle(MethodCall("connect", mapOf("mode" to "wireguard")), badMode)
        assertEquals("INVALID_PROFILE", badMode.errorCode)

        val ok = RecordingResult()
        engineBridge.profileCatalogJson =
            """{"profiles":[{"id":"p1","mode":"socks5","frontends":{"tunnel":false,"socks5":true,"http":false}}]}"""
        handler.handle(
            MethodCall("connect", mapOf("mode" to "socks5", "id" to "p1")),
            ok,
        )
        assertEquals(1, activityCommands.connectCount)
        assertEquals("socks5", activityCommands.lastMode)
        assertTrue(activityCommands.lastProfileJson!!.contains("socks5"))
    }

    @Test
    fun connectUsesSavedProfileBeforeRequestingPlatformPermission() {
        engineBridge.ready = true
        engineBridge.profileCatalogJson =
            """{"profiles":[{"id":"p1","mode":"socks5","mtu":1400,"frontends":{"tunnel":false,"socks5":true,"http":false}}]}"""
        val ok = RecordingResult()
        handler.handle(
            MethodCall(
                "connect",
                mapOf(
                    "mode" to "httpProxy",
                    "frontends" to
                        mapOf(
                            "tunnel" to false,
                            "socks5" to false,
                            "http" to true,
                        ),
                    "id" to "p1",
                    "optional" to null,
                ),
            ),
            ok,
        )
        val json = activityCommands.lastProfileJson!!
        assertTrue(json.contains("\"mode\":\"socks5\""))
        assertFalse(json.contains("\"optional\""))
        assertFalse(json.contains(":null"))
        assertTrue(json.contains("\"mtu\":1400"))
    }

    @Test
    fun unknownMethodIsNotImplemented() {
        val result = RecordingResult()
        handler.handle(MethodCall("noSuchMethod", null), result)
        assertTrue(result.notImplementedCalled)
        assertEquals(1, result.completionCount)
    }

    @Test
    fun exportDiagnosticsDelegatesToActivity() {
        val result = RecordingResult()
        handler.handle(MethodCall("exportDiagnostics", null), result)
        controlClient.deliverTimelineReply(
            endpoint.messages
                .last {
                    it.first == UsqueVpnService.MSG_CONNECTION_TIMELINE
                }.second,
            null,
        )
        controlClient.deliverLogsReply(
            endpoint.messages.last { it.first == UsqueVpnService.MSG_LOG_SNAPSHOT }.second,
            null,
        )
        assertEquals(1, activityCommands.diagnosticsCount)
    }

    @Test
    fun explicitColdDiagnosticsWaitsForControlAndReleasesItWithoutStartingAVpn() {
        controlClient.detachEndpointForTest()
        val result = RecordingResult()
        handler.handle(MethodCall("startDiagnostics", mapOf("mode" to "standard")), result)
        assertTrue(controlClient.creatingBindingForTest())
        assertEquals(0, result.completionCount)
        controlClient.attachEndpointForTest(endpoint)
        assertEquals(UsqueVpnService.MSG_SNAPSHOT, endpoint.messages.single().first)
        controlClient.deliverSnapshotReply(
            endpoint.messages.single().second,
            null,
            null,
            controlClient.disconnectedSnapshot(),
        )
        val findings = (result.successValue as Map<*, *>)["findings"] as List<*>
        val control = findings.filterIsInstance<Map<*, *>>().single { it["check_id"] == "engine.control_channel" }
        assertEquals("passed", control["status"])
        assertEquals(0, controlClient.controlOwnerCountForTest())
        assertFalse(controlClient.creatingBindingForTest())
        assertEquals(0, activityCommands.connectCount)
    }

    @Test
    fun startDiagnosticsFailsControlCheckWhenSnapshotProbeCannotReachService() {
        val result = RecordingResult()
        handler.handle(MethodCall("startDiagnostics", mapOf("mode" to "standard")), result)
        controlClient.deliverSnapshotReply(endpoint.messages.single().second, "ENGINE_UNAVAILABLE", null, null)
        assertFalse(controlClient.creatingBindingForTest())
        val session = result.successValue as Map<*, *>
        val findings = session["findings"] as List<*>
        val controlFinding =
            findings
                .filterIsInstance<Map<*, *>>()
                .single { it["check_id"] == "engine.control_channel" }
        assertEquals("failed", controlFinding["status"])
        assertEquals("ENGINE_UNAVAILABLE", (controlFinding["failure"] as Map<*, *>)["code"])
    }

    @Test
    fun exportDiagnosticsFreezesTheRequestedSessionBeforeDestinationSelection() {
        val firstResult = RecordingResult()
        handler.handle(MethodCall("startDiagnostics", mapOf("mode" to "standard")), firstResult)
        val firstRequestId =
            endpoint.messages.last { it.first == UsqueVpnService.MSG_SNAPSHOT }.second
        controlClient.deliverSnapshotReply(
            firstRequestId,
            null,
            null,
            diagnosticSnapshot(networkGeneration = 1L),
        )
        val firstSession = firstResult.successValue as Map<*, *>
        val firstSessionId = firstSession["session_id"] as String

        val exportResult = RecordingResult()
        handler.handle(
            MethodCall("exportDiagnostics", mapOf("diagnostic_session_id" to firstSessionId)),
            exportResult,
        )
        val timelineRequestId = endpoint.messages.last { it.first == UsqueVpnService.MSG_CONNECTION_TIMELINE }.second

        val secondResult = RecordingResult()
        handler.handle(MethodCall("startDiagnostics", mapOf("mode" to "standard")), secondResult)
        val secondRequestId =
            endpoint.messages.last { it.first == UsqueVpnService.MSG_SNAPSHOT }.second
        controlClient.deliverSnapshotReply(
            secondRequestId,
            null,
            null,
            diagnosticSnapshot(networkGeneration = 2L),
        )

        controlClient.deliverTimelineReply(timelineRequestId, null)
        controlClient.deliverLogsReply(
            endpoint.messages.last { it.first == UsqueVpnService.MSG_LOG_SNAPSHOT }.second,
            null,
        )
        val frozenPayload = requireNotNull(activityCommands.diagnosticsPayload)
        assertEquals(1L, frozenPayload.snapshot["network_generation"])
        assertEquals(firstSessionId, frozenPayload.diagnosticSession?.get("session_id"))
        assertEquals(1, activityCommands.diagnosticsCount)
        assertNull(exportResult.errorCode)
        assertNull(secondResult.errorCode)
        assertTrue(handler.matchesExportCapture(frozenPayload))
        handler.handle(MethodCall("clearAllData", mapOf("confirmed" to true)), RecordingResult())
        assertFalse(handler.matchesExportCapture(frozenPayload))
    }

    @Test
    fun provisionIdentityRequiresTerms() {
        val result = RecordingResult()
        handler.handle(MethodCall("provisionIdentity", mapOf("terms_accepted" to false)), result)
        assertEquals("TERMS_NOT_ACCEPTED", result.errorCode)
    }

    @Test
    fun firstRunZeroTrustProvisioningClaimsTheEmptyDefaultProfile() {
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "provisionIdentity",
                mapOf(
                    "profile_id" to "p1",
                    "method" to "zeroTrust",
                    "team_name" to "example-team",
                    "callback_uri" to
                        "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token=test",
                    "terms_accepted" to true,
                ),
            ),
            result,
        )

        assertNull(result.errorCode)
        assertEquals(1, engineBridge.zeroTrustRegistrationCount)
        val commands = engineBridge.commands.map(::JSONObject)
        val commit = commands.first { it.optString("command") == "commit_identity_replacement" }
        assertEquals("zero_trust", commit.getString("identity_provider"))
        assertEquals("example-team", commit.getString("organization"))
        assertEquals("p1", commit.getJSONObject("profile").getString("id"))
        assertEquals(
            "162.159.197.2",
            commit.getJSONObject("profile").getString("endpoint_v4"),
        )
        assertTrue(
            identityStore
                .get("p1", SecureIdentityStore.Record.WARP_SECRET)!!
                .contentEquals("secret".toByteArray()),
        )
    }

    @Test
    fun firstRunZeroTrustProvisioningRejectsPartialOrPendingIdentityState() {
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.LICENSE,
            "orphaned-license".toByteArray(),
        )
        val partial = RecordingResult()
        handler.handle(
            MethodCall(
                "provisionIdentity",
                mapOf(
                    "profile_id" to "p1",
                    "method" to "zeroTrust",
                    "team_name" to "example-team",
                    "callback_uri" to
                        "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token=test",
                    "terms_accepted" to true,
                ),
            ),
            partial,
        )
        assertEquals("IDENTITY_PROVIDER_CHANGE_UNSUPPORTED", partial.errorCode)
        assertEquals(0, engineBridge.zeroTrustRegistrationCount)

        identityStore.delete("p1", SecureIdentityStore.Record.LICENSE)
        engineBridge.profileCatalogJson =
            """{"profiles":[{"id":"p1"}],"pending_identity_replacements":["p1"]}"""
        val pending = RecordingResult()
        handler.handle(
            MethodCall(
                "provisionIdentity",
                mapOf(
                    "profile_id" to "p1",
                    "method" to "zeroTrust",
                    "team_name" to "example-team",
                    "callback_uri" to
                        "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token=test",
                    "terms_accepted" to true,
                ),
            ),
            pending,
        )
        assertEquals("IDENTITY_PROVIDER_CHANGE_UNSUPPORTED", pending.errorCode)
        assertEquals(0, engineBridge.zeroTrustRegistrationCount)
    }

    @Test
    fun zeroTrustRepairRestoresTheOldSecretWhenMetadataStorageFails() {
        val oldSecret = "old-secret".toByteArray()
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.WARP_SECRET,
            oldSecret,
        )
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.IDENTITY_METADATA,
            """{"version":1,"provider":"zero_trust","organization":"example-team"}"""
                .toByteArray(),
        )
        identityStore.failOnPut = SecureIdentityStore.Record.IDENTITY_METADATA

        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "provisionIdentity",
                mapOf(
                    "profile_id" to "p1",
                    "method" to "zeroTrust",
                    "team_name" to "example-team",
                    "callback_uri" to
                        "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token=test",
                    "terms_accepted" to true,
                ),
            ),
            result,
        )

        assertEquals("ZERO_TRUST_LOCAL_COMMIT_FAILED", result.errorCode)
        assertTrue(
            identityStore
                .get("p1", SecureIdentityStore.Record.WARP_SECRET)!!
                .contentEquals(oldSecret),
        )
    }

    /** What the native import returns for a file; the Rust side validates, Kotlin commits. */
    private fun importedEnvelope(
        provider: String = "consumer",
        organization: String? = null,
        ipv4: String? = null,
        ipv6: String? = null,
        entitlement: String? = null,
    ): ByteArray {
        val metadata = JSONObject().put("version", 1).put("provider", provider)
        organization?.let { metadata.put("organization", it) }
        entitlement?.let { metadata.put("entitlement", it) }
        val envelope =
            JSONObject()
                .put("warp_secret", "imported-secret")
                .put("identity_metadata", metadata.toString())
                .put("provider", provider)
        organization?.let { envelope.put("organization", it) }
        ipv4?.let { envelope.put("endpoint_v4", it) }
        ipv6?.let { envelope.put("endpoint_v6", it) }
        entitlement?.let { envelope.put("entitlement", it) }
        return envelope.toString().toByteArray()
    }

    private fun storedSecret(profileId: String): String? =
        identityStore.get(profileId, SecureIdentityStore.Record.WARP_SECRET)?.toString(Charsets.UTF_8)

    private fun commandsNamed(name: String): List<JSONObject> =
        engineBridge.commands.map(::JSONObject).filter { it.optString("command") == name }

    private fun firstRunImport(
        profileId: String,
        configuration: ByteArray,
        extra: Map<String, Any?> = emptyMap(),
    ): RecordingResult {
        engineBridge.profileCatalogJson = """{"active_profile_id":"$profileId","profiles":[{"id":"$profileId"}]}"""
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "initializeIdentity",
                mapOf(
                    "operation_id" to "00000000-0000-4000-8000-000000000001",
                    "profile_id" to profileId,
                    "method" to "importConfig",
                    "configuration" to configuration,
                    "terms_accepted" to true,
                ) + extra,
            ),
            result,
        )
        return result
    }

    @Test
    fun firstRunConsumerImportJournalsRegisterAndCommitsTheFilesPairWithoutRegistering() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        engineBridge.importEnvelope =
            importedEnvelope(ipv4 = "198.51.100.7", ipv6 = "2001:db8::7", entitlement = "free")
        val file = "config-bytes".toByteArray()

        val result = firstRunImport(profileId, file)

        assertNull(result.errorCode)
        assertEquals("completed", (result.successValue as Map<*, *>)["phase"])
        // An import reads credentials the user already holds: nothing is registered or unbound.
        assertEquals(0, engineBridge.consumerRegistrationCount)
        assertEquals(0, engineBridge.licensedRegistrationCount)
        assertEquals(0, engineBridge.zeroTrustRegistrationCount)
        assertEquals(0, engineBridge.unbindCount)
        val begin = commandsNamed("begin_initial_identity").single()
        assertEquals("register", begin.getString("method"))
        assertEquals("", begin.optString("organization"))
        val finish = commandsNamed("finish_initial_identity").single { it.optString("phase") == "completed" }
        assertEquals("198.51.100.7", finish.getString("consumer_endpoint_ipv4"))
        assertEquals("2001:db8::7", finish.getString("consumer_endpoint_ipv6"))
        assertEquals("free", finish.getString("entitlement"))
        assertFalse(finish.has("endpoint_ipv4"))
        assertEquals("imported-secret", storedSecret(profileId))
        val metadata = JSONObject(String(identityStore.get(profileId, SecureIdentityStore.Record.IDENTITY_METADATA)!!))
        assertEquals("consumer", metadata.getString("provider"))
        assertEquals("free", metadata.getString("entitlement"))
        assertNull(identityStore.get(profileId, SecureIdentityStore.Record.LICENSE))
        assertNull(identityStore.get(profileId, SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE))
        // A first run has no account yet, so nothing binds the file's type.
        val call = engineBridge.importCalls.single()
        assertEquals("", call.team)
        assertEquals("", call.boundProvider)
        // The file's bytes never outlive the request.
        assertTrue(file.all { it == 0.toByte() })
    }

    @Test
    fun firstRunConsumerImportWithoutAPairCommitsNoEndpointAtAll() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        engineBridge.importEnvelope = importedEnvelope()

        val result = firstRunImport(profileId, "x".toByteArray())

        assertNull(result.errorCode)
        val finish = commandsNamed("finish_initial_identity").single { it.optString("phase") == "completed" }
        for (key in listOf("consumer_endpoint_ipv4", "consumer_endpoint_ipv6", "endpoint_ipv4", "entitlement")) {
            assertFalse(key, finish.has(key))
        }
    }

    @Test
    fun firstRunConsumerImportWithoutAPairStillCommitsItsVerifiedTier() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        engineBridge.importEnvelope = importedEnvelope(entitlement = "warp_plus")

        assertNull(firstRunImport(profileId, "x".toByteArray()).errorCode)

        val finish = commandsNamed("finish_initial_identity").single { it.optString("phase") == "completed" }
        assertEquals("warp_plus", finish.getString("entitlement"))
        assertFalse(finish.has("consumer_endpoint_ipv4"))
        assertFalse(finish.has("consumer_endpoint_ipv6"))
    }

    @Test
    fun aFirstRunImportFailureIsJournaledAsALocalCommitFailure() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        engineBridge.importEnvelope = importedEnvelope()
        engineBridge.warpSecretValidation = 1

        val result = firstRunImport(profileId, "x".toByteArray())

        assertEquals("IDENTITY_INVALID", (result.successValue as Map<*, *>)["error_code"])
        val failed = commandsNamed("finish_initial_identity").single { it.optString("phase") == "failed" }
        // Nothing was registered, so the journal never records a registration failure.
        assertEquals("INITIAL_IDENTITY_COMMIT_FAILED", failed.getString("error_code"))
        assertEquals(0, engineBridge.consumerRegistrationCount)
    }

    @Test
    fun firstRunZeroTrustImportJournalsTheFilesOrganizationAndCommitsItsOwnPair() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        // Outside every Cloudflare range: an import never checks organization ranges.
        engineBridge.importEnvelope =
            importedEnvelope("zero_trust", "example-team", ipv4 = "192.0.2.10", ipv6 = "2001:db8::10")

        val result = firstRunImport(profileId, "x".toByteArray(), mapOf("team_name" to "Example-Team "))

        assertNull(result.errorCode)
        assertEquals("completed", (result.successValue as Map<*, *>)["phase"])
        assertEquals(0, engineBridge.zeroTrustRegistrationCount)
        val begin = commandsNamed("begin_initial_identity").single()
        assertEquals("zeroTrust", begin.getString("method"))
        assertEquals("example-team", begin.getString("organization"))
        val finish = commandsNamed("finish_initial_identity").single { it.optString("phase") == "completed" }
        assertEquals("192.0.2.10", finish.getString("endpoint_ipv4"))
        assertEquals("2001:db8::10", finish.getString("endpoint_ipv6"))
        assertFalse(finish.has("consumer_endpoint_ipv4"))
        // The organization the user typed is passed on normalized, for the native parser to reconcile.
        assertEquals("example-team", engineBridge.importCalls.single().team)
        assertEquals(
            "zero_trust",
            JSONObject(String(identityStore.get(profileId, SecureIdentityStore.Record.IDENTITY_METADATA)!!))
                .getString("provider"),
        )
    }

    @Test
    fun aRejectedFileNeverReservesAJournalOrStoresAnything() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        for ((message, code) in listOf(
            "IMPORT_CONFIG_INVALID" to "IMPORT_CONFIG_INVALID",
            "IMPORT_CONFIG_TOO_LARGE" to "IMPORT_CONFIG_TOO_LARGE",
            "IMPORT_ZERO_TRUST_TEAM_REQUIRED" to "IMPORT_ZERO_TRUST_TEAM_REQUIRED",
            "IMPORT_ZERO_TRUST_ENDPOINT_REQUIRED" to "IMPORT_ZERO_TRUST_ENDPOINT_REQUIRED",
            "IMPORT_CREDENTIALS_REJECTED" to "IMPORT_CREDENTIALS_REJECTED",
            "ZERO_TRUST_TEAM_INVALID" to "ZERO_TRUST_TEAM_INVALID",
            // Anything else the native side says, or a missing library, is only "unavailable".
            "private-key-material-leak" to "IMPORT_UNAVAILABLE",
        )) {
            engineBridge.commands.clear()
            engineBridge.importFailure = IOException(message)
            val result = firstRunImport(profileId, "x".toByteArray())

            assertEquals(code, result.errorCode)
            assertFalse(result.errorMessage.orEmpty().contains("private-key"))
            assertTrue(engineBridge.commands.none { it.contains("begin_initial_identity") })
            assertEquals(0, identityStore.putCount)
            assertEquals(0, engineBridge.unbindCount)
        }
        engineBridge.importFailure = null
        engineBridge.importEnvelope = null
        assertEquals("IMPORT_UNAVAILABLE", firstRunImport(profileId, "x".toByteArray()).errorCode)
        assertEquals(0, identityStore.putCount)
    }

    @Test
    fun importRequestsAreValidatedBeforeTheNativeParserSeesAFile() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        engineBridge.importEnvelope = importedEnvelope()
        val stray = "x".toByteArray()
        val strayResult = RecordingResult()
        handler.handle(
            MethodCall(
                "initializeIdentity",
                mapOf(
                    "operation_id" to "00000000-0000-4000-8000-000000000001",
                    "profile_id" to profileId,
                    "method" to "register",
                    "configuration" to stray,
                    "terms_accepted" to true,
                ),
            ),
            strayResult,
        )
        // A file only ever travels with an import, and is wiped when refused.
        assertEquals("INVALID_ARGUMENT", strayResult.errorCode)
        assertTrue(stray.all { it == 0.toByte() })

        val missing = RecordingResult()
        handler.handle(
            MethodCall(
                "initializeIdentity",
                mapOf(
                    "operation_id" to "00000000-0000-4000-8000-000000000001",
                    "profile_id" to profileId,
                    "method" to "importConfig",
                    "terms_accepted" to true,
                ),
            ),
            missing,
        )
        assertEquals("INVALID_ARGUMENT", missing.errorCode)

        assertEquals("IMPORT_FILE_REQUIRED", firstRunImport(profileId, ByteArray(0)).errorCode)
        // A resume carries no file.
        assertEquals(
            "INVALID_ARGUMENT",
            firstRunImport(profileId, "x".toByteArray(), mapOf("resume_only" to true)).errorCode,
        )
        assertTrue(engineBridge.importCalls.isEmpty())
        assertTrue(engineBridge.commands.none { it.contains("begin_initial_identity") })
    }

    @Test
    fun aFirstRunImportThatCannotBeStoredRestoresNothingRemoteAndFailsLocally() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        engineBridge.importEnvelope = importedEnvelope("zero_trust", "example-team", "192.0.2.10", "2001:db8::10")
        identityStore.failOnPut = SecureIdentityStore.Record.IDENTITY_METADATA

        val result = firstRunImport(profileId, "x".toByteArray())

        // A local failure after an import is never reported as a remote registration problem.
        assertEquals("failed", (result.successValue as Map<*, *>)["phase"])
        assertEquals("INITIAL_IDENTITY_COMMIT_FAILED", (result.successValue as Map<*, *>)["error_code"])
        assertNull(identityStore.get(profileId, SecureIdentityStore.Record.WARP_SECRET))
        assertNull(identityStore.get(profileId, SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE))
        assertEquals(0, engineBridge.unbindCount)
        assertEquals(0, engineBridge.zeroTrustRegistrationCount)
    }

    @Test
    fun anInterruptedConsumerImportIsRecoveredWithItsPairAndTierAndNeverRegistersAgain() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        val request =
            InitialIdentityCoordinator.Request(
                "00000000-0000-4000-8000-000000000001",
                profileId,
                "register",
                null,
            )
        engineBridge.profileCatalogJson = """{"active_profile_id":"$profileId","profiles":[{"id":"$profileId"}]}"""
        engineBridge.applyProfileCommand("unused", request.json("begin_initial_identity").toString())
        val candidate =
            InitialIdentityCandidate(
                request,
                "imported-secret".toByteArray(),
                """{"version":1,"provider":"consumer","entitlement":"warp_plus"}""".toByteArray(),
                null,
                JSONObject().put("consumer_endpoint_ipv4", "198.51.100.7"),
            )
        val encoded = candidate.encode()
        identityStore.put(profileId, SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE, encoded)
        encoded.fill(0)
        candidate.close()
        engineBridge.commands.clear()

        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "initializeIdentity",
                mapOf(
                    "operation_id" to request.operationId,
                    "profile_id" to profileId,
                    "method" to "register",
                    "terms_accepted" to true,
                    "resume_only" to true,
                ),
            ),
            result,
        )

        assertEquals("completed", (result.successValue as Map<*, *>)["phase"])
        assertEquals(0, engineBridge.consumerRegistrationCount)
        assertEquals(0, engineBridge.importCalls.size)
        val finish = commandsNamed("finish_initial_identity").single { it.optString("phase") == "completed" }
        assertEquals("198.51.100.7", finish.getString("consumer_endpoint_ipv4"))
        assertFalse(finish.has("consumer_endpoint_ipv6"))
        assertEquals("warp_plus", finish.getString("entitlement"))
        assertNull(identityStore.get(profileId, SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE))
    }

    @Test
    fun anInterruptedConsumerImportWithoutAPairIsRecoveredWithItsTier() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        val request =
            InitialIdentityCoordinator.Request(
                "00000000-0000-4000-8000-000000000001",
                profileId,
                "register",
                null,
            )
        engineBridge.profileCatalogJson = """{"active_profile_id":"$profileId","profiles":[{"id":"$profileId"}]}"""
        engineBridge.applyProfileCommand("unused", request.json("begin_initial_identity").toString())
        val candidate =
            InitialIdentityCandidate(
                request,
                "imported-secret".toByteArray(),
                """{"version":1,"provider":"consumer","entitlement":"warp_plus"}""".toByteArray(),
                null,
                JSONObject(),
            )
        val encoded = candidate.encode()
        identityStore.put(profileId, SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE, encoded)
        encoded.fill(0)
        candidate.close()
        engineBridge.commands.clear()

        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "initializeIdentity",
                mapOf(
                    "operation_id" to request.operationId,
                    "profile_id" to profileId,
                    "method" to "register",
                    "terms_accepted" to true,
                    "resume_only" to true,
                ),
            ),
            result,
        )

        assertEquals("completed", (result.successValue as Map<*, *>)["phase"])
        val finish = commandsNamed("finish_initial_identity").single { it.optString("phase") == "completed" }
        assertEquals("warp_plus", finish.getString("entitlement"))
        assertFalse(finish.has("consumer_endpoint_ipv4"))
    }

    private fun provisionImport(
        file: ByteArray,
        profileId: String = "p1",
        extra: Map<String, Any?> = emptyMap(),
    ): RecordingResult {
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "provisionIdentity",
                mapOf(
                    "profile_id" to profileId,
                    "method" to "importConfig",
                    "configuration" to file,
                    "terms_accepted" to true,
                ) + extra,
            ),
            result,
        )
        return result
    }

    @Test
    fun aConsumerImportRepairsAMissingIdentityThroughTheJournaledReplacement() {
        engineBridge.importEnvelope =
            importedEnvelope(ipv4 = "198.51.100.7", ipv6 = "2001:db8::7", entitlement = "warp_plus")
        // A stale license record must not survive: the file never carries one.
        identityStore.put("p1", SecureIdentityStore.Record.LICENSE, "orphaned-license".toByteArray())
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1","identity_provider":"consumer"}]}"""
        val file = "x".toByteArray()

        val result = provisionImport(file)

        assertNull(result.errorCode)
        val names = engineBridge.commands.map { JSONObject(it).optString("command") }
        assertEquals(
            listOf("begin_identity_replacement", "arm_identity_replacement", "commit_identity_replacement"),
            names.filter { it.endsWith("identity_replacement") },
        )
        val commit = commandsNamed("commit_identity_replacement").single()
        assertEquals("consumer", commit.getString("identity_provider"))
        assertFalse(commit.has("organization"))
        assertEquals("198.51.100.7", commit.getString("consumer_endpoint_ipv4"))
        assertEquals("2001:db8::7", commit.getString("consumer_endpoint_ipv6"))
        assertEquals("warp_plus", commit.getString("entitlement"))
        assertEquals("p1", commit.getJSONObject("profile").getString("id"))
        assertEquals("imported-secret", storedSecret("p1"))
        assertNull(identityStore.get("p1", SecureIdentityStore.Record.LICENSE))
        assertNull(identityStore.get("p1", SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY))
        assertEquals(0, engineBridge.unbindCount)
        assertEquals(0, engineBridge.consumerRegistrationCount)
        // The account's binding is what the native parser reconciles the file with.
        assertEquals("consumer", engineBridge.importCalls.single().boundProvider)
        assertTrue(file.all { it == 0.toByte() })
    }

    @Test
    fun aConsumerImportWithoutAPairStillRecordsTheVerifiedTierInTheCommit() {
        engineBridge.importEnvelope = importedEnvelope(entitlement = "free")

        assertNull(provisionImport("x".toByteArray()).errorCode)

        val commit = commandsNamed("commit_identity_replacement").single()
        assertEquals("free", commit.getString("entitlement"))
        assertFalse(commit.has("consumer_endpoint_ipv4"))
        assertFalse(commit.has("consumer_endpoint_ipv6"))
    }

    @Test
    fun aZeroTrustImportRepairsABoundOrganizationAccountWithTheFilesOwnPair() {
        engineBridge.importEnvelope =
            importedEnvelope("zero_trust", "example-team", ipv4 = "192.0.2.10", ipv6 = "2001:db8::10")
        engineBridge.profileCatalogJson =
            """
            {"profiles":[{"id":"p1","endpoint_v4":"162.159.198.2","endpoint_v6":"2606:4700:103::2",
            "identity_provider":"zero_trust","identity_organization":"example-team"}]}
            """.trimIndent()

        val result = provisionImport("x".toByteArray())

        assertNull(result.errorCode)
        val call = engineBridge.importCalls.single()
        assertEquals("zeroTrust", call.boundProvider)
        assertEquals("example-team", call.boundOrganization)
        val commit = commandsNamed("commit_identity_replacement").single()
        assertEquals("zero_trust", commit.getString("identity_provider"))
        assertEquals("example-team", commit.getString("organization"))
        assertEquals("192.0.2.10", commit.getJSONObject("profile").getString("endpoint_v4"))
        assertEquals("2001:db8::10", commit.getJSONObject("profile").getString("endpoint_v6"))
        assertFalse(commit.has("consumer_endpoint_ipv4"))
        assertEquals(0, engineBridge.zeroTrustRegistrationCount)
    }

    @Test
    fun anImportNeverReplacesAWorkingIdentity() {
        engineBridge.importEnvelope = importedEnvelope()
        identityStore.put("p1", SecureIdentityStore.Record.WARP_SECRET, "working-secret".toByteArray())
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.IDENTITY_METADATA,
            """{"version":1,"provider":"consumer"}""".toByteArray(),
        )
        val file = "x".toByteArray()

        val result = provisionImport(file)

        assertEquals("IMPORT_IDENTITY_EXISTS", result.errorCode)
        assertTrue(engineBridge.importCalls.isEmpty())
        assertTrue(engineBridge.commands.none { it.contains("replacement") })
        assertEquals("working-secret", storedSecret("p1"))
        assertTrue(file.all { it == 0.toByte() })
    }

    @Test
    fun anImportCannotChangeWhatKindOfAccountAProfileIs() {
        // The native parser reconciles the file with the binding; a bridge that
        // disagrees with the account still cannot flip it.
        engineBridge.importEnvelope =
            importedEnvelope("zero_trust", "example-team", ipv4 = "192.0.2.10", ipv6 = "2001:db8::10")
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1","identity_provider":"consumer"}]}"""
        val zeroTrustOnConsumer = provisionImport("x".toByteArray())
        assertEquals("IDENTITY_PROVIDER_CHANGE_UNSUPPORTED", zeroTrustOnConsumer.errorCode)

        engineBridge.importEnvelope = importedEnvelope()
        engineBridge.profileCatalogJson =
            """{"profiles":[{"id":"p1","identity_provider":"zero_trust","identity_organization":"example-team"}]}"""
        val consumerOnZeroTrust = provisionImport("x".toByteArray())
        assertEquals("IDENTITY_PROVIDER_CHANGE_UNSUPPORTED", consumerOnZeroTrust.errorCode)

        engineBridge.importEnvelope =
            importedEnvelope("zero_trust", "other-team", ipv4 = "192.0.2.10", ipv6 = "2001:db8::10")
        val otherOrganization = provisionImport("x".toByteArray())
        assertEquals("IDENTITY_PROVIDER_CHANGE_UNSUPPORTED", otherOrganization.errorCode)

        assertTrue(engineBridge.commands.none { it.contains("replacement") })
        assertNull(identityStore.get("p1", SecureIdentityStore.Record.WARP_SECRET))
    }

    @Test
    fun aFailedImportCommitRestoresTheOldRecordsAndReleasesTheJournalWithoutUnbinding() {
        engineBridge.importEnvelope = importedEnvelope(ipv4 = "198.51.100.7", ipv6 = "2001:db8::7")
        // Repairable: bound, with an identity but no readable metadata.
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1","identity_provider":"consumer"}]}"""
        identityStore.put("p1", SecureIdentityStore.Record.WARP_SECRET, "old-secret".toByteArray())
        identityStore.failOnPut = SecureIdentityStore.Record.IDENTITY_METADATA

        val result = provisionImport("x".toByteArray())

        assertEquals("PROFILE_STORE_FAILED", result.errorCode)
        assertEquals("old-secret", storedSecret("p1"))
        assertTrue(commandsNamed("commit_identity_replacement").isEmpty())
        assertEquals(1, commandsNamed("complete_identity_replacements").size)
        assertNull(identityStore.get("p1", SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY))
        assertEquals(0, engineBridge.unbindCount)
    }

    @Test
    fun aRejectedFileNeverTouchesAnAccountBeingRepaired() {
        engineBridge.importFailure = IOException("IMPORT_CREDENTIALS_REJECTED")

        val result = provisionImport("x".toByteArray())

        assertEquals("IMPORT_CREDENTIALS_REJECTED", result.errorCode)
        assertTrue(engineBridge.commands.none { it.contains("replacement") })
        assertEquals(0, identityStore.putCount)
        assertEquals(0, engineBridge.unbindCount)
    }

    @Test
    fun provisioningRejectsAFileOnNonImportsAndAnImportWithoutOne() {
        val stray = "x".toByteArray()
        val withFile = RecordingResult()
        handler.handle(
            MethodCall(
                "provisionIdentity",
                mapOf("profile_id" to "p1", "method" to "register", "configuration" to stray, "terms_accepted" to true),
            ),
            withFile,
        )
        assertEquals("INVALID_ARGUMENT", withFile.errorCode)
        assertTrue(stray.all { it == 0.toByte() })

        val withoutFile = RecordingResult()
        handler.handle(
            MethodCall(
                "provisionIdentity",
                mapOf("profile_id" to "p1", "method" to "importConfig", "terms_accepted" to true),
            ),
            withoutFile,
        )
        assertEquals("INVALID_ARGUMENT", withoutFile.errorCode)
        assertEquals("IMPORT_FILE_REQUIRED", provisionImport(ByteArray(0)).errorCode)
        assertTrue(engineBridge.importCalls.isEmpty())
    }

    @Test
    fun recheckFailedDeleteDoesNotRetireCreation() {
        engineBridge.importEnvelope = importedEnvelope(ipv4 = "198.51.100.7", ipv6 = "2001:db8::7")
        identityStore.failOnPut = SecureIdentityStore.Record.IDENTITY_METADATA
        identityStore.recheckRejectDelete = true
        val result = createImport("x".toByteArray())
        assertEquals("PROFILE_STORE_FAILED", result.errorCode)
        assertTrue(identityStore.get("p-new", SecureIdentityStore.Record.WARP_SECRET) != null)
        assertEquals(0, commandsNamed("complete_identity_creations").size)
    }

    @Test
    fun recheckVisibleProfileMustKeepCredentialsAfterBridgeFailure() {
        engineBridge.importEnvelope = importedEnvelope(ipv4 = "198.51.100.7", ipv6 = "2001:db8::7")
        engineBridge.recheckCommittedException = true
        val result = createImport("x".toByteArray())
        assertEquals("PROFILE_STORE_FAILED", result.errorCode)
        assertTrue(engineBridge.profileCatalogJson.contains("p-new"))
        assertTrue(
            "visible account lost its new credential",
            identityStore.get("p-new", SecureIdentityStore.Record.WARP_SECRET) != null,
        )
    }

    @Test
    fun lostCreationReplyAndUnavailableCatalogKeepCredentialsAndJournal() {
        engineBridge.importEnvelope = importedEnvelope(ipv4 = "198.51.100.7", ipv6 = "2001:db8::7")
        engineBridge.loseCommitAndCatalog = true
        assertEquals("PROFILE_STORE_FAILED", createImport("x".toByteArray()).errorCode)
        assertEquals("imported-secret", storedSecret("p-new"))
        assertTrue(commandsNamed("complete_identity_creations").isEmpty())
        assertEquals(0, engineBridge.unbindCount)
    }

    @Test
    fun visibleReplacementAfterLostReplyNeverRestoresThePreviousSecret() {
        engineBridge.importEnvelope = importedEnvelope(ipv4 = "198.51.100.7", ipv6 = "2001:db8::7")
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1","identity_provider":"consumer"}]}"""
        identityStore.put("p1", SecureIdentityStore.Record.WARP_SECRET, "old-secret".toByteArray())
        engineBridge.recheckCommittedException = true
        assertEquals("PROFILE_STORE_FAILED", provisionImport("x".toByteArray()).errorCode)
        assertEquals("imported-secret", storedSecret("p1"))
        assertTrue(commandsNamed("complete_identity_replacements").isEmpty())
        assertEquals(0, engineBridge.unbindCount)
    }

    private fun licensedChange(action: String): RecordingResult {
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                action,
                mapOf(
                    "profile_id" to "p1",
                    "profile" to mapOf("id" to "p-new", "name" to "Work"),
                    "method" to "registerWithLicense",
                    "license_key" to "test-key",
                    "terms_accepted" to true,
                ),
            ),
            result,
        )
        return result
    }

    private fun existingLicensedDevice() {
        identityStore.put("p1", SecureIdentityStore.Record.WARP_SECRET, "old-device".toByteArray())
        identityStore.put("p1", SecureIdentityStore.Record.LICENSE, "old-license".toByteArray())
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.IDENTITY_METADATA,
            """{"version":1,"provider":"consumer","entitlement":"warp_plus"}""".toByteArray(),
        )
    }

    @Test
    fun failedLicensedWritesReleaseOnlyTheNewDeviceAndReportStorageFailure() {
        for (action in listOf("createProfileWithIdentity", "provisionIdentity", "updateLicenseKey")) {
            val writes =
                listOf(
                    SecureIdentityStore.Record.WARP_SECRET,
                    SecureIdentityStore.Record.IDENTITY_METADATA,
                    SecureIdentityStore.Record.LICENSE,
                    SecureIdentityStore.Record.PENDING_LICENSE_REGISTRATION,
                )
            for (record in writes) {
                setUp()
                val creating = action == "createProfileWithIdentity"
                if (!creating) existingLicensedDevice()
                identityStore.failOnPut = record
                val failure = licensedChange(action)
                assertEquals("$action / $record", "PROFILE_STORE_FAILED", failure.errorCode)
                assertEquals(1, engineBridge.licensedRegistrationCount)
                assertEquals(1, engineBridge.unbindCount)
                assertTrue(engineBridge.lastUnbound!!.contentEquals(byteArrayOf(4, 5, 6)))
                if (creating) {
                    assertNull(storedSecret("p-new"))
                    assertEquals(1, commandsNamed("complete_identity_creations").size)
                } else {
                    assertEquals("old-device", storedSecret("p1"))
                    assertEquals(1, commandsNamed("complete_identity_replacements").size)
                    assertNull(identityStore.get("p1", SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY))
                }
                assertTrue(engineBridge.commands.none { it.contains("test-key") })
            }
        }
    }

    @Test
    fun abortedLicensedCreationCanRetryWhenNoLiveSecretWasWritten() {
        identityStore.failOnPut = SecureIdentityStore.Record.WARP_SECRET
        engineBridge.unbindResult = false
        assertEquals("INITIAL_IDENTITY_CLEANUP_REQUIRED", licensedChange("createProfileWithIdentity").errorCode)
        assertNull(storedSecret("p-new"))
        val key = SecureIdentityStore.Record.PENDING_LICENSE_REGISTRATION
        assertTrue(identityStore.get("p-new", key)!!.contentEquals(byteArrayOf(4, 5, 6)))
        assertTrue(commandsNamed("complete_identity_creations").isEmpty())

        // A duplicate create cannot overwrite the only remaining cleanup record.
        assertEquals("PROFILE_STORE_FAILED", licensedChange("createProfileWithIdentity").errorCode)
        assertEquals(1, engineBridge.licensedRegistrationCount)
        engineBridge.unbindResult = true
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1"}],"pending_identity_creations":["p-new"]}"""
        handler.handle(MethodCall("listGeoRules", null), RecordingResult())
        assertEquals(2, engineBridge.unbindCount)
        assertNull(identityStore.get("p-new", key))
        assertEquals(1, commandsNamed("complete_identity_creations").size)
    }

    @Test
    fun failedRegistrationStagingAndOfflineCleanupUseTheDeferredCredential() {
        existingLicensedDevice()
        identityStore.failOnPut = SecureIdentityStore.Record.PENDING_LICENSE_REGISTRATION
        engineBridge.unbindResult = false
        assertEquals("INITIAL_IDENTITY_CLEANUP_REQUIRED", licensedChange("updateLicenseKey").errorCode)
        val key = SecureIdentityStore.Record.PENDING_CLEANUP_SECRET
        assertTrue(identityStore.get("p1", key)!!.contentEquals(byteArrayOf(4, 5, 6)))
        assertTrue(commandsNamed("complete_identity_replacements").isEmpty())

        engineBridge.profileCatalogJson =
            """{"profiles":[{"id":"p1"}],"pending_identity_replacements":["p1"],"armed_identity_replacements":["p1"]}"""
        identityStore.failOnPut = null
        engineBridge.unbindResult = true
        handler.handle(MethodCall("listGeoRules", null), RecordingResult())
        assertNull(identityStore.get("p1", key))
        assertEquals("old-device", storedSecret("p1"))
        assertTrue(engineBridge.lastUnbound!!.contentEquals(byteArrayOf(4, 5, 6)))
        assertEquals(1, commandsNamed("complete_identity_replacements").size)
    }

    @Test
    fun failedProvisioningReleasesItsReceiptBeforeAnotherRegistration() {
        identityStore.failOnPut = SecureIdentityStore.Record.LICENSE
        repeat(2) {
            assertEquals("PROFILE_STORE_FAILED", licensedChange("provisionIdentity").errorCode)
            assertNull(identityStore.get("p1", SecureIdentityStore.Record.RELEASE_ACK))
        }
        assertEquals(2, engineBridge.unbindCount)
        assertEquals(2, commandsNamed("complete_identity_replacements").size)
    }

    @Test
    fun failedLicenseSwapWithOfflineCleanupRetainsRollbackAndOnlyReleasesCandidateOnRecovery() {
        existingLicensedDevice()
        identityStore.failOnPut = SecureIdentityStore.Record.LICENSE
        engineBridge.unbindResult = false
        assertEquals("INITIAL_IDENTITY_CLEANUP_REQUIRED", licensedChange("updateLicenseKey").errorCode)
        assertEquals("old-device", storedSecret("p1"))
        assertTrue(commandsNamed("complete_identity_replacements").isEmpty())
        val key = SecureIdentityStore.Record.PENDING_LICENSE_REGISTRATION
        assertTrue(identityStore.get("p1", key)!!.contentEquals(byteArrayOf(4, 5, 6)))
        engineBridge.profileCatalogJson =
            """{"profiles":[{"id":"p1"}],"pending_identity_replacements":["p1"],"armed_identity_replacements":["p1"]}"""
        identityStore.failOnPut = null
        engineBridge.unbindResult = true
        handler.handle(MethodCall("listGeoRules", null), RecordingResult())
        assertNull(identityStore.get("p1", key))
        assertEquals("old-device", storedSecret("p1"))
        assertEquals(2, engineBridge.unbindCount)
        assertTrue(engineBridge.lastUnbound!!.contentEquals(byteArrayOf(4, 5, 6)))
        assertEquals(1, commandsNamed("complete_identity_replacements").size)
    }

    @Test
    fun lostLicensedCreationReplyDoesNotRevokeVisibleOrUncertainDevice() {
        for (visible in listOf(true, false)) {
            setUp()
            engineBridge.recheckCommittedException = visible
            engineBridge.loseCommitAndCatalog = !visible
            assertEquals("PROFILE_STORE_FAILED", licensedChange("createProfileWithIdentity").errorCode)
            assertEquals(0, engineBridge.unbindCount)
            assertTrue(commandsNamed("complete_identity_creations").isEmpty())
            assertTrue(identityStore.get("p-new", SecureIdentityStore.Record.WARP_SECRET) != null)
            assertEquals(
                !visible,
                identityStore.get("p-new", SecureIdentityStore.Record.PENDING_LICENSE_REGISTRATION) != null,
            )
        }
    }

    @Test
    fun licenseSwapNeverUnbindsAnImportedDeviceWithoutLocalLicense() {
        identityStore.put("p1", SecureIdentityStore.Record.WARP_SECRET, "imported".toByteArray())
        assertNull(licensedChange("updateLicenseKey").errorCode)
        assertEquals(0, engineBridge.unbindCount)
        assertEquals(1, commandsNamed("commit_identity_replacement").size)
    }

    @Test
    fun rejectedLicenseAndNetworkErrorsDoNotRevokeTheExistingDevice() {
        existingLicensedDevice()
        engineBridge.consumerLicenseFailure = IOException("USQUE_CONSUMER_INVALID_LICENSE_KEY")
        assertEquals("INVALID_LICENSE_KEY", licensedChange("updateLicenseKey").errorCode)
        engineBridge.consumerLicenseFailure = IOException("USQUE_CONSUMER_NETWORK")
        assertEquals("REGISTRATION_FAILED", licensedChange("updateLicenseKey").errorCode)
        assertEquals("old-device", storedSecret("p1"))
        assertEquals(0, engineBridge.unbindCount)
    }

    @Test
    fun offlineCatalogDefersOnlyUnreleasedDevicesAndRetriesOnRefresh() {
        existingLicensedDevice()
        engineBridge.profileCatalogJson =
            """{"profiles":[{"id":"other"}],"pending_identity_deletions":["p1","local-only"]}"""
        engineBridge.unbindFailure = IOException("native release failed")
        assertEquals("other", catalogIdentityStatuses().single()["profile_id"])
        assertEquals("old-device", storedSecret("p1"))
        val first = commandsNamed("complete_identity_deletions").single().getJSONArray("profile_ids")
        assertEquals(1, first.length())
        assertEquals("local-only", first.getString(0))

        engineBridge.profileCatalogJson = """{"profiles":[{"id":"other"}],"pending_identity_deletions":["p1"]}"""
        engineBridge.unbindFailure = null
        assertEquals("other", catalogIdentityStatuses().single()["profile_id"])
        assertNull(storedSecret("p1"))
        assertEquals(2, engineBridge.unbindCount)
        assertEquals(2, commandsNamed("complete_identity_deletions").size)
    }

    @Test
    fun offlineCatalogPublishesOnlyTheRestoredDeviceWhileRetainingTheArmedJournal() {
        existingLicensedDevice()
        identityStore.failOnPut = SecureIdentityStore.Record.LICENSE
        engineBridge.unbindFailure = IOException("native release failed")
        val failed = licensedChange("updateLicenseKey")
        assertEquals("INITIAL_IDENTITY_CLEANUP_REQUIRED", failed.errorCode)
        assertFalse(failed.errorMessage.orEmpty().contains("native release failed"))
        identityStore.failOnPut = null
        engineBridge.profileCatalogJson =
            """{"profiles":[{"id":"p1"}],"pending_identity_replacements":["p1"],"armed_identity_replacements":["p1"]}"""
        val status = catalogIdentityStatuses().single()
        assertEquals("old-device", storedSecret("p1"))
        assertEquals("ready", status["state"])
        assertEquals(true, status["cleanup_pending"])
        assertTrue(commandsNamed("complete_identity_replacements").isEmpty())
        assertTrue(identityStore.get("p1", SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY) != null)

        engineBridge.unbindFailure = null
        assertNull(readCatalog().errorCode)
        assertEquals(1, commandsNamed("complete_identity_replacements").size)
        assertNull(identityStore.get("p1", SecureIdentityStore.Record.PENDING_LICENSE_REGISTRATION))
        assertTrue(engineBridge.lastUnbound!!.contentEquals(byteArrayOf(4, 5, 6)))
    }

    @Test
    fun offlineCatalogDoesNotHideUnconfirmedLocalRollbackOrDeletion() {
        engineBridge.profileCatalogJson =
            """{"profiles":[{"id":"p1"}],"pending_identity_replacements":["p1"],"armed_identity_replacements":["p1"]}"""
        engineBridge.unbindFailure = IOException("native release failed")
        assertEquals("PROFILE_STORE_FAILED", readCatalog().errorCode)
        assertTrue(commandsNamed("complete_identity_replacements").isEmpty())

        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1"}],"pending_identity_creations":["p2"]}"""
        identityStore.recheckRejectDelete = true
        assertEquals("PROFILE_STORE_FAILED", readCatalog().errorCode)
        assertTrue(commandsNamed("complete_identity_creations").isEmpty())
        assertEquals(0, engineBridge.unbindCount)
    }

    @Test
    fun offlineCreationRecoveryDoesNotBlockCatalogButBlocksDeleteAndClear() {
        existingLicensedDevice()
        val key = SecureIdentityStore.Record.PENDING_LICENSE_REGISTRATION
        identityStore.put("aborted", key, "candidate".toByteArray())
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1"}],"pending_identity_creations":["aborted"]}"""
        engineBridge.unbindFailure = IOException("native release failed")
        assertEquals("p1", catalogIdentityStatuses().single()["profile_id"])
        assertTrue(commandsNamed("complete_identity_creations").isEmpty())
        assertTrue(identityStore.get("aborted", key) != null)

        engineBridge.profileCatalogJson = """{"profiles":[{"id":"other"}],"pending_identity_deletions":["p1"]}"""
        val deletion = RecordingResult()
        handler.handle(MethodCall("deleteProfile", mapOf("profile_id" to "p1")), deletion)
        assertEquals("PROFILE_STORE_FAILED", deletion.errorCode)
        assertEquals("old-device", storedSecret("p1"))
        assertTrue(commandsNamed("complete_identity_deletions").isEmpty())

        val clear = RecordingResult()
        handler.handle(MethodCall("clearAllData", mapOf("confirmed" to true)), clear)
        controlClient.deliverSnapshotReply(
            endpoint.messages.last().second,
            null,
            null,
            mapOf("phase" to "disconnected"),
        )
        assertEquals("INITIAL_IDENTITY_CLEANUP_REQUIRED", clear.errorCode)
        assertEquals(0, identityStore.clearAllCount)
        assertEquals("old-device", storedSecret("p1"))
        assertTrue(engineBridge.commands.none { it.contains("clear_all_data") })
    }

    @Test
    fun licensedDeletionRetainsTheDeviceUntilRemoteReleaseSucceeds() {
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"other"}],"pending_identity_deletions":["p1"]}"""
        identityStore.put("p1", SecureIdentityStore.Record.WARP_SECRET, "device".toByteArray())
        identityStore.put("p1", SecureIdentityStore.Record.LICENSE, "license".toByteArray())
        engineBridge.unbindResult = false
        val failed = RecordingResult()
        handler.handle(MethodCall("listGeoRules", null), failed)
        assertEquals("PROFILE_STORE_FAILED", failed.errorCode)
        assertEquals(1, engineBridge.unbindCount)
        assertEquals("device", storedSecret("p1"))
        assertTrue(commandsNamed("complete_identity_deletions").isEmpty())

        engineBridge.unbindResult = true
        handler.handle(MethodCall("listGeoRules", null), RecordingResult())
        assertEquals(2, engineBridge.unbindCount)
        assertEquals(1, commandsNamed("complete_identity_deletions").size)
        assertNull(storedSecret("p1"))
    }

    @Test
    fun pendingReleaseRetriesOnlyLocalDeletionAfterRemoteSuccess() {
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"other"}],"pending_identity_deletions":["p1"]}"""
        identityStore.put("p1", SecureIdentityStore.Record.PENDING_CLEANUP_SECRET, "old-device".toByteArray())
        identityStore.failCleanupDelete = true
        val failed = RecordingResult()
        handler.handle(MethodCall("listGeoRules", null), failed)
        assertEquals("PROFILE_STORE_FAILED", failed.errorCode)
        assertEquals(1, engineBridge.unbindCount)
        assertTrue(commandsNamed("complete_identity_deletions").isEmpty())

        identityStore.failCleanupDelete = false
        engineBridge.unbindResult = false
        handler.handle(MethodCall("listGeoRules", null), RecordingResult())
        assertEquals(1, engineBridge.unbindCount)
        assertEquals(1, commandsNamed("complete_identity_deletions").size)
        assertNull(identityStore.get("p1", SecureIdentityStore.Record.PENDING_CLEANUP_SECRET))
        assertNull(identityStore.get("p1", SecureIdentityStore.Record.RELEASE_ACK))
    }

    @Test
    fun releaseAcknowledgementDoesNotCoverAnotherDevice() {
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"other"}],"pending_identity_deletions":["p1"]}"""
        identityStore.put("p1", SecureIdentityStore.Record.PENDING_CLEANUP_SECRET, "previous".toByteArray())
        identityStore.failCleanupDelete = true
        handler.handle(MethodCall("listGeoRules", null), RecordingResult())
        assertEquals(1, engineBridge.unbindCount)

        identityStore.failCleanupDelete = false
        identityStore.put("p1", SecureIdentityStore.Record.PENDING_CLEANUP_SECRET, "different".toByteArray())
        handler.handle(MethodCall("listGeoRules", null), RecordingResult())
        assertEquals(2, engineBridge.unbindCount)
        assertEquals(1, commandsNamed("complete_identity_deletions").size)
    }

    @Test
    fun deletionOfAnImportedDeviceDoesNotUnbindIt() {
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"other"}],"pending_identity_deletions":["p1"]}"""
        identityStore.put("p1", SecureIdentityStore.Record.WARP_SECRET, "imported".toByteArray())
        handler.handle(MethodCall("listGeoRules", null), RecordingResult())
        assertEquals(0, engineBridge.unbindCount)
        assertEquals(1, commandsNamed("complete_identity_deletions").size)
        assertNull(storedSecret("p1"))
    }

    @Test
    fun audit3UnboundIdentityMustNeverBeRestored() {
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1","identity_provider":"consumer"}]}"""
        identityStore.put("p1", SecureIdentityStore.Record.WARP_SECRET, "old-secret".toByteArray())
        identityStore.put("p1", SecureIdentityStore.Record.LICENSE, "old-license".toByteArray())
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.IDENTITY_METADATA,
            """{"version":1,"provider":"consumer","entitlement":"warp_plus"}""".toByteArray(),
        )
        identityStore.failCleanupDelete = true
        val result = RecordingResult()
        handler.handle(MethodCall("updateLicenseKey", mapOf("profile_id" to "p1", "license_key" to "test-key")), result)
        assertEquals(1, engineBridge.licensedRegistrationCount)
        assertEquals(1, engineBridge.unbindCount)
        assertTrue(
            "error=" + result.errorCode + ", old restored=" + (storedSecret("p1") == "old-secret"),
            identityStore
                .get(
                    "p1",
                    SecureIdentityStore.Record.WARP_SECRET,
                )?.contentEquals(byteArrayOf(4, 5, 6)) == true,
        )
    }

    @Test
    fun audit3PendingUnbindMustSurviveLocalAccountDeletion() {
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"other"}],"pending_identity_deletions":["p1"]}"""
        identityStore.put("p1", SecureIdentityStore.Record.PENDING_CLEANUP_SECRET, "old-pending".toByteArray())
        val result = RecordingResult()
        handler.handle(MethodCall("listGeoRules", null), result)
        val retained = identityStore.get("p1", SecureIdentityStore.Record.PENDING_CLEANUP_SECRET) != null
        val ack = commandsNamed("complete_identity_deletions").size
        assertTrue(
            "ack=$ack retained=$retained unbind=" + engineBridge.unbindCount,
            retained || engineBridge.unbindCount > 0,
        )
    }

    @Test
    fun audit3InitialLicenseAfterLostReplyAndReadError() {
        val profileId = "00000000-0000-4000-8000-000000000002"
        engineBridge.profileCatalogJson = """{"active_profile_id":"$profileId","profiles":[{"id":"$profileId"}]}"""
        engineBridge.failCommitReply = true
        engineBridge.afterLostCommit = { identityStore.failCandidateRead = true }
        val arguments =
            mapOf(
                "operation_id" to "00000000-0000-4000-8000-000000000001",
                "profile_id" to profileId,
                "method" to "registerWithLicense",
                "license_key" to "test-key",
                "terms_accepted" to true,
            )
        val result = RecordingResult()
        handler.handle(MethodCall("initializeIdentity", arguments), result)
        assertFalse(engineBridge.failCommitReply)
        assertFalse(identityStore.failCandidateRead)
        val kept = identityStore.get(profileId, SecureIdentityStore.Record.WARP_SECRET) != null
        assertEquals("secret retained=$kept", 0, engineBridge.unbindCount)
        assertTrue(kept)
    }

    @Test
    fun audit3ReplacementLatePutErrorDoesNotReleaseRollbackRecord() {
        engineBridge.importEnvelope = importedEnvelope(ipv4 = "198.51.100.7", ipv6 = "2001:db8::7")
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1","identity_provider":"consumer"}]}"""
        identityStore.put("p1", SecureIdentityStore.Record.WARP_SECRET, "old-secret".toByteArray())
        identityStore.simulateLateError = true
        val result = provisionImport("x".toByteArray())
        assertEquals("PROFILE_STORE_FAILED", result.errorCode)
        val backup = identityStore.get("p1", SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY) != null
        val ack = commandsNamed("complete_identity_replacements").size
        assertTrue("backup=$backup, ack=$ack", storedSecret("p1") == "old-secret" || (backup && ack == 0))
    }

    @Test
    fun audit3MissingRecordMustNotCommitProfile() {
        engineBridge.importEnvelope = importedEnvelope(ipv4 = "198.51.100.7", ipv6 = "2001:db8::7")
        identityStore.simulateLostWrite = true
        val result = createImport("x".toByteArray())
        assertNull(identityStore.get("p-new", SecureIdentityStore.Record.WARP_SECRET))
        assertEquals("resultError=" + result.errorCode, 0, commandsNamed("commit_profile_with_identity").size)
    }

    @Test
    fun audit3CanonicalCreationJournalMustCleanOriginalKey() {
        val upper = "ABCDEFAB-ABCD-4000-8000-ABCDEFABCDEF"
        val lower = upper.lowercase()
        engineBridge.importEnvelope = importedEnvelope(ipv4 = "198.51.100.7", ipv6 = "2001:db8::7")
        identityStore.failOnPut = SecureIdentityStore.Record.IDENTITY_METADATA
        identityStore.recheckRejectDelete = true
        val result = createImport("x".toByteArray(), mapOf("profile" to mapOf("id" to upper, "name" to "test")))
        assertEquals("PROFILE_STORE_FAILED", result.errorCode)
        identityStore.recheckRejectDelete = false
        identityStore.failOnPut = null
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1"}],"pending_identity_creations":["$lower"]}"""
        handler.handle(MethodCall("listGeoRules", null), RecordingResult())
        val retired = commandsNamed("complete_identity_creations").size
        val orphan = identityStore.get(upper, SecureIdentityStore.Record.WARP_SECRET) != null
        assertFalse("retired=$retired, orphan=$orphan", retired > 0 && orphan)
    }

    private fun createImport(
        file: ByteArray,
        extra: Map<String, Any?> = emptyMap(),
    ): RecordingResult {
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "createProfileWithIdentity",
                mapOf(
                    "profile" to mapOf("id" to "p-new", "name" to "Imported"),
                    "method" to "importConfig",
                    "configuration" to file,
                    "terms_accepted" to true,
                ) + extra,
            ),
            result,
        )
        return result
    }

    @Test
    fun aConsumerImportCreatesAnAccountAndSendsThePairInTheSameCommit() {
        engineBridge.importEnvelope =
            importedEnvelope(ipv4 = "198.51.100.7", ipv6 = "2001:db8::7", entitlement = "free")
        val file = "x".toByteArray()

        val result = createImport(file)

        assertNull(result.errorCode)
        assertEquals(
            listOf("begin_identity_creation", "commit_profile_with_identity"),
            engineBridge.commands.map { JSONObject(it).optString("command") },
        )
        val commit = commandsNamed("commit_profile_with_identity").single()
        assertEquals("consumer", commit.getString("identity_provider"))
        assertEquals("198.51.100.7", commit.getString("consumer_endpoint_ipv4"))
        assertEquals("2001:db8::7", commit.getString("consumer_endpoint_ipv6"))
        assertEquals("free", commit.getString("entitlement"))
        assertFalse(commit.has("organization"))
        assertEquals("p-new", commit.getJSONObject("profile").getString("id"))
        assertEquals("imported-secret", storedSecret("p-new"))
        assertNull(identityStore.get("p-new", SecureIdentityStore.Record.LICENSE))
        assertEquals("", engineBridge.importCalls.single().boundProvider)
        assertEquals(0, engineBridge.consumerRegistrationCount)
        assertEquals(0, engineBridge.unbindCount)
        assertTrue(file.all { it == 0.toByte() })
    }

    @Test
    fun aCommittedAccountIsNeverRolledBackWhenOnlyTheReplyFails() {
        engineBridge.importEnvelope = importedEnvelope(ipv4 = "198.51.100.7", ipv6 = "2001:db8::7")
        engineBridge.malformedProfileCommitReply = true

        // The catalog is read once more for the reply.
        val recovered = createImport("x".toByteArray())

        assertNull(recovered.errorCode)
        assertTrue(recovered.successValue is Map<*, *>)
        assertEquals("imported-secret", storedSecret("p-new"))
        assertEquals(1, commandsNamed("list_profiles").size)

        // Without a readable catalog the request fails, but the saved account stays.
        engineBridge.commands.clear()
        identityStore.deleteIdentity("p-new")
        engineBridge.failProfileListing = true
        val failed = createImport("x".toByteArray())

        assertEquals("PROFILE_STORE_FAILED", failed.errorCode)
        assertEquals("imported-secret", storedSecret("p-new"))
        for (command in listOf("delete_profile", "complete_identity_deletions", "complete_identity_creations")) {
            assertTrue(command, commandsNamed(command).isEmpty())
        }
        assertEquals(0, engineBridge.unbindCount)
    }

    @Test
    fun aZeroTrustImportCreatesAnAccountWithItsOwnPairAndNoConsumerEndpoint() {
        engineBridge.importEnvelope =
            importedEnvelope("zero_trust", "example-team", ipv4 = "192.0.2.10", ipv6 = "2001:db8::10")

        val result = createImport("x".toByteArray(), mapOf("team_name" to "example-team"))

        assertNull(result.errorCode)
        val commit = commandsNamed("commit_profile_with_identity").single()
        assertEquals("zero_trust", commit.getString("identity_provider"))
        assertEquals("example-team", commit.getString("organization"))
        assertEquals("192.0.2.10", commit.getJSONObject("profile").getString("endpoint_v4"))
        assertEquals("2001:db8::10", commit.getJSONObject("profile").getString("endpoint_v6"))
        assertFalse(commit.has("consumer_endpoint_ipv4"))
        assertEquals(0, engineBridge.zeroTrustRegistrationCount)
    }

    @Test
    fun aRejectedFileNeverPreparesAnAccountAndAFailedCreateRemovesTheNewIdentity() {
        engineBridge.importFailure = IOException("IMPORT_CONFIG_INVALID")
        val rejected = createImport("x".toByteArray())
        assertEquals("IMPORT_CONFIG_INVALID", rejected.errorCode)
        assertTrue(engineBridge.commands.isEmpty())
        assertEquals(0, identityStore.putCount)

        engineBridge.importFailure = null
        engineBridge.importEnvelope = importedEnvelope(ipv4 = "198.51.100.7", ipv6 = "2001:db8::7")
        identityStore.failOnPut = SecureIdentityStore.Record.IDENTITY_METADATA
        val failed = createImport("x".toByteArray())

        assertEquals("PROFILE_STORE_FAILED", failed.errorCode)
        assertNull(identityStore.get("p-new", SecureIdentityStore.Record.WARP_SECRET))
        assertTrue(commandsNamed("commit_profile_with_identity").isEmpty())
        assertEquals(1, commandsNamed("complete_identity_creations").size)
        assertEquals(0, engineBridge.unbindCount)
    }

    @Test
    fun creatingAnAccountRejectsAFileOnNonImportsAndAnImportWithoutOne() {
        val stray = "x".toByteArray()
        val withFile = RecordingResult()
        handler.handle(
            MethodCall(
                "createProfileWithIdentity",
                mapOf(
                    "profile" to mapOf("id" to "p-new", "name" to "Imported"),
                    "method" to "register",
                    "configuration" to stray,
                    "terms_accepted" to true,
                ),
            ),
            withFile,
        )
        assertEquals("INVALID_ARGUMENT", withFile.errorCode)
        assertTrue(stray.all { it == 0.toByte() })

        val withoutFile = RecordingResult()
        handler.handle(
            MethodCall(
                "createProfileWithIdentity",
                mapOf(
                    "profile" to mapOf("id" to "p-new", "name" to "Imported"),
                    "method" to "importConfig",
                    "terms_accepted" to true,
                ),
            ),
            withoutFile,
        )
        assertEquals("INVALID_ARGUMENT", withoutFile.errorCode)
        assertEquals("IMPORT_FILE_REQUIRED", createImport(ByteArray(0)).errorCode)
        assertTrue(engineBridge.importCalls.isEmpty())
        assertTrue(engineBridge.commands.isEmpty())
    }

    @Test
    fun importLegacyProfilesRejectsMalformedCatalog() {
        val result = RecordingResult()
        handler.handle(MethodCall("importLegacyProfiles", mapOf("profiles" to emptyList<Any>())), result)
        assertEquals("INVALID_ARGUMENT", result.errorCode)
        assertTrue(engineBridge.commands.isEmpty())
    }

    @Test
    fun importLegacyProfilesRequiresLinkedEngine() {
        engineBridge.linked = false
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "importLegacyProfiles",
                mapOf(
                    "profiles" to listOf(mapOf("id" to "p1")),
                    "active_profile_id" to "p1",
                ),
            ),
            result,
        )
        assertEquals("ENGINE_UNAVAILABLE", result.errorCode)
        assertTrue(engineBridge.commands.isEmpty())
    }

    @Test
    fun upsertProfileRejectsMalformedAndRequiresLinkedEngine() {
        val bad = RecordingResult()
        handler.handle(MethodCall("upsertProfile", "not-a-map"), bad)
        assertEquals("INVALID_ARGUMENT", bad.errorCode)

        engineBridge.linked = false
        val unavailable = RecordingResult()
        handler.handle(MethodCall("upsertProfile", mapOf("id" to "p1", "name" to "Home")), unavailable)
        assertEquals("ENGINE_UNAVAILABLE", unavailable.errorCode)
        assertTrue(engineBridge.commands.isEmpty())
    }

    @Test
    fun updateProxyAuthStoresPasswordInTheVaultAndRejectsUsernameWithoutPassword() {
        val missing = RecordingResult()
        handler.handle(
            MethodCall(
                "updateProxyAuth",
                mapOf(
                    "profile_id" to "p1",
                    "username" to "lan-user",
                    "password" to "",
                    "confirmed" to true,
                ),
            ),
            missing,
        )
        assertEquals("CONFIGURATION_INVALID", missing.errorCode)
        assertNull(identityStore.get("p1", SecureIdentityStore.Record.PROXY_PASSWORD))

        val saved = RecordingResult()
        handler.handle(
            MethodCall(
                "updateProxyAuth",
                mapOf(
                    "profile_id" to "p1",
                    "username" to "lan-user",
                    "password" to "s3cret",
                    "confirmed" to true,
                ),
            ),
            saved,
        )
        assertEquals(0, saved.completionCount)
        assertEquals(true, endpoint.lastExtras?.get("auth_only"))
        controlClient.deliverSnapshotReply(
            endpoint.messages.last().second,
            null,
            null,
            mapOf("phase" to "disconnected"),
        )
        assertEquals(1, saved.completionCount)
        assertNull(saved.errorCode)
        assertEquals(
            "s3cret",
            identityStore
                .get(SharedProxyCredentials.SHARED_ID, SecureIdentityStore.Record.PROXY_PASSWORD)!!
                .toString(Charsets.UTF_8),
        )

        val cleared = RecordingResult()
        handler.handle(
            MethodCall(
                "updateProxyAuth",
                mapOf(
                    "profile_id" to "p1",
                    "username" to "",
                    "password" to "",
                    "confirmed" to true,
                ),
            ),
            cleared,
        )
        controlClient.deliverSnapshotReply(
            endpoint.messages.last().second,
            null,
            null,
            mapOf("phase" to "disconnected"),
        )
        assertNull(identityStore.get(SharedProxyCredentials.SHARED_ID, SecureIdentityStore.Record.PROXY_PASSWORD))
        assertNull(cleared.errorCode)
        assertNull(identityStore.get("p1", SecureIdentityStore.Record.PROXY_PASSWORD))
    }

    @Test
    fun deleteProfileRequiresIdAndLinkedEngine() {
        val bad = RecordingResult()
        handler.handle(MethodCall("deleteProfile", emptyMap<String, Any>()), bad)
        assertEquals("INVALID_ARGUMENT", bad.errorCode)

        engineBridge.linked = false
        val unavailable = RecordingResult()
        handler.handle(MethodCall("deleteProfile", mapOf("profile_id" to "p1")), unavailable)
        assertEquals("ENGINE_UNAVAILABLE", unavailable.errorCode)
        assertTrue(engineBridge.commands.isEmpty())
    }

    @Test
    fun setActiveProfileRequiresIdAndLinkedEngine() {
        val bad = RecordingResult()
        handler.handle(MethodCall("setActiveProfile", emptyMap<String, Any>()), bad)
        assertEquals("INVALID_ARGUMENT", bad.errorCode)

        engineBridge.linked = false
        val unavailable = RecordingResult()
        handler.handle(MethodCall("setActiveProfile", mapOf("profile_id" to "p2")), unavailable)
        assertEquals("ENGINE_UNAVAILABLE", unavailable.errorCode)
        assertTrue(engineBridge.commands.isEmpty())
    }

    @Test
    fun checkForUpdatesRequiresLinkedEngineAndDispatches() {
        engineBridge.linked = false
        val unavailable = RecordingResult()
        handler.handle(MethodCall("checkForUpdates", mapOf("manual" to true)), unavailable)
        assertEquals("ENGINE_UNAVAILABLE", unavailable.errorCode)
        assertEquals(0, maintenance.checkCount)

        engineBridge.linked = true
        val ok = RecordingResult()
        handler.handle(MethodCall("checkForUpdates", mapOf("manual" to false)), ok)
        assertEquals(1, maintenance.checkCount)
        assertEquals(false, maintenance.lastManual)
        assertEquals(1, ok.completionCount)
        assertNull(ok.errorCode)
    }

    @Test
    fun updateFailuresForwardOnlyKnownNativeCodes() {
        engineBridge.linked = true
        for (code in listOf(
            "UPDATE_CHECK_NETWORK",
            "UPDATE_CHECK_RATE_LIMITED",
            "UPDATE_CHECK_UNAVAILABLE",
            "UPDATE_CHECK_RESPONSE_TOO_LARGE",
            "UPDATE_CHECK_INVALID_RESPONSE",
        )) {
            maintenance.checkError = java.io.IOException(code)
            val result = RecordingResult()
            handler.handle(MethodCall("checkForUpdates", mapOf("manual" to true)), result)
            assertEquals(code, result.errorCode)
            assertEquals(1, result.completionCount)
        }
        maintenance.checkError = java.io.IOException("private/path token=secret UPDATE_CHECK_NETWORK")
        val unknown = RecordingResult()
        handler.handle(MethodCall("checkForUpdates", mapOf("manual" to true)), unknown)
        assertEquals("UPDATE_CHECK_FAILED", unknown.errorCode)
    }

    @Test
    fun createProfileWithIdentityRejectsMalformedRequest() {
        val missingTerms = RecordingResult()
        handler.handle(
            MethodCall(
                "createProfileWithIdentity",
                mapOf(
                    "profile" to mapOf("id" to "p1"),
                    "method" to "register",
                    "terms_accepted" to false,
                ),
            ),
            missingTerms,
        )
        assertEquals("INVALID_ARGUMENT", missingTerms.errorCode)

        val missingProfile = RecordingResult()
        handler.handle(
            MethodCall(
                "createProfileWithIdentity",
                mapOf(
                    "method" to "register",
                    "terms_accepted" to true,
                ),
            ),
            missingProfile,
        )
        assertEquals("INVALID_ARGUMENT", missingProfile.errorCode)
        assertTrue(engineBridge.commands.isEmpty())
    }

    @Test
    fun createProfileWithIdentityRequiresLinkedEngine() {
        engineBridge.linked = false
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "createProfileWithIdentity",
                mapOf(
                    "profile" to mapOf("id" to "p1", "name" to "Work"),
                    "method" to "register",
                    "terms_accepted" to true,
                ),
            ),
            result,
        )
        assertEquals("ENGINE_UNAVAILABLE", result.errorCode)
        assertTrue(engineBridge.commands.isEmpty())
    }

    @Test
    fun zeroTrustCreationUsesRegisteredIpsAndKeepsSharedPortAndSni() {
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "createProfileWithIdentity",
                mapOf(
                    "profile" to
                        mapOf(
                            "id" to "p-new",
                            "name" to "Work",
                            "endpoint_v4" to "162.159.198.2",
                            "endpoint_v6" to "2606:4700:103::2",
                            "endpoint_port" to 8443,
                            "sni" to "shared.example.com",
                        ),
                    "method" to "zeroTrust",
                    "team_name" to "example-team",
                    "callback_uri" to
                        "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token=test",
                    "terms_accepted" to true,
                ),
            ),
            result,
        )

        assertNull(result.errorCode)
        val commit =
            engineBridge.commands
                .map(::JSONObject)
                .first { it.optString("command") == "commit_profile_with_identity" }
        val committedProfile = commit.getJSONObject("profile")
        assertEquals("162.159.197.2", committedProfile.getString("endpoint_v4"))
        assertEquals("2606:4700:102::2", committedProfile.getString("endpoint_v6"))
        assertEquals(8443, committedProfile.getInt("endpoint_port"))
        assertEquals("shared.example.com", committedProfile.getString("sni"))
    }

    @Test
    fun zeroTrustCreationDeletesPartialIdentityWhenMetadataStorageFails() {
        identityStore.failOnPut = SecureIdentityStore.Record.IDENTITY_METADATA
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "createProfileWithIdentity",
                mapOf(
                    "profile" to mapOf("id" to "p-new", "name" to "Work"),
                    "method" to "zeroTrust",
                    "team_name" to "example-team",
                    "callback_uri" to
                        "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token=test",
                    "terms_accepted" to true,
                ),
            ),
            result,
        )

        assertEquals("ZERO_TRUST_LOCAL_COMMIT_FAILED", result.errorCode)
        assertEquals(1, identityStore.deleteIdentityCount)
        assertNull(identityStore.get("p-new", SecureIdentityStore.Record.WARP_SECRET))
        assertTrue(engineBridge.commands.any { it.contains("complete_identity_creations") })
    }

    @Test
    fun zeroTrustRegistrationFailureReportsOnlySafeHttpStageAndStatus() {
        engineBridge.zeroTrustFailure =
            IOException("USQUE_ZT_HTTP:device_registration:422")
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "createProfileWithIdentity",
                mapOf(
                    "profile" to mapOf("id" to "p-new", "name" to "Work"),
                    "method" to "zeroTrust",
                    "team_name" to "example-team",
                    "callback_uri" to
                        "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token=secret",
                    "terms_accepted" to true,
                ),
            ),
            result,
        )

        assertEquals("ZERO_TRUST_HTTP_DEVICE_REGISTRATION_422", result.errorCode)
        assertTrue(result.errorMessage!!.contains("HTTP 422"))
        assertFalse(result.errorMessage!!.contains("secret"))
        assertFalse(result.errorDetails.toString().contains("secret"))
    }

    @Test
    fun consumerLicenseNetworkFailureIsNotReportedAsInvalidLicenseOrZeroTrust() {
        engineBridge.consumerLicenseFailure = IOException("USQUE_CONSUMER_NETWORK")
        val network = RecordingResult()
        handler.handle(
            MethodCall(
                "provisionIdentity",
                mapOf(
                    "profile_id" to "p1",
                    "method" to "registerWithLicense",
                    "license_key" to "AAAA-BBBB-CCCC",
                    "terms_accepted" to true,
                ),
            ),
            network,
        )
        assertEquals("REGISTRATION_FAILED", network.errorCode)
        assertFalse(network.errorMessage.orEmpty().contains("Zero Trust"))
        assertFalse(network.errorMessage.orEmpty().contains("residual device"))

        engineBridge.consumerLicenseFailure =
            IOException("USQUE_CONSUMER_INVALID_LICENSE_KEY")
        val invalidLicense = RecordingResult()
        handler.handle(
            MethodCall(
                "provisionIdentity",
                mapOf(
                    "profile_id" to "p1",
                    "method" to "registerWithLicense",
                    "license_key" to "AAAA-BBBB-CCCC",
                    "terms_accepted" to true,
                ),
            ),
            invalidLicense,
        )
        assertEquals("INVALID_LICENSE_KEY", invalidLicense.errorCode)
    }

    @Test
    fun zeroTrustEnrollmentNetworkFailureWarnsAboutResidualDevice() {
        engineBridge.zeroTrustFailure =
            IOException("USQUE_ZT_NETWORK:masque_enrollment")
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "createProfileWithIdentity",
                mapOf(
                    "profile" to mapOf("id" to "p-new", "name" to "Work"),
                    "method" to "zeroTrust",
                    "team_name" to "example-team",
                    "callback_uri" to
                        "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token=secret",
                    "terms_accepted" to true,
                ),
            ),
            result,
        )

        assertEquals("ZERO_TRUST_NETWORK_MASQUE_ENROLLMENT", result.errorCode)
        assertTrue(result.errorMessage!!.contains("residual device"))
        assertFalse(result.errorMessage!!.contains("secret"))
    }

    @Test
    fun zeroTrustSafeDiagnosticReasonNeverIncludesTheCallback() {
        engineBridge.zeroTrustFailure = IOException("USQUE_ZT_DIAGNOSTIC:invalid_device_id")
        val result = RecordingResult()
        handler.handle(
            MethodCall(
                "createProfileWithIdentity",
                mapOf(
                    "profile" to mapOf("id" to "p-new", "name" to "Work"),
                    "method" to "zeroTrust",
                    "team_name" to "example-team",
                    "callback_uri" to
                        "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token=secret",
                    "terms_accepted" to true,
                ),
            ),
            result,
        )

        assertEquals("ZERO_TRUST_DIAGNOSTIC_INVALID_DEVICE_ID", result.errorCode)
        assertTrue(result.errorMessage!!.contains("invalid_device_id"))
        assertFalse(result.errorMessage!!.contains("secret"))
    }

    @Test
    fun missingMetadataOnBoundZeroTrustIdentityIsInvalidAndBlocksExport() {
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.WARP_SECRET,
            "stored-secret".toByteArray(),
        )
        engineBridge.profileCatalogJson =
            """
            {
              "profiles":[{
                "id":"p1",
                "endpoint_v4":"162.159.198.2",
                "endpoint_v6":"2606:4700:103::2",
                "endpoint_port":8443,
                "sni":"shared.example.com",
                "identity_provider":"zero_trust",
                "identity_organization":"example-team"
              }]
            }
            """.trimIndent()

        val catalogResult = RecordingResult()
        handler.handle(
            MethodCall(
                "importLegacyProfiles",
                mapOf(
                    "profiles" to emptyList<Any>(),
                    "active_profile_id" to "",
                ),
            ),
            catalogResult,
        )
        @Suppress("UNCHECKED_CAST")
        val catalog = catalogResult.successValue as Map<String, Any?>

        @Suppress("UNCHECKED_CAST")
        val statuses = catalog["identity_statuses"] as List<Map<String, Any?>>
        assertEquals("invalid", statuses.single()["state"])
        assertEquals("zeroTrust", statuses.single()["provider"])
        assertEquals("notApplicable", statuses.single()["license_state"])

        val exportResult = RecordingResult()
        handler.handle(
            MethodCall("exportWarpSecret", mapOf("profile_id" to "p1")),
            exportResult,
        )
        // An unverifiable identity is never exported: nothing is converted and no
        // destination picker opens.
        assertEquals("SENSITIVE_OUTPUT_FAILED", exportResult.errorCode)
        assertEquals(0, engineBridge.exportCount)
        assertTrue(activityCommands.exportDestinations.isEmpty())
    }

    @Test
    fun aZeroTrustAccountWithItsRegisteredPairExportsLikeAConsumerAccount() {
        identityStore.put("p1", SecureIdentityStore.Record.WARP_SECRET, "zero-trust-secret".toByteArray())
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.IDENTITY_METADATA,
            """{"version":1,"provider":"zero_trust","organization":"example-team"}""".toByteArray(),
        )
        engineBridge.profileCatalogJson =
            """{"profiles":[{"id":"p1","identity_provider":"zero_trust","identity_organization":"example-team"}]}"""

        val result = RecordingResult()
        handler.handle(MethodCall("exportWarpSecret", mapOf("profile_id" to "p1")), result)

        assertNull(result.errorCode)
        assertEquals(listOf("p1"), activityCommands.exportDestinations)
        assertEquals("p1", engineBridge.exportedProfileId)
    }

    @Test
    fun aConsumerExportConvertsOnceBeforeThePickerAndOnceAtWriteTimeWithoutKeepingTheSecret() {
        identityStore.put("p1", SecureIdentityStore.Record.WARP_SECRET, "consumer-secret".toByteArray())
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1"}]}"""

        val result = RecordingResult()
        handler.handle(MethodCall("exportWarpSecret", mapOf("profile_id" to "p1")), result)

        assertNull(result.errorCode)
        assertEquals(1, engineBridge.exportCount)
        assertEquals(listOf("p1"), activityCommands.exportDestinations)
        // The decrypted identity handed to the native converter is wiped afterwards.
        assertTrue(engineBridge.exportedSecret!!.all { it == 0.toByte() })

        // The activity converts again once the destination is known.
        val document = handler.exportUpstreamDocument("p1")
        assertEquals(2, engineBridge.exportCount)
        assertEquals("""{"endpoint_v4":"162.159.198.1"}""", String(document))
        document.fill(0)
        assertTrue(engineBridge.exportedSecret!!.all { it == 0.toByte() })
    }

    @Test
    fun anExportThatCannotBeConvertedNeverOpensThePickerAndLeaksNothing() {
        identityStore.put("p1", SecureIdentityStore.Record.WARP_SECRET, "consumer-secret".toByteArray())
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1"}]}"""

        fun exportIsRefused() {
            val result = RecordingResult()
            handler.handle(MethodCall("exportWarpSecret", mapOf("profile_id" to "p1")), result)

            assertEquals("SENSITIVE_OUTPUT_FAILED", result.errorCode)
            assertFalse(result.errorMessage.orEmpty().contains("consumer-secret"))
            assertFalse(result.errorDetails.toString().contains("consumer-secret"))
            assertTrue(activityCommands.exportDestinations.isEmpty())
            assertTrue(engineBridge.exportedSecret!!.all { it == 0.toByte() })
        }

        // The native converter refuses the account.
        engineBridge.exportFailure = IOException("INVALID_STORED_IDENTITY consumer-secret")
        exportIsRefused()

        // The native library is unavailable and returns nothing.
        engineBridge.exportFailure = null
        engineBridge.exportedDocument = null
        exportIsRefused()
    }

    @Test
    fun anExportOfAnAccountWithoutAnIdentityFailsBeforeAnyConversion() {
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1"}]}"""
        val result = RecordingResult()
        handler.handle(MethodCall("exportWarpSecret", mapOf("profile_id" to "p1")), result)
        assertEquals("SENSITIVE_OUTPUT_FAILED", result.errorCode)
        assertEquals(0, engineBridge.exportCount)
        assertTrue(activityCommands.exportDestinations.isEmpty())

        val missing = RecordingResult()
        handler.handle(MethodCall("exportWarpSecret", emptyMap<String, Any>()), missing)
        assertEquals("INVALID_ARGUMENT", missing.errorCode)
    }

    @Test
    fun catalogUsesWarpPlusMetadataInsteadOfAStoredLicense() {
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.WARP_SECRET,
            "stored-secret".toByteArray(),
        )
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.LICENSE,
            "free-sharing-key".toByteArray(),
        )
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.IDENTITY_METADATA,
            """{"version":1,"provider":"consumer","entitlement":"free"}""".toByteArray(),
        )
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1"}]}"""

        val statuses = catalogIdentityStatuses()
        assertEquals("ready", statuses.single()["state"])
        assertEquals("free", statuses.single()["license_state"])
        assertEquals("Free", statuses.single()["account_type"])
    }

    @Test
    fun catalogMarksWarpPlusFromEntitlementEvenWithoutALicenseRecord() {
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.WARP_SECRET,
            "stored-secret".toByteArray(),
        )
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.IDENTITY_METADATA,
            """{"version":1,"provider":"consumer","entitlement":"warp_plus"}""".toByteArray(),
        )
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1"}]}"""

        val statuses = catalogIdentityStatuses()
        assertEquals("warpPlus", statuses.single()["license_state"])
        assertEquals("WARP+", statuses.single()["account_type"])
    }

    @Test
    fun catalogIgnoresLegacyApiWarpPlusBoolean() {
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.WARP_SECRET,
            "stored-secret".toByteArray(),
        )
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.LICENSE,
            "api-sharing-key".toByteArray(),
        )
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.IDENTITY_METADATA,
            """{"version":1,"provider":"consumer","warp_plus":true}""".toByteArray(),
        )
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1"}]}"""

        val statuses = catalogIdentityStatuses()
        assertEquals("free", statuses.single()["license_state"])
        assertEquals("Free", statuses.single()["account_type"])
    }

    @Test
    fun catalogWithoutMetadataOrLicenseIsFree() {
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.WARP_SECRET,
            "stored-secret".toByteArray(),
        )
        engineBridge.profileCatalogJson = """{"profiles":[{"id":"p1"}]}"""

        val statuses = catalogIdentityStatuses()
        assertEquals("free", statuses.single()["license_state"])
        assertEquals("Free", statuses.single()["account_type"])
    }

    private fun readCatalog(): RecordingResult {
        val catalogResult = RecordingResult()
        handler.handle(
            MethodCall(
                "importLegacyProfiles",
                mapOf(
                    "profiles" to emptyList<Any>(),
                    "active_profile_id" to "",
                ),
            ),
            catalogResult,
        )
        return catalogResult
    }

    @Suppress("UNCHECKED_CAST")
    private fun catalogIdentityStatuses(): List<Map<String, Any?>> {
        val catalog = readCatalog().successValue as Map<String, Any?>
        return catalog["identity_statuses"] as List<Map<String, Any?>>
    }

    @Test
    fun missingMetadataWithBoundTeamAllowsOnlySameTeamRepair() {
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.WARP_SECRET,
            "old-secret".toByteArray(),
        )
        engineBridge.profileCatalogJson =
            """
            {
              "profiles":[{
                "id":"p1",
                "endpoint_v4":"162.159.198.2",
                "endpoint_v6":"2606:4700:103::2",
                "endpoint_port":8443,
                "sni":"shared.example.com",
                "identity_provider":"zero_trust",
                "identity_organization":"example-team"
              }]
            }
            """.trimIndent()

        val repaired = RecordingResult()
        handler.handle(
            MethodCall(
                "provisionIdentity",
                mapOf(
                    "profile_id" to "p1",
                    "method" to "zeroTrust",
                    "team_name" to "example-team",
                    "callback_uri" to
                        "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token=test",
                    "terms_accepted" to true,
                ),
            ),
            repaired,
        )
        assertNull(repaired.errorCode)
        val update =
            engineBridge.commands
                .map(::JSONObject)
                .first { it.optString("command") == "commit_identity_replacement" }
        assertEquals("zero_trust", update.getString("identity_provider"))
        assertEquals("example-team", update.getString("organization"))
        val updatedProfile = update.getJSONObject("profile")
        assertEquals("162.159.197.2", updatedProfile.getString("endpoint_v4"))
        assertEquals("2606:4700:102::2", updatedProfile.getString("endpoint_v6"))
        assertEquals(8443, updatedProfile.getInt("endpoint_port"))
        assertEquals("shared.example.com", updatedProfile.getString("sni"))
        val replacementCommands =
            engineBridge.commands.map { JSONObject(it).optString("command") }
        assertTrue(
            replacementCommands.indexOf("begin_identity_replacement") <
                replacementCommands.indexOf("arm_identity_replacement"),
        )
        assertTrue(
            replacementCommands.indexOf("arm_identity_replacement") <
                replacementCommands.indexOf("commit_identity_replacement"),
        )
        assertNull(
            identityStore.get(
                "p1",
                SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY,
            ),
        )

        identityStore.delete("p1", SecureIdentityStore.Record.IDENTITY_METADATA)
        val crossTeam = RecordingResult()
        handler.handle(
            MethodCall(
                "provisionIdentity",
                mapOf(
                    "profile_id" to "p1",
                    "method" to "zeroTrust",
                    "team_name" to "other-team",
                    "callback_uri" to
                        "com.cloudflare.warp://other-team.cloudflareaccess.com/auth?token=test",
                    "terms_accepted" to true,
                ),
            ),
            crossTeam,
        )
        assertEquals("IDENTITY_PROVIDER_CHANGE_UNSUPPORTED", crossTeam.errorCode)
    }

    @Test
    fun pendingIdentityReplacementIsRolledBackBeforeCatalogPublication() {
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.WARP_SECRET,
            "new-secret".toByteArray(),
        )
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.IDENTITY_METADATA,
            "new-metadata".toByteArray(),
        )
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY,
            IdentityReplacementRollbackCodec.encode(
                identity = "old-secret".toByteArray(),
                metadata = "old-metadata".toByteArray(),
                license = null,
            ),
        )
        engineBridge.profileCatalogJson =
            """
            {
              "profiles":[{"id":"p1"}],
              "pending_identity_replacements":["p1"],
              "armed_identity_replacements":["p1"]
            }
            """.trimIndent()

        catalogIdentityStatuses()

        assertTrue(
            identityStore
                .get("p1", SecureIdentityStore.Record.WARP_SECRET)!!
                .contentEquals("old-secret".toByteArray()),
        )
        assertTrue(
            identityStore
                .get("p1", SecureIdentityStore.Record.IDENTITY_METADATA)!!
                .contentEquals("old-metadata".toByteArray()),
        )
        assertNull(
            identityStore.get(
                "p1",
                SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY,
            ),
        )
        assertTrue(
            engineBridge.commands
                .map(::JSONObject)
                .any { it.optString("command") == "complete_identity_replacements" },
        )
    }

    @Test
    fun zeroTrustWithoutRegisteredEndpointIsReportedInvalid() {
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.WARP_SECRET,
            "secret".toByteArray(),
        )
        identityStore.put(
            "p1",
            SecureIdentityStore.Record.IDENTITY_METADATA,
            """{"version":1,"provider":"zero_trust","organization":"example-team"}"""
                .toByteArray(),
        )
        engineBridge.profileCatalogJson =
            """
            {
              "profiles":[{
                "id":"p1",
                "identity_provider":"zero_trust",
                "identity_organization":"example-team",
                "zero_trust_endpoint_ready":false
              }]
            }
            """.trimIndent()

        val status = catalogIdentityStatuses().single()
        assertEquals("invalid", status["state"])
        assertEquals("zeroTrust", status["provider"])
    }

    @Test
    fun finishClearAllDataCompletesOnlyWhenStillInFlight() {
        finishClearWithRecentsReset(false)
    }

    @Test
    fun finishClearAllDataReportsFailureWhenTaskVisibilityCannotBeReset() {
        finishClearWithRecentsReset(true)
    }

    private fun finishClearWithRecentsReset(failRecentsReset: Boolean) {
        activityCommands.failRecents = failRecentsReset
        val localScheduler = ImmediateScheduler()
        val localClient =
            VpnControlClient(
                scheduler = localScheduler,
                serviceBinder = { _, _ -> true },
                serviceUnbinder = { },
                endpointFromBinder = { _, _ -> error("unused") },
            )
        val localEndpoint = RecordingEndpoint()
        localClient.attachEndpointForTest(localEndpoint)
        val localHandler =
            AndroidEngineMethodHandler(
                profileConfigPath = "/tmp/profiles-v2.json",
                initialIdentityLease = { AutoCloseable { } },
                identityStore = identityStore,
                identityExecutor = Executor { it.run() },
                mainScheduler = localScheduler,
                controlClient = localClient,
                activityCommands = activityCommands,
                engineBridge = engineBridge,
                maintenanceBridge = maintenance,
                warpSecretOkCode = 0,
            )
        localClient.clearAllAcknowledgedListener =
            VpnControlClient.ClearAllAcknowledgedListener { r ->
                localHandler.finishClearAllData(r)
            }

        val wipeResult = RecordingResult()
        assertTrue(localClient.requestClearAllData(wipeResult))
        localClient.deliverSnapshotReply(
            localEndpoint.messages.single().second,
            null,
            null,
            mapOf("phase" to "disconnected"),
        )

        assertEquals(1, wipeResult.completionCount)
        assertEquals(if (failRecentsReset) "CLEAR_ALL_FAILED" else null, wipeResult.errorCode)
        assertTrue(identityStore.clearAllCount >= 1)
        assertTrue(engineBridge.commands.any { it.contains("clear_all_data") })
        assertTrue(maintenance.clearCount >= 1)
        assertEquals(if (failRecentsReset) 0 else 1, activityCommands.restoreRecentsCount)
    }

    @Test
    fun finishClearAllDataSkippedAfterDestroyCancel() {
        val localScheduler = ImmediateScheduler()
        val deferred = mutableListOf<Runnable>()
        val localIdentity = RecordingIdentityStore()
        val localEngine = FakeEngineBridge()
        val localMaintenance = RecordingMaintenance()
        val localClient =
            VpnControlClient(
                scheduler = localScheduler,
                serviceBinder = { _, _ -> true },
                serviceUnbinder = { },
                endpointFromBinder = { _, _ -> error("unused") },
            )
        val localEndpoint = RecordingEndpoint()
        localClient.attachEndpointForTest(localEndpoint)
        val localHandler =
            AndroidEngineMethodHandler(
                profileConfigPath = "/tmp/profiles-v2.json",
                initialIdentityLease = { AutoCloseable { } },
                identityStore = localIdentity,
                identityExecutor = Executor { deferred.add(it) },
                mainScheduler = localScheduler,
                controlClient = localClient,
                activityCommands = activityCommands,
                engineBridge = localEngine,
                maintenanceBridge = localMaintenance,
                warpSecretOkCode = 0,
            )
        localClient.clearAllAcknowledgedListener =
            VpnControlClient.ClearAllAcknowledgedListener { r ->
                localHandler.finishClearAllData(r)
            }

        val wipeResult = RecordingResult()
        assertTrue(localClient.requestClearAllData(wipeResult))
        localClient.deliverSnapshotReply(
            localEndpoint.messages.single().second,
            null,
            null,
            mapOf("phase" to "disconnected"),
        )
        assertEquals(1, deferred.size)
        assertEquals(0, wipeResult.completionCount)

        localClient.destroy()
        assertEquals("CLEAR_ALL_CANCELLED", wipeResult.errorCode)
        assertEquals(1, wipeResult.completionCount)

        // Queued wipe runs after destroy — must not complete again or mutate state.
        val clearAllBefore = localIdentity.clearAllCount
        val commandsBefore = localEngine.commands.size
        val maintenanceBefore = localMaintenance.clearCount
        deferred.forEach { it.run() }
        assertEquals(1, wipeResult.completionCount)
        assertEquals("CLEAR_ALL_CANCELLED", wipeResult.errorCode)
        assertEquals(clearAllBefore, localIdentity.clearAllCount)
        assertEquals(commandsBefore, localEngine.commands.size)
        assertEquals(maintenanceBefore, localMaintenance.clearCount)
        assertFalse(localEngine.commands.any { it.contains("clear_all_data") })
    }

    @Test
    fun finishClearAllDataClaimedWipeReportsRealResultAfterDestroy() {
        val localScheduler = ImmediateScheduler()
        val wipeStarted = CountDownLatch(1)
        val releaseWipe = CountDownLatch(1)
        val localIdentity = BlockingClearIdentityStore(wipeStarted, releaseWipe)
        val localEngine = FakeEngineBridge()
        val localMaintenance = RecordingMaintenance()
        val wipeExecutor = Executors.newSingleThreadExecutor()
        val localClient =
            VpnControlClient(
                scheduler = localScheduler,
                serviceBinder = { _, _ -> true },
                serviceUnbinder = { },
                endpointFromBinder = { _, _ -> error("unused") },
            )
        val localEndpoint = RecordingEndpoint()
        localClient.attachEndpointForTest(localEndpoint)
        val localHandler =
            AndroidEngineMethodHandler(
                profileConfigPath = "/tmp/profiles-v2.json",
                initialIdentityLease = { AutoCloseable { } },
                identityStore = localIdentity,
                identityExecutor = wipeExecutor,
                mainScheduler = localScheduler,
                controlClient = localClient,
                activityCommands = activityCommands,
                engineBridge = localEngine,
                maintenanceBridge = localMaintenance,
                warpSecretOkCode = 0,
            )
        localClient.clearAllAcknowledgedListener =
            VpnControlClient.ClearAllAcknowledgedListener { r ->
                localHandler.finishClearAllData(r)
            }

        try {
            val wipeResult = RecordingResult()
            assertTrue(localClient.requestClearAllData(wipeResult))
            localClient.deliverSnapshotReply(
                localEndpoint.messages.single().second,
                null,
                null,
                mapOf("phase" to "disconnected"),
            )

            assertTrue(wipeStarted.await(5, TimeUnit.SECONDS))
            assertSame(wipeResult, localClient.claimedClearAllForTest())

            // Once destructive work is claimed, destroy must not falsely report cancellation.
            localClient.destroy()
            assertEquals(0, wipeResult.completionCount)

            releaseWipe.countDown()
            wipeExecutor.shutdown()
            assertTrue(wipeExecutor.awaitTermination(5, TimeUnit.SECONDS))

            assertEquals(1, wipeResult.completionCount)
            assertNull(wipeResult.errorCode)
            assertEquals(1, localIdentity.clearAllCount)
            assertTrue(localEngine.commands.any { it.contains("clear_all_data") })
            assertEquals(1, localMaintenance.clearCount)
            assertNull(localClient.claimedClearAllForTest())
        } finally {
            releaseWipe.countDown()
            wipeExecutor.shutdownNow()
        }
    }

    private fun diagnosticSnapshot(networkGeneration: Long): Map<String, Any?> =
        mapOf(
            "phase" to "connected",
            "transport" to "h3",
            "address_family" to "ipv4",
            "active_frontends" to listOf("socks5", "http"),
            "tunnel_ipv4_available" to true,
            "tunnel_ipv6_available" to false,
            "tun_fd_valid" to true,
            "tun_interface_present" to true,
            "underlying_network_present" to true,
            "underlying_family_mask" to 1,
            "network_generation" to networkGeneration,
            "dns_server_count" to 1,
            "pending_cleanup" to false,
            "platform_state_observed" to true,
        )

    private class RecordingActivityCommands : AndroidEngineMethodHandler.ActivityCommands {
        var permissionPrepareCount = 0

        override fun getOnboardingPermissions(result: MethodChannel.Result) {
            result.success(mapOf("notification" to "notGranted"))
        }

        override fun prepareOnboardingPermissions(result: MethodChannel.Result) {
            permissionPrepareCount += 1
            result.success(mapOf("notification" to "notGranted"))
        }

        var cancelCount = 0
        var lastCancelCode: String? = null
        var connectCount = 0
        var lastProfileJson: String? = null
        var lastMode: String? = null
        var retryCount = 0
        var lastRetryMode: String? = null
        var denyRetryPermission = false
        var diagnosticsCount = 0
        var diagnosticsPayload: AndroidEngineMethodHandler.DiagnosticExportPayload? = null

        override fun cancelPendingVpnConnection(
            code: String,
            message: String,
        ) {
            cancelCount += 1
            lastCancelCode = code
        }

        override fun connectAfterValidation(
            profileJson: String,
            mode: String,
            result: MethodChannel.Result,
        ) {
            connectCount += 1
            lastProfileJson = profileJson
            lastMode = mode
            result.success(mapOf("phase" to "preparing"))
        }

        override fun retryAfterValidation(
            mode: String,
            result: MethodChannel.Result,
            onGranted: () -> Unit,
        ) {
            retryCount += 1
            lastRetryMode = mode
            if (denyRetryPermission && mode == "vpn") {
                result.error("VPN_PERMISSION_DENIED", "VPN permission denied.", null)
                return
            }
            onGranted()
        }

        override fun selectDiagnosticsDestination(
            result: MethodChannel.Result,
            payload: AndroidEngineMethodHandler.DiagnosticExportPayload,
        ) {
            diagnosticsCount += 1
            diagnosticsPayload = payload
            result.success(null)
        }

        val exportDestinations = mutableListOf<String>()

        override fun selectWarpSecretDestination(
            profileId: String,
            result: MethodChannel.Result,
        ) {
            exportDestinations += profileId
            result.success(null)
        }

        override fun copySensitiveText(
            label: String,
            value: String,
        ) = Unit

        override fun consumeLaunchTarget(): String? = null

        override fun beginZeroTrustLogin(team: String): String = "https://$team.cloudflareaccess.com/warp"

        override fun consumeZeroTrustCallback(): String? = null

        override fun cancelZeroTrustLogin() = Unit

        var recentsHidden = false
        var failRecents = false
        var restoreRecentsCount = 0

        override fun platformPreferences(): Map<String, Any?> {
            if (failRecents) throw IOException("private path")
            return mapOf("start_on_boot" to false, "close_to_tray" to true, "hide_from_recents" to recentsHidden)
        }

        override fun setHideFromRecents(enabled: Boolean) {
            if (failRecents) throw IOException("private path")
            recentsHidden = enabled
        }

        override fun restoreRecentsVisibility() {
            if (failRecents) throw IOException("private path")
            restoreRecentsCount += 1
        }

        override fun setStartOnBoot(enabled: Boolean) = Unit

        override fun requestAddQuickSettingsTile(result: MethodChannel.Result) {
            result.success(null)
        }

        override fun openAlwaysOnVpnSettings() = Unit

        override fun listInstalledApps(): List<Map<String, Any?>> = emptyList()

        override fun getAppIcon(packageName: String): ByteArray? = null

        var savedPerApp: PerAppProxySettings? = null

        override fun loadPerAppProxy(): Map<String, Any?> = PerAppProxySettings().toMap()

        override fun savePerAppProxy(settings: PerAppProxySettings): Map<String, Any?> {
            savedPerApp = settings
            return settings.toMap()
        }
    }

    private class FakeEngineBridge : AndroidEngineMethodHandler.EngineBridge {
        var unbindResult = true
        var unbindFailure: IOException? = null
        var licensedRegistrationCount = 0
        var afterLostCommit: (() -> Unit)? = null
        var recheckCommittedException = false
        var loseCommitAndCatalog = false
        var failCommitReply = false
        var malformedProfileCommitReply = false
        var failProfileListing = false
        var failInitialStateReads = false
        var consumerRegistrationCount = 0
        var unbindCount = 0
        var lastUnbound: ByteArray? = null
        var afterLicensedRegistration: (() -> Unit)? = null
        private var initialOperation: JSONObject? = null
        var ready = true
        var linked = true
        var capabilitiesJson: String? = null
        var persistedSettingsJson: String? = null
        var persistedScenariosJson: String? = null
        var persistedEndpointSubscriptionsJson: String? = null
        var persistedReadCount = 0
        var zeroTrustFailure: IOException? = null
        var zeroTrustRegistrationCount = 0
        var consumerLicenseFailure: IOException? = null
        var profileCatalogJson = """{"profiles":[{"id":"p1"}]}"""
        val commands = mutableListOf<String>()

        override fun isLinked(): Boolean = linked

        override fun isReady(): Boolean = ready

        override fun capabilities(): String? = capabilitiesJson

        override fun readPersistedNetworkSettings(configPath: String): String? {
            persistedReadCount++
            return persistedSettingsJson
        }

        override fun readPersistedScenarios(configPath: String): String? {
            persistedReadCount++
            return persistedScenariosJson
        }

        override fun readPersistedEndpointSubscriptions(configPath: String): String? {
            persistedReadCount++
            return persistedEndpointSubscriptionsJson
        }

        override fun applyProfileCommand(
            configPath: String,
            requestJson: String,
        ): String? {
            commands.add(requestJson)
            val request = JSONObject(requestJson)
            if (request.optString("command") == "get_initial_identity_state" &&
                failInitialStateReads
            ) {
                error("state unavailable")
            }
            if (request.optString("command") == "list_profiles" && failProfileListing) {
                error("catalog unavailable")
            }
            if (request.optString("command") == "commit_identity_replacement" && recheckCommittedException) {
                val profiles = JSONArray().put(request.getJSONObject("profile"))
                profileCatalogJson = JSONObject().put("profiles", profiles).toString()
                throw IOException("reply lost after replacement")
            }
            if (request.optString("command") == "commit_profile_with_identity" && loseCommitAndCatalog) {
                failProfileListing = true
                throw IOException("commit outcome unavailable")
            }
            if (request.optString("command") == "commit_profile_with_identity" && recheckCommittedException) {
                val visible = JSONObject(profileCatalogJson)
                visible.getJSONArray("profiles").put(request.getJSONObject("profile"))
                profileCatalogJson = visible.toString()
                throw IOException("commit uncertain after replace")
            }
            if (request.optString("command") == "commit_profile_with_identity" && malformedProfileCommitReply) {
                return "not a catalog"
            }
            when (request.optString("command")) {
                "set_consumer_entitlement" -> {
                    val catalog = JSONObject(profileCatalogJson)
                    val profiles = catalog.getJSONArray("profiles")
                    for (index in 0 until profiles.length()) {
                        val profile = profiles.getJSONObject(index)
                        if (profile.getString("id") == request.getString("profile_id")) {
                            profile.put("consumer_entitlement", request.get("entitlement"))
                        }
                    }
                    profileCatalogJson = catalog.toString()
                }

                "begin_initial_identity" -> {
                    initialOperation = JSONObject(request.toString()).put("phase", "pending")
                }

                "finish_initial_identity" -> {
                    initialOperation?.put("phase", request.getString("phase"))
                    if (request.getString("phase") == "completed") {
                        val catalog = JSONObject(profileCatalogJson)
                        val profiles = catalog.getJSONArray("profiles")
                        for (index in 0 until profiles.length()) {
                            val profile = profiles.getJSONObject(index)
                            if (profile.getString("id") == request.getString("profile_id")) {
                                val organization = initialOperation?.optString("organization").orEmpty()
                                profile.put(
                                    "identity_provider",
                                    if (organization.isEmpty()) "consumer" else "zero_trust",
                                )
                                profile.put("identity_organization", organization)
                                if (request.has(
                                        "endpoint_ipv4",
                                    )
                                ) {
                                    profile.put("endpoint_v4", request.getString("endpoint_ipv4"))
                                }
                                if (request.has(
                                        "endpoint_ipv6",
                                    )
                                ) {
                                    profile.put("endpoint_v6", request.getString("endpoint_ipv6"))
                                }
                            }
                        }
                        profileCatalogJson = catalog.toString()
                        if (failCommitReply) {
                            failCommitReply = false
                            if (afterLostCommit != null) afterLostCommit?.invoke() else failInitialStateReads = true
                            error("commit reply unavailable")
                        }
                    }
                }
            }
            if (request.optString("command") in
                setOf("get_initial_identity_state", "begin_initial_identity", "finish_initial_identity")
            ) {
                return JSONObject(profileCatalogJson).put("initial_identity_operation", initialOperation).toString()
            }
            return profileCatalogJson
        }

        override fun registerConsumerWarp(
            locale: String,
            useP384: Boolean,
        ): ByteArray? {
            consumerRegistrationCount += 1
            return byteArrayOf(1, 2, 3)
        }

        var lastLicensedP384 = false

        override fun registerConsumerWarpWithLicense(
            locale: String,
            licenseKey: String,
            useP384: Boolean,
        ): ByteArray? {
            consumerLicenseFailure?.let { throw it }
            lastLicensedP384 = useP384
            licensedRegistrationCount += 1
            afterLicensedRegistration?.invoke()
            return byteArrayOf(4, 5, 6)
        }

        override fun registerZeroTrustWarp(
            locale: String,
            team: String,
            callbackUri: String,
            useP384: Boolean,
        ): ByteArray? {
            zeroTrustRegistrationCount += 1
            zeroTrustFailure?.let { throw it }
            return """
                {
                  "warp_secret":"secret",
                  "identity_metadata":
                    "{\"version\":1,\"provider\":\"zero_trust\",\"organization\":\"$team\"}",
                  "endpoint_v4":"162.159.197.2",
                  "endpoint_v6":"2606:4700:102::2",
                  "endpoint_port":443,
                  "sni":"zt-masque.cloudflareclient.com"
                }
                """.trimIndent()
                .toByteArray()
        }

        override fun unbindConsumerWarp(warpSecret: ByteArray): Boolean {
            unbindCount += 1
            lastUnbound = warpSecret.clone()
            unbindFailure?.let { throw it }
            return unbindResult
        }

        var warpSecretValidation = 0

        override fun validateWarpSecret(secret: ByteArray): Int = warpSecretValidation

        class ImportCall(
            val configuration: ByteArray,
            val team: String,
            val boundProvider: String,
            val boundOrganization: String,
        )

        /** What the native `config.json` import returns; null models an unavailable library. */
        var importEnvelope: ByteArray? = null
        var importFailure: IOException? = null
        val importCalls = mutableListOf<ImportCall>()

        override fun importUpstreamConfig(
            configuration: ByteArray,
            requestedTeam: String,
            boundProvider: String,
            boundOrganization: String,
        ): ByteArray? {
            importCalls += ImportCall(configuration, requestedTeam, boundProvider, boundOrganization)
            importFailure?.let { throw it }
            return importEnvelope?.clone()
        }

        var exportedDocument: ByteArray? = """{"endpoint_v4":"162.159.198.1"}""".toByteArray()
        var exportFailure: IOException? = null
        var exportedSecret: ByteArray? = null
        var exportedProfileId: String? = null
        var exportCount = 0

        override fun exportUpstreamConfig(
            configPath: String,
            profileId: String,
            warpSecret: ByteArray,
        ): ByteArray? {
            exportCount += 1
            exportedSecret = warpSecret
            exportedProfileId = profileId
            exportFailure?.let { throw it }
            return exportedDocument?.clone()
        }
    }

    private class RecordingMaintenance : AndroidEngineMethodHandler.MaintenanceBridge {
        var checkCount = 0
        var lastManual: Boolean? = null
        var clearCount = 0
        var checkError: Exception? = null

        override fun checkForUpdates(manual: Boolean): Map<String, Any?> {
            checkError?.let { throw it }
            checkCount += 1
            lastManual = manual
            return mapOf("manual" to manual, "available" to false)
        }

        override fun clearLocalState() {
            clearCount += 1
        }
    }

    private class RecordingIdentityStore : AndroidEngineMethodHandler.IdentityStore {
        var putCount = 0
        var clearAllCount = 0
        var failCandidateRead = false
        var simulateLostWrite = false
        var simulateLateError = false
        var failCleanupDelete = false
        var recheckRejectDelete = false
        var deleteIdentityCount = 0
        var failOnPut: SecureIdentityStore.Record? = null
        private val records = mutableMapOf<Pair<String, SecureIdentityStore.Record>, ByteArray>()

        override fun put(
            profileId: String,
            record: SecureIdentityStore.Record,
            value: ByteArray,
        ) {
            putCount += 1
            if (record == failOnPut) throw IllegalStateException("injected secure-storage failure")
            if (record == SecureIdentityStore.Record.WARP_SECRET && simulateLostWrite) return
            records[profileId to record] = value.clone()
            if (record == SecureIdentityStore.Record.WARP_SECRET && simulateLateError) {
                simulateLateError = false
                throw IOException("error after record became visible")
            }
        }

        override fun get(
            profileId: String,
            record: SecureIdentityStore.Record,
        ): ByteArray? {
            if (record == SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE && failCandidateRead) {
                failCandidateRead = false
                throw IOException("one missing credential read after commit")
            }
            return records[profileId to record]?.clone()
        }

        override fun delete(
            profileId: String,
            record: SecureIdentityStore.Record,
        ) {
            if (failCleanupDelete && record == SecureIdentityStore.Record.PENDING_CLEANUP_SECRET) {
                throw IOException("cleanup record deletion not confirmed")
            }
            records.remove(profileId to record)
        }

        override fun deleteIdentity(profileId: String) {
            deleteIdentityCount += 1
            if (recheckRejectDelete) throw IOException("deletion failed")
            records.keys.removeAll { it.first == profileId }
        }

        override fun clearAll() {
            clearAllCount += 1
            records.clear()
        }
    }

    private class BlockingClearIdentityStore(
        private val wipeStarted: CountDownLatch,
        private val releaseWipe: CountDownLatch,
    ) : AndroidEngineMethodHandler.IdentityStore {
        var clearAllCount = 0

        override fun put(
            profileId: String,
            record: SecureIdentityStore.Record,
            value: ByteArray,
        ) = Unit

        override fun get(
            profileId: String,
            record: SecureIdentityStore.Record,
        ): ByteArray? = null

        override fun delete(
            profileId: String,
            record: SecureIdentityStore.Record,
        ) = Unit

        override fun deleteIdentity(profileId: String) = Unit

        override fun clearAll() {
            wipeStarted.countDown()
            if (!releaseWipe.await(5, TimeUnit.SECONDS)) {
                throw IllegalStateException("Timed out waiting to release the clear-all test")
            }
            clearAllCount += 1
        }
    }

    private class RecordingEndpoint : VpnControlClient.ControlEndpoint {
        val whats = mutableListOf<Int>()
        var lastExtras: Map<String, Any?>? = null
        val messages = mutableListOf<Pair<Int, Int>>()

        override fun send(
            what: Int,
            requestId: Int,
            extras: Map<String, Any?>?,
        ): Boolean {
            whats.add(what)
            messages.add(what to requestId)
            lastExtras = extras
            return true
        }
    }

    private class ImmediateScheduler : VpnControlClient.MainScheduler {
        override fun post(action: () -> Unit) = action()

        override fun postDelayed(
            delayMillis: Long,
            token: Any,
            action: () -> Unit,
        ) = Unit

        override fun cancel(token: Any) = Unit
    }

    private class RecordingResult : MethodChannel.Result {
        var completionCount = 0
        var successValue: Any? = null
        var errorCode: String? = null
        var errorMessage: String? = null
        var errorDetails: Any? = null
        var notImplementedCalled = false

        override fun success(result: Any?) {
            completionCount += 1
            successValue = result
        }

        override fun error(
            errorCode: String,
            errorMessage: String?,
            errorDetails: Any?,
        ) {
            completionCount += 1
            this.errorCode = errorCode
            this.errorMessage = errorMessage
            this.errorDetails = errorDetails
        }

        override fun notImplemented() {
            completionCount += 1
            notImplementedCalled = true
        }
    }
}
