/// Supplemental feature strings for Vietnamese.
/// Not a full catalog: do not define app_version.
const Map<String, String> kUiWorkflowVi = <String, String>{
  'preview_banner': 'Xem trước giao diện · dữ liệu mô phỏng · không chạy VPN',
  'preview_reset': 'Đặt lại bản xem trước',
  'preview_restart_onboarding': 'Bắt đầu lại thiết lập ban đầu',
  'home_local_proxies': 'Proxy cục bộ',
  'home_manage_proxies': 'Quản lý proxy',
  'home_exit_ip': 'IP lối ra:',
  'home_enabled_interfaces': 'Đã bật: {interfaces}',
  'home_system_proxy': 'Proxy hệ thống',
  'home_tun_hint': 'Tiếp quản lưu lượng của ứng dụng trên thiết bị này',
  'home_system_proxy_hint':
      'Ứng dụng tuân theo proxy hệ thống sẽ dùng proxy HTTP',
  'home_system_proxy_requires_http': 'Hãy bật proxy HTTP cục bộ trước.',
  'proxy_switches_hint': 'Công tắc có hiệu lực ngay.',
  'cc_label': 'Kiểm soát tắc nghẽn HTTP/3',
  'cc_help': 'Có hiệu lực ở lần kết nối thủ công tiếp theo.',
  'cc_upgrade': 'Cập nhật Usque trong Cài đặt.',
  'cc_h2': 'Tùy chọn này chỉ ảnh hưởng đến kết nối HTTP/3.',
  'cc_saved': 'Đã lưu',
  'cc_pending': 'Chờ lần kết nối thủ công tiếp theo.',
  'save_changes': 'Áp dụng thay đổi',
  'saving_changes': 'Đang áp dụng thay đổi…',
  'unsaved_changes': 'Thay đổi chưa áp dụng',
  'changes_applied': 'Đã áp dụng thay đổi',
  'changes_apply_hint':
      'Chỉnh sửa có hiệu lực sau khi bạn chọn “Áp dụng thay đổi”.',
  'changes_failed':
      'Không thể áp dụng thay đổi. Hãy xem lại giá trị đã lưu rồi thử lại.',
  'form_errors': 'Kiểm tra các trường được tô sáng trước khi áp dụng thay đổi.',
  'discard_changes_title': 'Bỏ các thay đổi chưa áp dụng?',
  'discard_changes_body': 'Các chỉnh sửa chưa áp dụng sẽ bị mất.',
  'keep_editing': 'Tiếp tục chỉnh sửa',
  'discard_changes': 'Bỏ thay đổi',
  'listener_port_conflict': '{protocol} đang dùng cổng {port} ở địa chỉ này.',
  'invalid_port': 'Nhập cổng từ 1 đến 65535.',
  'listener_exposure': 'Địa chỉ trình lắng nghe cho phép truy cập LAN',
  'invalid_ipv4': 'Nhập địa chỉ IPv4 hợp lệ, ví dụ 127.0.0.1.',
  'invalid_ipv6': 'Nhập địa chỉ IPv6 hợp lệ, ví dụ ::1.',
  'output_running': 'Đang chạy',
  'output_waiting': 'Đã bật · chưa chạy',
  'output_disabled': 'Đã tắt',
  'output_starting': 'Đang khởi động',
  'output_stopping': 'Đang dừng',
  'output_reconnecting': 'Đang kết nối lại',
  'output_degraded': 'Hạn chế',
  'output_error': 'Lỗi',
  'output_unknown': 'Không có trạng thái',
  'shared_network_scope': 'Cài đặt mạng được dùng chung cho mọi tài khoản.',
  'connection_details': 'Chi tiết kết nối',
  'home_overview': 'Tổng quan kết nối',
  'home_exit_region': 'Khu vực lối ra',
  'home_kill_switch': 'Kill Switch',
  'home_traffic': 'Lưu lượng',
  'home_traffic_window': '60 giây gần nhất',
  'home_traffic_idle': 'Lưu lượng sẽ hiển thị sau khi kết nối',
  'home_traffic_waiting': 'Đang chờ dữ liệu lưu lượng',
  'home_traffic_unavailable': 'Chưa có lịch sử lưu lượng',
  'home_traffic_stale': 'Cập nhật lưu lượng bị chậm',
  'home_outputs_retry': 'VPN và proxy cho lần kết nối tiếp theo',
  'connection_protection_group': 'Kết nối & bảo vệ',
  'proxy_routing_group': 'Proxy & định tuyến',
  'application_group': 'Ứng dụng',
  'tools_group': 'Công cụ',
  'reset_draft_hint':
      'Giá trị mặc định sẽ được nạp vào biểu mẫu này. Áp dụng thay đổi để chúng có hiệu lực.',
  'error_generic': 'Đã xảy ra lỗi',
};

const Map<String, String> kNetworkQualityVi = <String, String>{
  'nq_range': 'Phạm vi',
  'nq_bytes': "Số byte",
  'diag_check_quality_rtt': 'Thời gian khứ hồi',
  'diag_check_quality_packet_loss': 'Mất gói',
  'diag_check_quality_queue_pressure': 'Áp lực hàng đợi',
  'diag_check_quality_pmtu': 'MTU đường dẫn',
  'diag_check_transport_migration_capability':
      'Chuyển mạng trong cùng phiên bản IP',
  'diag_check_dns_direct_encrypted_configuration': 'Cấu hình DNS trực tiếp',
  'diag_check_dns_direct_encrypted_runtime_state':
      'Trạng thái chạy DNS trực tiếp',
  'diag_check_dns_direct_encrypted_reachability': 'Khả năng tới DNS mã hóa',
  'diag_check_transport_h3_path_validation_probe': 'Bắt tay QUIC độc lập',
  'nq_finding_unavailable': 'Phép đo này không có trong trạng thái hiện tại.',
  'nq_finding_invalid_configuration': 'Cấu hình DNS tùy chỉnh không hợp lệ.',
  'nq_finding_dns_system':
      'Đang dùng DNS của mạng hiện tại. Kiểm tra DNS mã hóa không áp dụng trong trường hợp này.',
  'nq_finding_unsupported':
      'Cập nhật Usque để dùng DNS mã hóa. Ứng dụng không tự chuyển sang DNS không mã hóa.',
  'nq_finding_dns_custom_valid':
      'Cấu hình DNS mã hóa tùy chỉnh hợp lệ. Đã tắt dự phòng sang DNS không mã hóa.',
  'nq_finding_stale': 'Số liệu đã cũ hoặc mạng vật lý đã đổi.',
  'nq_finding_rtt_high': 'Thời gian khứ hồi đo được đang cao.',
  'nq_finding_healthy': 'Các chỉ số kết nối đo được đều bình thường.',
  'nq_finding_loss_high': 'Mất gói trong khoảng đo đang cao.',
  'nq_finding_queue_pressure':
      'Trong kết nối này có dữ liệu đang chờ gửi hoặc đã bị loại bỏ.',
  'nq_finding_pmtu_degraded':
      'Không thể xác nhận kích thước gói tin phù hợp với đường truyền.',
  'nq_finding_migration_reconnect': 'Cần kết nối lại sau khi chuyển mạng.',
  'nq_finding_dns_changed': 'Chế độ DNS đã lưu khác với kết nối đang chạy.',
  'nq_finding_dns_runtime': 'DNS mã hóa đang hoạt động.',
  'nq_finding_dns_degraded':
      'DNS mã hóa gặp sự cố. Các truy vấn thất bại không được gửi đến DNS không mã hóa của mạng hiện tại.',
  'nq_finding_probe_unsafe': 'Phép đo này không có trong trạng thái hiện tại.',
  'nq_finding_probe_success': 'Kiểm tra này đã đạt.',
  'nq_finding_probe_cancelled': 'Kiểm tra này đã bị hủy.',
  'nq_finding_probe_timeout': 'Kiểm tra chẩn đoán đã hết thời gian chờ',
  'nq_finding_probe_failed': 'Kiểm tra này thất bại.',
  'diag_fix_nq_profile':
      'Xem lại các trường DNS tùy chỉnh và tên chứng chỉ. Đừng tắt xác minh TLS.',
  'diag_fix_nq_retry': 'Đợi mạng ổn định, rồi thử lại.',
  'diag_fix_nq_network':
      'Kiểm tra kết nối cục bộ và so sánh mẫu mới trước khi đổi cài đặt.',
  'diag_fix_nq_reconnect': 'Kết nối lại để áp dụng cấu hình đã lưu.',
  'nav_network_quality': 'Chất lượng',
  'network_quality': 'Chất lượng mạng',
  'nq_subtitle': 'Độ trễ, mất gói và thông lượng.',
  'nq_local_only': 'Chỉ đo cục bộ. Không tải gì lên.',
  'nq_doctor': 'Chạy Network Doctor',
  'nq_doctor_help':
      'Kiểm tra tiêu chuẩn không gửi lưu lượng hay thay đổi cài đặt.',
  'nq_live': 'Trực tiếp',
  'nq_stale': 'Số liệu đã cũ',
  'nq_updated': 'Mẫu gần nhất',
  'nq_seconds': '{count} giây trước',
  'nq_good': 'Tốt',
  'nq_fair': 'Khá',
  'nq_poor': 'Kém',
  'nq_limited': 'Dữ liệu hạn chế',
  'nq_disconnected': 'Đã ngắt kết nối',
  'nq_connecting': 'Đang kết nối',
  'nq_connected': 'Đã kết nối',
  'nq_unavailable': 'Không có sẵn',
  'nq_not_ready': 'Chưa sẵn sàng',
  'nq_unsupported': 'Không được hỗ trợ',
  'nq_capability_missing':
      'Phiên bản này không thể hiển thị chất lượng kết nối. Bạn vẫn có thể kết nối và ngắt kết nối. Hãy cập nhật Usque trong Cài đặt.',
  'nq_empty': 'Kết nối để xem số liệu đo.',
  'nq_stale_help': 'Cập nhật đã tạm dừng. Đang hiển thị số liệu gần nhất.',
  'nq_rtt': 'Thời gian khứ hồi',
  'nq_latest': 'Mới nhất',
  'nq_smoothed': 'Đã làm mượt',
  'nq_minimum': 'Tối thiểu',
  'nq_h2_ping': 'PING giao thức HTTP/2',
  'nq_h3_rtt': 'Đo đường QUIC',
  'nq_throughput': 'Thông lượng',
  'nq_download': 'Tải xuống',
  'nq_upload': 'Tải lên',
  'nq_one_second': '1 giây',
  'nq_five_seconds': 'Trung bình 5 giây',
  'nq_loss': 'Mất gói',
  'nq_loss_h2': 'HTTP/2 không cho thấy mất gói tương đương.',
  'nq_loss_interval': 'Đo trên khoảng gần nhất; không phải mất gói cả đời.',
  'nq_congestion': 'Tắc nghẽn',
  'nq_cwnd': 'Cửa sổ tắc nghẽn',
  'nq_in_flight': 'Byte đang truyền',
  'nq_send_rate': 'Tốc độ giao',
  'nq_h2_window': 'Cửa sổ nhận HTTP/2',
  'nq_stream_window': "Cửa sổ luồng",
  'nq_connection_window': 'Kết nối',
  'nq_stalls': 'Khựng vì dung lượng',
  'nq_pmtu': 'MTU đường dẫn',
  'nq_outer_pmtu': 'Giới hạn tải UDP ngoài',
  'nq_inner_payload': 'Giới hạn tải CONNECT-IP',
  'nq_pmtu_help':
      'Kích thước gói tin mà đường truyền có thể chuyển được. Usque tự động kiểm tra để giúp tránh mất gói; việc này không tăng MTU của VPN đã đặt trong Cài đặt mạng nâng cao.',
  'nq_migration': 'Chuyển mạng',
  'nq_migration_help':
      'Cố gắng giữ kết nối khi chuyển giữa Wi-Fi và dữ liệu di động. Hai mạng phải dùng cùng phiên bản IP, tức IPv4 hoặc IPv6.',
  'nq_attempts': 'Lần thử',
  'nq_successes': 'Thành công',
  'nq_failures': 'Thất bại',
  'nq_last_duration': 'Thời lượng gần nhất',
  'nq_direct_dns': 'DNS trực tiếp',
  'nq_system_dns': 'DNS của mạng hiện tại',
  'nq_doh': 'DNS over HTTPS',
  'nq_dot': 'DNS over TLS',
  'nq_ready': 'Sẵn sàng',
  'nq_degraded': 'Suy giảm',
  'nq_timeouts': 'Hết thời gian',
  'nq_last_rtt': 'RTT gần nhất',
  'nq_dns_redacted':
      'Tên miền và địa chỉ IP của máy chủ DNS chỉ hiển thị trong cài đặt.',
  'nq_queues': 'Áp lực hàng đợi',
  'nq_queue_details': 'Hàng đợi tầng thấp',
  'nq_queue_empty': 'Chưa có phép đo hàng đợi.',
  'nq_current_capacity': 'Hiện tại / dung lượng',
  'nq_high_water': 'Mốc cao nhất',
  'nq_drops': 'Gói bị loại',
  'nq_oldest': 'Mục cũ nhất',
  'nq_tunToTransport': 'Thiết bị → truyền tải',
  'nq_proxyToTransport': 'Proxy → truyền tải',
  'nq_transportOutgoing': 'Truyền tải đi',
  'nq_h3DatagramSend': 'Datagram QUIC',
  'nq_h3WireSend': 'Đầu ra UDP',
  'nq_transportToTun': 'Truyền tải → thiết bị',
  'nq_transportToProxy': 'Truyền tải → Proxy',
  'nq_directDns': 'Yêu cầu DNS trực tiếp',
  'nq_finalDns': 'Truy vấn DNS qua proxy cuối',
  'nq_unknown_queue': 'Hàng đợi khác',
  'nq_trends': '60 giây gần nhất',
  'nq_samples': 'mẫu',
  'nq_pause': 'Tạm dừng biểu đồ',
  'nq_resume': 'Tiếp tục biểu đồ',
  'nq_paused': 'Biểu đồ đã tạm dừng',
  'nq_gaps': 'Mẫu thiếu được hiện thành khoảng trống.',
  'nq_phase_idle': 'Nhàn rỗi',
  'nq_phase_preparing_socket': 'Đang chuẩn bị đường',
  'nq_phase_probing': 'Đang dò',
  'nq_phase_validated': 'Đã xác thực',
  'nq_phase_promoting': 'Đang đổi đường',
  'nq_phase_stable': 'Ổn định',
  'nq_phase_aborted': 'Đã dừng',
  'nq_phase_revalidating': 'Đang xác thực lại',
  'nq_phase_degraded': 'Suy giảm',
  'nq_phase_unknown': 'Chưa sẵn sàng',
  'nq_phase_unsupported': 'Không được hỗ trợ',
  'nq_reason_family_unavailable':
      'Mạng mới không dùng được cùng phiên bản IP. Hãy kết nối lại.',
  'nq_reason_socket_protect_failed':
      'Không thể sử dụng mạng mới một cách an toàn. Nếu kết nối không tự khôi phục, hãy kết nối lại.',
  'nq_reason_generation_changed_during_setup':
      'Mạng lại thay đổi trong lúc thiết lập.',
  'nq_reason_peer_cid_unavailable':
      'Máy chủ không giữ được kết nối trên mạng mới. Kết nối lại nếu cần.',
  'nq_reason_local_cid_unavailable':
      'Usque không giữ được kết nối trên mạng mới. Kết nối lại nếu cần.',
  'nq_reason_path_probe_rejected':
      'Kiểm tra kết nối của mạng mới thất bại. Kiểm tra khả năng truy cập Internet.',
  'nq_reason_path_validation_timeout':
      'Mạng mới không phản hồi kịp thời. Kiểm tra khả năng truy cập Internet và kết nối lại nếu cần.',
  'nq_reason_superseded': 'Mạng lại thay đổi trước khi chuyển xong.',
  'nq_reason_promotion_failed':
      'Không thể hoàn tất chuyển mạng một cách an toàn. Nếu kết nối không khôi phục, hãy thử lại.',
  'nq_reason_connection_closed':
      'Kết nối đã đóng trong lúc chuyển mạng. Hãy kết nối lại.',
  'nq_reason_unsupported': 'Kết nối này không hỗ trợ chuyển đường.',
  'nq_reason_unknown': 'Không có lý do được hỗ trợ.',
  'nq_dns_custom': 'Bộ phân giải mã hóa tùy chỉnh',
  'nq_dns_server': 'Tên miền máy chủ DNS',
  'nq_dns_path': 'Đường HTTPS',
  'nq_dns_port': 'Cổng (0 dùng mặc định)',
  'nq_dns_bootstrap': 'Địa chỉ IP của máy chủ DNS',
  'nq_dns_bootstrap_help':
      'Nhập 1–8 địa chỉ IP do nhà cung cấp DNS cung cấp, mỗi địa chỉ một dòng. Ví dụ: 1.1.1.1. Các địa chỉ này cho phép kết nối trực tiếp mà không cần tra cứu tên máy chủ trước.',
  'nq_dns_no_fallback':
      'Nếu DNS mã hóa không khả dụng, truy vấn sẽ thất bại thay vì chuyển sang DNS không mã hóa.',
  'nq_dns_system_privacy':
      'Nhà cung cấp DNS của mạng hiện tại có thể thấy các tên miền được truy vấn cho lưu lượng trực tiếp.',
  'nq_dns_scope':
      'Dùng cho quy tắc trực tiếp theo quốc gia và tên miền tùy chỉnh. DNS của lưu lượng VPN không đổi.',
  'nq_dns_no_capability':
      'Cập nhật Usque để dùng DNS mã hóa cho kết nối trực tiếp. Các cài đặt đã lưu vẫn được giữ lại. Nếu chấp nhận ảnh hưởng đến quyền riêng tư, bạn có thể tự chọn “DNS của mạng hiện tại”.',
  'nq_dns_invalid_name':
      'Nhập tên miền như dns.example.com, không kèm https://, cổng hay khoảng trắng.',
  'nq_dns_invalid_path':
      'Nhập đường dẫn như /dns-query, tối đa 256 ký tự, không có khoảng trắng hoặc phần chứa ? hay #.',
  'nq_dns_invalid_bootstrap': 'Nhập 1–8 địa chỉ IP cho máy chủ DNS.',
  'nq_dns_invalid_port':
      'Nhập cổng từ 1 đến 65535, hoặc 0 để dùng cổng mặc định.',
  'nq_dns_invalid_mode': 'Chọn chế độ DNS được hỗ trợ.',
  'nq_doctor_deep_title': 'Chạy kiểm tra mạng sâu?',
  'nq_doctor_deep_body':
      'Các kiểm tra có thể gửi lưu lượng thử nghiệm. Thời gian tối đa là 15 giây và có thể hủy. Cài đặt kết nối của bạn sẽ không thay đổi.',
  'nq_doctor_deep_run': 'Chạy kiểm tra sâu',
  'nq_doctor_evidence':
      'Các kiểm tra này không thể xác nhận có rò rỉ DNS hay không.',
};

const Map<String, String> kWindowsRecoveryVi = <String, String>{
  'WINDOWS_DEVICE_REUSE_UNSUPPORTED':
      'Cập nhật đồng thời các thành phần Usque trong Cài đặt. Chưa có kết nối VPN mới nào được khởi động.',
  'WINDOWS_DEVICE_RECOVERY_REQUIRED':
      'Chưa dọn dẹp xong kết nối trước. Thoát hoàn toàn Usque, mở lại rồi thử lại. Nếu vẫn gặp lỗi, hãy mở Chẩn đoán.',
  'WINDOWS_RECOVERY_FAILED':
      'Không thể khôi phục đầy đủ trạng thái mạng VPN trước đó. Chưa khởi động kết nối VPN mới. Hãy thử kết nối lại hoặc xem chẩn đoán cục bộ.',
  'WINDOWS_RECOVERY_EXHAUSTED':
      'Windows không khôi phục được trạng thái mạng VPN trước đó sau ba lần thử tự động. Hãy thử lại khi sẵn sàng, hoặc xem chẩn đoán cục bộ.',
  'WINDOWS_RECOVERY_BLOCKED':
      'Usque đã dừng sửa chữa tự động vì không xác nhận được việc khôi phục cài đặt VPN trước đó có an toàn hay không. Hãy mở Cài đặt và kiểm tra bản cập nhật; nếu vẫn gặp lỗi, hãy mở Chẩn đoán và xuất gói chẩn đoán.',
  'WINDOWS_RECOVERY_TIMEOUT':
      'Việc khôi phục mạng Windows lâu hơn dự kiến. Chưa khởi động kết nối VPN mới. Hãy đợi khôi phục xong rồi mới thử lại.',
  'WINDOWS_RECOVERY_CONFLICT':
      'Trạng thái mạng đã đổi hoặc phiên khác vẫn đang dùng. Đã dừng khôi phục tự động để bảo vệ kết nối đang hoạt động.',
  'WINDOWS_RECOVERY_UNSUPPORTED':
      'Bản cài đặt này không thể tự khôi phục cài đặt VPN trước đó. Cập nhật Usque trong Cài đặt rồi thử lại.',
};

const String kWindowsAdapterCleanupVi =
    'Không thể gỡ bộ điều hợp mạng ảo của kết nối trước hoặc xác nhận rằng đã gỡ. Chưa có kết nối VPN mới nào được khởi động.';

const Map<String, String> kL4Vi = <String, String>{
  'l4_quic_not_ready': 'Đang chuẩn bị kết nối L4',
  'l4_unsupported_packets': 'Đã từ chối gói không hỗ trợ hoặc sai định dạng',
  'l4_budget_rejections': 'Kết nối bị từ chối do thiếu tài nguyên',
  'l4_not_applicable': 'Không áp dụng (L4)',
  'l4_mode': 'L4 (thử nghiệm)',
  'l4_transport_hint':
      'Chỉ hỗ trợ TCP. Ứng dụng cần UDP có thể không hoạt động. Chế độ tự động không chọn L4.',
  'l4_explanation':
      'L4 truyền lưu lượng TCP qua HTTP/3 và dùng được với VPN, proxy SOCKS5 và HTTP. Truy vấn DNS của VPN được chuyển sang TCP. Không hỗ trợ lưu lượng UDP khác, Ping từ xa, các mảnh và phần mở rộng IP; một số ứng dụng có thể không hoạt động.',
  'l4_unsupported':
      'Phiên bản này không hỗ trợ L4. Cập nhật Usque trong Cài đặt.',
  'l4_sni_identity':
      'Tên máy chủ được tài khoản tự động đặt. Tên máy chủ đã lưu cho các chế độ kết nối khác vẫn được giữ lại.',
  'l4_edge_requires_l4':
      'Kết nối này không thể phân giải tên tại máy chủ proxy. Hãy chọn tùy chọn DNS khác.',
  'proxy_dns_edge_resolved': 'Phân giải tên tại máy chủ proxy',
  'l4_verified': 'Đã thiết lập kết nối ứng dụng qua L4',
  'l4_unverified': 'Đã kết nối máy chủ; chưa xác nhận kết nối ứng dụng',
  'l4_status_unknown': 'Không có trạng thái kết nối ứng dụng',
  'l4_sessions': 'Phiên / đang xả',
  'l4_flows': 'Luồng đang chạy / đang chờ',
  'l4_connect': 'CONNECT thành công / thất bại / hết hạn',
  'l4_buffers': 'Bộ đệm đã dùng (byte)',
  'l4_backpressure': 'Áp lực ngược gửi / nhận',
  'l4_tun_flows': 'TUN TCP / nửa mở',
  'l4_udp': 'Gói UDP bị từ chối',
  'l4_dns': 'Chuyển DNS thành công / thất bại / hết hạn',
  'l4_migration': 'Luồng giữ nhờ chuyển đường / kết thúc do dựng lại',
  'l4_na':
      'Các chỉ số cấp phát địa chỉ, hàng đợi datagram, MTU và thời hạn UDP không áp dụng ở chế độ L4.',
};

const Map<String, String> kNetworkSettingsVi = <String, String>{
  'settings_applying': 'Đã lưu, đang áp dụng',
  'settings_applied': 'Đã lưu và áp dụng',
  'settings_deferred': 'Đã lưu, có hiệu lực ở lần kết nối thủ công tiếp theo',
  'settings_failed': 'Đã lưu, áp dụng thất bại',
  'settings_unknown':
      'Chưa thể xác nhận liệu cài đặt mạng đã có hiệu lực hay chưa.',
  'settings_refresh': 'Làm mới trạng thái',
  'settings_confirmation_unavailable':
      'Vẫn chưa thể xác nhận cài đặt mạng. Nếu làm mới không giúp ích, hãy thoát hoàn toàn Usque, mở lại rồi kiểm tra cài đặt.',
  'settings_saved': 'Đã lưu',
  'settings_unsupported':
      'Thoát hoàn toàn Usque rồi mở lại, sau đó thử lưu lần nữa. Nếu vẫn gặp lỗi, hãy cập nhật Usque trong Cài đặt.',
  'settings_save_failed':
      'Không lưu được cài đặt. Các chỉnh sửa của bạn vẫn được giữ.',
  'settings_reconnect': 'Kết nối lại',
};

const Map<String, String> kChainVi = <String, String>{
  'invalid_endpoint': 'Nhập địa chỉ máy chủ hợp lệ và cổng từ 1 đến 65535.',
  'missing_configuration': 'Nhập địa chỉ và cổng máy chủ proxy.',
  'source_mismatch': 'Dùng cấu hình phù hợp với nguồn lối ra đã chọn.',
  'invalid_dns': 'Kiểm tra địa chỉ máy chủ DNS và chế độ DNS đã chọn.',
  'unexpected_credentials':
      'Bật xác thực bằng tên người dùng và mật khẩu hoặc xóa thông tin đăng nhập.',
  'missing_credentials': 'Nhập cả tên người dùng và mật khẩu.',
  'invalid_credential':
      'Kiểm tra thông tin đăng nhập có ký tự không hợp lệ hoặc vượt giới hạn độ dài hay không.',
  "dns_auto": "Tự động (mặc định DoH)",
  "dns_doh": "DNS mã hóa · Cloudflare",
  "dns_tcp": "DNS qua TCP",
  "dns_auto_hint":
      "Chế độ tự động dùng DoH qua lối ra này; DNS tùy chỉnh dùng TCP. Khi DoH lỗi, truy vấn vẫn đi qua lối ra này.",

  "add_proxy": "Thêm proxy",
  "proxy_hint":
      "Kết nối qua WARP. HTTP truyền TCP; SOCKS5 còn có thể truyền UDP với H3/H2.",
  "dns_inherit": "Để trống để dùng DNS mạng. Truy vấn đi qua lối ra này.",
  "scope_proxy_only":
      "Usque chỉ chuyển tiếp qua proxy những kết nối mà ứng dụng gửi tới. Các kết nối khác có thể làm lộ IP công cộng của thiết bị.",
  "scope_bypass":
      "Các quy tắc kết nối trực tiếp và theo ứng dụng vẫn có hiệu lực.",
  "scope_interrupted":
      "Kết nối đã gián đoạn. Thiết bị có thể trở về kết nối mạng thông thường.",
  "scope_android_settings":
      "Để tiếp tục chặn sau khi dịch vụ dừng, hãy bật “VPN luôn bật” và “Chặn các đường kết nối không qua VPN” trong cài đặt hệ thống.",

  "batch_title": "Nhập cấu hình",
  "batch_counts":
      "Sẵn sàng: {ready} · Cần bổ sung: {pending} · Lỗi: {failed} · Đã lưu: {saved}",
  "batch_ready": "Sẵn sàng nhập",
  "batch_pending": "Bổ sung tên hoặc thông tin đăng nhập",
  "batch_saved": "Đã nhập",
  "batch_close": "Đóng",
  "batch_import": "Nhập mục hợp lệ ({count})",
  "batch_checking": "Đang kiểm tra {done}/{total}",
  "batch_saving": "Đang lưu cấu hình…",
  "batch_uncertain":
      "Lưu bị gián đoạn. Đóng và kiểm tra thư viện trước khi nhập lại; một số mục có thể đã được lưu.",
  "file_count_limit": "Chọn tối đa 128 tệp mỗi lần.",
  'duplicate_directive': 'Chỉ thị này chỉ được xuất hiện một lần.',
  'mixed_protocols':
      'Mọi điểm cuối remote phải dùng cùng một kiểu truyền tải TCP hoặc UDP.',
  'conflicting_protocol':
      'Thiết lập remote mâu thuẫn với thiết lập truyền tải chung.',
  'too_many_endpoints': 'Chỉ dùng tối đa 16 điểm cuối remote.',
  'conflicting_authentication':
      'CLIENT_CERT mâu thuẫn với chứng chỉ nhúng hoặc chế độ xác thực.',
  'serialized_size_limit': 'Cấu hình quá lớn để lưu.',
  'multi_endpoint_unavailable':
      'Cấu hình này có nhiều máy chủ. Hãy cập nhật Usque để sử dụng.',
  'candidates': 'Máy chủ sẽ thử',
  'random_order':
      'Mỗi lần kết nối thử các máy chủ này theo một thứ tự ngẫu nhiên mới.',
  'file_order':
      'Mỗi lần kết nối thử các máy chủ này theo thứ tự trong danh sách.',
  'attempting': 'Máy chủ đang thử',
  'actual_endpoint': 'Máy chủ đã kết nối',
  'attempt_failures': 'Lần thử thất bại',
  'failure_transport': 'kết nối bị ngắt',
  'failure_authentication': 'xác thực thất bại',
  'failure_certificate': 'chứng chỉ bị từ chối',
  'failure_configuration': 'cấu hình không hợp lệ',
  'failure_address_changed': 'địa chỉ máy chủ đã đổi',
  'failure_protocol': 'lỗi giao thức',
  'failure_cleanup': 'dọn dẹp thất bại',
  'failure_reason': 'Lý do: {reason}.',
  'dns_fallback': 'DNS đường hầm (OpenVPN có thể thương lượng DNS)',
  'dns_unavailable_title': 'Không có DNS qua lối ra này',
  'dns_unavailable':
      'Không có máy chủ DNS nào tới được qua lối ra này. Hãy dùng địa chỉ IP hoặc chọn lối ra khác có DNS tới được.',
  'authentication_failed':
      'Xác thực thất bại. Hãy cập nhật thông tin đăng nhập trước khi kết nối lại.',
  'profile_limit': 'Thư viện cấu hình đã đầy (128 cấu hình).',
  'metadata_limit': 'Thư viện cấu hình không còn chỗ cho mục mới.',
  'title': 'Proxy chuỗi',
  'subtitle': 'Chọn lối ra đi qua WARP.',
  'source': 'Nguồn lối ra',
  'enable': 'Bật proxy chuỗi',
  'import_file': 'Nhập tệp',
  'paste': 'Dán cấu hình',
  'profiles': 'Cấu hình đã lưu',
  'empty': 'Nhập một cấu hình để chọn lối ra.',
  'empty_hint_openvpn':
      'Nhập tệp .ovpn hoặc dán nội dung. Hỗ trợ điểm cuối TCP và UDP, chứng chỉ nhúng cùng tên người dùng/mật khẩu.',
  'empty_hint_wireguard':
      'Nhập tệp .conf hoặc dán nội dung. Hỗ trợ một mục [Interface] và một mục [Peer].',
  'import_limits':
      'Cấu hình phải là văn bản UTF-8 tối đa 128 KiB. Nếu không có hộp chọn tệp, hãy dán văn bản.',
  'select_required': 'Hãy chọn một cấu hình đã lưu trước khi áp dụng.',
  'pending_disable': 'Đang chờ: tắt proxy chuỗi',
  'apply_reconnect': 'Áp dụng và kết nối lại',
  'requires_connect_ip': 'Không dùng được với L4',
  'menu': 'Thao tác cấu hình',
  'preview': 'Kiểm tra cấu hình',
  'save_import': 'Lưu cấu hình',
  'name': 'Tên',
  'configuration': 'Văn bản cấu hình',
  'file_loaded': 'Đã đọc cấu hình từ tệp ({lines} dòng).',
  'username': 'Tên người dùng',
  'password': 'Mật khẩu',
  'key_password': 'Mật khẩu khóa riêng',
  'show_password': 'Hiện mật khẩu',
  'hide_password': 'Ẩn mật khẩu',
  'credentials': 'Cập nhật thông tin đăng nhập',
  'rename': 'Đổi tên',
  'delete': 'Xóa',
  'cancel': 'Hủy',
  'save': 'Lưu',
  'apply': 'Áp dụng thay đổi',
  'clear': 'Xóa lựa chọn',
  'current': 'Kết nối hiện tại',
  'saved': 'Lựa chọn đã lưu',
  'draft': 'Lựa chọn đang chờ',
  'disconnected': 'Chưa kết nối',
  'disabled': 'Chưa bật',
  'enabled_idle': 'Đã bật · chưa kết nối',
  'disconnecting': 'Đang ngắt kết nối',
  'file_read_failed': 'Không đọc được tệp cấu hình.',
  'file_encoding_invalid': 'Tệp cấu hình phải là văn bản UTF-8.',
  'file_busy': 'Hộp chọn tệp đang mở.',
  'connected': 'Đã kết nối',
  'connecting': 'Đang kết nối',
  'connecting_warp': 'Đang kết nối với WARP',
  'connecting_node': 'Đang kết nối với nút proxy',
  'configuring_network': 'Đang cấu hình mạng',
  'reconnecting_warp': 'Đang kết nối lại với WARP',
  'reconnecting_node': 'Đang kết nối lại với nút proxy',
  'warp_failed': 'Không thể kết nối với WARP',
  'node_failed': 'Không thể kết nối với nút proxy',
  'node_progress': 'Đã kết nối WARP · Đang kết nối với nút proxy',
  'node_retry': 'Đã kết nối WARP · Đang kết nối lại với nút proxy',
  'node_failure_summary':
      'Kết nối WARP thành công · Kết nối nút proxy thất bại',
  'node_error':
      'Đã kết nối được với WARP nhưng không thể kết nối với nút proxy. Hãy kiểm tra cấu hình nút hoặc chọn nút khác.',
  'node_auth_error':
      'Đã kết nối được với WARP nhưng xác thực tại nút proxy thất bại. Hãy kiểm tra thông tin đăng nhập của nút.',
  'node_certificate_error':
      'Đã kết nối được với WARP nhưng không thể xác minh chứng chỉ của nút proxy. Hãy kiểm tra cấu hình nút.',
  'node_protocol_error':
      'Đã kết nối được với WARP nhưng không thể thương lượng với nút proxy. Hãy kiểm tra giao thức và cấu hình của nút.',
  'unknown_chain_error': 'Không thể xác định bước gặp lỗi. Hãy chạy chẩn đoán.',
  'error': 'Kết nối thất bại',
  'no_selection': 'Chưa chọn cấu hình',
  'l4': 'Cấu hình này cần UDP, nhưng L4 không hỗ trợ.',
  'switch_mode': 'Tắt L4 và áp dụng',
  'unsupported':
      'Phiên bản Usque này không dùng được nguồn lối ra này. Hãy kiểm tra bản cập nhật trong Cài đặt.',
  'scope':
      'Các quy tắc kết nối trực tiếp của bạn vẫn có hiệu lực. Mọi lưu lượng khác đi qua lối ra đã chọn.',
  'allowed': 'Đích được phép',
  'dns': 'DNS',
  'addresses': 'Địa chỉ đường hầm',
  'address_family': 'Phiên bản IP',
  'transport': 'Truyền tải',
  'endpoint': 'Máy chủ',
  'restricted': 'Đích nằm ngoài AllowedIPs bị chặn trên đường proxy.',
  'delete_confirm': 'Xóa cấu hình đã lưu này? Tệp đã nhập ban đầu không đổi.',
  'profile_in_use':
      'Hãy chọn cấu hình khác hoặc xóa lựa chọn đã lưu trước khi xóa cấu hình này.',
  'stale_revision': 'Cấu hình đã thay đổi. Hãy làm mới danh sách rồi thử lại.',
  'secure_storage_failed': 'Không đọc hoặc ghi được các cấu hình đã lưu.',
  'invalid_syntax':
      'Kiểm tra tiêu đề phần hoặc dùng định dạng “khóa = giá trị”.',
  'invalid_configuration':
      'Cấu hình không hợp lệ hoặc chứa tùy chọn không được hỗ trợ.',
  'looks_like_wireguard':
      'Đây có vẻ là cấu hình WireGuard. Hãy chuyển nguồn lối ra sang WireGuard.',
  'looks_like_openvpn':
      'Đây có vẻ là cấu hình OpenVPN. Hãy chuyển nguồn lối ra sang OpenVPN.',
  'error_location': '{message} ({field}, dòng {line})',
  'error_field': '{message} ({field})',
  'file_unavailable': 'Không có hộp chọn tệp. Hãy dán văn bản cấu hình.',
  'invalid_size_or_encoding': 'Hãy dùng cấu hình UTF-8 không lớn hơn 128 KiB.',
  'unsupported_directive': 'Chỉ thị OpenVPN này không được hỗ trợ.',
  'unsupported_or_duplicate_field': 'Trường này không được hỗ trợ hoặc bị lặp.',
  'unsupported_or_duplicate_section':
      'Chỉ dùng một mục Interface và một mục Peer.',
  'missing_field': 'Thiếu một trường bắt buộc.',
  'invalid_name': 'Dùng tên dài 1 đến 64 ký tự, không chứa ký tự điều khiển.',
  'invalid_key': 'Khóa phải là khóa Base64 hợp lệ dài 32 byte.',
  'checking': 'Đang kiểm tra cấu hình…',
  'changed': 'Đã lưu thay đổi',
  "source_group_custom": "Cấu hình của bạn",
  "source_group_service": "Dịch vụ",
  "endpoint_ip": "IP điểm cuối",
  "endpoint_select_first": "Chọn một cấu hình để thay đổi điểm cuối của nó.",
  "delete_blocked": "Đã chọn hoặc đang dùng",
  "save_select": "Lưu và chọn",
  "switch_source": "Chuyển sang {source}",
  "empty_proxy": "Thêm proxy để chọn lối ra.",
  "tcp_forwarding": "Chuyển tiếp TCP",
  "verified": "Đã xác minh",
  "not_verified": "Chưa xác minh",
  "unavailable": "Không khả dụng",
  "udp_association":
      "Đã chấp nhận trung chuyển UDP; chưa xác minh chuyển tiếp đầu cuối",
};
