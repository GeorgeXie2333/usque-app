import SafariServices
import SwiftUI
import UniformTypeIdentifiers

struct ContentView: View {
    @StateObject private var vpn = VPNManager.shared

    @State private var license = ""
    @State private var team = ""
    @State private var callbackURI = ""
    @State private var loginURL: URL?
    @State private var importing = false
    @State private var exportText: String?
    @State private var exporting = false
    @State private var confirmExport = false
    @State private var confirmDelete = false
    @State private var confirmRegisterFree = false

    var body: some View {
        NavigationStack {
            Form {
                connectionSection
                if vpn.status == .connected {
                    statsSection
                }
                accountSection
                warpPlusSection
                zeroTrustSection
                importExportSection
                if let error = vpn.lastError {
                    Section {
                        Text(error).foregroundStyle(.red)
                    }
                }
                if let info = vpn.infoMessage {
                    Section {
                        Text(info).foregroundStyle(.secondary)
                    }
                }
            }
            .navigationTitle("Usque")
            .overlay {
                if let busy = vpn.busyText {
                    VStack(spacing: 12) {
                        ProgressView()
                        Text(busy)
                    }
                    .padding(24)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 16))
                }
            }
            .task { await vpn.load() }
            .sheet(item: $loginURL) { url in
                SafariView(url: url)
                    .ignoresSafeArea()
            }
            .fileImporter(
                isPresented: $importing,
                allowedContentTypes: [.json, .plainText]
            ) { result in
                handleImport(result)
            }
            .fileExporter(
                isPresented: $exporting,
                document: ConfigDocument(text: exportText ?? ""),
                contentType: .json,
                defaultFilename: "config.json"
            ) { _ in
                exportText = nil
            }
            .alert("导出 config.json？", isPresented: $confirmExport) {
                Button("取消", role: .cancel) {}
                Button("导出", role: .destructive) {
                    Task {
                        exportText = await vpn.exportConfig()
                        if exportText != nil { exporting = true }
                    }
                }
            } message: {
                Text("导出的文件包含账号密钥，拿到它的人就能用这个账号连接。只保存到你信任的地方。")
            }
            .alert("删除账号配置？", isPresented: $confirmDelete) {
                Button("取消", role: .cancel) {}
                Button("删除", role: .destructive) {
                    Task { await vpn.deleteAccount() }
                }
            } message: {
                Text("本机保存的 WARP 账号会被删除，下次连接将重新注册免费账号。已导出的 config.json 不受影响。")
            }
            .alert("重新注册免费账号？", isPresented: $confirmRegisterFree) {
                Button("取消", role: .cancel) {}
                Button("注册", role: .destructive) {
                    Task { await vpn.registerFreeAccount() }
                }
            } message: {
                Text("当前账号配置会被新注册的免费账号替换。")
            }
        }
    }

    // MARK: - Sections

    private var connectionSection: some View {
        Section {
            HStack(spacing: 16) {
                Image(systemName: vpn.isConnectedOrConnecting ? "shield.fill" : "shield")
                    .font(.system(size: 40))
                    .foregroundStyle(vpn.status == .connected ? .green : .secondary)
                VStack(alignment: .leading, spacing: 4) {
                    Text(vpn.statusText).font(.headline)
                    Text(vpn.accountInfo?.typeText ?? (vpn.hasConfig ? "已保存账号" : "尚未注册，连接时自动注册免费账号"))
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
            }
            HStack {
                Button(vpn.isConnectedOrConnecting ? "断开" : "连接") {
                    Task { await vpn.toggle() }
                }
                .buttonStyle(.borderedProminent)
                if vpn.isConnectedOrConnecting {
                    Button("重连") {
                        Task { await vpn.reconnect() }
                    }
                    .buttonStyle(.bordered)
                }
            }
            .disabled(vpn.isBusy)
        }
    }

    private var statsSection: some View {
        Section("流量") {
            if let snapshot = vpn.snapshot {
                LabeledContent("上行", value: "\(formatRate(vpn.txRate)) · \(formatBytes(snapshot.txBytes))")
                LabeledContent("下行", value: "\(formatRate(vpn.rxRate)) · \(formatBytes(snapshot.rxBytes))")
                LabeledContent("连接时长", value: formatDuration(snapshot.uptimeSeconds))
                LabeledContent("丢包 / 网络切换",
                               value: "\(snapshot.droppedPackets) / \(snapshot.networkChanges)")
            } else {
                Text("正在读取扩展状态…").foregroundStyle(.secondary)
            }
        }
    }

    private var accountSection: some View {
        Section("账号") {
            if let info = vpn.accountInfo {
                LabeledContent("类型", value: info.typeText)
                if info.licensePresent {
                    LabeledContent("License", value: "已绑定")
                }
                LabeledContent("分配地址", value: "\(info.ipv4)\n\(info.ipv6)")
                if let endpointV4 = info.endpointV4 {
                    LabeledContent("Endpoint",
                                   value: "\(endpointV4)\(info.endpointPort.map { ":\($0)" } ?? "")")
                }
                Button("刷新账号状态（联网查询）") {
                    Task { await vpn.refreshAccountStatus() }
                }
                .disabled(vpn.isBusy)
                Button("删除账号配置", role: .destructive) {
                    confirmDelete = true
                }
                .disabled(vpn.isBusy)
            } else {
                Text("暂无账号").foregroundStyle(.secondary)
            }
            Button(vpn.hasConfig ? "重新注册免费账号" : "注册免费账号") {
                if vpn.hasConfig {
                    confirmRegisterFree = true
                } else {
                    Task { await vpn.registerFreeAccount() }
                }
            }
            .disabled(vpn.isBusy)
        }
    }

    private var warpPlusSection: some View {
        Section {
            TextField("xxxxxxxx-xxxxxxxx-xxxxxxxx", text: $license)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .font(.system(.body, design: .monospaced))
            Button("用 license 注册新账号") {
                Task { await vpn.registerWithLicense(license) }
            }
            .disabled(vpn.isBusy || license.isEmpty)
            Button("绑定到当前账号") {
                Task { await vpn.bindLicense(license) }
            }
            .disabled(vpn.isBusy || license.isEmpty || !vpn.hasConfig)
            if vpn.accountInfo?.licensePresent == true {
                Button("解绑 license", role: .destructive) {
                    Task { await vpn.unbindLicense() }
                }
                .disabled(vpn.isBusy)
            }
        } header: {
            Text("WARP+ License")
        } footer: {
            Text("在官方 WARP App 的设置里能看到 license。绑定会把当前账号升级为 WARP+。")
        }
    }

    private var zeroTrustSection: some View {
        Section {
            TextField("团队名（如 my-team）", text: $team)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
            Button("打开登录页") {
                Task { loginURL = await vpn.zeroTrustLoginURL(team: team) }
            }
            .disabled(vpn.isBusy || team.isEmpty)
            TextField("粘贴回调链接 com.cloudflare.warp://…", text: $callbackURI, axis: .vertical)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .lineLimit(2...4)
            Button("完成 Zero Trust 登录") {
                Task { await vpn.registerZeroTrust(team: team, callbackURI: callbackURI) }
            }
            .disabled(vpn.isBusy || team.isEmpty || callbackURI.isEmpty)
        } header: {
            Text("Zero Trust")
        } footer: {
            Text("打开登录页完成组织登录后，把跳转的 com.cloudflare.warp:// 回调链接粘贴回来。回调链接只能用一次且会过期。")
        }
    }

    private var importExportSection: some View {
        Section {
            Button("导入 config.json") {
                importing = true
            }
            .disabled(vpn.isBusy)
            Button("导出 config.json") {
                confirmExport = true
            }
            .disabled(vpn.isBusy || !vpn.hasConfig)
        } header: {
            Text("配置导入 / 导出")
        } footer: {
            Text("导入上游 usque 的 config.json。Zero Trust 的普通文件若没带团队信息，先在上面填好团队名再导入。")
        }
    }

    // MARK: - Import

    private func handleImport(_ result: Result<URL, Error>) {
        switch result {
        case .failure(let error):
            // User cancellation also lands here; only surface real errors
            // via the manager on the next action. Keep it quiet.
            _ = error
        case .success(let url):
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            guard let data = try? Data(contentsOf: url),
                  let text = String(data: data, encoding: .utf8)
            else { return }
            let requestedTeam = team.trimmingCharacters(in: .whitespacesAndNewlines)
            Task {
                await vpn.importConfig(
                    fileText: text,
                    requestedTeam: requestedTeam.isEmpty ? nil : requestedTeam)
            }
        }
    }

    // MARK: - Formatting

    private func formatBytes(_ bytes: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(clamping: bytes), countStyle: .binary)
    }

    private func formatRate(_ bytesPerSecond: Double) -> String {
        "\(ByteCountFormatter.string(fromByteCount: Int64(clamping: UInt64(max(0, bytesPerSecond))), countStyle: .binary))/s"
    }

    private func formatDuration(_ seconds: UInt64) -> String {
        let hours = seconds / 3600
        let minutes = (seconds % 3600) / 60
        let secs = seconds % 60
        if hours > 0 {
            return String(format: "%d:%02d:%02d", hours, minutes, secs)
        }
        return String(format: "%d:%02d", minutes, secs)
    }
}

extension URL: @retroactive Identifiable {
    public var id: String { absoluteString }
}

private struct SafariView: UIViewControllerRepresentable {
    let url: URL

    func makeUIViewController(context: Context) -> SFSafariViewController {
        SFSafariViewController(url: url)
    }

    func updateUIViewController(_ controller: SFSafariViewController, context: Context) {}
}

/// Exported upstream config.json as a file document for `fileExporter`.
private struct ConfigDocument: FileDocument {
    var text: String

    static var readableContentTypes: [UTType] { [.json] }

    init(text: String) {
        self.text = text
    }

    init(configuration: ReadConfiguration) throws {
        text = configuration.file.regularFileContents
            .flatMap { String(data: $0, encoding: .utf8) } ?? ""
    }

    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: Data(text.utf8))
    }
}
