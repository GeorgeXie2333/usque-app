# Firefox IP Protection 握手辅助节点｜知情同意协议与确认流程

**协议草案 v0.2 · 2026-12-28 · 风险说明已开放，原生登录暂不可用**

**usque-app 未获得 Mozilla 授权。若你选择通过 usque-app 使用 Mozilla 服务，须自行承担账号受限、额度消耗和服务中断等风险。**

打开 **代理 → WARP 出口地区 → 指定节点 → Firefox IP Protection** 可查看风险说明。首次设置时，节点来源列表也会显示该入口。
当前版本只提供说明和政策链接，没有登录、授权或连接按钮。查看说明不会联系 Mozilla、使用代理、消耗额度或保存同意记录。
只有主动点击外部链接才会打开浏览器。关闭弹窗即可返回，已有连接和设置不变。

下文第一、二部分描述拟议的授权流程，目前仅供本地模拟验证。第三部分记录实现和验证范围。
草案仅涉及 [WARP 出口地区](WARP_EXIT_REGION.md)的原生临时辅助节点。现有的本地 SOCKS5 功能、普通 WARP 和其他节点不受影响。

[Mozilla 账号开发文档](https://mozilla.github.io/ecosystem-platform/)目前将服务对象限定在 Mozilla 内部客户端。
在 Usque 核实获准使用的客户端身份、授权方式和代理用途之前，原生登录与代理连接保持关闭。
用户同意只代表本人同意本次操作，不能替代 Mozilla 对客户端的接入许可。

## 一、拟向用户展示的知情同意协议

### 你可以自行决定是否使用

**usque-app 未获得 Mozilla 授权。** 此可选功能由 Usque 独立开发和维护。若你选择使用 Mozilla 服务，须自行承担账号受限、额度消耗和服务中断等风险。
该功能拟使用 Firefox 内置 IP 保护服务的代理节点，帮助 Cloudflare WARP 在你选择的地区建立连接。
Mozilla 提供账号和代理服务，Usque 负责客户端的接入与技术支持。
你可以拒绝或取消，继续使用普通 WARP 或其他可用节点。

你将分别决定是否允许 Usque 核验 Mozilla 账号，以及是否允许所选节点协助**本次连接**。
完成账号验证后，仍需你单独确认才能使用代理。下次使用时会重新询问。

### 谁负责什么

| 参与方 | 负责的事项 | 风险与限制 |
| --- | --- | --- |
| 你 | 只使用有权使用的账号，保护登录信息，遵守适用的服务条款和当地规定，自行选择是否继续。 | 即使连接失败，尝试也可能消耗额度。你可能需要再次验证身份，也可能遇到限流、地区限制或服务访问被暂停。 |
| Usque 项目 | 核实接入许可，如实说明连接路径，保护凭证，限制请求用途，响应撤回并清理临时数据。 | 接入错误可能导致凭证暴露、流量走错路径或连接中断。项目方负责防范和修复自身实现问题。若接入条件不再满足，项目方应停用此功能。 |
| Mozilla | 按其条款管理账号、使用资格、授权和额度，按其隐私声明处理服务数据。 | Mozilla 面临账号被盗用、代理服务被滥用和异常流量带来的风险，可按其政策要求验证、限制或暂停访问。Usque 无权解除这些限制。 |

你同意的是下述具体操作。你仍保留依法享有的权利，Usque 仍须对自身的数据处理和软件行为负责。
本协议不会替 Mozilla 作出承诺，也不会变更你与 Mozilla 之间的条款。

### 哪些数据会发给谁

1. **核验账号时**，你在 Mozilla 的页面完成登录和验证。Mozilla 会处理账号、授权及必要的网络和设备信息。
   Usque 接收本次授权结果，用短期令牌向 Mozilla 的 Guardian 服务查询使用资格和剩余额度，并获取可选节点列表。
   Usque 不要求你在应用内输入 Mozilla 密码或验证码，也不会读取 Firefox 的登录记录。
2. **协助握手前**，Usque 会再次征求你的同意。确认后，Usque 才会向 Guardian 申请短期代理凭证，
   并向选定的 Fastly 代理节点出示该凭证。登录和连接代理都可能在 WARP 保护建立前发生，本地网络可能看到你连接了哪些服务。
   代理可见来源公网 IP、目标 WARP 端点的 IP 和端口、连接时间及流量大小。
   它只转发建立 WARP 所需的加密数据包。Usque 不向它提供 WARP 私钥、Mozilla 账号登录令牌或应用流量。
3. **迁移到直连时**，Cloudflare 看到的连接来源从辅助节点变为本机网络的公网 IP。
   Usque 关闭辅助通道，用同一条会话直接连接 Cloudflare。只有直连路径通过验证后才放行 WARP 流量。
   原有分流规则仍生效。Usque 无法保证第三方服务持续可用，也无法保证实际 WARP 出口与所选地区一致。
   直连 HTTP/3 受阻时，握手成功后仍可能断开。

账号和代理服务可能在你所在地区以外处理数据。Usque 仅在本机内存中保留本次操作所需的临时凭证和同意记录，
操作结束时清除。Usque 不将凭证、账号标识或同意记录写入日志、诊断报告、配置导出或遥测。
浏览器的登录状态和服务方已收到的数据由各自的设置及政策管理。

### 如何拒绝、撤回和求助

- 选择**取消**，本次操作到此结束。开始连接后、迁移完成前，可在连接进度中选择**撤回并停止**。
  Usque 会停止本次尝试，关闭相关通道并清除本机临时凭证。已发出的请求无法收回，已消耗的额度可能无法退还。
- 迁移完成后，Usque 使用此辅助节点的本次权限自动失效。若也要结束当前 WARP 会话，请选择**断开连接**。
  你可在 [Mozilla 账号的已连接服务](https://support.mozilla.org/en-US/kb/fxa-managing-devices)中检查相关会话。
  清除本机凭证不会删除 Mozilla 账号，也不代表服务端授权已撤销。
- 账号、资格或额度问题请联系 [Mozilla 支持](https://support.mozilla.org/)。
  怀疑 Usque 泄露凭证或流量时，请按[安全报告流程](../SECURITY.md)私下报告，避免在公开 Issue 中粘贴账号、令牌或原始日志。

继续前可查阅 [Mozilla 账号服务条款](https://www.mozilla.org/en-US/about/legal/terms/services/)、
[可接受使用政策](https://www.mozilla.org/en-US/about/legal/acceptable-use/)、
[Mozilla 账号隐私声明](https://www.mozilla.org/en-US/privacy/mozilla-accounts/)和
[Firefox 隐私声明](https://www.mozilla.org/en-US/privacy/firefox/)。
Firefox 隐私声明描述的是浏览器内的服务。Usque 的额外操作范围以上文所述为准。

## 二、客户端确认流程

### 第一次确认 · 联系 Mozilla

以下确认流程只在配有模拟客户端的测试中可用。
首屏展示独立项目身份、登录时的网络可见性、账号限制风险、完整协议和上述政策链接。
无需登录即可在本机阅读协议。外部链接仅在用户主动选择时交给浏览器打开。

> **允许 Usque 联系 Mozilla 吗？**
>
> **usque-app 未获得 Mozilla 授权。若你选择通过 usque-app 使用 Mozilla 服务，须自行承担账号受限、额度消耗和服务中断等风险。**
>
> 继续后将打开 Mozilla 登录页。登录可能在 WARP 保护建立前发生。Usque 会检查账号资格和额度并获取节点列表，暂不连接辅助节点。
>
> ☐ 我已知悉 usque-app 未获授权，并自愿承担上述风险。我有权使用此账号，同意本次核验资格、查询额度并获取节点列表。
>
> **取消**　　**同意并前往 Mozilla**

只有勾选并点击继续后才能发起授权。拒绝、关闭登录页、验证失败或授权超时均结束流程。
仅接受与当前操作匹配的官方授权结果。不得冒用 Firefox 客户端身份、提取既有会话或绕过账号和地区限制。
若服务要求将资格查询和代理凭证签发合并，须先调整披露和确认时机，不能提前取用凭证。

### 第二次确认 · 使用指定节点

授权成功后，由用户选择节点。确认页显示脱敏账号、节点运营方、所选地区、目标 WARP 端点、
实际连接路径、额度影响和授权有效期。无法取得剩余额度时标注“额度未知”。
若需要重建当前连接，须事先说明现有流量可能短暂中断。

> **仅允许此节点协助本次 WARP 连接吗？**
>
> Usque 将直接连接 Fastly。该节点可见你的公网 IP 和目标 WARP 端点。尝试可能消耗账号额度，
> 也可能因直连 HTTP/3 受限而失败。辅助节点只参与握手，应用流量不会经过它。
>
> ☐ 我已核对账号和节点，同意 Usque 申请代理凭证并仅用于本次握手。
>
> **取消**　　**仅本次允许并连接**

两个确认框均默认未勾选。勾选前禁用对应的继续按钮，取消始终可用。确认页上的返回、关闭窗口和 Esc
与取消效果相同。打开协议、滚动到底、完成登录、曾看过出口说明或导入配置都不能代替确认。

### 同意的范围与失效条件

- **默认关闭，仅允许一次手动发起的前台连接尝试。** Smart 选点、后台刷新、开机连接、场景、
  自动重连和并发候选均不能代替用户选用此来源。未来若支持长期保存或自动使用，须独立说明范围、频率和撤回方式，并另行征得同意。
- **原生引擎负责复核。** 将两次决定与当前设备会话、协议版本和操作编号关联。
  第二次决定还须绑定账号、所选节点、目标端点及当前网络。发起请求和接受异步结果时都要校验。
  授权缺失、过期、进程重启或网络切换时停止操作。重复提交不能发起额外请求。
  更换账号，或接收方、数据用途、保存期限等协议内容发生实质变化时，从第一次确认重新开始。
  仅在连接前更换节点或端点，且账号核验仍有效时，重新展示第二次确认。
- **失败后停止本次尝试。** 资格被拒、额度耗尽、服务限流、代理失败或迁移失败时说明失败阶段。
  不自动换账号、改用其他服务、扩大直连权限或绕过系统保护。用户可另行选择默认 WARP。
- **撤回立即生效。** 先使本次授权失效，再取消请求、关闭连接并清除临时数据。迟到的回调不得恢复授权。
  若提供远端撤销操作，单独说明请求对象及结果。远端结果未知时显示“本机已清除，远端撤销未确认”。
  本机清理未完成时明确提示，禁止报告成功。

### 验收场景

| 场景 | 应观察到的结果 |
| --- | --- |
| 接入许可未核实，或首次打开后取消 | Usque 不为此功能发起 DNS 查询、账号请求、目录预取或代理探测。其他出口仍可用。 |
| 已登录，在第二次确认前取消 | 不申请代理凭证，不连接 Fastly 辅助节点，不改动现有 WARP 会话，清除本次临时数据。 |
| 在确认后切换账号、节点、网络或导入旧场景 | 旧确认不能触发新请求。界面提示需要重新核对的内容。 |
| 握手中撤回，随后收到成功回调 | 原操作无法恢复，通道关闭，无后台重试。远端撤销失败时不误报成功。 |
| 握手成功，直连路径未通过验证 | 不经辅助节点继续转发应用流量，明确区分迁移失败与账号失败。 |
| 迁移成功后重启或重连 | 原辅助通道和授权已释放，无法静默复用。日志、诊断和导出中无敏感信息。 |

评审时须对照 [Firefox IP Protection 组件说明](https://source.firefox.dev/docs/toolkit/ipprotection/Components.html)
和 [Fastly 的代理架构说明](https://quic.fastly.com/blog/we-built-proxy-behind-firefoxs-new-built-in-vpn-heres-how-it-works)
核对实际服务方、数据接收方及调用顺序。实际服务接入前还须复核完整协议、各语言的提示文案和隐私披露。

## 三、开发与本地验证

### Arman VPN 的实现与 Usque 的取舍

以下对照基于 [Arman VPN v1.0.24](https://github.com/armanlife/arman-vpn-client/releases/tag/v1.0.24)
的[认证说明](https://github.com/armanlife/arman-vpn-client/blob/v1.0.24/core/doc/AUTHENTICATION.md)和源码。
本次仅做源码审阅和本地模拟，未用真实账号验证。Arman 的实现不能证明其他项目已获准接入。

| 阶段 | Arman VPN 的行为 | usque-app 的实现边界 |
| --- | --- | --- |
| [Mozilla 账号登录](https://github.com/armanlife/arman-vpn-client/blob/v1.0.24/core/internal/service/signin_flow.go#L255-L451) | 直接登录由客户端处理账号、密码和验证步骤，加密保存密码供用户再次登录。内嵌浏览器路径由页面处理验证，核心收到临时登录会话并等待确认，不保存密码。 | 只接受与本次操作匹配的模拟登录结果。不读取 Firefox 会话，不索取密码、验证码或浏览器凭证。 |
| [OAuth 授权](https://github.com/armanlife/arman-vpn-client/blob/v1.0.24/core/internal/fxa/fxa.go#L431-L443) | 使用 Firefox 的客户端身份请求离线授权，保存访问令牌和刷新令牌。兑换后尝试结束临时登录会话。 | 不复用 Firefox 的客户端身份。只在内存中持有单次操作的短期账号令牌，不申请离线授权。真实登录须另行核实获准的客户端身份、系统浏览器回调和使用范围。 |
| [Guardian 资格和额度](https://github.com/armanlife/arman-vpn-client/blob/v1.0.24/core/internal/guardian/guardian.go#L120-L230) | 可查询资格，通过 `HEAD` 读取额度。手动刷新额度遇到 403 时可能改用会签发凭证的 `GET`。 | 第一阶段只读。拒绝、响应矛盾或提前返回代理凭证都停止。缺少额度时显示未知，明确为零时停止。 |
| [Guardian 签发](https://github.com/armanlife/arman-vpn-client/blob/v1.0.24/core/internal/guardian/guardian.go#L51-L116)和[错误恢复](https://github.com/armanlife/arman-vpn-client/blob/v1.0.24/core/internal/proxy/proxypass.go#L108-L148) | 通过账号访问令牌获取短期 ProxyPass。遇到 401 可刷新令牌，403 可尝试激活服务。 | 第二次确认后只申请一次，重新检查额度和凭证有效期。拒绝、限流或地区不可用时停止，不激活服务、不刷新令牌、不换账号。 |
| [代理连接](https://github.com/armanlife/arman-vpn-client/blob/v1.0.24/core/internal/proxy/udp_h2.go#L405-L429) | 用 ProxyPass 向代理发起 HTTP/2 CONNECT-UDP。 | 账号令牌在拨号前释放。只有短期代理凭证可以发给选定的模拟节点，只允许访问已确认的 WARP 端点。 |

两种授权的作用不同。账号登录成功只表示通过身份核验，能否使用代理仍取决于 Guardian 的资格、额度和凭证签发结果。
据 [Mozilla 支持人员的说明](https://support.mozilla.org/en-US/questions/1616989)，Mozilla 曾为调查未经授权的第三方应用可能存在的滥用行为而短暂中断访问。
这条说明没有点名 Arman，也不能据此判断某个账号会受何种处理。

### 可执行范围

- [Flutter 界面](../apps/usque_gui/lib/widgets/firefox_region_dialog.dart)在首次设置及 WARP 手动选点时显示入口。
  正式桌面及 Android 客户端只显示“原生登录暂不可用”和风险说明，不创建授权操作。
  仅测试客户端实现 [FirefoxRegionClient](../apps/usque_gui/lib/services/firefox_region_client.dart)，模拟授权要求当前连接已断开。
  本机测试通过测试客户端驱动两次确认，不提供生产开关、真实账号登录页或凭证导入口。
- [Rust 握手实现](../crates/usque-transport/src/exit_region/firefox/mod.rs)与
  [Guardian 授权检查](../crates/usque-transport/src/exit_region/firefox/guardian.rs)使用协议版本 `2`，拒绝旧版确认。
  默认注册结果为空。测试替身在进程内模拟 Mozilla 和 Guardian，账号、额度和凭证均为合成数据。
  核验和选择最多占用 5 分钟，受临时授权有效期限制。提交后最多尝试 60 秒，不能延长原有效期。
  TLS 连接与 CONNECT-UDP 建立还须在代理凭证到期前完成。
  一次确认绑定一个账号、一个节点和一个已确定的 WARP IP 与端口，操作开始后不可复用。
- [HTTP/2 CONNECT-UDP](../crates/usque-transport/src/exit_region/firefox/udp.rs) 在经过验证的 TLS 通道内传输 QUIC 数据报。
  本地模拟只使用回环地址、测试证书和临时端口。WARP 接受 CONNECT-IP 后关闭辅助通道，
  同一条 HTTP/3 会话迁回本机 UDP，通过路径验证后才开始承载流量。最终出口由 WARP 会话查询。
- 仅允许单个明确的 WARP 端点。首版不与其他出口、分组出口、端点竞速、订阅、场景或自动重连叠加。
  Firefox 不属于链式代理类型。连接状态可携带来源名 `firefox`，不能从该名称还原授权。

### 在 Windows 上复现联测

使用 [贡献指南](../CONTRIBUTING.md)指定的 PowerShell、Rust 和 Flutter 工具链。
先验证 Flutter 版本并完成锁定依赖的获取。在仓库根目录运行以下命令。
从本次 Cargo 输出取得测试程序路径，避免误用其他构建留下的程序。

```powershell
$output = & ./tool/build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test -Package usque-transport 2>&1
if ($LASTEXITCODE -ne 0) { throw 'Rust tests failed' }
$line = $output | Select-String 'Running unittests .*\(([^()]*usque_transport-[a-f0-9]+\.exe)\)' | Select-Object -First 1
if (!$line) { throw 'Missing transport test binary' }
$fixture = (Resolve-Path -LiteralPath $line.Matches[0].Groups[1].Value).Path
Push-Location apps/usque_gui
try {
    flutter test --no-pub test/firefox_region_test.dart "--dart-define=USQUE_FIREFOX_TEST_BINARY=$fixture"
    if ($LASTEXITCODE -ne 0) { throw 'Flutter handshake test failed' }
} finally {
    Pop-Location
}
```

只有 [Flutter 测试](../apps/usque_gui/test/firefox_region_test.dart)读取该参数。它通过标准输入输出驱动
[Rust 测试进程](../crates/usque-transport/src/exit_region/firefox/tests.rs)中的 `flutter_handshake_fixture`。
普通 Rust 测试集跳过这个需要交互的用例，普通 Flutter 测试集运行独立的界面测试。
联测要求第二次确认与第一步返回的操作、节点及端点完全匹配。模拟节点标记为加拿大，测试 WARP 出口返回日本，
用于确认界面收到的是实际核验结果。测试结束时关闭会话。

### 本地验证记录

2026-12-28 在 Windows x64 上使用独立 Git 工作树验证。基线为 `d37ac539`，仅加入本次 Firefox 相关改动。
测试使用合成账号、私有证书和回环服务器。未启动系统 VPN，也未使用真实的 Mozilla、Fastly 或 WARP 服务。

| 检查 | 观察结果 |
| --- | --- |
| Rust 工作区测试 | 3351 项通过，17 项忽略。覆盖旧版同意、授权错配与过期、异常额度、Guardian 拒绝、账号令牌误用、网络变化、分帧、代理拒绝、同一条 QUIC 会话迁移及辅助通道清理。 |
| Flutter 与 Rust 联测 | 单独指定本次构建的测试程序后，15 项通过。其中 1 项通过测试管道驱动上述 Rust 交互用例。覆盖正式只读入口、未获授权声明、模拟两次确认、限流提示和撤回。 |
| Flutter 全套测试与金图 | Windows 上全套 2312 项通过，75 项跳过。单独运行 Windows 金图时 106 项通过，66 项跳过。两次统计有重叠。 |
| Android 本机检查 | arm64 Rust Clippy、Kotlin 格式检查与 Debug lint 通过。独立工作树的 JVM 测试 776 项通过、无跳过。包含仅允许单次手动状态、过滤模拟凭证的测试。 |

按[分项检查矩阵](../CONTRIBUTING.md)执行的命令及环境说明如下。

- Windows Rust 的 `cargo fmt --all --check` 通过。分别运行
  `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction clippy`、
  `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test` 和
  `& .\tool\build_windows_rust_release.ps1 -Variant x64-v2` 通过。沙箱内 `protoc` 报 Windows DLL 重定位错误，Clippy 和发布版编译在沙箱外重试通过。命名管道测试也在沙箱外完成。
- Flutter 3.44.7 的 `flutter @engineArguments pub get --enforce-lockfile`、
  `dart format --output=none --set-exit-if-changed lib test`、`flutter analyze --no-pub`、
  `flutter test --no-pub` 及 `flutter test --no-pub --tags golden` 通过。
  旧版引擎复用配方不匹配，按构建工作流还原匹配当前配方的 x64 引擎包。
  运行 `& ../../tool/prepare_windows_plugin_junctions.ps1 -FlutterProject .`、
  `flutter @engineArguments build windows --release --no-pub --split-debug-info=build/symbols/windows`
  和当前配方的 `flutter_windows_engine.py verify-staged` 通过。仅编译和核验 DLL。
- Android 的 `& ./tool/build_android_rust.ps1 -AbiFilter arm64-v8a -CargoAction clippy`、
  `flutter pub get --enforce-lockfile`、`flutter build apk --debug --config-only --no-pub`、
  `.\gradlew.bat --no-daemon :app:ktlintCheck` 和
  `.\gradlew.bat --no-daemon :app:testDebugUnitTest :app:lintDebug` 通过。
- `pwsh -NoProfile -File tool/check_source.ps1` **未通过**。Rust 格式与 Clippy、Dart 格式与分析、ktlint 和 Ruff 已完成。
  沙箱外的 Windows 软件限制策略拒绝加载 PSScriptAnalyzer 格式文件。保留原策略。
  单独运行 PSScriptAnalyzer 1.25.0 的项目规则与大小写检查（31 个脚本）、`buf lint`、
  `buf format --exit-code --diff`、`python tool/check_repository_policy.py` 和 `git diff --check` 通过。

真实 Mozilla 登录与回调、Guardian 服务授权、Fastly 实网互操作、不同地区的网络可用性、
系统 VPN、Kill Switch、平台状态恢复、Android 设备及 Linux 和 macOS 构建均为 `not_run`。
模拟凭证和测试管道不能用于正式接入。
