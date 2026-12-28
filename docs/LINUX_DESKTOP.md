# Linux desktop / Linux 桌面版

The Linux desktop app uses the real Rust Engine; the separate **Usque UI
preview** is a debug-only build with simulated data. Linux packages first
shipped in v0.3.3-beta.1; v0.3.3 is the first stable release with Linux
packages. The validation table below describes the available evidence.

Linux 桌面版使用真实的 Rust Engine；单独的 **Usque UI preview** 是仅供调试、使用
模拟数据的版本。Linux 安装包在 v0.3.3-beta.1 首次提供，v0.3.3 是首个包含 Linux 安装包的正式版。
验证范围见下方表格。

## Choose and verify a package

The target baseline is Ubuntu 22.04+, Debian 12+, and Fedora releases still
supported when the package is published, with systemd and a GNOME or KDE
session on X11 or Wayland. Stable v0.3.2 predates Linux packages; consult
GitHub Releases for published versions. Filenames use the release version in place of
`vX.Y.Z`:

| Host | AppImage | Debian package | RPM package |
| --- | --- | --- | --- |
| Generic x86-64 | `usque-vX.Y.Z-linux-amd64.AppImage` | `usque-vX.Y.Z-linux-amd64.deb` (`amd64`) | `usque-vX.Y.Z-linux-amd64.rpm` (`x86_64`) |
| ARM64 | `usque-vX.Y.Z-linux-arm64.AppImage` | `usque-vX.Y.Z-linux-arm64.deb` (`arm64`) | `usque-vX.Y.Z-linux-arm64.rpm` (`aarch64`) |

Use only files attached to the matching official GitHub Release. Compare the
package hash with `SHA256SUMS` and GitHub's asset digest. Linux also has a signed
manifest for each architecture, for example
`usque-vX.Y.Z-linux-amd64.manifest.json` and its raw 64-byte `.sig` file.
The stable Ed25519 public key is checked in at
[release-public-key.hex](../packaging/linux/release-public-key.hex). Obtain
that public key through the trusted source repository; never accept a different
key supplied beside an untrusted download.

With the public key, signed manifest and signature in the current directory,
these commands verify the signature using system tools without running the
AppImage or installing anything:

```shell
python3 -c 'from pathlib import Path; key=Path("release-public-key.hex").read_text().strip(); assert len(key)==64; Path("usque-public.der").write_bytes(bytes.fromhex("302a300506032b6570032100"+key))'
openssl pkeyutl -verify -pubin -keyform DER -inkey usque-public.der -rawin -in usque-vX.Y.Z-linux-amd64.manifest.json -sigfile usque-vX.Y.Z-linux-amd64.manifest.json.sig
sha256sum usque-vX.Y.Z-linux-amd64.AppImage
```

Require `Signature Verified Successfully`, then compare the complete package
digest and size with that exact manifest entry. Use `arm64` for ARM64. A valid
signature does not authorize a downgrade or a different installation format.
Each update independently checks the same constraints inside the privileged
helper.

Canonical Beta versions use `X.Y.Z-beta.N` in filenames, signed manifests
and root-owned installation records. Only deb/rpm metadata maps this to
`X.Y.Z~beta.N` (RPM Release `1`). Numeric Beta ordinals sort before the
corresponding stable version; malformed, older and mixed-format candidates
are rejected. Do not edit the version record to bypass these checks.

## Install and start

For Debian/Ubuntu, install the verified `.deb` with the system package manager;
on Fedora, install the verified `.rpm`. The packages install a root-owned
service and a normal user desktop application. Installing or starting the
service does not connect a VPN. Launch **Usque**, finish the terms/account
steps, and connect explicitly from Home.

### Fedora Atomic desktops

On an rpm-ostree system such as Silverblue or Kinoite, use a verified RPM
containing the offline deployment support described here. The v0.4.0 RPM
predates this change. From the download directory, run
`sudo rpm-ostree install ./usque-vX.Y.Z-linux-amd64.rpm` with the exact
filename for your architecture. Review `rpm-ostree status` and reboot into
the new deployment. The package supplies the default service enablement
link. systemd creates the runtime and state directories at service startup.
Check `systemctl status usque-agent.service` after boot. A deployment
being composed cannot start or stop the service on the running system.

Use rpm-ostree to replace the layered RPM, then reboot. The in-app RPM
installer cannot use dnf on an OSTree deployment. Before changing or
removing the deployment, disconnect, let recovery finish and quit Usque.
If cleanup fails, keep the current deployment and its journal until
recovery succeeds. For removal use `sudo rpm-ostree uninstall usque` and
reboot. Offline package hooks have no access to the live recovery journal.
Keep the same installation format and do not downgrade.

An AppImage can still provide local proxies without a service. Installing
its service requires writing to `/usr` and is unavailable on OSTree.

### AppImage on a writable system

For AppImage, make the verified file executable and launch it. The application
can perform account and local-proxy work without copying a service into the
system. Use **Background service → Install service** in setup or
Settings to authorize the privileged service installation. Cancelled
authorization leaves the action available to retry. The installed service runs
from `/usr/lib/usque`, never the temporary AppImage mount. Restart Usque after
installing or repairing the service so the desktop selects the matching,
trusted Engine from that fixed directory.

AppImage service setup requires the host nftables utility, systemd D-Bus tools
and libsecret runtime library. Install the distribution packages `nftables`,
`systemd` and `libsecret-1-0` (Debian/Ubuntu) or `libsecret` (Fedora), plus a
compatible session keyring. The installer checks dependencies after signature
verification and before modifying the service; missing dependencies can be fixed
and retried. It does not install dependencies automatically.

Initial AppImage installation runs an installer from the user-selected
AppImage under a normal administrator prompt. Its self-verifier cannot prove
its own authenticity before that first execution: complete the independent
signature check above before granting authorization. Later service maintenance
uses the already installed root-owned helper and fixed public key.

Without FUSE, extract the verified AppImage as the normal user and start
`squashfs-root/AppRun`. It exports the same application directory used for the
service payload. Automatic replacement of an extracted directory is not an
AppImage update: download and verify the new image, extract it to a new
directory and use the service repair/install flow when a version mismatch is
reported.

Do not mix AppImage service installations, deb and rpm. The protected
`/etc/usque/install.json` record identifies the format, architecture, protocol,
version and installed Engine digest. Change formats only after removing the
existing system installation; personal data is kept separately.

## Credentials and the desktop session

Credentials and the encryption key for imported chain profiles use the session
Secret Service, such as GNOME Keyring or a compatible KWallet service. A
missing, locked or cancelled keyring stays retryable. Usque does not fall back
to plaintext credentials. Unlock the keyring in the desktop session and retry
the operation; installing the root Agent does not unlock a user's keyring.

At startup the window displays non-secret account settings before credential
validation finishes. Connection and account actions wait for that validation;
the initial summary never establishes that an identity is ready. Window size
and maximization changes are coalesced and saved off the GTK main thread, with
the latest pending state drained before a normal exit.

Linux GUI preferences and startup file reads also run outside the GTK thread;
JSON processing runs outside the Dart UI isolate. Existing XDG and legacy
preference locations remain supported. A failed preference read offers Retry
without resetting saved data. Event-socket authentication runs asynchronously,
and cancelled subscriptions cannot publish a late connection. Diagnostic exports
include a bounded `gui-startup.json` with startup milestones and event-loop gaps;
missing observations are explicitly unavailable. These observations do not prove
native desktop responsiveness without a matching real-session check.

Configuration, cache and logs use the user's XDG directories. The GUI and
Engine communicate in a private `0700` directory below `XDG_RUNTIME_DIR`, with
`0600` sockets and authenticated peer credentials. Another user cannot use that
control channel. Login autostart is a current-user desktop entry; auto-connect
occurs only after the application starts and credentials are available.

Start Usque as the desktop user, not as root or with `sudo`. The Agent rejects
an Engine running as root, so the window reports this, or a session without an
absolute `XDG_RUNTIME_DIR`, instead of starting the Engine.

The tray uses StatusNotifierItem. If no compatible tray host is available, or
the host disappears, the window remains visible and close-to-tray is suspended.
The saved preference applies again when a host returns, for example after
GNOME's AppIndicator extension is re-enabled on screen unlock.
Window size and maximization are saved; Wayland placement belongs to the
compositor. GNOME, KDE, Cinnamon and DDE (deepin) system proxy settings apply in
the user's session and require the HTTP proxy output. DDE uses its wrapped
GSettings schemas (`com.deepin.wrap.gnome.system.proxy`, falling back to
`org.gnome.system.proxy` on the shared `/system/proxy/` DConf path). Restoration
preserves later external changes. On unsupported desktop sessions, the GUI and
tray disable enabling the system proxy (while still allowing a saved option to
be turned off) and the Engine returns a typed
`SYSTEM_PROXY_UNSUPPORTED_DESKTOP` failure.

## TUN mode and host networking

The Agent selects each authorized socket's physical exit with a kernel route
lookup for the exact destination, Engine UID, protocol, ports, source address,
traffic class, IPv6 scope and lease mark. It binds the chosen device and checks
that route again. Main-table default interfaces are candidate/DNS ownership
hints; their absence does not establish that a family is offline. Unresolved
or unsupported routing results fail without falling back to the first NIC.
Physical DNS retains its existing ownership and scope requirements; policy-only
DNS discovery and rules requiring a not-yet-bound TCP source port are not
guaranteed by this implementation.

The Agent sets the owned TUN's transmit queue length to 4,096 packets right
after creating it. The Linux tun driver drops packets that do not fit this
queue instead of slowing local TCP, so the kernel default of 500 limits upload
on higher-latency paths. The setting belongs to the owned interface and
disappears with it. If the kernel rejects it, the session continues at the
default and the Agent logs a warning.

Foreign route and rule changes revoke socket permits and advance the durable
network generation, including changes of gateway or metric on the same NIC.
Failed snapshots retain last-good hints and suspend new permits. An Agent
restart requires verified Resume and revocation of old permits before admitting
new ones. Release and recovery clear both socket marks and Agent device bindings;
uncertain cleanup retains the descriptor and retires the mark until recovery.

With **Prepare exits at startup** enabled, the Engine can establish WARP
sessions without configuring a TUN or opening proxy listeners. At Connect,
only a clean Agent transaction can take over a matching preparation. It must
confirm the expected physical generation and issue a live, exact grant for
each carrier socket. The Engine keeps an owned duplicate during authorization.
A dormant QUIC carrier pauses physical writes before firewall setup. This
keeps keepalives from hitting the temporary block. Writes resume only after
the entire socket batch has been authorized. A cancelled transfer leaves
the original sockets blocked for the rest of their lifetime.
A rejected batch releases its grants and starts fresh. The prepared groups
stay closed to user traffic until the Agent commits and the Engine activates
the session.

Linux can select the new TUN's IPv6 address as a source before the Agent
commits. The standby observer checks the specific operation's interface
name, alias and TUN identity. It tracks the other IPv6 addresses and routes
and requires the original physical source to remain present. The Agent's
own routing checks and socket authorizations still apply.

While a Linux TUN session holds its nftables guard, the host's output policy
allows only loopback, the Usque interface, Agent-authorized Engine sockets,
link-local neighbor discovery, configured direct exclusions and DHCP renewal.
DHCP renewal (UDP 68 to 67 and 546 to 547) is allowed for root and for the
`systemd-network`, `dhcpcd` and `_dhcpcd` system users that exist when the
session starts. Other users cannot use this exception.

LAN and split exclusions do not allow unmarked UDP or TCP traffic to ports
53 and 853 through the physical interface. This also protects a private
tunnel resolver while routes are being replaced or recovered. DIRECT DNS
uses the Agent's scoped socket permissions.

The guard also drops all forwarded IPv4 and IPv6 traffic for the whole
session, independent of the Kill Switch setting, so routed or bridged guests
cannot bypass it. Docker, Podman, libvirt and similar container or VM networks
lose connectivity while TUN mode is connected, including traffic between
containers on a bridge with `br_netfilter`. Use the local proxy outputs for
those workloads, or disconnect TUN mode.

The Agent checks the Engine's executable mappings for every request, accepting
root-owned hardlinked files under `/usr`, `/lib` and `/lib64` (such as overlay
and OSTree deployments) while verifying overlayfs mapped-file identities against
the kernel mapping and resolving `nft` from `/usr/bin/nft` or `/usr/sbin/nft`
for merged-`/usr/sbin` hosts. If a system upgrade replaces a library the Engine
has already loaded, the running session continues, because the Agent verified
that file before the upgrade. If the Agent restarts after such an upgrade, it
cannot verify the replaced file any more. Restart Usque before connecting TUN
mode again.

## Recovery, updates and removal

When TUN fails before the endpoint handshake, check **Settings → Background
service**. A missing runtime directory, missing socket, refused connection
and failed Agent handshake have separate messages. Check
`systemctl status usque-agent.service` and `journalctl -b -u usque-agent.service`.
A missing socket alone does not establish that the package is absent.
Use the installation steps above if the service is missing. If the installed
version is incompatible, update the matching package and restart Usque.
TUN failures do not automatically switch the connection to a proxy.

The local diagnostic bundle keeps the original startup stage and errno.
In `platform-health.json`, `service_at_export` reports the deployment marker,
installation format, record compatibility and the presence of the Agent,
runtime directory and socket at export time. Unknown checks are not proof of
absence. These observations cannot establish whether a service was running
at the time of the failure.

If service startup fails, open **Background service** and use **Repair
service**. Authorization or package-manager lock failures can be retried. A
missing or incompatible deb/rpm installation requires reinstalling the same
verified package format with its package manager.

When the Agent refuses an Engine connection, `journalctl -u usque-agent` records
a `Linux Agent connection rejected` warning. It contains the stage, a fixed
`linux_agent_rejection` code such as `trusted_file_links` or
`engine_executable`, and an OS error number when one applies. It never contains
paths, process identifiers, environment values or mapping names.

Linux network recovery has its own protected journal under `/var/lib/usque`.
If the Engine detects an unexpected loss of the Agent, it suspends grouped
traffic, ends the group's open flows and pauses access to its update network.
The TUN and firewall can remain in place. An authenticated resume and a new
physical snapshot allow fresh requests through eligible exits. A late resume
cannot reopen a session that has already stopped.
The service also appends `agent-panic-v1.jsonl` there when it panics: the Agent
version, thread label and sanitized source location only (at most 16 KiB, never
the panic message). journald keeps the full standard-error report.
It records only Linux resources and ownership, independent of Windows
HANDLE/SID/WFP state. Recovery attempts only owned changes. A failed restore
retains the journal and necessary protection; do not delete the journal,
flush nftables, reset all routes, or overwrite `/etc/resolv.conf` to clear an
error. An administrator should retain the error and install a compatible fix.

Linux changes between TUN policies, chain types, and split-DNS modes rebuild
the transport under the Agent's persistent replacement guard. These changes
can briefly reconnect; the existing guard remains until the new policy is
committed or an explicit disconnect completes recovery. Enabling TUN from a
local proxy also establishes a new transport whose physical sockets are
authorized by the Agent.

Updates match architecture and installation format. After confirmation, deb
and rpm are passed to apt/dnf only after signed-byte verification in root-owned
staging. AppImage replacement uses staging in the same directory and an atomic
rename, coordinating the matching service payload. Unwritable directories,
busy package managers and cancelled authorization preserve retryable input.
Version/protocol mismatches refuse to start a mismatched privileged session.
A signed release may advance the Agent protocol, so the installed helper still
verifies and installs it. A manifest with an older protocol is refused.

**Before upgrading or removing a deb or rpm**, save any routing drafts and
quit Usque in every desktop session. Expect VPN and proxy connections to
close. The package checks the installed GUI and Engine executables, asks
their processes to exit and waits up to 20 seconds before proceeding.
On Debian, the [previous package's removal hook runs first](https://www.debian.org/doc/debian-policy/ch-maintainerscripts.html#details-of-unpack-phase-of-installation-or-upgrade).
Older packages can restore normal system routing while their old window
still displays a connected status. Pause sensitive traffic until you reopen
the upgraded app and confirm the VPN and group exits are ready. If the
package reports a running client, close it and retry the package operation.

升级或卸载 deb、rpm 前，请先保存分流草稿，在各个桌面会话中退出 Usque。
操作期间 VPN 和代理连接会中断。安装包会核对程序文件，请求已安装的界面和引擎
退出，最多等待 20 秒。Debian 会先执行旧包的移除脚本，旧窗口可能仍显示已连接，
此时系统已经恢复原来的网络路由。请暂停敏感流量，升级后重新打开应用，确认 VPN
和所需分组出口就绪后再继续。若安装包提示程序仍在运行，请将其关闭后重试。

Remove deb/rpm through the package manager. AppImage service removal uses the
installed maintenance helper's `--remove-service` operation after administrator
authorization. Removal must complete network recovery before deleting service
files. Packages preserve personal data; **Clear all data** remains an explicit
current-user action. Never use the service maintenance commands merely to test
a workstation build.

## Builds and validation

[Contributing](../CONTRIBUTING.md#linux-desktop-and-packages) gives exact safe
checks. The [Linux package workflow](../.github/workflows/linux.yml) builds
natively on Ubuntu 22.04 for each architecture. The
[package helper](../tool/linux_package.py) rejects incorrect ELF architecture,
newer GLIBC/GLIBCXX requirements, nonbaseline x86-64 ISA requirements, missing
payloads and preview/debug content. AppImage tooling and its runtime are
[version and hash pinned](../tool/linux_build_dependencies.json); FUSE is not
needed for packaging. This follows AppImage's
[oldest-system build guidance](https://docs.appimage.org/reference/best-practices.html).

AppImage uses the host's C++ runtime, graphics drivers, Fontconfig, FreeType,
Expat and GLib (including GIO). This lets desktop modules such as dconf and
GVfs use the matching system libraries. Install these from your distribution
if they are missing. GTK 3
remains bundled for desktops without it. Wayland client, cursor, EGL bridge
and epoxy libraries have individual fallbacks outside the normal library
search path, so a missing desktop dependency does not replace the host's
Wayland client. Do not override the entire library path with a distribution-
specific directory.

AppImage includes GTK's own schema database, static resources and fallback
icons, while retaining the desktop's MIME and theme search paths. Copied
distribution libraries and resources retain their copyright texts and referenced
licenses. Their source package versions and file mapping are recorded inside
the image at `usr/share/doc/usque/bundled-distribution-files.json`.

On a matching baseline build node, after the exact Rust and Flutter release
builds, the compile-only packaging command is:

```shell
python3 tool/linux_package.py --bundle apps/usque_gui/build/linux/x64/release/bundle --rust target/x86_64-unknown-linux-gnu/release --output target/linux-amd64 --architecture amd64 --version 0.4.1 --signing-key /absolute/path/to/ephemeral-test-key.pem --test-signing
```

Use the corresponding ARM64 paths on a native ARM64 node. Packages signed with
a local test key are never official; only the protected release workflow signs
with the official key.

| Validation | Evidence requirement |
| --- | --- |
| IPC peer/FD ownership, frame limits, stale operations and multi-user conflicts | Deterministic tests with temporary sockets and injected backends |
| Recovery ordering, corrupt journals, DNS/proxy external changes | Deterministic failure injection; native restoration still needs an isolated VM |
| Keyring cancellation, tray loss, service repair UX and signed updates | Unit/widget/native socket fixtures; desktop-session integration is separate |
| amd64 and arm64 × AppImage/deb/rpm | Native baseline builds and package inspections for both architectures |
| Real installation, upgrade, uninstall, crash, reboot, sleep and network changes | `usque-linux-snapshot-vm`, with snapshot and independent management channel |
| IPv4/IPv6/DNS/Kill Switch/DIRECT leak claims | Independent network observer and the exact candidate |
| Windows and Android regressions | Existing platform gates; Linux results cannot replace them |

Protected lab reports are optional and do not block publication. Public
workflows skip the private lab jobs and never publish raw captures.

## Windows feature mapping

The following map shows how each Windows feature is implemented on Linux.
Maintainer real-machine testing has been completed prior to release across
these features and package formats; the right column lists the native scenarios
covered during manual acceptance and targeted by optional `usque-linux-snapshot-vm`
runs.

| Windows user feature | Linux implementation | Native acceptance scope |
| --- | --- | --- |
| Accounts, registration and experimental Zero Trust | Shared Engine account flow; Secret Service credentials; desktop browser callback | Locked/missing keyring, browser activation, login autostart |
| SOCKS5, HTTP, H3/H2 and experimental L4 | Shared transport, routing, DNS and local listeners | Reachable IPv4/IPv6 endpoints and network transitions |
| TUN and Kill Switch | Agent-owned native TUN, descriptor transfer, policy routes and separate nftables table | Independent dual-stack/DNS/DIRECT observation; crash and reboot |
| DNS, Ads and split routing | Shared rule engine; resolved or NetworkManager system resolver ownership | Both DNS backends, external changes and restoration |
| OpenVPN, WireGuard, WARP WireGuard and VPN Gate | Shared negotiated chain runtimes and encrypted imported profiles | All final exit types, retry, MTU, failure protection |
| HTTP/SOCKS5 chain exits | Shared CONNECT and final DNS behavior | TCP/DNS behavior and denied/failed exit handling |
| System proxy | Current-user GNOME/Cinnamon/DDE GSettings or KDE configuration and notifications; disabled with typed errors on unsupported sessions | GNOME, KDE, Cinnamon and DDE sessions, later user changes, crash restore |
| Diagnostics and network quality | Shared Engine diagnostics and event stream | Native source availability and sanitized exports |
| Tray, notifications and shortcuts | StatusNotifierItem and native GTK/GApplication bridge | Tray unavailable/disappearing; GNOME/KDE on X11/Wayland |
| Settings, files, clipboard and window state | Shared Flutter controls and native desktop bridge; XDG paths | File cancellation, secret clipboard expiry, Wayland placement |
| Startup and automatic connection | Current-user login entry; Engine IPC starts immediately; auto-connect needs usable credentials | Login with locked keyring and duplicate activation |
| Updates and uninstall | Fixed-key manifests, privileged maintenance, apt/dnf or atomic AppImage replacement | All six packages, cancellation, locks, interrupted upgrade and recovery |

The v0.3.2 readiness review predates Linux support and does not cover it.
