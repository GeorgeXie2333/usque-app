import NetworkExtension
import SafariServices
import SwiftUI
import UniformTypeIdentifiers

struct ContentView: View {
    @StateObject private var vpn = VPNManager.shared
    @Environment(\.colorScheme) private var scheme
    @Environment(\.scenePhase) private var scenePhase

    var body: some View {
        TabView {
            HomeView(vpn: vpn)
                .tabItem { Label("连接", systemImage: "shield.lefthalf.filled") }
            AccountView(vpn: vpn)
                .tabItem { Label("账号", systemImage: "person.crop.circle") }
        }
        .tint(UsqueTheme.brand(scheme))
        .task { await vpn.load() }
        .onChange(of: scenePhase) { _, phase in
            if phase == .active { vpn.refreshStatusAndPolling() }
        }
        .overlay {
            if let busy = vpn.busyText {
                ZStack {
                    Color.black.opacity(0.25).ignoresSafeArea()
                    VStack(spacing: 12) {
                        ProgressView()
                            .controlSize(.large)
                            .tint(UsqueTheme.brand(scheme))
                        Text(busy).font(.subheadline.weight(.medium))
                    }
                    .padding(28)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 20))
                }
            }
        }
    }
}

// MARK: - Home

private struct HomeView: View {
    @ObservedObject var vpn: VPNManager
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 20) {
                    header
                    ConnectionRing(vpn: vpn)
                        .padding(.top, 8)
                    statusCaption
                    if vpn.chainSettings.enabled {
                        // No password here, just where traffic exits.
                        Chip(icon: "link",
                             text: vpn.chainSettings.type == .vpngate
                                ? "链式代理：VPNGate \(vpn.chainSettings.vpngateName)"
                                : "链式代理：\(vpn.chainSettings.type.displayName) \(vpn.chainSettings.host):\(vpn.chainSettings.port)")
                    }
                    connectButton
                    if vpn.status == .connected {
                        statsGrid
                        if vpn.snapshotUnavailable {
                            Banner(icon: "exclamationmark.triangle.fill",
                                   text: snapshotUnavailableText,
                                   tint: UsqueTheme.caution(scheme))
                        }
                    }
                    accountSummary
                    banners
                }
                .padding(.horizontal, 20)
                .padding(.bottom, 24)
            }
            .background(UsqueTheme.canvas(scheme))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .principal) {
                    Text("Usque")
                        .font(.headline)
                        .foregroundStyle(.primary)
                }
            }
        }
    }

    private var header: some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text("WARP · MASQUE")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .tracking(1.2)
                Text("隐私连接")
                    .font(.title2.weight(.bold))
            }
            Spacer()
            Chip(icon: accountIcon, text: accountChipText)
        }
    }

    private var accountIcon: String {
        guard let info = vpn.accountInfo else { return "person.crop.circle.badge.questionmark" }
        if info.isZeroTrust { return "building.2.fill" }
        return info.licensePresent ? "bolt.fill" : "shield.fill"
    }

    private var accountChipText: String {
        if let info = vpn.accountInfo {
            if info.isZeroTrust { return "Zero Trust" }
            return info.licensePresent ? "WARP+" : "WARP 免费"
        }
        return vpn.hasConfig ? "已保存账号" : "未注册"
    }

    private var statusCaption: some View {
        VStack(spacing: 4) {
            Text(vpn.statusText)
                .font(.title3.weight(.semibold))
                .foregroundStyle(statusColor)
                .contentTransition(.opacity)
            Text(statusDetail)
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
        }
        .animation(.easeInOut(duration: 0.25), value: vpn.status)
    }

    private var statusColor: Color {
        switch vpn.status {
        case .connected: return UsqueTheme.success(scheme)
        case .connecting, .reasserting: return UsqueTheme.brand(scheme)
        default: return .primary
        }
    }

    private var statusDetail: String {
        switch vpn.status {
        case .connected:
            if let snapshot = vpn.snapshot {
                return "已连接 \(formatDuration(snapshot.uptimeSeconds)) · 流量经 Cloudflare WARP 转发"
            }
            return "流量经 Cloudflare WARP 转发"
        case .connecting:
            return "正在与 WARP 建立 MASQUE 隧道…"
        case .reasserting:
            return "网络变化，正在恢复隧道…"
        case .disconnecting:
            return "正在断开…"
        default:
            return vpn.hasConfig
                ? "点按圆环或下方按钮开始连接"
                : "首次连接将自动注册免费 WARP 账号"
        }
    }

    private var snapshotUnavailableText: String {
        if let reason = vpn.snapshotError {
            return "流量统计暂不可用：\(reason)。隧道本身不受影响，断开重连可恢复统计。"
        }
        return "流量统计暂不可用：扩展未响应，隧道本身不受影响。断开重连可恢复统计。"
    }

    private var connectButton: some View {
        VStack(spacing: 12) {
            Button {
                Task { await vpn.toggle() }
            } label: {
                Label(vpn.isConnectedOrConnecting ? "断开连接" : "连接",
                      systemImage: vpn.isConnectedOrConnecting ? "power" : "bolt.fill")
                    .font(.headline)
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 6)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.large)
            .tint(vpn.isConnectedOrConnecting
                  ? UsqueTheme.danger(scheme)
                  : UsqueTheme.brand(scheme))
            .disabled(vpn.isBusy)

            if vpn.isConnectedOrConnecting {
                Button {
                    Task { await vpn.reconnect() }
                } label: {
                    Label("重新连接", systemImage: "arrow.clockwise")
                        .font(.subheadline.weight(.medium))
                }
                .buttonStyle(.bordered)
                .controlSize(.large)
                .tint(UsqueTheme.brand(scheme))
                .disabled(vpn.isBusy)
            }
        }
    }

    private var statsGrid: some View {
        LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 12) {
            StatCard(icon: "arrow.down.circle.fill",
                     title: "下行",
                     value: formatRate(vpn.rxRate),
                     detail: "共 \(formatBytes(vpn.snapshot?.rxBytes ?? 0))",
                     tint: UsqueTheme.inbound(scheme))
            StatCard(icon: "arrow.up.circle.fill",
                     title: "上行",
                     value: formatRate(vpn.txRate),
                     detail: "共 \(formatBytes(vpn.snapshot?.txBytes ?? 0))",
                     tint: UsqueTheme.outbound(scheme))
            StatCard(icon: "clock.fill",
                     title: "连接时长",
                     value: formatDuration(vpn.snapshot?.uptimeSeconds ?? 0),
                     detail: "本次会话",
                     tint: UsqueTheme.brand(scheme))
            StatCard(icon: "waveform.path.ecg",
                     title: "丢包 / 切网",
                     value: "\(vpn.snapshot?.droppedPackets ?? 0) / \(vpn.snapshot?.networkChanges ?? 0)",
                     detail: "隧道健康",
                     tint: UsqueTheme.caution(scheme))
        }
    }

    private var accountSummary: some View {
        Card {
            HStack(spacing: 12) {
                Image(systemName: accountIcon)
                    .font(.title3)
                    .foregroundStyle(UsqueTheme.brand(scheme))
                    .frame(width: 40, height: 40)
                    .background(UsqueTheme.brandSoft(scheme), in: Circle())
                VStack(alignment: .leading, spacing: 2) {
                    Text(vpn.accountInfo?.typeText
                         ?? (vpn.hasConfig ? "已保存账号" : "尚未注册"))
                        .font(.subheadline.weight(.semibold))
                    Text(vpn.accountInfo.map { "\($0.ipv4) · \($0.ipv6)" }
                         ?? "连接时自动注册免费账号")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                Spacer()
            }
        }
    }

    @ViewBuilder
    private var banners: some View {
        if let error = vpn.lastError {
            Banner(icon: "exclamationmark.triangle.fill",
                   text: error,
                   tint: UsqueTheme.danger(scheme))
        }
        if let info = vpn.infoMessage {
            Banner(icon: "checkmark.circle.fill",
                   text: info,
                   tint: UsqueTheme.success(scheme))
        }
    }
}

/// The connection bezel, after the upstream GUI's ring: unlit when idle,
/// a travelling arc while connecting, a closed success ring with a soft
/// breathing glow while connected. Tapping it toggles the tunnel.
private struct ConnectionRing: View {
    @ObservedObject var vpn: VPNManager
    @Environment(\.colorScheme) private var scheme
    @State private var spinning = false
    @State private var breathing = false

    private var ringColor: Color {
        switch vpn.status {
        case .connected: return UsqueTheme.success(scheme)
        case .connecting, .reasserting: return UsqueTheme.brand(scheme)
        case .disconnecting: return UsqueTheme.caution(scheme)
        default: return UsqueTheme.ringTrack(scheme)
        }
    }

    private var isScanning: Bool {
        vpn.status == .connecting || vpn.status == .reasserting
            || vpn.status == .disconnecting
    }

    var body: some View {
        Button {
            Task { await vpn.toggle() }
        } label: {
            ZStack {
                // Breathing glow behind the bezel while connected.
                Circle()
                    .fill(ringColor.opacity(vpn.status == .connected ? 0.14 : 0))
                    .scaleEffect(breathing ? 1.06 : 0.98)
                    .blur(radius: 18)

                Circle()
                    .stroke(UsqueTheme.ringTrack(scheme), lineWidth: 14)

                if vpn.status == .connected {
                    Circle()
                        .stroke(ringColor,
                                style: StrokeStyle(lineWidth: 14, lineCap: .round))
                        .shadow(color: ringColor.opacity(0.45), radius: 10)
                } else if isScanning {
                    Circle()
                        .trim(from: 0, to: 0.28)
                        .stroke(ringColor,
                                style: StrokeStyle(lineWidth: 14, lineCap: .round))
                        .rotationEffect(.degrees(spinning ? 360 : 0))
                }

                VStack(spacing: 8) {
                    Image(systemName: vpn.status == .connected
                          ? "shield.fill" : "power")
                        .font(.system(size: 52, weight: .medium))
                        .foregroundStyle(vpn.status == .connected
                                         ? UsqueTheme.success(scheme)
                                         : (isScanning
                                            ? UsqueTheme.brand(scheme)
                                            : Color.secondary))
                        .symbolEffect(.pulse, isActive: isScanning)
                    Text(centerCaption)
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                        .tracking(1)
                }
            }
            .frame(width: 232, height: 232)
            .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .disabled(vpn.isBusy)
        .accessibilityLabel(vpn.isConnectedOrConnecting ? "断开连接" : "连接")
        .animation(.easeInOut(duration: 0.35), value: vpn.status)
        .onAppear { updateAnimations() }
        .onChange(of: vpn.status) { updateAnimations() }
    }

    private var centerCaption: String {
        switch vpn.status {
        case .connected: return "WARP 已保护"
        case .connecting: return "连接中"
        case .reasserting: return "恢复中"
        case .disconnecting: return "断开中"
        default: return "点按连接"
        }
    }

    private func updateAnimations() {
        if isScanning {
            spinning = false
            withAnimation(.linear(duration: 1.1).repeatForever(autoreverses: false)) {
                spinning = true
            }
        } else {
            withAnimation(.easeOut(duration: 0.3)) { spinning = false }
        }
        if vpn.status == .connected {
            breathing = false
            withAnimation(.easeInOut(duration: 2.2).repeatForever(autoreverses: true)) {
                breathing = true
            }
        } else {
            withAnimation(.easeOut(duration: 0.4)) { breathing = false }
        }
    }
}

private struct StatCard: View {
    let icon: String
    let title: String
    let value: String
    let detail: String
    let tint: Color

    var body: some View {
        Card {
            VStack(alignment: .leading, spacing: 6) {
                Label(title, systemImage: icon)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(tint)
                Text(value)
                    .font(.title3.weight(.bold).monospacedDigit())
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                Text(detail)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
        }
    }
}

private struct Banner: View {
    @Environment(\.colorScheme) private var scheme
    let icon: String
    let text: String
    let tint: Color

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            Image(systemName: icon)
                .foregroundStyle(tint)
            Text(text)
                .font(.subheadline)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(14)
        .background(tint.opacity(scheme == .dark ? 0.16 : 0.10),
                    in: RoundedRectangle(cornerRadius: UsqueTheme.controlRadius))
    }
}

// MARK: - Account

private struct AccountView: View {
    @ObservedObject var vpn: VPNManager
    @Environment(\.colorScheme) private var scheme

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
    // Chain-proxy draft, seeded from chain.json (same file VPNManager
    // loads into `chainSettings`); edits only persist on 保存.
    @State private var chainDraft = ChainSettingsStore.load()
    @State private var vpngateServers: [VpnGateServer] = []
    @State private var vpngateLoading = false
    @State private var vpngateError: String?
    @State private var vpngateCountryFilter = "全部"
    @State private var chainPortText = String(ChainSettingsStore.load().port)

    private enum Field: Hashable {
        case license, team, callback
        case chainHost, chainPort, chainUsername, chainPassword
    }
    @FocusState private var focusedField: Field?

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 24) {
                    accountCard
                    warpPlusCard
                    zeroTrustCard
                    chainProxyCard
                    importExportCard
                    if let error = vpn.lastError {
                        Banner(icon: "exclamationmark.triangle.fill",
                               text: error,
                               tint: UsqueTheme.danger(scheme))
                    }
                    if let info = vpn.infoMessage {
                        Banner(icon: "checkmark.circle.fill",
                               text: info,
                               tint: UsqueTheme.success(scheme))
                    }
                    Text("Usque 是非官方 WARP 客户端，与 Cloudflare 无关。")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .center)
                }
                .padding(.horizontal, 20)
                .padding(.vertical, 16)
                // Extra room so the last card can scroll clear of the
                // keyboard instead of hiding behind it.
                .padding(.bottom, 48)
            }
            // Dragging the list dismisses the keyboard; tapping blank
            // space does too. The keyboard toolbar below always offers
            // an explicit Done button, since the keyboard covers the
            // tab bar while typing.
            .scrollDismissesKeyboard(.interactively)
            .simultaneousGesture(
                TapGesture().onEnded { focusedField = nil }
            )
            .toolbar {
                ToolbarItemGroup(placement: .keyboard) {
                    Spacer()
                    Button("完成") { focusedField = nil }
                        .font(.body.weight(.semibold))
                }
            }
            .background(UsqueTheme.canvas(scheme))
            .navigationTitle("账号")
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

    // MARK: Cards

    private var accountCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionHeading(icon: "person.crop.circle.fill", title: "当前账号")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    if let info = vpn.accountInfo {
                        HStack {
                            Text(info.typeText)
                                .font(.headline)
                            Spacer()
                            if info.licensePresent {
                                Chip(icon: "bolt.fill", text: "WARP+")
                            }
                        }
                        Divider()
                        InfoRow(label: "IPv4", value: info.ipv4)
                        InfoRow(label: "IPv6", value: info.ipv6)
                        if let endpointV4 = info.endpointV4 {
                            InfoRow(label: "Endpoint",
                                    value: "\(endpointV4)\(info.endpointPort.map { ":\($0)" } ?? "")")
                        }
                    } else {
                        Text("暂无账号，连接时会自动注册免费账号。")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                    }
                    Divider()
                    actionButton("刷新账号状态（联网查询）", icon: "arrow.clockwise") {
                        Task { await vpn.refreshAccountStatus() }
                    }
                    .disabled(vpn.isBusy || !vpn.hasConfig)
                    actionButton(vpn.hasConfig ? "重新注册免费账号" : "注册免费账号",
                                 icon: "person.badge.plus") {
                        if vpn.hasConfig {
                            confirmRegisterFree = true
                        } else {
                            Task { await vpn.registerFreeAccount() }
                        }
                    }
                    .disabled(vpn.isBusy)
                    if vpn.hasConfig {
                        Button(role: .destructive) {
                            confirmDelete = true
                        } label: {
                            Label("删除账号配置", systemImage: "trash")
                                .font(.subheadline.weight(.medium))
                        }
                        .disabled(vpn.isBusy)
                    }
                }
            }
        }
    }

    private var warpPlusCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionHeading(icon: "bolt.circle.fill", title: "WARP+ License")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    TextField("xxxxxxxx-xxxxxxxx-xxxxxxxx", text: $license)
                        .focused($focusedField, equals: .license)
                        .submitLabel(.done)
                        .onSubmit { focusedField = nil }
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .font(.system(.body, design: .monospaced))
                        .padding(12)
                        .background(UsqueTheme.canvas(scheme),
                                    in: RoundedRectangle(cornerRadius: UsqueTheme.controlRadius))
                    HStack(spacing: 12) {
                        Button("绑定到当前账号") {
                            focusedField = nil
                            Task { await vpn.bindLicense(license) }
                        }
                        .buttonStyle(.borderedProminent)
                        .tint(UsqueTheme.brand(scheme))
                        .disabled(vpn.isBusy || license.isEmpty || !vpn.hasConfig)
                        Button("注册新账号") {
                            focusedField = nil
                            Task { await vpn.registerWithLicense(license) }
                        }
                        .buttonStyle(.bordered)
                        .tint(UsqueTheme.brand(scheme))
                        .disabled(vpn.isBusy || license.isEmpty)
                    }
                    if vpn.accountInfo?.licensePresent == true {
                        Button(role: .destructive) {
                            Task { await vpn.unbindLicense() }
                        } label: {
                            Label("解绑 license", systemImage: "bolt.slash")
                                .font(.subheadline.weight(.medium))
                        }
                        .disabled(vpn.isBusy)
                    }
                    Text("在官方 WARP App 的设置里能看到 license。绑定会把当前账号升级为 WARP+。")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
        }
    }

    private var zeroTrustCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionHeading(icon: "building.2.fill", title: "Zero Trust")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    TextField("团队名（如 my-team）", text: $team)
                        .focused($focusedField, equals: .team)
                        .submitLabel(.done)
                        .onSubmit { focusedField = nil }
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .padding(12)
                        .background(UsqueTheme.canvas(scheme),
                                    in: RoundedRectangle(cornerRadius: UsqueTheme.controlRadius))
                    Button {
                        focusedField = nil
                        Task { loginURL = await vpn.zeroTrustLoginURL(team: team) }
                    } label: {
                        Label("打开组织登录页", systemImage: "safari")
                            .font(.subheadline.weight(.semibold))
                    }
                    .buttonStyle(.bordered)
                    .tint(UsqueTheme.brand(scheme))
                    .disabled(vpn.isBusy || team.isEmpty)
                    TextField("粘贴回调链接 com.cloudflare.warp://…",
                              text: $callbackURI, axis: .vertical)
                        .focused($focusedField, equals: .callback)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .lineLimit(2...4)
                        .font(.system(.subheadline, design: .monospaced))
                        .padding(12)
                        .background(UsqueTheme.canvas(scheme),
                                    in: RoundedRectangle(cornerRadius: UsqueTheme.controlRadius))
                    Button("完成 Zero Trust 登录") {
                        focusedField = nil
                        Task { await vpn.registerZeroTrust(team: team, callbackURI: callbackURI) }
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(UsqueTheme.brand(scheme))
                    .disabled(vpn.isBusy || team.isEmpty || callbackURI.isEmpty)
                    Text("完成组织登录后，把跳转的 com.cloudflare.warp:// 回调链接粘贴回来。回调链接只能用一次且会过期。")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
        }
    }

    // MARK: Chain proxy

    private var chainPortValue: Int? {
        Int(chainPortText.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    /// Draft as it would be saved (port parsed, host/username trimmed).
    private var chainDraftForSave: ChainSettings {
        var settings = chainDraft
        settings.port = chainPortValue ?? chainDraft.port
        return settings.normalized
    }

    private var isChainDirty: Bool {
        chainDraftForSave != vpn.chainSettings
    }

    private var chainValidationMessage: String? {
        guard chainDraft.enabled else { return nil }
        if chainDraft.type == .vpngate {
            return chainDraft.vpngateConfig.isEmpty ? "请先刷新列表并选择一个 VPNGate 服务器" : nil
        }
        if chainDraft.host.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return "启用链式代理时必须填写主机"
        }
        guard let port = chainPortValue, (1...65535).contains(port) else {
            return "端口需为 1–65535 的数字"
        }
        return nil
    }


    private var vpngateCountries: [String] {
        ["全部"] + Array(Set(vpngateServers.map(\.countryCode))).sorted()
    }

    private var vpngateFilteredServers: [VpnGateServer] {
        vpngateCountryFilter == "全部"
            ? vpngateServers
            : vpngateServers.filter { $0.countryCode == vpngateCountryFilter }
    }

    @ViewBuilder
    private var vpngateSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            if !chainDraft.vpngateName.isEmpty {
                Label("已选：\(chainDraft.vpngateName)", systemImage: "checkmark.circle.fill")
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(UsqueTheme.success(scheme))
            }
            HStack(spacing: 12) {
                Button {
                    Task { await loadVpnGateServers() }
                } label: {
                    if vpngateLoading {
                        ProgressView()
                    } else {
                        Label("刷新服务器列表", systemImage: "arrow.clockwise")
                    }
                }
                .buttonStyle(.bordered)
                .disabled(vpngateLoading)
                if !vpngateServers.isEmpty {
                    Picker("国家", selection: $vpngateCountryFilter) {
                        ForEach(vpngateCountries, id: \.self) { Text($0).tag($0) }
                    }
                    .pickerStyle(.menu)
                }
            }
            if let vpngateError {
                Text(vpngateError)
                    .font(.caption)
                    .foregroundStyle(UsqueTheme.danger(scheme))
            }
            ForEach(vpngateFilteredServers.prefix(20)) { server in
                Button {
                    Task { await selectVpnGateServer(server) }
                } label: {
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(server.label)
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(.primary)
                            Text(server.detailText)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                        if chainDraft.vpngateName == server.label {
                            Image(systemName: "checkmark.circle.fill")
                                .foregroundStyle(UsqueTheme.success(scheme))
                        }
                    }
                    .padding(10)
                    .background(UsqueTheme.canvas(scheme),
                                in: RoundedRectangle(cornerRadius: UsqueTheme.controlRadius))
                }
                .buttonStyle(.plain)
                .disabled(vpngateLoading)
            }
            Text("流量先经 WARP，再经 VPNGate 服务器（OpenVPN）出口。列表在主 App 拉取，扩展只接收选定服务器的配置。")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    }

    private func loadVpnGateServers() async {
        vpngateLoading = true
        vpngateError = nil
        defer { vpngateLoading = false }
        do {
            vpngateServers = try await VpnGateClient.fetchServers()
            if vpngateServers.isEmpty { vpngateError = "暂无可用服务器，稍后再试" }
        } catch {
            vpngateError = "列表下载失败：\(error.localizedDescription)"
        }
    }

    private func selectVpnGateServer(_ server: VpnGateServer) async {
        vpngateLoading = true
        vpngateError = nil
        defer { vpngateLoading = false }
        do {
            chainDraft.vpngateConfig = try await VpnGateClient.fetchConfig(for: server)
            chainDraft.vpngateName = server.label
        } catch {
            vpngateError = "配置下载失败：\(error.localizedDescription)"
        }
    }

    private var chainProxyCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionHeading(icon: "link.circle.fill", title: "链式代理")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    Group {
                        Toggle("启用链式代理", isOn: $chainDraft.enabled)
                            .tint(UsqueTheme.brand(scheme))
                        VStack(alignment: .leading, spacing: 6) {
                            Text("代理类型")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(.secondary)
                            Picker("代理类型", selection: $chainDraft.type) {
                                ForEach(ChainSettings.ProxyType.allCases, id: \.self) { type in
                                    Text(type.displayName).tag(type)
                                }
                            }
                            .pickerStyle(.segmented)
                        }
                        if chainDraft.type == .vpngate {
                            vpngateSection
                        } else {
                        TextField("代理主机（IP 或域名）", text: $chainDraft.host)
                            .focused($focusedField, equals: .chainHost)
                            .submitLabel(.next)
                            .onSubmit { focusedField = .chainPort }
                            .keyboardType(.URL)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .font(.system(.body, design: .monospaced))
                            .padding(12)
                            .background(UsqueTheme.canvas(scheme),
                                        in: RoundedRectangle(cornerRadius: UsqueTheme.controlRadius))
                        TextField("端口（如 1080）", text: $chainPortText)
                            .focused($focusedField, equals: .chainPort)
                            .keyboardType(.numberPad)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .font(.system(.body, design: .monospaced))
                            .padding(12)
                            .background(UsqueTheme.canvas(scheme),
                                        in: RoundedRectangle(cornerRadius: UsqueTheme.controlRadius))
                        TextField("用户名（可选）", text: $chainDraft.username)
                            .focused($focusedField, equals: .chainUsername)
                            .submitLabel(.next)
                            .onSubmit { focusedField = .chainPassword }
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .padding(12)
                            .background(UsqueTheme.canvas(scheme),
                                        in: RoundedRectangle(cornerRadius: UsqueTheme.controlRadius))
                        SecureField("密码（可选）", text: $chainDraft.password)
                            .focused($focusedField, equals: .chainPassword)
                            .submitLabel(.done)
                            .onSubmit { focusedField = nil }
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .padding(12)
                            .background(UsqueTheme.canvas(scheme),
                                        in: RoundedRectangle(cornerRadius: UsqueTheme.controlRadius))
                        }
                    }
                    // The running extension holds the envelope it was
                    // started with; editing mid-connection would only
                    // confuse, so the whole form locks while connected.
                    .disabled(vpn.isConnectedOrConnecting)
                    if let message = chainValidationMessage {
                        Text(message)
                            .font(.caption)
                            .foregroundStyle(UsqueTheme.danger(scheme))
                    }
                    HStack(spacing: 12) {
                        Button("保存链式代理设置") {
                            focusedField = nil
                            let settings = chainDraftForSave
                            vpn.saveChainSettings(settings)
                            if vpn.chainSettings == settings {
                                chainDraft = vpn.chainSettings
                                chainPortText = String(vpn.chainSettings.port)
                            }
                        }
                        .buttonStyle(.borderedProminent)
                        .tint(UsqueTheme.brand(scheme))
                        .disabled(vpn.isBusy || vpn.isConnectedOrConnecting
                                  || !isChainDirty || chainValidationMessage != nil)
                        if isChainDirty {
                            Text("有未保存的修改")
                                .font(.caption)
                                .foregroundStyle(UsqueTheme.caution(scheme))
                        }
                    }
                    Text("流量先经 WARP 隧道，再经此代理出口，目标站点看到的是代理的 IP。改设置后需断开重连生效。")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    if vpn.isConnectedOrConnecting {
                        Text("连接中不能修改，断开后可编辑。")
                            .font(.caption)
                            .foregroundStyle(UsqueTheme.caution(scheme))
                    }
                }
            }
        }
    }

    private var importExportCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            SectionHeading(icon: "arrow.up.arrow.down.circle.fill", title: "配置导入 / 导出")
            Card {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 12) {
                        Button {
                            importing = true
                        } label: {
                            Label("导入 config.json", systemImage: "square.and.arrow.down")
                                .font(.subheadline.weight(.semibold))
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 4)
                        }
                        .buttonStyle(.bordered)
                        .tint(UsqueTheme.brand(scheme))
                        .disabled(vpn.isBusy)
                        Button {
                            confirmExport = true
                        } label: {
                            Label("导出 config.json", systemImage: "square.and.arrow.up")
                                .font(.subheadline.weight(.semibold))
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 4)
                        }
                        .buttonStyle(.bordered)
                        .tint(UsqueTheme.brand(scheme))
                        .disabled(vpn.isBusy || !vpn.hasConfig)
                    }
                    Text("与上游 usque 的 config.json 互通。Zero Trust 的普通文件若没带团队信息，先在上面填好团队名再导入。")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
        }
    }

    private func actionButton(_ title: String, icon: String,
                              action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label(title, systemImage: icon)
                .font(.subheadline.weight(.medium))
                .foregroundStyle(UsqueTheme.brand(scheme))
        }
    }

    // MARK: - Import

    private func handleImport(_ result: Result<URL, Error>) {
        switch result {
        case .failure:
            // User cancellation also lands here; keep it quiet.
            break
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
}

private struct InfoRow: View {
    let label: String
    let value: String

    var body: some View {
        HStack(alignment: .firstTextBaseline) {
            Text(label)
                .font(.subheadline)
                .foregroundStyle(.secondary)
            Spacer()
            Text(value)
                .font(.system(.subheadline, design: .monospaced))
                .multilineTextAlignment(.trailing)
                .textSelection(.enabled)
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
