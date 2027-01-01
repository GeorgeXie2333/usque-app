package io.github.georgexie2333.usque

import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException
import java.security.MessageDigest
import java.util.Locale
import java.util.UUID
import java.util.concurrent.Executor
import java.util.concurrent.atomic.AtomicLong

/**
 * Flutter engine method dispatch: argument validation and coordination of
 * profile, identity, update, diagnostics, and clear-all commands.
 * VPN permission / Activity results remain on [MainActivity].
 */
internal class AndroidEngineMethodHandler(
    private val profileConfigPath: String,
    private val identityStore: IdentityStore,
    private val identityExecutor: Executor,
    private val mainScheduler: VpnControlClient.MainScheduler,
    private val controlClient: VpnControlClient,
    private val activityCommands: ActivityCommands,
    private val engineBridge: EngineBridge = DefaultEngineBridge,
    private val maintenanceBridge: MaintenanceBridge,
    private val defaultIdentityProfile: String = DEFAULT_IDENTITY_PROFILE,
    private val warpSecretOkCode: Int = NativeEngine.OK,
    private val diagnosticsExecutor: Executor = identityExecutor,
    private val initialIdentityStateExecutor: Executor = identityExecutor,
    private val initialIdentityLease: () -> AutoCloseable? = { InitialIdentityCoordinator.acquire(profileConfigPath) },
    private val recoveryPolicy: (() -> AtomicPolicyStore)? = null,
) {
    companion object {
        const val DEFAULT_IDENTITY_PROFILE = "8c30b771-9ebd-457a-b67b-bbc74a1ddba6"

        /** The only messages of the native `config.json` import that may reach Flutter. */
        private val IMPORT_NATIVE_CODES =
            setOf(
                "IMPORT_CONFIG_INVALID",
                "IMPORT_CONFIG_TOO_LARGE",
                "IMPORT_ZERO_TRUST_TEAM_REQUIRED",
                "IMPORT_ZERO_TRUST_ENDPOINT_REQUIRED",
                "IMPORT_CREDENTIALS_REJECTED",
                "ZERO_TRUST_TEAM_INVALID",
            )
    }

    private val connectionIntent = AtomicLong(0)
    private val dataGeneration = AtomicLong(0)
    private val initialIdentityCoordinator by lazy {
        InitialIdentityCoordinator(
            command = { request ->
                JSONObject(
                    engineBridge.applyProfileCommand(profileConfigPath, request.toString())
                        ?: throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_STATE_FAILED"),
                )
            },
            lease = initialIdentityLease,
            ready = { catalog, profileId -> initialIdentityReady(catalog, profileId) },
            hasMaterial = ::hasIdentityMaterial,
            recover = { request, catalog, commit -> recoverInitialIdentityCandidate(request, catalog, commit) },
        )
    }

    private val diagnosticsCoordinator =
        AndroidDiagnosticsCoordinator(
            executor = diagnosticsExecutor,
            publish = DiagnosticProgressPublisher(mainScheduler::post, activityCommands::publishEngineEvent)::publish,
            networkProbe = controlClient::runNetworkProbe,
        )

    data class DiagnosticExportPayload(
        val snapshot: Map<String, Any?>,
        val diagnosticSession: Map<String, Any?>?,
        val connectionTimeline: Map<String, Any?>,
        val logSnapshot: AndroidLogStore.Snapshot? = null,
        val dataGeneration: Long? = null,
    )

    /**
     * Activity-owned flows that require UI / permission surfaces.
     */
    interface ActivityCommands {
        fun getOnboardingPermissions(result: MethodChannel.Result) {
            result.notImplemented()
        }

        fun prepareOnboardingPermissions(result: MethodChannel.Result) {
            result.notImplemented()
        }

        fun cancelPendingVpnConnection(
            code: String,
            message: String,
        )

        fun connectAfterValidation(
            profileJson: String,
            mode: String,
            result: MethodChannel.Result,
        )

        fun retryAfterValidation(
            mode: String,
            result: MethodChannel.Result,
            onGranted: () -> Unit,
        ) {
            onGranted()
        }

        fun selectDiagnosticsDestination(
            result: MethodChannel.Result,
            payload: DiagnosticExportPayload,
        )

        fun selectWarpSecretDestination(
            profileId: String,
            result: MethodChannel.Result,
        )

        fun copySensitiveText(
            label: String,
            value: String,
        )

        fun consumeLaunchTarget(): String?

        fun beginZeroTrustLogin(team: String): String

        fun consumeZeroTrustCallback(): String?

        fun cancelZeroTrustLogin()

        fun platformPreferences(): Map<String, Any?>

        fun setStartOnBoot(enabled: Boolean)

        fun setHideFromRecents(enabled: Boolean)

        fun restoreRecentsVisibility()

        fun requestAddQuickSettingsTile(result: MethodChannel.Result)

        fun openAlwaysOnVpnSettings()

        fun listInstalledApps(): List<Map<String, Any?>>

        fun getAppIcon(packageName: String): ByteArray?

        fun loadPerAppProxy(): Map<String, Any?>

        fun savePerAppProxy(settings: PerAppProxySettings): Map<String, Any?>

        fun getUpdateCacheDirectory(): String = ""

        fun verifyUpdatePackage(arguments: Map<String, Any?>) {}

        fun installUpdatePackage(
            arguments: Map<String, Any?>,
            result: MethodChannel.Result,
        ) {
            result.notImplemented()
        }

        fun publishEngineEvent(event: Map<String, Any?>) {}
    }

    /**
     * Identity vault surface — injectable for JVM tests.
     */
    interface IdentityStore {
        fun <T> withProxyLock(action: () -> T): T = action()

        fun put(
            profileId: String,
            record: SecureIdentityStore.Record,
            value: ByteArray,
        )

        fun putVerified(
            profileId: String,
            record: SecureIdentityStore.Record,
            value: ByteArray,
        ) {
            put(profileId, record, value)
            val actual = get(profileId, record)
            try {
                check(actual != null && actual.contentEquals(value)) { "Secure write could not be confirmed" }
            } finally {
                actual?.fill(0)
            }
        }

        fun get(
            profileId: String,
            record: SecureIdentityStore.Record,
        ): ByteArray?

        fun delete(
            profileId: String,
            record: SecureIdentityStore.Record,
        )

        fun deleteIdentity(profileId: String)

        fun clearAll()
    }

    /**
     * Native engine surface — injectable for JVM tests.
     */
    interface EngineBridge {
        fun isLinked(): Boolean

        fun capabilities(): String? = null

        fun readPersistedNetworkSettings(configPath: String): String? = null

        fun readPersistedScenarios(configPath: String): String? = null

        fun readPersistedEndpointSubscriptions(configPath: String): String? = null

        fun isReady(): Boolean

        fun applyProfileCommand(
            configPath: String,
            requestJson: String,
        ): String?

        fun registerConsumerWarp(
            locale: String,
            useP384: Boolean,
        ): ByteArray?

        fun registerConsumerWarpWithLicense(
            locale: String,
            licenseKey: String,
            useP384: Boolean,
        ): ByteArray?

        fun registerZeroTrustWarp(
            locale: String,
            team: String,
            callbackUri: String,
            useP384: Boolean,
        ): ByteArray?

        fun unbindConsumerWarp(warpSecret: ByteArray): Boolean

        fun validateWarpSecret(secret: ByteArray): Int

        fun inspectWarpSecret(secret: ByteArray): String? = null

        /**
         * Validates the bytes of a user-selected upstream `config.json` and
         * returns the identity envelope Kotlin commits. Null when the native
         * library is unavailable; any failure is an exception whose message is
         * a stable error code and never part of the file.
         */
        fun importUpstreamConfig(
            configuration: ByteArray,
            requestedTeam: String,
            boundProvider: String,
            boundOrganization: String,
        ): ByteArray? = null

        /** Serializes one stored account as an upstream `config.json`; see [importUpstreamConfig]. */
        fun exportUpstreamConfig(
            configPath: String,
            profileId: String,
            warpSecret: ByteArray,
        ): ByteArray? = null
    }

    interface MaintenanceBridge {
        fun checkForUpdates(manual: Boolean): Map<String, Any?>

        fun clearLocalState()
    }

    private object DefaultEngineBridge : EngineBridge {
        override fun isLinked(): Boolean = NativeEngine.isLinked()

        override fun capabilities(): String? = NativeEngine.capabilities()

        override fun readPersistedNetworkSettings(configPath: String): String? =
            NativeEngine.networkSettings(configPath, """{"command":"get"}""")

        override fun readPersistedScenarios(configPath: String): String? =
            NativeEngine.scenarioCommand(
                configPath,
                """{"request":{"action":"list"},"phase":"unknown","available":false,"session_id":"","vpn_authorized":false}""",
            )

        override fun readPersistedEndpointSubscriptions(configPath: String): String? =
            NativeEngine.endpointSubscriptionCommand(
                configPath,
                """{"request":{"action":"list"},"phase":"disconnected","available":false,"session_id":"","allow_physical":false}""",
                ByteArray(0),
                null,
            )

        override fun isReady(): Boolean = NativeEngine.isReady()

        override fun applyProfileCommand(
            configPath: String,
            requestJson: String,
        ): String? = NativeEngine.applyProfileCommand(configPath, requestJson)

        override fun registerConsumerWarp(
            locale: String,
            useP384: Boolean,
        ): ByteArray? = NativeEngine.registerConsumerWarp(locale, useP384)

        override fun registerConsumerWarpWithLicense(
            locale: String,
            licenseKey: String,
            useP384: Boolean,
        ): ByteArray? = NativeEngine.registerConsumerWarpWithLicense(locale, licenseKey, useP384)

        override fun registerZeroTrustWarp(
            locale: String,
            team: String,
            callbackUri: String,
            useP384: Boolean,
        ): ByteArray? = NativeEngine.registerZeroTrustWarp(locale, team, callbackUri, useP384)

        override fun unbindConsumerWarp(warpSecret: ByteArray): Boolean = NativeEngine.unbindConsumerWarp(warpSecret)

        override fun validateWarpSecret(secret: ByteArray): Int = NativeEngine.validateWarpSecret(secret)

        override fun inspectWarpSecret(secret: ByteArray): String? = NativeEngine.inspectWarpSecret(secret)

        override fun importUpstreamConfig(
            configuration: ByteArray,
            requestedTeam: String,
            boundProvider: String,
            boundOrganization: String,
        ): ByteArray? =
            NativeEngine.importUpstreamConfig(configuration, requestedTeam, boundProvider, boundOrganization)

        override fun exportUpstreamConfig(
            configPath: String,
            profileId: String,
            warpSecret: ByteArray,
        ): ByteArray? = NativeEngine.exportUpstreamConfig(configPath, profileId, warpSecret)
    }

    internal class SecureIdentityStoreAdapter(
        private val store: SecureIdentityStore,
    ) : IdentityStore {
        override fun <T> withProxyLock(action: () -> T): T = store.withProxyLock(action)

        override fun put(
            profileId: String,
            record: SecureIdentityStore.Record,
            value: ByteArray,
        ) {
            store.put(profileId, record, value)
        }

        // SecureIdentityStore.put already syncs and reads back the exact
        // authenticated ciphertext. Avoid a second file and KeyStore read.
        override fun putVerified(
            profileId: String,
            record: SecureIdentityStore.Record,
            value: ByteArray,
        ) = store.put(profileId, record, value)

        override fun get(
            profileId: String,
            record: SecureIdentityStore.Record,
        ): ByteArray? = store.get(profileId, record)

        override fun delete(
            profileId: String,
            record: SecureIdentityStore.Record,
        ) {
            store.delete(profileId, record)
        }

        override fun deleteIdentity(profileId: String) {
            store.deleteIdentity(profileId)
        }

        override fun clearAll() {
            store.withProxyLock { store.clearAll() }
        }
    }

    internal class AndroidMaintenanceAdapter(
        private val context: android.content.Context,
    ) : MaintenanceBridge {
        override fun checkForUpdates(manual: Boolean): Map<String, Any?> =
            AndroidMaintenance.checkForUpdates(context, manual)

        override fun clearLocalState() {
            AndroidMaintenance.clearLocalState(context)
        }
    }

    fun handle(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        if ((controlClient.vpnGateRefreshPending || controlClient.warpGenerationPending) && call.method in
            setOf(
                "setActiveProfile",
                "deleteProfile",
                "clearAllData",
                "resetProfile",
                "reconfigureActiveProfile",
                "createProfileWithIdentity",
                "provisionIdentity",
                "importWarpSecret",
                "saveNetworkSettings",
            )
        ) {
            controlClient.requestVpnGate(
                """{"command":"refresh","cancel":true}""",
                object : MethodChannel.Result {
                    override fun success(value: Any?) {
                        handle(call, result)
                    }

                    override fun error(
                        code: String,
                        message: String?,
                        details: Any?,
                    ) {
                        result.error(code, message, details)
                    }

                    override fun notImplemented() {
                        result.error("VPN_GATE_UNAVAILABLE", "Catalogue cleanup could not be confirmed.", null)
                    }
                },
            )
            return
        }
        when (call.method) {
            "getOnboardingPermissions" -> {
                activityCommands.getOnboardingPermissions(result)
            }

            "prepareOnboardingPermissions" -> {
                activityCommands.prepareOnboardingPermissions(result)
            }

            "getInitialIdentityState" -> {
                getInitialIdentityState(call, result)
            }

            "initializeIdentity" -> {
                initializeIdentity(call, result)
            }

            "warpWireguard" -> {
                val request =
                    JSONObject()
                        .put("command", "warp_wireguard")
                        .put("warp_wireguard", JSONObject(flutterValueToJson(call.arguments)))
                controlClient.requestVpnGate(request.toString(), result)
            }

            "protonVpn" -> {
                val input = call.argument<ByteArray>("sensitive_input") ?: ByteArray(0)
                try {
                    val command = ProtonVpnFields.command(call.argument<String>("command_json") ?: "")
                    require(input.size <= 40 * 1024)
                    controlClient.requestProtonVpn(command, input, result)
                } catch (_: Exception) {
                    result.error("PROTON_INVALID_REQUEST", "Invalid Proton request.", null)
                } finally {
                    input.fill(0)
                }
            }

            "firefoxRegion" -> {
                val input = call.argument<ByteArray>("sensitive_input") ?: ByteArray(0)
                try {
                    val command = call.argument<String>("command_json") ?: ""
                    require(command.length <= 8 * 1024 && input.size <= 16 * 1024)
                    controlClient.requestFirefoxRegion(command, input, result)
                } catch (_: Exception) {
                    result.error("FIREFOX_INVALID_REQUEST", "Invalid Firefox region request.", null)
                } finally {
                    input.fill(0)
                }
            }

            "regionCover" -> {
                val fileBytes = call.argument<ByteArray>("file_bytes") ?: ByteArray(0)
                try {
                    val command = call.argument<String>("command_json") ?: ""
                    require(command.length <= 8 * 1024 && fileBytes.size <= 64 * 1024)
                    controlClient.requestRegionCover(command, fileBytes, result)
                } catch (_: Exception) {
                    result.error("REGION_COVER_INVALID_REQUEST", "Invalid region cover request.", null)
                } finally {
                    fileBytes.fill(0)
                }
            }

            "chainProfile" -> {
                val request =
                    JSONObject()
                        .put(
                            "command",
                            "chain_profile",
                        ).put("chain_profile", JSONObject(flutterValueToJson(call.arguments)))
                controlClient.requestVpnGate(request.toString(), result)
            }

            "listVpnGate", "refreshVpnGate", "vpnGateNode" -> {
                val values =
                    (call.arguments as? Map<*, *>)
                        ?.entries
                        ?.associate {
                            it.key.toString() to it.value
                        }.orEmpty()
                        .toMutableMap()
                values["command"] =
                    when (call.method) {
                        "listVpnGate" -> "list"
                        "vpnGateNode" -> "node"
                        else -> "refresh"
                    }
                controlClient.requestVpnGate(flutterValueToJson(values), result)
            }

            "scenarioCommand" -> {
                val request = flutterValueToJson(call.arguments)
                val passive = runCatching { ScenarioFields.action(request) == "list" }.getOrDefault(false)
                if (passive) {
                    controlClient.requestScenarios(request, persistedReadFallback(result, scenario = true))
                } else {
                    // A scene may bind a tier-matched subscription.
                    afterEntitlementSync(result) { controlClient.requestScenarios(request, result) }
                }
            }

            "groupRoutingCommand" -> {
                val arguments = call.arguments as? Map<*, *>
                if (arguments == null) {
                    result.error("MRS_INVALID_REQUEST", "Invalid rule request.", null)
                    return
                }
                val command =
                    JSONObject()
                        .put("action", "group_routing")
                        .put("payload", JSONObject(flutterValueToJson(arguments)))
                controlClient.requestEndpointSubscriptions(command.toString(), result)
            }

            "endpointSubscriptionCommand" -> {
                if (call.arguments !is Map<*, *>) {
                    result.error("SUBSCRIPTION_INVALID_REQUEST", "The subscription request is malformed.", null)
                    return
                }
                val request = flutterValueToJson(call.arguments)
                val passive = runCatching { JSONObject(request).optString("action") == "list" }.getOrDefault(false)
                val generation = dataGeneration.get()
                identityExecutor.execute {
                    // Only commands that bind or probe need a fresh tier. A
                    // passive list refresh skips the Keystore reads; connects,
                    // saves and scenes sync before using the tier anyway.
                    if (!passive) {
                        val _ = runCatching { syncConsumerEntitlements() }
                    }
                    mainScheduler.post {
                        if (generation != dataGeneration.get() || controlClient.isClosed) {
                            result.error("ENGINE_IPC_CLOSED", "The subscription service is unavailable.", null)
                        } else {
                            controlClient.requestEndpointSubscriptions(
                                request,
                                if (passive) persistedEndpointSubscriptionFallback(result) else result,
                            )
                        }
                    }
                }
            }

            "beginControlOperation" -> {
                controlClient.beginControlOperation(result)
            }

            "endControlOperation" -> {
                val token = call.argument<String>("owner_token")
                if (token == null ||
                    runCatching { UUID.fromString(token).toString() == token }.getOrDefault(false).not()
                ) {
                    result.error("INVALID_ARGUMENT", "The control owner token is invalid.", null)
                } else {
                    controlClient.endControlOperation(token)
                    result.success(null)
                }
            }

            "saveNetworkSettings", "getNetworkSettingsState" -> {
                val request =
                    if (call.method == "saveNetworkSettings") {
                        flutterValueToJson(call.arguments)
                    } else {
                        null
                    }
                if (request == null) {
                    controlClient.requestNetworkSettings(null, persistedReadFallback(result, scenario = false))
                } else {
                    // Subscription bindings are resolved for the account tier.
                    afterEntitlementSync(result) { saveNetworkSettings(request, result) }
                }
            }

            "getCapabilities" -> {
                val native = engineBridge.capabilities()
                result.success(
                    NetworkQualityFields.capabilities(native) +
                        mapOf(
                            "h3_congestion_control_algorithms" to CongestionControlSettings.capabilities(native),
                            "tls_fingerprints" to TlsFingerprintSettings.capabilities(native),
                            "max_masque_connections" to MasqueConnectionSettings.maximum(native),
                        ) + RoutingLimitSettings.capabilities(native),
                )
            }

            "snapshot" -> {
                controlClient.requestSnapshot(result)
            }

            "startDiagnostics" -> {
                val generation = dataGeneration.get()
                val mode = call.argument<String>("mode")
                if (mode == null) {
                    result.error("INVALID_ARGUMENT", "The diagnostic mode is missing.", null)
                } else {
                    controlClient.withDiagnosticSnapshot { probe, release ->
                        if (generation != dataGeneration.get() || controlClient.isClosed) {
                            release()
                            result.error("ENGINE_REQUEST_CANCELLED", "Diagnostics were cancelled.", null)
                            return@withDiagnosticSnapshot
                        }
                        runDiagnosticsCommand(result) {
                            try {
                                diagnosticsCoordinator.start(
                                    mode = mode,
                                    snapshot = probe.snapshot,
                                    controlReachable = probe.controlReachable,
                                    eventStreamReachable =
                                        probe.controlReachable && controlClient.eventStreamReachable,
                                    nativeLinked = engineBridge.isLinked(),
                                    nativeReady = engineBridge.isReady(),
                                    onFinished = release,
                                )
                            } catch (error: Exception) {
                                release()
                                throw error
                            }
                        }
                    }
                }
            }

            "cancelDiagnostics" -> {
                val sessionId = call.argument<String>("session_id")
                if (sessionId.isNullOrBlank()) {
                    result.error("INVALID_ARGUMENT", "The diagnostic session identifier is missing.", null)
                } else {
                    runDiagnosticsCommand(result) { diagnosticsCoordinator.cancel(sessionId) }
                }
            }

            "getDiagnostics" -> {
                result.success(diagnosticsCoordinator.current())
            }

            "getConnectionTimeline" -> {
                val generation = dataGeneration.get()
                controlClient.requestTimeline { timeline ->
                    if (generation != dataGeneration.get()) {
                        result.error(
                            "ENGINE_REQUEST_CANCELLED",
                            "The timeline request was cancelled by data reset.",
                            null,
                        )
                        return@requestTimeline
                    }
                    diagnosticsCoordinator.observeNativeTimeline(timeline)
                    result.success(diagnosticsCoordinator.timeline())
                }
            }

            "disconnect" -> {
                connectionIntent.incrementAndGet()
                activityCommands.cancelPendingVpnConnection(
                    "VPN_PERMISSION_CANCELLED",
                    "The VPN connection request was cancelled.",
                )
                controlClient.requestDisconnect(result)
            }

            "retry" -> {
                retry(call, result)
            }

            "connect" -> {
                connect(call, result)
            }

            "provisionIdentity" -> {
                provisionIdentity(call, result)
            }

            "createProfileWithIdentity" -> {
                createProfileWithIdentity(call, result)
            }

            "importLegacyProfiles" -> {
                importLegacyProfiles(call, result)
            }

            "upsertProfile" -> {
                upsertProfile(call, result)
            }

            "renameProfile" -> {
                renameProfile(call, result)
            }

            "deleteProfile" -> {
                deleteProfile(call, result)
            }

            "setActiveProfile" -> {
                setActiveProfile(call, result)
            }

            "reconfigureActiveProfile" -> {
                reconfigureActiveProfile(call, result)
            }

            "copyLicenseKey" -> {
                copyLicenseKey(call, result)
            }

            "updateLicenseKey" -> {
                replaceLicenseIdentity(call, result, withLicense = true)
            }

            "updateProxyAuth" -> {
                updateProxyAuth(call, result)
            }

            "unbindLicenseKey" -> {
                replaceLicenseIdentity(call, result, withLicense = false)
            }

            "exportWarpSecret" -> {
                exportWarpSecret(call, result)
            }

            "consumeLaunchTarget" -> {
                result.success(activityCommands.consumeLaunchTarget())
            }

            "beginZeroTrustLogin" -> {
                val team = call.argument<String>("team_name")
                if (team == null) {
                    result.error("ZERO_TRUST_TEAM_INVALID", "The organization name is missing.", null)
                } else {
                    runCatching { activityCommands.beginZeroTrustLogin(team) }
                        .onSuccess(result::success)
                        .onFailure {
                            result.error(
                                "ZERO_TRUST_TEAM_INVALID",
                                "Enter one Cloudflare Zero Trust team name.",
                                null,
                            )
                        }
                }
            }

            "consumeZeroTrustCallback" -> {
                result.success(activityCommands.consumeZeroTrustCallback())
            }

            "cancelZeroTrustLogin" -> {
                activityCommands.cancelZeroTrustLogin()
                result.success(null)
            }

            "platformPreferences" -> {
                try {
                    result.success(activityCommands.platformPreferences())
                } catch (_: Exception) {
                    result.error("RECENTS_SETTINGS_FAILED", "UI preferences could not be confirmed.", null)
                }
            }

            "setHideFromRecents" -> {
                val enabled = (call.arguments as? Map<*, *>)?.get("enabled") as? Boolean
                if (enabled == null) {
                    result.error("INVALID_ARGUMENT", "The recent tasks setting is malformed.", null)
                } else {
                    try {
                        activityCommands.setHideFromRecents(enabled)
                        result.success(null)
                    } catch (_: Exception) {
                        result.error("RECENTS_SETTINGS_FAILED", "The recent tasks setting could not be saved.", null)
                    }
                }
            }

            "setStartOnBoot" -> {
                val enabled = call.argument<Boolean>("enabled")
                if (enabled == null) {
                    result.error("INVALID_ARGUMENT", "The startup setting is malformed.", null)
                } else {
                    activityCommands.setStartOnBoot(enabled)
                    result.success(null)
                }
            }

            "requestAddQuickSettingsTile" -> {
                activityCommands.requestAddQuickSettingsTile(result)
            }

            "listInstalledApps" -> {
                listInstalledApps(result)
            }

            "getAppIcon" -> {
                getAppIcon(call, result)
            }

            "perAppProxy" -> {
                result.success(activityCommands.loadPerAppProxy())
            }

            "setPerAppProxy" -> {
                setPerAppProxy(call, result)
            }

            "openAlwaysOnVpnSettings" -> {
                activityCommands.openAlwaysOnVpnSettings()
                result.success(null)
            }

            "exportDiagnostics" -> {
                val generation = dataGeneration.get()
                val sessionId = call.argument<String>("diagnostic_session_id")
                if (!diagnosticsCoordinator.matchesSession(sessionId)) {
                    result.error(
                        "DIAGNOSTICS_SESSION_MISMATCH",
                        "The requested diagnostic session is no longer available.",
                        null,
                    )
                } else {
                    val exportSnapshot = controlClient.lastSnapshot.toMap()
                    val exportSession = diagnosticsCoordinator.current()?.toMap()
                    controlClient.requestTimeline { timeline ->
                        diagnosticsCoordinator.observeNativeTimeline(timeline)
                        val exportTimeline = diagnosticsCoordinator.timeline()
                        controlClient.requestLogs { logs ->
                            if (controlClient.isClosed || generation != dataGeneration.get()) {
                                result.error(
                                    "ENGINE_REQUEST_CANCELLED",
                                    "The Android export capture was cancelled.",
                                    null,
                                )
                            } else {
                                activityCommands.selectDiagnosticsDestination(
                                    result,
                                    DiagnosticExportPayload(
                                        exportSnapshot,
                                        exportSession,
                                        exportTimeline,
                                        logs,
                                        generation,
                                    ),
                                )
                            }
                        }
                    }
                }
            }

            "checkForUpdates" -> {
                checkForUpdates(call, result)
            }

            "getUpdateCacheDirectory" -> {
                result.success(activityCommands.getUpdateCacheDirectory())
            }

            "verifyUpdatePackage" -> {
                verifyUpdatePackage(call, result)
            }

            "installUpdatePackage" -> {
                installUpdatePackage(call, result)
            }

            "listGeoRules" -> {
                listGeoRules(result)
            }

            "downloadGeoRules" -> {
                downloadGeoRules(call, result)
            }

            "updateAdsRules" -> {
                runProfileCommand(
                    flutterValueToJson(mapOf("command" to "update_ads_rules")),
                    result,
                    returnCatalog = true,
                )
            }

            "updateAllGeoRules" -> {
                updateAllGeoRules(result)
            }

            "clearAllData" -> {
                clearAllData(call, result)
            }

            else -> {
                result.notImplemented()
            }
        }
    }

    fun observeSnapshot(snapshot: Map<String, Any?>) {
        diagnosticsCoordinator.observeSnapshot(snapshot)
    }

    fun matchesExportCapture(payload: DiagnosticExportPayload): Boolean =
        payload.dataGeneration == dataGeneration.get() && !controlClient.isClosed

    private fun runDiagnosticsCommand(
        result: MethodChannel.Result,
        command: () -> Map<String, Any?>,
    ) {
        try {
            result.success(command())
        } catch (error: AndroidDiagnosticsCoordinator.DiagnosticsException) {
            result.error(error.code, error.message, null)
        }
    }

    private fun listInstalledApps(result: MethodChannel.Result) {
        identityExecutor.execute {
            try {
                val apps = activityCommands.listInstalledApps()
                mainScheduler.post { result.success(apps) }
            } catch (error: Exception) {
                mainScheduler.post {
                    result.error(
                        "PER_APP_CATALOG_FAILED",
                        "Android could not list installed apps.",
                        error.javaClass.simpleName,
                    )
                }
            }
        }
    }

    private fun getAppIcon(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val packageName = call.argument<String>("package_name")
        if (packageName.isNullOrBlank()) {
            result.error("INVALID_ARGUMENT", "The package name is missing.", null)
            return
        }
        identityExecutor.execute {
            try {
                val icon = activityCommands.getAppIcon(packageName)
                mainScheduler.post { result.success(icon) }
            } catch (_: Exception) {
                mainScheduler.post { result.success(null) }
            }
        }
    }

    private fun setPerAppProxy(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val enabled = call.argument<Any?>("enabled")
        val rawMode = call.argument<Any?>("mode")
        val rawNames = call.argument<List<*>>("package_names")
        val rawBypass =
            if (call.hasArgument("bypass_package_names")) {
                call.argument<Any?>("bypass_package_names")
            } else {
                emptyList<String>()
            }
        // A client that predates the mode field sends only the INCLUDE flag.
        val mode =
            when {
                rawMode is String -> PerAppMode.parse(rawMode)
                rawMode == null && enabled is Boolean -> if (enabled) PerAppMode.INCLUDE else PerAppMode.OFF
                else -> null
            }
        if (mode == null || (enabled != null && enabled !is Boolean) || rawNames == null || rawBypass !is List<*>) {
            result.error("INVALID_ARGUMENT", "The per-app proxy setting is malformed.", null)
            return
        }
        val packageNames = rawNames.mapNotNull { item -> item as? String }
        val bypassPackageNames = rawBypass.mapNotNull { item -> item as? String }
        if (packageNames.size != rawNames.size || bypassPackageNames.size != rawBypass.size) {
            result.error("INVALID_ARGUMENT", "The per-app package list is malformed.", null)
            return
        }
        try {
            val saved =
                activityCommands.savePerAppProxy(
                    PerAppProxySettings(
                        mode = mode,
                        packageNames = packageNames,
                        bypassPackageNames = bypassPackageNames,
                    ),
                )
            controlClient.notifyApplyPerApp((saved["revision"] as? Number)?.toLong() ?: 0L)
            result.success(saved)
        } catch (error: PerAppProxyStoreException) {
            val message =
                if (error.code == ANDROID_PER_APP_EMPTY) {
                    "Select at least one installed app before enabling per-app routing."
                } else {
                    "The per-app proxy setting is invalid."
                }
            result.error(error.code, message, null)
        } catch (error: Exception) {
            result.error(
                "PER_APP_STORE_FAILED",
                "Android could not save per-app proxy settings.",
                error.javaClass.simpleName,
            )
        }
    }

    fun finishClearAllData(result: MethodChannel.Result) {
        identityExecutor.execute {
            // Claim and cancellation are one synchronized transition: destroy can cancel before
            // this point, but cannot report cancellation after destructive work has started.
            if (!controlClient.claimInFlightClearAll(result)) {
                return@execute
            }
            var lease: AutoCloseable? = null
            try {
                lease = initialIdentityLease() ?: throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_BUSY")
                cleanupInitialEntitlements()
                identityStore.clearAll()
                engineBridge.applyProfileCommand(
                    profileConfigPath,
                    """{"command":"clear_all_data"}""",
                ) ?: throw IllegalStateException("Rust did not reset the Profile store")
                maintenanceBridge.clearLocalState()
                diagnosticsCoordinator.clear()
                mainScheduler.post {
                    if (!controlClient.takeClaimedClearAll(result)) return@post
                    controlClient.resetAfterClear()
                    try {
                        activityCommands.restoreRecentsVisibility()
                        result.success(null)
                    } catch (_: Exception) {
                        result.error("CLEAR_ALL_FAILED", "The recent tasks setting could not be reset.", null)
                    }
                }
            } catch (error: Exception) {
                mainScheduler.post {
                    if (!controlClient.takeClaimedClearAll(result)) return@post
                    // Service cleanup already succeeded and paused the old
                    // instance. Drop creating binds even if local cleanup failed.
                    controlClient.resetAfterClear()
                    result.error(
                        if ((error as? InitialIdentityCoordinator.Failure)?.code ==
                            "INITIAL_IDENTITY_CLEANUP_REQUIRED"
                        ) {
                            "INITIAL_IDENTITY_CLEANUP_REQUIRED"
                        } else {
                            "CLEAR_ALL_FAILED"
                        },
                        if ((error as? InitialIdentityCoordinator.Failure)?.code ==
                            "INITIAL_IDENTITY_CLEANUP_REQUIRED"
                        ) {
                            "A newly registered WARP account could not release its license. Its encrypted cleanup record was retained; retry clearing when the network is available."
                        } else {
                            "Android could not clear all local Usque data."
                        },
                        error.javaClass.simpleName,
                    )
                }
            } finally {
                lease?.close()
            }
        }
    }

    private fun importLegacyProfiles(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val arguments = call.arguments as? Map<*, *>
        val profiles = arguments?.get("profiles") as? List<*>
        val activeProfileId = arguments?.get("active_profile_id") as? String
        if (profiles == null || activeProfileId == null) {
            result.error(
                "INVALID_ARGUMENT",
                "The legacy profile catalog is malformed.",
                null,
            )
            return
        }
        if (!requireProfileEngine(result)) return
        runProfileCommand(
            flutterValueToJson(
                mapOf(
                    "command" to "import_legacy_profiles",
                    "profiles" to profiles,
                    "active_profile_id" to activeProfileId,
                ),
            ),
            result,
            returnCatalog = true,
            catalogRead = true,
        )
    }

    private fun upsertProfile(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val profile = call.arguments as? Map<*, *>
        if (profile == null) {
            result.error("INVALID_ARGUMENT", "The profile is malformed.", null)
            return
        }
        if (!requireProfileEngine(result)) return
        runProfileCommand(
            flutterValueToJson(
                mapOf(
                    "command" to "upsert_profile",
                    "profile" to profile,
                ),
            ),
            result,
        )
    }

    private fun renameProfile(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val id = call.argument<String>("profile_id")
        val name = call.argument<String>("name")
        if (id == null || name == null) {
            result.error("INVALID_ARGUMENT", "The account name is missing.", null)
            return
        }
        if (!requireProfileEngine(result)) return
        runProfileCommand(
            flutterValueToJson(mapOf("command" to "rename_profile", "profile_id" to id, "name" to name)),
            result,
        )
    }

    private fun deleteProfile(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val profileId = call.argument<String>("profile_id")?.let(::canonicalAccountId)
        if (profileId == null) {
            result.error("INVALID_ARGUMENT", "The profile ID is missing.", null)
            return
        }
        if (!requireProfileEngine(result)) return
        runProfileCommand(
            flutterValueToJson(
                mapOf(
                    "command" to "delete_profile",
                    "profile_id" to profileId,
                ),
            ),
            result,
            deletingProfile = profileId,
        )
    }

    private fun setActiveProfile(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val profileId = call.argument<String>("profile_id")?.let(::canonicalAccountId)
        if (profileId == null) {
            result.error("INVALID_ARGUMENT", "The profile ID is missing.", null)
            return
        }
        if (!requireProfileEngine(result)) return
        // Retire pending connect/identity continuations before persisting the
        // account selection. The VPN process alone decides whether to replace.
        val intent = connectionIntent.incrementAndGet()
        runProfileCommand(
            flutterValueToJson(
                mapOf(
                    "command" to "set_active_profile",
                    "profile_id" to profileId,
                ),
            ),
            result,
            accountSelectionIntent = intent,
        )
    }

    private fun reconfigureActiveProfile(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val profile = call.arguments as? Map<*, *>
        if (profile == null) {
            result.error("INVALID_ARGUMENT", "The profile is malformed.", null)
            return
        }
        if (!requireProfileEngine(result)) return
        val normalized = VpnReconfigure.canonicalizeProfileArguments(profile)
        val commandJson =
            flutterValueToJson(
                mapOf(
                    "command" to "reconfigure_active_profile",
                    "profile" to normalized,
                ),
            )
        val profileJson = flutterValueToJson(normalized)
        identityExecutor.execute {
            try {
                engineBridge.applyProfileCommand(profileConfigPath, commandJson)
                    ?: throw IllegalStateException("Rust returned no profile catalog")
                mainScheduler.post {
                    if (!controlClient.requestReconfigure(profileJson, result)) {
                        result.error(
                            "ENGINE_IPC_UNAVAILABLE",
                            "The Android VPN process could not receive the reconfigure request.",
                            null,
                        )
                    }
                }
            } catch (error: Exception) {
                mainScheduler.post {
                    result.error(
                        "PROFILE_STORE_FAILED",
                        "The Rust profile store rejected this operation.",
                        error.javaClass.simpleName,
                    )
                }
            }
        }
    }

    private fun updateProxyAuth(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val profileId = call.argument<String>("profile_id")?.let(::canonicalAccountId)
        val username = call.argument<String>("username").orEmpty()
        val confirmed = call.argument<Boolean>("confirmed") ?: false
        val passwordBytes =
            when (val password = call.argument<Any>("password")) {
                is ByteArray -> {
                    password
                }

                is String -> {
                    password.toByteArray(Charsets.UTF_8)
                }

                null -> {
                    ByteArray(0)
                }

                else -> {
                    result.error("INVALID_ARGUMENT", "The proxy password is malformed.", null)
                    return
                }
            }
        if (profileId.isNullOrBlank()) {
            passwordBytes.fill(0)
            result.error("INVALID_ARGUMENT", "The profile ID is missing.", null)
            return
        }
        if (!confirmed) {
            passwordBytes.fill(0)
            result.error("CONFIRMATION_REQUIRED", "Saving listener credentials requires confirmation.", null)
            return
        }
        if (username.isEmpty()) {
            if (passwordBytes.isNotEmpty()) {
                passwordBytes.fill(0)
                result.error(
                    "CONFIGURATION_INVALID",
                    "proxy password requires a username",
                    null,
                )
                return
            }
        } else {
            if (!validProxyUsername(username)) {
                passwordBytes.fill(0)
                result.error(
                    "CONFIGURATION_INVALID",
                    "proxy username must be 1 to 255 bytes and cannot contain ':' or NUL",
                    null,
                )
                return
            }
            if (passwordBytes.isEmpty() || passwordBytes.size > 255) {
                passwordBytes.fill(0)
                result.error(
                    "CONFIGURATION_INVALID",
                    "proxy username requires a password",
                    null,
                )
                return
            }
        }
        identityExecutor.execute {
            try {
                val catalog =
                    JSONObject(
                        requireNotNull(
                            engineBridge.applyProfileCommand(profileConfigPath, "{\"command\":\"list_profiles\"}"),
                        ),
                    )
                check(profileId in SharedProxyCredentials.accountIds(catalog)) { "Account no longer exists" }
                SharedProxyCredentials.save(identityStore, catalog, passwordBytes) {
                    requireNotNull(
                        engineBridge.applyProfileCommand(
                            profileConfigPath,
                            JSONObject()
                                .put("command", "set_proxy_username")
                                .put("profile_id", profileId)
                                .put("username", username)
                                .toString(),
                        ),
                    )
                }
                mainScheduler.post {
                    controlClient.requestReconfigure(
                        "{}",
                        object : MethodChannel.Result {
                            override fun success(value: Any?) {
                                result.success(null)
                            }

                            override fun error(
                                code: String,
                                message: String?,
                                details: Any?,
                            ) {
                                result.error(code, message, details)
                            }

                            override fun notImplemented() {
                                result.notImplemented()
                            }
                        },
                        authOnly = true,
                    )
                }
            } catch (error: Exception) {
                mainScheduler.post {
                    controlClient.requestDisconnect(
                        object : MethodChannel.Result {
                            private fun failed() {
                                result.error(
                                    "PROXY_AUTH_SAVE_FAILED",
                                    "Credentials could not be fully saved. Retry saving before reconnecting.",
                                    null,
                                )
                            }

                            override fun success(value: Any?) {
                                failed()
                            }

                            override fun error(
                                code: String,
                                message: String?,
                                details: Any?,
                            ) {
                                failed()
                            }

                            override fun notImplemented() {
                                failed()
                            }
                        },
                    )
                }
            } finally {
                passwordBytes.fill(0)
            }
        }
    }

    private fun validProxyUsername(username: String): Boolean {
        val bytes = username.toByteArray(Charsets.UTF_8)
        return bytes.isNotEmpty() &&
            bytes.size <= 255 &&
            !bytes.contains(0) &&
            !username.contains(':')
    }

    private fun copyLicenseKey(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val profileId = call.argument<String>("profile_id")?.let(::canonicalAccountId)
        if (profileId.isNullOrBlank()) {
            result.error("INVALID_ARGUMENT", "The profile ID is missing.", null)
            return
        }
        identityExecutor.execute {
            var license: ByteArray? = null
            try {
                requireConsumerIdentity(profileId)
                license = identityStore.get(profileId, SecureIdentityStore.Record.LICENSE)
                    ?: throw IllegalStateException("This Profile has no bound License Key")
                val clipboardValue = license.toString(Charsets.UTF_8)
                mainScheduler.post {
                    activityCommands.copySensitiveText("WARP License Key", clipboardValue)
                    result.success(null)
                }
            } catch (error: Exception) {
                mainScheduler.post {
                    result.error(
                        if (error is UnsupportedOperationException) {
                            "IDENTITY_OPERATION_UNSUPPORTED"
                        } else {
                            "LICENSE_NOT_AVAILABLE"
                        },
                        if (error is UnsupportedOperationException) {
                            "License operations are not available for Zero Trust profiles."
                        } else {
                            "This Profile has no License Key to copy."
                        },
                        error.javaClass.simpleName,
                    )
                }
            } finally {
                license?.fill(0)
            }
        }
    }

    private fun exportWarpSecret(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val profileId = call.argument<String>("profile_id")?.let(::canonicalAccountId)
        if (profileId.isNullOrBlank()) {
            result.error("INVALID_ARGUMENT", "The profile ID is missing.", null)
            return
        }
        identityExecutor.execute {
            try {
                // Convert once before the destination picker opens, so a failure never
                // leaves an empty file at a location the user already chose. The
                // document itself is converted again when the destination is known.
                exportUpstreamDocument(profileId).fill(0)
                mainScheduler.post {
                    activityCommands.selectWarpSecretDestination(profileId, result)
                }
            } catch (error: Exception) {
                mainScheduler.post {
                    result.error(
                        "SENSITIVE_OUTPUT_FAILED",
                        "The account's credentials are unavailable or incomplete.",
                        error.javaClass.simpleName,
                    )
                }
            }
        }
    }

    /**
     * The upstream usque `config.json` of one stored account: its decrypted
     * identity plus the endpoint pair the profile store says the account dials.
     * Both Consumer and Zero Trust accounts export. The caller wipes the result;
     * the decrypted identity never outlives this call.
     */
    fun exportUpstreamDocument(profileId: String): ByteArray {
        var secret: ByteArray? = null
        try {
            if (!storedIdentityProvider(profileId).valid) {
                throw IllegalStateException("Stored identity metadata is invalid")
            }
            secret =
                identityStore.get(profileId, SecureIdentityStore.Record.WARP_SECRET)
                    ?: throw IllegalStateException("The Profile identity is missing")
            return engineBridge.exportUpstreamConfig(profileConfigPath, profileId, secret)
                ?: throw IllegalStateException("The native engine is unavailable")
        } finally {
            secret?.fill(0)
        }
    }

    private fun replaceLicenseIdentity(
        call: MethodCall,
        result: MethodChannel.Result,
        withLicense: Boolean,
    ) {
        val profileId = call.argument<String>("profile_id")?.let(::canonicalAccountId)
        val licenseKey = call.argument<String>("license_key")?.trim()
        if (profileId.isNullOrBlank() || (withLicense && licenseKey.isNullOrBlank())) {
            result.error("INVALID_ARGUMENT", "The License request is malformed.", null)
            return
        }
        if (!engineBridge.isLinked()) {
            result.error("ENGINE_UNAVAILABLE", "The Rust identity engine is not linked.", null)
            return
        }
        installIdentity(
            call,
            result,
            profileId,
            if (withLicense) "registerWithLicense" else "register",
            licenseKey,
            licenseChange = true,
        )
    }

    private fun requireProfileEngine(result: MethodChannel.Result): Boolean {
        if (engineBridge.isLinked()) return true
        result.error(
            "ENGINE_UNAVAILABLE",
            "The Rust profile store is not linked in this build.",
            null,
        )
        return false
    }

    private fun runProfileCommand(
        commandJson: String,
        result: MethodChannel.Result,
        returnCatalog: Boolean = false,
        catalogRead: Boolean = false,
        accountSelectionIntent: Long? = null,
        deletingProfile: String? = null,
    ) {
        if (!requireProfileEngine(result)) return
        identityExecutor.execute {
            var lease: AutoCloseable? = null
            try {
                lease = initialIdentityLease() ?: throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_BUSY")

                fun applyCommand(): String =
                    engineBridge.applyProfileCommand(profileConfigPath, commandJson)
                        ?: throw IllegalStateException("Rust returned no profile catalog")

                val response =
                    if (deletingProfile != null && recoveryPolicy != null) {
                        val policy = recoveryPolicy.invoke()
                        val key = UsqueVpnService.RECOVERY_PROFILE
                        policy.whileProfileIdle(key, deletingProfile, ::applyCommand)
                            ?: run {
                                mainScheduler.post {
                                    result.error("ALREADY_CONNECTED", "Disconnect this account first.", null)
                                }
                                return@execute
                            }
                    } else {
                        applyCommand()
                    }
                var responseObject = JSONObject(response)
                SharedProxyCredentials.read(identityStore, responseObject)?.fill(0)
                responseObject = recoverPendingIdentityReplacements(responseObject, catalogRead)
                for (kind in listOf("deletions", "creations")) {
                    val pending = responseObject.optJSONArray("pending_identity_$kind") ?: continue
                    if (pending.length() == 0) continue
                    val completed = JSONArray()
                    val profiles = responseObject.getJSONArray("profiles")
                    for (index in 0 until pending.length()) {
                        val id = pending.getString(index)
                        check((0 until profiles.length()).none { profiles.getJSONObject(it).getString("id") == id })
                        val released =
                            releaseForCatalog(catalogRead) {
                                releaseRemovedIdentity(id, kind == "creations")
                            }
                        if (!released) continue
                        identityStore.deleteIdentity(id)
                        completed.put(id)
                    }
                    if (completed.length() > 0) responseObject = completeIdentityChanges(kind, completed)
                }
                deleteStaleIdentityReplacementBackups(responseObject)
                if (accountSelectionIntent != null) {
                    val selectedId = responseObject.optString("active_profile_id")
                    val synced = runCatching { syncConsumerEntitlements(responseObject, selectedId) }
                    responseObject = synced.getOrDefault(responseObject)
                }
                val catalog =
                    if (returnCatalog) {
                        appendIdentityStatuses(responseObject)
                        jsonObjectToFlutterMap(responseObject)
                    } else {
                        null
                    }
                val selectedProfile =
                    if (accountSelectionIntent != null) CurrentAccountProfile.read(responseObject.toString()) else null
                mainScheduler.post {
                    if (accountSelectionIntent != null && accountSelectionIntent == connectionIntent.get()) {
                        if (selectedProfile == null) {
                            result.error("PROFILE_STORE_FAILED", "The selected account could not be loaded.", null)
                        } else {
                            controlClient.requestReconfigure(selectedProfile, result, accountSelection = true)
                        }
                    } else {
                        // Superseded selections were still durably saved. Do
                        // not resurrect them after a later select/disconnect.
                        result.success(catalog)
                    }
                }
            } catch (error: Exception) {
                mainScheduler.post {
                    result.error(
                        "PROFILE_STORE_FAILED",
                        "The Rust profile store rejected this operation.",
                        error.javaClass.simpleName,
                    )
                }
            } finally {
                lease?.close()
            }
        }
    }

    private fun identityCommand(
        command: String,
        id: String,
    ) {
        val request = JSONObject().put("command", command).put("profile_id", id)
        checkNotNull(engineBridge.applyProfileCommand(profileConfigPath, request.toString()))
    }

    private fun completeIdentityChanges(
        kind: String,
        ids: JSONArray,
    ): JSONObject {
        val request = JSONObject().put("command", "complete_identity_$kind").put("profile_ids", ids)
        return JSONObject(checkNotNull(engineBridge.applyProfileCommand(profileConfigPath, request.toString())))
    }

    // Only the Flutter catalog read may defer a remote release. Local
    // recovery and storage errors stay fatal. The next refresh retries
    // unacknowledged IDs, including after a process restart.
    private inline fun releaseForCatalog(
        catalogRead: Boolean,
        release: () -> Unit,
    ): Boolean =
        try {
            release()
            true
        } catch (error: InitialIdentityCoordinator.Failure) {
            if (!catalogRead || error.code != "INITIAL_IDENTITY_CLEANUP_REQUIRED") throw error
            false
        }

    private fun recoverPendingIdentityReplacements(
        catalog: JSONObject,
        catalogRead: Boolean = false,
    ): JSONObject {
        val pending = catalog.optJSONArray("pending_identity_replacements") ?: return catalog
        if (pending.length() == 0) return catalog

        val armed =
            buildSet {
                val values = catalog.optJSONArray("armed_identity_replacements") ?: JSONArray()
                for (index in 0 until values.length()) add(values.optString(index))
            }
        val restored = mutableListOf<String>()
        for (index in 0 until pending.length()) {
            val profileId = pending.getString(index)
            if (profileId in armed) {
                val encoded =
                    identityStore.get(
                        profileId,
                        SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY,
                    ) ?: throw IllegalStateException("Identity replacement rollback record is missing")
                try {
                    val rollback = IdentityReplacementRollbackCodec.decode(encoded)
                    try {
                        restorePreviousIdentity(profileId, rollback)
                        val released =
                            releaseForCatalog(catalogRead) {
                                releaseAbortedRegistration(profileId, rollback)
                                finishPendingUnbind(profileId)
                            }
                        if (!released) continue
                    } finally {
                        rollback.clear()
                    }
                } finally {
                    encoded.fill(0)
                }
            }
            restored += profileId
        }

        if (restored.isEmpty()) return catalog
        val response = completeIdentityChanges("replacements", JSONArray(restored))
        for (profileId in restored) {
            identityStore.delete(
                profileId,
                SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY,
            )
        }
        return response
    }

    private fun deleteStaleIdentityReplacementBackups(catalog: JSONObject) {
        val pending =
            buildSet {
                val values = catalog.optJSONArray("pending_identity_replacements") ?: JSONArray()
                for (index in 0 until values.length()) add(values.optString(index))
            }
        val profiles = catalog.optJSONArray("profiles") ?: JSONArray()
        for (index in 0 until profiles.length()) {
            val profileId = profiles.optJSONObject(index)?.optString("id").orEmpty()
            if (profileId.isNotBlank() && profileId !in pending) {
                val _ =
                    runCatching {
                        forgetCommittedRegistration(profileId)
                        identityStore.delete(
                            profileId,
                            SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY,
                        )
                    }
            }
        }
    }

    private fun listGeoRules(result: MethodChannel.Result) {
        if (!requireProfileEngine(result)) return
        runProfileCommand(
            flutterValueToJson(mapOf("command" to "list_geo_rules")),
            result,
            returnCatalog = true,
        )
    }

    private fun downloadGeoRules(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val country = call.argument<String>("country_code")
        if (country.isNullOrBlank()) {
            result.error("INVALID_ARGUMENT", "The country code is missing.", null)
            return
        }
        if (!requireProfileEngine(result)) return
        runProfileCommand(
            flutterValueToJson(
                mapOf(
                    "command" to "download_geo_rules",
                    "country_code" to country,
                ),
            ),
            result,
            returnCatalog = true,
        )
    }

    private fun updateAllGeoRules(result: MethodChannel.Result) {
        if (!requireProfileEngine(result)) return
        runProfileCommand(
            flutterValueToJson(mapOf("command" to "update_all_geo_rules")),
            result,
            returnCatalog = true,
        )
    }

    private fun checkForUpdates(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        if (!engineBridge.isLinked()) {
            result.error(
                "ENGINE_UNAVAILABLE",
                "The Rust update checker is not linked in this build.",
                null,
            )
            return
        }
        val manual = call.argument<Boolean>("manual") ?: true
        identityExecutor.execute {
            try {
                val update = maintenanceBridge.checkForUpdates(manual)
                mainScheduler.post { result.success(update) }
            } catch (error: Exception) {
                mainScheduler.post {
                    result.error(
                        AndroidMaintenance.updateCheckErrorCode(error),
                        "The GitHub release update check failed.",
                        error.javaClass.simpleName,
                    )
                }
            }
        }
    }

    private fun verifyUpdatePackage(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val arguments = updateArguments(call, result) ?: return
        identityExecutor.execute {
            try {
                activityCommands.verifyUpdatePackage(arguments)
                mainScheduler.post { result.success(null) }
            } catch (error: AndroidUpdateInstaller.UpdateException) {
                mainScheduler.post { result.error(error.code, error.message, null) }
            } catch (error: Exception) {
                mainScheduler.post {
                    result.error(
                        "UPDATE_PACKAGE_INVALID",
                        "Android could not verify the update package.",
                        error.javaClass.simpleName,
                    )
                }
            }
        }
    }

    private fun installUpdatePackage(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val arguments = updateArguments(call, result) ?: return
        activityCommands.installUpdatePackage(arguments, result)
    }

    private fun updateArguments(
        call: MethodCall,
        result: MethodChannel.Result,
    ): Map<String, Any?>? {
        val raw = call.arguments as? Map<*, *>
        if (raw == null || raw.keys.any { it !is String }) {
            result.error("INVALID_ARGUMENT", "The update package arguments are missing.", null)
            return null
        }
        @Suppress("UNCHECKED_CAST")
        return raw as Map<String, Any?>
    }

    private fun persistedReadFallback(
        result: MethodChannel.Result,
        scenario: Boolean,
    ): MethodChannel.Result {
        val generation = dataGeneration.get()
        return object : MethodChannel.Result {
            override fun success(value: Any?) = result.success(value)

            override fun notImplemented() = result.notImplemented()

            override fun error(
                code: String,
                message: String?,
                details: Any?,
            ) {
                if (code != "CONTROL_SERVICE_INACTIVE") {
                    result.error(code, message, details)
                    return
                }
                identityExecutor.execute {
                    val read =
                        runCatching {
                            check(generation == dataGeneration.get() && !controlClient.isClosed)
                            if (scenario) {
                                ScenarioFields.persistedOnly(
                                    requireNotNull(engineBridge.readPersistedScenarios(profileConfigPath)),
                                )
                            } else {
                                NetworkSettingsFields.persistedOnly(
                                    requireNotNull(engineBridge.readPersistedNetworkSettings(profileConfigPath)),
                                )
                            }
                        }
                    mainScheduler.post {
                        if (generation != dataGeneration.get() || controlClient.isClosed) {
                            result.error("ENGINE_REQUEST_CANCELLED", "The configuration read was retired.", null)
                        } else {
                            read.fold(
                                onSuccess = result::success,
                                onFailure = {
                                    result.error(
                                        if (scenario) "SCENARIO_UNCONFIRMED" else "NETWORK_SETTINGS_UNCONFIRMED",
                                        "Saved configuration could not be read.",
                                        null,
                                    )
                                },
                            )
                        }
                    }
                }
            }
        }
    }

    private fun saveNetworkSettings(
        request: String,
        result: MethodChannel.Result,
    ) {
        val intent = connectionIntent.get()
        val generation = dataGeneration.get()

        fun retired(): Boolean {
            if (intent == connectionIntent.get() && generation == dataGeneration.get() && !controlClient.isClosed) {
                return false
            }
            result.error("VPN_PERMISSION_CANCELLED", "The VPN settings request was cancelled.", null)
            return true
        }

        controlClient.requestNetworkSettings(
            request,
            object : MethodChannel.Result by result {
                override fun error(
                    code: String,
                    message: String?,
                    details: Any?,
                ) {
                    if (code != NetworkSettingsFields.VPN_PERMISSION_REQUIRED) {
                        result.error(code, message, details)
                        return
                    }
                    // Only this pre-commit rejection is safe to resubmit, once.
                    // A denial or a superseding Stop never touches the profile.
                    if (retired()) return
                    activityCommands.retryAfterValidation("vpn", result) {
                        if (!retired()) controlClient.requestNetworkSettings(request, result)
                    }
                }
            },
        )
    }

    private fun persistedEndpointSubscriptionFallback(result: MethodChannel.Result): MethodChannel.Result {
        val generation = dataGeneration.get()
        return object : MethodChannel.Result {
            override fun success(value: Any?) = result.success(value)

            override fun notImplemented() = result.notImplemented()

            override fun error(
                code: String,
                message: String?,
                details: Any?,
            ) {
                if (code != "CONTROL_SERVICE_INACTIVE") {
                    result.error(code, message, details)
                    return
                }
                identityExecutor.execute {
                    val read =
                        runCatching {
                            check(generation == dataGeneration.get() && !controlClient.isClosed)
                            NetworkSettingsFields.decodeObject(
                                requireNotNull(engineBridge.readPersistedEndpointSubscriptions(profileConfigPath)),
                            )
                        }
                    mainScheduler.post {
                        if (generation != dataGeneration.get() || controlClient.isClosed) {
                            result.error("ENGINE_REQUEST_CANCELLED", "The subscription read was retired.", null)
                        } else {
                            read.fold(
                                onSuccess = result::success,
                                onFailure = {
                                    result.error(
                                        "SUBSCRIPTION_STORAGE_UNAVAILABLE",
                                        "Saved endpoint subscriptions could not be read.",
                                        null,
                                    )
                                },
                            )
                        }
                    }
                }
            }
        }
    }

    /**
     * Mirrors verified Consumer entitlements into Rust storage, clearing a
     * value whose identity is no longer a valid Consumer license.
     * Subscription tiers are resolved from this value, so a downgrade or an
     * invalid identity must never keep a higher tier's binding usable.
     */
    private fun syncConsumerEntitlements(
        catalog: JSONObject = loadProfileCatalog(),
        onlyProfileId: String? = null,
    ): JSONObject {
        val profiles = catalog.optJSONArray("profiles") ?: return catalog
        for (index in 0 until profiles.length()) {
            val profile = profiles.optJSONObject(index) ?: continue
            val profileId = profile.optString("id")
            if (profileId.isBlank() || (onlyProfileId != null && profileId != onlyProfileId)) continue
            val provider = runCatching { storedIdentityProvider(profileId, profile) }.getOrNull() ?: continue
            if (provider.provider != "consumer") continue
            val desired =
                provider.entitlement
                    ?.takeIf { provider.valid && (it == "free" || it == "warp_plus") }
            val current = profile.optString("consumer_entitlement").takeIf { it.isNotEmpty() }
            if (current == desired) continue
            val refreshed =
                engineBridge.applyProfileCommand(
                    profileConfigPath,
                    JSONObject()
                        .put("command", "set_consumer_entitlement")
                        .put("profile_id", profileId)
                        .put("entitlement", desired ?: JSONObject.NULL)
                        .toString(),
                )
            if (onlyProfileId != null && refreshed != null) return JSONObject(refreshed)
        }
        return catalog
    }

    private fun consumerMetadataEntitlement(metadata: ByteArray?): String? =
        metadata
            ?.let { runCatching { JSONObject(it.toString(Charsets.UTF_8)).optString("entitlement") }.getOrNull() }
            ?.takeIf { it == "free" || it == "warp_plus" }

    /** Runs [action] on the main thread after a best-effort entitlement sync. */
    private fun afterEntitlementSync(
        result: MethodChannel.Result,
        action: () -> Unit,
    ) {
        val generation = dataGeneration.get()
        identityExecutor.execute {
            val _ = runCatching { syncConsumerEntitlements() }
            mainScheduler.post {
                if (generation != dataGeneration.get() || controlClient.isClosed) {
                    result.error("ENGINE_IPC_CLOSED", "The engine request was retired.", null)
                } else {
                    action()
                }
            }
        }
    }

    private fun clearAllData(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        if (call.argument<Boolean>("confirmed") != true) {
            result.error(
                "CONFIRMATION_REQUIRED",
                "Clear All Data requires an explicit confirmation.",
                null,
            )
            return
        }
        connectionIntent.incrementAndGet()
        dataGeneration.incrementAndGet()
        activityCommands.cancelPendingVpnConnection(
            "VPN_PERMISSION_CANCELLED",
            "The VPN connection request was cancelled while clearing local data.",
        )
        controlClient.requestClearAllData(result)
    }

    private fun hasIdentityMaterial(profileId: String): Boolean =
        SecureIdentityStore.Record.entries.any { record ->
            record != SecureIdentityStore.Record.PROXY_PASSWORD &&
                identityStore.get(profileId, record)?.also { it.fill(0) } != null
        }

    // Keep the acknowledgement until its corresponding local record is gone.
    // A retry can then finish a failed delete without releasing a device twice.
    private fun releaseDevice(
        profileId: String,
        secret: ByteArray,
    ) {
        val key = SecureIdentityStore.Record.RELEASE_ACK
        val ack = identityStore.get(profileId, key)
        val digest = MessageDigest.getInstance("SHA-256").digest(secret)
        try {
            if (ack != null && MessageDigest.isEqual(ack, digest)) return
            val released =
                try {
                    engineBridge.unbindConsumerWarp(secret)
                } catch (_: IOException) {
                    // JNI throws IOException on a failed release. Do not
                    // expose native error details or conflate vault I/O.
                    false
                }
            if (!released) throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_CLEANUP_REQUIRED")
            identityStore.putVerified(profileId, key, digest)
        } finally {
            ack?.fill(0)
            digest.fill(0)
        }
    }

    // Only a confirmed Rust commit may discard a staged registration without
    // releasing it. A lost reply can leave this local housekeeping unfinished.
    private fun forgetCommittedRegistration(profileId: String) {
        val key = SecureIdentityStore.Record.PENDING_LICENSE_REGISTRATION
        val staged = identityStore.get(profileId, key) ?: return
        try {
            val live = identityStore.get(profileId, SecureIdentityStore.Record.WARP_SECRET)
            try {
                check(live != null && staged.contentEquals(live))
                identityStore.delete(profileId, key)
            } finally {
                live?.fill(0)
            }
        } finally {
            staged.fill(0)
        }
    }

    // The pending journal (never a missing JNI reply) authorizes compensation.
    // The in-memory fallback also covers failure of the staging write itself.
    private fun releaseAbortedRegistration(
        profileId: String,
        previous: IdentityReplacementRollback?,
        fallback: ByteArray? = null,
    ): Boolean {
        val key = SecureIdentityStore.Record.PENDING_LICENSE_REGISTRATION
        val secret = fallback ?: identityStore.get(profileId, key) ?: return false
        try {
            if (!previous?.identity.contentEquals(secret)) {
                try {
                    releaseDevice(profileId, secret)
                } catch (error: Exception) {
                    if (fallback != null && identityStore.get(profileId, key)?.also { it.fill(0) } == null) {
                        // No live credential has been touched if staging failed.
                        identityStore.putVerified(profileId, SecureIdentityStore.Record.PENDING_CLEANUP_SECRET, secret)
                    }
                    throw error
                }
            }
            identityStore.delete(profileId, key)
            // Creation cleanup keeps the receipt until deleteIdentity removes
            // every live copy. A replacement already restored the old secret.
            if (previous != null) identityStore.delete(profileId, SecureIdentityStore.Record.RELEASE_ACK)
            return true
        } finally {
            if (fallback == null) secret.fill(0)
        }
    }

    private fun finishPendingUnbind(profileId: String) {
        val key = SecureIdentityStore.Record.PENDING_CLEANUP_SECRET
        val old = identityStore.get(profileId, key) ?: return
        try {
            val live = identityStore.get(profileId, SecureIdentityStore.Record.WARP_SECRET)
            try {
                // A failed local transition may already have restored the old record.
                if (live == null || !live.contentEquals(old)) {
                    releaseDevice(profileId, old)
                }
            } finally {
                live?.fill(0)
            }
            identityStore.delete(profileId, key)
            identityStore.delete(profileId, SecureIdentityStore.Record.RELEASE_ACK)
        } finally {
            old.fill(0)
        }
    }

    // Called only for accounts with a durable removal intent. A license
    // record is required; importing an existing device does not create one.
    private fun releaseRemovedLicense(profileId: String) {
        val license = identityStore.get(profileId, SecureIdentityStore.Record.LICENSE) ?: return
        license.fill(0)
        val metadata = identityStore.get(profileId, SecureIdentityStore.Record.IDENTITY_METADATA)
        try {
            if (metadata != null &&
                JSONObject(metadata.toString(Charsets.UTF_8)).getString("provider") != "consumer"
            ) {
                return
            }
        } finally {
            metadata?.fill(0)
        }
        val secret = identityStore.get(profileId, SecureIdentityStore.Record.WARP_SECRET) ?: return
        try {
            releaseDevice(profileId, secret)
            identityStore.delete(profileId, SecureIdentityStore.Record.LICENSE)
        } finally {
            secret.fill(0)
        }
    }

    private fun releaseRemovedIdentity(
        profileId: String,
        abortedCreation: Boolean,
    ) {
        finishPendingUnbind(profileId)
        if (abortedCreation && releaseAbortedRegistration(profileId, null)) return
        // Older versions had only the live license and device records.
        releaseRemovedLicense(profileId)
    }

    private fun cleanupInitialEntitlements() {
        val catalog = recoverPendingIdentityReplacements(loadProfileCatalog())
        for (kind in listOf("deletions", "creations")) {
            val pending = catalog.optJSONArray("pending_identity_$kind") ?: continue
            for (index in 0 until pending.length()) {
                releaseRemovedIdentity(pending.getString(index), kind == "creations")
            }
        }
        val profiles = catalog.getJSONArray("profiles")
        for (index in 0 until profiles.length()) {
            val profileId = profiles.getJSONObject(index).getString("id")
            val encoded = identityStore.get(profileId, SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE)
            if (encoded == null) {
                finishPendingUnbind(profileId)
                continue
            }
            var secret: ByteArray? = null
            var candidate: InitialIdentityCandidate? = null
            try {
                secret = identityStore.get(profileId, SecureIdentityStore.Record.PENDING_CLEANUP_SECRET)
                if (secret == null) {
                    candidate = InitialIdentityCandidate.decode(encoded)
                    if (candidate.license != null) secret = candidate.identity.clone()
                }
                if (secret != null) {
                    releaseDevice(profileId, secret)
                    identityStore.delete(profileId, SecureIdentityStore.Record.PENDING_CLEANUP_SECRET)
                }
            } finally {
                encoded.fill(0)
                secret?.fill(0)
                candidate?.close()
            }
        }
    }

    private fun readInitialIdentityCatalog(profileId: String): JSONObject =
        JSONObject(
            engineBridge.applyProfileCommand(
                profileConfigPath,
                JSONObject().put("command", "get_initial_identity_state").put("profile_id", profileId).toString(),
            )
                ?: throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_STATE_FAILED"),
        )

    private fun requireInitialIdentityFence(
        request: InitialIdentityCoordinator.Request,
        generation: Long,
    ) {
        if (generation != dataGeneration.get() ||
            controlClient.isClosed
        ) {
            throw InitialIdentityCoordinator.Failure("ENGINE_REQUEST_CANCELLED")
        }
        val catalog = readInitialIdentityCatalog(request.profileId)
        val operation = catalog.optJSONObject("initial_identity_operation")
        if (catalog.optString("active_profile_id") != request.profileId ||
            operation?.optString("operation_id") != request.operationId ||
            operation.optString("profile_id") != request.profileId || operation.optString("phase") != "pending"
        ) {
            throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_SUPERSEDED")
        }
    }

    private fun candidateRecordsMatch(
        candidate: InitialIdentityCandidate,
        writeMissing: Boolean,
    ): Boolean {
        for ((record, expected) in listOf(
            SecureIdentityStore.Record.WARP_SECRET to candidate.identity,
            SecureIdentityStore.Record.IDENTITY_METADATA to candidate.metadata,
            SecureIdentityStore.Record.LICENSE to candidate.license,
        )) {
            val actual = identityStore.get(candidate.request.profileId, record)
            try {
                if (actual == null && expected != null &&
                    writeMissing
                ) {
                    identityStore.putVerified(candidate.request.profileId, record, expected)
                } else if (actual == null && expected == null) {
                    continue
                } else if (actual == null || expected == null || !actual.contentEquals(expected)) {
                    return false
                }
            } finally {
                actual?.fill(0)
            }
        }
        return true
    }

    private fun recoverInitialIdentityCandidate(
        request: InitialIdentityCoordinator.Request,
        catalog: JSONObject,
        commit: (JSONObject) -> Unit,
    ): Boolean {
        val bytes =
            identityStore.get(request.profileId, SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE) ?: return false
        try {
            InitialIdentityCandidate.decode(bytes).use { candidate ->
                val operation = catalog.optJSONObject("initial_identity_operation")
                val intent = candidate.request
                val organization = operation?.optString("organization")?.takeIf { it.isNotEmpty() && it != "null" }
                if (intent.operationId != request.operationId || intent.profileId != request.profileId ||
                    operation?.optString("operation_id") != intent.operationId ||
                    operation.optString("profile_id") != intent.profileId ||
                    operation.optString("method") != intent.method || organization != intent.organization ||
                    catalog.optString("active_profile_id") != request.profileId ||
                    engineBridge.validateWarpSecret(candidate.identity) != warpSecretOkCode
                ) {
                    throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_REPAIR_REQUIRED")
                }
                val metadata = JSONObject(candidate.metadata.toString(Charsets.UTF_8))
                if (metadata.optInt("version") != 1 ||
                    (
                        intent.method == "zeroTrust" &&
                            (
                                metadata.optString("provider") != "zero_trust" ||
                                    metadata.optString("organization") != intent.organization
                            )
                    ) ||
                    (intent.method != "zeroTrust" && metadata.optString("provider") != "consumer")
                ) {
                    throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_REPAIR_REQUIRED")
                }
                when (operation.optString("phase")) {
                    "pending" -> {
                        val recoveryGeneration = dataGeneration.get()
                        val completion = recoveredCompletion(candidate)
                        if (identityStore
                                .get(
                                    request.profileId,
                                    SecureIdentityStore.Record.PENDING_CLEANUP_SECRET,
                                )?.also { it.fill(0) } !=
                            null
                        ) {
                            throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_REPAIR_REQUIRED")
                        }
                        requireInitialIdentityFence(intent, recoveryGeneration)
                        if (!candidateRecordsMatch(
                                candidate,
                                writeMissing = true,
                            )
                        ) {
                            throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_REPAIR_REQUIRED")
                        }
                        requireInitialIdentityFence(intent, recoveryGeneration)
                        commit(completion)
                    }

                    "completed" -> {
                        if (!candidateRecordsMatch(candidate, writeMissing = false) ||
                            !initialIdentityReady(catalog, request.profileId)
                        ) {
                            throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_REPAIR_REQUIRED")
                        }
                    }

                    else -> {
                        throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_REPAIR_REQUIRED")
                    }
                }
                val _ =
                    runCatching {
                        identityStore.delete(
                            request.profileId,
                            SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE,
                        )
                    }
                return true
            }
        } finally {
            bytes.fill(0)
        }
    }

    /**
     * What a recovered candidate commits: its stored endpoints, plus the tier its
     * metadata recorded. The commit writes the tier with the binding, so a tier
     * the candidate does not know clears any older one.
     */
    private fun recoveredCompletion(candidate: InitialIdentityCandidate): JSONObject {
        val completion = JSONObject(candidate.endpoints.toString())
        consumerMetadataEntitlement(candidate.metadata)?.let { completion.put("entitlement", it) }
        return completion
    }

    private fun initialIdentityReady(
        catalog: JSONObject,
        profileId: String,
    ): Boolean {
        if (catalog.optString("active_profile_id") != profileId) return false
        val candidateBytes = identityStore.get(profileId, SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE)
        try {
            if (candidateBytes != null) {
                InitialIdentityCandidate.decode(candidateBytes).use { candidate ->
                    if (!candidateRecordsMatch(candidate, writeMissing = false)) return false
                }
            }
        } finally {
            candidateBytes?.fill(0)
        }
        val cleanup = identityStore.get(profileId, SecureIdentityStore.Record.PENDING_CLEANUP_SECRET)
        try {
            if (cleanup != null) return false
        } finally {
            cleanup?.fill(0)
        }
        if (listOf(
                "pending_identity_deletions",
                "pending_identity_creations",
                "pending_identity_replacements",
                "armed_identity_replacements",
            ).any { key ->
                val entries = catalog.optJSONArray(key) ?: return@any false
                (0 until entries.length()).any { entries.optString(it) == profileId }
            }
        ) {
            return false
        }
        val profile = profileFromCatalog(catalog, profileId)
        val provider = storedIdentityProvider(profileId, profile)
        if (provider.provider == "zeroTrust" && profile.optString("identity_provider") != "zero_trust") return false
        appendIdentityStatuses(catalog)
        val states = catalog.getJSONArray("identity_statuses")
        return (0 until states.length()).any {
            val state = states.getJSONObject(it)
            state.optString("profile_id") == profileId && state.optString("state") == "ready"
        }
    }

    private fun getInitialIdentityState(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val profileId = call.argument<String>("profile_id")?.let(::canonicalAccountId)
        if (profileId.isNullOrBlank()) {
            result.error("INVALID_ARGUMENT", "The initial account identifier is missing.", null)
            return
        }
        try {
            initialIdentityStateExecutor.execute {
                try {
                    val state = initialIdentityCoordinator.status(profileId)
                    mainScheduler.post { result.success(state) }
                } catch (_: Exception) {
                    mainScheduler.post {
                        result.error(
                            "INITIAL_IDENTITY_STATE_FAILED",
                            "The initial account state is unavailable.",
                            null,
                        )
                    }
                }
            }
        } catch (_: Exception) {
            result.error("INITIAL_IDENTITY_STATE_FAILED", "The initial account state is unavailable.", null)
        }
    }

    private fun initializeIdentity(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val operationId = call.argument<String>("operation_id")?.let(::canonicalAccountId)
        val profileId = call.argument<String>("profile_id")?.let(::canonicalAccountId)
        val method = call.argument<String>("method")
        val team = call.argument<String>("team_name")?.trim()?.lowercase(Locale.ROOT)
        if (call.argument<Boolean>("terms_accepted") != true) {
            result.error("TERMS_NOT_ACCEPTED", "Cloudflare terms must be accepted before registration.", null)
            return
        }
        if (operationId == null || profileId == null || method == null ||
            runCatching {
                UUID.fromString(operationId)
                UUID.fromString(profileId)
            }.isFailure ||
            method !in setOf("register", "registerWithLicense", "zeroTrust", "importConfig")
        ) {
            result.error("INVALID_ARGUMENT", "The initial account request is malformed.", null)
            return
        }
        val resumeOnly = call.argument<Boolean>("resume_only") ?: false
        val configuration = call.argument<ByteArray>("configuration")
        if ((method == "importConfig") != (configuration != null) || (method == "importConfig" && resumeOnly)) {
            // Only an import carries a file, and a resume never does.
            configuration?.fill(0)
            result.error("INVALID_ARGUMENT", "The initial account request is malformed.", null)
            return
        }
        if (configuration != null && configuration.isEmpty()) {
            result.error("IMPORT_FILE_REQUIRED", "Select a config.json file to import.", null)
            return
        }
        if (!engineBridge.isLinked()) {
            configuration?.fill(0)
            result.error("ENGINE_UNAVAILABLE", "The Rust identity engine is not linked in this build.", null)
            return
        }
        val generation = dataGeneration.get()
        val plannedRequest =
            InitialIdentityCoordinator.Request(
                operationId,
                profileId,
                method,
                if (method ==
                    "zeroTrust"
                ) {
                    team
                } else {
                    null
                },
                resumeOnly = resumeOnly,
            )
        try {
            identityExecutor.execute {
                var imported: ImportedIdentity? = null
                try {
                    if (generation != dataGeneration.get() || controlClient.isClosed) {
                        throw InitialIdentityCoordinator.Failure("ENGINE_REQUEST_CANCELLED")
                    }
                    // The file is read before any journal is reserved, so a bad file leaves
                    // no failed record behind. Its account type picks the journal's label.
                    val request =
                        if (configuration != null) {
                            val parsed = importUpstreamIdentity(configuration, team.orEmpty(), null)
                            imported = parsed
                            plannedRequest.copy(
                                method = parsed.journalMethod,
                                organization = parsed.organization,
                                imported = true,
                            )
                        } else {
                            plannedRequest
                        }
                    val state =
                        initialIdentityCoordinator.initialize(request) { commit ->
                            registerInitialIdentity(call, request, generation, commit, imported)
                        }
                    mainScheduler.post { result.success(state) }
                } catch (error: Exception) {
                    val code =
                        (error as? InitialIdentityCoordinator.Failure)?.code
                            ?: (error as? ImportFailure)?.code
                            ?: "INITIAL_IDENTITY_STATE_FAILED"
                    mainScheduler.post {
                        result.error(
                            code,
                            "The initial account could not be initialized safely.",
                            null,
                        )
                    }
                } finally {
                    imported?.close()
                    configuration?.fill(0)
                }
            }
        } catch (_: Exception) {
            configuration?.fill(0)
            result.error("INITIAL_IDENTITY_STATE_FAILED", "The initial account operation is unavailable.", null)
        }
    }

    /**
     * Stores and commits the first account. [imported] is a validated
     * `config.json` (its journal label is already in [request]); without it the
     * account is registered with Cloudflare. An import never registers a device,
     * so nothing is remote to clean up when it fails locally.
     */
    private fun registerInitialIdentity(
        call: MethodCall,
        request: InitialIdentityCoordinator.Request,
        generation: Long,
        commit: (JSONObject) -> Unit,
        imported: ImportedIdentity? = null,
    ) {
        var identity: ByteArray? = null
        var metadata: ByteArray? = null
        var licenseBytes: ByteArray? = null
        var stored = false
        var remoteRegistered = false
        val useP384 = call.argument<Boolean>("use_p384") == true
        val completion = JSONObject()
        try {
            if (request.method == "registerWithLicense" && call.argument<String>("license_key").isNullOrBlank()) {
                throw InitialIdentityCoordinator.Failure("INVALID_LICENSE_KEY")
            }
            if (imported == null && request.method == "zeroTrust" &&
                (request.organization.isNullOrBlank() || call.argument<String>("callback_uri").isNullOrBlank())
            ) {
                throw InitialIdentityCoordinator.Failure("ZERO_TRUST_LOGIN_REQUIRED")
            }
            val locale = call.argument<String>("locale")?.replace('-', '_') ?: Locale.getDefault().toString()
            when {
                imported != null -> {
                    identity = imported.warpSecret.clone()
                    metadata = imported.metadata.clone()
                    if (imported.zeroTrust) {
                        completion
                            .put("endpoint_ipv4", checkNotNull(imported.endpointIpv4))
                            .put("endpoint_ipv6", checkNotNull(imported.endpointIpv6))
                    } else {
                        imported.putConsumerEndpointsInto(completion)
                    }
                }

                request.method == "zeroTrust" -> {
                    val envelopeBytes =
                        engineBridge.registerZeroTrustWarp(
                            locale,
                            request.organization!!,
                            call.argument<String>("callback_uri")!!,
                            useP384,
                        )
                            ?: throw IllegalStateException("Registration returned no identity")
                    remoteRegistered = true
                    try {
                        val envelope = JSONObject(envelopeBytes.toString(Charsets.UTF_8))
                        identity = envelope.getString("warp_secret").toByteArray(Charsets.UTF_8)
                        metadata = envelope.getString("identity_metadata").toByteArray(Charsets.UTF_8)
                        completion
                            .put("endpoint_ipv4", envelope.getString("endpoint_v4"))
                            .put("endpoint_ipv6", envelope.getString("endpoint_v6"))
                    } finally {
                        envelopeBytes.fill(0)
                    }
                }

                request.method == "registerWithLicense" -> {
                    val license = call.argument<String>("license_key")!!.trim()
                    licenseBytes = license.toByteArray(Charsets.UTF_8)
                    identity = engineBridge.registerConsumerWarpWithLicense(locale, license, useP384)
                        ?: throw IllegalStateException("Registration returned no identity")
                    remoteRegistered = true
                    metadata = consumerIdentityMetadata(identity)
                }

                else -> {
                    identity = engineBridge.registerConsumerWarp(locale, useP384)
                        ?: throw IllegalStateException("Registration returned no identity")
                    metadata = consumerIdentityMetadata(identity)
                }
            }
            if (imported == null && request.method != "zeroTrust") {
                // The commit writes the tier with the binding, as the desktop engine does.
                consumerMetadataEntitlement(metadata)?.let { completion.put("entitlement", it) }
            }
            remoteRegistered = imported == null
            requireInitialIdentityFence(request, generation)
            val verifiedIdentity = checkNotNull(identity)
            if (engineBridge.validateWarpSecret(verifiedIdentity) != warpSecretOkCode) {
                throw InitialIdentityCoordinator.Failure("IDENTITY_INVALID")
            }
            // A first initialization never backs up or replaces an existing account.
            if (hasIdentityMaterial(request.profileId)) {
                throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_REPAIR_REQUIRED")
            }
            stored = true
            val encoded =
                InitialIdentityCandidate(
                    request,
                    verifiedIdentity,
                    checkNotNull(metadata),
                    licenseBytes,
                    completion,
                ).encode()
            try {
                identityStore.putVerified(
                    request.profileId,
                    SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE,
                    encoded,
                )
            } finally {
                encoded.fill(0)
            }
            identityStore.putVerified(request.profileId, SecureIdentityStore.Record.WARP_SECRET, verifiedIdentity)
            identityStore.putVerified(request.profileId, SecureIdentityStore.Record.IDENTITY_METADATA, metadata)
            licenseBytes?.let { identityStore.putVerified(request.profileId, SecureIdentityStore.Record.LICENSE, it) }
            requireInitialIdentityFence(request, generation)
            commit(completion)
            val _ =
                runCatching {
                    identityStore.delete(
                        request.profileId,
                        SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE,
                    )
                }
        } catch (error: Exception) {
            if ((error as? InitialIdentityCoordinator.Failure)?.uncertain == true) throw error
            val remoteCleanupFailed =
                request.method == "registerWithLicense" && remoteRegistered && identity != null &&
                    !runCatching { engineBridge.unbindConsumerWarp(checkNotNull(identity)) }.getOrDefault(false)
            if (stored) {
                for (record in listOf(
                    SecureIdentityStore.Record.WARP_SECRET,
                    SecureIdentityStore.Record.IDENTITY_METADATA,
                    SecureIdentityStore.Record.LICENSE,
                )) {
                    val expected =
                        when (record) {
                            SecureIdentityStore.Record.WARP_SECRET -> identity
                            SecureIdentityStore.Record.IDENTITY_METADATA -> metadata
                            else -> licenseBytes
                        }
                    val _ =
                        runCatching {
                            val actual = identityStore.get(request.profileId, record)
                            try {
                                if (actual != null && expected != null &&
                                    actual.contentEquals(expected)
                                ) {
                                    identityStore.delete(request.profileId, record)
                                }
                            } finally {
                                actual?.fill(0)
                            }
                        }
                }
                if (!remoteCleanupFailed) {
                    val _ =
                        runCatching {
                            identityStore.delete(
                                request.profileId,
                                SecureIdentityStore.Record.INITIAL_IDENTITY_CANDIDATE,
                            )
                        }
                }
            }
            if (remoteCleanupFailed) {
                val _ =
                    runCatching {
                        identityStore.putVerified(
                            request.profileId,
                            SecureIdentityStore.Record.PENDING_CLEANUP_SECRET,
                            checkNotNull(identity),
                        )
                    }
            }
            if (remoteCleanupFailed) throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_COMMIT_FAILED")
            val code =
                (error as? InitialIdentityCoordinator.Failure)?.code ?: when {
                    // Nothing was registered remotely: a failure here is purely local.
                    imported != null -> {
                        "INITIAL_IDENTITY_COMMIT_FAILED"
                    }

                    request.method == "zeroTrust" -> {
                        zeroTrustErrorCode(error, remoteRegistered)
                    }

                    remoteRegistered -> {
                        "INITIAL_IDENTITY_COMMIT_FAILED"
                    }

                    request.method == "registerWithLicense" -> {
                        consumerRegistrationErrorCode(error, withLicense = true)
                    }

                    else -> {
                        "REGISTRATION_FAILED"
                    }
                }
            throw InitialIdentityCoordinator.Failure(code)
        } finally {
            identity?.fill(0)
            metadata?.fill(0)
            licenseBytes?.fill(0)
        }
    }

    private fun provisionIdentity(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        if (call.argument<Boolean>("terms_accepted") != true) {
            result.error(
                "TERMS_NOT_ACCEPTED",
                "Cloudflare terms must be accepted before WARP identity registration.",
                null,
            )
            return
        }
        val profileId = call.argument<String>("profile_id")?.let(::canonicalAccountId) ?: defaultIdentityProfile
        val method = call.argument<String>("method") ?: "register"
        val licenseKey = call.argument<String>("license_key")?.trim()
        val team = call.argument<String>("team_name")?.trim()?.lowercase(Locale.ROOT)
        val callbackUri = call.argument<String>("callback_uri")
        val configuration = call.argument<ByteArray>("configuration")
        if (method !in setOf("register", "registerWithLicense", "zeroTrust", "importConfig") ||
            (method == "importConfig") != (configuration != null)
        ) {
            // Only an import carries a file.
            configuration?.fill(0)
            result.error("INVALID_ARGUMENT", "The identity request is malformed.", null)
            return
        }
        if (configuration != null && configuration.isEmpty()) {
            result.error("IMPORT_FILE_REQUIRED", "Select a config.json file to import.", null)
            return
        }
        if (method == "registerWithLicense" && licenseKey.isNullOrBlank()) {
            result.error("INVALID_LICENSE_KEY", "A WARP License Key is required.", null)
            return
        }
        if (
            method == "zeroTrust" &&
            (team.isNullOrBlank() || callbackUri.isNullOrBlank() || callbackUri.length > 64 * 1024)
        ) {
            result.error(
                "ZERO_TRUST_CALLBACK_INVALID",
                "Start the organization login again or paste its complete callback URL.",
                null,
            )
            return
        }
        if (!engineBridge.isLinked()) {
            configuration?.fill(0)
            result.error(
                "ENGINE_UNAVAILABLE",
                "The Rust identity engine is not linked in this build.",
                null,
            )
            return
        }

        installIdentity(call, result, profileId, method, licenseKey, team, callbackUri, configuration)
    }

    private fun createProfileWithIdentity(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        val arguments =
            call.arguments as? Map<*, *> ?: run {
                result.error("INVALID_ARGUMENT", "The profile identity request is malformed.", null)
                return
            }
        val profile = arguments["profile"] as? Map<*, *>
        val profileId = (profile?.get("id") as? String)?.let(::canonicalAccountId)
        val method = arguments["method"] as? String
        val licenseKey = (arguments["license_key"] as? String)?.trim()
        val team = (arguments["team_name"] as? String)?.trim()?.lowercase(Locale.ROOT)
        val callbackUri = arguments["callback_uri"] as? String
        val configuration = arguments["configuration"] as? ByteArray
        if (
            profile == null ||
            profileId.isNullOrBlank() ||
            method !in setOf("register", "registerWithLicense", "zeroTrust", "importConfig") ||
            // Only an import carries a file.
            (method == "importConfig") != (configuration != null) ||
            (method == "registerWithLicense" && licenseKey.isNullOrBlank()) ||
            (
                method == "zeroTrust" &&
                    (
                        team.isNullOrBlank() ||
                            callbackUri.isNullOrBlank() ||
                            callbackUri.length > 64 * 1024
                    )
            ) ||
            arguments["terms_accepted"] != true
        ) {
            configuration?.fill(0)
            result.error("INVALID_ARGUMENT", "The profile identity request is malformed.", null)
            return
        }
        if (configuration != null && configuration.isEmpty()) {
            result.error("IMPORT_FILE_REQUIRED", "Select a config.json file to import.", null)
            return
        }
        if (!engineBridge.isLinked()) {
            configuration?.fill(0)
            result.error("ENGINE_UNAVAILABLE", "The Rust identity engine is not linked.", null)
            return
        }

        installIdentity(
            call,
            result,
            profileId,
            checkNotNull(method),
            licenseKey,
            team,
            callbackUri,
            configuration,
            creating = profile,
        )
    }

    // Account creation, repair, and license changes share the same journal.
    // A registered device and its predecessor have different cleanup owners.
    private fun installIdentity(
        call: MethodCall,
        result: MethodChannel.Result,
        profileId: String,
        method: String,
        licenseKey: String?,
        team: String? = null,
        callbackUri: String? = null,
        configuration: ByteArray? = null,
        creating: Map<*, *>? = null,
        licenseChange: Boolean = false,
    ) {
        val replacing = creating == null
        val useP384 = !licenseChange && call.argument<Boolean>("use_p384") == true
        val generation = dataGeneration.get()
        identityExecutor.execute {
            var lease: AutoCloseable? = null
            var imported: ImportedIdentity? = null
            var previous: IdentityReplacementRollback? = null
            var secret: ByteArray? = null
            var metadata: ByteArray? = null
            var license: ByteArray? = null
            var endpointIps: ZeroTrustEndpointIps? = null
            var prepared = false
            var registered = false
            var registering = false
            var commitAttempted = false
            var committed = false
            try {
                lease = initialIdentityLease() ?: throw InitialIdentityCoordinator.Failure("INITIAL_IDENTITY_BUSY")
                val provider = if (replacing) identityProvisioningBoundary(profileId) else null
                if (provider != null && !provider.valid && !provider.repairable) {
                    throw IllegalStateException("Stored identity metadata is invalid")
                }
                if (configuration != null) {
                    if (replacing) requireNoHealthyIdentity(profileId)
                    imported = importUpstreamIdentity(configuration, team.orEmpty(), provider)
                }
                val zeroTrust = imported?.zeroTrust ?: (method == "zeroTrust")
                val organization = imported?.organization ?: team
                if (provider != null) {
                    val expected = if (zeroTrust) "zeroTrust" else "consumer"
                    if (provider.provider != expected || (zeroTrust && provider.organization != organization)) {
                        throw UnsupportedOperationException("Identity provider change is unsupported")
                    }
                }
                if (replacing) {
                    previous = readRollback(profileId)
                    if (licenseChange) check(provider?.valid == true && previous.identity != null)
                } else {
                    check(!hasIdentityMaterial(profileId)) { "Unfinished account creation" }
                }
                check(generation == dataGeneration.get())
                // Reserve the ID before registering. A duplicate or busy ID must
                // never leave a device with nowhere to persist its retry record.
                val begin = if (replacing) "begin_identity_replacement" else "begin_identity_creation"
                identityCommand(begin, profileId)
                prepared = true
                if (previous != null) {
                    finishPendingUnbind(profileId)
                    // A committed operation may have lost its reply. Rust has
                    // just accepted a fresh intent, so the old candidate is live.
                    forgetCommittedRegistration(profileId)
                    val rollback =
                        IdentityReplacementRollbackCodec.encode(previous.identity, previous.metadata, previous.license)
                    try {
                        identityStore.putVerified(
                            profileId,
                            SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY,
                            rollback,
                        )
                    } finally {
                        rollback.fill(0)
                    }
                    identityCommand("arm_identity_replacement", profileId)
                }

                val locale =
                    call
                        .argument<String>("locale")
                        ?.replace('-', '_')
                        ?.takeIf { it.isNotBlank() }
                        ?: Locale.getDefault().toString()
                when {
                    imported != null -> {
                        secret = imported.warpSecret.clone()
                        metadata = imported.metadata.clone()
                        if (imported.zeroTrust) {
                            endpointIps =
                                ZeroTrustEndpointIps(
                                    ipv4 = checkNotNull(imported.endpointIpv4),
                                    ipv6 = checkNotNull(imported.endpointIpv6),
                                )
                        }
                    }

                    zeroTrust -> {
                        registering = true
                        val envelopeBytes =
                            engineBridge.registerZeroTrustWarp(locale, team!!, callbackUri!!, useP384)
                                ?: throw IllegalStateException("Rust Zero Trust registration returned no identity")
                        registered = true
                        try {
                            val envelope = JSONObject(envelopeBytes.toString(Charsets.UTF_8))
                            secret = envelope.getString("warp_secret").toByteArray(Charsets.UTF_8)
                            metadata = envelope.getString("identity_metadata").toByteArray(Charsets.UTF_8)
                            endpointIps =
                                ZeroTrustEndpointIps(
                                    ipv4 = envelope.getString("endpoint_v4"),
                                    ipv6 = envelope.getString("endpoint_v6"),
                                )
                        } finally {
                            envelopeBytes.fill(0)
                        }
                    }

                    else -> {
                        registering = true
                        secret =
                            if (method == "registerWithLicense") {
                                license = licenseKey!!.toByteArray(Charsets.UTF_8)
                                engineBridge.registerConsumerWarpWithLicense(locale, licenseKey, useP384)
                            } else {
                                engineBridge.registerConsumerWarp(locale, useP384)
                            } ?: throw IllegalStateException("Rust registration returned no identity")
                        registered = true
                        if (license != null) {
                            identityStore.putVerified(
                                profileId,
                                SecureIdentityStore.Record.PENDING_LICENSE_REGISTRATION,
                                secret,
                            )
                        }
                        metadata = consumerIdentityMetadata(secret)
                    }
                }

                check(generation == dataGeneration.get())
                val profile =
                    if (creating != null) {
                        JSONObject(creating).put("id", profileId)
                    } else {
                        loadProfile(profileId)
                    }
                if (replacing) {
                    val current =
                        if (provider == null) {
                            profileIdentityBinding(profile)
                        } else {
                            storedIdentityProvider(profileId, profile)
                        }
                    check(current == provider) { "Identity provider boundary changed during registration" }
                }
                if (registered && !zeroTrust && previous?.license != null && previous.identity != null) {
                    // After a crash the armed rollback restores this secret.
                    // Only a committed replacement can release the old device.
                    identityStore.putVerified(
                        profileId,
                        SecureIdentityStore.Record.PENDING_CLEANUP_SECRET,
                        previous.identity,
                    )
                }
                identityStore.putVerified(profileId, SecureIdentityStore.Record.WARP_SECRET, secret)
                identityStore.putVerified(profileId, SecureIdentityStore.Record.IDENTITY_METADATA, metadata)
                if (license != null) {
                    identityStore.putVerified(profileId, SecureIdentityStore.Record.LICENSE, license)
                } else if (replacing) {
                    identityStore.delete(profileId, SecureIdentityStore.Record.LICENSE)
                }

                endpointIps?.applyTo(profile)
                val command = if (replacing) "commit_identity_replacement" else "commit_profile_with_identity"
                val commit =
                    JSONObject()
                        .put("command", command)
                        .put("profile", profile)
                        .put("identity_provider", if (zeroTrust) "zero_trust" else "consumer")
                if (zeroTrust) {
                    commit.put("organization", organization)
                } else {
                    imported?.putConsumerEndpointsInto(commit)
                    consumerMetadataEntitlement(metadata)?.let { commit.put("entitlement", it) }
                }
                check(generation == dataGeneration.get())
                commitAttempted = true
                val response =
                    engineBridge.applyProfileCommand(profileConfigPath, commit.toString())
                        ?: throw IllegalStateException("Rust did not commit the identity")
                committed = true
                val catalog =
                    if (replacing) {
                        null
                    } else {
                        runCatching { flutterCatalog(JSONObject(response)) }
                            .recoverCatching { flutterCatalog(loadProfileCatalog()) }
                            .getOrThrow()
                    }
                mainScheduler.post { result.success(catalog) }
            } catch (error: Exception) {
                val outcome =
                    when {
                        committed -> IdentityCommit.VISIBLE
                        commitAttempted -> identityCommit(profileId, replacing)
                        else -> IdentityCommit.PENDING
                    }
                committed = outcome == IdentityCommit.VISIBLE
                val rollbackError =
                    if (prepared && outcome == IdentityCommit.PENDING) {
                        runCatching {
                            if (previous != null) restorePreviousIdentity(profileId, previous)
                            if (license != null && secret != null) {
                                releaseAbortedRegistration(profileId, previous, secret)
                            }
                            if (replacing) {
                                if (registered) finishPendingUnbind(profileId)
                                completeIdentityChanges("replacements", JSONArray().put(profileId))
                                identityStore.delete(profileId, SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY)
                            } else {
                                identityStore.deleteIdentity(profileId)
                                completeIdentityChanges("creations", JSONArray().put(profileId))
                            }
                        }.exceptionOrNull()
                    } else {
                        null
                    }
                val code =
                    when {
                        error is ImportFailure -> error.code
                        error is InitialIdentityCoordinator.Failure -> error.code
                        rollbackError is InitialIdentityCoordinator.Failure -> rollbackError.code
                        error is UnsupportedOperationException && licenseChange -> "IDENTITY_OPERATION_UNSUPPORTED"
                        error is UnsupportedOperationException && !registered -> "IDENTITY_PROVIDER_CHANGE_UNSUPPORTED"
                        outcome != IdentityCommit.PENDING -> "PROFILE_STORE_FAILED"
                        method == "zeroTrust" -> zeroTrustErrorCode(error, registered)
                        registered || !registering -> "PROFILE_STORE_FAILED"
                        licenseChange && method == "register" -> "LICENSE_UNBIND_FAILED"
                        else -> consumerRegistrationErrorCode(error, withLicense = method == "registerWithLicense")
                    }
                mainScheduler.post {
                    result.error(
                        code,
                        if (committed) {
                            "The account was saved, but the account list could not be read."
                        } else {
                            identityProvisioningErrorMessage(code)
                        },
                        error.javaClass.simpleName,
                    )
                }
            } finally {
                if (committed) {
                    // Never roll back a committed identity. Any failed cleanup
                    // retains its own encrypted record for the next attempt.
                    val _ =
                        runCatching {
                            if (license != null) {
                                identityStore.delete(profileId, SecureIdentityStore.Record.PENDING_LICENSE_REGISTRATION)
                            }
                            if (replacing) {
                                identityStore.delete(profileId, SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY)
                                finishPendingUnbind(profileId)
                            }
                        }
                }
                previous?.clear()
                secret?.fill(0)
                metadata?.fill(0)
                license?.fill(0)
                imported?.close()
                configuration?.fill(0)
                lease?.close()
            }
        }
    }

    /** `ready`, `missing`, or `invalid`: what the account's stored credentials allow. */
    private fun identityState(
        profileId: String,
        provider: StoredIdentityProvider,
        zeroTrustEndpointReady: Boolean,
        status: JSONObject? = null,
    ): String {
        if (profileId.isBlank()) return "invalid"
        var identity: ByteArray? = null
        return try {
            identity = identityStore.get(profileId, SecureIdentityStore.Record.WARP_SECRET)
            when {
                identity == null -> {
                    "missing"
                }

                engineBridge.validateWarpSecret(identity) == warpSecretOkCode &&
                    provider.valid &&
                    (provider.provider != "zeroTrust" || zeroTrustEndpointReady) -> {
                    if (status != null && provider.provider == "zeroTrust") {
                        val assignment =
                            runCatching {
                                engineBridge.inspectWarpSecret(identity)?.let(WarpAddressAssignment::parse)
                            }.getOrNull()
                        if (assignment != null) {
                            status.put("assigned_ipv4", assignment.ipv4.hostAddress)
                            status.put("assigned_ipv6", assignment.ipv6.hostAddress)
                        }
                    }
                    "ready"
                }

                else -> {
                    "invalid"
                }
            }
        } catch (_: Exception) {
            "invalid"
        } finally {
            identity?.fill(0)
        }
    }

    private fun appendIdentityStatuses(catalog: JSONObject) {
        val statuses = JSONArray()
        val pending = catalog.optJSONArray("pending_identity_replacements") ?: JSONArray()
        val profiles = catalog.optJSONArray("profiles") ?: JSONArray()
        for (index in 0 until profiles.length()) {
            val profile = profiles.getJSONObject(index)
            val profileId = profile.optString("id")
            var pendingCleanup: ByteArray? = null
            val provider = storedIdentityProvider(profileId, profile)
            val zeroTrustEndpointReady =
                !profile.has("zero_trust_endpoint_ready") ||
                    profile.optBoolean("zero_trust_endpoint_ready", true)
            val status = JSONObject()
            val state = identityState(profileId, provider, zeroTrustEndpointReady, status)
            try {
                if (profileId.isNotBlank()) {
                    pendingCleanup =
                        identityStore.get(
                            profileId,
                            SecureIdentityStore.Record.PENDING_CLEANUP_SECRET,
                        )
                }
            } catch (_: Exception) {
                // Identity state remains authoritative; optional account metadata degrades safely.
            }
            val (licenseState, accountType) =
                when {
                    provider.provider == "zeroTrust" -> "notApplicable" to "Zero Trust"
                    provider.entitlement == "warp_plus" -> "warpPlus" to "WARP+"
                    else -> "free" to "Free"
                }
            statuses.put(
                status
                    .put("profile_id", profileId)
                    .put("state", state)
                    .put("license_state", licenseState)
                    .put("account_type", accountType)
                    .put("provider", provider.provider)
                    .put("organization", provider.organization ?: "")
                    .put("registered_endpoint_ipv4", profile.optString("registered_endpoint_ipv4"))
                    .put("registered_endpoint_ipv6", profile.optString("registered_endpoint_ipv6"))
                    .put(
                        "cleanup_pending",
                        pendingCleanup != null || (0 until pending.length()).any { pending.optString(it) == profileId },
                    ),
            )
            pendingCleanup?.fill(0)
        }
        catalog.put("identity_statuses", statuses)
    }

    private data class StoredIdentityProvider(
        val provider: String,
        val organization: String? = null,
        val valid: Boolean = true,
        val repairable: Boolean = valid,
        val entitlement: String? = null,
    )

    private data class ZeroTrustEndpointIps(
        val ipv4: String,
        val ipv6: String,
    ) {
        fun applyTo(profile: JSONObject) {
            profile.put("endpoint_v4", ipv4).put("endpoint_v6", ipv6)
        }
    }

    /** A rejected `config.json` import; [code] is what Flutter maps to a message and carries no file content. */
    private class ImportFailure(
        val code: String,
    ) : Exception(code)

    /**
     * What a validated upstream `config.json` yields (see `config_transfer.rs`).
     * Only [warpSecret] and [metadata] are secret; [close] wipes them.
     *
     * A Zero Trust file always carries its own required pair. A Consumer file's
     * pair is optional and, when present, is saved as a scene bound to the
     * account in the same atomic commit that binds the identity. The shared
     * endpoint every Consumer account dials is not changed.
     */
    private class ImportedIdentity(
        val warpSecret: ByteArray,
        val metadata: ByteArray,
        val zeroTrust: Boolean,
        val organization: String?,
        val entitlement: String?,
        val endpointIpv4: String?,
        val endpointIpv6: String?,
    ) : AutoCloseable {
        /** The label the persisted first-run journal accepts for this account type. */
        val journalMethod: String get() = if (zeroTrust) "zeroTrust" else "register"

        override fun close() {
            warpSecret.fill(0)
            metadata.fill(0)
        }

        /**
         * The Consumer pair (if the file has one) and the verified tier, for a
         * commit command. The tier is sent whether or not there is a pair: the
         * commit replaces the account's tier, and an unverified one clears it.
         */
        fun putConsumerEndpointsInto(command: JSONObject) {
            if (zeroTrust) return
            endpointIpv4?.let { command.put("consumer_endpoint_ipv4", it) }
            endpointIpv6?.let { command.put("consumer_endpoint_ipv6", it) }
            entitlement?.let { command.put("entitlement", it) }
        }
    }

    /**
     * Validates the bytes of a user-selected file through the native parser and
     * decides the account type. [bound] is the provider boundary of the account
     * being repaired (null for a new account). Everything that can fail does so
     * here, before any journal, record, or profile exists.
     */
    private fun importUpstreamIdentity(
        configuration: ByteArray,
        requestedTeam: String,
        bound: StoredIdentityProvider?,
    ): ImportedIdentity {
        val envelopeBytes =
            try {
                engineBridge.importUpstreamConfig(
                    configuration,
                    requestedTeam,
                    bound?.provider.orEmpty(),
                    bound?.organization.orEmpty(),
                ) ?: throw ImportFailure("IMPORT_UNAVAILABLE")
            } catch (error: ImportFailure) {
                throw error
            } catch (error: Exception) {
                throw ImportFailure(error.message?.takeIf { it in IMPORT_NATIVE_CODES } ?: "IMPORT_UNAVAILABLE")
            }
        var secret: ByteArray? = null
        try {
            val envelope = JSONObject(envelopeBytes.toString(Charsets.UTF_8))
            val zeroTrust =
                when (envelope.getString("provider")) {
                    "zero_trust" -> true
                    "consumer" -> false
                    else -> throw ImportFailure("IMPORT_CONFIG_INVALID")
                }
            val organization = envelope.optString("organization").takeIf { it.isNotEmpty() }
            val ipv4 = envelope.optString("endpoint_v4").takeIf { it.isNotEmpty() }
            val ipv6 = envelope.optString("endpoint_v6").takeIf { it.isNotEmpty() }
            if (zeroTrust != (organization != null) || (zeroTrust && (ipv4 == null || ipv6 == null))) {
                throw ImportFailure("IMPORT_CONFIG_INVALID")
            }
            secret = envelope.getString("warp_secret").toByteArray(Charsets.UTF_8)
            val imported =
                ImportedIdentity(
                    secret,
                    envelope.getString("identity_metadata").toByteArray(Charsets.UTF_8),
                    zeroTrust,
                    organization,
                    envelope.optString("entitlement").takeIf { it == "free" || it == "warp_plus" },
                    ipv4,
                    ipv6,
                )
            secret = null
            return imported
        } catch (error: ImportFailure) {
            throw error
        } catch (_: Exception) {
            throw ImportFailure("IMPORT_CONFIG_INVALID")
        } finally {
            secret?.fill(0)
            envelopeBytes.fill(0)
        }
    }

    /**
     * An import repairs an account whose credentials are missing or unusable.
     * It never replaces working ones: that would silently discard a device
     * registration the user may still depend on.
     */
    private fun requireNoHealthyIdentity(profileId: String) {
        val catalog = loadProfileCatalog()
        val profile = profileFromCatalog(catalog, profileId)
        val provider = storedIdentityProvider(profileId, profile)
        val zeroTrustEndpointReady =
            !profile.has("zero_trust_endpoint_ready") || profile.optBoolean("zero_trust_endpoint_ready", true)
        if (identityState(profileId, provider, zeroTrustEndpointReady) == "ready") {
            throw ImportFailure("IMPORT_IDENTITY_EXISTS")
        }
    }

    private fun consumerIdentityMetadata(identityJson: ByteArray?): ByteArray {
        val entitlement =
            runCatching {
                identityJson
                    ?.let { JSONObject(it.toString(Charsets.UTF_8)) }
                    ?.optString("entitlement")
            }.getOrNull()
        return when (entitlement) {
            "warp_plus" -> {
                """{"version":1,"provider":"consumer","entitlement":"warp_plus"}"""
            }

            "free" -> {
                """{"version":1,"provider":"consumer","entitlement":"free"}"""
            }

            else -> {
                """{"version":1,"provider":"consumer"}"""
            }
        }.toByteArray(Charsets.UTF_8)
    }

    private fun readRollback(profileId: String): IdentityReplacementRollback {
        val identity = identityStore.get(profileId, SecureIdentityStore.Record.WARP_SECRET)
        var metadata: ByteArray? = null
        try {
            metadata = identityStore.get(profileId, SecureIdentityStore.Record.IDENTITY_METADATA)
            val license = identityStore.get(profileId, SecureIdentityStore.Record.LICENSE)
            return IdentityReplacementRollback(identity, metadata, license)
        } catch (error: Exception) {
            identity?.fill(0)
            metadata?.fill(0)
            throw error
        }
    }

    private fun restorePreviousIdentity(
        profileId: String,
        previous: IdentityReplacementRollback,
    ) {
        restoreIdentityRecord(profileId, SecureIdentityStore.Record.WARP_SECRET, previous.identity)
        restoreIdentityRecord(profileId, SecureIdentityStore.Record.IDENTITY_METADATA, previous.metadata)
        restoreIdentityRecord(profileId, SecureIdentityStore.Record.LICENSE, previous.license)
    }

    private fun restoreIdentityRecord(
        profileId: String,
        record: SecureIdentityStore.Record,
        previous: ByteArray?,
    ) {
        val current = identityStore.get(profileId, record)
        try {
            if (current.contentEquals(previous)) return
            if (previous == null) {
                identityStore.delete(profileId, record)
            } else {
                identityStore.putVerified(profileId, record, previous)
            }
        } finally {
            current?.fill(0)
        }
    }

    private enum class IdentityCommit { VISIBLE, PENDING, UNKNOWN }

    // A JNI exception can occur after the rename, including while allocating
    // the reply string. Only a matching pending journal authorizes rollback.
    // The identity lease excludes a successor for the entire readback.
    private fun identityCommit(
        profileId: String,
        replacement: Boolean,
    ): IdentityCommit =
        try {
            val catalog = loadProfileCatalog()
            val field = if (replacement) "pending_identity_replacements" else "pending_identity_creations"
            val pending = catalog.optJSONArray(field)
            val visible = CurrentAccountProfile.find(catalog, profileId) != null
            val recorded =
                pending != null &&
                    (0 until pending.length()).any { canonicalAccountId(pending.getString(it)) == profileId }
            when {
                recorded && visible == replacement -> IdentityCommit.PENDING
                visible && !recorded && (!replacement || pending != null) -> IdentityCommit.VISIBLE
                else -> IdentityCommit.UNKNOWN
            }
        } catch (_: Exception) {
            IdentityCommit.UNKNOWN
        }

    private fun loadProfileCatalog(): JSONObject {
        val response =
            engineBridge.applyProfileCommand(
                profileConfigPath,
                JSONObject().put("command", "list_profiles").toString(),
            ) ?: throw IllegalStateException("Rust returned no profile catalog")
        return JSONObject(response)
    }

    private fun profileFromCatalog(
        catalog: JSONObject,
        profileId: String,
    ): JSONObject = CurrentAccountProfile.find(catalog, profileId) ?: error("Profile does not exist")

    private fun loadProfile(profileId: String): JSONObject = profileFromCatalog(loadProfileCatalog(), profileId)

    /** A profile catalog with each account's identity status, as Flutter reads it. */
    private fun flutterCatalog(catalog: JSONObject): Map<String, Any?> {
        appendIdentityStatuses(catalog)
        return jsonObjectToFlutterMap(catalog)
    }

    private fun zeroTrustErrorCode(
        error: Exception,
        remoteRegistered: Boolean,
    ): String {
        if (remoteRegistered) return "ZERO_TRUST_LOCAL_COMMIT_FAILED"
        val rawMessage = error.message.orEmpty()
        zeroTrustNativeErrorCode(rawMessage)?.let { return it }
        val message = rawMessage.lowercase(Locale.ROOT)
        return when {
            "team name is invalid" in message -> "ZERO_TRUST_TEAM_INVALID"
            "callback is invalid" in message -> "ZERO_TRUST_CALLBACK_INVALID"
            "login expired" in message -> "ZERO_TRUST_LOGIN_EXPIRED"
            "denied this device login" in message -> "ZERO_TRUST_LOGIN_DENIED"
            "contract changed" in message -> "ZERO_TRUST_CONTRACT_CHANGED"
            else -> "ZERO_TRUST_REGISTRATION_FAILED"
        }
    }

    private fun zeroTrustNativeErrorCode(message: String): String? {
        when (message) {
            "USQUE_ZT_TEAM_INVALID" -> return "ZERO_TRUST_TEAM_INVALID"
            "USQUE_ZT_CALLBACK_INVALID" -> return "ZERO_TRUST_CALLBACK_INVALID"
            "USQUE_ZT_LOGIN_EXPIRED" -> return "ZERO_TRUST_LOGIN_EXPIRED"
            "USQUE_ZT_LOGIN_DENIED" -> return "ZERO_TRUST_LOGIN_DENIED"
            "USQUE_ZT_CONTRACT_CHANGED" -> return "ZERO_TRUST_CONTRACT_CHANGED"
            "USQUE_ZT_LOCAL_COMMIT_FAILED" -> return "ZERO_TRUST_LOCAL_COMMIT_FAILED"
            "USQUE_ZT_REGISTRATION_FAILED" -> return "ZERO_TRUST_REGISTRATION_FAILED"
        }
        val parts = message.split(':')
        if (
            parts.size == 3 &&
            parts[0] == "USQUE_ZT_HTTP" &&
            parts[1] in setOf("device_registration", "masque_enrollment", "unknown") &&
            parts[2].toIntOrNull()?.let { it in 100..599 } == true
        ) {
            return "ZERO_TRUST_HTTP_${parts[1].uppercase(Locale.ROOT)}_${parts[2]}"
        }
        if (
            parts.size == 2 &&
            parts[0] == "USQUE_ZT_NETWORK" &&
            parts[1] in setOf("device_registration", "masque_enrollment", "unknown")
        ) {
            return "ZERO_TRUST_NETWORK_${parts[1].uppercase(Locale.ROOT)}"
        }
        val diagnosticReasons =
            setOf(
                "invalid_locale",
                "runtime_initialization",
                "http_client_initialization",
                "terms_not_accepted",
                "invalid_registration_options",
                "invalid_api_url",
                "invalid_device_id",
                "unexpected_license_error",
                "response_too_large",
                "invalid_api_response",
                "request_serialization",
                "identity_contract",
            )
        if (
            parts.size == 2 &&
            parts[0] == "USQUE_ZT_DIAGNOSTIC" &&
            parts[1] in diagnosticReasons
        ) {
            return "ZERO_TRUST_DIAGNOSTIC_${parts[1].uppercase(Locale.ROOT)}"
        }
        return null
    }

    private fun consumerRegistrationErrorCode(
        error: Exception,
        withLicense: Boolean,
    ): String {
        val nativeCode = error.message.orEmpty()
        if (
            withLicense &&
            (
                nativeCode == "USQUE_CONSUMER_INVALID_LICENSE_KEY" ||
                    nativeCode in
                    setOf(
                        "USQUE_CONSUMER_HTTP:400",
                        "USQUE_CONSUMER_HTTP:401",
                        "USQUE_CONSUMER_HTTP:403",
                    )
            )
        ) {
            return "INVALID_LICENSE_KEY"
        }
        return "REGISTRATION_FAILED"
    }

    private fun identityProvisioningErrorMessage(code: String): String {
        if (code.startsWith("ZERO_TRUST_HTTP_")) {
            val status = code.substringAfterLast('_').toIntOrNull()
            val enrollment = "MASQUE_ENROLLMENT" in code
            if (status != null) {
                return if (enrollment) {
                    "The device was registered, but MASQUE enrollment failed (HTTP $status). Start a fresh login; an administrator may need to remove the residual device."
                } else if ("UNKNOWN" in code) {
                    "Cloudflare registration failed (HTTP $status). Start a fresh organization login and try again."
                } else {
                    "Cloudflare rejected device registration (HTTP $status). Start a fresh organization login and try again."
                }
            }
        }
        if (code.startsWith("ZERO_TRUST_DIAGNOSTIC_")) {
            val reason =
                code
                    .removePrefix("ZERO_TRUST_DIAGNOSTIC_")
                    .lowercase(Locale.ROOT)
            return "Experimental Zero Trust registration stopped at '$reason'. Start a fresh organization login."
        }
        return when (code) {
            "IDENTITY_PROVIDER_CHANGE_UNSUPPORTED" -> {
                "A profile cannot switch between Consumer WARP and Zero Trust organizations."
            }

            "ZERO_TRUST_TEAM_INVALID" -> {
                "Enter one valid Cloudflare Zero Trust team name."
            }

            "ZERO_TRUST_CALLBACK_INVALID" -> {
                "Start the organization login again or paste its complete callback URL."
            }

            "ZERO_TRUST_LOGIN_EXPIRED" -> {
                "The organization login expired. Start it again."
            }

            "ZERO_TRUST_LOGIN_DENIED" -> {
                "The organization denied this device login."
            }

            "ZERO_TRUST_CONTRACT_CHANGED" -> {
                "Cloudflare's experimental Zero Trust registration response is incompatible. A residual device may need administrator cleanup."
            }

            "ZERO_TRUST_NETWORK_DEVICE_REGISTRATION" -> {
                "Could not reach Cloudflare while registering the device. Check the network, then start a fresh login."
            }

            "ZERO_TRUST_NETWORK_MASQUE_ENROLLMENT" -> {
                "The device may be registered, but network contact was lost during MASQUE enrollment. Start a fresh login; an administrator may need to remove the residual device."
            }

            "ZERO_TRUST_NETWORK_UNKNOWN" -> {
                "Could not reach Cloudflare during Zero Trust registration. Check the network, then start a fresh login."
            }

            "ZERO_TRUST_LOCAL_COMMIT_FAILED" -> {
                "Registration completed remotely, but local saving failed. An administrator may need to remove the residual device."
            }

            "ZERO_TRUST_REGISTRATION_FAILED" -> {
                "Zero Trust registration failed. Check the network, then start the login again."
            }

            "IDENTITY_OPERATION_UNSUPPORTED" -> {
                "License operations are not available for Zero Trust profiles."
            }

            "LICENSE_UNBIND_FAILED" -> {
                "A replacement free WARP identity could not be created."
            }

            "INITIAL_IDENTITY_CLEANUP_REQUIRED" -> {
                "A registered device still needs to release its license. Retry cleanup when the network is available."
            }

            "INVALID_LICENSE_KEY" -> {
                "The WARP License Key could not be applied."
            }

            "PROFILE_STORE_FAILED" -> {
                "The account and its identity could not be saved safely."
            }

            "IMPORT_CONFIG_INVALID" -> {
                "The file is not a usable usque config.json."
            }

            "IMPORT_CONFIG_TOO_LARGE" -> {
                "The file is too large to be a config.json."
            }

            "IMPORT_ZERO_TRUST_TEAM_REQUIRED" -> {
                "Enter the organization team name for this file."
            }

            "IMPORT_ZERO_TRUST_ENDPOINT_REQUIRED" -> {
                "An organization config.json must contain both endpoint_v4 and endpoint_v6."
            }

            "IMPORT_CREDENTIALS_REJECTED" -> {
                "Cloudflare rejected the credentials in this file."
            }

            "IMPORT_IDENTITY_EXISTS" -> {
                "This account already has working sign-in information, so the file was not imported."
            }

            "IMPORT_UNAVAILABLE" -> {
                "This version cannot import a config.json."
            }

            else -> {
                "Consumer WARP registration failed. Check the network and try again."
            }
        }
    }

    private fun requireConsumerIdentity(profileId: String) {
        val provider = storedIdentityProvider(profileId)
        if (provider.provider == "zeroTrust") {
            throw UnsupportedOperationException("Zero Trust identity operations are not applicable")
        }
        if (!provider.valid) {
            throw IllegalStateException("Stored identity metadata is invalid")
        }
    }

    /**
     * Returns null only for a profile that has never claimed an identity
     * provider. Any binding, identity material, or unfinished transaction
     * preserves the existing provider boundary and prevents conversion.
     */
    private fun identityProvisioningBoundary(profileId: String): StoredIdentityProvider? {
        val catalog = loadProfileCatalog()
        val profile = profileFromCatalog(catalog, profileId)
        val binding = profileIdentityBinding(profile)
        val pending =
            listOf(
                "pending_identity_deletions",
                "pending_identity_creations",
                "pending_identity_replacements",
                "armed_identity_replacements",
            ).any { key ->
                val values = catalog.optJSONArray(key) ?: return@any false
                (0 until values.length()).any { index -> values.optString(index) == profileId }
            }
        if (binding == null && !pending && !hasIdentityMaterial(profileId)) return null
        return storedIdentityProvider(profileId, profile)
    }

    private fun storedIdentityProvider(
        profileId: String,
        profile: JSONObject? = null,
    ): StoredIdentityProvider {
        if (profileId.isBlank()) return StoredIdentityProvider("consumer", valid = false)
        val storedProfile = profile ?: runCatching { loadProfile(profileId) }.getOrNull()
        val binding = storedProfile?.let(::profileIdentityBinding)
        var bytes: ByteArray? = null
        return try {
            bytes = identityStore.get(profileId, SecureIdentityStore.Record.IDENTITY_METADATA)
            if (bytes == null) {
                return binding ?: if (storedProfile == null) {
                    StoredIdentityProvider("consumer", valid = false)
                } else {
                    // Profiles created before identity metadata existed are
                    // legitimate Consumer identities. Endpoint/SNI values are
                    // user-editable and cannot identify an account provider.
                    StoredIdentityProvider("consumer")
                }
            }
            val metadata = JSONObject(bytes.toString(Charsets.UTF_8))
            val metadataProvider =
                if (metadata.optInt("version") != 1) {
                    StoredIdentityProvider("consumer", valid = false)
                } else {
                    when (metadata.optString("provider")) {
                        "consumer" -> {
                            StoredIdentityProvider(
                                "consumer",
                                entitlement =
                                    metadata.optString("entitlement").takeIf { value ->
                                        value == "free" || value == "warp_plus"
                                    },
                            )
                        }

                        "zero_trust" -> {
                            val organization = metadata.optString("organization")
                            val normalized =
                                runCatching { ZeroTrustCallbackSession.normalizeTeam(organization) }
                                    .getOrNull()
                            if (normalized == null || normalized != organization) {
                                StoredIdentityProvider("zeroTrust", valid = false)
                            } else {
                                StoredIdentityProvider("zeroTrust", organization)
                            }
                        }

                        else -> {
                            StoredIdentityProvider("consumer", valid = false)
                        }
                    }
                }
            if (
                binding != null &&
                (
                    !binding.repairable ||
                        binding.provider != metadataProvider.provider ||
                        binding.organization != metadataProvider.organization
                )
            ) {
                binding.copy(valid = false)
            } else {
                metadataProvider
            }
        } catch (_: Exception) {
            binding ?: StoredIdentityProvider("consumer", valid = false)
        } finally {
            bytes?.fill(0)
        }
    }

    private fun profileIdentityBinding(profile: JSONObject): StoredIdentityProvider? {
        val provider = profile.optString("identity_provider")
        val organization = profile.optString("identity_organization")
        return when (provider) {
            "" -> {
                null
            }

            "consumer" -> {
                if (organization.isEmpty()) {
                    StoredIdentityProvider("consumer", valid = false, repairable = true)
                } else {
                    StoredIdentityProvider("consumer", valid = false, repairable = false)
                }
            }

            "zero_trust" -> {
                val normalized =
                    runCatching { ZeroTrustCallbackSession.normalizeTeam(organization) }.getOrNull()
                if (normalized == null || normalized != organization) {
                    StoredIdentityProvider("zeroTrust", valid = false, repairable = false)
                } else {
                    StoredIdentityProvider(
                        "zeroTrust",
                        organization,
                        valid = false,
                        repairable = true,
                    )
                }
            }

            else -> {
                StoredIdentityProvider("consumer", valid = false, repairable = false)
            }
        }
    }

    private fun retry(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        if (!engineBridge.isReady()) {
            result.error(
                "ENGINE_UNAVAILABLE",
                "The Rust data channel is not available; no VPN interface was created.",
                null,
            )
            return
        }
        val continuous = call.argument<Boolean>("continuous") == true
        val intent = connectionIntent.incrementAndGet()
        activityCommands.cancelPendingVpnConnection(
            "VPN_PERMISSION_CANCELLED",
            "A newer connection was requested.",
        )
        identityExecutor.execute {
            val mode =
                try {
                    val catalog =
                        requireNotNull(
                            engineBridge.applyProfileCommand(profileConfigPath, """{"command":"list_profiles"}"""),
                        )
                    val profileJson = requireNotNull(CurrentAccountProfile.read(catalog))
                    VpnReconfigure.canonicalMode(VpnReconfigure.tunnelFrontendEnabled(profileJson))
                } catch (_: Exception) {
                    null
                }
            mainScheduler.post {
                if (intent != connectionIntent.get() || controlClient.isClosed) {
                    result.error("ENGINE_REQUEST_CANCELLED", "The connection request was cancelled.", null)
                } else if (mode == null) {
                    result.error(
                        "PROFILE_STORE_FAILED",
                        "The saved account could not be loaded.",
                        null,
                    )
                } else {
                    activityCommands.retryAfterValidation(mode, result) {
                        if (intent != connectionIntent.get() || controlClient.isClosed) {
                            result.error("ENGINE_REQUEST_CANCELLED", "The connection request was cancelled.", null)
                        } else {
                            controlClient.requestRetry(result, continuous)
                        }
                    }
                }
            }
        }
    }

    private fun connect(
        call: MethodCall,
        result: MethodChannel.Result,
    ) {
        if (!engineBridge.isReady()) {
            result.error(
                "ENGINE_UNAVAILABLE",
                "The Rust data channel is not available; no VPN interface was created.",
                null,
            )
            return
        }

        val arguments = call.arguments
        if (arguments !is Map<*, *>) {
            result.error(
                "INVALID_PROFILE",
                "The Flutter profile payload must be a map.",
                null,
            )
            return
        }
        val legacyMode = arguments["mode"] as? String
        if (legacyMode == null || legacyMode !in setOf("vpn", "socks5", "httpProxy")) {
            result.error(
                "INVALID_PROFILE",
                "The Android operating mode is invalid.",
                null,
            )
            return
        }
        val requested = flutterValueToJson(arguments)
        val intent = connectionIntent.incrementAndGet()
        identityExecutor.execute {
            try {
                // The session hydrates a bound subscription for the account's
                // current tier; mirror the verified entitlement first.
                val _ = runCatching { syncConsumerEntitlements() }
                val catalog =
                    requireNotNull(
                        engineBridge.applyProfileCommand(profileConfigPath, """{"command":"list_profiles"}"""),
                    )
                val profileJson =
                    JSONObject(NetworkSettingsFields.savedProfile(requested, catalog))
                        .put("continuous", arguments["continuous"] == true)
                        .toString()
                val tunnel = VpnReconfigure.tunnelFrontendEnabled(profileJson)
                val mode = VpnReconfigure.canonicalMode(tunnel)
                mainScheduler.post {
                    if (intent != connectionIntent.get() || controlClient.isClosed) {
                        result.error("ENGINE_REQUEST_CANCELLED", "The connection request was cancelled.", null)
                    } else {
                        activityCommands.connectAfterValidation(profileJson, mode, result)
                    }
                }
            } catch (_: Exception) {
                mainScheduler.post {
                    result.error(
                        "PROFILE_STORE_FAILED",
                        "The saved account could not be loaded.",
                        null,
                    )
                }
            }
        }
    }

    /**
     * Encode Flutter method maps without org.json so JVM unit tests do not hit
     * Android framework stubs. Null-valued map keys are omitted (same as
     * `JSONObject(Map)`); list null elements encode as JSON null.
     */
    internal fun flutterValueToJson(value: Any?): String =
        when (value) {
            null -> {
                "null"
            }

            is Boolean -> {
                value.toString()
            }

            is Number -> {
                value.toString()
            }

            is String -> {
                jsonQuote(value)
            }

            is Map<*, *> -> {
                value.entries
                    .filter { (_, entryValue) -> entryValue != null }
                    .joinToString(prefix = "{", postfix = "}") { (key, entryValue) ->
                        "${jsonQuote(key.toString())}:${flutterValueToJson(entryValue)}"
                    }
            }

            is List<*> -> {
                value.joinToString(prefix = "[", postfix = "]") { entry ->
                    flutterValueToJson(entry)
                }
            }

            is Array<*> -> {
                value.joinToString(prefix = "[", postfix = "]") { entry ->
                    flutterValueToJson(entry)
                }
            }

            else -> {
                jsonQuote(value.toString())
            }
        }

    private fun jsonQuote(value: String): String {
        val escaped =
            buildString(value.length + 2) {
                for (char in value) {
                    when (char) {
                        '\\' -> {
                            append("\\\\")
                        }

                        '"' -> {
                            append("\\\"")
                        }

                        '\b' -> {
                            append("\\b")
                        }

                        '\u000C' -> {
                            append("\\f")
                        }

                        '\n' -> {
                            append("\\n")
                        }

                        '\r' -> {
                            append("\\r")
                        }

                        '\t' -> {
                            append("\\t")
                        }

                        else -> {
                            if (char.code < 0x20) {
                                append("\\u")
                                append(char.code.toString(16).padStart(4, '0'))
                            } else {
                                append(char)
                            }
                        }
                    }
                }
            }
        return "\"$escaped\""
    }

    private fun jsonObjectToFlutterMap(source: JSONObject): Map<String, Any?> =
        source.keys().asSequence().associateWith { key ->
            jsonValueToFlutter(source.get(key))
        }

    private fun jsonValueToFlutter(value: Any?): Any? =
        when (value) {
            null, JSONObject.NULL -> {
                null
            }

            is JSONObject -> {
                jsonObjectToFlutterMap(value)
            }

            is JSONArray -> {
                List(value.length()) { index ->
                    jsonValueToFlutter(value.get(index))
                }
            }

            is Boolean, is Int, is Long, is Double, is String -> {
                value
            }

            is Number -> {
                value.toDouble()
            }

            else -> {
                value.toString()
            }
        }
}
