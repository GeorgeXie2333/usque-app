import Foundation

/// Optional upstream ("chain") proxy applied after the WARP tunnel:
/// traffic exits WARP first, then goes through this SOCKS5/HTTP proxy,
/// so destination sites see the proxy's IP.
///
/// Stored as `chain.json` in the app's Documents container (same place
/// as the WARP config). At connect time `VPNManager` merges it into the
/// config envelope's `"chain"` field handed to the extension; the file
/// itself never leaves the main app. It contains the proxy password:
/// never log it.
struct ChainSettings: Equatable {
    enum ProxyType: String, CaseIterable, Equatable, Hashable {
        case socks5
        case http
        case vpngate

        var displayName: String {
            switch self {
            case .socks5: return "SOCKS5"
            case .http: return "HTTP"
            case .vpngate: return "VPNGate"
            }
        }
    }

    var enabled = false
    var type: ProxyType = .socks5
    var host = ""
    var port = 1080
    var username = ""
    var password = ""
    /// VPNGate only: selected server label + its OpenVPN config text.
    /// The directory download/parsing happens in the main app; only
    /// this one config (~10-30 KB) is handed to the extension.
    var vpngateName = ""
    var vpngateConfig = ""

    /// Whether the settings are complete enough to hand to the engine.
    var isValid: Bool {
        if type == .vpngate {
            return !vpngateConfig.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        }
        return !host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && (1...65535).contains(port)
    }

    /// Host/username trimmed for storage and for the envelope merge.
    /// The password is kept verbatim (spaces may be significant).
    var normalized: ChainSettings {
        var copy = self
        copy.host = host.trimmingCharacters(in: .whitespacesAndNewlines)
        copy.username = username.trimmingCharacters(in: .whitespacesAndNewlines)
        return copy
    }

    /// The `"chain"` object merged into the config envelope at connect
    /// time. Keys are the contract with the Rust engine:
    /// `{"enabled":Bool,"type":"socks5"|"http","host":String,
    ///   "port":Int,"username":String,"password":String}`.
    var jsonObject: [String: Any] {
        let settings = normalized
        if settings.type == .vpngate {
            return [
                "enabled": settings.enabled,
                "type": settings.type.rawValue,
                "name": settings.vpngateName,
                "config": settings.vpngateConfig,
            ]
        }
        return [
            "enabled": settings.enabled,
            "type": settings.type.rawValue,
            "host": settings.host,
            "port": settings.port,
            "username": settings.username,
            "password": settings.password,
        ]
    }
}

// Custom Codable so a partial / older chain.json (missing keys, unknown
// type) degrades to defaults instead of failing the whole load.
extension ChainSettings: Codable {
    private enum CodingKeys: String, CodingKey {
        case enabled, type, host, port, username, password, vpngateName, vpngateConfig
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        enabled = try container.decodeIfPresent(Bool.self, forKey: .enabled) ?? false
        let rawType = try container.decodeIfPresent(String.self, forKey: .type)
        type = rawType.flatMap(ProxyType.init(rawValue:)) ?? .socks5
        host = try container.decodeIfPresent(String.self, forKey: .host) ?? ""
        port = try container.decodeIfPresent(Int.self, forKey: .port) ?? 1080
        username = try container.decodeIfPresent(String.self, forKey: .username) ?? ""
        password = try container.decodeIfPresent(String.self, forKey: .password) ?? ""
        vpngateName = try container.decodeIfPresent(String.self, forKey: .vpngateName) ?? ""
        vpngateConfig = try container.decodeIfPresent(String.self, forKey: .vpngateConfig) ?? ""
    }

    func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(enabled, forKey: .enabled)
        try container.encode(type.rawValue, forKey: .type)
        try container.encode(host, forKey: .host)
        try container.encode(port, forKey: .port)
        try container.encode(username, forKey: .username)
        try container.encode(password, forKey: .password)
        try container.encode(vpngateName, forKey: .vpngateName)
        try container.encode(vpngateConfig, forKey: .vpngateConfig)
    }
}

/// Reads/writes `chain.json` in Documents.
enum ChainSettingsStore {
    static let fileName = "chain.json"

    static var fileURL: URL? {
        FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first?
            .appendingPathComponent(fileName)
    }

    /// Missing or unreadable file means "no chain proxy" (disabled
    /// defaults), never an error the user has to act on.
    static func load() -> ChainSettings {
        guard let url = fileURL,
              let data = try? Data(contentsOf: url),
              let settings = try? JSONDecoder().decode(ChainSettings.self, from: data)
        else { return ChainSettings() }
        return settings.normalized
    }

    static func save(_ settings: ChainSettings) throws {
        guard let url = fileURL else {
            throw NSError(domain: "com.dylan.usqueios", code: 3,
                          userInfo: [NSLocalizedDescriptionKey: "config container unavailable"])
        }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        let data = try encoder.encode(settings.normalized)
        try data.write(to: url, options: [.atomic])
        // The file holds the proxy password; readable only after first
        // unlock, same as the WARP config.
        try? FileManager.default.setAttributes(
            [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication],
            ofItemAtPath: url.path)
    }
}
