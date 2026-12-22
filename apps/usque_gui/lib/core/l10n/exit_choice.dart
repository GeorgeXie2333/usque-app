// Copy shared by the exit picker, the VPN Gate country mode and Home. Locale
// identifiers match the other catalogs.
const kExitChoiceCatalogs = <String, Map<String, String>>{
  'en': {
    'exit_chain_notice':
        "The selected node relays your traffic. Its operator can see the addresses you visit and any unencrypted content.",
    'exit_switch_connected': "Choosing reconnects right away.",
    'exit_nodes_count': "Nodes: {n}",
    'exit_manage_chain': "Manage chain proxy",
    'exit_add_profile': "Add a configuration",
    'exit_gate_country_hint':
        "Starts with the nodes that passed a test most recently. If one cannot connect, the next is used.",
    'exit_connecting_node': "Connecting to node {n} of {max}",
    'exit_unconfirmed': "Exit location not confirmed",
    'exit_change': "Choose another exit",
    'exit_gate_no_nodes':
        "No VPN Gate node is available in this country. Choose another country or exit.",
  },
  'zh_CN': {
    'exit_chain_notice': "流量将由所选节点转发，节点运营者可以看到你访问的地址和未加密的内容。",
    'exit_switch_connected': "选择后会立即重新连接。",
    'exit_nodes_count': "{n} 个节点",
    'exit_manage_chain': "管理链式代理",
    'exit_add_profile': "添加配置",
    'exit_gate_country_hint': "优先使用最近实测成功的节点，连接失败时自动切换到下一个。",
    'exit_connecting_node': "正在连接节点 {n}/{max}",
    'exit_unconfirmed': "出口位置未确认",
    'exit_change': "更换出口",
    'exit_gate_no_nodes': "该国家暂无可用的 VPN Gate 节点，请选择其他国家或出口。",
  },
  'zh_TW': {
    'exit_chain_notice': "流量將由所選節點轉送，節點營運者可以看到你造訪的位址和未加密的內容。",
    'exit_switch_connected': "選擇後會立即重新連線。",
    'exit_nodes_count': "{n} 個節點",
    'exit_manage_chain': "管理鏈式代理",
    'exit_add_profile': "新增設定",
    'exit_gate_country_hint': "優先使用最近實測成功的節點，連線失敗時自動切換到下一個。",
    'exit_connecting_node': "正在連線節點 {n}/{max}",
    'exit_unconfirmed': "出口位置未確認",
    'exit_change': "更換出口",
    'exit_gate_no_nodes': "此國家目前沒有可用的 VPN Gate 節點，請選擇其他國家或出口。",
  },
  'zh_HK': {
    'exit_chain_notice': "流量將由所選節點轉發，節點營運者可以看到你瀏覽的地址和未加密的內容。",
    'exit_switch_connected': "選擇後會立即重新連線。",
    'exit_nodes_count': "{n} 個節點",
    'exit_manage_chain': "管理鏈式代理",
    'exit_add_profile': "新增設定",
    'exit_gate_country_hint': "優先使用最近實測成功的節點，連線失敗時自動切換到下一個。",
    'exit_connecting_node': "正在連線節點 {n}/{max}",
    'exit_unconfirmed': "出口位置未確認",
    'exit_change': "更換出口",
    'exit_gate_no_nodes': "此國家暫時沒有可用的 VPN Gate 節點，請選擇其他國家或出口。",
  },
  'ja': {
    'exit_chain_notice':
        "通信は選択したノードを経由します。ノードの運営者は、アクセス先のアドレスと暗号化されていない内容を見ることができます。",
    'exit_switch_connected': "選択するとすぐに再接続します。",
    'exit_nodes_count': "ノード {n} 台",
    'exit_manage_chain': "チェーンプロキシを管理",
    'exit_add_profile': "設定を追加",
    'exit_gate_country_hint': "直近のテストに成功したノードから使用し、接続できない場合は次のノードに切り替えます。",
    'exit_connecting_node': "ノードに接続中 {n}/{max}",
    'exit_unconfirmed': "出口の場所は未確認",
    'exit_change': "別の出口を選択",
    'exit_gate_no_nodes': "この国で利用できる VPN Gate ノードがありません。別の国または出口を選択してください。",
  },
  'ko': {
    'exit_chain_notice':
        "선택한 노드가 트래픽을 중계합니다. 노드 운영자는 접속하는 주소와 암호화되지 않은 내용을 볼 수 있습니다.",
    'exit_switch_connected': "선택하면 바로 다시 연결합니다.",
    'exit_nodes_count': "노드 {n}개",
    'exit_manage_chain': "체인 프록시 관리",
    'exit_add_profile': "구성 추가",
    'exit_gate_country_hint':
        "가장 최근 테스트에 성공한 노드부터 사용하고, 연결할 수 없으면 다음 노드로 바꿉니다.",
    'exit_connecting_node': "노드 연결 중 {n}/{max}",
    'exit_unconfirmed': "출구 위치 미확인",
    'exit_change': "다른 출구 선택",
    'exit_gate_no_nodes':
        "이 국가에서 사용할 수 있는 VPN Gate 노드가 없습니다. 다른 국가나 출구를 선택하세요.",
  },
  'es': {
    'exit_chain_notice':
        "El nodo elegido retransmite tu tráfico. Su operador puede ver las direcciones que visitas y el contenido sin cifrar.",
    'exit_switch_connected': "Al elegir, se vuelve a conectar de inmediato.",
    'exit_nodes_count': "Nodos: {n}",
    'exit_manage_chain': "Administrar proxy en cadena",
    'exit_add_profile': "Añadir configuración",
    'exit_gate_country_hint':
        "Empieza por los nodos que superaron una prueba más recientemente. Si uno no conecta, se usa el siguiente.",
    'exit_connecting_node': "Conectando al nodo {n} de {max}",
    'exit_unconfirmed': "Ubicación de salida sin confirmar",
    'exit_change': "Elegir otra salida",
    'exit_gate_no_nodes':
        "No hay nodos de VPN Gate disponibles en este país. Elige otro país u otra salida.",
  },
  'pt': {
    'exit_chain_notice':
        "O nó escolhido retransmite seu tráfego. O operador dele pode ver os endereços que você acessa e o conteúdo não criptografado.",
    'exit_switch_connected': "Ao escolher, a reconexão é imediata.",
    'exit_nodes_count': "Nós: {n}",
    'exit_manage_chain': "Gerenciar proxy em cadeia",
    'exit_add_profile': "Adicionar configuração",
    'exit_gate_country_hint':
        "Começa pelos nós aprovados em teste mais recentemente. Se um não conectar, o próximo é usado.",
    'exit_connecting_node': "Conectando ao nó {n} de {max}",
    'exit_unconfirmed': "Local da saída não confirmado",
    'exit_change': "Escolher outra saída",
    'exit_gate_no_nodes':
        "Nenhum nó do VPN Gate está disponível neste país. Escolha outro país ou outra saída.",
  },
  'fr': {
    'exit_chain_notice':
        "Le nœud choisi relaie votre trafic. Son opérateur peut voir les adresses que vous consultez et le contenu non chiffré.",
    'exit_switch_connected': "Le choix entraîne une reconnexion immédiate.",
    'exit_nodes_count': "Nœuds : {n}",
    'exit_manage_chain': "Gérer le proxy en chaîne",
    'exit_add_profile': "Ajouter une configuration",
    'exit_gate_country_hint':
        "Commence par les nœuds testés avec succès le plus récemment. Si l’un ne se connecte pas, le suivant est utilisé.",
    'exit_connecting_node': "Connexion au nœud {n} sur {max}",
    'exit_unconfirmed': "Emplacement de sortie non confirmé",
    'exit_change': "Choisir une autre sortie",
    'exit_gate_no_nodes':
        "Aucun nœud VPN Gate n’est disponible dans ce pays. Choisissez un autre pays ou une autre sortie.",
  },
  'nl': {
    'exit_chain_notice':
        "Het gekozen knooppunt stuurt je verkeer door. De beheerder kan zien welke adressen je bezoekt en welke inhoud niet versleuteld is.",
    'exit_switch_connected': "Na je keuze wordt direct opnieuw verbonden.",
    'exit_nodes_count': "Knooppunten: {n}",
    'exit_manage_chain': "Ketenproxy beheren",
    'exit_add_profile': "Configuratie toevoegen",
    'exit_gate_country_hint':
        "Begint met de knooppunten die het laatst een test doorstonden. Lukt verbinden niet, dan volgt het volgende.",
    'exit_connecting_node': "Verbinden met knooppunt {n} van {max}",
    'exit_unconfirmed': "Uitgangslocatie niet bevestigd",
    'exit_change': "Andere uitgang kiezen",
    'exit_gate_no_nodes':
        "Er is geen VPN Gate-knooppunt beschikbaar in dit land. Kies een ander land of een andere uitgang.",
  },
  'tr': {
    'exit_chain_notice':
        "Trafiğiniz seçilen düğüm üzerinden iletilir. Düğümü işleten, ziyaret ettiğiniz adresleri ve şifrelenmemiş içeriği görebilir.",
    'exit_switch_connected': "Seçim yapınca hemen yeniden bağlanılır.",
    'exit_nodes_count': "Düğüm: {n}",
    'exit_manage_chain': "Zincir proxy'yi yönet",
    'exit_add_profile': "Yapılandırma ekle",
    'exit_gate_country_hint':
        "Testi en son geçen düğümlerden başlar. Biri bağlanamazsa sıradaki kullanılır.",
    'exit_connecting_node': "Düğüme bağlanılıyor: {n}/{max}",
    'exit_unconfirmed': "Çıkış konumu doğrulanmadı",
    'exit_change': "Başka bir çıkış seç",
    'exit_gate_no_nodes':
        "Bu ülkede kullanılabilir VPN Gate düğümü yok. Başka bir ülke veya çıkış seçin.",
  },
  'ru': {
    'exit_chain_notice':
        "Трафик передаётся через выбранный узел. Его владелец видит адреса, которые вы посещаете, и незашифрованные данные.",
    'exit_switch_connected': "После выбора сразу выполняется переподключение.",
    'exit_nodes_count': "Узлов: {n}",
    'exit_manage_chain': "Управление цепным прокси",
    'exit_add_profile': "Добавить конфигурацию",
    'exit_gate_country_hint':
        "Сначала используются узлы, недавно прошедшие проверку. Если узел не подключается, берётся следующий.",
    'exit_connecting_node': "Подключение к узлу {n} из {max}",
    'exit_unconfirmed': "Местоположение выхода не подтверждено",
    'exit_change': "Выбрать другой выход",
    'exit_gate_no_nodes':
        "В этой стране нет доступных узлов VPN Gate. Выберите другую страну или другой выход.",
  },
  'de': {
    'exit_chain_notice':
        "Der gewählte Knoten leitet deinen Datenverkehr weiter. Sein Betreiber kann die besuchten Adressen und unverschlüsselte Inhalte sehen.",
    'exit_switch_connected': "Nach der Auswahl wird sofort neu verbunden.",
    'exit_nodes_count': "Knoten: {n}",
    'exit_manage_chain': "Kettenproxy verwalten",
    'exit_add_profile': "Konfiguration hinzufügen",
    'exit_gate_country_hint':
        "Beginnt mit den zuletzt erfolgreich getesteten Knoten. Lässt sich einer nicht verbinden, folgt der nächste.",
    'exit_connecting_node': "Verbindung zu Knoten {n} von {max}",
    'exit_unconfirmed': "Ausgangsstandort nicht bestätigt",
    'exit_change': "Anderen Ausgang wählen",
    'exit_gate_no_nodes':
        "In diesem Land ist kein VPN-Gate-Knoten verfügbar. Wähle ein anderes Land oder einen anderen Ausgang.",
  },
  'fa': {
    'exit_chain_notice':
        "گره انتخاب‌شده ترافیک شما را عبور می‌دهد. گرداننده آن می‌تواند نشانی‌هایی را که باز می‌کنید و محتوای رمزنگاری‌نشده را ببیند.",
    'exit_switch_connected': "با انتخاب، بی‌درنگ دوباره متصل می‌شود.",
    'exit_nodes_count': "گره‌ها: {n}",
    'exit_manage_chain': "مدیریت پروکسی زنجیره‌ای",
    'exit_add_profile': "افزودن پیکربندی",
    'exit_gate_country_hint':
        "از گره‌هایی شروع می‌کند که تازه‌ترین آزمون موفق را داشته‌اند. اگر یکی وصل نشود، بعدی استفاده می‌شود.",
    'exit_connecting_node': "در حال اتصال به گره {n} از {max}",
    'exit_unconfirmed': "مکان خروجی تأیید نشده است",
    'exit_change': "انتخاب خروجی دیگر",
    'exit_gate_no_nodes':
        "هیچ گره VPN Gate در این کشور در دسترس نیست. کشور یا خروجی دیگری انتخاب کنید.",
  },
  'ar': {
    'exit_chain_notice':
        "تمر بياناتك عبر العقدة المختارة. يستطيع مشغلها رؤية العناوين التي تزورها وأي محتوى غير مشفر.",
    'exit_switch_connected': "يُعاد الاتصال فور الاختيار.",
    'exit_nodes_count': "العقد: {n}",
    'exit_manage_chain': "إدارة الوكيل المتسلسل",
    'exit_add_profile': "إضافة إعداد",
    'exit_gate_country_hint':
        "يبدأ بالعقد التي اجتازت أحدث اختبار. إذا تعذر الاتصال بإحداها، تُستخدم التالية.",
    'exit_connecting_node': "جارٍ الاتصال بالعقدة {n} من {max}",
    'exit_unconfirmed': "موقع المخرج غير مؤكد",
    'exit_change': "اختيار مخرج آخر",
    'exit_gate_no_nodes':
        "لا توجد عقدة VPN Gate متاحة في هذا البلد. اختر بلدًا أو مخرجًا آخر.",
  },
  'id': {
    'exit_chain_notice':
        "Simpul yang dipilih meneruskan lalu lintas Anda. Operatornya dapat melihat alamat yang Anda kunjungi dan konten yang tidak terenkripsi.",
    'exit_switch_connected':
        "Setelah dipilih, koneksi langsung disambung ulang.",
    'exit_nodes_count': "Simpul: {n}",
    'exit_manage_chain': "Kelola proksi berantai",
    'exit_add_profile': "Tambah konfigurasi",
    'exit_gate_country_hint':
        "Dimulai dari simpul yang terakhir lulus pengujian. Jika satu gagal terhubung, simpul berikutnya digunakan.",
    'exit_connecting_node': "Menghubungkan ke simpul {n} dari {max}",
    'exit_unconfirmed': "Lokasi titik keluar belum dikonfirmasi",
    'exit_change': "Pilih titik keluar lain",
    'exit_gate_no_nodes':
        "Tidak ada simpul VPN Gate yang tersedia di negara ini. Pilih negara atau titik keluar lain.",
  },
  'it': {
    'exit_chain_notice':
        "Il nodo scelto inoltra il tuo traffico. Il gestore può vedere gli indirizzi che visiti e i contenuti non cifrati.",
    'exit_switch_connected': "La scelta avvia subito la riconnessione.",
    'exit_nodes_count': "Nodi: {n}",
    'exit_manage_chain': "Gestisci proxy a catena",
    'exit_add_profile': "Aggiungi configurazione",
    'exit_gate_country_hint':
        "Inizia dai nodi che hanno superato un test più di recente. Se uno non si connette, si passa al successivo.",
    'exit_connecting_node': "Connessione al nodo {n} di {max}",
    'exit_unconfirmed': "Posizione di uscita non confermata",
    'exit_change': "Scegli un'altra uscita",
    'exit_gate_no_nodes':
        "Nessun nodo VPN Gate disponibile in questo Paese. Scegli un altro Paese o un'altra uscita.",
  },
  'pl': {
    'exit_chain_notice':
        "Wybrany węzeł przekazuje Twój ruch. Jego operator widzi odwiedzane adresy i niezaszyfrowaną treść.",
    'exit_switch_connected':
        "Po wybraniu połączenie zostanie od razu wznowione.",
    'exit_nodes_count': "Węzły: {n}",
    'exit_manage_chain': "Zarządzaj proxy łańcuchowym",
    'exit_add_profile': "Dodaj konfigurację",
    'exit_gate_country_hint':
        "Zaczyna od węzłów, które ostatnio przeszły test. Jeśli któryś się nie połączy, używany jest następny.",
    'exit_connecting_node': "Łączenie z węzłem {n} z {max}",
    'exit_unconfirmed': "Lokalizacja wyjścia niepotwierdzona",
    'exit_change': "Wybierz inne wyjście",
    'exit_gate_no_nodes':
        "W tym kraju nie ma dostępnego węzła VPN Gate. Wybierz inny kraj lub wyjście.",
  },
  'th': {
    'exit_chain_notice':
        "โหนดที่เลือกจะส่งต่อทราฟฟิกของคุณ ผู้ดูแลโหนดมองเห็นที่อยู่ที่คุณเข้าชมและเนื้อหาที่ไม่ได้เข้ารหัส",
    'exit_switch_connected': "เมื่อเลือกแล้วจะเชื่อมต่อใหม่ทันที",
    'exit_nodes_count': "โหนด: {n}",
    'exit_manage_chain': "จัดการพร็อกซีแบบลูกโซ่",
    'exit_add_profile': "เพิ่มการกำหนดค่า",
    'exit_gate_country_hint':
        "เริ่มจากโหนดที่ผ่านการทดสอบล่าสุด หากเชื่อมต่อไม่ได้จะใช้โหนดถัดไป",
    'exit_connecting_node': "กำลังเชื่อมต่อโหนด {n} จาก {max}",
    'exit_unconfirmed': "ยังไม่ยืนยันตำแหน่งจุดขาออก",
    'exit_change': "เลือกจุดขาออกอื่น",
    'exit_gate_no_nodes':
        "ไม่มีโหนด VPN Gate ที่ใช้ได้ในประเทศนี้ เลือกประเทศหรือจุดขาออกอื่น",
  },
  'uk': {
    'exit_chain_notice':
        "Трафік передається через вибраний вузол. Його власник бачить адреси, які ви відвідуєте, і незашифровані дані.",
    'exit_switch_connected': "Після вибору одразу виконується перепідключення.",
    'exit_nodes_count': "Вузлів: {n}",
    'exit_manage_chain': "Керувати ланцюговим проксі",
    'exit_add_profile': "Додати конфігурацію",
    'exit_gate_country_hint':
        "Спершу використовуються вузли, що нещодавно пройшли перевірку. Якщо вузол не під’єднується, береться наступний.",
    'exit_connecting_node': "Під’єднання до вузла {n} з {max}",
    'exit_unconfirmed': "Розташування виходу не підтверджено",
    'exit_change': "Вибрати інший вихід",
    'exit_gate_no_nodes':
        "У цій країні немає доступних вузлів VPN Gate. Виберіть іншу країну або інший вихід.",
  },
  'vi': {
    'exit_chain_notice':
        "Nút đã chọn chuyển tiếp lưu lượng của bạn. Người vận hành nút có thể thấy các địa chỉ bạn truy cập và nội dung không được mã hóa.",
    'exit_switch_connected': "Chọn xong sẽ kết nối lại ngay.",
    'exit_nodes_count': "Nút: {n}",
    'exit_manage_chain': "Quản lý proxy chuỗi",
    'exit_add_profile': "Thêm cấu hình",
    'exit_gate_country_hint':
        "Bắt đầu từ các nút vượt qua bài kiểm tra gần đây nhất. Nếu một nút không kết nối được, nút tiếp theo sẽ được dùng.",
    'exit_connecting_node': "Đang kết nối nút {n}/{max}",
    'exit_unconfirmed': "Chưa xác nhận vị trí đầu ra",
    'exit_change': "Chọn đầu ra khác",
    'exit_gate_no_nodes':
        "Không có nút VPN Gate nào khả dụng tại quốc gia này. Hãy chọn quốc gia hoặc đầu ra khác.",
  },
};
