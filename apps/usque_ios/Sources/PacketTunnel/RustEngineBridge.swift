import CUsqueIos
import Foundation

/// Bridge between the PacketTunnel extension and the Rust engine
/// (`usque-ios` staticlib, see FFI.md).
///
/// Data path, mirroring Android (`usque-android`):
///   iOS packetFlow  --usque_ios_inject_packet-->  Rust engine (MASQUE)
///   iOS packetFlow  <--packet callback----------  Rust engine
///
/// `usque_ios_start` blocks until the MASQUE session is up; the status
/// callback fires first with the assigned addresses so the provider can
/// apply real network settings instead of placeholders.
final class RustEngineBridge {
    struct NetworkParameters {
        var ipv4: String
        var ipv6: String
        var mtu: Int
        var dnsServers: [String]
    }

    /// Called by the engine for every packet destined to the device,
    /// from a Rust tokio thread. `Data` is one raw IP packet.
    var onPacketFromEngine: ((Data) -> Void)?
    /// Called on engine phase changes (connected / error / disconnected).
    var onStatus: ((String, NetworkParameters?) -> Void)?

    private(set) var isRunning = false
    private var retainedSelf: Unmanaged<RustEngineBridge>?

    /// Start the engine with the portable secret JSON (or upstream
    /// config.json) contents. Blocks the calling thread until connected;
    /// call from startTunnel, not the main queue.
    func start(configJSON: String) throws {
        guard !isRunning else { return }
        // The Rust side passes this context back to the callbacks until
        // usque_ios_stop returns; retain across that span.
        let retained = Unmanaged.passRetained(self)
        retainedSelf = retained
        let context = retained.toOpaque()

        let packetCallback: usque_packet_callback = { context, packet, len in
            guard let context, let packet, len > 0 else { return }
            let bridge = Unmanaged<RustEngineBridge>.fromOpaque(context)
                .takeUnretainedValue()
            bridge.onPacketFromEngine?(Data(bytes: packet, count: len))
        }
        let statusCallback: usque_status_callback = { context, json in
            guard let context, let json else { return }
            let bridge = Unmanaged<RustEngineBridge>.fromOpaque(context)
                .takeUnretainedValue()
            bridge.handleStatus(json: String(cString: json))
        }

        let code = configJSON.withCString { config in
            usque_ios_start(config, packetCallback, statusCallback, context)
        }
        guard code == 0 else {
            retained.release()
            retainedSelf = nil
            throw NSError(
                domain: "com.dylan.usqueios.PacketTunnel",
                code: Int(code),
                userInfo: [NSLocalizedDescriptionKey: Self.lastError() ?? "engine start failed (\(code))"]
            )
        }
        isRunning = true
    }

    /// Inject one outbound IP packet read from `packetFlow`. Non-blocking;
    /// the Rust queue drops under pressure rather than stalling reads.
    func inject(packet: Data) {
        guard isRunning else { return }
        packet.withUnsafeBytes { buffer in
            if let base = buffer.baseAddress {
                _ = usque_ios_inject_packet(base.assumingMemoryBound(to: UInt8.self), buffer.count)
            }
        }
    }

    func stop() {
        guard isRunning || retainedSelf != nil else { return }
        // Blocks until the engine thread exits; callbacks cannot fire
        // after this returns, so releasing the retain is safe.
        usque_ios_stop()
        isRunning = false
        retainedSelf?.release()
        retainedSelf = nil
    }

    /// Engine snapshot JSON (phase/uptime/traffic counters), for the
    /// main app's `sendProviderMessage` polling.
    func snapshotJSON() -> String? {
        guard let ptr = usque_ios_snapshot_json() else { return nil }
        defer { usque_ios_free_string(ptr) }
        return String(cString: ptr)
    }

    /// Underlay network changed: ask the transport to recover in place.
    /// Returns true when a running engine was notified.
    @discardableResult
    func notifyNetworkChanged() -> Bool {
        usque_ios_notify_network_changed() == 1
    }

    static func lastError() -> String? {
        guard let ptr = usque_ios_last_error() else { return nil }
        defer { usque_ios_free_string(ptr) }
        return String(cString: ptr)
    }

    private func handleStatus(json: String) {
        guard let data = json.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let phase = object["phase"] as? String
        else { return }
        var parameters: NetworkParameters?
        if phase == "connected",
           let ipv4 = object["ipv4"] as? String,
           let ipv6 = object["ipv6"] as? String {
            parameters = NetworkParameters(
                ipv4: ipv4,
                ipv6: ipv6,
                mtu: object["mtu"] as? Int ?? 1280,
                dnsServers: object["dns"] as? [String] ?? ["1.1.1.1"]
            )
        }
        onStatus?(phase, parameters)
    }
}
