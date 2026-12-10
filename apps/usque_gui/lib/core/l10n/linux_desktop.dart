const kLinuxDesktopCatalogs = <String, Map<String, String>>{
  'en': {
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
