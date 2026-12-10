<!--
Rewrite the summary, Highlights and Before upgrading for each release.
Keep it short: one line per item, English first, then Simplified Chinese.
Rendering is not approval.
-->

## Usque {{release_tag}} official release / Usque {{release_tag}} 正式版发布

Usque {{release_tag}} adds system-wide VPN on Mac, makes WARP accounts and endpoints easier to manage, and gives Android users more control over which apps use the VPN.

Usque {{release_tag}} 为 Mac 带来系统级 VPN，让 WARP 账号和端点更容易管理，也让 Android 用户能更灵活地选择哪些应用使用 VPN。

## Highlights / 更新亮点 ✨

- **System-wide VPN on macOS** — Install the background service during setup or in Settings to use system-wide VPN and system proxy.
  <br>**macOS 系统级 VPN** — 在首次引导或设置中安装后台服务，即可使用系统级 VPN 和系统代理。

- **WARP endpoint subscriptions** — Import an endpoint list, save favorites, check latency, and switch endpoints from Home.
  <br>**WARP 端点订阅** — 导入端点列表、收藏常用端点、查看延迟，并在首页快速切换。

- **Import and export WARP accounts** — Move personal WARP and experimental Zero Trust accounts between Usque and the `usque` command-line app using `config.json`.
  <br>**导入和导出 WARP 账号** — 用 `config.json` 在 Usque 和 `usque` 命令行工具之间迁移个人版 WARP 和实验性 Zero Trust 账号。

- **Per-app VPN and more routing rules** — On Android, choose which apps use or bypass the VPN. Add and search up to 4,096 custom routing rules per type.
  <br>**按应用选择 VPN，分流规则更多** — 在 Android 上选择哪些应用使用 VPN、哪些应用直连。每类自定义分流规则可添加至 4,096 条，并支持搜索。

- **More VPN Gate choices** — Connect to UDP servers and sort the list by connection-test results.
  <br>**更多 VPN Gate 节点选择** — 支持连接 UDP 节点，并可按连接测试结果排序。

- **Upload and everyday improvements** — Improved upload handling on Android and Linux, quicker disconnects on Android when a network lookup stalls, and fixes for Windows uninstall and the Linux system tray.
  <br>**上传与日常体验改进** — 优化 Android 和 Linux 的上传处理，减少 Android 在网络查询卡住时断开的等待，并修复 Windows 卸载和 Linux 托盘问题。

## Download / 下载 📥

| Platform / 平台 | Download / 下载 |
| :---: | :---: |
| ![Windows](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/windows.svg?raw=true)<br>**Windows 10 2004+ (build 19041)** | [![EXE x64-v2](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/windows-x64-v2.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-windows-x64-v2.exe) [![EXE ARM64](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/windows-arm64.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-windows-arm64.exe) |
| ![Apple](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/apple.svg?raw=true)<br>**macOS 13+** | [![DMG Apple Silicon (arm64)](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/macos-arm64.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-macos-arm64.dmg) [![DMG Intel (x86_64)](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/macos-x86_64.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-macos-x86_64.dmg) |
| ![Linux](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/linux.svg?raw=true)<br>**Linux**<br><sub>Ubuntu 22.04+ · Debian 12+ · Fedora · systemd</sub> | [![AppImage amd64](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/linux-amd64-appimage.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-linux-amd64.AppImage) [![deb amd64](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/linux-amd64-deb.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-linux-amd64.deb) [![rpm amd64](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/linux-amd64-rpm.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-linux-amd64.rpm)<br>[![AppImage arm64](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/linux-arm64-appimage.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-linux-arm64.AppImage) [![deb arm64](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/linux-arm64-deb.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-linux-arm64.deb) [![rpm arm64](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/linux-arm64-rpm.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-linux-arm64.rpm) |
| ![Android](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/android.svg?raw=true)<br>**Android 8.0+ (API 26)**<br><sub>Android TV supported / 支持 Android TV</sub> | [![APK ARMv8 (arm64-v8a)](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/android-arm64-v8a.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-android-arm64-v8a.apk) [![APK x64 (x86_64)](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/android-x86_64.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-android-x86_64.apk)<br>[![APK ARMv7 (armeabi-v7a)](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/android-armeabi-v7a.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-android-armeabi-v7a.apk) [![APK Universal](https://github.com/{{repository}}/blob/{{release_tag}}/docs/assets/release/android-universal.svg?raw=true)](https://github.com/{{repository}}/releases/download/{{release_tag}}/usque-{{release_tag}}-android-universal.apk) |

> [!TIP]
> Download packages only from this release. Not sure which APK? Use **Universal**. On Windows, install the EXE; the MSI files are only for in-app updates.
>
> 请仅从此 Release 下载。不确定选哪个 APK 时请用 **Universal**。Windows 请安装 EXE，MSI 文件仅供应用内更新。

Back up your settings before upgrading. Restore that backup if you return to v0.3.5.

升级前请先备份设置。如需返回 v0.3.5，请恢复这份备份。

macOS release DMGs now support system-wide VPN (TUN) and system proxy after installing the macOS background service in setup or Settings, alongside local HTTP/SOCKS5 proxies. The app uses a project signature and is not Apple-notarized, so macOS may ask you to allow it in System Settings.

macOS 正式 DMG 现已支持在引导页或设置中安装后台服务后启用系统级 VPN（TUN）和系统代理，同时保留本地 HTTP/SOCKS5 代理。应用使用项目签名，尚未经过 Apple 公证；首次打开时，macOS 可能要求你在系统设置中允许。

<details>
<summary>Usage and privacy / 使用与隐私</summary>

- **Returning to v0.3.5** — Restore your backup if you go back to v0.3.5. That version cannot open settings saved by {{release_tag}}. [Upgrade guide](https://github.com/{{repository}}/blob/{{release_tag}}/docs/INSTALLATION.md#configuration-compatibility-when-upgrading)
  <br>**返回 v0.3.5** — 如需返回 v0.3.5，请恢复备份。v0.3.5 无法直接读取 {{release_tag}} 保存的设置。[升级指南](https://github.com/{{repository}}/blob/{{release_tag}}/docs/INSTALLATION.md#configuration-compatibility-when-upgrading)

- **config.json export** — Exported `config.json` files store the account's private key and access token in plain text. Keep them private and import only files from trusted sources. [config.json guide](https://github.com/{{repository}}/blob/{{release_tag}}/docs/CONFIG_IMPORT_EXPORT.md)
  <br>**导出 config.json** — 导出的 `config.json` 以明文保存账号私钥与访问令牌，请妥善保管并仅导入可信来源的文件。[config.json 指南](https://github.com/{{repository}}/blob/{{release_tag}}/docs/CONFIG_IMPORT_EXPORT.md)

- **Scenes** — Open **Profiles** to create or use a scene and review its changes before switching. [Scenes guide](https://github.com/{{repository}}/blob/{{release_tag}}/docs/SCENARIOS.md)
  <br>**场景** — 打开“配置”创建或使用场景，切换前可查看变化。[场景指南](https://github.com/{{repository}}/blob/{{release_tag}}/docs/SCENARIOS.md)

- **Proton VPN** — Choose it in **Proxy → Chain proxy**. On macOS, import a Proton configuration if sign-in requires browser verification. [Proton VPN guide](https://github.com/{{repository}}/blob/{{release_tag}}/docs/PROTON_VPN.md)
  <br>**Proton VPN** — 在“代理 → 链式代理”中选择；在 macOS 上，如果登录需要网页验证，请导入 Proton 配置文件。[Proton VPN 指南](https://github.com/{{repository}}/blob/{{release_tag}}/docs/PROTON_VPN.md)

- **Server changes** — Choose a server while connected, then select **Apply and reconnect** to use it.
  <br>**更换节点** — 连接期间可选择节点，然后点击“应用并重新连接”以使用新节点。

- **Your network choices** — Proton account setup uses your current network; direct rules follow your saved settings. [Connection and privacy guide](https://github.com/{{repository}}/blob/{{release_tag}}/docs/CHAIN_PROXY.md)
  <br>**网络选择** — Proton 账号设置使用当前网络；直连规则遵循你保存的设置。[连接与隐私指南](https://github.com/{{repository}}/blob/{{release_tag}}/docs/CHAIN_PROXY.md)

- **Android blocking** — When **Block connections without VPN** is on, apps excluded from the VPN are blocked from going online.
  <br>**Android 断网保护** — 开启“屏蔽未使用 VPN 的所有连接”后，排除在 VPN 之外的应用将无法联网。

</details>

## Verify before installing / 安装前验证 🔐

Compare the file's SHA-256 with [SHA256SUMS](https://github.com/{{repository}}/releases/download/{{release_tag}}/SHA256SUMS) and check the signer below. Stop if anything differs. [Step-by-step guide](https://github.com/{{repository}}/blob/{{release_tag}}/docs/INSTALLATION.md#verify-before-installing)

请将文件 SHA-256 与 [SHA256SUMS](https://github.com/{{repository}}/releases/download/{{release_tag}}/SHA256SUMS) 比对并核对下方签名，任何不一致都请停止安装。[详细步骤](https://github.com/{{repository}}/blob/{{release_tag}}/docs/INSTALLATION.md#verify-before-installing)

| Signer / 签名 | SHA-256 / key |
| --- | --- |
| Windows Authenticode | `{{windows_signer_sha256}}` |
| macOS self-signed certificate / macOS 自签名证书 | `{{macos_signer_sha256}}` |
| Linux Ed25519 public key | `{{linux_ed25519_public_key}}` |
| Android release certificate | `{{android_signer_sha256}}` |

Mac DMGs carry the project signature and GitHub build provenance. Apple notarization is unavailable with this identity. / macOS DMG 使用项目自签名和 GitHub 构建来源证明，此证书无法取得 Apple 公证。[Verify the DMG / 验证 DMG](https://github.com/{{repository}}/blob/{{release_tag}}/docs/CODE_SIGNING.md#configure-and-verify-macos-release-signing)

Pre-1.0 packages are self-signed, so Windows may show an unknown-publisher warning. Linux packages are verified with the `.manifest.json` and `.sig` files ([Linux guide](https://github.com/{{repository}}/blob/{{release_tag}}/docs/LINUX_DESKTOP.md)). Also attached: [release manifest](https://github.com/{{repository}}/releases/download/{{release_tag}}/release-manifest.json) and per-package SPDX SBOMs.

1.0 之前的安装包为自签名，Windows 可能提示“未知发布者”。Linux 安装包通过 `.manifest.json` 和 `.sig` 校验（[Linux 指南](https://github.com/{{repository}}/blob/{{release_tag}}/docs/LINUX_DESKTOP.md)）。另附[发布清单](https://github.com/{{repository}}/releases/download/{{release_tag}}/release-manifest.json)及逐包 SPDX SBOM。

## Feedback / 问题反馈 💬

[Bug report / 错误反馈](https://github.com/{{repository}}/issues/new?template=bug.yml) · [Feature request / 功能建议](https://github.com/{{repository}}/issues/new?template=feature.yml) · [Security issue (private) / 安全问题（私密）](https://github.com/{{repository}}/security/advisories/new)

Remove credentials, tokens and personal addresses from logs before sharing. / 分享日志前请删除凭据、令牌和个人地址。

---

Cloudflare and WARP are trademarks and/or registered trademarks of Cloudflare, Inc. in the United States and other jurisdictions. / Cloudflare 和 WARP 是 Cloudflare, Inc. 在美国及其他司法管辖区的商标和/或注册商标。
