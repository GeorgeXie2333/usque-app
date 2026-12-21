// Region copy uses the same locale identifiers as the country picker.
const kExitRegionCatalogs = <String, Map<String, String>>{
  'en': {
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
        "Tries available built-in IPv6, Proton VPN and VPN Gate servers in parallel and keeps the first connection verified in the chosen country. Up to 5 servers in 120 seconds.",
    'region_direct': "Connect directly to this server",
    'region_direct_warning':
        "The server can see your network address. Leave this off to connect through MASQUE.",
    'region_socks':
        "SOCKS5 requires UDP. Use localhost for a local proxy. SOCKS5 passwords are sent without encryption.",
    'region_changed': "Settings changed. Reopen this page and try again.",
    'region_disable':
        "Turn off the WARP region requirement to use the chain proxy?",
    'region_no_nodes': "No servers are currently available for this region.",
    'region_failed': "Could not connect through the selected server.",
    'region_unverified':
        "The requested WARP region could not be verified. The connection stopped.",
    'region_manual_hint':
        "Only the server’s location at setup is shown. The final WARP exit may be elsewhere.",
    'region_sources': "Server sources",
    'region_setup':
        "Set up Proton VPN or download the VPN Gate list to continue. Connecting to WARP first can help with registration and downloads.",
    'region_get_gate': "Download server list",
    'region_unknown': "Region unknown",
    'region_observed': "Server region at setup",
    'region_mode': "Exit",
    'region_default': "Default (no region)",
    'region_default_hint':
        "WARP assigns an exit based on your network location. No temporary servers are used.",
    'region_home_default': "Default exit",
    'region_current': "Current exit",
    'region_via': "Connected through {source}",
    'region_recent': "Recent",
    'region_all': "All countries and regions",
    'region_none_now': "No servers available right now",
    'region_switch_connected':
        "Choosing reconnects right away. For a country, finding and verifying the exit takes up to 2 minutes and pauses WARP traffic. If it cannot be verified, the connection stops.",
    'region_switch_idle': "Your choice is saved now and used when you connect.",
    'region_switch_chain':
        "Choosing a region turns off the chain proxy. Its settings are kept.",
    'region_more': "More options",
    'region_more_hint': "Choose a specific server or manage server sources",
    'region_locked':
        "Wait for the connection change to finish, or disconnect first.",
    'region_next': "Next connection",
    'region_searching': "Finding an exit in {country}",
    'region_attempt': "Server {n} of {max}",
    'region_remaining': "{time} left",
    'region_verified': "Verified",
    'region_badge_manual': "Manual",
    'region_badge_chain': "Chain",
    'region_geoip': "IP databases may list {country}. Some sites use that.",
    'region_change': "Choose another region",
    'region_clear_retry': "Use default exit and reconnect",
    'region_privacy':
        "Choosing a country may contact Proton VPN and volunteer VPN Gate servers at the same time, even when another source is used.",
    'region_chain_hint': "Turning this on turns off WARP exit region",
    'region_explain_title':
        "Direct to Cloudflare WARP, exiting in the country you choose",
    'region_explain_summary':
        "Temporary servers only help set up the connection, then disconnect. They never carry your traffic.",
    'region_explain_more': "How it works",
    'region_step_setup':
        "A temporary server (built-in IPv6, Proton VPN or VPN Gate) opens the WARP connection, so Cloudflare assigns an exit in that country.",
    'region_step_migrate':
        "After the exit country is verified, the same WARP connection moves back to your network and talks to Cloudflare's official endpoint directly.",
    'region_step_release':
        "The temporary server is then disconnected. From then on, your traffic only goes through WARP.",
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
        "Temporary servers open WARP in the chosen country. Once the exit is verified, WARP connects directly. If it cannot be verified, the connection stops. Existing routing rules still apply.",
    'region_mode_manual_hint':
        "Advanced: always use one temporary server to open WARP, without choosing a country. Only the server's location at setup is shown; the final WARP exit may be elsewhere.",
  },
  'zh_CN': {
    'region_title': "WARP 出口地区",
    'region_intro': "辅助节点只在建立 WARP 连接时使用，连接迁移后即断开。原有分流规则继续生效。",
    'region_transport': "地区模式临时使用一条 HTTP/3 CONNECT-IP 连接，保留原设置。",
    'region_dns': "通过 WARP 解析",
    'region_choose': "选择国家或地区",
    'region_helper': "辅助节点",
    'region_manual': "手动指定",
    'region_automatic':
        "同时尝试可用的内置 IPv6、Proton VPN 和 VPN Gate 辅助节点，保留最先通过地区核验的连接。每轮最多 5 个节点，最长 120 秒。",
    'region_direct': "直连此节点",
    'region_direct_warning': "直连时节点能看到本机网络地址。关闭此项可通过 MASQUE 连接。",
    'region_socks': "SOCKS5 需要支持 UDP。本机代理可填写 localhost。SOCKS5 密码以明文发送。",
    'region_changed': "设置已变化，请重新打开此页再试。",
    'region_disable': "关闭 WARP 地区限制并切换到链式代理？",
    'region_no_nodes': "该地区当前没有可用的辅助节点。",
    'region_failed': "无法通过指定的辅助节点连接。",
    'region_unverified': "未能确认 WARP 出口位于目标地区，已停止连接。",
    'region_manual_hint': "只显示建连时辅助节点的实测地区。最终 WARP 出口可能位于其他地区。",
    'region_sources': "辅助节点来源",
    'region_setup':
        "请先设置 Proton VPN 或下载 VPN Gate 服务器列表，完成任一项即可继续。建议先连接普通 WARP，方便注册和下载。",
    'region_get_gate': "下载服务器列表",
    'region_unknown': "地区未知",
    'region_observed': "辅助节点地区（建连时）",
    'region_mode': "出口",
    'region_default': "默认（不指定地区）",
    'region_default_hint': "WARP 按你的网络位置分配出口，不使用辅助节点。",
    'region_home_default': "默认出口",
    'region_current': "当前出口",
    'region_via': "经 {source} 建立",
    'region_recent': "最近使用",
    'region_all': "全部国家和地区",
    'region_none_now': "暂无可用节点",
    'region_switch_connected':
        "选择后会立即重新连接。指定国家时，寻找并核验出口最长约 2 分钟，期间暂停 WARP 流量；无法核验时断开连接。",
    'region_switch_idle': "选择后立即保存，连接时使用。",
    'region_switch_chain': "选择地区会关闭链式代理，其设置会保留。",
    'region_more': "更多选项",
    'region_more_hint': "手动指定辅助节点或管理辅助节点来源",
    'region_locked': "请等待当前连接变化完成，或先断开连接。",
    'region_next': "下次连接",
    'region_searching': "正在寻找{country}出口",
    'region_attempt': "第 {n}/{max} 个节点",
    'region_remaining': "剩余 {time}",
    'region_verified': "已核验",
    'region_badge_manual': "手动",
    'region_badge_chain': "链式",
    'region_geoip': "IP 库可能显示为{country}，部分网站会按此识别。",
    'region_change': "换个地区",
    'region_clear_retry': "改用默认出口并重连",
    'region_privacy': "按国家选择时，可能同时联系 Proton VPN 和 VPN Gate 志愿者节点，即使最终使用的是其他来源。",
    'region_chain_hint': "开启后将关闭 WARP 出口地区",
    'region_explain_title': "直连 Cloudflare WARP，出口位于所选国家",
    'region_explain_summary': "辅助节点只帮忙建立连接，随后断开，不转发你的流量。",
    'region_explain_more': "工作原理",
    'region_step_setup':
        "先借助辅助节点（内置 IPv6、Proton VPN 或 VPN Gate）建立 WARP 连接，使 Cloudflare 分配该国家的出口。",
    'region_step_migrate': "核验出口国家后，同一条 WARP 连接迁回你的网络，直连 Cloudflare 官方端点。",
    'region_step_release': "辅助节点随即断开，此后流量只经过 WARP。",
    'region_vs_chain': "与链式代理相比",
    'region_vs_speed': "更快、延迟更低：没有第三方节点转发你的流量。",
    'region_vs_privacy': "更私密：辅助节点默认经 WARP 访问，看不到你的真实 IP，也接触不到之后的流量。",
    'region_vs_security': "更安全：流量从 Cloudflare WARP 出口离开，而不是第三方节点。",
    'region_servers_count': "辅助节点 {n} 个",
    'region_ipv6': "内置 IPv6",
    'region_entry_hint': "仍走 WARP，只更换出口国家",
    'region_mode_off': "默认",
    'region_mode_smart': "按国家",
    'region_mode_manual': "指定节点",
    'region_mode_smart_hint':
        "借助辅助节点在所选国家建立 WARP 连接，核验出口后直连。无法核验时停止连接，现有分流规则继续生效。",
    'region_mode_manual_hint':
        "高级：固定用一个辅助节点建立 WARP 连接，不指定国家。只显示建连时节点的实测地区，最终出口可能在别处。",
  },
  'zh_TW': {
    'region_title': "WARP 出口地區",
    'region_intro': "輔助節點只在建立 WARP 連線時使用，連線遷移後即中斷。原有分流規則繼續生效。",
    'region_transport': "地區模式暫時使用一條 HTTP/3 CONNECT-IP 連線，保留原設定。",
    'region_dns': "透過 WARP 解析",
    'region_choose': "選擇國家或地區",
    'region_helper': "輔助節點",
    'region_manual': "手動指定",
    'region_automatic':
        "同時嘗試可用的內建 IPv6、Proton VPN 和 VPN Gate 輔助節點，保留最先通過地區驗證的連線。每輪最多 5 個節點，最長 120 秒。",
    'region_direct': "直接連線至此節點",
    'region_direct_warning': "直接連線時，節點能看到您的網路位址。關閉此選項可透過 MASQUE 連線。",
    'region_socks': "SOCKS5 需支援 UDP。本機代理可填寫 localhost。SOCKS5 密碼以明文傳送。",
    'region_changed': "設定已變更，請重新開啟此頁再試。",
    'region_disable': "關閉 WARP 地區限制並切換到鏈式代理？",
    'region_no_nodes': "此地區目前沒有可用的輔助節點。",
    'region_failed': "無法透過指定的輔助節點連線。",
    'region_unverified': "未能確認 WARP 出口位於目標地區，已停止連線。",
    'region_manual_hint': "只顯示建立連線時輔助節點的實測地區。最終 WARP 出口可能位於其他地區。",
    'region_sources': "輔助節點來源",
    'region_setup':
        "請先設定 Proton VPN 或下載 VPN Gate 伺服器清單，完成其中一項即可繼續。建議先連線至一般 WARP，方便註冊和下載。",
    'region_get_gate': "下載伺服器清單",
    'region_unknown': "地區不明",
    'region_observed': "輔助節點地區（連線時）",
    'region_mode': "出口",
    'region_default': "預設（不指定地區）",
    'region_default_hint': "WARP 依你的網路位置分配出口，不使用輔助節點。",
    'region_home_default': "預設出口",
    'region_current': "目前出口",
    'region_via': "經 {source} 建立",
    'region_recent': "最近使用",
    'region_all': "所有國家和地區",
    'region_none_now': "目前沒有可用節點",
    'region_switch_connected':
        "選擇後會立即重新連線。指定國家時，尋找並驗證出口最長約 2 分鐘，期間暫停 WARP 流量；無法驗證時中斷連線。",
    'region_switch_idle': "選擇後立即儲存，連線時使用。",
    'region_switch_chain': "選擇地區會關閉鏈式代理，其設定會保留。",
    'region_more': "更多選項",
    'region_more_hint': "手動指定輔助節點或管理輔助節點來源",
    'region_locked': "請等待目前的連線變更完成，或先中斷連線。",
    'region_next': "下次連線",
    'region_searching': "正在尋找{country}出口",
    'region_attempt': "第 {n}/{max} 個節點",
    'region_remaining': "剩餘 {time}",
    'region_verified': "已驗證",
    'region_badge_manual': "手動",
    'region_badge_chain': "鏈式",
    'region_geoip': "IP 資料庫可能顯示為{country}，部分網站會依此判斷。",
    'region_change': "換個地區",
    'region_clear_retry': "改用預設出口並重新連線",
    'region_privacy': "按國家選擇時，可能同時聯絡 Proton VPN 和 VPN Gate 志願者節點，即使最後使用的是其他來源。",
    'region_chain_hint': "開啟後將關閉 WARP 出口地區",
    'region_explain_title': "直連 Cloudflare WARP，出口位於所選國家",
    'region_explain_summary': "輔助節點只協助建立連線，隨後中斷，不轉送你的流量。",
    'region_explain_more': "運作方式",
    'region_step_setup':
        "先透過輔助節點（內建 IPv6、Proton VPN 或 VPN Gate）建立 WARP 連線，讓 Cloudflare 分配該國家的出口。",
    'region_step_migrate': "驗證出口國家後，同一條 WARP 連線遷回你的網路，直連 Cloudflare 官方端點。",
    'region_step_release': "輔助節點隨即中斷，之後的流量只經過 WARP。",
    'region_vs_chain': "與鏈式代理相比",
    'region_vs_speed': "更快、延遲更低：沒有第三方節點轉送你的流量。",
    'region_vs_privacy': "更私密：輔助節點預設透過 WARP 存取，看不到你的真實 IP，也接觸不到之後的流量。",
    'region_vs_security': "更安全：流量從 Cloudflare WARP 出口離開，而不是第三方節點。",
    'region_servers_count': "輔助節點 {n} 個",
    'region_ipv6': "內建 IPv6",
    'region_entry_hint': "仍走 WARP，只更換出口國家",
    'region_mode_off': "預設",
    'region_mode_smart': "按國家",
    'region_mode_manual': "指定節點",
    'region_mode_smart_hint':
        "透過輔助節點在所選國家建立 WARP 連線，驗證出口後直連。無法驗證時停止連線，現有分流規則繼續生效。",
    'region_mode_manual_hint':
        "進階：固定使用一個輔助節點建立 WARP 連線，不指定國家。只顯示建立連線時節點的實測地區，最終出口可能在別處。",
  },
  'zh_HK': {
    'region_title': "WARP 出口地區",
    'region_intro': "輔助節點只在建立 WARP 連線時使用，連線轉移後便會中斷。原有分流規則繼續生效。",
    'region_transport': "地區模式暫時使用一條 HTTP/3 CONNECT-IP 連線，保留原有設定。",
    'region_dns': "經 WARP 解析",
    'region_choose': "選擇國家或地區",
    'region_helper': "輔助節點",
    'region_manual': "手動指定",
    'region_automatic':
        "同時嘗試可用的內置 IPv6、Proton VPN 和 VPN Gate 輔助節點，保留最先通過地區驗證的連線。每輪最多 5 個節點，最長 120 秒。",
    'region_direct': "直接連接此節點",
    'region_direct_warning': "直接連線時節點可看到你的網絡位址。關閉此選項可經 MASQUE 連線。",
    'region_socks': "SOCKS5 須支援 UDP。本機代理可填寫 localhost。SOCKS5 密碼以明文傳送。",
    'region_changed': "設定已更改，請重新開啟此頁再試。",
    'region_disable': "關閉 WARP 地區限制並轉用鏈式代理？",
    'region_no_nodes': "此地區暫時沒有可用的輔助節點。",
    'region_failed': "無法經指定的輔助節點連線。",
    'region_unverified': "未能確認 WARP 出口位於目標地區，已停止連線。",
    'region_manual_hint': "只顯示建立連線時輔助節點的實測地區。最終 WARP 出口可能位於其他地區。",
    'region_sources': "輔助節點來源",
    'region_setup':
        "請先設定 Proton VPN 或下載 VPN Gate 伺服器清單，完成其中一項即可繼續。建議先連接一般 WARP，方便註冊及下載。",
    'region_get_gate': "下載伺服器清單",
    'region_unknown': "地區不明",
    'region_observed': "輔助節點地區（連線時）",
    'region_mode': "出口",
    'region_default': "預設（不指定地區）",
    'region_default_hint': "WARP 按你的網絡位置分配出口，不使用輔助節點。",
    'region_home_default': "預設出口",
    'region_current': "目前出口",
    'region_via': "經 {source} 建立",
    'region_recent': "最近使用",
    'region_all': "所有國家和地區",
    'region_none_now': "暫時沒有可用節點",
    'region_switch_connected':
        "選擇後會立即重新連線。指定國家時，尋找及驗證出口最長約 2 分鐘，期間暫停 WARP 流量；未能驗證時中斷連線。",
    'region_switch_idle': "選擇後立即儲存，連線時使用。",
    'region_switch_chain': "選擇地區會關閉鏈式代理，其設定會保留。",
    'region_more': "更多選項",
    'region_more_hint': "手動指定輔助節點或管理輔助節點來源",
    'region_locked': "請等待目前的連線變更完成，或先中斷連線。",
    'region_next': "下次連線",
    'region_searching': "正在尋找{country}出口",
    'region_attempt': "第 {n}/{max} 個節點",
    'region_remaining': "剩餘 {time}",
    'region_verified': "已驗證",
    'region_badge_manual': "手動",
    'region_badge_chain': "鏈式",
    'region_geoip': "IP 資料庫可能顯示為{country}，部分網站會據此判斷。",
    'region_change': "換個地區",
    'region_clear_retry': "改用預設出口並重新連線",
    'region_privacy': "按國家選擇時，可能同時聯絡 Proton VPN 及 VPN Gate 義工節點，即使最後使用的是其他來源。",
    'region_chain_hint': "開啟後將關閉 WARP 出口地區",
    'region_explain_title': "直連 Cloudflare WARP，出口位於所選國家",
    'region_explain_summary': "輔助節點只協助建立連線，隨後中斷，不會轉送你的流量。",
    'region_explain_more': "運作方式",
    'region_step_setup':
        "先經輔助節點（內置 IPv6、Proton VPN 或 VPN Gate）建立 WARP 連線，令 Cloudflare 分配該國家的出口。",
    'region_step_migrate': "驗證出口國家後，同一條 WARP 連線轉回你的網絡，直連 Cloudflare 官方端點。",
    'region_step_release': "輔助節點隨即中斷，之後的流量只經 WARP。",
    'region_vs_chain': "與鏈式代理相比",
    'region_vs_speed': "更快、延遲更低：沒有第三方節點轉送你的流量。",
    'region_vs_privacy': "更私密：輔助節點預設經 WARP 連接，看不到你的真實 IP，亦接觸不到之後的流量。",
    'region_vs_security': "更安全：流量經 Cloudflare WARP 出口離開，而非第三方節點。",
    'region_servers_count': "輔助節點 {n} 個",
    'region_ipv6': "內置 IPv6",
    'region_entry_hint': "仍經 WARP，只更換出口國家",
    'region_mode_off': "預設",
    'region_mode_smart': "按國家",
    'region_mode_manual': "指定節點",
    'region_mode_smart_hint':
        "經輔助節點在所選國家建立 WARP 連線，驗證出口後直連。未能驗證時停止連線，現有分流規則繼續生效。",
    'region_mode_manual_hint':
        "進階：固定使用一個輔助節點建立 WARP 連線，不指定國家。只顯示建立連線時節點的實測地區，最終出口可能在別處。",
  },
  'ja': {
    'region_title': "WARP の出口地域",
    'region_intro': "一時サーバーは WARP 接続の確立後に切断されます。既存のルーティング規則は維持されます。",
    'region_transport': "一時的に HTTP/3 CONNECT-IP 接続を 1 本使用します。保存済みの設定は維持されます。",
    'region_dns': "WARP 経由で名前解決",
    'region_choose': "国または地域を選択",
    'region_helper': "一時サーバー",
    'region_manual': "手動で選択",
    'region_automatic':
        "利用可能な内蔵 IPv6、Proton VPN、VPN Gate の一時サーバーを同時に試し、選んだ国を最初に確認できた接続を使います。120 秒以内に最大 5 台を試します。",
    'region_direct': "このサーバーに直接接続",
    'region_direct_warning':
        "直接接続するとサーバーにネットワークアドレスが伝わります。オフにすると MASQUE を経由します。",
    'region_socks':
        "SOCKS5 は UDP 対応が必要です。ローカルの場合は localhost を指定します。SOCKS5 のパスワードは平文で送信されます。",
    'region_changed': "設定が変わりました。ページを開き直してください。",
    'region_disable': "WARP の地域指定を解除してチェーンプロキシに切り替えますか？",
    'region_no_nodes': "この地域で現在利用できるサーバーはありません。",
    'region_failed': "指定のサーバー経由で接続できませんでした。",
    'region_unverified': "WARP の出口地域を確認できないため接続を停止しました。",
    'region_manual_hint':
        "接続時に確認した一時サーバーの地域のみを表示します。最終的な WARP の出口は別の地域になる場合があります。",
    'region_sources': "サーバーの提供元",
    'region_setup':
        "Proton VPN を設定するか、VPN Gate のサーバー一覧をダウンロードしてください。先に WARP に接続すると登録やダウンロードが成功しやすくなります。",
    'region_get_gate': "サーバー一覧をダウンロード",
    'region_unknown': "地域不明",
    'region_observed': "接続時のサーバー地域",
    'region_mode': "出口",
    'region_default': "既定（地域を指定しない）",
    'region_default_hint': "WARP がネットワークの場所に応じて出口を割り当てます。一時サーバーは使いません。",
    'region_home_default': "既定の出口",
    'region_current': "現在の出口",
    'region_via': "{source} 経由で接続",
    'region_recent': "最近使用",
    'region_all': "すべての国と地域",
    'region_none_now': "現在利用できるサーバーはありません",
    'region_switch_connected':
        "選ぶとすぐに再接続します。国を指定した場合、出口の検索と確認に最大約 2 分かかり、その間 WARP の通信は止まります。確認できない場合は接続を停止します。",
    'region_switch_idle': "選択はすぐに保存され、接続時に使われます。",
    'region_switch_chain': "地域を選ぶとチェーンプロキシはオフになります。その設定は保持されます。",
    'region_more': "その他のオプション",
    'region_more_hint': "サーバーを指定するか、サーバーの提供元を管理します",
    'region_locked': "接続の変更が終わるまで待つか、先に切断してください。",
    'region_next': "次回の接続",
    'region_searching': "{country} の出口を探しています",
    'region_attempt': "サーバー {n}/{max}",
    'region_remaining': "残り {time}",
    'region_verified': "確認済み",
    'region_badge_manual': "手動",
    'region_badge_chain': "チェーン",
    'region_geoip': "IP データベースでは {country} と表示される場合があり、一部のサイトはそれを使います。",
    'region_change': "別の地域を選ぶ",
    'region_clear_retry': "既定の出口で再接続",
    'region_privacy':
        "国で指定すると、最終的に別の提供元が使われる場合でも、Proton VPN と VPN Gate のボランティアサーバーに同時に接続することがあります。",
    'region_chain_hint': "オンにすると WARP の出口地域はオフになります",
    'region_explain_title': "WARP に直接接続、出口は選んだ国に",
    'region_explain_summary': "一時サーバーは接続の確立を手伝うだけで、その後切断されます。通信を中継することはありません。",
    'region_explain_more': "仕組み",
    'region_step_setup':
        "一時サーバー（内蔵 IPv6、Proton VPN、VPN Gate）を経由して WARP 接続を開き、Cloudflare にその国の出口を割り当てさせます。",
    'region_step_migrate':
        "出口の国を確認したら、同じ WARP 接続をお使いのネットワークに戻し、Cloudflare の公式エンドポイントへ直接接続します。",
    'region_step_release': "一時サーバーはすぐに切断され、以降の通信は WARP だけを通ります。",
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
        "一時サーバーを使って選んだ国で WARP 接続を開き、出口を確認してから直接接続します。確認できない場合は接続を停止します。既存のルーティング規則は維持されます。",
    'region_mode_manual_hint':
        "詳細設定：国を選ばず、特定の一時サーバーで WARP 接続を開きます。表示されるのは接続時に確認したサーバーの地域のみで、最終的な出口は別の地域になる場合があります。",
  },
  'ko': {
    'region_title': "WARP 출구 지역",
    'region_intro': "임시 서버는 WARP 연결이 설정되면 해제됩니다. 기존 라우팅 규칙은 유지됩니다.",
    'region_transport': "HTTP/3 CONNECT-IP 연결 하나를 임시로 사용합니다. 저장된 설정은 유지됩니다.",
    'region_dns': "WARP를 통해 확인",
    'region_choose': "국가 또는 지역 선택",
    'region_helper': "임시 서버",
    'region_manual': "수동 선택",
    'region_automatic':
        "사용 가능한 내장 IPv6, Proton VPN, VPN Gate 임시 서버를 동시에 시도하고 선택한 국가가 가장 먼저 확인된 연결을 사용합니다. 120초 이내에 최대 5개 서버를 시도합니다.",
    'region_direct': "이 서버에 직접 연결",
    'region_direct_warning': "직접 연결하면 서버에 네트워크 주소가 노출됩니다. 끄면 MASQUE를 사용합니다.",
    'region_socks':
        "SOCKS5는 UDP를 지원해야 합니다. 로컬 프록시는 localhost를 입력하세요. SOCKS5 암호는 평문으로 전송됩니다.",
    'region_changed': "설정이 변경되었습니다. 페이지를 다시 여세요.",
    'region_disable': "WARP 지역 제한을 해제하고 체인 프록시로 전환할까요?",
    'region_no_nodes': "현재 이 지역에 사용 가능한 서버가 없습니다.",
    'region_failed': "지정한 서버를 통해 연결할 수 없습니다.",
    'region_unverified': "WARP 출구 지역을 확인할 수 없어 연결을 중지했습니다.",
    'region_manual_hint':
        "연결 시 확인한 임시 서버의 지역만 표시합니다. 최종 WARP 출구는 다른 지역일 수 있습니다.",
    'region_sources': "서버 출처",
    'region_setup':
        "Proton VPN을 설정하거나 VPN Gate 서버 목록을 다운로드하세요. 먼저 WARP에 연결하면 가입 및 다운로드에 도움이 됩니다.",
    'region_get_gate': "서버 목록 다운로드",
    'region_unknown': "지역 알 수 없음",
    'region_observed': "연결 시 서버 지역",
    'region_mode': "출구",
    'region_default': "기본값(지역 지정 안 함)",
    'region_default_hint': "WARP가 네트워크 위치에 따라 출구를 할당합니다. 임시 서버는 사용하지 않습니다.",
    'region_home_default': "기본 출구",
    'region_current': "현재 출구",
    'region_via': "연결 경로: {source}",
    'region_recent': "최근 사용",
    'region_all': "모든 국가 및 지역",
    'region_none_now': "현재 사용 가능한 서버 없음",
    'region_switch_connected':
        "선택하면 바로 다시 연결합니다. 국가를 지정하면 출구를 찾고 확인하는 데 최대 약 2분이 걸리며 그동안 WARP 트래픽이 멈춥니다. 확인할 수 없으면 연결이 중지됩니다.",
    'region_switch_idle': "선택은 바로 저장되며 연결할 때 사용됩니다.",
    'region_switch_chain': "지역을 선택하면 체인 프록시가 꺼집니다. 설정은 유지됩니다.",
    'region_more': "추가 옵션",
    'region_more_hint': "특정 서버를 지정하거나 서버 출처를 관리합니다",
    'region_locked': "연결 변경이 끝날 때까지 기다리거나 먼저 연결을 끊으세요.",
    'region_next': "다음 연결",
    'region_searching': "{country} 출구 찾는 중",
    'region_attempt': "서버 {n}/{max}",
    'region_remaining': "{time} 남음",
    'region_verified': "확인됨",
    'region_badge_manual': "수동",
    'region_badge_chain': "체인",
    'region_geoip': "IP 데이터베이스에는 {country}(으)로 표시될 수 있으며 일부 사이트는 이를 사용합니다.",
    'region_change': "다른 지역 선택",
    'region_clear_retry': "기본 출구로 다시 연결",
    'region_privacy':
        "국가를 지정하면 최종적으로 다른 출처가 사용되더라도 Proton VPN과 VPN Gate 자원봉사 서버에 동시에 연결할 수 있습니다.",
    'region_chain_hint': "켜면 WARP 출구 지역이 꺼집니다",
    'region_explain_title': "Cloudflare WARP에 직접 연결, 선택한 국가에서 출구",
    'region_explain_summary': "임시 서버는 연결 설정만 돕고 곧 끊어지며 트래픽을 중계하지 않습니다.",
    'region_explain_more': "작동 방식",
    'region_step_setup':
        "임시 서버(내장 IPv6, Proton VPN 또는 VPN Gate)를 통해 WARP 연결을 열어 Cloudflare가 해당 국가의 출구를 할당하게 합니다.",
    'region_step_migrate':
        "출구 국가를 확인한 뒤 같은 WARP 연결을 내 네트워크로 옮겨 Cloudflare 공식 엔드포인트에 직접 연결합니다.",
    'region_step_release': "임시 서버는 바로 끊어지고, 이후 트래픽은 WARP만 거칩니다.",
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
        "임시 서버로 선택한 국가에서 WARP 연결을 열고 출구를 확인한 뒤 직접 연결합니다. 확인할 수 없으면 연결이 중지되며 기존 라우팅 규칙은 유지됩니다.",
    'region_mode_manual_hint':
        "고급: 국가를 지정하지 않고 특정 임시 서버 하나로 WARP 연결을 엽니다. 연결 시 측정한 서버 위치만 표시되며 최종 출구는 다를 수 있습니다.",
  },
  'es': {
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
        "Prueba en paralelo los servidores IPv6 integrados, Proton VPN y VPN Gate disponibles y conserva la primera conexión verificada en el país elegido. Hasta 5 servidores en 120 segundos.",
    'region_direct': "Conectar directamente con este servidor",
    'region_direct_warning':
        "El servidor verá tu dirección de red. Desactiva esta opción para usar MASQUE.",
    'region_socks':
        "SOCKS5 requiere UDP. Usa localhost para el proxy local. Las contraseñas SOCKS5 se envían sin cifrar.",
    'region_changed': "Los ajustes cambiaron. Vuelve a abrir esta página.",
    'region_disable':
        "¿Desactivar la restricción regional de WARP para usar el proxy en cadena?",
    'region_no_nodes': "No hay servidores disponibles en esta región.",
    'region_failed': "No se pudo conectar a través del servidor elegido.",
    'region_unverified':
        "No se pudo confirmar la región de salida de WARP. Se detuvo la conexión.",
    'region_manual_hint':
        "Solo se muestra la región del servidor al conectar. La salida final de WARP puede estar en otra región.",
    'region_sources': "Fuentes de servidores",
    'region_setup':
        "Configura Proton VPN o descarga la lista de VPN Gate. Conectarte primero a WARP puede facilitar el registro y la descarga.",
    'region_get_gate': "Descargar lista de servidores",
    'region_unknown': "Región desconocida",
    'region_observed': "Región del servidor al conectar",
    'region_mode': "Salida",
    'region_default': "Predeterminada (sin región)",
    'region_default_hint':
        "WARP asigna una salida según la ubicación de tu red. No se usan servidores temporales.",
    'region_home_default': "Salida predeterminada",
    'region_current': "Salida actual",
    'region_via': "Conectado a través de {source}",
    'region_recent': "Recientes",
    'region_all': "Todos los países y regiones",
    'region_none_now': "No hay servidores disponibles ahora",
    'region_switch_connected':
        "Al elegir se vuelve a conectar de inmediato. Para un país, buscar y verificar la salida tarda hasta 2 minutos y pausa el tráfico de WARP. Si no se puede verificar, la conexión se detiene.",
    'region_switch_idle': "Tu elección se guarda ahora y se usa al conectarte.",
    'region_switch_chain':
        "Elegir una región desactiva el proxy en cadena. Su configuración se conserva.",
    'region_more': "Más opciones",
    'region_more_hint':
        "Elegir un servidor específico o administrar las fuentes de servidores",
    'region_locked':
        "Espera a que termine el cambio de conexión o desconéctate primero.",
    'region_next': "Próxima conexión",
    'region_searching': "Buscando una salida en {country}",
    'region_attempt': "Servidor {n} de {max}",
    'region_remaining': "Quedan {time}",
    'region_verified': "Verificada",
    'region_badge_manual': "Manual",
    'region_badge_chain': "Cadena",
    'region_geoip':
        "Las bases de datos de IP pueden indicar {country}. Algunos sitios usan ese dato.",
    'region_change': "Elegir otra región",
    'region_clear_retry': "Usar la salida predeterminada y reconectar",
    'region_privacy':
        "Al elegir un país, se puede contactar a la vez con Proton VPN y con servidores voluntarios de VPN Gate, aunque al final se use otra fuente.",
    'region_chain_hint':
        "Al activarlo se desactiva la región de salida de WARP",
    'region_explain_title':
        "Directo a Cloudflare WARP, con salida en el país que elijas",
    'region_explain_summary':
        "Los servidores temporales solo ayudan a establecer la conexión y luego se desconectan. Nunca transportan tu tráfico.",
    'region_explain_more': "Cómo funciona",
    'region_step_setup':
        "Un servidor temporal (IPv6 integrado, Proton VPN o VPN Gate) abre la conexión WARP para que Cloudflare asigne una salida en ese país.",
    'region_step_migrate':
        "Tras verificar el país de salida, la misma conexión WARP vuelve a tu red y se comunica directamente con el endpoint oficial de Cloudflare.",
    'region_step_release':
        "El servidor temporal se desconecta. A partir de ahí, tu tráfico solo pasa por WARP.",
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
        "Unos servidores temporales abren WARP en el país elegido. Tras verificar la salida, WARP se conecta directamente. Si no se puede verificar, la conexión se detiene. Las reglas de enrutamiento existentes se mantienen.",
    'region_mode_manual_hint':
        "Avanzado: usa siempre un servidor temporal para abrir WARP, sin elegir país. Solo se muestra la ubicación del servidor durante la conexión; la salida final de WARP puede estar en otro lugar.",
  },
  'pt': {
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
        "Testa em paralelo os servidores IPv6 integrados, Proton VPN e VPN Gate disponíveis e mantém a primeira conexão verificada no país escolhido. Até 5 servidores em 120 segundos.",
    'region_direct': "Conectar diretamente a este servidor",
    'region_direct_warning':
        "O servidor verá seu endereço de rede. Desative para usar MASQUE.",
    'region_socks':
        "SOCKS5 requer UDP. Use localhost para o proxy local. As senhas SOCKS5 são enviadas sem criptografia.",
    'region_changed': "As configurações mudaram. Reabra esta página.",
    'region_disable':
        "Desativar a restrição regional do WARP para usar o proxy em cadeia?",
    'region_no_nodes': "Não há servidores disponíveis nesta região.",
    'region_failed': "Não foi possível conectar pelo servidor escolhido.",
    'region_unverified':
        "Não foi possível confirmar a região de saída do WARP. A conexão foi interrompida.",
    'region_manual_hint':
        "Apenas a região do servidor ao conectar é exibida. A saída final do WARP pode ficar em outra região.",
    'region_sources': "Fontes de servidores",
    'region_setup':
        "Configure o Proton VPN ou baixe a lista do VPN Gate para continuar. Conectar-se primeiro ao WARP pode facilitar o cadastro e o download.",
    'region_get_gate': "Baixar lista de servidores",
    'region_unknown': "Região desconhecida",
    'region_observed': "Região do servidor ao conectar",
    'region_mode': "Saída",
    'region_default': "Padrão (sem região)",
    'region_default_hint':
        "O WARP atribui uma saída conforme a localização da sua rede. Nenhum servidor temporário é usado.",
    'region_home_default': "Saída padrão",
    'region_current': "Saída atual",
    'region_via': "Conectado por {source}",
    'region_recent': "Recentes",
    'region_all': "Todos os países e regiões",
    'region_none_now': "Nenhum servidor disponível agora",
    'region_switch_connected':
        "Ao escolher, a conexão é refeita na hora. Para um país, encontrar e verificar a saída leva até 2 minutos e pausa o tráfego do WARP. Se não puder ser verificada, a conexão é encerrada.",
    'region_switch_idle':
        "Sua escolha é salva agora e usada quando você se conectar.",
    'region_switch_chain':
        "Escolher uma região desativa o proxy em cadeia. As configurações dele são mantidas.",
    'region_more': "Mais opções",
    'region_more_hint':
        "Escolher um servidor específico ou gerenciar as fontes de servidores",
    'region_locked':
        "Aguarde a mudança de conexão terminar ou desconecte primeiro.",
    'region_next': "Próxima conexão",
    'region_searching': "Procurando uma saída em {country}",
    'region_attempt': "Servidor {n} de {max}",
    'region_remaining': "Restam {time}",
    'region_verified': "Verificada",
    'region_badge_manual': "Manual",
    'region_badge_chain': "Cadeia",
    'region_geoip':
        "Bancos de dados de IP podem indicar {country}. Alguns sites usam essa informação.",
    'region_change': "Escolher outra região",
    'region_clear_retry': "Usar a saída padrão e reconectar",
    'region_privacy':
        "Ao escolher um país, o app pode contatar ao mesmo tempo o Proton VPN e servidores voluntários do VPN Gate, mesmo que outra fonte seja usada no fim.",
    'region_chain_hint': "Ativar isto desativa a região de saída do WARP",
    'region_explain_title':
        "Direto ao Cloudflare WARP, com saída no país escolhido",
    'region_explain_summary':
        "Os servidores temporários só ajudam a estabelecer a conexão e depois se desconectam. Nunca transportam seu tráfego.",
    'region_explain_more': "Como funciona",
    'region_step_setup':
        "Um servidor temporário (IPv6 integrado, Proton VPN ou VPN Gate) abre a conexão WARP para que a Cloudflare atribua uma saída nesse país.",
    'region_step_migrate':
        "Depois de verificar o país de saída, a mesma conexão WARP volta para sua rede e fala diretamente com o endpoint oficial da Cloudflare.",
    'region_step_release':
        "O servidor temporário é então desconectado. Daí em diante, seu tráfego passa só pelo WARP.",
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
        "Servidores temporários abrem o WARP no país escolhido. Depois de verificar a saída, o WARP se conecta diretamente. Se não for possível verificar, a conexão é encerrada. As regras de roteamento existentes continuam valendo.",
    'region_mode_manual_hint':
        "Avançado: sempre usa um servidor temporário para abrir o WARP, sem escolher país. Só a localização do servidor na conexão é exibida; a saída final do WARP pode estar em outro lugar.",
  },
  'fr': {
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
        "Essaie en parallèle les serveurs IPv6 intégrés, Proton VPN et VPN Gate disponibles et garde la première connexion vérifiée dans le pays choisi. Jusqu’à 5 serveurs en 120 secondes.",
    'region_direct': "Connexion directe à ce serveur",
    'region_direct_warning':
        "Le serveur verra votre adresse réseau. Désactivez cette option pour utiliser MASQUE.",
    'region_socks':
        "SOCKS5 nécessite UDP. Utilisez localhost pour un proxy local. Les mots de passe SOCKS5 sont envoyés en clair.",
    'region_changed': "Les paramètres ont changé. Rouvrez cette page.",
    'region_disable':
        "Désactiver la restriction de région WARP et utiliser le proxy en chaîne ?",
    'region_no_nodes': "Aucun serveur disponible dans cette région.",
    'region_failed': "Connexion impossible via le serveur choisi.",
    'region_unverified':
        "La région de sortie WARP n’a pas pu être vérifiée. Connexion interrompue.",
    'region_manual_hint':
        "Seule la région du serveur au moment de la connexion est affichée. La sortie WARP finale peut se trouver ailleurs.",
    'region_sources': "Sources des serveurs",
    'region_setup':
        "Configurez Proton VPN ou téléchargez la liste VPN Gate pour continuer. Une connexion préalable à WARP peut faciliter l’inscription et le téléchargement.",
    'region_get_gate': "Télécharger la liste des serveurs",
    'region_unknown': "Région inconnue",
    'region_observed': "Région du serveur à la connexion",
    'region_mode': "Sortie",
    'region_default': "Par défaut (aucune région)",
    'region_default_hint':
        "WARP attribue une sortie selon l’emplacement de votre réseau. Aucun serveur temporaire n’est utilisé.",
    'region_home_default': "Sortie par défaut",
    'region_current': "Sortie actuelle",
    'region_via': "Connecté via {source}",
    'region_recent': "Récents",
    'region_all': "Tous les pays et régions",
    'region_none_now': "Aucun serveur disponible pour le moment",
    'region_switch_connected':
        "Choisir reconnecte immédiatement. Pour un pays, trouver et vérifier la sortie prend jusqu’à 2 minutes et suspend le trafic WARP. Si elle ne peut pas être vérifiée, la connexion s’arrête.",
    'region_switch_idle':
        "Votre choix est enregistré maintenant et utilisé à la connexion.",
    'region_switch_chain':
        "Choisir une région désactive le proxy en chaîne. Ses réglages sont conservés.",
    'region_more': "Plus d’options",
    'region_more_hint':
        "Choisir un serveur précis ou gérer les sources des serveurs",
    'region_locked':
        "Attendez la fin du changement de connexion ou déconnectez-vous d’abord.",
    'region_next': "Prochaine connexion",
    'region_searching': "Recherche d’une sortie : {country}",
    'region_attempt': "Serveur {n} sur {max}",
    'region_remaining': "{time} restantes",
    'region_verified': "Vérifiée",
    'region_badge_manual': "Manuel",
    'region_badge_chain': "Chaîne",
    'region_geoip':
        "Les bases de données IP peuvent indiquer {country}. Certains sites s’en servent.",
    'region_change': "Choisir une autre région",
    'region_clear_retry': "Utiliser la sortie par défaut et se reconnecter",
    'region_privacy':
        "Choisir un pays peut contacter simultanément Proton VPN et des serveurs bénévoles VPN Gate, même si une autre source est finalement utilisée.",
    'region_chain_hint': "L’activer désactive la région de sortie WARP",
    'region_explain_title':
        "Directement vers Cloudflare WARP, avec une sortie dans le pays choisi",
    'region_explain_summary':
        "Les serveurs temporaires aident seulement à établir la connexion, puis se déconnectent. Ils ne transportent jamais votre trafic.",
    'region_explain_more': "Fonctionnement",
    'region_step_setup':
        "Un serveur temporaire (IPv6 intégré, Proton VPN ou VPN Gate) ouvre la connexion WARP pour que Cloudflare attribue une sortie dans ce pays.",
    'region_step_migrate':
        "Une fois le pays de sortie vérifié, la même connexion WARP revient sur votre réseau et communique directement avec le point de terminaison officiel de Cloudflare.",
    'region_step_release':
        "Le serveur temporaire est alors déconnecté. Ensuite, votre trafic ne passe que par WARP.",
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
        "Des serveurs temporaires ouvrent WARP dans le pays choisi. Une fois la sortie vérifiée, WARP se connecte directement. Si elle ne peut pas être vérifiée, la connexion s’arrête. Les règles de routage existantes restent appliquées.",
    'region_mode_manual_hint':
        "Avancé : utilise toujours un serveur temporaire pour ouvrir WARP, sans choisir de pays. Seule la position du serveur à la connexion est affichée ; la sortie WARP finale peut se trouver ailleurs.",
  },
  'nl': {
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
        "Probeert beschikbare ingebouwde IPv6-, Proton VPN- en VPN Gate-servers tegelijk en houdt de eerste verbinding die in het gekozen land is gecontroleerd. Maximaal 5 servers in 120 seconden.",
    'region_direct': "Rechtstreeks verbinden met deze server",
    'region_direct_warning':
        "De server ziet je netwerkadres. Schakel dit uit om MASQUE te gebruiken.",
    'region_socks':
        "SOCKS5 vereist UDP. Gebruik localhost voor een lokale proxy. SOCKS5-wachtwoorden worden onversleuteld verzonden.",
    'region_changed':
        "De instellingen zijn gewijzigd. Open deze pagina opnieuw.",
    'region_disable':
        "WARP-regiobeperking uitschakelen en de proxyketen gebruiken?",
    'region_no_nodes':
        "Er zijn momenteel geen servers beschikbaar in deze regio.",
    'region_failed': "Verbinding via de gekozen server is mislukt.",
    'region_unverified':
        "De WARP-uitgangsregio kon niet worden bevestigd. De verbinding is gestopt.",
    'region_manual_hint':
        "Alleen de regio van de tijdelijke server bij het verbinden wordt getoond. De uiteindelijke WARP-uitgang kan elders liggen.",
    'region_sources': "Serverbronnen",
    'region_setup':
        "Stel Proton VPN in of download de serverlijst van VPN Gate. Maak eerst verbinding met WARP om het registreren en downloaden te vergemakkelijken.",
    'region_get_gate': "Serverlijst downloaden",
    'region_unknown': "Regio onbekend",
    'region_observed': "Serverregio bij verbinding",
    'region_mode': "Uitgang",
    'region_default': "Standaard (geen regio)",
    'region_default_hint':
        "WARP wijst een uitgang toe op basis van de locatie van je netwerk. Er worden geen tijdelijke servers gebruikt.",
    'region_home_default': "Standaarduitgang",
    'region_current': "Huidige uitgang",
    'region_via': "Verbonden via {source}",
    'region_recent': "Recent",
    'region_all': "Alle landen en regio’s",
    'region_none_now': "Er zijn nu geen servers beschikbaar",
    'region_switch_connected':
        "Kiezen verbindt meteen opnieuw. Voor een land duurt het vinden en controleren van de uitgang tot 2 minuten en pauzeert het WARP-verkeer. Als dat niet lukt, stopt de verbinding.",
    'region_switch_idle':
        "Je keuze wordt nu opgeslagen en gebruikt wanneer je verbinding maakt.",
    'region_switch_chain':
        "Een regio kiezen schakelt de ketenproxy uit. De instellingen blijven bewaard.",
    'region_more': "Meer opties",
    'region_more_hint': "Een specifieke server kiezen of serverbronnen beheren",
    'region_locked':
        "Wacht tot de verbindingswijziging klaar is of verbreek eerst de verbinding.",
    'region_next': "Volgende verbinding",
    'region_searching': "Uitgang zoeken in {country}",
    'region_attempt': "Server {n} van {max}",
    'region_remaining': "Nog {time}",
    'region_verified': "Gecontroleerd",
    'region_badge_manual': "Handmatig",
    'region_badge_chain': "Keten",
    'region_geoip':
        "IP-databases kunnen {country} vermelden. Sommige sites gebruiken dat.",
    'region_change': "Andere regio kiezen",
    'region_clear_retry': "Standaarduitgang gebruiken en opnieuw verbinden",
    'region_privacy':
        "Bij het kiezen van een land kunnen Proton VPN en vrijwillige VPN Gate-servers tegelijk worden benaderd, ook als uiteindelijk een andere bron wordt gebruikt.",
    'region_chain_hint': "Inschakelen schakelt de WARP-uitgangsregio uit",
    'region_explain_title':
        "Rechtstreeks naar Cloudflare WARP, met een uitgang in het gekozen land",
    'region_explain_summary':
        "Tijdelijke servers helpen alleen de verbinding op te zetten en verbreken daarna. Ze vervoeren nooit je verkeer.",
    'region_explain_more': "Hoe het werkt",
    'region_step_setup':
        "Een tijdelijke server (ingebouwde IPv6, Proton VPN of VPN Gate) opent de WARP-verbinding, zodat Cloudflare een uitgang in dat land toewijst.",
    'region_step_migrate':
        "Nadat het uitgangsland is gecontroleerd, gaat dezelfde WARP-verbinding terug naar je netwerk en praat rechtstreeks met het officiële Cloudflare-eindpunt.",
    'region_step_release':
        "De tijdelijke server wordt daarna verbroken. Vanaf dan gaat je verkeer alleen via WARP.",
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
        "Tijdelijke servers openen WARP in het gekozen land. Zodra de uitgang is gecontroleerd, verbindt WARP rechtstreeks. Lukt dat niet, dan stopt de verbinding. Bestaande routeringsregels blijven gelden.",
    'region_mode_manual_hint':
        "Geavanceerd: gebruikt altijd één tijdelijke server om WARP te openen, zonder land te kiezen. Alleen de locatie van de server bij het verbinden wordt getoond; de uiteindelijke WARP-uitgang kan elders liggen.",
  },
  'tr': {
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
        "Kullanılabilir yerleşik IPv6, Proton VPN ve VPN Gate sunucularını aynı anda dener ve seçilen ülkede ilk doğrulanan bağlantıyı tutar. 120 saniyede en fazla 5 sunucu.",
    'region_direct': "Bu sunucuya doğrudan bağlan",
    'region_direct_warning':
        "Sunucu ağ adresinizi görebilir. MASQUE kullanmak için kapatın.",
    'region_socks':
        "SOCKS5 için UDP gerekir. Yerel vekil için localhost kullanın. SOCKS5 parolaları şifrelenmeden gönderilir.",
    'region_changed': "Ayarlar değişti. Bu sayfayı yeniden açın.",
    'region_disable':
        "WARP bölge kısıtlaması kapatılıp zincir vekile geçilsin mi?",
    'region_no_nodes': "Bu bölgede şu anda kullanılabilir sunucu yok.",
    'region_failed': "Seçilen sunucu üzerinden bağlanılamadı.",
    'region_unverified':
        "WARP çıkış bölgesi doğrulanamadı. Bağlantı durduruldu.",
    'region_manual_hint':
        "Yalnızca bağlantı kurulurken ölçülen sunucu bölgesi gösterilir. Son WARP çıkışı başka bir bölgede olabilir.",
    'region_sources': "Sunucu kaynakları",
    'region_setup':
        "Devam etmek için Proton VPN’i ayarlayın veya VPN Gate sunucu listesini indirin. Önce WARP’a bağlanmak kaydı ve indirmeyi kolaylaştırabilir.",
    'region_get_gate': "Sunucu listesini indir",
    'region_unknown': "Bölge bilinmiyor",
    'region_observed': "Bağlantı anındaki sunucu bölgesi",
    'region_mode': "Çıkış",
    'region_default': "Varsayılan (bölge yok)",
    'region_default_hint':
        "WARP, ağınızın konumuna göre bir çıkış atar. Geçici sunucu kullanılmaz.",
    'region_home_default': "Varsayılan çıkış",
    'region_current': "Geçerli çıkış",
    'region_via': "{source} üzerinden bağlandı",
    'region_recent': "Son kullanılanlar",
    'region_all': "Tüm ülkeler ve bölgeler",
    'region_none_now': "Şu anda kullanılabilir sunucu yok",
    'region_switch_connected':
        "Seçim hemen yeniden bağlanır. Bir ülke için çıkışı bulup doğrulamak 2 dakikaya kadar sürer ve bu sırada WARP trafiği durur. Doğrulanamazsa bağlantı kesilir.",
    'region_switch_idle':
        "Seçiminiz hemen kaydedilir ve bağlandığınızda kullanılır.",
    'region_switch_chain':
        "Bölge seçmek zincir proxy'yi kapatır. Ayarları korunur.",
    'region_more': "Diğer seçenekler",
    'region_more_hint':
        "Belirli bir sunucu seçin veya sunucu kaynaklarını yönetin",
    'region_locked':
        "Bağlantı değişikliğinin bitmesini bekleyin veya önce bağlantıyı kesin.",
    'region_next': "Sonraki bağlantı",
    'region_searching': "{country} için çıkış aranıyor",
    'region_attempt': "Sunucu {n}/{max}",
    'region_remaining': "{time} kaldı",
    'region_verified': "Doğrulandı",
    'region_badge_manual': "Elle",
    'region_badge_chain': "Zincir",
    'region_geoip':
        "IP veritabanları {country} gösterebilir. Bazı siteler bunu kullanır.",
    'region_change': "Başka bölge seç",
    'region_clear_retry': "Varsayılan çıkışla yeniden bağlan",
    'region_privacy':
        "Ülke seçildiğinde, sonunda başka bir kaynak kullanılsa bile Proton VPN ve gönüllü VPN Gate sunucularıyla aynı anda iletişim kurulabilir.",
    'region_chain_hint': "Açmak WARP çıkış bölgesini kapatır",
    'region_explain_title':
        "Doğrudan Cloudflare WARP'a, çıkış seçtiğiniz ülkede",
    'region_explain_summary':
        "Geçici sunucular yalnızca bağlantının kurulmasına yardım eder, ardından bağlantıyı keser. Trafiğinizi asla taşımaz.",
    'region_explain_more': "Nasıl çalışır",
    'region_step_setup':
        "Geçici bir sunucu (yerleşik IPv6, Proton VPN veya VPN Gate) WARP bağlantısını açar; böylece Cloudflare o ülkede bir çıkış atar.",
    'region_step_migrate':
        "Çıkış ülkesi doğrulandıktan sonra aynı WARP bağlantısı ağınıza geri taşınır ve Cloudflare'ın resmi uç noktasıyla doğrudan konuşur.",
    'region_step_release':
        "Geçici sunucunun bağlantısı ardından kesilir. Bundan sonra trafiğiniz yalnızca WARP üzerinden geçer.",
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
        "Geçici sunucular WARP'ı seçilen ülkede açar. Çıkış doğrulandıktan sonra WARP doğrudan bağlanır. Doğrulanamazsa bağlantı durur. Mevcut yönlendirme kuralları geçerli kalır.",
    'region_mode_manual_hint':
        "Gelişmiş: Ülke seçmeden WARP'ı açmak için her zaman tek bir geçici sunucu kullanır. Yalnızca bağlantı sırasındaki sunucu konumu gösterilir; son WARP çıkışı başka yerde olabilir.",
  },
  'ru': {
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
        "Параллельно пробует доступные встроенные IPv6, серверы Proton VPN и VPN Gate и оставляет первое подключение, подтверждённое в выбранной стране. До 5 серверов за 120 секунд.",
    'region_direct': "Подключаться к серверу напрямую",
    'region_direct_warning':
        "Сервер будет видеть ваш сетевой адрес. Отключите для подключения через MASQUE.",
    'region_socks':
        "Для SOCKS5 нужен UDP. Для локального прокси укажите localhost. Пароли SOCKS5 передаются без шифрования.",
    'region_changed': "Настройки изменились. Откройте страницу заново.",
    'region_disable':
        "Отключить ограничение региона WARP и перейти к цепочке прокси?",
    'region_no_nodes': "В этом регионе сейчас нет доступных серверов.",
    'region_failed': "Не удалось подключиться через выбранный сервер.",
    'region_unverified':
        "Не удалось подтвердить регион выхода WARP. Подключение остановлено.",
    'region_manual_hint':
        "Показан только регион временного сервера на момент подключения. Выход WARP может оказаться в другом регионе.",
    'region_sources': "Источники серверов",
    'region_setup':
        "Настройте Proton VPN или загрузите список VPN Gate. Если сначала подключиться к WARP, регистрация и загрузка могут пройти проще.",
    'region_get_gate': "Загрузить список серверов",
    'region_unknown': "Регион неизвестен",
    'region_observed': "Регион сервера при подключении",
    'region_mode': "Выход",
    'region_default': "По умолчанию (без региона)",
    'region_default_hint':
        "WARP назначает выход по расположению вашей сети. Временные серверы не используются.",
    'region_home_default': "Выход по умолчанию",
    'region_current': "Текущий выход",
    'region_via': "Подключено через {source}",
    'region_recent': "Недавние",
    'region_all': "Все страны и регионы",
    'region_none_now': "Сейчас нет доступных серверов",
    'region_switch_connected':
        "Выбор сразу переподключает. Для страны поиск и проверка выхода занимают до 2 минут, трафик WARP на это время приостанавливается. Если выход не подтверждён, подключение останавливается.",
    'region_switch_idle':
        "Выбор сохраняется сразу и используется при подключении.",
    'region_switch_chain':
        "Выбор региона отключает цепной прокси. Его настройки сохраняются.",
    'region_more': "Другие параметры",
    'region_more_hint':
        "Выбрать конкретный сервер или управлять источниками серверов",
    'region_locked':
        "Дождитесь завершения изменения подключения или сначала отключитесь.",
    'region_next': "Следующее подключение",
    'region_searching': "Поиск выхода: {country}",
    'region_attempt': "Сервер {n} из {max}",
    'region_remaining': "Осталось {time}",
    'region_verified': "Подтверждено",
    'region_badge_manual': "Вручную",
    'region_badge_chain': "Цепочка",
    'region_geoip':
        "Базы IP могут указывать {country}. Некоторые сайты используют эти данные.",
    'region_change': "Выбрать другой регион",
    'region_clear_retry': "Выход по умолчанию и переподключение",
    'region_privacy':
        "При выборе страны приложение может одновременно связываться с Proton VPN и волонтёрскими серверами VPN Gate, даже если в итоге используется другой источник.",
    'region_chain_hint': "Включение отключит регион выхода WARP",
    'region_explain_title':
        "Напрямую к Cloudflare WARP, с выходом в выбранной стране",
    'region_explain_summary':
        "Временные серверы только помогают установить подключение и затем отключаются. Они никогда не передают ваш трафик.",
    'region_explain_more': "Как это работает",
    'region_step_setup':
        "Временный сервер (встроенный IPv6, Proton VPN или VPN Gate) открывает подключение WARP, чтобы Cloudflare назначил выход в этой стране.",
    'region_step_migrate':
        "После проверки страны выхода то же подключение WARP возвращается в вашу сеть и работает напрямую с официальной точкой подключения Cloudflare.",
    'region_step_release':
        "Затем временный сервер отключается. Дальше ваш трафик идёт только через WARP.",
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
        "Временные серверы открывают WARP в выбранной стране. После проверки выхода WARP подключается напрямую. Если выход не подтверждён, подключение останавливается. Действующие правила маршрутизации сохраняются.",
    'region_mode_manual_hint':
        "Расширенно: всегда использует один временный сервер для открытия WARP, без выбора страны. Показывается только местоположение сервера при подключении; итоговый выход WARP может быть в другом месте.",
  },
  'de': {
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
        "Testet verfügbare integrierte IPv6-, Proton-VPN- und VPN-Gate-Server parallel und behält die erste Verbindung, die im gewählten Land bestätigt wurde. Bis zu 5 Server in 120 Sekunden.",
    'region_direct': "Direkt mit diesem Server verbinden",
    'region_direct_warning':
        "Der Server sieht Ihre Netzwerkadresse. Für MASQUE deaktivieren.",
    'region_socks':
        "SOCKS5 benötigt UDP. Für lokale Proxys localhost angeben. SOCKS5-Passwörter werden unverschlüsselt gesendet.",
    'region_changed':
        "Die Einstellungen wurden geändert. Öffnen Sie die Seite erneut.",
    'region_disable':
        "WARP-Regionsbeschränkung deaktivieren und zur Proxy-Kette wechseln?",
    'region_no_nodes': "Derzeit sind in dieser Region keine Server verfügbar.",
    'region_failed': "Verbindung über den gewählten Server fehlgeschlagen.",
    'region_unverified':
        "WARP-Ausgangsregion nicht bestätigt. Die Verbindung wurde beendet.",
    'region_manual_hint':
        "Angezeigt wird nur die Region des temporären Servers beim Verbindungsaufbau. Der WARP-Ausgang kann woanders liegen.",
    'region_sources': "Serverquellen",
    'region_setup':
        "Richte Proton VPN ein oder lade die Serverliste von VPN Gate herunter. Eine vorherige Verbindung mit WARP kann die Registrierung und den Download erleichtern.",
    'region_get_gate': "Serverliste herunterladen",
    'region_unknown': "Region unbekannt",
    'region_observed': "Serverregion beim Verbindungsaufbau",
    'region_mode': "Ausgang",
    'region_default': "Standard (keine Region)",
    'region_default_hint':
        "WARP weist einen Ausgang anhand des Standorts deines Netzwerks zu. Es werden keine temporären Server verwendet.",
    'region_home_default': "Standardausgang",
    'region_current': "Aktueller Ausgang",
    'region_via': "Verbunden über {source}",
    'region_recent': "Zuletzt verwendet",
    'region_all': "Alle Länder und Regionen",
    'region_none_now': "Derzeit keine Server verfügbar",
    'region_switch_connected':
        "Die Auswahl verbindet sofort neu. Für ein Land dauert das Finden und Prüfen des Ausgangs bis zu 2 Minuten, währenddessen pausiert der WARP-Verkehr. Kann er nicht bestätigt werden, endet die Verbindung.",
    'region_switch_idle':
        "Deine Auswahl wird sofort gespeichert und beim Verbinden verwendet.",
    'region_switch_chain':
        "Eine Region zu wählen schaltet den Kettenproxy aus. Seine Einstellungen bleiben erhalten.",
    'region_more': "Weitere Optionen",
    'region_more_hint':
        "Einen bestimmten Server wählen oder Serverquellen verwalten",
    'region_locked':
        "Warte, bis die Verbindungsänderung abgeschlossen ist, oder trenne zuerst die Verbindung.",
    'region_next': "Nächste Verbindung",
    'region_searching': "Suche Ausgang in {country}",
    'region_attempt': "Server {n} von {max}",
    'region_remaining': "Noch {time}",
    'region_verified': "Bestätigt",
    'region_badge_manual': "Manuell",
    'region_badge_chain': "Kette",
    'region_geoip':
        "IP-Datenbanken können {country} anzeigen. Manche Websites verwenden das.",
    'region_change': "Andere Region wählen",
    'region_clear_retry': "Standardausgang verwenden und neu verbinden",
    'region_privacy':
        "Bei der Länderwahl können Proton VPN und ehrenamtliche VPN-Gate-Server gleichzeitig kontaktiert werden, auch wenn am Ende eine andere Quelle genutzt wird.",
    'region_chain_hint': "Einschalten schaltet die WARP-Ausgangsregion aus",
    'region_explain_title':
        "Direkt zu Cloudflare WARP, mit Ausgang im gewählten Land",
    'region_explain_summary':
        "Temporäre Server helfen nur beim Verbindungsaufbau und trennen sich dann. Sie transportieren nie deinen Datenverkehr.",
    'region_explain_more': "So funktioniert es",
    'region_step_setup':
        "Ein temporärer Server (integriertes IPv6, Proton VPN oder VPN Gate) öffnet die WARP-Verbindung, damit Cloudflare einen Ausgang in diesem Land zuweist.",
    'region_step_migrate':
        "Nach der Prüfung des Ausgangslands wechselt dieselbe WARP-Verbindung zurück in dein Netzwerk und spricht direkt mit dem offiziellen Cloudflare-Endpunkt.",
    'region_step_release':
        "Der temporäre Server wird dann getrennt. Danach läuft dein Datenverkehr nur noch über WARP.",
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
        "Temporäre Server öffnen WARP im gewählten Land. Nach der Prüfung des Ausgangs verbindet sich WARP direkt. Kann er nicht bestätigt werden, endet die Verbindung. Bestehende Routing-Regeln gelten weiter.",
    'region_mode_manual_hint':
        "Erweitert: Öffnet WARP immer über einen bestimmten temporären Server, ohne Land. Angezeigt wird nur der Standort des Servers beim Verbindungsaufbau; der endgültige WARP-Ausgang kann woanders liegen.",
  },
  'fa': {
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
        "سرورهای موجود IPv6 داخلی، Proton VPN و VPN Gate را هم‌زمان امتحان می‌کند و نخستین اتصالی را که در کشور انتخابی تأیید شود نگه می‌دارد. حداکثر ۵ سرور در ۱۲۰ ثانیه.",
    'region_direct': "اتصال مستقیم به این سرور",
    'region_direct_warning':
        "سرور نشانی شبکه شما را می‌بیند. برای استفاده از MASQUE این گزینه را خاموش کنید.",
    'region_socks':
        "SOCKS5 به UDP نیاز دارد. برای پراکسی محلی از localhost استفاده کنید. گذرواژه SOCKS5 بدون رمزگذاری فرستاده می‌شود.",
    'region_changed': "تنظیمات تغییر کرد. صفحه را دوباره باز کنید.",
    'region_disable':
        "محدودیت منطقه WARP برداشته و از پراکسی زنجیره‌ای استفاده شود؟",
    'region_no_nodes': "در حال حاضر سروری در این منطقه در دسترس نیست.",
    'region_failed': "اتصال از طریق سرور انتخابی انجام نشد.",
    'region_unverified': "منطقه خروجی WARP تأیید نشد. اتصال متوقف شد.",
    'region_manual_hint':
        "فقط منطقهٔ سرور موقت در زمان اتصال نمایش داده می‌شود. خروجی نهایی WARP ممکن است در منطقهٔ دیگری باشد.",
    'region_sources': "منابع سرور",
    'region_setup':
        "برای ادامه، Proton VPN را راه‌اندازی کنید یا فهرست سرورهای VPN Gate را بگیرید. اتصال اولیه به WARP می‌تواند ثبت‌نام و دریافت فهرست را آسان‌تر کند.",
    'region_get_gate': "دریافت فهرست سرورها",
    'region_unknown': "منطقه نامشخص",
    'region_observed': "منطقهٔ سرور هنگام اتصال",
    'region_mode': "خروجی",
    'region_default': "پیش‌فرض (بدون منطقه)",
    'region_default_hint':
        "WARP بر اساس مکان شبکه شما خروجی اختصاص می‌دهد. از سرور موقت استفاده نمی‌شود.",
    'region_home_default': "خروجی پیش‌فرض",
    'region_current': "خروجی فعلی",
    'region_via': "متصل از طریق {source}",
    'region_recent': "اخیر",
    'region_all': "همه کشورها و مناطق",
    'region_none_now': "اکنون سروری در دسترس نیست",
    'region_switch_connected':
        "انتخاب، بلافاصله دوباره متصل می‌شود. برای یک کشور، یافتن و تأیید خروجی تا ۲ دقیقه طول می‌کشد و ترافیک WARP در این مدت متوقف است. اگر تأیید نشود، اتصال متوقف می‌شود.",
    'region_switch_idle':
        "انتخاب شما همین حالا ذخیره می‌شود و هنگام اتصال به کار می‌رود.",
    'region_switch_chain':
        "انتخاب منطقه پروکسی زنجیره‌ای را خاموش می‌کند. تنظیمات آن حفظ می‌شود.",
    'region_more': "گزینه‌های بیشتر",
    'region_more_hint': "انتخاب سرور مشخص یا مدیریت منابع سرور",
    'region_locked':
        "صبر کنید تا تغییر اتصال تمام شود یا ابتدا اتصال را قطع کنید.",
    'region_next': "اتصال بعدی",
    'region_searching': "در حال یافتن خروجی در {country}",
    'region_attempt': "سرور {n} از {max}",
    'region_remaining': "{time} باقی مانده",
    'region_verified': "تأییدشده",
    'region_badge_manual': "دستی",
    'region_badge_chain': "زنجیره‌ای",
    'region_geoip':
        "پایگاه‌های داده IP ممکن است {country} را نشان دهند. برخی سایت‌ها از آن استفاده می‌کنند.",
    'region_change': "انتخاب منطقه دیگر",
    'region_clear_retry': "استفاده از خروجی پیش‌فرض و اتصال دوباره",
    'region_privacy':
        "با انتخاب کشور، ممکن است هم‌زمان با Proton VPN و سرورهای داوطلب VPN Gate تماس گرفته شود، حتی اگر در نهایت منبع دیگری استفاده شود.",
    'region_chain_hint': "روشن کردن، منطقه خروجی WARP را خاموش می‌کند",
    'region_explain_title':
        "اتصال مستقیم به Cloudflare WARP، با خروجی در کشور انتخابی",
    'region_explain_summary':
        "سرورهای موقت فقط به برقراری اتصال کمک می‌کنند و سپس قطع می‌شوند. آن‌ها هرگز ترافیک شما را منتقل نمی‌کنند.",
    'region_explain_more': "نحوه کار",
    'region_step_setup':
        "یک سرور موقت (IPv6 داخلی، Proton VPN یا VPN Gate) اتصال WARP را باز می‌کند تا Cloudflare خروجی آن کشور را اختصاص دهد.",
    'region_step_migrate':
        "پس از تأیید کشور خروجی، همان اتصال WARP به شبکه شما برمی‌گردد و مستقیم با نقطه پایانی رسمی Cloudflare کار می‌کند.",
    'region_step_release':
        "سپس سرور موقت قطع می‌شود و از آن پس ترافیک شما فقط از WARP عبور می‌کند.",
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
        "سرورهای موقت، WARP را در کشور انتخابی باز می‌کنند. پس از تأیید خروجی، WARP مستقیم متصل می‌شود. اگر تأیید نشود، اتصال متوقف می‌شود. قوانین مسیریابی فعلی همچنان اعمال می‌شوند.",
    'region_mode_manual_hint':
        "پیشرفته: بدون انتخاب کشور، همیشه از یک سرور موقت برای باز کردن WARP استفاده می‌کند. فقط مکان سرور در زمان اتصال نمایش داده می‌شود؛ خروجی نهایی WARP ممکن است جای دیگری باشد.",
  },
  'ar': {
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
        "يجرّب بالتوازي خوادم IPv6 المدمجة وProton VPN وVPN Gate المتاحة، ويحتفظ بأول اتصال يُتحقَّق منه في الدولة المختارة. حتى 5 خوادم خلال 120 ثانية.",
    'region_direct': "اتصال مباشر بهذا الخادم",
    'region_direct_warning':
        "سيرى الخادم عنوان شبكتك. عطّل الخيار لاستخدام MASQUE.",
    'region_socks':
        "يتطلب SOCKS5 بروتوكول UDP. استخدم localhost للوكيل المحلي. تُرسل كلمات مرور SOCKS5 دون تشفير.",
    'region_changed': "تغيّرت الإعدادات. افتح الصفحة مجددًا.",
    'region_disable': "إلغاء تقييد منطقة WARP والتبديل إلى سلسلة الوكلاء؟",
    'region_no_nodes': "لا توجد خوادم متاحة حاليًا في هذه المنطقة.",
    'region_failed': "تعذر الاتصال عبر الخادم المحدد.",
    'region_unverified': "تعذر التحقق من منطقة خروج WARP. توقف الاتصال.",
    'region_manual_hint':
        "تُعرض منطقة الخادم المؤقت عند الاتصال فقط. قد يكون مخرج WARP النهائي في منطقة أخرى.",
    'region_sources': "مصادر الخوادم",
    'region_setup':
        "أعدّ Proton VPN أو نزّل قائمة خوادم VPN Gate للمتابعة. قد يساعد الاتصال أولًا بشبكة WARP في التسجيل والتنزيل.",
    'region_get_gate': "تنزيل قائمة الخوادم",
    'region_unknown': "المنطقة غير معروفة",
    'region_observed': "منطقة الخادم عند الاتصال",
    'region_mode': "الخروج",
    'region_default': "افتراضي (بلا منطقة)",
    'region_default_hint':
        "يخصص WARP مخرجًا حسب موقع شبكتك. لا تُستخدم خوادم مؤقتة.",
    'region_home_default': "المخرج الافتراضي",
    'region_current': "المخرج الحالي",
    'region_via': "متصل عبر {source}",
    'region_recent': "الأخيرة",
    'region_all': "كل الدول والمناطق",
    'region_none_now': "لا توجد خوادم متاحة الآن",
    'region_switch_connected':
        "يعيد الاختيار الاتصال فورًا. في حالة الدولة، يستغرق العثور على المخرج والتحقق منه حتى دقيقتين مع إيقاف حركة WARP مؤقتًا. إذا تعذّر التحقق، يتوقف الاتصال.",
    'region_switch_idle': "يُحفظ اختيارك الآن ويُستخدم عند الاتصال.",
    'region_switch_chain':
        "اختيار منطقة يوقف الوكيل المتسلسل. تبقى إعداداته محفوظة.",
    'region_more': "خيارات إضافية",
    'region_more_hint': "اختيار خادم محدد أو إدارة مصادر الخوادم",
    'region_locked': "انتظر حتى ينتهي تغيير الاتصال أو افصل الاتصال أولًا.",
    'region_next': "الاتصال التالي",
    'region_searching': "جارٍ البحث عن مخرج في {country}",
    'region_attempt': "الخادم {n} من {max}",
    'region_remaining': "متبقٍ {time}",
    'region_verified': "تم التحقق",
    'region_badge_manual': "يدوي",
    'region_badge_chain': "متسلسل",
    'region_geoip':
        "قد تُظهر قواعد بيانات IP ‏{country}، وتعتمد بعض المواقع على ذلك.",
    'region_change': "اختيار منطقة أخرى",
    'region_clear_retry': "استخدام المخرج الافتراضي وإعادة الاتصال",
    'region_privacy':
        "عند اختيار دولة، قد يتم الاتصال بخوادم Proton VPN وخوادم VPN Gate التطوعية في الوقت نفسه، حتى لو استُخدم مصدر آخر في النهاية.",
    'region_chain_hint': "تشغيله يوقف منطقة خروج WARP",
    'region_explain_title':
        "اتصال مباشر بـ Cloudflare WARP، مع مخرج في الدولة التي تختارها",
    'region_explain_summary':
        "تساعد الخوادم المؤقتة فقط في إنشاء الاتصال ثم تنقطع، ولا تنقل حركة مرورك أبدًا.",
    'region_explain_more': "طريقة العمل",
    'region_step_setup':
        "يفتح خادم مؤقت (IPv6 المدمج أو Proton VPN أو VPN Gate) اتصال WARP لكي تخصص Cloudflare مخرجًا في تلك الدولة.",
    'region_step_migrate':
        "بعد التحقق من دولة المخرج، يعود اتصال WARP نفسه إلى شبكتك ويتواصل مباشرة مع نقطة النهاية الرسمية لـ Cloudflare.",
    'region_step_release':
        "ثم يُفصل الخادم المؤقت، وبعدها تمر حركة مرورك عبر WARP فقط.",
    'region_vs_chain': "مقارنةً بالوكيل المتسلسل",
    'region_vs_speed':
        "أسرع وبزمن انتقال أقل: لا يعيد أي خادم تابع لجهة خارجية توجيه حركة مرورك.",
    'region_vs_privacy':
        "خصوصية أكبر: يُوصَل إلى الخوادم المؤقتة عبر WARP افتراضيًا، فلا ترى عنوان IP الحقيقي ولا حركة مرورك اللاحقة.",
    'region_vs_security':
        "أمان أكبر: تخرج حركة مرورك عبر Cloudflare WARP وليس عبر خادم جهة خارجية.",
    'region_servers_count': "الخوادم المؤقتة: {n}",
    'region_ipv6': "IPv6 المدمج",
    'region_entry_hint': "يبقى على WARP ويغيّر دولة المخرج فقط",
    'region_mode_off': "افتراضي",
    'region_mode_smart': "دولة",
    'region_mode_manual': "خادم",
    'region_mode_smart_hint':
        "تفتح خوادم مؤقتة اتصال WARP في الدولة المختارة. بعد التحقق من المخرج يتصل WARP مباشرة. إذا تعذّر التحقق، يتوقف الاتصال. تبقى قواعد التوجيه الحالية سارية.",
    'region_mode_manual_hint':
        "متقدم: يستخدم دائمًا خادمًا مؤقتًا واحدًا لفتح WARP دون اختيار دولة. يُعرض موقع الخادم عند الاتصال فقط، وقد يكون مخرج WARP النهائي في مكان آخر.",
  },
  'id': {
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
        "Mencoba server IPv6 bawaan, Proton VPN, dan VPN Gate yang tersedia secara paralel, lalu memakai koneksi pertama yang terverifikasi di negara pilihan. Hingga 5 server dalam 120 detik.",
    'region_direct': "Hubungkan langsung ke server ini",
    'region_direct_warning':
        "Server dapat melihat alamat jaringan Anda. Nonaktifkan untuk menggunakan MASQUE.",
    'region_socks':
        "SOCKS5 memerlukan UDP. Gunakan localhost untuk proksi lokal. Kata sandi SOCKS5 dikirim tanpa enkripsi.",
    'region_changed': "Setelan berubah. Buka kembali halaman ini.",
    'region_disable':
        "Nonaktifkan pembatasan wilayah WARP dan gunakan rantai proksi?",
    'region_no_nodes':
        "Saat ini tidak ada server yang tersedia di wilayah ini.",
    'region_failed': "Tidak dapat terhubung melalui server pilihan.",
    'region_unverified':
        "Wilayah keluar WARP tidak dapat diverifikasi. Koneksi dihentikan.",
    'region_manual_hint':
        "Hanya wilayah server saat terhubung yang ditampilkan. Keluaran akhir WARP mungkin berada di wilayah lain.",
    'region_sources': "Sumber server",
    'region_setup':
        "Siapkan Proton VPN atau unduh daftar server VPN Gate. Menghubungkan WARP terlebih dahulu dapat mempermudah pendaftaran dan pengunduhan.",
    'region_get_gate': "Unduh daftar server",
    'region_unknown': "Wilayah tidak diketahui",
    'region_observed': "Wilayah server saat terhubung",
    'region_mode': "Keluar",
    'region_default': "Default (tanpa wilayah)",
    'region_default_hint':
        "WARP menetapkan titik keluar berdasarkan lokasi jaringan Anda. Server sementara tidak digunakan.",
    'region_home_default': "Titik keluar default",
    'region_current': "Titik keluar saat ini",
    'region_via': "Terhubung melalui {source}",
    'region_recent': "Terbaru",
    'region_all': "Semua negara dan wilayah",
    'region_none_now': "Tidak ada server yang tersedia saat ini",
    'region_switch_connected':
        "Memilih akan langsung menyambung ulang. Untuk negara, mencari dan memverifikasi titik keluar memerlukan hingga 2 menit dan menjeda lalu lintas WARP. Jika tidak dapat diverifikasi, koneksi dihentikan.",
    'region_switch_idle':
        "Pilihan Anda langsung disimpan dan dipakai saat Anda terhubung.",
    'region_switch_chain':
        "Memilih wilayah akan menonaktifkan proksi berantai. Pengaturannya tetap disimpan.",
    'region_more': "Opsi lainnya",
    'region_more_hint': "Pilih server tertentu atau kelola sumber server",
    'region_locked':
        "Tunggu hingga perubahan koneksi selesai, atau putuskan koneksi terlebih dahulu.",
    'region_next': "Koneksi berikutnya",
    'region_searching': "Mencari titik keluar di {country}",
    'region_attempt': "Server {n} dari {max}",
    'region_remaining': "Sisa {time}",
    'region_verified': "Terverifikasi",
    'region_badge_manual': "Manual",
    'region_badge_chain': "Berantai",
    'region_geoip':
        "Basis data IP mungkin mencantumkan {country}. Beberapa situs menggunakannya.",
    'region_change': "Pilih wilayah lain",
    'region_clear_retry': "Gunakan titik keluar default dan sambungkan ulang",
    'region_privacy':
        "Saat memilih negara, aplikasi dapat menghubungi Proton VPN dan server sukarelawan VPN Gate secara bersamaan, meskipun sumber lain yang akhirnya dipakai.",
    'region_chain_hint':
        "Mengaktifkan ini akan menonaktifkan wilayah keluar WARP",
    'region_explain_title':
        "Langsung ke Cloudflare WARP, dengan titik keluar di negara pilihan",
    'region_explain_summary':
        "Server sementara hanya membantu membuat koneksi, lalu terputus. Server ini tidak pernah membawa lalu lintas Anda.",
    'region_explain_more': "Cara kerja",
    'region_step_setup':
        "Server sementara (IPv6 bawaan, Proton VPN, atau VPN Gate) membuka koneksi WARP agar Cloudflare memberikan titik keluar di negara itu.",
    'region_step_migrate':
        "Setelah negara titik keluar diverifikasi, koneksi WARP yang sama kembali ke jaringan Anda dan berkomunikasi langsung dengan endpoint resmi Cloudflare.",
    'region_step_release':
        "Server sementara lalu diputus. Setelah itu, lalu lintas Anda hanya melewati WARP.",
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
        "Tetap di WARP dan hanya mengganti negara titik keluar",
    'region_mode_off': "Default",
    'region_mode_smart': "Negara",
    'region_mode_manual': "Server",
    'region_mode_smart_hint':
        "Server sementara membuka WARP di negara pilihan. Setelah titik keluar diverifikasi, WARP terhubung langsung. Jika tidak dapat diverifikasi, koneksi dihentikan. Aturan perutean yang ada tetap berlaku.",
    'region_mode_manual_hint':
        "Lanjutan: selalu memakai satu server sementara untuk membuka WARP, tanpa memilih negara. Hanya lokasi server saat terhubung yang ditampilkan; titik keluar WARP akhir bisa berada di tempat lain.",
  },
  'it': {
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
        "Prova in parallelo i server IPv6 integrati, Proton VPN e VPN Gate disponibili e mantiene la prima connessione verificata nel paese scelto. Fino a 5 server in 120 secondi.",
    'region_direct': "Connessione diretta al server",
    'region_direct_warning':
        "Il server vedrà il tuo indirizzo di rete. Disattiva per usare MASQUE.",
    'region_socks':
        "SOCKS5 richiede UDP. Per un proxy locale usa localhost. Le password SOCKS5 vengono inviate in chiaro.",
    'region_changed': "Le impostazioni sono cambiate. Riapri questa pagina.",
    'region_disable':
        "Disattivare il vincolo di area WARP e passare alla catena di proxy?",
    'region_no_nodes':
        "Nessun server attualmente disponibile in questa regione.",
    'region_failed': "Connessione tramite il server scelto non riuscita.",
    'region_unverified':
        "Impossibile verificare l’area di uscita WARP. Connessione interrotta.",
    'region_manual_hint':
        "Viene mostrata solo la regione del server al momento della connessione. L’uscita WARP finale può trovarsi altrove.",
    'region_sources': "Origini dei server",
    'region_setup':
        "Configura Proton VPN o scarica l’elenco dei server VPN Gate per continuare. Connettersi prima a WARP può facilitare la registrazione e il download.",
    'region_get_gate': "Scarica elenco server",
    'region_unknown': "Regione sconosciuta",
    'region_observed': "Regione del server alla connessione",
    'region_mode': "Uscita",
    'region_default': "Predefinita (nessuna regione)",
    'region_default_hint':
        "WARP assegna un’uscita in base alla posizione della tua rete. Non si usano server temporanei.",
    'region_home_default': "Uscita predefinita",
    'region_current': "Uscita attuale",
    'region_via': "Connesso tramite {source}",
    'region_recent': "Recenti",
    'region_all': "Tutti i paesi e le regioni",
    'region_none_now': "Nessun server disponibile al momento",
    'region_switch_connected':
        "La scelta riconnette subito. Per un paese, trovare e verificare l’uscita richiede fino a 2 minuti e mette in pausa il traffico WARP. Se non può essere verificata, la connessione si interrompe.",
    'region_switch_idle':
        "La scelta viene salvata subito e usata quando ti connetti.",
    'region_switch_chain':
        "Scegliere una regione disattiva il proxy a catena. Le sue impostazioni vengono mantenute.",
    'region_more': "Altre opzioni",
    'region_more_hint':
        "Scegli un server specifico o gestisci le origini dei server",
    'region_locked':
        "Attendi il completamento della modifica della connessione oppure disconnettiti prima.",
    'region_next': "Prossima connessione",
    'region_searching': "Ricerca di un’uscita in {country}",
    'region_attempt': "Server {n} di {max}",
    'region_remaining': "Rimangono {time}",
    'region_verified': "Verificata",
    'region_badge_manual': "Manuale",
    'region_badge_chain': "Catena",
    'region_geoip':
        "I database IP potrebbero indicare {country}. Alcuni siti usano questo dato.",
    'region_change': "Scegli un’altra regione",
    'region_clear_retry': "Usa l’uscita predefinita e riconnetti",
    'region_privacy':
        "Scegliendo un paese, si possono contattare contemporaneamente Proton VPN e server volontari di VPN Gate, anche se alla fine viene usata un’altra fonte.",
    'region_chain_hint': "Attivarlo disattiva l’area di uscita WARP",
    'region_explain_title':
        "Direttamente a Cloudflare WARP, con uscita nel paese scelto",
    'region_explain_summary':
        "I server temporanei aiutano solo a stabilire la connessione e poi si disconnettono. Non trasportano mai il tuo traffico.",
    'region_explain_more': "Come funziona",
    'region_step_setup':
        "Un server temporaneo (IPv6 integrato, Proton VPN o VPN Gate) apre la connessione WARP, così Cloudflare assegna un’uscita in quel paese.",
    'region_step_migrate':
        "Verificato il paese di uscita, la stessa connessione WARP torna sulla tua rete e comunica direttamente con l’endpoint ufficiale di Cloudflare.",
    'region_step_release':
        "Il server temporaneo viene poi disconnesso. Da lì in avanti, il tuo traffico passa solo da WARP.",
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
        "Server temporanei aprono WARP nel paese scelto. Dopo la verifica dell’uscita, WARP si connette direttamente. Se non può essere verificata, la connessione si interrompe. Le regole di instradamento esistenti restano valide.",
    'region_mode_manual_hint':
        "Avanzato: usa sempre un server temporaneo per aprire WARP, senza scegliere un paese. Viene mostrata solo la posizione del server durante la connessione; l’uscita WARP finale può trovarsi altrove.",
  },
  'pl': {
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
        "Równolegle próbuje dostępnych wbudowanych serwerów IPv6, Proton VPN i VPN Gate i zachowuje pierwsze połączenie potwierdzone w wybranym kraju. Do 5 serwerów w 120 sekund.",
    'region_direct': "Połącz z serwerem bezpośrednio",
    'region_direct_warning':
        "Serwer zobaczy Twój adres sieciowy. Wyłącz, aby używać MASQUE.",
    'region_socks':
        "SOCKS5 wymaga UDP. Dla lokalnego proxy wpisz localhost. Hasła SOCKS5 są przesyłane bez szyfrowania.",
    'region_changed': "Ustawienia uległy zmianie. Otwórz stronę ponownie.",
    'region_disable':
        "Wyłączyć ograniczenie regionu WARP i przejść na łańcuch proxy?",
    'region_no_nodes': "Obecnie w tym regionie nie ma dostępnych serwerów.",
    'region_failed': "Połączenie przez wybrany serwer nie powiodło się.",
    'region_unverified':
        "Nie można potwierdzić regionu wyjścia WARP. Połączenie przerwano.",
    'region_manual_hint':
        "Wyświetlany jest tylko region serwera w chwili łączenia. Końcowe wyjście WARP może znajdować się w innym regionie.",
    'region_sources': "Źródła serwerów",
    'region_setup':
        "Skonfiguruj Proton VPN lub pobierz listę serwerów VPN Gate. Wcześniejsze połączenie z WARP może ułatwić rejestrację i pobieranie.",
    'region_get_gate': "Pobierz listę serwerów",
    'region_unknown': "Nieznany region",
    'region_observed': "Region serwera podczas łączenia",
    'region_mode': "Wyjście",
    'region_default': "Domyślne (bez regionu)",
    'region_default_hint':
        "WARP przydziela wyjście na podstawie lokalizacji Twojej sieci. Serwery tymczasowe nie są używane.",
    'region_home_default': "Domyślne wyjście",
    'region_current': "Bieżące wyjście",
    'region_via': "Połączono przez {source}",
    'region_recent': "Ostatnie",
    'region_all': "Wszystkie kraje i regiony",
    'region_none_now': "Obecnie brak dostępnych serwerów",
    'region_switch_connected':
        "Wybór od razu ponownie łączy. Dla kraju znalezienie i potwierdzenie wyjścia trwa do 2 minut, a ruch WARP jest w tym czasie wstrzymany. Jeśli nie da się go potwierdzić, połączenie zostaje przerwane.",
    'region_switch_idle':
        "Wybór zostaje zapisany od razu i użyty przy łączeniu.",
    'region_switch_chain':
        "Wybranie regionu wyłącza proxy łańcuchowe. Jego ustawienia zostają zachowane.",
    'region_more': "Więcej opcji",
    'region_more_hint':
        "Wybierz określony serwer lub zarządzaj źródłami serwerów",
    'region_locked':
        "Poczekaj na zakończenie zmiany połączenia albo najpierw się rozłącz.",
    'region_next': "Następne połączenie",
    'region_searching': "Szukanie wyjścia: {country}",
    'region_attempt': "Serwer {n} z {max}",
    'region_remaining': "Zostało {time}",
    'region_verified': "Potwierdzone",
    'region_badge_manual': "Ręcznie",
    'region_badge_chain': "Łańcuch",
    'region_geoip':
        "Bazy danych IP mogą wskazywać {country}. Niektóre witryny z tego korzystają.",
    'region_change': "Wybierz inny region",
    'region_clear_retry': "Użyj domyślnego wyjścia i połącz ponownie",
    'region_privacy':
        "Przy wyborze kraju aplikacja może jednocześnie łączyć się z Proton VPN i wolontariackimi serwerami VPN Gate, nawet jeśli ostatecznie zostanie użyte inne źródło.",
    'region_chain_hint': "Włączenie wyłącza region wyjścia WARP",
    'region_explain_title':
        "Bezpośrednio do Cloudflare WARP, z wyjściem w wybranym kraju",
    'region_explain_summary':
        "Serwery tymczasowe tylko pomagają nawiązać połączenie, a potem się rozłączają. Nigdy nie przenoszą Twojego ruchu.",
    'region_explain_more': "Jak to działa",
    'region_step_setup':
        "Serwer tymczasowy (wbudowane IPv6, Proton VPN lub VPN Gate) otwiera połączenie WARP, aby Cloudflare przydzielił wyjście w tym kraju.",
    'region_step_migrate':
        "Po potwierdzeniu kraju wyjścia to samo połączenie WARP wraca do Twojej sieci i komunikuje się bezpośrednio z oficjalnym punktem końcowym Cloudflare.",
    'region_step_release':
        "Serwer tymczasowy zostaje potem rozłączony. Od tej chwili Twój ruch przechodzi tylko przez WARP.",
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
        "Serwery tymczasowe otwierają WARP w wybranym kraju. Po potwierdzeniu wyjścia WARP łączy się bezpośrednio. Jeśli nie można go potwierdzić, połączenie zostaje przerwane. Istniejące reguły routingu nadal obowiązują.",
    'region_mode_manual_hint':
        "Zaawansowane: zawsze używa jednego serwera tymczasowego do otwarcia WARP, bez wyboru kraju. Widać tylko lokalizację serwera przy łączeniu; końcowe wyjście WARP może być gdzie indziej.",
  },
  'th': {
    'region_title': "ภูมิภาคขาออกของ WARP",
    'region_intro':
        "ระบบจะตัดการเชื่อมต่อเซิร์ฟเวอร์ชั่วคราวเมื่อเชื่อมต่อ WARP สำเร็จ กฎการกำหนดเส้นทางเดิมยังมีผล",
    'region_transport':
        "ใช้การเชื่อมต่อ HTTP/3 CONNECT-IP หนึ่งรายการชั่วคราว โดยคงการตั้งค่าที่บันทึกไว้",
    'region_dns': "แปลงชื่อผ่าน WARP",
    'region_choose': "เลือกประเทศหรือภูมิภาค",
    'region_helper': "เซิร์ฟเวอร์ชั่วคราว",
    'region_manual': "เลือกเซิร์ฟเวอร์",
    'region_automatic':
        "ลองเซิร์ฟเวอร์ IPv6 ในตัว, Proton VPN และ VPN Gate ที่ใช้ได้พร้อมกัน แล้วใช้การเชื่อมต่อแรกที่ยืนยันได้ในประเทศที่เลือก สูงสุด 5 เซิร์ฟเวอร์ภายใน 120 วินาที",
    'region_direct': "เชื่อมต่อเซิร์ฟเวอร์นี้โดยตรง",
    'region_direct_warning':
        "เซิร์ฟเวอร์จะเห็นที่อยู่เครือข่ายของคุณ ปิดตัวเลือกนี้เพื่อใช้ MASQUE",
    'region_socks':
        "SOCKS5 ต้องรองรับ UDP ใช้ localhost สำหรับพร็อกซีในเครื่อง รหัสผ่าน SOCKS5 จะถูกส่งโดยไม่เข้ารหัส",
    'region_changed': "การตั้งค่าเปลี่ยนไป โปรดเปิดหน้านี้อีกครั้ง",
    'region_disable':
        "ปิดข้อจำกัดภูมิภาคของ WARP แล้วสลับไปใช้พร็อกซีแบบลูกโซ่หรือไม่",
    'region_no_nodes': "ไม่มีเซิร์ฟเวอร์ที่ใช้ได้ในภูมิภาคนี้ในขณะนี้",
    'region_failed': "เชื่อมต่อผ่านเซิร์ฟเวอร์ที่เลือกไม่ได้",
    'region_unverified':
        "ยืนยันภูมิภาคขาออกของ WARP ไม่ได้ จึงหยุดการเชื่อมต่อ",
    'region_manual_hint':
        "แสดงเฉพาะภูมิภาคของเซิร์ฟเวอร์ชั่วคราวขณะเชื่อมต่อ ทางออกสุดท้ายของ WARP อาจอยู่ในภูมิภาคอื่น",
    'region_sources': "แหล่งเซิร์ฟเวอร์",
    'region_setup':
        "ตั้งค่า Proton VPN หรือดาวน์โหลดรายชื่อเซิร์ฟเวอร์ VPN Gate เพื่อดำเนินการต่อ การเชื่อมต่อ WARP ก่อนอาจช่วยให้ลงทะเบียนและดาวน์โหลดได้ง่ายขึ้น",
    'region_get_gate': "ดาวน์โหลดรายชื่อเซิร์ฟเวอร์",
    'region_unknown': "ไม่ทราบภูมิภาค",
    'region_observed': "ภูมิภาคของเซิร์ฟเวอร์ขณะเชื่อมต่อ",
    'region_mode': "ขาออก",
    'region_default': "ค่าเริ่มต้น (ไม่ระบุภูมิภาค)",
    'region_default_hint':
        "WARP กำหนดจุดขาออกตามตำแหน่งเครือข่ายของคุณ ไม่ใช้เซิร์ฟเวอร์ชั่วคราว",
    'region_home_default': "จุดขาออกเริ่มต้น",
    'region_current': "จุดขาออกปัจจุบัน",
    'region_via': "เชื่อมต่อผ่าน {source}",
    'region_recent': "ล่าสุด",
    'region_all': "ทุกประเทศและภูมิภาค",
    'region_none_now': "ขณะนี้ไม่มีเซิร์ฟเวอร์ที่ใช้ได้",
    'region_switch_connected':
        "การเลือกจะเชื่อมต่อใหม่ทันที สำหรับประเทศ การค้นหาและยืนยันจุดขาออกใช้เวลาสูงสุด 2 นาที และระหว่างนั้นข้อมูล WARP จะหยุดชั่วคราว หากยืนยันไม่ได้ การเชื่อมต่อจะหยุด",
    'region_switch_idle': "บันทึกตัวเลือกทันทีและใช้เมื่อคุณเชื่อมต่อ",
    'region_switch_chain':
        "การเลือกภูมิภาคจะปิดพร็อกซีแบบลูกโซ่ โดยยังเก็บการตั้งค่าไว้",
    'region_more': "ตัวเลือกเพิ่มเติม",
    'region_more_hint': "ระบุเซิร์ฟเวอร์หรือจัดการแหล่งเซิร์ฟเวอร์",
    'region_locked':
        "โปรดรอให้การเปลี่ยนการเชื่อมต่อเสร็จสิ้น หรือยกเลิกการเชื่อมต่อก่อน",
    'region_next': "การเชื่อมต่อครั้งถัดไป",
    'region_searching': "กำลังค้นหาจุดขาออกใน {country}",
    'region_attempt': "เซิร์ฟเวอร์ {n}/{max}",
    'region_remaining': "เหลือ {time}",
    'region_verified': "ยืนยันแล้ว",
    'region_badge_manual': "ด้วยตนเอง",
    'region_badge_chain': "ลูกโซ่",
    'region_geoip':
        "ฐานข้อมูล IP อาจแสดงเป็น {country} และบางเว็บไซต์ใช้ข้อมูลนี้",
    'region_change': "เลือกภูมิภาคอื่น",
    'region_clear_retry': "ใช้จุดขาออกเริ่มต้นแล้วเชื่อมต่อใหม่",
    'region_privacy':
        "เมื่อเลือกประเทศ แอปอาจติดต่อ Proton VPN และเซิร์ฟเวอร์อาสาสมัครของ VPN Gate พร้อมกัน แม้สุดท้ายจะใช้แหล่งอื่น",
    'region_chain_hint': "การเปิดจะปิดภูมิภาคขาออกของ WARP",
    'region_explain_title':
        "เชื่อมต่อ Cloudflare WARP โดยตรง พร้อมจุดขาออกในประเทศที่เลือก",
    'region_explain_summary':
        "เซิร์ฟเวอร์ชั่วคราวช่วยแค่ตั้งค่าการเชื่อมต่อแล้วตัดการเชื่อมต่อ และไม่เคยรับส่งข้อมูลของคุณ",
    'region_explain_more': "วิธีการทำงาน",
    'region_step_setup':
        "เซิร์ฟเวอร์ชั่วคราว (IPv6 ในตัว, Proton VPN หรือ VPN Gate) เปิดการเชื่อมต่อ WARP เพื่อให้ Cloudflare กำหนดจุดขาออกในประเทศนั้น",
    'region_step_migrate':
        "หลังยืนยันประเทศขาออกแล้ว การเชื่อมต่อ WARP เดิมจะย้ายกลับมายังเครือข่ายของคุณและเชื่อมต่อกับปลายทางทางการของ Cloudflare โดยตรง",
    'region_step_release':
        "จากนั้นเซิร์ฟเวอร์ชั่วคราวจะถูกตัด และข้อมูลของคุณจะผ่าน WARP เท่านั้น",
    'region_vs_chain': "เมื่อเทียบกับพร็อกซีแบบลูกโซ่",
    'region_vs_speed':
        "เร็วกว่าและหน่วงน้อยกว่า: ไม่มีเซิร์ฟเวอร์บุคคลที่สามส่งต่อข้อมูลของคุณ",
    'region_vs_privacy':
        "เป็นส่วนตัวกว่า: เข้าถึงเซิร์ฟเวอร์ชั่วคราวผ่าน WARP เป็นค่าเริ่มต้น จึงไม่เห็น IP จริงและข้อมูลภายหลังของคุณ",
    'region_vs_security':
        "ปลอดภัยกว่า: ข้อมูลของคุณออกทาง Cloudflare WARP ไม่ใช่เซิร์ฟเวอร์บุคคลที่สาม",
    'region_servers_count': "เซิร์ฟเวอร์ชั่วคราว: {n}",
    'region_ipv6': "IPv6 ในตัว",
    'region_entry_hint': "ยังคงใช้ WARP และเปลี่ยนเฉพาะประเทศขาออก",
    'region_mode_off': "ค่าเริ่มต้น",
    'region_mode_smart': "ประเทศ",
    'region_mode_manual': "เซิร์ฟเวอร์",
    'region_mode_smart_hint':
        "เซิร์ฟเวอร์ชั่วคราวจะเปิด WARP ในประเทศที่เลือก เมื่อยืนยันจุดขาออกแล้ว WARP จะเชื่อมต่อโดยตรง หากยืนยันไม่ได้ การเชื่อมต่อจะหยุด กฎการกำหนดเส้นทางเดิมยังมีผล",
    'region_mode_manual_hint':
        "ขั้นสูง: ใช้เซิร์ฟเวอร์ชั่วคราวเครื่องเดียวเปิด WARP เสมอโดยไม่เลือกประเทศ แสดงเฉพาะตำแหน่งเซิร์ฟเวอร์ขณะเชื่อมต่อ จุดขาออก WARP สุดท้ายอาจอยู่ที่อื่น",
  },
  'uk': {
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
        "Паралельно пробує доступні вбудовані IPv6, сервери Proton VPN і VPN Gate та залишає перше підключення, підтверджене у вибраній країні. До 5 серверів за 120 секунд.",
    'region_direct': "Підключатися до сервера напряму",
    'region_direct_warning':
        "Сервер бачитиме вашу мережеву адресу. Вимкніть для використання MASQUE.",
    'region_socks':
        "Для SOCKS5 потрібен UDP. Для локального проксі вкажіть localhost. Паролі SOCKS5 передаються без шифрування.",
    'region_changed': "Налаштування змінилися. Відкрийте сторінку знову.",
    'region_disable':
        "Вимкнути обмеження регіону WARP і перейти на ланцюжок проксі?",
    'region_no_nodes': "Зараз у цьому регіоні немає доступних серверів.",
    'region_failed': "Не вдалося підключитися через вибраний сервер.",
    'region_unverified':
        "Не вдалося перевірити регіон виходу WARP. З’єднання припинено.",
    'region_manual_hint':
        "Показано лише регіон тимчасового сервера на момент підключення. Кінцевий вихід WARP може бути в іншому регіоні.",
    'region_sources': "Джерела серверів",
    'region_setup':
        "Налаштуйте Proton VPN або завантажте список серверів VPN Gate. Якщо спочатку підключитися до WARP, реєстрація й завантаження можуть пройти легше.",
    'region_get_gate': "Завантажити список серверів",
    'region_unknown': "Регіон невідомий",
    'region_observed': "Регіон сервера під час підключення",
    'region_mode': "Вихід",
    'region_default': "Типово (без регіону)",
    'region_default_hint':
        "WARP призначає вихід за розташуванням вашої мережі. Тимчасові сервери не використовуються.",
    'region_home_default': "Типовий вихід",
    'region_current': "Поточний вихід",
    'region_via': "Підключено через {source}",
    'region_recent': "Нещодавні",
    'region_all': "Усі країни та регіони",
    'region_none_now': "Зараз немає доступних серверів",
    'region_switch_connected':
        "Вибір одразу перепідключає. Для країни пошук і перевірка виходу триває до 2 хвилин, трафік WARP на цей час призупиняється. Якщо вихід не підтверджено, підключення зупиняється.",
    'region_switch_idle':
        "Вибір зберігається одразу й використовується під час підключення.",
    'region_switch_chain':
        "Вибір регіону вимикає ланцюговий проксі. Його налаштування зберігаються.",
    'region_more': "Інші параметри",
    'region_more_hint':
        "Вибрати конкретний сервер або керувати джерелами серверів",
    'region_locked':
        "Дочекайтеся завершення зміни підключення або спочатку відключіться.",
    'region_next': "Наступне підключення",
    'region_searching': "Пошук виходу: {country}",
    'region_attempt': "Сервер {n} з {max}",
    'region_remaining': "Залишилося {time}",
    'region_verified': "Підтверджено",
    'region_badge_manual': "Вручну",
    'region_badge_chain': "Ланцюг",
    'region_geoip':
        "Бази IP можуть вказувати {country}. Деякі сайти використовують ці дані.",
    'region_change': "Вибрати інший регіон",
    'region_clear_retry': "Типовий вихід і повторне підключення",
    'region_privacy':
        "Під час вибору країни застосунок може одночасно звертатися до Proton VPN і волонтерських серверів VPN Gate, навіть якщо зрештою використано інше джерело.",
    'region_chain_hint': "Увімкнення вимкне регіон виходу WARP",
    'region_explain_title':
        "Напряму до Cloudflare WARP, з виходом у вибраній країні",
    'region_explain_summary':
        "Тимчасові сервери лише допомагають встановити підключення, а потім відключаються. Вони ніколи не передають ваш трафік.",
    'region_explain_more': "Як це працює",
    'region_step_setup':
        "Тимчасовий сервер (вбудований IPv6, Proton VPN або VPN Gate) відкриває підключення WARP, щоб Cloudflare призначив вихід у цій країні.",
    'region_step_migrate':
        "Після перевірки країни виходу те саме підключення WARP повертається у вашу мережу й працює напряму з офіційною точкою підключення Cloudflare.",
    'region_step_release':
        "Потім тимчасовий сервер відключається. Далі ваш трафік іде лише через WARP.",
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
        "Тимчасові сервери відкривають WARP у вибраній країні. Після перевірки виходу WARP підключається напряму. Якщо вихід не підтверджено, підключення зупиняється. Чинні правила маршрутизації зберігаються.",
    'region_mode_manual_hint':
        "Розширено: завжди використовує один тимчасовий сервер для відкриття WARP, без вибору країни. Показується лише розташування сервера під час підключення; остаточний вихід WARP може бути деінде.",
  },
  'vi': {
    'region_title': "Khu vực đầu ra WARP",
    'region_intro':
        "Máy chủ tạm thời sẽ ngắt kết nối sau khi thiết lập WARP. Các quy tắc định tuyến hiện có vẫn có hiệu lực.",
    'region_transport':
        "Tạm dùng một kết nối HTTP/3 CONNECT-IP. Cài đặt đã lưu được giữ nguyên.",
    'region_dns': "Phân giải qua WARP",
    'region_choose': "Chọn quốc gia hoặc khu vực",
    'region_helper': "Máy chủ tạm thời",
    'region_manual': "Chọn máy chủ",
    'region_automatic':
        "Thử song song các máy chủ IPv6 tích hợp, Proton VPN và VPN Gate hiện có, rồi giữ kết nối đầu tiên được xác minh ở quốc gia đã chọn. Tối đa 5 máy chủ trong 120 giây.",
    'region_direct': "Kết nối trực tiếp tới máy chủ này",
    'region_direct_warning':
        "Máy chủ sẽ thấy địa chỉ mạng của bạn. Tắt để dùng MASQUE.",
    'region_socks':
        "SOCKS5 cần hỗ trợ UDP. Dùng localhost cho proxy cục bộ. Mật khẩu SOCKS5 được gửi không mã hóa.",
    'region_changed': "Cài đặt đã thay đổi. Hãy mở lại trang này.",
    'region_disable': "Tắt giới hạn khu vực WARP và dùng chuỗi proxy?",
    'region_no_nodes': "Hiện không có máy chủ nào ở khu vực này.",
    'region_failed': "Không thể kết nối qua máy chủ đã chọn.",
    'region_unverified':
        "Không xác minh được khu vực đầu ra WARP. Đã dừng kết nối.",
    'region_manual_hint':
        "Chỉ hiển thị khu vực của máy chủ tạm thời khi kết nối. Đầu ra WARP cuối cùng có thể ở khu vực khác.",
    'region_sources': "Nguồn máy chủ",
    'region_setup':
        "Thiết lập Proton VPN hoặc tải danh sách máy chủ VPN Gate để tiếp tục. Kết nối WARP trước có thể giúp đăng ký và tải xuống dễ hơn.",
    'region_get_gate': "Tải danh sách máy chủ",
    'region_unknown': "Chưa rõ khu vực",
    'region_observed': "Khu vực máy chủ khi kết nối",
    'region_mode': "Đầu ra",
    'region_default': "Mặc định (không chọn khu vực)",
    'region_default_hint':
        "WARP cấp đầu ra theo vị trí mạng của bạn. Không dùng máy chủ tạm thời.",
    'region_home_default': "Đầu ra mặc định",
    'region_current': "Đầu ra hiện tại",
    'region_via': "Đã kết nối qua {source}",
    'region_recent': "Gần đây",
    'region_all': "Tất cả quốc gia và khu vực",
    'region_none_now': "Hiện không có máy chủ khả dụng",
    'region_switch_connected':
        "Chọn sẽ kết nối lại ngay. Với một quốc gia, việc tìm và xác minh đầu ra mất tới 2 phút và tạm dừng lưu lượng WARP. Nếu không xác minh được, kết nối sẽ dừng.",
    'region_switch_idle': "Lựa chọn được lưu ngay và dùng khi bạn kết nối.",
    'region_switch_chain':
        "Chọn khu vực sẽ tắt proxy chuỗi. Cài đặt của proxy vẫn được giữ.",
    'region_more': "Tùy chọn khác",
    'region_more_hint': "Chọn máy chủ cụ thể hoặc quản lý nguồn máy chủ",
    'region_locked':
        "Hãy chờ thay đổi kết nối hoàn tất hoặc ngắt kết nối trước.",
    'region_next': "Lần kết nối tiếp theo",
    'region_searching': "Đang tìm đầu ra tại {country}",
    'region_attempt': "Máy chủ {n}/{max}",
    'region_remaining': "Còn {time}",
    'region_verified': "Đã xác minh",
    'region_badge_manual': "Thủ công",
    'region_badge_chain': "Chuỗi",
    'region_geoip':
        "Cơ sở dữ liệu IP có thể ghi {country}. Một số trang web dùng thông tin này.",
    'region_change': "Chọn khu vực khác",
    'region_clear_retry': "Dùng đầu ra mặc định và kết nối lại",
    'region_privacy':
        "Khi chọn quốc gia, ứng dụng có thể liên hệ đồng thời Proton VPN và các máy chủ tình nguyện của VPN Gate, kể cả khi cuối cùng dùng nguồn khác.",
    'region_chain_hint': "Bật mục này sẽ tắt khu vực đầu ra WARP",
    'region_explain_title':
        "Kết nối thẳng tới Cloudflare WARP, đầu ra ở quốc gia bạn chọn",
    'region_explain_summary':
        "Máy chủ tạm thời chỉ giúp thiết lập kết nối rồi ngắt. Chúng không bao giờ chuyển lưu lượng của bạn.",
    'region_explain_more': "Cách hoạt động",
    'region_step_setup':
        "Một máy chủ tạm thời (IPv6 tích hợp, Proton VPN hoặc VPN Gate) mở kết nối WARP để Cloudflare cấp đầu ra ở quốc gia đó.",
    'region_step_migrate':
        "Sau khi xác minh quốc gia đầu ra, chính kết nối WARP đó chuyển về mạng của bạn và giao tiếp trực tiếp với điểm cuối chính thức của Cloudflare.",
    'region_step_release':
        "Sau đó máy chủ tạm thời bị ngắt. Từ đó, lưu lượng của bạn chỉ đi qua WARP.",
    'region_vs_chain': "So với proxy chuỗi",
    'region_vs_speed':
        "Nhanh hơn, độ trễ thấp hơn: không có máy chủ bên thứ ba chuyển tiếp lưu lượng của bạn.",
    'region_vs_privacy':
        "Riêng tư hơn: máy chủ tạm thời mặc định được truy cập qua WARP nên không thấy IP thật và lưu lượng sau đó của bạn.",
    'region_vs_security':
        "An toàn hơn: lưu lượng của bạn đi ra qua Cloudflare WARP, không qua máy chủ bên thứ ba.",
    'region_servers_count': "Máy chủ tạm thời: {n}",
    'region_ipv6': "IPv6 tích hợp",
    'region_entry_hint': "Vẫn dùng WARP và chỉ đổi quốc gia đầu ra",
    'region_mode_off': "Mặc định",
    'region_mode_smart': "Quốc gia",
    'region_mode_manual': "Máy chủ",
    'region_mode_smart_hint':
        "Máy chủ tạm thời mở WARP ở quốc gia đã chọn. Sau khi xác minh đầu ra, WARP kết nối trực tiếp. Nếu không xác minh được, kết nối sẽ dừng. Các quy tắc định tuyến hiện có vẫn áp dụng.",
    'region_mode_manual_hint':
        "Nâng cao: luôn dùng một máy chủ tạm thời để mở WARP, không chọn quốc gia. Chỉ hiển thị vị trí máy chủ khi kết nối; đầu ra WARP cuối cùng có thể ở nơi khác.",
  },
};
