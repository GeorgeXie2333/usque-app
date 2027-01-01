package io.github.georgexie2333.usque

import org.json.JSONObject
import java.io.File

internal object NativeEngine {
    fun protonVpn(
        configPath: String,
        command: String,
        sensitiveInput: ByteArray,
        service: UsqueVpnService,
    ): Array<ByteArray>? =
        if (libraryLoaded) {
            val context =
                if (JSONObject(command).getString("action") in setOf("guest", "login")) {
                    ProtonClientContext.capture(service)
                } else {
                    ""
                }
            nativeProtonVpn(configPath, command, sensitiveInput, context, service)
        } else {
            null
        }

    private external fun nativeProtonVpn(
        configPath: String,
        command: String,
        sensitiveInput: ByteArray,
        clientContext: String,
        service: UsqueVpnService,
    ): Array<ByteArray>?

    fun firefoxRegion(
        configPath: String,
        command: String,
        sensitiveInput: ByteArray,
    ): String? =
        if (libraryLoaded) {
            nativeFirefoxRegion(configPath, command, sensitiveInput)
        } else {
            null
        }

    private external fun nativeFirefoxRegion(
        configPath: String,
        command: String,
        sensitiveInput: ByteArray,
    ): String?

    fun regionCover(
        configPath: String,
        command: String,
        fileBytes: ByteArray,
    ): String? =
        if (libraryLoaded) {
            nativeRegionCover(configPath, command, fileBytes)
        } else {
            null
        }

    private external fun nativeRegionCover(
        configPath: String,
        command: String,
        fileBytes: ByteArray,
    ): String?

    private external fun nativeInitializeChainCrypto(codec: ChainProfileCipher): Boolean

    fun groupRouting(
        path: String,
        request: String,
    ): String? = if (libraryLoaded) nativeGroupRouting(path, request) else null

    private external fun nativeGroupRouting(
        path: String,
        request: String,
    ): String?

    fun networkSettings(
        path: String,
        request: String,
    ): String? = if (libraryLoaded) nativeNetworkSettings(path, request) else null

    private external fun nativeNetworkSettings(
        path: String,
        request: String,
    ): String?

    fun scenarioCommand(
        path: String,
        request: String,
    ): String? = if (libraryLoaded) nativeScenarioCommand(path, request) else null

    private external fun nativeScenarioCommand(
        path: String,
        request: String,
    ): String?

    fun endpointSubscriptionCommand(
        configPath: String,
        request: String,
        warpSecret: ByteArray,
        service: UsqueVpnService?,
    ): String? =
        if (libraryLoaded) {
            nativeEndpointSubscriptionCommand(configPath, request, warpSecret, service)
        } else {
            null
        }

    private external fun nativeEndpointSubscriptionCommand(
        configPath: String,
        request: String,
        warpSecret: ByteArray,
        service: UsqueVpnService?,
    ): String?

    private val libraryLoaded: Boolean =
        try {
            System.loadLibrary("usque_android")
            nativeInitializeChainCrypto(ChainProfileCipher)
        } catch (_: UnsatisfiedLinkError) {
            false
        }

    fun isReady(): Boolean = libraryLoaded && nativeIsReady()

    fun isLinked(): Boolean = libraryLoaded

    fun buildInfo(): String? =
        try {
            if (libraryLoaded) nativeBuildInfo() else null
        } catch (_: UnsatisfiedLinkError) {
            null
        }

    private external fun nativeBuildInfo(): String?

    fun connectionTimeline(): String? =
        try {
            if (libraryLoaded) nativeConnectionTimeline() else null
        } catch (_: UnsatisfiedLinkError) {
            null
        }

    private external fun nativeConnectionTimeline(): String?

    fun capabilities(): String? =
        try {
            if (libraryLoaded) nativeCapabilities() else null
        } catch (_: UnsatisfiedLinkError) {
            null
        }

    fun validateDiagnosticProfile(profile: String): Boolean? =
        try {
            if (libraryLoaded) nativeValidateDiagnosticProfile(profile) else null
        } catch (_: UnsatisfiedLinkError) {
            null
        }

    fun prepareDiagnosticProbe(id: Int): Boolean =
        try {
            libraryLoaded && nativePrepareDiagnosticProbe(id)
        } catch (_: UnsatisfiedLinkError) {
            false
        }

    fun cancelDiagnosticProbe(id: Int) {
        try {
            if (libraryLoaded) nativeCancelDiagnosticProbe(id)
        } catch (_: UnsatisfiedLinkError) {
            // old engine
        }
    }

    fun diagnosticProbe(
        id: Int,
        kind: String,
        profile: String,
        secret: ByteArray,
        service: UsqueVpnService,
        vpn: Boolean,
    ): String? =
        try {
            if (libraryLoaded) nativeDiagnosticProbe(id, kind, profile, secret, service, vpn) else null
        } catch (
            _: UnsatisfiedLinkError,
        ) {
            null
        }

    private external fun nativeValidateDiagnosticProfile(profile: String): Boolean

    private external fun nativePrepareDiagnosticProbe(id: Int): Boolean

    private external fun nativeCancelDiagnosticProbe(id: Int)

    private external fun nativeDiagnosticProbe(
        id: Int,
        kind: String,
        profile: String,
        secret: ByteArray,
        service: UsqueVpnService,
        vpn: Boolean,
    ): String?

    fun start(
        tunFileDescriptor: Int,
        profileJson: String,
        warpSecret: ByteArray,
        proxyPassword: ByteArray,
        vpnService: UsqueVpnService,
    ): Int {
        if (!libraryLoaded) return ERROR_NOT_LINKED
        return nativeStart(
            tunFileDescriptor,
            profileJson,
            warpSecret,
            proxyPassword,
            geoCacheDirectory(vpnService),
            vpnService,
        )
    }

    fun stop(keepPreparation: Boolean = false): Boolean =
        !libraryLoaded ||
            runCatching {
                if (keepPreparation) nativeStopForActivation() else nativeStopConfirmed()
            }.getOrDefault(false)

    fun cancel() {
        if (libraryLoaded) nativeCancel()
    }

    fun resetExitSelection() {
        if (libraryLoaded) nativeResetExitSelection()
    }

    fun notifyNetworkChanged(generation: Long) {
        if (libraryLoaded) nativeNotifyNetworkChanged(generation)
    }

    fun prepareExits(
        profileJson: String,
        warpSecret: ByteArray,
        vpnService: UsqueVpnService,
    ): Int {
        if (!libraryLoaded) return ERROR_NOT_LINKED
        return nativePrepareExits(profileJson, warpSecret, geoCacheDirectory(vpnService), vpnService)
    }

    fun startProxy(
        profileJson: String,
        warpSecret: ByteArray,
        proxyPassword: ByteArray,
        vpnService: UsqueVpnService,
    ): Int {
        if (!libraryLoaded) return ERROR_NOT_LINKED
        return nativeStartProxy(
            profileJson,
            warpSecret,
            proxyPassword,
            geoCacheDirectory(vpnService),
            vpnService,
        )
    }

    private fun geoCacheDirectory(vpnService: UsqueVpnService): String =
        File(vpnService.noBackupFilesDir, "usque_config").absolutePath

    fun validateWarpSecret(secret: ByteArray): Int {
        if (!libraryLoaded) return ERROR_NOT_LINKED
        return nativeValidateWarpSecret(secret)
    }

    fun inspectWarpSecret(secret: ByteArray): String? {
        if (!libraryLoaded) return null
        return nativeInspectWarpSecret(secret)
    }

    fun snapshot(): String? {
        if (!libraryLoaded) return null
        return nativeSnapshot()
    }

    fun vpnGate(
        configPath: String,
        request: String,
        secret: ByteArray,
        service: UsqueVpnService,
    ): String? = if (libraryLoaded) nativeVpnGate(configPath, request, secret, service) else null

    private external fun nativeVpnGate(
        configPath: String,
        request: String,
        secret: ByteArray,
        service: UsqueVpnService,
    ): String?

    fun registerConsumerWarp(
        locale: String,
        useP384: Boolean,
    ): ByteArray? {
        if (!libraryLoaded) return null
        return nativeRegisterConsumerWarpV2(locale, useP384)
    }

    fun registerConsumerWarpWithLicense(
        locale: String,
        licenseKey: String,
        useP384: Boolean,
    ): ByteArray? {
        if (!libraryLoaded) return null
        return nativeRegisterConsumerWarpWithLicenseV2(locale, licenseKey, useP384)
    }

    fun registerZeroTrustWarp(
        locale: String,
        team: String,
        callbackUri: String,
        useP384: Boolean,
    ): ByteArray? {
        if (!libraryLoaded) return null
        return nativeRegisterZeroTrustWarpV2(locale, team, callbackUri, useP384)
    }

    fun unbindConsumerWarp(warpSecret: ByteArray): Boolean {
        if (!libraryLoaded) return false
        return nativeUnbindConsumerWarp(warpSecret) == OK
    }

    /**
     * Validates the bytes of a user-selected upstream `config.json` and returns
     * the identity envelope Kotlin commits. Throws an [java.io.IOException]
     * whose message is a stable error code (never any part of the file).
     */
    fun importUpstreamConfig(
        configuration: ByteArray,
        requestedTeam: String,
        boundProvider: String,
        boundOrganization: String,
    ): ByteArray? {
        if (!libraryLoaded) return null
        return nativeImportUpstreamConfig(configuration, requestedTeam, boundProvider, boundOrganization)
    }

    /**
     * Serializes one stored account as an upstream `config.json`. Throws an
     * [java.io.IOException] whose message is a stable error code.
     */
    fun exportUpstreamConfig(
        configPath: String,
        profileId: String,
        warpSecret: ByteArray,
    ): ByteArray? {
        if (!libraryLoaded) return null
        return nativeExportUpstreamConfig(configPath, profileId, warpSecret)
    }

    fun checkForUpdates(): String? {
        if (!libraryLoaded) return null
        return nativeCheckForUpdates()
    }

    fun applyProfileCommand(
        configPath: String,
        requestJson: String,
    ): String? {
        if (!libraryLoaded) return null
        return nativeApplyProfileCommand(configPath, requestJson)
    }

    fun reconfigure(
        profileJson: String,
        proxyPassword: ByteArray,
    ): Int {
        if (!libraryLoaded) return ERROR_NOT_LINKED
        return nativeReconfigure(profileJson, proxyPassword)
    }

    fun attachTun(
        tunFileDescriptor: Int,
        profileJson: String,
        proxyPassword: ByteArray,
    ): Int {
        if (!libraryLoaded) return ERROR_NOT_LINKED
        return nativeAttachTun(tunFileDescriptor, profileJson, proxyPassword)
    }

    fun detachTun(): Int {
        if (!libraryLoaded) return ERROR_NOT_LINKED
        return nativeDetachTun()
    }

    fun rejectFinalNetwork(): Int {
        if (!libraryLoaded) return ERROR_NOT_LINKED
        return nativeRejectFinalNetwork()
    }

    private external fun nativeIsReady(): Boolean

    private external fun nativeCapabilities(): String?

    private external fun nativeStart(
        tunFileDescriptor: Int,
        profileJson: String,
        warpSecret: ByteArray,
        proxyPassword: ByteArray,
        geoCacheDirectory: String,
        vpnService: UsqueVpnService,
    ): Int

    private external fun nativeStopConfirmed(): Boolean

    private external fun nativeStopForActivation(): Boolean

    private external fun nativePrepareExits(
        profileJson: String,
        warpSecret: ByteArray,
        geoCacheDirectory: String,
        vpnService: UsqueVpnService,
    ): Int

    private external fun nativeCancel()

    private external fun nativeResetExitSelection()

    private external fun nativeNotifyNetworkChanged(generation: Long)

    fun wakeRecovery() {
        if (libraryLoaded) nativeWakeRecovery()
    }

    private external fun nativeWakeRecovery()

    private external fun nativeStartProxy(
        profileJson: String,
        warpSecret: ByteArray,
        proxyPassword: ByteArray,
        geoCacheDirectory: String,
        vpnService: UsqueVpnService,
    ): Int

    private external fun nativeValidateWarpSecret(secret: ByteArray): Int

    private external fun nativeInspectWarpSecret(secret: ByteArray): String?

    private external fun nativeSnapshot(): String?

    private external fun nativeRegisterConsumerWarpV2(
        locale: String,
        useP384: Boolean,
    ): ByteArray?

    private external fun nativeRegisterConsumerWarpWithLicenseV2(
        locale: String,
        licenseKey: String,
        useP384: Boolean,
    ): ByteArray?

    private external fun nativeRegisterZeroTrustWarpV2(
        locale: String,
        team: String,
        callbackUri: String,
        useP384: Boolean,
    ): ByteArray?

    private external fun nativeUnbindConsumerWarp(warpSecret: ByteArray): Int

    private external fun nativeImportUpstreamConfig(
        configuration: ByteArray,
        requestedTeam: String,
        boundProvider: String,
        boundOrganization: String,
    ): ByteArray?

    private external fun nativeExportUpstreamConfig(
        configPath: String,
        profileId: String,
        warpSecret: ByteArray,
    ): ByteArray?

    private external fun nativeCheckForUpdates(): String?

    private external fun nativeApplyProfileCommand(
        configPath: String,
        requestJson: String,
    ): String?

    private external fun nativeReconfigure(
        profileJson: String,
        proxyPassword: ByteArray,
    ): Int

    private external fun nativeAttachTun(
        tunFileDescriptor: Int,
        profileJson: String,
        proxyPassword: ByteArray,
    ): Int

    private external fun nativeDetachTun(): Int

    private external fun nativeRejectFinalNetwork(): Int

    const val OK = 0
    const val RECONFIGURE_NEED_COLD = 1
    const val RECONFIGURE_NEED_ATTACH = 2
    const val ERROR_NOT_LINKED = -2
    const val ERROR_INVALID_WARP_SECRET = -3
    const val ERROR_ALREADY_RUNNING = -4
    const val ERROR_INVALID_PROFILE = -5
    const val ERROR_PLATFORM_FAILURE = -6
    const val ERROR_TRANSPORT_FAILURE = -7
    const val ERROR_TUN_FAILURE = -8
    const val RECONFIGURE_NOT_RUNNING = -10
    const val RECONFIGURE_REJECTED = -11
}
