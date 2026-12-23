# Rust FFI 层设计（usque-ios crate）

把 `GeorgeXie2333/usque-app` 的 Rust 引擎接进 iOS PacketTunnel 扩展的设计。
参照对象是现成的 Android 边界 crate `crates/usque-android`——它已经证明了
"平台壳 + Rust 引擎"的切分方式，iOS 只是把 JNI+TUN fd 换成 C ABI+packetFlow 回调。

## Android 现状（源码核对）

- `crates/usque-android/Cargo.toml`：`crate-type = ["cdylib", "rlib"]`，
  依赖 `usque-core`、`usque-transport`、`usque-geo`、tokio、jni、libc。
  注意它**不依赖 usque-engine**（桌面端 agent/IPC 那套），数据面直接用
  `usque_transport::DataPlaneRuntime`。
- JNI 入口在 `src/lib.rs`（约 6800 行），关键几个：
  - `nativeStart` / `nativeStartProxy` → `start_engine` / `start_proxy_engine`
  - `nativeAttachTun(tun_fd, profile_json, proxy_password)` →
    `parse_android_profile` → `attach_tun_engine` →
    `android_runtime::attach_tun`（`dup` 一份 VpnService 的 TUN fd，
    以 `RuntimeCommand::AttachTun` 发给运行时线程）
  - `nativeDetachTun` / `nativeStop` / `nativeCancel` / `nativeReconfigure`
  - `nativeRegisterConsumerWarp` / `...WithLicense` / `nativeRegisterZeroTrustWarp`
    → `usque_core::registration::ConsumerRegistrationClient::register`
    （`crates/usque-core/src/registration.rs`），产出 portable secret JSON
  - `nativeImportUpstreamConfig` / `nativeExportUpstreamConfig`：上游
    usque `config.json` 导入导出
  - `nativeSnapshot`：状态快照 JSON（`NativeSnapshot`）
- 数据面泵在 `src/android_runtime.rs::run_session`：
  - 上行：`tun_reads::read_packet` / `read_ready_packet` 从
    `AsyncFd<TunFd>` 非阻塞读一个 IP 包（`libc::read`），经
    `TunReadSlab`/`TunReadStage` 批量 staging 后
    `TunPacketIo::start_send_mut_batch` 喂给引擎
    （`usque-transport/src/data_plane.rs` 的 `TunPacketIo`，
    内部是 MASQUE connect-ip 的 `MasqueRuntime`）。
  - 下行：`TunPacketIo::receive_packet` 拿到包后 `write_packet` /
    `write_packet_once` 写回 TUN fd。
  - 四路仲裁（读/收/发/写 + tick）在 `src/session_pump.rs::next_session_data`，
    注释写明是 platform-independent 的——可直接复用思路。
- Socket 保护：`AndroidSocketProtector` 实现
  `usque_transport::socket::SocketProtector::protect(fd)`
  （调 `VpnService.protect(fd)`），保证引擎自己的 QUIC/UDP socket
  不被 TUN 捕获成环。iOS 不需要这个：PacketTunnel 扩展进程的 socket
  天然不走自己的隧道，用 `noop_socket_protector()` 即可。

## iOS 需要新增：crates/usque-ios

与 usque-android 平级的边界 crate，放在 usque-app 仓库里（或先在本仓库
以 path 依赖引用，稳定后再回馈上游）：

```toml
[package]
name = "usque-ios"

[lib]
name = "usque_ios"
crate-type = ["staticlib"]   # iOS 扩展静态链接，无 cdylib

[dependencies]
usque-core = { path = "../usque-core" }
usque-transport = { path = "../usque-transport" }
usque-geo = { path = "../usque-geo" }
tokio = { workspace = true }
# 不要 jni；libc 仅在确有需要时
```

交叉编译目标 `aarch64-apple-ios`（真机）。产物 `libusque_ios.a` +
手写 C 头文件 `usque_ios.h`，Swift 侧经 `RustEngineBridge.swift` 调用
（当前是 stub，接口已按下面的 ABI 预留）。

### C ABI 草案

```c
// packet_callback: 引擎 -> 设备方向的 IP 包，在 Rust tokio 线程上调用。
// Swift 侧拷贝后 writePackets；回调内不得阻塞。
typedef void (*usque_packet_callback)(void *context,
                                      const uint8_t *packet, size_t len);
// status_callback: 状态/错误 JSON（对应 Android nativeSnapshot 的子集），可为 NULL。
typedef void (*usque_status_callback)(void *context, const char *json);

// config_json: 与 nativeAttachTun 的 profile_json 同构（Profile 序列化），
// 或上游 config.json——二选一，见下文"配置格式"。
// 返回 0 成功，负数错误码（对齐 Android START_* 常量语义）。
int32_t usque_ios_start(const char *config_json,
                        usque_packet_callback packet_cb,
                        usque_status_callback status_cb,
                        void *context);

// 设备 -> 引擎方向：packetFlow.readPackets 的每个包调一次。
// 线程安全；内部 try_send 到有界 channel，满了丢包并计数（对应
// Android read_stage 的背压，iOS 侧不能阻塞 readPackets 回调）。
int32_t usque_ios_inject_packet(const uint8_t *packet, size_t len);

// 阻塞直到引擎任务退出（对应 nativeStopConfirmed）。
void usque_ios_stop(void);

// 以下为第二阶段，签名先占位：
// char *usque_ios_register_consumer(const char *locale);        // 调用方 usque_ios_free_string
// char *usque_ios_snapshot_json(void);
// void  usque_ios_free_string(char *s);
// void  usque_ios_notify_network_changed(void);                 // NWPathMonitor 触发
```

### 运行时结构（对照 run_session）

`usque_ios_start` 内部：
1. 解析 config → `Profile`（复用 usque-core 的类型；Android 的
   `parse_android_profile`/`hydrate_android_profile` 在 lib.rs 里是
   私有函数，需要抽到 usque-core 或在 usque-ios 里重写等价逻辑）。
2. 起 tokio runtime（multi_thread，worker 数要克制——见内存限制），
   构造 `DataPlaneRuntime`（protector 用 noop）。
3. `runtime.attach_tun()` 拿 `TunPacketIo`。
4. 泵循环：`tokio::select!` 三路——
   inject channel 收包 → `start_send_owned_packet/batch`；
   `receive_packet` → `packet_callback`；
   cancellation token。
   Android 的 TunReadSlab/批量读优化在 iOS 没有对应物
   （readPackets 本身就是批量交付），staging 可简化。

## engine/transport 里的平台假设，iOS 要改什么

1. **TUN fd 假设只在边界层**。`usque-transport` 的 `TunPacketIo`
   本身是纯包进/包出（`start_send_*` / `receive_packet`），不碰 fd；
   fd 只出现在 usque-android 的 `tun_reads.rs` 和
   `android_runtime.rs` 的 `TunFd(OwnedFd)`/`write_packet`。
   这是好消息：transport/core 基本不用改，新增边界 crate 即可。
2. **`#[cfg(target_os = "android")]` 门控**：`attach_tun_engine` 等
   在非 Android 上直接返回 `RECONFIGURE_NOT_RUNNING`。usque-ios 是
   独立 crate，不受影响；但若想复用 lib.rs 里的 profile 解析/注册
   逻辑，需要把它们从 usque-android 抽出来共享。
3. **SocketProtector**：Android 必须 protect，iOS 用 noop
   （`usque-transport/src/socket.rs::noop_socket_protector`）。
   但注意 iOS 扩展里 DNS 解析、endpoint 探测等出站连接走物理网络，
   行为与桌面端一致。
4. **地址分配**：connect-ip 的 ADDRESS_ASSIGN 在
   `usque-transport/src/connect_ip_control.rs` 处理。Android 上
   VpnService 的地址在建 TUN 时就定死；iOS 的
   `NEPacketTunnelNetworkSettings` 可以在 startTunnel 后再
   `setTunnelNetworkSettings` 更新——引擎拿到分配地址后应通过
   status 回调通知 Swift 侧重设虚拟 IP（当前 Swift 侧用占位地址
   172.16.0.2 / fd00:1::2）。
5. **MTU**：Android profile 带 `profile.mtu`，PMTU 探测在
   transport 里。iOS 侧 settings.mtu 先写 1280 兜底，
   引擎协商出有效 MTU 后同样经回调更新。
6. **内存上限**：PacketTunnel 扩展有约 50MB 的 jetsam 上限，
   这是移植最大的未知数。tokio 多线程 + QUIC + geo 规则库
   （usque-geo）在 Android 上无此约束。需要：限制 worker 线程、
   缩小 channel/缓冲区、geo 数据按需加载或裁剪、关掉链式代理等
   重型功能（OpenVPN/WireGuard chain、VPNGate、Proton）在 iOS
   首版的编译。超限会被系统直接杀扩展，表现为 VPN 闪断。
7. **后台/生命周期**：扩展进程由系统管理，`stopTunnel` 必须在
   数秒内完成清理；`usque_ios_stop` 要有超时兜底。网络切换靠
   Swift 侧 `NWPathMonitor` → `usque_ios_notify_network_changed`
   （对应 Android `nativeNotifyNetworkChanged`）。
8. **注册流程**：`ConsumerRegistrationClient::register` 本身是
   纯 HTTPS，平台无关；Android 入口把 `model: "Android"` 写死了，
   iOS 版传 `"iPhone"` 之类即可。注册应在主 App 进程做
   （扩展内存紧张），secret JSON 存 App Group 容器/Keychain
   （access group 共享），扩展只读。
9. **日志**：桌面/Android 的 tracing 输出到文件/stderr；
   iOS 扩展应转发到 os_log 或 App Group 容器文件，且注意
   usque-core 的 redaction 约定不要被绕过。

## 配置格式决定

首版建议直接吃上游 `config.json`（`nativeImportUpstreamConfig`
已验证的格式），主 App 负责注册/导入并写入 App Group，
扩展只负责读+启动。这样 Swift 侧不需要理解 Profile 的全部字段，
与桌面 CLI 互通。Profile 级功能（场景、路由规则、链式代理）
等数据面跑通后再议。
