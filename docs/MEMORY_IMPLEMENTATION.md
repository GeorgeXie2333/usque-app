# Usque 内存管理与回归检查

本页说明当前实现。修改前的复现数据和实验条件见[内存调查](MEMORY_INVESTIGATION_2026-12-16.md)。函数级申请量、缓冲容量、进程私有提交和 Android PSS 需要分别测量。调查中的原型数据不能作为当前构建的整机节省量。

## 连接结束后

| 观察点 | 回收条件 | 回归检查 |
| --- | --- | --- |
| [用户态 TCP](../third_party/ts_netstack_smoltcp-0.7.1/PATCHES.md) | 同步和异步轮询在出口处理后检查待关闭列表。仅释放已关闭且没有一次性监听器持有的资源。复用待关闭列表的容量 | [主关闭测试](../crates/usque-transport/src/stack_tcp.rs)保留反向尾部，等待 TIME_WAIT 自然结束。期间不发额外命令，观察缓冲字节和待关闭数回到零 |
| [HTTP CONNECT](../crates/usque-transport/src/http_proxy.rs) | HTTP 服务和升级中继共享同一份准入许可，最后一个持有者离开才归还预算 | 本地回环覆盖非法请求、正常半关闭和取消。中继存活期间单名额不可再次申请 |
| [DIRECT UDP](../crates/usque-transport/src/direct_gateway.rs) | 复用现有 [mux 维护时钟](../crates/usque-transport/src/masque_runtime.rs)，每 30 秒检查静默至少 5 分钟的 UDP 映射。路由任务借走路由器时延后到归还，按映射 ID 取消 | 以注入时间跨过临界点，检查旧任务不会取消同键新映射。保留原有包驱动清扫和 TCP 处理 |

桌面 Engine 的代理模式在计数变化时输出调试记录，包含 TCP 档位、待关闭数、字节、拒绝数、HTTP 持票和中继数。DIRECT 使用已有维护时钟，开启调试时每 10 秒记录一次 TCP 汇总、UDP 映射数、活动任务和累计到期数。计数是各自采样时刻的近似值，取消后任务退出可能稍晚。没有新增公开协议字段或自动上传。保留现有 TCP 缓冲档位、并发限制和 TIME_WAIT 时长。

主动写端关闭只排入 FIN，流释放后才允许回收槽位。若对端一直不发 FIN，连接仍可停留在 FIN_WAIT，不能据此将其记为已关闭。工作站的[同步时钟回归](../third_party/ts_netstack_smoltcp-0.7.1/src/netcore/creation/tests/tcp_shutdown.rs)分别检查了读端仍持有和已经释放的情况。

## Android 稳定连接

1. [服务](../apps/usque_gui/android/app/src/main/kotlin/io/github/georgexie2333/usque/UsqueVpnService.kt)仍同步核对连接代次、运行状态和应用确认。仅在同代次且配置字符串为同一实例时复用保护标志。工作队列只合并队尾相同来源的稳定被动采样。写入、失败、重配置和代次切换形成顺序边界。
2. [Rust 设置命令](../crates/usque-android/src/network_settings.rs)直接借用路由规则编码三份配置。序号仍然推进。版本、实际运行配置和端点、应用状态、延迟字段与持久化证据均符合条件时，仅向服务返回内部确认。临近输入长度上限时可省略可选版本。保存、主动查询和失败路径仍提供完整结果。
3. [事件发布](../apps/usque_gui/android/app/src/main/kotlin/io/github/georgexie2333/usque/NetworkSettingsPublication.kt)仅保留一份完整结果。新绑定时按最新序号重建响应，切换代次清除旧结果。至多连续 59 次确认后强制完整通知。客户端单方面解码失败可能要等下一次完整通知、重新绑定或主动查询。Observe 观察运行时内存，跨进程直接改写配置文件仍由 Get 重读。
4. 本地调试可读观察数、队列合并数、静默确认数和 Rust 调试构建的完整响应字节数。统计不包含配置内容、设备标识、口令或目的地址。

## 目录、列表和按需功能

- [路由规范化](../crates/usque-core/src/config/routing.rs)按实际唯一项增长，验证完成后把规范目标移入原顺序。重复目标保留首个 ID，重复 ID、冲突和容量限制照常检查。
- [订阅读取](../apps/usque_gui/lib/state/endpoint_subscriptions_controller.dart)区分主动刷新、写后回读与被动重复通知。读取阻塞期间的通知合并成一次补读。切换引擎或版本不一致时丢弃过期结果。调试构建的 `debugListStats` 分开统计完整响应、版本命中与补读。
- [目录摘要](../crates/usque-core/src/endpoint_subscriptions/mod.rs)对相同 JSON 字节流计算 SHA-256，错误向调用方传播。Rust 的 `catalog_revision` 返回 `Result`。两端共用账号选择和类型化结果，允许 JSON 对象键顺序改变。[桌面分页](../crates/usque-engine/src/endpoint_subscriptions.rs)保留实际帧上限和跨页版本检查。[诊断](../crates/usque-engine/src/maintenance.rs)仅取摘要所需字段，避免为每个账号复制路由。
- [分应用代理页](../apps/usque_gui/lib/screens/per_app_proxy_screen.dart)保留前 8 行供方向键导航，其余按视口挂载。关闭时不请求图标，最多 3 个请求在途，页内缓存同时限制为 64 项和 512 KiB。已发往平台的请求无法撤回，过期结果丢弃。仅淘汰本页创建的图片，解码后图像、可见行及 GPU 另计。检查器可查看请求、排队、缓存项数和压缩字节。
- [Windows 隐藏启动](../apps/usque_gui/lib/app.dart)保留控制器和平台通道，首次显示才挂载主界面。显示过再隐藏会保留页面及未保存编辑。
- [GEO](../crates/usque-geo/src/cache.rs)按当前字节、来源类型和国家顺序核对指纹。会话只复用内容相同的已验证分类器，未命中时随会话释放。列表只解码一次主目录，按匹配器规则探测国家可用性。广告规则保留大小、正则限制及最近有效版本回退，损坏的主目录仍返回错误。
- [Proton](../apps/usque_gui/lib/widgets/proton_vpn_panel.dart)逐页累积已见 ID。[场景标签](../apps/usque_gui/lib/screens/profiles_hub_screen.dart)只保留引用节点，每账号仅留一代、最多 64 个近期名称，最多 32 个账号。未选节点仍参与校验。[本地单帧读取器](../apps/usque_gui/lib/services/desktop_engine_transport.dart)先读 4 字节长度，再按偏移写入有界结果，保留截断、超限、同块尾随数据拒绝及取消行为。

## 验证和回退

按[贡献指南](../CONTRIBUTING.md)运行工作区、两套网络栈依赖、Flutter、Android 和 Windows 构建检查。优先检查上述资源计数是否回落，再在[隔离性能实验室](RELIABILITY_TESTING.md)对同一版本的基线和候选做交替采样。稳定阶段的读数、峰值和断开后的残留分别报告。Windows 按进程看私有提交，Android 分开采集主进程及 VPN 服务的 PSS。带宽、延迟、CPU 和内存预算仍按[现有门槛](../tool/performance_budget.json)评估。

若出现连接尾部丢失、活跃映射误清、设置回执失配、跨账号混入或界面焦点丢失，优先单独回退对应生命周期、队列、投影或列表改动。保持资源上限、路由隔离、持久化证据和错误处理。工作站单测与回环测试无法证明真机 VPN 生命周期、系统恢复或整机内存收益。
