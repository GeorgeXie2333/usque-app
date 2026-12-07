// Importing and exporting an upstream usque config.json. Error messages are
// fixed text; never interpolate file contents or backend diagnostics. The only
// placeholder, {scene}, is the name of the scene an import saved, which comes
// from the account name rather than from the file.
const kConfigTransferCatalogs = <String, Map<String, String>>{
  'en': {
    'cfg_import_title': "Import config.json",
    'cfg_import_subtitle':
        "Use an account file made by usque or another Usque app.",
    'cfg_relogin_title': "Sign in again",
    'cfg_choose_file': "Choose config.json…",
    'cfg_change_file': "Choose another file…",
    'cfg_file_selected': "Selected file:",
    'cfg_file_none': "No file chosen.",
    'cfg_zero_trust_switch': "This is an organization (Zero Trust) account",
    'cfg_zero_trust_switch_hint':
        "Files from upstream usque do not say whether the account belongs to an organization. Files exported by this app do.",
    'cfg_note_consumer':
        "Custom endpoint addresses in the file are saved as a new scene bound to this account. The endpoint settings of your accounts do not change. Only import a file from a source you trust.",
    'cfg_note_zero_trust':
        "The endpoint addresses in the file are applied to this organization account only, without checking that they belong to Cloudflare. Only import a file from a source you trust.",
    'cfg_export_title': "Export config.json?",
    'cfg_export_body':
        "The file holds this account's private key and access token in plain text, in the format upstream usque reads, together with the endpoint addresses. Anyone who has it can use the account, so keep it private.",
    'cfg_export_body_zero_trust':
        "The file holds this device's organization-issued credentials in plain text, in the format upstream usque reads, together with the endpoint addresses. Anyone who has it can use the device. Removing the account here does not revoke it: ask your administrator to remove the device in the Zero Trust dashboard.",
    'cfg_export_action': "Export",
    'cfg_err_invalid':
        "This is not a usable usque config.json. It needs the account keys, the endpoint public key, an ID, an access token and both addresses.",
    'cfg_err_too_large':
        "The file is too large to be a config.json (the limit is 32 KiB).",
    'cfg_err_team_required': "Enter the organization team name for this file.",
    'cfg_err_zero_trust_endpoint':
        "An organization config.json must contain both endpoint_v4 and endpoint_v6.",
    'cfg_err_rejected':
        "Cloudflare rejected the credentials in this file. The device may have been removed.",
    'cfg_err_exists':
        "This account already has working sign-in information, so the file was not imported. Add a new account instead.",
    'cfg_err_unavailable': "This version cannot import a config.json.",
    'cfg_err_picker': "The file picker is unavailable or already open.",
    'cfg_err_read_failed': "The file could not be read.",
    'cfg_err_file_required': "Choose a config.json first.",
    'cfg_err_provider_mismatch':
        "The file's account type does not match this account. A WARP account and an organization account cannot replace each other.",
    'cfg_scene_library_full':
        "The scene library is full, so the file's endpoint addresses will not be saved as a scene. The account is still imported.",
    'cfg_scene_saved':
        "The file's endpoint addresses were saved as the scene “{scene}”.",
    'identity_provider_change_unsupported':
        "An account's type cannot be changed. A WARP account and an organization account cannot replace each other.",
  },
  'zh_CN': {
    'cfg_import_title': "导入 config.json",
    'cfg_import_subtitle': "使用 usque 或其他 Usque 应用生成的账号文件。",
    'cfg_relogin_title': "重新登录",
    'cfg_choose_file': "选择 config.json…",
    'cfg_change_file': "选择其他文件…",
    'cfg_file_selected': "已选文件：",
    'cfg_file_none': "尚未选择文件。",
    'cfg_zero_trust_switch': "这是组织（Zero Trust）账号",
    'cfg_zero_trust_switch_hint': "上游 usque 生成的文件不会标明账号是否属于组织；本应用导出的文件会标明。",
    'cfg_note_consumer': "文件中的自定义端点地址会保存为绑定此账号的新场景，各账号的端点设置不会改变。请只导入来源可信的文件。",
    'cfg_note_zero_trust':
        "文件中的端点地址只应用于此组织账号，且不会检查它们是否属于 Cloudflare。请只导入来源可信的文件。",
    'cfg_export_title': "导出 config.json？",
    'cfg_export_body':
        "该文件以明文保存此账号的私钥和访问令牌（格式与上游 usque 一致），并附带端点地址。任何拿到它的人都可以使用此账号，请妥善保管。",
    'cfg_export_body_zero_trust':
        "该文件以明文保存此设备由组织签发的凭据（格式与上游 usque 一致），并附带端点地址。任何拿到它的人都可以使用此设备。在此删除账号并不会吊销该设备，请联系管理员在 Zero Trust 后台移除设备。",
    'cfg_export_action': "导出",
    'cfg_err_invalid': "这不是可用的 usque config.json。文件必须包含账号密钥、端点公钥、ID、访问令牌和两个地址。",
    'cfg_err_too_large': "文件过大，不是有效的 config.json（上限为 32 KiB）。",
    'cfg_err_team_required': "请输入此文件所属的组织团队名称。",
    'cfg_err_zero_trust_endpoint':
        "组织账号的 config.json 必须同时包含 endpoint_v4 和 endpoint_v6。",
    'cfg_err_rejected': "Cloudflare 拒绝了此文件中的凭据，该设备可能已被移除。",
    'cfg_err_exists': "此账号已有可用的 WARP 登录信息，因此未导入该文件。请改为添加新账号。",
    'cfg_err_unavailable': "当前版本无法导入 config.json。",
    'cfg_err_picker': "文件选择器不可用，或已经打开。",
    'cfg_err_read_failed': "无法读取该文件。",
    'cfg_err_file_required': "请先选择 config.json。",
    'cfg_err_provider_mismatch': "文件的账号类型与此账号不一致。WARP 账号与组织账号不能互相替换。",
    'cfg_scene_library_full': "场景库已满，文件中的端点地址不会保存为场景，账号仍会照常导入。",
    'cfg_scene_saved': "文件中的端点地址已保存为场景“{scene}”。",
    'identity_provider_change_unsupported': "账号类型无法更改。WARP 账号与组织账号不能互相替换。",
  },
  'zh_TW': {
    'cfg_import_title': "匯入 config.json",
    'cfg_import_subtitle': "使用 usque 或其他 Usque 應用程式產生的帳號檔案。",
    'cfg_relogin_title': "重新登入",
    'cfg_choose_file': "選擇 config.json…",
    'cfg_change_file': "選擇其他檔案…",
    'cfg_file_selected': "已選檔案：",
    'cfg_file_none': "尚未選擇檔案。",
    'cfg_zero_trust_switch': "這是組織（Zero Trust）帳號",
    'cfg_zero_trust_switch_hint': "上游 usque 產生的檔案不會標明帳號是否屬於組織；本應用程式匯出的檔案會標明。",
    'cfg_note_consumer': "檔案中的自訂端點位址會儲存為綁定此帳號的新情境，各帳號的端點設定不會改變。請只匯入來源可信的檔案。",
    'cfg_note_zero_trust':
        "檔案中的端點位址只會套用於此組織帳號，且不會檢查它們是否屬於 Cloudflare。請只匯入來源可信的檔案。",
    'cfg_export_title': "匯出 config.json？",
    'cfg_export_body':
        "此檔案會以純文字儲存此帳號的私密金鑰與存取權杖（格式與上游 usque 相同），並附帶端點位址。任何取得它的人都能使用此帳號，請妥善保管。",
    'cfg_export_body_zero_trust':
        "此檔案會以純文字儲存此裝置由組織核發的憑證（格式與上游 usque 相同），並附帶端點位址。任何取得它的人都能使用此裝置。在此刪除帳號並不會撤銷該裝置，請聯絡管理員在 Zero Trust 後台移除裝置。",
    'cfg_export_action': "匯出",
    'cfg_err_invalid':
        "這不是可用的 usque config.json。檔案必須包含帳號金鑰、端點公開金鑰、ID、存取權杖與兩個位址。",
    'cfg_err_too_large': "檔案過大，不是有效的 config.json（上限為 32 KiB）。",
    'cfg_err_team_required': "請輸入此檔案所屬的組織團隊名稱。",
    'cfg_err_zero_trust_endpoint':
        "組織帳號的 config.json 必須同時包含 endpoint_v4 與 endpoint_v6。",
    'cfg_err_rejected': "Cloudflare 拒絕了此檔案中的憑證，該裝置可能已被移除。",
    'cfg_err_exists': "此帳號已有可用的 WARP 登入資訊，因此未匯入該檔案。請改為新增帳號。",
    'cfg_err_unavailable': "目前版本無法匯入 config.json。",
    'cfg_err_picker': "檔案選擇器無法使用，或已經開啟。",
    'cfg_err_read_failed': "無法讀取該檔案。",
    'cfg_err_file_required': "請先選擇 config.json。",
    'cfg_err_provider_mismatch': "檔案的帳號類型與此帳號不一致。WARP 帳號與組織帳號無法互相取代。",
    'cfg_scene_library_full': "情境庫已滿，檔案中的端點位址不會儲存為情境，帳號仍會照常匯入。",
    'cfg_scene_saved': "檔案中的端點位址已儲存為情境「{scene}」。",
    'identity_provider_change_unsupported': "帳號類型無法變更。WARP 帳號與組織帳號無法互相取代。",
  },
  'zh_HK': {
    'cfg_import_title': "匯入 config.json",
    'cfg_import_subtitle': "使用 usque 或其他 Usque 應用程式產生的帳戶檔案。",
    'cfg_relogin_title': "重新登入",
    'cfg_choose_file': "選擇 config.json…",
    'cfg_change_file': "選擇其他檔案…",
    'cfg_file_selected': "已選檔案：",
    'cfg_file_none': "尚未選擇檔案。",
    'cfg_zero_trust_switch': "這是組織（Zero Trust）帳戶",
    'cfg_zero_trust_switch_hint': "上游 usque 產生的檔案不會註明帳戶是否屬於組織；本應用程式匯出的檔案會註明。",
    'cfg_note_consumer': "檔案中的自訂端點位址會儲存為綁定此帳戶的新情境，各帳戶的端點設定不會改變。請只匯入來源可信的檔案。",
    'cfg_note_zero_trust':
        "檔案中的端點位址只會套用於此組織帳戶，亦不會檢查它們是否屬於 Cloudflare。請只匯入來源可信的檔案。",
    'cfg_export_title': "匯出 config.json？",
    'cfg_export_body':
        "此檔案會以純文字儲存此帳戶的私人金鑰與存取權杖（格式與上游 usque 相同），並附帶端點位址。任何取得它的人都可使用此帳戶，請妥善保管。",
    'cfg_export_body_zero_trust':
        "此檔案會以純文字儲存此裝置由組織發出的憑證（格式與上游 usque 相同），並附帶端點位址。任何取得它的人都可使用此裝置。在此刪除帳戶並不會撤銷該裝置，請聯絡管理員在 Zero Trust 後台移除裝置。",
    'cfg_export_action': "匯出",
    'cfg_err_invalid':
        "這不是可用的 usque config.json。檔案必須包含帳戶金鑰、端點公開金鑰、ID、存取權杖及兩個位址。",
    'cfg_err_too_large': "檔案過大，不是有效的 config.json（上限為 32 KiB）。",
    'cfg_err_team_required': "請輸入此檔案所屬的組織團隊名稱。",
    'cfg_err_zero_trust_endpoint':
        "組織帳戶的 config.json 必須同時包含 endpoint_v4 與 endpoint_v6。",
    'cfg_err_rejected': "Cloudflare 拒絕了此檔案中的憑證，該裝置可能已被移除。",
    'cfg_err_exists': "此帳戶已有可用的 WARP 登入資料，因此未匯入該檔案。請改為新增帳戶。",
    'cfg_err_unavailable': "目前版本無法匯入 config.json。",
    'cfg_err_picker': "檔案選擇器無法使用，或已經開啟。",
    'cfg_err_read_failed': "無法讀取該檔案。",
    'cfg_err_file_required': "請先選擇 config.json。",
    'cfg_err_provider_mismatch': "檔案的帳戶類型與此帳戶不一致。WARP 帳戶與組織帳戶無法互相取代。",
    'cfg_scene_library_full': "情境庫已滿，檔案中的端點位址不會儲存為情境，帳戶仍會照常匯入。",
    'cfg_scene_saved': "檔案中的端點位址已儲存為情境「{scene}」。",
    'identity_provider_change_unsupported': "帳戶類型無法變更。WARP 帳戶與組織帳戶無法互相取代。",
  },
  'ja': {
    'cfg_import_title': "config.json をインポート",
    'cfg_import_subtitle': "usque または別の Usque アプリで作成したアカウントファイルを使用します。",
    'cfg_relogin_title': "もう一度サインイン",
    'cfg_choose_file': "config.json を選択…",
    'cfg_change_file': "別のファイルを選択…",
    'cfg_file_selected': "選択したファイル：",
    'cfg_file_none': "ファイルが選択されていません。",
    'cfg_zero_trust_switch': "組織（Zero Trust）アカウントである",
    'cfg_zero_trust_switch_hint':
        "上流の usque が作成したファイルには、組織のアカウントかどうかが記録されません。このアプリが書き出したファイルには記録されます。",
    'cfg_note_consumer':
        "ファイル内のカスタムエンドポイントアドレスは、このアカウントに紐付いた新しいシーンとして保存されます。各アカウントのエンドポイント設定は変わりません。信頼できる提供元のファイルだけをインポートしてください。",
    'cfg_note_zero_trust':
        "ファイル内のエンドポイントアドレスは、Cloudflare のものか確認せずに、この組織アカウントにだけ適用されます。信頼できる提供元のファイルだけをインポートしてください。",
    'cfg_export_title': "config.json をエクスポートしますか？",
    'cfg_export_body':
        "このファイルには、アカウントの秘密鍵とアクセストークンが平文で（上流の usque が読める形式で）、エンドポイントアドレスとともに保存されます。ファイルを入手した人は誰でもこのアカウントを使えるため、厳重に保管してください。",
    'cfg_export_body_zero_trust':
        "このファイルには、組織が発行したこの端末の認証情報が平文で（上流の usque が読める形式で）、エンドポイントアドレスとともに保存されます。ファイルを入手した人は誰でもこの端末を使えます。ここでアカウントを削除しても端末は無効になりません。管理者に Zero Trust ダッシュボードで端末を削除してもらってください。",
    'cfg_export_action': "エクスポート",
    'cfg_err_invalid':
        "使用できる usque の config.json ではありません。アカウントキー、エンドポイントの公開鍵、ID、アクセストークン、2 つのアドレスが必要です。",
    'cfg_err_too_large': "ファイルが大きすぎて config.json として扱えません（上限は 32 KiB）。",
    'cfg_err_team_required': "このファイルの組織のチーム名を入力してください。",
    'cfg_err_zero_trust_endpoint':
        "組織アカウントの config.json には endpoint_v4 と endpoint_v6 の両方が必要です。",
    'cfg_err_rejected': "このファイルの認証情報は Cloudflare に拒否されました。端末が削除された可能性があります。",
    'cfg_err_exists':
        "このアカウントにはすでに有効な WARP ログイン情報があるため、ファイルをインポートしませんでした。代わりに新しいアカウントを追加してください。",
    'cfg_err_unavailable': "このバージョンでは config.json をインポートできません。",
    'cfg_err_picker': "ファイルピッカーを使用できないか、すでに開いています。",
    'cfg_err_read_failed': "ファイルを読み取れませんでした。",
    'cfg_err_file_required': "先に config.json を選択してください。",
    'cfg_err_provider_mismatch':
        "ファイルのアカウント種別がこのアカウントと一致しません。WARP アカウントと組織アカウントは互いに置き換えられません。",
    'cfg_scene_library_full':
        "シーンライブラリがいっぱいのため、ファイルのエンドポイントアドレスはシーンとして保存されません。アカウントは通常どおりインポートされます。",
    'cfg_scene_saved': "ファイルのエンドポイントアドレスをシーン「{scene}」として保存しました。",
    'identity_provider_change_unsupported':
        "アカウントの種別は変更できません。WARP アカウントと組織アカウントは互いに置き換えられません。",
  },
  'ko': {
    'cfg_import_title': "config.json 가져오기",
    'cfg_import_subtitle': "usque 또는 다른 Usque 앱에서 만든 계정 파일을 사용합니다.",
    'cfg_relogin_title': "다시 로그인",
    'cfg_choose_file': "config.json 선택…",
    'cfg_change_file': "다른 파일 선택…",
    'cfg_file_selected': "선택한 파일:",
    'cfg_file_none': "선택한 파일이 없습니다.",
    'cfg_zero_trust_switch': "조직(Zero Trust) 계정입니다",
    'cfg_zero_trust_switch_hint':
        "업스트림 usque가 만든 파일에는 조직 계정인지 여부가 기록되지 않습니다. 이 앱에서 내보낸 파일에는 기록됩니다.",
    'cfg_note_consumer':
        "파일의 사용자 지정 엔드포인트 주소는 이 계정에 연결된 새 시나리오로 저장됩니다. 계정의 엔드포인트 설정은 바뀌지 않습니다. 신뢰할 수 있는 출처의 파일만 가져오세요.",
    'cfg_note_zero_trust':
        "파일의 엔드포인트 주소는 Cloudflare 소유인지 확인하지 않고 이 조직 계정에만 적용됩니다. 신뢰할 수 있는 출처의 파일만 가져오세요.",
    'cfg_export_title': "config.json을 내보낼까요?",
    'cfg_export_body':
        "이 파일에는 계정의 개인 키와 액세스 토큰이 일반 텍스트로(업스트림 usque가 읽는 형식) 엔드포인트 주소와 함께 저장됩니다. 파일을 가진 사람은 누구나 이 계정을 사용할 수 있으므로 안전하게 보관하세요.",
    'cfg_export_body_zero_trust':
        "이 파일에는 조직이 발급한 이 기기의 자격 증명이 일반 텍스트로(업스트림 usque가 읽는 형식) 엔드포인트 주소와 함께 저장됩니다. 파일을 가진 사람은 누구나 이 기기를 사용할 수 있습니다. 여기서 계정을 삭제해도 기기는 해지되지 않으므로, 관리자에게 Zero Trust 대시보드에서 기기를 제거해 달라고 요청하세요.",
    'cfg_export_action': "내보내기",
    'cfg_err_invalid':
        "사용할 수 있는 usque config.json이 아닙니다. 계정 키, 엔드포인트 공개 키, ID, 액세스 토큰, 두 주소가 필요합니다.",
    'cfg_err_too_large': "파일이 너무 커서 config.json으로 쓸 수 없습니다(최대 32 KiB).",
    'cfg_err_team_required': "이 파일의 조직 팀 이름을 입력하세요.",
    'cfg_err_zero_trust_endpoint':
        "조직 계정의 config.json에는 endpoint_v4와 endpoint_v6가 모두 있어야 합니다.",
    'cfg_err_rejected': "Cloudflare가 이 파일의 자격 증명을 거부했습니다. 기기가 제거되었을 수 있습니다.",
    'cfg_err_exists':
        "이 계정에는 이미 사용 가능한 WARP 로그인 정보가 있어 파일을 가져오지 않았습니다. 대신 새 계정을 추가하세요.",
    'cfg_err_unavailable': "이 버전에서는 config.json을 가져올 수 없습니다.",
    'cfg_err_picker': "파일 선택기를 사용할 수 없거나 이미 열려 있습니다.",
    'cfg_err_read_failed': "파일을 읽을 수 없습니다.",
    'cfg_err_file_required': "먼저 config.json을 선택하세요.",
    'cfg_err_provider_mismatch':
        "파일의 계정 유형이 이 계정과 일치하지 않습니다. WARP 계정과 조직 계정은 서로 바꿀 수 없습니다.",
    'cfg_scene_library_full':
        "시나리오 라이브러리가 가득 차서 파일의 엔드포인트 주소는 시나리오로 저장되지 않습니다. 계정은 그대로 가져옵니다.",
    'cfg_scene_saved': "파일의 엔드포인트 주소를 시나리오 “{scene}”(으)로 저장했습니다.",
    'identity_provider_change_unsupported':
        "계정 유형은 변경할 수 없습니다. WARP 계정과 조직 계정은 서로 바꿀 수 없습니다.",
  },
  'es': {
    'cfg_import_title': "Importar config.json",
    'cfg_import_subtitle':
        "Usa un archivo de cuenta creado por usque u otra app Usque.",
    'cfg_relogin_title': "Iniciar sesión de nuevo",
    'cfg_choose_file': "Elegir config.json…",
    'cfg_change_file': "Elegir otro archivo…",
    'cfg_file_selected': "Archivo elegido:",
    'cfg_file_none': "No se ha elegido ningún archivo.",
    'cfg_zero_trust_switch': "Es una cuenta de organización (Zero Trust)",
    'cfg_zero_trust_switch_hint':
        "Los archivos del usque original no indican si la cuenta pertenece a una organización. Los exportados por esta app sí.",
    'cfg_note_consumer':
        "Las direcciones de endpoint personalizadas del archivo se guardan como un escenario nuevo vinculado a esta cuenta. La configuración de endpoint de tus cuentas no cambia. Importa solo archivos de una fuente de confianza.",
    'cfg_note_zero_trust':
        "Las direcciones de endpoint del archivo se aplican solo a esta cuenta de organización, sin comprobar que pertenezcan a Cloudflare. Importa solo archivos de una fuente de confianza.",
    'cfg_export_title': "¿Exportar config.json?",
    'cfg_export_body':
        "El archivo guarda en texto sin cifrar la clave privada y el token de acceso de esta cuenta, en el formato que lee el usque original, junto con las direcciones de endpoint. Quien lo tenga puede usar la cuenta, así que mantenlo en privado.",
    'cfg_export_body_zero_trust':
        "El archivo guarda en texto sin cifrar las credenciales de este dispositivo emitidas por la organización, en el formato que lee el usque original, junto con las direcciones de endpoint. Quien lo tenga puede usar el dispositivo. Eliminar la cuenta aquí no lo revoca: pide al administrador que quite el dispositivo en el panel Zero Trust.",
    'cfg_export_action': "Exportar",
    'cfg_err_invalid':
        "No es un config.json de usque utilizable. Necesita las claves de la cuenta, la clave pública del endpoint, un ID, un token de acceso y las dos direcciones.",
    'cfg_err_too_large':
        "El archivo es demasiado grande para ser un config.json (el límite es de 32 KiB).",
    'cfg_err_team_required':
        "Introduce el nombre de equipo de la organización para este archivo.",
    'cfg_err_zero_trust_endpoint':
        "El config.json de una cuenta de organización debe incluir endpoint_v4 y endpoint_v6.",
    'cfg_err_rejected':
        "Cloudflare rechazó las credenciales de este archivo. Puede que el dispositivo se haya eliminado.",
    'cfg_err_exists':
        "Esta cuenta ya tiene datos de acceso de WARP válidos, así que no se importó el archivo. Añade una cuenta nueva.",
    'cfg_err_unavailable': "Esta versión no puede importar un config.json.",
    'cfg_err_picker':
        "El selector de archivos no está disponible o ya está abierto.",
    'cfg_err_read_failed': "No se pudo leer el archivo.",
    'cfg_err_file_required': "Elige primero un config.json.",
    'cfg_err_provider_mismatch':
        "El tipo de cuenta del archivo no coincide con esta cuenta. Una cuenta WARP y una de organización no pueden sustituirse entre sí.",
    'cfg_scene_library_full':
        "La biblioteca de escenarios está llena, así que las direcciones de endpoint del archivo no se guardarán como escenario. La cuenta se importa igualmente.",
    'cfg_scene_saved':
        "Las direcciones de endpoint del archivo se guardaron como el escenario «{scene}».",
    'identity_provider_change_unsupported':
        "No se puede cambiar el tipo de una cuenta. Una cuenta WARP y una de organización no pueden sustituirse entre sí.",
  },
  'pt': {
    'cfg_import_title': "Importar config.json",
    'cfg_import_subtitle':
        "Use um arquivo de conta criado pelo usque ou por outro app Usque.",
    'cfg_relogin_title': "Entrar novamente",
    'cfg_choose_file': "Escolher config.json…",
    'cfg_change_file': "Escolher outro arquivo…",
    'cfg_file_selected': "Arquivo escolhido:",
    'cfg_file_none': "Nenhum arquivo escolhido.",
    'cfg_zero_trust_switch': "É uma conta de organização (Zero Trust)",
    'cfg_zero_trust_switch_hint':
        "Os arquivos do usque original não indicam se a conta pertence a uma organização. Os exportados por este app indicam.",
    'cfg_note_consumer':
        "Os endereços de endpoint personalizados do arquivo são salvos como um novo cenário vinculado a esta conta. As configurações de endpoint das suas contas não mudam. Importe apenas arquivos de uma fonte confiável.",
    'cfg_note_zero_trust':
        "Os endereços de endpoint do arquivo são aplicados só a esta conta de organização, sem verificar se pertencem à Cloudflare. Importe apenas arquivos de uma fonte confiável.",
    'cfg_export_title': "Exportar config.json?",
    'cfg_export_body':
        "O arquivo guarda em texto simples a chave privada e o token de acesso desta conta, no formato lido pelo usque original, junto com os endereços de endpoint. Quem tiver o arquivo pode usar a conta, então mantenha-o em sigilo.",
    'cfg_export_body_zero_trust':
        "O arquivo guarda em texto simples as credenciais deste dispositivo emitidas pela organização, no formato lido pelo usque original, junto com os endereços de endpoint. Quem tiver o arquivo pode usar o dispositivo. Remover a conta aqui não o revoga: peça ao administrador que remova o dispositivo no painel Zero Trust.",
    'cfg_export_action': "Exportar",
    'cfg_err_invalid':
        "Este não é um config.json do usque utilizável. Ele precisa das chaves da conta, da chave pública do endpoint, de um ID, de um token de acesso e dos dois endereços.",
    'cfg_err_too_large':
        "O arquivo é grande demais para ser um config.json (o limite é 32 KiB).",
    'cfg_err_team_required':
        "Informe o nome da equipe da organização deste arquivo.",
    'cfg_err_zero_trust_endpoint':
        "O config.json de uma conta de organização deve conter endpoint_v4 e endpoint_v6.",
    'cfg_err_rejected':
        "A Cloudflare rejeitou as credenciais deste arquivo. O dispositivo pode ter sido removido.",
    'cfg_err_exists':
        "Esta conta já tem dados de login WARP válidos, então o arquivo não foi importado. Adicione uma nova conta.",
    'cfg_err_unavailable': "Esta versão não consegue importar um config.json.",
    'cfg_err_picker':
        "O seletor de arquivos está indisponível ou já está aberto.",
    'cfg_err_read_failed': "Não foi possível ler o arquivo.",
    'cfg_err_file_required': "Escolha primeiro um config.json.",
    'cfg_err_provider_mismatch':
        "O tipo de conta do arquivo não corresponde a esta conta. Uma conta WARP e uma conta de organização não podem substituir uma à outra.",
    'cfg_scene_library_full':
        "A biblioteca de cenários está cheia, então os endereços de endpoint do arquivo não serão salvos como cenário. A conta é importada normalmente.",
    'cfg_scene_saved':
        "Os endereços de endpoint do arquivo foram salvos como o cenário “{scene}”.",
    'identity_provider_change_unsupported':
        "Não é possível alterar o tipo de uma conta. Uma conta WARP e uma conta de organização não podem substituir uma à outra.",
  },
  'fr': {
    'cfg_import_title': "Importer config.json",
    'cfg_import_subtitle':
        "Utilisez un fichier de compte créé par usque ou une autre application Usque.",
    'cfg_relogin_title': "Se reconnecter",
    'cfg_choose_file': "Choisir config.json…",
    'cfg_change_file': "Choisir un autre fichier…",
    'cfg_file_selected': "Fichier choisi :",
    'cfg_file_none': "Aucun fichier choisi.",
    'cfg_zero_trust_switch':
        "Il s’agit d’un compte d’organisation (Zero Trust)",
    'cfg_zero_trust_switch_hint':
        "Les fichiers de l’usque d’origine n’indiquent pas si le compte appartient à une organisation. Ceux exportés par cette application le font.",
    'cfg_note_consumer':
        "Les adresses de point de terminaison personnalisées du fichier sont enregistrées comme un nouveau scénario lié à ce compte. Les paramètres de point de terminaison de vos comptes ne changent pas. N’importez que des fichiers provenant d’une source fiable.",
    'cfg_note_zero_trust':
        "Les adresses de point de terminaison du fichier sont appliquées à ce seul compte d’organisation, sans vérifier qu’elles appartiennent à Cloudflare. N’importez que des fichiers provenant d’une source fiable.",
    'cfg_export_title': "Exporter config.json ?",
    'cfg_export_body':
        "Le fichier contient en clair la clé privée et le jeton d’accès de ce compte, au format lu par l’usque d’origine, avec les adresses de point de terminaison. Quiconque le possède peut utiliser le compte : gardez-le privé.",
    'cfg_export_body_zero_trust':
        "Le fichier contient en clair les identifiants de cet appareil émis par l’organisation, au format lu par l’usque d’origine, avec les adresses de point de terminaison. Quiconque le possède peut utiliser l’appareil. Supprimer le compte ici ne le révoque pas : demandez à l’administrateur de retirer l’appareil du tableau de bord Zero Trust.",
    'cfg_export_action': "Exporter",
    'cfg_err_invalid':
        "Ce n’est pas un config.json usque utilisable. Il faut les clés du compte, la clé publique du point de terminaison, un ID, un jeton d’accès et les deux adresses.",
    'cfg_err_too_large':
        "Le fichier est trop volumineux pour être un config.json (limite : 32 KiB).",
    'cfg_err_team_required':
        "Saisissez le nom d’équipe de l’organisation pour ce fichier.",
    'cfg_err_zero_trust_endpoint':
        "Le config.json d’un compte d’organisation doit contenir endpoint_v4 et endpoint_v6.",
    'cfg_err_rejected':
        "Cloudflare a rejeté les identifiants de ce fichier. L’appareil a peut-être été supprimé.",
    'cfg_err_exists':
        "Ce compte a déjà des informations de connexion WARP valides : le fichier n’a pas été importé. Ajoutez plutôt un nouveau compte.",
    'cfg_err_unavailable': "Cette version ne peut pas importer de config.json.",
    'cfg_err_picker':
        "Le sélecteur de fichiers est indisponible ou déjà ouvert.",
    'cfg_err_read_failed': "Impossible de lire le fichier.",
    'cfg_err_file_required': "Choisissez d’abord un config.json.",
    'cfg_err_provider_mismatch':
        "Le type de compte du fichier ne correspond pas à ce compte. Un compte WARP et un compte d’organisation ne peuvent pas se remplacer.",
    'cfg_scene_library_full':
        "La bibliothèque de scénarios est pleine : les adresses de point de terminaison du fichier ne seront pas enregistrées comme scénario. Le compte est tout de même importé.",
    'cfg_scene_saved':
        "Les adresses de point de terminaison du fichier ont été enregistrées dans le scénario « {scene} ».",
    'identity_provider_change_unsupported':
        "Le type d’un compte ne peut pas être modifié. Un compte WARP et un compte d’organisation ne peuvent pas se remplacer.",
  },
  'nl': {
    'cfg_import_title': "config.json importeren",
    'cfg_import_subtitle':
        "Gebruik een accountbestand van usque of een andere Usque-app.",
    'cfg_relogin_title': "Opnieuw aanmelden",
    'cfg_choose_file': "config.json kiezen…",
    'cfg_change_file': "Ander bestand kiezen…",
    'cfg_file_selected': "Gekozen bestand:",
    'cfg_file_none': "Geen bestand gekozen.",
    'cfg_zero_trust_switch': "Dit is een organisatieaccount (Zero Trust)",
    'cfg_zero_trust_switch_hint':
        "Bestanden van de oorspronkelijke usque geven niet aan of het account bij een organisatie hoort. Bestanden die deze app exporteert wel.",
    'cfg_note_consumer':
        "Aangepaste eindpuntadressen in het bestand worden opgeslagen als een nieuw scenario dat aan dit account is gekoppeld. De eindpuntinstellingen van je accounts veranderen niet. Importeer alleen bestanden uit een betrouwbare bron.",
    'cfg_note_zero_trust':
        "De eindpuntadressen in het bestand worden alleen op dit organisatieaccount toegepast, zonder te controleren of ze bij Cloudflare horen. Importeer alleen bestanden uit een betrouwbare bron.",
    'cfg_export_title': "config.json exporteren?",
    'cfg_export_body':
        "Het bestand bevat de privésleutel en het toegangstoken van dit account als platte tekst, in de indeling die de oorspronkelijke usque leest, samen met de eindpuntadressen. Wie het bestand heeft, kan het account gebruiken; houd het dus privé.",
    'cfg_export_body_zero_trust':
        "Het bestand bevat de door de organisatie uitgegeven inloggegevens van dit apparaat als platte tekst, in de indeling die de oorspronkelijke usque leest, samen met de eindpuntadressen. Wie het bestand heeft, kan het apparaat gebruiken. Het account hier verwijderen trekt het apparaat niet in: vraag de beheerder het apparaat te verwijderen in het Zero Trust-dashboard.",
    'cfg_export_action': "Exporteren",
    'cfg_err_invalid':
        "Dit is geen bruikbare usque config.json. Het bestand moet de accountsleutels, de openbare eindpuntsleutel, een ID, een toegangstoken en beide adressen bevatten.",
    'cfg_err_too_large':
        "Het bestand is te groot voor een config.json (maximaal 32 KiB).",
    'cfg_err_team_required':
        "Voer de teamnaam van de organisatie voor dit bestand in.",
    'cfg_err_zero_trust_endpoint':
        "De config.json van een organisatieaccount moet endpoint_v4 en endpoint_v6 bevatten.",
    'cfg_err_rejected':
        "Cloudflare heeft de inloggegevens in dit bestand geweigerd. Het apparaat is mogelijk verwijderd.",
    'cfg_err_exists':
        "Dit account heeft al werkende WARP-aanmeldgegevens, dus het bestand is niet geïmporteerd. Voeg in plaats daarvan een nieuw account toe.",
    'cfg_err_unavailable': "Deze versie kan geen config.json importeren.",
    'cfg_err_picker': "De bestandskiezer is niet beschikbaar of staat al open.",
    'cfg_err_read_failed': "Het bestand kon niet worden gelezen.",
    'cfg_err_file_required': "Kies eerst een config.json.",
    'cfg_err_provider_mismatch':
        "Het accounttype in het bestand komt niet overeen met dit account. Een WARP-account en een organisatieaccount kunnen elkaar niet vervangen.",
    'cfg_scene_library_full':
        "De scenariobibliotheek is vol, dus de eindpuntadressen uit het bestand worden niet als scenario opgeslagen. Het account wordt wel geïmporteerd.",
    'cfg_scene_saved':
        "De eindpuntadressen uit het bestand zijn opgeslagen als scenario ‘{scene}’.",
    'identity_provider_change_unsupported':
        "Het type van een account kan niet worden gewijzigd. Een WARP-account en een organisatieaccount kunnen elkaar niet vervangen.",
  },
  'tr': {
    'cfg_import_title': "config.json içe aktar",
    'cfg_import_subtitle':
        "usque veya başka bir Usque uygulamasının oluşturduğu hesap dosyasını kullanın.",
    'cfg_relogin_title': "Yeniden oturum aç",
    'cfg_choose_file': "config.json seç…",
    'cfg_change_file': "Başka bir dosya seç…",
    'cfg_file_selected': "Seçilen dosya:",
    'cfg_file_none': "Dosya seçilmedi.",
    'cfg_zero_trust_switch': "Bu bir kuruluş (Zero Trust) hesabı",
    'cfg_zero_trust_switch_hint':
        "Orijinal usque dosyaları hesabın bir kuruluşa ait olup olmadığını belirtmez. Bu uygulamanın dışa aktardığı dosyalar belirtir.",
    'cfg_note_consumer':
        "Dosyadaki özel uç nokta adresleri, bu hesaba bağlı yeni bir senaryo olarak kaydedilir. Hesaplarınızın uç nokta ayarları değişmez. Yalnızca güvendiğiniz kaynaklardan gelen dosyaları içe aktarın.",
    'cfg_note_zero_trust':
        "Dosyadaki uç nokta adresleri, Cloudflare’e ait olup olmadıkları denetlenmeden yalnızca bu kuruluş hesabına uygulanır. Yalnızca güvendiğiniz kaynaklardan gelen dosyaları içe aktarın.",
    'cfg_export_title': "config.json dışa aktarılsın mı?",
    'cfg_export_body':
        "Dosya, bu hesabın özel anahtarını ve erişim belirtecini düz metin olarak (orijinal usque’nin okuduğu biçimde) uç nokta adresleriyle birlikte saklar. Dosyaya sahip olan herkes hesabı kullanabilir; gizli tutun.",
    'cfg_export_body_zero_trust':
        "Dosya, kuruluşun bu cihaz için verdiği kimlik bilgilerini düz metin olarak (orijinal usque’nin okuduğu biçimde) uç nokta adresleriyle birlikte saklar. Dosyaya sahip olan herkes cihazı kullanabilir. Hesabı burada silmek cihazı iptal etmez; yöneticinizden cihazı Zero Trust panosundan kaldırmasını isteyin.",
    'cfg_export_action': "Dışa aktar",
    'cfg_err_invalid':
        "Bu, kullanılabilir bir usque config.json dosyası değil. Hesap anahtarları, uç nokta ortak anahtarı, bir kimlik, bir erişim belirteci ve iki adres gerekir.",
    'cfg_err_too_large': "Dosya bir config.json için çok büyük (sınır 32 KiB).",
    'cfg_err_team_required': "Bu dosya için kuruluş ekibinin adını girin.",
    'cfg_err_zero_trust_endpoint':
        "Bir kuruluş hesabının config.json dosyasında endpoint_v4 ve endpoint_v6 birlikte bulunmalıdır.",
    'cfg_err_rejected':
        "Cloudflare bu dosyadaki kimlik bilgilerini reddetti. Cihaz kaldırılmış olabilir.",
    'cfg_err_exists':
        "Bu hesabın zaten çalışan WARP oturum açma bilgileri var, bu yüzden dosya içe aktarılmadı. Bunun yerine yeni bir hesap ekleyin.",
    'cfg_err_unavailable': "Bu sürüm config.json içe aktaramaz.",
    'cfg_err_picker': "Dosya seçici kullanılamıyor veya zaten açık.",
    'cfg_err_read_failed': "Dosya okunamadı.",
    'cfg_err_file_required': "Önce bir config.json seçin.",
    'cfg_err_provider_mismatch':
        "Dosyadaki hesap türü bu hesapla eşleşmiyor. Bir WARP hesabı ile bir kuruluş hesabı birbirinin yerini alamaz.",
    'cfg_scene_library_full':
        "Senaryo kitaplığı dolu olduğundan dosyadaki uç nokta adresleri senaryo olarak kaydedilmeyecek. Hesap yine de içe aktarılır.",
    'cfg_scene_saved':
        "Dosyadaki uç nokta adresleri “{scene}” senaryosu olarak kaydedildi.",
    'identity_provider_change_unsupported':
        "Bir hesabın türü değiştirilemez. Bir WARP hesabı ile bir kuruluş hesabı birbirinin yerini alamaz.",
  },
  'ru': {
    'cfg_import_title': "Импорт config.json",
    'cfg_import_subtitle':
        "Используйте файл аккаунта, созданный usque или другим приложением Usque.",
    'cfg_relogin_title': "Войти снова",
    'cfg_choose_file': "Выбрать config.json…",
    'cfg_change_file': "Выбрать другой файл…",
    'cfg_file_selected': "Выбранный файл:",
    'cfg_file_none': "Файл не выбран.",
    'cfg_zero_trust_switch': "Это аккаунт организации (Zero Trust)",
    'cfg_zero_trust_switch_hint':
        "Файлы исходного usque не указывают, относится ли аккаунт к организации. Файлы, экспортированные этим приложением, указывают.",
    'cfg_note_consumer':
        "Пользовательские адреса конечных точек из файла сохраняются как новый сценарий, привязанный к этому аккаунту. Настройки конечных точек ваших аккаунтов не меняются. Импортируйте только файлы из надёжного источника.",
    'cfg_note_zero_trust':
        "Адреса конечных точек из файла применяются только к этому аккаунту организации, без проверки их принадлежности Cloudflare. Импортируйте только файлы из надёжного источника.",
    'cfg_export_title': "Экспортировать config.json?",
    'cfg_export_body':
        "В файле открытым текстом хранятся закрытый ключ и токен доступа этого аккаунта (в формате, который читает исходный usque) вместе с адресами конечных точек. Любой, у кого есть файл, сможет пользоваться аккаунтом, поэтому храните его в тайне.",
    'cfg_export_body_zero_trust':
        "В файле открытым текстом хранятся выданные организацией учётные данные этого устройства (в формате, который читает исходный usque) вместе с адресами конечных точек. Любой, у кого есть файл, сможет пользоваться устройством. Удаление аккаунта здесь не отзывает устройство: попросите администратора удалить его в панели Zero Trust.",
    'cfg_export_action': "Экспортировать",
    'cfg_err_invalid':
        "Это не пригодный config.json от usque. В нём должны быть ключи аккаунта, открытый ключ конечной точки, ID, токен доступа и оба адреса.",
    'cfg_err_too_large':
        "Файл слишком велик для config.json (предел — 32 KiB).",
    'cfg_err_team_required': "Введите имя команды организации для этого файла.",
    'cfg_err_zero_trust_endpoint':
        "В config.json аккаунта организации должны быть и endpoint_v4, и endpoint_v6.",
    'cfg_err_rejected':
        "Cloudflare отклонил учётные данные из этого файла. Возможно, устройство было удалено.",
    'cfg_err_exists':
        "У этого аккаунта уже есть рабочие данные входа WARP, поэтому файл не импортирован. Добавьте новый аккаунт.",
    'cfg_err_unavailable': "Эта версия не может импортировать config.json.",
    'cfg_err_picker': "Выбор файла недоступен или уже открыт.",
    'cfg_err_read_failed': "Не удалось прочитать файл.",
    'cfg_err_file_required': "Сначала выберите config.json.",
    'cfg_err_provider_mismatch':
        "Тип аккаунта в файле не совпадает с этим аккаунтом. Аккаунт WARP и аккаунт организации нельзя заменять друг другом.",
    'cfg_scene_library_full':
        "Библиотека сценариев заполнена, поэтому адреса конечных точек из файла не будут сохранены как сценарий. Аккаунт всё равно будет импортирован.",
    'cfg_scene_saved':
        "Адреса конечных точек из файла сохранены как сценарий «{scene}».",
    'identity_provider_change_unsupported':
        "Тип аккаунта изменить нельзя. Аккаунт WARP и аккаунт организации нельзя заменять друг другом.",
  },
  'fa': {
    'cfg_import_title': "درون‌ریزی config.json",
    'cfg_import_subtitle':
        "از فایل حسابی که usque یا برنامهٔ دیگری از Usque ساخته استفاده کنید.",
    'cfg_relogin_title': "ورود دوباره",
    'cfg_choose_file': "انتخاب config.json…",
    'cfg_change_file': "انتخاب فایل دیگر…",
    'cfg_file_selected': "فایل انتخاب‌شده:",
    'cfg_file_none': "فایلی انتخاب نشده است.",
    'cfg_zero_trust_switch': "این یک حساب سازمانی (Zero Trust) است",
    'cfg_zero_trust_switch_hint':
        "فایل‌های usque اصلی مشخص نمی‌کنند که حساب سازمانی است یا نه. فایل‌های صادرشده از این برنامه مشخص می‌کنند.",
    'cfg_note_consumer':
        "نشانی‌های سفارشی نقطهٔ پایانی داخل فایل به‌صورت سناریوی تازه‌ای که به این حساب پیوند خورده ذخیره می‌شوند. تنظیمات نقطهٔ پایانی حساب‌های شما تغییر نمی‌کند. فقط فایل‌های منبع مطمئن را درون‌ریزی کنید.",
    'cfg_note_zero_trust':
        "نشانی‌های نقطهٔ پایانی داخل فایل، بدون بررسی تعلق آن‌ها به Cloudflare، فقط برای این حساب سازمانی اعمال می‌شوند. فقط فایل‌های منبع مطمئن را درون‌ریزی کنید.",
    'cfg_export_title': "config.json صادر شود؟",
    'cfg_export_body':
        "این فایل کلید خصوصی و توکن دسترسی این حساب را به‌صورت متن ساده (با قالبی که usque اصلی می‌خواند) همراه نشانی‌های نقطهٔ پایانی نگه می‌دارد. هر کسی که آن را داشته باشد می‌تواند از حساب استفاده کند؛ پس آن را خصوصی نگه دارید.",
    'cfg_export_body_zero_trust':
        "این فایل اطلاعات اعتباری این دستگاه را که سازمان صادر کرده، به‌صورت متن ساده (با قالبی که usque اصلی می‌خواند) همراه نشانی‌های نقطهٔ پایانی نگه می‌دارد. هر کسی که آن را داشته باشد می‌تواند از دستگاه استفاده کند. حذف حساب در اینجا دستگاه را لغو نمی‌کند؛ از مدیر بخواهید دستگاه را در داشبورد Zero Trust حذف کند.",
    'cfg_export_action': "صادر کردن",
    'cfg_err_invalid':
        "این یک config.json قابل‌استفادهٔ usque نیست. فایل باید کلیدهای حساب، کلید عمومی نقطهٔ پایانی، شناسه، توکن دسترسی و هر دو نشانی را داشته باشد.",
    'cfg_err_too_large':
        "فایل برای config.json بیش از حد بزرگ است (حداکثر 32 KiB).",
    'cfg_err_team_required': "نام تیم سازمان را برای این فایل وارد کنید.",
    'cfg_err_zero_trust_endpoint':
        "config.json حساب سازمانی باید هم endpoint_v4 و هم endpoint_v6 را داشته باشد.",
    'cfg_err_rejected':
        "Cloudflare اطلاعات اعتباری این فایل را رد کرد. ممکن است دستگاه حذف شده باشد.",
    'cfg_err_exists':
        "این حساب از قبل اطلاعات ورود WARP کارآمد دارد؛ بنابراین فایل درون‌ریزی نشد. به‌جای آن یک حساب جدید اضافه کنید.",
    'cfg_err_unavailable': "این نسخه نمی‌تواند config.json را درون‌ریزی کند.",
    'cfg_err_picker': "انتخابگر فایل در دسترس نیست یا از قبل باز است.",
    'cfg_err_read_failed': "خواندن فایل ممکن نشد.",
    'cfg_err_file_required': "ابتدا یک config.json انتخاب کنید.",
    'cfg_err_provider_mismatch':
        "نوع حساب در فایل با این حساب مطابقت ندارد. حساب WARP و حساب سازمانی جایگزین یکدیگر نمی‌شوند.",
    'cfg_scene_library_full':
        "کتابخانهٔ سناریوها پر است، بنابراین نشانی‌های نقطهٔ پایانی فایل به‌صورت سناریو ذخیره نمی‌شوند. حساب همچنان درون‌ریزی می‌شود.",
    'cfg_scene_saved':
        "نشانی‌های نقطهٔ پایانی فایل به‌صورت سناریوی «{scene}» ذخیره شد.",
    'identity_provider_change_unsupported':
        "نوع حساب قابل تغییر نیست. حساب WARP و حساب سازمانی جایگزین یکدیگر نمی‌شوند.",
  },
  'ar': {
    'cfg_import_title': "استيراد config.json",
    'cfg_import_subtitle': "استخدم ملف حساب أنشأه usque أو تطبيق Usque آخر.",
    'cfg_relogin_title': "تسجيل الدخول مجددًا",
    'cfg_choose_file': "اختيار config.json…",
    'cfg_change_file': "اختيار ملف آخر…",
    'cfg_file_selected': "الملف المختار:",
    'cfg_file_none': "لم يتم اختيار أي ملف.",
    'cfg_zero_trust_switch': "هذا حساب مؤسسي (Zero Trust)",
    'cfg_zero_trust_switch_hint':
        "لا تحدد ملفات usque الأصلية ما إذا كان الحساب تابعًا لمؤسسة، بينما تحدد ذلك الملفات التي يصدّرها هذا التطبيق.",
    'cfg_note_consumer':
        "تُحفَظ عناوين نقطة النهاية المخصصة الموجودة في الملف كمشهد جديد مرتبط بهذا الحساب. لا تتغير إعدادات نقطة النهاية لحساباتك. استورد الملفات من مصدر موثوق فقط.",
    'cfg_note_zero_trust':
        "تُطبَّق عناوين نقطة النهاية الموجودة في الملف على هذا الحساب المؤسسي فقط، دون التحقق من انتمائها إلى Cloudflare. استورد الملفات من مصدر موثوق فقط.",
    'cfg_export_title': "تصدير config.json؟",
    'cfg_export_body':
        "يحفظ الملف المفتاح الخاص ورمز الوصول لهذا الحساب كنص عادي (بالصيغة التي يقرؤها usque الأصلي) مع عناوين نقطة النهاية. يمكن لأي شخص يملكه استخدام الحساب، لذا أبقِه سريًا.",
    'cfg_export_body_zero_trust':
        "يحفظ الملف بيانات اعتماد هذا الجهاز الصادرة عن المؤسسة كنص عادي (بالصيغة التي يقرؤها usque الأصلي) مع عناوين نقطة النهاية. يمكن لأي شخص يملكه استخدام الجهاز. حذف الحساب هنا لا يلغي تسجيل الجهاز؛ اطلب من المسؤول إزالته من لوحة Zero Trust.",
    'cfg_export_action': "تصدير",
    'cfg_err_invalid':
        "هذا ليس ملف config.json صالحًا لـ usque. يجب أن يتضمن مفاتيح الحساب والمفتاح العام لنقطة النهاية ومعرّفًا ورمز وصول وعنوانين.",
    'cfg_err_too_large':
        "الملف أكبر من أن يكون config.json (الحد الأقصى 32 KiB).",
    'cfg_err_team_required': "أدخل اسم فريق المؤسسة لهذا الملف.",
    'cfg_err_zero_trust_endpoint':
        "يجب أن يتضمن ملف config.json لحساب مؤسسي كلًّا من endpoint_v4 وendpoint_v6.",
    'cfg_err_rejected':
        "رفضت Cloudflare بيانات الاعتماد في هذا الملف. ربما أُزيل الجهاز.",
    'cfg_err_exists':
        "لدى هذا الحساب معلومات دخول WARP صالحة بالفعل، لذا لم يُستورد الملف. أضف حسابًا جديدًا بدلًا من ذلك.",
    'cfg_err_unavailable': "لا يمكن لهذا الإصدار استيراد config.json.",
    'cfg_err_picker': "أداة اختيار الملفات غير متاحة أو مفتوحة بالفعل.",
    'cfg_err_read_failed': "تعذّرت قراءة الملف.",
    'cfg_err_file_required': "اختر ملف config.json أولًا.",
    'cfg_err_provider_mismatch':
        "نوع الحساب في الملف لا يطابق هذا الحساب. لا يمكن لحساب WARP وحساب مؤسسي أن يحل أحدهما محل الآخر.",
    'cfg_scene_library_full':
        "مكتبة المشاهد ممتلئة، لذا لن تُحفَظ عناوين نقطة النهاية من الملف كمشهد. سيُستورَد الحساب كالمعتاد.",
    'cfg_scene_saved': "حُفظت عناوين نقطة النهاية من الملف كمشهد «{scene}».",
    'identity_provider_change_unsupported':
        "لا يمكن تغيير نوع الحساب. لا يمكن لحساب WARP وحساب مؤسسي أن يحل أحدهما محل الآخر.",
  },
  'de': {
    'cfg_import_title': "config.json importieren",
    'cfg_import_subtitle':
        "Eine Kontodatei verwenden, die usque oder eine andere Usque-App erstellt hat.",
    'cfg_relogin_title': "Erneut anmelden",
    'cfg_choose_file': "config.json auswählen…",
    'cfg_change_file': "Andere Datei auswählen…",
    'cfg_file_selected': "Ausgewählte Datei:",
    'cfg_file_none': "Keine Datei ausgewählt.",
    'cfg_zero_trust_switch': "Dies ist ein Organisationskonto (Zero Trust)",
    'cfg_zero_trust_switch_hint':
        "Dateien des ursprünglichen usque geben nicht an, ob das Konto zu einer Organisation gehört. Von dieser App exportierte Dateien tun das.",
    'cfg_note_consumer':
        "Benutzerdefinierte Endpunktadressen der Datei werden als neues Szenario gespeichert, das an dieses Konto gebunden ist. Die Endpunkteinstellungen deiner Konten ändern sich nicht. Importiere nur Dateien aus einer vertrauenswürdigen Quelle.",
    'cfg_note_zero_trust':
        "Die Endpunktadressen der Datei werden nur für dieses Organisationskonto übernommen, ohne zu prüfen, ob sie zu Cloudflare gehören. Importiere nur Dateien aus einer vertrauenswürdigen Quelle.",
    'cfg_export_title': "config.json exportieren?",
    'cfg_export_body':
        "Die Datei enthält den privaten Schlüssel und das Zugriffstoken dieses Kontos im Klartext, im Format des ursprünglichen usque, zusammen mit den Endpunktadressen. Wer sie besitzt, kann das Konto nutzen – bewahre sie daher privat auf.",
    'cfg_export_body_zero_trust':
        "Die Datei enthält die von der Organisation ausgestellten Zugangsdaten dieses Geräts im Klartext, im Format des ursprünglichen usque, zusammen mit den Endpunktadressen. Wer sie besitzt, kann das Gerät nutzen. Das Konto hier zu entfernen widerruft das Gerät nicht: Bitte die Administration, das Gerät im Zero-Trust-Dashboard zu entfernen.",
    'cfg_export_action': "Exportieren",
    'cfg_err_invalid':
        "Das ist keine verwendbare usque-config.json. Sie braucht die Kontoschlüssel, den öffentlichen Endpunktschlüssel, eine ID, ein Zugriffstoken und beide Adressen.",
    'cfg_err_too_large':
        "Die Datei ist zu groß für eine config.json (Grenze: 32 KiB).",
    'cfg_err_team_required':
        "Gib den Teamnamen der Organisation für diese Datei ein.",
    'cfg_err_zero_trust_endpoint':
        "Die config.json eines Organisationskontos muss endpoint_v4 und endpoint_v6 enthalten.",
    'cfg_err_rejected':
        "Cloudflare hat die Zugangsdaten in dieser Datei abgelehnt. Das Gerät wurde möglicherweise entfernt.",
    'cfg_err_exists':
        "Dieses Konto hat bereits funktionierende WARP-Anmeldedaten, daher wurde die Datei nicht importiert. Füge stattdessen ein neues Konto hinzu.",
    'cfg_err_unavailable': "Diese Version kann keine config.json importieren.",
    'cfg_err_picker':
        "Die Dateiauswahl ist nicht verfügbar oder bereits geöffnet.",
    'cfg_err_read_failed': "Die Datei konnte nicht gelesen werden.",
    'cfg_err_file_required': "Wähle zuerst eine config.json aus.",
    'cfg_err_provider_mismatch':
        "Der Kontotyp der Datei passt nicht zu diesem Konto. Ein WARP-Konto und ein Organisationskonto können einander nicht ersetzen.",
    'cfg_scene_library_full':
        "Die Szenariobibliothek ist voll, daher werden die Endpunktadressen der Datei nicht als Szenario gespeichert. Das Konto wird trotzdem importiert.",
    'cfg_scene_saved':
        "Die Endpunktadressen der Datei wurden als Szenario „{scene}“ gespeichert.",
    'identity_provider_change_unsupported':
        "Der Typ eines Kontos lässt sich nicht ändern. Ein WARP-Konto und ein Organisationskonto können einander nicht ersetzen.",
  },
  'id': {
    'cfg_import_title': "Impor config.json",
    'cfg_import_subtitle':
        "Gunakan berkas akun yang dibuat oleh usque atau aplikasi Usque lain.",
    'cfg_relogin_title': "Masuk lagi",
    'cfg_choose_file': "Pilih config.json…",
    'cfg_change_file': "Pilih berkas lain…",
    'cfg_file_selected': "Berkas terpilih:",
    'cfg_file_none': "Belum ada berkas yang dipilih.",
    'cfg_zero_trust_switch': "Ini akun organisasi (Zero Trust)",
    'cfg_zero_trust_switch_hint':
        "Berkas dari usque asli tidak menyebutkan apakah akun milik organisasi. Berkas yang diekspor aplikasi ini menyebutkannya.",
    'cfg_note_consumer':
        "Alamat endpoint kustom di dalam berkas disimpan sebagai skenario baru yang terikat ke akun ini. Pengaturan endpoint akun Anda tidak berubah. Impor hanya berkas dari sumber tepercaya.",
    'cfg_note_zero_trust':
        "Alamat endpoint di dalam berkas hanya diterapkan pada akun organisasi ini, tanpa memeriksa apakah milik Cloudflare. Impor hanya berkas dari sumber tepercaya.",
    'cfg_export_title': "Ekspor config.json?",
    'cfg_export_body':
        "Berkas ini menyimpan kunci privat dan token akses akun ini dalam teks biasa, dengan format yang dibaca usque asli, beserta alamat endpoint. Siapa pun yang memilikinya dapat memakai akun ini, jadi jaga kerahasiaannya.",
    'cfg_export_body_zero_trust':
        "Berkas ini menyimpan kredensial perangkat ini yang diterbitkan organisasi dalam teks biasa, dengan format yang dibaca usque asli, beserta alamat endpoint. Siapa pun yang memilikinya dapat memakai perangkat ini. Menghapus akun di sini tidak mencabut perangkat: minta administrator menghapusnya di dasbor Zero Trust.",
    'cfg_export_action': "Ekspor",
    'cfg_err_invalid':
        "Ini bukan config.json usque yang dapat dipakai. Berkas harus berisi kunci akun, kunci publik endpoint, ID, token akses, dan kedua alamat.",
    'cfg_err_too_large':
        "Berkas terlalu besar untuk config.json (batasnya 32 KiB).",
    'cfg_err_team_required': "Masukkan nama tim organisasi untuk berkas ini.",
    'cfg_err_zero_trust_endpoint':
        "config.json akun organisasi harus berisi endpoint_v4 dan endpoint_v6.",
    'cfg_err_rejected':
        "Cloudflare menolak kredensial di berkas ini. Perangkat mungkin sudah dihapus.",
    'cfg_err_exists':
        "Akun ini sudah memiliki informasi masuk WARP yang berfungsi, jadi berkas tidak diimpor. Tambahkan akun baru.",
    'cfg_err_unavailable': "Versi ini tidak dapat mengimpor config.json.",
    'cfg_err_picker': "Pemilih berkas tidak tersedia atau sudah terbuka.",
    'cfg_err_read_failed': "Berkas tidak dapat dibaca.",
    'cfg_err_file_required': "Pilih config.json terlebih dahulu.",
    'cfg_err_provider_mismatch':
        "Jenis akun di berkas tidak cocok dengan akun ini. Akun WARP dan akun organisasi tidak dapat saling menggantikan.",
    'cfg_scene_library_full':
        "Pustaka skenario sudah penuh, jadi alamat endpoint dari berkas tidak akan disimpan sebagai skenario. Akun tetap diimpor.",
    'cfg_scene_saved':
        "Alamat endpoint dari berkas disimpan sebagai skenario “{scene}”.",
    'identity_provider_change_unsupported':
        "Jenis akun tidak dapat diubah. Akun WARP dan akun organisasi tidak dapat saling menggantikan.",
  },
  'it': {
    'cfg_import_title': "Importa config.json",
    'cfg_import_subtitle':
        "Usa un file account creato da usque o da un’altra app Usque.",
    'cfg_relogin_title': "Accedi di nuovo",
    'cfg_choose_file': "Scegli config.json…",
    'cfg_change_file': "Scegli un altro file…",
    'cfg_file_selected': "File scelto:",
    'cfg_file_none': "Nessun file scelto.",
    'cfg_zero_trust_switch': "È un account dell’organizzazione (Zero Trust)",
    'cfg_zero_trust_switch_hint':
        "I file dell’usque originale non indicano se l’account appartiene a un’organizzazione. Quelli esportati da questa app sì.",
    'cfg_note_consumer':
        "Gli indirizzi endpoint personalizzati del file vengono salvati come nuovo scenario associato a questo account. Le impostazioni endpoint dei tuoi account non cambiano. Importa solo file da una fonte attendibile.",
    'cfg_note_zero_trust':
        "Gli indirizzi endpoint del file vengono applicati solo a questo account dell’organizzazione, senza verificare che appartengano a Cloudflare. Importa solo file da una fonte attendibile.",
    'cfg_export_title': "Esportare config.json?",
    'cfg_export_body':
        "Il file contiene in chiaro la chiave privata e il token di accesso di questo account, nel formato letto dall’usque originale, insieme agli indirizzi endpoint. Chiunque lo possieda può usare l’account: tienilo riservato.",
    'cfg_export_body_zero_trust':
        "Il file contiene in chiaro le credenziali di questo dispositivo emesse dall’organizzazione, nel formato letto dall’usque originale, insieme agli indirizzi endpoint. Chiunque lo possieda può usare il dispositivo. Eliminare l’account qui non lo revoca: chiedi all’amministratore di rimuovere il dispositivo dal pannello Zero Trust.",
    'cfg_export_action': "Esporta",
    'cfg_err_invalid':
        "Non è un config.json di usque utilizzabile. Servono le chiavi dell’account, la chiave pubblica dell’endpoint, un ID, un token di accesso e i due indirizzi.",
    'cfg_err_too_large':
        "Il file è troppo grande per essere un config.json (limite: 32 KiB).",
    'cfg_err_team_required':
        "Inserisci il nome del team dell’organizzazione per questo file.",
    'cfg_err_zero_trust_endpoint':
        "Il config.json di un account dell’organizzazione deve contenere endpoint_v4 e endpoint_v6.",
    'cfg_err_rejected':
        "Cloudflare ha rifiutato le credenziali di questo file. Il dispositivo potrebbe essere stato rimosso.",
    'cfg_err_exists':
        "Questo account ha già dati di accesso WARP funzionanti, quindi il file non è stato importato. Aggiungi invece un nuovo account.",
    'cfg_err_unavailable': "Questa versione non può importare un config.json.",
    'cfg_err_picker': "Il selettore di file non è disponibile o è già aperto.",
    'cfg_err_read_failed': "Impossibile leggere il file.",
    'cfg_err_file_required': "Scegli prima un config.json.",
    'cfg_err_provider_mismatch':
        "Il tipo di account nel file non corrisponde a questo account. Un account WARP e un account dell’organizzazione non possono sostituirsi a vicenda.",
    'cfg_scene_library_full':
        "La libreria degli scenari è piena, quindi gli indirizzi endpoint del file non verranno salvati come scenario. L’account viene comunque importato.",
    'cfg_scene_saved':
        "Gli indirizzi endpoint del file sono stati salvati come scenario «{scene}».",
    'identity_provider_change_unsupported':
        "Il tipo di un account non può essere modificato. Un account WARP e un account dell’organizzazione non possono sostituirsi a vicenda.",
  },
  'pl': {
    'cfg_import_title': "Importuj config.json",
    'cfg_import_subtitle':
        "Użyj pliku konta utworzonego przez usque lub inną aplikację Usque.",
    'cfg_relogin_title': "Zaloguj się ponownie",
    'cfg_choose_file': "Wybierz config.json…",
    'cfg_change_file': "Wybierz inny plik…",
    'cfg_file_selected': "Wybrany plik:",
    'cfg_file_none': "Nie wybrano pliku.",
    'cfg_zero_trust_switch': "To konto organizacji (Zero Trust)",
    'cfg_zero_trust_switch_hint':
        "Pliki z oryginalnego usque nie wskazują, czy konto należy do organizacji. Pliki wyeksportowane przez tę aplikację to wskazują.",
    'cfg_note_consumer':
        "Niestandardowe adresy punktów końcowych z pliku zostaną zapisane jako nowy scenariusz powiązany z tym kontem. Ustawienia punktów końcowych Twoich kont się nie zmienią. Importuj tylko pliki z zaufanego źródła.",
    'cfg_note_zero_trust':
        "Adresy punktów końcowych z pliku zostaną zastosowane tylko do tego konta organizacji, bez sprawdzania, czy należą do Cloudflare. Importuj tylko pliki z zaufanego źródła.",
    'cfg_export_title': "Wyeksportować config.json?",
    'cfg_export_body':
        "Plik zawiera klucz prywatny i token dostępu tego konta jako zwykły tekst, w formacie czytanym przez oryginalne usque, razem z adresami punktów końcowych. Każdy, kto go ma, może korzystać z konta, więc zachowaj go w tajemnicy.",
    'cfg_export_body_zero_trust':
        "Plik zawiera dane uwierzytelniające tego urządzenia wydane przez organizację jako zwykły tekst, w formacie czytanym przez oryginalne usque, razem z adresami punktów końcowych. Każdy, kto go ma, może korzystać z urządzenia. Usunięcie konta tutaj nie unieważnia urządzenia: poproś administratora o usunięcie go w panelu Zero Trust.",
    'cfg_export_action': "Eksportuj",
    'cfg_err_invalid':
        "To nie jest użyteczny plik config.json usque. Musi zawierać klucze konta, klucz publiczny punktu końcowego, identyfikator, token dostępu i oba adresy.",
    'cfg_err_too_large':
        "Plik jest zbyt duży jak na config.json (limit to 32 KiB).",
    'cfg_err_team_required': "Wpisz nazwę zespołu organizacji dla tego pliku.",
    'cfg_err_zero_trust_endpoint':
        "Plik config.json konta organizacji musi zawierać endpoint_v4 i endpoint_v6.",
    'cfg_err_rejected':
        "Cloudflare odrzucił dane uwierzytelniające z tego pliku. Urządzenie mogło zostać usunięte.",
    'cfg_err_exists':
        "To konto ma już działające dane logowania WARP, więc nie zaimportowano pliku. Dodaj zamiast tego nowe konto.",
    'cfg_err_unavailable': "Ta wersja nie może zaimportować pliku config.json.",
    'cfg_err_picker': "Wybór pliku jest niedostępny lub już otwarty.",
    'cfg_err_read_failed': "Nie udało się odczytać pliku.",
    'cfg_err_file_required': "Najpierw wybierz plik config.json.",
    'cfg_err_provider_mismatch':
        "Typ konta w pliku nie pasuje do tego konta. Konto WARP i konto organizacji nie mogą się nawzajem zastępować.",
    'cfg_scene_library_full':
        "Biblioteka scenariuszy jest pełna, więc adresy punktów końcowych z pliku nie zostaną zapisane jako scenariusz. Konto zostanie zaimportowane mimo to.",
    'cfg_scene_saved':
        "Adresy punktów końcowych z pliku zapisano jako scenariusz „{scene}”.",
    'identity_provider_change_unsupported':
        "Typu konta nie można zmienić. Konto WARP i konto organizacji nie mogą się nawzajem zastępować.",
  },
  'th': {
    'cfg_import_title': "นำเข้า config.json",
    'cfg_import_subtitle': "ใช้ไฟล์บัญชีที่สร้างโดย usque หรือแอป Usque อื่น",
    'cfg_relogin_title': "ลงชื่อเข้าใช้อีกครั้ง",
    'cfg_choose_file': "เลือก config.json…",
    'cfg_change_file': "เลือกไฟล์อื่น…",
    'cfg_file_selected': "ไฟล์ที่เลือก:",
    'cfg_file_none': "ยังไม่ได้เลือกไฟล์",
    'cfg_zero_trust_switch': "นี่คือบัญชีองค์กร (Zero Trust)",
    'cfg_zero_trust_switch_hint':
        "ไฟล์จาก usque ต้นฉบับไม่ได้ระบุว่าบัญชีเป็นขององค์กรหรือไม่ แต่ไฟล์ที่ส่งออกจากแอปนี้ระบุไว้",
    'cfg_note_consumer':
        "ที่อยู่ปลายทางแบบกำหนดเองในไฟล์จะถูกบันทึกเป็นสถานการณ์ใหม่ที่ผูกกับบัญชีนี้ การตั้งค่าปลายทางของบัญชีต่าง ๆ จะไม่เปลี่ยนแปลง นำเข้าเฉพาะไฟล์จากแหล่งที่เชื่อถือได้",
    'cfg_note_zero_trust':
        "ที่อยู่ปลายทางในไฟล์จะถูกนำไปใช้กับบัญชีองค์กรนี้เท่านั้น โดยไม่ตรวจสอบว่าเป็นของ Cloudflare หรือไม่ นำเข้าเฉพาะไฟล์จากแหล่งที่เชื่อถือได้",
    'cfg_export_title': "ส่งออก config.json หรือไม่",
    'cfg_export_body':
        "ไฟล์นี้เก็บคีย์ส่วนตัวและโทเค็นการเข้าถึงของบัญชีนี้เป็นข้อความธรรมดา (ในรูปแบบที่ usque ต้นฉบับอ่านได้) พร้อมที่อยู่ปลายทาง ใครมีไฟล์นี้ก็ใช้บัญชีได้ โปรดเก็บเป็นความลับ",
    'cfg_export_body_zero_trust':
        "ไฟล์นี้เก็บข้อมูลรับรองของอุปกรณ์นี้ที่องค์กรออกให้เป็นข้อความธรรมดา (ในรูปแบบที่ usque ต้นฉบับอ่านได้) พร้อมที่อยู่ปลายทาง ใครมีไฟล์นี้ก็ใช้อุปกรณ์ได้ การลบบัญชีที่นี่ไม่ได้เพิกถอนอุปกรณ์ โปรดให้ผู้ดูแลระบบนำอุปกรณ์ออกจากแดชบอร์ด Zero Trust",
    'cfg_export_action': "ส่งออก",
    'cfg_err_invalid':
        "นี่ไม่ใช่ config.json ของ usque ที่ใช้ได้ ต้องมีคีย์ของบัญชี คีย์สาธารณะของปลายทาง ID โทเค็นการเข้าถึง และที่อยู่ทั้งสองรายการ",
    'cfg_err_too_large': "ไฟล์ใหญ่เกินกว่าจะเป็น config.json (จำกัด 32 KiB)",
    'cfg_err_team_required': "ป้อนชื่อทีมขององค์กรสำหรับไฟล์นี้",
    'cfg_err_zero_trust_endpoint':
        "config.json ของบัญชีองค์กรต้องมีทั้ง endpoint_v4 และ endpoint_v6",
    'cfg_err_rejected':
        "Cloudflare ปฏิเสธข้อมูลรับรองในไฟล์นี้ อุปกรณ์อาจถูกลบไปแล้ว",
    'cfg_err_exists':
        "บัญชีนี้มีข้อมูลเข้าสู่ระบบ WARP ที่ใช้งานได้อยู่แล้ว จึงไม่ได้นำเข้าไฟล์ โปรดเพิ่มบัญชีใหม่แทน",
    'cfg_err_unavailable': "เวอร์ชันนี้นำเข้า config.json ไม่ได้",
    'cfg_err_picker': "ตัวเลือกไฟล์ใช้งานไม่ได้หรือเปิดอยู่แล้ว",
    'cfg_err_read_failed': "อ่านไฟล์ไม่ได้",
    'cfg_err_file_required': "โปรดเลือก config.json ก่อน",
    'cfg_err_provider_mismatch':
        "ประเภทบัญชีในไฟล์ไม่ตรงกับบัญชีนี้ บัญชี WARP และบัญชีองค์กรไม่สามารถแทนที่กันได้",
    'cfg_scene_library_full':
        "คลังสถานการณ์เต็มแล้ว ที่อยู่ปลายทางในไฟล์จึงจะไม่ถูกบันทึกเป็นสถานการณ์ แต่บัญชียังคงถูกนำเข้าตามปกติ",
    'cfg_scene_saved': "บันทึกที่อยู่ปลายทางในไฟล์เป็นสถานการณ์ “{scene}” แล้ว",
    'identity_provider_change_unsupported':
        "ไม่สามารถเปลี่ยนประเภทบัญชีได้ บัญชี WARP และบัญชีองค์กรไม่สามารถแทนที่กันได้",
  },
  'uk': {
    'cfg_import_title': "Імпорт config.json",
    'cfg_import_subtitle':
        "Використайте файл облікового запису, створений usque або іншим застосунком Usque.",
    'cfg_relogin_title': "Увійти знову",
    'cfg_choose_file': "Вибрати config.json…",
    'cfg_change_file': "Вибрати інший файл…",
    'cfg_file_selected': "Вибраний файл:",
    'cfg_file_none': "Файл не вибрано.",
    'cfg_zero_trust_switch': "Це обліковий запис організації (Zero Trust)",
    'cfg_zero_trust_switch_hint':
        "Файли вихідного usque не вказують, чи належить обліковий запис організації. Файли, експортовані цим застосунком, вказують.",
    'cfg_note_consumer':
        "Власні адреси кінцевих точок із файлу зберігаються як новий сценарій, прив’язаний до цього облікового запису. Налаштування кінцевих точок ваших облікових записів не змінюються. Імпортуйте лише файли з надійного джерела.",
    'cfg_note_zero_trust':
        "Адреси кінцевих точок із файлу застосовуються лише до цього облікового запису організації, без перевірки їхньої належності Cloudflare. Імпортуйте лише файли з надійного джерела.",
    'cfg_export_title': "Експортувати config.json?",
    'cfg_export_body':
        "У файлі відкритим текстом зберігаються закритий ключ і токен доступу цього облікового запису (у форматі, який читає вихідний usque) разом з адресами кінцевих точок. Будь-хто, хто має файл, може користуватися обліковим записом, тому зберігайте його в таємниці.",
    'cfg_export_body_zero_trust':
        "У файлі відкритим текстом зберігаються облікові дані цього пристрою, видані організацією (у форматі, який читає вихідний usque), разом з адресами кінцевих точок. Будь-хто, хто має файл, може користуватися пристроєм. Видалення облікового запису тут не відкликає пристрій: попросіть адміністратора видалити його в панелі Zero Trust.",
    'cfg_export_action': "Експортувати",
    'cfg_err_invalid':
        "Це непридатний config.json від usque. У ньому мають бути ключі облікового запису, відкритий ключ кінцевої точки, ID, токен доступу й обидві адреси.",
    'cfg_err_too_large': "Файл завеликий для config.json (ліміт — 32 KiB).",
    'cfg_err_team_required':
        "Введіть назву команди організації для цього файлу.",
    'cfg_err_zero_trust_endpoint':
        "У config.json облікового запису організації мають бути і endpoint_v4, і endpoint_v6.",
    'cfg_err_rejected':
        "Cloudflare відхилив облікові дані з цього файлу. Можливо, пристрій було видалено.",
    'cfg_err_exists':
        "Цей обліковий запис уже має робочі дані входу WARP, тому файл не імпортовано. Додайте новий обліковий запис.",
    'cfg_err_unavailable': "Ця версія не може імпортувати config.json.",
    'cfg_err_picker': "Вибір файлу недоступний або вже відкритий.",
    'cfg_err_read_failed': "Не вдалося прочитати файл.",
    'cfg_err_file_required': "Спершу виберіть config.json.",
    'cfg_err_provider_mismatch':
        "Тип облікового запису у файлі не збігається з цим обліковим записом. Обліковий запис WARP і обліковий запис організації не можуть замінювати один одного.",
    'cfg_scene_library_full':
        "Бібліотека сценаріїв заповнена, тому адреси кінцевих точок із файлу не буде збережено як сценарій. Обліковий запис усе одно буде імпортовано.",
    'cfg_scene_saved':
        "Адреси кінцевих точок із файлу збережено як сценарій «{scene}».",
    'identity_provider_change_unsupported':
        "Тип облікового запису змінити не можна. Обліковий запис WARP і обліковий запис організації не можуть замінювати один одного.",
  },
  'vi': {
    'cfg_import_title': "Nhập config.json",
    'cfg_import_subtitle':
        "Dùng tệp tài khoản do usque hoặc một ứng dụng Usque khác tạo.",
    'cfg_relogin_title': "Đăng nhập lại",
    'cfg_choose_file': "Chọn config.json…",
    'cfg_change_file': "Chọn tệp khác…",
    'cfg_file_selected': "Tệp đã chọn:",
    'cfg_file_none': "Chưa chọn tệp.",
    'cfg_zero_trust_switch': "Đây là tài khoản tổ chức (Zero Trust)",
    'cfg_zero_trust_switch_hint':
        "Tệp từ usque gốc không cho biết tài khoản có thuộc tổ chức hay không. Tệp do ứng dụng này xuất thì có.",
    'cfg_note_consumer':
        "Các địa chỉ điểm cuối tùy chỉnh trong tệp được lưu thành một kịch bản mới gắn với tài khoản này. Cài đặt điểm cuối của các tài khoản không thay đổi. Chỉ nhập tệp từ nguồn đáng tin cậy.",
    'cfg_note_zero_trust':
        "Các địa chỉ điểm cuối trong tệp chỉ được áp dụng cho tài khoản tổ chức này, không kiểm tra xem chúng có thuộc Cloudflare hay không. Chỉ nhập tệp từ nguồn đáng tin cậy.",
    'cfg_export_title': "Xuất config.json?",
    'cfg_export_body':
        "Tệp lưu khóa riêng và mã thông báo truy cập của tài khoản này dưới dạng văn bản thuần (theo định dạng usque gốc đọc được), kèm các địa chỉ điểm cuối. Ai có tệp đều dùng được tài khoản, vì vậy hãy giữ kín.",
    'cfg_export_body_zero_trust':
        "Tệp lưu thông tin xác thực của thiết bị này do tổ chức cấp dưới dạng văn bản thuần (theo định dạng usque gốc đọc được), kèm các địa chỉ điểm cuối. Ai có tệp đều dùng được thiết bị. Xóa tài khoản ở đây không thu hồi thiết bị: hãy nhờ quản trị viên gỡ thiết bị khỏi bảng điều khiển Zero Trust.",
    'cfg_export_action': "Xuất",
    'cfg_err_invalid':
        "Đây không phải config.json của usque dùng được. Tệp cần có khóa tài khoản, khóa công khai của điểm cuối, ID, mã thông báo truy cập và cả hai địa chỉ.",
    'cfg_err_too_large': "Tệp quá lớn để là config.json (giới hạn 32 KiB).",
    'cfg_err_team_required': "Nhập tên nhóm của tổ chức cho tệp này.",
    'cfg_err_zero_trust_endpoint':
        "config.json của tài khoản tổ chức phải có cả endpoint_v4 và endpoint_v6.",
    'cfg_err_rejected':
        "Cloudflare đã từ chối thông tin xác thực trong tệp này. Thiết bị có thể đã bị gỡ.",
    'cfg_err_exists':
        "Tài khoản này đã có thông tin đăng nhập WARP hoạt động, nên tệp không được nhập. Hãy thêm tài khoản mới.",
    'cfg_err_unavailable': "Phiên bản này không thể nhập config.json.",
    'cfg_err_picker': "Bộ chọn tệp không khả dụng hoặc đã mở.",
    'cfg_err_read_failed': "Không thể đọc tệp.",
    'cfg_err_file_required': "Hãy chọn config.json trước.",
    'cfg_err_provider_mismatch':
        "Loại tài khoản trong tệp không khớp với tài khoản này. Tài khoản WARP và tài khoản tổ chức không thể thay thế nhau.",
    'cfg_scene_library_full':
        "Thư viện kịch bản đã đầy nên các địa chỉ điểm cuối trong tệp sẽ không được lưu thành kịch bản. Tài khoản vẫn được nhập như thường.",
    'cfg_scene_saved':
        "Đã lưu các địa chỉ điểm cuối trong tệp thành kịch bản “{scene}”.",
    'identity_provider_change_unsupported':
        "Không thể thay đổi loại tài khoản. Tài khoản WARP và tài khoản tổ chức không thể thay thế nhau.",
  },
};
