# Experimental Cloudflare® Zero Trust enrollment

Usque can experimentally register a new account with a Cloudflare Zero Trust organization on Windows, Linux, macOS and Android. This feature is intentionally narrower than the Cloudflare One™ Client: it uses the organization account to create a persistent device identity, then carries Internet traffic through Usque's existing MASQUE tunnel.

Local private routes and DNS suffixes are opt-in for each Zero Trust account.
Usque does not synchronize organization policy, managed DNS or Split Tunnels.
Device posture, service-token enrollment and automatic client-session
reauthentication remain unsupported. Gateway policies can still apply.

## Reach a private network

First have an administrator connect the remote network and its DNS server
to Cloudflare and allow access for this identity. See Cloudflare's
[private DNS guide](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/private-net/cloudflared/private-dns/).
Usque does not create or publish routes in the organization.

1. Select the Zero Trust account. Use VPN with CONNECT-IP, Kill Switch,
   tunnel DNS, remote proxy DNS and no chain exit.
2. Open **Settings → Advanced network settings → Zero Trust private network**.
   Enter a private network in CIDR notation on its own line. For private DNS,
   put a domain suffix and a numeric private resolver IP on one line, separated
   by a space. For example, to reach hosts in a remote subnet and resolve
   `printer.home.arpa`, enter both lines below.

   ```text
   10.20.0.0/16
   home.arpa 10.20.0.53
   ```

3. Choose **Apply changes**. Private rule changes require a new session.
   Check **Profiles → Accounts** for the connected account's assigned
   addresses and applied local rules. These reflect the account and session
   on this device. Cloudflare's route inventory and access decisions are
   not available from this view. Clear the field and apply to disable.

The field defaults to empty and accepts up to 64 entries and 4096 UTF-8
bytes. Use network addresses in RFC 1918, shared IPv4 space or IPv6 ULA.
Duplicate networks or suffixes are invalid. Rules stay with the account
on this device, outside shared settings, scenes and upstream config exports.
Use the same names and addresses only with organizations you trust.

For traffic entering Usque, matching private CIDRs and resolver addresses
take precedence over LAN and direct routing. Blocks still apply. Include
the remote subnet even when using a suffix rule so cached IPs are covered.
Avoid overlapping local and remote networks. A more specific system route,
an excluded application or an application's own DNS can bypass Usque.
System multicast DNS names such as `.local` may never enter the DNS listener.

The most specific suffix wins and includes its apex and subdomains.
An optional leading `*.` has the same meaning. Usque sends matching queries
through the tunnel to port 53 on that resolver. A timeout fails the lookup
without retrying on public or physical DNS. Other names retain their normal
DNS policy, including DoH or DoT. This local configuration does not provision
Gateway resolver policies.

### WARP-to-WARP and Cloudflare Mesh

**Incoming WARP-to-WARP connections are off by default.** Keep this off if
the device only initiates connections. Replies to outbound connections still
work. To allow either device to initiate, enable the switch on both devices.

1. Ask the administrator to enable [Mesh connectivity](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-mesh/get-started/)
   and unique device IPs for the organization. Check the assigned addresses
   under **Profiles → Accounts**. This feature supports Cloudflare's
   [default device IP ranges](https://developers.cloudflare.com/cloudflare-one/team-and-resources/devices/cloudflare-one-client/configure/device-ips/),
   IPv4 `100.96.0.0/12` and IPv6 `2606:4700:cf1:1000::/64`. Custom ranges
   and private LAN routes do not grant inbound access.
2. Select the receiving Zero Trust account. Use the VPN settings listed
   above. Open **Advanced network settings → Zero Trust private network**,
   turn on **Allow incoming WARP-to-WARP connections**, review the exposure
   warning, confirm and apply. The switch is independent of the CIDR and DNS
   text field. It sends traffic to the default Mesh ranges through the tunnel.
3. Wait for reconnection and check the active account. Access the service
   using its device IP. Traffic passes through Cloudflare. Organization
   policies and host firewalls still control access. Usque does not open
   firewall ports. The service must listen on the receiving address.
4. To revoke access, turn off the switch and apply. This replaces the
   connection. If a change is pending or fails, disconnect to stop the old
   session before assuming that incoming access has ended.

Enabling the switch can expose any service listening on the device IP or
all interfaces to permitted peers. Review the services, Gateway policies
and host firewall first. The client checks the source range and exact local
destination. Device identity and organization enforcement depend on
Cloudflare. New inbound traffic accepts ordinary unfragmented TCP connection
requests, UDP datagrams and ICMP echo requests. It rejects malformed traffic,
other destinations and blocked sources. Existing reply mappings retain their
owner. No unsolicited traffic is sent to the internal proxy stack.

#### Verify access in an isolated test organization

Use two dedicated VPN test devices with distinct assigned addresses and a
known test service. With both switches off, check that neither can initiate
a new session to the other. Enable reception on one device and test the
permitted direction, then enable both and repeat in each direction over IPv4
and IPv6. Repeat with a blocked source and after disabling on one device.

* Verify the account page shows the expected assigned IP and the local
  CIDR applied to the active session. Open the test service by Mesh IP,
  then by a name served by the configured private resolver. A successful
  service response is the reachability check.
* With the resolver unavailable, query a fresh private name. Expect failure.
  Check independently that no query reached the physical or shared DNS
  servers. Verify ordinary names still use the selected encrypted resolver.
* Repeat after reconnect and an account switch. Verify that the other
  account does not inherit any private rules. Check the host routes, DNS
  configuration and Kill Switch after stopping the session.

Live Mesh access, DNS leak observation and native recovery for these rules
are `not_run`. The in-memory packet and DNS tests cover local behavior only.

### 零信任私网

先请管理员在 Cloudflare 配置远端网段、DNS 服务器和访问策略。选择 Zero Trust
账号，使用 VPN、CONNECT-IP、Kill Switch、隧道 DNS 和远程代理 DNS，关闭链式代理。
进入**设置 → 高级网络设置 → Zero Trust 私网**，按上面的示例每行输入一条
私网 CIDR 或“域名后缀 空格 DNS 地址”。点击**应用修改**并重新连接。
可在账号页查看分配给设备的地址和当前会话已应用的本地规则。清空文本框并应用即可移除这些路由和 DNS 规则。

规则仅属于该账号。更具体的后缀优先，私有查询失败时不会改用公共或物理网络 DNS。
请同时填写远端网段，避免它与本地网络重叠。自行解析域名的应用、绕过 VPN 的应用
和系统多播 DNS 不一定经过这些规则。设备 IP 不能证明设备之间可达。流量经过
Cloudflare，尚未实测 Mesh 互通。

**允许 WARP-to-WARP 入站连接**默认关闭，按账号保存。仅主动访问其他设备时可保持关闭。
要双向访问，请先让管理员启用 Mesh 并为两台设备分配唯一地址，然后在两台设备的
**Zero Trust 私网**中分别开启此开关，确认风险并点击**应用修改**。无需填写私网规则。
重连后在账号页核对生效状态，并用对方设备 IP 连接。

目前支持默认设备地址段 100.96.0.0/12 和 2606:4700:cf1:1000::/64，允许向本机分配的
地址发起非分片 TCP、UDP 和 ping 请求。开关可能让获准的其他设备访问监听在本机
设备 IP 或所有接口上的服务。请先检查组织策略、防火墙和监听服务。Usque 不会自动
放行系统防火墙端口。自定义私网规则不会授权其他网段连入。关闭后请应用并等待重连，
若应用失败或仍在等待，请断开旧会话。

## Enrollment flow

1. During first-run setup, or while adding an account later, select **Cloudflare Zero Trust (Experimental)**.
2. Enter the organization's single-label team name.
3. Accept the existing Cloudflare terms and open `https://<team>.cloudflareaccess.com/warp` in the system browser.
4. Complete the organization's Access/IdP login.
5. After Access login, return to Usque. Android may show an app chooser if the official WARP® client is also installed. On Windows, starting login temporarily registers Usque as the current-user Access callback handler so Windows can forward the callback to the open window. The handler is released when a valid callback arrives. You can also paste the complete `com.cloudflare.warp://.../auth?token=...` callback or fill it from the clipboard. Manual paste remains available on all platforms.
6. Wait for Usque to finish registration, then connect with the new account.
   Its initial IPv4 and IPv6 entry addresses come from registration.
   Port and SNI are shared network settings, initially `443` and
   `speed.cloudflare.com`.

The Access assertion is never written to the profile, vault, Android saved state, or logs. It is bounded to 64 KiB, accepted only for the expected team and exact callback shape, held in memory, consumed once, and discarded after submission. A restarted Android process has no active login and rejects the callback.

## Edit endpoint addresses

Open **Settings → Advanced network settings**, choose **Edit Zero Trust
endpoints**, read the red fullscreen warning, and check that you understand the
risks and are authorized to use the endpoint. Only then can you continue editing
IPv4 and IPv6. Use numeric IP addresses from a trusted, authorized source; an
incorrect address may prevent connection. The editor does not restrict manual
addresses to Cloudflare ranges. Existing TLS and endpoint public-key checks
still apply, so an arbitrary server is not guaranteed to work.

Choose **Apply changes** to save. The addresses belong only to the current ZT
account. Cancel or Back leaves them locked; each new visit requires confirmation.
ZT has no Automatic picker. Port and SNI remain shared settings.
Home also keeps a non-dismissible privacy and data-security risk notice visible
for the selected account's saved custom addresses, an active Zero Trust
[endpoint subscription](ENDPOINT_SUBSCRIPTIONS.md), and any still-active custom ZT
session. Restoring saved defaults alone cannot dismiss the notice while the old
custom session is still running.

**Reset network defaults** stages the latest registered addresses in the draft
without unlocking risky editing. Apply to restore them. Signing in again also
restores the newly registered addresses and removes custom addresses. A failed
save or interrupted sign-in preserves the previous settings.

在 **设置 → 高级网络设置** 中选择 **编辑 Zero Trust 端点**，阅读红色全屏警告，
勾选确认风险及使用授权后继续编辑 IPv4/IPv6，再点击 **应用修改**。取消或返回不会
解锁，每次重新进入都需确认。只使用可信且获授权的端点；地址不限制 Cloudflare
网段，但仍需通过现有 TLS 和端点公钥校验。地址仅属于当前 ZT 账号，端口和 SNI
继续共享。“恢复网络默认值”暂存注册地址，应用后恢复；重新登录成功也会恢复
注册地址并移除自定义地址。保存失败或登录中断会保留之前的设置。
当前账号配置自定义地址、启用 Zero Trust [端点订阅](ENDPOINT_SUBSCRIPTIONS.md)，或当前 ZT 连接仍在使用自定义地址时，首页还会常驻
不可关闭的隐私和数据安全风险提示；仅恢复已保存设置不会提前清除仍在运行的连接警告。

## Account and registration rules

Internally, a `Profile` combines an account's identity with a copy of shared
network settings. Usque exchanges the one-time assertion for a device ID/token
and MASQUE registration (default P-256 or [optional P-384](CONFIG_IMPORT_EXPORT.md#device-keys)),
validates the returned endpoints, and saves the
identity and profile together. The rules below also cover interrupted saves.

- A profile with no provider binding, identity material, or pending identity transaction may select Consumer WARP or Zero Trust during its first provisioning. Once a provider is claimed, the existing provider boundary applies.
- Consumer profiles cannot be converted to Zero Trust profiles.
- A Zero Trust profile can sign in again only to the same organization. This refreshes its device registration, credentials, and registration-owned IPv4/IPv6 endpoint addresses and clears any custom override without replacing the shared port or SNI. Credential replacement is journaled so an interrupted local commit restores the previous credentials, registered address pair and custom override on the next startup.
- Provider and organization are mirrored in a versioned, non-secret profile binding. The vault metadata must match it; missing or conflicting metadata is invalid and may only be repaired by signing in to the bound organization. Unbound pre-feature profiles remain legacy Consumer identities.
- Zero Trust IPv4/IPv6 endpoint addresses are account-specific and may use a local override. Registration-owned addresses remain separately stored for reset and sign-in. Port and SNI are device-wide settings shared by Consumer and Zero Trust profiles; editing or resetting either from any account updates every profile. Upgrading a legacy or schema-10 configuration keeps the historical registered address pair while moving port and SNI to the shared values. An experimental schema-11 build recovers the pair from its preserved migration backup when possible; without recoverable data the identity is marked invalid and must sign in again instead of silently using Consumer addresses.
- Zero Trust profiles have no Usque WARP License operation. License copy and bind/unbind are hidden and rejected by the engine.
- A Zero Trust profile can be exported as an upstream-format `config.json` (with an extra `zero_trust_team` key) and imported from one. Import needs both endpoint addresses, applies them as the account's registered pair without any range check, never contacts Cloudflare, and treats the file as an organization account only when it carries `zero_trust_team`, the import editor's organization switch has a team name, or the repaired account is already bound to an organization. The export contains organization-issued device credentials in plain text, and removing the account does not revoke them. See [config.json import and export](CONFIG_IMPORT_EXPORT.md).
- Deleting a profile removes only local credentials. It does not revoke the device registration in the organization dashboard; an administrator must remove residual or test registrations there.
- Registration never falls back to a Consumer identity after a Zero Trust failure.

## Callback handling reference

Windows does not change the default MSI tables and does not register `com.cloudflare.warp` at install time. Paste and clipboard fill always work. Starting Zero Trust login automatically creates a temporary current-user HKCU protocol association before opening the browser; there is no Settings toggle.

The complete previous HKCU registration is retained and restored after a valid callback (including manual input), cancellation, browser-launch failure, a ten-minute timeout, or normal exit. With no previous HKCU registration, cleanup removes the temporary override and exposes the machine handler again. A browser tab closed without a callback is bounded by the timeout.

Startup retries recovery after an interrupted login and removes an old persistent association owned by this executable. Cleanup never overwrites a handler newly claimed by another app; an unresolved backup blocks another automatic takeover. If Windows refuses registration, the login launch fails and manual paste remains available.

Only non-secret protocol-handler registration is saved; Access tokens remain in memory. The first Usque window remains the single UI instance: a later launch with a callback URI restores that window, forwards the URI, and exits.

Android declares a restricted browsable intent for `com.cloudflare.warp://*.cloudflareaccess.com/auth`. An in-memory login session additionally requires the exact expected team. `onCreate` and `onNewIntent` feed the same one-shot gate; callbacks without an active login, for another team, after cancellation, after process restart, or after the first accepted callback are discarded. Co-installation with the official WARP app is allowed to produce Android's normal app chooser. Windows uses the same scheme, host, path, and single-token checks before any registration request is sent.

Re-authenticating the connected profile disconnects the active tunnel before replacing credentials and registered endpoint addresses, then reconnects with the existing shared port/SNI settings.

## Live verification and experimental boundary

Maintainer live testing against a real Cloudflare Zero Trust organization has
verified the enrollment exchange, callback handling, registered endpoint
discovery, and MASQUE tunnel connectivity (H3, H2 fallback, IPv4/IPv6,
reconnection, and cleanup) prior to release.

The feature remains labeled **Experimental** because its scope is intentionally
narrower than the Cloudflare One™ Client (no policy sync, device posture,
managed DNS, managed Split Tunnels, or managed device discovery) and depends on upstream
`zt-masque.cloudflareclient.com` enrollment policies. When re-testing against a
dedicated organization, confirm:

- enrollment policy permits the test identity and does not require unsupported posture;
- the dashboard attributes the device to the expected user;
- the returned IPv4 and IPv6 endpoints remain in Cloudflare's documented Zero Trust ranges;
- H3, H2 fallback, IPv4, IPv6, endpoint-pin refresh, and restart reconnection succeed;
- the vault, logs, diagnostic bundle, profile JSON, and Android state contain no Access assertion;
- the administrator removes every test or orphaned registration afterward.

It must never fall back to Consumer registration or probe undocumented API
variants.

---

Cloudflare, WARP and Cloudflare One are trademarks and/or registered trademarks of Cloudflare, Inc. in the United States and other jurisdictions.
