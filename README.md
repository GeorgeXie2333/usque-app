<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/branding/usque-readme-banner-dark.png">
    <img src="assets/branding/usque-readme-banner.png" alt="Usque — Unofficial client compatible with Cloudflare® WARP® services" width="100%">
  </picture>
</p>

<p align="center">
  English
  ·
  <a href="README.zh-CN.md">简体中文</a>
  ·
  <a href="README.zh-Hant.md">繁體中文</a>
  ·
  <a href="README.ja.md">日本語</a>
  ·
  <a href="README.ko.md">한국어</a>
  ·
  <a href="README.ru.md">Русский</a>
  ·
  <a href="README.fa.md">فارسی</a>
  ·
  <a href="README.tr.md">Türkçe</a>
</p>

<p align="center">
  An unofficial client compatible with Cloudflare® WARP® services for Windows, macOS, Linux and Android / Android TV,<br>
  with a native Flutter interface and a Rust MASQUE engine.
</p>

<p align="center">
  <a href="https://github.com/GeorgeXie2333/usque-app/releases/latest"><img alt="Download the latest release" src="https://img.shields.io/github/v/release/GeorgeXie2333/usque-app?style=for-the-badge&label=Download&color=C2500C"></a>
</p>

<p align="center">
  <a href="https://github.com/GeorgeXie2333/usque-app/releases"><img alt="Total downloads" src="https://img.shields.io/github/downloads/GeorgeXie2333/usque-app/total?color=C2500C"></a>
  <img alt="Platforms: Windows, macOS, Linux, Android" src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-555555">
  <a href="LICENSE.md"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-C2500C.svg"></a>
</p>

<p align="center">
  <a href="https://trendshift.io/repositories/203867?utm_source=repository-badge&amp;utm_medium=badge&amp;utm_campaign=badge-repository-203867" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/repositories/203867" alt="GeorgeXie2333%2Fusque-app | Trendshift" width="250" height="55"/></a>
</p>

<p align="center">
  <sub>An independent project. Not affiliated with, sponsored by, or endorsed by Cloudflare, Inc.</sub>
</p>

<table>
  <tr>
    <td align="center" valign="top">
      <p><strong>Windows</strong></p>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-windows-home-dark.png">
        <img src="assets/screenshots/usque-windows-home.png" alt="Usque Home on Windows" width="720">
      </picture>
    </td>
    <td align="center" valign="top">
      <p><strong>Android</strong></p>
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-android-connect-dark.gif">
        <img src="assets/screenshots/usque-android-connect.gif" alt="Usque connecting on Android" width="280">
      </picture>
    </td>
  </tr>
</table>

<p align="center"><sub>English interface previews rendered from the current source with sample data.</sub></p>

## Overview

- **Performance** — a Rust MASQUE engine over HTTP/3 with automatic HTTP/2 fallback, batched UDP I/O and segmentation offload (Linux/Android GSO, Windows send offload), larger UDP send and receive buffers on Windows and Android, and selectable congestion control including BBRv2 and experimental BBRv3.
- **VPN and local proxies** — system VPN (TUN), SOCKS5 and HTTP proxy share one WARP connection and can run together.
- **[WARP exit region](docs/WARP_EXIT_REGION.md)** — Choose the country WARP exits in. Traffic stays on Cloudflare WARP: temporary servers (built-in IPv6, Proton VPN, VPN Gate or Firefox IP Protection) only set up the connection, then disconnect, so unlike a chain proxy no third party relays your traffic. Traffic starts once the connection is back on your network. Usque then checks the exit country and reconnects through another server if it differs. On **Home**, select the exit location to switch in a couple of taps, or use **Proxy** or a scene. You can also pick a temporary server manually and see its location at setup.
- **Chain proxy** — leave WARP through OpenVPN, WireGuard, Proton VPN, VPN Gate, HTTP or SOCKS5.
- **Routing and ad blocking** — DIRECT / REJECT / PROXY rules for domains and CIDRs, Ads rules and country-based direct routing.
- **Encrypted DNS** — DoH or DoT for the WARP exit and for direct-rule queries.
- **Network diagnostics** — latency, packet loss and 60-second trends, with deep checks only after confirmation.
- **Scenes** — save common network setups in **Profiles** and switch between them.
- **Endpoint subscriptions** — import HTTPS plain-text MASQUE endpoint lists matched by WARP account tier (**Free**, **WARP+**, **Zero Trust**), test real handshake latency, switch endpoints quickly in **Profiles** and **Home**, and bind subscriptions to scenes. See [Endpoint subscriptions](docs/ENDPOINT_SUBSCRIPTIONS.md).
- **Privacy** — a server-key check that cannot be skipped, system credential stores, redacted local diagnostics and no analytics.
- **Platform integration** — desktop tray and shortcuts (Windows, Linux, macOS), Android Quick Settings tile and TV navigation; 21 languages with light and dark themes.

## Screens

<table>
  <tr>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-scenes-dark.png">
        <img src="assets/screenshots/usque-gallery-scenes.png" alt="Scenes in Profiles" width="200">
      </picture>
      <br><strong>Scenes</strong>
      <br><sub>Switch saved network setups</sub>
    </td>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-chain-dark.png">
        <img src="assets/screenshots/usque-gallery-chain.png" alt="Chain proxy with a WireGuard exit" width="200">
      </picture>
      <br><strong>Chain proxy</strong>
      <br><sub>OpenVPN, WireGuard and proxy exits</sub>
    </td>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-routing-dark.png">
        <img src="assets/screenshots/usque-gallery-routing.png" alt="Bypass settings with routing rules" width="200">
      </picture>
      <br><strong>Bypass settings</strong>
      <br><sub>Direct, block or proxy by rule</sub>
    </td>
    <td align="center" valign="top" width="25%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/usque-gallery-quality-dark.png">
        <img src="assets/screenshots/usque-gallery-quality.png" alt="Network quality page" width="200">
      </picture>
      <br><strong>Network quality</strong>
      <br><sub>Latency, loss and throughput</sub>
    </td>
  </tr>
</table>

## How it works

Apps reach Usque through the VPN or proxies you turn on. Usque carries their traffic to WARP over MASQUE, where it leaves directly or through an optional chain exit. Explicit direct rules send matching traffic through your current network instead.

```mermaid
flowchart LR
  apps["Apps and system traffic"]
  usque(["Usque"])
  warp["WARP"]
  chain["Optional chain exit<br/>OpenVPN · WireGuard<br/>Proton VPN · VPN Gate<br/>HTTP · SOCKS5"]
  local["Current network"]
  net(("Internet"))

  apps -->|"VPN/TUN<br/>SOCKS5 · HTTP"| usque
  usque -->|"MASQUE<br/>HTTP/3 · HTTP/2"| warp
  warp --> net
  warp -.-> chain -.-> net
  usque -.->|"DIRECT rules"| local -.-> net

  classDef brand fill:#C2500C,stroke:#C2500C,color:#ffffff
  class usque brand
```

## Download

**v0.4.1** — Choose a WARP exit region, browse Proton VPN servers by city, or let VPN Gate choose a server in your preferred country. Windows adds per-app routing. Back up your data and credentials before upgrading. Older versions cannot read the new settings.

| Platform | Minimum system | Package |
| --- | --- | --- |
| Windows | Windows 10 2004, build 19041 | x64-v2 or ARM64 installer EXE |
| macOS | macOS 13 or later | DMGs for Apple Silicon (arm64) and Intel (x86_64) |
| Linux (since v0.3.3) | Ubuntu 22.04+, Debian 12+, supported Fedora; systemd | amd64 or arm64 AppImage, deb or rpm |
| Android / Android TV | Android 8.0, API 26 | arm64-v8a, x86_64 or armeabi-v7a APK, or the universal APK |

Windows x64 requires a CPU supporting **x86-64-v2**; ARM64 Windows uses the native ARM64 package. When the Android ABI is unknown, use the larger universal APK, which contains all three ABIs. Each release also includes two Windows MSI files reserved for in-app updates; install Windows manually with the EXE.

> [!IMPORTANT]
> **Download official packages only from [GitHub Releases](https://github.com/GeorgeXie2333/usque-app/releases).** Pull Request artifacts, local builds, and untagged binaries are not official.
>
> **Verify before installing.** Compare the package SHA-256 with `SHA256SUMS` and GitHub's asset digest, then verify the signer fingerprint published in the release notes. On Linux, also verify the Ed25519 manifest. Stop if any value differs.
>
> **Never bypass a warning.** Pre-1.0 Windows, macOS and Android packages use fixed, project-controlled self-signed certificates: Windows may show an unknown-publisher warning, macOS DMGs are not notarized by Apple, and Android packages are installed outside Google Play. Do not disable antivirus, Gatekeeper or the firewall, or import certificates from unofficial packages, to bypass a warning.

- **Upgrades migrate configuration one way.** v0.3.2 and v0.3.3 use configuration schema 26 (migrated from schema 24 in v0.3.1), v0.3.4 migrates to schema 27, v0.3.5 migrates to schema 28, and v0.3.6-beta.1 / v0.4.0 migrate through schema 29 to schema 30 (which v0.3.5 and older clients cannot read). Reinstalling an older package does not reverse a migration, so review [configuration compatibility](docs/INSTALLATION.md#configuration-compatibility-when-upgrading) and back up your settings before upgrading.
- **Linux:** the first AppImage VPN setup installs a background service with administrator authorization, and credentials require an unlocked Secret Service keyring. The [Linux desktop guide](docs/LINUX_DESKTOP.md) covers GNOME/KDE, X11/Wayland, recovery and the tested coverage.
- **Updates** require confirmation before downloading and use the platform installer; there is no unattended installation.
- [Installation and removal](docs/INSTALLATION.md) covers upgrades, uninstall, recovery and Android developer verification; [Code signing](docs/CODE_SIGNING.md) lists the official identities.

**[Usque for iOS](https://github.com/huangyebiaoke/usque-ios)** is a community port maintained independently by @huangyebiaoke. See that repository for build and signing instructions. You’ll need to sign the IPA yourself before installing it.

## Quick start

1. Install a [verified official package](docs/INSTALLATION.md#verify-before-installing) and open Usque.
2. Complete the first-run permissions and terms steps, then register a Consumer WARP® account, optionally with a WARP License Key, or import a `config.json` made by usque or another Usque app. If setup was interrupted, check the saved result before registering or importing again.
3. Open **Proxy**. Turn on **TUN** (or **VPN** on Android; on macOS, install the background service in setup or Settings first) under **Device traffic** as needed; turn on **SOCKS5 proxy** or **HTTP proxy** at the top of its section, then connect from **Home**.

Android setup requests only optional notifications. VPN authorization is requested when connecting with VPN output and may disconnect another VPN; proxy-only connections do not request it. These switches take effect immediately; listener address and port edits require **Apply changes**.

| Connection option | When to use it |
| --- | --- |
| VPN/TUN | Route system traffic through the tunnel on Windows, macOS (with background service), Linux and Android, with your bypass and Android per-app rules. |
| SOCKS5 | Give compatible applications a local TCP/UDP proxy; remote DNS is the default. |
| HTTP proxy | Give compatible applications a local HTTP proxy, including HTTPS through CONNECT. |
| System proxy (Windows/Linux; macOS with background service) | Point Windows, GNOME/KDE/Cinnamon/DDE or macOS (when the background service is installed) proxy settings at Usque's HTTP proxy; HTTP output must be enabled. |

VPN/TUN (on Windows, Linux, Android, and macOS once its background service is installed), SOCKS5 and HTTP are enabled by default; system proxy is off. Enabled outputs share one WARP connection and can run together. Turning off every output keeps the WARP connection open, but no app traffic uses it. Each account stores its own credentials; only one account connects at a time. Network settings are shared by all accounts.

## Features

### Performance and transport

- **Throughput:** the engine batches UDP sends and receives (`sendmmsg`/`recvmmsg`) on Android and Linux, uses UDP segmentation offload (`UDP_SEGMENT` on Linux/Android and `UDP_SEND_MSG_SIZE` on Windows), batches ready TUN/proxy uploads, requests larger [UDP send and receive buffers](docs/UDP_RECEIVE_BUFFER.md) on Windows and Android, and offers [selectable HTTP/3 congestion control](docs/congestion-control.md): Cubic by default, BBRv2, experimental BBRv3 and Reno.
- **Automatic transport:** HTTP/3 with HTTP/2 fallback. IPv4 and IPv6 connection attempts help find a reachable endpoint, and supported H3 network changes can migrate the connection. See [path behavior](docs/h3-path-infrastructure.md).
- **[Experimental L4 mode](docs/L4_PROXY.md)** (opt-in) proxies TCP over HTTP/3. Without an OpenVPN TCP chain, it does not forward ordinary UDP, so applications that need UDP may not work. Auto does not select L4.

### Scenes and accounts

- **[Local connection scenes](docs/SCENARIOS.md)** in **Profiles** save account binding, chain proxy, endpoints, endpoint IP preference and transport. Review changes before use and restore the latest switch; the TUN/VPN and proxy switches, routing and DNS stay global. Saving a scene does not change the running connection, and saved and applied states remain distinct. Accounts are under **Manage accounts → Accounts**.
- **config.json import and export:** move Consumer WARP® and experimental Zero Trust accounts to and from the same `config.json` that the upstream [usque](https://github.com/Diniboy1123/usque) command line reads and writes. Import adds an account or repairs a missing or invalid one without replacing working login information: Consumer imports save non-default file endpoints as an unselected scene bound to that account instead of overwriting shared endpoints, while Zero Trust imports apply the account's registered endpoints. Export asks for confirmation first and writes credentials as plain text. See [config.json import and export](docs/CONFIG_IMPORT_EXPORT.md).

### Chain proxy

- Open **Proxy → Chain proxy** to leave WARP through **OpenVPN**, **WireGuard**, [**WARP via WireGuard**](docs/WARP_WIREGUARD.md), [**Proton VPN**](docs/PROTON_VPN.md), **VPN Gate**, **HTTP** or **SOCKS5**. Import a VPN configuration or add a proxy server, then select and apply one. Off by default; see the [chain proxy guide](docs/CHAIN_PROXY.md).
- VPN, SOCKS5 and HTTP share the exit; explicit direct rules still apply.
- Native Proton VPN supports WireGuard UDP exits (account sign-in, TOTP 2FA, and guest setup with human verification on Windows, Linux and Android; macOS supports account sign-in without guest setup or the embedded verification browser). See the [Proton VPN guide](docs/PROTON_VPN.md).

### Routing, blocking and DNS

- Full-tunnel VPN, tunneled DNS, Kill Switch, LAN access and [DIRECT/REJECT/PROXY routing rules with Ads](docs/ROUTING.md). Custom domains and CIDRs support more-specific exceptions; conflicts are checked before saving.
- Open **Settings → Split routing** to [assign services and MRS rule sets](docs/GROUP_ROUTING.md) to separate WARP countries or chain proxies. **Group exits** on Home shows verification and backup status.
- In **My routing**, add a host or subnet, check overlaps and choose Fake-IP exceptions. The full list is suggested on first use. Approve the subscription to enable automatic updates. Upgrades keep your DNS choices.
- Custom routing-rule edits apply to new flows during a stable connection without reconnecting. Existing TCP/CONNECT streams and active UDP targets retain their paths; check the apply result for pending or failed changes.
- Ads rules are prepared automatically when enabled and applied, checked every seven days while the app runs, and take effect on new requests without reconnecting. **Rule details** provides status, source and manual updates.
- Optional country-based direct routing downloads the selected countries' GeoIP data and the global GeoSite catalog separately. Usque uses domain rules when the name is visible, otherwise IP rules; unknown destinations stay in the tunnel.
- Custom [WARP exit DNS](docs/WARP_DNS.md): open **Settings → Advanced network settings → WARP DNS**, choose Plain DNS, DoH or DoT, and select **Apply changes**. Changing DNS reconnects an established session; the final chain exit keeps its own DNS policy.

### Diagnostics

- Local [network diagnostics](docs/network-doctor.md) and a **Network Quality** page showing latency, packet-loss readings and availability, queues and 60-second trends. Standard checks read local state; Deep checks send test requests only after confirmation.

### Desktop and Android

- **Desktop (Windows, Linux, macOS):** Windows provides a tray with a status badge and TUN/system-proxy switches, background notifications (for reconnects lasting over 5 seconds, connection errors, and recovery after an announced interruption), single-instance activation, start on boot, close-to-tray, remembered window geometry, and shortcuts (**Ctrl+1–4** for pages, **Ctrl+S** to apply changes, **F5** to refresh VPN Gate or diagnostics; see [tray and keyboard controls](docs/INSTALLATION.md#tray-and-keyboard-controls)). Linux supports GNOME/KDE/Cinnamon/DDE integration and a systemd background service; macOS preserves window geometry and uses the native menu bar.
- **Android:** Quick Settings tile, launcher shortcuts, boot recovery and TV navigation.
- **Android per-app proxy** applies to the whole app, across accounts. Choose **All apps use the VPN**, **Proxy only selected apps** (newly installed apps must be selected) or **Bypass selected apps** (the selected apps connect directly without Usque's DNS, Ads or routing rules; all other apps, including new ones, use the VPN). Each mode keeps its own app list. With Android **Block connections without VPN**, apps outside the VPN are blocked instead of bypassing the tunnel.
- [Windows per-app proxy](docs/DESKTOP_PER_APP.md) lets you allow specific desktop programs to connect directly for the current VPN session. Unlisted programs stay in the tunnel. Direct access can expose your regular public IP even with Kill Switch on. A dual-stack CONNECT-IP tunnel, tunnel DNS, Kill Switch and active Windows route policies for both IP versions are required. Saving a list leaves routing unchanged.
- **Everywhere:** twenty-one languages, with light and dark themes.

## Privacy and security

- **Verified server.** Usque requires the WARP server's public key to match the registered key. There is no option to skip this check.
- **Protected credentials.** Credentials stay in Windows Credential Manager, macOS Keychain, the Linux Secret Service keyring or Android Keystore. Windows, Linux and macOS (when the optional background Agent is installed) use a separate Agent for privileged network operations; Android runs the VPN in a dedicated process.
- **Local proxies.** Proxies listen on loopback by default. SOCKS5 and HTTP support optional username/password authentication; without configured credentials they require no authentication. Proxy-only mode does not provide a system-wide VPN Kill Switch.
- **No analytics.** Diagnostics are generated locally and redacted. There is no usage analytics or automatic upload, and quality history stays in memory. Logs default to INFO and are limited to 7 days or 20 MiB. Do not post credentials or raw diagnostic bundles in public Issues; report vulnerabilities through [SECURITY.md](SECURITY.md).

### Limits

- Android's in-app Kill Switch cannot protect traffic after the VPN process dies. VPN Gate terminal failures also end the connection. To keep apps blocked after the VPN ends, enable both system **Always-on VPN** and **Block connections without VPN**. See [Android setup](docs/INSTALLATION.md#android-and-android-tv).
- Usque does not combine several paths for extra bandwidth. Some quality readings, including HTTP/2 packet loss and PMTU, are unavailable. Local diagnostics cannot detect traffic leaks.

### DNS privacy

- **Direct rules use your current network's DNS by default.** Country-based and custom-domain direct rules use **Current network DNS**: matching domain queries go to the DNS servers on your current network, outside the VPN. You can instead choose **DoH** with a full HTTPS URL or **DoT** with a server name and port. New drafts prefill Cloudflare; saved custom settings are preserved. That resolver receives the queries; connection failures do not switch them to plaintext DNS. See [configuration steps and examples](docs/encrypted-direct-dns.md).
- **Other remote VPN queries** use the WARP tunnel or the selected final chain exit. HTTP/SOCKS5 chain DNS defaults to verified Cloudflare® DoH through that proxy; custom or non-default inherited DNS retains TCP DNS. With these exits, application-selected UDP/53 queries use TCP to that resolver, with no physical DNS fallback. See the [chain DNS choices](docs/CHAIN_PROXY.md#http-and-socks5-exits--http-与-socks5-出口).
- **Apps that use their own encrypted DNS** hide domain names from Usque, so direct routing uses IP rules.
- Rule downloads also respect Android Lockdown and any remaining Windows Kill Switch while disconnected.

### Experimental and unsupported

[Zero Trust enrollment](docs/ZERO_TRUST_EXPERIMENTAL.md) is experimental. It uses
an organization identity for the MASQUE Internet tunnel and does not provide full
Cloudflare One™ Client compatibility. iOS, store distribution and a public CLI
are outside this release's scope.

In Advanced network settings, Zero Trust accounts can opt into private CIDRs and per-domain DNS for outbound access. Incoming WARP-to-WARP connections are off by default. Enable them separately on each receiving device for the selected Zero Trust account.

On desktop, Settings → [Cloudflare Tunnel](docs/CLOUDFLARE_TUNNEL.md) lets you share a private network or website. Before the first start, choose **Download signed connector** on that page. Sharing is off by default and stops when you quit.

### macOS

Official macOS packages (Apple Silicon `arm64` and Intel `x86_64` DMGs on macOS 13 and later) are published on [GitHub Releases](https://github.com/GeorgeXie2333/usque-app/releases) with project self-signing (not notarized by Apple).

- **System-wide TUN/VPN and system proxy (since v0.4.0):** install the macOS background service during first-run setup or in **Settings** to enable system-wide TUN/VPN (with PF protection and DNS/route recovery) and system proxy. Local HTTP and SOCKS5 proxies work out of the box without installing the background service.
- **Single Keychain approval:** accounts and shared secrets are sealed under one Keychain vault key, so app updates ask for approval once instead of per item.
- **Proton VPN:** account sign-in, authenticator codes and saved-account management are supported, while guest registration and the embedded verification browser are not included on macOS; import a Proton WireGuard configuration if browser verification is required.
- **Feature status:** see the [macOS feature matrix](docs/MACOS_WINDOWS_PARITY.md), [installation guide](docs/INSTALLATION.md#choose-a-package) and [macOS test checklist](docs/MACOS_QA_CHECKLIST.md) for platform details and live-test notes.

## Default network settings

| Setting | Default |
| --- | --- |
| Consumer endpoint selection | Automatic selection; existing configurations retain Custom |
| Saved custom endpoint IPv4 | `162.159.198.2` |
| Saved custom endpoint IPv6 | `2606:4700:103::2` |
| Port / SNI | `443` / `speed.cloudflare.com` |
| Transport | Auto: HTTP/3, then HTTP/2 |
| HTTP/3 congestion control | `cubic`; BBRv2, experimental BBRv3, and `reno` are selectable |
| MASQUE multiplexed connections | `1`; manually configurable from `1` to `8` for HTTP/2 and HTTP/3 / L4 |
| QUIC UDP socket buffers | [2 MiB target](docs/UDP_RECEIVE_BUFFER.md) for receive and send on Windows/Android for H3 and L4; actual capacity is OS-dependent |
| TUN MTU | `1280` |
| Fallback DNS | `1.1.1.1`, `2606:4700:4700::1111` |
| SOCKS5 | `127.0.0.1:1080`, `[::1]:1080` |
| HTTP proxy | `127.0.0.1:8080`, `[::1]:8080` |

<details>
<summary><strong>How proxy, endpoint and congestion-control changes apply</strong></summary>

<br>

Proxy address and port edits are drafts until applied. Proxy DNS uses the current exit by default: configure [WARP DNS](docs/WARP_DNS.md) in Advanced settings or the final DNS in the chain configuration. The Proxy page has no DNS settings; a proxy DNS choice saved by an older version keeps working.

Advanced settings reset loads defaults into the draft; it does not apply them immediately.

In **Advanced network settings → MASQUE multiplexed connections**, enter **1–8** (default **1**), then **Apply changes**. A changed count reconnects the session. Separate flows use different MASQUE connections; each flow stays on one connection. The setting applies to HTTP/2/HTTP/3 CONNECT-IP and L4 (HTTP/3 TCP CONNECT). See [connection behavior](docs/NETWORK_SETTINGS.md#parallel-masque-connections).

In Advanced network settings, Automatic selection races eligible account endpoints; Custom keeps manual addresses. Port and SNI remain editable. See [automatic endpoints](docs/NETWORK_SETTINGS.md#automatic-endpoints--自动选择端点).

Zero Trust endpoint addresses start with registered values. In Advanced network settings, choose **Edit Zero Trust endpoints**, read the red fullscreen warning and acknowledge the risks and your authorization before editing IPv4/IPv6; then **Apply changes**. Reset stages the registered addresses; signing in again restores them and removes custom addresses. Home keeps a risk notice visible while the selected account has custom Zero Trust addresses or a running ZT session still uses them; the notice cannot be dismissed.

Congestion-control changes are saved for the next manual connection or retry, not applied to the current session or its automatic reconnections. HTTP/2 uses system TCP. See [HTTP/3 congestion control](docs/congestion-control.md).

</details>

## Documentation and development

Start with the [Wiki](https://github.com/GeorgeXie2333/usque-app/wiki/Home) for setup and practical tutorials. Use the [documentation index](docs/README.md) for the complete reference; most technical documents are in English.

| Need | Read |
| --- | --- |
| Install, update, uninstall, or recover | [Installation](docs/INSTALLATION.md) |
| Native Proton guest/account setup | [Proton VPN guide and current limits](docs/PROTON_VPN.md) |
| Connect to Proton VPN through the WARP tunnel | [WireGuard over MASQUE tutorial](https://github.com/GeorgeXie2333/usque-app/wiki/Proton-VPN-over-MASQUE) |
| Understand local quality checks | [Network Doctor](docs/network-doctor.md) |
| Build and test changes safely | [Contributing](CONTRIBUTING.md) |
| Use Codex or Claude Code on this repository | [Usque App developer skills](plugins/usque-app/README.md) |
| Understand implementation and verification status | [Implementation](docs/IMPLEMENTATION.md) |
| Maintain an official release | [Release process](docs/RELEASE.md) |

Use the pinned toolchains and change-scoped checks in the contribution guide. Compile-only builds and deterministic tests are safe workstation checks; installing development packages or exercising VPN lifecycle requires the designated isolated environments.

## Upstream and license

Protocol behavior follows [Diniboy1123/usque](https://github.com/Diniboy1123/usque). This repository keeps a snapshot of that client in `oracle/go` for interoperability tests. The Flutter UI and Rust engine are new code. Upstream copyright stays in the license.

First-party source is [MIT](LICENSE.md). Third-party components keep their own licenses. The optional [chain proxy](docs/CHAIN_PROXY.md) embeds OpenVPN 3 Core under MPL-2.0 and Mbed TLS under Apache-2.0. Corresponding source, reviewed patches and license texts are included in `third_party`; the application exposes the notices from its VPN Gate page. WireGuard uses BoringTun 0.7.1 (BSD-3-Clause), and local SVG icons use flutter_svg 2.5.1 (MIT); their notices are in the app's license registry.

The independent Proton SRP implementation references Proton go-srp (MIT); its [copyright and full license](apps/usque_gui/assets/licenses/proton-srp.txt) are retained in source, test vectors and the app license registry.

## Star History

<p align="center">
  <a href="https://star-history.com/#GeorgeXie2333/usque-app&Date">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=GeorgeXie2333/usque-app&type=Date&theme=dark">
      <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=GeorgeXie2333/usque-app&type=Date">
      <img alt="Star History Chart" src="https://api.star-history.com/svg?repos=GeorgeXie2333/usque-app&type=Date">
    </picture>
  </a>
</p>

---

<sub>Usque is an independent project. It is not affiliated with, sponsored by, or endorsed by Cloudflare, Inc. Use of consumer WARP services remains subject to Cloudflare's terms and privacy policy. Cloudflare, WARP and Cloudflare One are trademarks and/or registered trademarks of Cloudflare, Inc. in the United States and other jurisdictions.</sub>
