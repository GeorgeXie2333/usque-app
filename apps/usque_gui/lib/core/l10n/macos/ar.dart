const kMacDesktopAr = <String, String>{
  "macos_keychain_locked": "اتصل لفتح قفل هذا الحساب في سلسلة المفاتيح.",
  "macos_keychain_permission":
      "بانتظار الإذن بالوصول إلى الحساب. انقر على «اتصال» للمحاولة مجددًا واسمح لـ Usque بقراءة الحساب من سلسلة مفاتيح تسجيل الدخول.",
  "macos_keychain_unlock_title": "السماح بالوصول إلى سلسلة المفاتيح",
  "macos_keychain_unlock_body":
      "يطلب macOS موافقتك قبل أن يتمكن Usque من فتح حساباتك المحفوظة. أدخل كلمة سر تسجيل الدخول واختر «السماح دائمًا». موافقة واحدة تفتح جميع الحسابات حتى التحديث التالي لـ Usque.",
  "macos_keychain_unlock": "السماح بالوصول",
  "macos_service_title": "خدمة macOS في الخلفية",
  "macos_service_admin_hint":
      "يتطلب إصلاح الخدمة أو استعادة الشبكة أو إزالة الخدمة موافقة مسؤول النظام.",
  "macos_service_missing": "غير مثبّتة",
  "macos_service_incompatible": "الخدمة غير متاحة أو غير متوافقة",
  "macos_service_installed": "مثبّتة",
  "macos_service_install_hint":
      "تستخدم واجهة TUN ووكيل النظام هذه الخدمة. وافق على التثبيت بصلاحيات المسؤول. سيُفتح Usque مجددًا تلقائيًا عند اكتمال التثبيت.",
  "macos_service_refresh": "تحديث حالة الخدمة",
  "macos_service_more": "إجراءات أخرى للخدمة",
  "macos_service_status_failed":
      "تعذّرت قراءة حالة الخدمة. حدّث الحالة للمحاولة مجددًا.",
  "macos_service_relaunch_failed":
      "تم تثبيت الخدمة. تحقق من استعادة الشبكة، ثم أنهِ Usque وافتحه مجددًا.",
  "macos_service_helper_missing":
      "أعد تثبيت Usque من حزمة تتضمن أداة تثبيت الخدمة.",
  "macos_service_version": "الإصدار",
  "macos_service_protected": "لا تزال حماية الشبكة مفعّلة.",
  "macos_service_recovery": "لم تكتمل استعادة الشبكة.",
  "macos_service_ready": "واجهة TUN جاهزة.",
  "macos_service_gated":
      "تنتظر شبكة VPN الخاصة بالنظام في هذا الإصدار اكتمال اختبارها على هذه المنصة.",
  "macos_service_preflight": "لم تجتز الشبكة الفحص الأولي.",
  "macos_service_failed": "لم يكتمل الإجراء. يمكنك المحاولة مجددًا.",
  "macos_service_restart": "أعد فتح Usque لتطبيق التغيير على الخدمة.",
  "macos_service_disconnect": "اقطع الاتصال قبل إجراء صيانة للخدمة.",
  "macos_service_repair": "إصلاح أو تحديث",
  "macos_service_install": "السماح والتثبيت",
  "macos_service_restore": "استعادة الشبكة",
  "macos_service_uninstall": "إزالة الخدمة",
  "macos_install_required":
      "اسحب Usque إلى مجلد «التطبيقات»، ثم افتح تلك النسخة وحاول مجددًا.",
  "macos_login_approval":
      "اسمح بتشغيل Usque من إعدادات النظام ← عام ← عناصر تسجيل الدخول، ثم حاول مجددًا.",
  "macos_login_failed":
      "تعذّر على macOS تغيير عنصر تسجيل الدخول. راجع عناصر تسجيل الدخول في إعدادات النظام وحاول مجددًا.",
  "macos_proxy_agent_required":
      "لاستخدام وكيل النظام، ثبّت الخدمة أو حدّثها من الإعدادات ← خدمة macOS في الخلفية.",
  "macos_proxy_permission":
      "لم يُمنح الإذن باستخدام وكيل النظام. أعد تشغيل الوكيل لطلب الإذن مجددًا.",
  "macos_proxy_recovery":
      "لا تزال استعادة وكيل النظام معلّقة. اختر «قطع الاتصال والخروج» مجددًا لإكمال التنظيف. إذا ألغيت طلب الإذن، فيمكنك المحاولة مرة أخرى.",
  "macos_proxy_failed":
      "تعذّر تطبيق إعدادات وكيل النظام. تحقق من خدمة الشبكة النشطة وحاول مجددًا.",
  "macos_warp_connection_required":
      "لا تزال حماية VPN مفعّلة. حاول قطع الاتصال مجددًا، ثم حدّث VPN Gate. يحافظ اتصال WARP المؤقت على إعدادات سلسلة الوكلاء المحفوظة.",
  "macos_output_unavailable":
      "تحقق من توفر واجهة TUN في الإعدادات ← خدمة macOS في الخلفية.",
  "macos_proxy_unavailable":
      "لاستخدام وكيل النظام، ثبّت خدمة macOS في الخلفية أو أصلحها من الإعدادات.",
  "macos_kill_switch_unavailable":
      "يتطلب مفتاح قطع الاتصال واجهة TUN للنظام. تحقق من حالتها في الإعدادات ← خدمة macOS في الخلفية.",
  "macos_quit_failed":
      "لم يكتمل التنظيف بعد قطع الاتصال. اختر «قطع الاتصال والخروج» مجددًا. ستظل النافذة مفتوحة إلى أن يكتمل التنظيف.",
  "macos_agent_quit_failed":
      "تعذّر التأكد من اكتمال التنظيف. افتح الإعدادات ← خدمة macOS في الخلفية. أصلح الخدمة إن لم تكن متاحة أو استعد الشبكة إذا كانت الاستعادة معلّقة. ثم اختر «قطع الاتصال والخروج» مجددًا.",
  "macos_onboarding_permissions_body":
      "يمكنك تثبيت خدمة الخلفية الآن أو لاحقًا من الإعدادات. يعرض macOS اسم osascript عندما يطلب Usque موافقة المسؤول.",
  "macos_service_continue": "تم تثبيت الخدمة. يمكنك متابعة الإعداد.",
  "macos_service_checking": "جارٍ التحقق من حالة الخدمة…",
  "macos_service_working": "في انتظار التفويض والتحقق من النتيجة…",
};
