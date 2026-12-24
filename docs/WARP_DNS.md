# WARP® exit DNS / WARP 出口 DNS

## Configure / 配置

Open **Settings → Advanced network settings → WARP DNS** and choose the WARP DNS type.
**Plain DNS** keeps the existing IPv4 and IPv6 resolver addresses.
**DNS over HTTPS** (DoH) uses one **DoH URL** field, including the HTTPS scheme,
server name, optional port and path. New DoH drafts use
`https://cloudflare-dns.com/dns-query`; new **DNS over TLS** (DoT) drafts use
`one.one.one.one` on port `853`. Both prefill Cloudflare's server IPs:
`1.1.1.1`, `1.0.0.1`, `2606:4700:4700::1111` and `2606:4700:4700::1001`.
These values follow Cloudflare's [DoH](https://developers.cloudflare.com/1.1.1.1/encryption/dns-over-https/make-api-requests/)
and [DoT](https://developers.cloudflare.com/1.1.1.1/encryption/dns-over-tls/) documentation.
All fields remain editable. WARP bootstrap IPs remain optional; clearing them
resolves the server name using the configured Plain DNS servers inside WARP.
With an IPv4-only WARP exit, include an IPv4 address in the bootstrap list.
If you leave it empty or use Plain DNS, the Plain DNS list needs an IPv4
server. A saved incompatible list can be opened and corrected before connecting.
Select **Apply changes** to save and apply the configuration. Changing a
connected session's DNS reconnects that session.

打开**设置 → 高级网络设置 → WARP DNS**，选择 WARP DNS 类型。**普通 DNS**
保留原 IPv4、IPv6 服务器地址。**DNS over HTTPS** 使用单个 **DoH 地址** 输入框，
填写完整 HTTPS 链接，包括域名、可选端口和路径。新 DoH 草稿默认填入
`https://cloudflare-dns.com/dns-query`；新 **DNS over TLS** 草稿默认填入
`one.one.one.one`，端口 `853`。两者均预填 Cloudflare 的 IP：`1.1.1.1`、
`1.0.0.1`、`2606:4700:4700::1111`、`2606:4700:4700::1001`，所有字段仍可修改。
WARP 引导 IP（用于解析 DoH/DoT 域名）仍为可选项；留空时会通过 WARP 隧道内配置的普通 DNS 解析服务器域名。
WARP 出口仅使用 IPv4 时，引导地址列表应至少包含一个 IPv4 地址。如果留空或使用普通 DNS，
普通 DNS 列表中需要有 IPv4 服务器。已有配置不兼容时，可以打开设置并修正后再连接。
点击**应用修改**保存并生效；已连接时更改 DNS 会重新连接。

Local HTTP/SOCKS5 proxies use remote resolution through the current exit by
default: ordinary connections use WARP DNS, while chains use their final-exit
DNS. The Proxy page has no DNS mode picker or DNS address fields. A
non-default proxy DNS setting saved by an older version keeps working but is
not shown. Editing proxy listeners does not change DNS mode, DNS addresses or
credentials. If the saved configuration resolves locally or through the system,
the local-DNS risk warning is still shown.

本地 HTTP/SOCKS5 代理默认通过当前出口解析：普通连接使用 WARP DNS，链式连接
使用最终出口的 DNS。代理页不再提供 DNS 方式选择器或地址输入框。旧版本保存的非默认
代理 DNS 设置继续生效，但不在界面中显示。修改代理监听地址不会改变 DNS
方式、DNS 地址或认证；已有配置使用本机或系统解析时，仍保留本机 DNS 风险提示。

Existing DoH settings automatically display as a complete URL, preserving the
saved name, custom port, path and bootstrap IPs. Opening the editor does not
rewrite settings or replace them with Cloudflare; they are still stored as
separate name, port and path fields. URLs must use HTTPS, a DNS
name and a valid port; credentials, query strings and fragments are not supported.
Omitting a URL port uses `443`; omitting the path uses `/dns-query`.

Switching types retains separate drafts while this page is open. Only the
selected type is applied. Resetting Advanced settings selects Plain DNS and
clears retained drafts; selecting an encrypted type again prefills Cloudflare.
The reset takes effect only after applying.

已有的 DoH 配置会自动显示为完整链接，保留原域名、自定义端口、路径与引导 IP。
打开页面不会重写配置或替换成 Cloudflare，保存时仍使用原有域名、端口、路径字段。
地址必须使用 HTTPS、服务器域名和有效端口，不支持用户名密码、查询参数或片段。
省略端口时使用 `443`，省略路径时使用 `/dns-query`。
页面内切换类型会分别保留草稿，只应用当前选中的类型。高级设置恢复默认后，草稿
改回普通 DNS 并清空保留的加密草稿；再次选择加密类型时预填 Cloudflare，点击应用后才生效。

## Behavior and failures / 行为与失败

WARP DoH and DoT run inside the selected WARP session, in CONNECT-IP and L4
modes. They serve ordinary VPN DNS and local HTTP/SOCKS5 remote hostname
resolution. Older proxy DNS configurations that resolve locally or at the
proxy server keep that behavior. [Direct DNS](encrypted-direct-dns.md) still controls names matched
by direct bypass rules. Apps using their own DNS retain their own resolver.

When a chain is enabled, its WARP underlay uses these settings for underlay
hostname queries. The final chain exit retains its own DNS policy; this selector
does not customize WARP via WireGuard or another final chain exit.

An unreachable server, rejected TLS certificate or invalid response fails the
query. VPN clients receive SERVFAIL and proxy hostname requests fail; there is
no automatic retry through Plain DNS, physical DNS or another exit. Check the
configured server name, path, port and bootstrap addresses. If the installed
Engine is too old for encrypted WARP DNS, it does not use the saved DoH/DoT
settings and does not quietly switch to Plain DNS.

WARP DoH、DoT 在当前 WARP 会话内运行，支持 CONNECT-IP 和 L4，处理普通 VPN
DNS 与本地 HTTP/SOCKS5 的远程域名解析。旧配置中设为本机解析或由代理服务器
解析的代理 DNS 保持原行为；绕过规则命中的域名继续使用[直连 DNS](encrypted-direct-dns.md)。
应用自带的 DNS 不受此选择控制。启用链式出口时，此配置用于 WARP 底层的域名
查询，最终链式出口仍使用自己的 DNS 策略（此处不会修改 **WARP via WireGuard** 或其他最终链式出口的 DNS）。

服务器不可达、证书验证失败或响应无效时，VPN 查询返回 SERVFAIL，代理域名
请求失败，不会自动改用普通 DNS、本机 DNS 或其他出口。请检查服务器域名、
路径、端口和引导地址。Engine 版本过旧、不支持加密 WARP DNS 时，不会使用已保存的 DoH/DoT 配置，也不会悄悄改用普通 DNS。

## Privacy and testing / 隐私与测试

Diagnostic exports omit custom server names, paths, bootstrap addresses and DNS
query contents. Unit and loopback tests cover configuration, encrypted
exchanges, DNS interception and resource cleanup; real VPN lifecycle and
externally observed DNS leaks are tested only in the isolated environments
described in [Contributing](../CONTRIBUTING.md#development-machines).

诊断导出不包含自定义服务器域名、路径、引导地址和 DNS 查询内容。单元测试与本地回环测试覆盖配置校验、加密查询、DNS 拦截和资源清理；真实 VPN 生命周期与外部 DNS 泄漏检测仅在[贡献指南](../CONTRIBUTING.md#development-machines)规定的隔离环境中进行。

---

WARP is a trademark and/or registered trademark of Cloudflare, Inc. in the United States and other jurisdictions.
