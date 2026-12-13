/// Status wording, routing actions and grouping labels shared by Home, Proxy,
/// Bypass, Network quality and onboarding.
const kUxRefinementCatalogs = <String, Map<String, String>>{
  'en': {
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
    'desktop_per_app_limit': '每份列表最多 512 个应用，两份列表和设置合计不能超过 256 KiB。',
    'desktop_per_app_selection': '保存 VPN 应用选择不会改变当前流量的走向。',
    'desktop_per_app_saved': '已保存应用选择，当前流量走向未改变。',
    'desktop_per_app_unconfirmed': '无法确认已保存的选择。请先重新读取再保存。',
    'desktop_per_app_invalid': '请检查应用路径和两份列表的大小。',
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
