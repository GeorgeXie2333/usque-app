const kTlsFingerprintCatalogs = <String, Map<String, String>>{
  'en': {
    "masque_connections": "MASQUE multiplexed connections",
    "masque_connections_help": "1–{max}, default 1. Changes reconnect.",
    "masque_connections_unsupported":
        "Update Usque to configure multiple MASQUE connections.",
    'device_p384': 'P-384 device key (experimental)',
    'device_p384_help':
        'Uses P-384 instead of P-256 for this registration. Official WARP clients may reject it.',
    'device_p384_unsupported': 'Update Usque to register a P-384 key.',
    'tls_require_pq': 'Require post-quantum key exchange',
    'tls_require_pq_help':
        'Connect only with X25519MLKEM768. Some servers may be unavailable.',
    'tls_last_exchange': 'Last TLS key exchange',
    'tls_fingerprint': 'TLS fingerprint',
    'tls_fingerprint_help':
        'Applies to HTTP/2, HTTP/3 and L4 on the next connection.',
    'tls_fingerprint_unsupported':
        'TLS fingerprint selection is unavailable in this version. Update Usque to change it.',
  },
  'zh_CN': {
    "masque_connections": "MASQUE 多路复用连接数",
    "masque_connections_help": "1–{max}，默认 1；修改后重新连接。",
    "masque_connections_unsupported": "请更新 Usque 后配置多条 MASQUE 连接。",
    'device_p384': 'P-384 设备密钥（实验性）',
    'device_p384_help': '本次注册使用 P-384，默认使用 P-256。官方 WARP 客户端可能不兼容。',
    'device_p384_unsupported': '请更新 Usque 后再注册 P-384 密钥。',
    'tls_require_pq': '强制后量子密钥交换',
    'tls_require_pq_help': '只允许 X25519MLKEM768，部分服务器可能无法连接。',
    'tls_last_exchange': '上次 TLS 密钥交换',
    'tls_fingerprint': 'TLS 指纹',
    'tls_fingerprint_help': '适用于 HTTP/2、HTTP/3 和 L4，下次连接时生效。',
    'tls_fingerprint_unsupported': '此版本不支持选择 TLS 指纹，请更新 Usque 后修改。',
  },
  'zh_TW': {
    "masque_connections": "MASQUE 多工連線數",
    "masque_connections_help": "1–{max}，預設 1；變更後重新連線。",
    "masque_connections_unsupported": "請更新 Usque 後設定多條 MASQUE 連線。",
    'device_p384': 'P-384 裝置金鑰（實驗性）',
    'device_p384_help': '本次註冊使用 P-384，預設為 P-256。官方 WARP 用戶端可能不相容。',
    'device_p384_unsupported': '請更新 Usque 後再註冊 P-384 金鑰。',
    'tls_require_pq': '強制使用後量子金鑰交換',
    'tls_require_pq_help': '只允許 X25519MLKEM768，部分伺服器可能無法連線。',
    'tls_last_exchange': '上次 TLS 金鑰交換',
    'tls_fingerprint': 'TLS 指紋',
    'tls_fingerprint_help': '適用於 HTTP/2、HTTP/3 和 L4，下次連線時生效。',
    'tls_fingerprint_unsupported': '此版本不支援選擇 TLS 指紋，請更新 Usque 後修改。',
  },
  'zh_HK': {
    "masque_connections": "MASQUE 多路複用連線數",
    "masque_connections_help": "1–{max}，預設 1；變更後重新連線。",
    "masque_connections_unsupported": "請更新 Usque 後設定多條 MASQUE 連線。",
    'device_p384': 'P-384 裝置密鑰（實驗性）',
    'device_p384_help': '今次註冊使用 P-384，預設為 P-256。官方 WARP 客戶端可能不相容。',
    'device_p384_unsupported': '請更新 Usque 後再註冊 P-384 密鑰。',
    'tls_require_pq': '強制使用後量子密鑰交換',
    'tls_require_pq_help': '只允許 X25519MLKEM768，部分伺服器可能無法連接。',
    'tls_last_exchange': '上次 TLS 密鑰交換',
    'tls_fingerprint': 'TLS 指紋',
    'tls_fingerprint_help': '適用於 HTTP/2、HTTP/3 和 L4，下次連線時生效。',
    'tls_fingerprint_unsupported': '此版本不支援選擇 TLS 指紋，請更新 Usque 後修改。',
  },
  'ja': {
    "masque_connections": "MASQUE 多重化接続数",
    "masque_connections_help": "1～{max}、既定値は 1。変更後に再接続します。",
    "masque_connections_unsupported": "複数の MASQUE 接続を設定するには Usque を更新してください。",
    'device_p384': 'P-384 デバイス鍵（試験的）',
    'device_p384_help':
        '今回の登録には既定の P-256 に代えて P-384 を使用します。公式 WARP アプリでは利用できない場合があります。',
    'device_p384_unsupported': 'P-384 鍵を登録するには Usque を更新してください。',
    'tls_require_pq': '耐量子鍵交換を必須にする',
    'tls_require_pq_help': 'X25519MLKEM768 のみを許可します。一部のサーバーに接続できなくなる場合があります。',
    'tls_last_exchange': '前回の TLS 鍵交換',
    'tls_fingerprint': 'TLS フィンガープリント',
    'tls_fingerprint_help': '次回の接続から HTTP/2、HTTP/3、L4 に適用されます。',
    'tls_fingerprint_unsupported':
        'このバージョンでは TLS フィンガープリントを選択できません。変更するには Usque を更新してください。',
  },
  'ko': {
    "masque_connections": "MASQUE 다중화 연결 수",
    "masque_connections_help": "1~{max}, 기본값 1. 변경하면 다시 연결합니다.",
    "masque_connections_unsupported": "여러 MASQUE 연결을 설정하려면 Usque를 업데이트하세요.",
    'device_p384': 'P-384 기기 키(실험적)',
    'device_p384_help':
        '이번 등록에는 기본 P-256 대신 P-384를 사용합니다. 공식 WARP 앱과 호환되지 않을 수 있습니다.',
    'device_p384_unsupported': 'P-384 키를 등록하려면 Usque를 업데이트하세요.',
    'tls_require_pq': '양자 내성 키 교환 필수',
    'tls_require_pq_help': 'X25519MLKEM768만 허용합니다. 일부 서버에 연결할 수 없을 수 있습니다.',
    'tls_last_exchange': '최근 TLS 키 교환',
    'tls_fingerprint': 'TLS 지문',
    'tls_fingerprint_help': '다음 연결부터 HTTP/2, HTTP/3 및 L4에 적용됩니다.',
    'tls_fingerprint_unsupported':
        '이 버전에서는 TLS 지문을 선택할 수 없습니다. 변경하려면 Usque를 업데이트하세요.',
  },
  'es': {
    "masque_connections": "Conexiones multiplexadas MASQUE",
    "masque_connections_help":
        "1–{max}, predeterminado: 1. Cambiar vuelve a conectar.",
    "masque_connections_unsupported":
        "Actualiza Usque para configurar varias conexiones MASQUE.",
    'device_p384': 'Clave de dispositivo P-384 (experimental)',
    'device_p384_help':
        'Usa P-384 en lugar de P-256 para este registro. El cliente oficial de WARP podría rechazarla.',
    'device_p384_unsupported':
        'Actualiza Usque para registrar una clave P-384.',
    'tls_require_pq': 'Exigir intercambio de claves poscuántico',
    'tls_require_pq_help':
        'Solo permite X25519MLKEM768. Es posible que algunos servidores no estén disponibles.',
    'tls_last_exchange': 'Último intercambio de claves TLS',
    'tls_fingerprint': 'Huella TLS',
    'tls_fingerprint_help':
        'Se aplica a HTTP/2, HTTP/3 y L4 en la próxima conexión.',
    'tls_fingerprint_unsupported':
        'Esta versión no permite elegir la huella TLS. Actualiza Usque para cambiarla.',
  },
  'pt': {
    "masque_connections": "Conexões multiplexadas MASQUE",
    "masque_connections_help": "1–{max}, padrão: 1. Alterar reconecta.",
    "masque_connections_unsupported":
        "Atualize o Usque para configurar várias conexões MASQUE.",
    'device_p384': 'Chave de dispositivo P-384 (experimental)',
    'device_p384_help':
        'Usa P-384 em vez de P-256 neste registro. O aplicativo oficial do WARP pode recusá-la.',
    'device_p384_unsupported':
        'Atualize o Usque para registrar uma chave P-384.',
    'tls_require_pq': 'Exigir troca de chaves pós-quântica',
    'tls_require_pq_help':
        'Permite apenas X25519MLKEM768. Alguns servidores podem ficar indisponíveis.',
    'tls_last_exchange': 'Última troca de chaves TLS',
    'tls_fingerprint': 'Impressão digital TLS',
    'tls_fingerprint_help': 'Vale para HTTP/2, HTTP/3 e L4 na próxima conexão.',
    'tls_fingerprint_unsupported':
        'Esta versão não permite escolher a impressão digital TLS. Atualize o Usque para alterá-la.',
  },
  'fr': {
    "masque_connections": "Connexions multiplexées MASQUE",
    "masque_connections_help": "1–{max}, défaut : 1. Modifier reconnecte.",
    "masque_connections_unsupported":
        "Mettez Usque à jour pour configurer plusieurs connexions MASQUE.",
    'device_p384': 'Clé d’appareil P-384 (expérimental)',
    'device_p384_help':
        'Utilise P-384 au lieu de P-256 pour cet enregistrement. Le client WARP officiel peut refuser cette clé.',
    'device_p384_unsupported':
        'Mettez à jour Usque pour enregistrer une clé P-384.',
    'tls_require_pq': 'Exiger un échange de clés post-quantique',
    'tls_require_pq_help':
        'Seul X25519MLKEM768 est autorisé. Certains serveurs peuvent devenir inaccessibles.',
    'tls_last_exchange': 'Dernier échange de clés TLS',
    'tls_fingerprint': 'Empreinte TLS',
    'tls_fingerprint_help':
        'S’applique à HTTP/2, HTTP/3 et L4 à la prochaine connexion.',
    'tls_fingerprint_unsupported':
        'Cette version ne permet pas de choisir l’empreinte TLS. Mettez Usque à jour pour la modifier.',
  },
  'nl': {
    "masque_connections": "Gemultiplexte MASQUE-verbindingen",
    "masque_connections_help":
        "1–{max}, standaard 1. Wijzigen verbindt opnieuw.",
    "masque_connections_unsupported":
        "Werk Usque bij om meerdere MASQUE-verbindingen in te stellen.",
    'device_p384': 'P-384-apparaatsleutel (experimenteel)',
    'device_p384_help':
        'Gebruik P-384 in plaats van P-256 voor deze registratie. De officiële WARP-app kan deze sleutel weigeren.',
    'device_p384_unsupported':
        'Werk Usque bij om een P-384-sleutel te registreren.',
    'tls_require_pq': 'Postkwantumsleuteluitwisseling vereisen',
    'tls_require_pq_help':
        'Alleen X25519MLKEM768 toestaan. Sommige servers zijn mogelijk niet bereikbaar.',
    'tls_last_exchange': 'Laatste TLS-sleuteluitwisseling',
    'tls_fingerprint': 'TLS-vingerafdruk',
    'tls_fingerprint_help':
        'Geldt voor HTTP/2, HTTP/3 en L4 bij de volgende verbinding.',
    'tls_fingerprint_unsupported':
        'Deze versie ondersteunt geen TLS-vingerafdrukselectie. Werk Usque bij om deze te wijzigen.',
  },
  'tr': {
    "masque_connections": "MASQUE çoklanmış bağlantı sayısı",
    "masque_connections_help":
        "1–{max}, varsayılan 1. Değişiklik yeniden bağlar.",
    "masque_connections_unsupported":
        "Birden fazla MASQUE bağlantısı ayarlamak için Usque’yi güncelleyin.",
    'device_p384': 'P-384 cihaz anahtarı (deneysel)',
    'device_p384_help':
        'Bu kayıtta P-256 yerine P-384 kullanılır. Resmî WARP istemcisi bu anahtarı reddedebilir.',
    'device_p384_unsupported':
        'P-384 anahtarı kaydetmek için Usque’yi güncelleyin.',
    'tls_require_pq': 'Kuantum sonrası anahtar değişimini zorunlu tut',
    'tls_require_pq_help':
        'Yalnızca X25519MLKEM768 kullanılır. Bazı sunuculara bağlanılamayabilir.',
    'tls_last_exchange': 'Son TLS anahtar değişimi',
    'tls_fingerprint': 'TLS parmak izi',
    'tls_fingerprint_help':
        'Sonraki bağlantıda HTTP/2, HTTP/3 ve L4 için uygulanır.',
    'tls_fingerprint_unsupported':
        'Bu sürümde TLS parmak izi seçilemiyor. Değiştirmek için Usque uygulamasını güncelleyin.',
  },
  'ru': {
    "masque_connections": "Мультиплексированные соединения MASQUE",
    "masque_connections_help":
        "1–{max}, по умолчанию 1. Изменение переподключает.",
    "masque_connections_unsupported":
        "Обновите Usque, чтобы настроить несколько соединений MASQUE.",
    'device_p384': 'Ключ устройства P-384 (экспериментально)',
    'device_p384_help':
        'Для этой регистрации используется P-384 вместо P-256. Официальный клиент WARP может отклонить ключ.',
    'device_p384_unsupported': 'Обновите Usque для регистрации ключа P-384.',
    'tls_require_pq': 'Требовать постквантовый обмен ключами',
    'tls_require_pq_help':
        'Разрешён только X25519MLKEM768. Некоторые серверы могут стать недоступны.',
    'tls_last_exchange': 'Последний обмен ключами TLS',
    'tls_fingerprint': 'Отпечаток TLS',
    'tls_fingerprint_help':
        'Применяется к HTTP/2, HTTP/3 и L4 при следующем подключении.',
    'tls_fingerprint_unsupported':
        'В этой версии нельзя выбрать отпечаток TLS. Для изменения обновите Usque.',
  },
  'fa': {
    "masque_connections": "تعداد اتصال‌های تسهیم‌شدهٔ MASQUE",
    "masque_connections_help":
        "۱ تا {max}، پیش‌فرض ۱. تغییر باعث اتصال دوباره می‌شود.",
    "masque_connections_unsupported":
        "برای تنظیم چند اتصال MASQUE، Usque را به‌روز کنید.",
    'device_p384': 'کلید دستگاه P-384 (آزمایشی)',
    'device_p384_help':
        'برای این ثبت‌نام از P-384 به‌جای P-256 استفاده می‌شود. ممکن است برنامه رسمی WARP این کلید را نپذیرد.',
    'device_p384_unsupported':
        'برای ثبت کلید P-384، برنامه Usque را به‌روز کنید.',
    'tls_require_pq': 'الزام تبادل کلید پساکوانتومی',
    'tls_require_pq_help':
        'فقط X25519MLKEM768 مجاز است. ممکن است اتصال به برخی سرورها ممکن نباشد.',
    'tls_last_exchange': 'آخرین تبادل کلید TLS',
    'tls_fingerprint': 'اثر انگشت TLS',
    'tls_fingerprint_help':
        'در اتصال بعدی برای HTTP/2، HTTP/3 و L4 اعمال می‌شود.',
    'tls_fingerprint_unsupported':
        'انتخاب اثر انگشت TLS در این نسخه در دسترس نیست. برای تغییر آن Usque را به‌روز کنید.',
  },
  'ar': {
    "masque_connections": "عدد اتصالات MASQUE متعددة الإرسال",
    "masque_connections_help": "1–{max}، الافتراضي 1. التغيير يعيد الاتصال.",
    "masque_connections_unsupported": "حدّث Usque لضبط عدة اتصالات MASQUE.",
    'device_p384': 'مفتاح جهاز P-384 (تجريبي)',
    'device_p384_help':
        'يستخدم P-384 بدلاً من P-256 لهذا التسجيل. قد لا يقبل تطبيق WARP الرسمي هذا المفتاح.',
    'device_p384_unsupported': 'حدّث Usque لتسجيل مفتاح P-384.',
    'tls_require_pq': 'اشتراط تبادل مفاتيح ما بعد الكم',
    'tls_require_pq_help':
        'يُسمح باستخدام X25519MLKEM768 فقط. قد يتعذر الاتصال ببعض الخوادم.',
    'tls_last_exchange': 'آخر تبادل لمفاتيح TLS',
    'tls_fingerprint': 'بصمة TLS',
    'tls_fingerprint_help': 'تُطبّق على HTTP/2 وHTTP/3 وL4 عند الاتصال التالي.',
    'tls_fingerprint_unsupported':
        'اختيار بصمة TLS غير متاح في هذا الإصدار. حدّث Usque لتغييرها.',
  },
  'de': {
    "masque_connections": "Multiplex-Verbindungen für MASQUE",
    "masque_connections_help":
        "1–{max}, Standard: 1. Änderungen verbinden neu.",
    "masque_connections_unsupported":
        "Usque aktualisieren, um mehrere MASQUE-Verbindungen einzustellen.",
    'device_p384': 'P-384-Geräteschlüssel (experimentell)',
    'device_p384_help':
        'Verwendet für diese Registrierung P-384 statt P-256. Die offizielle WARP-App lehnt den Schlüssel möglicherweise ab.',
    'device_p384_unsupported':
        'Aktualisiere Usque, um einen P-384-Schlüssel zu registrieren.',
    'tls_require_pq': 'Post-Quanten-Schlüsselaustausch erzwingen',
    'tls_require_pq_help':
        'Nur X25519MLKEM768 zulassen. Einige Server sind dann möglicherweise nicht erreichbar.',
    'tls_last_exchange': 'Letzter TLS-Schlüsselaustausch',
    'tls_fingerprint': 'TLS-Fingerabdruck',
    'tls_fingerprint_help':
        'Gilt ab der nächsten Verbindung für HTTP/2, HTTP/3 und L4.',
    'tls_fingerprint_unsupported':
        'Diese Version unterstützt keine TLS-Fingerabdruckauswahl. Aktualisiere Usque, um sie zu ändern.',
  },
  'id': {
    "masque_connections": "Jumlah koneksi multipleks MASQUE",
    "masque_connections_help": "1–{max}, bawaan 1. Perubahan menyambung ulang.",
    "masque_connections_unsupported":
        "Perbarui Usque untuk mengatur beberapa koneksi MASQUE.",
    'device_p384': 'Kunci perangkat P-384 (eksperimental)',
    'device_p384_help':
        'Gunakan P-384 sebagai pengganti P-256 untuk pendaftaran ini. Aplikasi WARP resmi mungkin menolaknya.',
    'device_p384_unsupported': 'Perbarui Usque untuk mendaftarkan kunci P-384.',
    'tls_require_pq': 'Wajibkan pertukaran kunci pascakuantum',
    'tls_require_pq_help':
        'Hanya izinkan X25519MLKEM768. Beberapa server mungkin tidak dapat dijangkau.',
    'tls_last_exchange': 'Pertukaran kunci TLS terakhir',
    'tls_fingerprint': 'Sidik jari TLS',
    'tls_fingerprint_help':
        'Berlaku untuk HTTP/2, HTTP/3, dan L4 pada koneksi berikutnya.',
    'tls_fingerprint_unsupported':
        'Pemilihan sidik jari TLS tidak tersedia pada versi ini. Perbarui Usque untuk mengubahnya.',
  },
  'it': {
    "masque_connections": "Connessioni multiplexate MASQUE",
    "masque_connections_help":
        "1–{max}, predefinito: 1. La modifica riconnette.",
    "masque_connections_unsupported":
        "Aggiorna Usque per configurare più connessioni MASQUE.",
    'device_p384': 'Chiave dispositivo P-384 (sperimentale)',
    'device_p384_help':
        'Usa P-384 al posto di P-256 per questa registrazione. Il client WARP ufficiale potrebbe rifiutarla.',
    'device_p384_unsupported':
        'Aggiorna Usque per registrare una chiave P-384.',
    'tls_require_pq': 'Richiedi scambio di chiavi post-quantistico',
    'tls_require_pq_help':
        'Consenti solo X25519MLKEM768. Alcuni server potrebbero risultare irraggiungibili.',
    'tls_last_exchange': 'Ultimo scambio di chiavi TLS',
    'tls_fingerprint': 'Impronta TLS',
    'tls_fingerprint_help':
        'Si applica a HTTP/2, HTTP/3 e L4 alla prossima connessione.',
    'tls_fingerprint_unsupported':
        'Questa versione non consente di scegliere l’impronta TLS. Aggiorna Usque per modificarla.',
  },
  'pl': {
    "masque_connections": "Multipleksowane połączenia MASQUE",
    "masque_connections_help": "1–{max}, domyślnie 1. Zmiana łączy ponownie.",
    "masque_connections_unsupported":
        "Zaktualizuj Usque, aby skonfigurować wiele połączeń MASQUE.",
    'device_p384': 'Klucz urządzenia P-384 (eksperymentalny)',
    'device_p384_help':
        'Użyj P-384 zamiast P-256 podczas tej rejestracji. Oficjalny klient WARP może odrzucić ten klucz.',
    'device_p384_unsupported':
        'Zaktualizuj Usque, aby zarejestrować klucz P-384.',
    'tls_require_pq': 'Wymagaj postkwantowej wymiany kluczy',
    'tls_require_pq_help':
        'Dozwolony jest tylko X25519MLKEM768. Niektóre serwery mogą być niedostępne.',
    'tls_last_exchange': 'Ostatnia wymiana kluczy TLS',
    'tls_fingerprint': 'Odcisk TLS',
    'tls_fingerprint_help':
        'Dotyczy HTTP/2, HTTP/3 i L4 przy następnym połączeniu.',
    'tls_fingerprint_unsupported':
        'Ta wersja nie obsługuje wyboru odcisku TLS. Zaktualizuj Usque, aby go zmienić.',
  },
  'th': {
    "masque_connections": "จำนวนการเชื่อมต่อมัลติเพล็กซ์ MASQUE",
    "masque_connections_help": "1–{max} ค่าเริ่มต้น 1 เปลี่ยนแล้วเชื่อมต่อใหม่",
    "masque_connections_unsupported":
        "อัปเดต Usque เพื่อตั้งค่าการเชื่อมต่อ MASQUE หลายรายการ",
    'device_p384': 'กุญแจอุปกรณ์ P-384 (ทดลอง)',
    'device_p384_help':
        'ใช้ P-384 แทน P-256 ในการลงทะเบียนครั้งนี้ แอป WARP อย่างเป็นทางการอาจไม่รองรับ',
    'device_p384_unsupported': 'อัปเดต Usque เพื่อลงทะเบียนกุญแจ P-384',
    'tls_require_pq': 'บังคับใช้การแลกเปลี่ยนกุญแจหลังยุคควอนตัม',
    'tls_require_pq_help':
        'อนุญาตเฉพาะ X25519MLKEM768 อาจเชื่อมต่อบางเซิร์ฟเวอร์ไม่ได้',
    'tls_last_exchange': 'การแลกเปลี่ยนกุญแจ TLS ล่าสุด',
    'tls_fingerprint': 'ลายนิ้วมือ TLS',
    'tls_fingerprint_help':
        'ใช้กับ HTTP/2, HTTP/3 และ L4 ในการเชื่อมต่อครั้งถัดไป',
    'tls_fingerprint_unsupported':
        'เวอร์ชันนี้ไม่รองรับการเลือกลายนิ้วมือ TLS โปรดอัปเดต Usque เพื่อเปลี่ยนค่า',
  },
  'uk': {
    "masque_connections": "Мультиплексовані з’єднання MASQUE",
    "masque_connections_help": "1–{max}, типово 1. Зміна перепідключає.",
    "masque_connections_unsupported":
        "Оновіть Usque, щоб налаштувати кілька з’єднань MASQUE.",
    'device_p384': 'Ключ пристрою P-384 (експериментально)',
    'device_p384_help':
        'Для цієї реєстрації використовується P-384 замість P-256. Офіційний клієнт WARP може відхилити ключ.',
    'device_p384_unsupported': 'Оновіть Usque, щоб зареєструвати ключ P-384.',
    'tls_require_pq': 'Вимагати постквантового обміну ключами',
    'tls_require_pq_help':
        'Дозволено лише X25519MLKEM768. Деякі сервери можуть стати недоступними.',
    'tls_last_exchange': 'Останній обмін ключами TLS',
    'tls_fingerprint': 'Відбиток TLS',
    'tls_fingerprint_help':
        'Застосовується до HTTP/2, HTTP/3 і L4 під час наступного підключення.',
    'tls_fingerprint_unsupported':
        'Ця версія не підтримує вибір відбитка TLS. Оновіть Usque, щоб змінити його.',
  },
  'vi': {
    "masque_connections": "Số kết nối ghép kênh MASQUE",
    "masque_connections_help": "1–{max}, mặc định 1. Đổi sẽ kết nối lại.",
    "masque_connections_unsupported":
        "Cập nhật Usque để thiết lập nhiều kết nối MASQUE.",
    'device_p384': 'Khóa thiết bị P-384 (thử nghiệm)',
    'device_p384_help':
        'Dùng P-384 thay cho P-256 khi đăng ký lần này. Ứng dụng WARP chính thức có thể từ chối khóa này.',
    'device_p384_unsupported': 'Cập nhật Usque để đăng ký khóa P-384.',
    'tls_require_pq': 'Yêu cầu trao đổi khóa hậu lượng tử',
    'tls_require_pq_help':
        'Chỉ cho phép X25519MLKEM768. Một số máy chủ có thể không kết nối được.',
    'tls_last_exchange': 'Lần trao đổi khóa TLS gần nhất',
    'tls_fingerprint': 'Dấu vân tay TLS',
    'tls_fingerprint_help':
        'Áp dụng cho HTTP/2, HTTP/3 và L4 ở lần kết nối tiếp theo.',
    'tls_fingerprint_unsupported':
        'Phiên bản này không hỗ trợ chọn dấu vân tay TLS. Hãy cập nhật Usque để thay đổi.',
  },
};
