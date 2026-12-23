import Foundation
import Network
import NetworkExtension
import os.log

/// Packet tunnel provider for Usque.
///
/// Referenced from PacketTunnel-Info.plist as
/// `PacketTunnel.PacketTunnelProvider`
/// (module name = SwiftPM target name).
///
/// Startup order: start the Rust engine first (its sockets are not routed
/// into this tunnel), learn the WARP-assigned addresses from the status
/// callback, then apply network settings and begin the packet read loop.
// @unchecked Sendable: callbacks arrive on Rust/system queues; shared
// mutable state is guarded by `lock` (packetFlow and the engine bridge
// are thread-safe).
final class PacketTunnelProvider: NEPacketTunnelProvider, @unchecked Sendable {
    private let log = OSLog(subsystem: "com.dylan.usqueios.PacketTunnel", category: "tunnel")
    private let engine = RustEngineBridge()
    private var isReading = false
    private var networkParameters: RustEngineBridge.NetworkParameters?
    /// Downlink packets that arrive before settings are applied.
    private var earlyPackets: [Data] = []
    private var settingsApplied = false
    private let lock = NSLock()
    private let pathMonitor = NWPathMonitor()
    /// Loopback snapshot server (fallback IPC). App messages
    /// (`handleAppMessage`) have been observed returning nil on the
    /// user's device even though the handler always replies, so the
    /// extension also serves the snapshot JSON over 127.0.0.1 and the
    /// main app falls back to it. Loopback traffic is not captured by
    /// the tunnel, and the listener only ever returns counters.
    private var snapshotListener: NWListener?
    static let snapshotPort: UInt16 = 47821
    private var pathSignature: String?
    private var pathMonitorStarted = false

    override func startTunnel(
        options: [String: NSObject]?,
        completionHandler: @escaping (Error?) -> Void
    ) {
        os_log("startTunnel", log: log, type: .info)
        startSnapshotServer()

        engine.onPacketFromEngine = { [weak self] packet in
            guard let self else { return }
            self.lock.lock()
            if !self.settingsApplied {
                if self.earlyPackets.count < 256 {
                    self.earlyPackets.append(packet)
                }
                self.lock.unlock()
                return
            }
            self.lock.unlock()
            self.writeToDevice(packet)
        }
        engine.onStatus = { [weak self] phase, parameters in
            guard let self else { return }
            os_log("engine phase=%{public}@", log: self.log, type: .info, phase)
            if let parameters {
                self.lock.lock()
                self.networkParameters = parameters
                self.lock.unlock()
            }
            if phase == "error" || phase == "disconnected" {
                // Engine died under a live tunnel: ask the system to tear
                // the VPN down instead of blackholing traffic.
                self.lock.lock()
                let wasApplied = self.settingsApplied
                self.lock.unlock()
                if wasApplied {
                    self.cancelTunnelWithError(NSError(
                        domain: "com.dylan.usqueios.PacketTunnel", code: 3,
                        userInfo: [NSLocalizedDescriptionKey: "engine \(phase)"]))
                }
            }
        }

        do {
            let configJSON = try loadConfigJSON(options: options)
            // Blocks until the MASQUE session is connected (or fails).
            try engine.start(configJSON: configJSON)
        } catch {
            os_log("engine start failed: %{public}@",
                   log: log, type: .error, error.localizedDescription)
            completionHandler(error)
            return
        }

        lock.lock()
        let parameters = networkParameters
        lock.unlock()
        let settings = makeNetworkSettings(parameters: parameters)
        setTunnelNetworkSettings(settings) { [weak self] error in
            guard let self else { completionHandler(error); return }
            if let error {
                os_log("setTunnelNetworkSettings failed: %{public}@",
                       log: self.log, type: .error, error.localizedDescription)
                self.engine.stop()
                completionHandler(error)
                return
            }
            self.lock.lock()
            self.settingsApplied = true
            let early = self.earlyPackets
            self.earlyPackets = []
            self.lock.unlock()
            for packet in early { self.writeToDevice(packet) }
            self.startPacketReadLoop()
            self.startPathMonitor()
            completionHandler(nil)
        }
    }

    override func stopTunnel(
        with reason: NEProviderStopReason,
        completionHandler: @escaping () -> Void
    ) {
        os_log("stopTunnel reason=%d", log: log, type: .info, reason.rawValue)
        snapshotListener?.cancel()
        snapshotListener = nil
        isReading = false
        pathMonitor.cancel()
        pathMonitorStarted = false
        pathSignature = nil
        lock.lock()
        settingsApplied = false
        earlyPackets = []
        lock.unlock()
        engine.stop()
        completionHandler()
    }


    // MARK: - Loopback snapshot server (fallback IPC)

    private func startSnapshotServer() {
        guard snapshotListener == nil,
              let port = NWEndpoint.Port(rawValue: Self.snapshotPort),
              let listener = try? NWListener(using: .tcp, on: port)
        else { return }
        listener.newConnectionHandler = { [weak self] connection in
            guard let self else { connection.cancel(); return }
            connection.start(queue: .global(qos: .utility))
            connection.receive(minimumIncompleteLength: 1, maximumLength: 4096) {
                [weak self] _, _, _, _ in
                guard let self else { connection.cancel(); return }
                let body = self.engine.snapshotJSON()
                    ?? #"{"error":"snapshot unavailable"}"#
                let response = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n"
                    + "Content-Length: \(body.utf8.count)\r\nConnection: close\r\n\r\n" + body
                connection.send(content: Data(response.utf8),
                                completion: .contentProcessed { _ in
                                    connection.cancel()
                                })
            }
        }
        listener.start(queue: .global(qos: .utility))
        snapshotListener = listener
    }

    override func handleAppMessage(
        _ messageData: Data,
        completionHandler: ((Data?) -> Void)?
    ) {
        // Main app polls "snapshot" once a second while connected for
        // the traffic/duration display. Always reply with JSON --
        // never nil -- so the app can tell "extension answered but
        // the engine has no snapshot" apart from "message never
        // arrived / extension never replied" (its send timeout).
        let message = String(data: messageData, encoding: .utf8)
        os_log("handleAppMessage received %d bytes: %{public}@",
               log: log, type: .info, messageData.count,
               String((message ?? "<non-utf8>").prefix(64)))
        let responseData: Data
        if message == "snapshot" {
            if let json = engine.snapshotJSON(), !json.isEmpty {
                responseData = Data(json.utf8)
            } else {
                responseData = Self.errorResponseData(
                    "snapshot unavailable: engine returned no snapshot")
            }
        } else {
            responseData = Self.errorResponseData(
                "unknown message: \(String((message ?? "<non-utf8>").prefix(64)))")
        }
        os_log("handleAppMessage replying %d bytes",
               log: log, type: .info, responseData.count)
        completionHandler?(responseData)
    }

    /// `{"error": "..."}` reply body for handleAppMessage.
    private static func errorResponseData(_ message: String) -> Data {
        (try? JSONSerialization.data(withJSONObject: ["error": message]))
            ?? Data(#"{"error":"unknown"}"#.utf8)
    }

    // MARK: - Network change recovery

    /// Watch the underlay path (Wi-Fi <-> cellular, interface changes)
    /// and tell the engine to recover its MASQUE session in place
    /// instead of waiting for QUIC timers to notice a dead path. The
    /// first callback only records the baseline signature; the tunnel
    /// coming up itself also produces path updates, and those must not
    /// trigger a spurious recovery.
    private func startPathMonitor() {
        guard !pathMonitorStarted else { return }
        pathMonitorStarted = true
        pathMonitor.pathUpdateHandler = { [weak self] path in
            guard let self else { return }
            let signature = [
                "\(path.status)",
                path.availableInterfaces.map { "\($0.type)" }.sorted().joined(separator: ","),
                path.isExpensive ? "expensive" : "",
                path.isConstrained ? "constrained" : "",
            ].joined(separator: "|")
            self.lock.lock()
            let previous = self.pathSignature
            self.pathSignature = signature
            let applied = self.settingsApplied
            self.lock.unlock()
            guard let previous, previous != signature, applied,
                  path.status == .satisfied
            else { return }
            let notified = self.engine.notifyNetworkChanged()
            os_log("network path changed, engine recovery notified=%{public}@",
                   log: self.log, type: .info, notified ? "yes" : "no")
        }
        pathMonitor.start(queue: DispatchQueue(label: "com.dylan.usqueios.path-monitor"))
    }

    // MARK: - Network settings

    private func makeNetworkSettings(
        parameters: RustEngineBridge.NetworkParameters?
    ) -> NEPacketTunnelNetworkSettings {
        // tunnelRemoteAddress is nominal for packet-tunnel providers;
        // the real MASQUE endpoint is dialed by the Rust engine.
        let settings = NEPacketTunnelNetworkSettings(tunnelRemoteAddress: "162.159.198.1")
        // 1280 floor: profile MTU from the engine, capped for safety until
        // PMTU behaviour on iOS is measured on device.
        settings.mtu = NSNumber(value: min(parameters?.mtu ?? 1280, 1280))

        let ipv4 = NEIPv4Settings(
            addresses: [parameters?.ipv4 ?? "172.16.0.2"],
            subnetMasks: ["255.255.255.255"])
        ipv4.includedRoutes = [NEIPv4Route.default()]
        settings.ipv4Settings = ipv4

        let ipv6 = NEIPv6Settings(
            addresses: [parameters?.ipv6 ?? "fd00:1::2"],
            networkPrefixLengths: [128])
        ipv6.includedRoutes = [NEIPv6Route.default()]
        settings.ipv6Settings = ipv6

        let dns = NEDNSSettings(servers: parameters?.dnsServers ?? ["1.1.1.1"])
        dns.matchDomains = [""]  // route all DNS through the tunnel
        settings.dnsSettings = dns

        return settings
    }

    // MARK: - Config

    /// Config lives in the App Group container so the main app (which
    /// runs WARP registration) and this extension share it. Contents are
    /// the portable secret JSON from registration (or upstream config.json).
    private func loadConfigJSON(options: [String: NSObject]?) throws -> String {
        if let json = options?["configJSON"] as? String, !json.isEmpty {
            return json
        }
        let fileName = (options?["configPath"] as? String) ?? "config.json"
        guard let container = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: "group.com.dylan.usqueios"
        ) else {
            throw NSError(domain: "com.dylan.usqueios.PacketTunnel", code: 2,
                          userInfo: [NSLocalizedDescriptionKey: "App Group container unavailable"])
        }
        let url = container.appendingPathComponent(fileName)
        do {
            return try String(contentsOf: url, encoding: .utf8)
        } catch {
            throw NSError(domain: "com.dylan.usqueios.PacketTunnel", code: 4,
                          userInfo: [NSLocalizedDescriptionKey:
                                        "no WARP config yet; open the app and register first"])
        }
    }

    // MARK: - Packet loops

    private func writeToDevice(_ packet: Data) {
        // packetFlow.writePackets is thread-safe; protocol number is
        // AF_INET / AF_INET6 derived from the IP version nibble.
        let version = packet.first.map { $0 >> 4 } ?? 4
        let proto = NSNumber(value: version == 6 ? AF_INET6 : AF_INET)
        packetFlow.writePackets([packet], withProtocols: [proto])
    }

    /// packetFlow -> engine. `readPackets` delivers batches; re-arm after
    /// each batch. This replaces Android's TUN fd read loop.
    private func startPacketReadLoop() {
        isReading = true
        readNextBatch()
    }

    private func readNextBatch() {
        packetFlow.readPackets { [weak self] packets, _ in
            guard let self, self.isReading else { return }
            for packet in packets {
                self.engine.inject(packet: packet)
            }
            self.readNextBatch()
        }
    }
}
