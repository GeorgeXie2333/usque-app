# Documentation / 文档导航

Choose a guide by task. Technical documents are mainly in English; the product
overview is available in [English](../README.md),
[简体中文](../README.zh-CN.md), [繁體中文](../README.zh-Hant.md),
[日本語](../README.ja.md),
[한국어](../README.ko.md), [Русский](../README.ru.md),
[فارسی](../README.fa.md), and [Türkçe](../README.tr.md).

按任务选择文档。开发分支可能包含尚未发布的行为；使用正式安装包时，请查阅对应
Release 的说明及标签下文档。历史验收记录只适用于其注明的提交，不代表当前版本
已经通过相同测试。

For setup and practical tutorials, start with the Wiki: [English](https://github.com/GeorgeXie2333/usque-app/wiki/Home) / [简体中文](https://github.com/GeorgeXie2333/usque-app/wiki/Home-zh-CN).

设置步骤与实用教程见上述 Wiki 入口，中英文分别独立成页。

## Use Usque / 使用指南

Continuous connection behavior and control compatibility: [English technical reference](CONTINUOUS_CONNECTION.md).

| Document | Read it for / 用途 |
| --- | --- |
| [Installation and removal](INSTALLATION.md) | Package verification, upgrades, uninstall, recovery, and version applicability / 校验、升级、卸载、恢复与适用版本 |
| [Profiles and scenes](SCENARIOS.md) | Save, bind, preview, use and restore local network scenes / 保存、绑定、预览、使用与恢复本机场景 |
| [Endpoint subscriptions](ENDPOINT_SUBSCRIPTIONS.md) | Import HTTPS MASQUE endpoint lists per WARP tier and switch or probe endpoints quickly / 按 WARP 账号类型导入 HTTPS 端点订阅、快速切换与握手测速 |
| [Import and export config.json](CONFIG_IMPORT_EXPORT.md) | Transfer an account between clients, choose P-256 or P-384 and review endpoint rules / 与上游 usque 互通账号文件，选择 P-256 或 P-384，了解端点规则和错误码 |
| [Linux desktop](LINUX_DESKTOP.md) | Linux packages, keyring, service installation, recovery and validation limits / Linux 安装包、钥匙串、后台服务、恢复与验证范围 |
| [Network Doctor](network-doctor.md) | Run checks, read results, and export a local report / 运行检查、理解结果与导出诊断 |
| [Routing and Ads](ROUTING.md) | Configure DIRECT, REJECT, PROXY, exceptions and Ads / 配置分流动作、例外与广告拦截 |
| [Split routing and group exits](GROUP_ROUTING.md) | Assign services and custom destinations, review conflicts, configure Fake-IP, link subscriptions and prepare recovery files / 管理分组出口、手写目标、冲突、Fake-IP、关联更新和升级恢复 |
| [Desktop per-app routing](DESKTOP_PER_APP.md) | Windows session setup, supported programs, direct access and recovery / Windows 分应用代理、直连范围与恢复 |
| [Direct DNS](encrypted-direct-dns.md) | Choose System, DoH or DoT and fill in resolver settings / 选择直连 DNS 模式与填写服务器配置 |
| [WARP® exit DNS](WARP_DNS.md) | Configure Plain DNS, DoH or DoT inside the WARP tunnel / 配置 WARP 隧道内普通 DNS、DoH、DoT |
| [MASQUE TLS fingerprint](TLS_FINGERPRINT.md) | Choose the H2/H3/L4 fingerprint and optionally require hybrid key exchange / 选择 H2、H3、L4 指纹及是否强制后量子密钥交换 |
| [WARP via WireGuard](WARP_WIREGUARD.md) | Generate/import WARP configurations and edit endpoints / 生成、导入 WARP 配置与编辑端点 |
| [Chain proxy](CHAIN_PROXY.md) | OpenVPN, WireGuard, WARP via WireGuard, Proton VPN, VPN Gate, HTTP, SOCKS5: configure, select and apply / 导入、选用与应用 |
| [Native Proton VPN](PROTON_VPN.md) | Guest/account setup, manual verification, renewal, and platform/protocol limits / 游客与账号准备、人工验证、续期及平台与协议边界 |
| Proton VPN over MASQUE: [English](https://github.com/GeorgeXie2333/usque-app/wiki/Proton-VPN-over-MASQUE) / [简体中文](https://github.com/GeorgeXie2333/usque-app/wiki/Proton-VPN-over-MASQUE-zh-CN) | Download a WireGuard configuration, import, apply, verify the exit and troubleshoot / 下载 WireGuard 配置、导入、应用、验证出口与排障 |
| [WARP exit region](WARP_EXIT_REGION.md) | Switch the exit country from Home, verify a Smart target region or choose a temporary helper / 在首页快速切换出口国家，Smart 核验目标出口地区，或手动指定辅助节点 |
| [VPN Gate directory](VPN_GATE.md) | Manage the volunteer directory and favorites / 管理志愿服务器目录与收藏 |
| [Experimental L4](L4_PROXY.md) | Enable TCP proxy mode and understand its traffic limits / 启用 TCP 代理模式及了解限制 |
| [Experimental Zero Trust](ZERO_TRUST_EXPERIMENTAL.md) | Enrollment, local private routes, split DNS and optional Mesh reception / 实验性注册、私网路由、DNS 分流与可选的 Mesh 入站连接 |
| [Cloudflare Tunnel hosting](CLOUDFLARE_TUNNEL.md) | Desktop host setup, exposure review, connector verification and recovery / 桌面共享、访问范围确认、组件校验与恢复 |
| [Security policy](../SECURITY.md) | Private vulnerability reporting and supported versions / 私密漏洞报告与支持范围 |

## Develop and maintain / 开发与维护

| Document | Read it for / 用途 |
| --- | --- |
| [Contributing](../CONTRIBUTING.md) | Toolchain setup and change-scoped checks / 工具链准备与检查矩阵 |
| [Usque App developer skills](../plugins/usque-app/README.md) | Install the Codex or Claude Code plugin / 安装 Codex 或 Claude Code 开发插件 |
| [Development-machine safety](../CONTRIBUTING.md#development-machines) | Workstation limits, isolation, and evidence requirements / 开发机安全边界与验证要求 |
| [Implementation progress](IMPLEMENTATION.md) | Source-tree milestones, not proof of a test run / 源码实现进度，不等同于测试通过 |
| [macOS TUN Agent](MACOS_TUN_AGENT.md) | Integrated root Agent/utun, recovery, service maintenance and release gate / 免订阅 Agent、TUN、恢复与分发验收门槛 |
| [macOS TUN Agent validation](MACOS_TUN_AGENT_VALIDATION.json) | Source hashes, isolated test results and explicit not-run real-network matrix / 源码校验、隔离测试与未运行的实机矩阵 |
| [macOS network prototype](MACOS_NETWORK_PROTOTYPE.md) | Sole VPN owner, isolated contracts, dual-architecture developer builds and pending signed routing acceptance / 单会话 VPN 原型、隔离测试、双架构开发构建与待签名实机验收 |
| [macOS parity matrix](MACOS_WINDOWS_PARITY.md) | Windows comparison, desktop and proxy implementation, and explicit unsigned/hardware limits / Windows 功能对照、桌面与代理进展及验收限制 |
| [macOS development packages](MACOS_DEVELOPMENT_PACKAGING.md) | Separate arm64/Intel DMGs, maintenance helper, stale browser rejection and disabled production installation / 双架构开发 DMG 与内嵌组件 |
| [macOS background validation](MACOS_BACKGROUND_VALIDATION.json) | No-window follow-up evidence, fresh dual-architecture development images and deferred interactive acceptance / 无窗口验证记录与待完成的交互验收 |
| [macOS Traditional Chinese validation](MACOS_TRADITIONAL_CHINESE_VALIDATION.json) | Hong Kong/Taiwan desktop language, live system-language regression and dual-architecture development images / 香港、台湾繁体界面与无窗口验证记录 |
| [macOS test checklist and known issues](MACOS_QA_CHECKLIST.md) | VPN/proxy/chain tests, simulated Windows UI comparison, window sizing and account acceptance limits / VPN、代理、链式出口、界面与账号测试及保留问题 |
| [macOS checklist validation](MACOS_QA_VALIDATION.json) | Source-bound isolated results and checksums for the refreshed development packages / 隔离验证结果与开发包校验记录 |
| [macOS package size](MACOS_PACKAGE_SIZE.md) | Compact DMG size breakdown and historical measurement evidence / macOS 安装包体积说明与历史测量记录 |
| [macOS VPN Gate and TUN follow-up](MACOS_VPN_GATE_TUN_FOLLOWUP.md) | VPN Gate bootstrap path and system TUN validation limits on macOS / macOS 上 VPN Gate 引导路径与系统 TUN 验证边界 |
| [Routing validation record](ROUTING_VALIDATION.md) | Workstation commands, results and unavailable isolated checks / 分流功能开发机验证与未运行的隔离检查 |
| [Routing rule limit validation](ROUTING_LIMIT_VALIDATION.md) | 4096 rules per kind, payload sizes, Android handoff, checks and unavailable device validation / 规则上限、载荷大小、Android 跨进程交接、检查与未运行的设备验收 |
| [GUI development](../apps/usque_gui/README.md) | Editing workflows and native UI conventions / 界面交互与布局约定 |
| [Android TV input validation](ANDROID_TV_INPUT_VALIDATION.md) | D-pad editing, Back handling, automated checks and unavailable device validation / 方向键编辑、返回处理、自动化检查与未运行的设备验收 |
| [Linux and WSL development](LINUX_DEVELOPMENT.md) | Native tools, debug UI preview, hot reload and checks / Linux 工具、模拟界面预览、热重载与检查 |
| [Linux TUN repair validation](LINUX_TUN_REPAIR_VALIDATION.md) | Failure evidence, kernel egress selection, safe checks and pending VM acceptance / 失败证据、内核出口选择、安全检查与待运行的 VM 验收 |
| [Linux DNS and startup repair validation](LINUX_DNS_STARTUP_VALIDATION.md) | NetworkManager IPv6 snapshot, responsive startup, regression results and pending physical Debian acceptance / NetworkManager IPv6 快照、启动响应、回归结果与待运行的 Debian 实机验收 |
| [Firefox IP Protection helper consent and loopback tests](FIREFOX_IP_PROTECTION_CONSENT.md) | WARP handshake only. Risk notice available. Native sign-in unavailable. Arman and Guardian review / 仅限 WARP 握手，风险说明已开放，原生登录暂不可用。含 Arman 与 Guardian 调研及本地测试 |
| [Proton VPN native validation](PROTON_VPN_NATIVE_VALIDATION.md) | Native checks/evidence template and separate live acceptance status / 原生检查与证据模板、独立实网验收状态 |
| [Proton VPN PoC plan](PROTON_VPN_POC_PLAN.md) | Control-plane experiment scope and acceptance / 控制面实验范围与验收计划 |
| [Proton VPN PoC CLI](../tool/proton_poc/README.md) | Standalone local CLI, locked dependencies and privacy boundaries / 独立本地 CLI、固定依赖和隐私边界 |
| [Proton VPN protocol contract](PROTON_VPN_PROTOCOL.md) | Pinned authentication, challenge, certificate and node reference / 固定版本的认证、验证、证书及节点协议参考 |
| [Proton VPN PoC validation](PROTON_VPN_POC_VALIDATION.md) | Implementation, offline checks, rejected guest attempt and untested account path / 实现、离线检查、游客请求被拒及未实测账号路径 |
| [Country flags](COUNTRY_FLAGS.md) | Bundled assets, attribution and update checks / 内置旗帜资源、来源与更新检查 |
| [Release process](RELEASE.md) | Candidate preparation, approval, signing, and publication / 候选包、审批、签名与发布 |
| [v0.3.4 readiness review](RELEASE_V0.3.4_READINESS.md) | Candidate versions, verified engine reuse and release gates / 候选版本、已验证引擎复用与发布门禁 |
| [v0.3.3 readiness review](RELEASE_V0.3.3_READINESS.md) | Published stable release preparation, version contract and gates / 已发布正式版的准备、版本合同与门禁 |
| [v0.3.3-beta.1 readiness review](RELEASE_V0.3.3-beta.1_READINESS.md) | Three-platform prerelease, exact release-branch gates and validation limits / 三端预发布、精确发布分支门禁及验证边界 |
| [v0.3.3-beta.2 readiness review](RELEASE_V0.3.3-beta.2_READINESS.md) | Recovery, Linux startup and Proton verification candidate review / 恢复、Linux 启动与 Proton 验证候选审查 |
| [v0.3.2 readiness review](RELEASE_V0.3.2_READINESS.md) | Baseline and final-candidate evidence, schema-26/journal-6 compatibility and release gates / 基线与最终候选证据、schema 26／日志 6 兼容性及发布门禁 |
| [v0.3.1 readiness review](RELEASE_V0.3.1_READINESS.md) | Documentation checks, planned version synchronization, schema-24 upgrade limits and remaining release requirements / 文档检查、版本同步计划、schema 24 升级限制与发布待办 |
| [Flutter release symbols](FLUTTER_SYMBOLS.md) | Separate and archive matching Dart symbols; restore stack traces / 分离、归档 Dart 符号与还原堆栈 |
| [Windows Flutter rendering and timer repair](FLUTTER_WINDOWS_TIMER.md) | Automatic software rendering, timer rearming, pinned source build and regressions / 软件渲染自动回退、定时器重排、固定版本源码构建与回归测试 |
| [Code signing policy](CODE_SIGNING.md) | Official identities, key handling, and rotation / 官方签名身份、密钥管理与轮换 |
| [GitHub governance](GITHUB_GOVERNANCE.md) | Repository checks, permissions, and maintainer rules / 仓库检查、权限与维护规则 |
| [Reliability testing](RELIABILITY_TESTING.md) | Deterministic checks, isolated environments, and result requirements / 确定性检查、隔离环境与结果要求 |
| [Network-quality rollback](network-quality-rollback.md) | Reviewed build-only rollback and regression requirements / 构建级回滚及回归验证 |
| [Diagnostics refactor plan](diagnostics-refactor-plan.md) | Evidence contracts, implementation batches and validation record / 诊断证据契约、重构步骤与验证记录 |
| [Windows setup UI refactor plan](windows-setup-refactor-plan.md) | Progress presentation rules, design decisions, batches and validation boundary / 进度呈现规则、设计决定、分批计划与验证边界 |

Read the [Code of Conduct](../CODE_OF_CONDUCT.md) before participating and follow
[Contributing](../CONTRIBUTING.md) for safety rules and required checks.
Publication and optional protected-runner validation are explained in
[Release process](RELEASE.md#runner-isolation-boundary).

## Technical reference / 技术规范

| Document | Read it for / 用途 |
| --- | --- |
| [Reliability invariants](reliability-invariants.md) | Append-only invariant identifiers and safety properties / 不可复用的标识与安全属性 |
| [Memory management](MEMORY_IMPLEMENTATION.md) | Resource lifetimes, cache limits and regression checks / 资源回收、缓存上限与回归检查 |
| [Network-quality metrics](network-quality-metrics.md) | Availability, counters, queue bounds, RTT, and PMTU / 指标语义与资源边界 |
| [Network-quality IPC](network-quality-ipc.md) | Wire fields, compatibility, event coalescing, and UI samples / 协议字段、兼容性与采样 |
| [Diagnostics and observability](diagnostics-observability.md) | Evidence sources, session recovery, retained timelines, logging and export limits / 证据来源、会话恢复、保留时间线、日志与导出限制 |
| [H3 path infrastructure](h3-path-infrastructure.md) | Socket ownership, exact generations, and migration / 路径所有权、网络代次与迁移 |
| [H3 client reliability](h3-client-reliability.md) | Receive handling, fragmentation policy, GOAWAY, and recovery / 接收、分片策略与恢复 |
| [HTTP/3 congestion control](congestion-control.md) | Algorithm selection, deferred session settings, and BBRv3 / 算法选择、延迟生效与 BBRv3 |
| [QUIC UDP socket buffers](UDP_RECEIVE_BUFFER.md) | Windows/Android receive/send buffer defaults, OS readback, diagnostic fields and evidence limits / 共用收发缓冲默认值、实际回读与证据边界 |
| [Network settings](NETWORK_SETTINGS.md) | Field updates, saved settings and active-session changes / 字段修改、设置保存与会话生效规则 |
| [Windows lifecycle](windows-lifecycle.md) | Service recovery, upgrade ordering and quiet uninstall / 服务恢复、升级顺序与静默卸载 |
| [Direct DNS threat model](direct-dns-threat-model.md) | Scoped trust boundaries, assumptions, and review evidence / 专题信任边界、假设与审查依据 |
| [WARP WireGuard upstream](WARP_WIREGUARD_UPSTREAM.md) | Pinned wgcf reference, registration contract and notice / 固定的上游版本、注册协议与许可声明 |

Use these pages when changing an implementation. Keep behavior descriptions in
sync with executable sources, preserve protobuf numbers and invariant identifiers,
and retain fail-closed checks. Scoped reviews identify the version they examined;
they do not establish performance or leak results for later versions.

Common terms in these references:

| Term | Meaning / 含义 |
| --- | --- |
| Runtime Profile | The connection's account identity and effective settings; shared network preferences are not per-account settings / 连接使用的账号身份和设置副本；共享网络设置不属于单个账号 |
| Data plane | The mechanism carrying application traffic, such as CONNECT-IP or L4 / 承载应用流量的方式，例如 CONNECT-IP 或 L4 |
| Generation / epoch | A version of network, session or process state, used to reject results from an older state / 网络、会话或进程状态的版本号，用于拒绝旧状态返回的结果 |
| Lease | Tracked ownership of a resource or permission that must be released or recovered / 需要释放或恢复的资源使用权 |
| Fail closed | Refuse an operation or traffic when its safety conditions cannot be confirmed / 无法确认安全条件时拒绝操作或流量 |

## Historical records / 历史记录

| Record | Scope / 范围 |
| --- | --- |
| [quiche 0.30.2 upgrade](QUICHE_0_30_2_VALIDATION.md) | RESET_STREAM ACK investigation, loopback controls and BBRv3 counter migration / RESET_STREAM 确认包排查、回环对照与 BBRv3 计数迁移 |
| [quiche 0.30.1 upgrade](QUICHE_UPGRADE_VALIDATION.md) | Rebased transport patches, dependency constraints, local checks and unrun platform/lab validation / 传输补丁迁移、依赖约束、本地检查与未运行的平台和隔离验证 |
| [Dependency upgrade validation](DEPENDENCY_UPGRADE_VALIDATION.md) | Netstack, OpenVPN, trust roots and Flutter dependencies; JNI lifecycle adaptation and local checks / 网络栈、OpenVPN、根证书与 Flutter 依赖升级，JNI 生命周期适配及本地验证 |
| [Linux implementation validation](LINUX_IMPLEMENTATION_VALIDATION.md) | Local Linux source/build checks, cross-platform regressions and explicitly unavailable native acceptance / Linux 本地源码与构建检查、跨平台回归及未运行的原生验收 |
| [Upstream v5 compatibility](UPSTREAM_V5_VALIDATION.md) | Hybrid key exchange, P-384 devices, SOCKS5 UDP regressions and validation limits / 后量子混合密钥交换、P-384 设备密钥及 SOCKS5 UDP 回归测试与验证范围 |
| [Upstream transport fixes](UPSTREAM_TRANSPORT_VALIDATION.md) | ICMP saturation and TCP packet-budget regressions, safe checks and isolated-test limits / ICMP 拥塞、TCP 包预算回归、安全检查与隔离测试边界 |
| [Chrome ClientHello compatibility](CHROME_FINGERPRINT_VALIDATION.md) | Explicit H2/H3 WARP handshake and CONNECT-IP experiment, profile limits and validation / H2、H3 指纹握手与 CONNECT-IP 实测、指纹范围与验证 |
| [Chrome 155 WARP signature negotiation](CHROME155_WARP_VALIDATION.md) | Default/131/155 H2/H3/L4 comparison and observed certificate/signature algorithms / 默认、131、155 在 H2/H3/L4 的对照及服务端证书与签名算法实测 |
| [TLS fingerprint implementation validation](TLS_FINGERPRINT_IMPLEMENTATION_VALIDATION.md) | Production setting, parser/authentication checks, native builds and unavailable isolated checks / 正式设置实现、解析与认证检查、原生编译及未运行的隔离验证 |
| [L4 Chrome fingerprint validation](L4_CHROME_FINGERPRINT_VALIDATION.md) | Consumer L4 CONNECT and verified HTTPS with Default/Chrome, normal and no-AES processes / 默认与 Chrome 指纹在正常及无 AES 进程中的 L4 CONNECT 和 HTTPS 实测 |
| [Implementation baseline](implementation-baseline.md) | PR-00 source, toolchain, and unavailable-lab baseline / PR-00 基线 |
| [v0.3.0 readiness review](RELEASE_V0.3.0_READINESS.md) | Historical preparation review with its original source, checks and unavailable evidence / 保留当时源码、检查与缺失证据的历史发布准备审查 |
| [MASQUE performance candidates](MASQUE_PERFORMANCE_VALIDATION.md) | Staged source candidates, checks, and unmeasured device results / 分阶段候选、检查与待测设备结果 |
| [Memory investigation, 2026-12-16](MEMORY_INVESTIGATION_2026-12-16.md) | Connection lifetimes, Android observations, Flutter heap and implementation plan / 连接回收、Android 观察、Flutter 堆与分阶段实施方案 |
| [Memory optimization study](MEMORY_OPTIMIZATION.md) | Windows allocation experiments, Android settings, GEO reuse, TCP buffers and validation plan / 内存占用实测、优化顺序与验证方案 |
| [Network-quality acceptance](network-quality-acceptance.md) | PR-01–PR-12 implementation and test matrix, with later correction notice / 阶段验收及后续更正 |
| [PMTU review and fixes](pmtu-path-fixes.md) | Candidate-specific defects, corrections, and regression results / 特定候选版本的修复记录 |
| [Package size optimization](PACKAGE_SIZE_OPTIMIZATION.md) | Six-batch changes, exact package/payload measurements and validation limits / 分批优化、包体与载荷实测及验证限制 |
| [Native size experiments](NATIVE_SIZE_EXPERIMENTS.md) | Compiler candidates, paired local measurements and retained defaults / 编译候选、配对本地测量与保留默认值 |
| [Receive-buffer experiments](RECEIVE_BUFFER_EXPERIMENTS.md) | Retired Android A/B builds and production-default validation / 已结束的安卓对照试验与默认值验证记录 |
| [Initial L4 validation](L4_VALIDATION.md) | Initial implementation checks and unavailable environments / 初始实现检查与未运行项目 |
| [L4 backpressure fix](L4_BACKPRESSURE_FIX.md) | Reproduced stalls, stop handling and regression results / 阻塞复现、停止处理与回归结果 |
| [L4 download optimization](L4_DOWNLOAD_OPTIMIZATION.md) | Copy/allocation changes and their original measurements / 拷贝、分配优化及当时的检查记录 |
| [VPN Gate validation](VPN_GATE_VALIDATION.md) | Local implementation and follow-up checks / 本地实现与后续修复检查 |
| [Chain proxy validation](CHAIN_PROXY_VALIDATION.md) | Native builds, protocol/UI tests and size comparisons / 原生编译、协议与界面测试、体积对照 |
| [Chain proxy fixes](CHAIN_PROXY_FIX_VALIDATION.md) | Import, DNS, queues, authentication, multiple endpoints and candidate-specific regressions / 导入、DNS、队列、认证、多端点修复与回归 |
| [Android per-app routing validation](ANDROID_PER_APP_VALIDATION.md) | Off/Bypass/Proxy-only modes, hosted emulator acceptance and unavailable device checks / 分应用三种模式、托管模拟器验收与未运行的实机检查 |
| [Custom bypass validation](BYPASS_SETTINGS_VALIDATION.md) | Custom target routing, configuration compatibility, editor checks and unavailable isolated validation / 自定义目标分流、兼容性、编辑器检查及未执行的隔离验证 |
| [Windows setup validation](WINDOWS_SETUP_VALIDATION.md) | Native setup/uninstall implementation, local checks and unavailable isolated validation / 原生安装与卸载、已执行检查与未运行的隔离验证 |
| [Continuous connection validation](CONTINUOUS_CONNECTION_VALIDATION.md) | Recovery workstation checks, deterministic evidence and unavailable isolated validation / 持续连接的开发机检查、确定性恢复证据与未运行的隔离验证 |
| [Chain DNS follow-up](CHAIN_DNS_VALIDATION.md) | DNS receive cancellation, TCP alternatives, and explicitly authorized SOCKS-only measurements / DNS 接收竞态、TCP 备用及无 TUN 代理实测 |
| [WARP WireGuard validation](WARP_WIREGUARD_VALIDATION.md) | Discovery, storage, platform checks and artifact sizes / 扫描、存储、平台检查与产物体积 |
| [WARP WireGuard registration fix](WARP_WIREGUARD_REGISTRATION_FIX.md) | wgcf registration compatibility, endpoint parsing, disconnected tasks and regression results / 注册兼容、端点解析、未连接任务与回归验证 |
| [WARP single-port scan](WARP_WIREGUARD_SCAN_VALIDATION.md) | One port per IP, saved-job compatibility, overlapping HTTPS and validation limits / 每 IP 单端口、任务兼容、并行 HTTPS 与验证边界 |
| [Brand migration validation](LOGO_MIGRATION_VALIDATION.md) | Shared master, themed logos, platform icons, visual review and unavailable checks / 统一母版、主题 Logo、平台图标、视觉审阅与未运行检查 |
| [Automatic endpoint validation](AUTOMATIC_ENDPOINTS_VALIDATION.md) | Pool selection, concurrent startup, native authorization, UI checks and unavailable live validation / 端点池、并发连接、原生授权、界面检查与未运行的实网验证 |
| [Zero Trust endpoint editing validation](ZERO_TRUST_ENDPOINTS_VALIDATION.md) | Risk confirmation, account overrides, registration reset, platform checks and unavailable live validation / 风险确认、账号地址覆盖、注册地址恢复、平台检查与未运行的实网验证 |

Historical results apply only to the recorded candidate and environment. Some
records identify a baseline plus uncommitted work rather than a reproducible
source snapshot; those limits are stated in the record. Keep the original test
counts and `not_run` statuses. Record later runs separately with their exact
candidate and environment.

## Upstream references / 上游资料

The [sanitized fixtures](../oracle/fixtures/README.md) explain the interoperability
inputs. The [Go README](../oracle/go/README.md) and
[research notes](../oracle/go/RESEARCH.md) belong to the frozen upstream client,
not this GUI product; their CLI commands and platform claims do not define
Usque app behavior.

Third-party source and license notices remain with their components. Local
changes are recorded separately for
[quiche](../third_party/quiche-0.30.2/USQUE-PATCH.md),
[boring-sys](../third_party/boring-sys-4.22.0/USQUE-PATCH.md),
[smoltcp integration](../third_party/ts_netstack_smoltcp-0.7.1/PATCHES.md), and
[Wintun provenance](../third_party/wintun-0.14.1/SOURCE.md).
Do not rewrite frozen upstream documents as product instructions.

---

WARP is a trademark and/or registered trademark of Cloudflare, Inc. in the United States and other jurisdictions.
