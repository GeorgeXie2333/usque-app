import CUsqueIos
import Foundation

/// Account summary from `usque_ios_inspect_config` (no secret material).
struct AccountInfo: Decodable, Equatable {
    var provider: String
    var organization: String?
    var entitlement: String?
    var licensePresent: Bool
    var ipv4: String
    var ipv6: String
    var endpointV4: String?
    var endpointV6: String?
    var endpointPort: Int?
    var sni: String?

    enum CodingKeys: String, CodingKey {
        case provider, organization, entitlement, ipv4, ipv6, sni
        case licensePresent = "license_present"
        case endpointV4 = "endpoint_v4"
        case endpointV6 = "endpoint_v6"
        case endpointPort = "endpoint_port"
    }

    var isZeroTrust: Bool { provider == "zero_trust" }

    var typeText: String {
        if isZeroTrust {
            return "Zero Trust（\(organization ?? "未知团队")）"
        }
        switch entitlement {
        case "warp_plus": return "WARP+"
        case "free": return "WARP 免费"
        default: return "WARP（类型未知，刷新账号状态可确认）"
        }
    }
}

/// Traffic snapshot relayed from the extension (`usque_ios_snapshot_json`).
struct EngineSnapshot: Decodable, Equatable {
    var running: Bool
    var phase: String
    var uptimeSeconds: UInt64
    var txBytes: UInt64
    var txPackets: UInt64
    var rxBytes: UInt64
    var rxPackets: UInt64
    var droppedPackets: UInt64
    var networkChanges: UInt64

    enum CodingKeys: String, CodingKey {
        case running, phase
        case uptimeSeconds = "uptime_seconds"
        case txBytes = "tx_bytes"
        case txPackets = "tx_packets"
        case rxBytes = "rx_bytes"
        case rxPackets = "rx_packets"
        case droppedPackets = "dropped_packets"
        case networkChanges = "network_changes"
    }
}

struct UsqueError: LocalizedError {
    var message: String
    var errorDescription: String? { message }
}

/// Async wrappers over the Rust C ABI. Every call blocks on network I/O
/// or file parsing, so all of them run on a background queue. Returned
/// config strings are opaque envelopes: store them verbatim, never log
/// them (they contain the account secret).
enum UsqueFFI {
    private static var locale: String { Locale.current.identifier }

    static func registerConsumer() async throws -> String {
        let locale = locale
        return try await run {
            takeString(locale.withCString { usque_ios_register_consumer($0) })
        }
    }

    static func registerConsumerWithLicense(_ license: String) async throws -> String {
        let locale = locale
        return try await run {
            takeString(locale.withCString { localePtr in
                license.withCString { usque_ios_register_consumer_with_license(localePtr, $0) }
            })
        }
    }

    static func bindLicense(configJSON: String, license: String) async throws -> String {
        try await run {
            takeString(configJSON.withCString { configPtr in
                license.withCString { usque_ios_bind_license(configPtr, $0) }
            })
        }
    }

    static func unbindLicense(configJSON: String) async throws -> String {
        try await run {
            takeString(configJSON.withCString { usque_ios_unbind_license($0) })
        }
    }

    static func zeroTrustLoginURL(team: String) async throws -> String {
        try await run {
            takeString(team.withCString { usque_ios_zero_trust_login_url($0) })
        }
    }

    static func registerZeroTrust(team: String, callbackURI: String) async throws -> String {
        let locale = locale
        return try await run {
            takeString(locale.withCString { localePtr in
                team.withCString { teamPtr in
                    callbackURI.withCString {
                        usque_ios_register_zero_trust(localePtr, teamPtr, $0)
                    }
                }
            })
        }
    }

    static func importUpstreamConfig(fileText: String, requestedTeam: String?) async throws -> String {
        try await run {
            takeString(fileText.withCString { filePtr in
                if let requestedTeam, !requestedTeam.isEmpty {
                    return requestedTeam.withCString {
                        usque_ios_import_upstream_config(filePtr, $0)
                    }
                }
                return usque_ios_import_upstream_config(filePtr, nil)
            })
        }
    }

    static func exportUpstreamConfig(configJSON: String) async throws -> String {
        try await run {
            takeString(configJSON.withCString { usque_ios_export_upstream_config($0) })
        }
    }

    static func inspectConfig(configJSON: String) async throws -> AccountInfo {
        let json = try await run {
            takeString(configJSON.withCString { usque_ios_inspect_config($0) })
        }
        guard let data = json.data(using: .utf8),
              let info = try? JSONDecoder().decode(AccountInfo.self, from: data)
        else {
            throw UsqueError(message: "账号信息解析失败")
        }
        return info
    }

    /// Returns (accountType, entitlement, updatedConfigJSON?).
    static func accountStatus(configJSON: String) async throws -> (String, String?, String?) {
        let json = try await run {
            takeString(configJSON.withCString { usque_ios_account_status($0) })
        }
        guard let data = json.data(using: .utf8),
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else {
            throw UsqueError(message: "账号状态解析失败")
        }
        return (
            object["account_type"] as? String ?? "未知",
            object["entitlement"] as? String,
            object["config"] as? String
        )
    }

    // MARK: - Plumbing

    private static func takeString(_ ptr: UnsafeMutablePointer<CChar>?) -> String? {
        guard let ptr else { return nil }
        defer { usque_ios_free_string(ptr) }
        return String(cString: ptr)
    }

    private static func lastError() -> String? {
        takeString(usque_ios_last_error())
    }

    private static func run(_ body: @escaping @Sendable () -> String?) async throws -> String {
        try await withCheckedThrowingContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                if let value = body() {
                    continuation.resume(returning: value)
                } else {
                    continuation.resume(throwing: UsqueError(
                        message: friendlyMessage(lastError() ?? "操作失败")))
                }
            }
        }
    }

    /// Maps stable Rust error codes to readable Chinese; unknown messages
    /// pass through (they never contain secret material).
    private static func friendlyMessage(_ raw: String) -> String {
        switch raw {
        case "USQUE_CONSUMER_INVALID_LICENSE_KEY":
            return "license 格式不对（应为 xxxxxxxx-xxxxxxxx-xxxxxxxx）"
        case "USQUE_CONSUMER_NETWORK", "USQUE_ZT_NETWORK:device_registration",
             "USQUE_ZT_NETWORK:masque_enrollment":
            return "网络请求失败，检查网络后重试"
        case "USQUE_ZT_TEAM_INVALID":
            return "团队名无效（只用小写字母、数字和连字符）"
        case "USQUE_ZT_CALLBACK_INVALID":
            return "回调链接无效，确认粘贴的是 com.cloudflare.warp:// 开头的完整链接"
        case "USQUE_ZT_LOGIN_EXPIRED":
            return "登录已过期，重新打开登录页获取新的回调链接"
        case "USQUE_ZT_LOGIN_DENIED":
            return "组织拒绝了这次登录"
        case "IMPORT_CONFIG_INVALID":
            return "导入的文件不是有效的 usque config.json"
        case "IMPORT_CONFIG_TOO_LARGE":
            return "导入的文件过大"
        case "IMPORT_CREDENTIALS_REJECTED":
            return "Cloudflare 拒绝了文件里的凭据，账号可能已失效"
        case "IMPORT_ZERO_TRUST_TEAM_REQUIRED":
            return "这是 Zero Trust 配置，需要填写团队名再导入"
        case "IMPORT_ZERO_TRUST_ENDPOINT_REQUIRED":
            return "Zero Trust 配置缺少 endpoint 地址，无法导入"
        default:
            if raw.hasPrefix("USQUE_CONSUMER_HTTP:") || raw.hasPrefix("USQUE_ZT_HTTP:") {
                return "Cloudflare 返回错误（\(raw)）"
            }
            return raw
        }
    }
}
