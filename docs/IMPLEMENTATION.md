# Usque implementation progress

This checklist covers the source for Windows, macOS, Linux and Android / Android TV.
The current release target is `v0.4.0` (building on stable `v0.3.5` and
prerelease `v0.3.6-beta.1`). For published packages, consult the release
notes for the installed version.

- A checked implementation item means code or test infrastructure is in the
  tree. It does not certify that every test passed at the reader's commit or
  that a protected runner exercised it.
- An unchecked item means implementation or the stated validation is still
  outstanding. Missing isolated-environment evidence must remain explicit.
- Use the exact commit's CI results and candidate-bound reports for execution
  evidence. Historical test counts and baselines are not current results.

The [documentation index](README.md) separates current contracts from historical
records. [Reliability testing](RELIABILITY_TESTING.md) defines environments and
evidence requirements; [Release process](RELEASE.md) defines publication.

## Changes since v0.4.0

- [Split routing](GROUP_ROUTING.md) uses schema 33. The original schema 32
  plan keeps its service order and startup choices. Extensions add manually
  assigned targets, shared exit policies, typed DNS exceptions and linked
  subscription updates. The application checks the runtime revision separately
  from the stored configuration. See [recovery limits](GROUP_ROUTING.md#prepare-for-an-offline-recovery).

- [WARP exit region](WARP_EXIT_REGION.md) and [chain proxies](CHAIN_PROXY.md)
  are one choice of exit: a picker on Home switches between the default exit, a
  WARP country, saved configurations and VPN Gate countries.
- [VPN Gate](VPN_GATE.md#country-instead-of-a-server): connect to any working
  server in a country (schema 31), moving to the next server when one cannot
  connect or an established one drops.

## v0.4.0 changes since v0.3.5 (including v0.3.6-beta.1)

- [macOS TUN Agent](MACOS_TUN_AGENT.md): enable production system-wide TUN in
  release DMGs (`RELEASE_APPROVED = true` in both Engine and Agent) after
  installing the macOS background service, and seal macOS Keychain records under
  one vault key (`secure-vault-v1.sealed`) so app updates request a single
  approval instead of per-item prompts.
- [Endpoint subscriptions](ENDPOINT_SUBSCRIPTIONS.md): import HTTPS plain-text
  MASQUE endpoint lists per WARP tier, probe real handshake latency, switch
  endpoints in Profiles and Home, and bind subscriptions to scenes (schema 30).
- [Import and export config.json](CONFIG_IMPORT_EXPORT.md): full upstream
  `usque` `config.json` interoperability for Consumer WARP and experimental Zero
  Trust across Windows, macOS, Linux and Android; Consumer custom endpoints save
  as an unselected bound scene without overwriting shared endpoints.
- [Routing and Ads](ROUTING.md): raise custom routing limits to 4,096 rules per
  kind / 384 KiB total with suffix/prefix-length indexing and searchable lists
  (schema 29), and add Android per-app proxy modes (**All apps**, **Proxy only
  selected apps**, **Bypass selected apps**).
- [VPN Gate](VPN_GATE.md): add OpenVPN UDP node support (in CONNECT-IP mode) and
  rank servers by remote OpenVPN tunnel tests (`vpn_probe` / `local_vpn_probe`)
  with selectable sort orders (**Test result**, **Tested latency**, **Rating**,
  **Speed**).
- Uplink and transport throughput: UDP segmentation offload (`UDP_SEGMENT` on
  Linux/Android and `UDP_SEND_MSG_SIZE` on Windows), 2 MiB QUIC `SO_SNDBUF`
  alongside `SO_RCVBUF` on Windows and Android, batched TUN/proxy uploads across
  all platforms, unpaced Cubic/Reno wire-queue filling, and tiered DIRECT TCP
  socket buffers raising concurrent flow capacity.
- Platform, chain and diagnostics fixes include Windows recovery journal schema
  7 with [schemas 8 and 9 for additional resources](windows-lifecycle.md#restricted-device-recovery),
  uninstall/upgrade finishing unless WFP cleanup fails, mixed-DPI default window
  sizing; Linux overlay/hardlinked `/usr` and merged `/usr/sbin` (`nft`)
  support, Cinnamon/DDE system proxy, close-to-tray recovery after tray-host
  restart, root/sessionless startup error screen, and fixed Agent rejection
  reason logging; HTTP/SOCKS5 chain hostname passthrough with 4 s DoH budget;
  and proxy-only Network Doctor false-alarm fixes.

- [Windows per-app routing](DESKTOP_PER_APP.md) supports explicitly approved
  direct traffic for verified desktop executables on a compatible CONNECT-IP
  VPN. Each connection requires confirmation. Check the platform requirements
  and validation limits before use.

## v0.3.5 changes since v0.3.4

- macOS: Apple Silicon and Intel DMGs provide the desktop app and local proxy
  mode; production system-wide TUN remains disabled. See
  [macOS feature coverage](MACOS_WINDOWS_PARITY.md).
- [Network settings](NETWORK_SETTINGS.md#parallel-masque-connections): one to
  eight connections can distribute concurrent flows. Schema 28 defaults older
  configurations to one connection and cannot be read by v0.3.4.
- Profiles streamline scene switching; Windows recovery handles an already
  unavailable adapter idempotently.

## v0.3.4 changes since v0.3.3

These changes were introduced in v0.3.4 and are not present in the published
v0.3.3 packages. Candidate checks and publication are recorded separately;
see [v0.3.4 preparation](RELEASE.md#preparing-v034).

- [Profiles and scenes](SCENARIOS.md): local connection scenes save account
  binding, chain proxy, endpoints, IP policy and transport. Profiles leads with
  the selected-scene status card; account management moves to an Accounts
  subpage. Configuration schema advances from 26 to 27, which v0.3.3 and older
  cannot read; see [upgrade compatibility](INSTALLATION.md#configuration-compatibility-when-upgrading).
- [Routing](ROUTING.md): validated custom-rule revisions apply to new flows
  without reconnecting, while established paths keep their egress.
- Windows: the application uses the pinned engine with the
  [Flutter timer repair](FLUTTER_WINDOWS_TIMER.md); startup retries finish
  after device retirement.
- Android: **Hide from recent tasks**, passive UI reads that do not start the
  VPN service, bounded DIRECT gateway diagnostics and
  [Android TV text input](ANDROID_TV_INPUT_VALIDATION.md) that separates D-pad
  focus from editing.
- Linux: TUN ACK handling, resolved Link paths, IPv6 route counters in network
  fingerprints and the Debian `libgles2` dependency.
- First-run setup layout and hand-off into Home, shared status tones and the
  Proxy/Settings row grammar; see [GUI development](../apps/usque_gui/README.md).

## Released in v0.3.3

[v0.3.3](https://github.com/GeorgeXie2333/usque-app/releases/tag/v0.3.3) was
published on 2026-10-26 (UTC) from `1d44597d`; v0.3.3-beta.1 and beta.2 were
its prereleases. It uses configuration schema 26, Agent protocol 3,
Windows/Linux recovery journals 6/1 and recovery export 2. See the
[v0.3.3 readiness review](RELEASE_V0.3.3_READINESS.md).

- [Linux desktop](LINUX_DESKTOP.md): real Engine, privileged Linux Agent,
  nftables/DNS/proxy recovery journal, Secret Service credentials and Ed25519
  signed amd64/arm64 AppImage, deb and rpm packages.
- [Native Proton VPN](PROTON_VPN.md) as an optional experimental chain exit.
- [Upstream transport fixes](UPSTREAM_TRANSPORT_VALIDATION.md): ICMP saturation
  no longer stalls the netstack, and TCP buffers follow H3 capacity.
- Automatic endpoint pin rejections stay local to the rejected candidate; the
  pin refresh and single retry run only after the whole candidate round fails.
  See [Diagnostics and observability](diagnostics-observability.md).
- [Network settings](NETWORK_SETTINGS.md) recover unconfirmed saves and lost
  save acknowledgements through bounded durable-save receipts.
- [Android packaging](RELEASE.md#beta-packaging-changes) uses
  `base build * 1000 + ABI suffix` version codes for F-Droid updates.

## Released in v0.3.2

Since v0.3.1, source adds [Chrome 155 MASQUE TLS](TLS_FINGERPRINT.md),
[built-in IPv6 endpoint presets](NETWORK_SETTINGS.md) and
[live Ads maintenance](ROUTING.md#ads). Registration fallback/deadlines,
WARP bootstrap and stale DoT recovery, unavailable DIRECT address-family
handling, latest-stable update checks and country aggregate verification have
changed. Android defers VPN authorization until a connection requires it and
can reclaim the UI process after tracked preference writes without stopping
the separate VPN service. Primary pages and chain summaries share layouts.

v0.3.2 introduced configuration schema 26 and recovery journal 6, with Agent
protocol 3 and sanitized recovery export 2. New/missing fingerprint settings
and schema-24 migration use Chrome 155; explicit choices remain, and older
settings have no active preset.
Older engines/Agents reject the newer schemas. Keep the newer-Agent-first
upgrade bridge and see [upgrade compatibility](INSTALLATION.md#configuration-compatibility-when-upgrading).

[v0.3.2](https://github.com/GeorgeXie2333/usque-app/releases/tag/v0.3.2) was
published on 2026-10-17 from `02685ee3`. [Release preparation](RELEASE.md#preparing-v032)
and the [v0.3.2 readiness review](RELEASE_V0.3.2_READINESS.md) record that preparation.
DIRECT/REJECT/PROXY, WARP encrypted DNS, chain exits and native Windows
installation already existed; do not label them new in this release.
Static tests do not establish real upgrades, measured performance, anonymity
or leak prevention. Authentication, pins and DNS policy boundaries remain.

## Architecture

### Network-quality implementation

The PR-00 through PR-12 sequence adds explicit H2 receive windows and PING RTT,
typed 1 Hz local metrics, strict performance-v2 evaluation, bounded UDP batch
I/O/owned buffers, automatic outer PMTU, same-family H3 migration, explicit
encrypted direct DNS, and the Quality/Doctor UI. The final
[acceptance matrix](network-quality-acceptance.md) maps every planned item to
its code, deterministic test, documentation, and protected `not_run` status.
No controlled throughput, allocation, migration-latency or leak claim follows
from a workstation test. Protected results remain optional for publication.

Five immutable build defaults are centralized in `feature_flags.rs`; normal
profiles and environment variables cannot change them. See the
[rollback runbook](network-quality-rollback.md) and
[DNS threat model](direct-dns-threat-model.md). Android Doctor now reads the
bounded Rust timeline on demand through JNI/Binder, with an old-engine fallback.

### Platform layout

```mermaid
flowchart LR
    UI["Flutter UI<br>native widgets"] -->|"versioned control API"| Engine["Unprivileged Rust Engine"]
    Engine --> Core["MASQUE / CONNECT-IP<br>DNS / Proxy / State"]
    Engine -->|"narrow privileged IPC"| Agent["Platform Agent"]
    Agent --> System["TUN · Routes · DNS<br>Firewall · System Proxy"]
    Android["Android Flutter host"] -->|"MethodChannel"| VPN["VpnService in :vpn"]
    VPN -->|"JNI"| Core
    Oracle["Go oracle snapshot"] -. "fixtures and interoperability" .-> Core
```

The UI uses native Flutter widgets; an isolated native WebView is used only for
the official Proton human-verification page. Desktop UI and engine remain unprivileged. The desktop agent accepts only versioned, authenticated operations for TUN, routes, DNS, firewall state, and system proxy state. Android hosts the Rust `cdylib` inside the dedicated `:vpn` process.

## Milestone 1 — repository and contracts

- [x] Move the upstream Go CLI unchanged to `oracle/go`.
- [x] Create the Rust workspace and Flutter platform hosts.
- [x] Pin Rust and Flutter versions, Cargo/Flutter/Gradle dependency lockfiles,
  the Gradle distribution checksum, and Gradle artifact verification metadata.
- [x] Define `usque.v1` protobuf requests, responses, events, and structured errors.
- [x] Add bounded incremental protobuf framing and checked-in v1 wire snapshots.
- [x] Implement versioned profile defaults, validation, forward migration backup, and atomic JSON replacement.
- [x] Implement the fixed connection-state transition guard.
- [x] Add English/Chinese README, security policy, attribution, and reproducible brand-asset generation.
- [x] Freeze sanitized Go-oracle defaults, H2 request, and capsule fixtures and enforce them in Rust tests.
- [ ] Freeze independently reviewed, sanitized Go-oracle packet captures from controlled interoperability tests.
- [x] Add protobuf backwards-compatibility snapshots, including identity provisioning.

## Milestone 2 — Rust network core

- [x] Encode/decode QUIC variable integers and CONNECT-IP datagram context IDs.
- [x] Implement Auto transport orchestration with H3-to-H2 fallback decisions.
- [x] Implement IPv4/IPv6 Happy Eyeballs scheduling with one winning physical
  endpoint path while keeping CONNECT-IP payload IPv4/IPv6 independent.
- [x] Model strict endpoint-pin requirements and structured failures.
- [x] Look up the exit address and country of each family through Cloudflare's trace endpoint, inside the session's own network.
- [x] Add log redaction for secret fields and values.
- [x] Implement Consumer WARP® and WARP License Key registration; retain Secret parsing for stored identities with zeroized temporary buffers. Import and export use the upstream usque `config.json` format; see [config.json import and export](CONFIG_IMPORT_EXPORT.md).
- [x] Add experimental Zero Trust Access callback exchange, secure provider metadata plus a non-secret profile binding, registered endpoint discovery, and rollback-safe profile commits.
- [x] Port the Abobo7 P-256 Endpoint Pin semantics and authenticated one-shot refresh.
- [x] Implement bounded RFC 9484 ADDRESS_ASSIGN, ADDRESS_REQUEST, and ROUTE_ADVERTISEMENT codecs.
- [x] Implement the engine-side protobuf control service and serialized, atomic Profile CRUD.
- [x] Implement the pinned HTTP/3 + QUIC data path with `quiche`, CUBIC, pacing, and CONNECT-IP datagrams.
- [x] Interoperate with the live service through forced-H3 and Auto SOCKS5 TCP smoke tests without TUN.
- [ ] Harden H3 flow control, cancellation, reconnect, probe, and hostile-network behavior for release.
- [x] Implement the pinned production HTTP/2 + TCP + TLS tunnel with `h2` and BoringSSL.
- [x] Apply RFC 9484 ADDRESS_ASSIGN / ROUTE_ADVERTISEMENT on the HTTP/2 CONNECT-IP request stream with the same userspace peer-network state as HTTP/3; reject ADDRESS_REQUEST with unspecified ADDRESS_ASSIGN.
- [x] Apply peer address/route replacements as fail-closed full-tunnel policy,
  degrade withdrawn families, and generate/process required ICMP errors.
- [x] Implement tunnel DNS for the SOCKS5 TCP data path.
- [x] Apply default or user-configured VPN DNS on Windows and Android, filter
  single-family plans, and reject system/LAN/CIDR/endpoint DNS leak paths.
- [x] Implement SOCKS5 TCP.
- [x] Implement SOCKS5 UDP ASSOCIATE with tunnel-only forwarding, source binding, and idle cleanup.
- [x] Interoperate SOCKS5 TCP and UDP over forced H3 and forced H2 live paths without TUN.
- [x] Implement HTTP CONNECT and ordinary Forward with bounded parsing and strict body framing.
- [x] Interoperate HTTP CONNECT and Forward over forced H3 and forced H2 live paths without TUN.
- [x] Download bounded GEO rule data from allowlisted jsDelivr paths, verify CN GeoIP or the shared `geoip.dat` before country extraction and the global V2Fly `dlc.dat` checksum/content, atomically retain the last valid cache, and load immutable fail-closed classifiers. Valid GeoIP enables country presets; GeoSite country domains are optional.
- [x] Route selected SOCKS5 TCP/UDP and HTTP destinations over protected direct sockets, using GeoSite for hostnames and GeoIP for literals, with MASQUE fallback on direct setup failure.
- [x] Replace fixed 64 KiB proxy TCP windows with bounded preferred/fallback tiers,
  CUBIC, disabled Nagle, 128 KiB bidirectional relays, and a 1024-packet pipe.
- [x] Reuse up to two idle HTTP/1.1 upstream connections per authority within each
  local client session, with a 32-connection cap, 90-second expiry, and one safe
  bodyless retry after a stale keep-alive connection.
- [x] Emit redacted proxy memory-tier and HTTP-pool counters into local diagnostics.
- [ ] Gate `smoltcp` against the Go oracle performance and compatibility thresholds.
- [x] Add jittered ten-minute H3 recovery probes after an H2 fallback and atomically retain only one active channel.

## Milestone 3 — platform slices

### Windows

- [x] Current-user SID-scoped Named Pipe ACL and bounded protobuf server.
- [x] Connect the Flutter Windows host to the Named Pipe client, sidecar lifecycle, Profile sync, and Active Profile selection.
- [x] Stream snapshots and capability events over an independent user-scoped Named Pipe into Flutter `EventChannel`; remove Windows UI polling.
- [x] Narrow Windows service/agent IPC with SID, executable-path, and Authenticode signer checks.
- [x] Implement Wintun session ownership, shared-memory packet rings, endpoint bypass, dual-stack route/DNS plans, and a write-ahead cleanup journal.
- [x] Implement a persistent Windows Filtering Platform Kill Switch and fail-closed Agent/Engine reattachment after either process restarts.
- [x] Add Agent protocol v3 physical-DNS snapshots and reference-counted, pipe-leased exact WFP permits so Windows TUN can route GeoSite/GeoIP hits directly without a broad Engine egress rule.
- [x] Run bounded UDP/TCP Split DNS at `198.18.0.1` / `fd00::1`, classify QNAME before upstream selection, retry truncated UDP over TCP, and cache only question-reachable A/AAAA hints.
- [x] Credential Manager vault backend for all identity record types.
- [x] Export a saved account as an upstream-format `config.json` only after explicit confirmation to a user-selected destination, without revealing it in the UI or diagnostics.
- [x] Implement transactional system-proxy snapshot, apply, and crash/uninstall recovery.
- [x] Add WiX 5 MSI authoring, a selectable and upgrade-persistent install
  directory, a default-off current-user data purge choice, exact
  Wintun/signature validation, Agent service installation, and fatal
  uninstall/upgrade recovery sequencing.
- [x] Remove crash-surviving Usque Wintun devices by journaled name/GUID/LUID,
  distinguish true uninstall from major upgrade, and delete only proven-clean
  machine recovery state before MSI removes the Agent binary.
- [x] Signed x64-v2 and ARM64 update MSIs plus localized installer bundles,
  with signer-pinned cleanup of hidden Burn registration after direct MSI
  uninstall.
- [x] Clean-install, upgrade, and uninstall validation (maintainer live-tested prior to release; automated `usque-snapshot-vm` runs remain optional supplemental validation).

### macOS desktop

- [x] Current-user Unix Socket permissions, peer-UID validation, and protobuf engine IPC.
- [x] Connect the Flutter macOS host to the Unix Socket client and sidecar lifecycle.
- [x] Local HTTP and SOCKS5 proxies and menu bar connection controls.
- [x] Root LaunchDaemon and administrator-authorized installation, repair and removal.
- [x] Agent-owned utun, routes, DNS, PF protection and recovery journal in the
  [opt-in TUN test build](MACOS_TUN_AGENT.md).
- [x] Keychain storage for all identity record types.
- [ ] LocalAuthentication re-authentication for reveal/copy/export operations.
- [x] System proxy lease with a root-owned receipt and compare-and-restore cleanup.
- [x] Separate [development DMGs](MACOS_DEVELOPMENT_PACKAGING.md) for Apple
  Silicon and Intel targeting macOS 13 and later.
- [x] Enable production TUN in release DMGs (`RELEASE_APPROVED = true` in both Engine and Agent starting in v0.4.0, following automated macOS 15 runner and maintainer live testing of the [network acceptance matrix](MACOS_TUN_AGENT.md#validation-and-release-gate)).
- [x] Protected tag jobs for both native DMGs, with [project self-signing](CODE_SIGNING.md#configure-and-verify-macos-release-signing), GitHub provenance and separate publication approval.

### Linux desktop

- [x] Unprivileged Engine with a private `XDG_RUNTIME_DIR` socket and peer-credential checks.
- [x] Root Agent for TUN, routes, nftables guard, resolved/NetworkManager DNS and a Linux-only recovery journal.
- [x] Secret Service storage for credentials and the chain-profile key, without plaintext fallback.
- [x] GNOME/KDE/Cinnamon/DDE system proxy, StatusNotifierItem tray and current-user login entry.
- [x] Ed25519 signed amd64/arm64 AppImage, deb and rpm packages with format-matched updates and removal.
- [x] Install, upgrade, removal, TUN, DNS, and recovery validation (maintainer live-tested prior to release; automated `usque-linux-snapshot-vm` runs remain optional supplemental validation).

### Android and Android TV

- [x] API 26 minimum, TV Leanback entry, and non-touchscreen compatibility.
- [x] Dedicated `:vpn` process, `VpnService`, foreground notification, control Binder, and JNI boundary.
- [x] Fail closed before creating the VPN if the Rust data channel is unavailable.
- [x] Wire arm64-v8a, x86_64, and armeabi-v7a Rust targets into the Gradle release build and produce a universal APK.
- [x] Transfer connection snapshots from `:vpn` to the UI over a bounded-time Binder request.
- [x] Hand profiles and settings results over 32 Ki characters between the UI and `:vpn` through single-use, SHA-256-verified files instead of Binder.
- [x] Validate serialized WARP identity material in Rust for Android secure storage and startup. Imports go through the `config.json` parser instead; see [config.json import and export](CONFIG_IMPORT_EXPORT.md).
- [x] Stream native events/counters from `:vpn` through Binder callbacks and Flutter `EventChannel`.
- [x] Automatic Consumer registration through Rust before Android Keystore persistence.
- [x] Export a saved account as an upstream-format `config.json` through Android SAF after explicit confirmation, without revealing it in the UI or diagnostics.
- [x] Implement `VpnService.Builder` address/DNS setup, API 26–32 CIDR complements, API 33+ exclusions, a 256-route ceiling, retained TUN reconnects, `protect(fd)`, and underlying-network rebinding.
- [x] Terminate GeoIP- or GeoSite-hint-selected Android TUN TCP/UDP flows in a bounded userspace gateway and relay them through protected sockets bound to the selected physical network.
- [x] Snapshot Android `LinkProperties.dnsServers`, publish internal Split DNS routes, and fail VPN startup if a valid physical DNS path is unavailable.
- [x] Add device-scoped Android per-app proxy (include-only `addAllowedApplication`) stored in app settings, not the Profile.
- [x] Add the Android per-app bypass mode (`addDisallowedApplication`) with its own package list; older clients read a bypass record as off.
- [x] Fail-closed Android reconnect: retain the TUN fd when Kill Switch is armed and the address/DNS/MTU/route identity is unchanged; establish a replacement TUN before closing the old one when that identity changes.
- [x] Expose Android start-on-boot, Quick Settings tile request, and a deep link to system Always-on VPN settings.
- [x] Sleep, network-switch, and TV lifecycle validation (maintainer live-tested prior to release; automated protected-device runs remain optional supplemental validation).

## Milestone 4 — Flutter UX

- [x] Responsive Home, Accounts, Proxy, Settings, Advanced, and Diagnostics/About pages.
- [x] Four-step permissions, terms, and Consumer WARP or experimental Zero Trust identity onboarding.
- [x] White/orange visual system, dark mode, Lucide controls and bundled protocol, flag and brand assets.
- [x] Exact default endpoints, SNI, MTU, DNS, listener addresses, and reset action.
- [x] Composable VPN/SOCKS5/HTTP outputs, Windows system-proxy dependency, and non-loopback listener warning.
- [x] Proxy DNS through the current exit by default. The Proxy page DNS selector was removed; saved custom/system/proxy-server modes remain supported, with the local-DNS leak warning.
- [x] Exit location, IPv4, IPv6, protocol, family, duration, and traffic UI.
- [x] Twenty-one string catalogs, including English and three Chinese regional catalogs.
- [x] Adaptive desktop/mobile navigation and focusable Material controls.
- [x] Retain a bounded, corruption-safe one-time reader for the legacy Flutter Profile draft.
- [x] Make versioned Rust configuration the authoritative Profile store on Windows and Android, then remove the migrated Flutter draft.
- [x] Connect desktop and Android identity provisioning to their platform vaults.
- [x] Add Windows manual Zero Trust callback entry and an Android process-local, same-team, single-consumption protocol callback.
- [x] Add Windows clipboard fill, live Access-callback validation, login-scoped current-user HKCU protocol association with automatic restoration, and single-instance URI forwarding.
- [x] Add a Windows tray status badge, tray TUN/system-proxy items, background connection notifications, restored window placement and desktop keyboard shortcuts.
- [x] Keep identity plaintext hidden while supporting explicit, confirmed `config.json` export and import through user-selected files.
- [x] Add shared network-output toggles across accounts, runtime-aware frontend status chips, shared-session totals, WARP License Key management, and platform quick actions.
- [x] Validate and explicitly apply proxy drafts, report local save outcomes, guard unapplied advanced edits, and keep apply actions visible while scrolling.
- [x] Apply online output changes through a rollback-capable desktop reconnect or one controlled Android reconnect.
- [x] Keep the MASQUE session across supported SOCKS/HTTP listener and Windows system-proxy lease changes; classify VPN attach/detach with the [core reconfiguration rules](../crates/usque-core/src/reconfigure.rs). Reconnect for mode-dependent routing, DNS or protection changes; advertise `hot_reconfigure`.
- [x] Surface real Kill Switch / Always-on / Lockdown state on Home and wire Retry to the existing control retry path.
- [x] Honor profile `auto_connect` once at process start (and Android boot when start-on-boot is also on).
- [x] Apply supported frontend changes while retaining the same MASQUE channel. Replaced SOCKS/HTTP listeners close their existing client flows; retaining the underlay does not guarantee uninterrupted application traffic.
- [x] Render bundled Flagpedia PNG flags by country code in Home, VPN Gate and Geo direct settings. Exit probes fetch only IP and location data; legacy flag wire fields remain compatible. See [country flag resources](COUNTRY_FLAGS.md).
- [x] Add diagnostics content review plus Windows and Android native save pickers; exported bundles contain bounded sanitized summaries and logs.
- [x] Add manual and rate-limited automatic GitHub release checks without automatic installation.
- [x] Add the direct-country rule download/update/search panel, cached-state gating, partial-result feedback, and accessible enable controls.
- [x] Add privacy-filtered 7-day/20-MiB JSON log rotation on Windows and Android.
- [x] Add widget tests for Simplified Chinese dark mode at 200% scaling and Android TV D-pad navigation.
- [ ] Add deterministic pixel-golden coverage for every declared theme, locale, and viewport matrix.

## Milestone 5 — release hardening

- [x] Add an exact-candidate H3/H2 endpoint and independent IPv4, IPv6, DNS, Kill Switch, route, and direct-rule observer gate.
- [x] Add a protected Windows snapshot-VM matrix for clean install, upgrade, connected uninstall, Engine/Agent failure, sleep/network change, platform-state restoration, and Wintun residue.
- [x] Add a protected Android physical-device matrix for network changes, airplane mode, Doze, process reclamation, Always-on, Lockdown, reboot, upgrade, and TV lifecycle.
- [x] Add an optional controlled seven-sample performance baseline and protected evidence report without making runner availability a publication prerequisite.
- [ ] Define enforced throughput, latency, and memory thresholds versus the Go oracle (wish targets: throughput >= 90%, p95 latency regression <= 10%, memory <= 125%). The optional baseline records and validates evidence but does not encode these numeric acceptance targets.
- [x] Stable signing identities and published fingerprints.
- [x] The protected stable tag workflow builds every declared package from `main`.
- [x] SHA-256, SPDX SBOM attestations, provenance, commit, and certificate fingerprint.
- [ ] Expand clean-machine installation and removal coverage beyond the current protected matrix to every supported artifact and OS/architecture combination.

The release workflow requires the declared Windows, macOS, Android and Linux packages,
signing inputs, architecture checks, successful required CI, manifest, SBOMs,
and attestations for the exact candidate. A local binary cannot replace a
failed GitHub Actions artifact.

Protected Windows, Linux, Android, network-observer, and performance runs are opt-in
supplemental validation, not publication prerequisites. They run only in a
private repository with `RUN_PROTECTED_RELEASE_VALIDATION` set to `true`; the
public repository always skips them, and a skipped run counts as `not_run`.
Missing infrastructure or a `failed`/`not_run` result never becomes a pass and
does not block publication. Any report presented as evidence must still pass
exact-candidate, isolation, integrity, and completeness checks; forged or
mismatched evidence is rejected. Broader per-artifact clean-machine coverage
and numeric Go-oracle comparison targets remain outstanding.

How the current stable tag is built and published is in [RELEASE.md](RELEASE.md).

---

WARP is a trademark and/or registered trademark of Cloudflare, Inc. in the United States and other jurisdictions.
