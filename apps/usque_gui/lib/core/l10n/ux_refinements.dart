/// Status wording, routing actions and grouping labels shared by Home, Proxy,
/// Bypass, Network quality and onboarding.
const kUxRefinementCatalogs = <String, Map<String, String>>{
  'en': {
    'app_session_unsupported':
        'This version of Windows or the Usque Agent does not support app routing. You can still save lists and use the VPN.',
    'app_session_policy_check':
        'Run these read-only commands in Windows Terminal. Usque can read results in English, Simplified Chinese and Traditional Chinese.',
    'app_session_picker': 'Choose an application (.exe)',
    'app_session_add': 'Add app',
    'app_session_title': 'This connection',
    'app_session_active': 'Apps allowed direct access · {count}',
    'app_session_interrupted':
        'App routing was interrupted. Stop it before trying again.',
    'app_session_unknown': 'Could not confirm the current app routing status.',
    'app_session_connect': 'Connect to a VPN tunnel to use a saved list.',
    'app_session_requires':
        'Use a dual-stack CONNECT-IP tunnel with Kill Switch and tunnel DNS. Turn off local and system proxies, LAN access, chain proxy, ad blocking, domain rules and other direct routes.',
    'app_session_save':
        'Save your selection before using it for this connection.',
    'app_session_empty':
        'Add apps under Direct and save. Apps on both lists stay in the tunnel in this mode.',
    'app_session_limit':
        'Use up to {count} apps per list and 48 KiB of paths in total for this connection.',
    'app_session_paths':
        'Use a different ASCII path for each app, without ~. Paths that differ only in letter case count as duplicates.',
    'app_session_review': 'Apps selected for direct access · {count}',
    'app_session_lifetime':
        'Applies to new connections only. Reopen the apps. A disconnect or network change ends app routing.',
    'app_session_stop': 'Stop app routing',
    'app_session_start': 'Use for this connection',
    'app_session_confirm': 'Allow direct connections?',
    'app_session_warning':
        'The apps under Direct can connect outside the VPN while Kill Switch is on. Sites can see your regular IP address. Other apps stay in the tunnel.',
    'app_session_include':
        'In this mode, Through Usque takes priority over Direct. Only the remaining apps on the Direct list can bypass the tunnel.',
    'app_session_policies':
        'Usque could not confirm that Windows route policies are enabled for both IPv4 and IPv6. Ask an administrator to check them. Usque leaves these settings unchanged.',
    'app_session_image':
        'Could not verify every app. Choose installed programs in Program Files. Shared runtimes and user-writable locations are unsupported.',
    'app_session_stop_failed':
        'Could not confirm that app routing stopped. Disconnect the VPN before trying again.',
    'app_session_failed':
        'Could not confirm the change. Refresh and check the current connection and lists.',
    'desktop_per_app_limit':
        'Use up to 512 apps per list and 256 KiB for both lists and settings combined.',
    'desktop_per_app_selection':
        'Saving this VPN selection leaves current traffic unchanged.',
    'desktop_per_app_saved': 'Selection saved. Traffic is unchanged.',
    'desktop_per_app_unconfirmed':
        'Could not confirm the saved selection. Reload it before saving.',
    'desktop_per_app_invalid':
        'Check the application paths and the size of both lists.',
    'vpn_permission_request_failed':
        'Android could not open or verify the VPN permission request. Try again.',
    'vpn_permission_request_busy':
        'A VPN permission request is already open. Finish it before trying again.',
    'retry_disconnect': 'Retry disconnecting',
    'disconnect_cleanup_failed':
        'Usque could not confirm that network settings were restored. Retry disconnecting.',
    'hide_from_recents': "Hide from recent tasks",
    'hide_from_recents_help':
        "Hide Usque from the recent tasks list. Open it again using the app icon.",
    'hide_recents_failed':
        "Could not confirm the recent tasks setting. Retry before relying on it.",
    'hide_recents_loading': "Checking recent tasks setting…",
    'ks_standby': 'Engages when connected',
    'home_exit_unknown': 'Not detected yet',
    'proxy_device_outputs': 'Device traffic',
    'proxy_exit_group': 'Exit',
    'proxy_listeners_group': 'Local proxies',
    'routing_action_direct': 'Direct',
    'routing_action_reject': 'Block',
    'routing_action_proxy': 'Through Usque',
    'nq_advanced_metrics': 'Advanced metrics',
    'nq_attention_count': '{count} need attention',
    'welcome_body':
        'Next, review system permissions and the Cloudflare terms, then set up your WARP account.',
    'diag_conclusion_issues': '{count} need attention',
    'diag_conclusion_clear': 'No problems found',
    'nq_attention_hint': 'Run diagnostics to find the cause.',
  },
  'zh_CN': {
    'app_session_unsupported':
        '当前 Windows 或 Usque Agent 版本不支持分应用代理。仍可保存名单并使用 VPN。',
    'app_session_policy_check':
        '在 Windows 终端中运行以下只读命令。Usque 可识别英文、简体中文和繁体中文的查询结果。',
    'app_session_picker': '选择应用程序 (.exe)',
    'app_session_add': '添加应用',
    'app_session_title': '本次连接',
    'app_session_active': '已允许 {count} 个应用直连',
    'app_session_interrupted': '分应用代理已中断。请先停用，再重新启用。',
    'app_session_unknown': '无法确认当前分应用代理状态。',
    'app_session_connect': '连接 VPN 隧道后即可使用已保存的名单。',
    'app_session_requires':
        '需要双栈 CONNECT-IP 隧道、Kill Switch 和隧道 DNS。请关闭本地和系统代理、局域网访问、链式代理、广告拦截、域名规则及其他直连规则。',
    'app_session_save': '请先保存名单，再为本次连接启用。',
    'app_session_empty': '请在“直连”中添加应用并保存。此模式下，两份名单中都有的应用走隧道。',
    'app_session_limit': '本次连接每份名单最多 {count} 个应用，路径合计不超过 48 KiB。',
    'app_session_paths': '每个程序的路径都必须不同，只能使用 ASCII 字符，且不能包含 ~。仅大小写不同的路径视为重复。',
    'app_session_review': '将允许 {count} 个应用直连',
    'app_session_lifetime': '仅对新建连接生效。请重新打开相关应用。断开 VPN 或切换网络后，分应用代理将停用。',
    'app_session_stop': '停用分应用代理',
    'app_session_start': '为本次连接启用',
    'app_session_confirm': '允许这些应用直连？',
    'app_session_warning':
        '即使开启 Kill Switch，“直连”中的应用也能在 VPN 隧道外联网。网站能看到你的原始 IP 地址。其他应用仍走隧道。',
    'app_session_include': '此模式下，“代理”优先于“直连”。只有“直连”名单中未列入“代理”的应用会绕过隧道。',
    'app_session_policies':
        '无法确认 Windows 是否已为 IPv4 和 IPv6 同时启用路由策略。请联系管理员核对。Usque 不会更改这两项设置。',
    'app_session_image':
        '部分应用未通过验证。请选择安装在 Program Files 下的程序。不支持共享运行环境或当前用户可改写的程序。',
    'app_session_stop_failed': '无法确认分应用代理已停用。请先断开 VPN，再重试。',
    'app_session_failed': '无法确认更改。请刷新并核对当前连接和名单。',
    'desktop_per_app_limit': '每份名单最多 512 个应用，两份名单和设置合计不能超过 256 KiB。',
    'desktop_per_app_selection': '保存 VPN 应用选择不会改变当前流量的走向。',
    'desktop_per_app_saved': '已保存应用选择，当前流量走向未改变。',
    'desktop_per_app_unconfirmed': '无法确认已保存的选择。请先重新读取再保存。',
    'desktop_per_app_invalid': '请检查应用路径和两份名单的大小。',
    'vpn_permission_request_failed': 'Android 无法打开或确认 VPN 权限请求。请再试一次。',
    'vpn_permission_request_busy': '已有 VPN 权限请求待处理。请先完成该请求，再重试。',
    'retry_disconnect': '重试断开连接',
    'disconnect_cleanup_failed': '无法确认网络设置是否已恢复。请重试断开连接。',
    'hide_from_recents': "从最近任务中隐藏",
    'hide_from_recents_help': "在最近任务列表中隐藏 Usque，可通过应用图标重新打开。",
    'hide_recents_failed': "无法确认最近任务设置，请重试后再使用此功能。",
    'hide_recents_loading': "正在确认最近任务设置…",
    'ks_standby': '连接后生效',
    'home_exit_unknown': '尚未获取',
    'proxy_device_outputs': '本机流量',
    'proxy_exit_group': '出口',
    'proxy_listeners_group': '本地代理',
    'routing_action_direct': '直连',
    'routing_action_reject': '拦截',
    'routing_action_proxy': '代理',
    'nq_advanced_metrics': '高级指标',
    'nq_attention_count': '{count} 项需要注意',
    'welcome_body': '接下来确认系统权限和 Cloudflare 条款，然后设置 WARP 账号。',
    'diag_conclusion_issues': '{count} 项需要处理',
    'diag_conclusion_clear': '未发现问题',
    'nq_attention_hint': '运行诊断以定位原因。',
  },
  'zh_TW': {
    'app_session_unsupported':
        '目前的 Windows 或 Usque Agent 版本不支援個別應用程式代理。你仍可儲存清單並使用 VPN。',
    'app_session_policy_check':
        '在 Windows 終端機執行以下唯讀命令。Usque 可辨識英文、簡體中文及繁體中文的查詢結果。',
    'app_session_picker': '選擇應用程式 (.exe)',
    'app_session_add': '新增應用程式',
    'app_session_title': '這次連線',
    'app_session_active': '已允許 {count} 個應用程式直接連線',
    'app_session_interrupted': '個別應用程式代理已中斷。請先停用，再重新啟用。',
    'app_session_unknown': '無法確認目前的個別應用程式代理狀態。',
    'app_session_connect': '連上 VPN 通道後即可使用已儲存的清單。',
    'app_session_requires':
        '需要雙棧 CONNECT-IP 通道、Kill Switch 及通道 DNS。請關閉本機和系統代理、區域網路存取、鏈式代理、廣告封鎖、網域規則及其他直連規則。',
    'app_session_save': '請先儲存清單，再為這次連線啟用。',
    'app_session_empty': '請在「直連」中新增應用程式並儲存。此模式下，兩份清單都有的應用程式會走通道。',
    'app_session_limit': '這次連線每份清單最多 {count} 個應用程式，路徑合計不得超過 48 KiB。',
    'app_session_paths': '每個應用程式的路徑都必須不同，且只能使用 ASCII 字元，不可包含 ~。只有大小寫不同的路徑視為重複。',
    'app_session_review': '將允許 {count} 個應用程式直接連線',
    'app_session_lifetime': '僅適用於新連線。請重新開啟相關應用程式。中斷 VPN 或切換網路後會停用個別應用程式代理。',
    'app_session_stop': '停用個別應用程式代理',
    'app_session_start': '為這次連線啟用',
    'app_session_confirm': '允許這些應用程式直連嗎？',
    'app_session_warning':
        '即使已開啟 Kill Switch，「直連」中的應用程式仍可在 VPN 通道外連線。網站可以看到你的原始 IP 位址。其他應用程式仍走通道。',
    'app_session_include': '此模式下，「代理」優先於「直連」。只有「直連」清單中未列入「代理」的應用程式會略過通道。',
    'app_session_policies':
        '無法確認 Windows 是否已為 IPv4 和 IPv6 同時啟用路由原則。請洽系統管理員確認。Usque 不會變更這兩項設定。',
    'app_session_image':
        '無法驗證所有應用程式。請選擇安裝在 Program Files 下的程式。不支援共用執行環境或目前使用者可改寫的程式。',
    'app_session_stop_failed': '無法確認個別應用程式代理已停用。請先中斷 VPN 再重試。',
    'app_session_failed': '無法確認變更。請重新整理並核對目前的連線和清單。',
    'desktop_per_app_limit': '每份清單最多 512 個應用程式，兩份清單及設定合計不得超過 256 KiB。',
    'desktop_per_app_selection': '儲存 VPN 應用程式選項不會變更目前的流量路徑。',
    'desktop_per_app_saved': '已儲存選項，目前的流量路徑未變更。',
    'desktop_per_app_unconfirmed': '無法確認已儲存的選項。請先重新載入再儲存。',
    'desktop_per_app_invalid': '請檢查應用程式路徑及兩份清單的大小。',
    'vpn_permission_request_failed': 'Android 無法開啟或確認 VPN 權限要求。請再試一次。',
    'vpn_permission_request_busy': '已有 VPN 權限要求待處理。請先完成該要求，再試一次。',
    'retry_disconnect': '重試中斷連線',
    'disconnect_cleanup_failed': '無法確認網路設定是否已還原。請重試中斷連線。',
    'hide_from_recents': "從最近使用的應用程式中隱藏",
    'hide_from_recents_help': "在最近使用的應用程式清單中隱藏 Usque，可透過應用程式圖示重新開啟。",
    'hide_recents_failed': "無法確認最近使用的應用程式設定，請重試後再使用此功能。",
    'hide_recents_loading': "正在確認最近使用的應用程式設定…",
    'ks_standby': '連線後生效',
    'home_exit_unknown': '尚未取得',
    'proxy_device_outputs': '本機流量',
    'proxy_exit_group': '出口',
    'proxy_listeners_group': '本機代理',
    'routing_action_direct': '直連',
    'routing_action_reject': '封鎖',
    'routing_action_proxy': '代理',
    'nq_advanced_metrics': '進階指標',
    'nq_attention_count': '{count} 項需要注意',
    'welcome_body': '接下來確認系統權限和 Cloudflare 條款，然後設定 WARP 帳號。',
    'diag_conclusion_issues': '{count} 項需要處理',
    'diag_conclusion_clear': '未發現問題',
    'nq_attention_hint': '執行診斷以找出原因。',
  },
  'zh_HK': {
    'app_session_unsupported':
        '目前的 Windows 或 Usque Agent 版本不支援按應用程式代理。你仍可儲存清單並使用 VPN。',
    'app_session_policy_check':
        '在 Windows 終端機執行以下唯讀指令。Usque 可識別英文、簡體中文及繁體中文的查詢結果。',
    'app_session_picker': '選擇應用程式 (.exe)',
    'app_session_add': '加入應用程式',
    'app_session_title': '今次連線',
    'app_session_active': '已允許 {count} 個應用程式直連',
    'app_session_interrupted': '按應用程式代理已中斷。請先停用，再重新啟用。',
    'app_session_unknown': '無法確認目前按應用程式代理的狀態。',
    'app_session_connect': '連接 VPN 隧道後即可使用已儲存的清單。',
    'app_session_requires':
        '需要雙棧 CONNECT-IP 隧道、Kill Switch 和隧道 DNS。請關閉本機和系統代理、區域網絡存取、鏈式代理、廣告封鎖、網域規則及其他直連規則。',
    'app_session_save': '請先儲存清單，再為今次連線啟用。',
    'app_session_empty': '請在「直連」加入應用程式並儲存。此模式下，兩份清單均有的應用程式會經隧道連線。',
    'app_session_limit': '今次連線每份清單最多可有 {count} 個應用程式，路徑合計不得超過 48 KiB。',
    'app_session_paths': '每個應用程式的路徑必須不同，只可使用 ASCII 字元，且不可包含 ~。只有大小寫不同的路徑會視為重複。',
    'app_session_review': '將允許 {count} 個應用程式直連',
    'app_session_lifetime': '只適用於新連線。請重新開啟相關應用程式。中斷 VPN 或切換網絡後，按應用程式代理會停用。',
    'app_session_stop': '停用按應用程式代理',
    'app_session_start': '為今次連線啟用',
    'app_session_confirm': '允許這些應用程式直連？',
    'app_session_warning':
        '即使已開啟 Kill Switch，「直連」內的應用程式仍可在 VPN 隧道外連線。網站可以看見你的原有 IP 地址。其他應用程式仍經隧道連線。',
    'app_session_include': '此模式下，「代理」優先於「直連」。只有「直連」清單中沒有列入「代理」的應用程式會繞過隧道。',
    'app_session_policies':
        '未能確認 Windows 是否已為 IPv4 和 IPv6 同時啟用路由原則。請聯絡管理員核對。Usque 不會更改這兩項設定。',
    'app_session_image':
        '未能驗證所有應用程式。請選擇安裝在 Program Files 內的程式。不支援共用執行環境或目前用戶可改寫的程式。',
    'app_session_stop_failed': '未能確認按應用程式代理已停用。請先中斷 VPN 再重試。',
    'app_session_failed': '未能確認更改。請重新整理並核對目前連線和清單。',
    'desktop_per_app_limit': '每份清單最多 512 個應用程式，兩份清單連同設定合計不可超過 256 KiB。',
    'desktop_per_app_selection': '儲存 VPN 應用程式選項不會更改目前的流量路徑。',
    'desktop_per_app_saved': '已儲存選項，目前的流量路徑未有更改。',
    'desktop_per_app_unconfirmed': '無法確認已儲存的選項。請先重新載入再儲存。',
    'desktop_per_app_invalid': '請檢查應用程式路徑及兩份清單的大小。',
    'vpn_permission_request_failed': 'Android 未能開啟或確認 VPN 權限要求。請再試一次。',
    'vpn_permission_request_busy': '已有 VPN 權限要求待處理。請先完成該要求，再試一次。',
    'retry_disconnect': '重試中斷連線',
    'disconnect_cleanup_failed': '未能確認網絡設定是否已還原。請重試中斷連線。',
    'hide_from_recents': "從最近使用的應用程式中隱藏",
    'hide_from_recents_help': "在最近使用的應用程式清單中隱藏 Usque，可透過應用程式圖示重新開啟。",
    'hide_recents_failed': "無法確認最近使用的應用程式設定，請重試後再使用此功能。",
    'hide_recents_loading': "正在確認最近使用的應用程式設定…",
    'ks_standby': '連線後生效',
    'home_exit_unknown': '尚未取得',
    'proxy_device_outputs': '本機流量',
    'proxy_exit_group': '出口',
    'proxy_listeners_group': '本機代理',
    'routing_action_direct': '直連',
    'routing_action_reject': '封鎖',
    'routing_action_proxy': '代理',
    'nq_advanced_metrics': '進階指標',
    'nq_attention_count': '{count} 項需要注意',
    'welcome_body': '接下來確認系統權限和 Cloudflare 條款，然後設定 WARP 帳戶。',
    'diag_conclusion_issues': '{count} 項需要處理',
    'diag_conclusion_clear': '未發現問題',
    'nq_attention_hint': '執行診斷以找出原因。',
  },
  'ja': {
    'app_session_unsupported':
        'この Windows または Usque Agent のバージョンではアプリごとのプロキシを利用できません。リストの保存と VPN の利用は引き続き可能です。',
    'app_session_policy_check':
        'Windows ターミナルで次の読み取り専用コマンドを実行してください。Usque は英語、簡体字中国語、繁体字中国語の結果を読み取れます。',
    'app_session_picker': 'アプリを選択 (.exe)',
    'app_session_add': 'アプリを追加',
    'app_session_title': '今回の接続',
    'app_session_active': '直接接続を許可したアプリ · {count} 個',
    'app_session_interrupted': 'アプリごとのプロキシが中断されました。一度停止してから再度お試しください。',
    'app_session_unknown': 'アプリごとのプロキシの状態を確認できませんでした。',
    'app_session_connect': '保存したリストを使うには VPN トンネルに接続してください。',
    'app_session_requires':
        'デュアルスタックの CONNECT-IP トンネル、Kill Switch、トンネル DNS が必要です。ローカルとシステムのプロキシ、LAN アクセス、チェーンプロキシ、広告ブロック、ドメインルール、その他の直接接続ルールをオフにしてください。',
    'app_session_save': '今回の接続に適用するには、先に選択を保存してください。',
    'app_session_empty':
        '「直接接続」にアプリを追加して保存してください。このモードでは両方のリストにあるアプリはトンネルを通ります。',
    'app_session_limit': '今回は各リスト最大 {count} 個、パスの合計は 48 KiB までです。',
    'app_session_paths':
        'アプリごとに異なるパスを指定してください。使えるのは ~ を除く ASCII 文字のみです。大文字と小文字だけが異なるパスは重複と見なされます。',
    'app_session_review': '直接接続を許可するアプリ · {count} 個',
    'app_session_lifetime':
        '新しい接続にのみ適用されます。アプリを開き直してください。VPN を切断するかネットワークを変更すると終了します。',
    'app_session_stop': 'アプリごとのプロキシを停止',
    'app_session_start': '今回の接続に適用',
    'app_session_confirm': '直接接続を許可しますか？',
    'app_session_warning':
        '「直接接続」のアプリは Kill Switch がオンでも VPN の外で通信でき、接続先に通常の IP アドレスが見えます。他のアプリはトンネルを通ります。',
    'app_session_include':
        'このモードでは「Usque 経由」が「直接接続」より優先されます。「直接接続」のみにあるアプリがトンネルを迂回します。',
    'app_session_policies':
        'Windows の IPv4 と IPv6 の両方でルーティングポリシーが有効かどうかを確認できませんでした。管理者に確認を依頼してください。Usque がこれらの設定を変更することはありません。',
    'app_session_image':
        'すべてのアプリを確認できませんでした。Program Files にインストールされたプログラムを選んでください。共有ランタイムとユーザーが書き込める場所は対象外です。',
    'app_session_stop_failed': '停止を確認できませんでした。VPN を切断してから再度お試しください。',
    'app_session_failed': '変更を確認できませんでした。更新して現在の接続とリストを確認してください。',
    'desktop_per_app_limit':
        '各リストは 512 アプリまでです。両方のリストと設定の合計を 256 KiB 以内にしてください。',
    'desktop_per_app_selection': 'VPN のアプリ選択を保存しても現在の通信経路は変わりません。',
    'desktop_per_app_saved': '選択を保存しました。通信経路は変わりません。',
    'desktop_per_app_unconfirmed': '保存済みの選択を確認できません。再読み込みしてから保存してください。',
    'desktop_per_app_invalid': 'アプリのパスと両方のリストのサイズを確認してください。',
    'vpn_permission_request_failed':
        'Android で VPN 権限の要求を開くか確認することができませんでした。もう一度お試しください。',
    'vpn_permission_request_busy': 'VPN 権限の要求が開いています。操作を完了してから再試行してください。',
    'retry_disconnect': '切断を再試行',
    'disconnect_cleanup_failed': 'ネットワーク設定の復元を確認できませんでした。切断を再試行してください。',
    'hide_from_recents': "最近使ったアプリから非表示",
    'hide_from_recents_help': "最近使ったアプリの一覧から Usque を非表示にします。アプリアイコンから再び開けます。",
    'hide_recents_failed': "最近使ったアプリの設定を確認できません。この機能を使う前に再試行してください。",
    'hide_recents_loading': "最近使ったアプリの設定を確認中…",
    'ks_standby': '接続時に有効',
    'home_exit_unknown': 'まだ取得していません',
    'proxy_device_outputs': 'このデバイスの通信',
    'proxy_exit_group': '出口',
    'proxy_listeners_group': 'ローカルプロキシ',
    'routing_action_direct': '直接接続',
    'routing_action_reject': 'ブロック',
    'routing_action_proxy': 'Usque 経由',
    'nq_advanced_metrics': '詳細な指標',
    'nq_attention_count': '{count} 件の注意事項',
    'welcome_body': '次にシステム権限と Cloudflare の規約を確認し、WARP アカウントを設定します。',
    'diag_conclusion_issues': '対応が必要な項目: {count}',
    'diag_conclusion_clear': '問題は見つかりませんでした',
    'nq_attention_hint': '診断を実行して原因を調べます。',
  },
  'ko': {
    'app_session_unsupported':
        '현재 Windows 또는 Usque Agent 버전은 앱별 프록시를 지원하지 않습니다. 목록 저장과 VPN 사용은 가능합니다.',
    'app_session_policy_check':
        'Windows 터미널에서 다음 읽기 전용 명령을 실행하세요. Usque는 영어, 중국어 간체 및 번체로 표시된 결과를 인식합니다.',
    'app_session_picker': '앱 선택(.exe)',
    'app_session_add': '앱 추가',
    'app_session_title': '이번 연결',
    'app_session_active': '직접 연결이 허용된 앱 {count}개',
    'app_session_interrupted': '앱별 프록시가 중단되었습니다. 사용을 종료한 후 다시 시도하세요.',
    'app_session_unknown': '현재 앱별 프록시 상태를 확인할 수 없습니다.',
    'app_session_connect': '저장한 목록을 사용하려면 VPN 터널에 연결하세요.',
    'app_session_requires':
        '듀얼 스택 CONNECT-IP 터널, Kill Switch, 터널 DNS가 필요합니다. 로컬 및 시스템 프록시, LAN 액세스, 체인 프록시, 광고 차단, 도메인 규칙과 다른 직접 연결 규칙을 끄세요.',
    'app_session_save': '먼저 선택한 앱을 저장한 후 이번 연결에 적용하세요.',
    'app_session_empty':
        '직접 연결에 앱을 추가하고 저장하세요. 이 모드에서는 두 목록에 모두 있는 앱이 터널을 사용합니다.',
    'app_session_limit': '이번 연결에서는 목록당 앱 {count}개까지, 전체 경로는 48 KiB까지 허용됩니다.',
    'app_session_paths':
        '앱마다 다른 경로를 지정하세요. ~를 제외한 ASCII 문자만 사용할 수 있습니다. 대소문자만 다른 경로는 중복으로 처리됩니다.',
    'app_session_review': '직접 연결을 허용할 앱 {count}개',
    'app_session_lifetime':
        '새 연결에만 적용됩니다. 앱을 다시 여세요. VPN 연결을 끊거나 네트워크를 변경하면 앱별 프록시가 종료됩니다.',
    'app_session_stop': '앱별 프록시 종료',
    'app_session_start': '이번 연결에 적용',
    'app_session_confirm': '직접 연결을 허용할까요?',
    'app_session_warning':
        '직접 연결 목록의 앱은 Kill Switch가 켜져 있어도 VPN 외부에서 통신할 수 있습니다. 사이트에 원래 IP 주소가 표시됩니다. 다른 앱은 터널을 사용합니다.',
    'app_session_include':
        '이 모드에서는 Usque 경유가 직접 연결보다 우선합니다. 직접 연결 목록에만 있는 앱이 터널을 우회합니다.',
    'app_session_policies':
        'Windows에서 IPv4와 IPv6 라우팅 정책이 모두 켜져 있는지 확인할 수 없습니다. 관리자에게 확인을 요청하세요. Usque는 이 설정을 변경하지 않습니다.',
    'app_session_image':
        '일부 앱을 확인하지 못했습니다. Program Files에 설치한 프로그램을 선택하세요. 공유 런타임과 사용자가 쓸 수 있는 위치는 지원하지 않습니다.',
    'app_session_stop_failed': '종료 여부를 확인할 수 없습니다. VPN 연결을 끊고 다시 시도하세요.',
    'app_session_failed': '변경을 확인할 수 없습니다. 새로고침한 후 현재 연결과 목록을 확인하세요.',
    'desktop_per_app_limit':
        '목록당 최대 512개 앱을 선택할 수 있습니다. 두 목록과 설정의 합계는 256 KiB 이하여야 합니다.',
    'desktop_per_app_selection': 'VPN 앱 선택을 저장해도 현재 트래픽 경로는 바뀌지 않습니다.',
    'desktop_per_app_saved': '선택을 저장했습니다. 트래픽 경로는 그대로입니다.',
    'desktop_per_app_unconfirmed': '저장된 선택을 확인할 수 없습니다. 다시 불러온 후 저장하세요.',
    'desktop_per_app_invalid': '앱 경로와 두 목록의 크기를 확인하세요.',
    'vpn_permission_request_failed':
        'Android에서 VPN 권한 요청을 열거나 확인할 수 없습니다. 다시 시도하세요.',
    'vpn_permission_request_busy': '이미 열린 VPN 권한 요청을 완료한 후 다시 시도하세요.',
    'retry_disconnect': '연결 해제 다시 시도',
    'disconnect_cleanup_failed': '네트워크 설정이 복원되었는지 확인할 수 없습니다. 연결 해제를 다시 시도하세요.',
    'hide_from_recents': "최근 앱에서 숨기기",
    'hide_from_recents_help': "최근 앱 목록에서 Usque를 숨깁니다. 앱 아이콘으로 다시 열 수 있습니다.",
    'hide_recents_failed': "최근 앱 설정을 확인할 수 없습니다. 이 기능을 사용하기 전에 다시 시도하세요.",
    'hide_recents_loading': "최근 앱 설정 확인 중…",
    'ks_standby': '연결 시 활성화',
    'home_exit_unknown': '아직 확인되지 않음',
    'proxy_device_outputs': '이 기기의 트래픽',
    'proxy_exit_group': '출구',
    'proxy_listeners_group': '로컬 프록시',
    'routing_action_direct': '직접 연결',
    'routing_action_reject': '차단',
    'routing_action_proxy': 'Usque 경유',
    'nq_advanced_metrics': '고급 지표',
    'nq_attention_count': '주의 필요 {count}개',
    'welcome_body': '다음으로 시스템 권한과 Cloudflare 약관을 확인한 뒤 WARP 계정을 설정합니다.',
    'diag_conclusion_issues': '조치 필요 {count}개',
    'diag_conclusion_clear': '문제가 발견되지 않았습니다',
    'nq_attention_hint': '진단을 실행해 원인을 찾으세요.',
  },
  'es': {
    'app_session_unsupported':
        'Esta versión de Windows o del agente de Usque no admite el enrutamiento por aplicación. Puedes guardar listas y usar la VPN.',
    'app_session_policy_check':
        'Ejecuta estos comandos de solo lectura en Terminal de Windows. Usque reconoce los resultados en inglés, chino simplificado y chino tradicional.',
    'app_session_picker': 'Elegir aplicación (.exe)',
    'app_session_add': 'Añadir aplicación',
    'app_session_title': 'Esta conexión',
    'app_session_active': 'Aplicaciones con acceso directo permitido · {count}',
    'app_session_interrupted':
        'Se interrumpió el proxy por aplicación. Desactívalo antes de volver a intentarlo.',
    'app_session_unknown':
        'No se pudo confirmar el estado del proxy por aplicación.',
    'app_session_connect':
        'Conéctate a un túnel VPN para usar una lista guardada.',
    'app_session_requires':
        'Usa un túnel CONNECT-IP de doble pila con Kill Switch y DNS del túnel. Desactiva los proxies locales y del sistema, el acceso a la LAN, el proxy en cadena, el bloqueo de anuncios, las reglas de dominio y otras rutas directas.',
    'app_session_save': 'Guarda la selección antes de usarla en esta conexión.',
    'app_session_empty':
        'Añade aplicaciones a «Directo» y guarda. En este modo, las aplicaciones que están en ambas listas usan el túnel.',
    'app_session_limit':
        'Se admiten hasta {count} aplicaciones por lista y 48 KiB de rutas en total para esta conexión.',
    'app_session_paths':
        'Usa una ruta distinta para cada aplicación, solo con caracteres ASCII y sin ~. Las rutas que solo difieren en mayúsculas y minúsculas se consideran duplicadas.',
    'app_session_review':
        'Aplicaciones elegidas para conexión directa · {count}',
    'app_session_lifetime':
        'Se aplica a conexiones nuevas. Vuelve a abrir las aplicaciones. Al desconectar la VPN o cambiar de red se desactiva el proxy por aplicación.',
    'app_session_stop': 'Desactivar el proxy por aplicación',
    'app_session_start': 'Usar en esta conexión',
    'app_session_confirm': '¿Permitir conexiones directas?',
    'app_session_warning':
        'Las aplicaciones de «Directo» pueden conectarse fuera de la VPN con Kill Switch activo. Los sitios pueden ver tu IP habitual. Las demás aplicaciones siguen usando el túnel.',
    'app_session_include':
        '«A través de Usque» tiene prioridad. Solo las aplicaciones que estén exclusivamente en «Directo» omiten el túnel.',
    'app_session_policies':
        'Usque no pudo confirmar si las directivas de enrutamiento de Windows están activadas para IPv4 e IPv6. Pide a un administrador que las revise. Usque no cambia estos ajustes.',
    'app_session_image':
        'No se pudieron verificar todas las aplicaciones. Elige programas instalados en Program Files. No se admiten entornos de ejecución compartidos ni ubicaciones donde el usuario pueda escribir.',
    'app_session_stop_failed':
        'No se pudo confirmar la desactivación. Desconecta la VPN antes de reintentarlo.',
    'app_session_failed':
        'No se pudo confirmar el cambio. Actualiza y comprueba la conexión y las listas.',
    'desktop_per_app_limit':
        'Elige hasta 512 aplicaciones por lista. Las dos listas y los ajustes juntos no pueden superar los 256 KiB.',
    'desktop_per_app_selection':
        'Guardar esta selección de VPN no cambia la ruta del tráfico actual.',
    'desktop_per_app_saved':
        'Selección guardada. El tráfico sigue la misma ruta.',
    'desktop_per_app_unconfirmed':
        'No se pudo confirmar la selección guardada. Vuelve a cargarla antes de guardar.',
    'desktop_per_app_invalid':
        'Comprueba las rutas de las aplicaciones y el tamaño de ambas listas.',
    'vpn_permission_request_failed':
        'Android no pudo abrir o verificar la solicitud de permiso de VPN. Vuelve a intentarlo.',
    'vpn_permission_request_busy':
        'Ya hay una solicitud de permiso de VPN abierta. Complétala antes de volver a intentarlo.',
    'retry_disconnect': 'Reintentar la desconexión',
    'disconnect_cleanup_failed':
        'No se pudo confirmar que se hayan restaurado los ajustes de red. Vuelve a intentar la desconexión.',
    'hide_from_recents': "Ocultar de las aplicaciones recientes",
    'hide_from_recents_help':
        "Oculta Usque de la lista de aplicaciones recientes. Puedes volver a abrirlo con el icono de la aplicación.",
    'hide_recents_failed':
        "No se pudo confirmar el ajuste de aplicaciones recientes. Reinténtalo antes de confiar en esta función.",
    'hide_recents_loading': "Comprobando el ajuste de aplicaciones recientes…",
    'ks_standby': 'Se activa al conectar',
    'home_exit_unknown': 'Aún no detectada',
    'proxy_device_outputs': 'Tráfico del dispositivo',
    'proxy_exit_group': 'Salida',
    'proxy_listeners_group': 'Proxies locales',
    'routing_action_direct': 'Directo',
    'routing_action_reject': 'Bloquear',
    'routing_action_proxy': 'A través de Usque',
    'nq_advanced_metrics': 'Métricas avanzadas',
    'nq_attention_count': '{count} requieren atención',
    'welcome_body':
        'A continuación, revisa los permisos del sistema y los términos de Cloudflare, y configura tu cuenta WARP.',
    'diag_conclusion_issues': '{count} requieren acción',
    'diag_conclusion_clear': 'No se encontraron problemas',
    'nq_attention_hint': 'Ejecuta el diagnóstico para encontrar la causa.',
  },
  'pt': {
    'app_session_unsupported':
        'Esta versão do Windows ou do Usque Agent não oferece roteamento por aplicativo. Você ainda pode salvar listas e usar a VPN.',
    'app_session_policy_check':
        'Execute estes comandos somente leitura no Terminal do Windows. O Usque reconhece os resultados em inglês, chinês simplificado e chinês tradicional.',
    'app_session_picker': 'Escolher aplicativo (.exe)',
    'app_session_add': 'Adicionar aplicativo',
    'app_session_title': 'Esta conexão',
    'app_session_active': 'Aplicativos com acesso direto permitido · {count}',
    'app_session_interrupted':
        'O proxy por aplicativo foi interrompido. Desative-o antes de tentar novamente.',
    'app_session_unknown':
        'Não foi possível confirmar o estado do proxy por aplicativo.',
    'app_session_connect':
        'Conecte-se a um túnel VPN para usar uma lista salva.',
    'app_session_requires':
        'Use um túnel CONNECT-IP de pilha dupla com Kill Switch e DNS do túnel. Desative os proxies locais e do sistema, o acesso à LAN, o proxy em cadeia, o bloqueio de anúncios, as regras de domínio e as outras rotas diretas.',
    'app_session_save': 'Salve a seleção antes de usá-la nesta conexão.',
    'app_session_empty':
        'Adicione aplicativos a “Direto” e salve. Neste modo, os aplicativos presentes nas duas listas usam o túnel.',
    'app_session_limit':
        'Use até {count} aplicativos por lista e 48 KiB de caminhos no total para esta conexão.',
    'app_session_paths':
        'Use um caminho diferente para cada aplicativo, apenas com caracteres ASCII e sem ~. Caminhos que diferem só por maiúsculas e minúsculas são considerados duplicados.',
    'app_session_review':
        'Aplicativos selecionados para conexão direta · {count}',
    'app_session_lifetime':
        'Vale para novas conexões. Reabra os aplicativos. Desconectar a VPN ou mudar de rede desativa o proxy por aplicativo.',
    'app_session_stop': 'Desativar proxy por aplicativo',
    'app_session_start': 'Usar nesta conexão',
    'app_session_confirm': 'Permitir conexões diretas?',
    'app_session_warning':
        'Os aplicativos em “Direto” podem se conectar fora da VPN com o Kill Switch ativo. Os sites podem ver seu IP habitual. Os demais aplicativos continuam no túnel.',
    'app_session_include':
        '“Via Usque” tem prioridade. Somente os aplicativos que aparecem apenas em “Direto” ignoram o túnel.',
    'app_session_policies':
        'O Usque não conseguiu confirmar se as políticas de roteamento do Windows estão ativadas para IPv4 e IPv6. Peça a um administrador que as confira. O Usque não altera essas configurações.',
    'app_session_image':
        'Não foi possível verificar todos os aplicativos. Escolha programas instalados em Program Files. Ambientes de execução compartilhados e locais em que o usuário pode gravar não são compatíveis.',
    'app_session_stop_failed':
        'Não foi possível confirmar a desativação. Desconecte a VPN antes de tentar novamente.',
    'app_session_failed':
        'Não foi possível confirmar a alteração. Atualize e confira a conexão e as listas.',
    'desktop_per_app_limit':
        'Escolha até 512 aplicativos por lista. As duas listas e as configurações juntas não podem exceder 256 KiB.',
    'desktop_per_app_selection':
        'Salvar esta seleção de VPN não altera a rota do tráfego atual.',
    'desktop_per_app_saved': 'Seleção salva. A rota do tráfego não mudou.',
    'desktop_per_app_unconfirmed':
        'Não foi possível confirmar a seleção salva. Recarregue antes de salvar.',
    'desktop_per_app_invalid':
        'Verifique os caminhos dos aplicativos e o tamanho das duas listas.',
    'vpn_permission_request_failed':
        'O Android não conseguiu abrir ou verificar a solicitação de permissão de VPN. Tente novamente.',
    'vpn_permission_request_busy':
        'Já há uma solicitação de permissão de VPN aberta. Conclua a solicitação antes de tentar novamente.',
    'retry_disconnect': 'Tentar desconectar novamente',
    'disconnect_cleanup_failed':
        'Não foi possível confirmar a restauração das configurações de rede. Tente desconectar novamente.',
    'hide_from_recents': "Ocultar dos apps recentes",
    'hide_from_recents_help':
        "Oculta o Usque da lista de apps recentes. Abra-o novamente pelo ícone do app.",
    'hide_recents_failed':
        "Não foi possível confirmar a configuração de apps recentes. Tente novamente antes de confiar neste recurso.",
    'hide_recents_loading': "Verificando a configuração de apps recentes…",
    'ks_standby': 'Ativa ao conectar',
    'home_exit_unknown': 'Ainda não detectada',
    'proxy_device_outputs': 'Tráfego do dispositivo',
    'proxy_exit_group': 'Saída',
    'proxy_listeners_group': 'Proxies locais',
    'routing_action_direct': 'Direto',
    'routing_action_reject': 'Bloquear',
    'routing_action_proxy': 'Via Usque',
    'nq_advanced_metrics': 'Métricas avançadas',
    'nq_attention_count': '{count} precisam de atenção',
    'welcome_body':
        'Em seguida, revise as permissões do sistema e os termos da Cloudflare e configure sua conta WARP.',
    'diag_conclusion_issues': '{count} precisam de ação',
    'diag_conclusion_clear': 'Nenhum problema encontrado',
    'nq_attention_hint': 'Execute o diagnóstico para encontrar a causa.',
  },
  'fr': {
    'app_session_unsupported':
        'Cette version de Windows ou de l’agent Usque ne gère pas le routage par application. Vous pouvez toujours enregistrer des listes et utiliser le VPN.',
    'app_session_policy_check':
        'Exécutez ces commandes en lecture seule dans le Terminal Windows. Usque reconnaît les résultats en anglais, en chinois simplifié et en chinois traditionnel.',
    'app_session_picker': 'Choisir une application (.exe)',
    'app_session_add': 'Ajouter une application',
    'app_session_title': 'Cette connexion',
    'app_session_active': 'Applications autorisées en accès direct · {count}',
    'app_session_interrupted':
        'Le proxy par application a été interrompu. Désactivez-le avant de réessayer.',
    'app_session_unknown':
        'Impossible de vérifier l’état du proxy par application.',
    'app_session_connect':
        'Connectez-vous à un tunnel VPN pour utiliser une liste enregistrée.',
    'app_session_requires':
        'Utilisez un tunnel CONNECT-IP à double pile avec Kill Switch et DNS du tunnel. Désactivez les proxys locaux et système, l’accès au réseau local, le proxy en chaîne, le blocage des publicités, les règles de domaine et les autres routes directes.',
    'app_session_save':
        'Enregistrez votre sélection avant de l’utiliser pour cette connexion.',
    'app_session_empty':
        'Ajoutez des applications à « Connexion directe » et enregistrez. Dans ce mode, les applications présentes dans les deux listes restent dans le tunnel.',
    'app_session_limit':
        'Pour cette connexion, limitez chaque liste à {count} applications et les chemins à 48 Kio au total.',
    'app_session_paths':
        'Utilisez un chemin distinct par application, avec uniquement des caractères ASCII et sans ~. Les chemins qui ne diffèrent que par la casse sont considérés comme identiques.',
    'app_session_review':
        'Applications choisies pour un accès direct · {count}',
    'app_session_lifetime':
        'S’applique aux nouvelles connexions. Rouvrez les applications. Le proxy par application s’arrête en cas de déconnexion du VPN ou de changement de réseau.',
    'app_session_stop': 'Désactiver le proxy par application',
    'app_session_start': 'Utiliser pour cette connexion',
    'app_session_confirm': 'Autoriser les connexions directes ?',
    'app_session_warning':
        'Les applications de « Connexion directe » peuvent sortir du VPN même avec Kill Switch activé. Les sites peuvent voir votre adresse IP habituelle. Les autres applications restent dans le tunnel.',
    'app_session_include':
        '« Via Usque » est prioritaire. Seules les applications figurant exclusivement dans « Connexion directe » contournent le tunnel.',
    'app_session_policies':
        'Usque n’a pas pu confirmer que les stratégies de routage Windows sont activées pour IPv4 et IPv6. Demandez à un administrateur de les vérifier. Usque ne modifie pas ces paramètres.',
    'app_session_image':
        'Impossible de vérifier toutes les applications. Choisissez des programmes installés dans Program Files. Les environnements d’exécution partagés et les dossiers modifiables par l’utilisateur ne sont pas pris en charge.',
    'app_session_stop_failed':
        'Impossible de confirmer l’arrêt. Déconnectez le VPN avant de réessayer.',
    'app_session_failed':
        'Impossible de confirmer la modification. Actualisez et vérifiez la connexion et les listes.',
    'desktop_per_app_limit':
        'Chaque liste peut contenir 512 applications. Les deux listes et les réglages ne doivent pas dépasser 256 KiB au total.',
    'desktop_per_app_selection':
        'Enregistrer cette sélection VPN ne change pas le routage actuel.',
    'desktop_per_app_saved':
        'Sélection enregistrée. Le routage reste inchangé.',
    'desktop_per_app_unconfirmed':
        'Impossible de confirmer la sélection enregistrée. Rechargez-la avant d’enregistrer.',
    'desktop_per_app_invalid':
        'Vérifiez les chemins des applications et la taille des deux listes.',
    'vpn_permission_request_failed':
        'Android n’a pas pu ouvrir ou vérifier la demande d’autorisation VPN. Réessayez.',
    'vpn_permission_request_busy':
        'Une demande d’autorisation VPN est déjà ouverte. Terminez-la avant de réessayer.',
    'retry_disconnect': 'Réessayer la déconnexion',
    'disconnect_cleanup_failed':
        'La restauration des paramètres réseau n’a pas pu être confirmée. Réessayez de vous déconnecter.',
    'hide_from_recents': "Masquer des applications récentes",
    'hide_from_recents_help':
        "Masque Usque dans la liste des applications récentes. Rouvrez-le avec son icône.",
    'hide_recents_failed':
        "Impossible de confirmer ce réglage. Réessayez avant de vous fier à cette fonction.",
    'hide_recents_loading':
        "Vérification du réglage des applications récentes…",
    'ks_standby': "S’active à la connexion",
    'home_exit_unknown': 'Pas encore détectée',
    'proxy_device_outputs': "Trafic de l’appareil",
    'proxy_exit_group': 'Sortie',
    'proxy_listeners_group': 'Proxys locaux',
    'routing_action_direct': 'Connexion directe',
    'routing_action_reject': 'Bloquer',
    'routing_action_proxy': 'Via Usque',
    'nq_advanced_metrics': 'Métriques avancées',
    'nq_attention_count': '{count} à surveiller',
    'welcome_body':
        'Vérifiez ensuite les autorisations système et les conditions de Cloudflare, puis configurez votre compte WARP.',
    'diag_conclusion_issues': '{count} à traiter',
    'diag_conclusion_clear': 'Aucun problème détecté',
    'nq_attention_hint': 'Lancez le diagnostic pour en trouver la cause.',
  },
  'de': {
    'app_session_unsupported':
        'Diese Version von Windows oder Usque Agent unterstützt kein App-Routing. Listen lassen sich weiterhin speichern und das VPN bleibt nutzbar.',
    'app_session_policy_check':
        'Diese Befehle im Windows-Terminal zeigen nur die aktuellen Einstellungen an. Usque erkennt Ergebnisse auf Englisch sowie in vereinfachtem und traditionellem Chinesisch.',
    'app_session_picker': 'Anwendung auswählen (.exe)',
    'app_session_add': 'App hinzufügen',
    'app_session_title': 'Diese Verbindung',
    'app_session_active': 'Apps mit erlaubtem Direktzugriff · {count}',
    'app_session_interrupted':
        'Der Proxy pro App wurde unterbrochen. Beende ihn vor einem neuen Versuch.',
    'app_session_unknown':
        'Der Status des Proxys pro App konnte nicht bestätigt werden.',
    'app_session_connect':
        'Stelle eine VPN-Tunnelverbindung her, um eine gespeicherte Liste zu verwenden.',
    'app_session_requires':
        'Verwende einen Dual-Stack-CONNECT-IP-Tunnel mit Kill Switch und Tunnel-DNS. Deaktiviere lokale Proxys, Systemproxy, LAN-Zugriff, Kettenproxy, Werbeblocker, Domainregeln und andere direkte Routen.',
    'app_session_save':
        'Speichere deine Auswahl, bevor du sie für diese Verbindung verwendest.',
    'app_session_empty':
        'Füge unter „Direkt“ Apps hinzu und speichere. Apps, die auf beiden Listen stehen, nutzen in diesem Modus den Tunnel.',
    'app_session_limit':
        'Pro Liste sind bis zu {count} Apps möglich. Die Pfade dürfen insgesamt 48 KiB belegen.',
    'app_session_paths':
        'Verwende für jede App einen eigenen Pfad mit ASCII-Zeichen ohne ~. Pfade, die sich nur in der Groß- und Kleinschreibung unterscheiden, gelten als identisch.',
    'app_session_review': 'Apps für den Direktzugriff · {count}',
    'app_session_lifetime':
        'Gilt für neue Verbindungen. Öffne die Apps erneut. Eine VPN-Trennung oder ein Netzwerkwechsel beendet den Proxy pro App.',
    'app_session_stop': 'Proxy pro App beenden',
    'app_session_start': 'Für diese Verbindung verwenden',
    'app_session_confirm': 'Direkte Verbindungen zulassen?',
    'app_session_warning':
        'Apps unter „Direkt“ können bei aktivem Kill Switch außerhalb des VPN kommunizieren. Websites können deine normale IP-Adresse sehen. Andere Apps bleiben im Tunnel.',
    'app_session_include':
        '„Über Usque“ hat Vorrang. Nur Apps, die ausschließlich unter „Direkt“ stehen, umgehen den Tunnel.',
    'app_session_policies':
        'Usque konnte nicht feststellen, ob die Windows-Routingrichtlinien für IPv4 und IPv6 aktiviert sind. Bitte einen Administrator, beide zu prüfen. Usque ändert diese Einstellungen nicht.',
    'app_session_image':
        'Einige Apps konnten nicht überprüft werden. Wähle unter Program Files installierte Programme. Gemeinsame Laufzeitumgebungen und für Benutzer beschreibbare Ordner werden nicht unterstützt.',
    'app_session_stop_failed':
        'Die Beendigung konnte nicht bestätigt werden. Trenne das VPN vor einem neuen Versuch.',
    'app_session_failed':
        'Die Änderung konnte nicht bestätigt werden. Aktualisiere die Ansicht und prüfe die Verbindung und die Listen.',
    'desktop_per_app_limit':
        'Wähle bis zu 512 Apps pro Liste aus. Beide Listen und die Einstellungen dürfen zusammen höchstens 256 KiB belegen.',
    'desktop_per_app_selection':
        'Das Speichern dieser VPN-Auswahl ändert den aktuellen Datenverkehr nicht.',
    'desktop_per_app_saved':
        'Auswahl gespeichert. Der Datenverkehr bleibt unverändert.',
    'desktop_per_app_unconfirmed':
        'Die gespeicherte Auswahl konnte nicht bestätigt werden. Lade sie vor dem Speichern erneut.',
    'desktop_per_app_invalid':
        'Prüfe die Anwendungspfade und die Größe beider Listen.',
    'vpn_permission_request_failed':
        'Android konnte die VPN-Berechtigungsanfrage nicht öffnen oder prüfen. Versuche es erneut.',
    'vpn_permission_request_busy':
        'Eine VPN-Berechtigungsanfrage ist bereits offen. Schließe sie ab und versuche es erneut.',
    'retry_disconnect': 'Trennen erneut versuchen',
    'disconnect_cleanup_failed':
        'Die Wiederherstellung der Netzwerkeinstellungen konnte nicht bestätigt werden. Versuche erneut, die Verbindung zu trennen.',
    'hide_from_recents': "Aus zuletzt verwendeten Apps ausblenden",
    'hide_from_recents_help':
        "Blendet Usque aus der Liste zuletzt verwendeter Apps aus. Über das App-Symbol kannst du es wieder öffnen.",
    'hide_recents_failed':
        "Die Einstellung konnte nicht bestätigt werden. Versuche es erneut, bevor du dich darauf verlässt.",
    'hide_recents_loading':
        "Einstellung für zuletzt verwendete Apps wird geprüft…",
    'ks_standby': 'Aktiv nach Verbindung',
    'home_exit_unknown': 'Noch nicht ermittelt',
    'proxy_device_outputs': 'Geräteverkehr',
    'proxy_exit_group': 'Ausgang',
    'proxy_listeners_group': 'Lokale Proxys',
    'routing_action_direct': 'Direkt',
    'routing_action_reject': 'Blockieren',
    'routing_action_proxy': 'Über Usque',
    'nq_advanced_metrics': 'Erweiterte Messwerte',
    'nq_attention_count': '{count} mit Auffälligkeiten',
    'welcome_body':
        'Prüfe als Nächstes die Systemberechtigungen und die Cloudflare-Bedingungen und richte dann dein WARP-Konto ein.',
    'diag_conclusion_issues': '{count} erfordern Handeln',
    'diag_conclusion_clear': 'Keine Probleme gefunden',
    'nq_attention_hint': 'Starte die Diagnose, um die Ursache zu finden.',
  },
  'nl': {
    'app_session_unsupported':
        'Deze versie van Windows of de Usque-agent ondersteunt geen routering per app. Je kunt nog steeds lijsten opslaan en de VPN gebruiken.',
    'app_session_policy_check':
        'Voer deze opdrachten uit in Windows Terminal om de instellingen alleen te bekijken. Usque herkent resultaten in het Engels, vereenvoudigd Chinees en traditioneel Chinees.',
    'app_session_picker': 'Toepassing kiezen (.exe)',
    'app_session_add': 'App toevoegen',
    'app_session_title': 'Deze verbinding',
    'app_session_active': 'Apps met toestemming voor directe toegang · {count}',
    'app_session_interrupted':
        'De proxy per app is onderbroken. Schakel deze uit voordat je het opnieuw probeert.',
    'app_session_unknown':
        'De status van de proxy per app kon niet worden bevestigd.',
    'app_session_connect':
        'Maak verbinding met een VPN-tunnel om een opgeslagen lijst te gebruiken.',
    'app_session_requires':
        'Gebruik een dualstack CONNECT-IP-tunnel met Kill Switch en tunnel-DNS. Schakel lokale proxy’s, de systeemproxy, LAN-toegang, ketenproxy, advertentieblokkering, domeinregels en andere rechtstreekse routes uit.',
    'app_session_save':
        'Sla je selectie op voordat je deze voor deze verbinding gebruikt.',
    'app_session_empty':
        'Voeg apps toe aan ‘Rechtstreeks’ en sla op. Apps op beide lijsten blijven in deze modus in de tunnel.',
    'app_session_limit':
        'Gebruik maximaal {count} apps per lijst en in totaal 48 KiB aan paden voor deze verbinding.',
    'app_session_paths':
        'Gebruik voor elke app een ander pad met alleen ASCII-tekens en zonder ~. Verschillen tussen hoofdletters en kleine letters tellen niet mee.',
    'app_session_review': 'Apps voor rechtstreekse toegang · {count}',
    'app_session_lifetime':
        'Geldt voor nieuwe verbindingen. Open de apps opnieuw. De proxy per app stopt als je de VPN verbreekt of van netwerk wisselt.',
    'app_session_stop': 'Proxy per app stoppen',
    'app_session_start': 'Voor deze verbinding gebruiken',
    'app_session_confirm': 'Rechtstreekse verbindingen toestaan?',
    'app_session_warning':
        'Apps onder ‘Rechtstreeks’ kunnen buiten de VPN verbinding maken als Kill Switch aanstaat. Sites kunnen je gewone IP-adres zien. Andere apps blijven in de tunnel.',
    'app_session_include':
        '‘Via Usque’ heeft voorrang. Alleen apps die uitsluitend onder ‘Rechtstreeks’ staan, omzeilen de tunnel.',
    'app_session_policies':
        'Usque kon niet vaststellen of het Windows-routeringsbeleid voor zowel IPv4 als IPv6 is ingeschakeld. Vraag een beheerder dit te controleren. Usque wijzigt deze instellingen niet.',
    'app_session_image':
        'Sommige apps konden niet worden gecontroleerd. Kies programma’s die in Program Files zijn geïnstalleerd. Gedeelde runtimes en mappen waarin gebruikers kunnen schrijven worden niet ondersteund.',
    'app_session_stop_failed':
        'Het stoppen kon niet worden bevestigd. Verbreek de VPN voordat je het opnieuw probeert.',
    'app_session_failed':
        'De wijziging kon niet worden bevestigd. Vernieuw en controleer de verbinding en de lijsten.',
    'desktop_per_app_limit':
        'Kies maximaal 512 apps per lijst. Beide lijsten en de instellingen mogen samen niet groter zijn dan 256 KiB.',
    'desktop_per_app_selection':
        'Deze VPN-selectie opslaan verandert de huidige verkeersroute niet.',
    'desktop_per_app_saved':
        'Selectie opgeslagen. De verkeersroute is ongewijzigd.',
    'desktop_per_app_unconfirmed':
        'De opgeslagen selectie kon niet worden bevestigd. Laad deze opnieuw voordat je opslaat.',
    'desktop_per_app_invalid':
        'Controleer de app-paden en de grootte van beide lijsten.',
    'vpn_permission_request_failed':
        'Android kon het verzoek om VPN-toestemming niet openen of controleren. Probeer het opnieuw.',
    'vpn_permission_request_busy':
        'Er staat al een verzoek om VPN-toestemming open. Rond het af en probeer het opnieuw.',
    'retry_disconnect': 'Verbinding opnieuw verbreken',
    'disconnect_cleanup_failed':
        'Het herstel van de netwerkinstellingen kon niet worden bevestigd. Probeer de verbinding opnieuw te verbreken.',
    'hide_from_recents': "Verbergen in recente apps",
    'hide_from_recents_help':
        "Verberg Usque in de lijst met recente apps. Open de app opnieuw via het app-pictogram.",
    'hide_recents_failed':
        "De instelling voor recente apps kon niet worden bevestigd. Probeer het opnieuw voordat je erop vertrouwt.",
    'hide_recents_loading': "Instelling voor recente apps controleren…",
    'ks_standby': 'Actief na verbinden',
    'home_exit_unknown': 'Nog niet vastgesteld',
    'proxy_device_outputs': 'Apparaatverkeer',
    'proxy_exit_group': 'Uitgang',
    'proxy_listeners_group': "Lokale proxy’s",
    'routing_action_direct': 'Rechtstreeks',
    'routing_action_reject': 'Blokkeren',
    'routing_action_proxy': 'Via Usque',
    'nq_advanced_metrics': 'Geavanceerde meetwaarden',
    'nq_attention_count': '{count} vragen aandacht',
    'welcome_body':
        'Controleer vervolgens de systeemrechten en de voorwaarden van Cloudflare en stel daarna je WARP-account in.',
    'diag_conclusion_issues': '{count} vragen actie',
    'diag_conclusion_clear': 'Geen problemen gevonden',
    'nq_attention_hint': 'Voer de diagnose uit om de oorzaak te vinden.',
  },
  'it': {
    'app_session_unsupported':
        'Questa versione di Windows o di Usque Agent non supporta il routing per app. Puoi comunque salvare gli elenchi e usare la VPN.',
    'app_session_policy_check':
        'Esegui questi comandi di sola lettura in Terminale Windows. Usque riconosce i risultati in inglese, cinese semplificato e cinese tradizionale.',
    'app_session_picker': 'Scegli applicazione (.exe)',
    'app_session_add': 'Aggiungi app',
    'app_session_title': 'Questa connessione',
    'app_session_active': 'Accesso diretto consentito · {count} app',
    'app_session_interrupted':
        'Il proxy per app è stato interrotto. Disattivalo prima di riprovare.',
    'app_session_unknown': 'Impossibile verificare lo stato del proxy per app.',
    'app_session_connect':
        'Connettiti a un tunnel VPN per usare un elenco salvato.',
    'app_session_requires':
        'Usa un tunnel CONNECT-IP dual stack con Kill Switch e DNS del tunnel. Disattiva i proxy locali e di sistema, l’accesso alla LAN, il proxy a catena, il blocco degli annunci, le regole di dominio e gli altri percorsi diretti.',
    'app_session_save':
        'Salva la selezione prima di usarla per questa connessione.',
    'app_session_empty':
        'Aggiungi app a «Diretto» e salva. In questa modalità le app presenti in entrambi gli elenchi restano nel tunnel.',
    'app_session_limit':
        'Usa fino a {count} app per elenco e 48 KiB di percorsi in totale per questa connessione.',
    'app_session_paths':
        'Usa un percorso diverso per ogni app, solo con caratteri ASCII e senza ~. I percorsi che differiscono solo per maiuscole e minuscole sono considerati duplicati.',
    'app_session_review': 'App scelte per la connessione diretta · {count}',
    'app_session_lifetime':
        'Si applica alle nuove connessioni. Riapri le app. Il proxy per app si disattiva se disconnetti la VPN o cambi rete.',
    'app_session_stop': 'Disattiva proxy per app',
    'app_session_start': 'Usa per questa connessione',
    'app_session_confirm': 'Consentire connessioni dirette?',
    'app_session_warning':
        'Le app in «Diretto» possono connettersi fuori dalla VPN con Kill Switch attivo. I siti possono vedere il tuo indirizzo IP abituale. Le altre app restano nel tunnel.',
    'app_session_include':
        '«Tramite Usque» ha la precedenza. Solo le app presenti esclusivamente in «Diretto» aggirano il tunnel.',
    'app_session_policies':
        'Usque non ha potuto verificare se i criteri di routing di Windows sono attivi per IPv4 e IPv6. Chiedi a un amministratore di controllarli. Usque non modifica queste impostazioni.',
    'app_session_image':
        'Impossibile verificare tutte le app. Scegli programmi installati in Program Files. Gli ambienti di esecuzione condivisi e le cartelle modificabili dall’utente non sono supportati.',
    'app_session_stop_failed':
        'Impossibile confermare la disattivazione. Disconnetti la VPN prima di riprovare.',
    'app_session_failed':
        'Impossibile confermare la modifica. Aggiorna e verifica la connessione e gli elenchi.',
    'desktop_per_app_limit':
        'Scegli fino a 512 app per elenco. I due elenchi e le impostazioni non possono superare 256 KiB in totale.',
    'desktop_per_app_selection':
        'Salvare questa selezione VPN non modifica il percorso del traffico attuale.',
    'desktop_per_app_saved':
        'Selezione salvata. Il percorso del traffico non è cambiato.',
    'desktop_per_app_unconfirmed':
        'Impossibile confermare la selezione salvata. Ricaricala prima di salvare.',
    'desktop_per_app_invalid':
        'Verifica i percorsi delle app e le dimensioni di entrambi gli elenchi.',
    'vpn_permission_request_failed':
        'Android non ha potuto aprire o verificare la richiesta di autorizzazione VPN. Riprova.',
    'vpn_permission_request_busy':
        'Una richiesta di autorizzazione VPN è già aperta. Completala prima di riprovare.',
    'retry_disconnect': 'Riprova a disconnetterti',
    'disconnect_cleanup_failed':
        'Impossibile confermare il ripristino delle impostazioni di rete. Riprova a disconnetterti.',
    'hide_from_recents': "Nascondi dalle app recenti",
    'hide_from_recents_help':
        "Nasconde Usque dall’elenco delle app recenti. Puoi riaprirlo tramite l’icona dell’app.",
    'hide_recents_failed':
        "Impossibile confermare l’impostazione delle app recenti. Riprova prima di affidarti a questa funzione.",
    'hide_recents_loading': "Verifica dell’impostazione delle app recenti…",
    'ks_standby': 'Si attiva alla connessione',
    'home_exit_unknown': 'Non ancora rilevata',
    'proxy_device_outputs': 'Traffico del dispositivo',
    'proxy_exit_group': 'Uscita',
    'proxy_listeners_group': 'Proxy locali',
    'routing_action_direct': 'Diretto',
    'routing_action_reject': 'Blocca',
    'routing_action_proxy': 'Tramite Usque',
    'nq_advanced_metrics': 'Metriche avanzate',
    'nq_attention_count': '{count} da controllare',
    'welcome_body':
        'Ora controlla i permessi di sistema e i termini di Cloudflare, poi configura il tuo account WARP.',
    'diag_conclusion_issues': '{count} da risolvere',
    'diag_conclusion_clear': 'Nessun problema rilevato',
    'nq_attention_hint': 'Esegui la diagnostica per trovare la causa.',
  },
  'ru': {
    'app_session_unsupported':
        'Текущая версия Windows или агента Usque не поддерживает маршрутизацию по приложениям. Вы по-прежнему можете сохранять списки и пользоваться VPN.',
    'app_session_policy_check':
        'Выполните эти команды в Терминале Windows. Они только показывают настройки. Usque распознаёт результаты на английском и китайском языках, включая упрощённое и традиционное письмо.',
    'app_session_picker': 'Выбрать приложение (.exe)',
    'app_session_add': 'Добавить приложение',
    'app_session_title': 'Текущее подключение',
    'app_session_active': 'С прямым доступом · {count}',
    'app_session_interrupted':
        'Работа прокси по приложениям прервана. Отключите его перед повторной попыткой.',
    'app_session_unknown':
        'Не удалось проверить состояние прокси по приложениям.',
    'app_session_connect':
        'Подключитесь к VPN-туннелю, чтобы использовать сохранённый список.',
    'app_session_requires':
        'Нужен туннель CONNECT-IP с IPv4 и IPv6, Kill Switch и DNS туннеля. Отключите локальные и системные прокси, доступ к локальной сети, цепной прокси, блокировку рекламы, правила для доменов и другие прямые маршруты.',
    'app_session_save':
        'Сохраните выбор перед применением к этому подключению.',
    'app_session_empty':
        'Добавьте приложения в «Напрямую» и сохраните. В этом режиме приложения, добавленные в оба списка, используют туннель.',
    'app_session_limit':
        'До {count} приложений в каждом списке. Суммарный размер путей для этого подключения не должен превышать 48 КиБ.',
    'app_session_paths':
        'Для каждого приложения укажите отдельный путь, используя только символы ASCII без ~. Пути, различающиеся только регистром, считаются одинаковыми.',
    'app_session_review': 'Приложений для прямого подключения · {count}',
    'app_session_lifetime':
        'Действует для новых соединений. Перезапустите приложения. При отключении VPN или смене сети прокси по приложениям отключится.',
    'app_session_stop': 'Отключить прокси по приложениям',
    'app_session_start': 'Применить к этому подключению',
    'app_session_confirm': 'Разрешить прямые подключения?',
    'app_session_warning':
        'Приложения из списка «Напрямую» могут выходить в сеть в обход VPN при включённом Kill Switch. Сайты увидят ваш обычный IP-адрес. Остальные приложения останутся в туннеле.',
    'app_session_include':
        'Список «Через Usque» имеет приоритет. Только приложения, которые есть исключительно в списке «Напрямую», обходят туннель.',
    'app_session_policies':
        'Приложению Usque не удалось подтвердить, что в Windows включены политики маршрутизации для IPv4 и IPv6. Попросите администратора проверить их. Usque не меняет эти параметры.',
    'app_session_image':
        'Не удалось проверить все приложения. Выберите программы из Program Files. Общие среды выполнения и каталоги с правом записи для пользователя не поддерживаются.',
    'app_session_stop_failed':
        'Не удалось подтвердить отключение. Отключите VPN перед повторной попыткой.',
    'app_session_failed':
        'Не удалось подтвердить изменение. Обновите данные и проверьте подключение и списки.',
    'desktop_per_app_limit':
        'В каждом списке может быть до 512 приложений. Общий размер обоих списков и настроек не должен превышать 256 КиБ.',
    'desktop_per_app_selection':
        'Сохранение этого списка приложений VPN не изменит текущий маршрут трафика.',
    'desktop_per_app_saved': 'Выбор сохранён. Маршрут трафика не изменился.',
    'desktop_per_app_unconfirmed':
        'Не удалось подтвердить сохранённый выбор. Перед сохранением загрузите его заново.',
    'desktop_per_app_invalid':
        'Проверьте пути к приложениям и размер обоих списков.',
    'vpn_permission_request_failed':
        'Android не удалось открыть или проверить запрос разрешения на VPN. Попробуйте ещё раз.',
    'vpn_permission_request_busy':
        'Запрос разрешения на VPN уже открыт. Завершите его и повторите попытку.',
    'retry_disconnect': 'Повторить отключение',
    'disconnect_cleanup_failed':
        'Не удалось подтвердить восстановление настроек сети. Повторите отключение.',
    'hide_from_recents': "Скрывать из недавних приложений",
    'hide_from_recents_help':
        "Скрывает Usque из списка недавних приложений. Открыть его снова можно через значок приложения.",
    'hide_recents_failed':
        "Не удалось подтвердить настройку недавних приложений. Повторите попытку, прежде чем полагаться на эту функцию.",
    'hide_recents_loading': "Проверка настройки недавних приложений…",
    'ks_standby': 'Включится при подключении',
    'home_exit_unknown': 'Ещё не определён',
    'proxy_device_outputs': 'Трафик устройства',
    'proxy_exit_group': 'Выход',
    'proxy_listeners_group': 'Локальные прокси',
    'routing_action_direct': 'Напрямую',
    'routing_action_reject': 'Блокировать',
    'routing_action_proxy': 'Через Usque',
    'nq_advanced_metrics': 'Расширенные показатели',
    'nq_attention_count': 'Требуют внимания: {count}',
    'welcome_body':
        'Далее проверьте системные разрешения и условия Cloudflare, затем настройте аккаунт WARP.',
    'diag_conclusion_issues': 'Требуют действий: {count}',
    'diag_conclusion_clear': 'Проблем не найдено',
    'nq_attention_hint': 'Запустите диагностику, чтобы найти причину.',
  },
  'uk': {
    'app_session_unsupported':
        'Ця версія Windows або агента Usque не підтримує маршрутизацію за програмами. Ви можете зберігати списки й користуватися VPN.',
    'app_session_policy_check':
        'Виконайте ці команди в Терміналі Windows. Вони лише показують налаштування. Usque розпізнає результати англійською та китайською мовами зі спрощеним і традиційним письмом.',
    'app_session_picker': 'Вибрати програму (.exe)',
    'app_session_add': 'Додати програму',
    'app_session_title': 'Поточне з’єднання',
    'app_session_active': 'Програми з дозволом на пряме з’єднання · {count}',
    'app_session_interrupted':
        'Роботу проксі для окремих програм перервано. Вимкніть його перед повторною спробою.',
    'app_session_unknown':
        'Не вдалося перевірити стан проксі для окремих програм.',
    'app_session_connect':
        'Підключіться до VPN-тунелю, щоб використати збережений список.',
    'app_session_requires':
        'Потрібен тунель CONNECT-IP з IPv4 та IPv6, Kill Switch і DNS тунелю. Вимкніть локальні й системні проксі, доступ до локальної мережі, ланцюговий проксі, блокування реклами, правила для доменів та інші прямі маршрути.',
    'app_session_save':
        'Збережіть вибір перед застосуванням до цього з’єднання.',
    'app_session_empty':
        'Додайте програми до списку «Напряму» й збережіть його. У цьому режимі програми, додані до обох списків, використовують тунель.',
    'app_session_limit':
        'До {count} програм у кожному списку. Загальний розмір шляхів для цього з’єднання не має перевищувати 48 КіБ.',
    'app_session_paths':
        'Для кожної програми вкажіть окремий шлях лише із символів ASCII без ~. Шляхи, що відрізняються лише регістром, вважаються однаковими.',
    'app_session_review': 'Програм для прямого з’єднання · {count}',
    'app_session_lifetime':
        'Діє для нових з’єднань. Перезапустіть програми. Після відключення VPN або зміни мережі проксі для окремих програм вимкнеться.',
    'app_session_stop': 'Вимкнути проксі для окремих програм',
    'app_session_start': 'Застосувати до цього з’єднання',
    'app_session_confirm': 'Дозволити прямі з’єднання?',
    'app_session_warning':
        'Програми зі списку «Напряму» можуть підключатися в обхід VPN з увімкненим Kill Switch. Сайти бачитимуть вашу звичайну IP-адресу. Інші програми залишаться в тунелі.',
    'app_session_include':
        'Список «Через Usque» має пріоритет. Тунель обходять лише програми, які є тільки в списку «Напряму».',
    'app_session_policies':
        'Програмі Usque не вдалося підтвердити, що у Windows увімкнено політики маршрутизації для IPv4 та IPv6. Попросіть адміністратора перевірити їх. Usque не змінює ці налаштування.',
    'app_session_image':
        'Не вдалося перевірити всі програми. Виберіть програми з Program Files. Спільні середовища виконання й теки з правом запису для користувача не підтримуються.',
    'app_session_stop_failed':
        'Не вдалося підтвердити вимкнення. Відключіть VPN перед повторною спробою.',
    'app_session_failed':
        'Не вдалося підтвердити зміну. Оновіть дані та перевірте з’єднання і списки.',
    'desktop_per_app_limit':
        'У кожному списку може бути до 512 програм. Загальний розмір обох списків і налаштувань не має перевищувати 256 КіБ.',
    'desktop_per_app_selection':
        'Збереження вибраних програм VPN не змінить поточний маршрут трафіку.',
    'desktop_per_app_saved': 'Вибір збережено. Маршрут трафіку не змінився.',
    'desktop_per_app_unconfirmed':
        'Не вдалося підтвердити збережений вибір. Перед збереженням завантажте його знову.',
    'desktop_per_app_invalid':
        'Перевірте шляхи до програм і розмір обох списків.',
    'vpn_permission_request_failed':
        'Android не вдалося відкрити або перевірити запит дозволу на VPN. Спробуйте ще раз.',
    'vpn_permission_request_busy':
        'Запит дозволу на VPN вже відкрито. Завершіть його та спробуйте ще раз.',
    'retry_disconnect': 'Повторити відключення',
    'disconnect_cleanup_failed':
        'Не вдалося підтвердити відновлення мережевих налаштувань. Повторіть відключення.',
    'hide_from_recents': "Приховувати з нещодавніх програм",
    'hide_from_recents_help':
        "Приховує Usque зі списку нещодавніх програм. Відкрити його знову можна через значок програми.",
    'hide_recents_failed':
        "Не вдалося підтвердити налаштування нещодавніх програм. Спробуйте ще раз, перш ніж покладатися на цю функцію.",
    'hide_recents_loading': "Перевірка налаштування нещодавніх програм…",
    'ks_standby': 'Увімкнеться під час підключення',
    'home_exit_unknown': 'Ще не визначено',
    'proxy_device_outputs': 'Трафік пристрою',
    'proxy_exit_group': 'Вихід',
    'proxy_listeners_group': 'Локальні проксі',
    'routing_action_direct': 'Напряму',
    'routing_action_reject': 'Блокувати',
    'routing_action_proxy': 'Через Usque',
    'nq_advanced_metrics': 'Розширені показники',
    'nq_attention_count': 'Потребують уваги: {count}',
    'welcome_body':
        'Далі перевірте системні дозволи та умови Cloudflare, а потім налаштуйте обліковий запис WARP.',
    'diag_conclusion_issues': 'Потребують дій: {count}',
    'diag_conclusion_clear': 'Проблем не знайдено',
    'nq_attention_hint': 'Запустіть діагностику, щоб знайти причину.',
  },
  'pl': {
    'app_session_unsupported':
        'Ta wersja systemu Windows lub agenta Usque nie obsługuje routingu dla aplikacji. Nadal możesz zapisywać listy i korzystać z VPN.',
    'app_session_policy_check':
        'Uruchom te polecenia w Terminalu Windows. Służą tylko do odczytu. Usque rozpoznaje wyniki w języku angielskim oraz w uproszczonym i tradycyjnym języku chińskim.',
    'app_session_picker': 'Wybierz aplikację (.exe)',
    'app_session_add': 'Dodaj aplikację',
    'app_session_title': 'Bieżące połączenie',
    'app_session_active':
        'Aplikacje z zezwoleniem na połączenie bezpośrednie · {count}',
    'app_session_interrupted':
        'Działanie proxy według aplikacji zostało przerwane. Wyłącz je przed kolejną próbą.',
    'app_session_unknown':
        'Nie udało się potwierdzić stanu proxy według aplikacji.',
    'app_session_connect':
        'Połącz się z tunelem VPN, aby użyć zapisanej listy.',
    'app_session_requires':
        'Użyj tunelu CONNECT-IP z IPv4 i IPv6, funkcją Kill Switch i DNS tunelu. Wyłącz lokalne i systemowe proxy, dostęp do sieci LAN, proxy łańcuchowe, blokowanie reklam, reguły domen i inne trasy bezpośrednie.',
    'app_session_save':
        'Zapisz wybór przed zastosowaniem go do tego połączenia.',
    'app_session_empty':
        'Dodaj aplikacje do listy „Bezpośrednio” i zapisz. Aplikacje obecne na obu listach korzystają w tym trybie z tunelu.',
    'app_session_limit':
        'Limit na listę wynosi {count} aplikacji. Łączny rozmiar ścieżek dla tego połączenia to maksymalnie 48 KiB.',
    'app_session_paths':
        'Użyj osobnej ścieżki dla każdej aplikacji. Dozwolone są tylko znaki ASCII bez ~. Ścieżki różniące się wyłącznie wielkością liter są traktowane jako identyczne.',
    'app_session_review': 'Aplikacje do połączenia bezpośredniego · {count}',
    'app_session_lifetime':
        'Dotyczy nowych połączeń. Uruchom aplikacje ponownie. Rozłączenie VPN lub zmiana sieci wyłącza proxy według aplikacji.',
    'app_session_stop': 'Wyłącz proxy według aplikacji',
    'app_session_start': 'Użyj dla tego połączenia',
    'app_session_confirm': 'Zezwolić na połączenia bezpośrednie?',
    'app_session_warning':
        'Aplikacje z listy „Bezpośrednio” mogą łączyć się poza VPN przy włączonej funkcji Kill Switch. Witryny mogą zobaczyć Twój zwykły adres IP. Pozostałe aplikacje nadal korzystają z tunelu.',
    'app_session_include':
        'Lista „Przez Usque” ma pierwszeństwo. Tunel omijają tylko aplikacje znajdujące się wyłącznie na liście „Bezpośrednio”.',
    'app_session_policies':
        'Usque nie może potwierdzić, czy zasady routingu systemu Windows są włączone dla IPv4 i IPv6. Poproś administratora o ich sprawdzenie. Usque nie zmienia tych ustawień.',
    'app_session_image':
        'Nie udało się zweryfikować wszystkich aplikacji. Wybierz programy z Program Files. Współdzielone środowiska uruchomieniowe i foldery z prawem zapisu dla użytkownika nie są obsługiwane.',
    'app_session_stop_failed':
        'Nie udało się potwierdzić wyłączenia. Rozłącz VPN przed kolejną próbą.',
    'app_session_failed':
        'Nie udało się potwierdzić zmiany. Odśwież i sprawdź połączenie oraz listy.',
    'desktop_per_app_limit':
        'Wybierz maksymalnie 512 aplikacji na listę. Łączny rozmiar obu list i ustawień nie może przekraczać 256 KiB.',
    'desktop_per_app_selection':
        'Zapisanie wyboru aplikacji VPN nie zmieni bieżącej trasy ruchu.',
    'desktop_per_app_saved': 'Zapisano wybór. Trasa ruchu pozostaje bez zmian.',
    'desktop_per_app_unconfirmed':
        'Nie udało się potwierdzić zapisanego wyboru. Wczytaj go ponownie przed zapisaniem.',
    'desktop_per_app_invalid': 'Sprawdź ścieżki aplikacji i rozmiar obu list.',
    'vpn_permission_request_failed':
        'Android nie mógł otworzyć ani sprawdzić prośby o zgodę na VPN. Spróbuj ponownie.',
    'vpn_permission_request_busy':
        'Prośba o zgodę na VPN jest już otwarta. Zakończ ją i spróbuj ponownie.',
    'retry_disconnect': 'Ponów rozłączanie',
    'disconnect_cleanup_failed':
        'Nie udało się potwierdzić przywrócenia ustawień sieciowych. Spróbuj ponownie się rozłączyć.',
    'hide_from_recents': "Ukryj w ostatnich aplikacjach",
    'hide_from_recents_help':
        "Ukrywa Usque na liście ostatnich aplikacji. Otwórz ponownie za pomocą ikony aplikacji.",
    'hide_recents_failed':
        "Nie udało się potwierdzić ustawienia ostatnich aplikacji. Spróbuj ponownie, zanim polegasz na tej funkcji.",
    'hide_recents_loading': "Sprawdzanie ustawienia ostatnich aplikacji…",
    'ks_standby': 'Włączy się po połączeniu',
    'home_exit_unknown': 'Jeszcze nie ustalono',
    'proxy_device_outputs': 'Ruch urządzenia',
    'proxy_exit_group': 'Wyjście',
    'proxy_listeners_group': 'Lokalne proxy',
    'routing_action_direct': 'Bezpośrednio',
    'routing_action_reject': 'Blokuj',
    'routing_action_proxy': 'Przez Usque',
    'nq_advanced_metrics': 'Zaawansowane wskaźniki',
    'nq_attention_count': 'Wymaga uwagi: {count}',
    'welcome_body':
        'Następnie sprawdź uprawnienia systemowe i warunki Cloudflare, a potem skonfiguruj konto WARP.',
    'diag_conclusion_issues': 'Wymaga działania: {count}',
    'diag_conclusion_clear': 'Nie znaleziono problemów',
    'nq_attention_hint': 'Uruchom diagnostykę, aby znaleźć przyczynę.',
  },
  'fa': {
    'app_session_unsupported':
        'این نسخهٔ Windows یا عامل Usque از مسیریابی برنامه‌ها پشتیبانی نمی‌کند. همچنان می‌توانید فهرست‌ها را ذخیره و از VPN استفاده کنید.',
    'app_session_policy_check':
        'این دستورهای فقط‌خواندنی را در Windows Terminal اجرا کنید. Usque می‌تواند نتایج را به زبان انگلیسی، چینی ساده‌شده و چینی سنتی بخواند.',
    'app_session_picker': 'انتخاب برنامه (.exe)',
    'app_session_add': 'افزودن برنامه',
    'app_session_title': 'این اتصال',
    'app_session_active': 'برنامه‌های مجاز به اتصال مستقیم · {count}',
    'app_session_interrupted':
        'پروکسی به‌ازای برنامه قطع شد. پیش از تلاش دوباره آن را متوقف کنید.',
    'app_session_unknown': 'وضعیت پروکسی به‌ازای برنامه تأیید نشد.',
    'app_session_connect':
        'برای استفاده از فهرست ذخیره‌شده به تونل VPN وصل شوید.',
    'app_session_requires':
        'از تونل CONNECT-IP با پشتیبانی IPv4 و IPv6 همراه با Kill Switch و DNS تونل استفاده کنید. پروکسی‌های محلی و سیستم، دسترسی به شبکه محلی، پروکسی زنجیره‌ای، مسدودسازی تبلیغات، قواعد دامنه و سایر مسیرهای مستقیم را خاموش کنید.',
    'app_session_save':
        'پیش از استفاده در این اتصال، انتخاب خود را ذخیره کنید.',
    'app_session_empty':
        'برنامه‌ها را به فهرست «مستقیم» اضافه و ذخیره کنید. در این حالت برنامه‌های مشترک هر دو فهرست از تونل استفاده می‌کنند.',
    'app_session_limit':
        'در هر فهرست حداکثر {count} برنامه قرار دهید. اندازه کل مسیرها برای این اتصال نباید بیشتر از ۴۸ کیبی‌بایت باشد.',
    'app_session_paths':
        'برای هر برنامه مسیر متفاوتی با نویسه‌های ASCII و بدون علامت ~ انتخاب کنید. مسیرهایی که فقط در بزرگی و کوچکی حروف تفاوت دارند تکراری محسوب می‌شوند.',
    'app_session_review': 'برنامه‌های انتخاب‌شده برای اتصال مستقیم · {count}',
    'app_session_lifetime':
        'فقط برای اتصال‌های جدید اعمال می‌شود. برنامه‌ها را دوباره باز کنید. با قطع VPN یا تغییر شبکه، پروکسی به‌ازای برنامه متوقف می‌شود.',
    'app_session_stop': 'توقف پروکسی به‌ازای برنامه',
    'app_session_start': 'استفاده برای این اتصال',
    'app_session_confirm': 'اتصال مستقیم مجاز باشد؟',
    'app_session_warning':
        'برنامه‌های «مستقیم» حتی با روشن بودن Kill Switch می‌توانند خارج از VPN متصل شوند. سایت‌ها می‌توانند نشانی IP معمول شما را ببینند. سایر برنامه‌ها در تونل می‌مانند.',
    'app_session_include':
        'اولویت با «از طریق Usque» است. فقط برنامه‌هایی که تنها در فهرست «مستقیم» هستند از تونل عبور نمی‌کنند.',
    'app_session_policies':
        'Usque نتوانست تأیید کند که سیاست‌های مسیریابی Windows برای هر دو پروتکل IPv4 و IPv6 فعال هستند. از مدیر سیستم بخواهید آن‌ها را بررسی کند. Usque این تنظیمات را تغییر نمی‌دهد.',
    'app_session_image':
        'تأیید همه برنامه‌ها ممکن نشد. برنامه‌های نصب‌شده در Program Files را انتخاب کنید. محیط‌های اجرای مشترک و پوشه‌های قابل‌نوشتن برای کاربر پشتیبانی نمی‌شوند.',
    'app_session_stop_failed':
        'توقف تأیید نشد. پیش از تلاش دوباره اتصال VPN را قطع کنید.',
    'app_session_failed':
        'تغییر تأیید نشد. تازه‌سازی کنید و اتصال و فهرست‌ها را بررسی کنید.',
    'desktop_per_app_limit':
        'در هر فهرست تا ۵۱۲ برنامه انتخاب کنید. حجم هر دو فهرست و تنظیمات در مجموع نباید بیش از ۲۵۶ کیبی‌بایت باشد.',
    'desktop_per_app_selection':
        'ذخیرهٔ این انتخاب VPN مسیر فعلی ترافیک را تغییر نمی‌دهد.',
    'desktop_per_app_saved': 'انتخاب ذخیره شد. مسیر ترافیک تغییری نکرد.',
    'desktop_per_app_unconfirmed':
        'تأیید انتخاب ذخیره‌شده ممکن نیست. پیش از ذخیره دوباره بارگیری کنید.',
    'desktop_per_app_invalid':
        'مسیر برنامه‌ها و اندازهٔ هر دو فهرست را بررسی کنید.',
    'vpn_permission_request_failed':
        'اندروید نتوانست درخواست مجوز VPN را باز یا بررسی کند. دوباره تلاش کنید.',
    'vpn_permission_request_busy':
        'یک درخواست مجوز VPN باز است. ابتدا آن را تکمیل کنید و سپس دوباره تلاش کنید.',
    'retry_disconnect': 'تلاش دوباره برای قطع اتصال',
    'disconnect_cleanup_failed':
        'بازیابی تنظیمات شبکه تأیید نشد. دوباره برای قطع اتصال تلاش کنید.',
    'hide_from_recents': "پنهان کردن از برنامه‌های اخیر",
    'hide_from_recents_help':
        "Usque را از فهرست برنامه‌های اخیر پنهان می‌کند. با نماد برنامه دوباره آن را باز کنید.",
    'hide_recents_failed':
        "تنظیم برنامه‌های اخیر تأیید نشد. پیش از اتکا به این قابلیت دوباره تلاش کنید.",
    'hide_recents_loading': "در حال بررسی تنظیم برنامه‌های اخیر…",
    'ks_standby': 'پس از اتصال فعال می‌شود',
    'home_exit_unknown': 'هنوز شناسایی نشده',
    'proxy_device_outputs': 'ترافیک دستگاه',
    'proxy_exit_group': 'خروجی',
    'proxy_listeners_group': 'پروکسی‌های محلی',
    'routing_action_direct': 'مستقیم',
    'routing_action_reject': 'مسدود کردن',
    'routing_action_proxy': 'از طریق Usque',
    'nq_advanced_metrics': 'شاخص‌های پیشرفته',
    'nq_attention_count': '{count} مورد نیاز به توجه دارد',
    'welcome_body':
        'در ادامه مجوزهای سیستم و شرایط Cloudflare را بررسی کنید و سپس حساب WARP خود را راه‌اندازی کنید.',
    'diag_conclusion_issues': '{count} مورد نیاز به رسیدگی دارد',
    'diag_conclusion_clear': 'مشکلی پیدا نشد',
    'nq_attention_hint': 'برای یافتن علت، عیب‌یابی را اجرا کنید.',
  },
  'ar': {
    'app_session_unsupported':
        'لا يدعم هذا الإصدار من Windows أو وكيل Usque التوجيه حسب التطبيق. لا يزال بإمكانك حفظ القوائم واستخدام VPN.',
    'app_session_policy_check':
        'شغّل أوامر القراءة فقط التالية في Windows Terminal. يتعرّف Usque على النتائج بالإنجليزية والصينية المبسطة والصينية التقليدية.',
    'app_session_picker': 'اختيار تطبيق (.exe)',
    'app_session_add': 'إضافة تطبيق',
    'app_session_title': 'هذا الاتصال',
    'app_session_active': 'تطبيقات يُسمح لها بالاتصال المباشر · {count}',
    'app_session_interrupted':
        'انقطع عمل الوكيل لكل تطبيق. أوقفه قبل المحاولة مجددًا.',
    'app_session_unknown': 'تعذر التأكد من حالة الوكيل لكل تطبيق.',
    'app_session_connect': 'اتصل بنفق VPN لاستخدام قائمة محفوظة.',
    'app_session_requires':
        'استخدم نفق CONNECT-IP يدعم IPv4 وIPv6 مع Kill Switch وDNS النفق. أوقف الوكلاء المحليين ووكيل النظام والوصول إلى الشبكة المحلية والوكيل المتسلسل وحظر الإعلانات وقواعد النطاقات والمسارات المباشرة الأخرى.',
    'app_session_save': 'احفظ اختيارك قبل تطبيقه على هذا الاتصال.',
    'app_session_empty':
        'أضف تطبيقات إلى قائمة «مباشر» واحفظها. تبقى التطبيقات الموجودة في القائمتين داخل النفق في هذا الوضع.',
    'app_session_limit':
        'الحد الأقصى لكل قائمة هو {count} من التطبيقات، وحجم المسارات مجتمعة لهذا الاتصال لا يتجاوز 48 KiB.',
    'app_session_paths':
        'استخدم مسارًا مختلفًا لكل تطبيق بأحرف ASCII فقط من دون الرمز ~. تُعدّ المسارات التي تختلف في حالة الأحرف فقط مكررة.',
    'app_session_review': 'التطبيقات المحددة للاتصال المباشر · {count}',
    'app_session_lifetime':
        'ينطبق على الاتصالات الجديدة. أعد فتح التطبيقات. يتوقف الوكيل لكل تطبيق عند قطع اتصال VPN أو تغيير الشبكة.',
    'app_session_stop': 'إيقاف الوكيل لكل تطبيق',
    'app_session_start': 'استخدام لهذا الاتصال',
    'app_session_confirm': 'هل تسمح بالاتصال المباشر؟',
    'app_session_warning':
        'يمكن للتطبيقات في قائمة «مباشر» الاتصال خارج VPN حتى عند تفعيل Kill Switch. يمكن للمواقع رؤية عنوان IP المعتاد. تبقى التطبيقات الأخرى داخل النفق.',
    'app_session_include':
        'الأولوية لقائمة «عبر Usque». لا يتجاوز النفق إلا التطبيقات الموجودة في قائمة «مباشر» وحدها.',
    'app_session_policies':
        'تعذّر على Usque التأكد من تفعيل سياسات التوجيه في Windows لكلّ من IPv4 وIPv6. اطلب من المسؤول التحقق منها. لا يغيّر Usque هذه الإعدادات.',
    'app_session_image':
        'تعذر التحقق من جميع التطبيقات. اختر برامج مثبّتة في Program Files. بيئات التشغيل المشتركة والمجلدات التي يملك المستخدم إذن الكتابة فيها غير مدعومة.',
    'app_session_stop_failed':
        'تعذر تأكيد الإيقاف. اقطع اتصال VPN قبل المحاولة مجددًا.',
    'app_session_failed':
        'تعذر تأكيد التغيير. حدّث البيانات وتحقق من الاتصال والقوائم.',
    'desktop_per_app_limit':
        'اختر ما يصل إلى 512 تطبيقًا في كل قائمة. يجب ألا يتجاوز الحجم الإجمالي للقائمتين والإعدادات 256 KiB.',
    'desktop_per_app_selection':
        'لن يغيّر حفظ اختيار تطبيقات VPN مسار الزيارات الحالي.',
    'desktop_per_app_saved': 'تم حفظ الاختيار. لم يتغير مسار الزيارات.',
    'desktop_per_app_unconfirmed':
        'تعذر تأكيد الاختيار المحفوظ. أعد تحميله قبل الحفظ.',
    'desktop_per_app_invalid': 'تحقق من مسارات التطبيقات وحجم القائمتين.',
    'vpn_permission_request_failed':
        'تعذّر على Android فتح طلب إذن VPN أو التحقق منه. حاول مجددًا.',
    'vpn_permission_request_busy':
        'يوجد طلب إذن VPN مفتوح بالفعل. أكمله قبل المحاولة مجددًا.',
    'retry_disconnect': 'إعادة محاولة قطع الاتصال',
    'disconnect_cleanup_failed':
        'تعذّر تأكيد استعادة إعدادات الشبكة. حاول قطع الاتصال مرة أخرى.',
    'hide_from_recents': "الإخفاء من التطبيقات الأخيرة",
    'hide_from_recents_help':
        "يخفي Usque من قائمة التطبيقات الأخيرة. يمكنك فتحه مجددًا باستخدام أيقونة التطبيق.",
    'hide_recents_failed':
        "تعذّر تأكيد إعداد التطبيقات الأخيرة. أعد المحاولة قبل الاعتماد على هذه الميزة.",
    'hide_recents_loading': "جارٍ التحقق من إعداد التطبيقات الأخيرة…",
    'ks_standby': 'يُفعَّل عند الاتصال',
    'home_exit_unknown': 'لم يُحدَّد بعد',
    'proxy_device_outputs': 'حركة بيانات الجهاز',
    'proxy_exit_group': 'المخرج',
    'proxy_listeners_group': 'الوكلاء المحليون',
    'routing_action_direct': 'مباشر',
    'routing_action_reject': 'حظر',
    'routing_action_proxy': 'عبر Usque',
    'nq_advanced_metrics': 'مقاييس متقدمة',
    'nq_attention_count': '{count} تحتاج إلى انتباه',
    'welcome_body':
        'بعد ذلك، راجع أذونات النظام وشروط Cloudflare، ثم أعدّ حساب WARP.',
    'diag_conclusion_issues': '{count} تحتاج إلى معالجة',
    'diag_conclusion_clear': 'لم يُعثر على مشكلات',
    'nq_attention_hint': 'شغّل التشخيص لمعرفة السبب.',
  },
  'id': {
    'app_session_unsupported':
        'Versi Windows atau Agen Usque ini tidak mendukung perutean per aplikasi. Anda tetap dapat menyimpan daftar dan menggunakan VPN.',
    'app_session_policy_check':
        'Jalankan perintah baca saja berikut di Terminal Windows. Usque mengenali hasil dalam bahasa Inggris, Mandarin Sederhana, dan Mandarin Tradisional.',
    'app_session_picker': 'Pilih aplikasi (.exe)',
    'app_session_add': 'Tambah aplikasi',
    'app_session_title': 'Koneksi ini',
    'app_session_active':
        'Aplikasi yang diizinkan terhubung langsung · {count}',
    'app_session_interrupted':
        'Proksi per aplikasi terputus. Hentikan sebelum mencoba lagi.',
    'app_session_unknown': 'Status proksi per aplikasi tidak dapat dipastikan.',
    'app_session_connect':
        'Hubungkan ke terowongan VPN untuk menggunakan daftar tersimpan.',
    'app_session_requires':
        'Gunakan terowongan CONNECT-IP dengan IPv4 dan IPv6, Kill Switch, serta DNS terowongan. Matikan proksi lokal dan sistem, akses LAN, proksi berantai, pemblokiran iklan, aturan domain, serta rute langsung lain.',
    'app_session_save':
        'Simpan pilihan sebelum menggunakannya untuk koneksi ini.',
    'app_session_empty':
        'Tambahkan aplikasi ke daftar Langsung lalu simpan. Dalam mode ini, aplikasi yang ada di kedua daftar tetap melalui terowongan.',
    'app_session_limit':
        'Gunakan maksimal {count} aplikasi per daftar dengan total jalur berkas hingga 48 KiB untuk koneksi ini.',
    'app_session_paths':
        'Gunakan jalur berbeda untuk setiap aplikasi, hanya dengan karakter ASCII dan tanpa ~. Jalur yang hanya berbeda huruf besar dan kecil dianggap sama.',
    'app_session_review':
        'Aplikasi yang dipilih untuk koneksi langsung · {count}',
    'app_session_lifetime':
        'Berlaku untuk koneksi baru. Buka kembali aplikasi. Proksi per aplikasi berhenti saat VPN terputus atau jaringan berubah.',
    'app_session_stop': 'Hentikan proksi per aplikasi',
    'app_session_start': 'Gunakan untuk koneksi ini',
    'app_session_confirm': 'Izinkan koneksi langsung?',
    'app_session_warning':
        'Aplikasi dalam daftar Langsung dapat terhubung di luar VPN meski Kill Switch aktif. Situs dapat melihat alamat IP biasa Anda. Aplikasi lain tetap melalui terowongan.',
    'app_session_include':
        'Daftar Melalui Usque diutamakan. Hanya aplikasi yang tercantum di daftar Langsung saja yang terhubung di luar terowongan.',
    'app_session_policies':
        'Usque tidak dapat memastikan apakah kebijakan perutean Windows aktif untuk IPv4 dan IPv6. Minta administrator memeriksa keduanya. Usque tidak mengubah pengaturan ini.',
    'app_session_image':
        'Sebagian aplikasi tidak dapat diverifikasi. Pilih program yang terpasang di Program Files. Lingkungan eksekusi bersama dan lokasi yang bisa ditulisi pengguna tidak didukung.',
    'app_session_stop_failed':
        'Penghentian tidak dapat dikonfirmasi. Putuskan VPN sebelum mencoba lagi.',
    'app_session_failed':
        'Perubahan tidak dapat dikonfirmasi. Segarkan dan periksa koneksi serta daftar.',
    'desktop_per_app_limit':
        'Pilih hingga 512 aplikasi per daftar. Ukuran total kedua daftar dan pengaturan tidak boleh lebih dari 256 KiB.',
    'desktop_per_app_selection':
        'Menyimpan pilihan aplikasi VPN tidak mengubah jalur lalu lintas saat ini.',
    'desktop_per_app_saved': 'Pilihan disimpan. Jalur lalu lintas tetap sama.',
    'desktop_per_app_unconfirmed':
        'Pilihan yang disimpan tidak dapat dikonfirmasi. Muat ulang sebelum menyimpan.',
    'desktop_per_app_invalid':
        'Periksa jalur aplikasi dan ukuran kedua daftar.',
    'vpn_permission_request_failed':
        'Android tidak dapat membuka atau memverifikasi permintaan izin VPN. Coba lagi.',
    'vpn_permission_request_busy':
        'Permintaan izin VPN sudah terbuka. Selesaikan permintaan itu sebelum mencoba lagi.',
    'retry_disconnect': 'Coba putuskan lagi',
    'disconnect_cleanup_failed':
        'Pemulihan pengaturan jaringan belum dapat dikonfirmasi. Coba putuskan koneksi lagi.',
    'hide_from_recents': "Sembunyikan dari aplikasi terbaru",
    'hide_from_recents_help':
        "Sembunyikan Usque dari daftar aplikasi terbaru. Buka kembali melalui ikon aplikasi.",
    'hide_recents_failed':
        "Pengaturan aplikasi terbaru tidak dapat dikonfirmasi. Coba lagi sebelum mengandalkan fitur ini.",
    'hide_recents_loading': "Memeriksa pengaturan aplikasi terbaru…",
    'ks_standby': 'Aktif saat terhubung',
    'home_exit_unknown': 'Belum terdeteksi',
    'proxy_device_outputs': 'Lalu lintas perangkat',
    'proxy_exit_group': 'Pintu keluar',
    'proxy_listeners_group': 'Proksi lokal',
    'routing_action_direct': 'Langsung',
    'routing_action_reject': 'Blokir',
    'routing_action_proxy': 'Melalui Usque',
    'nq_advanced_metrics': 'Metrik lanjutan',
    'nq_attention_count': '{count} perlu perhatian',
    'welcome_body':
        'Selanjutnya, tinjau izin sistem dan ketentuan Cloudflare, lalu siapkan akun WARP Anda.',
    'diag_conclusion_issues': '{count} perlu ditangani',
    'diag_conclusion_clear': 'Tidak ada masalah ditemukan',
    'nq_attention_hint': 'Jalankan diagnostik untuk menemukan penyebabnya.',
  },
  'vi': {
    'app_session_unsupported':
        'Phiên bản Windows hoặc Usque Agent này không hỗ trợ định tuyến theo ứng dụng. Bạn vẫn có thể lưu danh sách và sử dụng VPN.',
    'app_session_policy_check':
        'Chạy các lệnh chỉ đọc sau trong Windows Terminal. Usque nhận diện được kết quả bằng tiếng Anh, tiếng Trung giản thể và tiếng Trung phồn thể.',
    'app_session_picker': 'Chọn ứng dụng (.exe)',
    'app_session_add': 'Thêm ứng dụng',
    'app_session_title': 'Kết nối này',
    'app_session_active': 'Ứng dụng được phép kết nối trực tiếp · {count}',
    'app_session_interrupted':
        'Proxy theo ứng dụng đã bị gián đoạn. Hãy dừng trước khi thử lại.',
    'app_session_unknown': 'Không thể xác nhận trạng thái proxy theo ứng dụng.',
    'app_session_connect':
        'Hãy kết nối với đường hầm VPN để dùng danh sách đã lưu.',
    'app_session_requires':
        'Dùng đường hầm CONNECT-IP hỗ trợ cả IPv4 và IPv6 với Kill Switch và DNS của đường hầm. Tắt proxy cục bộ và hệ thống, truy cập LAN, proxy chuỗi, chặn quảng cáo, quy tắc tên miền và các tuyến trực tiếp khác.',
    'app_session_save': 'Lưu lựa chọn trước khi áp dụng cho kết nối này.',
    'app_session_empty':
        'Thêm ứng dụng vào danh sách Trực tiếp rồi lưu. Ở chế độ này, ứng dụng có trong cả hai danh sách vẫn đi qua đường hầm.',
    'app_session_limit':
        'Mỗi danh sách có tối đa {count} ứng dụng và tổng dung lượng đường dẫn cho kết nối này không quá 48 KiB.',
    'app_session_paths':
        'Dùng đường dẫn riêng cho từng ứng dụng, chỉ chứa ký tự ASCII và không có dấu ~. Các đường dẫn chỉ khác nhau về chữ hoa và chữ thường được xem là trùng nhau.',
    'app_session_review': 'Ứng dụng được chọn để kết nối trực tiếp · {count}',
    'app_session_lifetime':
        'Áp dụng cho kết nối mới. Hãy mở lại ứng dụng. Proxy theo ứng dụng sẽ dừng khi ngắt VPN hoặc đổi mạng.',
    'app_session_stop': 'Dừng proxy theo ứng dụng',
    'app_session_start': 'Dùng cho kết nối này',
    'app_session_confirm': 'Cho phép kết nối trực tiếp?',
    'app_session_warning':
        'Ứng dụng trong danh sách Trực tiếp có thể kết nối bên ngoài VPN ngay cả khi Kill Switch đang bật. Trang web có thể thấy địa chỉ IP thường dùng của bạn. Ứng dụng khác vẫn đi qua đường hầm.',
    'app_session_include':
        'Danh sách Qua Usque được ưu tiên. Chỉ ứng dụng nằm riêng trong danh sách Trực tiếp mới đi ngoài đường hầm.',
    'app_session_policies':
        'Usque không thể xác nhận chính sách định tuyến Windows đã được bật cho cả IPv4 và IPv6. Hãy nhờ quản trị viên kiểm tra. Usque không thay đổi các cài đặt này.',
    'app_session_image':
        'Không thể xác minh tất cả ứng dụng. Chọn chương trình đã cài trong Program Files. Không hỗ trợ môi trường chạy dùng chung và vị trí người dùng có thể ghi.',
    'app_session_stop_failed':
        'Không thể xác nhận đã dừng. Hãy ngắt VPN trước khi thử lại.',
    'app_session_failed':
        'Không thể xác nhận thay đổi. Làm mới rồi kiểm tra kết nối và danh sách.',
    'desktop_per_app_limit':
        'Chọn tối đa 512 ứng dụng mỗi danh sách. Tổng dung lượng hai danh sách và cài đặt không được vượt quá 256 KiB.',
    'desktop_per_app_selection':
        'Lưu lựa chọn ứng dụng VPN không làm thay đổi đường đi của lưu lượng hiện tại.',
    'desktop_per_app_saved':
        'Đã lưu lựa chọn. Đường đi của lưu lượng không thay đổi.',
    'desktop_per_app_unconfirmed':
        'Không thể xác nhận lựa chọn đã lưu. Hãy tải lại trước khi lưu.',
    'desktop_per_app_invalid':
        'Kiểm tra đường dẫn ứng dụng và kích thước của cả hai danh sách.',
    'vpn_permission_request_failed':
        'Android không thể mở hoặc xác minh yêu cầu cấp quyền VPN. Hãy thử lại.',
    'vpn_permission_request_busy':
        'Đã có một yêu cầu cấp quyền VPN đang mở. Hãy hoàn tất yêu cầu đó trước khi thử lại.',
    'retry_disconnect': 'Thử ngắt kết nối lại',
    'disconnect_cleanup_failed':
        'Không thể xác nhận cài đặt mạng đã được khôi phục. Hãy thử ngắt kết nối lại.',
    'hide_from_recents': "Ẩn khỏi ứng dụng gần đây",
    'hide_from_recents_help':
        "Ẩn Usque khỏi danh sách ứng dụng gần đây. Mở lại bằng biểu tượng ứng dụng.",
    'hide_recents_failed':
        "Không thể xác nhận cài đặt ứng dụng gần đây. Hãy thử lại trước khi dựa vào tính năng này.",
    'hide_recents_loading': "Đang kiểm tra cài đặt ứng dụng gần đây…",
    'ks_standby': 'Bật khi kết nối',
    'home_exit_unknown': 'Chưa xác định',
    'proxy_device_outputs': 'Lưu lượng thiết bị',
    'proxy_exit_group': 'Lối ra',
    'proxy_listeners_group': 'Proxy cục bộ',
    'routing_action_direct': 'Trực tiếp',
    'routing_action_reject': 'Chặn',
    'routing_action_proxy': 'Qua Usque',
    'nq_advanced_metrics': 'Chỉ số nâng cao',
    'nq_attention_count': '{count} mục cần chú ý',
    'welcome_body':
        'Tiếp theo, xem lại quyền hệ thống và điều khoản của Cloudflare, sau đó thiết lập tài khoản WARP.',
    'diag_conclusion_issues': '{count} mục cần xử lý',
    'diag_conclusion_clear': 'Không phát hiện sự cố',
    'nq_attention_hint': 'Chạy chẩn đoán để tìm nguyên nhân.',
  },
  'tr': {
    'app_session_unsupported':
        'Bu Windows veya Usque Agent sürümü uygulama bazında yönlendirmeyi desteklemiyor. Yine de listeleri kaydedebilir ve VPN kullanabilirsiniz.',
    'app_session_policy_check':
        'Bu salt okunur komutları Windows Terminali’nde çalıştırın. Usque İngilizce, Basitleştirilmiş Çince ve Geleneksel Çince sonuçları okuyabilir.',
    'app_session_picker': 'Uygulama seç (.exe)',
    'app_session_add': 'Uygulama ekle',
    'app_session_title': 'Bu bağlantı',
    'app_session_active': 'Doğrudan bağlantı izni olan uygulamalar · {count}',
    'app_session_interrupted':
        'Uygulama başına proxy kesintiye uğradı. Yeniden denemeden önce durdurun.',
    'app_session_unknown': 'Uygulama başına proxy durumu doğrulanamadı.',
    'app_session_connect':
        'Kayıtlı listeyi kullanmak için bir VPN tüneline bağlanın.',
    'app_session_requires':
        'Kill Switch ve tünel DNS’i ile çift yığınlı CONNECT-IP tüneli kullanın. Yerel proxy’leri, sistem proxy’sini, LAN erişimini, zincir proxy’yi, reklam engellemeyi, alan adı kurallarını ve diğer doğrudan yolları kapatın.',
    'app_session_save': 'Seçiminizi bu bağlantıda kullanmadan önce kaydedin.',
    'app_session_empty':
        'Doğrudan listesine uygulama ekleyip kaydedin. Bu modda her iki listede de olan uygulamalar tüneli kullanır.',
    'app_session_limit':
        'Her listede en fazla {count} uygulama olabilir. Bu bağlantıdaki yolların toplam boyutu 48 KiB’ı geçemez.',
    'app_session_paths':
        'Her uygulama için yalnızca ASCII karakterlerinden oluşan ve ~ içermeyen farklı bir yol kullanın. Yalnızca büyük ve küçük harf farkı olan yollar aynı kabul edilir.',
    'app_session_review':
        'Doğrudan bağlantı için seçilen uygulamalar · {count}',
    'app_session_lifetime':
        'Yeni bağlantılar için geçerlidir. Uygulamaları yeniden açın. VPN bağlantısı kesildiğinde veya ağ değiştiğinde uygulama başına proxy durur.',
    'app_session_stop': 'Uygulama başına proxy’yi durdur',
    'app_session_start': 'Bu bağlantıda kullan',
    'app_session_confirm': 'Doğrudan bağlantılara izin verilsin mi?',
    'app_session_warning':
        'Doğrudan listesindeki uygulamalar Kill Switch açıkken VPN dışında bağlanabilir. Siteler normal IP adresinizi görebilir. Diğer uygulamalar tünelde kalır.',
    'app_session_include':
        'Usque üzerinden listesi önceliklidir. Yalnızca Doğrudan listesinde bulunan uygulamalar tüneli atlar.',
    'app_session_policies':
        'Usque, Windows yönlendirme ilkelerinin hem IPv4 hem de IPv6 için etkin olduğunu doğrulayamadı. Yöneticinizden iki ayarı da kontrol etmesini isteyin. Usque bu ayarları değiştirmez.',
    'app_session_image':
        'Tüm uygulamalar doğrulanamadı. Program Files altındaki programları seçin. Paylaşılan çalışma ortamları ve kullanıcının yazabildiği konumlar desteklenmez.',
    'app_session_stop_failed':
        'Durdurma doğrulanamadı. Yeniden denemeden önce VPN bağlantısını kesin.',
    'app_session_failed':
        'Değişiklik doğrulanamadı. Yenileyip geçerli bağlantıyı ve listeleri kontrol edin.',
    'desktop_per_app_limit':
        'Her liste için en fazla 512 uygulama seçin. İki listenin ve ayarların toplam boyutu 256 KiB’ı aşmamalıdır.',
    'desktop_per_app_selection':
        'Bu VPN seçimini kaydetmek mevcut trafiğin yolunu değiştirmez.',
    'desktop_per_app_saved': 'Seçim kaydedildi. Trafiğin yolu değişmedi.',
    'desktop_per_app_unconfirmed':
        'Kayıtlı seçim doğrulanamadı. Kaydetmeden önce yeniden yükleyin.',
    'desktop_per_app_invalid':
        'Uygulama yollarını ve her iki listenin boyutunu kontrol edin.',
    'vpn_permission_request_failed':
        'Android VPN izin isteğini açamadı veya doğrulayamadı. Yeniden deneyin.',
    'vpn_permission_request_busy':
        'Bir VPN izin isteği zaten açık. Yeniden denemeden önce bu isteği tamamlayın.',
    'retry_disconnect': 'Bağlantıyı kesmeyi yeniden dene',
    'disconnect_cleanup_failed':
        'Ağ ayarlarının geri yüklendiği doğrulanamadı. Bağlantıyı kesmeyi yeniden deneyin.',
    'hide_from_recents': "Son uygulamalardan gizle",
    'hide_from_recents_help':
        "Usque uygulamasını son uygulamalar listesinden gizler. Uygulama simgesinden yeniden açabilirsiniz.",
    'hide_recents_failed':
        "Son uygulamalar ayarı doğrulanamadı. Bu özelliğe güvenmeden önce yeniden deneyin.",
    'hide_recents_loading': "Son uygulamalar ayarı denetleniyor…",
    'ks_standby': 'Bağlanınca etkinleşir',
    'home_exit_unknown': 'Henüz belirlenmedi',
    'proxy_device_outputs': 'Cihaz trafiği',
    'proxy_exit_group': 'Çıkış',
    'proxy_listeners_group': "Yerel proxy'ler",
    'routing_action_direct': 'Doğrudan',
    'routing_action_reject': 'Engelle',
    'routing_action_proxy': 'Usque üzerinden',
    'nq_advanced_metrics': 'Gelişmiş ölçümler',
    'nq_attention_count': '{count} öğe dikkat gerektiriyor',
    'welcome_body':
        'Ardından sistem izinlerini ve Cloudflare koşullarını gözden geçirip WARP hesabınızı kurun.',
    'diag_conclusion_issues': '{count} öğe işlem gerektiriyor',
    'diag_conclusion_clear': 'Sorun bulunamadı',
    'nq_attention_hint': 'Nedeni bulmak için tanılamayı çalıştırın.',
  },
  'th': {
    'app_session_unsupported':
        'Windows หรือ Usque Agent เวอร์ชันนี้ไม่รองรับการกำหนดเส้นทางแยกตามแอป คุณยังบันทึกรายการและใช้ VPN ได้',
    'app_session_policy_check':
        'เรียกใช้คำสั่งแบบอ่านอย่างเดียวต่อไปนี้ใน Windows Terminal โดย Usque อ่านผลลัพธ์ที่เป็นภาษาอังกฤษ ภาษาจีนตัวย่อ และภาษาจีนตัวเต็มได้',
    'app_session_picker': 'เลือกแอป (.exe)',
    'app_session_add': 'เพิ่มแอป',
    'app_session_title': 'การเชื่อมต่อนี้',
    'app_session_active': 'อนุญาตให้เชื่อมต่อโดยตรงแล้ว · {count} แอป',
    'app_session_interrupted':
        'พร็อกซีรายแอปถูกขัดจังหวะ โปรดหยุดใช้งานก่อนลองอีกครั้ง',
    'app_session_unknown': 'ยืนยันสถานะพร็อกซีรายแอปไม่ได้',
    'app_session_connect': 'เชื่อมต่ออุโมงค์ VPN เพื่อใช้รายการที่บันทึกไว้',
    'app_session_requires':
        'ใช้อุโมงค์ CONNECT-IP ที่รองรับทั้ง IPv4 และ IPv6 พร้อม Kill Switch และ DNS ของอุโมงค์ ปิดพร็อกซีในเครื่องและของระบบ การเข้าถึง LAN พร็อกซีแบบลูกโซ่ การบล็อกโฆษณา กฎโดเมน และเส้นทางเชื่อมต่อตรงอื่น ๆ',
    'app_session_save': 'บันทึกสิ่งที่เลือกก่อนใช้กับการเชื่อมต่อนี้',
    'app_session_empty':
        'เพิ่มแอปในรายการเชื่อมต่อตรงแล้วบันทึก ในโหมดนี้แอปที่อยู่ในทั้งสองรายการจะยังใช้อุโมงค์',
    'app_session_limit':
        'การเชื่อมต่อนี้รองรับไม่เกิน {count} แอปต่อรายการ และเส้นทางไฟล์ทั้งหมดรวมกันไม่เกิน 48 KiB',
    'app_session_paths':
        'ใช้พาธที่ต่างกันสำหรับแต่ละแอป โดยใช้เฉพาะอักขระ ASCII และไม่มีเครื่องหมาย ~ พาธที่ต่างกันแค่ตัวพิมพ์เล็กกับตัวพิมพ์ใหญ่จะถือว่าซ้ำกัน',
    'app_session_review': 'แอปที่เลือกให้เชื่อมต่อโดยตรง · {count} แอป',
    'app_session_lifetime':
        'ใช้กับการเชื่อมต่อใหม่ โปรดเปิดแอปอีกครั้ง พร็อกซีรายแอปจะหยุดเมื่อยกเลิกการเชื่อมต่อ VPN หรือเปลี่ยนเครือข่าย',
    'app_session_stop': 'หยุดพร็อกซีรายแอป',
    'app_session_start': 'ใช้กับการเชื่อมต่อนี้',
    'app_session_confirm': 'อนุญาตให้เชื่อมต่อตรงไหม',
    'app_session_warning':
        'แอปในรายการเชื่อมต่อตรงสามารถเชื่อมต่อนอก VPN แม้จะเปิด Kill Switch เว็บไซต์จึงเห็นที่อยู่ IP ปกติของคุณได้ แอปอื่นยังใช้อุโมงค์',
    'app_session_include':
        'รายการผ่าน Usque มีลำดับความสำคัญสูงกว่า เฉพาะแอปที่อยู่ในรายการเชื่อมต่อตรงเพียงรายการเดียวเท่านั้นที่จะข้ามอุโมงค์',
    'app_session_policies':
        'Usque ยืนยันไม่ได้ว่า Windows เปิดใช้นโยบายการกำหนดเส้นทางสำหรับทั้ง IPv4 และ IPv6 แล้ว โปรดขอให้ผู้ดูแลระบบตรวจสอบ Usque จะไม่เปลี่ยนแปลงการตั้งค่าเหล่านี้',
    'app_session_image':
        'ยืนยันแอปบางรายการไม่ได้ เลือกโปรแกรมที่ติดตั้งใน Program Files ไม่รองรับรันไทม์ที่ใช้ร่วมกันหรือตำแหน่งที่ผู้ใช้เขียนไฟล์ได้',
    'app_session_stop_failed':
        'ยืนยันการหยุดไม่ได้ โปรดยกเลิกการเชื่อมต่อ VPN ก่อนลองอีกครั้ง',
    'app_session_failed':
        'ยืนยันการเปลี่ยนแปลงไม่ได้ โปรดรีเฟรชและตรวจสอบการเชื่อมต่อกับรายการ',
    'desktop_per_app_limit':
        'เลือกได้สูงสุด 512 แอปต่อรายการ ขนาดของทั้งสองรายการและการตั้งค่ารวมกันต้องไม่เกิน 256 KiB',
    'desktop_per_app_selection':
        'การบันทึกแอป VPN ที่เลือกจะไม่เปลี่ยนเส้นทางการรับส่งข้อมูลปัจจุบัน',
    'desktop_per_app_saved':
        'บันทึกการเลือกแล้ว เส้นทางการรับส่งข้อมูลไม่เปลี่ยนแปลง',
    'desktop_per_app_unconfirmed':
        'ยืนยันการเลือกที่บันทึกไว้ไม่ได้ โปรดโหลดใหม่ก่อนบันทึก',
    'desktop_per_app_invalid': 'ตรวจสอบเส้นทางแอปและขนาดของทั้งสองรายการ',
    'vpn_permission_request_failed':
        'Android เปิดหรือตรวจสอบคำขอสิทธิ์ VPN ไม่ได้ โปรดลองอีกครั้ง',
    'vpn_permission_request_busy':
        'มีคำขอสิทธิ์ VPN เปิดอยู่ โปรดดำเนินการให้เสร็จก่อนลองอีกครั้ง',
    'retry_disconnect': 'ลองตัดการเชื่อมต่ออีกครั้ง',
    'disconnect_cleanup_failed':
        'ยืนยันไม่ได้ว่าคืนค่าการตั้งค่าเครือข่ายแล้ว โปรดลองตัดการเชื่อมต่ออีกครั้ง',
    'hide_from_recents': "ซ่อนจากแอปล่าสุด",
    'hide_from_recents_help':
        "ซ่อน Usque จากรายการแอปล่าสุด เปิดอีกครั้งได้จากไอคอนแอป",
    'hide_recents_failed':
        "ยืนยันการตั้งค่าแอปล่าสุดไม่ได้ โปรดลองอีกครั้งก่อนใช้คุณสมบัตินี้",
    'hide_recents_loading': "กำลังตรวจสอบการตั้งค่าแอปล่าสุด…",
    'ks_standby': 'ทำงานเมื่อเชื่อมต่อ',
    'home_exit_unknown': 'ยังไม่ทราบ',
    'proxy_device_outputs': 'ทราฟฟิกของอุปกรณ์',
    'proxy_exit_group': 'ทางออก',
    'proxy_listeners_group': 'พร็อกซีในเครื่อง',
    'routing_action_direct': 'เชื่อมต่อตรง',
    'routing_action_reject': 'บล็อก',
    'routing_action_proxy': 'ผ่าน Usque',
    'nq_advanced_metrics': 'ตัวชี้วัดขั้นสูง',
    'nq_attention_count': 'ต้องตรวจสอบ {count} รายการ',
    'welcome_body':
        'ถัดไป ตรวจสอบสิทธิ์ของระบบและข้อกำหนดของ Cloudflare จากนั้นตั้งค่าบัญชี WARP',
    'diag_conclusion_issues': 'ต้องแก้ไข {count} รายการ',
    'diag_conclusion_clear': 'ไม่พบปัญหา',
    'nq_attention_hint': 'เรียกใช้การวินิจฉัยเพื่อหาสาเหตุ',
  },
};
