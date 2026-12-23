import Foundation

/// VPNGate server directory, fetched in the main app process only.
///
/// Uses the upstream project's mirror pool (the same source the
/// Android/desktop builds use): `pool/latest.json` pins a data commit,
/// `pool/servers.json` lists servers with metadata, and each server's
/// OpenVPN config is a separate small JSON fetched on selection. The
/// extension never sees the directory — only the one selected config
/// travels in the chain envelope — which keeps it inside the ~50 MB
/// PacketTunnel memory ceiling.
struct VpnGateServer: Identifiable, Equatable {
    let id: String
    let hostname: String
    let ip: String
    let countryCode: String
    let countryName: String
    let score: Int
    let pingMs: Int?
    let speedBps: Int64
    let sessions: Int
    let verified: Bool
    let configPath: String
    let dataCommit: String

    var label: String {
        "\(hostname) (\(countryCode))"
    }

    var detailText: String {
        var parts = [countryName, ip]
        if let pingMs { parts.append("\(pingMs) ms") }
        if speedBps > 0 {
            parts.append(String(format: "%.0f Mbps", Double(speedBps) / 1_000_000))
        }
        parts.append("\(sessions) 会话")
        if verified { parts.append("已验证") }
        return parts.joined(separator: " · ")
    }
}

enum VpnGateClient {
    private static let indexURL =
        "https://cdn.jsdelivr.net/gh/GeorgeXie2333/vpngate-list-mirror@latest/pool/latest.json"
    private static let baseURL =
        "https://cdn.jsdelivr.net/gh/GeorgeXie2333/vpngate-list-mirror@"

    /// Fetch the directory and return present, usable servers sorted by
    /// score (verified first). Caps the list so the UI stays light.
    static func fetchServers(limit: Int = 60) async throws -> [VpnGateServer] {
        let index = try await getJSON(IndexResponse.self, url: indexURL)
        let serversURL = baseURL + index.dataCommit + "/pool/servers.json"
        let directory = try await getJSON(DirectoryResponse.self, url: serversURL)
        let servers = directory.servers.compactMap { wire -> VpnGateServer? in
            guard wire.presentInLatestSource, let config = wire.config else { return nil }
            return VpnGateServer(
                id: wire.id,
                hostname: wire.hostname,
                ip: wire.ip,
                countryCode: wire.countryCode ?? "??",
                countryName: wire.countryName ?? wire.countryCode ?? "未知",
                score: wire.score ?? 0,
                pingMs: wire.pingMs,
                speedBps: wire.speedBps ?? 0,
                sessions: wire.numVpnSessions ?? 0,
                verified: wire.vpnProbe?.status == "verified",
                configPath: config.path,
                dataCommit: index.dataCommit)
        }
        return Array(
            servers.sorted {
                if $0.verified != $1.verified { return $0.verified }
                return $0.score > $1.score
            }.prefix(limit))
    }

    /// Download one server's OpenVPN config text.
    static func fetchConfig(for server: VpnGateServer) async throws -> String {
        let url = baseURL + server.dataCommit + "/" + server.configPath
        let document = try await getJSON(ConfigResponse.self, url: url)
        guard let data = Data(base64Encoded: document.openvpnConfigBase64),
              let text = String(data: data, encoding: .utf8),
              !text.isEmpty, text.count <= 128 * 1024
        else {
            throw NSError(domain: "com.dylan.usqueios", code: 6,
                          userInfo: [NSLocalizedDescriptionKey: "VPNGate 配置无效"])
        }
        return text
    }

    private static func getJSON<T: Decodable>(_ type: T.Type, url: String) async throws -> T {
        guard let url = URL(string: url) else {
            throw NSError(domain: "com.dylan.usqueios", code: 6,
                          userInfo: [NSLocalizedDescriptionKey: "VPNGate 地址无效"])
        }
        var request = URLRequest(url: url)
        request.timeoutInterval = 30
        let (data, response) = try await URLSession.shared.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200 else {
            throw NSError(domain: "com.dylan.usqueios", code: 6,
                          userInfo: [NSLocalizedDescriptionKey: "VPNGate 列表下载失败"])
        }
        return try JSONDecoder().decode(T.self, from: data)
    }

    private struct IndexResponse: Decodable {
        let dataCommit: String
        enum CodingKeys: String, CodingKey { case dataCommit = "data_commit" }
    }

    private struct DirectoryResponse: Decodable {
        let servers: [WireServer]
    }

    private struct WireServer: Decodable {
        let id: String
        let hostname: String
        let ip: String
        let countryCode: String?
        let countryName: String?
        let score: Int?
        let pingMs: Int?
        let speedBps: Int64?
        let numVpnSessions: Int?
        let presentInLatestSource: Bool
        let config: WireConfig?
        let vpnProbe: WireProbe?

        enum CodingKeys: String, CodingKey {
            case id, hostname, ip, score, config
            case countryCode = "country_code"
            case countryName = "country_name"
            case pingMs = "ping_ms"
            case speedBps = "speed_bps"
            case numVpnSessions = "num_vpn_sessions"
            case presentInLatestSource = "present_in_latest_source"
            case vpnProbe = "vpn_probe"
        }
    }

    private struct WireConfig: Decodable {
        let path: String
    }

    private struct WireProbe: Decodable {
        let status: String?
    }

    private struct ConfigResponse: Decodable {
        let openvpnConfigBase64: String
        enum CodingKeys: String, CodingKey {
            case openvpnConfigBase64 = "openvpn_config_base64"
        }
    }
}
