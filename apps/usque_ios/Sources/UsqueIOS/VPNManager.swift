import Foundation
import NetworkExtension

/// Manages the NETunnelProviderManager VPN configuration for Usque and
/// the stored WARP account (registration, license, Zero Trust, import /
/// export all run in this process through the Rust engine; the extension
/// only receives the finished config at tunnel start).
///
/// The actual tunnel runs in the PacketTunnel app extension
/// (bundle ID `com.dylan.usqueios.PacketTunnel`).
@MainActor
final class VPNManager: ObservableObject {
    static let shared = VPNManager()

    /// Must match the extension bundle ID in xtool.yml.
    static let providerBundleIdentifier = "com.dylan.usqueios.PacketTunnel"

    @Published private(set) var status: NEVPNStatus = .invalid
    @Published private(set) var lastError: String?
    @Published private(set) var infoMessage: String?
    /// Non-nil while a registration/account operation is in flight.
    @Published private(set) var busyText: String?
    @Published private(set) var accountInfo: AccountInfo?
    @Published private(set) var hasConfig = WarpRegistration.hasConfig
    @Published private(set) var snapshot: EngineSnapshot?
    @Published private(set) var txRate: Double = 0
    @Published private(set) var rxRate: Double = 0
    /// True when connected but the extension has not answered snapshot
    /// polls for a while, so the UI can say so instead of showing
    /// silently frozen zeros.
    @Published private(set) var snapshotUnavailable = false
    /// Most recent snapshot-poll failure reason (send error, timeout,
    /// empty reply, decode failure, missing session, ...), shown in
    /// the snapshotUnavailable banner so "extension not responding"
    /// is diagnosable instead of a dead end. Cleared on the next
    /// successful poll.
    @Published private(set) var snapshotError: String?
    /// Chain-proxy settings as last loaded/saved (chain.json). The
    /// account tab edits a draft and saves through
    /// `saveChainSettings(_:)`; connect() re-reads the file so the
    /// merged envelope always matches what is on disk.
    @Published private(set) var chainSettings = ChainSettingsStore.load()

    private var manager: NETunnelProviderManager?
    private var statusObserver: NSObjectProtocol?
    private var pollingTask: Task<Void, Never>?
    private var previousSnapshot: (snapshot: EngineSnapshot, at: Date)?
    private var consecutivePollFailures = 0
    /// The saved profile is missing `providerConfiguration` (created
    /// by an older build) but the tunnel is up, so repairing it now
    /// (saveToPreferences) could tear the tunnel down. Deferred to
    /// the next connect(), before startVPNTunnel.
    private var needsProviderConfigurationRepair = false
    private var isRefreshingManager = false

    private init() {}

    var statusText: String {
        switch status {
        case .invalid: return "未配置"
        case .disconnected: return "已断开"
        case .connecting: return "连接中…"
        case .connected: return "已连接"
        case .reasserting: return "重连中…"
        case .disconnecting: return "断开中…"
        @unknown default: return "未知"
        }
    }

    var isConnectedOrConnecting: Bool {
        status == .connected || status == .connecting || status == .reasserting
    }

    var isBusy: Bool { busyText != nil }

    /// Load the existing VPN profile (if any), start observing status,
    /// and read the stored account summary.
    func load() async {
        chainSettings = ChainSettingsStore.load()
        do {
            let managers = try await NETunnelProviderManager.loadAllFromPreferences()
            manager = Self.pickManager(from: managers)
            status = manager?.connection.status ?? .invalid
            observeStatus()
            updatePolling()
            // Profiles created by older builds have no
            // providerConfiguration, which can break app-message
            // routing to the extension (snapshot polls never arrive).
            // Repair now while disconnected; while connected, saving
            // the profile could drop the tunnel, so only remember to
            // repair before the next start (see connect()).
            if let manager, Self.providerConfigurationNeedsRepair(manager) {
                if status == .disconnected || status == .invalid {
                    do {
                        try await repairProviderConfiguration(manager)
                    } catch {
                        needsProviderConfigurationRepair = true
                        lastError = "修复 VPN 配置失败：\(error.localizedDescription)"
                    }
                } else {
                    needsProviderConfigurationRepair = true
                }
            }
        } catch {
            lastError = "加载 VPN 配置失败：\(error.localizedDescription)"
        }
        await refreshAccountInfo()
    }

    /// Pick our profile from loadAllFromPreferences results.
    /// providerBundleIdentifier is the reliable key (the user can
    /// rename the profile in Settings); localizedDescription is only
    /// a fallback for profiles whose protocol is unreadable.
    private static func pickManager(
        from managers: [NETunnelProviderManager]
    ) -> NETunnelProviderManager? {
        managers.first {
            ($0.protocolConfiguration as? NETunnelProviderProtocol)?
                .providerBundleIdentifier == providerBundleIdentifier
        } ?? managers.first { $0.localizedDescription == "Usque" }
    }

    // MARK: - Connect / disconnect / reconnect

    func toggle() async {
        if isConnectedOrConnecting {
            disconnect()
        } else {
            await connect()
        }
    }

    func connect() async {
        lastError = nil
        infoMessage = nil
        do {
            // First run: register a free WARP account in this process.
            if !WarpRegistration.hasConfig {
                busyText = "正在注册 WARP 账号…"
                defer { busyText = nil }
                try await WarpRegistration.ensureRegistered()
                hasConfig = true
                await refreshAccountInfo()
            }
            let existingManager = try await ensureManager()
            // Refresh the manager from preferences (a stale manager /
            // session is a prime suspect when snapshot polls go
            // unanswered) and repair a missing providerConfiguration
            // before starting; both need the tunnel down, which it
            // is here. Returns a recreated manager if the saved
            // profile turned out to be gone.
            let manager = try await prepareManagerForConnection(existingManager)
            // Hand the config to the extension directly; no App Group.
            let storedConfigJSON = try WarpRegistration.loadConfigJSON()
            chainSettings = ChainSettingsStore.load()
            let configJSON = try configJSONWithChain(storedConfigJSON)
            try manager.connection.startVPNTunnel(options: [
                "configJSON": configJSON as NSString,
            ])
        } catch {
            lastError = "启动 VPN 失败：\(error.localizedDescription)"
        }
    }

    func disconnect() {
        manager?.connection.stopVPNTunnel()
    }

    /// Disconnect (waiting for the tunnel to actually go down) and then
    /// connect again with the stored config.
    func reconnect() async {
        lastError = nil
        if isConnectedOrConnecting {
            infoMessage = "正在重连…"
            disconnect()
            // Wait for the system to finish tearing the tunnel down;
            // starting again mid-disconnect is rejected by iOS.
            for _ in 0..<100 {
                if status == .disconnected || status == .invalid { break }
                try? await Task.sleep(for: .milliseconds(200))
            }
            if isConnectedOrConnecting {
                lastError = "断开超时，请稍后再点连接"
                infoMessage = nil
                return
            }
        }
        infoMessage = nil
        await connect()
    }

    // MARK: - Account operations
    //
    // All of these replace or mutate the stored config, so they refuse to
    // run while the tunnel is up (the extension holds its own copy).

    private func requireDisconnected() -> Bool {
        if isConnectedOrConnecting {
            lastError = "请先断开连接再更换或修改账号"
            return false
        }
        return true
    }

    private func perform(_ busy: String, _ operation: () async throws -> String) async {
        guard !isBusy else { return }
        lastError = nil
        infoMessage = nil
        busyText = busy
        defer { busyText = nil }
        do {
            infoMessage = try await operation()
            hasConfig = WarpRegistration.hasConfig
            await refreshAccountInfo()
        } catch {
            lastError = error.localizedDescription
        }
    }

    private func storeNewConfig(_ configJSON: String, message: String) throws -> String {
        try WarpRegistration.saveConfigJSON(configJSON)
        return message
    }

    func registerFreeAccount() async {
        guard requireDisconnected() else { return }
        await perform("正在注册免费账号…") {
            try storeNewConfig(await UsqueFFI.registerConsumer(), message: "已注册新的免费账号")
        }
    }

    func registerWithLicense(_ license: String) async {
        guard requireDisconnected() else { return }
        let license = license.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !license.isEmpty else {
            lastError = "先填写 WARP+ license"
            return
        }
        await perform("正在用 license 注册…") {
            try storeNewConfig(
                await UsqueFFI.registerConsumerWithLicense(license),
                message: "已用 license 注册 WARP+ 账号")
        }
    }

    func bindLicense(_ license: String) async {
        guard requireDisconnected() else { return }
        let license = license.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !license.isEmpty else {
            lastError = "先填写 WARP+ license"
            return
        }
        await perform("正在绑定 license…") {
            let config = try WarpRegistration.loadConfigJSON()
            return try storeNewConfig(
                await UsqueFFI.bindLicense(configJSON: config, license: license),
                message: "license 已绑定，连接后即为 WARP+")
        }
    }

    func unbindLicense() async {
        guard requireDisconnected() else { return }
        await perform("正在解绑 license…") {
            let config = try WarpRegistration.loadConfigJSON()
            return try storeNewConfig(
                await UsqueFFI.unbindLicense(configJSON: config),
                message: "license 已解绑")
        }
    }

    func zeroTrustLoginURL(team: String) async -> URL? {
        lastError = nil
        do {
            let urlString = try await UsqueFFI.zeroTrustLoginURL(
                team: team.trimmingCharacters(in: .whitespacesAndNewlines))
            guard let url = URL(string: urlString) else {
                lastError = "登录链接生成失败"
                return nil
            }
            return url
        } catch {
            lastError = error.localizedDescription
            return nil
        }
    }

    func registerZeroTrust(team: String, callbackURI: String) async {
        guard requireDisconnected() else { return }
        let team = team.trimmingCharacters(in: .whitespacesAndNewlines)
        let callbackURI = callbackURI.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !team.isEmpty, !callbackURI.isEmpty else {
            lastError = "填写团队名并粘贴回调链接"
            return
        }
        await perform("正在完成 Zero Trust 登录…") {
            try storeNewConfig(
                await UsqueFFI.registerZeroTrust(team: team, callbackURI: callbackURI),
                message: "Zero Trust 登录完成，可以连接了")
        }
    }

    func importConfig(fileText: String, requestedTeam: String?) async {
        guard requireDisconnected() else { return }
        await perform("正在导入配置…") {
            try storeNewConfig(
                await UsqueFFI.importUpstreamConfig(fileText: fileText, requestedTeam: requestedTeam),
                message: "配置已导入")
        }
    }

    /// Upstream config.json text for sharing. Contains the account
    /// secret; the UI warns before presenting the exporter.
    func exportConfig() async -> String? {
        lastError = nil
        do {
            let config = try WarpRegistration.loadConfigJSON()
            return try await UsqueFFI.exportUpstreamConfig(configJSON: config)
        } catch {
            lastError = error.localizedDescription
            return nil
        }
    }

    func refreshAccountStatus() async {
        await perform("正在查询账号状态…") {
            let config = try WarpRegistration.loadConfigJSON()
            let (accountType, entitlement, updatedConfig) =
                try await UsqueFFI.accountStatus(configJSON: config)
            if let updatedConfig {
                try WarpRegistration.saveConfigJSON(updatedConfig)
            }
            let tier = entitlement == "warp_plus" ? "WARP+" : (entitlement == "free" ? "免费" : "未知")
            return "账号状态：\(accountType)（\(tier)）"
        }
    }

    func deleteAccount() async {
        guard requireDisconnected() else { return }
        WarpRegistration.deleteConfig()
        hasConfig = false
        accountInfo = nil
        infoMessage = "账号配置已删除，下次连接会重新注册免费账号"
        lastError = nil
    }

    // MARK: - Chain proxy

    /// Persist chain-proxy settings from the account tab. Editing is
    /// refused while connected (the UI disables it too): the running
    /// extension holds the envelope it was started with, so a change
    /// only takes effect on the next connect anyway.
    func saveChainSettings(_ settings: ChainSettings) {
        guard !isConnectedOrConnecting else {
            lastError = "连接中不能修改链式代理，请先断开"
            return
        }
        let normalized = settings.normalized
        if normalized.enabled, !normalized.isValid {
            lastError = "链式代理已启用，但主机为空或端口不在 1–65535"
            return
        }
        do {
            try ChainSettingsStore.save(normalized)
            chainSettings = normalized
            lastError = nil
            infoMessage = normalized.enabled
                ? "链式代理已保存，下次连接生效"
                : "链式代理已关闭，下次连接生效"
        } catch {
            lastError = "保存链式代理设置失败：\(error.localizedDescription)"
        }
    }

    /// Merge the chain settings into the config envelope's "chain"
    /// field. Disabled chain: envelope untouched. If the envelope
    /// cannot be parsed/merged (or the enabled settings are
    /// incomplete, e.g. chain.json edited by hand), fall back to the
    /// original envelope and say so loudly instead of silently
    /// connecting without the proxy the user asked for.
    /// Fail-closed: an enabled chain that cannot be merged aborts the
    /// connection instead of silently falling back to bare WARP.
    private func configJSONWithChain(_ configJSON: String) throws -> String {
        let chain = chainSettings.normalized
        guard chain.enabled else { return configJSON }
        guard chain.isValid else {
            throw UsqueError(message: "链式代理设置不完整（主机/端口），已取消连接")
        }
        guard let data = configJSON.data(using: .utf8),
              var envelope = (try? JSONSerialization.jsonObject(with: data))
                  as? [String: Any]
        else {
            throw UsqueError(message: "链式代理合并失败（配置解析错误），已取消连接")
        }
        envelope["chain"] = chain.jsonObject
        guard JSONSerialization.isValidJSONObject(envelope),
              let mergedData = try? JSONSerialization.data(withJSONObject: envelope),
              let merged = String(data: mergedData, encoding: .utf8)
        else {
            throw UsqueError(message: "链式代理合并失败（配置序列化错误），已取消连接")
        }
        return merged
    }

    func refreshAccountInfo() async {
        hasConfig = WarpRegistration.hasConfig
        guard hasConfig, let config = try? WarpRegistration.loadConfigJSON() else {
            accountInfo = nil
            return
        }
        accountInfo = try? await UsqueFFI.inspectConfig(configJSON: config)
    }

    // MARK: - Snapshot polling

    private func updatePolling() {
        if status == .connected || status == .reasserting {
            guard pollingTask == nil else { return }
            pollingTask = Task { [weak self] in
                while !Task.isCancelled {
                    await self?.pollSnapshot()
                    try? await Task.sleep(for: .seconds(1))
                }
            }
        } else if status == .disconnected || status == .invalid {
            pollingTask?.cancel()
            pollingTask = nil
            previousSnapshot = nil
            consecutivePollFailures = 0
            snapshot = nil
            snapshotUnavailable = false
            snapshotError = nil
            txRate = 0
            rxRate = 0
        }
        // .connecting/.disconnecting: leave any running poller alone;
        // the next status change starts or stops it definitively.
    }

    /// Re-sync status and polling when the app returns to the
    /// foreground, in case a status notification was missed while
    /// suspended (which would otherwise leave stats frozen).
    func refreshStatusAndPolling() {
        status = manager?.connection.status ?? status
        updatePolling()
        // Returning to the foreground is exactly when a stale
        // manager/session (app suspended, extension restarted,
        // profile changed in Settings) shows up as dead snapshot
        // polls, so re-fetch the manager while a tunnel is up (or
        // if we never found one). Cheap, and the poll loop picks up
        // the fresh session on its next tick.
        if isConnectedOrConnecting || manager == nil {
            Task { await refreshManagerFromPreferences() }
        }
    }

    private func pollSnapshot() async {
        guard let manager else {
            await notePollFailure("VPN 配置未加载（manager 为 nil）")
            return
        }
        guard let session = manager.connection as? NETunnelProviderSession else {
            await notePollFailure(
                "当前连接不是 NETunnelProviderSession（session 为 nil，实际类型 \(type(of: manager.connection))）")
            return
        }
        let result: SnapshotPollResult = await withCheckedContinuation { continuation in
            // Resume exactly once: whichever of the provider reply or
            // the timeout fires first wins. Without the timeout, one
            // lost reply (extension busy, mid-recovery, ...) hangs this
            // continuation and silently kills polling for the session,
            // freezing the traffic stats.
            let gate = ResumeOnceGate(continuation)
            do {
                try session.sendProviderMessage(Data("snapshot".utf8)) { response in
                    if let response {
                        gate.resume(returning: .data(response))
                    } else {
                        gate.resume(returning: .emptyReply)
                    }
                }
            } catch {
                gate.resume(returning: .sendFailed(error.localizedDescription))
                return
            }
            Task {
                try? await Task.sleep(for: .seconds(2))
                gate.resume(returning: .timeout)
            }
        }
        let data: Data
        switch result {
        case .data(let responseData):
            data = responseData
        case .sendFailed, .timeout, .emptyReply:
            // App messages have been observed returning nil on device
            // even though the extension handler always replies; fall
            // back to the extension's loopback snapshot server before
            // declaring stats unavailable.
            if let fallback = await Self.fetchLoopbackSnapshot() {
                data = fallback
            } else {
                let reason: String
                switch result {
                case .sendFailed(let message):
                    reason = "sendProviderMessage 失败：\(message)，loopback 兜底也无响应"
                case .timeout:
                    reason = "扩展 2 秒内未响应（sendProviderMessage 超时），loopback 兜底也无响应"
                case .emptyReply:
                    reason = "扩展回复为空（response 为 nil），loopback 兜底也无响应"
                case .data:
                    reason = "未知"
                }
                await notePollFailure(reason)
                return
            }
        }
        guard !data.isEmpty else {
            await notePollFailure("扩展回复为空数据（0 字节）")
            return
        }
        if let errorReply = try? JSONDecoder().decode(SnapshotErrorReply.self, from: data),
           let message = errorReply.error {
            await notePollFailure("扩展返回错误：\(message)")
            return
        }
        let decoded: EngineSnapshot
        do {
            decoded = try JSONDecoder().decode(EngineSnapshot.self, from: data)
        } catch {
            await notePollFailure(
                "snapshot JSON 解码失败（\(data.count) 字节）：\(error.localizedDescription)")
            return
        }
        consecutivePollFailures = 0
        snapshotUnavailable = false
        snapshotError = nil
        let now = Date()
        if let previous = previousSnapshot {
            let elapsed = now.timeIntervalSince(previous.at)
            if elapsed > 0.2 {
                txRate = Double(decoded.txBytes &- previous.snapshot.txBytes) / elapsed
                rxRate = Double(decoded.rxBytes &- previous.snapshot.rxBytes) / elapsed
            }
        }
        previousSnapshot = (decoded, now)
        snapshot = decoded
    }

    /// Fallback snapshot channel: GET the extension's loopback server.
    private static func fetchLoopbackSnapshot() async -> Data? {
        guard let url = URL(string: "http://127.0.0.1:47821/snapshot") else { return nil }
        var request = URLRequest(url: url)
        request.timeoutInterval = 2
        request.cachePolicy = .reloadIgnoringLocalCacheData
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              (response as? HTTPURLResponse)?.statusCode == 200, !data.isEmpty
        else { return nil }
        return data
    }

    private func notePollFailure(_ reason: String) async {
        snapshotError = reason
        consecutivePollFailures += 1
        // ~5s of silence while connected: tell the UI instead of
        // leaving frozen zeros on screen.
        if consecutivePollFailures >= 5, status == .connected {
            snapshotUnavailable = true
        }
        // Self-heal a stale manager/session: after 2 consecutive
        // failures re-fetch the manager from preferences, then at
        // most once per 5 further failures so a genuinely dead
        // extension does not turn polling into a reload loop. The
        // poll loop keeps running and uses the fresh session on its
        // next tick.
        let failures = consecutivePollFailures
        if failures == 2 || (failures > 2 && (failures - 2) % 5 == 0) {
            await refreshManagerFromPreferences()
        }
    }

    /// Replace `manager` with a fresh object from preferences,
    /// re-hang the status observer on its (possibly new) connection,
    /// and sync status/polling. Used when snapshot polls fail and on
    /// foreground return; never saves the profile, so it is safe
    /// while the tunnel is up.
    private func refreshManagerFromPreferences() async {
        guard !isRefreshingManager else { return }
        isRefreshingManager = true
        defer { isRefreshingManager = false }
        do {
            let managers = try await NETunnelProviderManager.loadAllFromPreferences()
            guard let fresh = Self.pickManager(from: managers) else {
                snapshotError = "刷新 VPN 配置失败：未找到 Usque 配置"
                return
            }
            manager = fresh
            status = fresh.connection.status
            if Self.providerConfigurationNeedsRepair(fresh),
               status != .disconnected, status != .invalid {
                // Cannot save while the tunnel is up; connect()
                // repairs before the next start.
                needsProviderConfigurationRepair = true
            }
            observeStatus()
            updatePolling()
        } catch {
            snapshotError = "刷新 VPN 配置失败：\(error.localizedDescription)"
        }
    }

    // MARK: - VPN profile

    /// Create + save the VPN profile on first use. Saving triggers the
    /// system "allow VPN configuration" prompt.
    private func ensureManager() async throws -> NETunnelProviderManager {
        if let manager { return manager }

        // load() may not have finished (or may have failed) when the
        // user taps connect; check preferences before creating a
        // profile so we never end up with a duplicate Usque config.
        let managers = try await NETunnelProviderManager.loadAllFromPreferences()
        if let existing = Self.pickManager(from: managers) {
            self.manager = existing
            status = existing.connection.status
            observeStatus()
            return existing
        }

        let manager = NETunnelProviderManager()
        let proto = NETunnelProviderProtocol()
        proto.providerBundleIdentifier = Self.providerBundleIdentifier
        // serverAddress is required by the API but not used by our provider;
        // the real WARP endpoint lives in the Rust engine config.
        proto.serverAddress = "WARP"
        // Must be non-empty: profiles without providerConfiguration
        // can fail to route app messages (sendProviderMessage) to the
        // extension, which is exactly the dead snapshot polling seen
        // on device. The content is not read by the extension.
        proto.providerConfiguration = [
            "providerBundleIdentifier": Self.providerBundleIdentifier,
        ]
        manager.protocolConfiguration = proto
        manager.localizedDescription = "Usque"
        manager.isEnabled = true

        try await manager.saveToPreferences()
        // Reload so `connection` is valid after the first save.
        try await manager.loadFromPreferences()
        self.manager = manager
        observeStatus()
        return manager
    }

    /// True when the saved profile lacks a usable
    /// providerConfiguration (older builds never set one) or its
    /// protocol is not a tunnel-provider protocol at all.
    private static func providerConfigurationNeedsRepair(
        _ manager: NETunnelProviderManager
    ) -> Bool {
        guard let proto = manager.protocolConfiguration as? NETunnelProviderProtocol
        else { return true }
        return proto.providerConfiguration?.isEmpty ?? true
    }

    /// Fill in providerConfiguration (and providerBundleIdentifier /
    /// serverAddress if missing) on the manager's protocol. Mutates
    /// in memory only; the caller saves + reloads.
    private static func applyProviderConfiguration(
        to manager: NETunnelProviderManager
    ) {
        let proto = (manager.protocolConfiguration as? NETunnelProviderProtocol)
            ?? NETunnelProviderProtocol()
        proto.providerBundleIdentifier = providerBundleIdentifier
        if proto.serverAddress?.isEmpty ?? true {
            proto.serverAddress = "WARP"
        }
        var configuration = proto.providerConfiguration ?? [:]
        configuration["providerBundleIdentifier"] = providerBundleIdentifier
        proto.providerConfiguration = configuration
        // Reassign so NetworkExtension registers the change for the
        // next saveToPreferences even though proto is the same object.
        manager.protocolConfiguration = proto
    }

    /// Apply + save + reload a providerConfiguration repair. Only
    /// call while the tunnel is down: saving a profile mid-tunnel
    /// can disconnect it. Reloading also refreshes `connection`, so
    /// the status observer is re-hung and status re-synced.
    private func repairProviderConfiguration(
        _ manager: NETunnelProviderManager
    ) async throws {
        Self.applyProviderConfiguration(to: manager)
        manager.isEnabled = true
        try await manager.saveToPreferences()
        try await manager.loadFromPreferences()
        needsProviderConfigurationRepair = false
        status = manager.connection.status
        observeStatus()
        updatePolling()
    }

    /// Last step before startVPNTunnel: make sure the manager is the
    /// preferences-backed object (not a stale copy whose session no
    /// longer reaches the extension) and that its profile carries a
    /// providerConfiguration, saving + reloading if a repair is due.
    private func prepareManagerForConnection(
        _ manager: NETunnelProviderManager
    ) async throws -> NETunnelProviderManager {
        if isConnectedOrConnecting {
            // Should not happen (toggle/reconnect disconnect first),
            // but never save/reload a profile under a live tunnel.
            if Self.providerConfigurationNeedsRepair(manager) {
                needsProviderConfigurationRepair = true
            }
            return manager
        }
        do {
            try await manager.loadFromPreferences()
        } catch {
            // The saved profile is gone or invalid (e.g. deleted in
            // Settings while the app was running): this manager is
            // stale and its session reaches nothing. Drop it and
            // create a fresh profile instead of failing every
            // connect until the app is relaunched.
            self.manager = nil
            needsProviderConfigurationRepair = false
            let fresh = try await ensureManager()
            status = fresh.connection.status
            return fresh
        }
        status = manager.connection.status
        observeStatus()
        if Self.providerConfigurationNeedsRepair(manager)
            || needsProviderConfigurationRepair
            || !manager.isEnabled {
            try await repairProviderConfiguration(manager)
        }
        return manager
    }

    private func observeStatus() {
        if let statusObserver {
            NotificationCenter.default.removeObserver(statusObserver)
        }
        guard let connection = manager?.connection else { return }
        statusObserver = NotificationCenter.default.addObserver(
            forName: .NEVPNStatusDidChange,
            object: connection,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                guard let self else { return }
                self.status = self.manager?.connection.status ?? .invalid
                self.updatePolling()
            }
        }
    }
}


/// Outcome of one snapshot poll, kept distinct so the UI can say
/// *why* stats are unavailable (thrown send vs silent extension
/// vs empty reply) instead of a generic "not responding".
private enum SnapshotPollResult: Sendable {
    case data(Data)
    case emptyReply
    case timeout
    case sendFailed(String)
}

/// `{"error": "..."}` reply from the extension (see
/// PacketTunnelProvider.handleAppMessage).
private struct SnapshotErrorReply: Decodable {
    var error: String?
}

/// Thread-safe one-shot gate for resuming a checked continuation from
/// racing callbacks (provider reply vs timeout).
private final class ResumeOnceGate<Value: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<Value, Never>?

    init(_ continuation: CheckedContinuation<Value, Never>) {
        self.continuation = continuation
    }

    func resume(returning value: Value) {
        lock.lock()
        let pending = continuation
        continuation = nil
        lock.unlock()
        pending?.resume(returning: value)
    }
}
