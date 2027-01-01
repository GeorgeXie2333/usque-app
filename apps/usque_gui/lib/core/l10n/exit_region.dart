// Region copy uses the same locale identifiers as the country picker.
const kExitRegionCatalogs = <String, Map<String, String>>{
  'en': {
    'region_strict': "Verify the country before allowing WARP traffic",
    'region_preflight_failed':
        "The only server did not pass the check. Cancel to keep your current connection, or continue to try switching.",
    'region_single': "Only 1 server",
    'region_quic_silent': "No QUIC reply through this server.",
    'region_migration': "Moving to direct WARP",
    'region_dns_failed': "DNS lookup failed",
    'firefox_path':
        "Fastly can see your IP and the WARP server, even if a different source wins. It does not carry your apps’ traffic.",
    'firefox_smart':
        "Smart tries up to 5 servers from available sources in 120 seconds and uses the first one ready.",
    'firefox_signin': "Sign in to Mozilla",
    'firefox_browser': "Finish signing in to Mozilla in your browser.",
    'firefox_aup': "Acceptable use policy",
    'firefox_risk':
        "Mozilla has not authorized usque-app. You use Mozilla services at your own risk, including account restrictions, quota use and service interruptions.",
    'firefox_rate': "Mozilla is limiting requests. Try again later.",
    'firefox_terms': "Terms",
    'firefox_privacy': "Privacy",
    'firefox_quota': "Remaining quota · {n}",
    'firefox_accept': "Agree and sign in",
    'firefox_remove': "Remove source",
    'firefox_pool':
        "Signing in checks your eligibility and quota and adds available servers to the WARP country list. While signed in, Smart can use them automatically to connect or reconnect. Fastly sees your IP and the WARP server. App traffic stays on WARP.",
    'region_recovery_wait': "DIRECT rules apply · Retrying in {n} s",
    'region_recovery_refresh': "Refreshing servers",
    'region_title': "WARP exit region",
    'region_intro':
        "Temporary servers help WARP connect, then disconnect. Your routing rules stay in effect.",
    'region_transport':
        "Temporarily use one HTTP/3 CONNECT-IP connection. Your saved settings stay intact.",
    'region_dns': "Resolve through WARP",
    'region_choose': "Choose a country or region",
    'region_helper': "Temporary server",
    'region_manual': "Choose server",
    'region_automatic':
        "Tries available built-in IPv6, Proton VPN and VPN Gate servers in parallel and uses the first connection that is ready. Up to 5 servers in 120 seconds.",
    'region_direct': "Connect directly to this server",
    'region_direct_warning':
        "The server can see your network address. Leave this off to connect through MASQUE.",
    'region_socks':
        "SOCKS5 requires UDP. Use localhost for a local proxy. SOCKS5 passwords are sent without encryption.",
    'region_changed': "Settings changed. Reopen this page and try again.",
    'region_no_nodes': "No servers are currently available for this region.",
    'region_failed': "Could not connect through the selected server.",
    'region_wrong_country':
        "No server led to a WARP exit in the chosen country. The connection stopped.",
    'region_sources': "Server sources",
    'region_setup':
        "Set up Proton VPN or download the VPN Gate list to continue. Connecting to WARP first can help with registration and downloads.",
    'region_get_gate': "Download server list",
    'region_unknown': "Region unknown",
    'region_observed': "Server region at setup",
    'region_mode': "Exit",
    'region_default_hint':
        "WARP assigns an exit based on your network location. No temporary servers are used.",
    'region_home_default': "Default exit",
    'region_current': "Current exit",
    'region_via': "Connected through {source}",
    'region_recent': "Recent",
    'region_all': "All countries and regions",
    'region_none_now': "No servers available right now",
    'region_switch_connected':
        "Choosing reconnects right away. For a country, finding an exit takes up to 2 minutes and pauses WARP traffic. If no server leads to that country, the connection stops.",
    'region_switch_idle': "Your choice is saved now and used when you connect.",
    'region_more': "More options",
    'region_locked':
        "Wait for the connection change to finish, or disconnect first.",
    'region_searching': "Finding an exit in {country}",
    'region_attempt': "Server {n} of {max}",
    'region_remaining': "{time} left",
    'region_badge_manual': "Manual",
    'region_clear_retry': "Use default exit and reconnect",
    'region_privacy':
        "Choosing a country may contact Proton VPN and volunteer VPN Gate servers at the same time, even when another source is used.",
    'region_direct_warp': "Direct to Cloudflare WARP",
    'region_explain_title':
        "Direct to Cloudflare WARP, exiting in the country you choose",
    'region_explain_summary':
        "Temporary servers only help set up the connection, then disconnect. They never carry your traffic.",
    'region_explain_more': "How it works",
    'region_step_setup':
        "A temporary server (built-in IPv6, Proton VPN or VPN Gate) opens the WARP connection, so Cloudflare assigns an exit in that country.",
    'region_step_migrate':
        "The same WARP connection then moves back to your network and talks to Cloudflare's official endpoint directly.",
    'region_step_release':
        "The temporary server is disconnected and WARP starts carrying your traffic. Usque then checks the exit country and reconnects through another server if it differs.",
    'region_vs_chain': "Compared with a chain proxy",
    'region_vs_speed':
        "Faster, with lower latency: no third-party server relays your traffic.",
    'region_vs_privacy':
        "More private: temporary servers are reached through WARP by default, so they never see your real IP or your later traffic.",
    'region_vs_security':
        "Safer: your traffic leaves through Cloudflare WARP, not through a third-party server.",
    'region_servers_count': "Temporary servers: {n}",
    'region_ipv6': "Built-in IPv6",
    'region_entry_hint': "Stays on WARP and only changes the exit country",
    'region_mode_off': "Default",
    'region_mode_smart': "Country",
    'region_mode_manual': "Server",
    'region_mode_smart_hint':
        "Temporary servers open WARP in the chosen country, then WARP connects directly. If the exit is in another country, Usque tries the next server and stops when none is left. Existing routing rules still apply.",
    'region_mode_manual_hint':
        "Advanced: always use one temporary server to open WARP, without choosing a country. Only the server's location at setup is shown; the final WARP exit may be elsewhere.",
    'region_h2_warp': "Cloudflare WARP via HTTP/2",
    'region_network_section': "Restricted network & optimization",
    'region_network_hint':
        "Tune carrier fallback, near-edge routing, and optional pre-migration warm-up for restrictive networks.",
    'region_carrier_title': "Connection carrier",
    'region_carrier_direct': "Direct UDP",
    'region_carrier_auto_h2': "Auto HTTP/2 fallback",
    'region_carrier_h2_relay': "HTTP/2 relay",
    'region_carrier_direct_hint':
        "Migrates WARP onto direct UDP after setup. Setup tunnel still falls back to HTTP/2 if needed.",
    'region_carrier_auto_h2_hint':
        "Prefers direct UDP and automatically switches to an HTTP/2-carried WARP path when direct UDP fails.",
    'region_carrier_h2_relay_hint':
        "Never sends direct UDP. Carries the regional WARP session over an HTTP/2 WARP underlay (slightly higher latency, 1280 B MTU).",
    'region_near_edge_pin': "Near-edge routing acceleration",
    'region_near_edge_pin_hint':
        "Anchors the direct-UDP handshake to your nearest Cloudflare edge while keeping the selected exit country. Falls back automatically if unsupported.",
    'region_near_edge_h2_note':
        "Managed automatically by the HTTP/2 relay anchor.",
    'region_grease_probes': "Pre-migration GREASE probes",
    'region_grease_probes_hint':
        "Sends QUIC GREASE Version Negotiation probes on the direct UDP socket before switching (0–16).",
    'region_cover_title': "Pre-migration cover packet file",
    'region_cover_none': "None imported",
    'region_cover_import': "Import .hex / .bin",
    'region_cover_remove': "Remove",
    'region_cover_summary': "{packets} pkts · {ms} ms",
    'region_cover_error':
        "Could not import this cover file. Check that it is a valid .hex or .bin file within 64 KiB and 5 seconds.",
    'region_h2_notice':
        "Traffic will be carried over an HTTP/2 WARP underlay instead of direct UDP.",
  },
  'zh_CN': {
    'region_strict': "核验国家或地区后才放行 WARP 流量",
    'region_preflight_failed': "唯一的辅助节点未通过预检。取消可保留当前连接，继续将尝试切换。",
    'region_single': "仅 1 个节点",
    'region_quic_silent': "通过此节点未收到 QUIC 响应。",
    'region_migration': "正在迁回直连 WARP",
    'region_dns_failed': "DNS 解析失败",
    'firefox_path': "即使其他来源胜出，Fastly 也可能看到你的 IP 和 WARP 服务器地址。应用流量不经过它。",
    'firefox_smart': "Smart 会在 120 秒内从可用来源尝试最多 5 个节点，使用最先连通的节点。",
    'firefox_signin': "登录 Mozilla 账号",
    'firefox_browser': "请在浏览器中完成 Mozilla 账号登录。",
    'firefox_aup': "可接受使用政策",
    'firefox_risk':
        "usque-app 未获得 Mozilla 授权。使用 Mozilla 服务须自行承担账号受限、额度消耗和服务中断等风险。",
    'firefox_rate': "Mozilla 已限制请求频率，请稍后再试。",
    'firefox_terms': "服务条款",
    'firefox_privacy': "隐私声明",
    'firefox_quota': "剩余额度 · {n}",
    'firefox_accept': "同意并登录",
    'firefox_remove': "移除来源",
    'firefox_pool':
        "登录后会核验资格和额度，并将可用节点加入 WARP 国家列表。登录有效期间，Smart 可在连接和重连时自动选用这些节点。Fastly 能看到你的 IP 和 WARP 服务器地址。应用流量仍由 WARP 承载。",
    'region_recovery_wait': "直连规则生效 · {n} 秒后重试",
    'region_recovery_refresh': "正在刷新服务器列表",
    'region_title': "WARP 出口地区",
    'region_intro': "辅助节点只在建立 WARP 连接时使用，连接迁移后即断开。原有分流规则继续生效。",
    'region_transport': "地区模式临时使用一条 HTTP/3 CONNECT-IP 连接，保留原设置。",
    'region_dns': "通过 WARP 解析",
    'region_choose': "选择国家或地区",
    'region_helper': "辅助节点",
    'region_manual': "手动指定",
    'region_automatic':
        "同时尝试可用的内置 IPv6、Proton VPN 和 VPN Gate 辅助节点，使用最先就绪的连接。每轮最多 5 个节点，最长 120 秒。",
    'region_direct': "直连此节点",
    'region_direct_warning': "直连时节点能看到本机网络地址。关闭此项可通过 MASQUE 连接。",
    'region_socks': "SOCKS5 需要支持 UDP。本机代理可填写 localhost。SOCKS5 密码以明文发送。",
    'region_changed': "设置已变化，请重新打开此页再试。",
    'region_no_nodes': "该地区当前没有可用的辅助节点。",
    'region_failed': "无法通过指定的辅助节点连接。",
    'region_wrong_country': "没有辅助节点能提供所选国家的 WARP 出口，已停止连接。",
    'region_sources': "辅助节点来源",
    'region_setup':
        "请先设置 Proton VPN 或下载 VPN Gate 服务器列表，完成任一项即可继续。建议先连接普通 WARP，方便注册和下载。",
    'region_get_gate': "下载服务器列表",
    'region_unknown': "地区未知",
    'region_observed': "辅助节点地区（建连时）",
    'region_mode': "出口",
    'region_default_hint': "WARP 按你的网络位置分配出口，不使用辅助节点。",
    'region_home_default': "默认出口",
    'region_current': "当前出口",
    'region_via': "经 {source} 建立",
    'region_recent': "最近使用",
    'region_all': "全部国家和地区",
    'region_none_now': "暂无可用节点",
    'region_switch_connected':
        "选择后会立即重新连接。指定国家时，寻找出口最长约 2 分钟，期间暂停 WARP 流量；没有节点能到达该国家时断开连接。",
    'region_switch_idle': "选择后立即保存，连接时使用。",
    'region_more': "更多选项",
    'region_locked': "请等待当前连接变化完成，或先断开连接。",
    'region_searching': "正在寻找{country}出口",
    'region_attempt': "第 {n}/{max} 个节点",
    'region_remaining': "剩余 {time}",
    'region_badge_manual': "手动",
    'region_clear_retry': "改用默认出口并重连",
    'region_privacy': "按国家选择时，可能同时联系 Proton VPN 和 VPN Gate 志愿者节点，即使最终使用的是其他来源。",
    'region_direct_warp': "直连 Cloudflare WARP",
    'region_explain_title': "直连 Cloudflare WARP，出口位于所选国家",
    'region_explain_summary': "辅助节点仅用于建立连接，随后断开，不转发你的流量。",
    'region_explain_more': "工作原理",
    'region_step_setup':
        "先借助辅助节点（内置 IPv6、Proton VPN 或 VPN Gate）建立 WARP 连接，使 Cloudflare 分配该国家的出口。",
    'region_step_migrate': "随后同一条 WARP 连接迁回你的网络，直连 Cloudflare 官方端点。",
    'region_step_release': '辅助节点断开，WARP 开始承载流量。随后核验出口国家，不符时自动切换到其他辅助节点并重新连接。',
    'region_vs_chain': "与链式代理相比",
    'region_vs_speed': "更快、延迟更低：没有第三方节点转发你的流量。",
    'region_vs_privacy': "更私密：辅助节点默认经 WARP 访问，看不到你的真实 IP，也接触不到之后的流量。",
    'region_vs_security': "更安全：流量从 Cloudflare WARP 出口离开，而不是第三方节点。",
    'region_servers_count': "{n} 个辅助节点",
    'region_ipv6': "内置 IPv6",
    'region_entry_hint': "仍走 WARP，只更换出口国家",
    'region_mode_off': "默认",
    'region_mode_smart': "按国家",
    'region_mode_manual': "指定节点",
    'region_mode_smart_hint':
        '借助辅助节点在所选国家建立 WARP 连接，随后直连。出口不在所选国家时自动切换到下一个节点，全部不符则停止连接。现有分流规则继续生效。',
    'region_mode_manual_hint':
        "高级：固定用一个辅助节点建立 WARP 连接，不指定国家。只显示建连时节点的实测地区，最终出口可能位于其他地区。",
    'region_h2_warp': "经 HTTP/2 连接 Cloudflare WARP",
    'region_network_section': "受限网络与连接优化",
    'region_network_hint': "针对受限网络调整回退承载方式、就近边缘加速及可选迁移前预热。",
    'region_carrier_title': "连接承载方式",
    'region_carrier_direct': "直连 UDP",
    'region_carrier_auto_h2': "自动回退 HTTP/2",
    'region_carrier_h2_relay': "始终 HTTP/2 中继",
    'region_carrier_direct_hint': "建立后迁移到直连 UDP；引导隧道在 UDP 受阻时仍会自动回退到 HTTP/2。",
    'region_carrier_auto_h2_hint':
        "优先使用直连 UDP；当直连 UDP 不通或迁移失败时，自动切换为经 HTTP/2 承载的 WARP 路径。",
    'region_carrier_h2_relay_hint':
        "全程零直连 UDP，经 HTTP/2 WARP 底层承载目标地区会话（延迟略高，内层 MTU 1280 字节）。",
    'region_near_edge_pin': "就近边缘接入加速",
    'region_near_edge_pin_hint':
        "保持目标国出口的同时将直连 UDP 握手锚定到就近 Cloudflare 边缘节点，遇不支持时自动回退。",
    'region_near_edge_h2_note': "HTTP/2 中继模式下自动锁定中继节点，无需单独配置。",
    'region_grease_probes': "迁移前 GREASE 探测",
    'region_grease_probes_hint':
        "切回直连 UDP 前在目标 4 元组发送 QUIC GREASE 版本协商探测包（0–16 次）。",
    'region_cover_title': "迁移前掩护数据包",
    'region_cover_none': "未导入",
    'region_cover_import': "导入 .hex / .bin",
    'region_cover_remove': "清除",
    'region_cover_summary': "{packets} 个包 · {ms} ms",
    'region_cover_error':
        "无法导入该掩护包文件。请确认为有效的 .hex 或 .bin 文件，大小不超过 64 KiB 且总重放时长不超过 5 秒。",
    'region_h2_notice': "流量将通过 HTTP/2 WARP 底层中继承载，而非直连 UDP。",
  },
  'zh_TW': {
    'region_strict': "確認國家或地區後才允許 WARP 流量",
    'region_preflight_failed': "唯一的輔助節點未通過預先檢查。取消可保留目前連線，繼續將嘗試切換。",
    'region_single': "僅 1 個節點",
    'region_quic_silent': "透過此節點未收到 QUIC 回應。",
    'region_migration': "正在切至直連 WARP",
    'region_dns_failed': "DNS 解析失敗",
    'firefox_path': "即使其他來源勝出，Fastly 也可能看到你的 IP 和 WARP 伺服器位址。應用程式流量不經過它。",
    'firefox_smart': "Smart 會在 120 秒內從可用來源嘗試最多 5 個節點，使用最先連通的節點。",
    'firefox_signin': "登入 Mozilla 帳號",
    'firefox_browser': "請在瀏覽器中完成 Mozilla 帳號登入。",
    'firefox_aup': "可接受使用政策",
    'firefox_risk':
        "usque-app 未獲 Mozilla 授權。若你選擇透過 usque-app 使用 Mozilla 服務，須自行承擔帳號受限、額度消耗及服務中斷等風險。",
    'firefox_rate': "Mozilla 已限制請求頻率，請稍後再試。",
    'firefox_terms': "服務條款",
    'firefox_privacy': "隱私權聲明",
    'firefox_quota': "剩餘額度 · {n}",
    'firefox_accept': "同意並登入",
    'firefox_remove': "移除來源",
    'firefox_pool':
        "登入後會確認資格和額度，並將可用節點加入 WARP 國家清單。登入期間，Smart 可在連線和重新連線時自動選用這些節點。Fastly 可看到你的 IP 和 WARP 伺服器位址。應用程式流量仍由 WARP 傳送。",
    'region_recovery_wait': "直連規則生效 · {n} 秒後重試",
    'region_recovery_refresh': "正在重新整理伺服器清單",
    'region_title': "WARP 出口地區",
    'region_intro': "輔助節點只在建立 WARP 連線時使用，連線遷移後即中斷。原有分流規則繼續生效。",
    'region_transport': "地區模式暫時使用一條 HTTP/3 CONNECT-IP 連線，保留原設定。",
    'region_dns': "透過 WARP 解析",
    'region_choose': "選擇國家或地區",
    'region_helper': "輔助節點",
    'region_manual': "手動指定",
    'region_automatic':
        "同時嘗試可用的內建 IPv6、Proton VPN 和 VPN Gate 輔助節點，使用最先就緒的連線。每輪最多 5 個節點，最長 120 秒。",
    'region_direct': "直接連線至此節點",
    'region_direct_warning': '直接連線時，節點能看到你的網路位址。關閉此選項可透過 MASQUE 連線。',
    'region_socks': "SOCKS5 需支援 UDP。本機代理可填寫 localhost。SOCKS5 密碼以明文傳送。",
    'region_changed': "設定已變更，請重新開啟此頁再試。",
    'region_no_nodes': "此地區目前沒有可用的輔助節點。",
    'region_failed': "無法透過指定的輔助節點連線。",
    'region_wrong_country': "沒有輔助節點能提供所選國家的 WARP 出口，已停止連線。",
    'region_sources': "輔助節點來源",
    'region_setup':
        "請先設定 Proton VPN 或下載 VPN Gate 伺服器清單，完成其中一項即可繼續。建議先連線至一般 WARP，方便註冊和下載。",
    'region_get_gate': "下載伺服器清單",
    'region_unknown': "地區不明",
    'region_observed': "輔助節點地區（連線時）",
    'region_mode': "出口",
    'region_default_hint': "WARP 依你的網路位置分配出口，不使用輔助節點。",
    'region_home_default': "預設出口",
    'region_current': "目前出口",
    'region_via': "經 {source} 建立",
    'region_recent': "最近使用",
    'region_all': "所有國家和地區",
    'region_none_now': "目前沒有可用節點",
    'region_switch_connected':
        "選擇後會立即重新連線。指定國家時，尋找出口最長約 2 分鐘，期間暫停 WARP 流量；沒有節點能到達該國家時中斷連線。",
    'region_switch_idle': "選擇後立即儲存，連線時使用。",
    'region_more': "更多選項",
    'region_locked': "請等待目前的連線變更完成，或先中斷連線。",
    'region_searching': "正在尋找{country}出口",
    'region_attempt': "第 {n}/{max} 個節點",
    'region_remaining': "剩餘 {time}",
    'region_badge_manual': "手動",
    'region_clear_retry': "改用預設出口並重新連線",
    'region_privacy': "按國家選擇時，可能同時聯絡 Proton VPN 和 VPN Gate 志願者節點，即使最後使用的是其他來源。",
    'region_direct_warp': "直連 Cloudflare WARP",
    'region_explain_title': "直連 Cloudflare WARP，出口位於所選國家",
    'region_explain_summary': "輔助節點僅用於建立連線，隨後中斷，不轉送你的流量。",
    'region_explain_more': "運作方式",
    'region_step_setup':
        "先透過輔助節點（內建 IPv6、Proton VPN 或 VPN Gate）建立 WARP 連線，讓 Cloudflare 分配該國家的出口。",
    'region_step_migrate': "隨後同一條 WARP 連線遷回你的網路，直連 Cloudflare 官方端點。",
    'region_step_release': '輔助節點中斷，WARP 開始承載流量。隨後驗證出口國家，不符時自動切換到其他輔助節點並重新連線。',
    'region_vs_chain': "與鏈式代理相比",
    'region_vs_speed': "更快、延遲更低：沒有第三方節點轉送你的流量。",
    'region_vs_privacy': "更私密：輔助節點預設透過 WARP 存取，看不到你的真實 IP，也接觸不到之後的流量。",
    'region_vs_security': "更安全：流量從 Cloudflare WARP 出口離開，而不是第三方節點。",
    'region_servers_count': "{n} 個輔助節點",
    'region_ipv6': "內建 IPv6",
    'region_entry_hint': "仍走 WARP，只更換出口國家",
    'region_mode_off': "預設",
    'region_mode_smart': "按國家",
    'region_mode_manual': "指定節點",
    'region_mode_smart_hint':
        '透過輔助節點在所選國家建立 WARP 連線，隨後直連。出口不在所選國家時自動切換到下一個節點，全部不符則停止連線。現有分流規則繼續生效。',
    'region_mode_manual_hint':
        "進階：固定使用一個輔助節點建立 WARP 連線，不指定國家。只顯示建立連線時節點的實測地區，最終出口可能位於其他地區。",
    'region_h2_warp': "經 HTTP/2 連線 Cloudflare WARP",
    'region_network_section': "受限網路與連線最佳化",
    'region_network_hint': "針對受限網路調整回退承載方式、就近邊緣加速及選用遷移前預熱。",
    'region_carrier_title': "連線承載方式",
    'region_carrier_direct': "直連 UDP",
    'region_carrier_auto_h2': "自動回退 HTTP/2",
    'region_carrier_h2_relay': "始終 HTTP/2 中繼",
    'region_carrier_direct_hint': "建立後遷移到直連 UDP；引導通道在 UDP 受阻時仍會自動回退至 HTTP/2。",
    'region_carrier_auto_h2_hint':
        "優先使用直連 UDP；當直連 UDP 不通或遷移失敗時，自動切換為經 HTTP/2 承載的 WARP 路徑。",
    'region_carrier_h2_relay_hint':
        "全程零直連 UDP，經 HTTP/2 WARP 底層承載目標地區工作階段（延遲略高，內層 MTU 1280 位元組）。",
    'region_near_edge_pin': "就近邊緣接入加速",
    'region_near_edge_pin_hint':
        "保持目標國出口的同時將直連 UDP 交握錨定至就近 Cloudflare 邊緣節點，不支援時自動回退。",
    'region_near_edge_h2_note': "HTTP/2 中繼模式下由中繼錨點自動管理。",
    'region_grease_probes': "遷移前 GREASE 探測",
    'region_grease_probes_hint':
        "切回直連 UDP 前在目標 UDP 連線發送 QUIC GREASE 版本協商探測封包（0–16 次）。",
    'region_cover_title': "遷移前掩護封包檔案",
    'region_cover_none': "尚未匯入",
    'region_cover_import': "匯入 .hex / .bin",
    'region_cover_remove': "移除",
    'region_cover_summary': "{packets} 個封包 · {ms} ms",
    'region_cover_error':
        "無法匯入此掩護封包檔案。請確認為有效的 .hex 或 .bin 檔案，大小不超過 64 KiB 且總重播時間不超過 5 秒。",
    'region_h2_notice': "流量將透過 HTTP/2 WARP 底層中繼承載，而非直連 UDP。",
  },
  'zh_HK': {
    'region_strict': "確認國家或地區後才允許 WARP 流量",
    'region_preflight_failed': "唯一的輔助節點未通過預先檢查。取消可保留目前連線，繼續將嘗試切換。",
    'region_single': "只有 1 個節點",
    'region_quic_silent': "透過此節點未收到 QUIC 回應。",
    'region_migration': "正在切換至直連 WARP",
    'region_dns_failed': "DNS 解析失敗",
    'firefox_path': "即使最終選用其他來源，Fastly 亦可能看到你的 IP 及 WARP 伺服器地址。應用程式流量不會經過它。",
    'firefox_smart': "Smart 會在 120 秒內嘗試最多 5 個可用節點，選用最先連通的節點。",
    'firefox_signin': "登入 Mozilla 帳戶",
    'firefox_browser': "請在瀏覽器完成 Mozilla 帳戶登入。",
    'firefox_aup': "可接受使用政策",
    'firefox_risk':
        "usque-app 未獲 Mozilla 授權。如你選擇透過 usque-app 使用 Mozilla 服務，須自行承擔帳戶受限、額度消耗及服務中斷等風險。",
    'firefox_rate': "Mozilla 已限制請求次數，請稍後再試。",
    'firefox_terms': "服務條款",
    'firefox_privacy': "私隱聲明",
    'firefox_quota': "剩餘限額 · {n}",
    'firefox_accept': "同意並登入",
    'firefox_remove': "移除來源",
    'firefox_pool':
        "登入後會核對資格及額度，並將可用節點加入 WARP 國家清單。登入期間，Smart 可在連線和重新連線時自動選用這些節點。Fastly 可見你的 IP 及 WARP 伺服器地址。應用程式流量仍由 WARP 傳送。",
    'region_recovery_wait': "直連規則生效 · {n} 秒後重試",
    'region_recovery_refresh': "正在重新整理伺服器列表",
    'region_title': "WARP 出口地區",
    'region_intro': "輔助節點只在建立 WARP 連線時使用，連線轉移後便會中斷。原有分流規則繼續生效。",
    'region_transport': "地區模式暫時使用一條 HTTP/3 CONNECT-IP 連線，保留原有設定。",
    'region_dns': "經 WARP 解析",
    'region_choose': "選擇國家或地區",
    'region_helper': "輔助節點",
    'region_manual': "手動指定",
    'region_automatic':
        "同時嘗試可用的內置 IPv6、Proton VPN 和 VPN Gate 輔助節點，使用最先就緒的連線。每輪最多 5 個節點，最長 120 秒。",
    'region_direct': "直接連接此節點",
    'region_direct_warning': '直接連線時節點可看到你的網絡地址。關閉此選項可經 MASQUE 連線。',
    'region_socks': "SOCKS5 須支援 UDP。本機代理可填寫 localhost。SOCKS5 密碼以明文傳送。",
    'region_changed': "設定已更改，請重新開啟此頁再試。",
    'region_no_nodes': "此地區暫時沒有可用的輔助節點。",
    'region_failed': "無法經指定的輔助節點連線。",
    'region_wrong_country': "沒有輔助節點能提供所選國家的 WARP 出口，已停止連線。",
    'region_sources': "輔助節點來源",
    'region_setup':
        "請先設定 Proton VPN 或下載 VPN Gate 伺服器清單，完成其中一項即可繼續。建議先連接一般 WARP，方便註冊及下載。",
    'region_get_gate': "下載伺服器清單",
    'region_unknown': "地區不明",
    'region_observed': "輔助節點地區（連線時）",
    'region_mode': "出口",
    'region_default_hint': "WARP 按你的網絡位置分配出口，不使用輔助節點。",
    'region_home_default': "預設出口",
    'region_current': "目前出口",
    'region_via': "經 {source} 建立",
    'region_recent': "最近使用",
    'region_all': "所有國家和地區",
    'region_none_now': "暫時沒有可用節點",
    'region_switch_connected':
        "選擇後會立即重新連線。指定國家時，尋找出口最長約 2 分鐘，期間暫停 WARP 流量；沒有節點能到達該國家時中斷連線。",
    'region_switch_idle': "選擇後立即儲存，連線時使用。",
    'region_more': "更多選項",
    'region_locked': "請等待目前的連線變更完成，或先中斷連線。",
    'region_searching': "正在尋找{country}出口",
    'region_attempt': "第 {n}/{max} 個節點",
    'region_remaining': "剩餘 {time}",
    'region_badge_manual': "手動",
    'region_clear_retry': "改用預設出口並重新連線",
    'region_privacy': "按國家選擇時，可能同時聯絡 Proton VPN 及 VPN Gate 義工節點，即使最後使用的是其他來源。",
    'region_direct_warp': "直連 Cloudflare WARP",
    'region_explain_title': "直連 Cloudflare WARP，出口位於所選國家",
    'region_explain_summary': "輔助節點僅用於建立連線，隨後中斷，不會轉送你的流量。",
    'region_explain_more': "運作方式",
    'region_step_setup':
        "先經輔助節點（內置 IPv6、Proton VPN 或 VPN Gate）建立 WARP 連線，令 Cloudflare 分配該國家的出口。",
    'region_step_migrate': "隨後同一條 WARP 連線轉回你的網絡，直連 Cloudflare 官方端點。",
    'region_step_release': '輔助節點中斷，WARP 開始承載流量。隨後驗證出口國家，不符時自動切換到其他輔助節點並重新連線。',
    'region_vs_chain': "與鏈式代理相比",
    'region_vs_speed': "更快、延遲更低：沒有第三方節點轉送你的流量。",
    'region_vs_privacy': "更私密：輔助節點預設經 WARP 連接，看不到你的真實 IP，亦接觸不到之後的流量。",
    'region_vs_security': "更安全：流量經 Cloudflare WARP 出口離開，而非第三方節點。",
    'region_servers_count': "{n} 個輔助節點",
    'region_ipv6': "內置 IPv6",
    'region_entry_hint': "仍經 WARP，只更換出口國家",
    'region_mode_off': "預設",
    'region_mode_smart': "按國家",
    'region_mode_manual': "指定節點",
    'region_mode_smart_hint':
        '經輔助節點在所選國家建立 WARP 連線，隨後直連。出口不在所選國家時自動切換到下一個節點，全部不符則停止連線。現有分流規則繼續生效。',
    'region_mode_manual_hint':
        "進階：固定使用一個輔助節點建立 WARP 連線，不指定國家。只顯示建立連線時節點的實測地區，最終出口可能位於其他地區。",
    'region_h2_warp': "經 HTTP/2 連線 Cloudflare WARP",
    'region_network_section': "受限網絡與連線優化",
    'region_network_hint': "針對受限網絡調整回退承載方式、就近邊緣加速及可選遷移前預熱。",
    'region_carrier_title': "連線承載方式",
    'region_carrier_direct': "直連 UDP",
    'region_carrier_auto_h2': "自動回退 HTTP/2",
    'region_carrier_h2_relay': "始終 HTTP/2 中繼",
    'region_carrier_direct_hint': "建立後遷移到直連 UDP；引導通道在 UDP 受阻時仍會自動回退至 HTTP/2。",
    'region_carrier_auto_h2_hint':
        "優先使用直連 UDP；當直連 UDP 不通或遷移失敗時，自動切換為經 HTTP/2 承載的 WARP 路徑。",
    'region_carrier_h2_relay_hint':
        "全程零直連 UDP，經 HTTP/2 WARP 底層承載目標地區工作階段（延遲略高，內層 MTU 1280 位元組）。",
    'region_near_edge_pin': "就近邊緣接入加速",
    'region_near_edge_pin_hint':
        "保持目標國出口的同時將直連 UDP 握手錨定至就近 Cloudflare 邊緣節點，不支援時自動回退。",
    'region_near_edge_h2_note': "HTTP/2 中繼模式下由中繼錨點自動管理。",
    'region_grease_probes': "遷移前 GREASE 探測",
    'region_grease_probes_hint':
        "切回直連 UDP 前在目標 UDP 連線發送 QUIC GREASE 版本協商探測封包（0–16 次）。",
    'region_cover_title': "遷移前掩護封包檔案",
    'region_cover_none': "尚未匯入",
    'region_cover_import': "匯入 .hex / .bin",
    'region_cover_remove': "移除",
    'region_cover_summary': "{packets} 個封包 · {ms} ms",
    'region_cover_error':
        "無法匯入此掩護封包檔案。請確認為有效的 .hex 或 .bin 檔案，大小不超過 64 KiB 且總重播時間不超過 5 秒。",
    'region_h2_notice': "流量將透過 HTTP/2 WARP 底層中繼承載，而非直連 UDP。",
  },
  'ja': {
    'region_strict': "国の確認後にのみ WARP 通信を許可",
    'region_preflight_failed':
        "唯一のサーバーが事前確認に失敗しました。キャンセルで現在の接続を維持し、続行で切り替えを試します。",
    'region_single': "サーバーは 1 台のみ",
    'region_quic_silent': "このサーバー経由で QUIC 応答がありません。",
    'region_migration': "WARP 直結に移行中",
    'region_dns_failed': "DNS 解決に失敗",
    'firefox_path':
        "他の接続元が選ばれても、Fastly には IP と WARP サーバーが見えることがあります。アプリの通信は経由しません。",
    'firefox_smart': "Smart は 120 秒以内に最大 5 台の利用可能なサーバーを試し、最初に接続できたものを使います。",
    'firefox_signin': "Mozilla アカウントにログイン",
    'firefox_browser': "ブラウザーで Mozilla アカウントへのログインを完了してください。",
    'firefox_aup': "利用規定",
    'firefox_risk':
        "usque-app は Mozilla の許可を得ていません。usque-app 経由で Mozilla のサービスを利用する場合、アカウントの制限、利用枠の消費、サービスの中断などのリスクは利用者が負います。",
    'firefox_rate': "Mozilla がリクエストを制限しています。後でもう一度お試しください。",
    'firefox_terms': "利用規約",
    'firefox_privacy': "プライバシー",
    'firefox_quota': "残りの通信量 · {n}",
    'firefox_accept': "同意してログイン",
    'firefox_remove': "接続元を削除",
    'firefox_pool':
        "ログインすると利用資格と残量を確認し、利用可能なサーバーを WARP の国一覧に追加します。ログイン中は接続や再接続の際に Smart が自動で選択できます。Fastly には IP と WARP サーバーが見えます。アプリの通信は WARP が運びます。",
    'region_recovery_wait': "DIRECT ルール有効 · {n} 秒後に再試行",
    'region_recovery_refresh': "サーバー一覧を更新中",
    'region_title': "WARP の出口地域",
    'region_intro': "一時サーバーは WARP 接続の確立後に切断されます。既存のルーティング規則は維持されます。",
    'region_transport': "一時的に HTTP/3 CONNECT-IP 接続を 1 本使用します。保存済みの設定は維持されます。",
    'region_dns': "WARP 経由で名前解決",
    'region_choose': "国または地域を選択",
    'region_helper': "一時サーバー",
    'region_manual': "手動で選択",
    'region_automatic':
        "利用可能な内蔵 IPv6、Proton VPN、VPN Gate の一時サーバーを同時に試し、最初に準備できた接続を使います。120 秒以内に最大 5 台を試します。",
    'region_direct': "このサーバーに直接接続",
    'region_direct_warning':
        "直接接続するとサーバーにネットワークアドレスが伝わります。オフにすると MASQUE を経由します。",
    'region_socks':
        "SOCKS5 は UDP 対応が必要です。ローカルの場合は localhost を指定します。SOCKS5 のパスワードは平文で送信されます。",
    'region_changed': "設定が変わりました。ページを開き直してください。",
    'region_no_nodes': "この地域で現在利用できるサーバーはありません。",
    'region_failed': "指定のサーバー経由で接続できませんでした。",
    'region_wrong_country': "選んだ国の WARP 出口に到達できるサーバーがないため、接続を停止しました。",
    'region_sources': "サーバーの提供元",
    'region_setup':
        "Proton VPN を設定するか、VPN Gate のサーバー一覧をダウンロードしてください。先に WARP に接続すると登録やダウンロードが成功しやすくなります。",
    'region_get_gate': "サーバー一覧をダウンロード",
    'region_unknown': "地域不明",
    'region_observed': "接続時のサーバー地域",
    'region_mode': "出口",
    'region_default_hint': "WARP がネットワークの場所に応じて出口を割り当てます。一時サーバーは使いません。",
    'region_home_default': "既定の出口",
    'region_current': "現在の出口",
    'region_via': "{source} 経由で接続",
    'region_recent': "最近使用",
    'region_all': "すべての国と地域",
    'region_none_now': "現在利用できるサーバーはありません",
    'region_switch_connected':
        "選ぶとすぐに再接続します。国を指定した場合、出口の検索に最大約 2 分かかり、その間 WARP の通信は止まります。その国に出られるサーバーがない場合は接続を停止します。",
    'region_switch_idle': "選択はすぐに保存され、接続時に使われます。",
    'region_more': "その他のオプション",
    'region_locked': "接続の変更が終わるまで待つか、先に切断してください。",
    'region_searching': '{country}の出口を探しています',
    'region_attempt': "サーバー {n}/{max}",
    'region_remaining': "残り {time}",
    'region_badge_manual': "手動",
    'region_clear_retry': "既定の出口で再接続",
    'region_privacy':
        "国で指定すると、最終的に別の提供元が使われる場合でも、Proton VPN と VPN Gate のボランティアサーバーに同時に接続することがあります。",
    'region_direct_warp': "Cloudflare WARP に直接接続",
    'region_explain_title': "WARP に直接接続、出口は選んだ国に",
    'region_explain_summary': "一時サーバーは接続の確立を手伝うだけで、その後切断されます。通信を中継することはありません。",
    'region_explain_more': "仕組み",
    'region_step_setup':
        "一時サーバー（内蔵 IPv6、Proton VPN、VPN Gate）を経由して WARP 接続を開き、Cloudflare にその国の出口を割り当てさせます。",
    'region_step_migrate':
        "続いて同じ WARP 接続をお使いのネットワークに戻し、Cloudflare の公式エンドポイントへ直接接続します。",
    'region_step_release':
        "一時サーバーを切断し、WARP が通信を開始します。その後に出口の国を確認し、異なる場合は別のサーバーで再接続します。",
    'region_vs_chain': "チェーンプロキシとの違い",
    'region_vs_speed': "高速・低遅延：第三者のサーバーが通信を中継しません。",
    'region_vs_privacy':
        "プライバシー：一時サーバーには既定で WARP 経由で接続するため、実際の IP やその後の通信は見えません。",
    'region_vs_security': "安全性：通信は第三者のサーバーではなく Cloudflare WARP から出ていきます。",
    'region_servers_count': "一時サーバー {n} 台",
    'region_ipv6': "内蔵 IPv6",
    'region_entry_hint': "WARP のまま出口の国だけを変更",
    'region_mode_off': "既定",
    'region_mode_smart': "国で指定",
    'region_mode_manual': "サーバー指定",
    'region_mode_smart_hint':
        "一時サーバーを使って選んだ国で WARP 接続を開き、その後は直接接続します。出口が別の国の場合は次のサーバーを試し、残りがなければ接続を停止します。既存のルーティング規則は維持されます。",
    'region_mode_manual_hint':
        "詳細設定：国を選ばず、特定の一時サーバーで WARP 接続を開きます。表示されるのは接続時に確認したサーバーの地域のみで、最終的な出口は別の地域になる場合があります。",
    'region_h2_warp': "HTTP/2 経由の Cloudflare WARP",
    'region_network_section': "制限ネットワークと接続最適化",
    'region_network_hint':
        "制限されたネットワーク向けにキャリアのフォールバック、近接エッジ最適化、移行前ウォームアップを調整します。",
    'region_carrier_title': "接続キャリア",
    'region_carrier_direct': "直接 UDP",
    'region_carrier_auto_h2': "HTTP/2 自動フォールバック",
    'region_carrier_h2_relay': "HTTP/2 リレー",
    'region_carrier_direct_hint':
        "確立後に直接 UDP へ移行します。準備トンネルは必要に応じて HTTP/2 にフォールバックします。",
    'region_carrier_auto_h2_hint':
        "直接 UDP を優先し、利用できない場合や移行に失敗した場合は自動で HTTP/2 経由の WARP に切り替えます。",
    'region_carrier_h2_relay_hint':
        "直接 UDP を一切使用せず、HTTP/2 WARP 経由で地域セッションを運びます（遅延はやや増加、MTU 1280 B）。",
    'region_near_edge_pin': "近接エッジ経路の高速化",
    'region_near_edge_pin_hint':
        "選択した出口国を維持したまま直接 UDP ハンドシェイクを最寄りの Cloudflare エッジに固定します。非対応時は自動で戻ります。",
    'region_near_edge_h2_note': "HTTP/2 リレーアンカーによって自動管理されます。",
    'region_grease_probes': "移行前 GREASE プローブ",
    'region_grease_probes_hint':
        "直接 UDP へ切り替える前に QUIC GREASE バージョンネゴシエーションプローブを送信します（0–16）。",
    'region_cover_title': "移行前カバーパケットファイル",
    'region_cover_none': "未インポート",
    'region_cover_import': ".hex / .bin をインポート",
    'region_cover_remove': "削除",
    'region_cover_summary': "{packets} パケット · {ms} ms",
    'region_cover_error':
        "カバーファイルをインポートできませんでした。64 KiB・5 秒以内の有効な .hex または .bin ファイルか確認してください。",
    'region_h2_notice': "通信は直接 UDP ではなく HTTP/2 WARP アンダーレイ経由で運ばれます。",
  },
  'ko': {
    'region_strict': "국가 확인 후에만 WARP 트래픽 허용",
    'region_preflight_failed':
        "유일한 서버의 사전 확인에 실패했습니다. 취소하면 현재 연결을 유지하고 계속하면 전환을 시도합니다.",
    'region_single': "서버 1개만 있음",
    'region_quic_silent': "이 서버에서 QUIC 응답이 없습니다.",
    'region_migration': "WARP 직접 연결로 전환 중",
    'region_dns_failed': "DNS 조회 실패",
    'firefox_path':
        "다른 공급원이 선택되어도 Fastly는 IP와 WARP 서버를 볼 수 있습니다. 앱 트래픽은 통과하지 않습니다.",
    'firefox_smart': "Smart는 120초 동안 사용 가능한 서버를 최대 5개까지 시도하고 먼저 연결된 서버를 사용합니다.",
    'firefox_signin': "Mozilla 계정 로그인",
    'firefox_browser': "브라우저에서 Mozilla 계정 로그인을 완료하세요.",
    'firefox_aup': "이용 정책",
    'firefox_risk':
        "usque-app은 Mozilla의 승인을 받지 않았습니다. usque-app을 통해 Mozilla 서비스를 이용하면 계정 제한, 할당량 소모, 서비스 중단 등의 위험을 본인이 부담합니다.",
    'firefox_rate': "Mozilla가 요청을 제한하고 있습니다. 나중에 다시 시도하세요.",
    'firefox_terms': "이용 약관",
    'firefox_privacy': "개인정보 처리방침",
    'firefox_quota': "남은 할당량 · {n}",
    'firefox_accept': "동의하고 로그인",
    'firefox_remove': "공급원 제거",
    'firefox_pool':
        "로그인하면 이용 자격과 할당량을 확인하고 사용 가능한 서버를 WARP 국가 목록에 추가합니다. 로그인 중에는 연결 및 재연결 시 Smart가 자동으로 선택할 수 있습니다. Fastly는 IP와 WARP 서버를 볼 수 있습니다. 앱 트래픽은 WARP를 통해 전송됩니다.",
    'region_recovery_wait': "DIRECT 규칙 적용 중 · {n}초 후 다시 시도",
    'region_recovery_refresh': "서버 목록 업데이트 중",
    'region_title': "WARP 출구 지역",
    'region_intro': "임시 서버는 WARP 연결이 설정되면 해제됩니다. 기존 라우팅 규칙은 유지됩니다.",
    'region_transport': "HTTP/3 CONNECT-IP 연결 하나를 임시로 사용합니다. 저장된 설정은 유지됩니다.",
    'region_dns': "WARP를 통해 확인",
    'region_choose': "국가 또는 지역 선택",
    'region_helper': "임시 서버",
    'region_manual': "수동 선택",
    'region_automatic':
        "사용 가능한 내장 IPv6, Proton VPN, VPN Gate 임시 서버를 동시에 시도하고 가장 먼저 준비된 연결을 사용합니다. 120초 이내에 최대 5개 서버를 시도합니다.",
    'region_direct': "이 서버에 직접 연결",
    'region_direct_warning': "직접 연결하면 서버에 네트워크 주소가 노출됩니다. 끄면 MASQUE를 사용합니다.",
    'region_socks':
        "SOCKS5는 UDP를 지원해야 합니다. 로컬 프록시는 localhost를 입력하세요. SOCKS5 암호는 평문으로 전송됩니다.",
    'region_changed': "설정이 변경되었습니다. 페이지를 다시 여세요.",
    'region_no_nodes': "현재 이 지역에 사용 가능한 서버가 없습니다.",
    'region_failed': "지정한 서버를 통해 연결할 수 없습니다.",
    'region_wrong_country': "선택한 국가의 WARP 출구로 이어지는 서버가 없어 연결을 중지했습니다.",
    'region_sources': "서버 출처",
    'region_setup':
        "Proton VPN을 설정하거나 VPN Gate 서버 목록을 다운로드하세요. 먼저 WARP에 연결하면 가입 및 다운로드에 도움이 됩니다.",
    'region_get_gate': "서버 목록 다운로드",
    'region_unknown': "지역 알 수 없음",
    'region_observed': "연결 시 서버 지역",
    'region_mode': "출구",
    'region_default_hint': "WARP가 네트워크 위치에 따라 출구를 할당합니다. 임시 서버는 사용하지 않습니다.",
    'region_home_default': "기본 출구",
    'region_current': "현재 출구",
    'region_via': "연결 경로: {source}",
    'region_recent': "최근 사용",
    'region_all': "모든 국가 및 지역",
    'region_none_now': "현재 사용 가능한 서버 없음",
    'region_switch_connected':
        "선택하면 바로 다시 연결합니다. 국가를 지정하면 출구를 찾는 데 최대 약 2분이 걸리며 그동안 WARP 트래픽이 멈춥니다. 해당 국가로 나가는 서버가 없으면 연결이 중지됩니다.",
    'region_switch_idle': "선택은 바로 저장되며 연결할 때 사용됩니다.",
    'region_more': "추가 옵션",
    'region_locked': "연결 변경이 끝날 때까지 기다리거나 먼저 연결을 끊으세요.",
    'region_searching': "{country} 출구 찾는 중",
    'region_attempt': "서버 {n}/{max}",
    'region_remaining': "{time} 남음",
    'region_badge_manual': "수동",
    'region_clear_retry': "기본 출구로 다시 연결",
    'region_privacy':
        "국가를 지정하면 최종적으로 다른 출처가 사용되더라도 Proton VPN과 VPN Gate 자원봉사 서버에 동시에 연결할 수 있습니다.",
    'region_direct_warp': "Cloudflare WARP에 직접 연결",
    'region_explain_title': "Cloudflare WARP에 직접 연결, 선택한 국가에서 출구",
    'region_explain_summary': "임시 서버는 연결 설정만 돕고 곧 끊어지며 트래픽을 중계하지 않습니다.",
    'region_explain_more': "작동 방식",
    'region_step_setup':
        "임시 서버(내장 IPv6, Proton VPN 또는 VPN Gate)를 통해 WARP 연결을 열어 Cloudflare가 해당 국가의 출구를 할당하게 합니다.",
    'region_step_migrate':
        "이어서 같은 WARP 연결을 내 네트워크로 옮겨 Cloudflare 공식 엔드포인트에 직접 연결합니다.",
    'region_step_release':
        "임시 서버를 끊고 WARP가 트래픽을 전달하기 시작합니다. 그다음 출구 국가를 확인하고, 다르면 다른 서버로 다시 연결합니다.",
    'region_vs_chain': "체인 프록시와 비교",
    'region_vs_speed': "더 빠르고 지연이 낮음: 제3자 서버가 트래픽을 중계하지 않습니다.",
    'region_vs_privacy':
        "개인 정보 보호 강화: 임시 서버에는 기본적으로 WARP를 통해 접속하므로 실제 IP와 이후 트래픽을 볼 수 없습니다.",
    'region_vs_security': "더 안전함: 트래픽이 제3자 서버가 아닌 Cloudflare WARP에서 나갑니다.",
    'region_servers_count': "임시 서버 {n}개",
    'region_ipv6': "내장 IPv6",
    'region_entry_hint': "WARP를 유지한 채 출구 국가만 변경",
    'region_mode_off': "기본",
    'region_mode_smart': "국가 지정",
    'region_mode_manual': "서버 지정",
    'region_mode_smart_hint':
        "임시 서버로 선택한 국가에서 WARP 연결을 연 뒤 직접 연결합니다. 출구가 다른 국가이면 다음 서버를 시도하고, 남은 서버가 없으면 연결을 중지합니다. 기존 라우팅 규칙은 유지됩니다.",
    'region_mode_manual_hint':
        "고급: 국가를 지정하지 않고 특정 임시 서버 하나로 WARP 연결을 엽니다. 연결 시 측정한 서버 위치만 표시되며 최종 출구는 다를 수 있습니다.",
    'region_h2_warp': "HTTP/2 경유 Cloudflare WARP",
    'region_network_section': "제한된 네트워크 및 연결 최적화",
    'region_network_hint':
        "제한된 네트워크에 맞게 전송 폴백, 근접 엣지 라우팅 및 선택적 전환 전 워밍업을 조정합니다.",
    'region_carrier_title': "연결 전송 방식",
    'region_carrier_direct': "직접 UDP",
    'region_carrier_auto_h2': "HTTP/2 자동 폴백",
    'region_carrier_h2_relay': "HTTP/2 릴레이",
    'region_carrier_direct_hint':
        "연결 후 직접 UDP로 전환합니다. 설정 터널은 필요 시 HTTP/2로 폴백합니다.",
    'region_carrier_auto_h2_hint':
        "직접 UDP를 우선 사용하며 실패 시 자동으로 HTTP/2 기반 WARP 경로로 전환합니다.",
    'region_carrier_h2_relay_hint':
        "직접 UDP를 전혀 보내지 않고 HTTP/2 WARP 언더레이로 지역 세션을 전달합니다(지연 소폭 증가, MTU 1280 B).",
    'region_near_edge_pin': "근접 엣지 라우팅 가속",
    'region_near_edge_pin_hint':
        "선택한 출구 국가를 유지하면서 직접 UDP 핸드셰이크를 가장 가까운 Cloudflare 엣지에 고정합니다. 미지원 시 자동 복구됩니다.",
    'region_near_edge_h2_note': "HTTP/2 릴레이 앵커에서 자동으로 관리됩니다.",
    'region_grease_probes': "전환 전 GREASE 프로브",
    'region_grease_probes_hint':
        "직접 UDP로 전환하기 전에 QUIC GREASE 버전 협상 프로브를 전송합니다(0–16).",
    'region_cover_title': "전환 전 커버 패킷 파일",
    'region_cover_none': "가져온 파일 없음",
    'region_cover_import': ".hex / .bin 가져오기",
    'region_cover_remove': "제거",
    'region_cover_summary': "{packets}개 패킷 · {ms} ms",
    'region_cover_error':
        "커버 파일을 가져올 수 없습니다. 64 KiB 및 5초 이내의 유효한 .hex 또는 .bin 파일인지 확인하세요.",
    'region_h2_notice': "트래픽이 직접 UDP 대신 HTTP/2 WARP 언더레이를 통해 전달됩니다.",
  },
  'es': {
    'region_strict': "Verificar el país antes de permitir tráfico WARP",
    'region_preflight_failed':
        "El único servidor no pasó la comprobación. Cancela para conservar la conexión o continúa para intentar cambiarla.",
    'region_single': "Solo 1 servidor",
    'region_quic_silent': "Sin respuesta QUIC a través de este servidor.",
    'region_migration': "Pasando a WARP directo",
    'region_dns_failed': "Error de resolución DNS",
    'firefox_path':
        "Fastly puede ver tu IP y el servidor de WARP aunque se use otra fuente. No transmite el tráfico de tus apps.",
    'firefox_smart':
        "Smart prueba hasta 5 servidores disponibles en 120 segundos y usa el primero que se conecta.",
    'firefox_signin': "Iniciar sesión en Mozilla",
    'firefox_browser':
        "Completa el inicio de sesión en Mozilla en tu navegador.",
    'firefox_aup': "Política de uso aceptable",
    'firefox_risk':
        "Mozilla no ha autorizado a usque-app a usar sus servicios. Si usas los servicios de Mozilla a través de usque-app, asumes el riesgo de restricciones en tu cuenta, consumo de cuota e interrupciones del servicio.",
    'firefox_rate':
        "Mozilla está limitando las solicitudes. Inténtalo más tarde.",
    'firefox_terms': "Condiciones",
    'firefox_privacy': "Privacidad",
    'firefox_quota': "Cuota restante · {n}",
    'firefox_accept': "Aceptar e iniciar sesión",
    'firefox_remove': "Quitar fuente",
    'firefox_pool':
        "Al iniciar sesión se comprueban tu acceso y cuota y se añaden servidores a la lista de países de WARP. Durante la sesión, Smart puede usarlos automáticamente para conectar o reconectar. Fastly ve tu IP y el servidor de WARP. El tráfico de las apps sigue en WARP.",
    'region_recovery_wait': "Reglas DIRECT activas · Reintento en {n} s",
    'region_recovery_refresh': "Actualizando servidores",
    'region_title': "Región de salida de WARP",
    'region_intro':
        "Los servidores temporales se desconectan tras establecer la conexión WARP. Se mantienen las reglas de enrutamiento.",
    'region_transport':
        "Se usa temporalmente una conexión HTTP/3 CONNECT-IP. Se conservan los ajustes guardados.",
    'region_dns': "Resolver a través de WARP",
    'region_choose': "Elegir país o región",
    'region_helper': "Servidor temporal",
    'region_manual': "Elegir servidor",
    'region_automatic':
        "Prueba en paralelo los servidores IPv6 integrados, Proton VPN y VPN Gate disponibles y usa la primera conexión lista. Hasta 5 servidores en 120 segundos.",
    'region_direct': "Conectar directamente con este servidor",
    'region_direct_warning':
        "El servidor verá tu dirección de red. Desactiva esta opción para usar MASQUE.",
    'region_socks':
        "SOCKS5 requiere UDP. Usa localhost para el proxy local. Las contraseñas SOCKS5 se envían sin cifrar.",
    'region_changed': "Los ajustes cambiaron. Vuelve a abrir esta página.",
    'region_no_nodes': "No hay servidores disponibles en esta región.",
    'region_failed': "No se pudo conectar a través del servidor elegido.",
    'region_wrong_country':
        "Ningún servidor llevó a una salida de WARP en el país elegido. Se detuvo la conexión.",
    'region_sources': "Fuentes de servidores",
    'region_setup':
        "Configura Proton VPN o descarga la lista de VPN Gate. Conectarte primero a WARP puede facilitar el registro y la descarga.",
    'region_get_gate': "Descargar lista de servidores",
    'region_unknown': "Región desconocida",
    'region_observed': "Región del servidor al conectar",
    'region_mode': "Salida",
    'region_default_hint':
        "WARP asigna una salida según la ubicación de tu red. No se usan servidores temporales.",
    'region_home_default': "Salida predeterminada",
    'region_current': "Salida actual",
    'region_via': "Conectado a través de {source}",
    'region_recent': "Recientes",
    'region_all': "Todos los países y regiones",
    'region_none_now': "No hay servidores disponibles ahora",
    'region_switch_connected':
        "Al elegir se vuelve a conectar de inmediato. Para un país, buscar una salida tarda hasta 2 minutos y pausa el tráfico de WARP. Si ningún servidor lleva a ese país, la conexión se detiene.",
    'region_switch_idle': "Tu elección se guarda ahora y se usa al conectarte.",
    'region_more': "Más opciones",
    'region_locked':
        "Espera a que termine el cambio de conexión o desconéctate primero.",
    'region_searching': "Buscando una salida en {country}",
    'region_attempt': "Servidor {n} de {max}",
    'region_remaining': "Quedan {time}",
    'region_badge_manual': "Manual",
    'region_clear_retry': "Usar la salida predeterminada y reconectar",
    'region_privacy':
        "Al elegir un país, se puede contactar a la vez con Proton VPN y con servidores voluntarios de VPN Gate, aunque al final se use otra fuente.",
    'region_direct_warp': "Directo a Cloudflare WARP",
    'region_explain_title':
        "Directo a Cloudflare WARP, con salida en el país que elijas",
    'region_explain_summary':
        "Los servidores temporales solo ayudan a establecer la conexión y luego se desconectan. Nunca transportan tu tráfico.",
    'region_explain_more': "Cómo funciona",
    'region_step_setup':
        "Un servidor temporal (IPv6 integrado, Proton VPN o VPN Gate) abre la conexión WARP para que Cloudflare asigne una salida en ese país.",
    'region_step_migrate':
        "Después, la misma conexión WARP vuelve a tu red y se comunica directamente con el endpoint oficial de Cloudflare.",
    'region_step_release':
        "El servidor temporal se desconecta y WARP empieza a llevar tu tráfico. Luego Usque comprueba el país de salida y, si es otro, se vuelve a conectar con otro servidor.",
    'region_vs_chain': "Frente a un proxy en cadena",
    'region_vs_speed':
        "Más rápido y con menos latencia: ningún servidor de terceros retransmite tu tráfico.",
    'region_vs_privacy':
        "Más privado: a los servidores temporales se accede a través de WARP de forma predeterminada, así que no ven tu IP real ni tu tráfico posterior.",
    'region_vs_security':
        "Más seguro: tu tráfico sale por Cloudflare WARP, no por un servidor de terceros.",
    'region_servers_count': "Servidores temporales: {n}",
    'region_ipv6': "IPv6 integrado",
    'region_entry_hint': "Sigue en WARP y solo cambia el país de salida",
    'region_mode_off': "Predeterminada",
    'region_mode_smart': "País",
    'region_mode_manual': "Servidor",
    'region_mode_smart_hint':
        "Unos servidores temporales abren WARP en el país elegido y después WARP se conecta directamente. Si la salida está en otro país, Usque prueba el siguiente servidor y se detiene cuando no queda ninguno. Las reglas de enrutamiento existentes se mantienen.",
    'region_mode_manual_hint':
        "Avanzado: usa siempre un servidor temporal para abrir WARP, sin elegir país. Solo se muestra la ubicación del servidor durante la conexión; la salida final de WARP puede estar en otro lugar.",
    'region_h2_warp': "Cloudflare WARP mediante HTTP/2",
    'region_network_section': "Red restringida y optimización",
    'region_network_hint':
        "Ajusta el respaldo de transporte, el enrutamiento cercano y el calentamiento opcional previo a la migración en redes restrictivas.",
    'region_carrier_title': "Transporte de conexión",
    'region_carrier_direct': "UDP directo",
    'region_carrier_auto_h2': "Respaldo automático HTTP/2",
    'region_carrier_h2_relay': "Retransmisión HTTP/2",
    'region_carrier_direct_hint':
        "Migra WARP a UDP directo tras la configuración. El túnel de inicio aún recurre a HTTP/2 si es necesario.",
    'region_carrier_auto_h2_hint':
        "Prefiere UDP directo y cambia automáticamente a WARP sobre HTTP/2 cuando UDP directo falla.",
    'region_carrier_h2_relay_hint':
        "Nunca envía UDP directo. Transporta la sesión regional sobre una base WARP HTTP/2 (latencia algo mayor, MTU 1280 B).",
    'region_near_edge_pin': "Aceleración de borde cercano",
    'region_near_edge_pin_hint':
        "Ancla el intercambio UDP directo al borde de Cloudflare más cercano manteniendo el país de salida. Revierte automáticamente si no es compatible.",
    'region_near_edge_h2_note':
        "Gestionado automáticamente por el anclaje de retransmisión HTTP/2.",
    'region_grease_probes': "Sondas GREASE previas a la migración",
    'region_grease_probes_hint':
        "Envía sondas QUIC GREASE de negociación de versión por el socket UDP directo antes de cambiar (0–16).",
    'region_cover_title': "Archivo de paquetes de cobertura",
    'region_cover_none': "Ninguno importado",
    'region_cover_import': "Importar .hex / .bin",
    'region_cover_remove': "Quitar",
    'region_cover_summary': "{packets} paq. · {ms} ms",
    'region_cover_error':
        "No se pudo importar el archivo de cobertura. Comprueba que sea un .hex o .bin válido de hasta 64 KiB y 5 segundos.",
    'region_h2_notice':
        "El tráfico viajará sobre una base WARP HTTP/2 en lugar de UDP directo.",
  },
  'pt': {
    'region_strict': "Verificar o país antes de permitir tráfego WARP",
    'region_preflight_failed':
        "O único servidor não passou na verificação. Cancele para manter a conexão atual ou continue para tentar mudar.",
    'region_single': "Apenas 1 servidor",
    'region_quic_silent': "Nenhuma resposta QUIC por este servidor.",
    'region_migration': "Mudando para WARP direto",
    'region_dns_failed': "Falha na resolução DNS",
    'firefox_path':
        "A Fastly pode ver seu IP e o servidor WARP mesmo se outra fonte for usada. O tráfego dos apps não passa por ela.",
    'firefox_smart':
        "O Smart testa até 5 servidores disponíveis em 120 segundos e usa o primeiro que se conectar.",
    'firefox_signin': "Entrar na conta Mozilla",
    'firefox_browser': "Conclua o login da conta Mozilla no navegador.",
    'firefox_aup': "Política de uso aceitável",
    'firefox_risk':
        "A Mozilla não autorizou o usque-app a usar seus serviços. Se você usar os serviços da Mozilla pelo usque-app, assume o risco de restrições na conta, consumo da cota e interrupção do serviço.",
    'firefox_rate':
        "A Mozilla está limitando as solicitações. Tente mais tarde.",
    'firefox_terms': "Termos",
    'firefox_privacy': "Privacidade",
    'firefox_quota': "Cota restante · {n}",
    'firefox_accept': "Concordar e entrar",
    'firefox_remove': "Remover fonte",
    'firefox_pool':
        "Ao entrar, verificamos seu acesso e cota e adicionamos servidores à lista de países do WARP. Durante a sessão, o Smart pode usá-los automaticamente para conectar ou reconectar. A Fastly vê seu IP e o servidor WARP. O tráfego dos apps continua no WARP.",
    'region_recovery_wait': "Regras DIRECT ativas · Nova tentativa em {n} s",
    'region_recovery_refresh': "Atualizando servidores",
    'region_title': "Região de saída do WARP",
    'region_intro':
        "Os servidores temporários são desconectados após estabelecer a conexão WARP. As regras de roteamento são mantidas.",
    'region_transport':
        "Usa temporariamente uma conexão HTTP/3 CONNECT-IP. As configurações salvas são mantidas.",
    'region_dns': "Resolver pelo WARP",
    'region_choose': "Escolher país ou região",
    'region_helper': "Servidor temporário",
    'region_manual': "Escolher servidor",
    'region_automatic':
        "Testa em paralelo os servidores IPv6 integrados, Proton VPN e VPN Gate disponíveis e usa a primeira conexão pronta. Até 5 servidores em 120 segundos.",
    'region_direct': "Conectar diretamente a este servidor",
    'region_direct_warning':
        "O servidor verá seu endereço de rede. Desative para usar MASQUE.",
    'region_socks':
        "SOCKS5 requer UDP. Use localhost para o proxy local. As senhas SOCKS5 são enviadas sem criptografia.",
    'region_changed': "As configurações mudaram. Reabra esta página.",
    'region_no_nodes': "Não há servidores disponíveis nesta região.",
    'region_failed': "Não foi possível conectar pelo servidor escolhido.",
    'region_wrong_country':
        "Nenhum servidor levou a uma saída do WARP no país escolhido. A conexão foi interrompida.",
    'region_sources': "Fontes de servidores",
    'region_setup':
        "Configure o Proton VPN ou baixe a lista do VPN Gate para continuar. Conectar-se primeiro ao WARP pode facilitar o cadastro e o download.",
    'region_get_gate': "Baixar lista de servidores",
    'region_unknown': "Região desconhecida",
    'region_observed': "Região do servidor ao conectar",
    'region_mode': "Saída",
    'region_default_hint':
        "O WARP atribui uma saída conforme a localização da sua rede. Nenhum servidor temporário é usado.",
    'region_home_default': "Saída padrão",
    'region_current': "Saída atual",
    'region_via': "Conectado por {source}",
    'region_recent': "Recentes",
    'region_all': "Todos os países e regiões",
    'region_none_now': "Nenhum servidor disponível agora",
    'region_switch_connected':
        "Ao escolher, a conexão é refeita na hora. Para um país, encontrar uma saída leva até 2 minutos e pausa o tráfego do WARP. Se nenhum servidor levar a esse país, a conexão é encerrada.",
    'region_switch_idle':
        "Sua escolha é salva agora e usada quando você se conectar.",
    'region_more': "Mais opções",
    'region_locked':
        "Aguarde a mudança de conexão terminar ou desconecte primeiro.",
    'region_searching': 'Procurando uma saída: {country}',
    'region_attempt': "Servidor {n} de {max}",
    'region_remaining': "Restam {time}",
    'region_badge_manual': "Manual",
    'region_clear_retry': "Usar a saída padrão e reconectar",
    'region_privacy':
        "Ao escolher um país, o app pode contatar ao mesmo tempo o Proton VPN e servidores voluntários do VPN Gate, mesmo que outra fonte seja usada no fim.",
    'region_direct_warp': "Direto ao Cloudflare WARP",
    'region_explain_title':
        "Direto ao Cloudflare WARP, com saída no país escolhido",
    'region_explain_summary':
        "Os servidores temporários só ajudam a estabelecer a conexão e depois se desconectam. Nunca transportam seu tráfego.",
    'region_explain_more': "Como funciona",
    'region_step_setup':
        "Um servidor temporário (IPv6 integrado, Proton VPN ou VPN Gate) abre a conexão WARP para que a Cloudflare atribua uma saída nesse país.",
    'region_step_migrate':
        "Em seguida, a mesma conexão WARP volta para sua rede e fala diretamente com o endpoint oficial da Cloudflare.",
    'region_step_release':
        "O servidor temporário é desconectado e o WARP começa a transportar seu tráfego. Depois o Usque confere o país de saída e, se for outro, reconecta por outro servidor.",
    'region_vs_chain': "Comparado a um proxy em cadeia",
    'region_vs_speed':
        "Mais rápido e com menor latência: nenhum servidor de terceiros retransmite seu tráfego.",
    'region_vs_privacy':
        "Mais privado: os servidores temporários são acessados pelo WARP por padrão, então não veem seu IP real nem seu tráfego posterior.",
    'region_vs_security':
        "Mais seguro: seu tráfego sai pelo Cloudflare WARP, não por um servidor de terceiros.",
    'region_servers_count': "Servidores temporários: {n}",
    'region_ipv6': "IPv6 integrado",
    'region_entry_hint': "Continua no WARP e só muda o país de saída",
    'region_mode_off': "Padrão",
    'region_mode_smart': "País",
    'region_mode_manual': "Servidor",
    'region_mode_smart_hint':
        "Servidores temporários abrem o WARP no país escolhido e depois o WARP se conecta diretamente. Se a saída for em outro país, o Usque tenta o próximo servidor e para quando não houver mais nenhum. As regras de roteamento existentes continuam valendo.",
    'region_mode_manual_hint':
        "Avançado: sempre usa um servidor temporário para abrir o WARP, sem escolher país. Só a localização do servidor na conexão é exibida; a saída final do WARP pode estar em outro lugar.",
    'region_h2_warp': "Cloudflare WARP por HTTP/2",
    'region_network_section': "Rede restrita e otimização",
    'region_network_hint':
        "Ajuste o fallback de transporte, o roteamento de borda próxima e o aquecimento opcional antes da migração para redes restritivas.",
    'region_carrier_title': "Transporte da conexão",
    'region_carrier_direct': "UDP direto",
    'region_carrier_auto_h2': "Fallback automático HTTP/2",
    'region_carrier_h2_relay': "Retransmissão HTTP/2",
    'region_carrier_direct_hint':
        "Migra o WARP para UDP direto após o preparo. O túnel inicial ainda usa HTTP/2 se necessário.",
    'region_carrier_auto_h2_hint':
        "Prefere UDP direto e alterna automaticamente para WARP sobre HTTP/2 quando o UDP direto falha.",
    'region_carrier_h2_relay_hint':
        "Nunca envia UDP direto. Conduz a sessão regional por uma base WARP HTTP/2 (latência ligeiramente maior, MTU 1280 B).",
    'region_near_edge_pin': "Aceleração de borda próxima",
    'region_near_edge_pin_hint':
        "Fixa o handshake UDP direto na borda Cloudflare mais próxima mantendo o país de saída. Reverte automaticamente se não suportado.",
    'region_near_edge_h2_note':
        "Gerenciado automaticamente pela âncora de retransmissão HTTP/2.",
    'region_grease_probes': "Sondas GREASE pré-migração",
    'region_grease_probes_hint':
        "Envia sondas QUIC GREASE de negociação de versão no socket UDP direto antes da troca (0–16).",
    'region_cover_title': "Arquivo de pacotes de cobertura",
    'region_cover_none': "Nenhum importado",
    'region_cover_import': "Importar .hex / .bin",
    'region_cover_remove': "Remover",
    'region_cover_summary': "{packets} pcts · {ms} ms",
    'region_cover_error':
        "Não foi possível importar o arquivo de cobertura. Verifique se é um .hex ou .bin válido com até 64 KiB e 5 segundos.",
    'region_h2_notice':
        "O tráfego será transportado por uma base WARP HTTP/2 em vez de UDP direto.",
  },
  'fr': {
    'region_strict': "Vérifier le pays avant d’autoriser le trafic WARP",
    'region_preflight_failed':
        "Le seul serveur a échoué au contrôle. Annulez pour garder la connexion actuelle ou continuez pour tenter le changement.",
    'region_single': "Un seul serveur",
    'region_quic_silent': "Aucune réponse QUIC via ce serveur.",
    'region_migration': "Passage à WARP en direct",
    'region_dns_failed': "Échec de la résolution DNS",
    'firefox_path':
        "Fastly peut voir votre IP et le serveur WARP même si une autre source est retenue. Le trafic des applications ne passe pas par Fastly.",
    'firefox_smart':
        "Smart essaie jusqu’à 5 serveurs disponibles en 120 secondes et utilise le premier qui se connecte.",
    'firefox_signin': "Se connecter à Mozilla",
    'firefox_browser':
        "Terminez la connexion à votre compte Mozilla dans le navigateur.",
    'firefox_aup': "Politique d’utilisation acceptable",
    'firefox_risk':
        "Mozilla n’a pas autorisé usque-app à utiliser ses services. En utilisant les services de Mozilla via usque-app, vous assumez les risques de restriction du compte, de consommation du quota et d’interruption du service.",
    'firefox_rate': "Mozilla limite les requêtes. Réessayez plus tard.",
    'firefox_terms': "Conditions",
    'firefox_privacy': "Confidentialité",
    'firefox_quota': "Quota restant · {n}",
    'firefox_accept': "Accepter et se connecter",
    'firefox_remove': "Retirer la source",
    'firefox_pool':
        "La connexion vérifie vos droits et votre quota et ajoute les serveurs à la liste des pays WARP. Pendant la session, Smart peut les utiliser automatiquement pour se connecter ou se reconnecter. Fastly voit votre IP et le serveur WARP. Le trafic des applications reste sur WARP.",
    'region_recovery_wait': "Règles DIRECT actives · Nouvel essai dans {n} s",
    'region_recovery_refresh': "Actualisation des serveurs",
    'region_title': "Région de sortie WARP",
    'region_intro':
        "Les serveurs temporaires se déconnectent une fois la connexion WARP établie. Vos règles de routage restent actives.",
    'region_transport':
        "Une seule connexion HTTP/3 CONNECT-IP est utilisée temporairement. Les paramètres enregistrés sont conservés.",
    'region_dns': "Résolution via WARP",
    'region_choose': "Choisir un pays ou une région",
    'region_helper': "Serveur temporaire",
    'region_manual': "Choisir un serveur",
    'region_automatic':
        "Essaie en parallèle les serveurs IPv6 intégrés, Proton VPN et VPN Gate disponibles et utilise la première connexion prête. Jusqu’à 5 serveurs en 120 secondes.",
    'region_direct': "Connexion directe à ce serveur",
    'region_direct_warning':
        "Le serveur verra votre adresse réseau. Désactivez cette option pour utiliser MASQUE.",
    'region_socks':
        "SOCKS5 nécessite UDP. Utilisez localhost pour un proxy local. Les mots de passe SOCKS5 sont envoyés en clair.",
    'region_changed': "Les paramètres ont changé. Rouvrez cette page.",
    'region_no_nodes': "Aucun serveur disponible dans cette région.",
    'region_failed': "Connexion impossible via le serveur choisi.",
    'region_wrong_country':
        "Aucun serveur n’a mené à une sortie WARP dans le pays choisi. Connexion interrompue.",
    'region_sources': "Sources des serveurs",
    'region_setup':
        "Configurez Proton VPN ou téléchargez la liste VPN Gate pour continuer. Une connexion préalable à WARP peut faciliter l’inscription et le téléchargement.",
    'region_get_gate': "Télécharger la liste des serveurs",
    'region_unknown': "Région inconnue",
    'region_observed': "Région du serveur à la connexion",
    'region_mode': "Sortie",
    'region_default_hint':
        "WARP attribue une sortie selon l’emplacement de votre réseau. Aucun serveur temporaire n’est utilisé.",
    'region_home_default': "Sortie par défaut",
    'region_current': "Sortie actuelle",
    'region_via': "Connecté via {source}",
    'region_recent': "Récents",
    'region_all': "Tous les pays et régions",
    'region_none_now': "Aucun serveur disponible pour le moment",
    'region_switch_connected':
        "Choisir reconnecte immédiatement. Pour un pays, trouver une sortie prend jusqu’à 2 minutes et suspend le trafic WARP. Si aucun serveur ne mène à ce pays, la connexion s’arrête.",
    'region_switch_idle':
        "Votre choix est enregistré maintenant et utilisé à la connexion.",
    'region_more': "Plus d’options",
    'region_locked':
        "Attendez la fin du changement de connexion ou déconnectez-vous d’abord.",
    'region_searching': "Recherche d’une sortie : {country}",
    'region_attempt': "Serveur {n} sur {max}",
    'region_remaining': "{time} restantes",
    'region_badge_manual': "Manuel",
    'region_clear_retry': "Utiliser la sortie par défaut et se reconnecter",
    'region_privacy':
        "Choisir un pays peut contacter simultanément Proton VPN et des serveurs bénévoles VPN Gate, même si une autre source est finalement utilisée.",
    'region_direct_warp': "Directement vers Cloudflare WARP",
    'region_explain_title':
        "Directement vers Cloudflare WARP, avec une sortie dans le pays choisi",
    'region_explain_summary':
        "Les serveurs temporaires aident seulement à établir la connexion, puis se déconnectent. Ils ne transportent jamais votre trafic.",
    'region_explain_more': "Fonctionnement",
    'region_step_setup':
        "Un serveur temporaire (IPv6 intégré, Proton VPN ou VPN Gate) ouvre la connexion WARP pour que Cloudflare attribue une sortie dans ce pays.",
    'region_step_migrate':
        "La même connexion WARP revient ensuite sur votre réseau et communique directement avec le point de terminaison officiel de Cloudflare.",
    'region_step_release':
        "Le serveur temporaire est déconnecté et WARP commence à acheminer votre trafic. Usque vérifie ensuite le pays de sortie et, s’il diffère, se reconnecte via un autre serveur.",
    'region_vs_chain': "Par rapport à un proxy en chaîne",
    'region_vs_speed':
        "Plus rapide, avec moins de latence : aucun serveur tiers ne relaie votre trafic.",
    'region_vs_privacy':
        "Plus privé : les serveurs temporaires sont joints via WARP par défaut, ils ne voient donc ni votre IP réelle ni votre trafic ultérieur.",
    'region_vs_security':
        "Plus sûr : votre trafic sort par Cloudflare WARP, pas par un serveur tiers.",
    'region_servers_count': "Serveurs temporaires : {n}",
    'region_ipv6': "IPv6 intégré",
    'region_entry_hint': "Reste sur WARP et change seulement le pays de sortie",
    'region_mode_off': "Par défaut",
    'region_mode_smart': "Pays",
    'region_mode_manual': "Serveur",
    'region_mode_smart_hint':
        "Des serveurs temporaires ouvrent WARP dans le pays choisi, puis WARP se connecte directement. Si la sortie se trouve dans un autre pays, Usque essaie le serveur suivant et s’arrête quand il n’en reste plus. Les règles de routage existantes restent appliquées.",
    'region_mode_manual_hint':
        "Avancé : utilise toujours un serveur temporaire pour ouvrir WARP, sans choisir de pays. Seule la position du serveur à la connexion est affichée ; la sortie WARP finale peut se trouver ailleurs.",
    'region_h2_warp': "Cloudflare WARP par HTTP/2",
    'region_network_section': "Réseau restreint et optimisation",
    'region_network_hint':
        "Ajustez le repli de transport, le routage de proximité et le préchauffage facultatif avant migration pour les réseaux restrictifs.",
    'region_carrier_title': "Transport de connexion",
    'region_carrier_direct': "UDP direct",
    'region_carrier_auto_h2': "Repli automatique HTTP/2",
    'region_carrier_h2_relay': "Relais HTTP/2",
    'region_carrier_direct_hint':
        "Migre WARP vers UDP direct après l’établissement. Le tunnel initial bascule encore sur HTTP/2 si nécessaire.",
    'region_carrier_auto_h2_hint':
        "Privilégie UDP direct et bascule automatiquement sur WARP via HTTP/2 en cas d’échec UDP.",
    'region_carrier_h2_relay_hint':
        "N’envoie jamais d’UDP direct. Transporte la session régionale via une couche WARP HTTP/2 (latence légèrement accrue, MTU 1280 o).",
    'region_near_edge_pin': "Accélération par nœud proche",
    'region_near_edge_pin_hint':
        "Ancre la négociation UDP directe sur le point Cloudflare le plus proche tout en conservant le pays de sortie. Revient automatiquement en arrière si indisponible.",
    'region_near_edge_h2_note':
        "Géré automatiquement par l’ancre du relais HTTP/2.",
    'region_grease_probes': "Sondes GREASE avant migration",
    'region_grease_probes_hint':
        "Envoie des sondes QUIC GREASE de négociation de version sur le socket UDP direct avant le basculement (0–16).",
    'region_cover_title': "Fichier de paquets de couverture",
    'region_cover_none': "Aucun fichier importé",
    'region_cover_import': "Importer .hex / .bin",
    'region_cover_remove': "Supprimer",
    'region_cover_summary': "{packets} paquets · {ms} ms",
    'region_cover_error':
        "Impossible d’importer ce fichier. Vérifiez qu’il s’agit d’un fichier .hex ou .bin valide d’au plus 64 Kio et 5 secondes.",
    'region_h2_notice':
        "Le trafic passera par une couche WARP HTTP/2 au lieu d’UDP direct.",
  },
  'nl': {
    'region_strict':
        "Controleer het land voordat WARP-verkeer wordt toegestaan",
    'region_preflight_failed':
        "De enige server kwam niet door de controle. Annuleer om de verbinding te behouden of ga door om te wisselen.",
    'region_single': "Slechts 1 server",
    'region_quic_silent': "Geen QUIC-antwoord via deze server.",
    'region_migration': "Overstappen op directe WARP-verbinding",
    'region_dns_failed': "DNS-omzetting mislukt",
    'firefox_path':
        "Fastly kan je IP en de WARP-server zien, ook als een andere bron wordt gekozen. Je appverkeer loopt er niet doorheen.",
    'firefox_smart':
        "Smart probeert in 120 seconden maximaal 5 beschikbare servers en gebruikt de eerste die verbinding maakt.",
    'firefox_signin': "Aanmelden bij Mozilla",
    'firefox_browser': "Rond het aanmelden bij Mozilla af in je browser.",
    'firefox_aup': "Beleid voor aanvaardbaar gebruik",
    'firefox_risk':
        "Mozilla heeft usque-app geen toestemming gegeven om zijn diensten te gebruiken. Gebruik van Mozilla-diensten via usque-app is op eigen risico. Je account kan worden beperkt, je tegoed kan afnemen en de dienst kan uitvallen.",
    'firefox_rate':
        "Mozilla beperkt het aantal verzoeken. Probeer het later opnieuw.",
    'firefox_terms': "Voorwaarden",
    'firefox_privacy': "Privacyverklaring",
    'firefox_quota': "Resterend tegoed · {n}",
    'firefox_accept': "Akkoord en aanmelden",
    'firefox_remove': "Bron verwijderen",
    'firefox_pool':
        "Bij het aanmelden worden je toegang en tegoed gecontroleerd en servers aan de landenlijst van WARP toegevoegd. Tijdens de sessie kan Smart ze automatisch gebruiken om verbinding te maken of te herstellen. Fastly ziet je IP en de WARP-server. Appverkeer blijft via WARP lopen.",
    'region_recovery_wait': "DIRECT-regels actief · Opnieuw over {n} s",
    'region_recovery_refresh': "Servers vernieuwen",
    'region_title': "WARP-uitgangsregio",
    'region_intro':
        "De tijdelijke servers worden na het maken van de WARP-verbinding losgekoppeld. Je routeringsregels blijven gelden.",
    'region_transport':
        "Tijdelijk wordt één HTTP/3 CONNECT-IP-verbinding gebruikt. Je opgeslagen instellingen blijven behouden.",
    'region_dns': "Omzetten via WARP",
    'region_choose': "Kies land of regio",
    'region_helper': "Tijdelijke server",
    'region_manual': "Server kiezen",
    'region_automatic':
        "Probeert beschikbare ingebouwde IPv6-, Proton VPN- en VPN Gate-servers tegelijk en gebruikt de eerste verbinding die klaar is. Maximaal 5 servers in 120 seconden.",
    'region_direct': "Rechtstreeks verbinden met deze server",
    'region_direct_warning':
        "De server ziet je netwerkadres. Schakel dit uit om MASQUE te gebruiken.",
    'region_socks':
        "SOCKS5 vereist UDP. Gebruik localhost voor een lokale proxy. SOCKS5-wachtwoorden worden onversleuteld verzonden.",
    'region_changed':
        "De instellingen zijn gewijzigd. Open deze pagina opnieuw.",
    'region_no_nodes':
        "Er zijn momenteel geen servers beschikbaar in deze regio.",
    'region_failed': "Verbinding via de gekozen server is mislukt.",
    'region_wrong_country':
        "Geen enkele server leidde naar een WARP-uitgang in het gekozen land. De verbinding is gestopt.",
    'region_sources': "Serverbronnen",
    'region_setup':
        "Stel Proton VPN in of download de serverlijst van VPN Gate. Maak eerst verbinding met WARP om het registreren en downloaden te vergemakkelijken.",
    'region_get_gate': "Serverlijst downloaden",
    'region_unknown': "Regio onbekend",
    'region_observed': "Serverregio bij verbinding",
    'region_mode': "Uitgang",
    'region_default_hint':
        "WARP wijst een uitgang toe op basis van de locatie van je netwerk. Er worden geen tijdelijke servers gebruikt.",
    'region_home_default': "Standaarduitgang",
    'region_current': "Huidige uitgang",
    'region_via': "Verbonden via {source}",
    'region_recent': "Recent",
    'region_all': "Alle landen en regio’s",
    'region_none_now': "Er zijn nu geen servers beschikbaar",
    'region_switch_connected':
        "Kiezen verbindt meteen opnieuw. Voor een land duurt het vinden van een uitgang tot 2 minuten en pauzeert het WARP-verkeer. Als geen server naar dat land leidt, stopt de verbinding.",
    'region_switch_idle':
        "Je keuze wordt nu opgeslagen en gebruikt wanneer je verbinding maakt.",
    'region_more': "Meer opties",
    'region_locked':
        "Wacht tot de verbindingswijziging klaar is of verbreek eerst de verbinding.",
    'region_searching': "Uitgang zoeken in {country}",
    'region_attempt': "Server {n} van {max}",
    'region_remaining': "Nog {time}",
    'region_badge_manual': "Handmatig",
    'region_clear_retry': "Standaarduitgang gebruiken en opnieuw verbinden",
    'region_privacy':
        "Bij het kiezen van een land kunnen Proton VPN en vrijwillige VPN Gate-servers tegelijk worden benaderd, ook als uiteindelijk een andere bron wordt gebruikt.",
    'region_direct_warp': "Rechtstreeks naar Cloudflare WARP",
    'region_explain_title':
        "Rechtstreeks naar Cloudflare WARP, met een uitgang in het gekozen land",
    'region_explain_summary':
        "Tijdelijke servers helpen alleen de verbinding op te zetten en verbreken daarna. Ze vervoeren nooit je verkeer.",
    'region_explain_more': "Hoe het werkt",
    'region_step_setup':
        "Een tijdelijke server (ingebouwde IPv6, Proton VPN of VPN Gate) opent de WARP-verbinding, zodat Cloudflare een uitgang in dat land toewijst.",
    'region_step_migrate':
        "Daarna gaat dezelfde WARP-verbinding terug naar je netwerk en praat rechtstreeks met het officiële Cloudflare-eindpunt.",
    'region_step_release':
        "De tijdelijke server wordt verbroken en WARP vervoert je verkeer. Usque controleert daarna het uitgangsland en verbindt via een andere server als het afwijkt.",
    'region_vs_chain': "Vergeleken met een ketenproxy",
    'region_vs_speed':
        "Sneller, met minder vertraging: geen externe server stuurt je verkeer door.",
    'region_vs_privacy':
        "Privéër: tijdelijke servers worden standaard via WARP bereikt, dus ze zien je echte IP en je latere verkeer niet.",
    'region_vs_security':
        "Veiliger: je verkeer gaat naar buiten via Cloudflare WARP, niet via een externe server.",
    'region_servers_count': "Tijdelijke servers: {n}",
    'region_ipv6': "Ingebouwde IPv6",
    'region_entry_hint': "Blijft op WARP en wijzigt alleen het uitgangsland",
    'region_mode_off': "Standaard",
    'region_mode_smart': "Land",
    'region_mode_manual': "Server",
    'region_mode_smart_hint':
        "Tijdelijke servers openen WARP in het gekozen land, daarna verbindt WARP rechtstreeks. Ligt de uitgang in een ander land, dan probeert Usque de volgende server en stopt als er geen meer is. Bestaande routeringsregels blijven gelden.",
    'region_mode_manual_hint':
        "Geavanceerd: gebruikt altijd één tijdelijke server om WARP te openen, zonder land te kiezen. Alleen de locatie van de server bij het verbinden wordt getoond; de uiteindelijke WARP-uitgang kan elders liggen.",
    'region_h2_warp': "Cloudflare WARP over HTTP/2",
    'region_network_section': "Beperkt netwerk en optimalisatie",
    'region_network_hint':
        "Stel transport-fallback, nabije edge-routering en optionele opwarming vóór migratie in voor beperkte netwerken.",
    'region_carrier_title': "Verbindingsdrager",
    'region_carrier_direct': "Rechtstreeks UDP",
    'region_carrier_auto_h2': "Automatische HTTP/2-fallback",
    'region_carrier_h2_relay': "HTTP/2-relay",
    'region_carrier_direct_hint':
        "Migreert WARP na het opzetten naar direct UDP. De opzettunnel valt indien nodig nog terug op HTTP/2.",
    'region_carrier_auto_h2_hint':
        "Geeft voorkeur aan direct UDP en schakelt automatisch over op WARP via HTTP/2 wanneer direct UDP faalt.",
    'region_carrier_h2_relay_hint':
        "Verstuurt nooit direct UDP. Vervoert de regionale WARP-sessie over een HTTP/2 WARP-onderlaag (iets hogere latentie, 1280 B MTU).",
    'region_near_edge_pin': "Nabije edge-versnelling",
    'region_near_edge_pin_hint':
        "Verankert de directe UDP-handshake bij de dichtstbijzijnde Cloudflare-edge terwijl het gekozen uitgangsland behouden blijft. Valt automatisch terug indien niet ondersteund.",
    'region_near_edge_h2_note':
        "Automatisch beheerd door het HTTP/2-relayanker.",
    'region_grease_probes': "GREASE-probes vóór migratie",
    'region_grease_probes_hint':
        "Stuurt QUIC GREASE Version Negotiation-probes over de directe UDP-socket vóór het omschakelen (0–16).",
    'region_cover_title': "Dekpakketbestand vóór migratie",
    'region_cover_none': "Niets geïmporteerd",
    'region_cover_import': ".hex / .bin importeren",
    'region_cover_remove': "Verwijderen",
    'region_cover_summary': "{packets} pakketten · {ms} ms",
    'region_cover_error':
        "Kan dit dekpakketbestand niet importeren. Controleer of het een geldig .hex- of .bin-bestand binnen 64 KiB en 5 seconden is.",
    'region_h2_notice':
        "Verkeer loopt via een HTTP/2 WARP-onderlaag in plaats van direct UDP.",
  },
  'tr': {
    'region_strict': "WARP trafiğine izin vermeden önce ülkeyi doğrula",
    'region_preflight_failed':
        "Tek sunucu denetimden geçemedi. Bağlantıyı korumak için iptal edin veya geçişi denemek için devam edin.",
    'region_single': "Yalnızca 1 sunucu",
    'region_quic_silent': "Bu sunucudan QUIC yanıtı alınamadı.",
    'region_migration': "Doğrudan WARP bağlantısına geçiliyor",
    'region_dns_failed': "DNS çözümlemesi başarısız",
    'firefox_path':
        "Başka bir kaynak seçilse bile Fastly IP adresinizi ve WARP sunucusunu görebilir. Uygulama trafiği Fastly üzerinden geçmez.",
    'firefox_smart':
        "Smart, 120 saniye içinde en fazla 5 sunucuyu dener ve ilk bağlananı kullanır.",
    'firefox_signin': "Mozilla hesabına giriş yap",
    'firefox_browser': "Tarayıcınızda Mozilla hesabınıza girişi tamamlayın.",
    'firefox_aup': "Kabul edilebilir kullanım politikası",
    'firefox_risk':
        "Mozilla, usque-app’e hizmetlerini kullanma yetkisi vermemiştir. Mozilla hizmetlerini usque-app üzerinden kullanırsanız hesap kısıtlaması, kota tüketimi ve hizmet kesintisi gibi riskleri üstlenirsiniz.",
    'firefox_rate': "Mozilla istekleri sınırlıyor. Daha sonra tekrar deneyin.",
    'firefox_terms': "Koşullar",
    'firefox_privacy': "Gizlilik",
    'firefox_quota': "Kalan kota · {n}",
    'firefox_accept': "Kabul et ve giriş yap",
    'firefox_remove': "Kaynağı kaldır",
    'firefox_pool':
        "Oturum açınca erişim ve kota denetlenir, sunucular WARP ülke listesine eklenir. Oturum boyunca Smart bağlantı ve yeniden bağlantı için bunları otomatik seçebilir. Fastly IP adresinizi ve WARP sunucusunu görür. Uygulama trafiği WARP üzerinden geçer.",
    'region_recovery_wait':
        "DIRECT kuralları etkin · {n} sn sonra yeniden denenecek",
    'region_recovery_refresh': "Sunucular yenileniyor",
    'region_title': "WARP çıkış bölgesi",
    'region_intro':
        "WARP bağlantısı kurulunca geçici sunucuların bağlantısı kesilir. Mevcut yönlendirme kuralları korunur.",
    'region_transport':
        "Geçici olarak tek bir HTTP/3 CONNECT-IP bağlantısı kullanılır. Kayıtlı ayarlar korunur.",
    'region_dns': "WARP üzerinden çözümle",
    'region_choose': "Ülke veya bölge seçin",
    'region_helper': "Geçici sunucu",
    'region_manual': "Sunucu seç",
    'region_automatic':
        "Kullanılabilir yerleşik IPv6, Proton VPN ve VPN Gate sunucularını aynı anda dener ve ilk hazır olan bağlantıyı kullanır. 120 saniyede en fazla 5 sunucu.",
    'region_direct': "Bu sunucuya doğrudan bağlan",
    'region_direct_warning':
        "Sunucu ağ adresinizi görebilir. MASQUE kullanmak için kapatın.",
    'region_socks':
        "SOCKS5 için UDP gerekir. Yerel vekil için localhost kullanın. SOCKS5 parolaları şifrelenmeden gönderilir.",
    'region_changed': "Ayarlar değişti. Bu sayfayı yeniden açın.",
    'region_no_nodes': "Bu bölgede şu anda kullanılabilir sunucu yok.",
    'region_failed': "Seçilen sunucu üzerinden bağlanılamadı.",
    'region_wrong_country':
        "Hiçbir sunucu seçilen ülkede bir WARP çıkışı sağlamadı. Bağlantı durduruldu.",
    'region_sources': "Sunucu kaynakları",
    'region_setup':
        "Devam etmek için Proton VPN’i ayarlayın veya VPN Gate sunucu listesini indirin. Önce WARP’a bağlanmak kaydı ve indirmeyi kolaylaştırabilir.",
    'region_get_gate': "Sunucu listesini indir",
    'region_unknown': "Bölge bilinmiyor",
    'region_observed': "Bağlantı anındaki sunucu bölgesi",
    'region_mode': "Çıkış",
    'region_default_hint':
        "WARP, ağınızın konumuna göre bir çıkış atar. Geçici sunucu kullanılmaz.",
    'region_home_default': "Varsayılan çıkış",
    'region_current': "Geçerli çıkış",
    'region_via': "{source} üzerinden bağlandı",
    'region_recent': "Son kullanılanlar",
    'region_all': "Tüm ülkeler ve bölgeler",
    'region_none_now': "Şu anda kullanılabilir sunucu yok",
    'region_switch_connected':
        'Seçim yapınca hemen yeniden bağlanılır. Bir ülke için çıkış bulmak 2 dakikaya kadar sürer ve bu sırada WARP trafiği durur. O ülkeye çıkan sunucu yoksa bağlantı kesilir.',
    'region_switch_idle':
        "Seçiminiz hemen kaydedilir ve bağlandığınızda kullanılır.",
    'region_more': "Diğer seçenekler",
    'region_locked':
        "Bağlantı değişikliğinin bitmesini bekleyin veya önce bağlantıyı kesin.",
    'region_searching': "{country} için çıkış aranıyor",
    'region_attempt': "Sunucu {n}/{max}",
    'region_remaining': "{time} kaldı",
    'region_badge_manual': "Elle",
    'region_clear_retry': "Varsayılan çıkışla yeniden bağlan",
    'region_privacy':
        "Ülke seçildiğinde, sonunda başka bir kaynak kullanılsa bile Proton VPN ve gönüllü VPN Gate sunucularıyla aynı anda iletişim kurulabilir.",
    'region_direct_warp': "Doğrudan Cloudflare WARP'a",
    'region_explain_title':
        "Doğrudan Cloudflare WARP'a, çıkış seçtiğiniz ülkede",
    'region_explain_summary':
        "Geçici sunucular yalnızca bağlantının kurulmasına yardım eder, ardından bağlantıyı keser. Trafiğinizi asla taşımaz.",
    'region_explain_more': "Nasıl çalışır",
    'region_step_setup':
        "Geçici bir sunucu (yerleşik IPv6, Proton VPN veya VPN Gate) WARP bağlantısını açar; böylece Cloudflare o ülkede bir çıkış atar.",
    'region_step_migrate':
        "Ardından aynı WARP bağlantısı ağınıza geri taşınır ve Cloudflare'ın resmi uç noktasıyla doğrudan konuşur.",
    'region_step_release':
        "Geçici sunucunun bağlantısı kesilir ve WARP trafiğinizi taşımaya başlar. Usque sonra çıkış ülkesini denetler, farklıysa başka bir sunucuyla yeniden bağlanır.",
    'region_vs_chain': "Zincir proxy ile karşılaştırıldığında",
    'region_vs_speed':
        "Daha hızlı ve daha düşük gecikme: Trafiğinizi hiçbir üçüncü taraf sunucu aktarmaz.",
    'region_vs_privacy':
        "Daha gizli: Geçici sunuculara varsayılan olarak WARP üzerinden ulaşılır, bu yüzden gerçek IP'nizi ve sonraki trafiğinizi göremezler.",
    'region_vs_security':
        "Daha güvenli: Trafiğiniz üçüncü taraf bir sunucudan değil, Cloudflare WARP'tan çıkar.",
    'region_servers_count': "Geçici sunucu: {n}",
    'region_ipv6': "Yerleşik IPv6",
    'region_entry_hint': "WARP'ta kalır, yalnızca çıkış ülkesini değiştirir",
    'region_mode_off': "Varsayılan",
    'region_mode_smart': "Ülke",
    'region_mode_manual': "Sunucu",
    'region_mode_smart_hint':
        "Geçici sunucular WARP'ı seçilen ülkede açar, ardından WARP doğrudan bağlanır. Çıkış başka bir ülkedeyse Usque sıradaki sunucuyu dener, sunucu kalmazsa durur. Mevcut yönlendirme kuralları geçerli kalır.",
    'region_mode_manual_hint':
        "Gelişmiş: Ülke seçmeden WARP'ı açmak için her zaman tek bir geçici sunucu kullanır. Yalnızca bağlantı sırasındaki sunucu konumu gösterilir; son WARP çıkışı başka yerde olabilir.",
    'region_h2_warp': "HTTP/2 üzerinden Cloudflare WARP",
    'region_network_section': "Kısıtlı ağ ve optimizasyon",
    'region_network_hint':
        "Kısıtlayıcı ağlar için taşıyıcı yedeğini, yakın uç yönlendirmesini ve isteğe bağlı geçiş öncesi ısıtmayı ayarlayın.",
    'region_carrier_title': "Bağlantı taşıyıcısı",
    'region_carrier_direct': "Doğrudan UDP",
    'region_carrier_auto_h2': "Otomatik HTTP/2 yedeği",
    'region_carrier_h2_relay': "HTTP/2 aktarımı",
    'region_carrier_direct_hint':
        "Kurulum sonrası WARP'ı doğrudan UDP'ye geçirir. Kurulum tüneli gerekirse yine HTTP/2'ye geçer.",
    'region_carrier_auto_h2_hint':
        "Doğrudan UDP'yi tercih eder; başarısız olduğunda otomatik olarak HTTP/2 üzerinden taşınan WARP yoluna geçer.",
    'region_carrier_h2_relay_hint':
        "Hiç doğrudan UDP göndermez. Bölgesel WARP oturumunu HTTP/2 WARP alt katmanı üzerinden taşır (biraz daha yüksek gecikme, 1280 B MTU).",
    'region_near_edge_pin': "Yakın uç yönlendirme hızlandırması",
    'region_near_edge_pin_hint':
        "Seçili çıkış ülkesini korurken doğrudan UDP el sıkışmasını en yakın Cloudflare ucuna sabitler. Desteklenmezse otomatik geri döner.",
    'region_near_edge_h2_note':
        "HTTP/2 aktarım çıpası tarafından otomatik yönetilir.",
    'region_grease_probes': "Geçiş öncesi GREASE yoklamaları",
    'region_grease_probes_hint':
        "Geçişten önce doğrudan UDP soketinde QUIC GREASE Sürüm Uzlaşması yoklamaları gönderir (0–16).",
    'region_cover_title': "Geçiş öncesi örtü paketi dosyası",
    'region_cover_none': "İçe aktarılan yok",
    'region_cover_import': ".hex / .bin içe aktar",
    'region_cover_remove': "Kaldır",
    'region_cover_summary': "{packets} paket · {ms} ms",
    'region_cover_error':
        "Örtü dosyası içe aktarılamadı. 64 KiB ve 5 saniye sınırı içinde geçerli bir .hex veya .bin dosyası olduğunu doğrulayın.",
    'region_h2_notice':
        "Trafik doğrudan UDP yerine HTTP/2 WARP alt katmanı üzerinden taşınacaktır.",
  },
  'ru': {
    'region_strict': "Разрешать трафик WARP только после проверки страны",
    'region_preflight_failed':
        "Единственный сервер не прошёл проверку. Отмените действие, чтобы сохранить соединение, или продолжите для попытки переключения.",
    'region_single': "Только 1 сервер",
    'region_quic_silent': "Нет ответа QUIC через этот сервер.",
    'region_migration': "Переход на прямое подключение WARP",
    'region_dns_failed': "Ошибка DNS",
    'firefox_path':
        "Даже если выбран другой источник, Fastly может видеть ваш IP и сервер WARP. Трафик приложений не идёт через Fastly.",
    'firefox_smart':
        "Smart пробует до 5 доступных серверов за 120 секунд и использует первый подключившийся.",
    'firefox_signin': "Войти в аккаунт Mozilla",
    'firefox_browser': "Завершите вход в аккаунт Mozilla в браузере.",
    'firefox_aup': "Правила допустимого использования",
    'firefox_risk':
        "Mozilla не давала usque-app разрешения на использование своих сервисов. Вы пользуетесь сервисами Mozilla через usque-app на свой риск. Возможны ограничения аккаунта, расход квоты и перебои в работе сервиса.",
    'firefox_rate': "Mozilla ограничивает частоту запросов. Попробуйте позже.",
    'firefox_terms': "Условия",
    'firefox_privacy': "Конфиденциальность",
    'firefox_quota': "Остаток квоты · {n}",
    'firefox_accept': "Принять и войти",
    'firefox_remove': "Удалить источник",
    'firefox_pool':
        "При входе проверяются доступ и квота, а серверы добавляются в список стран WARP. Пока вы в аккаунте, Smart может автоматически использовать их для подключения и переподключения. Fastly видит ваш IP и сервер WARP. Трафик приложений идёт через WARP.",
    'region_recovery_wait': "Правила DIRECT действуют · Повтор через {n} с",
    'region_recovery_refresh': "Обновление списка серверов",
    'region_title': "Регион выхода WARP",
    'region_intro':
        "Временные серверы отключаются после установки соединения WARP. Правила маршрутизации сохраняются.",
    'region_transport':
        "Временно используется одно соединение HTTP/3 CONNECT-IP. Сохранённые настройки не меняются.",
    'region_dns': "Разрешать через WARP",
    'region_choose': "Выберите страну или регион",
    'region_helper': "Временный сервер",
    'region_manual': "Выбрать сервер",
    'region_automatic':
        "Параллельно пробует доступные встроенные IPv6, серверы Proton VPN и VPN Gate и использует первое готовое подключение. До 5 серверов за 120 секунд.",
    'region_direct': "Подключаться к серверу напрямую",
    'region_direct_warning':
        "Сервер будет видеть ваш сетевой адрес. Отключите для подключения через MASQUE.",
    'region_socks':
        "Для SOCKS5 нужен UDP. Для локального прокси укажите localhost. Пароли SOCKS5 передаются без шифрования.",
    'region_changed': "Настройки изменились. Откройте страницу заново.",
    'region_no_nodes': "В этом регионе сейчас нет доступных серверов.",
    'region_failed': "Не удалось подключиться через выбранный сервер.",
    'region_wrong_country':
        "Ни один сервер не дал выход WARP в выбранной стране. Подключение остановлено.",
    'region_sources': "Источники серверов",
    'region_setup':
        "Настройте Proton VPN или загрузите список VPN Gate. Если сначала подключиться к WARP, регистрация и загрузка могут пройти проще.",
    'region_get_gate': "Загрузить список серверов",
    'region_unknown': "Регион неизвестен",
    'region_observed': "Регион сервера при подключении",
    'region_mode': "Выход",
    'region_default_hint':
        "WARP назначает выход по расположению вашей сети. Временные серверы не используются.",
    'region_home_default': "Выход по умолчанию",
    'region_current': "Текущий выход",
    'region_via': "Подключено через {source}",
    'region_recent': "Недавние",
    'region_all': "Все страны и регионы",
    'region_none_now': "Сейчас нет доступных серверов",
    'region_switch_connected':
        'После выбора сразу выполняется переподключение. Для страны поиск выхода занимает до 2 минут, трафик WARP на это время приостанавливается. Если ни один сервер не выводит в эту страну, подключение останавливается.',
    'region_switch_idle':
        "Выбор сохраняется сразу и используется при подключении.",
    'region_more': "Другие параметры",
    'region_locked':
        "Дождитесь завершения изменения подключения или сначала отключитесь.",
    'region_searching': "Поиск выхода: {country}",
    'region_attempt': "Сервер {n} из {max}",
    'region_remaining': "Осталось {time}",
    'region_badge_manual': "Вручную",
    'region_clear_retry': "Выход по умолчанию и переподключение",
    'region_privacy':
        "При выборе страны приложение может одновременно связываться с Proton VPN и волонтёрскими серверами VPN Gate, даже если в итоге используется другой источник.",
    'region_direct_warp': "Напрямую к Cloudflare WARP",
    'region_explain_title':
        "Напрямую к Cloudflare WARP, с выходом в выбранной стране",
    'region_explain_summary':
        "Временные серверы только помогают установить подключение и затем отключаются. Они никогда не передают ваш трафик.",
    'region_explain_more': "Как это работает",
    'region_step_setup':
        "Временный сервер (встроенный IPv6, Proton VPN или VPN Gate) открывает подключение WARP, чтобы Cloudflare назначил выход в этой стране.",
    'region_step_migrate':
        'Затем то же подключение WARP возвращается в вашу сеть и работает напрямую с официальной конечной точкой Cloudflare.',
    'region_step_release':
        "Временный сервер отключается, и трафик идёт через WARP. После этого Usque проверяет страну выхода и, если она другая, переподключается через следующий сервер.",
    'region_vs_chain': "По сравнению с цепным прокси",
    'region_vs_speed':
        "Быстрее и с меньшей задержкой: никакой сторонний сервер не пересылает ваш трафик.",
    'region_vs_privacy':
        "Приватнее: к временным серверам по умолчанию подключаются через WARP, поэтому они не видят ваш настоящий IP и дальнейший трафик.",
    'region_vs_security':
        "Безопаснее: трафик выходит через Cloudflare WARP, а не через сторонний сервер.",
    'region_servers_count': "Временных серверов: {n}",
    'region_ipv6': "Встроенный IPv6",
    'region_entry_hint': "Остаётся в WARP и меняет только страну выхода",
    'region_mode_off': "По умолчанию",
    'region_mode_smart': "Страна",
    'region_mode_manual': "Сервер",
    'region_mode_smart_hint':
        "Временные серверы открывают WARP в выбранной стране, затем WARP подключается напрямую. Если выход в другой стране, Usque пробует следующий сервер и останавливается, когда серверов не осталось. Действующие правила маршрутизации сохраняются.",
    'region_mode_manual_hint':
        "Расширенно: всегда использует один временный сервер для открытия WARP, без выбора страны. Показывается только местоположение сервера при подключении; итоговый выход WARP может быть в другом месте.",
    'region_h2_warp': "Cloudflare WARP через HTTP/2",
    'region_network_section': "Ограниченные сети и оптимизация",
    'region_network_hint':
        "Настройте резервный транспорт, привязку к ближайшему узлу и прогрев перед переключением для ограниченных сетей.",
    'region_carrier_title': "Транспорт соединения",
    'region_carrier_direct': "Прямой UDP",
    'region_carrier_auto_h2': "Автопереход на HTTP/2",
    'region_carrier_h2_relay': "Ретрансляция HTTP/2",
    'region_carrier_direct_hint':
        "После установки переводит WARP на прямой UDP. Вспомогательный туннель при необходимости всё равно переходит на HTTP/2.",
    'region_carrier_auto_h2_hint':
        "Предпочитает прямой UDP и автоматически переходит на WARP поверх HTTP/2 при сбое прямого UDP.",
    'region_carrier_h2_relay_hint':
        "Никогда не отправляет прямой UDP. Переносит региональную сессию WARP поверх HTTP/2 (немного выше задержка, MTU 1280 Б).",
    'region_near_edge_pin': "Ускорение через ближайший узел",
    'region_near_edge_pin_hint':
        "Привязывает рукопожатие прямого UDP к ближайшему узлу Cloudflare при сохранении выбранной страны выхода. Автоматически откатывается при ошибке.",
    'region_near_edge_h2_note':
        "Автоматически управляется привязкой HTTP/2-ретрансляции.",
    'region_grease_probes': "GREASE-зонды перед миграцией",
    'region_grease_probes_hint':
        "Отправляет пакеты согласования версии QUIC GREASE по прямому UDP-сокету перед переключением (0–16).",
    'region_cover_title': "Файл маскирующих пакетов",
    'region_cover_none': "Не импортирован",
    'region_cover_import': "Импорт .hex / .bin",
    'region_cover_remove': "Удалить",
    'region_cover_summary': "{packets} пак. · {ms} мс",
    'region_cover_error':
        "Не удалось импортировать файл. Проверьте, что это корректный .hex или .bin до 64 КиБ и 5 секунд.",
    'region_h2_notice':
        "Трафик будет передаваться поверх HTTP/2 WARP вместо прямого UDP.",
  },
  'de': {
    'region_strict': "Land vor der Freigabe des WARP-Datenverkehrs prüfen",
    'region_preflight_failed':
        "Der einzige Server hat die Prüfung nicht bestanden. Abbrechen behält die Verbindung bei, Fortfahren versucht den Wechsel.",
    'region_single': "Nur 1 Server",
    'region_quic_silent': "Keine QUIC-Antwort über diesen Server.",
    'region_migration': "Wechsel zur direkten WARP-Verbindung",
    'region_dns_failed': "DNS-Auflösung fehlgeschlagen",
    'firefox_path':
        "Fastly kann deine IP und den WARP-Server sehen, auch wenn eine andere Quelle gewählt wird. App-Daten laufen nicht über Fastly.",
    'firefox_smart':
        "Smart probiert in 120 Sekunden bis zu 5 verfügbare Server und nutzt den ersten, der eine Verbindung herstellt.",
    'firefox_signin': "Bei Mozilla anmelden",
    'firefox_browser': "Schließe die Anmeldung bei Mozilla im Browser ab.",
    'firefox_aup': "Richtlinie zur akzeptablen Nutzung",
    'firefox_risk':
        "Mozilla hat usque-app keine Genehmigung zur Nutzung seiner Dienste erteilt. Die Nutzung der Mozilla-Dienste über usque-app erfolgt auf eigenes Risiko. Dein Konto kann eingeschränkt, dein Kontingent verbraucht und der Dienst unterbrochen werden.",
    'firefox_rate': "Mozilla begrenzt die Anfragen. Versuche es später erneut.",
    'firefox_terms': "Bedingungen",
    'firefox_privacy': "Datenschutz",
    'firefox_quota': "Verbleibendes Volumen · {n}",
    'firefox_accept': "Zustimmen und anmelden",
    'firefox_remove': "Quelle entfernen",
    'firefox_pool':
        "Bei der Anmeldung werden Zugriff und Kontingent geprüft und Server zur WARP-Länderliste hinzugefügt. Solange du angemeldet bist, kann Smart sie automatisch zum Verbinden und Wiederverbinden nutzen. Fastly sieht deine IP und den WARP-Server. App-Daten laufen weiterhin über WARP.",
    'region_recovery_wait': "DIRECT-Regeln aktiv · Neuer Versuch in {n} s",
    'region_recovery_refresh': "Serverliste wird aktualisiert",
    'region_title': "WARP-Ausgangsregion",
    'region_intro':
        "Die temporären Server werden nach dem Aufbau der WARP-Verbindung getrennt. Deine Routingregeln bleiben aktiv.",
    'region_transport':
        "Vorübergehend wird eine einzelne HTTP/3 CONNECT-IP-Verbindung verwendet. Gespeicherte Einstellungen bleiben erhalten.",
    'region_dns': "Über WARP auflösen",
    'region_choose': "Land oder Region wählen",
    'region_helper': "Temporärer Server",
    'region_manual': "Server wählen",
    'region_automatic':
        "Testet verfügbare integrierte IPv6-, Proton-VPN- und VPN-Gate-Server parallel und nutzt die erste bereite Verbindung. Bis zu 5 Server in 120 Sekunden.",
    'region_direct': "Direkt mit diesem Server verbinden",
    'region_direct_warning':
        'Der Server sieht deine Netzwerkadresse. Für MASQUE deaktivieren.',
    'region_socks':
        "SOCKS5 benötigt UDP. Für lokale Proxys localhost angeben. SOCKS5-Passwörter werden unverschlüsselt gesendet.",
    'region_changed':
        'Die Einstellungen wurden geändert. Öffne die Seite erneut.',
    'region_no_nodes': "Derzeit sind in dieser Region keine Server verfügbar.",
    'region_failed': "Verbindung über den gewählten Server fehlgeschlagen.",
    'region_wrong_country':
        "Kein Server führte zu einem WARP-Ausgang im gewählten Land. Die Verbindung wurde beendet.",
    'region_sources': "Serverquellen",
    'region_setup':
        "Richte Proton VPN ein oder lade die Serverliste von VPN Gate herunter. Eine vorherige Verbindung mit WARP kann die Registrierung und den Download erleichtern.",
    'region_get_gate': "Serverliste herunterladen",
    'region_unknown': "Region unbekannt",
    'region_observed': "Serverregion beim Verbindungsaufbau",
    'region_mode': "Ausgang",
    'region_default_hint':
        "WARP weist einen Ausgang anhand des Standorts deines Netzwerks zu. Es werden keine temporären Server verwendet.",
    'region_home_default': "Standardausgang",
    'region_current': "Aktueller Ausgang",
    'region_via': "Verbunden über {source}",
    'region_recent': "Zuletzt verwendet",
    'region_all': "Alle Länder und Regionen",
    'region_none_now': "Derzeit keine Server verfügbar",
    'region_switch_connected':
        'Nach der Auswahl wird sofort neu verbunden. Für ein Land dauert die Suche nach einem Ausgang bis zu 2 Minuten, währenddessen pausiert der WARP-Verkehr. Führt kein Server in dieses Land, endet die Verbindung.',
    'region_switch_idle':
        "Deine Auswahl wird sofort gespeichert und beim Verbinden verwendet.",
    'region_more': "Weitere Optionen",
    'region_locked':
        "Warte, bis die Verbindungsänderung abgeschlossen ist, oder trenne zuerst die Verbindung.",
    'region_searching': 'Suche nach Ausgang: {country}',
    'region_attempt': "Server {n} von {max}",
    'region_remaining': "Noch {time}",
    'region_badge_manual': "Manuell",
    'region_clear_retry': "Standardausgang verwenden und neu verbinden",
    'region_privacy':
        "Bei der Länderwahl können Proton VPN und ehrenamtliche VPN-Gate-Server gleichzeitig kontaktiert werden, auch wenn am Ende eine andere Quelle genutzt wird.",
    'region_direct_warp': "Direkt zu Cloudflare WARP",
    'region_explain_title':
        "Direkt zu Cloudflare WARP, mit Ausgang im gewählten Land",
    'region_explain_summary':
        "Temporäre Server helfen nur beim Verbindungsaufbau und trennen sich dann. Sie transportieren nie deinen Datenverkehr.",
    'region_explain_more': "So funktioniert es",
    'region_step_setup':
        "Ein temporärer Server (integriertes IPv6, Proton VPN oder VPN Gate) öffnet die WARP-Verbindung, damit Cloudflare einen Ausgang in diesem Land zuweist.",
    'region_step_migrate':
        "Danach wechselt dieselbe WARP-Verbindung zurück in dein Netzwerk und spricht direkt mit dem offiziellen Cloudflare-Endpunkt.",
    'region_step_release':
        "Der temporäre Server wird getrennt und WARP überträgt deinen Datenverkehr. Danach prüft Usque das Ausgangsland und verbindet sich bei einer Abweichung über einen anderen Server neu.",
    'region_vs_chain': "Im Vergleich zum Kettenproxy",
    'region_vs_speed':
        "Schneller, mit geringerer Latenz: Kein Drittanbieter-Server leitet deinen Datenverkehr weiter.",
    'region_vs_privacy':
        "Privater: Temporäre Server werden standardmäßig über WARP erreicht und sehen weder deine echte IP noch deinen späteren Datenverkehr.",
    'region_vs_security':
        "Sicherer: Dein Datenverkehr verlässt das Netz über Cloudflare WARP, nicht über einen Drittanbieter-Server.",
    'region_servers_count': "Temporäre Server: {n}",
    'region_ipv6': "Integriertes IPv6",
    'region_entry_hint': "Bleibt bei WARP und ändert nur das Ausgangsland",
    'region_mode_off': "Standard",
    'region_mode_smart': "Land",
    'region_mode_manual': "Server",
    'region_mode_smart_hint':
        "Temporäre Server öffnen WARP im gewählten Land, danach verbindet sich WARP direkt. Liegt der Ausgang in einem anderen Land, versucht Usque den nächsten Server und stoppt, wenn keiner übrig ist. Bestehende Routing-Regeln gelten weiter.",
    'region_mode_manual_hint':
        "Erweitert: Öffnet WARP immer über einen bestimmten temporären Server, ohne Land. Angezeigt wird nur der Standort des Servers beim Verbindungsaufbau; der endgültige WARP-Ausgang kann woanders liegen.",
    'region_h2_warp': "Cloudflare WARP über HTTP/2",
    'region_network_section': "Eingeschränktes Netzwerk & Optimierung",
    'region_network_hint':
        "Träger-Fallback, nahe Edge-Anbindung und optionales Aufwärmen vor dem Wechsel für restriktive Netze anpassen.",
    'region_carrier_title': "Verbindungsträger",
    'region_carrier_direct': "Direktes UDP",
    'region_carrier_auto_h2': "Automatischer HTTP/2-Fallback",
    'region_carrier_h2_relay': "HTTP/2-Relay",
    'region_carrier_direct_hint':
        "Wechselt WARP nach dem Aufbau auf direktes UDP. Der Aufbautunnel nutzt bei Bedarf weiterhin HTTP/2.",
    'region_carrier_auto_h2_hint':
        "Bevorzugt direktes UDP und wechselt automatisch auf HTTP/2-getragenes WARP, wenn direktes UDP fehlschlägt.",
    'region_carrier_h2_relay_hint':
        "Sendet niemals direktes UDP. Trägt die regionale WARP-Sitzung über eine HTTP/2-WARP-Basis (etwas höhere Latenz, 1280 B MTU).",
    'region_near_edge_pin': "Beschleunigung über nächsten Edge",
    'region_near_edge_pin_hint':
        "Verankert den direkten UDP-Handshake am nächsten Cloudflare-Edge und behält das gewählte Ausgabeland bei. Fällt bei Problemen automatisch zurück.",
    'region_near_edge_h2_note':
        "Wird automatisch vom HTTP/2-Relay-Anker verwaltet.",
    'region_grease_probes': "GREASE-Probes vor Migration",
    'region_grease_probes_hint':
        "Sendet QUIC-GREASE-Versionsaushandlungen über den direkten UDP-Socket vor dem Wechsel (0–16).",
    'region_cover_title': "Tarnpaket-Datei vor Migration",
    'region_cover_none': "Keine importiert",
    'region_cover_import': ".hex / .bin importieren",
    'region_cover_remove': "Entfernen",
    'region_cover_summary': "{packets} Pakete · {ms} ms",
    'region_cover_error':
        "Die Datei konnte nicht importiert werden. Prüfen Sie, ob es eine gültige .hex- oder .bin-Datei innerhalb von 64 KiB und 5 Sekunden ist.",
    'region_h2_notice':
        "Der Datenverkehr wird über eine HTTP/2-WARP-Basis statt über direktes UDP übertragen.",
  },
  'fa': {
    'region_strict': "ترافیک WARP فقط پس از تأیید کشور مجاز باشد",
    'region_preflight_failed':
        "تنها سرور در بررسی اولیه ناموفق بود. برای حفظ اتصال لغو کنید یا برای تغییر ادامه دهید.",
    'region_single': "فقط ۱ سرور",
    'region_quic_silent': "پاسخ QUIC از این سرور دریافت نشد.",
    'region_migration': "تغییر به اتصال مستقیم WARP",
    'region_dns_failed': "خطای جستجوی DNS",
    'firefox_path':
        "حتی اگر منبع دیگری انتخاب شود، Fastly ممکن است IP و سرور WARP را ببیند. ترافیک برنامه‌ها از آن عبور نمی‌کند.",
    'firefox_smart':
        "Smart در ۱۲۰ ثانیه تا ۵ سرور موجود را امتحان و از اولین سروری که وصل شود استفاده می‌کند.",
    'firefox_signin': "ورود به حساب Mozilla",
    'firefox_browser': "ورود به حساب Mozilla را در مرورگر کامل کنید.",
    'firefox_aup': "سیاست استفادهٔ قابل قبول",
    'firefox_risk':
        "برنامهٔ usque-app از Mozilla مجوز نگرفته است. اگر از طریق usque-app از خدمات Mozilla استفاده کنید، خطر محدود شدن حساب، مصرف سهمیه و قطع سرویس را خودتان می‌پذیرید.",
    'firefox_rate':
        "Mozilla تعداد درخواست‌ها را محدود کرده است. بعداً دوباره تلاش کنید.",
    'firefox_terms': "شرایط استفاده",
    'firefox_privacy': "حریم خصوصی",
    'firefox_quota': "سهمیهٔ باقی‌مانده · {n}",
    'firefox_accept': "موافقت و ورود",
    'firefox_remove': "حذف منبع",
    'firefox_pool':
        "با ورود، دسترسی و سهمیه بررسی و سرورها به فهرست کشورهای WARP اضافه می‌شوند. تا زمانی که وارد هستید، Smart می‌تواند برای اتصال و اتصال مجدد به‌طور خودکار از آن‌ها استفاده کند. Fastly نشانی IP و سرور WARP شما را می‌بیند. ترافیک برنامه‌ها همچنان از WARP می‌گذرد.",
    'region_recovery_wait': "قوانین DIRECT فعال است · تلاش مجدد تا {n} ثانیه",
    'region_recovery_refresh': "در حال تازه‌سازی سرورها",
    'region_title': "منطقه خروجی WARP",
    'region_intro':
        "پس از برقراری اتصال WARP، سرورهای موقت قطع می‌شوند. قوانین مسیریابی شما همچنان فعال هستند.",
    'region_transport':
        "موقتاً از یک اتصال HTTP/3 CONNECT-IP استفاده می‌شود. تنظیمات ذخیره‌شده حفظ می‌شوند.",
    'region_dns': "ترجمه نام از طریق WARP",
    'region_choose': "کشور یا منطقه را انتخاب کنید",
    'region_helper': "سرور موقت",
    'region_manual': "انتخاب سرور",
    'region_automatic':
        "سرورهای موجود IPv6 داخلی، Proton VPN و VPN Gate را هم‌زمان امتحان می‌کند و از نخستین اتصال آماده استفاده می‌کند. حداکثر ۵ سرور در ۱۲۰ ثانیه.",
    'region_direct': "اتصال مستقیم به این سرور",
    'region_direct_warning':
        "سرور نشانی شبکه شما را می‌بیند. برای استفاده از MASQUE این گزینه را خاموش کنید.",
    'region_socks':
        'SOCKS5 به UDP نیاز دارد. برای پروکسی محلی از localhost استفاده کنید. گذرواژه SOCKS5 بدون رمزگذاری فرستاده می‌شود.',
    'region_changed': "تنظیمات تغییر کرد. صفحه را دوباره باز کنید.",
    'region_no_nodes': "در حال حاضر سروری در این منطقه در دسترس نیست.",
    'region_failed': "اتصال از طریق سرور انتخابی انجام نشد.",
    'region_wrong_country':
        "هیچ سروری به خروجی WARP در کشور انتخابی نرسید. اتصال متوقف شد.",
    'region_sources': "منابع سرور",
    'region_setup':
        "برای ادامه، Proton VPN را راه‌اندازی کنید یا فهرست سرورهای VPN Gate را بگیرید. اتصال اولیه به WARP می‌تواند ثبت‌نام و دریافت فهرست را آسان‌تر کند.",
    'region_get_gate': "دریافت فهرست سرورها",
    'region_unknown': "منطقه نامشخص",
    'region_observed': "منطقهٔ سرور هنگام اتصال",
    'region_mode': "خروجی",
    'region_default_hint':
        "WARP بر اساس مکان شبکه شما خروجی اختصاص می‌دهد. از سرور موقت استفاده نمی‌شود.",
    'region_home_default': "خروجی پیش‌فرض",
    'region_current': "خروجی فعلی",
    'region_via': "متصل از طریق {source}",
    'region_recent': "اخیر",
    'region_all': "همه کشورها و مناطق",
    'region_none_now': "اکنون سروری در دسترس نیست",
    'region_switch_connected':
        'با انتخاب، بی‌درنگ دوباره متصل می‌شود. برای یک کشور، یافتن خروجی تا ۲ دقیقه طول می‌کشد و ترافیک WARP در این مدت متوقف است. اگر هیچ سروری به آن کشور نرسد، اتصال متوقف می‌شود.',
    'region_switch_idle':
        "انتخاب شما همین حالا ذخیره می‌شود و هنگام اتصال به کار می‌رود.",
    'region_more': "گزینه‌های بیشتر",
    'region_locked':
        "صبر کنید تا تغییر اتصال تمام شود یا ابتدا اتصال را قطع کنید.",
    'region_searching': "در حال یافتن خروجی در {country}",
    'region_attempt': "سرور {n} از {max}",
    'region_remaining': "{time} باقی مانده",
    'region_badge_manual': "دستی",
    'region_clear_retry': "استفاده از خروجی پیش‌فرض و اتصال دوباره",
    'region_privacy':
        "با انتخاب کشور، ممکن است هم‌زمان با Proton VPN و سرورهای داوطلب VPN Gate تماس گرفته شود، حتی اگر در نهایت منبع دیگری استفاده شود.",
    'region_direct_warp': "اتصال مستقیم به Cloudflare WARP",
    'region_explain_title':
        "اتصال مستقیم به Cloudflare WARP، با خروجی در کشور انتخابی",
    'region_explain_summary':
        "سرورهای موقت فقط به برقراری اتصال کمک می‌کنند و سپس قطع می‌شوند. آن‌ها هرگز ترافیک شما را منتقل نمی‌کنند.",
    'region_explain_more': "نحوه کار",
    'region_step_setup':
        "یک سرور موقت (IPv6 داخلی، Proton VPN یا VPN Gate) اتصال WARP را باز می‌کند تا Cloudflare خروجی آن کشور را اختصاص دهد.",
    'region_step_migrate':
        "سپس همان اتصال WARP به شبکه شما برمی‌گردد و مستقیم با نقطه پایانی رسمی Cloudflare کار می‌کند.",
    'region_step_release':
        "سرور موقت قطع می‌شود و WARP انتقال ترافیک شما را آغاز می‌کند. سپس Usque کشور خروجی را بررسی می‌کند و اگر متفاوت باشد با سرور دیگری دوباره متصل می‌شود.",
    'region_vs_chain': "در مقایسه با پروکسی زنجیره‌ای",
    'region_vs_speed':
        "سریع‌تر با تأخیر کمتر: هیچ سرور شخص ثالثی ترافیک شما را جابه‌جا نمی‌کند.",
    'region_vs_privacy':
        "خصوصی‌تر: سرورهای موقت به‌طور پیش‌فرض از طریق WARP در دسترس قرار می‌گیرند، پس IP واقعی و ترافیک بعدی شما را نمی‌بینند.",
    'region_vs_security':
        "امن‌تر: ترافیک شما از Cloudflare WARP خارج می‌شود، نه از یک سرور شخص ثالث.",
    'region_servers_count': "سرورهای موقت: {n}",
    'region_ipv6': "IPv6 داخلی",
    'region_entry_hint': "روی WARP می‌ماند و فقط کشور خروجی را تغییر می‌دهد",
    'region_mode_off': "پیش‌فرض",
    'region_mode_smart': "کشور",
    'region_mode_manual': "سرور",
    'region_mode_smart_hint':
        "سرورهای موقت، WARP را در کشور انتخابی باز می‌کنند و سپس WARP مستقیم متصل می‌شود. اگر خروجی در کشور دیگری باشد، Usque سرور بعدی را امتحان می‌کند و اگر سروری نماند متوقف می‌شود. قوانین مسیریابی فعلی همچنان اعمال می‌شوند.",
    'region_mode_manual_hint':
        "پیشرفته: بدون انتخاب کشور، همیشه از یک سرور موقت برای باز کردن WARP استفاده می‌کند. فقط مکان سرور در زمان اتصال نمایش داده می‌شود؛ خروجی نهایی WARP ممکن است جای دیگری باشد.",
    'region_h2_warp': "Cloudflare WARP از طریق HTTP/2",
    'region_network_section': "شبکه محدود و بهینه‌سازی",
    'region_network_hint':
        "بازگشت حامل، مسیریابی لبه نزدیک و گرم‌سازی اختیاری پیش از انتقال را برای شبکه‌های محدود تنظیم کنید.",
    'region_carrier_title': "حامل اتصال",
    'region_carrier_direct': "UDP مستقیم",
    'region_carrier_auto_h2': "بازگشت خودکار به HTTP/2",
    'region_carrier_h2_relay': "رله HTTP/2",
    'region_carrier_direct_hint':
        "پس از برقراری، WARP به UDP مستقیم منتقل می‌شود. تونل راه‌اندازی در صورت نیاز همچنان به HTTP/2 بازمی‌گردد.",
    'region_carrier_auto_h2_hint':
        "UDP مستقیم را ترجیح می‌دهد و در صورت شکست، خودکار به مسیر WARP بر بستر HTTP/2 جابه‌جا می‌شود.",
    'region_carrier_h2_relay_hint':
        "هرگز UDP مستقیم ارسال نمی‌کند. نشست منطقه‌ای WARP را روی زیرلایه HTTP/2 حمل می‌کند (تأخیر کمی بیشتر، MTU 1280 بایت).",
    'region_near_edge_pin': "شتاب‌دهی از نزدیک‌ترین لبه",
    'region_near_edge_pin_hint':
        "دست‌دادن UDP مستقیم را ضمن حفظ کشور خروجی به نزدیک‌ترین لبه Cloudflare متصل می‌کند و در صورت پشتیبانی‌نشدن خودکار برمی‌گردد.",
    'region_near_edge_h2_note':
        "به‌طور خودکار توسط لنگر رله HTTP/2 مدیریت می‌شود.",
    'region_grease_probes': "کاوش‌های GREASE پیش از انتقال",
    'region_grease_probes_hint':
        "پیش از جابه‌جایی، بسته‌های مذاکره نسخه QUIC GREASE روی سوکت UDP مستقیم ارسال می‌کند (۰ تا ۱۶).",
    'region_cover_title': "فایل بسته‌های پوششی پیش از انتقال",
    'region_cover_none': "فایلی وارد نشده است",
    'region_cover_import': "وارد کردن .hex / .bin",
    'region_cover_remove': "حذف",
    'region_cover_summary': "{packets} بسته · {ms} ms",
    'region_cover_error':
        "وارد کردن این فایل ممکن نشد. مطمئن شوید فایل .hex یا .bin معتبر تا سقف ۶۴ کیلوبایت و ۵ ثانیه باشد.",
    'region_h2_notice':
        "ترافیک به‌جای UDP مستقیم از طریق زیرلایه HTTP/2 WARP منتقل خواهد شد.",
  },
  'ar': {
    'region_strict': "التحقق من البلد قبل السماح بحركة WARP",
    'region_preflight_failed':
        "لم يجتز الخادم الوحيد الفحص. ألغِ للاحتفاظ بالاتصال الحالي أو تابع لمحاولة التبديل.",
    'region_single': "خادم واحد فقط",
    'region_quic_silent': "لا توجد استجابة QUIC عبر هذا الخادم.",
    'region_migration': "التبديل إلى اتصال WARP المباشر",
    'region_dns_failed': "فشل بحث DNS",
    'firefox_path':
        "قد ترى Fastly عنوان IP وخادم WARP حتى إذا اختير مصدر آخر. لا تمر بيانات التطبيقات عبرها.",
    'firefox_smart':
        "يجرّب Smart ما يصل إلى 5 خوادم متاحة خلال 120 ثانية ويستخدم أول خادم يتصل.",
    'firefox_signin': "تسجيل الدخول إلى Mozilla",
    'firefox_browser': "أكمل تسجيل الدخول إلى حساب Mozilla في المتصفح.",
    'firefox_aup': "سياسة الاستخدام المقبول",
    'firefox_risk':
        "لم تمنح Mozilla تطبيق usque-app إذنًا لاستخدام خدماتها. إذا استخدمت خدمات Mozilla عبر usque-app فإنك تتحمل مخاطر تقييد حسابك واستهلاك حصتك وانقطاع الخدمة.",
    'firefox_rate': "تحدّ Mozilla من عدد الطلبات. حاول لاحقًا.",
    'firefox_terms': "الشروط",
    'firefox_privacy': "الخصوصية",
    'firefox_quota': "الحصة المتبقية · {n}",
    'firefox_accept': "الموافقة وتسجيل الدخول",
    'firefox_remove': "إزالة المصدر",
    'firefox_pool':
        "عند تسجيل الدخول تُفحص الأهلية والحصة وتُضاف الخوادم إلى قائمة بلدان WARP. خلال الجلسة يمكن لوضع Smart استخدامها تلقائيًا للاتصال وإعادة الاتصال. ترى Fastly عنوان IP وخادم WARP. تبقى بيانات التطبيقات عبر WARP.",
    'region_recovery_wait': "قواعد DIRECT سارية · إعادة المحاولة بعد {n} ث",
    'region_recovery_refresh': "جارٍ تحديث الخوادم",
    'region_title': "منطقة خروج WARP",
    'region_intro':
        "ينقطع الاتصال بالخوادم المؤقتة بعد إنشاء اتصال WARP. تظل قواعد التوجيه الحالية سارية.",
    'region_transport':
        "يُستخدم اتصال HTTP/3 CONNECT-IP واحد مؤقتًا مع الاحتفاظ بالإعدادات المحفوظة.",
    'region_dns': "حل الأسماء عبر WARP",
    'region_choose': "اختر بلدًا أو منطقة",
    'region_helper': "خادم مؤقت",
    'region_manual': "اختيار خادم",
    'region_automatic':
        "يجرّب بالتوازي خوادم IPv6 المدمجة وProton VPN وVPN Gate المتاحة، ويستخدم أول اتصال جاهز. حتى 5 خوادم خلال 120 ثانية.",
    'region_direct': "اتصال مباشر بهذا الخادم",
    'region_direct_warning':
        "سيرى الخادم عنوان شبكتك. عطّل الخيار لاستخدام MASQUE.",
    'region_socks':
        "يتطلب SOCKS5 بروتوكول UDP. استخدم localhost للوكيل المحلي. تُرسل كلمات مرور SOCKS5 دون تشفير.",
    'region_changed': "تغيّرت الإعدادات. افتح الصفحة مجددًا.",
    'region_no_nodes': "لا توجد خوادم متاحة حاليًا في هذه المنطقة.",
    'region_failed': "تعذر الاتصال عبر الخادم المحدد.",
    'region_wrong_country':
        'لم يصل أي خادم إلى مخرج WARP في البلد المختار. توقف الاتصال.',
    'region_sources': "مصادر الخوادم",
    'region_setup':
        "أعدّ Proton VPN أو نزّل قائمة خوادم VPN Gate للمتابعة. قد يساعد الاتصال أولًا بشبكة WARP في التسجيل والتنزيل.",
    'region_get_gate': "تنزيل قائمة الخوادم",
    'region_unknown': "المنطقة غير معروفة",
    'region_observed': "منطقة الخادم عند الاتصال",
    'region_mode': 'المخرج',
    'region_default_hint':
        "يخصص WARP مخرجًا حسب موقع شبكتك. لا تُستخدم خوادم مؤقتة.",
    'region_home_default': "المخرج الافتراضي",
    'region_current': "المخرج الحالي",
    'region_via': "متصل عبر {source}",
    'region_recent': "الأخيرة",
    'region_all': 'كل البلدان والمناطق',
    'region_none_now': "لا توجد خوادم متاحة الآن",
    'region_switch_connected':
        'يُعاد الاتصال فور الاختيار. عند اختيار بلد، يستغرق العثور على مخرج حتى دقيقتين مع إيقاف حركة WARP مؤقتًا. إذا لم يصل أي خادم إلى ذلك البلد، يتوقف الاتصال.',
    'region_switch_idle': "يُحفظ اختيارك الآن ويُستخدم عند الاتصال.",
    'region_more': "خيارات إضافية",
    'region_locked': "انتظر حتى ينتهي تغيير الاتصال أو افصل الاتصال أولًا.",
    'region_searching': "جارٍ البحث عن مخرج في {country}",
    'region_attempt': "الخادم {n} من {max}",
    'region_remaining': "متبقٍ {time}",
    'region_badge_manual': "يدوي",
    'region_clear_retry': "استخدام المخرج الافتراضي وإعادة الاتصال",
    'region_privacy':
        'عند اختيار بلد، قد يتم الاتصال بخوادم Proton VPN وخوادم VPN Gate التطوعية في الوقت نفسه، حتى لو استُخدم مصدر آخر في النهاية.',
    'region_direct_warp': "اتصال مباشر بـ Cloudflare WARP",
    'region_explain_title':
        'اتصال مباشر بـ Cloudflare WARP، مع مخرج في البلد الذي تختاره',
    'region_explain_summary':
        "تساعد الخوادم المؤقتة فقط في إنشاء الاتصال ثم تنقطع، ولا تنقل حركة مرورك أبدًا.",
    'region_explain_more': "طريقة العمل",
    'region_step_setup':
        'يفتح خادم مؤقت (IPv6 المدمج أو Proton VPN أو VPN Gate) اتصال WARP لكي تخصص Cloudflare مخرجًا في ذلك البلد.',
    'region_step_migrate':
        "بعد ذلك يعود اتصال WARP نفسه إلى شبكتك ويتواصل مباشرة مع نقطة النهاية الرسمية لـ Cloudflare.",
    'region_step_release':
        'يُفصل الخادم المؤقت ويبدأ WARP نقل حركة مرورك. ثم يتحقق Usque من بلد المخرج، وإن اختلف يعيد الاتصال عبر خادم آخر.',
    'region_vs_chain': "مقارنةً بالوكيل المتسلسل",
    'region_vs_speed':
        "أسرع وبزمن انتقال أقل: لا يعيد أي خادم تابع لجهة خارجية توجيه حركة مرورك.",
    'region_vs_privacy':
        "خصوصية أكبر: يُوصَل إلى الخوادم المؤقتة عبر WARP افتراضيًا، فلا ترى عنوان IP الحقيقي ولا حركة مرورك اللاحقة.",
    'region_vs_security':
        "أمان أكبر: تخرج حركة مرورك عبر Cloudflare WARP وليس عبر خادم جهة خارجية.",
    'region_servers_count': "الخوادم المؤقتة: {n}",
    'region_ipv6': "IPv6 المدمج",
    'region_entry_hint': 'يبقى على WARP ويغيّر بلد المخرج فقط',
    'region_mode_off': "افتراضي",
    'region_mode_smart': 'بلد',
    'region_mode_manual': "خادم",
    'region_mode_smart_hint':
        'تفتح خوادم مؤقتة اتصال WARP في البلد المختار، ثم يتصل WARP مباشرة. إذا كان المخرج في بلد آخر، يجرّب Usque الخادم التالي ويتوقف عند نفاد الخوادم. تبقى قواعد التوجيه الحالية سارية.',
    'region_mode_manual_hint':
        'متقدم: يستخدم دائمًا خادمًا مؤقتًا واحدًا لفتح WARP دون اختيار بلد. يُعرض موقع الخادم عند الاتصال فقط، وقد يكون مخرج WARP النهائي في مكان آخر.',
    'region_h2_warp': 'Cloudflare WARP عبر HTTP/2',
    'region_network_section': 'الشبكات المقيدة والتحسين',
    'region_network_hint':
        'اضبط التحول الاحتياطي للنقل وتوجيه الحافة القريبة والتهيئة الاختيارية قبل الانتقال في الشبكات المقيدة.',
    'region_carrier_title': 'ناقل الاتصال',
    'region_carrier_direct': 'UDP مباشر',
    'region_carrier_auto_h2': 'تحول تلقائي إلى HTTP/2',
    'region_carrier_h2_relay': 'ترحيل HTTP/2',
    'region_carrier_direct_hint':
        'ينقل WARP إلى UDP مباشر بعد الإعداد. يظل نفق الإعداد يتحول إلى HTTP/2 عند الحاجة.',
    'region_carrier_auto_h2_hint':
        'يفضل UDP المباشر ويتحول تلقائيًا إلى مسار WARP عبر HTTP/2 عند تعذر UDP المباشر.',
    'region_carrier_h2_relay_hint':
        'لا يرسل UDP مباشر أبدًا. يحمل الجلسة الإقليمية عبر طبقة WARP HTTP/2 (زمن استجابة أعلى قليلًا، MTU 1280 بايت).',
    'region_near_edge_pin': 'تسريع عبر أقرب حافة',
    'region_near_edge_pin_hint':
        'يربط مصافحة UDP المباشرة بأقرب حافة لـ Cloudflare مع الحفاظ على بلد الخروج المحدد، ويعود تلقائيًا إذا لم يكن مدعومًا.',
    'region_near_edge_h2_note':
        'تتم إدارته تلقائيًا بواسطة مرتكز ترحيل HTTP/2.',
    'region_grease_probes': 'فحوصات GREASE قبل الانتقال',
    'region_grease_probes_hint':
        'يرسل حزم تفاوض إصدار QUIC GREASE عبر مقبس UDP المباشر قبل التبديل (0–16).',
    'region_cover_title': 'ملف حزم التغطية قبل الانتقال',
    'region_cover_none': 'لم يتم الاستيراد',
    'region_cover_import': 'استيراد .hex / .bin',
    'region_cover_remove': 'إزالة',
    'region_cover_summary': '{packets} حزم · {ms} مللي ثانية',
    'region_cover_error':
        'تعذر استيراد ملف التغطية. تأكد من أنه ملف .hex أو .bin صالح بحد أقصى 64 كيلوبايت و5 ثوانٍ.',
    'region_h2_notice':
        'سيتم نقل الحركة عبر طبقة WARP HTTP/2 بدلًا من UDP المباشر.',
  },
  'id': {
    'region_strict': "Verifikasi negara sebelum mengizinkan lalu lintas WARP",
    'region_preflight_failed':
        "Satu-satunya server gagal diperiksa. Batalkan untuk mempertahankan koneksi atau lanjutkan untuk mencoba beralih.",
    'region_single': "Hanya 1 server",
    'region_quic_silent': "Tidak ada respons QUIC melalui server ini.",
    'region_migration': "Beralih ke WARP langsung",
    'region_dns_failed': "Pencarian DNS gagal",
    'firefox_path':
        "Fastly dapat melihat IP dan server WARP meski sumber lain dipilih. Trafik aplikasi tidak melewati Fastly.",
    'firefox_smart':
        "Smart mencoba hingga 5 server yang tersedia dalam 120 detik dan memakai server pertama yang terhubung.",
    'firefox_signin': "Masuk ke Mozilla",
    'firefox_browser': "Selesaikan proses masuk ke akun Mozilla di peramban.",
    'firefox_aup': "Kebijakan penggunaan yang dapat diterima",
    'firefox_risk':
        "Mozilla belum memberikan izin kepada usque-app untuk menggunakan layanannya. Jika memakai layanan Mozilla melalui usque-app, Anda menanggung sendiri risiko pembatasan akun, pemakaian kuota, dan gangguan layanan.",
    'firefox_rate': "Mozilla membatasi permintaan. Coba lagi nanti.",
    'firefox_terms': "Ketentuan",
    'firefox_privacy': "Privasi",
    'firefox_quota': "Sisa kuota · {n}",
    'firefox_accept': "Setuju dan masuk",
    'firefox_remove': "Hapus sumber",
    'firefox_pool':
        "Saat masuk, akses dan kuota diperiksa dan server ditambahkan ke daftar negara WARP. Selama Anda masuk, Smart dapat menggunakannya otomatis untuk terhubung atau menyambung ulang. Fastly melihat IP dan server WARP Anda. Trafik aplikasi tetap melalui WARP.",
    'region_recovery_wait': "Aturan DIRECT aktif · Coba lagi dalam {n} dtk",
    'region_recovery_refresh': "Memperbarui server",
    'region_title': "Wilayah keluar WARP",
    'region_intro':
        "Server sementara diputus setelah koneksi WARP terbentuk. Aturan perutean yang ada tetap berlaku.",
    'region_transport':
        "Gunakan sementara satu koneksi HTTP/3 CONNECT-IP. Setelan tersimpan tetap sama.",
    'region_dns': "Resolusi melalui WARP",
    'region_choose': "Pilih negara atau wilayah",
    'region_helper': "Server sementara",
    'region_manual': "Pilih server",
    'region_automatic':
        "Mencoba server IPv6 bawaan, Proton VPN, dan VPN Gate yang tersedia secara paralel, lalu memakai koneksi pertama yang siap. Hingga 5 server dalam 120 detik.",
    'region_direct': "Hubungkan langsung ke server ini",
    'region_direct_warning':
        "Server dapat melihat alamat jaringan Anda. Nonaktifkan untuk menggunakan MASQUE.",
    'region_socks':
        "SOCKS5 memerlukan UDP. Gunakan localhost untuk proksi lokal. Kata sandi SOCKS5 dikirim tanpa enkripsi.",
    'region_changed': "Setelan berubah. Buka kembali halaman ini.",
    'region_no_nodes':
        "Saat ini tidak ada server yang tersedia di wilayah ini.",
    'region_failed': "Tidak dapat terhubung melalui server pilihan.",
    'region_wrong_country':
        'Tidak ada server yang mengarah ke pintu keluar WARP di negara pilihan. Koneksi dihentikan.',
    'region_sources': "Sumber server",
    'region_setup':
        "Siapkan Proton VPN atau unduh daftar server VPN Gate. Menghubungkan WARP terlebih dahulu dapat mempermudah pendaftaran dan pengunduhan.",
    'region_get_gate': "Unduh daftar server",
    'region_unknown': "Wilayah tidak diketahui",
    'region_observed': "Wilayah server saat terhubung",
    'region_mode': 'Pintu keluar',
    'region_default_hint':
        'WARP menetapkan pintu keluar berdasarkan lokasi jaringan Anda. Server sementara tidak digunakan.',
    'region_home_default': 'Pintu keluar default',
    'region_current': 'Pintu keluar saat ini',
    'region_via': "Terhubung melalui {source}",
    'region_recent': "Terbaru",
    'region_all': "Semua negara dan wilayah",
    'region_none_now': "Tidak ada server yang tersedia saat ini",
    'region_switch_connected':
        'Memilih akan langsung menyambung ulang. Untuk negara, mencari pintu keluar memerlukan hingga 2 menit dan menjeda lalu lintas WARP. Jika tidak ada server yang mengarah ke negara itu, koneksi dihentikan.',
    'region_switch_idle':
        "Pilihan Anda langsung disimpan dan dipakai saat Anda terhubung.",
    'region_more': "Opsi lainnya",
    'region_locked':
        "Tunggu hingga perubahan koneksi selesai, atau putuskan koneksi terlebih dahulu.",
    'region_searching': 'Mencari pintu keluar di {country}',
    'region_attempt': "Server {n} dari {max}",
    'region_remaining': "Sisa {time}",
    'region_badge_manual': "Manual",
    'region_clear_retry': 'Gunakan pintu keluar default dan sambungkan ulang',
    'region_privacy':
        "Saat memilih negara, aplikasi dapat menghubungi Proton VPN dan server sukarelawan VPN Gate secara bersamaan, meskipun sumber lain yang akhirnya dipakai.",
    'region_direct_warp': "Langsung ke Cloudflare WARP",
    'region_explain_title':
        'Langsung ke Cloudflare WARP, dengan pintu keluar di negara pilihan',
    'region_explain_summary':
        "Server sementara hanya membantu membuat koneksi, lalu terputus. Server ini tidak pernah membawa lalu lintas Anda.",
    'region_explain_more': "Cara kerja",
    'region_step_setup':
        'Server sementara (IPv6 bawaan, Proton VPN, atau VPN Gate) membuka koneksi WARP agar Cloudflare memberikan pintu keluar di negara itu.',
    'region_step_migrate':
        "Koneksi WARP yang sama lalu kembali ke jaringan Anda dan berkomunikasi langsung dengan endpoint resmi Cloudflare.",
    'region_step_release':
        'Server sementara diputus dan WARP mulai membawa lalu lintas Anda. Usque lalu memeriksa negara pintu keluar dan menyambung ulang melalui server lain jika berbeda.',
    'region_vs_chain': "Dibandingkan proksi berantai",
    'region_vs_speed':
        "Lebih cepat dengan latensi lebih rendah: tidak ada server pihak ketiga yang meneruskan lalu lintas Anda.",
    'region_vs_privacy':
        "Lebih privat: server sementara diakses melalui WARP secara default, sehingga tidak melihat IP asli maupun lalu lintas Anda berikutnya.",
    'region_vs_security':
        "Lebih aman: lalu lintas Anda keluar melalui Cloudflare WARP, bukan melalui server pihak ketiga.",
    'region_servers_count': "Server sementara: {n}",
    'region_ipv6': "IPv6 bawaan",
    'region_entry_hint':
        'Tetap di WARP dan hanya mengganti negara pintu keluar',
    'region_mode_off': "Default",
    'region_mode_smart': "Negara",
    'region_mode_manual': "Server",
    'region_mode_smart_hint':
        'Server sementara membuka WARP di negara pilihan, lalu WARP terhubung langsung. Jika pintu keluar berada di negara lain, Usque mencoba server berikutnya dan berhenti jika tidak ada lagi. Aturan perutean yang ada tetap berlaku.',
    'region_mode_manual_hint':
        'Lanjutan: selalu memakai satu server sementara untuk membuka WARP, tanpa memilih negara. Hanya lokasi server saat terhubung yang ditampilkan; pintu keluar WARP akhir bisa berada di tempat lain.',
    'region_h2_warp': 'Cloudflare WARP melalui HTTP/2',
    'region_network_section': 'Jaringan terbatas & optimasi',
    'region_network_hint':
        'Atur cadangan pembawa, perutean tepi terdekat, dan pemanasan opsional sebelum migrasi untuk jaringan terbatas.',
    'region_carrier_title': 'Pembawa koneksi',
    'region_carrier_direct': 'UDP langsung',
    'region_carrier_auto_h2': 'Cadangan HTTP/2 otomatis',
    'region_carrier_h2_relay': 'Relai HTTP/2',
    'region_carrier_direct_hint':
        'Memigrasikan WARP ke UDP langsung setelah penyiapan. Terowongan penyiapan tetap beralih ke HTTP/2 bila perlu.',
    'region_carrier_auto_h2_hint':
        'Mengutamakan UDP langsung dan otomatis beralih ke jalur WARP melalui HTTP/2 saat UDP langsung gagal.',
    'region_carrier_h2_relay_hint':
        'Tidak pernah mengirim UDP langsung. Membawa sesi regional melalui lapisan WARP HTTP/2 (latensi sedikit lebih tinggi, MTU 1280 B).',
    'region_near_edge_pin': 'Akselerasi tepi terdekat',
    'region_near_edge_pin_hint':
        'Menambatkan jabat tangan UDP langsung ke tepi Cloudflare terdekat sambil menjaga negara keluar yang dipilih. Otomatis kembali jika tidak didukung.',
    'region_near_edge_h2_note': 'Dikelola otomatis oleh jangkar relai HTTP/2.',
    'region_grease_probes': 'Probe GREASE pra-migrasi',
    'region_grease_probes_hint':
        'Mengirim probe negosiasi versi QUIC GREASE pada soket UDP langsung sebelum beralih (0–16).',
    'region_cover_title': 'Berkas paket samaran pra-migrasi',
    'region_cover_none': 'Belum diimpor',
    'region_cover_import': 'Impor .hex / .bin',
    'region_cover_remove': 'Hapus',
    'region_cover_summary': '{packets} pkt · {ms} ms',
    'region_cover_error':
        'Gagal mengimpor berkas samaran. Pastikan berkas .hex atau .bin valid maksimal 64 KiB dan 5 detik.',
    'region_h2_notice':
        'Lalu lintas akan dibawa melalui lapisan WARP HTTP/2 alih-alih UDP langsung.',
  },
  'it': {
    'region_strict': "Verifica il paese prima di consentire il traffico WARP",
    'region_preflight_failed':
        "L’unico server non ha superato il controllo. Annulla per mantenere la connessione o continua per provare a cambiare.",
    'region_single': "Solo 1 server",
    'region_quic_silent': "Nessuna risposta QUIC tramite questo server.",
    'region_migration': "Passaggio a WARP diretto",
    'region_dns_failed': "Risoluzione DNS non riuscita",
    'firefox_path':
        "Fastly può vedere il tuo IP e il server WARP anche se viene scelta un’altra fonte. Il traffico delle app non passa da Fastly.",
    'firefox_smart':
        "Smart prova fino a 5 server disponibili in 120 secondi e usa il primo che si connette.",
    'firefox_signin': "Accedi a Mozilla",
    'firefox_browser': "Completa l’accesso al tuo account Mozilla nel browser.",
    'firefox_aup': "Norme sull’uso accettabile",
    'firefox_risk':
        "Mozilla non ha autorizzato usque-app a usare i suoi servizi. Se usi i servizi di Mozilla tramite usque-app, ti assumi i rischi di restrizioni sull’account, consumo della quota e interruzioni del servizio.",
    'firefox_rate': "Mozilla sta limitando le richieste. Riprova più tardi.",
    'firefox_terms': "Condizioni",
    'firefox_privacy': "Informativa sulla privacy",
    'firefox_quota': "Quota residua · {n}",
    'firefox_accept': "Accetta e accedi",
    'firefox_remove': "Rimuovi fonte",
    'firefox_pool':
        "All’accesso vengono verificati i requisiti e la quota e i server vengono aggiunti all’elenco dei paesi WARP. Durante la sessione Smart può usarli automaticamente per connettersi o riconnettersi. Fastly vede il tuo IP e il server WARP. Il traffico delle app resta su WARP.",
    'region_recovery_wait': "Regole DIRECT attive · Riprova tra {n} s",
    'region_recovery_refresh': "Aggiornamento server",
    'region_title': "Area di uscita WARP",
    'region_intro':
        "I server temporanei si disconnettono una volta stabilita la connessione WARP. Le regole di instradamento restano attive.",
    'region_transport':
        "Viene usata temporaneamente una sola connessione HTTP/3 CONNECT-IP. Le impostazioni salvate restano invariate.",
    'region_dns': "Risolvi tramite WARP",
    'region_choose': "Scegli Paese o area",
    'region_helper': "Server temporaneo",
    'region_manual': "Scegli server",
    'region_automatic':
        "Prova in parallelo i server IPv6 integrati, Proton VPN e VPN Gate disponibili e usa la prima connessione pronta. Fino a 5 server in 120 secondi.",
    'region_direct': "Connessione diretta al server",
    'region_direct_warning':
        "Il server vedrà il tuo indirizzo di rete. Disattiva per usare MASQUE.",
    'region_socks':
        "SOCKS5 richiede UDP. Per un proxy locale usa localhost. Le password SOCKS5 vengono inviate in chiaro.",
    'region_changed': "Le impostazioni sono cambiate. Riapri questa pagina.",
    'region_no_nodes':
        "Nessun server attualmente disponibile in questa regione.",
    'region_failed': "Connessione tramite il server scelto non riuscita.",
    'region_wrong_country':
        "Nessun server ha portato a un’uscita WARP nel paese scelto. Connessione interrotta.",
    'region_sources': "Origini dei server",
    'region_setup':
        "Configura Proton VPN o scarica l’elenco dei server VPN Gate per continuare. Connettersi prima a WARP può facilitare la registrazione e il download.",
    'region_get_gate': "Scarica elenco server",
    'region_unknown': "Regione sconosciuta",
    'region_observed': "Regione del server alla connessione",
    'region_mode': "Uscita",
    'region_default_hint':
        "WARP assegna un’uscita in base alla posizione della tua rete. Non si usano server temporanei.",
    'region_home_default': "Uscita predefinita",
    'region_current': "Uscita attuale",
    'region_via': "Connesso tramite {source}",
    'region_recent': "Recenti",
    'region_all': "Tutti i paesi e le regioni",
    'region_none_now': "Nessun server disponibile al momento",
    'region_switch_connected':
        "La scelta riconnette subito. Per un paese, trovare un’uscita richiede fino a 2 minuti e mette in pausa il traffico WARP. Se nessun server porta a quel paese, la connessione si interrompe.",
    'region_switch_idle':
        "La scelta viene salvata subito e usata quando ti connetti.",
    'region_more': "Altre opzioni",
    'region_locked':
        "Attendi il completamento della modifica della connessione oppure disconnettiti prima.",
    'region_searching': 'Ricerca di un’uscita: {country}',
    'region_attempt': "Server {n} di {max}",
    'region_remaining': "Rimangono {time}",
    'region_badge_manual': "Manuale",
    'region_clear_retry': "Usa l’uscita predefinita e riconnetti",
    'region_privacy':
        "Scegliendo un paese, si possono contattare contemporaneamente Proton VPN e server volontari di VPN Gate, anche se alla fine viene usata un’altra fonte.",
    'region_direct_warp': "Direttamente a Cloudflare WARP",
    'region_explain_title':
        "Direttamente a Cloudflare WARP, con uscita nel paese scelto",
    'region_explain_summary':
        "I server temporanei aiutano solo a stabilire la connessione e poi si disconnettono. Non trasportano mai il tuo traffico.",
    'region_explain_more': "Come funziona",
    'region_step_setup':
        "Un server temporaneo (IPv6 integrato, Proton VPN o VPN Gate) apre la connessione WARP, così Cloudflare assegna un’uscita in quel paese.",
    'region_step_migrate':
        "La stessa connessione WARP torna poi sulla tua rete e comunica direttamente con l’endpoint ufficiale di Cloudflare.",
    'region_step_release':
        "Il server temporaneo viene disconnesso e WARP inizia a trasportare il tuo traffico. Usque controlla poi il paese di uscita e, se è diverso, si riconnette tramite un altro server.",
    'region_vs_chain': "Rispetto a un proxy a catena",
    'region_vs_speed':
        "Più veloce e con latenza minore: nessun server di terze parti inoltra il tuo traffico.",
    'region_vs_privacy':
        "Più privato: ai server temporanei si accede tramite WARP per impostazione predefinita, quindi non vedono il tuo IP reale né il traffico successivo.",
    'region_vs_security':
        "Più sicuro: il tuo traffico esce tramite Cloudflare WARP, non tramite un server di terze parti.",
    'region_servers_count': "Server temporanei: {n}",
    'region_ipv6': "IPv6 integrato",
    'region_entry_hint': "Resta su WARP e cambia solo il paese di uscita",
    'region_mode_off': "Predefinita",
    'region_mode_smart': "Paese",
    'region_mode_manual': "Server",
    'region_mode_smart_hint':
        "Server temporanei aprono WARP nel paese scelto, poi WARP si connette direttamente. Se l’uscita è in un altro paese, Usque prova il server successivo e si ferma quando non ne restano. Le regole di instradamento esistenti restano valide.",
    'region_mode_manual_hint':
        "Avanzato: usa sempre un server temporaneo per aprire WARP, senza scegliere un paese. Viene mostrata solo la posizione del server durante la connessione; l’uscita WARP finale può trovarsi altrove.",
    'region_h2_warp': "Cloudflare WARP tramite HTTP/2",
    'region_network_section': "Rete limitata e ottimizzazione",
    'region_network_hint':
        "Regola il fallback del trasporto, il routing edge vicino e il riscaldamento opzionale pre-migrazione per reti restrittive.",
    'region_carrier_title': "Trasporto connessione",
    'region_carrier_direct': "UDP diretto",
    'region_carrier_auto_h2': "Fallback automatico HTTP/2",
    'region_carrier_h2_relay': "Relay HTTP/2",
    'region_carrier_direct_hint':
        "Migra WARP su UDP diretto dopo l’avvio. Il tunnel di avvio ripiega comunque su HTTP/2 se necessario.",
    'region_carrier_auto_h2_hint':
        "Preferisce UDP diretto e passa automaticamente a WARP su HTTP/2 quando UDP diretto fallisce.",
    'region_carrier_h2_relay_hint':
        "Non invia mai UDP diretto. Trasporta la sessione regionale su un livello WARP HTTP/2 (latenza leggermente superiore, MTU 1280 B).",
    'region_near_edge_pin': "Accelerazione edge vicino",
    'region_near_edge_pin_hint':
        "Ancora l’handshake UDP diretto all’edge Cloudflare più vicino mantenendo il paese di uscita scelto. Ripiega automaticamente se non supportato.",
    'region_near_edge_h2_note':
        "Gestito automaticamente dall’ancora del relay HTTP/2.",
    'region_grease_probes': "Probe GREASE pre-migrazione",
    'region_grease_probes_hint':
        "Invia probe QUIC GREASE di negoziazione versione sul socket UDP diretto prima del passaggio (0–16).",
    'region_cover_title': "File pacchetti di copertura",
    'region_cover_none': "Nessuno importato",
    'region_cover_import': "Importa .hex / .bin",
    'region_cover_remove': "Rimuovi",
    'region_cover_summary': "{packets} pacchetti · {ms} ms",
    'region_cover_error':
        "Impossibile importare il file. Verifica che sia un .hex o .bin valido entro 64 KiB e 5 secondi.",
    'region_h2_notice':
        "Il traffico verrà trasportato su un livello WARP HTTP/2 invece che su UDP diretto.",
  },
  'pl': {
    'region_strict': "Sprawdź kraj przed zezwoleniem na ruch WARP",
    'region_preflight_failed':
        "Jedyny serwer nie przeszedł kontroli. Anuluj, aby zachować połączenie, lub kontynuuj, aby spróbować je zmienić.",
    'region_single': "Tylko 1 serwer",
    'region_quic_silent': "Brak odpowiedzi QUIC przez ten serwer.",
    'region_migration': "Przełączanie na bezpośrednie połączenie WARP",
    'region_dns_failed': "Błąd rozpoznawania DNS",
    'firefox_path':
        "Fastly może zobaczyć Twój adres IP i serwer WARP, nawet jeśli wybrane zostanie inne źródło. Ruch aplikacji nie przechodzi przez Fastly.",
    'firefox_smart':
        "Smart próbuje połączyć się z maksymalnie 5 serwerami w ciągu 120 sekund i wybiera pierwszy, który nawiąże połączenie.",
    'firefox_signin': "Zaloguj się do Mozilli",
    'firefox_browser': "Dokończ logowanie do konta Mozilli w przeglądarce.",
    'firefox_aup': "Zasady dopuszczalnego użytkowania",
    'firefox_risk':
        "Mozilla nie udzieliła usque-app zgody na korzystanie ze swoich usług. Korzystasz z usług Mozilli przez usque-app na własne ryzyko. Możliwe są ograniczenia konta, zużycie limitu i przerwy w działaniu usługi.",
    'firefox_rate': "Mozilla ogranicza liczbę żądań. Spróbuj ponownie później.",
    'firefox_terms': "Warunki",
    'firefox_privacy': "Prywatność",
    'firefox_quota': "Pozostały limit · {n}",
    'firefox_accept': "Akceptuję i loguję się",
    'firefox_remove': "Usuń źródło",
    'firefox_pool':
        "Po zalogowaniu sprawdzamy dostęp i limit oraz dodajemy serwery do listy krajów WARP. Podczas sesji Smart może używać ich automatycznie do łączenia i ponownego łączenia. Fastly widzi Twój adres IP i serwer WARP. Ruch aplikacji nadal przechodzi przez WARP.",
    'region_recovery_wait': "Reguły DIRECT są aktywne · Ponowienie za {n} s",
    'region_recovery_refresh': "Odświeżanie serwerów",
    'region_title': "Region wyjścia WARP",
    'region_intro':
        "Po nawiązaniu połączenia WARP serwery tymczasowe są odłączane. Reguły routingu pozostają aktywne.",
    'region_transport':
        "Tymczasowo używane jest jedno połączenie HTTP/3 CONNECT-IP. Zapisane ustawienia pozostają bez zmian.",
    'region_dns': "Rozwiązuj przez WARP",
    'region_choose': "Wybierz kraj lub region",
    'region_helper': "Serwer tymczasowy",
    'region_manual': "Wybierz serwer",
    'region_automatic':
        "Równolegle próbuje dostępnych wbudowanych serwerów IPv6, Proton VPN i VPN Gate i używa pierwszego gotowego połączenia. Do 5 serwerów w 120 sekund.",
    'region_direct': "Połącz z serwerem bezpośrednio",
    'region_direct_warning':
        "Serwer zobaczy Twój adres sieciowy. Wyłącz, aby używać MASQUE.",
    'region_socks':
        "SOCKS5 wymaga UDP. Dla lokalnego proxy wpisz localhost. Hasła SOCKS5 są przesyłane bez szyfrowania.",
    'region_changed': "Ustawienia uległy zmianie. Otwórz stronę ponownie.",
    'region_no_nodes': "Obecnie w tym regionie nie ma dostępnych serwerów.",
    'region_failed': "Połączenie przez wybrany serwer nie powiodło się.",
    'region_wrong_country':
        "Żaden serwer nie prowadził do wyjścia WARP w wybranym kraju. Połączenie przerwano.",
    'region_sources': "Źródła serwerów",
    'region_setup':
        "Skonfiguruj Proton VPN lub pobierz listę serwerów VPN Gate. Wcześniejsze połączenie z WARP może ułatwić rejestrację i pobieranie.",
    'region_get_gate': "Pobierz listę serwerów",
    'region_unknown': "Nieznany region",
    'region_observed': "Region serwera podczas łączenia",
    'region_mode': "Wyjście",
    'region_default_hint':
        "WARP przydziela wyjście na podstawie lokalizacji Twojej sieci. Serwery tymczasowe nie są używane.",
    'region_home_default': "Domyślne wyjście",
    'region_current': "Bieżące wyjście",
    'region_via': "Połączono przez {source}",
    'region_recent': "Ostatnie",
    'region_all': "Wszystkie kraje i regiony",
    'region_none_now': "Obecnie brak dostępnych serwerów",
    'region_switch_connected':
        'Po wybraniu połączenie zostanie od razu wznowione. Dla kraju znalezienie wyjścia trwa do 2 minut, a ruch WARP jest w tym czasie wstrzymany. Jeśli żaden serwer nie prowadzi do tego kraju, połączenie zostaje przerwane.',
    'region_switch_idle':
        "Wybór zostaje zapisany od razu i użyty przy łączeniu.",
    'region_more': "Więcej opcji",
    'region_locked':
        "Poczekaj na zakończenie zmiany połączenia albo najpierw się rozłącz.",
    'region_searching': "Szukanie wyjścia: {country}",
    'region_attempt': "Serwer {n} z {max}",
    'region_remaining': "Zostało {time}",
    'region_badge_manual': "Ręcznie",
    'region_clear_retry': "Użyj domyślnego wyjścia i połącz ponownie",
    'region_privacy':
        "Przy wyborze kraju aplikacja może jednocześnie łączyć się z Proton VPN i wolontariackimi serwerami VPN Gate, nawet jeśli ostatecznie zostanie użyte inne źródło.",
    'region_direct_warp': "Bezpośrednio do Cloudflare WARP",
    'region_explain_title':
        "Bezpośrednio do Cloudflare WARP, z wyjściem w wybranym kraju",
    'region_explain_summary':
        "Serwery tymczasowe tylko pomagają nawiązać połączenie, a potem się rozłączają. Nigdy nie przenoszą Twojego ruchu.",
    'region_explain_more': "Jak to działa",
    'region_step_setup':
        "Serwer tymczasowy (wbudowane IPv6, Proton VPN lub VPN Gate) otwiera połączenie WARP, aby Cloudflare przydzielił wyjście w tym kraju.",
    'region_step_migrate':
        "Następnie to samo połączenie WARP wraca do Twojej sieci i komunikuje się bezpośrednio z oficjalnym punktem końcowym Cloudflare.",
    'region_step_release':
        "Serwer tymczasowy zostaje rozłączony, a WARP zaczyna przenosić Twój ruch. Potem Usque sprawdza kraj wyjścia i jeśli jest inny, łączy się ponownie przez kolejny serwer.",
    'region_vs_chain': "W porównaniu z proxy łańcuchowym",
    'region_vs_speed':
        "Szybciej i z mniejszym opóźnieniem: żaden zewnętrzny serwer nie przekazuje Twojego ruchu.",
    'region_vs_privacy':
        "Bardziej prywatnie: z serwerami tymczasowymi domyślnie łączysz się przez WARP, więc nie widzą Twojego prawdziwego IP ani późniejszego ruchu.",
    'region_vs_security':
        "Bezpieczniej: Twój ruch wychodzi przez Cloudflare WARP, a nie przez zewnętrzny serwer.",
    'region_servers_count': "Serwery tymczasowe: {n}",
    'region_ipv6': "Wbudowane IPv6",
    'region_entry_hint': "Pozostaje w WARP i zmienia tylko kraj wyjścia",
    'region_mode_off': "Domyślne",
    'region_mode_smart': "Kraj",
    'region_mode_manual': "Serwer",
    'region_mode_smart_hint':
        "Serwery tymczasowe otwierają WARP w wybranym kraju, potem WARP łączy się bezpośrednio. Jeśli wyjście jest w innym kraju, Usque próbuje następnego serwera i kończy, gdy żaden nie zostanie. Istniejące reguły routingu nadal obowiązują.",
    'region_mode_manual_hint':
        "Zaawansowane: zawsze używa jednego serwera tymczasowego do otwarcia WARP, bez wyboru kraju. Widać tylko lokalizację serwera przy łączeniu; końcowe wyjście WARP może być gdzie indziej.",
    'region_h2_warp': "Cloudflare WARP przez HTTP/2",
    'region_network_section': "Sieć z ograniczeniami i optymalizacja",
    'region_network_hint':
        "Dostosuj awaryjny transport, przyspieszenie przez najbliższy węzeł oraz opcjonalne rozgrzanie przed migracją.",
    'region_carrier_title': "Nośnik połączenia",
    'region_carrier_direct': "Bezpośrednie UDP",
    'region_carrier_auto_h2': "Automatyczny fallback HTTP/2",
    'region_carrier_h2_relay': "Przekaźnik HTTP/2",
    'region_carrier_direct_hint':
        "Po zestawieniu przenosi WARP na bezpośrednie UDP. Tunel startowy w razie potrzeby nadal korzysta z HTTP/2.",
    'region_carrier_auto_h2_hint':
        "Preferuje bezpośrednie UDP i automatycznie przełącza się na WARP przez HTTP/2, gdy bezpośrednie UDP zawiedzie.",
    'region_carrier_h2_relay_hint':
        "Nigdy nie wysyła bezpośredniego UDP. Przenosi sesję regionalną przez podkład HTTP/2 WARP (nieco wyższe opóźnienie, MTU 1280 B).",
    'region_near_edge_pin': "Przyspieszenie przez najbliższy brzeg",
    'region_near_edge_pin_hint':
        "Kotwiczy uzgadnianie bezpośredniego UDP w najbliższym węźle Cloudflare przy zachowaniu wybranego kraju wyjścia. Automatycznie wraca do domyślnego trybu przy błędzie.",
    'region_near_edge_h2_note':
        "Zarządzane automatycznie przez kotwicę przekaźnika HTTP/2.",
    'region_grease_probes': "Sondy GREASE przed migracją",
    'region_grease_probes_hint':
        "Wysyła sondy negocjacji wersji QUIC GREASE na bezpośrednim gnieździe UDP przed przełączeniem (0–16).",
    'region_cover_title': "Plik pakietów osłonowych",
    'region_cover_none': "Nie zaimportowano",
    'region_cover_import': "Importuj .hex / .bin",
    'region_cover_remove': "Usuń",
    'region_cover_summary': "{packets} pak. · {ms} ms",
    'region_cover_error':
        "Nie udało się zaimportować pliku. Sprawdź, czy to poprawny plik .hex lub .bin do 64 KiB i 5 sekund.",
    'region_h2_notice':
        "Ruch będzie przenoszony przez warstwę HTTP/2 WARP zamiast bezpośredniego UDP.",
  },
  'th': {
    'region_strict': "ตรวจสอบประเทศก่อนอนุญาตการรับส่งข้อมูล WARP",
    'region_preflight_failed':
        "เซิร์ฟเวอร์เดียวที่มีไม่ผ่านการตรวจสอบ ยกเลิกเพื่อคงการเชื่อมต่อปัจจุบันหรือดำเนินการต่อเพื่อลองเปลี่ยน",
    'region_single': "มีเพียง 1 เซิร์ฟเวอร์",
    'region_quic_silent': "ไม่มีการตอบกลับ QUIC ผ่านเซิร์ฟเวอร์นี้",
    'region_migration': "กำลังเปลี่ยนเป็น WARP โดยตรง",
    'region_dns_failed': "ค้นหา DNS ไม่สำเร็จ",
    'firefox_path':
        "Fastly อาจเห็น IP และเซิร์ฟเวอร์ WARP แม้จะใช้แหล่งอื่น ข้อมูลแอปจะไม่ผ่าน Fastly",
    'firefox_smart':
        "Smart ลองเชื่อมต่อได้สูงสุด 5 เซิร์ฟเวอร์ใน 120 วินาที และใช้เซิร์ฟเวอร์แรกที่เชื่อมต่อได้",
    'firefox_signin': "เข้าสู่ระบบ Mozilla",
    'firefox_browser': "เข้าสู่ระบบบัญชี Mozilla ในเบราว์เซอร์ให้เสร็จสิ้น",
    'firefox_aup': "นโยบายการใช้งานที่ยอมรับได้",
    'firefox_risk':
        "usque-app ไม่ได้รับอนุญาตจาก Mozilla หากเลือกใช้บริการของ Mozilla ผ่าน usque-app คุณต้องรับความเสี่ยงเอง ทั้งการถูกจำกัดบัญชี การใช้โควตา และบริการหยุดชะงัก",
    'firefox_rate': "Mozilla จำกัดจำนวนคำขอ โปรดลองอีกครั้งภายหลัง",
    'firefox_terms': "ข้อกำหนด",
    'firefox_privacy': "ความเป็นส่วนตัว",
    'firefox_quota': "โควตาคงเหลือ · {n}",
    'firefox_accept': "ยอมรับและเข้าสู่ระบบ",
    'firefox_remove': "นำแหล่งที่มาออก",
    'firefox_pool':
        "เมื่อเข้าสู่ระบบ ระบบจะตรวจสอบสิทธิ์และโควตาแล้วเพิ่มเซิร์ฟเวอร์ในรายการประเทศของ WARP ระหว่างที่เข้าสู่ระบบ Smart จะเลือกใช้โดยอัตโนมัติได้เมื่อเชื่อมต่อหรือเชื่อมต่อใหม่ Fastly เห็น IP ของคุณและเซิร์ฟเวอร์ WARP ข้อมูลแอปยังคงผ่าน WARP",
    'region_recovery_wait': "ใช้กฎ DIRECT อยู่ · ลองใหม่ใน {n} วินาที",
    'region_recovery_refresh': "กำลังรีเฟรชรายชื่อเซิร์ฟเวอร์",
    'region_title': 'ภูมิภาคทางออกของ WARP',
    'region_intro':
        "ระบบจะตัดการเชื่อมต่อเซิร์ฟเวอร์ชั่วคราวเมื่อเชื่อมต่อ WARP สำเร็จ กฎการกำหนดเส้นทางเดิมยังมีผล",
    'region_transport':
        "ใช้การเชื่อมต่อ HTTP/3 CONNECT-IP หนึ่งรายการชั่วคราว โดยคงการตั้งค่าที่บันทึกไว้",
    'region_dns': "แปลงชื่อผ่าน WARP",
    'region_choose': "เลือกประเทศหรือภูมิภาค",
    'region_helper': "เซิร์ฟเวอร์ชั่วคราว",
    'region_manual': "เลือกเซิร์ฟเวอร์",
    'region_automatic':
        "ลองเซิร์ฟเวอร์ IPv6 ในตัว, Proton VPN และ VPN Gate ที่ใช้ได้พร้อมกัน แล้วใช้การเชื่อมต่อแรกที่พร้อม สูงสุด 5 เซิร์ฟเวอร์ภายใน 120 วินาที",
    'region_direct': "เชื่อมต่อเซิร์ฟเวอร์นี้โดยตรง",
    'region_direct_warning':
        "เซิร์ฟเวอร์จะเห็นที่อยู่เครือข่ายของคุณ ปิดตัวเลือกนี้เพื่อใช้ MASQUE",
    'region_socks':
        "SOCKS5 ต้องรองรับ UDP ใช้ localhost สำหรับพร็อกซีในเครื่อง รหัสผ่าน SOCKS5 จะถูกส่งโดยไม่เข้ารหัส",
    'region_changed': "การตั้งค่าเปลี่ยนไป โปรดเปิดหน้านี้อีกครั้ง",
    'region_no_nodes': "ไม่มีเซิร์ฟเวอร์ที่ใช้ได้ในภูมิภาคนี้ในขณะนี้",
    'region_failed': "เชื่อมต่อผ่านเซิร์ฟเวอร์ที่เลือกไม่ได้",
    'region_wrong_country':
        'ไม่มีเซิร์ฟเวอร์ที่ให้ทางออก WARP ในประเทศที่เลือก จึงหยุดการเชื่อมต่อ',
    'region_sources': "แหล่งเซิร์ฟเวอร์",
    'region_setup':
        "ตั้งค่า Proton VPN หรือดาวน์โหลดรายชื่อเซิร์ฟเวอร์ VPN Gate เพื่อดำเนินการต่อ การเชื่อมต่อ WARP ก่อนอาจช่วยให้ลงทะเบียนและดาวน์โหลดได้ง่ายขึ้น",
    'region_get_gate': "ดาวน์โหลดรายชื่อเซิร์ฟเวอร์",
    'region_unknown': "ไม่ทราบภูมิภาค",
    'region_observed': "ภูมิภาคของเซิร์ฟเวอร์ขณะเชื่อมต่อ",
    'region_mode': 'ทางออก',
    'region_default_hint':
        'WARP กำหนดทางออกตามตำแหน่งเครือข่ายของคุณ ไม่ใช้เซิร์ฟเวอร์ชั่วคราว',
    'region_home_default': 'ทางออกเริ่มต้น',
    'region_current': 'ทางออกปัจจุบัน',
    'region_via': "เชื่อมต่อผ่าน {source}",
    'region_recent': "ล่าสุด",
    'region_all': "ทุกประเทศและภูมิภาค",
    'region_none_now': "ขณะนี้ไม่มีเซิร์ฟเวอร์ที่ใช้ได้",
    'region_switch_connected':
        'การเลือกจะเชื่อมต่อใหม่ทันที สำหรับประเทศ การค้นหาทางออกใช้เวลาสูงสุด 2 นาที และระหว่างนั้นข้อมูล WARP จะหยุดชั่วคราว หากไม่มีเซิร์ฟเวอร์ที่ออกไปยังประเทศนั้น การเชื่อมต่อจะหยุด',
    'region_switch_idle': "บันทึกตัวเลือกทันทีและใช้เมื่อคุณเชื่อมต่อ",
    'region_more': "ตัวเลือกเพิ่มเติม",
    'region_locked':
        "โปรดรอให้การเปลี่ยนการเชื่อมต่อเสร็จสิ้น หรือยกเลิกการเชื่อมต่อก่อน",
    'region_searching': 'กำลังค้นหาทางออกใน {country}',
    'region_attempt': "เซิร์ฟเวอร์ {n}/{max}",
    'region_remaining': "เหลือ {time}",
    'region_badge_manual': "ด้วยตนเอง",
    'region_clear_retry': 'ใช้ทางออกเริ่มต้นแล้วเชื่อมต่อใหม่',
    'region_privacy':
        "เมื่อเลือกประเทศ แอปอาจติดต่อ Proton VPN และเซิร์ฟเวอร์อาสาสมัครของ VPN Gate พร้อมกัน แม้สุดท้ายจะใช้แหล่งอื่น",
    'region_direct_warp': "เชื่อมต่อ Cloudflare WARP โดยตรง",
    'region_explain_title':
        'เชื่อมต่อ Cloudflare WARP โดยตรง พร้อมทางออกในประเทศที่เลือก',
    'region_explain_summary':
        "เซิร์ฟเวอร์ชั่วคราวช่วยแค่ตั้งค่าการเชื่อมต่อแล้วตัดการเชื่อมต่อ และไม่เคยรับส่งข้อมูลของคุณ",
    'region_explain_more': "วิธีการทำงาน",
    'region_step_setup':
        'เซิร์ฟเวอร์ชั่วคราว (IPv6 ในตัว, Proton VPN หรือ VPN Gate) เปิดการเชื่อมต่อ WARP เพื่อให้ Cloudflare กำหนดทางออกในประเทศนั้น',
    'region_step_migrate':
        "จากนั้นการเชื่อมต่อ WARP เดิมจะย้ายกลับมายังเครือข่ายของคุณและเชื่อมต่อกับปลายทางทางการของ Cloudflare โดยตรง",
    'region_step_release':
        'เซิร์ฟเวอร์ชั่วคราวจะถูกตัด และ WARP เริ่มส่งข้อมูลของคุณ จากนั้น Usque จะตรวจสอบประเทศทางออก และเชื่อมต่อใหม่ผ่านเซิร์ฟเวอร์อื่นหากไม่ตรง',
    'region_vs_chain': "เมื่อเทียบกับพร็อกซีแบบลูกโซ่",
    'region_vs_speed':
        "เร็วกว่าและหน่วงน้อยกว่า: ไม่มีเซิร์ฟเวอร์บุคคลที่สามส่งต่อข้อมูลของคุณ",
    'region_vs_privacy':
        "เป็นส่วนตัวกว่า: เข้าถึงเซิร์ฟเวอร์ชั่วคราวผ่าน WARP เป็นค่าเริ่มต้น จึงไม่เห็น IP จริงและข้อมูลภายหลังของคุณ",
    'region_vs_security':
        "ปลอดภัยกว่า: ข้อมูลของคุณออกทาง Cloudflare WARP ไม่ใช่เซิร์ฟเวอร์บุคคลที่สาม",
    'region_servers_count': "เซิร์ฟเวอร์ชั่วคราว: {n}",
    'region_ipv6': "IPv6 ในตัว",
    'region_entry_hint': 'ยังคงใช้ WARP และเปลี่ยนเฉพาะประเทศทางออก',
    'region_mode_off': "ค่าเริ่มต้น",
    'region_mode_smart': "ประเทศ",
    'region_mode_manual': "เซิร์ฟเวอร์",
    'region_mode_smart_hint':
        'เซิร์ฟเวอร์ชั่วคราวจะเปิด WARP ในประเทศที่เลือก แล้ว WARP จะเชื่อมต่อโดยตรง หากทางออกอยู่ในประเทศอื่น Usque จะลองเซิร์ฟเวอร์ถัดไป และหยุดเมื่อไม่เหลือเซิร์ฟเวอร์ กฎการกำหนดเส้นทางเดิมยังมีผล',
    'region_mode_manual_hint':
        'ขั้นสูง: ใช้เซิร์ฟเวอร์ชั่วคราวเครื่องเดียวเปิด WARP เสมอโดยไม่เลือกประเทศ แสดงเฉพาะตำแหน่งเซิร์ฟเวอร์ขณะเชื่อมต่อ ทางออก WARP สุดท้ายอาจอยู่ที่อื่น',
    'region_h2_warp': 'Cloudflare WARP ผ่าน HTTP/2',
    'region_network_section': 'เครือข่ายที่มีข้อจำกัดและการปรับแต่ง',
    'region_network_hint':
        'ปรับการสลับพาหะสำรอง การเร่งเส้นทางขอบใกล้เคียง และการอุ่นเครื่องก่อนย้ายสำหรับเครือข่ายที่มีข้อจำกัด',
    'region_carrier_title': 'พาหะการเชื่อมต่อ',
    'region_carrier_direct': 'UDP โดยตรง',
    'region_carrier_auto_h2': 'สลับไป HTTP/2 อัตโนมัติ',
    'region_carrier_h2_relay': 'รีเลย์ HTTP/2',
    'region_carrier_direct_hint':
        'ย้าย WARP ไปใช้ UDP โดยตรงหลังเชื่อมต่อ ทันเนิลเริ่มต้นยังคงสลับไป HTTP/2 ได้เมื่อจำเป็น',
    'region_carrier_auto_h2_hint':
        'ใช้ UDP โดยตรงเป็นหลัก และสลับไปยังเส้นทาง WARP ผ่าน HTTP/2 โดยอัตโนมัติเมื่อ UDP โดยตรงล้มเหลว',
    'region_carrier_h2_relay_hint':
        'ไม่ส่ง UDP โดยตรงเลย นำส่งเซสชันภูมิภาคผ่านชั้นฐาน WARP HTTP/2 (ความหน่วงสูงขึ้นเล็กน้อย MTU 1280 B)',
    'region_near_edge_pin': 'เร่งความเร็วผ่านโหนดขอบใกล้เคียง',
    'region_near_edge_pin_hint':
        'ตรึงการแฮนด์เช็ก UDP โดยตรงไว้ที่ขอบ Cloudflare ใกล้ที่สุดโดยยังคงประเทศทางออกที่เลือก และย้อนกลับอัตโนมัติหากไม่รองรับ',
    'region_near_edge_h2_note': 'จัดการอัตโนมัติโดยจุดยึดรีเลย์ HTTP/2',
    'region_grease_probes': 'แพ็กเก็ตตรวจ GREASE ก่อนย้าย',
    'region_grease_probes_hint':
        'ส่งโพรบเจรจารุ่น QUIC GREASE บนซ็อกเก็ต UDP โดยตรงก่อนสลับเส้นทาง (0–16)',
    'region_cover_title': 'ไฟล์แพ็กเก็ตอำพรางก่อนย้าย',
    'region_cover_none': 'ยังไม่ได้นำเข้า',
    'region_cover_import': 'นำเข้า .hex / .bin',
    'region_cover_remove': 'ลบออก',
    'region_cover_summary': '{packets} แพ็กเก็ต · {ms} ms',
    'region_cover_error':
        'ไม่สามารถนำเข้าไฟล์นี้ได้ โปรดตรวจสอบว่าเป็นไฟล์ .hex หรือ .bin ที่ถูกต้อง ไม่เกิน 64 KiB และ 5 วินาที',
    'region_h2_notice':
        'ทราฟฟิกจะถูกส่งผ่านชั้นฐาน WARP HTTP/2 แทนการใช้ UDP โดยตรง',
  },
  'uk': {
    'region_strict': "Дозволяти трафік WARP лише після перевірки країни",
    'region_preflight_failed':
        "Єдиний сервер не пройшов перевірку. Скасуйте, щоб зберегти з’єднання, або продовжте для спроби перемикання.",
    'region_single': "Лише 1 сервер",
    'region_quic_silent': "Немає відповіді QUIC через цей сервер.",
    'region_migration': "Перехід на пряме з’єднання WARP",
    'region_dns_failed': "Помилка пошуку DNS",
    'firefox_path':
        "Fastly може бачити вашу IP-адресу й сервер WARP, навіть якщо вибрано інше джерело. Трафік застосунків не проходить через Fastly.",
    'firefox_smart':
        "Smart перевіряє до 5 доступних серверів за 120 секунд і використовує перший, який підключився.",
    'firefox_signin': "Увійти до Mozilla",
    'firefox_browser':
        "Завершіть вхід до облікового запису Mozilla у браузері.",
    'firefox_aup': "Правила прийнятного використання",
    'firefox_risk':
        "Mozilla не надавала usque-app дозволу на використання своїх сервісів. Ви користуєтеся сервісами Mozilla через usque-app на власний ризик. Можливі обмеження облікового запису, витрати квоти й перебої в роботі сервісу.",
    'firefox_rate': "Mozilla обмежує частоту запитів. Спробуйте пізніше.",
    'firefox_terms': "Умови",
    'firefox_privacy': "Приватність",
    'firefox_quota': "Залишок квоти · {n}",
    'firefox_accept': "Погодитися й увійти",
    'firefox_remove': "Вилучити джерело",
    'firefox_pool':
        "Під час входу перевіряються доступ і квота, а сервери додаються до списку країн WARP. Упродовж сеансу Smart може автоматично використовувати їх для підключення й перепідключення. Fastly бачить вашу IP-адресу і сервер WARP. Трафік застосунків і далі йде через WARP.",
    'region_recovery_wait': "Правила DIRECT діють · Повтор через {n} с",
    'region_recovery_refresh': "Оновлення списку серверів",
    'region_title': "Регіон виходу WARP",
    'region_intro':
        "Тимчасові сервери від’єднуються після встановлення з’єднання WARP. Правила маршрутизації залишаються чинними.",
    'region_transport':
        "Тимчасово використовується одне з’єднання HTTP/3 CONNECT-IP. Збережені налаштування не змінюються.",
    'region_dns': "Визначати через WARP",
    'region_choose': "Виберіть країну або регіон",
    'region_helper': "Тимчасовий сервер",
    'region_manual': "Вибрати сервер",
    'region_automatic':
        "Паралельно пробує доступні вбудовані IPv6, сервери Proton VPN і VPN Gate та використовує перше готове підключення. До 5 серверів за 120 секунд.",
    'region_direct': "Підключатися до сервера напряму",
    'region_direct_warning':
        "Сервер бачитиме вашу мережеву адресу. Вимкніть для використання MASQUE.",
    'region_socks':
        "Для SOCKS5 потрібен UDP. Для локального проксі вкажіть localhost. Паролі SOCKS5 передаються без шифрування.",
    'region_changed': "Налаштування змінилися. Відкрийте сторінку знову.",
    'region_no_nodes': "Зараз у цьому регіоні немає доступних серверів.",
    'region_failed': "Не вдалося підключитися через вибраний сервер.",
    'region_wrong_country':
        "Жоден сервер не дав вихід WARP у вибраній країні. З’єднання припинено.",
    'region_sources': "Джерела серверів",
    'region_setup':
        "Налаштуйте Proton VPN або завантажте список серверів VPN Gate. Якщо спочатку підключитися до WARP, реєстрація й завантаження можуть пройти легше.",
    'region_get_gate': "Завантажити список серверів",
    'region_unknown': "Регіон невідомий",
    'region_observed': "Регіон сервера під час підключення",
    'region_mode': "Вихід",
    'region_default_hint':
        "WARP призначає вихід за розташуванням вашої мережі. Тимчасові сервери не використовуються.",
    'region_home_default': "Типовий вихід",
    'region_current': "Поточний вихід",
    'region_via': "Підключено через {source}",
    'region_recent': "Нещодавні",
    'region_all': "Усі країни та регіони",
    'region_none_now': "Зараз немає доступних серверів",
    'region_switch_connected':
        'Після вибору одразу виконується перепідключення. Для країни пошук виходу триває до 2 хвилин, трафік WARP на цей час призупиняється. Якщо жоден сервер не виводить у цю країну, підключення зупиняється.',
    'region_switch_idle':
        "Вибір зберігається одразу й використовується під час підключення.",
    'region_more': "Інші параметри",
    'region_locked':
        "Дочекайтеся завершення зміни підключення або спочатку відключіться.",
    'region_searching': "Пошук виходу: {country}",
    'region_attempt': "Сервер {n} з {max}",
    'region_remaining': "Залишилося {time}",
    'region_badge_manual': "Вручну",
    'region_clear_retry': "Типовий вихід і повторне підключення",
    'region_privacy':
        "Під час вибору країни застосунок може одночасно звертатися до Proton VPN і волонтерських серверів VPN Gate, навіть якщо зрештою використано інше джерело.",
    'region_direct_warp': "Напряму до Cloudflare WARP",
    'region_explain_title':
        "Напряму до Cloudflare WARP, з виходом у вибраній країні",
    'region_explain_summary':
        "Тимчасові сервери лише допомагають встановити підключення, а потім відключаються. Вони ніколи не передають ваш трафік.",
    'region_explain_more': "Як це працює",
    'region_step_setup':
        "Тимчасовий сервер (вбудований IPv6, Proton VPN або VPN Gate) відкриває підключення WARP, щоб Cloudflare призначив вихід у цій країні.",
    'region_step_migrate':
        'Потім те саме підключення WARP повертається у вашу мережу й працює напряму з офіційною кінцевою точкою Cloudflare.',
    'region_step_release':
        "Тимчасовий сервер відключається, і трафік іде через WARP. Після цього Usque перевіряє країну виходу й, якщо вона інша, перепідключається через наступний сервер.",
    'region_vs_chain': "Порівняно з ланцюговим проксі",
    'region_vs_speed':
        "Швидше й з меншою затримкою: жоден сторонній сервер не пересилає ваш трафік.",
    'region_vs_privacy':
        "Приватніше: до тимчасових серверів типово підключаються через WARP, тому вони не бачать ваш справжній IP і подальший трафік.",
    'region_vs_security':
        "Безпечніше: трафік виходить через Cloudflare WARP, а не через сторонній сервер.",
    'region_servers_count': "Тимчасових серверів: {n}",
    'region_ipv6': "Вбудований IPv6",
    'region_entry_hint': "Залишається у WARP і змінює лише країну виходу",
    'region_mode_off': "Типово",
    'region_mode_smart': "Країна",
    'region_mode_manual': "Сервер",
    'region_mode_smart_hint':
        "Тимчасові сервери відкривають WARP у вибраній країні, потім WARP підключається напряму. Якщо вихід в іншій країні, Usque пробує наступний сервер і зупиняється, коли серверів не лишилося. Чинні правила маршрутизації зберігаються.",
    'region_mode_manual_hint':
        "Розширено: завжди використовує один тимчасовий сервер для відкриття WARP, без вибору країни. Показується лише розташування сервера під час підключення; остаточний вихід WARP може бути деінде.",
    'region_h2_warp': "Cloudflare WARP через HTTP/2",
    'region_network_section': "Обмежені мережі та оптимізація",
    'region_network_hint':
        "Налаштуйте резервний транспорт, прив’язку до найближчого вузла та прогрів перед перемиканням для обмежених мереж.",
    'region_carrier_title': "Транспорт з’єднання",
    'region_carrier_direct': "Прямий UDP",
    'region_carrier_auto_h2': "Автоперехід на HTTP/2",
    'region_carrier_h2_relay': "Ретрансляція HTTP/2",
    'region_carrier_direct_hint':
        "Після встановлення переводить WARP на прямий UDP. Допоміжний тунель за потреби все одно переходить на HTTP/2.",
    'region_carrier_auto_h2_hint':
        "Надає перевагу прямому UDP і автоматично переходить на WARP через HTTP/2 у разі збою прямого UDP.",
    'region_carrier_h2_relay_hint':
        "Ніколи не надсилає прямий UDP. Переносить регіональну сесію WARP поверх HTTP/2 (трохи вища затримка, MTU 1280 Б).",
    'region_near_edge_pin': "Прискорення через найближчий вузол",
    'region_near_edge_pin_hint':
        "Прив’язує рукостискання прямого UDP до найближчого вузла Cloudflare зі збереженням обраної країни виходу. Автоматично відкочується за потреби.",
    'region_near_edge_h2_note':
        "Автоматично керується якорем ретрансляції HTTP/2.",
    'region_grease_probes': "GREASE-зонди перед міграцією",
    'region_grease_probes_hint':
        "Надсилає зонди узгодження версії QUIC GREASE через прямий UDP-сокет перед перемиканням (0–16).",
    'region_cover_title': "Файл маскувальних пакетів",
    'region_cover_none': "Не імпортовано",
    'region_cover_import': "Імпортувати .hex / .bin",
    'region_cover_remove': "Видалити",
    'region_cover_summary': "{packets} пак. · {ms} мс",
    'region_cover_error':
        "Не вдалося імпортувати файл. Перевірте, що це коректний .hex або .bin до 64 КіБ і 5 секунд.",
    'region_h2_notice':
        "Трафік передаватиметься поверх HTTP/2 WARP замість прямого UDP.",
  },
  'vi': {
    'region_strict': "Xác minh quốc gia trước khi cho phép lưu lượng WARP",
    'region_preflight_failed':
        "Máy chủ duy nhất không vượt qua kiểm tra. Hủy để giữ kết nối hiện tại hoặc tiếp tục để thử chuyển.",
    'region_single': "Chỉ có 1 máy chủ",
    'region_quic_silent': "Không nhận được phản hồi QUIC qua máy chủ này.",
    'region_migration': "Đang chuyển sang WARP trực tiếp",
    'region_dns_failed': "Tra cứu DNS thất bại",
    'firefox_path':
        "Fastly có thể thấy IP và máy chủ WARP dù nguồn khác được chọn. Lưu lượng ứng dụng không đi qua Fastly.",
    'firefox_smart':
        "Smart thử tối đa 5 máy chủ khả dụng trong 120 giây và dùng máy chủ kết nối thành công đầu tiên.",
    'firefox_signin': "Đăng nhập Mozilla",
    'firefox_browser':
        "Hoàn tất đăng nhập tài khoản Mozilla trong trình duyệt.",
    'firefox_aup': "Chính sách sử dụng được chấp nhận",
    'firefox_risk':
        "Mozilla chưa cho phép usque-app sử dụng dịch vụ của mình. Nếu dùng dịch vụ Mozilla qua usque-app, bạn tự chịu rủi ro về việc tài khoản bị hạn chế, tiêu hao hạn mức và gián đoạn dịch vụ.",
    'firefox_rate': "Mozilla đang giới hạn số yêu cầu. Hãy thử lại sau.",
    'firefox_terms': "Điều khoản",
    'firefox_privacy': "Quyền riêng tư",
    'firefox_quota': "Hạn mức còn lại · {n}",
    'firefox_accept': "Đồng ý và đăng nhập",
    'firefox_remove': "Xóa nguồn",
    'firefox_pool':
        "Khi đăng nhập, quyền truy cập và hạn mức được kiểm tra và máy chủ được thêm vào danh sách quốc gia của WARP. Trong phiên, Smart có thể tự động dùng chúng khi kết nối hoặc kết nối lại. Fastly thấy IP của bạn và máy chủ WARP. Lưu lượng ứng dụng vẫn qua WARP.",
    'region_recovery_wait': "Áp dụng quy tắc DIRECT · Thử lại sau {n} giây",
    'region_recovery_refresh': "Đang làm mới danh sách máy chủ",
    'region_title': 'Khu vực lối ra WARP',
    'region_intro':
        "Máy chủ tạm thời sẽ ngắt kết nối sau khi thiết lập WARP. Các quy tắc định tuyến hiện có vẫn có hiệu lực.",
    'region_transport':
        "Tạm dùng một kết nối HTTP/3 CONNECT-IP. Cài đặt đã lưu được giữ nguyên.",
    'region_dns': "Phân giải qua WARP",
    'region_choose': "Chọn quốc gia hoặc khu vực",
    'region_helper': "Máy chủ tạm thời",
    'region_manual': "Chọn máy chủ",
    'region_automatic':
        "Thử song song các máy chủ IPv6 tích hợp, Proton VPN và VPN Gate hiện có, rồi dùng kết nối đầu tiên sẵn sàng. Tối đa 5 máy chủ trong 120 giây.",
    'region_direct': "Kết nối trực tiếp tới máy chủ này",
    'region_direct_warning':
        "Máy chủ sẽ thấy địa chỉ mạng của bạn. Tắt để dùng MASQUE.",
    'region_socks':
        "SOCKS5 cần hỗ trợ UDP. Dùng localhost cho proxy cục bộ. Mật khẩu SOCKS5 được gửi không mã hóa.",
    'region_changed': "Cài đặt đã thay đổi. Hãy mở lại trang này.",
    'region_no_nodes': "Hiện không có máy chủ nào ở khu vực này.",
    'region_failed': "Không thể kết nối qua máy chủ đã chọn.",
    'region_wrong_country':
        'Không có máy chủ nào dẫn tới lối ra WARP ở quốc gia đã chọn. Đã dừng kết nối.',
    'region_sources': "Nguồn máy chủ",
    'region_setup':
        "Thiết lập Proton VPN hoặc tải danh sách máy chủ VPN Gate để tiếp tục. Kết nối WARP trước có thể giúp đăng ký và tải xuống dễ hơn.",
    'region_get_gate': "Tải danh sách máy chủ",
    'region_unknown': "Chưa rõ khu vực",
    'region_observed': "Khu vực máy chủ khi kết nối",
    'region_mode': 'Lối ra',
    'region_default_hint':
        'WARP cấp lối ra theo vị trí mạng của bạn. Không dùng máy chủ tạm thời.',
    'region_home_default': 'Lối ra mặc định',
    'region_current': 'Lối ra hiện tại',
    'region_via': "Đã kết nối qua {source}",
    'region_recent': "Gần đây",
    'region_all': "Tất cả quốc gia và khu vực",
    'region_none_now': "Hiện không có máy chủ khả dụng",
    'region_switch_connected':
        'Chọn sẽ kết nối lại ngay. Với một quốc gia, việc tìm lối ra mất tới 2 phút và tạm dừng lưu lượng WARP. Nếu không có máy chủ nào dẫn tới quốc gia đó, kết nối sẽ dừng.',
    'region_switch_idle': "Lựa chọn được lưu ngay và dùng khi bạn kết nối.",
    'region_more': "Tùy chọn khác",
    'region_locked':
        "Hãy chờ thay đổi kết nối hoàn tất hoặc ngắt kết nối trước.",
    'region_searching': 'Đang tìm lối ra tại {country}',
    'region_attempt': "Máy chủ {n}/{max}",
    'region_remaining': "Còn {time}",
    'region_badge_manual': "Thủ công",
    'region_clear_retry': 'Dùng lối ra mặc định và kết nối lại',
    'region_privacy':
        "Khi chọn quốc gia, ứng dụng có thể liên hệ đồng thời Proton VPN và các máy chủ tình nguyện của VPN Gate, kể cả khi cuối cùng dùng nguồn khác.",
    'region_direct_warp': "Kết nối thẳng tới Cloudflare WARP",
    'region_explain_title':
        'Kết nối thẳng tới Cloudflare WARP, lối ra ở quốc gia bạn chọn',
    'region_explain_summary':
        "Máy chủ tạm thời chỉ giúp thiết lập kết nối rồi ngắt. Chúng không bao giờ chuyển lưu lượng của bạn.",
    'region_explain_more': "Cách hoạt động",
    'region_step_setup':
        'Một máy chủ tạm thời (IPv6 tích hợp, Proton VPN hoặc VPN Gate) mở kết nối WARP để Cloudflare cấp lối ra ở quốc gia đó.',
    'region_step_migrate':
        "Sau đó chính kết nối WARP này chuyển về mạng của bạn và giao tiếp trực tiếp với điểm cuối chính thức của Cloudflare.",
    'region_step_release':
        'Máy chủ tạm thời bị ngắt và WARP bắt đầu truyền lưu lượng của bạn. Sau đó Usque kiểm tra quốc gia lối ra và kết nối lại qua máy chủ khác nếu không khớp.',
    'region_vs_chain': "So với proxy chuỗi",
    'region_vs_speed':
        "Nhanh hơn, độ trễ thấp hơn: không có máy chủ bên thứ ba chuyển tiếp lưu lượng của bạn.",
    'region_vs_privacy':
        "Riêng tư hơn: máy chủ tạm thời mặc định được truy cập qua WARP nên không thấy IP thật và lưu lượng sau đó của bạn.",
    'region_vs_security':
        "An toàn hơn: lưu lượng của bạn đi ra qua Cloudflare WARP, không qua máy chủ bên thứ ba.",
    'region_servers_count': "Máy chủ tạm thời: {n}",
    'region_ipv6': "IPv6 tích hợp",
    'region_entry_hint': 'Vẫn dùng WARP và chỉ đổi quốc gia lối ra',
    'region_mode_off': "Mặc định",
    'region_mode_smart': "Quốc gia",
    'region_mode_manual': "Máy chủ",
    'region_mode_smart_hint':
        'Máy chủ tạm thời mở WARP ở quốc gia đã chọn, rồi WARP kết nối trực tiếp. Nếu lối ra ở quốc gia khác, Usque thử máy chủ tiếp theo và dừng khi không còn máy chủ nào. Các quy tắc định tuyến hiện có vẫn áp dụng.',
    'region_mode_manual_hint':
        'Nâng cao: luôn dùng một máy chủ tạm thời để mở WARP, không chọn quốc gia. Chỉ hiển thị vị trí máy chủ khi kết nối; lối ra WARP cuối cùng có thể ở nơi khác.',
    'region_h2_warp': 'Cloudflare WARP qua HTTP/2',
    'region_network_section': 'Mạng hạn chế & tối ưu kết nối',
    'region_network_hint':
        'Tùy chỉnh cơ chế dự phòng truyền tải, định tuyến biên gần nhất và khởi động trước khi chuyển cho mạng bị hạn chế.',
    'region_carrier_title': 'Kênh truyền tải kết nối',
    'region_carrier_direct': 'UDP trực tiếp',
    'region_carrier_auto_h2': 'Tự động dự phòng HTTP/2',
    'region_carrier_h2_relay': 'Chuyển tiếp HTTP/2',
    'region_carrier_direct_hint':
        'Chuyển WARP sang UDP trực tiếp sau khi thiết lập. Đường hầm thiết lập vẫn tự chuyển sang HTTP/2 nếu cần.',
    'region_carrier_auto_h2_hint':
        'Ưu tiên UDP trực tiếp và tự động chuyển sang WARP qua HTTP/2 khi UDP trực tiếp thất bại.',
    'region_carrier_h2_relay_hint':
        'Không bao giờ gửi UDP trực tiếp. Chuyển phiên WARP khu vực qua lớp nền WARP HTTP/2 (độ trễ cao hơn chút, MTU 1280 B).',
    'region_near_edge_pin': 'Tăng tốc định tuyến biên gần',
    'region_near_edge_pin_hint':
        'Neo bắt tay UDP trực tiếp vào điểm biên Cloudflare gần nhất trong khi giữ nguyên quốc gia lối ra. Tự hoàn nguyên nếu không hỗ trợ.',
    'region_near_edge_h2_note':
        'Được quản lý tự động bởi điểm neo chuyển tiếp HTTP/2.',
    'region_grease_probes': 'Gói thăm dò GREASE trước khi chuyển',
    'region_grease_probes_hint':
        'Gửi gói thăm dò thương lượng phiên bản QUIC GREASE trên socket UDP trực tiếp trước khi chuyển (0–16).',
    'region_cover_title': 'Tệp gói ngụy trang trước khi chuyển',
    'region_cover_none': 'Chưa nhập tệp',
    'region_cover_import': 'Nhập .hex / .bin',
    'region_cover_remove': 'Xóa',
    'region_cover_summary': '{packets} gói · {ms} ms',
    'region_cover_error':
        'Không thể nhập tệp này. Hãy kiểm tra tệp .hex hoặc .bin hợp lệ trong giới hạn 64 KiB và 5 giây.',
    'region_h2_notice':
        'Lưu lượng sẽ đi qua lớp nền WARP HTTP/2 thay vì UDP trực tiếp.',
  },
};
