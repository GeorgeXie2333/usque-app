const kProtonFa = <String, String>{
  'guest_unavailable_macos':
      'ورود مهمان در macOS در دسترس نیست. با حساب Proton وارد شوید.',
  'verification_unavailable_macos':
      'Proton به تأیید انسانی نیاز دارد که در این برنامه macOS پشتیبانی نمی‌شود. از حساب Proton دیگری استفاده کنید یا پیکربندی WireGuard را وارد کنید.',
  'empty_login': 'برای افزودن حساب Proton وارد شوید.',
  'fallback_account':
      'دسترسی به Proton ممکن نشد. یک حساب WARP موجود را انتخاب کنید و دوباره تلاش کنید.',
  'fallback_failed':
      'اتصال از طریق WARP برقرار نشد. حساب WARP انتخاب‌شده و شبکه را بررسی کنید و دوباره تلاش کنید.',
  'fallback_starting': 'در حال اتصال از طریق WARP…',
  'fallback_active':
      'این عملیات حساب، از جمله تأیید هویت، از طریق WARP انجام می‌شود.',
  'connection_api':
      'درخواست API به Proton ناموفق بود. دوباره تلاش کنید یا حساب Proton را در بخش پروکسی زنجیره‌ای بررسی کنید.',
  'connection_authentication':
      'مجوزدهی Proton ناموفق بود. بخش پروکسی زنجیره‌ای را باز کنید و دوباره وارد Proton شوید.',
  'connection_certificate':
      'Proton گواهی اتصال را رد کرد و بازیابی نیز ناموفق بود. دوباره متصل شوید یا دوباره وارد Proton شوید.',
  'connection_restricted':
      'سرور Proton موقتاً محدود شده است. دوباره تلاش کنید یا سرور دیگری انتخاب کنید.',
  'connection_sessions':
      'به سقف اتصال‌های هم‌زمان Proton رسیده‌اید. یک نشست دیگر Proton را قطع کنید و دوباره تلاش کنید.',
  'connection_key':
      'Proton این کلید اتصال را در چند نشست شناسایی کرده است. نشست دیگر را قطع کنید و دوباره تلاش کنید.',
  'connection_policy':
      'Proton این اتصال را طبق سیاست حساب یا استفاده محدود کرده است. حساب را بررسی کنید یا سرور دیگری انتخاب کنید.',
  'connection_server':
      'سرور Proton نتوانست مجوز اتصال را صادر کند. سرور دیگری را امتحان کنید.',
  'connection_protocol':
      'پاسخ اتصال Proton قابل اعتبارسنجی نبود. دوباره تلاش کنید یا سرور دیگری انتخاب کنید.',
  'connection_transport':
      'دسترسی به Proton ممکن نشد. شبکه را بررسی کنید یا سرور دیگری انتخاب کنید.',
  'connection_reconnect': 'مجوز Proton تمدید شد. در حال اتصال مجدد…',
  'connection_review':
      'بخش پروکسی زنجیره‌ای را باز کنید و حساب Proton و سرور انتخاب‌شده را بررسی کنید.',
  'connection_retry':
      'اتصال Proton را دوباره امتحان کنید یا سرور دیگری انتخاب کنید.',
  'title': 'Proton VPN',
  'guest': 'ادامه به‌عنوان مهمان',
  'guest_explanation':
      'Usque برای شما یک حساب مهمان Proton VPN می‌سازد. به نشانی ایمیل یا گذرواژه نیازی نیست.',
  'independent_client':
      'Proton AG سرویس Proton VPN را ارائه می‌دهد. Usque یک برنامهٔ شخص ثالث است و وابستگی‌ای به Proton AG ندارد.',
  'terms': 'شرایط استفاده از خدمات Proton',
  'privacy_policy': 'سیاست حفظ حریم خصوصی Proton',
  'vpn_privacy': 'سیاست حفظ حریم خصوصی Proton VPN',
  'consent':
      'شرایط استفاده از خدمات و سیاست حفظ حریم خصوصی Proton را خوانده‌ام و می‌پذیرم. سیاست حفظ حریم خصوصی Proton VPN را نیز خوانده‌ام.',
  'agree_continue': 'پذیرش و ادامه',
  'login': 'ورود به Proton',
  'username': 'نام کاربری',
  'password': 'گذرواژه',
  'totp': 'کد برنامهٔ احراز هویت',
  'submit': 'ادامه',
  'verify': 'تکمیل تأیید هویت',
  'verification_hint': 'معما را در پنجرهٔ رسمی تأیید هویت حل کنید.',
  'choose_node': 'انتخاب سرور رایگان',
  'working': 'در حال آماده‌سازی Proton VPN…',
  'waiting_totp': 'برای ادامه کد برنامهٔ احراز هویت را وارد کنید.',
  'waiting_verification': 'تأیید هویت لازم است',
  'waiting_node': 'برای تکمیل راه‌اندازی یک سرور انتخاب کنید.',
  'completed':
      'حساب ذخیره شد. برای استفاده از Proton VPN آن را انتخاب و تغییرات را اعمال کنید.',
  'cancelled': 'راه‌اندازی لغو شد',
  'failed':
      'راه‌اندازی Proton ناموفق بود. هر زمان آماده بودید دوباره تلاش کنید.',
  'result_unconfirmed':
      'نتیجهٔ راه‌اندازی Proton تأیید نشده است. برای ادامه وضعیت را تازه‌سازی کنید یا پیش از شروع دوباره، راه‌اندازی فعلی را لغو کنید.',
  'unavailable': 'Proton VPN در این نسخه از Usque در دسترس نیست.',
  'bad_credentials':
      'نام کاربری Proton، گذرواژه یا کد احراز هویت را بررسی کنید.',
  'rate_limited':
      'Proton این درخواست را محدود کرد. پیش از تلاش دوباره کمی صبر کنید.',
  'network':
      'دسترسی به Proton ممکن نشد. شبکه یا VPN را بررسی کنید و دوباره تلاش کنید.',
  'verification_failed':
      'تأیید هویت تکمیل نشد. راه‌اندازی را دوباره شروع کنید.',
  'verification_invalid':
      'Proton نتیجهٔ تأیید هویت را رد کرد. برای دریافت تأیید هویت جدید، راه‌اندازی را دوباره شروع کنید.',
  'accounts': 'حساب‌های Proton',
  'add_account': 'افزودن حساب',
  'account_actions': 'عملیات حساب',
  'resolve_on_connect': 'سرور و مجوز هنگام اتصال بررسی می‌شوند.',
  'account': 'حساب Proton',
  'signed_in': 'وارد شده‌اید',
  'session_requires_login': 'نشست نیازمند ورود است',
  'selected_server': 'سرور',
  'automatic_server': 'خودکار',
  'automatic_hint': 'هنگام اتصال، سرور با کمترین تأخیر انتخاب شود.',
  'available_servers': 'سرورهای در دسترس',
  'choose_server': 'انتخاب سرور',
  'search_servers': 'جست‌وجو بر اساس نام، کشور یا شهر',
  'load_servers': 'بارگذاری فهرست سرورها',
  'change_server': 'تغییر سرور',
  'refresh_servers': 'تازه‌سازی فهرست',
  'remove_account': 'حذف حساب',
  'remove_account_confirm':
      'این حساب و انتخاب سرور ذخیره‌شدهٔ آن حذف شود؟ خروج از حساب، نشست‌های ذخیره‌شدهٔ این برنامه را هم باطل می‌کند. حذف فقط از دستگاه، نشست‌های راه دور را تغییر نمی‌دهد. انتخاب ذخیره‌شدهٔ پروکسی زنجیره‌ای پاک خواهد شد.',
  'forget_local': 'حذف فقط از دستگاه',
  'sign_out_remove': 'خروج و حذف',
  'current_account': 'حساب متصل',
  'saved_account': 'انتخاب ذخیره‌شده',
  'next_connection': 'انتخاب سرور برای اتصال بعدی ذخیره شد.',
  'disconnect_to_change':
      'پیش از تغییر سرور یا حذف حساب، اتصال این حساب را قطع کنید.',
  'cleanup_pending':
      'ابطال نشست قبلی تأیید نشد. دوباره از حساب خارج شوید یا به‌طور صریح حذف حساب فقط از دستگاه را انتخاب کنید.',
  'selected_server_unavailable':
      'سرور انتخاب‌شده در دسترس نیست. سرور دیگری یا گزینهٔ خودکار را انتخاب کنید.',
  'close': 'بستن',
  'verification_error': 'خطای تأیید هویت',
  'refresh': 'تمدید مجوز یا تغییر سرور',
  'logout': 'خروج و حذف',
  'forget': 'حذف فقط از این دستگاه',
  'forget_confirm':
      'این پیکربندی Proton و نشست ذخیره‌شدهٔ آن از این دستگاه حذف شود؟ این کار نشست راه دور Proton را باطل نمی‌کند.',
  'removed': 'حساب Proton از این دستگاه حذف شد.',
  'needs_login': 'ورود دوباره',
  'expires': 'انقضای مجوز',
  'unsupported_second_factor':
      'این حساب به روشی برای ورود نیاز دارد که اینجا پشتیبانی نمی‌شود.',
  'reauthentication_required': 'برای تمدید این نشست Proton دوباره وارد شوید.',
  'profile_in_use': 'پیش از تغییر یا حذف این حساب، اتصال آن را قطع کنید.',
  'session_busy':
      'عملیات دیگری در Proton هنوز در حال اجراست. صبر کنید یا ابتدا آن را لغو کنید.',
  'api_rejected':
      'Proton این درخواست را رد کرد. کدهای زیر پاسخ سرور را مشخص می‌کنند.',
  'session_not_allowed': 'Proton به این کلاینت اجازهٔ ایجاد نشست نمی‌دهد.',
  'credentialless_disabled': 'دسترسی مهمان Proton در حال حاضر در دسترس نیست.',
  'no_free_nodes':
      'Proton هیچ سرور WireGuard در دسترسی برای این حساب برنگرداند.',
  'invalid_directory': 'Proton فهرست سروری با قالب پشتیبانی‌نشده برگرداند.',
  'invalid_client_configuration':
      'Proton هیچ پورت WireGuard قابل استفاده‌ای برنگرداند.',
  'stage': 'مرحلهٔ ناموفق',
  'stage_anonymous_session': 'ایجاد نشست ناشناس',
  'stage_credentialless': 'ایجاد حساب مهمان',
  'stage_session_scopes': 'بررسی مجوز مهمان',
  'stage_protected_user': 'بررسی حساب',
  'stage_vpn_permissions': 'بررسی دسترسی VPN',
  'stage_session_refresh': 'تمدید نشست',
  'stage_srp_info': 'شروع ورود',
  'stage_srp_proof': 'تأیید ورود',
  'stage_totp': 'تأیید کد احراز هویت',
  'stage_directory': 'بارگذاری سرورها',
  'stage_certificate': 'درخواست مجوز VPN',
  'stage_secure_storage': 'ذخیرهٔ پیکربندی',
  'stage_session_revoke': 'ابطال نشست',
  'expired':
      'مهلت درخواست تأیید هویت یا ورود اطلاعات تمام شد. راه‌اندازی را دوباره شروع کنید.',
  'underlay_changed':
      'محیط شبکه تغییر کرده است. راه‌اندازی را دوباره شروع کنید.',
  'remote_unknown': 'ابطال نشست راه دور تأیید نشد.',
  'cancelled_remote_unknown':
      'در این دستگاه لغو شد. ابطال نشست راه دور تأیید نشد.',
  'privacy':
      'گذرواژه فقط برای ورود استفاده می‌شود. نشست‌ها و کلیدها در این دستگاه محافظت می‌شوند.',
  'empty': 'برای افزودن حساب Proton وارد شوید یا به‌عنوان مهمان ادامه دهید.',
};
