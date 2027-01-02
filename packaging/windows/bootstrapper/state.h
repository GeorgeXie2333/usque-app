#pragma once

#include <string>
#include <string_view>

namespace usque::setup {

enum class Mode { install, upgrade, maintenance, residual, blocked };
enum class Page { detecting, ready, license, working, files_in_use, complete, failed, options_failed, cancelled };
enum class CancelStage { before_start, running, rollback, recovery, deleting_data, registration_cleanup };
enum class CloseAction { close, request_cancel, wait };
enum class RebootFinishAction { exit_later, restart, confirm_again };
enum class FooterButton { none, primary, secondary, tertiary };
enum class MaintenanceAction { open_app, uninstall, close };
enum class FolderProblem { none, absolute_path, invalid_characters, invalid_segment, too_long };

constexpr MaintenanceAction ResolveMaintenanceAction(FooterButton button) {
  return button == FooterButton::primary ? MaintenanceAction::open_app :
    button == FooterButton::secondary ? MaintenanceAction::uninstall : MaintenanceAction::close;
}

constexpr FooterButton EmphasizedFooter(Page page, bool reboot_confirmation) {
  if (page == Page::detecting || page == Page::working || page == Page::license) return FooterButton::none;
  // Confirmation moves the irreversible action to a different button so a
  // double-click on the original button can only return to the first screen.
  return reboot_confirmation ? FooterButton::secondary : FooterButton::primary;
}

constexpr unsigned NativeErrorCode(unsigned result) {
  return ((result >> 16) & 0x1FFFU) == 7U ? result & 0xFFFFU : result;
}

constexpr bool IsUserCancellation(unsigned result) {
  const auto code = NativeErrorCode(result);
  return code == 1602U || code == 1223U;
}

// WiX 5 passes MSI field 2 as data[1]. Never retain fields 3 and 4
// (the installed path and the command, including the signer fingerprint).
inline unsigned ValidationError(std::wstring_view package, unsigned code,
                                unsigned count, const wchar_t* const* data) {
  return package == L"UsqueMsi" && (code == 1721 || code == 1722) &&
    count >= 2 && data && data[1] && std::wstring_view(data[1]) == L"ValidateAgentStartup" ? code : 0;
}

struct ValidationFailure {
  unsigned msi = 0;
  unsigned agent = 0;

  // Keep in sync with crates/usque-agent/src/windows_main/validation.rs.
  constexpr std::string_view Reason() const {
    switch (agent) {
      case 41: return "initialization";
      case 42: return "state_security";
      case 43: return "wintun_read";
      case 44: return "wintun_hash";
      case 45: return "wintun_load";
      case 46: return "recovery_journal";
      case 47: return "caller_policy";
      case 48: return "pipe_creation";
      case 0xC000001DU: return "illegal_instruction";
      case 0xC0000135U: return "dll_not_found";
      case 0xC0000139U: return "entry_point_not_found";
      case 0xC0000142U: return "dll_initialization_failed";
      default: return {};
    }
  }
};

constexpr std::string_view FailureHintKey(unsigned result, ValidationFailure failure = {}) {
  if (failure.msi && !IsUserCancellation(result)) {
    switch (failure.agent) {
      case 42: return "error_agent_state";
      case 43: case 44: case 45: return "error_agent_wintun";
      case 46: return "error_agent_journal";
      case 47: return "error_agent_policy";
      case 48: return "error_agent_pipe";
#if defined(_M_X64)
      // Only the x64 package has an x86-64-v2 CPU requirement.
      case 0xC000001DU: return "error_agent_cpu";
#endif
      case 0xC0000135U: case 0xC0000139U: case 0xC0000142U: return "error_agent_dll";
      default: return "error_agent_validation";
    }
  }
  switch (NativeErrorCode(result)) {
    case 5: case 740: case 1314: return "error_permission_hint";
    case 32: case 33: case 1618: return "error_busy_hint";
    case 2: case 3: case 1612: case 1619: case 1620: case 1635: case 1636: return "error_source_hint";
    case 39: case 112: return "error_disk_hint";
    default: return "error_generic_hint";
  }
}

constexpr RebootFinishAction ResolveRebootFinish(bool requested_now, bool retry_after_failure) {
  if (retry_after_failure) return RebootFinishAction::confirm_again;
  return requested_now ? RebootFinishAction::restart : RebootFinishAction::exit_later;
}

constexpr bool LaunchAfterSkip(bool selected, bool already_failed, bool reboot) {
  return selected && !already_failed && !reboot;
}

constexpr bool CanRequestCancellation(CancelStage stage) {
  return stage == CancelStage::before_start || stage == CancelStage::running;
}

constexpr bool CanReturnCancellation(CancelStage stage, bool native_permission, bool requested) {
  return requested && native_permission && CanRequestCancellation(stage);
}

inline bool CommonDataCancelPermission(bool current, std::wstring_view kind, std::wstring_view value) {
  return kind == L"2" ? value == L"1" : current;
}

constexpr CloseAction ChooseCloseAction(Page page, CancelStage stage, bool requested, bool options_busy,
                                       bool native_permission = true) {
  if (options_busy) return CloseAction::wait;
  if (page == Page::working || page == Page::detecting || page == Page::files_in_use)
    return requested || !native_permission || !CanRequestCancellation(stage) ? CloseAction::wait : CloseAction::request_cancel;
  return CloseAction::close;
}

inline CancelStage ActionCancelStage(std::wstring_view action, CancelStage current) {
  if (current == CancelStage::rollback || action == L"Rollback") return CancelStage::rollback;
  if (action == L"EmergencyRemoveKillSwitch" || action == L"RecoverAgentState" || action == L"RemoveExistingProducts")
    return CancelStage::recovery;
  if (action == L"PurgeUserData") return CancelStage::deleting_data;
  if (action == L"RemoveUserStartupRegistration" || action == L"FinalizeAgentUninstall" || action == L"UnregisterProduct")
    return CancelStage::registration_cleanup;
  return current;  // The boundary remains closed until the transaction ends.
}

enum class StepContext { install, upgrade, uninstall };

// The working-page step for an MSI action. An empty key keeps the current
// step, so unlisted actions never replace a meaningful one. Removal steps only
// appear when an older version or the product itself is being removed; a fresh
// installation still runs those standard actions without effect.
inline std::string_view SetupStepKey(std::wstring_view action, StepContext context) {
  if (action == L"Rollback") return "rolling_back";
  const bool removing = context != StepContext::install;
  if (removing && action == L"StopServices") return "uninstall_closing_apps";
  if (removing && (action == L"EmergencyRemoveKillSwitch" || action == L"RecoverAgentState"))
    return "uninstall_restoring_network";
  if (context == StepContext::uninstall) {
    if (action == L"PurgeUserData") return "uninstall_deleting_data";
    if (action == L"RemoveFiles") return "uninstall_removing_files";
    if (action == L"FinalizeAgentUninstall") return "uninstall_registration";
    return {};
  }
  if (action == L"InstallValidate" || action == L"InstallInitialize") return "planning";
  if (action == L"InstallFiles" || action == L"MoveFiles" || action == L"DuplicateFiles" ||
      (removing && (action == L"RemoveFiles" || action == L"RemoveDuplicateFiles"))) return "step_files";
  if (action == L"InstallServices" || action == L"StartServices" || action == L"ValidateAgentStartup" ||
      (removing && action == L"DeleteServices")) return "step_services";
  if (removing && action == L"RemoveExistingProducts") return "step_replacing";
  if (action == L"PublishFeatures" || action == L"PublishProduct" || action == L"RegisterProduct") return "step_finishing";
  return {};
}

inline std::string DiagnosticToken(std::wstring_view value) {
  if (value.empty() || value.size() > 64) return "unknown";
  std::string result;
  for (wchar_t ch : value) {
    if (!((ch >= L'a' && ch <= L'z') || (ch >= L'A' && ch <= L'Z') ||
          (ch >= L'0' && ch <= L'9') || ch == L'.' || ch == L'_' || ch == L'-' || ch == L'+')) return "unknown";
    result += static_cast<char>(ch);
  }
  return result;
}

inline std::string HexCode(unsigned result) {
  constexpr char digits[] = "0123456789ABCDEF";
  std::string hex(8, '0');
  for (int index = 7; index >= 0; --index) { hex[static_cast<size_t>(index)] = digits[result & 15]; result >>= 4; }
  return "0x" + hex;
}

inline std::string ValidationDetails(ValidationFailure failure) {
  if (!failure.msi) return {};
  auto text = "msi_error=" + std::to_string(failure.msi) + "\r\n";
  if (!failure.Reason().empty())
    text += "agent_check=" + std::string(failure.Reason()) + "\r\nagent_exit=" + HexCode(failure.agent) + "\r\n";
  return text;
}

inline std::string SanitizedDetails(std::wstring_view version, std::wstring_view stage, unsigned result,
                                    ValidationFailure failure = {}) {
  if (IsUserCancellation(result)) failure = {};
  return "product=Usque\r\nversion=" + DiagnosticToken(version) + "\r\nstage=" +
    (failure.msi ? "ValidateAgentStartup" : DiagnosticToken(stage)) +
    "\r\nresult=" + HexCode(result) + "\r\n" + ValidationDetails(failure);
}

struct Detection {
  bool exact_product = false;
  bool related_product = false;
  bool bundle_registered = false;
  bool installed_product = false;
  bool newer_product = false;
};

// Product identity, not display-version equality, determines maintenance.
constexpr Mode SelectMode(const Detection& value) {
  if (value.newer_product) return Mode::blocked;
  if (value.exact_product) return Mode::maintenance;
  if (value.related_product || value.installed_product) return Mode::upgrade;
  if (value.bundle_registered) return Mode::residual;
  return Mode::install;
}

constexpr bool CanInstall(Mode mode, bool accepted, bool valid_path) {
  return (mode == Mode::install || mode == Mode::upgrade) && accepted && valid_path;
}

constexpr bool CanRetryFailure(bool terminal, bool reboot) { return !terminal && !reboot; }

// Token facts needed to hand uninstall to the helper. `split_token` is true
// only for TokenElevationTypeFull/Limited (UAC with a linked token).
struct UninstallTokenFacts {
  bool interactive_session = false;
  bool service_identity = false;
  bool elevated = false;
  bool split_token = false;
};

// An unelevated token, or a full token without a linked limited token (UAC
// disabled or the built-in Administrator), belongs to the signed-in user, so
// the helper's user-data and startup cleanup target the right account. An
// elevated split token may belong to another administrator who approved UAC.
constexpr bool UninstallDelegationAllowed(UninstallTokenFacts token) {
  if (!token.interactive_session || token.service_identity) return false;
  return !token.elevated || !token.split_token;
}

constexpr unsigned TerminalExitCode(Page page, unsigned failure_code, bool reboot) {
  // Failure remains a failure even when Windows also needs a restart.
  if (page == Page::failed || page == Page::cancelled) return failure_code;
  if (page == Page::complete || page == Page::options_failed) return reboot ? 3010U : 0U;
  return 1602U;  // A user leaves before the install transaction completes.
}

inline FolderProblem InstallFolderProblem(std::wstring_view path) {
  // Reject relative, UNC/device paths, drive roots, command delimiters and ADS.
  if (path.size() > 240) return FolderProblem::too_long;
  if (path.size() < 4 || path[1] != L':' ||
      path[2] != L'\\' || !((path[0] >= L'A' && path[0] <= L'Z') ||
                            (path[0] >= L'a' && path[0] <= L'z'))) return FolderProblem::absolute_path;
  if (path.find_first_of(L"\"<>|?*\r\n") != std::wstring_view::npos ||
      path.find(L':', 2) != std::wstring_view::npos) return FolderProblem::invalid_characters;
  size_t start = 3;
  while (start < path.size()) {
    const auto end = path.find(L'\\', start);
    const auto part = path.substr(start, end == std::wstring_view::npos ? end : end - start);
    if (part.empty() || part == L"." || part == L".." ||
        part.back() == L' ' || part.back() == L'.') return FolderProblem::invalid_segment;
    if (end == std::wstring_view::npos) break;
    start = end + 1;
  }
  return FolderProblem::none;
}

inline bool ValidInstallFolder(std::wstring_view path) {
  return InstallFolderProblem(path) == FolderProblem::none;
}

constexpr std::string_view FolderProblemKey(FolderProblem problem) {
  switch (problem) {
    case FolderProblem::absolute_path: return "folder_absolute_path";
    case FolderProblem::invalid_characters: return "folder_invalid_characters";
    case FolderProblem::invalid_segment: return "folder_invalid_segment";
    case FolderProblem::too_long: return "folder_path_too_long";
    default: return "";
  }
}

// Presentation weights, in permille of the whole operation. Burn reports
// caching and MSI execution through separate callbacks, Burn's own overall
// value only advances once per completed action, and MSI restarts its count
// for nested sessions (the afterInstallExecute major upgrade removes the old
// product inside the new transaction). Each source fills a fixed range and the
// presented value never moves backward.
constexpr unsigned kBarCacheEnd = 150;
constexpr unsigned kBarExecuteEnd = 950;
constexpr unsigned kBarComplete = 1000;

enum class BarMode { waiting, advancing, halted };

struct SetupProgress {
  BarMode mode = BarMode::waiting;
  unsigned value = 0;

  // Engine percentages are 0-100 and may move backward within a source.
  void Cache(unsigned percent) { Advance(Map(0, kBarCacheEnd, percent)); }
  void Execute(unsigned percent) { Advance(Map(kBarCacheEnd, kBarExecuteEnd, percent)); }
  void Complete() { Advance(kBarComplete); }
  // Rollback is presented as stopped at its last value, never as reversal.
  void Halt() { mode = BarMode::halted; }

 private:
  static constexpr unsigned Map(unsigned start, unsigned end, unsigned percent) {
    return start + (end - start) * (percent > 100 ? 100 : percent) / 100;
  }
  void Advance(unsigned next) {
    if (mode == BarMode::halted) return;
    mode = BarMode::advancing;
    if (next > value) value = next;
  }
};

struct FinishState {
  bool desktop = false;
  bool startup = false;
  bool initial_startup = false;
  bool launch = true;
  bool desktop_done = false;
  bool startup_done = false;
  bool launch_done = false;
  bool reboot = false;

  bool NeedDesktop() const { return desktop && !desktop_done; }
  bool NeedStartup() const { return startup != initial_startup && !startup_done; }
  bool NeedLaunch() const { return launch && !launch_done && !reboot; }
  bool OptionsPending() const { return NeedDesktop() || NeedStartup(); }
};

}  // namespace usque::setup
