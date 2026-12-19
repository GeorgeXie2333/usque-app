// Region copy uses the same locale identifiers as the country picker.
const kExitRegionCatalogs = <String, Map<String, String>>{
  'en': {
    'region_title': "WARP exit region",
    'region_intro':
        "A temporary server helps establish WARP in the selected region. Usque then disconnects it and checks the WARP exit.",
    'region_strict':
        "If the region cannot be verified, the connection stops. Existing routing rules still apply.",
    'region_transport':
        "Temporarily use one HTTP/3 CONNECT-IP connection. Your saved settings stay intact.",
    'region_dns': "Resolve through WARP",
    'region_choose': "Choose a country or region",
    'region_helper': "Temporary server",
    'region_manual': "Choose server",
    'region_automatic':
        "Try up to 5 verified public VPN Gate servers via MASQUE within 120 seconds.",
    'region_direct': "Connect directly to this server",
    'region_direct_warning':
        "The server can see your network address. Leave this off to connect through MASQUE.",
    'region_socks':
        "SOCKS5 requires UDP. Use localhost for a local proxy. SOCKS5 passwords are sent without encryption.",
    'region_changed': "Settings changed. Reopen this page and try again.",
    'region_disable':
        "Turn off the WARP region requirement to use the chain proxy?",
    'region_no_nodes':
        "No recently verified servers are available in this region.",
    'region_failed': "Could not connect through the selected server.",
    'region_unverified':
        "The requested WARP region could not be verified. The connection stopped.",
  },
  'zh_CN': {
    'region_title': "WARP 出口地区",
    'region_intro': "先借助临时节点在目标地区建立 WARP 连接，再断开节点并核验 WARP 出口。",
    'region_strict': "无法确认目标地区时停止连接。现有分流规则继续生效。",
    'region_transport': "地区模式临时使用一条 HTTP/3 CONNECT-IP 连接，保留原设置。",
    'region_dns': "通过 WARP 解析",
    'region_choose': "选择国家或地区",
    'region_helper': "辅助节点",
    'region_manual': "手动指定",
    'region_automatic': "通过 MASQUE 连接验证通过的公开 VPN Gate 节点。每轮最多尝试 5 个，最长 120 秒。",
    'region_direct': "直连此节点",
    'region_direct_warning': "直连时节点能看到本机网络地址。关闭此项可通过 MASQUE 连接。",
    'region_socks': "SOCKS5 需要支持 UDP。本机代理可填写 localhost。SOCKS5 密码以明文发送。",
    'region_changed': "设置已变化，请重新打开此页再试。",
    'region_disable': "关闭 WARP 地区限制并切换到链式代理？",
    'region_no_nodes': "该地区暂无近期验证通过的节点。",
    'region_failed': "无法通过指定的辅助节点连接。",
    'region_unverified': "未能确认 WARP 出口位于目标地区，已停止连接。",
  },
  'zh_TW': {
    'region_title': "WARP 出口地區",
    'region_intro': "先透過暫時的節點在目標地區建立 WARP 連線，再中斷節點並驗證 WARP 出口。",
    'region_strict': "無法確認目標地區時停止連線。現有分流規則繼續生效。",
    'region_transport': "地區模式暫時使用一條 HTTP/3 CONNECT-IP 連線，保留原設定。",
    'region_dns': "透過 WARP 解析",
    'region_choose': "選擇國家或地區",
    'region_helper': "輔助節點",
    'region_manual': "手動指定",
    'region_automatic': "透過 MASQUE 連線至驗證通過的公開 VPN Gate 節點。每輪最多嘗試 5 個，最長 120 秒。",
    'region_direct': "直接連線至此節點",
    'region_direct_warning': "直接連線時，節點能看到您的網路位址。關閉此選項可透過 MASQUE 連線。",
    'region_socks': "SOCKS5 需支援 UDP。本機代理可填寫 localhost。SOCKS5 密碼以明文傳送。",
    'region_changed': "設定已變更，請重新開啟此頁再試。",
    'region_disable': "關閉 WARP 地區限制並切換到鏈式代理？",
    'region_no_nodes': "此地區目前沒有近期驗證通過的節點。",
    'region_failed': "無法透過指定的輔助節點連線。",
    'region_unverified': "未能確認 WARP 出口位於目標地區，已停止連線。",
  },
  'zh_HK': {
    'region_title': "WARP 出口地區",
    'region_intro': "先經臨時節點在目標地區建立 WARP 連線，再中斷節點並核實 WARP 出口。",
    'region_strict': "未能確認目標地區時會停止連線。現有分流規則繼續生效。",
    'region_transport': "地區模式暫時使用一條 HTTP/3 CONNECT-IP 連線，保留原有設定。",
    'region_dns': "經 WARP 解析",
    'region_choose': "選擇國家或地區",
    'region_helper': "輔助節點",
    'region_manual': "手動指定",
    'region_automatic': "經 MASQUE 連接已驗證的公開 VPN Gate 節點。每輪最多嘗試 5 個，最長 120 秒。",
    'region_direct': "直接連接此節點",
    'region_direct_warning': "直接連線時節點可看到你的網絡位址。關閉此選項可經 MASQUE 連線。",
    'region_socks': "SOCKS5 須支援 UDP。本機代理可填寫 localhost。SOCKS5 密碼以明文傳送。",
    'region_changed': "設定已更改，請重新開啟此頁再試。",
    'region_disable': "關閉 WARP 地區限制並轉用鏈式代理？",
    'region_no_nodes': "此地區暫無最近通過驗證的節點。",
    'region_failed': "無法經指定的輔助節點連線。",
    'region_unverified': "未能確認 WARP 出口位於目標地區，已停止連線。",
  },
  'ja': {
    'region_title': "WARP の出口地域",
    'region_intro': "一時サーバー経由で指定地域の WARP に接続し、サーバーを切断してから WARP の出口を確認します。",
    'region_strict': "地域を確認できない場合は接続を停止します。既存のルーティング規則は維持されます。",
    'region_transport': "一時的に HTTP/3 CONNECT-IP 接続を 1 本使用します。保存済みの設定は維持されます。",
    'region_dns': "WARP 経由で名前解決",
    'region_choose': "国または地域を選択",
    'region_helper': "一時サーバー",
    'region_manual': "手動で選択",
    'region_automatic': "MASQUE 経由で検証済みの公開 VPN Gate サーバーを最大 5 台、120 秒以内で試します。",
    'region_direct': "このサーバーに直接接続",
    'region_direct_warning':
        "直接接続するとサーバーにネットワークアドレスが伝わります。オフにすると MASQUE を経由します。",
    'region_socks':
        "SOCKS5 は UDP 対応が必要です。ローカルの場合は localhost を指定します。SOCKS5 のパスワードは平文で送信されます。",
    'region_changed': "設定が変わりました。ページを開き直してください。",
    'region_disable': "WARP の地域指定を解除してチェーンプロキシに切り替えますか？",
    'region_no_nodes': "この地域には最近検証されたサーバーがありません。",
    'region_failed': "指定のサーバー経由で接続できませんでした。",
    'region_unverified': "WARP の出口地域を確認できないため接続を停止しました。",
  },
  'ko': {
    'region_title': "WARP 출구 지역",
    'region_intro': "임시 서버를 통해 선택한 지역에서 WARP에 연결한 후 임시 서버를 끊고 WARP 출구를 확인합니다.",
    'region_strict': "지역을 확인할 수 없으면 연결을 중지합니다. 기존 라우팅 규칙은 유지됩니다.",
    'region_transport': "HTTP/3 CONNECT-IP 연결 하나를 임시로 사용합니다. 저장된 설정은 유지됩니다.",
    'region_dns': "WARP를 통해 확인",
    'region_choose': "국가 또는 지역 선택",
    'region_helper': "임시 서버",
    'region_manual': "수동 선택",
    'region_automatic': "MASQUE를 통해 검증된 공개 VPN Gate 서버를 120초 동안 최대 5개까지 시도합니다.",
    'region_direct': "이 서버에 직접 연결",
    'region_direct_warning': "직접 연결하면 서버에 네트워크 주소가 노출됩니다. 끄면 MASQUE를 사용합니다.",
    'region_socks':
        "SOCKS5는 UDP를 지원해야 합니다. 로컬 프록시는 localhost를 입력하세요. SOCKS5 암호는 평문으로 전송됩니다.",
    'region_changed': "설정이 변경되었습니다. 페이지를 다시 여세요.",
    'region_disable': "WARP 지역 제한을 해제하고 체인 프록시로 전환할까요?",
    'region_no_nodes': "이 지역에 최근 검증된 서버가 없습니다.",
    'region_failed': "지정한 서버를 통해 연결할 수 없습니다.",
    'region_unverified': "WARP 출구 지역을 확인할 수 없어 연결을 중지했습니다.",
  },
  'es': {
    'region_title': "Región de salida de WARP",
    'region_intro':
        "Un servidor temporal establece la conexión WARP en la región elegida. Usque lo desconecta y verifica la salida.",
    'region_strict':
        "La conexión se detiene si no se verifica la región. Se conservan las reglas de enrutamiento.",
    'region_transport':
        "Se usa temporalmente una conexión HTTP/3 CONNECT-IP. Se conservan los ajustes guardados.",
    'region_dns': "Resolver a través de WARP",
    'region_choose': "Elegir país o región",
    'region_helper': "Servidor temporal",
    'region_manual': "Elegir servidor",
    'region_automatic':
        "Se prueban hasta 5 servidores públicos verificados de VPN Gate por MASQUE en 120 segundos.",
    'region_direct': "Conectar directamente con este servidor",
    'region_direct_warning':
        "El servidor verá tu dirección de red. Desactiva esta opción para usar MASQUE.",
    'region_socks':
        "SOCKS5 requiere UDP. Usa localhost para el proxy local. Las contraseñas SOCKS5 se envían sin cifrar.",
    'region_changed': "Los ajustes cambiaron. Vuelve a abrir esta página.",
    'region_disable':
        "¿Desactivar la restricción regional de WARP para usar el proxy en cadena?",
    'region_no_nodes':
        "No hay servidores verificados recientemente en esta región.",
    'region_failed': "No se pudo conectar a través del servidor elegido.",
    'region_unverified':
        "No se pudo confirmar la región de salida de WARP. Se detuvo la conexión.",
  },
  'pt': {
    'region_title': "Região de saída do WARP",
    'region_intro':
        "Um servidor temporário estabelece a conexão WARP na região escolhida. O Usque o desconecta e verifica a saída.",
    'region_strict':
        "A conexão para se a região não for confirmada. As regras de roteamento são mantidas.",
    'region_transport':
        "Usa temporariamente uma conexão HTTP/3 CONNECT-IP. As configurações salvas são mantidas.",
    'region_dns': "Resolver pelo WARP",
    'region_choose': "Escolher país ou região",
    'region_helper': "Servidor temporário",
    'region_manual': "Escolher servidor",
    'region_automatic':
        "Tenta até 5 servidores públicos verificados do VPN Gate via MASQUE em 120 segundos.",
    'region_direct': "Conectar diretamente a este servidor",
    'region_direct_warning':
        "O servidor verá seu endereço de rede. Desative para usar MASQUE.",
    'region_socks':
        "SOCKS5 requer UDP. Use localhost para o proxy local. As senhas SOCKS5 são enviadas sem criptografia.",
    'region_changed': "As configurações mudaram. Reabra esta página.",
    'region_disable':
        "Desativar a restrição regional do WARP para usar o proxy em cadeia?",
    'region_no_nodes':
        "Não há servidores verificados recentemente nesta região.",
    'region_failed': "Não foi possível conectar pelo servidor escolhido.",
    'region_unverified':
        "Não foi possível confirmar a região de saída do WARP. A conexão foi interrompida.",
  },
  'fr': {
    'region_title': "Région de sortie WARP",
    'region_intro':
        "Un serveur temporaire établit la connexion WARP dans la région choisie. Usque le déconnecte puis vérifie la sortie.",
    'region_strict':
        "La connexion s’arrête si la région ne peut pas être vérifiée. Les règles de routage restent actives.",
    'region_transport':
        "Une seule connexion HTTP/3 CONNECT-IP est utilisée temporairement. Les paramètres enregistrés sont conservés.",
    'region_dns': "Résolution via WARP",
    'region_choose': "Choisir un pays ou une région",
    'region_helper': "Serveur temporaire",
    'region_manual': "Choisir un serveur",
    'region_automatic':
        "Essayer jusqu’à 5 serveurs publics VPN Gate vérifiés via MASQUE en 120 secondes.",
    'region_direct': "Connexion directe à ce serveur",
    'region_direct_warning':
        "Le serveur verra votre adresse réseau. Désactivez cette option pour utiliser MASQUE.",
    'region_socks':
        "SOCKS5 nécessite UDP. Utilisez localhost pour un proxy local. Les mots de passe SOCKS5 sont envoyés en clair.",
    'region_changed': "Les paramètres ont changé. Rouvrez cette page.",
    'region_disable':
        "Désactiver la restriction de région WARP et utiliser le proxy en chaîne ?",
    'region_no_nodes': "Aucun serveur récemment vérifié dans cette région.",
    'region_failed': "Connexion impossible via le serveur choisi.",
    'region_unverified':
        "La région de sortie WARP n’a pas pu être vérifiée. Connexion interrompue.",
  },
  'nl': {
    'region_title': "WARP-uitgangsregio",
    'region_intro':
        "Een tijdelijke server maakt de WARP-verbinding in de gekozen regio. Usque verbreekt daarna de verbinding met die server en controleert de uitgang.",
    'region_strict':
        "De verbinding stopt als de regio niet kan worden bevestigd. De routeringsregels blijven gelden.",
    'region_transport':
        "Tijdelijk wordt één HTTP/3 CONNECT-IP-verbinding gebruikt. Je opgeslagen instellingen blijven behouden.",
    'region_dns': "Omzetten via WARP",
    'region_choose': "Kies land of regio",
    'region_helper': "Tijdelijke server",
    'region_manual': "Server kiezen",
    'region_automatic':
        "Probeer in 120 seconden maximaal 5 geverifieerde openbare VPN Gate-servers via MASQUE.",
    'region_direct': "Rechtstreeks verbinden met deze server",
    'region_direct_warning':
        "De server ziet je netwerkadres. Schakel dit uit om MASQUE te gebruiken.",
    'region_socks':
        "SOCKS5 vereist UDP. Gebruik localhost voor een lokale proxy. SOCKS5-wachtwoorden worden onversleuteld verzonden.",
    'region_changed':
        "De instellingen zijn gewijzigd. Open deze pagina opnieuw.",
    'region_disable':
        "WARP-regiobeperking uitschakelen en de proxyketen gebruiken?",
    'region_no_nodes': "Geen recent geverifieerde servers in deze regio.",
    'region_failed': "Verbinding via de gekozen server is mislukt.",
    'region_unverified':
        "De WARP-uitgangsregio kon niet worden bevestigd. De verbinding is gestopt.",
  },
  'tr': {
    'region_title': "WARP çıkış bölgesi",
    'region_intro':
        "Geçici bir sunucu seçilen bölgede WARP bağlantısı kurar. Usque ardından bu sunucuyla bağlantıyı keser ve çıkışı doğrular.",
    'region_strict':
        "Bölge doğrulanamazsa bağlantı durur. Yönlendirme kuralları korunur.",
    'region_transport':
        "Geçici olarak tek bir HTTP/3 CONNECT-IP bağlantısı kullanılır. Kayıtlı ayarlar korunur.",
    'region_dns': "WARP üzerinden çözümle",
    'region_choose': "Ülke veya bölge seçin",
    'region_helper': "Geçici sunucu",
    'region_manual': "Sunucu seç",
    'region_automatic':
        "MASQUE üzerinden 120 saniye içinde en fazla 5 doğrulanmış herkese açık VPN Gate sunucusu denenir.",
    'region_direct': "Bu sunucuya doğrudan bağlan",
    'region_direct_warning':
        "Sunucu ağ adresinizi görebilir. MASQUE kullanmak için kapatın.",
    'region_socks':
        "SOCKS5 için UDP gerekir. Yerel vekil için localhost kullanın. SOCKS5 parolaları şifrelenmeden gönderilir.",
    'region_changed': "Ayarlar değişti. Bu sayfayı yeniden açın.",
    'region_disable':
        "WARP bölge kısıtlaması kapatılıp zincir vekile geçilsin mi?",
    'region_no_nodes': "Bu bölgede yakın zamanda doğrulanmış sunucu yok.",
    'region_failed': "Seçilen sunucu üzerinden bağlanılamadı.",
    'region_unverified':
        "WARP çıkış bölgesi doğrulanamadı. Bağlantı durduruldu.",
  },
  'ru': {
    'region_title': "Регион выхода WARP",
    'region_intro':
        "Временный сервер помогает подключить WARP в выбранном регионе. Затем Usque отключает сервер и проверяет выход.",
    'region_strict':
        "Если регион подтвердить не удастся, подключение остановится. Правила маршрутизации сохраняются.",
    'region_transport':
        "Временно используется одно соединение HTTP/3 CONNECT-IP. Сохранённые настройки не меняются.",
    'region_dns': "Разрешать через WARP",
    'region_choose': "Выберите страну или регион",
    'region_helper': "Временный сервер",
    'region_manual': "Выбрать сервер",
    'region_automatic':
        "До 5 проверенных общедоступных серверов VPN Gate через MASQUE за 120 секунд.",
    'region_direct': "Подключаться к серверу напрямую",
    'region_direct_warning':
        "Сервер будет видеть ваш сетевой адрес. Отключите для подключения через MASQUE.",
    'region_socks':
        "Для SOCKS5 нужен UDP. Для локального прокси укажите localhost. Пароли SOCKS5 передаются без шифрования.",
    'region_changed': "Настройки изменились. Откройте страницу заново.",
    'region_disable':
        "Отключить ограничение региона WARP и перейти к цепочке прокси?",
    'region_no_nodes': "В этом регионе нет недавно проверенных серверов.",
    'region_failed': "Не удалось подключиться через выбранный сервер.",
    'region_unverified':
        "Не удалось подтвердить регион выхода WARP. Подключение остановлено.",
  },
  'de': {
    'region_title': "WARP-Ausgangsregion",
    'region_intro':
        "Ein temporärer Server stellt die WARP-Verbindung in der gewählten Region her. Usque trennt danach die Verbindung zum Server und prüft den Ausgang.",
    'region_strict':
        "Wenn die Region nicht bestätigt werden kann, wird die Verbindung beendet. Die Routingregeln bleiben erhalten.",
    'region_transport':
        "Vorübergehend wird eine einzelne HTTP/3 CONNECT-IP-Verbindung verwendet. Gespeicherte Einstellungen bleiben erhalten.",
    'region_dns': "Über WARP auflösen",
    'region_choose': "Land oder Region wählen",
    'region_helper': "Temporärer Server",
    'region_manual': "Server wählen",
    'region_automatic':
        "In 120 Sekunden bis zu 5 geprüfte öffentliche VPN Gate-Server über MASQUE testen.",
    'region_direct': "Direkt mit diesem Server verbinden",
    'region_direct_warning':
        "Der Server sieht Ihre Netzwerkadresse. Für MASQUE deaktivieren.",
    'region_socks':
        "SOCKS5 benötigt UDP. Für lokale Proxys localhost angeben. SOCKS5-Passwörter werden unverschlüsselt gesendet.",
    'region_changed':
        "Die Einstellungen wurden geändert. Öffnen Sie die Seite erneut.",
    'region_disable':
        "WARP-Regionsbeschränkung deaktivieren und zur Proxy-Kette wechseln?",
    'region_no_nodes': "Keine kürzlich geprüften Server in dieser Region.",
    'region_failed': "Verbindung über den gewählten Server fehlgeschlagen.",
    'region_unverified':
        "WARP-Ausgangsregion nicht bestätigt. Die Verbindung wurde beendet.",
  },
  'fa': {
    'region_title': "منطقه خروجی WARP",
    'region_intro':
        "یک سرور موقت اتصال WARP را در منطقه انتخابی برقرار می‌کند. سپس Usque سرور را قطع و خروجی را بررسی می‌کند.",
    'region_strict':
        "اگر منطقه تأیید نشود، اتصال متوقف می‌شود. قوانین مسیریابی حفظ می‌شوند.",
    'region_transport':
        "موقتاً از یک اتصال HTTP/3 CONNECT-IP استفاده می‌شود. تنظیمات ذخیره‌شده حفظ می‌شوند.",
    'region_dns': "ترجمه نام از طریق WARP",
    'region_choose': "کشور یا منطقه را انتخاب کنید",
    'region_helper': "سرور موقت",
    'region_manual': "انتخاب سرور",
    'region_automatic':
        "حداکثر ۵ سرور عمومی تأییدشده VPN Gate در ۱۲۰ ثانیه از طریق MASQUE امتحان می‌شوند.",
    'region_direct': "اتصال مستقیم به این سرور",
    'region_direct_warning':
        "سرور نشانی شبکه شما را می‌بیند. برای استفاده از MASQUE این گزینه را خاموش کنید.",
    'region_socks':
        "SOCKS5 به UDP نیاز دارد. برای پراکسی محلی از localhost استفاده کنید. گذرواژه SOCKS5 بدون رمزگذاری فرستاده می‌شود.",
    'region_changed': "تنظیمات تغییر کرد. صفحه را دوباره باز کنید.",
    'region_disable':
        "محدودیت منطقه WARP برداشته و از پراکسی زنجیره‌ای استفاده شود؟",
    'region_no_nodes':
        "در این منطقه سروری که به‌تازگی تأیید شده باشد وجود ندارد.",
    'region_failed': "اتصال از طریق سرور انتخابی انجام نشد.",
    'region_unverified': "منطقه خروجی WARP تأیید نشد. اتصال متوقف شد.",
  },
  'ar': {
    'region_title': "منطقة خروج WARP",
    'region_intro':
        "يساعد خادم مؤقت في إنشاء اتصال WARP في المنطقة المحددة. ثم يفصل Usque الخادم ويتحقق من المخرج.",
    'region_strict':
        "يتوقف الاتصال إذا تعذر التحقق من المنطقة. تبقى قواعد التوجيه سارية.",
    'region_transport':
        "يُستخدم اتصال HTTP/3 CONNECT-IP واحد مؤقتًا مع الاحتفاظ بالإعدادات المحفوظة.",
    'region_dns': "حل الأسماء عبر WARP",
    'region_choose': "اختر بلدًا أو منطقة",
    'region_helper': "خادم مؤقت",
    'region_manual': "اختيار خادم",
    'region_automatic':
        "تجربة ما يصل إلى 5 خوادم VPN Gate عامة تم التحقق منها عبر MASQUE خلال 120 ثانية.",
    'region_direct': "اتصال مباشر بهذا الخادم",
    'region_direct_warning':
        "سيرى الخادم عنوان شبكتك. عطّل الخيار لاستخدام MASQUE.",
    'region_socks':
        "يتطلب SOCKS5 بروتوكول UDP. استخدم localhost للوكيل المحلي. تُرسل كلمات مرور SOCKS5 دون تشفير.",
    'region_changed': "تغيّرت الإعدادات. افتح الصفحة مجددًا.",
    'region_disable': "إلغاء تقييد منطقة WARP والتبديل إلى سلسلة الوكلاء؟",
    'region_no_nodes': "لا توجد خوادم تم التحقق منها مؤخرًا في هذه المنطقة.",
    'region_failed': "تعذر الاتصال عبر الخادم المحدد.",
    'region_unverified': "تعذر التحقق من منطقة خروج WARP. توقف الاتصال.",
  },
  'id': {
    'region_title': "Wilayah keluar WARP",
    'region_intro':
        "Server sementara membantu membuat koneksi WARP di wilayah pilihan. Usque lalu memutus server itu dan memeriksa lokasi keluar.",
    'region_strict':
        "Koneksi berhenti jika wilayah tidak dapat diverifikasi. Aturan perutean tetap berlaku.",
    'region_transport':
        "Gunakan sementara satu koneksi HTTP/3 CONNECT-IP. Setelan tersimpan tetap sama.",
    'region_dns': "Resolusi melalui WARP",
    'region_choose': "Pilih negara atau wilayah",
    'region_helper': "Server sementara",
    'region_manual': "Pilih server",
    'region_automatic':
        "Coba hingga 5 server publik VPN Gate terverifikasi melalui MASQUE dalam 120 detik.",
    'region_direct': "Hubungkan langsung ke server ini",
    'region_direct_warning':
        "Server dapat melihat alamat jaringan Anda. Nonaktifkan untuk menggunakan MASQUE.",
    'region_socks':
        "SOCKS5 memerlukan UDP. Gunakan localhost untuk proksi lokal. Kata sandi SOCKS5 dikirim tanpa enkripsi.",
    'region_changed': "Setelan berubah. Buka kembali halaman ini.",
    'region_disable':
        "Nonaktifkan pembatasan wilayah WARP dan gunakan rantai proksi?",
    'region_no_nodes':
        "Tidak ada server yang baru diverifikasi di wilayah ini.",
    'region_failed': "Tidak dapat terhubung melalui server pilihan.",
    'region_unverified':
        "Wilayah keluar WARP tidak dapat diverifikasi. Koneksi dihentikan.",
  },
  'it': {
    'region_title': "Area di uscita WARP",
    'region_intro':
        "Un server temporaneo stabilisce la connessione WARP nell’area scelta. Usque lo disconnette e verifica l’uscita.",
    'region_strict':
        "Se non è possibile verificare l’area, la connessione si interrompe. Le regole di instradamento restano attive.",
    'region_transport':
        "Viene usata temporaneamente una sola connessione HTTP/3 CONNECT-IP. Le impostazioni salvate restano invariate.",
    'region_dns': "Risolvi tramite WARP",
    'region_choose': "Scegli Paese o area",
    'region_helper': "Server temporaneo",
    'region_manual': "Scegli server",
    'region_automatic':
        "Prova fino a 5 server pubblici VPN Gate verificati tramite MASQUE in 120 secondi.",
    'region_direct': "Connessione diretta al server",
    'region_direct_warning':
        "Il server vedrà il tuo indirizzo di rete. Disattiva per usare MASQUE.",
    'region_socks':
        "SOCKS5 richiede UDP. Per un proxy locale usa localhost. Le password SOCKS5 vengono inviate in chiaro.",
    'region_changed': "Le impostazioni sono cambiate. Riapri questa pagina.",
    'region_disable':
        "Disattivare il vincolo di area WARP e passare alla catena di proxy?",
    'region_no_nodes': "Nessun server verificato di recente in quest’area.",
    'region_failed': "Connessione tramite il server scelto non riuscita.",
    'region_unverified':
        "Impossibile verificare l’area di uscita WARP. Connessione interrotta.",
  },
  'pl': {
    'region_title': "Region wyjścia WARP",
    'region_intro':
        "Serwer tymczasowy pomaga nawiązać połączenie WARP w wybranym regionie. Usque rozłącza go i sprawdza wyjście.",
    'region_strict':
        "Jeśli nie można potwierdzić regionu, połączenie zostanie przerwane. Reguły routingu pozostają aktywne.",
    'region_transport':
        "Tymczasowo używane jest jedno połączenie HTTP/3 CONNECT-IP. Zapisane ustawienia pozostają bez zmian.",
    'region_dns': "Rozwiązuj przez WARP",
    'region_choose': "Wybierz kraj lub region",
    'region_helper': "Serwer tymczasowy",
    'region_manual': "Wybierz serwer",
    'region_automatic':
        "Wypróbuj do 5 zweryfikowanych publicznych serwerów VPN Gate przez MASQUE w ciągu 120 sekund.",
    'region_direct': "Połącz z serwerem bezpośrednio",
    'region_direct_warning':
        "Serwer zobaczy Twój adres sieciowy. Wyłącz, aby używać MASQUE.",
    'region_socks':
        "SOCKS5 wymaga UDP. Dla lokalnego proxy wpisz localhost. Hasła SOCKS5 są przesyłane bez szyfrowania.",
    'region_changed': "Ustawienia uległy zmianie. Otwórz stronę ponownie.",
    'region_disable':
        "Wyłączyć ograniczenie regionu WARP i przejść na łańcuch proxy?",
    'region_no_nodes':
        "W tym regionie nie ma ostatnio zweryfikowanych serwerów.",
    'region_failed': "Połączenie przez wybrany serwer nie powiodło się.",
    'region_unverified':
        "Nie można potwierdzić regionu wyjścia WARP. Połączenie przerwano.",
  },
  'th': {
    'region_title': "ภูมิภาคขาออกของ WARP",
    'region_intro':
        "เซิร์ฟเวอร์ชั่วคราวช่วยเชื่อมต่อ WARP ในภูมิภาคที่เลือก จากนั้น Usque จะตัดการเชื่อมต่อเซิร์ฟเวอร์นั้นและตรวจสอบทางออก",
    'region_strict':
        "หากยืนยันภูมิภาคไม่ได้ การเชื่อมต่อจะหยุด กฎการกำหนดเส้นทางเดิมยังคงใช้งานได้",
    'region_transport':
        "ใช้การเชื่อมต่อ HTTP/3 CONNECT-IP หนึ่งรายการชั่วคราว โดยคงการตั้งค่าที่บันทึกไว้",
    'region_dns': "แปลงชื่อผ่าน WARP",
    'region_choose': "เลือกประเทศหรือภูมิภาค",
    'region_helper': "เซิร์ฟเวอร์ชั่วคราว",
    'region_manual': "เลือกเซิร์ฟเวอร์",
    'region_automatic':
        "ลองเซิร์ฟเวอร์ VPN Gate สาธารณะที่ผ่านการตรวจสอบสูงสุด 5 เครื่องผ่าน MASQUE ภายใน 120 วินาที",
    'region_direct': "เชื่อมต่อเซิร์ฟเวอร์นี้โดยตรง",
    'region_direct_warning':
        "เซิร์ฟเวอร์จะเห็นที่อยู่เครือข่ายของคุณ ปิดตัวเลือกนี้เพื่อใช้ MASQUE",
    'region_socks':
        "SOCKS5 ต้องรองรับ UDP ใช้ localhost สำหรับพร็อกซีในเครื่อง รหัสผ่าน SOCKS5 จะถูกส่งโดยไม่เข้ารหัส",
    'region_changed': "การตั้งค่าเปลี่ยนไป โปรดเปิดหน้านี้อีกครั้ง",
    'region_disable':
        "ปิดข้อจำกัดภูมิภาคของ WARP แล้วสลับไปใช้พร็อกซีแบบลูกโซ่หรือไม่",
    'region_no_nodes': "ไม่มีเซิร์ฟเวอร์ที่เพิ่งผ่านการตรวจสอบในภูมิภาคนี้",
    'region_failed': "เชื่อมต่อผ่านเซิร์ฟเวอร์ที่เลือกไม่ได้",
    'region_unverified':
        "ยืนยันภูมิภาคขาออกของ WARP ไม่ได้ จึงหยุดการเชื่อมต่อ",
  },
  'uk': {
    'region_title': "Регіон виходу WARP",
    'region_intro':
        "Тимчасовий сервер допомагає під’єднатися до WARP у вибраному регіоні. Потім Usque від’єднує сервер і перевіряє вихід.",
    'region_strict':
        "Якщо регіон не вдасться підтвердити, з’єднання припиниться. Правила маршрутизації зберігаються.",
    'region_transport':
        "Тимчасово використовується одне з’єднання HTTP/3 CONNECT-IP. Збережені налаштування не змінюються.",
    'region_dns': "Визначати через WARP",
    'region_choose': "Виберіть країну або регіон",
    'region_helper': "Тимчасовий сервер",
    'region_manual': "Вибрати сервер",
    'region_automatic':
        "До 5 перевірених загальнодоступних серверів VPN Gate через MASQUE протягом 120 секунд.",
    'region_direct': "Підключатися до сервера напряму",
    'region_direct_warning':
        "Сервер бачитиме вашу мережеву адресу. Вимкніть для використання MASQUE.",
    'region_socks':
        "Для SOCKS5 потрібен UDP. Для локального проксі вкажіть localhost. Паролі SOCKS5 передаються без шифрування.",
    'region_changed': "Налаштування змінилися. Відкрийте сторінку знову.",
    'region_disable':
        "Вимкнути обмеження регіону WARP і перейти на ланцюжок проксі?",
    'region_no_nodes': "У цьому регіоні немає нещодавно перевірених серверів.",
    'region_failed': "Не вдалося підключитися через вибраний сервер.",
    'region_unverified':
        "Не вдалося перевірити регіон виходу WARP. З’єднання припинено.",
  },
  'vi': {
    'region_title': "Khu vực đầu ra WARP",
    'region_intro':
        "Máy chủ tạm thời giúp kết nối WARP ở khu vực đã chọn. Sau đó Usque ngắt máy chủ này và kiểm tra đầu ra.",
    'region_strict':
        "Kết nối sẽ dừng nếu không xác minh được khu vực. Các quy tắc định tuyến vẫn có hiệu lực.",
    'region_transport':
        "Tạm dùng một kết nối HTTP/3 CONNECT-IP. Cài đặt đã lưu được giữ nguyên.",
    'region_dns': "Phân giải qua WARP",
    'region_choose': "Chọn quốc gia hoặc khu vực",
    'region_helper': "Máy chủ tạm thời",
    'region_manual': "Chọn máy chủ",
    'region_automatic':
        "Thử tối đa 5 máy chủ VPN Gate công khai đã xác minh qua MASQUE trong 120 giây.",
    'region_direct': "Kết nối trực tiếp tới máy chủ này",
    'region_direct_warning':
        "Máy chủ sẽ thấy địa chỉ mạng của bạn. Tắt để dùng MASQUE.",
    'region_socks':
        "SOCKS5 cần hỗ trợ UDP. Dùng localhost cho proxy cục bộ. Mật khẩu SOCKS5 được gửi không mã hóa.",
    'region_changed': "Cài đặt đã thay đổi. Hãy mở lại trang này.",
    'region_disable': "Tắt giới hạn khu vực WARP và dùng chuỗi proxy?",
    'region_no_nodes': "Không có máy chủ nào mới được xác minh ở khu vực này.",
    'region_failed': "Không thể kết nối qua máy chủ đã chọn.",
    'region_unverified':
        "Không xác minh được khu vực đầu ra WARP. Đã dừng kết nối.",
  },
};
