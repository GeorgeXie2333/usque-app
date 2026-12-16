# Usque 内存占用研究与优化顺序

研究于 2026-12-12，基线为 `dev` 分支的 `416e9ba028891b4d5e1ebefd54238e5af1495a7e`（0.4.0）。
本次在 Windows x64 上用合成数据做了函数级对照，未改变产品代码和默认参数。
下文的原型只用于验证思路。**目前没有整机空闲基线、真实代理吞吐或 Android 设备 PSS 数据，也没有证据证明应用存在持续泄漏。**

## 先按症状选择优化项

| 观察到的现象 | 先做什么 | 判断依据 |
| --- | --- | --- |
| Android 连接稳定，规则越多，分配和 GC 越频繁 | 保留每次设置观察，按变化发布，改用流式编码 | 8,192 条规则时，单次编码新增堆峰值从 40.25 降至 4.01 MiB。没有自定义规则时只差约 54 KiB |
| 桌面导出诊断时突然占用很高 | 生成摘要时跳过规则，按账户逐个投影 | 压力样本从 108.95 降至 0.88 MiB。只影响导出阶段 |
| 开启 GEO 后连接或反复打开规则页变重 | 在同一进程复用已验证的分类器，一次读取生成目录摘要 | 较大样本避免第二份 5.13 MiB 存活对象。少一次 Ads 解析主要降低累计分配 |
| 代理并发高，或流量结束后长期不回落 | 先查活动流、许可和空闲回收，再试 TCP 分档 | Windows 下减小缓冲有时会增加空闲工作集。普通 TUN 透传不能按代理套接字估算 |
| 未连接、最小化或托盘状态依然偏高 | 先拆分 GUI、Engine、Agent，再测首次展示和访问重页面的增量 | 以上压力样本不能解释空配置、无流量的常驻基线 |

**推荐实施顺序**是先提交可单独回归的诊断摘要和 Android 编码优化，再做 Android 事件合并、GEO 复用和流生命周期修复。TCP 参数与托盘架构单独评估。各行涉及不同阶段及进程，收益不可相加。

## 测量口径

- **新增堆峰值**为操作期间同时存活的 Rust 分配请求字节数的最高值减去操作前存量。**返回时存活**包含返回对象仍持有的容量。**累计申请**把每次成功申请计入，扩容计新尺寸，可远超峰值。均不包括分配器元数据、原生库内部、内核、JVM、Dart 和显存。
- 每个样本用独立的 Windows x64-v2 子进程，先建输入，再在系统分配器外用 `GlobalAlloc` 计数。每种主场景跑 5 轮，偶数轮反转顺序，报中位数。41 种主场景共 205 次，各场景的新增堆峰值在 5 轮内一致。输出校验在计量结束后进行。
- TCP 另做 9 种场景各 5 轮。用 [Windows 进程计数器](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex) 读取同一子进程的 `PrivateUsage`（私有提交量）和 `WorkingSetSize`（当前工作集），比较构造前、持有时、释放后。时点差值不能替代进程生命周期的峰值。
- MiB 和 KiB 按 1,024 进制。容量、累计申请量、堆峰值、私有提交量、工作集分别报告。这些离线样本不进入仓库的受保护性能报告。

## Android 服务的稳定状态开销

### 每次观察做了什么

[UsqueVpnService.kt](../apps/usque_gui/android/app/src/main/kotlin/io/github/georgexie2333/usque/UsqueVpnService.kt#L2390)
使用 1,000 ms 的采样节奏。成功取回原生快照后，[观察设置](../apps/usque_gui/android/app/src/main/kotlin/io/github/georgexie2333/usque/UsqueVpnService.kt#L2635)
发生在故障恢复之前。[ServiceSnapshotPublisher](../apps/usque_gui/android/app/src/main/kotlin/io/github/georgexie2333/usque/ServiceSnapshotPublisher.kt)
在没有 UI 客户端时也会做这一步。保存中、重新配置中、状态不确定等路径有额外守卫。

稳定连接通过守卫后，主线程为判断隧道状态、构造观察命令和确定 Kill Switch 状态多次解析 profile JSON。单线程执行器调用 JNI。
[Rust 的 Observe 分支](../crates/usque-android/src/network_settings.rs#L368) 在内容相同时仍调用 `advance()` 和 [encode](../crates/usque-android/src/network_settings.rs#L471)。
编码器先把完整状态转成 JSON 树，再用 Android 格式替换三个 profile，最后用 `json!(result).to_string()` 再次物化整棵树。

服务保存最新字符串，有客户端时逐个发送。超过 32 Ki 字符的结果使用 [一次性文件交接](../apps/usque_gui/android/app/src/main/kotlin/io/github/georgexie2333/usque/LargeIpcPayload.kt)。
[Flutter 按 epoch 和序号去重](../apps/usque_gui/lib/state/network_settings_controller.dart#L92)，新序号仍会进入 [设置接收逻辑](../apps/usque_gui/lib/state/app_controller.dart#L1043)。支持端点订阅时，`refresh(force: true)` 会跳过[合并及已知版本检查](../apps/usque_gui/lib/state/endpoint_subscriptions_controller.dart#L210)。

### 函数级对照

从当前源码提取 `encode`、`profile_value`、[android_profile_value](../crates/usque-android/src/lib.rs#L2786) 和 `listener_for_family`，链接当前 `usque-core`。用默认账户和 [largest_routing_settings](../crates/usque-core/src/config/routing.rs#L174) 的前 0、256、8,192 条规则，先规范化，再设置 shared、stored、applied 并调用 `advance()`。仅计编码，不含输入解析、状态更新和 JNI。表中三列峰值均为 MiB。

| 输入 | 输出字节 | 当前峰值 | 仅改为 `result.to_string()` | 流式原型 |
| --- | ---: | ---: | ---: | ---: |
| 默认，0 条 | 4,591 | 0.070 | 0.039 | 0.017 |
| 256 条 | 111,337 | 1.318 | 0.798 | 0.134 |
| 8,192 条 | 3,420,649 | 40.250 | 24.320 | 4.009 |
| 8,192 条，另有服务内部 target | 4,560,764 | 56.175 | 未测 | 8.009 |

三份最大规则时，单次分配和扩容请求从 **664,626 次降至 428 次**，累计申请从 62.25 降至 8.03 MiB。若每秒完成一次完整观察，单是结果字符串就约有 196 MiB/分钟的编码量。这个换算不代表内存每分钟增长 196 MiB。流式原型返回的字符串容量反而从 3.77 增至 4.00 MiB，优化主要在中间对象。

- **小改动**。直接序列化已有 `Value`。所测样本与当前输出逐字节一致，适合先落地。
- **进一步降低峰值**。用 `serde_json::Serializer` 和 `SerializeMap` 直接写状态元数据。逐个写 profile，沿用 Android 字段映射，只为小字段创建临时对象，`routing` 从原 profile 借用并直接写出。这样不用为每条规则建立多份 `Value`。流式原型与原函数逐个比较解析后的 JSON，覆盖有无 target、三个版本不同和部分 profile 为空。键顺序可能不同。生产实现还要验证字段白名单、缺省值、空值、回执、密码清除和私有 target 不跨到 GUI。
- **消除无变化的重复工作**。保留每次轻量观察、描述符有效性检查和恢复顺序。在安装或替换 profile 时解析并保存标志，使用配置代次、会话代次、应用令牌和确认状态判断是否需要重编码。仅合并同代且等价的普通观察，限制为一个正在处理、一个最新待处理。写入、失败、取消、重试、切换、恢复和首次订阅必须独立处理。保留持久化回执与运行时确认的区别。订阅目录按自身版本失效。
- **验收**。稳定连接 60 秒，分别有、无 UI 客户端，统计成功观察数、完整编码数、排队峰值和文件交接字节。目标是初次同步后无变化时零重复全量发布。重放[观察顺序测试](../apps/usque_gui/android/app/src/test/kotlin/io/github/georgexie2333/usque/ServiceSnapshotPublisherTest.kt)、最大规则、保存被拒、断线恢复和旧回复晚到。不能靠停止观察来实现这个目标。

## 桌面诊断摘要的峰值

[configuration_summary](../crates/usque-engine/src/maintenance.rs#L360) 先通过 [runtime_profiles](../crates/usque-core/src/config/mod.rs#L195)
构造所有账户的完整运行时配置，再提取非敏感摘要。[hydrate](../crates/usque-core/src/config/network.rs#L133) 会复制共享路由规则并执行[规范化](../crates/usque-core/src/config/mod.rs#L915)。摘要没有读取规则。

原型沿用[账户目录的处理方式](../crates/usque-android/src/lib.rs#L2729)，只克隆一次网络设置，在这个临时副本中将 `routing` 置为默认值，逐账户调用 `hydrate_for_tier`，保留原来的摘要字段。真实配置、验证及正在使用的策略均不变。

| 账户数 | 每份规则数 | 当前新增堆峰值 MiB | 原型峰值 MiB |
| ---: | ---: | ---: | ---: |
| 1 | 8,192 | 3.163 | 0.750 |
| 16 | 8,192 | 15.658 | 0.750 |
| 128 | 8,192 | 108.952 | 0.882 |
| 128 | 0 | 0.973 | 0.882 |

用 `AppConfig::validate` 检查输入，原函数和原型在上述样本中返回的 JSON 值完全相同。128 账户最大规则时，累计申请从 1,434.00 降至 1.66 MiB，两者返回时均仅剩约 0.44 MiB 摘要。**收益集中在导出的临时峰值**。未运行完整 ZIP 导出。落地时增加 Zero Trust 端点覆盖、不同账户等级、代理认证和敏感字段排除回归，禁止把整份 Profile 写进诊断。

## GEO 和 Ads 的重复工作

[保存配置](../crates/usque-core/src/storage.rs#L219) 在启用 GEO 时[使用缓存](../crates/usque-core/src/geo_rules.rs#L84)，
[缓存](../crates/usque-geo/src/cache.rs#L32) 以强 `Arc` 保留最近一份成功的分类器。
[连接策略](../crates/usque-transport/src/geo_direct.rs#L131) 走普通 `load` 后另建 `Arc`。同一进程既完成保存又建立连接时，两份相同分类器可能并存。若 Android 的 UI 和 `:vpn` 分别执行两步，进程间无法直接共享这个 `Arc`。

构造一个国家、4,096 个连续 IPv4 /24 前缀，GeoSite 使用 N 条该国后缀、N/2 条广告后缀及 2N 条未选分类后缀。每个分类内依次用 `h000000.sample.test` 等合成名称。N 为 10,000 和 100,000 时目录分别为 875,046 和 8,750,048 字节。先调用 `load_cached` 并释放调用方引用，再计第二次调用。两种路径均检查域名与 IP 匹配，并核对指针是否复用。

| 选中后缀数 | 重新解析峰值 MiB | 命中缓存峰值 MiB | 重新解析多留的堆 MiB | 命中时新增存活 MiB |
| ---: | ---: | ---: | ---: | ---: |
| 10,000 | 3.976 | 0.874 | 0.762 | 0 |
| 100,000 | 34.455 | 8.384 | 5.127 | 0 |

**实施方式**。先检查已有缓存能否命中，命中则复用，未命中的仅会话调用不要再增加一份常驻强引用。单纯把所有 `load` 改成 `load_cached` 会改变首次连接后的保留期。保留[内容指纹和验证契约](NETWORK_SETTINGS.md)，包括每次读取、文件类型、目录存在性、国家及顺序、完整 SHA-256 和当前 DNS 检查。缓存命中仍读入源文件，解释了表中的 8.38 MiB。可再试分块哈希，但解析必须针对同一份已验证字节。更新中旧会话继续持有旧代，失败不能错误放行。

**查看目录**也有独立开销。[桌面](../crates/usque-engine/src/lib.rs#L2058) 和 [Android](../crates/usque-android/src/lib.rs#L2659) 在有效全局目录、有效主 Ads 分类时，一次查询可能读取主文件 4 次，完成 5 次全目录解码。分别来自[国家列表](../crates/usque-geo/src/cache.rs#L218)的验证和提取、[全局状态](../crates/usque-core/src/geo_rules.rs#L54)、两次 [Ads 加载](../crates/usque-geo/src/ads.rs#L126)。它们主要顺序执行。

较大样本中，把最后两次合为一次，按调用顺序测得累计申请由 221.23 降至 174.51 MiB，峰值仍为 **34.42 MiB**。先从同一份结果生成可用性和版本，再用一次解码生成国家可用性及分类摘要，避免为列表构建后续会丢掉的所有匹配集合。保留正则有效性、未知规则处理、最近可用 Ads 回退和原子替换。下载路径另有两处 [`body.to_vec()`](../crates/usque-geo/src/update.rs#L242)，可传递现有 `Bytes`，避免整份重拷。

## 代理和隧道

### 先辨认内存归属

| 路径 | 代码中的量 | 解释 |
| --- | --- | --- |
| [CONNECT-IP 代理 TCP](../crates/usque-transport/src/netstack.rs#L534) | 首档收 4 MiB、发 1 MiB，次档收 1 MiB、发 256 KiB | 经栈拨出时[立即创建两块缓冲](../third_party/ts_netstack_smoltcp-0.7.1/src/netcore/socket_impl/tcp/mod.rs#L47)。首档/总预算在桌面、Android64、Android32 各为 192/256、96/128、32/48 MiB，按栈核算 |
| [TUN 透传](../crates/usque-transport/src/netstack.rs#L622) 与 [DIRECT 网关](network-quality-metrics.md#direct-gateway-tcp-memory) | 透传无需逐流终止 TCP。DIRECT 用独立栈，首档 1+1 MiB，次档 64+256 KiB | DIRECT 的首档占总预算一半，业务流、半开连接及 DNS 监听共同计费。仅当 [Split DNS 启用](../crates/usque-transport/src/split_dns.rs#L929)时才计入它的两族监听 |
| [双向中继](../crates/usque-transport/src/relay.rs#L5) | 常规每方向 128 KiB | 32 个活跃中继另有约 8 MiB。前端的预算预留不可再加一份。L4 的实际档位按平台区分 |
| Windows VPN 会话 | [每方向 4 MiB](../crates/usque-engine/src/windows_agent.rs#L92)，[映射](../crates/usque-platform/src/packet_ring.rs#L64)合计 8 MiB + 64 B | 初始化写零。Agent 和 Engine 共享同一映射，不能跨进程重复计算。[Wintun 会话](../crates/usque-agent/src/windows/backend.rs#L644)另有资源 |
| [H2](../crates/usque-transport/src/h2.rs#L83)、H3 | H2 流/连接窗口 4/8 MiB。每个 H3 编码池最多 [128 × 2,048 B](../crates/usque-transport/src/h3_buffer.rs#L10)，UDP 池最多 [192 × 2,049 B](../crates/usque-transport/src/udp_io.rs#L33) | 窗口是流控信用，两个池按需分配。[QUIC 套接字](UDP_RECEIVE_BUFFER.md)收发各 2 MiB 是 Windows/Android 的系统请求目标 |
| [L4](../crates/usque-transport/src/l4/mod.rs#L85) | 应用缓冲总预算为桌面 128、Android64 64、Android32 24 MiB | [池的 live 已含 idle](L4_DOWNLOAD_OPTIMIZATION.md)，不能重复相加。[多路 MASQUE](NETWORK_SETTINGS.md#parallel-masque-connections)默认 1，最多 8，各成员有独立传输状态，不能把所有共享预算乘以成员数 |

### 32 个 TCP 套接字的 Windows 对照

使用仓库锁定的 smoltcp 0.14.0，按生产代码用两个零初始化的 `Vec<u8>` 创建每个套接字并关闭 Nagle。固定 32 个，不创建真实连接，不包括 TCP 之外的队列、协议和中继。在把缓冲交给套接字前，分别不额外写入、每方向写前 64 KiB、写满全部字节。这里只模拟页访问量，无法模拟 RTT、拥塞或实际吞吐。

| 收 + 发 MiB | 缓冲容量合计 MiB | 无额外写入时私有提交增量 MiB | 无额外写入时工作集增量 MiB | 各写 64 KiB 时工作集增量 MiB | 写满时工作集增量 MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| 4 + 1，当前首档 | 160 | 160.59 | 0.27 | 4.45 | 160.27 |
| 2 + 0.5 | 80 | 80.46 | 16.19 | 18.31 | 80.19 |
| 2 + 1 | 96 | 96.47 | 0.27 | 4.57 | 96.27 |

容量减半时，轻载工作集在本机反而更高。这与不同大小的分配触及不同数量的页面相符，尚未定位具体分配器机制。释放套接字后，三种方案的 Rust 存活计数都回到基线，无额外写入时工作集残差中位数分别为 0.055、0.605、0.055 MiB。不能把这组数值直接外推到 Android。

**先测 2 + 1 的条件**。仅在桌面代理首档试验，固定并发数，分别记录单流和多流的吞吐、p95、每比特 CPU、私有提交量、工作集、次档及拒绝数。相同字节预算会接纳更多连接，必须另做饱和测试。2 MiB 窗口在 100 ms RTT 下的简单窗口上界约 168 Mbit/s，4 MiB 约 336 Mbit/s，仅用于选择压力场景。若长 RTT 下载退化，保留大档并优先按业务类型分档。[StackDialer](../crates/usque-transport/src/tcp.rs#L312) 当前忽略 `FlowClass`，可先对走该栈的 DNS 连接试验小档，保留完整报文、并发、超时与原有回退语义。

### 比改全局缓冲更值得先验证的生命周期问题

1. **DIRECT 静默回收**。[NatTable](../crates/usque-transport/src/direct_gateway.rs#L129) 在查找、预留或反向包到来时才触发清扫。5 分钟过期、30 秒检查间隔不保证完全静默时及时释放。[UDP 任务](../crates/usque-transport/src/direct_gateway.rs#L857) 持有 65,535 B 接收区，加上[栈内收发](../third_party/ts_netstack_smoltcp-0.7.1/src/netcore/socket_impl/udp.rs#L150)各 64 KiB，256 条已建立流约 48 MiB 载荷容量，另有元数据。建议复用 [mux 维护时钟](../crates/usque-transport/src/masque_runtime.rs#L1138)，在路由器可用且无进行中预留冲突时清理，保留流 ID、代次和取消检查。注入 `std::time::Instant` 验证无后续包也能清理，覆盖边界新包、同键重建、取消和关闭。只推进 Tokio 虚拟时钟不足以测试这里的计时。
2. **HTTP CONNECT 许可**。[外层任务](../crates/usque-transport/src/http_proxy.rs#L351) 持有 [FrontendPermit](../crates/usque-transport/src/tcp.rs#L495)，[升级中继](../crates/usque-transport/src/http_proxy.rs#L468) 在独立任务中执行。[Hyper 1.13.0](https://docs.rs/hyper/1.13.0/src/hyper/server/conn/http1.rs.html#575-584) 交接升级后可以结束 HTTP 连接 future，许可可能早于中继结束释放。先用回环测试观察长连接期间的预算和占用，若复现，让同一份许可覆盖整个中继生命周期。验证普通请求复用、升级失败、双方关闭和取消都只归还一次。该项属于记账风险，尚未动态复现。

## 界面和目录缓存

这些发现来自源码。先按进程定位，再决定是否改变界面生命周期。

- **Windows 托盘**。[原生窗口](../apps/usque_gui/windows/runner/flutter_window.cpp#L423) 即使隐藏启动也创建 Flutter 控制器，首次绘制回调可以跳过显示，关闭到托盘使用 `SW_HIDE`。[应用](../apps/usque_gui/lib/app.dart#L195) 已通过 `TickerMode` 停动画，[控制器](../apps/usque_gui/lib/state/app_controller.dart#L3998) 暂停部分观察。[页面栈](../apps/usque_gui/lib/widgets/animated_index_stack.dart#L52) 按需挂载并保留访问过的页面。先试后台冷启动只保留控制器和轻量根部件，首次显示再挂载 Shell。测首次显示延迟和隐藏后的实际回落。已编辑页面要保留草稿、焦点和滚动位置。[托盘指令](../apps/usque_gui/lib/services/platform_shell_bridge.dart#L97) 仍依赖 Dart，直接销毁控制器会影响连接、断开和安全退出。
- **Android 分应用代理**。[列表加载完成后](../apps/usque_gui/lib/screens/per_app_proxy_screen.dart#L53) 会为全部应用请求图标，成功后逐个刷新并缓存 PNG。先过滤列表，再按可见行和少量预取加载，试 2–4 个并发、按字节淘汰的 LRU、离页取消及按行刷新。分别计数待处理请求、PNG 字节和解码图片，避免按应用总数推算已解码图像。
- **Proton 节点**。[分页加载](../apps/usque_gui/lib/widgets/proton_vpn_panel.dart#L1042) 每页对全部已读 ID 重新建集合。20,000 个节点按每页 128 条共 157 页，累计访问 1,587,488 个 ID。用一个增量集合只需 20,000 次插入，保留跨页重复、偏移、版本、总数校验。[场景名称缓存](../apps/usque_gui/lib/screens/profiles_hub_screen.dart#L1588) 最多保存 32 个版本键对应的全量映射，[服务端](../crates/usque-transport/src/proton_vpn/manager.rs#L174) 每页也重载记录。优先批查实际引用的 ID，按账户淘汰旧代，避免延长解密后账户记录的寿命。
- **端点订阅和 IPC**。[桌面目录](../crates/usque-engine/src/endpoint_subscriptions.rs#L351) 先整份编码，超限才截为每页 4 条订阅。后续页还会[重新读取](../crates/usque-engine/src/endpoint_subscriptions.rs#L870)并[序列化计算摘要](../crates/usque-core/src/endpoint_subscriptions/mod.rs#L752)。可在构造完整 JSON 树前分页，流式计算相同摘要，继续拒绝过期分页。macOS 的 [Unix socket 回复](../apps/usque_gui/lib/services/desktop_engine_transport.dart#L679) 每收一个块就合并一次完整前缀。先收齐 4 字节长度，校验上限后一次分配，保留截断及尾随字节拒绝。Windows 和 Linux 的请求走原生桥。
- **桌面周期事件**。[状态心跳](../crates/usque-engine/src/event_stream.rs#L61) 兼作单向 IPC 存活检查。设置事件由变化触发。可在锁内先比对诊断会话 ID 和修订号，变化时才[克隆会话](../crates/usque-engine/src/diagnostics/mod.rs#L159)。不建议为减少分配停掉心跳。

## 如何验收整机收益

1. **固定对照**。同机、同版本工具链、同一合成配置、同一连接数和可见性，固定预热及采样间隔，交替运行原版与单一改动。分开报告冷启动峰值、稳定区间中位数、流量峰值、静默后的残留和跨周期增长。多进程各自的历史峰值往往不同时发生。
2. **先量空闲**。分别测后台冷启动、前台首页、依次访问设置与大目录、隐藏 5 分钟、重新显示。Windows 分开记录 GUI、Engine、存在时的 Agent，配合 [VMMap](https://learn.microsoft.com/en-us/sysinternals/downloads/vmmap) 区分堆、映射和映像。工作集含共享页，避免对三个工作集直接求和。用 [Flutter DevTools](https://docs.flutter.dev/tools/devtools/memory) 的 Diff Snapshots 和保留路径定位 Dart 对象，原生和图形内存另查。性能分析构建仅用于归因，发布构建单独取基线。
3. **再量连接**。将普通透传、DIRECT、SOCKS5、HTTP CONNECT 和 L4 分开。固定 1、8、32 个并发流，再测预算边缘。覆盖 H2/H3、短请求和长下载、单路与多路。停止流量后在 30 秒、约 6 分钟和断开后各采一次，重复连接与断开 20 轮。对齐[代理栈计数](../crates/usque-engine/src/lib.rs#L1742)、中继数、DIRECT 映射、空闲池和队列字节。DIRECT 栈[当前只在测试中保留 TCP 指标句柄](../crates/usque-transport/src/direct_gateway.rs#L497)，建议先补本地聚合计数。活对象和连接数回落但工作集不变时，继续排查分配器和映射。相同静默点的活对象逐轮增加时才追保留链。
4. **Android 分进程**。在专用设备或隔离模拟器上，分别用 [dumpsys meminfo](https://developer.android.com/tools/dumpsys) 记录主进程与 `:vpn` 的 PSS、Private Dirty、Native Heap、Java Heap、Graphics，再合计同一阶段的 PSS。对比无规则、256 条、8,192 条和前后台切换。用 [Perfetto heapprofd](https://perfetto.dev/docs/data-sources/native-heap-profiler) 采样原生分配栈。PSS 不可填进 `rss_peak_bytes`。
5. **回归条件**。先保证输出等价、隐私、清理、路由隔离、DNS 与失败处理，再比较资源。沿用[现有性能预算](../tool/performance_budget.json)及[证据要求](RELIABILITY_TESTING.md#performance-samples-v2-and-evidence-bundles-v3)。适用的稳态场景中，吞吐至少为基线 95%，p95 延迟至多 110%，每比特 CPU 至多 105%，峰值 RSS 同时满足至多 110% 和增量不超过 32 MiB。还需满足各场景专项条件。上述是防回归上限，声称内存改善还需目标指标有可重复的下降。正式对照按契约每侧 7 个原始样本。只记录计数与字节，不记录用户规则、域名、地址、凭据或设备标识。

## 本次验证范围

Windows x64，Rust 1.97.1，Python 3.13.3。以下两条为研究用的定向命令，由仓库脚本使用锁定依赖执行。

```powershell
& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction test -Package usque-geo
& .\tool\build_windows_rust_release.ps1 -Variant x64-v2 -CargoAction build -Package usque-transport
```

- GEO 通过 45 项，按原有标记忽略 1 项公网下载。传输库首次配置在 MSVC C1902 处失败。使用 `cargo clean -p boring-sys --release --target x86_64-pc-windows-msvc --locked` 定向清理后，经项目脚本在沙箱外重试通过。仅编译库。
- 临时探针独立编译，使用 `rustc --edition=2024 --target x86_64-pc-windows-msvc -C target-cpu=x86-64-v2 -C opt-level=3 -C lto=thin -C codegen-units=1 -C panic=abort`，链接上一步的 `usque_core`、`usque_geo`、`smoltcp`、`serde`、`serde_json`、`uuid`。未修改应用源码、依赖或三方库。脚本、合成输入与原始测量不属于发布产物。
- **`not_run`**。未启动真实应用、VPN 或 TUN，未更改系统网络设置。未在 Android 设备、Windows 隔离虚拟机、Linux/macOS 实机、外部网络观察环境或受保护性能实验室执行测试。未验证实网吞吐、真实机型常驻降幅、长期泄漏或跨平台恢复。完整工作区和各平台构建未执行。本次仓库改动仅为 Markdown，检查按[贡献指南](../CONTRIBUTING.md#markdown-only-changes)执行。
