package io.github.georgexie2333.usque

import android.annotation.SuppressLint
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.net.ConnectivityManager
import android.net.IpPrefix
import android.net.Network
import android.net.VpnService
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.Message
import android.os.Messenger
import android.os.ParcelFileDescriptor
import android.os.RemoteException
import android.os.SystemClock
import android.service.quicksettings.TileService
import androidx.annotation.Keep
import androidx.core.content.ContextCompat
import org.json.JSONObject
import java.io.File
import java.net.Inet6Address
import java.net.InetAddress
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.Executors
import java.util.concurrent.Future
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

class UsqueVpnService : VpnService() {
    companion object {
        const val ACTION_CONNECT = "io.github.georgexie2333.usque.CONNECT"
        const val ACTION_DISCONNECT = "io.github.georgexie2333.usque.DISCONNECT"
        const val ACTION_CONTROL = "io.github.georgexie2333.usque.CONTROL"
        internal const val ACTION_RECOVER_SESSION = "io.github.georgexie2333.usque.RECOVER_SESSION"
        const val ACTION_CONNECT_LAST = "io.github.georgexie2333.usque.CONNECT_LAST"
        const val ACTION_TOGGLE = "io.github.georgexie2333.usque.TOGGLE"
        private const val ACTION_RETAIN_TILE_CONNECTION =
            "io.github.georgexie2333.usque.RETAIN_TILE_CONNECTION"
        const val EXTRA_PROFILE_JSON = "profile_json"

        const val MSG_SNAPSHOT = 1
        const val MSG_REGISTER_EVENTS = 2
        const val MSG_UNREGISTER_EVENTS = 3
        const val MSG_EVENT = 4

        // 5 was MSG_PAUSE_CAPTIVE_PORTAL (removed).
        const val MSG_CLEAR_ALL_DATA = 6
        const val MSG_DISCONNECT = 7
        const val MSG_TILE_TOGGLE = 8
        const val MSG_RETRY = 9
        const val MSG_RECONFIGURE = 10
        const val MSG_APPLY_PER_APP = 11
        const val MSG_DIAGNOSTIC_PROBE = 12
        const val MSG_CANCEL_DIAGNOSTIC_PROBE = 13
        const val MSG_CONNECTION_TIMELINE = 14
        const val MSG_SAVE_SETTINGS = 15
        const val MSG_GET_SETTINGS = 16
        const val MSG_SETTINGS_EVENT = 17
        const val MSG_UPDATE_LOCALE = 18
        const val MSG_VPN_GATE = 19
        const val MSG_LOG_SNAPSHOT = 20
        const val MSG_TILE_SNAPSHOT = 21
        const val MSG_PROTON_VPN = 22
        const val MSG_SCENARIOS = 23
        const val MSG_ENDPOINT_SUBSCRIPTIONS = 24
        const val CONTROL_SERVICE_INACTIVE = "CONTROL_SERVICE_INACTIVE"
        private val settingsRequestMessages =
            setOf(MSG_SCENARIOS, MSG_ENDPOINT_SUBSCRIPTIONS, MSG_SAVE_SETTINGS, MSG_GET_SETTINGS)
        const val MSG_ENDPOINT_SUBSCRIPTION_EVENT = 25
        const val MSG_CONNECT = 26
        const val MSG_FIREFOX_REGION = 27
        const val MSG_REGION_COVER = 28

        private const val NATIVE_STATUS_INTERVAL_MILLIS = 1_000L
        private const val PHYSICAL_NETWORK_WAIT_MILLIS = 8_000L
        private const val SPLIT_DNS_IPV4 = "198.18.0.1"
        private const val SPLIT_DNS_IPV6 = "fd00::1"
        internal const val RECOVERY_PREFERENCES = "usque_vpn_recovery_v1"
        internal const val RECOVERY_PROFILE = "active_profile_json"
        internal const val LAST_PROFILE = "last_profile_json"
        internal const val START_ON_BOOT = "start_on_boot"
        internal const val TILE_VPN_ACTIVE = "tile_vpn_active"
        internal const val TILE_VPN_PROTECTION_RETAINED = "tile_vpn_protection_retained"
        internal const val TILE_PROTECTION_ACTIVE_ERROR = "TILE_PROTECTION_ACTIVE"
        private const val MAX_PROFILE_BYTES = LargeIpcPayload.MAX_PROFILE_BYTES
    }

    private val mainHandler = Handler(Looper.getMainLooper())
    private val engineExecutor =
        Executors.newSingleThreadExecutor { task ->
            Thread(task, "usque-android-engine").apply { isDaemon = true }
        }
    private val stopExecutor =
        Executors.newSingleThreadExecutor { task ->
            Thread(task, "usque-android-stop").apply { isDaemon = true }
        }
    private val statusExecutor =
        Executors.newSingleThreadScheduledExecutor { task ->
            Thread(task, "usque-android-status").apply { isDaemon = true }
        }
    private val connectionGeneration = AtomicLong()
    private val generationOwner =
        GenerationOwnerDispatcher(
            isCurrent = ::isCurrent,
            dispatch = { action ->
                if (Looper.myLooper() == Looper.getMainLooper()) action() else mainHandler.post { action() }
            },
        )
    private val tunnel = AtomicReference<ParcelFileDescriptor?>()
    private val nativeRuntimeActive = AtomicBoolean()
    private var nativeNetworkGeneration = 0L
    private val nativeStops = NativeStopTracker()
    private val sessionNetworkRecovery: SessionNetworkRecovery =
        loggedSessionNetworkRecovery(
            captureLogContext = ::currentLogContext,
            suspendSession = {
                nativeRuntimeActive.set(false)
                advanceConnectionGeneration()
                stopStatusTask()
                diagnosticProbes.cancel()
                NativeEngine.cancel()
                // Retain Java's blocking TUN while the old native owner retires.
                val killSwitchEnabled = snapshotState.killSwitchEnabled
                snapshotState.reset("reconnecting")
                snapshotState.killSwitchEnabled = killSwitchEnabled
                updateNotification()
                notifyTileStateChanged()
                broadcastSnapshot()
            },
            stop = { context, completed ->
                submitNativeStop(beginNativeStop(context, AndroidLogStore.StopSource.RECOVERY)) { confirmed ->
                    mainHandler.post { completed(confirmed) }
                }
            },
            schedule = { delay, action -> mainHandler.postDelayed({ action() }, delay) },
            restart = {
                val profile = activeProfileJson.get()
                if (canRecoverVpnSession() && profile != null) {
                    beginConnection(profile, newSession = false, networkRecovery = true)
                } else {
                    sessionNetworkRecovery.cancel()
                }
            },
            cleanupFailed = {
                fail(connectionGeneration.get(), "Native cleanup is not confirmed. Retry before reconnecting.")
            },
        )
    private val recoveryCleanupPending = AtomicBoolean()
    private val activeProfileJson = AtomicReference<String?>(null)
    private val preparedExits = AtomicBoolean()
    private val prepareHeartbeat = AtomicLong()
    private val settingsExecutor = NetworkSettingsExecutor()
    private val groupRuleExecutor =
        Executors.newSingleThreadExecutor { task ->
            Thread(task, "usque-rule-import").apply { isDaemon = true }
        }
    private val subscriptionExecutor =
        Executors.newCachedThreadPool { task ->
            Thread(task, "usque-android-sub").apply { isDaemon = true }
        }
    private val handoffDirectory: File by lazy { LargeIpcPayload.directory(this) }
    private val settingsApplication = NetworkSettingsApplicationTracker()
    private val settingsPublication = NetworkSettingsPublication()
    private val settingsFlags = NetworkSettingsFlags()
    private var settingsUncertain = false

    @Volatile private var runtimeReconfigureInFlight = false
    private var confirmedSettingsProfile: String? = null
    private val accountHandoff = ProtectedAccountHandoff()
    private val establishedTunProtection = EstablishedTunProtection()

    /** The profile this connection last ran with. Main thread only. */
    private var connectedProfileJson: String? = null
    private val settingsPath: String
        get() = File(noBackupFilesDir, "usque_config/profiles-v2.json").absolutePath
    private val activeMode = AtomicReference<String?>(null)
    private val lastTunIdentity = AtomicReference<TunIdentity?>(null)

    @Volatile private var pendingTunRestart: TunRestartDecision = TunRestartDecision.TEARDOWN
    private val eventClients = CopyOnWriteArrayList<Messenger>()
    private val recoveryPreferences by lazy {
        AndroidPolicyStore.recovery(this)
    }
    private val flagCache by lazy { FlagSvgCache(this) }
    private val logStore by lazy { AndroidLogStore.forContext(this) }

    private val nativeStopLogContexts = ConcurrentHashMap<Long, ServiceLogContext>()
    private val snapshotState = ServiceSnapshotState()
    private val regionSystemDns by lazy {
        RegionSystemDns(
            mainHandler,
            statusExecutor,
            setOf(InetAddress.getByName(SPLIT_DNS_IPV4), InetAddress.getByName(SPLIT_DNS_IPV6)),
        )
    }
    private val snapshotPublisher =
        ServiceSnapshotPublisher(
            observeSettings = ::observeNetworkSettings,
            publishSnapshot = ::publishSnapshot,
        )
    private val diagnosticProbes by lazy {
        ServiceDiagnosticProbes(
            this,
            engineExecutor,
            mainHandler,
            profile = ::diagnosticProfile,
            loadSecret = { id, json -> loadWarpSecret(id, json, readOnly = true) },
            runtimeBusy = {
                activeProfileJson.get() != null || nativeRuntimeActive.get() || tunnel.get() != null ||
                    snapshotState.phase != "disconnected"
            },
            vpnProtected = { tunnel.get() != null },
        )
    }
    private val notifications by lazy { VpnNotificationController(this) }
    private val foreground =
        ServiceForegroundState(
            enter = { status ->
                startForeground(VpnNotificationController.NOTIFICATION_ID, notifications.build(status))
            },
            leave = { stopForeground(STOP_FOREGROUND_REMOVE) },
        )
    private var lastTilePresentation: QuickSettingsTileState.Presentation? = null
    private val networkMonitor =
        PhysicalNetworkMonitor(
            mainHandler = mainHandler,
            listener =
                object : PhysicalNetworkMonitor.Listener {
                    override fun onUnderlyingNetworkChanged(
                        selectedNetwork: Network?,
                        @Suppress("UNUSED_PARAMETER") selectedFamilyMask: Int,
                        generation: Long,
                    ) {
                        // selectedFamilyMask is already stored on PhysicalNetworkMonitor for
                        // JNI getUnderlyingFamilyMask(); reconnect only needs network + generation.
                        handleUnderlyingNetworkChanged(selectedNetwork, generation)
                    }
                },
        )

    @Volatile private var destroyed = false

    @Volatile private var startedConnectionOwner = false
    private var trackingVpnSession = false
    private val statusTaskLock = Any()
    private var statusTaskGeneration = 0L
    private var statusTask: ScheduledFuture<*>? = null
    private var subscriptionRefreshTask: ScheduledFuture<*>? = null

    private val controlMessenger =
        Messenger(
            Handler(Looper.getMainLooper()) { message ->
                // Large requests arrive as file handoffs; resolve them once here.
                LargeIpcPayload.inline(handoffDirectory, message.peekData())
                // A destroyed instance can still receive messages through a
                // client's stale Messenger. Answer at once instead of letting
                // the request wait for its timeout; the client rebinds a
                // write, and reads fall back to the saved configuration.
                if (destroyed && message.what in settingsRequestMessages) {
                    replySettings(Message.obtain(message), null, CONTROL_SERVICE_INACTIVE)
                    return@Handler true
                }
                if (snapshotState.clearAcknowledged && message.what == MSG_CLEAR_ALL_DATA &&
                    message.data.getBoolean("confirmed", false)
                ) {
                    // The service-side wipe already completed. A fresh explicit
                    // retry can finish the local wipe without replaying native work.
                    replyWithSnapshot(message)
                    return@Handler true
                }
                snapshotState.busyReply(message.what)?.let { replyType ->
                    replyWhileClearing(message, replyType)
                    return@Handler true
                }
                when (message.what) {
                    MSG_SCENARIOS -> {
                        networkSettingsRequest(Message.obtain(message))
                        true
                    }

                    MSG_ENDPOINT_SUBSCRIPTIONS -> {
                        endpointSubscriptionRequest(Message.obtain(message))
                        true
                    }

                    MSG_SAVE_SETTINGS, MSG_GET_SETTINGS -> {
                        networkSettingsRequest(Message.obtain(message))
                        true
                    }

                    MSG_SNAPSHOT, MSG_TILE_SNAPSHOT -> {
                        if (message.what == MSG_SNAPSHOT && message.data.getBoolean("diagnostic_snapshot") &&
                            activeProfileJson.get() == null
                        ) {
                            replyWithIdleDiagnostics(Message.obtain(message))
                        } else {
                            replyWithSnapshot(message)
                        }
                        true
                    }

                    MSG_REGISTER_EVENTS -> {
                        message.replyTo?.let { client ->
                            if (!eventClients.contains(client)) eventClients += client
                            sendEvent(client)
                            settingsPublication.current()?.let { json ->
                                sendSettings(client, Message.obtain(null, MSG_SETTINGS_EVENT), json)
                            }
                        }
                        true
                    }

                    MSG_UNREGISTER_EVENTS -> {
                        message.replyTo?.let(eventClients::remove)
                        true
                    }

                    MSG_CLEAR_ALL_DATA -> {
                        clearAllData(Message.obtain(message))
                        true
                    }

                    MSG_DISCONNECT -> {
                        disconnect(stopService = true, request = message)
                        true
                    }

                    MSG_TILE_TOGGLE -> {
                        toggleFromTile(Message.obtain(message))
                        true
                    }

                    MSG_CONNECT -> {
                        connectFromUi(message)
                        true
                    }

                    MSG_RETRY -> {
                        retryConnection(Message.obtain(message))
                        true
                    }

                    MSG_RECONFIGURE -> {
                        reconfigureConnection(Message.obtain(message))
                        true
                    }

                    MSG_APPLY_PER_APP -> {
                        applyPerAppFilter(Message.obtain(message))
                        true
                    }

                    MSG_CONNECTION_TIMELINE -> {
                        val raw = NativeEngine.connectionTimeline()
                        val safe = NativeTimelineFields.decode(raw)
                        val reply =
                            Message.obtain(null, MSG_CONNECTION_TIMELINE, message.arg1, 0).apply {
                                data =
                                    Bundle().apply {
                                        if (safe != null) putString("connection_timeline", JSONObject(safe).toString())
                                    }
                            }
                        try {
                            message.replyTo?.send(reply)
                        } catch (_: RemoteException) {
                            // caller gone
                        }
                        true
                    }

                    MSG_LOG_SNAPSHOT -> {
                        val replyTo = message.replyTo
                        val id = message.arg1
                        logStore.capture().thenAccept { snapshot ->
                            try {
                                replyTo?.send(
                                    Message.obtain(null, MSG_LOG_SNAPSHOT, id, 0).apply {
                                        data =
                                            Bundle().apply {
                                                putString(
                                                    "log_snapshot",
                                                    JSONObject(snapshot.toMap()).toString(),
                                                )
                                            }
                                    },
                                )
                            } catch (_: RemoteException) {
                                // The capture has no lifetime beyond this reply.
                            }
                        }
                        true
                    }

                    MSG_DIAGNOSTIC_PROBE -> {
                        diagnosticProbes.start(Message.obtain(message))
                        true
                    }

                    MSG_CANCEL_DIAGNOSTIC_PROBE -> {
                        diagnosticProbes.cancel(message.arg1)
                        true
                    }

                    MSG_UPDATE_LOCALE -> {
                        updateLocale(message.data.getString("catalog_id"))
                        true
                    }

                    MSG_VPN_GATE -> {
                        vpnGateCommand(Message.obtain(message))
                        true
                    }

                    MSG_PROTON_VPN -> {
                        protonVpnCommand(Message.obtain(message))
                        true
                    }

                    MSG_FIREFOX_REGION -> {
                        firefoxRegionCommand(Message.obtain(message))
                        true
                    }

                    MSG_REGION_COVER -> {
                        regionCoverCommand(Message.obtain(message))
                        true
                    }

                    else -> {
                        false
                    }
                }
            },
        )

    override fun onCreate() {
        super.onCreate()
        // Credential storage is unavailable before unlock; the next start sweeps.
        settingsExecutor.execute { val _ = runCatching { LargeIpcPayload.sweep(handoffDirectory) } }
        logStore.resume()
        recordLog(AndroidLogStore.Event.SERVICE_CREATED)
        notifications.createChannel()
        networkMonitor.register(getSystemService(ConnectivityManager::class.java))
        subscriptionRefreshTask =
            statusExecutor.scheduleWithFixedDelay(::refreshDueEndpointSubscriptions, 0, 1, TimeUnit.MINUTES)
    }

    // Called by JNI before permitting ordinary HTTP or temporary WARP egress.
    @Keep
    fun cataloguePhysicalAllowed(): Boolean =
        !destroyed && tunnel.get() == null && !nativeRuntimeActive.get() &&
            !runtimeReconfigureInFlight && snapshotState.phase in setOf("disconnected", "error") &&
            !(Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && isLockdownEnabled)

    @Keep
    fun endpointSubscriptionDownloadPhase(): String =
        if (destroyed || runtimeReconfigureInFlight) "" else snapshotState.phase

    private fun refreshDueEndpointSubscriptions() {
        val phase = endpointSubscriptionDownloadPhase()
        if (snapshotState.clearing || phase !in setOf("disconnected", "connected", "degraded")) return
        if (phase != "disconnected" || preparedExits.get()) refreshDueGroupRules()
        // JNI admits the current download route again and runs the due work
        // outside the status executor. A UI client need not be bound.
        val _ =
            runCatching {
                val envelope =
                    JSONObject()
                        .put("request", JSONObject().put("action", "refresh_due"))
                        .put("phase", phase)
                        .put("allow_physical", cataloguePhysicalAllowed())
                NativeEngine.endpointSubscriptionCommand(settingsPath, envelope.toString(), ByteArray(0), this)
            }
    }

    @Keep
    fun protonWarpSecret(
        id: String,
        profileJson: String,
    ): ByteArray = loadWarpSecret(id, profileJson, readOnly = true) ?: ByteArray(0)

    private fun vpnGateCommand(request: Message) {
        settingsExecutor.execute {
            var secret = ByteArray(0)
            var response: String? = null
            var errorCode: String? = null
            var warpRequest = false
            try {
                val raw = request.data.getString("vpn_gate_request") ?: error("Missing request")
                require(raw.length <= 256 * 1024)
                val query = JSONObject(raw)
                warpRequest = query.optString("command") == "warp_wireguard"
                require(query.optString("command") == "chain_profile" || raw.length <= 4096)
                if ((
                        query.optString("command") == "warp_wireguard" &&
                            query.optJSONObject("warp_wireguard")?.optString("action") == "generate"
                    ) ||
                    (query.optString("command") == "refresh" && !query.optBoolean("cancel")) ||
                    (
                        query.optString("command") == "node" &&
                            query.optString("action") in setOf("prepare", "favorite", "update_favorite")
                    )
                ) {
                    val catalog =
                        JSONObject(
                            NativeEngine.applyProfileCommand(settingsPath, """{"command":"list_profiles"}""")
                                ?: error("No account catalog"),
                        )
                    val id = catalog.getString("active_profile_id")
                    val profiles = catalog.getJSONArray("profiles")
                    val profile =
                        (0 until profiles.length()).asSequence().map { profiles.getJSONObject(it) }.firstOrNull {
                            it.optString("id") ==
                                id
                        }
                    if (profile !=
                        null
                    ) {
                        secret = loadWarpSecret(id, profile.toString(), readOnly = true) ?: ByteArray(0)
                    }
                    if (warpRequest && !nativeRuntimeActive.get() && secret.isEmpty()) {
                        error("WARP_IDENTITY_REQUIRED")
                    }
                }
                response = NativeEngine.vpnGate(settingsPath, raw, secret, this)
            } catch (error: Exception) {
                errorCode = if (warpRequest) WarpWireguardFields.failureCode(error.message) else "VPN_GATE_UNAVAILABLE"
            } finally {
                secret.fill(0)
            }
            val reply =
                Message.obtain(null, MSG_VPN_GATE, request.arg1, 0).apply {
                    data =
                        Bundle().apply {
                            putString("vpn_gate_directory", response)
                            putString("vpn_gate_error", errorCode)
                        }
                }
            mainHandler.post { val _ = runCatching { request.replyTo?.send(reply) } }
        }
    }

    private fun protonVpnCommand(request: Message) {
        settingsExecutor.execute {
            val input = request.data.getByteArray("proton_input") ?: ByteArray(0)
            var response: Array<ByteArray>? = null
            try {
                val command = ProtonVpnFields.command(request.data.getString("proton_command").orEmpty())
                require(input.size <= 40 * 1024)
                response = NativeEngine.protonVpn(settingsPath, command, input, this)
                require(response?.size == 2)
                require(response[0].size <= 256 * 1024 && response[1].size <= 64 * 1024)
            } catch (_: Exception) {
                response?.forEach { it.fill(0) }
                response = null
            } finally {
                input.fill(0)
            }
            val payload = response
            val reply =
                Message.obtain(null, MSG_PROTON_VPN, request.arg1, 0).apply {
                    data =
                        Bundle().apply {
                            putByteArray("proton_metadata", payload?.get(0))
                            putByteArray("proton_handoff", payload?.get(1))
                        }
                }
            mainHandler.post {
                try {
                    request.replyTo?.send(reply)
                } catch (
                    _: Exception,
                ) {
                } finally {
                    payload?.forEach { it.fill(0) }
                }
            }
        }
    }

    private fun firefoxRegionCommand(request: Message) {
        settingsExecutor.execute {
            val input = request.data.getByteArray("firefox_input") ?: ByteArray(0)
            var response: String? = null
            try {
                val command = request.data.getString("firefox_command").orEmpty()
                require(command.length <= 8 * 1024 && input.size <= 16 * 1024)
                response = NativeEngine.firefoxRegion(settingsPath, command, input)
            } catch (_: Exception) {
                response = null
            } finally {
                input.fill(0)
            }
            val reply =
                Message.obtain(null, MSG_FIREFOX_REGION, request.arg1, 0).apply {
                    data =
                        Bundle().apply {
                            putString("firefox_metadata", response)
                        }
                }
            mainHandler.post { val _ = runCatching { request.replyTo?.send(reply) } }
        }
    }

    private fun regionCoverCommand(request: Message) {
        settingsExecutor.execute {
            val fileBytes = request.data.getByteArray("cover_bytes") ?: ByteArray(0)
            var response: String? = null
            try {
                val command = request.data.getString("cover_command").orEmpty()
                require(command.length <= 8 * 1024 && fileBytes.size <= 64 * 1024)
                response = NativeEngine.regionCover(settingsPath, command, fileBytes)
            } catch (_: Exception) {
                response = null
            } finally {
                fileBytes.fill(0)
            }
            val reply =
                Message.obtain(null, MSG_REGION_COVER, request.arg1, 0).apply {
                    data =
                        Bundle().apply {
                            putString("cover_response", response)
                        }
                }
            mainHandler.post { val _ = runCatching { request.replyTo?.send(reply) } }
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        refreshLocalizedSurfaces()
    }

    override fun onBind(intent: Intent?): IBinder? =
        if (intent?.action == ACTION_CONTROL) {
            controlMessenger.binder
        } else {
            super.onBind(intent)
        }

    override fun onStartCommand(
        intent: Intent?,
        flags: Int,
        startId: Int,
    ): Int {
        if (snapshotState.clearing) {
            acknowledgeForegroundStart()
            if (snapshotState.clearAcknowledged) {
                foreground.demote()
                if (stopSelfResult(startId)) startedConnectionOwner = false
            }
            return START_NOT_STICKY
        }
        if (intent?.action == ACTION_RETAIN_TILE_CONNECTION && intent.hasExtra("control_owner_generation")) {
            val expected = intent.getLongExtra("control_owner_generation", -1)
            val decision =
                startDecision(
                    expected,
                    connectionWanted =
                        activeProfileJson.get() != null ||
                            (startedConnectionOwner && recoveryPreferences.recoveryProfile(RECOVERY_PROFILE) != null),
                )
            if (decision == ControlServiceStart.Decision.STOP_IDLE) {
                if (stopSelfResult(startId)) startedConnectionOwner = false
                return START_NOT_STICKY
            }
        }
        startedConnectionOwner = true
        when (intent?.action) {
            ACTION_CONNECT -> {
                beginConnection(
                    LargeIpcPayload.getString(handoffDirectory, intent.extras, EXTRA_PROFILE_JSON) ?: "{}",
                )
            }

            ACTION_DISCONNECT -> {
                acknowledgeForegroundStart()
                disconnect(stopService = true)
            }

            ACTION_CONNECT_LAST -> {
                connectLastProfile()
            }

            ACTION_TOGGLE -> {
                val recovery = runCatching { recoveryPreferences.checkedRecoveryProfile(RECOVERY_PROFILE) }
                if (activeProfileJson.get() != null || recovery.isFailure || recovery.getOrNull() != null) {
                    acknowledgeForegroundStart()
                    disconnect(stopService = true)
                } else {
                    connectLastProfile()
                }
            }

            ACTION_RETAIN_TILE_CONNECTION -> {
                // A tile or Binder command hands its accepted connection to
                // started-service ownership, independently of a UI binding.
            }

            null, ACTION_RECOVER_SESSION, VpnService.SERVICE_INTERFACE -> {
                // Either started record can be restarted first. A second delivery
                // must not restart a live connection or supersede a user command.
                if (activeProfileJson.get() != null) return START_STICKY
                // Android can start our manifest-protected VpnService directly
                // at boot. Ignore any extras, never infer consent from a last
                // account, and never start a proxy-only profile on this signal.
                val vpnRequired = intent?.action == VpnService.SERVICE_INTERFACE
                val recoveryProfile =
                    if (recoveryCleanupPending.get()) null else recoveryPreferences.recoveryProfile(RECOVERY_PROFILE)
                if (
                    recoveryProfile != null &&
                    recoveryProfile.toByteArray(Charsets.UTF_8).size <= MAX_PROFILE_BYTES &&
                    RecoveryProfilePolicy.permitsStart(recoveryProfile, vpnRequired) {
                        VpnService.prepare(this) == null
                    }
                ) {
                    beginConnection(recoveryProfile, newSession = false, serviceRestart = true)
                } else {
                    acknowledgeForegroundStart()
                    stopIdleRecovery()
                    return START_NOT_STICKY
                }
            }
        }
        return if (recoveryCleanupPending.get()) START_NOT_STICKY else START_STICKY
    }

    private fun startDecision(
        expectedGeneration: Long,
        connectionWanted: Boolean,
    ): ControlServiceStart.Decision =
        ControlServiceStart.decide(
            expectedGeneration,
            connectionGeneration.get(),
            connectionWanted = connectionWanted,
            runtimeActive = nativeRuntimeActive.get(),
            tunOwned = tunnel.get() != null,
            handoffRetained = accountHandoff.retained,
            reconfiguring = runtimeReconfigureInFlight,
            cleanupPending = nativeStops.pendingCleanup() || snapshotState.phase == "disconnecting",
        )

    // A started command that does not reach beginConnection() must still meet
    // the startForegroundService() contract before it stops or returns.
    private fun acknowledgeForegroundStart() {
        foreground.acknowledgeStart { notifications.copyFor(snapshotState) }
    }

    override fun onRevoke() {
        recordLog(AndroidLogStore.Event.VPN_PERMISSION_REVOKED, phase = snapshotState.phase)
        disconnect(stopService = true)
        super.onRevoke()
    }

    // Main thread only. Follow actual TUN ownership, including a hot transition
    // from a proxy-only session. Passive UI and diagnostics never enter here.
    private fun trackVpnSession(enabled: Boolean) {
        if (enabled == trackingVpnSession) return
        val service = Intent(this, VpnSessionService::class.java)
        if (!enabled) {
            stopService(service)
            trackingVpnSession = false
            return
        }
        // A restricted start must not invalidate an already established TUN.
        // The foreground VPN still has its own sticky lifetime.
        trackingVpnSession =
            try {
                startService(service) != null
            } catch (_: IllegalStateException) {
                false
            } catch (_: SecurityException) {
                false
            }
    }

    private fun stopStartedSelf() {
        trackVpnSession(false)
        startedConnectionOwner = false
        stopSelf()
    }

    private fun stopIdleRecovery() {
        // No automatic target was approved. A prior process may still have
        // left deletion fences. Release those only after native stop confirms.
        val decision = startDecision(connectionGeneration.get(), connectionWanted = activeProfileJson.get() != null)
        if (decision == ControlServiceStart.Decision.STOP_IDLE) {
            disconnect(stopService = true)
        }
    }

    private fun retainControlConnection(request: Message): Boolean {
        val accepted =
            ControlServiceStart.requestOwnership(startedConnectionOwner) {
                ContextCompat.startForegroundService(
                    this,
                    Intent(this, UsqueVpnService::class.java)
                        .setAction(ACTION_RETAIN_TILE_CONNECTION)
                        .putExtra("control_owner_generation", connectionGeneration.get() + 1),
                )
            }
        if (!accepted) {
            replyControlError(request, "ANDROID_RUNTIME_FAILED", "Android could not retain the requested connection.")
        }
        return accepted
    }

    override fun onDestroy() {
        trackVpnSession(false)
        val previousLogContext = currentLogContext()
        sessionNetworkRecovery.cancel()
        diagnosticProbes.cancel()
        if (!snapshotState.clearing) {
            recordLog(AndroidLogStore.Event.SERVICE_DESTROYED, phase = snapshotState.phase)
        }
        destroyed = true
        subscriptionRefreshTask?.cancel(false)
        accountHandoff.disconnect()
        networkMonitor.cancelScheduledSelection()
        advanceConnectionGeneration()
        settingsApplication.cancel()
        networkMonitor.bumpGeneration()
        activeProfileJson.set(null)
        activeMode.set(null)
        nativeRuntimeActive.set(false)
        confirmedSettingsProfile = null
        stopStatusTask()
        eventClients.clear()
        NativeEngine.cancel()
        val descriptor = tunnel.getAndSet(null)
        closeQuietly(descriptor)
        submitNativeStop(beginNativeStop(previousLogContext, AndroidLogStore.StopSource.DESTROY))
        engineExecutor.shutdownNow()
        settingsExecutor.shutdownNow()
        // NativeEngine.cancel() above already cancelled in-flight downloads
        // and probes; no new subscription work may start on this service.
        subscriptionExecutor.shutdownNow()
        groupRuleExecutor.shutdownNow()
        statusExecutor.shutdownNow()
        stopExecutor.shutdown()
        networkMonitor.unregister(getSystemService(ConnectivityManager::class.java))
        super.onDestroy()
    }

    private fun admitConnection(
        profile: String,
        recovery: String?,
        desired: String,
        explicit: Boolean,
        automaticRecovery: Boolean = false,
    ): Boolean =
        runCatching {
            val candidate = JSONObject(profile)
            val id = candidate.getString("id")
            recoveryPreferences
                .edit()
                .protectProfiles(activeProfileJson.get(), profile, recovery)
                .putString(RECOVERY_PROFILE, recovery)
                .putString(LAST_PROFILE, desired)
                .commitForConnection(explicit) {
                    // Recheck under the deletion lock. A stale UI command or
                    // previously selected account may have waited behind a delete.
                    val catalog = NativeEngine.applyProfileCommand(settingsPath, """{"command":"list_profiles"}""")
                    if (catalog == null) return@commitForConnection false
                    val current = JSONObject(catalog)
                    if (automaticRecovery) {
                        RecoveryProfilePolicy.canRestart(candidate, current)
                    } else {
                        CurrentAccountProfile.find(current, id) != null
                    }
                }
        }.getOrDefault(false)

    // Recovery state must be durable before starting the native connection.
    @SuppressLint("ApplySharedPref", "UseKtx")
    private fun beginConnection(
        requestedProfileJson: String,
        desiredProfileJson: String = requestedProfileJson,
        newSession: Boolean = true,
        settingsToken: Long? = null,
        networkRecovery: Boolean = false,
        serviceRestart: Boolean = false,
    ) {
        if (snapshotState.clearing) return
        val previousGeneration = connectionGeneration.get()
        val continuingSettings =
            settingsToken != null && settingsApplication.owns(settingsToken, previousGeneration) &&
                settingsApplication.phase == NetworkSettingsApplicationTracker.Phase.RECONFIGURING
        if (settingsToken != null && !continuingSettings) return
        if (!networkRecovery) {
            sessionNetworkRecovery.cancel()
        }
        var profileJson = requestedProfileJson
        val continuous =
            runCatching { ContinuousConnectionIntent.continuous(requestedProfileJson, activeProfileJson.get()) }
                .getOrDefault(false)
        diagnosticProbes.cancel()
        if (profileJson.toByteArray(Charsets.UTF_8).size > MAX_PROFILE_BYTES) {
            sessionNetworkRecovery.cancel()
            foreground.promote(AndroidLocaleController.getString(this, R.string.vpn_notif_invalid_profile))
            snapshotState.retainFailure(
                ConnectionFailure("CONFIGURATION_INVALID", "The VPN profile exceeds the Android safety limit."),
            )
            broadcastSnapshot()
            return
        }
        val (mode, tunnelEnabled, parsedVpnProfile) =
            try {
                if (newSession) {
                    val configPath = File(noBackupFilesDir, "usque_config/profiles-v2.json").absolutePath
                    val catalog =
                        requireNotNull(NativeEngine.applyProfileCommand(configPath, """{"command":"list_profiles"}"""))
                    profileJson = NetworkSettingsFields.savedProfile(profileJson, catalog)
                }
                profileJson = JSONObject(profileJson).put("continuous", continuous).toString()
                val source = JSONObject(profileJson)
                val tunnelEnabled = VpnReconfigure.tunnelFrontendEnabled(source)
                val parsedVpnProfile =
                    if (tunnelEnabled) {
                        AndroidVpnProfile.parse(profileJson)
                    } else {
                        val parsedMode = source.optString("mode")
                        require(parsedMode.isEmpty() || parsedMode in setOf("vpn", "socks5", "httpProxy"))
                        null
                    }
                Triple(VpnReconfigure.canonicalMode(tunnelEnabled), tunnelEnabled, parsedVpnProfile)
            } catch (error: Exception) {
                sessionNetworkRecovery.cancel()
                foreground.promote(
                    AndroidLocaleController.getString(this, R.string.vpn_notif_invalid_network_profile),
                )
                snapshotState.retainFailure(
                    ConnectionFailure("CONFIGURATION_INVALID", "The network profile is invalid: ${safeMessage(error)}"),
                )
                broadcastSnapshot()
                return
            }
        // Only a repeated user connect intent may join the running continuous
        // session. A settings or reconfigure cold reconnect has already
        // published its target as the active profile and must still restart.
        if (
            continuous && newSession && settingsToken == null && !networkRecovery &&
            nativeRuntimeActive.get() && activeProfileJson.get() == profileJson
        ) {
            NativeEngine.wakeRecovery()
            return
        }
        val recoveryProfile =
            if (settingsApplication.busy && !newSession) {
                RecoveryProfilePolicy.retained(confirmedSettingsProfile, profileJson)
            } else {
                profileJson
            }
        val desired = if (newSession) profileJson else desiredProfileJson
        val automaticRecovery = serviceRestart || networkRecovery
        if (!networkRecovery) connectedProfileJson = null
        // A restarted process cannot tell whether its exit worked before.
        val recovering = serviceRestart || connectedProfileJson == profileJson
        if (!admitConnection(profileJson, recoveryProfile, desired, newSession, automaticRecovery)) {
            if (serviceRestart) {
                acknowledgeForegroundStart()
                stopIdleRecovery()
                return
            }
            sessionNetworkRecovery.cancel()
            foreground.promote(AndroidLocaleController.getString(this, R.string.vpn_notif_recovery_unavailable))
            snapshotState.retainFailure(
                ConnectionFailure("ANDROID_RUNTIME_FAILED", "Android could not save the non-secret recovery profile."),
            )
            broadcastSnapshot()
            return
        }
        recoveryCleanupPending.set(false)
        // Cold settings changes own the same protected transition as an account
        // change. Capture the established source preference before replacing it.
        accountHandoff.inheritColdVpn(
            appliedProfile = establishedTunProtection.profileFor(tunnel.get()),
            tunnelOwned = tunnel.get()?.fileDescriptor?.valid() == true,
            targetTunnel = tunnelEnabled,
        )
        // Revoke polling before publishing the replacement generation. A
        // snapshot of the old ENGINE must never be stamped as the new session.
        val previousLogContext = currentLogContext()
        nativeRuntimeActive.set(false)
        stopStatusTask()
        // This flag permits keeping only the separate, listener-free owner.
        // The normal native stop and every platform cleanup check still run.
        val promotePrepared =
            preparedExits.getAndSet(false) && newSession && !automaticRecovery &&
                settingsToken == null && snapshotState.phase == "disconnected" &&
                tunnel.get() == null && !nativeStops.pendingCleanup() && !accountHandoff.retained
        val generation = advanceConnectionGeneration()
        settingsUncertain = false
        runtimeReconfigureInFlight = false
        if (settingsToken != null &&
            settingsApplication.migrateSession(settingsToken, previousGeneration, generation)
        ) {
            settingsExecutor.execute {
                val _ =
                    runCatching {
                        NativeEngine.networkSettings(
                            settingsPath,
                            JSONObject()
                                .put("command", "observe")
                                .put("profile", JSONObject.NULL)
                                .put("session_id", generation.toString())
                                .put("applying", true)
                                .toString(),
                        )
                    }
            }
        } else {
            settingsApplication.cancel()
        }
        // Recovery already retired the old native owner. Keep the physical
        // generation so retries on the same network retain their backoff.
        if (!networkRecovery && !promotePrepared) networkMonitor.bumpGeneration()
        nativeNetworkGeneration = networkMonitor.generation()
        activeProfileJson.set(profileJson)
        activeMode.set(mode)
        recordLog(
            AndroidLogStore.Event.CONNECTION_REQUESTED,
            phase = "preparing",
            mode = mode,
            errorType = null,
            context = previousLogContext.replacementRequest(generation, networkMonitor.generation()),
        )
        foreground.promote(notifications.copyFor("preparing"))
        if (networkRecovery) {
            snapshotState.resetForRecovery()
        } else {
            snapshotState.reset("preparing")
        }
        if (accountHandoff.retained) {
            snapshotState.killSwitchEnabled =
                accountHandoff.retainAfterFailure(JSONObject(profileJson).optBoolean("kill_switch", true))
        }
        notifyTileStateChanged()
        broadcastSnapshot()

        val incomingIdentity =
            parsedVpnProfile?.let { profile ->
                runCatching {
                    tunIdentity(profile)
                }.getOrNull()
            }
        val decision =
            if (accountHandoff.retained && !tunnelEnabled && tunnel.get() != null) {
                // A saved proxy-only target may replace a protected session.
                // Keep capture until the replacement is actually running.
                TunRestartDecision.RETAIN
            } else {
                TunRestartPolicy.decide(
                    killSwitch =
                        incomingIdentity != null && (
                            accountHandoff.retained || JSONObject(profileJson).optBoolean("kill_switch", false) ||
                                incomingIdentity.vpnGateEnabled || lastTunIdentity.get()?.vpnGateEnabled == true
                        ),
                    tunnelFrontend = tunnelEnabled,
                    hasCurrentFd = tunnel.get() != null,
                    sameIdentity =
                        incomingIdentity != null &&
                            lastTunIdentity.get()?.sameForReuse(incomingIdentity) == true,
                    userRequestedDisconnect = false,
                    networkRecovery = networkRecovery,
                )
            }
        pendingTunRestart = decision

        val staleDescriptor =
            if (decision == TunRestartDecision.TEARDOWN) {
                lastTunIdentity.set(null)
                // Retain Java's protective FD until native stop is confirmed.
                // A timed-out stop must not lose its cleanup owner to GC.
                tunnel.get()
            } else {
                null
            }
        val stopped =
            submitNativeStop(
                beginNativeStop(previousLogContext, AndroidLogStore.StopSource.REPLACE),
                keepPreparation = promotePrepared,
            )
        engineExecutor.execute {
            try {
                check(stopped.get(35, TimeUnit.SECONDS)) { "Native stop is unconfirmed" }
                if (!isCurrent(generation)) return@execute
                mainHandler.post {
                    if (isCurrent(generation) && activeProfileJson.get() == profileJson &&
                        !runtimeReconfigureInFlight
                    ) {
                        val saved =
                            runCatching {
                                recoveryPreferences
                                    .edit()
                                    .protectProfiles(profileJson, recoveryProfile)
                                    .commit()
                            }.getOrDefault(false)
                        if (!saved) settingsUncertain = true
                    }
                }
                if (staleDescriptor != null) closeOwnedTun(generation, staleDescriptor)
                // Only a fresh user intent may reselect a Proton node. Network
                // recovery and settings restarts retain the process-local pin.
                if (newSession) NativeEngine.resetExitSelection()
                startConnection(generation, profileJson, networkRecovery, recovering)
            } catch (error: Exception) {
                fail(
                    generation,
                    "The previous tunnel could not be stopped safely (${error.javaClass.simpleName}).",
                )
            } finally {
                // Covers a superseded start and denied/missing VPN consent.
                // A promoted ticket no longer occupies this slot.
                if (promotePrepared) releasePreparation()
            }
        }
    }

    // Use the same ordered control channel for Connect and Disconnect. A
    // foreground-service start alone is not an acknowledgement of Connect.
    private fun connectFromUi(request: Message) {
        if (destroyed) {
            replyControlError(request, "ENGINE_IPC_UNAVAILABLE", "The VPN service has already stopped.")
            return
        }
        val profile = request.data.getString(EXTRA_PROFILE_JSON)
        if (profile.isNullOrBlank()) {
            replyControlError(request, "INVALID_PROFILE", "The requested connection profile is missing.")
            return
        }
        if (!retainControlConnection(request)) return
        beginConnection(profile)
        replyWithSnapshot(request)
    }

    private fun retryConnection(request: Message) {
        val generation = connectionGeneration.get()
        engineExecutor.execute {
            val profile =
                runCatching {
                    CurrentAccountProfile.read(
                        requireNotNull(
                            NativeEngine.applyProfileCommand(settingsPath, "{\"command\":\"list_profiles\"}"),
                        ),
                    )
                }.getOrNull()
            mainHandler.post {
                if (!isCurrent(generation)) {
                    replyWithSnapshot(request)
                    return@post
                }
                if (profile == null) {
                    replyControlError(request, "PROFILE_STORE_FAILED", "The current account could not be loaded.")
                } else {
                    if (!retainControlConnection(request)) return@post
                    beginConnection(
                        JSONObject(profile).put("continuous", request.data.getBoolean("continuous", false)).toString(),
                    )
                    replyWithSnapshot(request)
                }
            }
        }
    }

    private fun reconfigureSelectedAccount(request: Message) {
        if (settingsApplication.busy || runtimeReconfigureInFlight || settingsUncertain) {
            replyControlError(request, "NETWORK_SETTINGS_BUSY", "A settings application is in progress.")
            return
        }
        if (!nativeRuntimeActive.get() && activeProfileJson.get() == null && tunnel.get() == null) {
            replyWithSnapshot(request)
            return
        }
        if (!retainControlConnection(request)) return
        val token =
            accountHandoff.request(
                appliedProfile = establishedTunProtection.profileFor(tunnel.get()),
                tunnelOwned = tunnel.get()?.fileDescriptor?.valid() == true,
                mode = activeMode.get(),
                runtimeProfile = activeProfileJson.get(),
                phase = snapshotState.phase,
                requireProxyChain = false,
            )
        if (token == null && tunnel.get() != null) {
            replyControlError(
                request,
                "ACCOUNT_HANDOFF_UNCONFIRMED",
                "The current VPN protection could not be confirmed.",
            )
            return
        }
        // Retire the old completion *before* waiting for the catalog. In
        // particular, a proxy-only B must not close the inherited interface
        // while a newer account C is already waiting for its durable read.
        if (token != null && !accountHandoff.begin(token)) {
            replyWithSnapshot(request)
            return
        }
        sessionNetworkRecovery.cancel()
        nativeRuntimeActive.set(false)
        stopStatusTask()
        val generation = advanceConnectionGeneration()
        settingsApplication.cancel()
        runtimeReconfigureInFlight = false
        diagnosticProbes.cancel()
        NativeEngine.cancel()
        snapshotState.reset("preparing")
        snapshotState.killSwitchEnabled = accountHandoff.retainAfterFailure(false)
        updateNotification()
        broadcastSnapshot()
        settingsExecutor.execute {
            // The UI payload may have waited behind another account write.
            // Read the durable current selection inside the owning process.
            val target =
                runCatching {
                    CurrentAccountProfile.read(
                        requireNotNull(
                            NativeEngine.applyProfileCommand(settingsPath, "{\"command\":\"list_profiles\"}"),
                        ),
                    )
                }.getOrNull()
            mainHandler.post {
                if (!isCurrent(generation) || (token != null && !accountHandoff.owns(token))) {
                    replyWithSnapshot(request)
                    return@post
                }
                if (target == null) {
                    fail(generation, "PROFILE_STORE_FAILED", "The selected account could not be loaded.")
                    replyControlError(request, "PROFILE_STORE_FAILED", "The selected account could not be loaded.")
                    return@post
                }
                // A different WARP identity requires a cold native owner. The
                // inherited TUN remains blocking and replacements use NEWFIRST.
                beginConnection(target)
                replyWithSnapshot(request)
            }
        }
    }

    @SuppressLint("ApplySharedPref", "UseKtx")
    private fun reconfigureConnection(
        request: Message,
        settingsToken: Long? = null,
    ) {
        if (request.data.getBoolean("auth_only", false)) {
            reconfigureProxyAuth(request)
            return
        }
        if (request.data.getBoolean("account_selection", false)) {
            reconfigureSelectedAccount(request)
            return
        }
        val settingsRequest = settingsToken != null
        if (settingsApplication.busy && !settingsRequest) {
            replyControlError(request, "NETWORK_SETTINGS_BUSY", "A settings application is in progress.")
            return
        }
        if (settingsToken != null && !settingsApplication.owns(settingsToken, connectionGeneration.get())) return
        val previousProfile = activeProfileJson.get()
        val previousMode = activeMode.get()
        val previousRecoveryProfile = recoveryPreferences.recoveryProfile(RECOVERY_PROFILE)
        val desiredProfileJson = request.data.getString(EXTRA_PROFILE_JSON).orEmpty()
        val profileJson =
            runCatching { ContinuousConnectionIntent.inherit(desiredProfileJson, activeProfileJson.get()) }
                .getOrDefault(desiredProfileJson)
        if (profileJson.isEmpty() || profileJson.toByteArray(Charsets.UTF_8).size > MAX_PROFILE_BYTES) {
            replyControlError(request, "INVALID_ARGUMENT", "The reconfigure profile is malformed.")
            return
        }
        val mode =
            try {
                val source = JSONObject(profileJson)
                val tunnelEnabled = VpnReconfigure.tunnelFrontendEnabled(source)
                if (tunnelEnabled) {
                    AndroidVpnProfile.parse(profileJson)
                } else {
                    val parsedMode = source.optString("mode")
                    require(parsedMode.isEmpty() || parsedMode in setOf("vpn", "socks5", "httpProxy"))
                }
                VpnReconfigure.canonicalMode(tunnelEnabled)
            } catch (_: Exception) {
                replyControlError(request, "INVALID_PROFILE", "The reconfigure profile is invalid.")
                return
            }
        if (!retainControlConnection(request)) return
        val recovery =
            if (settingsRequest) {
                RecoveryProfilePolicy.retained(confirmedSettingsProfile, profileJson)
            } else {
                profileJson
            }
        if (!admitConnection(profileJson, recovery, desiredProfileJson, explicit = false)) {
            replyControlError(
                request,
                "RECOVERY_UNAVAILABLE",
                "Android could not save the non-secret recovery profile.",
            )
            return
        }
        // Disconnect bumps this; JNI continuations must not reconnect a stopped session.
        val generation = connectionGeneration.get()
        settingsExecutor.barrier()
        settingsPublication.retryDelivery()
        runtimeReconfigureInFlight = true
        request.data.putLong("runtime_reconfigure_generation", generation)
        activeProfileJson.set(profileJson)
        activeMode.set(mode)

        if (!nativeRuntimeActive.get()) {
            beginConnection(profileJson, desiredProfileJson, newSession = false, settingsToken = settingsToken)
            request.let(::replyWithSnapshot)
            return
        }

        engineExecutor.execute {
            if (!isCurrent(generation)) {
                mainHandler.post { replyWithSnapshot(request) }
                return@execute
            }
            val result = withProxyPassword(profileJson) { NativeEngine.reconfigure(profileJson, it) }
            val rejectedSnapshot =
                if (settingsToken != null && result == NativeEngine.RECONFIGURE_REJECTED) {
                    runCatching { NativeEngine.snapshot()?.let(::JSONObject) }.getOrNull()
                } else {
                    null
                }
            if (!isCurrent(generation)) {
                mainHandler.post { replyWithSnapshot(request) }
                return@execute
            }
            when (result) {
                NativeEngine.OK -> {
                    mainHandler.post {
                        if (isCurrent(generation)) {
                            VpnReconfigure.applyNativeOk(
                                MSG_RECONFIGURE,
                                profileJson,
                                tunnel,
                                lastTunIdentity,
                                ::closeQuietly,
                            )
                            if (tunnel.get() == null) trackVpnSession(false)
                            refreshNativeSnapshot()
                        }
                        replyWithSnapshot(request)
                    }
                }

                NativeEngine.RECONFIGURE_NEED_COLD -> {
                    mainHandler.post {
                        if (isCurrent(generation)) {
                            beginConnection(
                                profileJson,
                                desiredProfileJson,
                                newSession = false,
                                settingsToken = settingsToken,
                            )
                        }
                        replyWithSnapshot(request)
                    }
                }

                NativeEngine.RECONFIGURE_NEED_ATTACH -> {
                    attachTunWhileRunning(generation, profileJson, request)
                }

                NativeEngine.RECONFIGURE_REJECTED -> {
                    mainHandler.post {
                        if (!isCurrent(generation)) {
                            replyWithSnapshot(request)
                            return@post
                        }
                        val restored =
                            VpnReconfigure.restoreRejectedProfile(
                                profileJson,
                                previousProfile,
                                previousMode,
                                activeProfileJson,
                                activeMode,
                            )
                        val retained = RecoveryProfilePolicy.retained(previousRecoveryProfile, profileJson)
                        val recoverySaved =
                            if (restored) {
                                recoveryPreferences
                                    .edit()
                                    .protectProfiles(previousProfile, previousRecoveryProfile)
                                    .putString(RECOVERY_PROFILE, retained)
                                    .commit()
                            } else {
                                true
                            }
                        if (settingsToken != null) {
                            NetworkSettingsRuntimeFailure
                                .retainedProfile(
                                    nativeResult = result,
                                    previousProfile = previousProfile,
                                    confirmedProfile = confirmedSettingsProfile,
                                    metadataRestored = restored,
                                    recoveryRestored = recoverySaved && retained == previousProfile,
                                    nativeActive = nativeRuntimeActive.get(),
                                    tunnelOwned = tunnel.get()?.fileDescriptor?.valid() == true,
                                    nativeSnapshot = rejectedSnapshot,
                                )?.let { settingsApplication.confirmRejection(settingsToken, generation, it) }
                        }
                        // This command did not replace the live session or its TUN.
                        // Keep saved desired settings separate from applied/recovery metadata.
                        if (restored) {
                            runtimeReconfigureInFlight = false
                            ensureStatusTask()
                            refreshNativeSnapshot()
                        }
                        replyControlError(
                            request,
                            if (recoverySaved) "ROUTING_UPDATE_FAILED" else "RECOVERY_UNAVAILABLE",
                            if (recoverySaved) {
                                "The settings could not be applied; the previous connection remains active."
                            } else {
                                "The previous connection remains active, but its recovery settings could not be restored."
                            },
                        )
                    }
                }

                else -> {
                    val failure = nativeStartFailure(result)
                    failRuntimeCommand(
                        generation,
                        request,
                        ConnectionFailure(failure.code, failure.message, failure.gateStatus, failure.details),
                    )
                }
            }
        }
    }

    private fun attachTunWhileRunning(
        generation: Long,
        profileJson: String,
        request: Message,
    ) {
        if (!performTunHandoff(generation, profileJson, request) && isCurrent(generation)) {
            // Stop ingress without replacing an already captured transport
            // cause with a synthetic configuration rejection.
            NativeEngine.cancel()
        }
    }

    private fun performTunHandoff(
        generation: Long,
        profileJson: String,
        request: Message,
    ): Boolean {
        if (!isCurrent(generation)) {
            mainHandler.post { replyWithSnapshot(request) }
            return false
        }
        val profile =
            try {
                AndroidVpnProfile.parse(profileJson)
            } catch (error: Exception) {
                fail(generation, "The VPN profile is invalid: ${safeMessage(error)}")
                mainHandler.post { replyWithSnapshot(request) }
                return false
            }
        val secret =
            try {
                loadWarpSecret(profile.id, profileJson)
            } catch (error: Exception) {
                fail(
                    generation,
                    "IDENTITY_INVALID",
                    "Android Keystore could not read the WARP identity.",
                )
                mainHandler.post { replyWithSnapshot(request) }
                return false
            }
        if (secret == null) {
            fail(generation, "IDENTITY_INVALID", "This profile has no Consumer WARP identity.")
            mainHandler.post { replyWithSnapshot(request) }
            return false
        }
        try {
            val assignment =
                try {
                    inspectAssignment(secret)
                } catch (error: Exception) {
                    fail(
                        generation,
                        "IDENTITY_INVALID",
                        "The stored WARP identity is invalid: ${safeMessage(error)}",
                    )
                    mainHandler.post { replyWithSnapshot(request) }
                    return false
                }
            val routePlan =
                try {
                    planRoutes(profile)
                } catch (error: Exception) {
                    fail(generation, "The bypass route configuration is unsafe: ${safeMessage(error)}")
                    mainHandler.post { replyWithSnapshot(request) }
                    return false
                }
            val network =
                try {
                    if (profile.vpnGateEnabled) {
                        VpnGateNetwork.parse(
                            JSONObject(
                                NativeEngine.snapshot() ?: error("Missing final network"),
                            ).getJSONObject("final_network"),
                        )
                    } else {
                        null
                    }
                } catch (_: Exception) {
                    val failure = nativeStartFailure(NativeEngine.ERROR_TRANSPORT_FAILURE)
                    failRuntimeCommand(
                        generation,
                        request,
                        if (failure.details != null) {
                            ConnectionFailure(failure.code, failure.message, failure.gateStatus, failure.details)
                        } else {
                            ConnectionFailure(
                                "ANDROID_TUN_FAILED",
                                "Could not read the final VPN network configuration.",
                            )
                        },
                    )
                    return false
                }
            val descriptor =
                try {
                    ensureTunOnOwner(
                        generation,
                        profile,
                        assignment,
                        routePlan,
                        protectionProfile = profileJson,
                        retainExisting = false,
                        finalNetwork = network,
                    )
                } catch (error: PerAppProxyEmptyException) {
                    fail(
                        generation,
                        ANDROID_PER_APP_EMPTY,
                        "No selected apps are still installed for per-app proxy.",
                    )
                    mainHandler.post { replyWithSnapshot(request) }
                    return false
                } catch (error: Exception) {
                    fail(generation, "Android refused the VPN configuration: ${safeMessage(error)}")
                    mainHandler.post { replyWithSnapshot(request) }
                    return false
                }
            if (descriptor == null) {
                fail(generation, "Android refused to create the VPN interface.")
                mainHandler.post { replyWithSnapshot(request) }
                return false
            }
            if (!isCurrent(generation)) {
                // A published descriptor belongs to the current lifecycle owner.
                // Recovery retains it; Disconnect has already closed it on main.
                mainHandler.post { replyWithSnapshot(request) }
                return false
            }
            val attached = withProxyPassword(profileJson) { NativeEngine.attachTun(descriptor.fd, profileJson, it) }
            if (attached != NativeEngine.OK) {
                val failure = nativeStartFailure(attached)
                failRuntimeCommand(
                    generation,
                    request,
                    ConnectionFailure(failure.code, failure.message, failure.gateStatus, failure.details),
                )
                return false
            }
            mainHandler.post {
                if (isCurrent(generation)) {
                    snapshotState.killSwitchEnabled = profile.killSwitch
                    refreshNativeSnapshot()
                }
                replyWithSnapshot(request)
            }
            return true
        } finally {
            secret.fill(0)
        }
    }

    private fun lastProfile(): String? = runCatching { recoveryPreferences.getString(LAST_PROFILE, null) }.getOrNull()

    private fun connectLastProfile(request: Message? = null) {
        val profileJson = lastProfile()
        if (
            profileJson == null ||
            profileJson.toByteArray(Charsets.UTF_8).size > MAX_PROFILE_BYTES
        ) {
            request?.let {
                replyControlError(
                    it,
                    "TILE_PROFILE_REQUIRED",
                    AndroidLocaleController.getString(this, R.string.tile_profile_required),
                )
            }
            rejectLastProfile(request)
            return
        }

        val profile = runCatching { JSONObject(profileJson) }.getOrNull()
        val profileId = profile?.optString("id").orEmpty()
        val tunnelEnabled =
            profile != null &&
                runCatching { VpnReconfigure.tunnelFrontendEnabled(profile) }.getOrDefault(false)
        if (profile == null || !tunnelEnabled || profileId.isBlank()) {
            request?.let {
                replyControlError(
                    it,
                    "TILE_VPN_PROFILE_REQUIRED",
                    "The last active profile does not have the Android VPN frontend enabled.",
                )
            }
            rejectLastProfile(request)
            return
        }

        val hasIdentity =
            runCatching {
                SecureIdentityStore(this)
                    .get(profileId, SecureIdentityStore.Record.WARP_SECRET)
                    ?.let { secret ->
                        val present = secret.isNotEmpty()
                        secret.fill(0)
                        present
                    } ?: false
            }.getOrDefault(false)
        if (!hasIdentity) {
            request?.let {
                replyControlError(
                    it,
                    "TILE_IDENTITY_REQUIRED",
                    AndroidLocaleController.getString(this, R.string.tile_identity_required),
                )
            }
            rejectLastProfile(request)
            return
        }

        if (VpnService.prepare(this) != null) {
            request?.let {
                replyControlError(
                    it,
                    "TILE_VPN_PERMISSION_REQUIRED",
                    AndroidLocaleController.getString(this, R.string.tile_vpn_permission_required),
                )
            }
            if (request == null) {
                packageManager.getLaunchIntentForPackage(packageName)?.let { launch ->
                    launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    startActivity(launch)
                }
            }
            rejectLastProfile(request)
            return
        }
        val retained =
            runCatching {
                ContextCompat.startForegroundService(
                    this,
                    Intent(this, UsqueVpnService::class.java)
                        .setAction(ACTION_RETAIN_TILE_CONNECTION),
                )
            }.isSuccess
        if (!retained) {
            request?.let {
                replyControlError(
                    it,
                    "TILE_START_FAILED",
                    "Android did not allow the VPN service to start from Quick Settings.",
                )
            }
            rejectLastProfile(request)
            return
        }
        beginConnection(profileJson)
        request?.let(::replyWithSnapshot)
    }

    /**
     * A bound tile request has already received its error reply. A started
     * request came through startForegroundService(): it must meet that
     * contract, and it must not retire a session this service still owns,
     * such as a running proxy-only connection.
     */
    private fun rejectLastProfile(request: Message?) {
        if (request == null) {
            acknowledgeForegroundStart()
            val decision = startDecision(connectionGeneration.get(), connectionWanted = activeProfileJson.get() != null)
            if (decision != ControlServiceStart.Decision.STOP_IDLE) return
        }
        stopStartedSelf()
    }

    private fun isVpnProtectionRetained(): Boolean = tunnel.get()?.fileDescriptor?.valid() == true

    private fun toggleFromTile(request: Message) {
        val anyFrontendActive = activeProfileJson.get() != null
        val vpnFrontendActive = anyFrontendActive && activeMode.get() == "vpn"
        when (
            QuickSettingsTileState.toggleAction(
                phase = snapshotState.phase,
                anyFrontendActive = anyFrontendActive,
                vpnFrontendActive = vpnFrontendActive,
                protectionRetained = isVpnProtectionRetained(),
            )
        ) {
            QuickSettingsTileState.ToggleAction.OPEN_APP_PROTECTION_ACTIVE -> {
                replyControlError(
                    request,
                    TILE_PROTECTION_ACTIVE_ERROR,
                    AndroidLocaleController.getString(this, R.string.tile_open_app),
                )
            }

            QuickSettingsTileState.ToggleAction.DISCONNECT -> {
                disconnect(stopService = true, request = request)
            }

            QuickSettingsTileState.ToggleAction.ERROR_PROXY_ONLY -> {
                replyControlError(
                    request,
                    "TILE_VPN_FRONTEND_INACTIVE",
                    AndroidLocaleController.getString(this, R.string.tile_proxy_only),
                )
            }

            QuickSettingsTileState.ToggleAction.CONNECT -> {
                connectLastProfile(request)
            }
        }
    }

    private fun notifyTileStateChanged() {
        val nextPresentation =
            QuickSettingsTileState.fromSnapshot(
                snapshotState.phase,
                activeProfileJson.get() != null && activeMode.get() == "vpn",
                isVpnProtectionRetained(),
            )
        if (nextPresentation == lastTilePresentation) return
        lastTilePresentation = nextPresentation
        TileService.requestListeningState(
            this,
            android.content.ComponentName(this, UsqueTileService::class.java),
        )
    }

    private fun startConnection(
        generation: Long,
        profileJson: String,
        networkRecovery: Boolean,
        recovering: Boolean,
    ) {
        if (!NativeEngine.isReady()) {
            fail(generation, "The Rust data channel is unavailable; no VPN interface was created.")
            return
        }
        val tunnelEnabled =
            try {
                VpnReconfigure.tunnelFrontendEnabled(profileJson)
            } catch (error: Exception) {
                fail(generation, "The VPN profile is invalid: ${safeMessage(error)}")
                return
            }
        activeMode.set(if (tunnelEnabled) "vpn" else "socks5")
        if (!tunnelEnabled) {
            startProxyConnection(generation, profileJson, recovering)
            return
        }
        val permissionRequired =
            try {
                VpnService.prepare(this) != null
            } catch (error: Exception) {
                fail(generation, "Android could not verify VPN permission.")
                return
            }
        if (permissionRequired) {
            fail(generation, "VPN_PERMISSION_DENIED", "VPN permission is not granted.")
            return
        }

        val profile =
            try {
                AndroidVpnProfile.parse(profileJson)
            } catch (error: Exception) {
                fail(generation, "The VPN profile is invalid: ${safeMessage(error)}")
                return
            }
        val secret =
            try {
                loadWarpSecret(profile.id, profileJson)
            } catch (error: Exception) {
                fail(
                    generation,
                    "IDENTITY_INVALID",
                    "Android Keystore could not read the WARP identity.",
                )
                return
            }
        if (secret == null) {
            fail(
                generation,
                "IDENTITY_INVALID",
                "This profile has no Consumer WARP identity.",
            )
            return
        }

        try {
            val assignment =
                try {
                    inspectAssignment(secret)
                } catch (error: Exception) {
                    fail(
                        generation,
                        "IDENTITY_INVALID",
                        "The stored WARP identity is invalid: ${safeMessage(error)}",
                    )
                    return
                }
            val routePlan =
                try {
                    planRoutes(profile)
                } catch (error: Exception) {
                    fail(generation, "The bypass route configuration is unsafe: ${safeMessage(error)}")
                    return
                }
            val restart = pendingTunRestart
            val startup =
                try {
                    ProxyChainVpnLifecycle.prepare(
                        proxyChain = profile.proxyChainEnabled,
                        isCurrent = { isCurrent(generation) },
                        awaitPhysicalNetwork = {
                            awaitPhysicalNetwork(generation, requireDns = profile.requiresPhysicalDns)
                        },
                        establishTun = {
                            ensureTunOnOwner(
                                generation,
                                profile,
                                assignment,
                                routePlan,
                                protectionProfile = profileJson,
                                retainExisting = restart == TunRestartDecision.RETAIN,
                            )
                        },
                    )
                } catch (error: PerAppProxyEmptyException) {
                    fail(
                        generation,
                        ANDROID_PER_APP_EMPTY,
                        "No selected apps are still installed for per-app proxy.",
                    )
                    return
                } catch (error: Exception) {
                    fail(generation, "Android refused the VPN configuration: ${safeMessage(error)}")
                    return
                }
            val descriptor =
                when (startup) {
                    is ProxyChainVpnLifecycle.Startup.Ready -> {
                        startup.descriptor
                    }

                    ProxyChainVpnLifecycle.Startup.Cancelled -> {
                        return
                    }

                    ProxyChainVpnLifecycle.Startup.WaitingForNetwork -> {
                        fail(
                            generation,
                            "ANDROID_WAITING_FOR_PHYSICAL_NETWORK",
                            "Android did not provide a usable non-VPN physical network within 8 seconds.",
                        )
                        return
                    }

                    ProxyChainVpnLifecycle.Startup.TunUnavailable -> {
                        fail(generation, "Android refused to create the VPN interface.")
                        return
                    }
                }
            if (!isCurrent(generation)) return
            postPhase(generation, "connectingH3", null)
            val proxyPassword = loadProxyPassword(profile.id, profileJson)
            val progress = watchRegionStartup(generation, profileJson)
            val startResult =
                try {
                    val nativeProfile = ContinuousConnectionIntent.native(profileJson, recovering)
                    if (profile.vpnGateEnabled) {
                        NativeEngine.startProxy(nativeProfile, secret, proxyPassword, this)
                    } else {
                        NativeEngine.start(
                            descriptor.fd,
                            nativeProfile,
                            secret,
                            proxyPassword,
                            this,
                        )
                    }
                } finally {
                    progress?.invoke()
                    proxyPassword.fill(0)
                }
            if (startResult != NativeEngine.OK) {
                // A superseded startup may share the TUN retained by recovery.
                // Retire its native owner without closing that Java descriptor.
                if (!isCurrent(generation)) {
                    stopNativeRuntime(beginNativeStop())
                    return
                }
                val failure = nativeStartFailure(startResult)
                if (!profile.killSwitch && !networkRecovery && !profile.proxyChainEnabled && !accountHandoff.retained) {
                    closeOwnedTun(generation, descriptor)
                }
                fail(generation, failure.code, failure.message, failure.gateStatus, failure.details)
                return
            }
            if (profile.vpnGateEnabled) {
                val finalNetwork =
                    try {
                        val native = awaitFinalNetwork(generation, JSONObject(profileJson).optBoolean("continuous"))
                        val network = VpnGateNetwork.parse(native.getJSONObject("final_network"))
                        if (!isCurrent(generation)) {
                            stopNativeRuntime(beginNativeStop())
                            return
                        }
                        network
                    } catch (_: Exception) {
                        // A failed native chain can withdraw its final network before
                        // Java attaches it. Capture that cause before stop clears it.
                        val failure = nativeStartFailure(NativeEngine.ERROR_TRANSPORT_FAILURE)
                        stopNativeRuntime(beginNativeStop())
                        if (failure.details != null) {
                            fail(generation, failure.code, failure.message, failure.gateStatus, failure.details)
                        } else {
                            fail(
                                generation,
                                "ANDROID_TUN_FAILED",
                                "Could not read the final VPN network configuration.",
                            )
                        }
                        return
                    }
                val finalDescriptor =
                    try {
                        ensureTunOnOwner(generation, profile, assignment, routePlan, profileJson, false, finalNetwork)
                            ?: error("Android refused the final VPN interface")
                    } catch (_: Exception) {
                        stopNativeRuntime(beginNativeStop())
                        fail(generation, "ANDROID_TUN_FAILED", "Could not apply the VPN Gate network configuration.")
                        return
                    }
                if (!isCurrent(generation)) {
                    stopNativeRuntime(beginNativeStop())
                    return
                }
                val attached =
                    withProxyPassword(profileJson) { NativeEngine.attachTun(finalDescriptor.fd, profileJson, it) }
                if (attached != NativeEngine.OK) {
                    val failure = nativeStartFailure(attached)
                    stopNativeRuntime(beginNativeStop())
                    fail(generation, failure.code, failure.message, failure.gateStatus, failure.details)
                    return
                }
            }
            if (!isCurrent(generation)) {
                stopNativeRuntime(beginNativeStop())
                return
            }
            mainHandler.post {
                if (isCurrent(generation)) {
                    nativeRuntimeActive.set(true)
                    ensureStatusTask()
                    refreshNativeSnapshot()
                }
            }
        } finally {
            secret.fill(0)
        }
    }

    private fun startProxyConnection(
        generation: Long,
        profileJson: String,
        recovering: Boolean,
    ) {
        val profileId =
            try {
                JSONObject(profileJson).getString("id")
            } catch (error: Exception) {
                fail(generation, "The proxy profile is invalid: ${safeMessage(error)}")
                return
            }
        val secret =
            try {
                loadWarpSecret(profileId, profileJson)
            } catch (_: Exception) {
                null
            }
        if (secret == null) {
            fail(
                generation,
                "IDENTITY_INVALID",
                "This proxy profile has no Consumer WARP identity.",
            )
            return
        }
        try {
            if (!JSONObject(profileJson).optBoolean("continuous") && !awaitPhysicalNetwork(generation)) {
                fail(
                    generation,
                    "ANDROID_WAITING_FOR_PHYSICAL_NETWORK",
                    "Android did not provide a usable non-VPN physical network within 8 seconds.",
                )
                return
            }
            postPhase(generation, "connectingH3", null)
            val proxyPassword = loadProxyPassword(profileId, profileJson)
            val progress = watchRegionStartup(generation, profileJson)
            val result =
                try {
                    NativeEngine.startProxy(
                        ContinuousConnectionIntent.native(profileJson, recovering),
                        secret,
                        proxyPassword,
                        this,
                    )
                } finally {
                    progress?.invoke()
                    proxyPassword.fill(0)
                }
            if (result != NativeEngine.OK) {
                val failure = nativeStartFailure(result)
                fail(generation, failure.code, failure.message, failure.gateStatus, failure.details)
                return
            }
            if (!isCurrent(generation)) {
                stopNativeRuntime(beginNativeStop())
                return
            }
            mainHandler.post {
                if (isCurrent(generation)) {
                    nativeRuntimeActive.set(true)
                    ensureStatusTask()
                    refreshNativeSnapshot()
                }
            }
        } finally {
            secret.fill(0)
        }
    }

    private fun loadWarpSecret(
        profileId: String,
        profileJson: String,
        readOnly: Boolean = false,
    ): ByteArray? {
        val store = SecureIdentityStore(this)
        val encodedRollback =
            runCatching {
                store.get(
                    profileId,
                    SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY,
                )
            }.getOrNull()
        val current = store.get(profileId, SecureIdentityStore.Record.WARP_SECRET)
        try {
            val authority = identityReplacementAuthority(profileId) ?: return null
            return authority.loadSecret(
                profileJson = profileJson,
                current = current,
                encodedRollback = encodedRollback,
                readOnly = readOnly,
                readCurrent = { store.get(profileId, SecureIdentityStore.Record.WARP_SECRET) },
                discardRollback = {
                    store.delete(profileId, SecureIdentityStore.Record.PENDING_REPLACEMENT_IDENTITY)
                },
            )
        } catch (_: Exception) {
            return null
        } finally {
            current?.fill(0)
            encodedRollback?.fill(0)
        }
    }

    private fun identityReplacementAuthority(profileId: String): IdentityReplacementAuthority? {
        val configPath = File(noBackupFilesDir, "usque_config/profiles-v2.json").absolutePath
        val response =
            NativeEngine.applyProfileCommand(
                configPath,
                """{"command":"list_profiles"}""",
            ) ?: return null
        return IdentityReplacementAuthority.fromCatalog(profileId, response)
    }

    private fun inspectAssignment(secret: ByteArray): WarpAddressAssignment {
        val metadata =
            NativeEngine.inspectWarpSecret(secret)
                ?: throw IllegalArgumentException("identity metadata is unavailable")
        return WarpAddressAssignment.parse(metadata)
    }

    private fun planRoutes(profile: AndroidVpnProfile): RoutePlan =
        VpnRoutePlanner.plan(
            includeIpv4 = true,
            includeIpv6 = true,
            allowLan = profile.allowLan,
            bypassCidrs = emptyList(),
            supportsRouteExclusion = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU,
        )

    private fun closeOwnedTun(
        generation: Long,
        descriptor: ParcelFileDescriptor,
    ) {
        generationOwner.submit(generation) {
            if (tunnel.compareAndSet(descriptor, null)) {
                closeQuietly(descriptor)
                trackVpnSession(false)
                lastTunIdentity.set(null)
            }
        }
    }

    private fun ensureTunOnOwner(
        generation: Long,
        profile: AndroidVpnProfile,
        assignment: WarpAddressAssignment,
        routePlan: RoutePlan,
        protectionProfile: String,
        retainExisting: Boolean,
        finalNetwork: VpnGateNetwork? = null,
    ): ParcelFileDescriptor? {
        val operation =
            generationOwner.submit(generation) {
                // Establish and publish in one main-thread operation, serialized
                // with network callbacks, Disconnect and replacement intents.
                val previousDescriptor = tunnel.get()
                ensureTun(profile, assignment, routePlan, retainExisting, finalNetwork)?.also {
                    lastTunIdentity.set(tunIdentity(profile))
                    establishedTunProtection.published(it, previousDescriptor, protectionProfile)
                    trackVpnSession(true)
                    snapshotState.killSwitchEnabled = accountHandoff.retainAfterFailure(profile.killSwitch)
                }
            }
        return try {
            operation.get(10, TimeUnit.SECONDS)
        } catch (error: java.util.concurrent.ExecutionException) {
            throw (error.cause as? Exception ?: error)
        } catch (error: Exception) {
            // Cancel queued work. An already-started owner operation still keeps
            // its TUN published so a timeout cannot release protection.
            operation.cancel(false)
            throw error
        }
    }

    private fun ensureTun(
        profile: AndroidVpnProfile,
        assignment: WarpAddressAssignment,
        routePlan: RoutePlan,
        retainExisting: Boolean,
        finalNetwork: VpnGateNetwork? = null,
    ): ParcelFileDescriptor? {
        val existing = tunnel.get()
        if (retainExisting && existing != null) {
            return existing
        }
        val created = establishVpn(profile, assignment, routePlan, finalNetwork) ?: return null
        val previous = tunnel.getAndSet(created)
        if (previous != null && previous !== created) {
            closeQuietly(previous)
        }
        return created
    }

    private fun establishVpn(
        profile: AndroidVpnProfile,
        assignment: WarpAddressAssignment,
        routePlan: RoutePlan,
        finalNetwork: VpnGateNetwork? = null,
    ): ParcelFileDescriptor? {
        val builder =
            Builder()
                .setSession(profile.name)
                .setMtu(finalNetwork?.mtu ?: profile.mtu)
                .setBlocking(false)
        networkMonitor.underlyingNetwork()?.let { network ->
            builder.setUnderlyingNetworks(arrayOf(network))
        }
        if (finalNetwork != null) {
            finalNetwork.ipv4?.let { builder.addAddress(it, 32) }
            finalNetwork.ipv6?.let { builder.addAddress(it, 128) }
        } else {
            builder.addAddress(assignment.ipv4, 32)
            builder.addAddress(assignment.ipv6, 128)
        }
        val advertisedDns =
            if (profile.splitDnsEnabled) {
                listOf(
                    InetAddress.getByName(SPLIT_DNS_IPV4),
                    InetAddress.getByName(SPLIT_DNS_IPV6),
                ).filter {
                    finalNetwork == null ||
                        if (it is java.net.Inet4Address) finalNetwork.ipv4 != null else finalNetwork.ipv6 != null
                }
            } else {
                if (profile.dnsMode == "tunnel") finalNetwork?.dns ?: profile.dnsServers else profile.dnsServers
            }
        advertisedDns.forEach(builder::addDnsServer)
        routePlan.included.forEach { route ->
            builder.addRoute(route.address, route.prefixLength)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            routePlan.excluded.forEach { route ->
                builder.excludeRoute(IpPrefix(route.address, route.prefixLength))
            }
        }
        if (profile.splitDnsEnabled) {
            // Exact routes keep the in-process DNS listener inside the TUN even
            // when fd00::/8 is otherwise excluded by Allow LAN.
            builder.addRoute(InetAddress.getByName(SPLIT_DNS_IPV4), 32)
            builder.addRoute(InetAddress.getByName(SPLIT_DNS_IPV6), 128)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            builder.setMetered(false)
        }
        when (val plan = currentPerAppPlan()) {
            PerAppPlan.None -> {}

            PerAppPlan.Empty -> {
                throw PerAppProxyEmptyException()
            }

            is PerAppPlan.Allow -> {
                var added = 0
                for (allowed in plan.packages) {
                    try {
                        builder.addAllowedApplication(allowed)
                        added += 1
                    } catch (_: PackageManager.NameNotFoundException) {
                        // Uninstalled between planning and establish; skip.
                    }
                }
                if (added == 0) {
                    throw PerAppProxyEmptyException()
                }
            }

            is PerAppPlan.Disallow -> {
                for (excluded in plan.packages) {
                    try {
                        builder.addDisallowedApplication(excluded)
                    } catch (_: PackageManager.NameNotFoundException) {
                        // Uninstalled between planning and establish; it has
                        // no traffic left to exclude, so the tunnel stays whole.
                    }
                }
            }
        }
        return builder.establish()
    }

    private fun tunIdentity(profile: AndroidVpnProfile): TunIdentity =
        TunIdentity.from(profile, PerAppProxyStore.load(this))

    private fun currentPerAppPlan(): PerAppPlan =
        PerAppProxyApplier.plan(
            settings = PerAppProxyStore.load(this),
            isInstalled = ::packageInstalled,
            selfPackage = packageName,
        )

    private fun packageInstalled(packageName: String): Boolean =
        try {
            packageManager.getApplicationInfo(packageName, 0)
            true
        } catch (_: PackageManager.NameNotFoundException) {
            false
        }

    private fun applyPerAppFilter(request: Message) {
        try {
            check(PerAppProxyStore.preferences(this).revision() >= request.data.getLong("revision", 0L))
            PerAppProxyStore.load(this)
        } catch (_: Exception) {
            replyControlError(request, "PER_APP_STORE_FAILED", "Android could not read the committed per-app policy.")
            return
        }
        val profileJson = activeProfileJson.get()
        val tunnelOn =
            profileJson != null &&
                runCatching { VpnReconfigure.tunnelFrontendEnabled(profileJson) }
                    .getOrDefault(false)
        if (profileJson.isNullOrEmpty() || !nativeRuntimeActive.get() || !tunnelOn) {
            request.let(::replyWithSnapshot)
            return
        }
        beginConnection(
            profileJson,
            lastProfile() ?: profileJson,
            newSession = false,
        )
        request.let(::replyWithSnapshot)
    }

    // Remove recovery state before the service can be stopped.
    @SuppressLint("ApplySharedPref", "UseKtx")
    private fun revokeRecoveryIntent(): Boolean {
        val revoked =
            runCatching { recoveryPreferences.revokeRecovery(RECOVERY_PROFILE, holdOwners = true) }.getOrDefault(false)
        trackVpnSession(false)
        return revoked
    }

    private fun disconnect(
        stopService: Boolean,
        request: Message? = null,
        terminalFailure: ConnectionFailure? = null,
    ) {
        if (snapshotState.clearing) return
        sessionNetworkRecovery.cancel()
        accountHandoff.disconnect()
        diagnosticProbes.cancel()
        val revoked = revokeRecoveryIntent()
        recoveryCleanupPending.set(!revoked)
        val failure =
            if (revoked) {
                terminalFailure
            } else {
                ConnectionFailure("DISCONNECT_CLEANUP_FAILED", "Recovery cleanup failed. Retry disconnecting.")
            }
        lastTunIdentity.set(null)
        pendingTunRestart = TunRestartDecision.TEARDOWN
        val previousLogContext = currentLogContext()
        val generation = advanceConnectionGeneration()
        settingsApplication.cancel()
        runtimeReconfigureInFlight = false
        networkMonitor.bumpGeneration()
        activeProfileJson.set(null)
        val stoppedMode = activeMode.getAndSet(null)
        nativeRuntimeActive.set(false)
        val stopTicket = beginNativeStop(previousLogContext, AndroidLogStore.StopSource.DISCONNECT)
        stopStatusTask()
        NativeEngine.cancel()
        val descriptor = tunnel.getAndSet(null)
        closeQuietly(descriptor)
        // Joining the native Tokio thread is cleanup, not part of the user
        // visible disconnect. Java's TUN handle and the cancellation gate are
        // closed; native duplicate-FD and worker completion are tracked below.
        submitNativeStop(stopTicket) { confirmed ->
            mainHandler.post {
                if (connectionGeneration.get() == generation) {
                    if (confirmed) {
                        if (revoked && recoveryPreferences.finishStop()) {
                            // A confirmed stop retires the old runtime. A later
                            // observation can now report the saved settings as deferred.
                            settingsUncertain = false
                            confirmedSettingsProfile = null
                        } else if (revoked) {
                            recoveryCleanupPending.set(true)
                            snapshotState.resetForDisconnect(
                                ConnectionFailure("DISCONNECT_CLEANUP_FAILED", "Recovery cleanup needs a retry."),
                            )
                        }
                        if (stopService) stopStartedSelf()
                    }
                    broadcastSnapshot()
                    if (!confirmed) {
                        val cleanupWarning = "Native cleanup is not confirmed. Retry before reconnecting."
                        if (failure == null) {
                            fail(generation, cleanupWarning)
                        } else {
                            // Keep the original error and pending-cleanup evidence.
                            snapshotState.warning = "${failure.message.take(384)}\n$cleanupWarning"
                            broadcastSnapshot()
                        }
                    }
                }
            }
        }
        snapshotState.resetForDisconnect(failure)
        notifyTileStateChanged()
        recordLog(
            AndroidLogStore.Event.CONNECTION_STOPPED,
            phase = snapshotState.phase,
            mode = stoppedMode,
            context = previousLogContext,
        )
        broadcastSnapshot()
        if (!revoked && request != null && failure != null) {
            replyControlError(request, failure.code, failure.message)
        } else {
            request?.let(::replyWithSnapshot)
        }
        foreground.demote()
    }

    // Clear recovery state before acknowledging the destructive request.
    @SuppressLint("ApplySharedPref", "UseKtx")
    private fun clearAllData(request: Message) {
        if (!request.data.getBoolean("confirmed", false)) {
            replyControlError(
                request,
                "CONFIRMATION_REQUIRED",
                "Clear All Data requires an explicit confirmation.",
            )
            return
        }
        snapshotState.beginClear()
        recoveryCleanupPending.set(!revokeRecoveryIntent())
        diagnosticProbes.cancel()
        sessionNetworkRecovery.cancel()
        accountHandoff.disconnect()
        val previousLogContext = currentLogContext()
        val generation = advanceConnectionGeneration()
        settingsApplication.cancel()
        networkMonitor.bumpGeneration()
        activeProfileJson.set(null)
        activeMode.set(null)
        nativeRuntimeActive.set(false)
        val stopTicket = beginNativeStop(previousLogContext, AndroidLogStore.StopSource.CLEAR)
        stopStatusTask()
        snapshotState.phase = "disconnecting"
        snapshotState.warning = null
        notifyTileStateChanged()
        broadcastSnapshot()
        NativeEngine.cancel()
        val descriptor = tunnel.getAndSet(null)
        closeQuietly(descriptor)
        submitNativeStop(stopTicket) { confirmed ->
            mainHandler.post {
                if (connectionGeneration.get() == generation) {
                    if (!confirmed) {
                        failClear(request, "NATIVE_STOP_UNCONFIRMED", "Native cleanup has not completed.")
                        return@post
                    }
                    try {
                        AndroidPolicyStore.clear(this)
                        recoveryCleanupPending.set(false)
                        AndroidLocaleController.clear(this)
                    } catch (_: Exception) {
                        failClear(request, "POLICY_CLEAR_FAILED", "Android could not clear persisted policy.")
                        return@post
                    }
                    // A barrier puts the final wipe after every older settings
                    // write. Requests arriving during clear are rejected below.
                    settingsExecutor.execute {
                        val reset =
                            runCatching {
                                // Drain earlier MRS commits in this process before
                                // acknowledging the wipe to the app process.
                                groupRuleExecutor.submit {}.get(15, TimeUnit.SECONDS)
                                requireNotNull(NativeEngine.networkSettings(settingsPath, "{\"command\":\"reset\"}"))
                            }
                        mainHandler.post resetDone@{
                            if (!isCurrent(generation)) return@resetDone
                            if (reset.isFailure) {
                                failClear(request, "CLEAR_ALL_FAILED", "Network settings could not be reset.")
                                return@resetDone
                            }
                            logStore.clearAndPause().whenComplete { cleared, error ->
                                mainHandler.post logCleared@{
                                    if (!isCurrent(generation)) return@logCleared
                                    if (error != null || cleared != true) {
                                        failClear(
                                            request,
                                            "CLEAR_ALL_FAILED",
                                            "Android logs could not be cleared.",
                                        )
                                        return@logCleared
                                    }
                                    settingsPublication.clear()
                                    confirmedSettingsProfile = null
                                    settingsUncertain = false
                                    runtimeReconfigureInFlight = false
                                    diagnosticProbes.cancel()
                                    snapshotState.acknowledgeClear()
                                    notifyTileStateChanged()
                                    broadcastSnapshot()
                                    replyWithSnapshot(request)
                                    foreground.demote()
                                    stopStartedSelf()
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    private fun failClear(
        request: Message,
        code: String,
        message: String,
    ) {
        runtimeReconfigureInFlight = false
        confirmedSettingsProfile = null
        settingsPublication.clear()
        logStore.resume()
        snapshotState.failClear(ConnectionFailure(code, message))
        if (!nativeStops.pendingCleanup()) stopStartedSelf()
        notifyTileStateChanged()
        broadcastSnapshot()
        foreground.demote()
        replyControlError(request, code, message)
    }

    private fun beginNativeStop(
        context: ServiceLogContext = currentLogContext(),
        source: AndroidLogStore.StopSource = AndroidLogStore.StopSource.STARTUP_RETIRE,
    ): Long {
        val ticket = nativeStops.begin()
        nativeStopLogContexts[ticket] = context
        recordLog(
            AndroidLogStore.Event.NATIVE_STOP_REQUESTED,
            stopTicket = ticket,
            context = context,
            stopSource = source,
        )
        return ticket
    }

    private fun stopNativeRuntime(
        ticket: Long,
        keepPreparation: Boolean = false,
    ): Boolean {
        if (!keepPreparation) preparedExits.set(false)
        val confirmed = nativeStops.stopOnce { NativeEngine.stop(keepPreparation) }
        nativeStops.complete(ticket, confirmed)
        // A superseded startup can complete after the Disconnect callback.
        // Do not leave a cached pending_cleanup flag on the last snapshot.
        if (!nativeStops.pendingCleanup()) {
            mainHandler.post {
                if (!destroyed && snapshotState.phase == "disconnected" && !nativeStops.pendingCleanup()) {
                    broadcastSnapshot()
                }
            }
        }
        recordLog(
            if (confirmed) {
                AndroidLogStore.Event.NATIVE_STOP_COMPLETED
            } else {
                AndroidLogStore.Event.NATIVE_STOP_UNCONFIRMED
            },
            errorType = if (confirmed) null else "NATIVE_STOP_UNCONFIRMED",
            stopTicket = ticket,
            context = nativeStopLogContexts.remove(ticket) ?: currentLogContext(),
        )
        return confirmed
    }

    private fun submitNativeStop(
        ticket: Long = beginNativeStop(),
        keepPreparation: Boolean = false,
        completed: (Boolean) -> Unit = {},
    ): Future<Boolean> =
        try {
            stopExecutor.submit<Boolean> {
                val confirmed = stopNativeRuntime(ticket, keepPreparation)
                completed(confirmed)
                confirmed
            }
        } catch (error: java.util.concurrent.RejectedExecutionException) {
            nativeStops.complete(ticket, false)
            throw error
        }

    private fun handleUnderlyingNetworkChanged(
        selectedNetwork: Network?,
        generation: Long,
    ) {
        // A native error can already exist while the last periodic sample still
        // says Connected. Consume its typed cause before a physical callback
        // admits recovery on the new network.
        if (nativeRuntimeActive.get()) {
            val pendingFailure =
                readNativeSessionSnapshot(
                    generation = connectionGeneration::get,
                    active = { !destroyed && nativeRuntimeActive.get() },
                    read = { runCatching { NativeEngine.snapshot()?.let(::JSONObject) }.getOrNull() },
                )
            if (pendingFailure != null && isCurrent(pendingFailure.generation) &&
                pendingFailure.value.optString("phase") == "error"
            ) {
                applyNativeSnapshot(pendingFailure.value, failureNetworkGeneration = nativeNetworkGeneration)
            }
        }
        val recoveringSession =
            sessionNetworkRecovery.networkChanged(generation, selectedNetwork != null)
        // The native generation notification can wake migration immediately.
        // Update the VPN underlay first, but always invalidate the old generation
        // even if Android refuses the update. Every new socket still needs
        // independent protection and an exact-generation bind.
        try {
            if (tunnel.get() != null) {
                setUnderlyingNetworks(selectedNetwork?.let { arrayOf(it) } ?: emptyArray())
            }
        } finally {
            NativeEngine.notifyNetworkChanged(generation)
            nativeNetworkGeneration = generation
        }
        recordLog(
            AndroidLogStore.Event.NETWORK_CHANGED,
            phase = snapshotState.phase,
            mode = activeMode.get(),
        )

        if (recoveringSession || nativeRuntimeActive.get() || tunnel.get() != null) {
            // PhysicalNetworkMonitor selects on mainHandler. Publish before
            // another lifecycle command can replace this connection intent.
            snapshotState.noteUnderlyingNetworkChange(selectedNetwork != null)
            updateNotification()
            notifyTileStateChanged()
            broadcastSnapshot()
            if (!recoveringSession && nativeRuntimeActive.get() && snapshotState.phase != "error") {
                ensureStatusTask()
            }
        }
    }

    private fun canRecoverVpnSession(): Boolean {
        if (destroyed || snapshotState.clearing || runtimeReconfigureInFlight ||
            settingsApplication.busy || settingsUncertain
        ) {
            return false
        }
        val profile = activeProfileJson.get() ?: return false
        return runCatching {
            val json = JSONObject(profile)
            if (VpnReconfigure.tunnelFrontendEnabled(json)) AndroidVpnProfile.parse(profile)
            if (json.optBoolean("continuous", false)) {
                activeMode.get() in setOf("vpn", "socks5", "httpProxy")
            } else {
                activeMode.get() == "vpn" && tunnel.get()?.fileDescriptor?.valid() == true &&
                    ConnectIpRecoveryPolicy.canRecoverProfile(json)
            }
        }.getOrDefault(false)
    }

    private fun canRecoverFailure(
        reason: ConnectionFailure,
        startup: Boolean = false,
    ): Boolean {
        if (!canRecoverVpnSession()) return false
        val profile = activeProfileJson.get() ?: return false
        return runCatching {
            if (startup && !sessionNetworkRecovery.active && !JSONObject(profile).optBoolean("continuous", false)) {
                return@runCatching false
            }
            if (ChainProfileFields.enabled(JSONObject(profile))) {
                val gate = reason.gateStatus?.let(::JSONObject)
                if (startup) {
                    ConnectIpRecoveryPolicy.canRecoverChainStartup(reason.code, reason.details, gate)
                } else {
                    ConnectIpRecoveryPolicy.canRecoverChainFailure(reason.details, reason.code, gate)
                }
            } else if (startup) {
                ConnectIpRecoveryPolicy.canRecoverStartup(reason.code, reason.details) ||
                    ConnectIpRecoveryPolicy.canRecoverOnNetworkChange(
                        reason.details,
                        reason.code,
                        sessionNetworkRecovery.active,
                    )
            } else {
                ConnectIpRecoveryPolicy.canRecoverFailure(reason.details, reason.code) ||
                    ConnectIpRecoveryPolicy.canRecoverOnNetworkChange(
                        reason.details,
                        reason.code,
                        nativeRuntimeActive.get(),
                    )
            }
        }.getOrDefault(false)
    }

    private fun awaitPhysicalNetwork(
        connectionToken: Long,
        requireDns: Boolean = false,
    ): Boolean {
        val continuous =
            activeProfileJson.get()?.let {
                runCatching { JSONObject(it).optBoolean("continuous") }.getOrDefault(false)
            } == true
        do {
            if (networkMonitor.awaitPhysicalNetwork(
                    isCurrent = { isCurrent(connectionToken) },
                    waitMillis = if (continuous) 1_000L else PHYSICAL_NETWORK_WAIT_MILLIS,
                    requireDns = requireDns,
                )
            ) {
                return true
            }
        } while (continuous && isCurrent(connectionToken))
        return false
    }

    private fun awaitFinalNetwork(
        generation: Long,
        continuous: Boolean,
    ): JSONObject {
        var lastProgress: String? = null
        while (isCurrent(generation)) {
            val snapshot = JSONObject(NativeEngine.snapshot() ?: error("Missing native snapshot"))
            val progress = VpnGateFields.startupProgress(snapshot)
            if (progress != null && progress != lastProgress) {
                lastProgress = progress
                mainHandler.post {
                    if (isCurrent(generation) && !nativeRuntimeActive.get()) {
                        // The final TUN is still pending. Leave phase and settings ownership with startup.
                        snapshotState.vpnGateJson = progress
                        publishSnapshot()
                    }
                }
            }
            if (snapshot.optJSONObject("final_network") != null || !continuous ||
                snapshot.optString("phase") == "error"
            ) {
                return snapshot
            }
            // One service worker owns startup; UI stop revokes its generation.
            Thread.sleep(100)
        }
        error("Startup cancelled")
    }

    private fun ensureStatusTask() {
        synchronized(statusTaskLock) {
            if (destroyed || statusTask?.isDone == false) return
            val generation = ++statusTaskGeneration
            val cadence = StatusSamplingCadence(NATIVE_STATUS_INTERVAL_MILLIS)

            fun scheduleNext(delayMillis: Long) {
                statusTask =
                    statusExecutor.schedule(
                        {
                            val current =
                                synchronized(statusTaskLock) {
                                    !destroyed && generation == statusTaskGeneration
                                }
                            if (current) {
                                if (cadence.takeDue(SystemClock.elapsedRealtime())) {
                                    refreshNativeSnapshotInBackground()
                                }
                                synchronized(statusTaskLock) {
                                    if (!destroyed && generation == statusTaskGeneration) {
                                        scheduleNext(cadence.delayUntilNext(SystemClock.elapsedRealtime()))
                                    }
                                }
                            }
                        },
                        delayMillis,
                        TimeUnit.MILLISECONDS,
                    )
            }
            scheduleNext(0)
        }
    }

    private fun stopStatusTask() {
        synchronized(statusTaskLock) {
            // A task already inside JNI may finish, but cannot queue another
            // beat after disconnect/destroy or replace a newer task's future.
            statusTaskGeneration++
            statusTask?.cancel(false)
            statusTask = null
        }
    }

    private class VpnPermissionRequired : Exception()

    private fun networkSettingsRequest(
        request: Message,
        automaticGroupRefresh: Boolean = false,
    ) {
        if (snapshotState.clearing) {
            replySettings(request, null, "NETWORK_SETTINGS_UNCONFIRMED")
            return
        }
        val generation = connectionGeneration.get()
        settingsApplication.cancelIfStale(generation)
        val phase = snapshotState.phase
        val available =
            !destroyed && !settingsApplication.busy && !settingsUncertain && !runtimeReconfigureInFlight &&
                nativeRuntimeActive.get() && phase in setOf("connected", "degraded")
        val scenario = request.what == MSG_SCENARIOS
        val scenarioAction =
            if (scenario) {
                runCatching { ScenarioFields.action(request.data.getString("settings_request").orEmpty()) }.getOrNull()
            } else {
                null
            }
        if (scenario && scenarioAction == null) {
            replySettings(request, null, "SCENARIO_INVALID")
            return
        }
        val activatingScenario = scenarioAction?.let(ScenarioFields::activates) == true
        if (!automaticGroupRefresh && (request.what == MSG_SAVE_SETTINGS || activatingScenario) &&
            phase == "disconnected" && preparedExits.get()
        ) {
            preparedExits.set(false)
            engineExecutor.execute { releasePreparation() }
        }
        if (activatingScenario &&
            (
                settingsApplication.busy || settingsUncertain || runtimeReconfigureInFlight ||
                    phase !in setOf("disconnected", "idle", "error", "connected", "degraded")
            )
        ) {
            replySettings(request, null, "SCENARIO_BUSY")
            return
        }
        val saving = request.what == MSG_SAVE_SETTINGS || activatingScenario
        val token = if (saving && available) settingsApplication.begin(generation) else null
        val vpnAuthorized = !activatingScenario || VpnService.prepare(this) == null
        val proxyOnly = available && activeMode.get() != "vpn"
        settingsExecutor.execute {
            val outcome =
                runCatching {
                    val command =
                        if (scenario) {
                            JSONObject()
                                .put("request", JSONObject(request.data.getString("settings_request").orEmpty()))
                                .put("phase", phase)
                                .put("available", available)
                                .put("session_id", generation.toString())
                                .put("vpn_authorized", vpnAuthorized)
                        } else if (saving) {
                            JSONObject(request.data.getString("settings_request").orEmpty()).apply {
                                // Ask before the native save. Rejecting a live transition must
                                // leave both the saved profile and existing listeners intact.
                                if (proxyOnly && NetworkSettingsFields.enablesVpn(this) &&
                                    runCatching { VpnService.prepare(this@UsqueVpnService) != null }.getOrDefault(true)
                                ) {
                                    throw VpnPermissionRequired()
                                }
                                put("command", "save")
                                put("phase", phase)
                                put("available", available)
                                put("session_id", generation.toString())
                            }
                        } else {
                            JSONObject().put("command", "get")
                        }
                    JSONObject(
                        requireNotNull(
                            if (scenario) {
                                if (activatingScenario) {
                                    val preflight =
                                        JSONObject(command.toString())
                                            .put(
                                                "request",
                                                ScenarioFields.previewRequest(command.getJSONObject("request")),
                                            )
                                    val prepared =
                                        JSONObject(
                                            requireNotNull(
                                                NativeEngine.scenarioCommand(settingsPath, preflight.toString()),
                                            ),
                                        )
                                    command.put("identity_account_id", validateScenarioIdentity(prepared))
                                }
                                NativeEngine.scenarioCommand(settingsPath, command.toString())
                            } else {
                                NativeEngine.networkSettings(settingsPath, command.toString())
                            },
                        ),
                    ).also { source ->
                        if (source.optJSONObject("preview_target") != null) validateScenarioIdentity(source)
                        source.remove("preview_target")
                    }
                }
            mainHandler.post {
                val source = outcome.getOrNull()
                if (source == null) {
                    val failure = outcome.exceptionOrNull()
                    if (token != null) settingsApplication.finish(token, generation)
                    replySettings(
                        request,
                        null,
                        when {
                            scenario -> ScenarioFields.failure(failure?.message)
                            failure is VpnPermissionRequired -> NetworkSettingsFields.VPN_PERMISSION_REQUIRED
                            else -> RoutingSettingsError.nativeFailure(failure?.message)
                        },
                    )
                    return@post
                }
                val target = source.optJSONObject("target")?.toString()
                source.remove("target")
                val settings = if (scenario) source.optJSONObject("network_settings")?.toString() else source.toString()
                source.remove("network_settings")
                val json = source.toString()
                if (isCurrent(generation) && (token == null || settingsApplication.owns(token, generation))) {
                    if (settings != null) publishSettings(settings)
                }
                // Session cancellation retires application ownership, not the
                // durable acknowledgement owed to this save's caller.
                replySettings(request, json, null)
                if (token == null || !isCurrent(generation) || !settingsApplication.owns(token, generation)) return@post
                if (target == null || snapshotState.phase !in setOf("connected", "degraded")) {
                    settingsApplication.finish(token, generation)
                    observeNetworkSettings()
                    return@post
                }
                val operation =
                    if (scenario) {
                        JSONObject(request.data.getString("settings_request").orEmpty()).getString("operation_id")
                    } else {
                        source.getString("operation_id")
                    }
                if (!settingsApplication.committed(token, generation, operation)) return@post
                if (scenario) {
                    accountHandoff
                        .request(
                            appliedProfile = establishedTunProtection.profileFor(tunnel.get()),
                            tunnelOwned = tunnel.get()?.fileDescriptor?.valid() == true,
                            mode = activeMode.get(),
                            runtimeProfile = activeProfileJson.get(),
                            phase = snapshotState.phase,
                            requireProxyChain = false,
                        )?.let(accountHandoff::begin)
                }
                if (scenario &&
                    JSONObject(target).optString("id") !=
                    activeProfileJson.get()?.let { JSONObject(it).optString("id") }
                ) {
                    // Identity changes require a fresh native owner. Keep the
                    // established capture until its replacement is confirmed.
                    beginConnection(target, newSession = false, settingsToken = token)
                    settingsApplication.runtimeReplied(token, connectionGeneration.get())
                    observeNetworkSettings()
                    return@post
                }
                val reply =
                    Messenger(
                        Handler(Looper.getMainLooper()) { replyMessage ->
                            val currentGeneration = connectionGeneration.get()
                            if (!isCurrent(currentGeneration)) return@Handler true
                            val application =
                                settingsApplication.runtimeReplied(token, currentGeneration) ?: return@Handler true
                            val errorCode = replyMessage.data.getString("control_error_code")
                            if (errorCode != null) {
                                val failedGeneration = application.generation
                                val failure = NetworkSettingsRuntimeFailure.fromReply(application, errorCode)
                                settingsUncertain = failure.uncertain
                                settingsApplication.finish(token, failedGeneration)
                                settingsExecutor.execute {
                                    val json =
                                        runCatching {
                                            NativeEngine.networkSettings(
                                                settingsPath,
                                                failure.command(application).toString(),
                                            )
                                        }.getOrNull()
                                    mainHandler.post {
                                        if (isCurrent(failedGeneration) && settingsApplication.isLatest(token) &&
                                            json != null
                                        ) {
                                            publishSettings(json)
                                        }
                                    }
                                }
                                return@Handler true
                            }
                            observeNetworkSettings()
                            refreshNativeSnapshot()
                            true
                        },
                    )
                reconfigureConnection(
                    Message.obtain(null, MSG_RECONFIGURE).apply {
                        replyTo = reply
                        data = Bundle().apply { putString(EXTRA_PROFILE_JSON, target) }
                    },
                    settingsToken = token,
                )
            }
        }
    }

    private fun validateScenarioIdentity(source: JSONObject): String =
        ScenarioFields.validateIdentity(
            source,
            loadProfile = { id -> identityReplacementAuthority(id)?.profileJson },
            loadSecret = { id, profile -> loadWarpSecret(id, profile, readOnly = true) },
            inspect = { inspectAssignment(it) },
        )

    // The synchronous commit result is part of the recovery confirmation.
    @SuppressLint("ApplySharedPref", "UseKtx")
    private fun observeNetworkSettings() {
        if (destroyed) return
        val generation = connectionGeneration.get()
        settingsApplication.cancelIfStale(generation)
        if (!settingsApplication.allowsObservation(generation)) return
        if (runtimeReconfigureInFlight) return
        if (settingsUncertain) return
        val profile = activeProfileJson.get()
        val running =
            (snapshotState.phase == "connected" || snapshotState.phase == "degraded") &&
                nativeRuntimeActive.get() && profile != null
        val tunnelEnabled = running && settingsFlags.read(generation, profile)?.tunnel == true
        val stable = running && (!tunnelEnabled || tunnel.get()?.fileDescriptor?.valid() == true)
        if (stable && tunnelEnabled) {
            // A successful hot change may reuse the TUN. Only confirmed native
            // application can advance its scope without establishing a new FD.
            tunnel.get()?.takeIf { it.fileDescriptor.valid() }?.let {
                establishedTunProtection.established(it, profile)
            }
        }
        val application = settingsApplication.current(generation)
        val failed = application != null && snapshotState.phase == "error"
        if (application != null && !stable && !failed) return
        val needsConfirmation = stable && profile != confirmedSettingsProfile
        if (failed) {
            settingsUncertain = true
            val requestedGate = profile?.let { ChainProfileFields.selection(JSONObject(it)) }
            val confirmedGate =
                confirmedSettingsProfile?.let {
                    ChainProfileFields.selection(JSONObject(it))
                }
            if (requestedGate == confirmedGate && profile != null) {
                RecoveryProfilePolicy.retained(confirmedSettingsProfile, profile)?.let(activeProfileJson::set)
            }
        } else if (needsConfirmation) {
            val saved =
                runCatching {
                    recoveryPreferences
                        .edit()
                        .protectProfiles(profile)
                        .putString(RECOVERY_PROFILE, profile)
                        .commit()
                }.getOrDefault(false)
            if (!saved) {
                settingsUncertain = true
            } else {
                confirmedSettingsProfile = profile
            }
        }
        val passive = stable && application == null && !needsConfirmation && !settingsUncertain
        val previous = if (passive) settingsPublication.previous else null
        val token = settingsApplication.latestToken
        val observation =
            NetworkSettingsObservation(
                generation,
                if (stable) profile else null,
                if (failed) requireNotNull(application.operationId) else null,
                settingsUncertain,
                previous,
            )
        if (application != null) settingsApplication.finish(application.token, generation)
        val task =
            Runnable {
                if (passive && (!isCurrent(generation) || activeProfileJson.get() !== profile)) return@Runnable
                val json = runCatching { NativeEngine.networkSettings(settingsPath, observation.command()) }.getOrNull()
                mainHandler.post {
                    if (!isCurrent(generation) || !settingsApplication.isLatest(token)) return@post
                    if (passive && (activeProfileJson.get() !== profile || runtimeReconfigureInFlight)) return@post
                    if (json == null) {
                        settingsPublication.retryDelivery()
                    } else {
                        publishSettings(json, passive, previous)
                    }
                }
            }
        settingsExecutor.observe(generation, if (passive) profile else null, task)
    }

    /**
     * Failure retires the connection generation before its queued settings
     * receipt can reach the UI. Read after that write on the same FIFO, under
     * the new generation. Never replay the retired callback or the mutation.
     */
    private fun readTerminalSettings(generation: Long) {
        val token = settingsApplication.latestToken
        settingsExecutor.execute {
            val result = runCatching { NativeEngine.networkSettings(settingsPath, """{"command":"get"}""") }.getOrNull()
            mainHandler.post {
                if (!isCurrent(generation) || !settingsApplication.isLatest(token) || snapshotState.clearing) {
                    return@post
                }
                if (result != null) publishSettings(result) else settingsPublication.retryDelivery()
            }
        }
    }

    private fun publishSettings(
        json: String,
        passive: Boolean = false,
        previous: NetworkSettingsPublication.Version? = null,
    ) {
        val event = settingsPublication.accept(json, passive, previous) ?: return
        eventClients.toList().forEach { client ->
            sendSettings(client, Message.obtain(null, MSG_SETTINGS_EVENT), event)
        }
    }

    /** Each client gets its own handoff; an undelivered one is removed at once. */
    private fun sendSettings(
        client: Messenger?,
        message: Message,
        json: String?,
        error: String? = null,
    ) {
        var handoff: LargeIpcPayload.Handoff? = null
        try {
            message.data =
                Bundle().apply {
                    handoff = LargeIpcPayload.putString(handoffDirectory, this, "network_settings", json)
                    putString("settings_error", error)
                }
            requireNotNull(client).send(message)
        } catch (_: Exception) {
            handoff?.let { LargeIpcPayload.discard(listOf(it)) }
            if (message.what == MSG_SETTINGS_EVENT) settingsPublication.retryDelivery()
        }
    }

    private fun replySettings(
        request: Message,
        json: String?,
        error: String?,
    ) {
        request.replyTo?.let { client ->
            sendSettings(client, Message.obtain(null, request.what, request.arg1, 0), json, error)
        }
    }

    @Keep
    fun onEndpointSubscriptionProbeProgress(json: String) {
        mainHandler.post {
            if (destroyed) return@post
            eventClients.toList().forEach { client ->
                var handoff: LargeIpcPayload.Handoff? = null
                try {
                    val message = Message.obtain(null, MSG_ENDPOINT_SUBSCRIPTION_EVENT)
                    message.data =
                        Bundle().apply {
                            handoff = LargeIpcPayload.putString(handoffDirectory, this, "probe_progress", json)
                        }
                    client.send(message)
                } catch (_: Exception) {
                    handoff?.let { LargeIpcPayload.discard(listOf(it)) }
                }
            }
        }
    }

    private fun refreshDueGroupRules() {
        val generation = connectionGeneration.get()
        groupRuleExecutor.execute {
            if (!isCurrent(generation) || snapshotState.clearing) return@execute
            val patch = runCatching { NativeEngine.groupRouting(settingsPath, "") }.getOrNull()
            if (patch.isNullOrEmpty()) return@execute
            mainHandler.post {
                if (!isCurrent(generation) || destroyed || settingsUncertain ||
                    settingsApplication.busy || runtimeReconfigureInFlight || snapshotState.clearing
                ) {
                    return@post
                }
                val request = Message.obtain(null, MSG_SAVE_SETTINGS)
                request.data = Bundle().apply { putString("settings_request", patch) }
                networkSettingsRequest(request, automaticGroupRefresh = true)
            }
        }
    }

    private fun releasePreparation() {
        preparedExits.set(false)
        NativeEngine.groupRouting(settingsPath, """{"op":"release"}""")
    }

    // Read the committed profile in the VPN process. A client can request
    // preparation of an account/revision, never supply arbitrary dial settings.
    private fun prepareGroupExits(
        command: JSONObject,
        generation: Long,
    ): Boolean {
        if (!isCurrent(generation) || snapshotState.clearing || snapshotState.phase != "disconnected" ||
            !cataloguePhysicalAllowed() || nativeStops.pendingCleanup() || recoveryCleanupPending.get() ||
            networkMonitor.underlyingNetwork() == null
        ) {
            return false
        }
        val profileJson =
            CurrentAccountProfile.read(
                NativeEngine.applyProfileCommand(settingsPath, """{"command":"list_profiles"}""") ?: return false,
            ) ?: return false
        val profile = JSONObject(profileJson)
        val account = profile.getString("id")
        val plan = profile.optJSONObject("group_routing") ?: return false
        if (!plan.optBoolean("enabled") || !plan.optBoolean("preconnect") ||
            account != command.optString("account") || command.optLong("revision", -1) != plan.optLong("revision", 0)
        ) {
            return false
        }
        if (VpnReconfigure.tunnelFrontendEnabled(profileJson) && VpnService.prepare(this) != null) return false
        val secret = loadWarpSecret(account, profileJson, readOnly = true) ?: return false
        val ok =
            try {
                isCurrent(generation) && !snapshotState.clearing &&
                    NativeEngine.prepareExits(profileJson, secret, this) == NativeEngine.OK
            } finally {
                secret.fill(0)
            }
        if (!ok) return false
        preparedExits.set(true)
        if (!isCurrent(generation) || snapshotState.clearing || snapshotState.phase != "disconnected") {
            releasePreparation()
            return false
        }
        // A suspended Flutter isolate may never deliver its background timer.
        // Expire the standby slot independently if foreground requests stop.
        val beat = prepareHeartbeat.incrementAndGet()
        mainHandler.postDelayed({
            if (isCurrent(generation) && preparedExits.get() && beat == prepareHeartbeat.get()) {
                engineExecutor.execute {
                    if (isCurrent(generation) && preparedExits.get() && beat == prepareHeartbeat.get()) {
                        releasePreparation()
                    }
                }
            }
        }, 75_000L)
        return true
    }

    private fun endpointSubscriptionRequest(request: Message) {
        if (snapshotState.clearing || destroyed) {
            replySettings(request, null, "SUBSCRIPTION_STORAGE_UNAVAILABLE")
            return
        }
        val rawRequest = request.data.getString("settings_request").orEmpty()
        val parsedRequest = runCatching { JSONObject(rawRequest) }.getOrNull()
        val action = parsedRequest?.optString("action")
        if (action == "group_routing") {
            val payload = parsedRequest.optJSONObject("payload")?.toString()
            if (payload.isNullOrEmpty()) {
                replySettings(request, null, "MRS_INVALID_REQUEST")
                return
            }
            val command = JSONObject(payload)
            val operation = command.optString("op")
            if (operation == "prepare" || operation == "release") {
                val generation = connectionGeneration.get()
                val allowed = !settingsUncertain && !settingsApplication.busy && !runtimeReconfigureInFlight
                engineExecutor.execute {
                    val prepared =
                        runCatching {
                            if (operation == "release") {
                                releasePreparation()
                                false
                            } else {
                                allowed && prepareGroupExits(command, generation)
                            }
                        }.getOrDefault(false)
                    mainHandler.post {
                        replySettings(request, JSONObject().put("prepared", prepared).toString(), null)
                    }
                }
                return
            }
            val generation = connectionGeneration.get()
            val reader = operation == "preview" || operation == "status"
            val executor = if (reader) subscriptionExecutor else groupRuleExecutor
            executor.execute {
                val response =
                    if (isCurrent(generation) && !snapshotState.clearing) {
                        runCatching { NativeEngine.groupRouting(settingsPath, payload) }.getOrNull()
                    } else {
                        null
                    }
                mainHandler.post {
                    if (response == null || snapshotState.clearing || !isCurrent(generation)) {
                        replySettings(request, null, "MRS_UNAVAILABLE")
                    } else {
                        replySettings(request, response, null)
                    }
                }
            }
            return
        }
        val validActions =
            setOf(
                "list",
                "add",
                "update",
                "delete",
                "refresh",
                "cancel_refresh",
                "select_endpoint",
                "deactivate",
                "set_pinned",
                "start_probe",
                "cancel_probe",
            )
        if (action == null || action !in validActions) {
            replySettings(request, null, "SUBSCRIPTION_INVALID_REQUEST")
            return
        }
        val generation = connectionGeneration.get()
        settingsApplication.cancelIfStale(generation)
        val phase = snapshotState.phase
        val available =
            !destroyed && !settingsApplication.busy && !settingsUncertain && !runtimeReconfigureInFlight &&
                nativeRuntimeActive.get() && phase in setOf("connected", "degraded")
        // An update can re-tier the active subscription and clear its binding,
        // so it joins the settings transaction and its reconnect like delete.
        val mutatingEndpoint = action in setOf("select_endpoint", "deactivate", "delete", "update")
        if (mutatingEndpoint &&
            (
                settingsApplication.busy || settingsUncertain || runtimeReconfigureInFlight ||
                    phase !in setOf("disconnected", "idle", "error", "connected", "degraded")
            )
        ) {
            replySettings(request, null, "SUBSCRIPTION_BUSY")
            return
        }
        val token = if (mutatingEndpoint && available) settingsApplication.begin(generation) else null
        val executor = if (mutatingEndpoint) settingsExecutor else subscriptionExecutor
        executor.execute {
            var secret = ByteArray(0)
            val outcome =
                runCatching {
                    val envelope =
                        JSONObject()
                            .put("request", parsedRequest)
                            .put("phase", phase)
                            .put("available", available)
                            .put("session_id", generation.toString())
                            .put("allow_physical", cataloguePhysicalAllowed())
                    if (action == "start_probe") {
                        val catalog =
                            JSONObject(
                                requireNotNull(
                                    NativeEngine.applyProfileCommand(
                                        settingsPath,
                                        """{"command":"list_profiles"}""",
                                    ),
                                ),
                            )
                        val activeId = catalog.optString("active_profile_id")
                        val profiles = catalog.optJSONArray("profiles")
                        val activeProfile =
                            if (profiles != null) {
                                (0 until profiles.length())
                                    .asSequence()
                                    .map { profiles.getJSONObject(it) }
                                    .firstOrNull { it.optString("id") == activeId }
                            } else {
                                null
                            }
                        if (activeId.isBlank() || activeProfile == null) {
                            error("WARP_IDENTITY_REQUIRED")
                        }
                        secret = loadWarpSecret(activeId, activeProfile.toString(), readOnly = true)
                            ?: error("WARP_IDENTITY_REQUIRED")
                    }
                    JSONObject(
                        requireNotNull(
                            NativeEngine.endpointSubscriptionCommand(
                                settingsPath,
                                envelope.toString(),
                                secret,
                                this,
                            ),
                        ),
                    )
                }.also {
                    secret.fill(0)
                }
            mainHandler.post {
                val source = outcome.getOrNull()
                if (source == null) {
                    if (token != null) settingsApplication.finish(token, generation)
                    val msg = outcome.exceptionOrNull()?.message
                    val code =
                        msg?.takeIf {
                            it.matches(Regex("(SUBSCRIPTION_[A-Z_]{1,64}|WARP_IDENTITY_REQUIRED)"))
                        } ?: "SUBSCRIPTION_STORAGE_UNAVAILABLE"
                    replySettings(request, null, code)
                    return@post
                }
                val target = source.optJSONObject("target")?.toString()
                source.remove("target")
                val settingsObj = source.optJSONObject("network_settings")
                val settings = settingsObj?.toString()
                val committedOpId =
                    parsedRequest.optString("operation_id").ifEmpty {
                        settingsObj?.optString("operation_id").orEmpty()
                    }
                source.remove("network_settings")
                if (isCurrent(generation) && (token == null || settingsApplication.owns(token, generation))) {
                    if (settings != null) publishSettings(settings)
                }
                replySettings(request, source.toString(), null)
                if (token == null || !isCurrent(generation) || !settingsApplication.owns(token, generation)) return@post
                val phaseReady = snapshotState.phase == "connected" || snapshotState.phase == "degraded"
                if (target == null || !phaseReady || committedOpId.isEmpty()) {
                    settingsApplication.finish(token, generation)
                    observeNetworkSettings()
                    return@post
                }
                if (!settingsApplication.committed(token, generation, committedOpId)) return@post
                val reply =
                    Messenger(
                        Handler(Looper.getMainLooper()) { replyMessage ->
                            val currentGeneration = connectionGeneration.get()
                            if (!isCurrent(currentGeneration)) return@Handler true
                            val application =
                                settingsApplication.runtimeReplied(token, currentGeneration) ?: return@Handler true
                            val errorCode = replyMessage.data.getString("control_error_code")
                            if (errorCode != null) {
                                val failedGeneration = application.generation
                                val failure = NetworkSettingsRuntimeFailure.fromReply(application, errorCode)
                                settingsUncertain = failure.uncertain
                                settingsApplication.finish(token, failedGeneration)
                                settingsExecutor.execute {
                                    val json =
                                        runCatching {
                                            NativeEngine.networkSettings(
                                                settingsPath,
                                                failure.command(application).toString(),
                                            )
                                        }.getOrNull()
                                    mainHandler.post {
                                        if (isCurrent(failedGeneration) && settingsApplication.isLatest(token) &&
                                            json != null
                                        ) {
                                            publishSettings(json)
                                        }
                                    }
                                }
                                return@Handler true
                            }
                            observeNetworkSettings()
                            refreshNativeSnapshot()
                            true
                        },
                    )
                reconfigureConnection(
                    Message.obtain(null, MSG_RECONFIGURE).apply {
                        replyTo = reply
                        data = Bundle().apply { putString(EXTRA_PROFILE_JSON, target) }
                    },
                    settingsToken = token,
                )
            }
        }
    }

    // Native start can block for the whole search. Publish only validated
    // regional progress here. Startup retains phase, TUN and failure ownership.
    private fun watchRegionStartup(
        generation: Long,
        profileJson: String,
    ): (() -> Unit)? {
        if (JSONObject(profileJson).optJSONObject("exit_region")?.optBoolean("enabled") != true) return null
        val active = AtomicBoolean(true)
        val task =
            statusExecutor.scheduleWithFixedDelay(
                {
                    if (active.get() && isCurrent(generation)) {
                        val progress =
                            runCatching {
                                val raw = NativeEngine.snapshot() ?: return@runCatching null
                                RegionStatusFields.encode(JSONObject(raw).optJSONObject("region"))
                            }.getOrNull()
                        if (progress != null) {
                            mainHandler.post {
                                if (active.get() && isCurrent(generation) && !nativeRuntimeActive.get() &&
                                    snapshotState.phase == "connectingH3" && snapshotState.regionJson != progress
                                ) {
                                    snapshotState.regionJson = progress
                                    publishSnapshot()
                                }
                            }
                        }
                    }
                },
                100,
                250,
                TimeUnit.MILLISECONDS,
            )
        return {
            active.set(false)
            task.cancel(false)
        }
    }

    private fun refreshNativeSnapshot() {
        if (destroyed || !nativeRuntimeActive.get()) return
        statusExecutor.execute(::refreshNativeSnapshotInBackground)
    }

    private fun refreshNativeSnapshotInBackground() {
        val snapshot =
            readNativeSessionSnapshot(
                generation = connectionGeneration::get,
                active = { !destroyed && nativeRuntimeActive.get() },
                read = { runCatching { NativeEngine.snapshot()?.let(::JSONObject) }.getOrNull() },
            ) ?: return
        mainHandler.post {
            if (isCurrent(snapshot.generation) && nativeRuntimeActive.get()) {
                applyNativeSnapshot(snapshot.value)
            }
        }
    }

    private fun applyNativeSnapshot(
        source: JSONObject,
        failureNetworkGeneration: Long = networkMonitor.generation(),
    ) {
        val oldRegion = snapshotState.regionJson
        val merge = snapshotState.applyNativeSnapshot(ServiceSnapshotState.fromOwnedNativeJson(source))
        // Region progress and the sampled phase can arrive on adjacent ticks.
        // Capture the trigger even if the progress arrived one tick earlier.
        if (RegionStatusFields.shouldRecordRecovery(
                oldRegion,
                snapshotState.regionJson,
                snapshotState.phase,
                merge.phaseChanged,
            )
        ) {
            recordLog(
                AndroidLogStore.Event.REGION_RECOVERY,
                phase = snapshotState.phase,
                transport = snapshotState.transport,
            )
        }
        // Startup and RECONFIGURE_NEED_ATTACH own TUN attachment directly; an
        // established chain session already owns its attached TUN and must not
        // re-run attachTunWhileRunning from periodic status snapshots.
        val publishObservedSnapshot = snapshotPublisher.observeNativeSnapshot()
        merge.cacheWrite?.let { write ->
            statusExecutor.execute {
                try {
                    flagCache.put(write.countryCode, write.svg)
                } catch (_: Exception) {
                    // A cache write failure is diagnostic-only.
                }
            }
        }
        merge.cacheLookupCountryCode?.let { countryCode ->
            statusExecutor.execute {
                val cached = flagCache.get(countryCode)
                if (cached != null) {
                    mainHandler.post {
                        if (
                            snapshotState.exitCountryCode == countryCode &&
                            snapshotState.exitFlagSvg == null
                        ) {
                            snapshotState.exitFlagSvg = cached
                            broadcastSnapshot()
                        }
                    }
                }
            }
        }
        if (merge.enteredError) {
            val reason =
                ConnectionFailure(
                    snapshotState.errorCode ?: "ANDROID_RUNTIME_FAILED",
                    snapshotState.warning ?: "The data channel failed.",
                    snapshotState.vpnGateJson,
                    snapshotState.failure,
                )
            handleSessionFailure(reason, canRecoverFailure(reason), failureNetworkGeneration)
            return
        }
        // Observation can roll back a rejected profile. Read the resulting profile
        // once so both protection flags describe the same configuration.
        val flags = runCatching { settingsFlags.read(connectionGeneration.get(), activeProfileJson.get()) }.getOrNull()
        val tunnelEnabled = flags?.tunnel == true
        if (ContinuousConnectionIntent.ready(
                snapshotState.phase,
                nativeRuntimeActive.get(),
                tunnelEnabled,
                tunnel.get()?.fileDescriptor?.valid() == true,
                runtimeReconfigureInFlight,
            )
        ) {
            sessionNetworkRecovery.connected()
            connectedProfileJson = activeProfileJson.get()
            snapshotState.killSwitchEnabled = tunnelEnabled && flags.killSwitch
            if (!tunnelEnabled && accountHandoff.retained) {
                tunnel.get()?.let { closeOwnedTun(connectionGeneration.get(), it) }
            }
            accountHandoff.stable()
        }
        if (merge.phaseChanged) {
            recordLog(
                AndroidLogStore.Event.CONNECTION_PHASE_CHANGED,
                phase = snapshotState.phase,
                mode = activeMode.get(),
                transport = snapshotState.transport,
                failure = snapshotState.failure,
                decision =
                    AndroidLogStore.RecoveryDecision.RETRY_TRANSPORT.takeIf {
                        snapshotState.phase == "reconnecting" && snapshotState.failure != null
                    },
            )
            updateNotification()
            notifyTileStateChanged()
        }
        observeRegionDns(tunnelEnabled)
        publishObservedSnapshot()
    }

    private fun observeRegionDns(tunnelEnabled: Boolean) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        val profile = activeProfileJson.get()
        val region = RegionStatusFields.decode(snapshotState.regionJson)
        if (!tunnelEnabled || profile == null || snapshotState.phase != "connected" ||
            region?.get("stage") != "verified" || region["target_country"] == "" ||
            region["target_country"] != region["verified_country"] || tunnel.get() == null
        ) {
            if (snapshotState.systemDns.isNotEmpty()) snapshotState.systemDns = ""
            regionSystemDns.cancel()
            return
        }
        val key =
            RegionSystemDns.Session(
                connectionGeneration.get(),
                networkMonitor.generation(),
                snapshotState.reconnectCount,
                (region["deadline_unix_ms"] as Number).toLong(),
            )
        regionSystemDns.observe(
            key,
            profile,
            getSystemService(ConnectivityManager::class.java),
            current = {
                isCurrent(key.generation) && key.network == networkMonitor.generation() &&
                    key.reconnects == snapshotState.reconnectCount && snapshotState.phase == "connected" &&
                    activeProfileJson.get() === profile && nativeRuntimeActive.get() && tunnel.get() != null
            },
            publish = { value ->
                if (snapshotState.systemDns != value) {
                    snapshotState.systemDns = value
                    publishSnapshot()
                }
            },
        )
    }

    private fun postPhase(
        generation: Long,
        nextPhase: String,
        nextWarning: String?,
    ) {
        mainHandler.post {
            if (isCurrent(generation)) {
                val phaseChanged = snapshotState.phase != nextPhase
                snapshotState.phase = nextPhase
                snapshotState.warning = nextWarning
                snapshotState.errorCode = null
                recordLog(
                    AndroidLogStore.Event.CONNECTION_PHASE_CHANGED,
                    phase = snapshotState.phase,
                    mode = activeMode.get(),
                    transport = snapshotState.transport,
                )
                updateNotification()
                if (phaseChanged) notifyTileStateChanged()
                broadcastSnapshot()
            }
        }
    }

    /** Main-thread failure admission; an automatic error is never an explicit Disconnect. */
    private fun handleSessionFailure(
        reason: ConnectionFailure,
        recoverable: Boolean,
        networkGeneration: Long = networkMonitor.generation(),
    ) {
        val decision =
            when {
                !recoverable -> {
                    AndroidLogStore.RecoveryDecision.STOP
                }

                ConnectIpRecoveryPolicy.requiresNewNetwork(reason.details, reason.code) -> {
                    AndroidLogStore.RecoveryDecision.WAIT_FOR_NETWORK_CHANGE
                }

                else -> {
                    AndroidLogStore.RecoveryDecision.RESTART_SESSION
                }
            }
        recordLog(
            AndroidLogStore.Event.CONNECTION_FAILED,
            phase = "error",
            mode = activeMode.get(),
            transport = reason.details?.transport ?: snapshotState.transport,
            errorType = reason.code,
            context = currentLogContext().copy(networkGeneration = networkGeneration),
            failure = reason.details,
            decision = decision,
        )
        if (recoverable &&
            sessionNetworkRecovery.failed(
                retryable = true,
                networkGeneration = networkGeneration,
                networkPresent = networkMonitor.underlyingNetwork() != null,
                waitForNetworkChange = decision == AndroidLogStore.RecoveryDecision.WAIT_FOR_NETWORK_CHANGE,
            )
        ) {
            return
        }
        sessionNetworkRecovery.cancel()
        val previousLogContext = currentLogContext()
        snapshotState.phase = "error"
        snapshotState.errorCode = reason.code
        snapshotState.failure = reason.details
        // A terminal failure can precede the asynchronous reconfigure reply.
        // Settle only the operation committed by this generation.
        runtimeReconfigureInFlight = false
        settingsApplication.terminalFailure(connectionGeneration.get())
        observeNetworkSettings()
        val generation = advanceConnectionGeneration()
        settingsApplication.cancel()
        if (settingsUncertain) readTerminalSettings(generation)
        nativeRuntimeActive.set(false)
        stopStatusTask()
        diagnosticProbes.cancel()
        NativeEngine.cancel()
        val stopTicket = beginNativeStop(previousLogContext, AndroidLogStore.StopSource.FAILURE)
        val stoppedGate =
            reason.gateStatus?.let { runCatching { VpnGateFields.stoppedStatus(JSONObject(it)) }.getOrNull() }
        // Keep the blocking interface until native cleanup is confirmed. Only
        // HTTP/SOCKS with Kill Switch off may release it after terminal failure.
        val failedProfileJson = activeProfileJson.get()
        val failedDescriptor = tunnel.get()
        snapshotState.retainFailure(reason.copy(gateStatus = stoppedGate))
        updateNotification()
        notifyTileStateChanged()
        broadcastSnapshot()
        submitNativeStop(stopTicket) { confirmed ->
            mainHandler.post {
                if (isCurrent(generation)) {
                    if (!confirmed) {
                        snapshotState.warning =
                            "${reason.message.take(384)}\nNative cleanup is not confirmed. Retry before reconnecting."
                    }
                    if (failedDescriptor != null) {
                        val policy =
                            ProxyChainVpnLifecycle.failurePolicy(
                                profileJson = failedProfileJson,
                                inheritedCapture = accountHandoff.retained,
                                inheritedKillSwitch = accountHandoff.retainAfterFailure(false),
                            )
                        ProxyChainVpnLifecycle.releaseAfterStop(
                            proxyChain = policy.protectedCapture,
                            killSwitch = policy.killSwitch,
                            confirmed = confirmed,
                            isCurrent = { isCurrent(generation) },
                            releaseOwnedTun = { closeOwnedTun(generation, failedDescriptor) },
                        )
                        if (policy.protectedCapture && confirmed && !policy.killSwitch) accountHandoff.stable()
                    }
                    notifyTileStateChanged()
                    broadcastSnapshot()
                }
            }
        }
    }

    private fun fail(
        generation: Long,
        message: String,
    ) {
        fail(generation, "ANDROID_RUNTIME_FAILED", message)
    }

    private fun fail(
        generation: Long,
        code: String,
        message: String,
        gateStatus: String? = null,
        details: ServiceSnapshotState.FailureFields? = null,
    ) {
        mainHandler.post {
            if (!isCurrent(generation)) return@post
            val reason = ConnectionFailure(code, message, gateStatus, details)
            handleSessionFailure(reason, canRecoverFailure(reason, startup = true))
        }
    }

    private fun failRuntimeCommand(
        generation: Long,
        request: Message,
        reason: ConnectionFailure,
    ) {
        mainHandler.post {
            if (isCurrent(generation)) {
                // Native command ownership has ended; a previously established
                // session's transport failure is not an initial startup failure.
                runtimeReconfigureInFlight = false
                handleSessionFailure(reason, canRecoverFailure(reason))
            }
            replyWithSnapshot(request)
        }
    }

    private fun diagnosticProfile(): String? =
        CurrentAccountProfile.diagnostic(activeProfileJson.get()) {
            NativeEngine.applyProfileCommand(settingsPath, """{"command":"list_profiles"}""")
        }

    // Only the explicit diagnostic request needs a catalog read when idle.
    // Keep it off the main thread and behind prior settings writes. Neither
    // the profile nor its credentials are sent back across Binder.
    private fun replyWithIdleDiagnostics(request: Message) {
        val generation = connectionGeneration.get()
        settingsExecutor.execute {
            val profile = if (isCurrent(generation)) diagnosticProfile() else null
            mainHandler.post {
                if (destroyed) return@post
                snapshotState.busyReply(request.what)?.let { replyType ->
                    replyWhileClearing(request, replyType)
                    return@post
                }
                replyWithSnapshot(request, if (isCurrent(generation)) profile else null)
            }
        }
    }

    private fun replyWithSnapshot(
        request: Message,
        idleProfile: String? = null,
    ) {
        if (request.what == MSG_RECONFIGURE &&
            request.data.getLong("runtime_reconfigure_generation", -1) == connectionGeneration.get()
        ) {
            runtimeReconfigureInFlight = false
            if (nativeRuntimeActive.get()) ensureStatusTask()
        }
        val reply =
            Message.obtain(null, MSG_SNAPSHOT).apply {
                arg1 = request.arg1
                data = if (idleProfile == null) controlSnapshotBundle(request.what) else snapshotBundle(idleProfile)
            }
        try {
            request.replyTo?.send(reply)
        } catch (_: RemoteException) {
            // The UI process disappeared; the VPN process remains authoritative.
        }
    }

    private fun replyWhileClearing(
        request: Message,
        replyType: Int,
    ) {
        val code = "CLEAR_ALL_IN_PROGRESS"
        when (replyType) {
            MSG_ENDPOINT_SUBSCRIPTIONS -> {
                replySettings(request, null, code)
            }

            MSG_VPN_GATE, MSG_PROTON_VPN, MSG_DIAGNOSTIC_PROBE -> {
                // These callers keep separate callback maps. A snapshot with
                // the correct request ID would still leave them waiting.
                if (replyType == MSG_PROTON_VPN) request.data.getByteArray("proton_input")?.fill(0)
                val reply = Message.obtain(null, replyType, request.arg1, 0)
                reply.data =
                    Bundle().apply {
                        when (replyType) {
                            MSG_VPN_GATE -> putString("vpn_gate_error", code)
                            MSG_PROTON_VPN -> putString("proton_error", code)
                            MSG_DIAGNOSTIC_PROBE -> putString("probe_result", """{"code":"not_applicable"}""")
                        }
                    }
                val _ = runCatching { request.replyTo?.send(reply) }
            }

            else -> {
                replyControlError(request, code, "Data cleanup is in progress.")
            }
        }
    }

    private fun replyControlError(
        request: Message,
        code: String,
        message: String,
    ) {
        val reply =
            Message.obtain(null, MSG_SNAPSHOT).apply {
                arg1 = request.arg1
                data =
                    controlSnapshotBundle(request.what).apply {
                        putString("control_error_code", code)
                        putString("control_error_message", message.take(512))
                    }
            }
        try {
            request.replyTo?.send(reply)
        } catch (_: RemoteException) {
            // The UI process disappeared; the VPN process remains authoritative.
        }
    }

    private fun broadcastSnapshot() {
        snapshotPublisher.broadcast()
    }

    private fun publishSnapshot() {
        if (eventClients.isEmpty()) return
        val snapshot = snapshotState.takeBroadcastBundle(platformFlags()) ?: return
        eventClients.forEach { client -> sendEvent(client, snapshot) }
    }

    private fun sendEvent(
        client: Messenger,
        snapshot: Bundle = snapshotBundle(),
    ) {
        try {
            client.send(
                Message.obtain(null, MSG_EVENT).apply {
                    data = Bundle(snapshot)
                },
            )
        } catch (_: RemoteException) {
            eventClients.remove(client)
        }
    }

    private fun controlSnapshotBundle(what: Int): Bundle =
        TileControlPolicy.snapshotFor(
            what,
            tileSnapshot = {
                Bundle().apply {
                    putString(ServiceSnapshotState.WireKeys.PHASE, snapshotState.phase)
                    putBoolean(TILE_VPN_ACTIVE, activeProfileJson.get() != null && activeMode.get() == "vpn")
                    putBoolean(TILE_VPN_PROTECTION_RETAINED, isVpnProtectionRetained())
                }
            },
            fullSnapshot = { snapshotBundle() },
        )

    private fun snapshotBundle(idleProfile: String? = null): Bundle =
        snapshotState.toBundle(platformFlags()).apply {
            currentLogContext().instanceId?.let { putString("connection_instance_id", it) }
            putLong("connection_generation", connectionGeneration.get())
            val (dnsMode, dnsConfiguration) =
                runCatching { diagnosticProbes.configuration(activeProfileJson.get() ?: idleProfile) }
                    .getOrDefault("unknown" to "unavailable")
            putString("direct_dns_mode", dnsMode)
            putString("direct_dns_configuration", dnsConfiguration)
            putBoolean(
                TILE_VPN_ACTIVE,
                activeProfileJson.get() != null && activeMode.get() == "vpn",
            )
            putBoolean(
                TILE_VPN_PROTECTION_RETAINED,
                isVpnProtectionRetained(),
            )
        }

    private fun currentLogContext(): ServiceLogContext =
        ServiceLogContext(
            snapshotState.connectionInstanceId,
            connectionGeneration.get(),
            networkMonitor.generation(),
        )

    private fun recordLog(
        event: AndroidLogStore.Event,
        phase: String? = null,
        mode: String? = null,
        transport: String? = null,
        errorType: String? = snapshotState.errorCode,
        stopTicket: Long? = null,
        context: ServiceLogContext = currentLogContext(),
        stopSource: AndroidLogStore.StopSource? = null,
        failure: ServiceSnapshotState.FailureFields? = null,
        decision: AndroidLogStore.RecoveryDecision? = null,
    ) {
        if (snapshotState.clearing) return
        logStore.record(
            event,
            phase,
            mode,
            transport,
            errorType,
            context.instanceId,
            context.connectionGeneration,
            context.networkGeneration,
            stopTicket,
            stopSource,
            if (event == AndroidLogStore.Event.REGION_RECOVERY || event == AndroidLogStore.Event.CONNECTION_FAILED) {
                RegionStatusFields.decode(snapshotState.regionJson)
            } else {
                null
            },
            failure,
            decision,
        )
    }

    private fun platformFlags(): ServiceSnapshotState.PlatformFlags =
        ServiceSnapshotState.PlatformFlags(
            tunnelOpen = tunnel.get() != null,
            activeMode = activeMode.get(),
            platformLockdown =
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && isLockdownEnabled,
            alwaysOn = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && isAlwaysOn,
            tunFdValid = tunnel.get()?.fileDescriptor?.valid() == true,
            underlyingNetworkPresent = networkMonitor.underlyingNetwork() != null,
            underlyingFamilyMask = networkMonitor.underlyingFamilyMask(),
            networkGeneration = networkMonitor.generation(),
            dnsServerCount = networkMonitor.underlyingDnsServers().size,
            nativeRuntimeActive = nativeRuntimeActive.get(),
            foregroundNotificationActive = activeProfileJson.get() != null,
            pendingCleanup = snapshotState.clearing || recoveryCleanupPending.get() || nativeStops.pendingCleanup(),
        )

    private fun updateNotification() {
        notifications.update(notifications.copyFor(snapshotState))
    }

    private fun updateLocale(catalogId: String?) {
        if (catalogId == null || !AndroidLocaleController.applyToProcess(catalogId)) return
        refreshLocalizedSurfaces()
    }

    private fun refreshLocalizedSurfaces() {
        notifications.createChannel()
        if (snapshotState.phase != "disconnected") updateNotification()
        lastTilePresentation = null
        notifyTileStateChanged()
    }

    /** A late registration must never replay the retiring session's applied settings. */
    private fun advanceConnectionGeneration(): Long {
        regionSystemDns.cancel()
        snapshotState.systemDns = ""
        settingsPublication.clear()
        return connectionGeneration.incrementAndGet()
    }

    private fun isCurrent(generation: Long): Boolean = !destroyed && connectionGeneration.get() == generation

    @Keep
    fun getUnderlyingNetworkHandle(): Long = networkMonitor.underlyingNetwork()?.networkHandle ?: 0L

    @Keep
    fun getUnderlyingFamilyMask(): Int = networkMonitor.underlyingFamilyMask()

    fun hasRegionIpv6(): Boolean = networkMonitor.hasRegionIpv6()

    @Keep
    fun getUnderlyingNetworkGeneration(): Long = networkMonitor.generation()

    @Keep
    fun getUnderlyingRecoverySnapshot(): LongArray = networkMonitor.recoverySnapshot()

    // Called on a native worker. Never read a newer session's UI snapshot here.
    @Keep
    fun recordSocketBindRetry(
        generation: Long,
        ipv6: Boolean,
    ) {
        if (!destroyed && generation == networkMonitor.generation()) logStore.recordBindRetry(generation, ipv6)
    }

    @Keep
    fun bindSocketToUnderlyingGeneration(
        descriptor: Int,
        expectedGeneration: Long,
        requireVpnProtection: Boolean,
    ): Int =
        UnderlyingSocketBinding<Network, ParcelFileDescriptor>(
            destroyed = { destroyed },
            currentGeneration = networkMonitor::generation,
            networkForGeneration = networkMonitor::networkForGeneration,
            networkHandle = { it.networkHandle },
            protect = { protect(it) },
            duplicate = ParcelFileDescriptor::fromFd,
            bindToNetwork = { network, copy -> network.bindSocket(copy.fileDescriptor) },
            close = { copy -> copy.close() },
        ).bind(descriptor, expectedGeneration, requireVpnProtection)

    @Keep
    fun getUnderlyingDnsServers(): Array<String> =
        networkMonitor
            .underlyingDnsServers()
            .mapNotNull { address ->
                val host = address.hostAddress?.substringBefore('%') ?: return@mapNotNull null
                val scope = if (address is Inet6Address) address.scopeId else 0
                "$host|$scope"
            }.distinct()
            .take(8)
            .toTypedArray()

    @Keep
    fun resolveUnderlyingHost(host: String): Array<String> {
        val network = networkMonitor.underlyingNetwork() ?: return emptyArray()
        return network
            .getAllByName(host)
            .mapNotNull { address -> address.hostAddress?.substringBefore('%') }
            .distinct()
            .take(16)
            .toTypedArray()
    }

    @Keep
    fun persistRefreshedWarpIdentity(
        profileId: String,
        secret: ByteArray,
    ): Boolean =
        try {
            SecureIdentityStore(this).put(
                profileId,
                SecureIdentityStore.Record.WARP_SECRET,
                secret,
            )
            true
        } catch (_: Exception) {
            false
        } finally {
            secret.fill(0)
        }

    private fun withProxyPassword(
        profileJson: String,
        operation: (ByteArray) -> Int,
    ): Int {
        val password = loadProxyPassword(JSONObject(profileJson).optString("id"), profileJson)
        return try {
            operation(password)
        } finally {
            password.fill(0)
        }
    }

    private fun reconfigureProxyAuth(request: Message) {
        val current = activeProfileJson.get()
        if (current == null && !nativeRuntimeActive.get()) {
            replyWithSnapshot(request)
            return
        }
        if (settingsApplication.busy || runtimeReconfigureInFlight || !nativeRuntimeActive.get()) {
            disconnect(stopService = false)
            replyControlError(request, "PROXY_AUTH_APPLY_FAILED", "Credentials were saved. Reconnect to apply them.")
            return
        }
        val generation = connectionGeneration.get()
        settingsExecutor.barrier()
        settingsPublication.retryDelivery()
        runtimeReconfigureInFlight = true
        engineExecutor.execute {
            var applied: String? = null
            val code =
                try {
                    SharedProxyCredentials.withCurrent(
                        AndroidEngineMethodHandler.SecureIdentityStoreAdapter(SecureIdentityStore(this)),
                        {
                            JSONObject(
                                requireNotNull(
                                    NativeEngine.applyProfileCommand(settingsPath, "{\"command\":\"list_profiles\"}"),
                                ),
                            )
                        },
                    ) { catalog, password ->
                        val source = JSONObject(requireNotNull(current))
                        val shared = catalog.getJSONObject("shared_network_profile").getJSONObject("proxy")
                        source.getJSONObject("proxy").put("auth_username", shared.optString("auth_username"))
                        val next = source.toString()
                        if (isCurrent(generation)) {
                            applied = next
                            NativeEngine.reconfigure(next, password)
                        } else {
                            NativeEngine.OK
                        }
                    }
                } catch (_: Exception) {
                    NativeEngine.ERROR_NOT_LINKED
                }
            mainHandler.post {
                if (!isCurrent(generation)) {
                    replyWithSnapshot(request)
                    return@post
                }
                runtimeReconfigureInFlight = false
                if (code == NativeEngine.OK && applied != null) {
                    try {
                        activeProfileJson.set(applied)
                        recoveryPreferences.edit {
                            putString(RECOVERY_PROFILE, applied)
                            val last = recoveryPreferences.getString(LAST_PROFILE, null)
                            if (last != null) {
                                val saved = JSONObject(last)
                                saved
                                    .getJSONObject(
                                        "proxy",
                                    ).put(
                                        "auth_username",
                                        JSONObject(applied!!).getJSONObject("proxy").optString("auth_username"),
                                    )
                                putString(LAST_PROFILE, saved.toString())
                            }
                        }
                        refreshNativeSnapshot()
                        replyWithSnapshot(request)
                    } catch (_: Exception) {
                        disconnect(stopService = false)
                        replyControlError(
                            request,
                            "PROXY_AUTH_APPLY_FAILED",
                            "Credentials were saved. Reconnect to apply them.",
                        )
                    }
                } else {
                    disconnect(stopService = false)
                    replyControlError(
                        request,
                        "PROXY_AUTH_APPLY_FAILED",
                        "Credentials were saved. Reconnect to apply them.",
                    )
                }
            }
        }
    }

    private fun loadProxyPassword(
        profileId: String,
        profileJson: String,
    ): ByteArray {
        val username =
            runCatching {
                JSONObject(profileJson)
                    .optJSONObject("proxy")
                    ?.optString("auth_username")
                    .orEmpty()
            }.getOrDefault("")
        if (username.isEmpty() || profileId.isBlank()) {
            return ByteArray(0)
        }
        return runCatching {
            val catalog =
                JSONObject(
                    requireNotNull(NativeEngine.applyProfileCommand(settingsPath, "{\"command\":\"list_profiles\"}")),
                )
            SharedProxyCredentials.read(
                AndroidEngineMethodHandler.SecureIdentityStoreAdapter(SecureIdentityStore(this)),
                catalog,
            )
        }.getOrNull() ?: ByteArray(0)
    }

    private fun nativeStartFailure(result: Int): ConnectionFailure {
        val nativeSnapshot =
            try {
                NativeEngine.snapshot()?.let(::JSONObject)
            } catch (_: Exception) {
                null
            }
        return ConnectionFailure.fromNativeStartResult(result, nativeSnapshot)
    }

    private fun safeMessage(error: Exception): String = (error.message ?: error.javaClass.simpleName).take(256)

    private fun closeQuietly(descriptor: ParcelFileDescriptor?) {
        establishedTunProtection.closed(descriptor)
        try {
            descriptor?.close()
        } catch (_: Exception) {
            // The descriptor may already have been revoked by Android.
        }
    }
}
