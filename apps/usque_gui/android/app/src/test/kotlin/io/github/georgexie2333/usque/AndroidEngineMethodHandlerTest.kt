package io.github.georgexie2333.usque

import android.content.ServiceConnection
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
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
    fun startDiagnosticsFailsControlCheckWhenSnapshotProbeCannotReachService() {
        controlClient.detachEndpointForTest()
        val result = RecordingResult()

        handler.handle(MethodCall("startDiagnostics", mapOf("mode" to "standard")), result)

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
        assertEquals("IDENTITY_OPERATION_UNSUPPORTED", exportResult.errorCode)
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

    @Suppress("UNCHECKED_CAST")
    private fun catalogIdentityStatuses(): List<Map<String, Any?>> {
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
        val catalog = catalogResult.successValue as Map<String, Any?>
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

        override fun selectWarpSecretDestination(
            profileId: String,
            result: MethodChannel.Result,
        ) {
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
        var licensedRegistrationCount = 0
        var failCommitReply = false
        var failInitialStateReads = false
        var consumerRegistrationCount = 0
        var unbindCount = 0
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
                            failInitialStateReads = true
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

        override fun registerConsumerWarp(locale: String): ByteArray? {
            consumerRegistrationCount += 1
            return byteArrayOf(1, 2, 3)
        }

        override fun registerConsumerWarpWithLicense(
            locale: String,
            licenseKey: String,
        ): ByteArray? {
            consumerLicenseFailure?.let { throw it }
            licensedRegistrationCount += 1
            afterLicensedRegistration?.invoke()
            return byteArrayOf(4, 5, 6)
        }

        override fun registerZeroTrustWarp(
            locale: String,
            team: String,
            callbackUri: String,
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
            return unbindResult
        }

        override fun validateWarpSecret(secret: ByteArray): Int = 0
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
            records[profileId to record] = value.clone()
        }

        override fun get(
            profileId: String,
            record: SecureIdentityStore.Record,
        ): ByteArray? = records[profileId to record]?.clone()

        override fun delete(
            profileId: String,
            record: SecureIdentityStore.Record,
        ) {
            records.remove(profileId to record)
        }

        override fun deleteIdentity(profileId: String) {
            deleteIdentityCount += 1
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
