// Region copy uses the same locale identifiers as the country picker.
const kExitRegionCatalogs = <String, Map<String, String>>{
  'en': {
    'region_title': "WARP exit region",
    'region_intro':
        "Temporary servers help WARP connect, then disconnect. Your routing rules stay in effect.",
    'region_strict':
        "If the region cannot be verified, the connection stops. Existing routing rules still apply.",
    'region_transport':
        "Temporarily use one HTTP/3 CONNECT-IP connection. Your saved settings stay intact.",
    'region_dns': "Resolve through WARP",
    'region_choose': "Choose a country or region",
    'region_helper': "Temporary server",
    'region_manual': "Choose server",
    'region_automatic':
        "Smart tries available IPv6 presets, Proton VPN and VPN Gate in parallel. The first connection verified in the selected region wins. Up to 5 servers in 120 seconds.",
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
    'region_default_hint': "WARP chooses a nearby exit.",
    'region_home_default': "Default exit",
    'region_smart': "Country or region (Smart)",
    'region_manual_mode': "Choose a server (advanced)",
    'region_current': "Current exit",
    'region_via': "Connected through {source}",
    'region_recent': "Recent",
    'region_all': "All countries and regions",
    'region_none_now': "No servers available right now",
    'region_switch_connected':
        "Switching rebuilds the connection. WARP traffic pauses for up to 2 minutes, and the connection stops if the region cannot be verified.",
    'region_switch_idle': "Takes effect the next time you connect.",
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
        "Smart may contact Proton VPN and volunteer VPN Gate servers at the same time, even when another source wins.",
    'region_chain_hint': "Turning this on turns off WARP exit region",
  },
  'zh_CN': {
    'region_title': "WARP 出口地区",
    'region_intro': "辅助节点只在建立 WARP 连接时使用，连接迁移后即断开。原有分流规则继续生效。",
    'region_strict': "无法确认目标地区时停止连接。现有分流规则继续生效。",
    'region_transport': "地区模式临时使用一条 HTTP/3 CONNECT-IP 连接，保留原设置。",
    'region_dns': "通过 WARP 解析",
    'region_choose': "选择国家或地区",
    'region_helper': "辅助节点",
    'region_manual': "手动指定",
    'region_automatic':
        "Smart 同时尝试可用的内置 IPv6、Proton VPN 和 VPN Gate，保留迁移后最先通过地区核验的连接。每轮最多 5 个节点，最长 120 秒。",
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
    'region_default_hint': "由 WARP 就近分配出口。",
    'region_home_default': "默认出口",
    'region_smart': "指定国家或地区（Smart）",
    'region_manual_mode': "手动指定辅助节点（高级）",
    'region_current': "当前出口",
    'region_via': "经 {source} 建立",
    'region_recent': "最近使用",
    'region_all': "全部国家和地区",
    'region_none_now': "暂无可用节点",
    'region_switch_connected': "切换会重建连接，WARP 流量最多暂停约 2 分钟；无法核验地区时会断开连接。",
    'region_switch_idle': "下次连接时生效。",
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
    'region_privacy': "Smart 可能同时联系 Proton VPN 和 VPN Gate 志愿者节点，即使最终由其他来源建立连接。",
    'region_chain_hint': "开启后将关闭 WARP 出口地区",
  },
  'zh_TW': {
    'region_title': "WARP 出口地區",
    'region_intro': "輔助節點只在建立 WARP 連線時使用，連線遷移後即中斷。原有分流規則繼續生效。",
    'region_strict': "無法確認目標地區時停止連線。現有分流規則繼續生效。",
    'region_transport': "地區模式暫時使用一條 HTTP/3 CONNECT-IP 連線，保留原設定。",
    'region_dns': "透過 WARP 解析",
    'region_choose': "選擇國家或地區",
    'region_helper': "輔助節點",
    'region_manual': "手動指定",
    'region_automatic':
        "Smart 會同時嘗試可用的內建 IPv6、Proton VPN 和 VPN Gate，保留遷移後最先通過地區驗證的連線。每輪最多 5 個節點，最長 120 秒。",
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
    'region_default_hint': "由 WARP 就近分配出口。",
    'region_home_default': "預設出口",
    'region_smart': "指定國家或地區（Smart）",
    'region_manual_mode': "手動指定輔助節點（進階）",
    'region_current': "目前出口",
    'region_via': "經 {source} 建立",
    'region_recent': "最近使用",
    'region_all': "所有國家和地區",
    'region_none_now': "目前沒有可用節點",
    'region_switch_connected': "切換會重建連線，WARP 流量最多暫停約 2 分鐘；無法驗證地區時會中斷連線。",
    'region_switch_idle': "下次連線時生效。",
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
    'region_privacy': "Smart 可能同時聯絡 Proton VPN 和 VPN Gate 志願者節點，即使最後由其他來源建立連線。",
    'region_chain_hint': "開啟後將關閉 WARP 出口地區",
  },
  'zh_HK': {
    'region_title': "WARP 出口地區",
    'region_intro': "輔助節點只在建立 WARP 連線時使用，連線轉移後便會中斷。原有分流規則繼續生效。",
    'region_strict': "未能確認目標地區時會停止連線。現有分流規則繼續生效。",
    'region_transport': "地區模式暫時使用一條 HTTP/3 CONNECT-IP 連線，保留原有設定。",
    'region_dns': "經 WARP 解析",
    'region_choose': "選擇國家或地區",
    'region_helper': "輔助節點",
    'region_manual': "手動指定",
    'region_automatic':
        "Smart 同時嘗試可用的內置 IPv6、Proton VPN 和 VPN Gate，保留轉移後最先通過地區驗證的連線。每輪最多 5 個節點，最長 120 秒。",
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
    'region_default_hint': "由 WARP 就近分配出口。",
    'region_home_default': "預設出口",
    'region_smart': "指定國家或地區（Smart）",
    'region_manual_mode': "手動指定輔助節點（進階）",
    'region_current': "目前出口",
    'region_via': "經 {source} 建立",
    'region_recent': "最近使用",
    'region_all': "所有國家和地區",
    'region_none_now': "暫時沒有可用節點",
    'region_switch_connected': "切換會重建連線，WARP 流量最多暫停約 2 分鐘；未能驗證地區時會中斷連線。",
    'region_switch_idle': "下次連線時生效。",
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
    'region_privacy': "Smart 可能同時聯絡 Proton VPN 及 VPN Gate 義工節點，即使最後由其他來源建立連線。",
    'region_chain_hint': "開啟後將關閉 WARP 出口地區",
  },
  'ja': {
    'region_title': "WARP の出口地域",
    'region_intro': "一時サーバーは WARP 接続の確立後に切断されます。既存のルーティング規則は維持されます。",
    'region_strict': "地域を確認できない場合は接続を停止します。既存のルーティング規則は維持されます。",
    'region_transport': "一時的に HTTP/3 CONNECT-IP 接続を 1 本使用します。保存済みの設定は維持されます。",
    'region_dns': "WARP 経由で名前解決",
    'region_choose': "国または地域を選択",
    'region_helper': "一時サーバー",
    'region_manual': "手動で選択",
    'region_automatic':
        "Smart は利用可能な内蔵 IPv6、Proton VPN、VPN Gate を同時に試し、移行後に指定地域を最初に確認できた接続を使います。120 秒以内に最大 5 台を試します。",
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
    'region_default_hint': "WARP が近くの出口を選びます。",
    'region_home_default': "既定の出口",
    'region_smart': "国または地域を指定（Smart）",
    'region_manual_mode': "サーバーを手動で選択（詳細）",
    'region_current': "現在の出口",
    'region_via': "{source} 経由で接続",
    'region_recent': "最近使用",
    'region_all': "すべての国と地域",
    'region_none_now': "現在利用できるサーバーはありません",
    'region_switch_connected':
        "切り替えると接続を作り直します。WARP の通信は最大約 2 分間止まり、地域を確認できない場合は接続を停止します。",
    'region_switch_idle': "次回の接続から適用されます。",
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
        "Smart は Proton VPN と VPN Gate のボランティアサーバーに同時に接続することがあります。最終的に別の提供元が使われた場合も同様です。",
    'region_chain_hint': "オンにすると WARP の出口地域はオフになります",
  },
  'ko': {
    'region_title': "WARP 출구 지역",
    'region_intro': "임시 서버는 WARP 연결이 설정되면 해제됩니다. 기존 라우팅 규칙은 유지됩니다.",
    'region_strict': "지역을 확인할 수 없으면 연결을 중지합니다. 기존 라우팅 규칙은 유지됩니다.",
    'region_transport': "HTTP/3 CONNECT-IP 연결 하나를 임시로 사용합니다. 저장된 설정은 유지됩니다.",
    'region_dns': "WARP를 통해 확인",
    'region_choose': "국가 또는 지역 선택",
    'region_helper': "임시 서버",
    'region_manual': "수동 선택",
    'region_automatic':
        "Smart는 사용 가능한 내장 IPv6, Proton VPN, VPN Gate를 동시에 시도하고 이전 후 선택한 지역이 가장 먼저 확인된 연결을 사용합니다. 120초 이내에 최대 5개 서버를 시도합니다.",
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
    'region_default_hint': "WARP가 가까운 출구를 선택합니다.",
    'region_home_default': "기본 출구",
    'region_smart': "국가 또는 지역 지정(Smart)",
    'region_manual_mode': "서버 수동 선택(고급)",
    'region_current': "현재 출구",
    'region_via': "연결 경로: {source}",
    'region_recent': "최근 사용",
    'region_all': "모든 국가 및 지역",
    'region_none_now': "현재 사용 가능한 서버 없음",
    'region_switch_connected':
        "전환하면 연결을 다시 만듭니다. WARP 트래픽이 최대 약 2분간 멈추며, 지역을 확인할 수 없으면 연결이 중지됩니다.",
    'region_switch_idle': "다음 연결부터 적용됩니다.",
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
        "Smart는 다른 출처가 최종 선택되더라도 Proton VPN과 VPN Gate 자원봉사 서버에 동시에 연결할 수 있습니다.",
    'region_chain_hint': "켜면 WARP 출구 지역이 꺼집니다",
  },
  'es': {
    'region_title': "Región de salida de WARP",
    'region_intro':
        "Los servidores temporales se desconectan tras establecer la conexión WARP. Se mantienen las reglas de enrutamiento.",
    'region_strict':
        "La conexión se detiene si no se verifica la región. Se conservan las reglas de enrutamiento.",
    'region_transport':
        "Se usa temporalmente una conexión HTTP/3 CONNECT-IP. Se conservan los ajustes guardados.",
    'region_dns': "Resolver a través de WARP",
    'region_choose': "Elegir país o región",
    'region_helper': "Servidor temporal",
    'region_manual': "Elegir servidor",
    'region_automatic':
        "Smart prueba en paralelo las opciones de IPv6 integradas, Proton VPN y VPN Gate. Usa la primera conexión verificada en la región elegida. Hasta 5 servidores en 120 segundos.",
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
    'region_default_hint': "WARP elige una salida cercana.",
    'region_home_default': "Salida predeterminada",
    'region_smart': "País o región (Smart)",
    'region_manual_mode': "Elegir servidor (avanzado)",
    'region_current': "Salida actual",
    'region_via': "Conectado a través de {source}",
    'region_recent': "Recientes",
    'region_all': "Todos los países y regiones",
    'region_none_now': "No hay servidores disponibles ahora",
    'region_switch_connected':
        "Al cambiar se reconstruye la conexión. El tráfico de WARP se detiene hasta 2 minutos y la conexión se interrumpe si no se puede verificar la región.",
    'region_switch_idle': "Se aplicará la próxima vez que te conectes.",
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
        "Smart puede contactar a la vez con Proton VPN y con servidores voluntarios de VPN Gate, aunque al final gane otra fuente.",
    'region_chain_hint':
        "Al activarlo se desactiva la región de salida de WARP",
  },
  'pt': {
    'region_title': "Região de saída do WARP",
    'region_intro':
        "Os servidores temporários são desconectados após estabelecer a conexão WARP. As regras de roteamento são mantidas.",
    'region_strict':
        "A conexão para se a região não for confirmada. As regras de roteamento são mantidas.",
    'region_transport':
        "Usa temporariamente uma conexão HTTP/3 CONNECT-IP. As configurações salvas são mantidas.",
    'region_dns': "Resolver pelo WARP",
    'region_choose': "Escolher país ou região",
    'region_helper': "Servidor temporário",
    'region_manual': "Escolher servidor",
    'region_automatic':
        "O Smart testa as opções de IPv6 integradas, Proton VPN e VPN Gate em paralelo. Usa a primeira conexão verificada na região escolhida. Até 5 servidores em 120 segundos.",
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
    'region_default_hint': "O WARP escolhe uma saída próxima.",
    'region_home_default': "Saída padrão",
    'region_smart': "País ou região (Smart)",
    'region_manual_mode': "Escolher servidor (avançado)",
    'region_current': "Saída atual",
    'region_via': "Conectado por {source}",
    'region_recent': "Recentes",
    'region_all': "Todos os países e regiões",
    'region_none_now': "Nenhum servidor disponível agora",
    'region_switch_connected':
        "A troca recria a conexão. O tráfego do WARP é pausado por até 2 minutos, e a conexão é encerrada se a região não puder ser verificada.",
    'region_switch_idle': "Entra em vigor na próxima conexão.",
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
        "O Smart pode contatar ao mesmo tempo o Proton VPN e servidores voluntários do VPN Gate, mesmo quando outra fonte vence.",
    'region_chain_hint': "Ativar isto desativa a região de saída do WARP",
  },
  'fr': {
    'region_title': "Région de sortie WARP",
    'region_intro':
        "Les serveurs temporaires se déconnectent une fois la connexion WARP établie. Vos règles de routage restent actives.",
    'region_strict':
        "La connexion s’arrête si la région ne peut pas être vérifiée. Les règles de routage restent actives.",
    'region_transport':
        "Une seule connexion HTTP/3 CONNECT-IP est utilisée temporairement. Les paramètres enregistrés sont conservés.",
    'region_dns': "Résolution via WARP",
    'region_choose': "Choisir un pays ou une région",
    'region_helper': "Serveur temporaire",
    'region_manual': "Choisir un serveur",
    'region_automatic':
        "Smart essaie en parallèle les préréglages IPv6 intégrés, Proton VPN et VPN Gate. La première connexion vérifiée dans la région choisie est retenue. Jusqu’à 5 serveurs en 120 secondes.",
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
    'region_default_hint': "WARP choisit une sortie proche.",
    'region_home_default': "Sortie par défaut",
    'region_smart': "Pays ou région (Smart)",
    'region_manual_mode': "Choisir un serveur (avancé)",
    'region_current': "Sortie actuelle",
    'region_via': "Connecté via {source}",
    'region_recent': "Récents",
    'region_all': "Tous les pays et régions",
    'region_none_now': "Aucun serveur disponible pour le moment",
    'region_switch_connected':
        "Le changement recrée la connexion. Le trafic WARP est suspendu jusqu’à 2 minutes et la connexion s’arrête si la région ne peut pas être vérifiée.",
    'region_switch_idle': "S’applique à la prochaine connexion.",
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
        "Smart peut contacter en même temps Proton VPN et des serveurs bénévoles VPN Gate, même lorsqu’une autre source l’emporte.",
    'region_chain_hint': "L’activer désactive la région de sortie WARP",
  },
  'nl': {
    'region_title': "WARP-uitgangsregio",
    'region_intro':
        "De tijdelijke servers worden na het maken van de WARP-verbinding losgekoppeld. Je routeringsregels blijven gelden.",
    'region_strict':
        "De verbinding stopt als de regio niet kan worden bevestigd. De routeringsregels blijven gelden.",
    'region_transport':
        "Tijdelijk wordt één HTTP/3 CONNECT-IP-verbinding gebruikt. Je opgeslagen instellingen blijven behouden.",
    'region_dns': "Omzetten via WARP",
    'region_choose': "Kies land of regio",
    'region_helper': "Tijdelijke server",
    'region_manual': "Server kiezen",
    'region_automatic':
        "Smart probeert de ingebouwde IPv6-opties, Proton VPN en VPN Gate tegelijk en gebruikt de eerste verbinding die in de gekozen regio is geverifieerd. Maximaal 5 servers in 120 seconden.",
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
    'region_default_hint': "WARP kiest een uitgang in de buurt.",
    'region_home_default': "Standaarduitgang",
    'region_smart': "Land of regio (Smart)",
    'region_manual_mode': "Server kiezen (geavanceerd)",
    'region_current': "Huidige uitgang",
    'region_via': "Verbonden via {source}",
    'region_recent': "Recent",
    'region_all': "Alle landen en regio’s",
    'region_none_now': "Er zijn nu geen servers beschikbaar",
    'region_switch_connected':
        "Wisselen bouwt de verbinding opnieuw op. WARP-verkeer pauzeert maximaal 2 minuten en de verbinding stopt als de regio niet kan worden gecontroleerd.",
    'region_switch_idle': "Wordt toegepast bij de volgende verbinding.",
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
        "Smart kan tegelijk contact opnemen met Proton VPN en vrijwillige VPN Gate-servers, ook als een andere bron wint.",
    'region_chain_hint': "Inschakelen schakelt de WARP-uitgangsregio uit",
  },
  'tr': {
    'region_title': "WARP çıkış bölgesi",
    'region_intro':
        "WARP bağlantısı kurulunca geçici sunucuların bağlantısı kesilir. Mevcut yönlendirme kuralları korunur.",
    'region_strict':
        "Bölge doğrulanamazsa bağlantı durur. Yönlendirme kuralları korunur.",
    'region_transport':
        "Geçici olarak tek bir HTTP/3 CONNECT-IP bağlantısı kullanılır. Kayıtlı ayarlar korunur.",
    'region_dns': "WARP üzerinden çözümle",
    'region_choose': "Ülke veya bölge seçin",
    'region_helper': "Geçici sunucu",
    'region_manual': "Sunucu seç",
    'region_automatic':
        "Smart, yerleşik IPv6 seçeneklerini, Proton VPN ve VPN Gate’i aynı anda dener. Seçilen bölgede doğrulanan ilk bağlantıyı kullanır. 120 saniyede en fazla 5 sunucu denenir.",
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
    'region_default_hint': "WARP yakın bir çıkış seçer.",
    'region_home_default': "Varsayılan çıkış",
    'region_smart': "Ülke veya bölge (Smart)",
    'region_manual_mode': "Sunucu seç (gelişmiş)",
    'region_current': "Geçerli çıkış",
    'region_via': "{source} üzerinden bağlandı",
    'region_recent': "Son kullanılanlar",
    'region_all': "Tüm ülkeler ve bölgeler",
    'region_none_now': "Şu anda kullanılabilir sunucu yok",
    'region_switch_connected':
        "Geçiş bağlantıyı yeniden kurar. WARP trafiği en fazla 2 dakika duraklar ve bölge doğrulanamazsa bağlantı durur.",
    'region_switch_idle': "Bir sonraki bağlantıda geçerli olur.",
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
        "Smart, sonunda başka bir kaynak kazansa bile Proton VPN ve gönüllü VPN Gate sunucularıyla aynı anda iletişim kurabilir.",
    'region_chain_hint': "Açmak WARP çıkış bölgesini kapatır",
  },
  'ru': {
    'region_title': "Регион выхода WARP",
    'region_intro':
        "Временные серверы отключаются после установки соединения WARP. Правила маршрутизации сохраняются.",
    'region_strict':
        "Если регион подтвердить не удастся, подключение остановится. Правила маршрутизации сохраняются.",
    'region_transport':
        "Временно используется одно соединение HTTP/3 CONNECT-IP. Сохранённые настройки не меняются.",
    'region_dns': "Разрешать через WARP",
    'region_choose': "Выберите страну или регион",
    'region_helper': "Временный сервер",
    'region_manual': "Выбрать сервер",
    'region_automatic':
        "Smart одновременно пробует встроенные адреса IPv6, Proton VPN и VPN Gate. Используется первое подключение, прошедшее проверку региона после переноса. До 5 серверов за 120 секунд.",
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
    'region_default_hint': "WARP выбирает ближайший выход.",
    'region_home_default': "Выход по умолчанию",
    'region_smart': "Страна или регион (Smart)",
    'region_manual_mode': "Выбрать сервер (расширенно)",
    'region_current': "Текущий выход",
    'region_via': "Подключено через {source}",
    'region_recent': "Недавние",
    'region_all': "Все страны и регионы",
    'region_none_now': "Сейчас нет доступных серверов",
    'region_switch_connected':
        "Переключение пересоздаёт подключение. Трафик WARP приостанавливается до 2 минут, а если регион не подтверждён, подключение останавливается.",
    'region_switch_idle': "Вступит в силу при следующем подключении.",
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
        "Smart может одновременно обращаться к Proton VPN и волонтёрским серверам VPN Gate, даже если в итоге выбран другой источник.",
    'region_chain_hint': "Включение отключит регион выхода WARP",
  },
  'de': {
    'region_title': "WARP-Ausgangsregion",
    'region_intro':
        "Die temporären Server werden nach dem Aufbau der WARP-Verbindung getrennt. Deine Routingregeln bleiben aktiv.",
    'region_strict':
        "Wenn die Region nicht bestätigt werden kann, wird die Verbindung beendet. Die Routingregeln bleiben erhalten.",
    'region_transport':
        "Vorübergehend wird eine einzelne HTTP/3 CONNECT-IP-Verbindung verwendet. Gespeicherte Einstellungen bleiben erhalten.",
    'region_dns': "Über WARP auflösen",
    'region_choose': "Land oder Region wählen",
    'region_helper': "Temporärer Server",
    'region_manual': "Server wählen",
    'region_automatic':
        "Smart testet die verfügbaren IPv6-Vorgaben, Proton VPN und VPN Gate parallel und nutzt die erste Verbindung, die für die gewählte Region bestätigt wird. Bis zu 5 Server in 120 Sekunden.",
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
    'region_default_hint': "WARP wählt einen nahen Ausgang.",
    'region_home_default': "Standardausgang",
    'region_smart': "Land oder Region (Smart)",
    'region_manual_mode': "Server wählen (erweitert)",
    'region_current': "Aktueller Ausgang",
    'region_via': "Verbunden über {source}",
    'region_recent': "Zuletzt verwendet",
    'region_all': "Alle Länder und Regionen",
    'region_none_now': "Derzeit keine Server verfügbar",
    'region_switch_connected':
        "Der Wechsel baut die Verbindung neu auf. WARP-Verkehr pausiert bis zu 2 Minuten, und die Verbindung endet, wenn die Region nicht bestätigt werden kann.",
    'region_switch_idle': "Gilt ab der nächsten Verbindung.",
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
        "Smart kann gleichzeitig Proton VPN und ehrenamtliche VPN-Gate-Server kontaktieren, auch wenn am Ende eine andere Quelle gewinnt.",
    'region_chain_hint': "Einschalten schaltet die WARP-Ausgangsregion aus",
  },
  'fa': {
    'region_title': "منطقه خروجی WARP",
    'region_intro':
        "پس از برقراری اتصال WARP، سرورهای موقت قطع می‌شوند. قوانین مسیریابی شما همچنان فعال هستند.",
    'region_strict':
        "اگر منطقه تأیید نشود، اتصال متوقف می‌شود. قوانین مسیریابی حفظ می‌شوند.",
    'region_transport':
        "موقتاً از یک اتصال HTTP/3 CONNECT-IP استفاده می‌شود. تنظیمات ذخیره‌شده حفظ می‌شوند.",
    'region_dns': "ترجمه نام از طریق WARP",
    'region_choose': "کشور یا منطقه را انتخاب کنید",
    'region_helper': "سرور موقت",
    'region_manual': "انتخاب سرور",
    'region_automatic':
        "Smart گزینه‌های داخلی IPv6 و سرورهای Proton VPN و VPN Gate را هم‌زمان امتحان می‌کند و اولین اتصال تأییدشده در منطقهٔ انتخابی را به کار می‌گیرد. حداکثر ۵ سرور در ۱۲۰ ثانیه.",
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
    'region_default_hint': "WARP یک خروجی نزدیک انتخاب می‌کند.",
    'region_home_default': "خروجی پیش‌فرض",
    'region_smart': "کشور یا منطقه (Smart)",
    'region_manual_mode': "انتخاب سرور (پیشرفته)",
    'region_current': "خروجی فعلی",
    'region_via': "متصل از طریق {source}",
    'region_recent': "اخیر",
    'region_all': "همه کشورها و مناطق",
    'region_none_now': "اکنون سروری در دسترس نیست",
    'region_switch_connected':
        "تغییر، اتصال را از نو می‌سازد. ترافیک WARP تا ۲ دقیقه متوقف می‌شود و اگر منطقه تأیید نشود اتصال قطع می‌شود.",
    'region_switch_idle': "در اتصال بعدی اعمال می‌شود.",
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
        "Smart ممکن است هم‌زمان با Proton VPN و سرورهای داوطلب VPN Gate تماس بگیرد، حتی اگر در نهایت منبع دیگری انتخاب شود.",
    'region_chain_hint': "روشن کردن، منطقه خروجی WARP را خاموش می‌کند",
  },
  'ar': {
    'region_title': "منطقة خروج WARP",
    'region_intro':
        "ينقطع الاتصال بالخوادم المؤقتة بعد إنشاء اتصال WARP. تظل قواعد التوجيه الحالية سارية.",
    'region_strict':
        "يتوقف الاتصال إذا تعذر التحقق من المنطقة. تبقى قواعد التوجيه سارية.",
    'region_transport':
        "يُستخدم اتصال HTTP/3 CONNECT-IP واحد مؤقتًا مع الاحتفاظ بالإعدادات المحفوظة.",
    'region_dns': "حل الأسماء عبر WARP",
    'region_choose': "اختر بلدًا أو منطقة",
    'region_helper': "خادم مؤقت",
    'region_manual': "اختيار خادم",
    'region_automatic':
        "يجرّب Smart خيارات IPv6 المدمجة وخوادم Proton VPN وVPN Gate بالتوازي ويستخدم أول اتصال يتم التحقق منه في المنطقة المحددة. حتى 5 خوادم خلال 120 ثانية.",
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
    'region_default_hint': "يختار WARP مخرجًا قريبًا.",
    'region_home_default': "المخرج الافتراضي",
    'region_smart': "دولة أو منطقة (Smart)",
    'region_manual_mode': "اختيار خادم (متقدم)",
    'region_current': "المخرج الحالي",
    'region_via': "متصل عبر {source}",
    'region_recent': "الأخيرة",
    'region_all': "كل الدول والمناطق",
    'region_none_now': "لا توجد خوادم متاحة الآن",
    'region_switch_connected':
        "يعيد التبديل إنشاء الاتصال. تتوقف حركة WARP لمدة تصل إلى دقيقتين، ويتوقف الاتصال إذا تعذّر التحقق من المنطقة.",
    'region_switch_idle': "يسري عند الاتصال التالي.",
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
        "قد يتصل Smart في الوقت نفسه بـ Proton VPN وبخوادم VPN Gate التطوعية، حتى عندما يفوز مصدر آخر.",
    'region_chain_hint': "تشغيله يوقف منطقة خروج WARP",
  },
  'id': {
    'region_title': "Wilayah keluar WARP",
    'region_intro':
        "Server sementara diputus setelah koneksi WARP terbentuk. Aturan perutean yang ada tetap berlaku.",
    'region_strict':
        "Koneksi berhenti jika wilayah tidak dapat diverifikasi. Aturan perutean tetap berlaku.",
    'region_transport':
        "Gunakan sementara satu koneksi HTTP/3 CONNECT-IP. Setelan tersimpan tetap sama.",
    'region_dns': "Resolusi melalui WARP",
    'region_choose': "Pilih negara atau wilayah",
    'region_helper': "Server sementara",
    'region_manual': "Pilih server",
    'region_automatic':
        "Smart mencoba IPv6 bawaan, Proton VPN, dan VPN Gate secara bersamaan. Koneksi pertama yang terverifikasi di wilayah pilihan akan digunakan. Hingga 5 server dalam 120 detik.",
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
    'region_default_hint': "WARP memilih titik keluar terdekat.",
    'region_home_default': "Titik keluar default",
    'region_smart': "Negara atau wilayah (Smart)",
    'region_manual_mode': "Pilih server (lanjutan)",
    'region_current': "Titik keluar saat ini",
    'region_via': "Terhubung melalui {source}",
    'region_recent': "Terbaru",
    'region_all': "Semua negara dan wilayah",
    'region_none_now': "Tidak ada server yang tersedia saat ini",
    'region_switch_connected':
        "Beralih akan membangun ulang koneksi. Lalu lintas WARP berhenti hingga 2 menit, dan koneksi dihentikan jika wilayah tidak dapat diverifikasi.",
    'region_switch_idle': "Berlaku saat Anda terhubung berikutnya.",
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
        "Smart dapat menghubungi Proton VPN dan server sukarelawan VPN Gate secara bersamaan, meskipun sumber lain yang akhirnya dipakai.",
    'region_chain_hint':
        "Mengaktifkan ini akan menonaktifkan wilayah keluar WARP",
  },
  'it': {
    'region_title': "Area di uscita WARP",
    'region_intro':
        "I server temporanei si disconnettono una volta stabilita la connessione WARP. Le regole di instradamento restano attive.",
    'region_strict':
        "Se non è possibile verificare l’area, la connessione si interrompe. Le regole di instradamento restano attive.",
    'region_transport':
        "Viene usata temporaneamente una sola connessione HTTP/3 CONNECT-IP. Le impostazioni salvate restano invariate.",
    'region_dns': "Risolvi tramite WARP",
    'region_choose': "Scegli Paese o area",
    'region_helper': "Server temporaneo",
    'region_manual': "Scegli server",
    'region_automatic':
        "Smart prova in parallelo le opzioni IPv6 integrate, Proton VPN e VPN Gate. Usa la prima connessione verificata nella regione scelta. Fino a 5 server in 120 secondi.",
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
    'region_default_hint': "WARP sceglie un’uscita vicina.",
    'region_home_default': "Uscita predefinita",
    'region_smart': "Paese o regione (Smart)",
    'region_manual_mode': "Scegli server (avanzato)",
    'region_current': "Uscita attuale",
    'region_via': "Connesso tramite {source}",
    'region_recent': "Recenti",
    'region_all': "Tutti i paesi e le regioni",
    'region_none_now': "Nessun server disponibile al momento",
    'region_switch_connected':
        "Il cambio ricrea la connessione. Il traffico WARP si interrompe per un massimo di 2 minuti e la connessione si ferma se la regione non può essere verificata.",
    'region_switch_idle': "Si applica alla prossima connessione.",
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
        "Smart può contattare contemporaneamente Proton VPN e i server volontari di VPN Gate, anche quando prevale un’altra origine.",
    'region_chain_hint': "Attivarlo disattiva l’area di uscita WARP",
  },
  'pl': {
    'region_title': "Region wyjścia WARP",
    'region_intro':
        "Po nawiązaniu połączenia WARP serwery tymczasowe są odłączane. Reguły routingu pozostają aktywne.",
    'region_strict':
        "Jeśli nie można potwierdzić regionu, połączenie zostanie przerwane. Reguły routingu pozostają aktywne.",
    'region_transport':
        "Tymczasowo używane jest jedno połączenie HTTP/3 CONNECT-IP. Zapisane ustawienia pozostają bez zmian.",
    'region_dns': "Rozwiązuj przez WARP",
    'region_choose': "Wybierz kraj lub region",
    'region_helper': "Serwer tymczasowy",
    'region_manual': "Wybierz serwer",
    'region_automatic':
        "Smart równolegle sprawdza wbudowane ustawienia IPv6, Proton VPN i VPN Gate. Używa pierwszego połączenia potwierdzonego w wybranym regionie. Do 5 serwerów w ciągu 120 sekund.",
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
    'region_default_hint': "WARP wybiera pobliskie wyjście.",
    'region_home_default': "Domyślne wyjście",
    'region_smart': "Kraj lub region (Smart)",
    'region_manual_mode': "Wybierz serwer (zaawansowane)",
    'region_current': "Bieżące wyjście",
    'region_via': "Połączono przez {source}",
    'region_recent': "Ostatnie",
    'region_all': "Wszystkie kraje i regiony",
    'region_none_now': "Obecnie brak dostępnych serwerów",
    'region_switch_connected':
        "Przełączenie odbudowuje połączenie. Ruch WARP wstrzymuje się na maksymalnie 2 minuty, a połączenie zostaje przerwane, jeśli nie można potwierdzić regionu.",
    'region_switch_idle': "Zacznie działać przy następnym połączeniu.",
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
        "Smart może jednocześnie łączyć się z Proton VPN i ochotniczymi serwerami VPN Gate, nawet gdy ostatecznie wygra inne źródło.",
    'region_chain_hint': "Włączenie wyłącza region wyjścia WARP",
  },
  'th': {
    'region_title': "ภูมิภาคขาออกของ WARP",
    'region_intro':
        "ระบบจะตัดการเชื่อมต่อเซิร์ฟเวอร์ชั่วคราวเมื่อเชื่อมต่อ WARP สำเร็จ กฎการกำหนดเส้นทางเดิมยังมีผล",
    'region_strict':
        "หากยืนยันภูมิภาคไม่ได้ การเชื่อมต่อจะหยุด กฎการกำหนดเส้นทางเดิมยังคงใช้งานได้",
    'region_transport':
        "ใช้การเชื่อมต่อ HTTP/3 CONNECT-IP หนึ่งรายการชั่วคราว โดยคงการตั้งค่าที่บันทึกไว้",
    'region_dns': "แปลงชื่อผ่าน WARP",
    'region_choose': "เลือกประเทศหรือภูมิภาค",
    'region_helper': "เซิร์ฟเวอร์ชั่วคราว",
    'region_manual': "เลือกเซิร์ฟเวอร์",
    'region_automatic':
        "Smart ลองใช้ IPv6 ที่มีในตัว, Proton VPN และ VPN Gate พร้อมกัน แล้วใช้การเชื่อมต่อแรกที่ยืนยันภูมิภาคที่เลือกได้ โดยลองสูงสุด 5 เซิร์ฟเวอร์ภายใน 120 วินาที",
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
    'region_default_hint': "WARP เลือกจุดขาออกที่อยู่ใกล้",
    'region_home_default': "จุดขาออกเริ่มต้น",
    'region_smart': "ประเทศหรือภูมิภาค (Smart)",
    'region_manual_mode': "เลือกเซิร์ฟเวอร์ (ขั้นสูง)",
    'region_current': "จุดขาออกปัจจุบัน",
    'region_via': "เชื่อมต่อผ่าน {source}",
    'region_recent': "ล่าสุด",
    'region_all': "ทุกประเทศและภูมิภาค",
    'region_none_now': "ขณะนี้ไม่มีเซิร์ฟเวอร์ที่ใช้ได้",
    'region_switch_connected':
        "การสลับจะสร้างการเชื่อมต่อใหม่ การรับส่งข้อมูลของ WARP จะหยุดชั่วคราวได้นานสูงสุด 2 นาที และการเชื่อมต่อจะหยุดหากยืนยันภูมิภาคไม่ได้",
    'region_switch_idle': "มีผลเมื่อเชื่อมต่อครั้งถัดไป",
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
        "Smart อาจติดต่อ Proton VPN และเซิร์ฟเวอร์อาสาสมัครของ VPN Gate พร้อมกัน แม้แหล่งอื่นจะเป็นฝ่ายที่ใช้ในที่สุด",
    'region_chain_hint': "การเปิดจะปิดภูมิภาคขาออกของ WARP",
  },
  'uk': {
    'region_title': "Регіон виходу WARP",
    'region_intro':
        "Тимчасові сервери від’єднуються після встановлення з’єднання WARP. Правила маршрутизації залишаються чинними.",
    'region_strict':
        "Якщо регіон не вдасться підтвердити, з’єднання припиниться. Правила маршрутизації зберігаються.",
    'region_transport':
        "Тимчасово використовується одне з’єднання HTTP/3 CONNECT-IP. Збережені налаштування не змінюються.",
    'region_dns': "Визначати через WARP",
    'region_choose': "Виберіть країну або регіон",
    'region_helper': "Тимчасовий сервер",
    'region_manual': "Вибрати сервер",
    'region_automatic':
        "Smart одночасно перевіряє вбудовані адреси IPv6, Proton VPN і VPN Gate та використовує перше з’єднання, підтверджене у вибраному регіоні. До 5 серверів за 120 секунд.",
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
    'region_default_hint': "WARP вибирає найближчий вихід.",
    'region_home_default': "Типовий вихід",
    'region_smart': "Країна або регіон (Smart)",
    'region_manual_mode': "Вибрати сервер (розширено)",
    'region_current': "Поточний вихід",
    'region_via': "Підключено через {source}",
    'region_recent': "Нещодавні",
    'region_all': "Усі країни та регіони",
    'region_none_now': "Зараз немає доступних серверів",
    'region_switch_connected':
        "Перемикання створює підключення заново. Трафік WARP призупиняється до 2 хвилин, а якщо регіон не підтверджено, підключення зупиняється.",
    'region_switch_idle': "Набуде чинності під час наступного підключення.",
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
        "Smart може одночасно звертатися до Proton VPN і волонтерських серверів VPN Gate, навіть якщо зрештою переможе інше джерело.",
    'region_chain_hint': "Увімкнення вимкне регіон виходу WARP",
  },
  'vi': {
    'region_title': "Khu vực đầu ra WARP",
    'region_intro':
        "Máy chủ tạm thời sẽ ngắt kết nối sau khi thiết lập WARP. Các quy tắc định tuyến hiện có vẫn có hiệu lực.",
    'region_strict':
        "Kết nối sẽ dừng nếu không xác minh được khu vực. Các quy tắc định tuyến vẫn có hiệu lực.",
    'region_transport':
        "Tạm dùng một kết nối HTTP/3 CONNECT-IP. Cài đặt đã lưu được giữ nguyên.",
    'region_dns': "Phân giải qua WARP",
    'region_choose': "Chọn quốc gia hoặc khu vực",
    'region_helper': "Máy chủ tạm thời",
    'region_manual': "Chọn máy chủ",
    'region_automatic':
        "Smart thử đồng thời IPv6 tích hợp, Proton VPN và VPN Gate rồi dùng kết nối đầu tiên được xác minh ở khu vực đã chọn. Tối đa 5 máy chủ trong 120 giây.",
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
    'region_default_hint': "WARP chọn đầu ra gần nhất.",
    'region_home_default': "Đầu ra mặc định",
    'region_smart': "Quốc gia hoặc khu vực (Smart)",
    'region_manual_mode': "Chọn máy chủ (nâng cao)",
    'region_current': "Đầu ra hiện tại",
    'region_via': "Đã kết nối qua {source}",
    'region_recent': "Gần đây",
    'region_all': "Tất cả quốc gia và khu vực",
    'region_none_now': "Hiện không có máy chủ khả dụng",
    'region_switch_connected':
        "Chuyển đổi sẽ tạo lại kết nối. Lưu lượng WARP tạm dừng tối đa 2 phút và kết nối sẽ dừng nếu không xác minh được khu vực.",
    'region_switch_idle': "Có hiệu lực ở lần kết nối tiếp theo.",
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
        "Smart có thể liên hệ đồng thời Proton VPN và các máy chủ tình nguyện VPN Gate, kể cả khi nguồn khác được chọn cuối cùng.",
    'region_chain_hint': "Bật mục này sẽ tắt khu vực đầu ra WARP",
  },
};
