import Foundation

/// Stored WARP configuration: the opaque config envelope produced by the
/// Rust engine (portable secret + optional endpoint). It lives in the
/// app's own Documents container and is handed to the PacketTunnel
/// extension via `startVPNTunnel` options, so no App Group entitlement
/// is required (enterprise profiles often lack it).
///
/// The file is still named config.json for continuity with the first
/// build (which stored a bare portable secret there; the engine accepts
/// both). Its contents contain the account secret: never log them.
enum WarpRegistration {
    static let configFileName = "config.json"

    static var configURL: URL? {
        FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first?
            .appendingPathComponent(configFileName)
    }

    static var hasConfig: Bool {
        guard let url = configURL else { return false }
        return FileManager.default.fileExists(atPath: url.path)
    }

    static func loadConfigJSON() throws -> String {
        guard let url = configURL else {
            throw NSError(domain: "com.dylan.usqueios", code: 2,
                          userInfo: [NSLocalizedDescriptionKey: "config container unavailable"])
        }
        return try String(contentsOf: url, encoding: .utf8)
    }

    static func saveConfigJSON(_ configJSON: String) throws {
        guard let url = configURL else {
            throw NSError(domain: "com.dylan.usqueios", code: 2,
                          userInfo: [NSLocalizedDescriptionKey: "config container unavailable"])
        }
        try configJSON.write(to: url, atomically: true, encoding: .utf8)
        // The file holds the account secret; readable only after first
        // unlock.
        try? FileManager.default.setAttributes(
            [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication],
            ofItemAtPath: url.path)
    }

    static func deleteConfig() {
        guard let url = configURL else { return }
        try? FileManager.default.removeItem(at: url)
    }

    /// Registers a free consumer account if no config exists yet.
    static func ensureRegistered() async throws {
        if hasConfig { return }
        let configJSON = try await UsqueFFI.registerConsumer()
        try saveConfigJSON(configJSON)
    }
}
