#include "state.h"
#include "options_result.h"
#include "paint.h"
#include "process_output.h"
#include "validation_log.h"

#include <cstdio>

int main(int argc, char** argv) {
  using namespace usque::setup;
  constexpr char expected_output[] = R"({"schema":1,"status":"partial","desktopShortcut":{"status":"created","enabled":true},"startOnLogin":{"status":"conflict","enabled":null}})";
  if (argc == 2 && std::string_view(argv[1]) == "--emit-result") {
    Sleep(10);  // Exercise the write-during-parent-wait boundary.
    DWORD count = 0;
    WriteFile(GetStdHandle(STD_OUTPUT_HANDLE), expected_output, sizeof(expected_output) - 1, &count, nullptr);
    return 1;
  }
  int failures = 0;
  const auto check = [&failures](bool condition, const char* label) {
    if (!condition) { std::fprintf(stderr, "FAILED: %s\n", label); ++failures; }
  };
  check(ThemeTokens(false).primary == RGB(194, 80, 12), "light brand accent");
  check(ThemeTokens(true).primary == RGB(255, 164, 92), "dark brand accent");
  check(ThemeTokens(false).on_primary == RGB(255, 255, 255), "light accent text");
  check(ThemeTokens(true).on_primary == RGB(68, 24, 0), "dark accent text");
  check(ThemeTokens(false).primary_pressed == RGB(175, 72, 11), "light pressed accent");
  check(ThemeTokens(true).primary_pressed == RGB(230, 148, 83), "dark pressed accent");
  check(ThemeTokens(false).canvas == RGB(245, 244, 241) && ThemeTokens(true).canvas == RGB(14, 14, 16),
        "canvas matches the Flutter theme");
  {
    using namespace paint;
    const Rgb background = Rgb::FromColorref(kLightTokens.canvas), track = Rgb::FromColorref(kLightTokens.hairline);
    const Rgb fill = Rgb::FromColorref(kLightTokens.primary), halted = Rgb::FromColorref(kLightTokens.caution);
    check(fill.r == 0xC2 && fill.g == 0x50 && fill.b == 0x0C && fill.Dib() == 0x00C2500CU, "COLORREF to DIB order");
    Canvas rounded(40, 20, background);
    rounded.FillRounded({0, 0, 40, 20}, 10, fill);
    const Rgb edge = rounded.Pixel(2, 3);
    check(rounded.Pixel(20, 10) == fill && rounded.Pixel(0, 0) == background && !(edge == fill) &&
          !(edge == background), "rounded fill is solid inside and antialiased at the corner");
    Canvas stroked(30, 30, background);
    stroked.StrokeRounded({5, 5, 25, 25}, 4, 2, fill);
    check(stroked.Pixel(15, 5) == fill && stroked.Pixel(15, 15) == background && stroked.Pixel(15, 3) == background,
          "strokes stay inside their rectangle");
    const BarColors colors{background, track, fill, halted, false, {}};
    const auto half = RenderBar(200, 6, {BarLookKind::filled, 0.0f, 0.5f, false}, colors);
    check(half.Pixel(50, 3) == fill && half.Pixel(99, 3) == fill && half.Pixel(100, 3) == track &&
          half.Pixel(199, 0) == background, "determinate fill ends at its fraction with rounded ends");
    auto mirrored = RenderBar(100, 6, {BarLookKind::filled, 0.0f, 0.25f, false}, colors);
    mirrored.Mirror();
    check(mirrored.Pixel(10, 3) == track && mirrored.Pixel(89, 3) == fill, "mirroring reverses rows for RTL");
    const auto first_fill = [&](const Canvas& canvas) {
      for (int x = 0; x < canvas.Width(); ++x) if (canvas.Pixel(x, 3) == fill) return x;
      return -1;
    };
    const auto early = RenderBar(200, 6, {BarLookKind::waiting, 0.3f, 0.0f, false}, colors);
    const auto late = RenderBar(200, 6, {BarLookKind::waiting, 0.7f, 0.0f, false}, colors);
    check(first_fill(early) >= 0 && first_fill(late) > first_fill(early), "waiting segment travels forward");
    const auto rollback = RenderBar(200, 6, {BarLookKind::halted, 0.0f, 0.4f, false}, colors);
    check(rollback.Pixel(40, 3) == halted && rollback.Pixel(120, 3) == track, "rollback uses the halted tone");
    const auto lit = RenderBar(400, 6, {BarLookKind::filled, 0.5f, 0.5f, true}, colors);
    int brightened = 0;
    for (int x = 0; x < 200; ++x) brightened += lit.Pixel(x, 3) == fill ? 0 : 1;
    check(brightened > 0 && brightened < 200 && lit.Pixel(300, 3) == track, "held highlight stays on the fill");
    BarMotion motion;
    SetupProgress model;
    check(motion.Step(model, 16, true).kind == BarLookKind::waiting, "motion waits with the model");
    model.Execute(50);
    auto look = motion.Step(model, 16, true);
    check(look.kind == BarLookKind::filled && look.fraction > 0.0f && look.fraction < model.value / 1000.0f &&
          !look.sweep, "motion eases toward a new value");
    float previous = 0.0f;
    bool monotonic = true;
    for (int step = 0; step < 200; ++step) {
      look = motion.Step(model, 16, true);
      monotonic &= look.fraction >= previous;
      previous = look.fraction;
    }
    check(monotonic && look.fraction == model.value / 1000.0f && look.sweep, "held value shows activity");
    model.Halt();
    check(motion.Step(model, 16, true).kind == BarLookKind::halted, "rollback halts the presented bar");
    BarMotion still;
    SetupProgress quiet;
    check(still.Step(quiet, 100, false).phase == 0.5f, "reduced motion keeps the waiting segment still");
    quiet.Cache(100);
    look = still.Step(quiet, 16, false);
    check(look.fraction == kBarCacheEnd / 1000.0f && !look.sweep, "reduced motion jumps to the value");
    for (const Tokens* tokens : {&kLightTokens, &kDarkTokens}) {
      const auto filled = ButtonLookFor(ButtonKind::filled, true, false, *tokens);
      const auto outlined = ButtonLookFor(ButtonKind::outlined, true, false, *tokens);
      const auto text = ButtonLookFor(ButtonKind::text, true, true, *tokens);
      const auto disabled = ButtonLookFor(ButtonKind::filled, false, true, *tokens);
      check(filled.has_fill && filled.fill == Rgb::FromColorref(tokens->primary) && !(filled.ring == filled.fill) &&
            !outlined.has_fill && outlined.border == Rgb::FromColorref(tokens->hairline_strong) &&
            text.has_fill && !text.has_border && text.ink == Rgb::FromColorref(tokens->primary) &&
            disabled.ink == Rgb::FromColorref(tokens->disabled_ink), "button roles follow Flutter");
      const auto destructive = ButtonLookFor(ButtonKind::destructive, true, false, *tokens);
      check(destructive.fill == Rgb::FromColorref(tokens->danger) && destructive.ink == Rgb::FromColorref(tokens->on_danger),
            "destructive buttons use the danger pair");
    }
    const MarkColors mark_colors{background, Rgb::FromColorref(kLightTokens.success_soft),
                                 Rgb::FromColorref(kLightTokens.success), false, {}};
    for (const Mark mark : {Mark::success, Mark::caution, Mark::danger, Mark::neutral}) {
      const auto canvas = RenderMark(36, mark, mark_colors);
      int toned = 0;
      for (int y = 0; y < 36; ++y) for (int x = 0; x < 36; ++x) toned += canvas.Pixel(x, y) == mark_colors.tone ? 1 : 0;
      check(canvas.Pixel(0, 0) == background && canvas.Pixel(18, 3) == mark_colors.soft && toned > 10,
            "marks tint a circle and draw their glyph");
    }
    const NoticeColors notice_colors{background, Rgb::FromColorref(kLightTokens.caution_fill),
                                     Rgb::FromColorref(kLightTokens.caution_border), Rgb::FromColorref(kLightTokens.caution)};
    for (const bool danger : {false, true}) {
      const auto canvas = RenderNotice(300, 60, danger, notice_colors, 1.0f);
      int icon = 0;
      for (int y = 13; y < 31; ++y) for (int x = 14; x < 32; ++x) icon += canvas.Pixel(x, y) == notice_colors.tone ? 1 : 0;
      check(canvas.Pixel(0, 0) == background && canvas.Pixel(150, 30) == notice_colors.fill && icon > 8,
            "notices round their frame and draw a leading icon");
    }
  }
  check(SelectMode({}) == Mode::install, "fresh install");
  check(SelectMode({true, false, true, true, false}) == Mode::maintenance,
        "exact ProductCode maintenance");
  check(SelectMode({false, true, false, true, false}) == Mode::upgrade,
        "same-version different ProductCode replacement");
  check(SelectMode({false, false, true, false, false}) == Mode::residual,
        "residual bundle cleanup");
  check(SelectMode({true, true, true, true, true}) == Mode::blocked, "downgrade blocked");
  check(ResolveMaintenanceAction(FooterButton::primary) == MaintenanceAction::open_app,
        "installed product primary action opens the app");
  check(ResolveMaintenanceAction(FooterButton::secondary) == MaintenanceAction::uninstall,
        "uninstall remains an explicit secondary action");
  check(ResolveMaintenanceAction(FooterButton::tertiary) == MaintenanceAction::close,
        "maintenance close never delegates uninstall");
  check(EmphasizedFooter(Page::complete, false) == FooterButton::primary,
        "first restart screen emphasizes the initial restart choice");
  check(EmphasizedFooter(Page::complete, true) == FooterButton::secondary,
        "restart confirmation emphasizes the action on a different button");
  check(EmphasizedFooter(Page::failed, true) == FooterButton::secondary,
        "failed install restart uses the same confirmation action");
  check(EmphasizedFooter(Page::working, false) == FooterButton::none,
        "running cancellation is not an emphasized completion action");
  check(!CanInstall(Mode::install, false, true), "license is required");
  check(!CanInstall(Mode::maintenance, true, true), "maintenance never repairs");
  check(CanInstall(Mode::upgrade, true, true), "upgrade accepted");
  check(TerminalExitCode(Page::failed, 1603, true) == 1603, "failure survives reboot requirement");
  check(TerminalExitCode(Page::failed, 1223, false) == 1223, "UAC decline result is preserved");
  check(TerminalExitCode(Page::cancelled, 1223, false) == 1223, "cancelled UAC decline is not success");
  check(TerminalExitCode(Page::cancelled, 1602, true) == 1602, "cancelled install survives reboot requirement");
  check(IsUserCancellation(1602) && IsUserCancellation(0x80070642U), "raw and HRESULT MSI cancellation");
  check(IsUserCancellation(1223) && IsUserCancellation(0x800704C7U), "raw and HRESULT administrator decline");
  check(!IsUserCancellation(1603) && !IsUserCancellation(0x80040642U), "unrelated failures never become cancellation");
  check(FailureHintKey(5) == "error_permission_hint" && FailureHintKey(0x80070005U) == "error_permission_hint",
        "permission guidance recognizes raw and HRESULT codes");
  check(FailureHintKey(1618) == "error_busy_hint" && FailureHintKey(0x80070020U) == "error_busy_hint",
        "busy install and locked file guidance");
  check(FailureHintKey(1612) == "error_source_hint" && FailureHintKey(0x80070002U) == "error_source_hint",
        "missing source guidance");
  check(FailureHintKey(0x80070070U) == "error_disk_hint", "insufficient disk space guidance");
  check(FailureHintKey(1603) == "error_generic_hint" && FailureHintKey(0x80040005U) == "error_generic_hint",
        "unknown errors and unrelated facilities retain generic guidance");
  check(TerminalExitCode(Page::complete, 0, true) == 3010, "restart later returns reboot required");
  check(TerminalExitCode(Page::options_failed, 5, false) == 0, "optional failure does not undo successful install");
  check(!CanRetryFailure(false, true), "pending reboot blocks retry after failure");
  check(UninstallDelegationAllowed({true, false, false, true}), "unelevated user delegates uninstall");
  check(UninstallDelegationAllowed({true, false, true, false}), "UAC-off administrator delegates uninstall");
  check(!UninstallDelegationAllowed({true, false, true, true}), "approved elevation may be another account");
  check(!UninstallDelegationAllowed({false, false, false, false}), "session 0 never delegates uninstall");
  check(!UninstallDelegationAllowed({true, true, true, false}), "service identity never delegates uninstall");
  check(ChooseCloseAction(Page::ready, CancelStage::before_start, false, false) == CloseAction::close,
        "before-start window close is allowed");
  check(ChooseCloseAction(Page::working, CancelStage::running, false, false) == CloseAction::request_cancel,
        "supported running phase can request cancellation");
  for (auto stage : {CancelStage::rollback, CancelStage::recovery, CancelStage::deleting_data, CancelStage::registration_cleanup}) {
    check(ChooseCloseAction(Page::working, stage, false, false) == CloseAction::wait,
          "critical phase blocks button and window-close cancellation");
    check(ChooseCloseAction(Page::files_in_use, stage, false, false) == CloseAction::wait,
          "critical-phase file prompt cannot cancel cleanup");
  }
  check(ActionCancelStage(L"InstallFiles", ActionCancelStage(L"PurgeUserData", CancelStage::running)) == CancelStage::deleting_data,
        "irreversible boundary remains closed until transaction ends");
  check(ActionCancelStage(L"Rollback", CancelStage::running) == CancelStage::rollback, "MSI rollback disables cancellation");
  check(ChooseCloseAction(Page::working, CancelStage::running, true, false) == CloseAction::wait, "cancel request is not repeated");
  check(!CommonDataCancelPermission(true, L"2", L"0"), "native MSI disable record closes cancellation gate");
  check(CommonDataCancelPermission(false, L"2", L"1"), "native MSI enable record opens ordinary phase");
  check(!CommonDataCancelPermission(true, L"2", L""), "malformed native permission fails closed");
  check(ChooseCloseAction(Page::working, CancelStage::running, false, false, false) == CloseAction::wait,
        "window close obeys native MSI permission");
  check(!CanReturnCancellation(CancelStage::running, false, true), "queued cancellation suppressed after native withdrawal");
  check(!CanReturnCancellation(CancelStage::rollback, true, true), "queued cancellation suppressed during rollback");
  check(!CanReturnCancellation(CancelStage::registration_cleanup, true, true), "queued cancellation suppressed during cleanup");
  check(CanReturnCancellation(CancelStage::running, true, true), "queued request returned only while both gates permit");
  const auto sanitized = SanitizedDetails(L"C:\\Users\\Alice\\secret", L"token\r\nvalue", 0x80070643U);
  check(sanitized.find("Alice") == std::string::npos && sanitized.find("token") == std::string::npos &&
        sanitized.find("result=0x80070643") != std::string::npos, "saved details reject paths and untrusted text");
  {
    const wchar_t* record[] = {L"1722", L"ValidateAgentStartup", L"C:\\Users\\Alice", L"--signer-sha256 secret"};
    const auto msi = ValidationError(L"UsqueMsi", 1722, 4, record);
    check(msi == 1722 && ValidationError(L"UsqueMsi", 1721, 2, record) == 1721, "MSI field 2 identifies preflight");
    check(!ValidationError(L"Other", 1722, 4, record) && !ValidationError(L"UsqueMsi", 1603, 4, record) &&
          !ValidationError(L"UsqueMsi", 1722, 1, record) && !ValidationError(L"UsqueMsi", 1722, 4, nullptr),
          "unrelated or incomplete errors never identify preflight");
    record[1] = L"RecoverAgentState";
    check(!ValidationError(L"UsqueMsi", 1722, 4, record), "other actions are not validation failures");
    constexpr unsigned rollback = 0x80070643U;
    const std::string marker = "CustomAction ValidateAgentStartup returned actual error code ";
    const auto line = marker + "44 (note this may not be 100% accurate)\r\n";
    const auto saved = SanitizedDetails(L"0.4.1", L"rolling_back", rollback, {msi, ValidationExit(line)});
    check(saved == "product=Usque\r\nversion=0.4.1\r\nstage=ValidateAgentStartup\r\nresult=0x80070643\r\n"
                   "msi_error=1722\r\nagent_check=wintun_hash\r\nagent_exit=0x0000002C\r\n",
          "rollback preserves only the exact action, MSI code, known reason, exit code and final HRESULT");
    check(FailureHintKey(rollback, {msi, 44}) == "error_agent_wintun" &&
          FailureHintKey(rollback, {msi, 46}) == "error_agent_journal" &&
          FailureHintKey(rollback, {msi, 0}) == "error_agent_validation" &&
          FailureHintKey(rollback) == "error_generic_hint", "missing log and fresh attempts have safe fallbacks");
    check(SanitizedDetails(L"1", L"planning", 1602, {msi, 48}).find("agent_") == std::string::npos,
          "cancellation remains cancellation");
    std::string wide;
    for (const char ch : line) { wide += ch; wide += '\0'; }
    check(ValidationExit("unrelated\r\n" + line) == 44 && ValidationExit(wide) == 44 &&
          ValidationExit(marker + "-1073741795\r\n") == 0xC000001DU &&
          ValidationExit(marker + "3221225781\r\n") == 0xC0000135U,
          "ANSI, UTF-16LE and signed or unsigned exception codes");
    check(!ValidationExit("property = " + line) && !ValidationExit(marker + "44secret") &&
          !ValidationExit(marker + "4294967340") && !ValidationExit(marker + "-4294967252") &&
          !ValidationExit(marker + "1") && !ValidationExit(line + marker + "0") &&
          !ValidationExit("CustomAction Another returned actual error code 44\r\n"), "reject malformed and stale results");

    wchar_t temp[MAX_PATH + 1]{};
    GetTempPathW(MAX_PATH + 1, temp);
    const auto path = std::wstring(temp) + L"usque-test-" + std::to_wstring(GetCurrentProcessId()) + L"_UsqueMsi.log";
    ValidationLog log;
    log.Begin(path);
    HANDLE fixture = CreateFileW(path.c_str(), GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_DELETE,
      nullptr, CREATE_NEW, FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE, nullptr);
    check(fixture != INVALID_HANDLE_VALUE, "create synthetic MSI log");
    if (fixture != INVALID_HANDLE_VALUE) {
      DWORD written = 0;
      WriteFile(fixture, line.data(), static_cast<DWORD>(line.size()), &written, nullptr);
      check(log.ReadExit() == 44, "read current attempt");
      log.Begin(path);
      check(log.ReadExit() == 0, "retry does not reuse a prior failure");
      const auto appended = marker + "48\r\n";
      WriteFile(fixture, appended.data(), static_cast<DWORD>(appended.size()), &written, nullptr);
      check(log.ReadExit() == 48, "read appended attempt only");
      CloseHandle(fixture);
      check(!log.ReadExit(), "unavailable log does not invent a reason");
    }
  }
  check(ValidInstallFolder(L"C:\\Program Files\\Usque"), "valid folder");
  check(ValidInstallFolder(L"C:\\Usque\\"), "existing trailing separator behavior is retained");
  for (auto path : {L"C:\\", L"relative", L"\\\\server\\share", L"C:\\Usque:stream",
                    L"C:\\Usque\\..\\Windows", L"C:\\Usque. ", L"C:\\Usque\""}) {
    check(!ValidInstallFolder(path), "invalid folder");
  }
  check(InstallFolderProblem(L"C:\\") == FolderProblem::absolute_path &&
        InstallFolderProblem(L"\\\\server\\share") == FolderProblem::absolute_path,
        "drive roots and UNC paths receive local absolute-folder guidance");
  check(InstallFolderProblem(L"C:\\Usque:stream") == FolderProblem::invalid_characters,
        "ADS remains rejected with character guidance");
  check(InstallFolderProblem(L"C:\\Usque\\..\\Windows") == FolderProblem::invalid_segment &&
        InstallFolderProblem(L"C:\\Usque. ") == FolderProblem::invalid_segment,
        "traversal and trailing segment punctuation receive segment guidance");
  const std::wstring maximum_folder = L"C:\\" + std::wstring(237, L'a');
  check(ValidInstallFolder(maximum_folder) &&
        InstallFolderProblem(maximum_folder + L"a") == FolderProblem::too_long,
        "strict 240-character boundary receives length guidance");
  check(FolderProblemKey(InstallFolderProblem(L"C:\\Usque*")) == "folder_invalid_characters",
        "path reason maps to a localized, controlled message");
  check(SetupStepKey(L"InstallFiles", StepContext::install) == "step_files", "fresh install names file work");
  check(SetupStepKey(L"RemoveFiles", StepContext::install).empty() &&
        SetupStepKey(L"StopServices", StepContext::install).empty() &&
        SetupStepKey(L"RemoveExistingProducts", StepContext::install).empty(),
        "fresh install never claims to remove or close anything");
  check(SetupStepKey(L"RemoveExistingProducts", StepContext::upgrade) == "step_replacing" &&
        SetupStepKey(L"StopServices", StepContext::upgrade) == "uninstall_closing_apps" &&
        SetupStepKey(L"RecoverAgentState", StepContext::upgrade) == "uninstall_restoring_network" &&
        SetupStepKey(L"RemoveFiles", StepContext::upgrade) == "step_files",
        "upgrade names the replacement steps");
  check(SetupStepKey(L"InstallServices", StepContext::install) == "step_services" &&
        SetupStepKey(L"PublishProduct", StepContext::install) == "step_finishing" &&
        SetupStepKey(L"InstallValidate", StepContext::install) == "planning", "install phases are named");
  check(SetupStepKey(L"RemoveFiles", StepContext::uninstall) == "uninstall_removing_files" &&
        SetupStepKey(L"PurgeUserData", StepContext::uninstall) == "uninstall_deleting_data" &&
        SetupStepKey(L"InstallFiles", StepContext::uninstall).empty(), "removal keeps its own wording");
  check(SetupStepKey(L"Rollback", StepContext::install) == "rolling_back" &&
        SetupStepKey(L"CostFinalize", StepContext::upgrade).empty(), "rollback is named; unlisted actions keep the step");
  SetupProgress bar;
  check(bar.mode == BarMode::waiting && bar.value == 0, "bar waits for the first engine progress");
  bar.Cache(0);
  check(bar.mode == BarMode::advancing && bar.value == 0, "first cache report makes the bar determinate");
  bar.Cache(100);
  check(bar.value == kBarCacheEnd, "cache fills only its own range");
  bar.Cache(40);
  check(bar.value == kBarCacheEnd, "a later cache step restarting its count never moves the bar back");
  bar.Execute(50);
  check(bar.value == kBarCacheEnd + (kBarExecuteEnd - kBarCacheEnd) / 2, "execution maps after caching");
  bar.Execute(20);
  check(bar.value == kBarCacheEnd + (kBarExecuteEnd - kBarCacheEnd) / 2,
        "a nested MSI session restarting its count holds the bar");
  bar.Execute(250);
  check(bar.value == kBarExecuteEnd, "out-of-range engine percentages are clamped");
  bar.Cache(100);
  check(bar.value == kBarExecuteEnd, "late cache progress cannot reduce execution progress");
  const unsigned before_rollback = bar.value;
  bar.Halt();
  bar.Execute(10);
  bar.Complete();
  check(bar.mode == BarMode::halted && bar.value == before_rollback, "rollback freezes the bar");
  SetupProgress finished;
  finished.Complete();
  check(finished.mode == BarMode::advancing && finished.value == kBarComplete, "success fills the bar");
  SetupProgress sweep;
  unsigned previous = 0;
  unsigned seed = 0x2545F491U;
  for (int step = 0; step < 5000; ++step) {
    seed = seed * 1664525U + 1013904223U;
    const unsigned percent = (seed >> 8) % 130;
    if ((seed >> 4) & 1) sweep.Cache(percent); else sweep.Execute(percent);
    check(sweep.value >= previous && sweep.value <= kBarExecuteEnd, "arbitrary engine reports never move the bar back");
    previous = sweep.value;
  }
  FinishState finish;
  check(!finish.desktop && finish.launch && !finish.startup, "finish defaults");
  finish.desktop = true;
  finish.startup = true;
  finish.desktop_done = true;
  check(!finish.NeedDesktop() && finish.NeedStartup(), "retry only failed option");
  finish.startup_done = true;
  check(!finish.OptionsPending(), "successful options not repeated");
  finish.reboot = true;
  check(!finish.NeedLaunch(), "reboot blocks app launch");
  finish.desktop_done = false;
  check(finish.OptionsPending(), "reboot preserves optional desktop/startup work");
  check(ResolveRebootFinish(false, false) == RebootFinishAction::exit_later, "restart later never restarts Windows");
  check(ResolveRebootFinish(true, false) == RebootFinishAction::restart, "explicit final action authorizes restart");
  check(ResolveRebootFinish(true, true) == RebootFinishAction::confirm_again, "retry after optional failure requires fresh restart confirmation");
  check(LaunchAfterSkip(true, false, false), "explicit skip honors selected launch");
  check(!LaunchAfterSkip(false, false, false), "explicit skip honors unchecked launch");
  check(!LaunchAfterSkip(true, true, false), "explicit skip never retries a failed app launch");
  check(!LaunchAfterSkip(true, false, true), "explicit skip never launches before required reboot");
  const auto partial = ResultParser(R"({"schema":1,"status":"partial","desktopShortcut":{"status":"created","enabled":true},"startOnLogin":{"status":"conflict","enabled":null}})").Parse();
  check(partial.valid && partial.desktop.Success() && !partial.startup.Success(), "partial independent result");
  const auto reordered = ResultParser(R"({ "startOnLogin": {"enabled":true,"status":"enabled"},"status":"ok","desktopShortcut":{"status":"absent","enabled":false},"schema":1 })").Parse();
  check(reordered.valid && reordered.startup.enabled == true, "query whitespace and object order");
  check(!ResultParser(R"({"schema":1,"schema":1})").Parse().valid, "duplicate JSON keys rejected");
  check(!ResultParser(R"({"schema":2,"status":"ok","desktopShortcut":{"status":"created","enabled":true},"startOnLogin":{"status":"enabled","enabled":true}})").Parse().valid, "unknown schema rejected");
  check(!ResultParser(R"({"schema":1,"status":"ok","desktopShortcut":{"status":"created","enabled":true},"startOnLogin":{"status":"enabled","enabled":true}}garbage)").Parse().valid, "trailing output rejected");
  for (int attempt = 0; attempt < 12; ++attempt) {
    SECURITY_ATTRIBUTES attributes{sizeof(attributes), nullptr, TRUE};
    HANDLE read_pipe = nullptr, write_pipe = nullptr;
    check(CreatePipe(&read_pipe, &write_pipe, &attributes, 0) != FALSE, "create inert output pipe");
    SetHandleInformation(read_pipe, HANDLE_FLAG_INHERIT, 0);
    wchar_t executable[32768]{};
    GetModuleFileNameW(nullptr, executable, 32768);
    std::wstring command = L"\"" + std::wstring(executable) + L"\" --emit-result";
    STARTUPINFOW startup{sizeof(startup)};
    startup.dwFlags = STARTF_USESTDHANDLES;
    startup.hStdOutput = write_pipe; startup.hStdError = write_pipe;
    PROCESS_INFORMATION process{};
    const bool created = CreateProcessW(executable, command.data(), nullptr, nullptr, TRUE,
      CREATE_NO_WINDOW, nullptr, nullptr, &startup, &process) != FALSE;
    check(created, "start inert child");
    CloseHandle(write_pipe);
    if (created) {
      const auto actual = ReadChildOutput(process.hProcess, read_pipe);
      check(actual.code == 1 && actual.output == expected_output, "drain final JSON after child exit");
      CloseHandle(process.hThread); CloseHandle(process.hProcess);
    }
    CloseHandle(read_pipe);
  }
  std::printf("BOOTSTRAPPER_STATE_TESTS=%s\n", failures == 0 ? "PASS" : "FAIL");
  return failures == 0 ? 0 : 1;
}
