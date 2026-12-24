const kMacDesktopVi = <String, String>{
  "macos_keychain_locked": "Kết nối để mở khóa tài khoản này trong Chuỗi khóa.",
  "macos_keychain_permission":
      "Quyền truy cập tài khoản đang chờ phê duyệt. Nhấp vào “Kết nối” để thử lại và cho phép Usque đọc tài khoản từ chuỗi khóa đăng nhập của bạn.",
  "macos_keychain_unlock_title": "Cho phép truy cập Chuỗi khóa",
  "macos_keychain_unlock_body":
      "macOS cần bạn chấp thuận trước khi Usque có thể mở các tài khoản đã lưu. Nhập mật khẩu đăng nhập và chọn “Luôn cho phép”. Một lần chấp thuận sẽ mở tất cả tài khoản cho đến lần cập nhật Usque tiếp theo.",
  "macos_keychain_unlock": "Cho phép truy cập",
  "macos_service_title": "Dịch vụ nền macOS",
  "macos_service_admin_hint":
      "Cần có sự cho phép của quản trị viên để sửa dịch vụ, khôi phục mạng hoặc gỡ dịch vụ.",
  "macos_service_missing": "Chưa cài đặt",
  "macos_service_incompatible": "Dịch vụ không khả dụng hoặc không tương thích",
  "macos_service_installed": "Đã cài đặt",
  "macos_service_install_hint":
      "TUN và proxy hệ thống sử dụng dịch vụ này. Hãy cho phép cài đặt bằng quyền quản trị viên. Usque sẽ tự mở lại sau khi cài đặt xong.",
  "macos_service_refresh": "Làm mới trạng thái dịch vụ",
  "macos_service_more": "Thao tác khác với dịch vụ",
  "macos_service_status_failed":
      "Không đọc được trạng thái dịch vụ. Hãy làm mới để thử lại.",
  "macos_service_relaunch_failed":
      "Đã cài đặt dịch vụ. Hãy kiểm tra xem mạng đã được khôi phục chưa, rồi thoát và mở lại Usque.",
  "macos_service_helper_missing":
      "Hãy cài đặt lại Usque từ gói có kèm trình cài đặt dịch vụ.",
  "macos_service_version": "Phiên bản",
  "macos_service_protected": "Chế độ bảo vệ mạng vẫn hoạt động.",
  "macos_service_recovery": "Chưa khôi phục mạng xong.",
  "macos_service_ready": "TUN đã sẵn sàng.",
  "macos_service_gated":
      "VPN hệ thống trong bản dựng này đang chờ hoàn tất kiểm thử trên nền tảng.",
  "macos_service_preflight": "Mạng chưa vượt qua bước kiểm tra sơ bộ.",
  "macos_service_failed": "Thao tác chưa hoàn tất. Bạn có thể thử lại.",
  "macos_service_restart": "Mở lại Usque để áp dụng thay đổi cho dịch vụ.",
  "macos_service_disconnect": "Hãy ngắt kết nối trước khi bảo trì dịch vụ.",
  "macos_service_repair": "Sửa chữa / cập nhật",
  "macos_service_install": "Cho phép và cài đặt",
  "macos_service_restore": "Khôi phục mạng",
  "macos_service_uninstall": "Gỡ cài đặt dịch vụ",
  "macos_install_required":
      "Kéo Usque vào thư mục Ứng dụng, mở bản sao đó rồi thử lại.",
  "macos_login_approval":
      "Cho phép Usque trong Cài đặt hệ thống → Cài đặt chung → Mục đăng nhập, rồi thử lại.",
  "macos_login_failed":
      "macOS không thể thay đổi mục đăng nhập. Hãy kiểm tra các mục đăng nhập trong Cài đặt hệ thống rồi thử lại.",
  "macos_proxy_agent_required":
      "Để sử dụng proxy hệ thống, hãy cài đặt hoặc cập nhật dịch vụ trong Cài đặt → Dịch vụ nền macOS.",
  "macos_proxy_permission":
      "Chưa được cấp quyền sử dụng proxy hệ thống. Bật lại proxy để yêu cầu quyền lần nữa.",
  "macos_proxy_recovery":
      "Proxy hệ thống đang chờ khôi phục. Chọn lại “Ngắt kết nối và thoát” để hoàn tất việc dọn dẹp. Bạn vẫn có thể thử lại nếu hủy yêu cầu cấp quyền.",
  "macos_proxy_failed":
      "Không thể áp dụng proxy hệ thống. Hãy kiểm tra dịch vụ mạng đang hoạt động rồi thử lại.",
  "macos_warp_connection_required":
      "Chế độ bảo vệ VPN vẫn hoạt động. Hãy thử ngắt kết nối lần nữa rồi làm mới VPN Gate. Kết nối WARP tạm thời giữ nguyên cấu hình chuỗi proxy đã lưu.",
  "macos_output_unavailable":
      "Kiểm tra xem TUN có khả dụng hay không trong Cài đặt → Dịch vụ nền macOS.",
  "macos_proxy_unavailable":
      "Để sử dụng proxy hệ thống, hãy cài đặt hoặc sửa dịch vụ nền macOS trong Cài đặt.",
  "macos_kill_switch_unavailable":
      "Kill Switch cần TUN hệ thống. Hãy kiểm tra trạng thái trong Cài đặt → Dịch vụ nền macOS.",
  "macos_quit_failed":
      "Chưa dọn dẹp xong sau khi ngắt kết nối. Hãy chọn lại “Ngắt kết nối và thoát”. Cửa sổ sẽ vẫn mở cho đến khi hoàn tất.",
  "macos_agent_quit_failed":
      "Không thể xác nhận việc dọn dẹp đã hoàn tất. Trong Cài đặt → Dịch vụ nền macOS, hãy sửa dịch vụ nếu không khả dụng hoặc khôi phục mạng nếu việc khôi phục còn dang dở. Sau đó chọn lại “Ngắt kết nối và thoát”.",
  "macos_onboarding_permissions_body":
      "Bạn có thể cài đặt dịch vụ nền ngay bây giờ hoặc cài đặt sau trong Cài đặt. macOS hiển thị osascript khi Usque yêu cầu quyền quản trị viên.",
  "macos_service_continue":
      "Dịch vụ đã được cài đặt. Bạn có thể tiếp tục thiết lập.",
  "macos_service_checking": "Đang kiểm tra trạng thái dịch vụ…",
  "macos_service_working": "Đang chờ cấp quyền và xác minh kết quả…",
};
