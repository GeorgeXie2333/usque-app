const kMacDesktopKo = <String, String>{
  "macos_keychain_locked": "연결하면 키체인에 저장된 이 계정의 잠금을 해제할 수 있습니다.",
  "macos_keychain_permission":
      "계정 접근 승인을 기다리고 있습니다. ‘연결’을 눌러 다시 시도하고 Usque가 로그인 키체인에서 이 계정을 읽도록 허용하세요.",
  "macos_keychain_unlock_title": "키체인 접근 허용",
  "macos_keychain_unlock_body":
      "저장된 계정을 열려면 macOS의 승인이 필요합니다. 로그인 암호를 입력하고 ‘항상 허용’을 선택하세요. 한 번 승인하면 다음 Usque 업데이트까지 모든 계정을 열 수 있습니다.",
  "macos_keychain_unlock": "접근 허용",
  "macos_service_title": "macOS 백그라운드 서비스",
  "macos_service_admin_hint": "서비스 복구, 네트워크 복원 또는 서비스 제거에는 관리자 승인이 필요합니다.",
  "macos_service_missing": "설치되지 않음",
  "macos_service_incompatible": "서비스를 사용할 수 없거나 버전이 호환되지 않음",
  "macos_service_installed": "설치됨",
  "macos_service_install_hint":
      "TUN과 시스템 프록시가 이 서비스를 사용합니다. 관리자 권한으로 설치를 승인하세요. 설치가 끝나면 Usque가 자동으로 다시 열립니다.",
  "macos_service_refresh": "서비스 상태 새로 고침",
  "macos_service_more": "기타 서비스 작업",
  "macos_service_status_failed": "서비스 상태를 읽을 수 없습니다. 새로 고쳐 다시 시도하세요.",
  "macos_service_relaunch_failed":
      "서비스가 설치되었습니다. 네트워크 복원을 확인한 뒤 Usque를 종료하고 다시 여세요.",
  "macos_service_helper_missing": "서비스 설치 프로그램이 포함된 패키지로 Usque를 다시 설치하세요.",
  "macos_service_version": "버전",
  "macos_service_protected": "네트워크 보호가 계속 적용되고 있습니다.",
  "macos_service_recovery": "네트워크 복원이 끝나지 않았습니다.",
  "macos_service_ready": "TUN을 사용할 준비가 되었습니다.",
  "macos_service_gated": "이 빌드의 시스템 VPN은 플랫폼 검증을 기다리고 있습니다.",
  "macos_service_preflight": "네트워크 사전 점검을 통과하지 못했습니다.",
  "macos_service_failed": "작업이 완료되지 않았습니다. 다시 시도할 수 있습니다.",
  "macos_service_restart": "서비스 변경 사항을 적용하려면 Usque를 다시 여세요.",
  "macos_service_disconnect": "서비스를 관리하기 전에 연결을 해제하세요.",
  "macos_service_repair": "복구 / 업데이트",
  "macos_service_install": "승인 및 설치",
  "macos_service_restore": "네트워크 복원",
  "macos_service_uninstall": "서비스 제거",
  "macos_install_required": "Usque를 응용 프로그램 폴더로 드래그한 다음 그곳에서 앱을 열고 다시 시도하세요.",
  "macos_login_approval": "시스템 설정 → 일반 → 로그인 항목에서 Usque를 허용한 뒤 다시 시도하세요.",
  "macos_login_failed":
      "macOS에서 로그인 항목을 변경하지 못했습니다. 시스템 설정의 로그인 항목을 확인하고 다시 시도하세요.",
  "macos_proxy_agent_required":
      "시스템 프록시를 사용하려면 설정 → macOS 백그라운드 서비스에서 서비스를 설치하거나 업데이트하세요.",
  "macos_proxy_permission": "시스템 프록시 권한을 받지 못했습니다. 프록시를 다시 켜서 권한을 요청하세요.",
  "macos_proxy_recovery":
      "시스템 프록시 복원이 보류 중입니다. ‘연결 해제 후 종료’를 다시 시도해 정리를 마치세요. 권한 요청을 취소해도 다시 시도할 수 있습니다.",
  "macos_proxy_failed": "시스템 프록시를 적용할 수 없습니다. 활성 네트워크 서비스를 확인하고 다시 시도하세요.",
  "macos_warp_connection_required":
      "VPN 보호가 유지되고 있습니다. 연결 해제를 다시 시도한 뒤 VPN Gate를 새로 고치세요. 임시 WARP 연결은 저장된 체인 설정을 유지합니다.",
  "macos_output_unavailable": "설정 → macOS 백그라운드 서비스에서 TUN을 사용할 수 있는지 확인하세요.",
  "macos_proxy_unavailable":
      "시스템 프록시를 사용하려면 설정에서 macOS 백그라운드 서비스를 설치하거나 복구하세요.",
  "macos_kill_switch_unavailable":
      "킬 스위치에는 시스템 TUN이 필요합니다. 설정 → macOS 백그라운드 서비스에서 상태를 확인하세요.",
  "macos_quit_failed":
      "연결 해제 후 정리가 끝나지 않았습니다. ‘연결 해제 후 종료’를 다시 시도하세요. 정리가 끝날 때까지 창이 열려 있습니다.",
  "macos_agent_quit_failed":
      "정리 완료를 확인할 수 없습니다. 설정 → macOS 백그라운드 서비스에서 서비스를 사용할 수 없으면 복구하고 네트워크 복원이 보류 중이면 복원하세요. 그런 다음 ‘연결 해제 후 종료’를 다시 시도하세요.",
  "macos_onboarding_permissions_body":
      "백그라운드 서비스는 지금 설치하거나 나중에 설정에서 설치할 수 있습니다. Usque가 관리자 승인을 요청하면 macOS에 osascript가 표시됩니다.",
  "macos_service_continue": "서비스가 설치되었습니다. 설정을 계속하세요.",
  "macos_service_checking": "서비스 상태 확인 중…",
  "macos_service_working": "승인 및 결과 확인 대기 중…",
};
