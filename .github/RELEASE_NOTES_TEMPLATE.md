<!--
Before tagging, compare with the previous stable release and update the summary,
upgrade warning, both Highlights lists and the changelog base. Include only fixes
to previously shipped behavior. See docs/RELEASE.md for the review checklist.
-->

## Usque {{release_tag}}

Choose where WARP traffic exits, switch to a Proton VPN server by city, or let VPN Gate find a working server in your preferred country. All three options are now on Home. This release also adds per-app routing on Windows and improves connection recovery when you change networks.

> [**Before you upgrade**](https://github.com/{{repository}}/blob/{{release_tag}}/docs/INSTALLATION.md#configuration-compatibility-when-upgrading)<br>
> Back up your installation, user data and platform-protected credentials. On first launch, Usque migrates your settings to schema 31. **v0.4.0 and earlier cannot read the new format.** A `config.json` export alone is insufficient for rollback.

## ✨ Highlights

### WARP exit regions

🌍 **Choose a WARP exit country** from Home, under **Proxy → WARP exit region**, or in a saved scene.<br>
🛫 **Stay on WARP after setup.** A temporary server helps establish the connection, then disconnects. Your WARP traffic goes straight to Cloudflare.<br>
🏁 **Smart selection** tries available IPv6 presets, Proton VPN servers and verified VPN Gate servers in parallel, with up to five attempts in two minutes.<br>
🗺️ **Search by country name or code** and jump back to any of your five most recent confirmed countries.<br>
🎯 **Pick a helper manually** from Proton VPN, VPN Gate or a compatible OpenVPN or WireGuard profile. You can see where the helper was located at setup.<br>
⏱️ **Follow each attempt on Home** with the target country, current attempt number and time remaining.<br>
🔎 **Country checks run after traffic starts.** Traffic may briefly exit elsewhere through WARP. Usque retries on a mismatch and stays connected if the check gets no answer.<br>
🌐 **New IPv6 presets** add the Netherlands, the United Kingdom and Malaysia.<br>
🙏 Special thanks to @FrgfA4ftfzTdfyyyr5f6tESD3 for sharing [warp-migration-engine-luajit](https://github.com/FrgfA4ftfzTdfyyyr5f6tESD3/warp-migration-engine-luajit) in [#228](https://github.com/{{repository}}/issues/228), which inspired WARP exit region selection.

### Home, Proton VPN and VPN Gate

🧭 **One exit picker on Home** lets you switch between default WARP, a WARP region and a chain proxy. Press **Ctrl+L** on desktop or **⌘L** on Mac.<br>
🔄 **Switch exits without reconfiguring them.** Usque remembers the endpoint and Proton server for recently used configurations. Switching while connected starts a reconnect right away.<br>
🏙️ **Browse Proton VPN servers by city** under the selected account. Home shows the connected server’s flag and city.<br>
🤝 **Proton VPN asks for your consent** before sign-in or guest registration begins.<br>
📍 **Choose a VPN Gate country** for a chain proxy and let Usque pick a server, prioritizing recent successful tunnel tests.<br>
🔁 **Automatic VPN Gate failover** tries another server in the same country if the current one drops and WARP stays connected. On Linux, this requires Kill Switch.<br>
📦 **Smaller VPN Gate downloads** reuse unchanged files and prefer Brotli compression, with gzip as a fallback.<br>
🛰️ **Home and Connection details now get the exit IP and country from Cloudflare** in one request per IP family. Usque no longer contacts ip.sb.

### Routing, accounts and advanced settings

🪟 **Windows per-app routing** lets you approve desktop programs for direct access during the current VPN session. Unlisted programs stay in the tunnel.<br>
📦 **Smaller rule downloads** — Usque can now download compressed routing and ad-blocking rules. If an update fails, your existing rules stay in place.<br>
🧩 **IPv4-only WARP** is now available in Advanced network settings. Dual stack remains the default, and direct rules and chain exits keep their own settings.<br>
🏢 **Experimental Zero Trust private routing** lets each account specify private network ranges and send DNS queries for selected domains to private resolvers.<br>
🔗 **Incoming WARP-to-WARP connections** can be enabled separately on each receiving device for the selected Zero Trust account. They’re off by default.<br>
🖥️ **Experimental Cloudflare Tunnel hosting** lets desktop users share a website or private network through their own Cloudflare account. Download the signed connector in Settings before the first start.<br>
🔐 **Optional hybrid-only TLS** requires MASQUE connections to negotiate X25519MLKEM768 and stops the connection if the peer only supports classical key exchange.<br>
🔑 **Experimental P-384 device keys** are available for new registrations and survive `config.json` import and export. P-256 remains the default and existing keys stay unchanged.

### Connection fixes and performance

🚦 **Connection errors now identify the failed step** when possible, so you can tell whether to check WARP or the selected proxy node.<br>
🛑 **Unreachable chain nodes no longer retry forever** when you start a connection. Usque reports the failure so you can choose another node.<br>
🛠️ **OpenVPN can reconnect after a server restart** and now responds to disconnect requests even during setup.<br>
📡 **SOCKS5 UDP sessions survive idle periods** so applications can resume sending packets without reopening the association.<br>
📤 **Fixed stalled direct uploads** when the tunnel was busy handling other traffic.<br>
⚡ **Improved chain proxy throughput** and reduced delays when uploads and downloads compete for tunnel capacity.<br>
🔌 **HTTP and SOCKS5 chain exits now use IPv4 in VPN mode** to avoid stalls on proxies that accept IPv6 connections but fail to forward them. Desktop IPv6 direct rules still apply.<br>
🕒 **Backup DNS servers now get time to respond** even when the first resolver on your network is slow.<br>
🧠 **Reduced memory use** by releasing closed TCP buffers sooner and cutting temporary allocations when loading settings and server lists.

### Interface and account fixes

🪪 **The account screen shows which account is actually connected** while a switch is pending, including during a reconnect on macOS.<br>
🔍 **Fixed incorrect desktop exit IPs** when a direct rule sent the location check outside the active session.<br>
🔢 **Proxy status shows the ports actually in use** while you edit new values and explains when two listeners conflict.<br>
💾 **Failed saves no longer change active preferences.** A reset also waits for cleanup confirmation before reporting success.<br>
🩺 **Diagnostics separate skipped checks from failures** and explain when connectivity is inferred from other results.<br>
🌏 **Revised wording across all 21 languages** and fixed the order of proxy addresses in right-to-left layouts.

### Windows

🛡️ **Fixed VPN startup failures** caused by conflicts with existing Windows Filtering Platform rules.<br>
🔒 **Active VPN protection survives background service restarts.** Usque also checks that Kill Switch rules are gone before confirming cleanup.<br>
🧱 **Explicit LAN blocks now take priority** over direct routes that could otherwise allow the same destination.<br>
🧹 **Fixed Wintun cleanup on disconnect** and misleading Kill Switch errors during recovery.<br>
📦 **The installer no longer depends on a separately installed Visual C++ runtime.**<br>
👤 **Uninstall now cleans up the requesting user’s data** even when another administrator approves the UAC prompt, and reports files still in use.

### macOS and Linux

🍎 **macOS setup now asks explicitly before authorizing the background service** and keeps the controls in place while you approve it.<br>
🚧 **macOS now waits for the background service to finish VPN setup** before forwarding packets or opening direct connections.<br>
💿 **The macOS disk image now opens with the app and Applications folder arranged for drag-and-drop installation.**<br>
🐧 **Added rpm-ostree support** for Linux systems such as Fedora Silverblue and Kinoite.<br>
🖼️ **Fixed Linux AppImage compatibility issues** with system graphics libraries and GLib/GIO desktop modules.<br>
🪟 **Linux restores the window’s previous size and position** and responds to tray activation on Wayland.<br>
🧰 **Linux DNS cleanup preserves changes made by other NetworkManager clients** while the VPN was running.

### Android and Android TV

📶 **Android tries to keep the same MASQUE HTTP/3 session** when switching between Wi-Fi and mobile data, reconnecting if the new path fails.<br>
🔋 **Reduced idle VPN polling on Android** and reused network quality readings to cut background work.<br>
📱 **Fixed Android foreground service startup errors** when a VPN command finished before the service had fully started.<br>
🎮 **Fixed Android TV remote navigation** so focus returns predictably between the sidebar and content, and Back closes nested screens first.

<details>
<summary>🇨🇳 中文版更新亮点（点击展开）</summary>

### WARP 出口地区

🌍 <strong>自选 WARP 出口国家或地区</strong>，可在首页快速切换，也可以在「代理 → WARP 出口地区」或场景中设置。<br>
🛫 <strong>辅助节点仅用于建连</strong>，连接迁回本机网络后，辅助节点就会断开，后续 WARP 流量由本机直连 Cloudflare。<br>
🏁 <strong>智能选区</strong>会并行尝试可用的 IPv6 预设、Proton VPN 节点和已验证的 VPN Gate 节点，每轮最多尝试 5 个候选，限时 2 分钟。<br>
🗺️ <strong>按国家名称或两位代码搜索</strong>，也可以从最近核验成功的 5 个国家或地区中快速选择。<br>
🎯 <strong>手动指定辅助节点</strong>，可选 Proton VPN、VPN Gate 或兼容的 OpenVPN、WireGuard 配置，并查看建连时辅助节点所在的地区。<br>
⏱️ <strong>首页实时显示选区进度</strong>，包括目标地区、当前尝试次数和剩余时间。<br>
🔎 <strong>先通流，再核验出口国家</strong>。核验期间，流量可能短暂从其他地区的 WARP 出口发出。若地区不符，Usque 会换节点重试，若查询无响应则保持连接。<br>
🌐 <strong>新增 3 个 IPv6 预设</strong>，覆盖荷兰、英国和马来西亚。<br>
🙏 特别感谢 @FrgfA4ftfzTdfyyyr5f6tESD3 在 [#228](https://github.com/{{repository}}/issues/228) 中分享参考项目 [warp-migration-engine-luajit](https://github.com/FrgfA4ftfzTdfyyyr5f6tESD3/warp-migration-engine-luajit)，为 WARP 出口地区选择功能提供了灵感。

### 首页、Proton VPN 与 VPN Gate

🧭 <strong>首页统一出口选择器</strong>，可切换默认 WARP、WARP 指定地区和链式代理。桌面端按 <strong>Ctrl+L</strong> 快速打开，Mac 使用 <strong>⌘L</strong>。<br>
🔄 <strong>切换出口时无需反复设置</strong>。Usque 会记住近期使用的各个配置对应的端点和 Proton 节点。连接期间切换出口会立即重连。<br>
🏙️ <strong>按城市浏览当前账号可用的 Proton VPN 节点</strong>，连接后首页会显示节点所在国家的旗帜和城市。<br>
🤝 <strong>Proton VPN 登录和游客注册前新增确认步骤</strong>，同意后才会发起请求。<br>
📍 <strong>VPN Gate 链式代理支持按国家选节点</strong>，优先尝试最近 24 小时内通过隧道测试的节点。<br>
🔁 <strong>VPN Gate 支持同一国家内自动换节点</strong>。当 WARP 仍在线而当前节点掉线时，Usque 会尝试该国的其他节点。Linux 需开启 Kill Switch。<br>
📦 <strong>减少 VPN Gate 列表下载量</strong>，刷新时复用未变化的文件，优先使用 Brotli 压缩，必要时回退到 gzip。<br>
🛰️ <strong>首页和连接详情改由 Cloudflare 提供出口 IP 和国家信息</strong>，IPv4 和 IPv6 各只需一次请求，不再访问 ip.sb。

### 分流、账号与高级设置

🪟 <strong>Windows 新增分应用直连</strong>，可为本次 VPN 连接批准指定桌面程序直连，未列出的程序继续走隧道。<br>
📦 <strong>减少规则下载量</strong>。分流和广告拦截规则现已支持压缩下载，更新失败时继续使用原有规则。<br>
🧩 <strong>高级网络设置新增 WARP 仅 IPv4 出口</strong>。默认仍为双栈，直连规则和链式出口继续使用各自的设置。<br>
🏢 <strong>实验性 Zero Trust 私网分流</strong>支持按账号指定私网网段，并将指定域名的查询交给私有 DNS 服务器。<br>
🔗 <strong>新增 WARP 到 WARP 的 Mesh 入站连接</strong>，默认关闭，需要在每台接收设备上为相应的 Zero Trust 账号单独开启。<br>
🖥️ <strong>桌面端新增实验性 Cloudflare Tunnel 共享</strong>，可通过自己的 Cloudflare 账号共享网站或私网。首次启动前，需在设置中下载签名连接器。<br>
🔐 <strong>MASQUE 可选强制混合密钥交换</strong>，开启后必须协商出 X25519MLKEM768。若对端仅支持传统密钥交换，连接将终止。<br>
🔑 <strong>新增实验性 P-384 设备密钥</strong>，注册时可选，导入和导出 `config.json` 时会保留原密钥。默认仍使用 P-256，升级不会替换已有密钥。

### 连接修复与性能优化

🚦 <strong>连接报错会尽量标明失败环节</strong>，方便判断应检查 WARP 连接还是代理节点。<br>
🛑 <strong>修复首次连接链式代理时节点不可达却一直重试的问题</strong>，现在会报告失败，方便改选节点。<br>
🛠️ <strong>修复 OpenVPN 服务端重启后无法恢复连接的问题</strong>，建连过程中也能响应断开请求。<br>
📡 <strong>修复 SOCKS5 UDP 会话空闲后失效的问题</strong>，应用恢复发送时可继续使用原会话。<br>
📤 <strong>修复隧道繁忙时直连上传可能卡住的问题</strong>。<br>
⚡ <strong>优化链式代理吞吐量</strong>，减少同时上传和下载时相互等待的时间。<br>
🔌 <strong>VPN 模式下的 HTTP 和 SOCKS5 链式出口改用 IPv4</strong>，避免代理接受 IPv6 连接却无法转发时卡住。桌面端 IPv6 直连规则仍然生效。<br>
🕒 <strong>修复本机网络首选 DNS 响应过慢、耗尽备用 DNS 查询时间的问题</strong>。<br>
🧠 <strong>减少内存占用</strong>，更及时地释放已关闭连接的 TCP 缓冲区，并减少加载设置和节点列表时的临时内存分配。

### 界面与账号修复

🪪 <strong>账号页会标明当前连接实际使用的账号</strong>，切换尚未完成时也能区分已选账号和在线账号，macOS 也支持切换后重连。<br>
🔍 <strong>修复桌面端出口查询命中直连规则时，误把本机公网 IP 显示为代理出口的问题</strong>。<br>
🔢 <strong>编辑代理端口时仍显示当前实际监听的端口</strong>，发生冲突时会说明原因。<br>
💾 <strong>修复偏好设置保存失败却已经生效的问题</strong>，重置操作也会在确认清理完成后才提示成功。<br>
🩺 <strong>诊断结果单独统计跳过的检查项</strong>，并说明哪些连通性判断来自其他检测结果。<br>
🌏 <strong>修订全部 21 种语言的界面用词</strong>，修复从右到左布局中代理地址显示顺序错误的问题。

### Windows

🛡️ <strong>修复 Windows 筛选平台已有规则冲突导致 VPN 无法启动的问题</strong>。<br>
🔒 <strong>修复后台服务重启影响现有 VPN 保护的问题</strong>，清理时也会核实 Kill Switch 规则已移除。<br>
🧱 <strong>修复直连路由可能覆盖局域网拒绝规则的问题</strong>，明确禁止的目标优先拦截。<br>
🧹 <strong>修复断开连接时 Wintun 清理不完整，以及恢复期间误报 Kill Switch 异常的问题</strong>。<br>
📦 <strong>安装程序不再依赖系统预先安装 Visual C++ 运行库</strong>。<br>
👤 <strong>修复使用其他管理员账号授权卸载时可能清理错用户数据的问题</strong>，卸载程序也会提示哪些文件仍被占用。

### macOS 与 Linux

🍎 <strong>macOS 首次设置会明确询问是否授权后台服务</strong>，等待授权期间操作按钮不再跳动。<br>
🚧 <strong>修复 macOS 后台服务尚未完成 VPN 设置就开始转发数据或发起直连的问题</strong>。<br>
💿 <strong>重新布局 macOS 安装镜像窗口</strong>，打开后可直接将应用拖入「应用程序」文件夹。<br>
🐧 <strong>新增对 rpm-ostree 系统的支持</strong>，包括 Fedora Silverblue 和 Kinoite。<br>
🖼️ <strong>修复 Linux AppImage 与系统图形库及 GLib/GIO 桌面模块的兼容问题</strong>。<br>
🪟 <strong>修复 Linux 窗口大小和位置无法恢复，以及 Wayland 下点击托盘无法唤起窗口的问题</strong>。<br>
🧰 <strong>修复 Linux 清理隧道 DNS 时覆盖其他程序在连接期间通过 NetworkManager 所做更改的问题</strong>。

### Android 与 Android TV

📶 <strong>Android 在 Wi-Fi 与移动数据间切换时会优先保留原有 MASQUE HTTP/3 会话</strong>，新路径不可用时再重新连接。<br>
🔋 <strong>减少 Android VPN 空闲时的轮询</strong>，复用网络质量检测结果，降低后台开销。<br>
📱 <strong>修复 Android VPN 指令过早结束时可能触发的前台服务启动错误</strong>。<br>
🎮 <strong>修复 Android TV 遥控器方向键焦点错位的问题</strong>，侧栏与内容区切换时能恢复焦点，返回键会优先退出子页面。

</details>

## 📥 Downloads

| Platform | Download |
| :---: | :---: |
| ![Windows](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/windows.svg?raw=true)<br>**Windows 10 2004+ (build 19041)** | [![EXE x64-v2](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/windows-x64-v2.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-windows-x64-v2.exe) [![EXE ARM64](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/windows-arm64.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-windows-arm64.exe) |
| ![Apple](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/apple.svg?raw=true)<br>**macOS 13+** | [![DMG Apple Silicon (arm64)](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/macos-arm64.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-macos-arm64.dmg) [![DMG Intel (x86_64)](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/macos-x86_64.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-macos-x86_64.dmg) |
| ![Linux](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/linux.svg?raw=true)<br>**Linux**<br><sub>Ubuntu 22.04+ · Debian 12+ · Fedora · systemd</sub> | [![AppImage amd64](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/linux-amd64-appimage.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-linux-amd64.AppImage) [![deb amd64](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/linux-amd64-deb.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-linux-amd64.deb) [![rpm amd64](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/linux-amd64-rpm.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-linux-amd64.rpm)<br>[![AppImage arm64](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/linux-arm64-appimage.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-linux-arm64.AppImage) [![deb arm64](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/linux-arm64-deb.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-linux-arm64.deb) [![rpm arm64](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/linux-arm64-rpm.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-linux-arm64.rpm) |
| ![Android](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/android.svg?raw=true)<br>**Android 8.0+ (API 26)**<br><sub>Android TV supported</sub> | [![APK ARMv8 (arm64-v8a)](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/android-arm64-v8a.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-android-arm64-v8a.apk) [![APK x64 (x86_64)](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/android-x86_64.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-android-x86_64.apk)<br>[![APK ARMv7 (armeabi-v7a)](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/android-armeabi-v7a.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-android-armeabi-v7a.apk) [![APK Universal](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/android-universal.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-android-universal.apk) |

> [!TIP]
> Download packages only from this release. Use the **EXE** on Windows. The MSI packages are for in-app updates, and the app downloads the `.utb` Tunnel connectors itself. On Android, choose **Universal** if you’re unsure which APK to use.

<details>
<summary>Connection behavior and privacy</summary>

- [**WARP regions**](https://github.com/{{repository}}/blob/{{release_tag}}/docs/WARP_EXIT_REGION.md) use MASQUE HTTP/3. Smart selection can contact several temporary servers, including volunteer servers. The actual exit country may differ from your selection. If all attempts fail, the connection stops.
- **VPN Gate chain proxies** carry your traffic for the entire session. The exit IP can change when Usque switches servers.
- [**Windows per-app routing**](https://github.com/{{repository}}/blob/{{release_tag}}/docs/DESKTOP_PER_APP.md) requires a dual-stack CONNECT-IP tunnel, tunnel DNS and Kill Switch. Saving the list alone changes no routes. Approved direct connections can expose your regular public IP even with Kill Switch on. Approval ends when you disconnect.
- [**Proton VPN**](https://github.com/{{repository}}/blob/{{release_tag}}/docs/PROTON_VPN.md) uses your current network for account setup.
- [**Account exports**](https://github.com/{{repository}}/blob/{{release_tag}}/docs/CONFIG_IMPORT_EXPORT.md) contain the private key and access token in plain text. Keep exported files private.
- **Android blocking** prevents excluded apps from going online when **Block connections without VPN** is enabled.
- **macOS** requires the background service for system-wide VPN (TUN) and system proxy. Install it during setup or in Settings. Local HTTP and SOCKS5 proxies work without it.

</details>

## 🔐 Verify before installing

Compare the file's SHA-256 with [SHA256SUMS](https://github.com/{{repository}}/releases/download/{{release_tag}}/SHA256SUMS) and check the signer below. Stop if anything differs. [Step-by-step guide](https://github.com/{{repository}}/blob/{{release_tag}}/docs/INSTALLATION.md#verify-before-installing)

| Signer | SHA-256 / key |
| --- | --- |
| Windows Authenticode | `{{windows_signer_sha256}}` |
| macOS self-signed certificate | `{{macos_signer_sha256}}` |
| Linux Ed25519 public key | `{{linux_ed25519_public_key}}` |
| Android release certificate | `{{android_signer_sha256}}` |

Mac DMGs carry the project signature and GitHub build provenance. Apple notarization is unavailable with this identity. [Verify the DMG](https://github.com/{{repository}}/blob/{{release_tag}}/docs/CODE_SIGNING.md#configure-and-verify-macos-release-signing)

Pre-1.0 packages are self-signed, so Windows may show an unknown-publisher warning. Linux packages are verified with the `.manifest.json` and `.sig` files ([Linux guide](https://github.com/{{repository}}/blob/{{release_tag}}/docs/LINUX_DESKTOP.md)). Also attached: [release manifest](https://github.com/{{repository}}/releases/download/{{release_tag}}/release-manifest.json) and per-package SPDX SBOMs.

## 💬 Feedback

[Report a bug](https://github.com/{{repository}}/issues/new?template=bug.yml) · [Request a feature](https://github.com/{{repository}}/issues/new?template=feature.yml) · [Report a security issue privately](https://github.com/{{repository}}/security/advisories/new)

Remove credentials, tokens and personal addresses from logs before sharing them.

[Full changelog](https://github.com/{{repository}}/compare/v0.4.0...{{release_tag}})

---

Cloudflare and WARP are trademarks and/or registered trademarks of Cloudflare, Inc. in the United States and other jurisdictions.
