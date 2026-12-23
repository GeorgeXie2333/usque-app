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

    private var manager: NETunnelProviderManager?
    private var statusObserver: NSObjectProtocol?
    private var pollingTask: Task<Void, Never>?
    private var previousSnapshot: (snapshot: EngineSnapshot, at: Date)?
    private var consecutivePollFailures = 0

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
        do {
            let managers = try await NETunnelProviderManager.loadAllFromPreferences()
            manager = managers.first { $0.localizedDescription == "Usque" }
            status = manager?.connection.status ?? .invalid
            observeStatus()
            updatePolling()
        } catch {
            lastError = "加载 VPN 配置失败：\(error.localizedDescription)"
        }
        await refreshAccountInfo()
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
            let manager = try await ensureManager()
            // Hand the config to the extension directly; no App Group.
            let configJSON = try WarpRegistration.loadConfigJSON()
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
    }

    private func pollSnapshot() async {
        guard let session = manager?.connection as? NETunnelProviderSession else {
            notePollFailure()
            return
        }
        let data: Data? = await withCheckedContinuation { continuation in
            // Resume exactly once: whichever of the provider reply or
            // the timeout fires first wins. Without the timeout, one
            // lost reply (extension busy, mid-recovery, ...) hangs this
            // continuation and silently kills polling for the session,
            // freezing the traffic stats.
            let gate = ResumeOnceGate(continuation)
            do {
                try session.sendProviderMessage(Data("snapshot".utf8)) { response in
                    gate.resume(returning: response)
                }
            } catch {
                gate.resume(returning: nil)
                return
            }
            Task {
                try? await Task.sleep(for: .seconds(2))
                gate.resume(returning: nil)
            }
        }
        guard let data,
              let decoded = try? JSONDecoder().decode(EngineSnapshot.self, from: data)
        else {
            notePollFailure()
            return
        }
        consecutivePollFailures = 0
        snapshotUnavailable = false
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

    private func notePollFailure() {
        consecutivePollFailures += 1
        // ~5s of silence while connected: tell the UI instead of
        // leaving frozen zeros on screen.
        if consecutivePollFailures >= 5, status == .connected {
            snapshotUnavailable = true
        }
    }

    // MARK: - VPN profile

    /// Create + save the VPN profile on first use. Saving triggers the
    /// system "allow VPN configuration" prompt.
    private func ensureManager() async throws -> NETunnelProviderManager {
        if let manager { return manager }

        let manager = NETunnelProviderManager()
        let proto = NETunnelProviderProtocol()
        proto.providerBundleIdentifier = Self.providerBundleIdentifier
        // serverAddress is required by the API but not used by our provider;
        // the real WARP endpoint lives in the Rust engine config.
        proto.serverAddress = "WARP"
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


/// Thread-safe one-shot gate for resuming a checked continuation from
/// racing callbacks (provider reply vs timeout).
private final class ResumeOnceGate: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<Data?, Never>?

    init(_ continuation: CheckedContinuation<Data?, Never>) {
        self.continuation = continuation
    }

    func resume(returning value: Data?) {
        lock.lock()
        let pending = continuation
        continuation = nil
        lock.unlock()
        pending?.resume(returning: value)
    }
}
