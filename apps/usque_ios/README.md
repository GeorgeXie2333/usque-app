# Usque for iOS

Native iOS client: SwiftUI main app + `NEPacketTunnelProvider` extension,
with the Rust engine from `crates/usque-ios` (C ABI over
`usque_transport::DataPlaneRuntime`, tunnel-only) statically linked into
both. The Android boundary crate (`crates/usque-android`) is the model;
JNI/TUN-fd is replaced by a C ABI and `packetFlow` callbacks. See
[FFI.md](FFI.md) for the design.

Verified on a real iPhone (enterprise-signed): free WARP registration,
VPN authorization, MASQUE connection and traffic all work.

## Features

- Free consumer WARP registration (first connect, in the main app)
- WARP+ license: register with license, bind/unbind on an existing account
- Zero Trust: team login via Safari, callback paste, custom endpoint
- Upstream `config.json` import/export (export contains secrets; the UI warns)
- Connection status, up/down rate and totals, session duration, drop count
  (engine snapshot via `handleAppMessage`)
- Disconnect / reconnect; network-path changes trigger engine recovery
  (`NWPathMonitor` → `ManagedTunnelMonitor::request_recovery`)
- Account info (free / WARP+ / Zero Trust team, assigned addresses)
  without exposing the secret
- Chain proxy exit: SOCKS5 / HTTP CONNECT upstream (optional auth) or
  VPNGate (OpenVPN); traffic goes WARP first, then out through the
  proxy / VPNGate server. Settings live in the app's Documents
  (`chain.json`) and are merged into the config at connect time. The
  VPNGate directory is downloaded and parsed in the main app (upstream
  mirror pool); only the selected server's OpenVPN config (~10-30 KB)
  reaches the extension, keeping it inside the memory ceiling. Dead
  proxies / wrong credentials / unreachable VPNGate servers fail
  startup instead of blackholing (fail-closed, no silent bare-WARP
  fallback).
- Traffic stats poll the extension via `handleAppMessage`, with a
  loopback HTTP fallback (127.0.0.1) in case app messages return nil.

Not included (extension ~50 MB memory ceiling / platform limits):
WireGuard chain exits, Proton, per-app VPN,
SOCKS5/HTTP frontends,
routing-rule/scenario UI, endpoint subscriptions. Android/desktop keep
those; iOS is tunnel-only.

Config is stored in the main app's Documents container and handed to the
extension via `startVPNTunnel` options, so **no App Group entitlement is
required**. Signing must carry the NetworkExtension entitlements
(`packet-tunnel-provider`, `allow-vpn`) for both the app and the
extension, with matching bundle IDs.

## Build (Linux, no Mac)

Prerequisites: Swift 6.4.1 toolchain (exact version matters),
[xtool](https://github.com/xtool-org/xtool), Rust (see
`rust-toolchain.toml`) with the `aarch64-apple-ios` target, ninja, and
`Xcode.xip` from developer.apple.com (any Apple ID).

```sh
# 1. Install the iOS SDK (full, not --slim)
xtool sdk install /path/to/Xcode.xip

# 2. Cross-compile the Rust engine into Engine/CUsqueIos.xcframework
#    (env overrides: USQUE_APP, SWIFT_BIN, SDK_BUNDLE)
apps/usque_ios/Engine/build-engine.sh

# 3. Build the unsigned IPA
cd apps/usque_ios
xtool dev build --ipa -c release   # -> xtool/UsqueIOS.ipa
```

Sign `UsqueIOS.ipa` with your own certificate/profile (app +
`PacketTunnel.appex`), then install. The bundle ID is currently
`com.dylan.usqueios`; change it in `xtool.yml`, the entitlements and the
Swift sources together if you ship your own build.
