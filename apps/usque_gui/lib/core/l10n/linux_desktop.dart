const kLinuxDesktopCatalogs = <String, Map<String, String>>{
  'en': {
    'linux_ostree_hint':
        'Use rpm-ostree to deploy the verified Usque RPM, then reboot. AppImage service installation is unavailable on this system.',
    'linux_service_runtime_missing':
        'The service runtime directory is missing. Check whether the background service has started.',
    'linux_service_socket_missing':
        'The service socket is missing. Check the background service status.',
    'linux_service_not_listening':
        'The background service is not accepting connections.',
    'linux_service_handshake':
        'The background service handshake failed. Restart Usque and check that the service version matches.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "Linux network setup failed. Export diagnostics for the failed stage.",
    'linux_platform_failed':
        "Linux network setup failed. Export diagnostics for the failed stage.",
    'linux_service_dependencies':
        "Install systemd, nftables and libsecret-1 using your system package manager, then retry. Your login session also needs a Secret Service keyring.",
    'linux_service_title': 'Background service',
    'linux_service_installed':
        'Installed. Restart Usque after installing or repairing the service.',
    'linux_service_install_hint':
        'Verify the AppImage signature before approving administrator access. Installing the service enables VPN support but does not connect a VPN.',
    'linux_service_reinstall':
        'Install or reinstall the matching Usque package to restore the background service.',
    'linux_service_install': 'Install service',
    'linux_service_repair': 'Repair service',
    'linux_keyring_unavailable':
        'Install or unlock a system keyring that supports Secret Service, then retry. Credentials are never saved in plain text.',
    'linux_output_unavailable':
        'This option is unavailable in the installed version of Usque for Linux.',
    'linux_proxy_unavailable':
        'System proxy supports GNOME, KDE, Cinnamon, and DDE desktop sessions. Use the local proxy address on this desktop.',
    'linux_proxy_failed':
        'Could not apply or restore Linux system proxy settings. Unlock your keyring and desktop session, then retry.',
    'linux_tray_unavailable':
        'A desktop tray host is unavailable. Closing the window exits Usque.',
    'linux_user_session_required':
        'Start Usque as your regular user from your desktop session. Running it as root or with sudo is not supported.',
  },
  'zh_CN': {
    'linux_ostree_hint':
        '请用 rpm-ostree 部署已验证的 Usque RPM，然后重启系统。此系统无法通过 AppImage 安装服务。',
    'linux_service_runtime_missing': '未找到服务运行目录，请检查后台服务是否已启动。',
    'linux_service_socket_missing': '未找到服务套接字，请检查后台服务状态。',
    'linux_service_not_listening': '后台服务未在监听连接，请检查服务状态。',
    'linux_service_handshake': '后台服务握手失败，请重新启动 Usque 并检查服务版本是否匹配。',
    'diag_fail_LINUX_PLATFORM_FAILED': "Linux 网络初始化失败，请导出诊断查看失败阶段。",
    'linux_platform_failed': "Linux 网络初始化失败，请导出诊断查看失败阶段。",
    'linux_service_dependencies':
        "请使用系统软件包管理器安装 systemd、nftables 和 libsecret-1，然后重试。登录会话还需要支持 Secret Service 的钥匙串。",
    'linux_service_title': '后台服务',
    'linux_service_installed': '已安装。安装或修复服务后，请重新启动 Usque。',
    'linux_service_install_hint':
        '授予管理员权限前，请验证 AppImage 签名。安装服务可提供 VPN 支持，但不会连接 VPN。',
    'linux_service_reinstall': '请安装或重新安装匹配版本的 Usque 软件包以恢复后台服务。',
    'linux_service_install': '安装服务',
    'linux_service_repair': '修复服务',
    'linux_keyring_unavailable':
        '请安装或解锁支持 Secret Service 的系统钥匙串，然后重试。凭据不会以明文保存。',
    'linux_output_unavailable': '当前安装的 Linux 版 Usque 不支持此选项。',
    'linux_proxy_unavailable':
        '系统代理仅支持 GNOME、KDE、Cinnamon 和 DDE 桌面会话。当前桌面请使用本地代理地址。',
    'linux_proxy_failed': '无法应用或恢复 Linux 系统代理设置。请解锁钥匙串和桌面会话后重试。',
    'linux_tray_unavailable': '桌面托盘服务不可用。关闭窗口将退出 Usque。',
    'linux_user_session_required':
        '请在桌面会话中以普通用户身份启动 Usque。不支持以 root 或 sudo 运行。',
  },
  'zh_TW': {
    'linux_ostree_hint':
        '請用 rpm-ostree 部署已驗證的 Usque RPM，然後重新啟動系統。此系統無法透過 AppImage 安裝服務。',
    'linux_service_runtime_missing': '找不到服務執行目錄，請檢查背景服務是否已啟動。',
    'linux_service_socket_missing': '找不到服務通訊端，請檢查背景服務狀態。',
    'linux_service_not_listening': '背景服務未接受連線，請檢查服務狀態。',
    'linux_service_handshake': '背景服務交握失敗，請重新啟動 Usque 並確認服務版本相符。',
    'diag_fail_LINUX_PLATFORM_FAILED': "Linux 網路初始化失敗，請匯出診斷套件以查看失敗階段。",
    'linux_platform_failed': "Linux 網路初始化失敗，請匯出診斷套件以查看失敗階段。",
    'linux_service_dependencies':
        "請使用系統套件管理員安裝 systemd、nftables 和 libsecret-1，然後重試。登入工作階段還需要支援 Secret Service 的鑰匙圈。",
    'linux_service_title': '背景服務',
    'linux_service_installed': '已安裝。安裝或修復服務後，請重新啟動 Usque。',
    'linux_service_install_hint':
        '授予管理員權限前，請驗證 AppImage 簽章。安裝服務可提供 VPN 支援，但不會連線 VPN。',
    'linux_service_reinstall': '請安裝或重新安裝相符版本的 Usque 套件以還原背景服務。',
    'linux_service_install': '安裝服務',
    'linux_service_repair': '修復服務',
    'linux_keyring_unavailable':
        '請安裝或解鎖支援 Secret Service 的系統鑰匙圈，然後重試。憑證不會以明文儲存。',
    'linux_output_unavailable': '目前安裝的 Linux 版 Usque 不支援此選項。',
    'linux_proxy_unavailable':
        '系統代理僅支援 GNOME、KDE、Cinnamon 與 DDE 桌面工作階段。目前桌面請使用本機代理位址。',
    'linux_proxy_failed': '無法套用或還原 Linux 系統代理設定。請解鎖鑰匙圈與桌面工作階段後重試。',
    'linux_tray_unavailable': '桌面系統匣服務無法使用。關閉視窗將結束 Usque。',
    'linux_user_session_required':
        '請在桌面工作階段中以一般使用者身分啟動 Usque。不支援以 root 或 sudo 執行。',
  },
  'zh_HK': {
    'linux_ostree_hint':
        '請用 rpm-ostree 部署已驗證的 Usque RPM，然後重新啟動系統。此系統無法透過 AppImage 安裝服務。',
    'linux_service_runtime_missing': '找不到服務運行目錄，請檢查背景服務是否已啟動。',
    'linux_service_socket_missing': '找不到服務通訊端，請檢查背景服務狀態。',
    'linux_service_not_listening': '背景服務未接受連線，請檢查服務狀態。',
    'linux_service_handshake': '背景服務握手失敗，請重新啟動 Usque 並確認服務版本相符。',
    'diag_fail_LINUX_PLATFORM_FAILED': "Linux 網絡初始化失敗，請匯出診斷套件以查看失敗階段。",
    'linux_platform_failed': "Linux 網絡初始化失敗，請匯出診斷套件以查看失敗階段。",
    'linux_service_dependencies':
        "請使用系統套件管理員安裝 systemd、nftables 和 libsecret-1，然後重試。登入工作階段還需要支援 Secret Service 的鑰匙圈。",
    'linux_service_title': '背景服務',
    'linux_service_installed': '已安裝。安裝或修復服務後，請重新啟動 Usque。',
    'linux_service_install_hint':
        '授予管理員權限前，請驗證 AppImage 簽署。安裝服務可提供 VPN 支援，但不會連線 VPN。',
    'linux_service_reinstall': '請安裝或重新安裝相符版本的 Usque 套件以還原背景服務。',
    'linux_service_install': '安裝服務',
    'linux_service_repair': '修復服務',
    'linux_keyring_unavailable':
        '請安裝或解鎖支援 Secret Service 的系統鑰匙圈，然後重試。憑證不會以明文儲存。',
    'linux_output_unavailable': '目前安裝的 Linux 版 Usque 不支援此選項。',
    'linux_proxy_unavailable':
        '系統代理僅支援 GNOME、KDE、Cinnamon 與 DDE 桌面工作階段。目前桌面請使用本機代理位址。',
    'linux_proxy_failed': '無法套用或還原 Linux 系統代理設定。請解鎖鑰匙圈與桌面工作階段後重試。',
    'linux_tray_unavailable': '桌面系統匣服務無法使用。關閉視窗將結束 Usque。',
    'linux_user_session_required':
        '請在桌面工作階段中以一般使用者身分啟動 Usque。不支援以 root 或 sudo 執行。',
  },
  'ja': {
    'linux_ostree_hint':
        '検証済みの Usque RPM を rpm-ostree で適用し、再起動してください。この環境では AppImage からサービスをインストールできません。',
    'linux_service_runtime_missing':
        '実行時ディレクトリがありません。バックグラウンドサービスの起動を確認してください。',
    'linux_service_socket_missing': 'ソケットがありません。バックグラウンドサービスの状態を確認してください。',
    'linux_service_not_listening': 'バックグラウンドサービスが接続を受け付けていません。',
    'linux_service_handshake':
        'サービスとのハンドシェイクに失敗しました。Usque を再起動し、バージョンの一致を確認してください。',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "Linux のネットワーク設定に失敗しました。診断をエクスポートして失敗した段階を確認してください。",
    'linux_platform_failed':
        "Linux のネットワーク設定に失敗しました。診断をエクスポートして失敗した段階を確認してください。",
    'linux_service_dependencies':
        "システムのパッケージマネージャーで systemd、nftables、libsecret-1 をインストールして再試行してください。ログインセッションには Secret Service 対応のキーリングも必要です。",
    'linux_service_title': 'バックグラウンドサービス',
    'linux_service_installed': 'インストール済み。サービスのインストールや修復後は Usque を再起動してください。',
    'linux_service_install_hint':
        '管理者権限を許可する前に AppImage の署名を検証してください。サービスのインストールで VPN が利用可能になりますが、VPN には接続しません。',
    'linux_service_reinstall':
        '対応する Usque パッケージをインストールまたは再インストールして、サービスを復元してください。',
    'linux_service_install': 'サービスをインストール',
    'linux_service_repair': 'サービスを修復',
    'linux_keyring_unavailable':
        'Secret Service 対応のシステムキーリングをインストールするか、ロックを解除して再試行してください。認証情報は平文では保存されません。',
    'linux_output_unavailable': 'インストールされている Linux 版 Usque では、このオプションは利用できません。',
    'linux_proxy_unavailable':
        'システムプロキシは GNOME、KDE、Cinnamon、DDE のデスクトップセッションで利用できます。このデスクトップではローカルプロキシのアドレスを使用してください。',
    'linux_proxy_failed':
        'Linux のシステムプロキシ設定を適用または復元できませんでした。キーリングとデスクトップセッションのロックを解除して再試行してください。',
    'linux_tray_unavailable': 'デスクトップのトレイが利用できません。ウィンドウを閉じると Usque が終了します。',
    'linux_user_session_required':
        'デスクトップセッションから通常のユーザーとして Usque を起動してください。root または sudo での実行はサポートされていません。',
  },
  'ko': {
    'linux_ostree_hint':
        'rpm-ostree로 검증된 Usque RPM을 배포한 후 재부팅하세요. 이 시스템에서는 AppImage로 서비스를 설치할 수 없습니다.',
    'linux_service_runtime_missing': '런타임 디렉터리가 없습니다. 백그라운드 서비스가 시작되었는지 확인하세요.',
    'linux_service_socket_missing': '서비스 소켓이 없습니다. 백그라운드 서비스 상태를 확인하세요.',
    'linux_service_not_listening': '백그라운드 서비스가 연결을 받지 않습니다.',
    'linux_service_handshake':
        '서비스 핸드셰이크에 실패했습니다. Usque를 다시 시작하고 서비스 버전이 일치하는지 확인하세요.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "Linux 네트워크 설정에 실패했습니다. 진단을 내보내 실패한 단계를 확인하세요.",
    'linux_platform_failed': "Linux 네트워크 설정에 실패했습니다. 진단을 내보내 실패한 단계를 확인하세요.",
    'linux_service_dependencies':
        "시스템 패키지 관리자로 systemd, nftables, libsecret-1을 설치한 후 다시 시도하세요. 로그인 세션에는 Secret Service 키링도 필요합니다.",
    'linux_service_title': '백그라운드 서비스',
    'linux_service_installed': '설치됨. 서비스를 설치하거나 복구한 후 Usque를 다시 시작하세요.',
    'linux_service_install_hint':
        '관리자 권한을 허용하기 전에 AppImage 서명을 확인하세요. 서비스 설치는 VPN 지원을 활성화하지만 VPN에 연결하지는 않습니다.',
    'linux_service_reinstall': '일치하는 Usque 패키지를 설치하거나 다시 설치하여 서비스를 복원하세요.',
    'linux_service_install': '서비스 설치',
    'linux_service_repair': '서비스 복구',
    'linux_keyring_unavailable':
        'Secret Service를 지원하는 시스템 키링을 설치하거나 잠금 해제한 후 다시 시도하세요. 자격 증명은 일반 텍스트로 저장되지 않습니다.',
    'linux_output_unavailable': '설치된 Linux용 Usque 버전에서는 이 옵션을 사용할 수 없습니다.',
    'linux_proxy_unavailable':
        '시스템 프록시는 GNOME, KDE, Cinnamon, DDE 데스크톱 세션에서 지원됩니다. 이 데스크톱에서는 로컬 프록시 주소를 사용하세요.',
    'linux_proxy_failed':
        'Linux 시스템 프록시 설정을 적용하거나 복원할 수 없습니다. 키링과 데스크톱 세션의 잠금을 해제한 후 다시 시도하세요.',
    'linux_tray_unavailable': '데스크톱 트레이를 사용할 수 없습니다. 창을 닫으면 Usque가 종료됩니다.',
    'linux_user_session_required':
        '데스크톱 세션에서 일반 사용자로 Usque를 시작하세요. root 또는 sudo로 실행하는 것은 지원되지 않습니다.',
  },
  'es': {
    'linux_ostree_hint':
        'Usa rpm-ostree para desplegar el RPM verificado de Usque y reinicia el sistema. Aquí no se puede instalar el servicio desde AppImage.',
    'linux_service_runtime_missing':
        'Falta el directorio de ejecución. Comprueba si se inició el servicio en segundo plano.',
    'linux_service_socket_missing':
        'Falta el socket del servicio. Comprueba su estado.',
    'linux_service_not_listening':
        'El servicio en segundo plano no acepta conexiones.',
    'linux_service_handshake':
        'Falló la negociación con el servicio. Reinicia Usque y comprueba que las versiones coincidan.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "Falló la configuración de red de Linux. Exporta el diagnóstico para ver la etapa del fallo.",
    'linux_platform_failed':
        "Falló la configuración de red de Linux. Exporta el diagnóstico para ver la etapa del fallo.",
    'linux_service_dependencies':
        "Instala systemd, nftables y libsecret-1 con el gestor de paquetes del sistema y vuelve a intentarlo. Tu sesión también necesita un llavero Secret Service.",
    'linux_service_title': 'Servicio en segundo plano',
    'linux_service_installed':
        'Instalado. Reinicia Usque después de instalar o reparar el servicio.',
    'linux_service_install_hint':
        'Verifica la firma de AppImage antes de conceder acceso de administrador. Instalar el servicio habilita VPN, pero no lo conecta.',
    'linux_service_reinstall':
        'Instala o reinstala el paquete de Usque correspondiente para restaurar el servicio.',
    'linux_service_install': 'Instalar servicio',
    'linux_service_repair': 'Reparar servicio',
    'linux_keyring_unavailable':
        'Instala o desbloquea un llavero del sistema compatible con Secret Service y vuelve a intentarlo. Las credenciales nunca se guardan en texto sin cifrar.',
    'linux_output_unavailable':
        'Esta opción no está disponible en la versión de Usque para Linux instalada.',
    'linux_proxy_unavailable':
        'El proxy del sistema es compatible con sesiones de escritorio GNOME, KDE, Cinnamon y DDE. Usa la dirección del proxy local en este escritorio.',
    'linux_proxy_failed':
        'No se pudo aplicar ni restaurar la configuración del proxy del sistema en Linux. Desbloquea el llavero y la sesión de escritorio, y vuelve a intentarlo.',
    'linux_tray_unavailable':
        'La bandeja del sistema no está disponible. Cerrar la ventana sale de Usque.',
    'linux_user_session_required':
        'Inicia Usque con tu usuario habitual desde la sesión de escritorio. No se admite ejecutarlo como root ni con sudo.',
  },
  'pt': {
    'linux_ostree_hint':
        'Implante o RPM verificado do Usque com rpm-ostree e reinicie o sistema. A instalação do serviço pelo AppImage não está disponível aqui.',
    'linux_service_runtime_missing':
        'Falta o diretório de execução. Confira se o serviço em segundo plano foi iniciado.',
    'linux_service_socket_missing':
        'O socket do serviço está ausente. Confira o estado do serviço.',
    'linux_service_not_listening':
        'O serviço em segundo plano não aceita conexões.',
    'linux_service_handshake':
        'Falha na negociação com o serviço. Reinicie o Usque e verifique se as versões coincidem.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "A configuração de rede do Linux falhou. Exporte o diagnóstico para ver a etapa da falha.",
    'linux_platform_failed':
        "A configuração de rede do Linux falhou. Exporte o diagnóstico para ver a etapa da falha.",
    'linux_service_dependencies':
        "Instale systemd, nftables e libsecret-1 com o gerenciador de pacotes do sistema e tente novamente. Sua sessão também precisa de um chaveiro Secret Service.",
    'linux_service_title': 'Serviço em segundo plano',
    'linux_service_installed':
        'Instalado. Reinicie o Usque após instalar ou reparar o serviço.',
    'linux_service_install_hint':
        'Verifique a assinatura do AppImage antes de autorizar acesso de administrador. Instalar o serviço habilita VPN, mas não conecta a VPN.',
    'linux_service_reinstall':
        'Instale ou reinstale o pacote Usque correspondente para restaurar o serviço.',
    'linux_service_install': 'Instalar serviço',
    'linux_service_repair': 'Reparar serviço',
    'linux_keyring_unavailable':
        'Instale ou desbloqueie um chaveiro do sistema compatível com Secret Service e tente novamente. As credenciais nunca são salvas em texto simples.',
    'linux_output_unavailable':
        'Esta opção não está disponível na versão do Usque para Linux instalada.',
    'linux_proxy_unavailable':
        'O proxy do sistema é compatível com sessões de área de trabalho GNOME, KDE, Cinnamon e DDE. Use o endereço do proxy local nesta área de trabalho.',
    'linux_proxy_failed':
        'Não foi possível aplicar ou restaurar as configurações de proxy do sistema no Linux. Desbloqueie o chaveiro e a sessão da área de trabalho e tente novamente.',
    'linux_tray_unavailable':
        'A bandeja do sistema não está disponível. Fechar a janela encerra o Usque.',
    'linux_user_session_required':
        'Inicie o Usque com seu usuário comum a partir da sessão da área de trabalho. Não há suporte para executá-lo como root ou com sudo.',
  },
  'fr': {
    'linux_ostree_hint':
        'Déployez le RPM Usque vérifié avec rpm-ostree et redémarrez le système. AppImage ne peut pas installer le service sur ce système.',
    'linux_service_runtime_missing':
        'Le répertoire d’exécution est absent. Vérifiez que le service en arrière-plan a démarré.',
    'linux_service_socket_missing':
        'Le socket du service est absent. Vérifiez l’état du service.',
    'linux_service_not_listening':
        'Le service en arrière-plan n’accepte pas les connexions.',
    'linux_service_handshake':
        'Échec de la négociation avec le service. Relancez Usque et vérifiez que les versions correspondent.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "La configuration réseau de Linux a échoué. Exportez une archive de diagnostic pour identifier la phase en échec.",
    'linux_platform_failed':
        "La configuration réseau de Linux a échoué. Exportez une archive de diagnostic pour identifier la phase en échec.",
    'linux_service_dependencies':
        "Installez systemd, nftables et libsecret-1 avec le gestionnaire de paquets du système, puis réessayez. Votre session nécessite aussi un trousseau Secret Service.",
    'linux_service_title': 'Service en arrière-plan',
    'linux_service_installed':
        'Installé. Redémarrez Usque après installation ou réparation du service.',
    'linux_service_install_hint':
        'Vérifiez la signature AppImage avant de donner les droits administrateur. Le service permet le VPN sans établir de connexion.',
    'linux_service_reinstall':
        'Installez ou réinstallez le paquet Usque correspondant pour restaurer le service.',
    'linux_service_install': 'Installer le service',
    'linux_service_repair': 'Réparer le service',
    'linux_keyring_unavailable':
        'Installez ou déverrouillez un trousseau système compatible avec Secret Service, puis réessayez. Les identifiants ne sont jamais enregistrés en clair.',
    'linux_output_unavailable':
        'Cette option est indisponible dans la version d’Usque installée pour Linux.',
    'linux_proxy_unavailable':
        'Le proxy système est pris en charge dans les sessions GNOME, KDE, Cinnamon et DDE. Utilisez l’adresse du proxy local sur ce bureau.',
    'linux_proxy_failed':
        'Impossible d’appliquer ou de restaurer les paramètres du proxy système Linux. Déverrouillez votre trousseau et votre session de bureau, puis réessayez.',
    'linux_tray_unavailable':
        'La zone de notification est indisponible. Fermer la fenêtre quitte Usque.',
    'linux_user_session_required':
        'Lancez Usque avec votre utilisateur habituel depuis votre session de bureau. L’exécution en tant que root ou avec sudo n’est pas prise en charge.',
  },
  'nl': {
    'linux_ostree_hint':
        'Installeer de geverifieerde Usque-RPM met rpm-ostree en herstart het systeem. De service kan hier niet via AppImage worden geïnstalleerd.',
    'linux_service_runtime_missing':
        'De runtime-map ontbreekt. Controleer of de achtergrondservice is gestart.',
    'linux_service_socket_missing':
        'De servicesocket ontbreekt. Controleer de status van de achtergrondservice.',
    'linux_service_not_listening':
        'De achtergrondservice accepteert geen verbindingen.',
    'linux_service_handshake':
        'De handshake met de service is mislukt. Herstart Usque en controleer of de versies overeenkomen.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "De Linux-netwerkinstelling is mislukt. Exporteer de diagnose om de mislukte stap te bekijken.",
    'linux_platform_failed':
        "De Linux-netwerkinstelling is mislukt. Exporteer de diagnose om de mislukte stap te bekijken.",
    'linux_service_dependencies':
        "Installeer systemd, nftables en libsecret-1 via de pakketbeheerder en probeer opnieuw. Je sessie heeft ook een Secret Service-sleutelbos nodig.",
    'linux_service_title': 'Achtergrondservice',
    'linux_service_installed':
        'Geïnstalleerd. Herstart Usque na installatie of reparatie van de service.',
    'linux_service_install_hint':
        'Controleer de AppImage-handtekening voordat je beheerderstoegang toestaat. De service maakt VPN mogelijk zonder verbinding te maken.',
    'linux_service_reinstall':
        'Installeer het bijbehorende Usque-pakket opnieuw om de service te herstellen.',
    'linux_service_install': 'Service installeren',
    'linux_service_repair': 'Service repareren',
    'linux_keyring_unavailable':
        'Installeer of ontgrendel een systeemsleutelbos met ondersteuning voor Secret Service en probeer het opnieuw. Inloggegevens worden nooit als platte tekst opgeslagen.',
    'linux_output_unavailable':
        'Deze optie is niet beschikbaar in de geïnstalleerde versie van Usque voor Linux.',
    'linux_proxy_unavailable':
        'Systeemproxy wordt ondersteund in GNOME-, KDE-, Cinnamon- en DDE-bureaubladsessies. Gebruik op dit bureaublad het lokale proxyadres.',
    'linux_proxy_failed':
        'Kon de Linux-systeemproxy-instellingen niet toepassen of herstellen. Ontgrendel je sleutelbos en bureaubladsessie en probeer het opnieuw.',
    'linux_tray_unavailable':
        'Het systeemvak is niet beschikbaar. Het sluiten van het venster beëindigt Usque.',
    'linux_user_session_required':
        'Start Usque als je gewone gebruiker vanuit je bureaubladsessie. Uitvoeren als root of met sudo wordt niet ondersteund.',
  },
  'tr': {
    'linux_ostree_hint':
        'Doğrulanmış Usque RPM paketini rpm-ostree ile dağıtıp sistemi yeniden başlatın. Bu sistemde AppImage ile hizmet kurulamaz.',
    'linux_service_runtime_missing':
        'Çalışma dizini bulunamadı. Arka plan hizmetinin başlatıldığını doğrulayın.',
    'linux_service_socket_missing':
        'Hizmet soketi bulunamadı. Arka plan hizmetinin durumunu kontrol edin.',
    'linux_service_not_listening': 'Arka plan hizmeti bağlantı kabul etmiyor.',
    'linux_service_handshake':
        'Hizmetle el sıkışma başarısız oldu. Usque’yi yeniden başlatın ve sürümlerin eşleştiğini doğrulayın.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "Linux ağ kurulumu başarısız oldu. Başarısız aşamayı görmek için tanılama paketini dışa aktarın.",
    'linux_platform_failed':
        "Linux ağ kurulumu başarısız oldu. Başarısız aşamayı görmek için tanılama paketini dışa aktarın.",
    'linux_service_dependencies':
        "Sistem paket yöneticisiyle systemd, nftables ve libsecret-1 yükleyip yeniden deneyin. Oturumunuz ayrıca Secret Service anahtarlığı gerektirir.",
    'linux_service_title': 'Arka plan hizmeti',
    'linux_service_installed':
        'Kurulu. Hizmeti kurduktan veya onardıktan sonra Usque uygulamasını yeniden başlatın.',
    'linux_service_install_hint':
        'Yönetici erişimine izin vermeden önce AppImage imzasını doğrulayın. Hizmet kurulumu VPN desteğini etkinleştirir ancak VPN bağlantısı başlatmaz.',
    'linux_service_reinstall':
        'Hizmeti geri yüklemek için eşleşen Usque paketini kurun veya yeniden kurun.',
    'linux_service_install': 'Hizmeti kur',
    'linux_service_repair': 'Hizmeti onar',
    'linux_keyring_unavailable':
        'Secret Service destekleyen bir sistem anahtarlığı kurun veya kilidini açın, ardından yeniden deneyin. Kimlik bilgileri asla düz metin olarak kaydedilmez.',
    'linux_output_unavailable':
        'Bu seçenek, Linux için kurulu Usque sürümünde kullanılamıyor.',
    'linux_proxy_unavailable':
        'Sistem proxy’si GNOME, KDE, Cinnamon ve DDE masaüstü oturumlarını destekler. Bu masaüstünde yerel proxy adresini kullanın.',
    'linux_proxy_failed':
        'Linux sistem proxy ayarları uygulanamadı veya geri yüklenemedi. Anahtarlığınızın ve masaüstü oturumunuzun kilidini açıp yeniden deneyin.',
    'linux_tray_unavailable':
        'Sistem tepsisi kullanılamıyor. Pencereyi kapatmak Usque uygulamasından çıkar.',
    'linux_user_session_required':
        "Usque'yu masaüstü oturumunuzdan normal kullanıcınızla başlatın. root olarak veya sudo ile çalıştırma desteklenmez.",
  },
  'ru': {
    'linux_ostree_hint':
        'Установите проверенный RPM Usque через rpm-ostree и перезагрузите систему. Здесь нельзя установить службу из AppImage.',
    'linux_service_runtime_missing':
        'Нет рабочего каталога службы. Проверьте, запущена ли фоновая служба.',
    'linux_service_socket_missing':
        'Сокет службы отсутствует. Проверьте состояние фоновой службы.',
    'linux_service_not_listening': 'Фоновая служба не принимает подключения.',
    'linux_service_handshake':
        'Сбой согласования со службой. Перезапустите Usque и проверьте совпадение версий.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "Не удалось настроить сеть Linux. Экспортируйте диагностику, чтобы узнать этап сбоя.",
    'linux_platform_failed':
        "Не удалось настроить сеть Linux. Экспортируйте диагностику, чтобы узнать этап сбоя.",
    'linux_service_dependencies':
        "Установите systemd, nftables и libsecret-1 через системный менеджер пакетов и повторите попытку. Для сеанса также нужно хранилище ключей Secret Service.",
    'linux_service_title': 'Фоновая служба',
    'linux_service_installed':
        'Установлена. После установки или восстановления службы перезапустите Usque.',
    'linux_service_install_hint':
        'Проверьте подпись AppImage перед предоставлением прав администратора. Установка службы добавляет поддержку VPN, но не подключает VPN.',
    'linux_service_reinstall':
        'Установите или переустановите соответствующий пакет Usque для восстановления службы.',
    'linux_service_install': 'Установить службу',
    'linux_service_repair': 'Восстановить службу',
    'linux_keyring_unavailable':
        'Установите или разблокируйте системное хранилище ключей с поддержкой Secret Service и повторите попытку. Учётные данные не сохраняются открытым текстом.',
    'linux_output_unavailable':
        'Этот параметр недоступен в установленной версии Usque для Linux.',
    'linux_proxy_unavailable':
        'Системный прокси поддерживается в сеансах рабочего стола GNOME, KDE, Cinnamon и DDE. В этом окружении используйте локальный адрес прокси.',
    'linux_proxy_failed':
        'Не удалось применить или восстановить настройки системного прокси Linux. Разблокируйте хранилище ключей и сеанс рабочего стола, затем повторите попытку.',
    'linux_tray_unavailable':
        'Системный трей недоступен. Закрытие окна завершит Usque.',
    'linux_user_session_required':
        'Запустите Usque от имени обычного пользователя в сеансе рабочего стола. Запуск от root или через sudo не поддерживается.',
  },
  'fa': {
    'linux_ostree_hint':
        'بستهٔ RPM تأییدشدهٔ Usque را با rpm-ostree نصب و سیستم را راه‌اندازی مجدد کنید. نصب سرویس از AppImage در این سیستم ممکن نیست.',
    'linux_service_runtime_missing':
        'پوشهٔ زمان اجرا پیدا نشد. بررسی کنید که سرویس پس‌زمینه شروع شده باشد.',
    'linux_service_socket_missing':
        'سوکت سرویس پیدا نشد. وضعیت سرویس پس‌زمینه را بررسی کنید.',
    'linux_service_not_listening': 'سرویس پس‌زمینه اتصال نمی‌پذیرد.',
    'linux_service_handshake':
        'مذاکره با سرویس ناموفق بود. Usque را دوباره اجرا و تطابق نسخه‌ها را بررسی کنید.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "راه‌اندازی شبکه Linux ناموفق بود. برای دیدن مرحله خطا، اطلاعات عیب‌یابی را صادر کنید.",
    'linux_platform_failed':
        "راه‌اندازی شبکه Linux ناموفق بود. برای دیدن مرحله خطا، اطلاعات عیب‌یابی را صادر کنید.",
    'linux_service_dependencies':
        "systemd، nftables و libsecret-1 را با مدیر بستهٔ سیستم نصب کنید و دوباره تلاش کنید. نشست ورود شما به دسته‌کلید Secret Service نیز نیاز دارد.",
    'linux_service_title': 'سرویس پس‌زمینه',
    'linux_service_installed':
        'نصب شده است. پس از نصب یا ترمیم سرویس، Usque را دوباره اجرا کنید.',
    'linux_service_install_hint':
        'پیش از تأیید دسترسی مدیر، امضای AppImage را بررسی کنید. نصب سرویس پشتیبانی VPN را فعال می‌کند ولی به VPN متصل نمی‌شود.',
    'linux_service_reinstall':
        'برای بازیابی سرویس، بستهٔ هم‌نسخهٔ Usque را نصب یا دوباره نصب کنید.',
    'linux_service_install': 'نصب سرویس',
    'linux_service_repair': 'ترمیم سرویس',
    'linux_keyring_unavailable':
        'یک دسته‌کلید سیستمی با پشتیبانی از Secret Service نصب یا باز کنید و دوباره تلاش کنید. اطلاعات ورود به‌صورت متن ساده ذخیره نمی‌شوند.',
    'linux_output_unavailable':
        'این گزینه در نسخهٔ نصب‌شدهٔ Usque برای Linux در دسترس نیست.',
    'linux_proxy_unavailable':
        'پروکسی سیستم از نشست‌های دسکتاپ GNOME،‏ KDE،‏ Cinnamon و DDE پشتیبانی می‌کند. در این دسکتاپ از نشانی پروکسی محلی استفاده کنید.',
    'linux_proxy_failed':
        'اعمال یا بازیابی تنظیمات پروکسی سیستم Linux ممکن نشد. دسته‌کلید و نشست دسکتاپ را باز کنید و دوباره تلاش کنید.',
    'linux_tray_unavailable':
        'سینی سیستم در دسترس نیست. بستن پنجره، Usque را می‌بندد.',
    'linux_user_session_required':
        'Usque را با کاربر عادی خود از نشست دسکتاپ اجرا کنید. اجرای آن به‌عنوان root یا با sudo پشتیبانی نمی‌شود.',
  },
  'ar': {
    'linux_ostree_hint':
        'انشر حزمة Usque RPM الموثّقة باستخدام rpm-ostree ثم أعد تشغيل النظام. لا يمكن تثبيت الخدمة من AppImage على هذا النظام.',
    'linux_service_runtime_missing':
        'دليل التشغيل مفقود. تحقّق من بدء خدمة الخلفية.',
    'linux_service_socket_missing':
        'مقبس الخدمة مفقود. تحقّق من حالة خدمة الخلفية.',
    'linux_service_not_listening': 'خدمة الخلفية لا تقبل الاتصالات.',
    'linux_service_handshake':
        'تعذّرت المصافحة مع الخدمة. أعد تشغيل Usque وتحقّق من تطابق الإصدارين.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "فشل إعداد شبكة Linux. صدّر بيانات التشخيص لمعرفة المرحلة التي فشلت.",
    'linux_platform_failed':
        "فشل إعداد شبكة Linux. صدّر بيانات التشخيص لمعرفة المرحلة التي فشلت.",
    'linux_service_dependencies':
        "ثبّت systemd وnftables وlibsecret-1 باستخدام مدير حزم النظام، ثم أعد المحاولة. تحتاج جلسة تسجيل الدخول أيضًا إلى مخزن مفاتيح يدعم Secret Service.",
    'linux_service_title': 'خدمة الخلفية',
    'linux_service_installed':
        'مثبّتة. أعد تشغيل Usque بعد تثبيت الخدمة أو إصلاحها.',
    'linux_service_install_hint':
        'تحقق من توقيع AppImage قبل منح صلاحيات المسؤول. يتيح تثبيت الخدمة دعم VPN لكنه لا يتصل به.',
    'linux_service_reinstall':
        'ثبّت حزمة Usque المطابقة أو أعد تثبيتها لاستعادة الخدمة.',
    'linux_service_install': 'تثبيت الخدمة',
    'linux_service_repair': 'إصلاح الخدمة',
    'linux_keyring_unavailable':
        'ثبّت مخزن مفاتيح للنظام يدعم Secret Service أو افتح قفله، ثم أعد المحاولة. لا تُحفظ بيانات الاعتماد كنص عادي.',
    'linux_output_unavailable':
        'هذا الخيار غير متاح في إصدار Usque المثبّت لنظام Linux.',
    'linux_proxy_unavailable':
        'يدعم وكيل النظام جلسات سطح المكتب GNOME وKDE وCinnamon وDDE. استخدم عنوان الوكيل المحلي في هذا السطح.',
    'linux_proxy_failed':
        'تعذّر تطبيق إعدادات وكيل النظام في Linux أو استعادتها. افتح قفل مخزن المفاتيح وجلسة سطح المكتب، ثم أعد المحاولة.',
    'linux_tray_unavailable':
        'علبة النظام غير متاحة. إغلاق النافذة ينهي Usque.',
    'linux_user_session_required':
        'شغّل Usque باستخدام حسابك العادي من جلسة سطح المكتب. التشغيل بصلاحيات root أو باستخدام sudo غير مدعوم.',
  },
  'de': {
    'linux_ostree_hint':
        'Stellen Sie das geprüfte Usque-RPM mit rpm-ostree bereit und starten Sie das System neu. Der Dienst kann hier nicht per AppImage installiert werden.',
    'linux_service_runtime_missing':
        'Das Laufzeitverzeichnis fehlt. Prüfen Sie, ob der Hintergrunddienst gestartet wurde.',
    'linux_service_socket_missing':
        'Der Dienst-Socket fehlt. Prüfen Sie den Status des Hintergrunddienstes.',
    'linux_service_not_listening':
        'Der Hintergrunddienst nimmt keine Verbindungen an.',
    'linux_service_handshake':
        'Der Handshake mit dem Dienst ist fehlgeschlagen. Starten Sie Usque neu und prüfen Sie, ob die Versionen übereinstimmen.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "Die Linux-Netzwerkeinrichtung ist fehlgeschlagen. Exportiere ein Diagnosepaket, um den fehlgeschlagenen Schritt zu sehen.",
    'linux_platform_failed':
        "Die Linux-Netzwerkeinrichtung ist fehlgeschlagen. Exportiere ein Diagnosepaket, um den fehlgeschlagenen Schritt zu sehen.",
    'linux_service_dependencies':
        "Installiere systemd, nftables und libsecret-1 mit der Paketverwaltung und versuche es erneut. Deine Sitzung benötigt außerdem einen Secret-Service-Schlüsselbund.",
    'linux_service_title': 'Hintergrunddienst',
    'linux_service_installed':
        'Installiert. Starte Usque nach der Installation oder Reparatur des Dienstes neu.',
    'linux_service_install_hint':
        'Prüfe die AppImage-Signatur, bevor du Administratorrechte erlaubst. Die Dienstinstallation ermöglicht VPN, stellt aber keine Verbindung her.',
    'linux_service_reinstall':
        'Installiere das passende Usque-Paket erneut, um den Dienst wiederherzustellen.',
    'linux_service_install': 'Dienst installieren',
    'linux_service_repair': 'Dienst reparieren',
    'linux_keyring_unavailable':
        'Installiere oder entsperre einen Systemschlüsselbund mit Secret-Service-Unterstützung und versuche es erneut. Zugangsdaten werden niemals im Klartext gespeichert.',
    'linux_output_unavailable':
        'Diese Option ist in der installierten Version von Usque für Linux nicht verfügbar.',
    'linux_proxy_unavailable':
        'Der Systemproxy unterstützt GNOME-, KDE-, Cinnamon- und DDE-Desktop-Sitzungen. Verwende auf diesem Desktop stattdessen die lokale Proxy-Adresse.',
    'linux_proxy_failed':
        'Linux-Systemproxy-Einstellungen konnten nicht angewendet oder wiederhergestellt werden. Entsperre Schlüsselbund und Desktop-Sitzung und versuche es erneut.',
    'linux_tray_unavailable':
        'Die Systemleiste ist nicht verfügbar. Das Schließen des Fensters beendet Usque.',
    'linux_user_session_required':
        'Starte Usque als dein normaler Benutzer aus deiner Desktop-Sitzung. Die Ausführung als root oder mit sudo wird nicht unterstützt.',
  },
  'id': {
    'linux_ostree_hint':
        'Terapkan RPM Usque terverifikasi dengan rpm-ostree lalu mulai ulang sistem. Layanan tidak dapat dipasang melalui AppImage di sistem ini.',
    'linux_service_runtime_missing':
        'Direktori runtime tidak ditemukan. Periksa apakah layanan latar belakang sudah dimulai.',
    'linux_service_socket_missing':
        'Soket layanan tidak ditemukan. Periksa status layanan latar belakang.',
    'linux_service_not_listening':
        'Layanan latar belakang tidak menerima koneksi.',
    'linux_service_handshake':
        'Negosiasi dengan layanan gagal. Mulai ulang Usque dan pastikan versinya cocok.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "Penyiapan jaringan Linux gagal. Ekspor diagnostik untuk melihat tahap yang gagal.",
    'linux_platform_failed':
        "Penyiapan jaringan Linux gagal. Ekspor diagnostik untuk melihat tahap yang gagal.",
    'linux_service_dependencies':
        "Instal systemd, nftables, dan libsecret-1 melalui pengelola paket sistem, lalu coba lagi. Sesi login juga memerlukan keyring Secret Service.",
    'linux_service_title': 'Layanan latar belakang',
    'linux_service_installed':
        'Terpasang. Mulai ulang Usque setelah memasang atau memperbaiki layanan.',
    'linux_service_install_hint':
        'Verifikasi tanda tangan AppImage sebelum menyetujui akses administrator. Pemasangan layanan mengaktifkan dukungan VPN tanpa menghubungkan VPN.',
    'linux_service_reinstall':
        'Pasang atau pasang ulang paket Usque yang sesuai untuk memulihkan layanan.',
    'linux_service_install': 'Pasang layanan',
    'linux_service_repair': 'Perbaiki layanan',
    'linux_keyring_unavailable':
        'Pasang atau buka kunci keyring sistem yang mendukung Secret Service, lalu coba lagi. Kredensial tidak pernah disimpan sebagai teks biasa.',
    'linux_output_unavailable':
        'Opsi ini tidak tersedia di versi Usque untuk Linux yang terpasang.',
    'linux_proxy_unavailable':
        'Proksi sistem mendukung sesi desktop GNOME, KDE, Cinnamon, dan DDE. Gunakan alamat proksi lokal di desktop ini.',
    'linux_proxy_failed':
        'Tidak dapat menerapkan atau memulihkan pengaturan proksi sistem Linux. Buka kunci keyring dan sesi desktop, lalu coba lagi.',
    'linux_tray_unavailable':
        'Baki sistem tidak tersedia. Menutup jendela akan keluar dari Usque.',
    'linux_user_session_required':
        'Jalankan Usque sebagai pengguna biasa dari sesi desktop Anda. Menjalankannya sebagai root atau dengan sudo tidak didukung.',
  },
  'it': {
    'linux_ostree_hint':
        'Distribuisci il pacchetto RPM verificato di Usque con rpm-ostree e riavvia il sistema. Su questo sistema non puoi installare il servizio da AppImage.',
    'linux_service_runtime_missing':
        'Manca la directory di esecuzione. Controlla che il servizio in background sia avviato.',
    'linux_service_socket_missing':
        'Manca il socket del servizio. Controlla lo stato del servizio in background.',
    'linux_service_not_listening':
        'Il servizio in background non accetta connessioni.',
    'linux_service_handshake':
        'Negoziazione con il servizio non riuscita. Riavvia Usque e verifica che le versioni coincidano.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "Configurazione di rete Linux non riuscita. Esporta un pacchetto diagnostico per individuare la fase non riuscita.",
    'linux_platform_failed':
        "Configurazione di rete Linux non riuscita. Esporta un pacchetto diagnostico per individuare la fase non riuscita.",
    'linux_service_dependencies':
        "Installa systemd, nftables e libsecret-1 con il gestore pacchetti di sistema, poi riprova. La sessione richiede anche un portachiavi Secret Service.",
    'linux_service_title': 'Servizio in background',
    'linux_service_installed':
        'Installato. Riavvia Usque dopo aver installato o riparato il servizio.',
    'linux_service_install_hint':
        'Verifica la firma AppImage prima di autorizzare i privilegi amministrativi. Il servizio abilita il supporto VPN senza connettersi.',
    'linux_service_reinstall':
        'Installa o reinstalla il pacchetto Usque corrispondente per ripristinare il servizio.',
    'linux_service_install': 'Installa servizio',
    'linux_service_repair': 'Ripara servizio',
    'linux_keyring_unavailable':
        'Installa o sblocca un portachiavi di sistema compatibile con Secret Service, poi riprova. Le credenziali non vengono mai salvate in chiaro.',
    'linux_output_unavailable':
        'Questa opzione non è disponibile nella versione di Usque installata per Linux.',
    'linux_proxy_unavailable':
        'Il proxy di sistema supporta le sessioni desktop GNOME, KDE, Cinnamon e DDE. Usa l’indirizzo del proxy locale su questo desktop.',
    'linux_proxy_failed':
        'Impossibile applicare o ripristinare le impostazioni del proxy di sistema Linux. Sblocca il portachiavi e la sessione desktop, poi riprova.',
    'linux_tray_unavailable':
        'Il vassoio di sistema non è disponibile. Chiudere la finestra termina Usque.',
    'linux_user_session_required':
        "Avvia Usque con il tuo utente abituale dalla sessione desktop. L'esecuzione come root o con sudo non è supportata.",
  },
  'pl': {
    'linux_ostree_hint':
        'Wdróż zweryfikowany pakiet RPM Usque za pomocą rpm-ostree i uruchom system ponownie. W tym systemie nie można zainstalować usługi z AppImage.',
    'linux_service_runtime_missing':
        'Brak katalogu wykonawczego. Sprawdź, czy usługa w tle została uruchomiona.',
    'linux_service_socket_missing':
        'Brak gniazda usługi. Sprawdź stan usługi w tle.',
    'linux_service_not_listening': 'Usługa w tle nie przyjmuje połączeń.',
    'linux_service_handshake':
        'Nie udało się uzgodnić połączenia z usługą. Uruchom ponownie Usque i sprawdź zgodność wersji.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "Konfiguracja sieci Linux nie powiodła się. Wyeksportuj pakiet diagnostyczny, aby sprawdzić etap błędu.",
    'linux_platform_failed':
        "Konfiguracja sieci Linux nie powiodła się. Wyeksportuj pakiet diagnostyczny, aby sprawdzić etap błędu.",
    'linux_service_dependencies':
        "Zainstaluj systemd, nftables i libsecret-1 za pomocą systemowego menedżera pakietów i spróbuj ponownie. Sesja wymaga też magazynu kluczy Secret Service.",
    'linux_service_title': 'Usługa w tle',
    'linux_service_installed':
        'Zainstalowana. Uruchom ponownie Usque po instalacji lub naprawie usługi.',
    'linux_service_install_hint':
        'Sprawdź podpis AppImage przed przyznaniem praw administratora. Instalacja usługi umożliwia VPN, ale nie nawiązuje połączenia.',
    'linux_service_reinstall':
        'Zainstaluj lub ponownie zainstaluj odpowiedni pakiet Usque, aby przywrócić usługę.',
    'linux_service_install': 'Zainstaluj usługę',
    'linux_service_repair': 'Napraw usługę',
    'linux_keyring_unavailable':
        'Zainstaluj lub odblokuj systemowy magazyn kluczy obsługujący Secret Service i spróbuj ponownie. Dane uwierzytelniające nigdy nie są zapisywane jawnym tekstem.',
    'linux_output_unavailable':
        'Ta opcja jest niedostępna w zainstalowanej wersji Usque dla systemu Linux.',
    'linux_proxy_unavailable':
        'Serwer proxy systemu obsługuje sesje pulpitu GNOME, KDE, Cinnamon i DDE. Na tym pulpicie użyj lokalnego adresu proxy.',
    'linux_proxy_failed':
        'Nie udało się zastosować ani przywrócić ustawień systemowego serwera proxy w systemie Linux. Odblokuj magazyn kluczy i sesję pulpitu, a następnie spróbuj ponownie.',
    'linux_tray_unavailable':
        'Zasobnik systemowy jest niedostępny. Zamknięcie okna zakończy Usque.',
    'linux_user_session_required':
        'Uruchom Usque jako zwykły użytkownik z sesji pulpitu. Uruchamianie jako root lub przez sudo nie jest obsługiwane.',
  },
  'th': {
    'linux_ostree_hint':
        'ใช้ rpm-ostree ติดตั้ง RPM ของ Usque ที่ตรวจสอบแล้ว จากนั้นรีบูตระบบ ระบบนี้ติดตั้งบริการผ่าน AppImage ไม่ได้',
    'linux_service_runtime_missing':
        'ไม่พบไดเรกทอรีรันไทม์ โปรดตรวจสอบว่าบริการเบื้องหลังเริ่มทำงานแล้วหรือไม่',
    'linux_service_socket_missing':
        'ไม่พบซ็อกเก็ตของบริการ โปรดตรวจสอบสถานะบริการเบื้องหลัง',
    'linux_service_not_listening': 'บริการเบื้องหลังไม่รับการเชื่อมต่อ',
    'linux_service_handshake':
        'การจับมือกับบริการล้มเหลว โปรดเริ่ม Usque ใหม่และตรวจสอบว่าเวอร์ชันตรงกัน',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "ตั้งค่าเครือข่าย Linux ไม่สำเร็จ ส่งออกชุดข้อมูลวินิจฉัยเพื่อดูขั้นตอนที่ล้มเหลว",
    'linux_platform_failed':
        "ตั้งค่าเครือข่าย Linux ไม่สำเร็จ ส่งออกชุดข้อมูลวินิจฉัยเพื่อดูขั้นตอนที่ล้มเหลว",
    'linux_service_dependencies':
        "ติดตั้ง systemd, nftables และ libsecret-1 ผ่านตัวจัดการแพ็กเกจของระบบ แล้วลองอีกครั้ง เซสชันเข้าสู่ระบบต้องมีพวงกุญแจที่รองรับ Secret Service ด้วย",
    'linux_service_title': 'บริการเบื้องหลัง',
    'linux_service_installed':
        'ติดตั้งแล้ว เริ่ม Usque ใหม่หลังจากติดตั้งหรือซ่อมแซมบริการ',
    'linux_service_install_hint':
        'ตรวจสอบลายเซ็น AppImage ก่อนอนุญาตสิทธิ์ผู้ดูแลระบบ การติดตั้งบริการเปิดใช้การรองรับ VPN แต่ไม่เชื่อมต่อ VPN',
    'linux_service_reinstall':
        'ติดตั้งหรือติดตั้งแพ็กเกจ Usque รุ่นที่ตรงกันอีกครั้งเพื่อกู้คืนบริการ',
    'linux_service_install': 'ติดตั้งบริการ',
    'linux_service_repair': 'ซ่อมแซมบริการ',
    'linux_keyring_unavailable':
        'ติดตั้งหรือปลดล็อกพวงกุญแจระบบที่รองรับ Secret Service แล้วลองอีกครั้ง ข้อมูลรับรองจะไม่ถูกบันทึกเป็นข้อความธรรมดา',
    'linux_output_unavailable':
        'ตัวเลือกนี้ไม่พร้อมใช้งานใน Usque สำหรับ Linux เวอร์ชันที่ติดตั้ง',
    'linux_proxy_unavailable':
        'พร็อกซีระบบรองรับเซสชันเดสก์ท็อป GNOME, KDE, Cinnamon และ DDE โปรดใช้ที่อยู่พร็อกซีภายในเครื่องบนเดสก์ท็อปนี้',
    'linux_proxy_failed':
        'ไม่สามารถใช้หรือกู้คืนการตั้งค่าพร็อกซีระบบของ Linux ได้ โปรดปลดล็อกพวงกุญแจและเซสชันเดสก์ท็อปแล้วลองอีกครั้ง',
    'linux_tray_unavailable':
        'ถาดระบบไม่พร้อมใช้งาน การปิดหน้าต่างจะออกจาก Usque',
    'linux_user_session_required':
        'เปิด Usque ด้วยผู้ใช้ปกติจากเซสชันเดสก์ท็อปของคุณ ไม่รองรับการเรียกใช้ในฐานะ root หรือผ่าน sudo',
  },
  'uk': {
    'linux_ostree_hint':
        'Розгорніть перевірений RPM Usque через rpm-ostree й перезавантажте систему. У цій системі неможливо встановити службу з AppImage.',
    'linux_service_runtime_missing':
        'Немає робочого каталогу служби. Перевірте, чи запущена фонова служба.',
    'linux_service_socket_missing':
        'Сокет служби відсутній. Перевірте стан фонової служби.',
    'linux_service_not_listening': 'Фонова служба не приймає з’єднань.',
    'linux_service_handshake':
        'Не вдалося узгодити з’єднання зі службою. Перезапустіть Usque й перевірте відповідність версій.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "Не вдалося налаштувати мережу Linux. Експортуйте діагностику, щоб визначити етап збою.",
    'linux_platform_failed':
        "Не вдалося налаштувати мережу Linux. Експортуйте діагностику, щоб визначити етап збою.",
    'linux_service_dependencies':
        "Установіть systemd, nftables і libsecret-1 через системний менеджер пакунків і повторіть спробу. Сеанс також потребує сховища ключів Secret Service.",
    'linux_service_title': 'Фонова служба',
    'linux_service_installed':
        'Установлено. Перезапустіть Usque після встановлення або відновлення служби.',
    'linux_service_install_hint':
        'Перевірте підпис AppImage перед наданням прав адміністратора. Установлення служби додає підтримку VPN, але не підключає VPN.',
    'linux_service_reinstall':
        'Установіть або перевстановіть відповідний пакет Usque для відновлення служби.',
    'linux_service_install': 'Установити службу',
    'linux_service_repair': 'Відновити службу',
    'linux_keyring_unavailable':
        'Установіть або розблокуйте системне сховище ключів із підтримкою Secret Service і повторіть спробу. Облікові дані ніколи не зберігаються відкритим текстом.',
    'linux_output_unavailable':
        'Цей параметр недоступний у встановленій версії Usque для Linux.',
    'linux_proxy_unavailable':
        'Системний проксі підтримується в сеансах робочого столу GNOME, KDE, Cinnamon та DDE. У цьому середовищі використовуйте локальну адресу проксі.',
    'linux_proxy_failed':
        'Не вдалося застосувати або відновити налаштування системного проксі Linux. Розблокуйте сховище ключів і сеанс робочого столу, а потім повторіть спробу.',
    'linux_tray_unavailable':
        'Системний трей недоступний. Закриття вікна завершить Usque.',
    'linux_user_session_required':
        'Запустіть Usque від імені звичайного користувача в сеансі робочого столу. Запуск від root або через sudo не підтримується.',
  },
  'vi': {
    'linux_ostree_hint':
        'Triển khai RPM Usque đã xác minh bằng rpm-ostree rồi khởi động lại hệ thống. Không thể cài dịch vụ từ AppImage trên hệ thống này.',
    'linux_service_runtime_missing':
        'Thiếu thư mục thời gian chạy. Hãy kiểm tra xem dịch vụ nền đã khởi động chưa.',
    'linux_service_socket_missing':
        'Thiếu socket của dịch vụ. Hãy kiểm tra trạng thái dịch vụ nền.',
    'linux_service_not_listening': 'Dịch vụ nền không nhận kết nối.',
    'linux_service_handshake':
        'Bắt tay với dịch vụ thất bại. Hãy khởi động lại Usque và kiểm tra xem các phiên bản có khớp không.',
    'diag_fail_LINUX_PLATFORM_FAILED':
        "Thiết lập mạng Linux thất bại. Xuất chẩn đoán để xem bước gặp lỗi.",
    'linux_platform_failed':
        "Thiết lập mạng Linux thất bại. Xuất chẩn đoán để xem bước gặp lỗi.",
    'linux_service_dependencies':
        "Cài systemd, nftables và libsecret-1 bằng trình quản lý gói hệ thống rồi thử lại. Phiên đăng nhập cũng cần kho khóa hỗ trợ Secret Service.",
    'linux_service_title': 'Dịch vụ nền',
    'linux_service_installed':
        'Đã cài đặt. Khởi động lại Usque sau khi cài đặt hoặc sửa dịch vụ.',
    'linux_service_install_hint':
        'Xác minh chữ ký AppImage trước khi cấp quyền quản trị. Cài dịch vụ cho phép hỗ trợ VPN nhưng không kết nối VPN.',
    'linux_service_reinstall':
        'Cài đặt hoặc cài lại gói Usque phù hợp để khôi phục dịch vụ.',
    'linux_service_install': 'Cài dịch vụ',
    'linux_service_repair': 'Sửa dịch vụ',
    'linux_keyring_unavailable':
        'Cài đặt hoặc mở khóa kho khóa hệ thống hỗ trợ Secret Service, rồi thử lại. Thông tin đăng nhập không bao giờ được lưu dưới dạng văn bản thuần.',
    'linux_output_unavailable':
        'Tùy chọn này không khả dụng trong phiên bản Usque cho Linux đã cài đặt.',
    'linux_proxy_unavailable':
        'Proxy hệ thống hỗ trợ các phiên màn hình nền GNOME, KDE, Cinnamon và DDE. Hãy dùng địa chỉ proxy cục bộ trên màn hình nền này.',
    'linux_proxy_failed':
        'Không thể áp dụng hoặc khôi phục cài đặt proxy hệ thống Linux. Hãy mở khóa kho khóa và phiên màn hình nền rồi thử lại.',
    'linux_tray_unavailable':
        'Khay hệ thống không khả dụng. Đóng cửa sổ sẽ thoát Usque.',
    'linux_user_session_required':
        'Hãy khởi động Usque bằng người dùng thông thường từ phiên màn hình nền. Không hỗ trợ chạy bằng root hoặc sudo.',
  },
};
