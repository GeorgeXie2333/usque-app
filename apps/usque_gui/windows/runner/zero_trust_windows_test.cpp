#include <windows.h>

#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdio>
#include <cwchar>
#include <mutex>
#include <string>
#include <thread>
#include <vector>

#include "engine_ipc.h"
#include "maintenance_shutdown.h"
#include "window_geometry.h"
#include "window_placement.h"
#include "zero_trust_callback.h"
#include "zero_trust_protocol.h"

int RunShellIntegrationTests();

namespace {

int g_failures = 0;

void Expect(bool condition, const char* name) {
  if (condition) return;
  std::fprintf(stderr, "FAIL %s\n", name);
  ++g_failures;
}

void initialWindowStaysWithinMonitorWorkArea() {
  const RECT desired{10, 10, 10 + usque::kDefaultWindowWidth,
                     10 + usque::kDefaultWindowHeight};
  const RECT large = usque::FitWindowBounds(desired, {0, 0, 1920, 1032});
  Expect(::EqualRect(&desired, &large), "windowBounds.largeMonitorUnchanged");

  const RECT high_dpi =
      usque::FitWindowBounds({12, 12, 1512, 1062}, {0, 0, 1920, 1032});
  Expect(high_dpi.left == 12 && high_dpi.top == 0 &&
             high_dpi.right == 1512 && high_dpi.bottom == 1032,
         "windowBounds.scaledHeightFitsAboveTaskbar");

  const RECT small_monitor = usque::FitWindowBounds(desired, {0, 0, 800, 600});
  Expect(small_monitor.left == 0 && small_monitor.top == 0 &&
             small_monitor.right == 800 && small_monitor.bottom == 600,
         "windowBounds.smallMonitorClampsBothDimensions");

  const RECT secondary =
      usque::FitWindowBounds({-100, 500, 1100, 1340}, {-1920, 40, 0, 1040});
  Expect(secondary.left == -1200 && secondary.top == 200 &&
             secondary.right == 0 && secondary.bottom == 1040,
         "windowBounds.negativeMonitorOrigin");

  const RECT minimum =
      usque::FitWindowBounds({0, 0, 1040, 1200}, {0, 0, 1920, 1032});
  Expect(minimum.right - minimum.left == 1040 &&
             minimum.bottom - minimum.top == 1032,
         "windowBounds.minimumTrackingSizeFitsHighDpiWorkArea");

  const RECT unavailable = usque::FitWindowBounds(desired, {0, 0, 0, 0});
  Expect(::EqualRect(&desired, &unavailable), "windowBounds.invalidWorkAreaFallback");
}

void firstLaunchCentresAndRestoreRescales() {
  const RECT centred = usque::CenterWindowBounds(
      usque::kDefaultWindowWidth, usque::kDefaultWindowHeight,
      {0, 0, 1920, 1032});
  Expect(centred.left == 440 && centred.top == 136 && centred.right == 1480 &&
             centred.bottom == 896,
         "windowBounds.centredOnWorkArea");
  const RECT secondary =
      usque::CenterWindowBounds(usque::kDefaultWindowWidth,
                                usque::kDefaultWindowHeight,
                                {-1920, 40, 0, 1040});
  Expect(secondary.left == -1480 && secondary.top == 160,
         "windowBounds.centredOnNegativeMonitor");
  const RECT oversized = usque::CenterWindowBounds(2000, 1200, {0, 0, 1024, 728});
  Expect(oversized.left == 0 && oversized.top == 0 && oversized.right == 1024 &&
             oversized.bottom == 728,
         "windowBounds.centredClampsToWorkArea");

  const RECT same =
      usque::RestoreWindowBounds({100, 80, 1300, 920}, 96, 96, {0, 0, 1920, 1032});
  Expect(same.left == 100 && same.top == 80 && same.right == 1300 &&
             same.bottom == 920,
         "windowBounds.restoreKeepsSavedFrame");
  const RECT scaled = usque::RestoreWindowBounds({100, 80, 1300, 920}, 96, 144,
                                                 {0, 0, 2560, 1400});
  Expect(scaled.left == 100 && scaled.top == 80 && scaled.right == 1900 &&
             scaled.bottom == 1340,
         "windowBounds.restoreKeepsLogicalSizeAcrossDpi");
  const RECT moved = usque::RestoreWindowBounds({1500, 900, 2700, 1740}, 96, 96,
                                                {0, 0, 1920, 1032});
  Expect(moved.left == 720 && moved.top == 192 && moved.right == 1920 &&
             moved.bottom == 1032,
         "windowBounds.restorePullsFrameIntoWorkArea");
}

void defaultWindowOnMixedDpiMonitors() {
  // 2560x1440 at 125% and a 2736x1824 Surface at 200%, with taskbars.
  const RECT external{0, 0, 2560, 1380};
  const RECT surface{-2736, 0, 0, 1728};
  const SIZE external_default = usque::DefaultWindowSize(120, external);
  const SIZE surface_default = usque::DefaultWindowSize(192, surface);
  Expect(external_default.cx == 1300 && external_default.cy == 950,
         "windowBounds.defaultFitsExternal");
  const RECT first_launch =
      usque::CenterWindowBounds(surface_default.cx, surface_default.cy, surface);
  Expect(first_launch.left == -2394 && first_launch.top == 216 &&
             usque::HasWindowSize(first_launch, {2052, 1296}),
         "windowBounds.defaultCentredOnSurface");

  const RECT initial{100, 80, 1400, 1030};
  const RECT suggested{-2500, 60, -420, 1580};  // 1040x760 at 192 DPI.
  const RECT moved = usque::DpiChangedWindowBounds(
      initial, external_default, suggested, surface_default);
  Expect(moved.left == suggested.left && moved.top == suggested.top &&
             usque::HasWindowSize(moved, surface_default),
         "windowBounds.dpiChangeKeepsDragOrigin");
  const RECT returned = usque::DpiChangedWindowBounds(
      moved, surface_default, {100, 80, 1383, 890}, external_default);
  Expect(::EqualRect(&initial, &returned), "windowBounds.mixedDpiRoundTrip");

  const RECT restored = usque::RestoreWindowBounds(suggested, 192, 192, surface,
                                                   surface_default);
  Expect(::EqualRect(&moved, &restored), "windowBounds.defaultLeavesRoomOnSurface");

  // Changing just one dimension makes the window user-sized.
  const RECT resized{100, 80, 1400, 1080};
  const RECT custom_suggestion{-2500, 60, -420, 1660};
  const RECT custom_move = usque::DpiChangedWindowBounds(
      resized, external_default, custom_suggestion, surface_default);
  Expect(::EqualRect(&custom_move, &custom_suggestion),
         "windowBounds.customSizeFollowsWindows");
  const RECT custom = usque::RestoreWindowBounds(
      {-2500, 60, -1200, 1060}, 120, 192, surface);
  Expect(::EqualRect(&custom, &custom_suggestion),
         "windowBounds.customSizeSurvivesMixedDpiRestore");

  const SIZE short_screen = usque::DefaultWindowSize(192, {0, 0, 1600, 1400});
  const SIZE tiny_screen = usque::DefaultWindowSize(192, {0, 0, 900, 900});
  Expect(short_screen.cy == 1200 && tiny_screen.cx == 900 && tiny_screen.cy == 900,
         "windowBounds.minimumSizeFitsTheWorkArea");
}

void windowPlacementRoundTripsAndRejectsForeignValues() {
  const std::wstring key =
      L"Software\\io.github.georgexie2333\\Usque\\placement-test-" +
      std::to_wstring(::GetCurrentProcessId());
  Expect(!usque::ReadWindowPlacement(HKEY_CURRENT_USER, key.c_str()),
         "windowPlacement.missing");

  usque::WindowPlacement saved;
  saved.bounds = {-1800, 60, -400, 1000};
  saved.dpi = 144;
  saved.maximized = true;
  saved.default_size = true;
  Expect(usque::WriteWindowPlacement(HKEY_CURRENT_USER, key.c_str(), saved),
         "windowPlacement.write");
  const auto restored = usque::ReadWindowPlacement(HKEY_CURRENT_USER, key.c_str());
  Expect(restored.has_value() && ::EqualRect(&restored->bounds, &saved.bounds) &&
             restored->dpi == 144 && restored->maximized && restored->default_size,
         "windowPlacement.roundTrip");

  usque::WindowPlacement degenerate;
  degenerate.bounds = {0, 0, 10, 10};
  Expect(!usque::WriteWindowPlacement(HKEY_CURRENT_USER, key.c_str(), degenerate),
         "windowPlacement.rejectsDegenerateWrite");

  HKEY handle = nullptr;
  if (::RegOpenKeyExW(HKEY_CURRENT_USER, key.c_str(), 0, KEY_SET_VALUE,
                      &handle) == ERROR_SUCCESS) {
    // A v1 placement from before default-size tracking, maximized after using
    // the old 1040x760 default on a 200% monitor.
    DWORD legacy[] = {1, 100, 80, 2180, 1600, 192, 1};
    const auto read_legacy = [&] {
      Expect(::RegSetValueExW(handle, L"WindowPlacement", 0, REG_BINARY,
                              reinterpret_cast<const BYTE*>(legacy),
                              sizeof(legacy)) == ERROR_SUCCESS,
             "windowPlacement.writeLegacy");
      return usque::ReadWindowPlacement(HKEY_CURRENT_USER, key.c_str());
    };
    const auto old_default = read_legacy();
    Expect(old_default && old_default->default_size && old_default->maximized,
           "windowPlacement.recognizesLegacyDefault");
    if (old_default) {
      auto explicit_size = *old_default;
      explicit_size.default_size = false;
      Expect(usque::WriteWindowPlacement(HKEY_CURRENT_USER, key.c_str(), explicit_size),
             "windowPlacement.writeCustomSize");
      const auto custom = usque::ReadWindowPlacement(HKEY_CURRENT_USER, key.c_str());
      Expect(custom && !custom->default_size, "windowPlacement.keepsExplicitSize");
    }
    ++legacy[3];  // One physical pixel wider than the old default.
    const auto old_custom = read_legacy();
    Expect(old_custom && !old_custom->default_size, "windowPlacement.keepsLegacyCustomSize");

    const DWORD foreign = 1;
    ::RegSetValueExW(handle, L"WindowPlacement", 0, REG_BINARY,
                     reinterpret_cast<const BYTE*>(&foreign), sizeof(foreign));
    ::RegCloseKey(handle);
  }
  Expect(!usque::ReadWindowPlacement(HKEY_CURRENT_USER, key.c_str()),
         "windowPlacement.rejectsForeignValue");
  ::RegDeleteTreeW(HKEY_CURRENT_USER, key.c_str());
}

void matchingCallbackIsConsumedOnlyOnce() {
  ZeroTrustCallbackSession session;
  const auto login = session.Begin(" Example-Team ");
  Expect(login.has_value() &&
             *login == "https://example-team.cloudflareaccess.com/warp",
         "matchingCallbackIsConsumedOnlyOnce.login");
  const char* callback =
      "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token="
      "assertion";
  Expect(session.Accept(callback), "matchingCallbackIsConsumedOnlyOnce.accept");
  const auto first = session.Consume();
  Expect(first.has_value() && *first == callback,
         "matchingCallbackIsConsumedOnlyOnce.consume");
  Expect(!session.Consume().has_value(),
         "matchingCallbackIsConsumedOnlyOnce.secondConsume");
  Expect(!session.Accept(callback),
         "matchingCallbackIsConsumedOnlyOnce.secondAccept");
}

void callbackRequiresAnActiveSameTeamLogin() {
  ZeroTrustCallbackSession session;
  const char* callback =
      "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token="
      "assertion";
  Expect(!session.Accept(callback),
         "callbackRequiresAnActiveSameTeamLogin.noLogin");
  Expect(session.Begin("other-team").has_value(),
         "callbackRequiresAnActiveSameTeamLogin.begin");
  Expect(!session.Accept(callback),
         "callbackRequiresAnActiveSameTeamLogin.otherTeam");
  Expect(!session.Consume().has_value(),
         "callbackRequiresAnActiveSameTeamLogin.consume");
}

void cancellationAndProcessReplacementDiscardState() {
  ZeroTrustCallbackSession session;
  Expect(session.Begin("example-team").has_value(),
         "cancellationAndProcessReplacementDiscardState.begin");
  session.Cancel();
  Expect(!session.Accept(
             "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?"
             "token=assertion"),
         "cancellationAndProcessReplacementDiscardState.afterCancel");
  ZeroTrustCallbackSession replacement;
  Expect(!replacement.Consume().has_value(),
         "cancellationAndProcessReplacementDiscardState.replacement");
}

void malformedCallbacksAndTeamsAreRejected() {
  Expect(!NormalizeZeroTrustTeam("team.example").has_value(),
         "malformedCallbacksAndTeamsAreRejected.team");
  const char* invalid_callbacks[] = {
      "https://example-team.cloudflareaccess.com/auth?token=x",
      "com.cloudflare.warp://example-team.cloudflareaccess.com/warp?token=x",
      "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token=x&"
      "token=y",
      "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?state=x",
      "com.cloudflare.warp://other.cloudflareaccess.com/auth?token=x",
      "com.cloudflare.warp://user@example-team.cloudflareaccess.com/auth?token=x",
      "com.cloudflare.warp://example-team.cloudflareaccess.com:443/auth?token=x",
      "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token=x#"
      "fragment",
      "com.cloudflare.warp://example-team.cloudflareaccess.com/auth",
      "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token=",
  };
  for (const char* callback : invalid_callbacks) {
    ZeroTrustCallbackSession session;
    session.Begin("example-team");
    if (session.Accept(callback)) {
      std::fprintf(stderr, "FAIL malformedCallbacksAndTeamsAreRejected: %s\n",
                   callback);
      ++g_failures;
    }
  }
  const char* good =
      "com.cloudflare.warp://example-team.cloudflareaccess.com/auth?token="
      "assertion";
  Expect(IsValidZeroTrustCallback("example-team", good),
         "malformedCallbacksAndTeamsAreRejected.good");
}

void unregisterDeletesOnlyAssociationPointingAtThisExe() {
  wchar_t key[160]{};
  swprintf_s(key, L"Software\\io.github.georgexie2333\\Usque\\zt-test-%lu",
             ::GetCurrentProcessId());
  const wchar_t* ours = L"C:\\Usque\\usque.exe";
  const wchar_t* other = L"C:\\Program Files\\Cloudflare\\Cloudflare WARP\\"
                         L"Cloudflare WARP.exe";
  Expect(SetWarpProtocolAssociation(HKEY_CURRENT_USER, key, other, true),
         "unregisterDeletesOnlyAssociationPointingAtThisExe.registerOther");
  Expect(WarpProtocolAssociationPointsAtExe(HKEY_CURRENT_USER, key, other),
         "unregisterDeletesOnlyAssociationPointingAtThisExe.otherOwned");
  Expect(!WarpProtocolAssociationPointsAtExe(HKEY_CURRENT_USER, key, ours),
         "unregisterDeletesOnlyAssociationPointingAtThisExe.oursNotOwner");
  Expect(SetWarpProtocolAssociation(HKEY_CURRENT_USER, key, ours, false),
         "unregisterDeletesOnlyAssociationPointingAtThisExe.leaveOther");
  Expect(WarpProtocolAssociationPointsAtExe(HKEY_CURRENT_USER, key, other),
         "unregisterDeletesOnlyAssociationPointingAtThisExe.otherRemains");

  Expect(SetWarpProtocolAssociation(HKEY_CURRENT_USER, key, ours, true),
         "unregisterDeletesOnlyAssociationPointingAtThisExe.registerOurs");
  Expect(WarpProtocolAssociationPointsAtExe(HKEY_CURRENT_USER, key, ours),
         "unregisterDeletesOnlyAssociationPointingAtThisExe.oursOwned");
  Expect(SetWarpProtocolAssociation(HKEY_CURRENT_USER, key, ours, false),
         "unregisterDeletesOnlyAssociationPointingAtThisExe.deleteOurs");
  Expect(!WarpProtocolAssociationPointsAtExe(HKEY_CURRENT_USER, key, ours),
         "unregisterDeletesOnlyAssociationPointingAtThisExe.oursGone");
  Expect(!WarpProtocolAssociationPointsAtExe(HKEY_CURRENT_USER, key, other),
         "unregisterDeletesOnlyAssociationPointingAtThisExe.otherGoneToo");
  ::RegDeleteTreeW(HKEY_CURRENT_USER, key);
}


void temporaryAssociationRestoresPreviousHandler() {
  const std::wstring fixture =
      L"Software\\io.github.georgexie2333\\Usque\\zt-temporary-test-" +
      std::to_wstring(::GetCurrentProcessId());
  const std::wstring key = fixture + L"\\protocol";
  const std::wstring backup = key + L".UsqueBackup";
  const std::wstring pending = key + L".UsquePending";
  const wchar_t* ours = L"C:\\Usque\\usque.exe";
  const wchar_t* other = L"C:\\WARP\\warp.exe";
  const wchar_t* replacement = L"C:\\Other\\handler.exe";
  const auto temporary = [&](bool enabled) {
    return SetTemporaryWarpProtocolAssociation(HKEY_CURRENT_USER, key.c_str(),
                                               ours, enabled);
  };
  const auto points = [&](const std::wstring& path, const wchar_t* exe) {
    return WarpProtocolAssociationPointsAtExe(HKEY_CURRENT_USER, path.c_str(),
                                              exe);
  };
  Expect(temporary(true) && points(key, ours), "temporary.absentBegin");
  Expect(temporary(false) && !points(key, ours), "temporary.absentEnd");
  Expect(temporary(false), "temporary.idempotentEnd");

  Expect(SetWarpProtocolAssociation(HKEY_CURRENT_USER, key.c_str(), other, true),
         "temporary.original");
  HKEY original = nullptr;
  Expect(::RegOpenKeyExW(HKEY_CURRENT_USER, key.c_str(), 0, KEY_SET_VALUE,
                         &original) == ERROR_SUCCESS, "temporary.openMetadata");
  if (original != nullptr) {
    const DWORD metadata = 42;
    Expect(::RegSetValueExW(original, L"FixtureMetadata", 0, REG_DWORD,
                            reinterpret_cast<const BYTE*>(&metadata),
                            sizeof(metadata)) == ERROR_SUCCESS,
           "temporary.writeMetadata");
    ::RegCloseKey(original);
  }
  Expect(temporary(true) && points(key, ours) && points(backup, other),
         "temporary.beginBacksUpOriginal");
  Expect(temporary(true) && points(key, ours) && points(backup, other),
         "temporary.repeatedBeginPreservesOriginal");
  Expect(temporary(false) && points(key, other), "temporary.restoreOriginal");
  DWORD metadata = 0;
  DWORD size = sizeof(metadata);
  Expect(::RegGetValueW(HKEY_CURRENT_USER, key.c_str(), L"FixtureMetadata",
                        RRF_RT_REG_DWORD, nullptr, &metadata, &size) ==
             ERROR_SUCCESS && metadata == 42,
         "temporary.restoresEntireKey");

  Expect(temporary(true), "temporary.beginBeforeReplacement");
  Expect(SetWarpProtocolAssociation(HKEY_CURRENT_USER, key.c_str(), replacement,
                                    true), "temporary.thirdPartyReplacement");
  Expect(temporary(false) && points(key, replacement) && points(backup, other),
         "temporary.neverClobbersNewOwner");
  Expect(!temporary(true) && points(key, replacement) && points(backup, other),
         "temporary.unresolvedBackupFailsClosed");
  ::RegDeleteTreeW(HKEY_CURRENT_USER, key.c_str());
  Expect(temporary(false) && points(key, other),
         "temporary.recoversCrashBeforePublishOrAfterDelete");

  Expect(SetWarpProtocolAssociation(HKEY_CURRENT_USER, pending.c_str(), ours,
                                    true), "temporary.interruptedPreparation");
  Expect(temporary(false) && points(key, other) && !points(pending, ours),
         "temporary.recoversPreparedKey");
  Expect(SetWarpProtocolAssociation(HKEY_CURRENT_USER, pending.c_str(), other,
                                    true), "temporary.pendingCollision");
  Expect(!temporary(true) && points(key, other) && points(pending, other),
         "temporary.foreignPendingFailsClosed");
  ::RegDeleteTreeW(HKEY_CURRENT_USER, pending.c_str());

  Expect(SetWarpProtocolAssociation(HKEY_CURRENT_USER, key.c_str(), ours, true),
         "temporary.legacyPersistentToggle");
  Expect(temporary(false) && !points(key, ours), "temporary.migratesLegacyToggle");
  ::RegDeleteTreeW(HKEY_CURRENT_USER, fixture.c_str());
}

std::string TestPipeName(const char* suffix) {
  return R"(\\.\pipe\io.github.georgexie2333.usque.engine.v1-ui-test-)" +
         std::to_string(::GetCurrentProcessId()) + "-" + suffix;
}

std::wstring Wide(const std::string& value) {
  return std::wstring(value.begin(), value.end());
}

void enginePipeReadinessRetriesAInitiallyMissingPipe() {
  const std::string pipe_name = TestPipeName("delayed");
  const std::wstring pipe_name_wide = Wide(pipe_name);
  HANDLE server = INVALID_HANDLE_VALUE;
  std::thread creator([&]() {
    std::this_thread::sleep_for(std::chrono::milliseconds(150));
    server = ::CreateNamedPipeW(
        pipe_name_wide.c_str(), PIPE_ACCESS_DUPLEX,
        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, 1, 4096, 4096, 0,
        nullptr);
    if (server != INVALID_HANDLE_VALUE) {
      const BOOL connected = ::ConnectNamedPipe(server, nullptr);
      if (!connected && ::GetLastError() != ERROR_PIPE_CONNECTED) {
        ::CloseHandle(server);
        server = INVALID_HANDLE_VALUE;
      }
    }
  });

  const auto started = std::chrono::steady_clock::now();
  const std::string error = WaitForEnginePipe(pipe_name, 2000);
  const auto elapsed = std::chrono::steady_clock::now() - started;
  Expect(error.empty(),
         "enginePipeReadinessRetriesAInitiallyMissingPipe.ready");
  Expect(elapsed >= std::chrono::milliseconds(100),
         "enginePipeReadinessRetriesAInitiallyMissingPipe.waited");

  HANDLE client = INVALID_HANDLE_VALUE;
  const auto connect_deadline =
      std::chrono::steady_clock::now() + std::chrono::seconds(2);
  do {
    client = ::CreateFileW(pipe_name_wide.c_str(),
                           GENERIC_READ | GENERIC_WRITE, 0, nullptr,
                           OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, nullptr);
    if (client != INVALID_HANDLE_VALUE) break;
    std::this_thread::sleep_for(std::chrono::milliseconds(25));
  } while (std::chrono::steady_clock::now() < connect_deadline);
  Expect(client != INVALID_HANDLE_VALUE,
         "enginePipeReadinessRetriesAInitiallyMissingPipe.connect");
  if (client != INVALID_HANDLE_VALUE) ::CloseHandle(client);
  creator.join();
  if (server != INVALID_HANDLE_VALUE) ::CloseHandle(server);
}

void enginePipeReadinessUsesAnOverallDeadline() {
  const std::string pipe_name = TestPipeName("absent");
  const auto started = std::chrono::steady_clock::now();
  const std::string error = WaitForEnginePipe(pipe_name, 150);
  const auto elapsed = std::chrono::steady_clock::now() - started;
  Expect(error.find("before timeout") != std::string::npos,
         "enginePipeReadinessUsesAnOverallDeadline.error");
  Expect(elapsed >= std::chrono::milliseconds(100),
         "enginePipeReadinessUsesAnOverallDeadline.waited");
  Expect(elapsed < std::chrono::seconds(2),
         "enginePipeReadinessUsesAnOverallDeadline.bounded");
}

// A single pending instance wakes multiple waiters. Only one of them
// gets that handle. Each request must still reach the server exactly once.
void competingControlClientsDoNotReplayFrames() {
  constexpr size_t kClients = 6;
  const std::string name = TestPipeName("competing");
  const auto wide = Wide(name);
  HANDLE server = ::CreateNamedPipeW(
      wide.c_str(), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
      PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT |
          PIPE_REJECT_REMOTE_CLIENTS,
      1, 4096, 4096, 0, nullptr);
  Expect(server != INVALID_HANDLE_VALUE, "controlCompetition.create");
  if (server == INVALID_HANDLE_VALUE) return;

  std::atomic<size_t> ready{0};
  std::atomic<bool> start{false};
  std::vector<EngineIpcResult> responses(kClients);
  std::vector<std::thread> clients;
  for (size_t i = 0; i < kClients; ++i) {
    clients.emplace_back([&, i]() {
      ++ready;
      while (!start.load()) std::this_thread::yield();
      responses[i] = ExchangeEngineFrame(
          name, {0, 0, 0, 1, static_cast<uint8_t>(i)}, 5000);
    });
  }
  while (ready.load() != kClients) std::this_thread::yield();
  start.store(true);
  std::vector<int> seen(kClients);
  const auto deadline =
      std::chrono::steady_clock::now() + std::chrono::seconds(2);
  size_t answered = 0;
  bool awaiting_close = false;
  // Let the last client drain its reply within the same server deadline.
  while ((answered < kClients || awaiting_close) &&
         std::chrono::steady_clock::now() < deadline) {
    DWORD available = 0;
    if (!::PeekNamedPipe(server, nullptr, 0, nullptr, &available, nullptr)) {
      const DWORD error = ::GetLastError();
      if (error == ERROR_BROKEN_PIPE || error == ERROR_NO_DATA) {
        ::DisconnectNamedPipe(server);
        awaiting_close = false;
      }
      ::ConnectNamedPipe(server, nullptr);
    } else if (!awaiting_close && available >= 5) {
      uint8_t bytes[5]{};
      DWORD count = 0;
      if (!::ReadFile(server, bytes, 5, &count, nullptr) || count != 5 ||
          bytes[3] != 1 || bytes[4] >= kClients) {
        break;
      }
      ++seen[bytes[4]];
      if (!::WriteFile(server, bytes, 5, &count, nullptr) || count != 5) break;
      ++answered;
      awaiting_close = true;
    }
    std::this_thread::sleep_for(std::chrono::milliseconds(1));
  }
  // Closing the server releases readers even on a failed exchange.
  ::CloseHandle(server);
  for (auto& client : clients) client.join();
  for (size_t i = 0; i < kClients; ++i) {
    const std::vector<uint8_t> expected{0, 0, 0, 1, static_cast<uint8_t>(i)};
    Expect(seen[i] == 1 && responses[i].error.empty() &&
               responses[i].response == expected,
           "controlCompetition.singleRoundTrip");
  }
}

// A connected Engine that never answers must not retain the caller's thread.
// The frame is delivered once and the expired deadline is a timeout, never an
// IPC outage that a caller could replay.
void stalledEngineRequestEndsAtItsDeadline() {
  const std::string name = TestPipeName("stalled");
  const auto wide = Wide(name);
  HANDLE server = ::CreateNamedPipeW(
      wide.c_str(), PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
      PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_NOWAIT |
          PIPE_REJECT_REMOTE_CLIENTS,
      1, 4096, 4096, 0, nullptr);
  Expect(server != INVALID_HANDLE_VALUE, "stalledEngineRequest.create");
  if (server == INVALID_HANDLE_VALUE) return;

  EngineIpcResult result;
  std::chrono::steady_clock::duration elapsed{};
  std::thread client([&]() {
    const auto started = std::chrono::steady_clock::now();
    result = ExchangeEngineFrame(name, {0, 0, 0, 1, 7}, 300);
    elapsed = std::chrono::steady_clock::now() - started;
  });
  bool received = false;
  const auto server_deadline =
      std::chrono::steady_clock::now() + std::chrono::seconds(2);
  while (!received && std::chrono::steady_clock::now() < server_deadline) {
    ::ConnectNamedPipe(server, nullptr);
    DWORD available = 0;
    if (::PeekNamedPipe(server, nullptr, 0, nullptr, &available, nullptr) &&
        available >= 5) {
      uint8_t bytes[5]{};
      DWORD count = 0;
      received = ::ReadFile(server, bytes, 5, &count, nullptr) && count == 5 &&
                 bytes[3] == 1 && bytes[4] == 7;
      break;
    }
    std::this_thread::sleep_for(std::chrono::milliseconds(1));
  }
  // Never answer. Only the client's own deadline may end its read.
  client.join();
  ::CloseHandle(server);
  Expect(received, "stalledEngineRequest.frameDelivered");
  Expect(result.timed_out && result.response.empty() && !result.error.empty(),
         "stalledEngineRequest.timedOut");
  Expect(elapsed >= std::chrono::milliseconds(250),
         "stalledEngineRequest.waited");
  Expect(elapsed < std::chrono::seconds(3), "stalledEngineRequest.bounded");
}

void invalidExchangeDeadlinesAreRejected() {
  const std::string name = TestPipeName("deadline");
  const EngineIpcResult zero = ExchangeEngineFrame(name, {0, 0, 0, 1, 7}, 0);
  Expect(!zero.timed_out && zero.error.find("timeout is invalid") !=
                                std::string::npos,
         "invalidExchangeDeadline.zero");
  const EngineIpcResult excessive =
      ExchangeEngineFrame(name, {0, 0, 0, 1, 7}, 30 * 60 * 1000 + 1);
  Expect(!excessive.timed_out &&
             excessive.error.find("timeout is invalid") != std::string::npos,
         "invalidExchangeDeadline.excessive");
}

void engineEventPipeReadsFramesWithReadOnlyClientAccess() {
  const std::string pipe_name = TestPipeName("stream.events");
  const std::wstring pipe_name_wide = Wide(pipe_name);
  HANDLE server = ::CreateNamedPipeW(
      pipe_name_wide.c_str(), PIPE_ACCESS_OUTBOUND,
      PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, 1, 4096, 4096, 0,
      nullptr);
  Expect(server != INVALID_HANDLE_VALUE,
         "engineEventPipeReadsFramesWithReadOnlyClientAccess.create");
  if (server == INVALID_HANDLE_VALUE) return;

  auto active = std::make_shared<EngineEventCancellation>();
  std::mutex mutex;
  std::condition_variable delivered;
  bool callback_called = false;
  EngineIpcResult received;
  std::thread reader([&]() {
    StreamEngineEvents(pipe_name, active, [&](EngineIpcResult event) {
      {
        std::lock_guard<std::mutex> lock(mutex);
        received = std::move(event);
        callback_called = true;
      }
      active->Cancel();
      delivered.notify_one();
    });
  });

  const BOOL connected = ::ConnectNamedPipe(server, nullptr);
  const bool connection_ready =
      connected || ::GetLastError() == ERROR_PIPE_CONNECTED;
  Expect(connection_ready,
         "engineEventPipeReadsFramesWithReadOnlyClientAccess.connect");
  const std::vector<uint8_t> frame{0, 0, 0, 3, 1, 2, 3};
  bool wrote = connection_ready;
  for (size_t index = 0; wrote && index < frame.size(); ++index) {
    DWORD written = 0;
    wrote = ::WriteFile(server, frame.data() + index, 1, &written, nullptr) &&
            written == 1;
    if (wrote) ::FlushFileBuffers(server);
  }
  Expect(wrote, "engineEventPipeReadsFramesWithReadOnlyClientAccess.write");

  {
    std::unique_lock<std::mutex> lock(mutex);
    delivered.wait_for(lock, std::chrono::seconds(2),
                       [&]() { return callback_called; });
  }
  active->Cancel();
  reader.join();
  Expect(callback_called,
         "engineEventPipeReadsFramesWithReadOnlyClientAccess.callback");
  if (callback_called) {
    Expect(received.error.empty(),
           "engineEventPipeReadsFramesWithReadOnlyClientAccess.error");
    Expect(received.response == frame,
           "engineEventPipeReadsFramesWithReadOnlyClientAccess.frame");
  }
  ::DisconnectNamedPipe(server);
  ::CloseHandle(server);
}

void engineEventPipeReportsTruncatedBody() {
  const std::string pipe_name = TestPipeName("stream.events");
  const std::wstring pipe_name_wide = Wide(pipe_name);
  HANDLE server = ::CreateNamedPipeW(
      pipe_name_wide.c_str(), PIPE_ACCESS_OUTBOUND,
      PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, 1, 4096, 4096, 0,
      nullptr);
  Expect(server != INVALID_HANDLE_VALUE,
         "engineEventPipeReportsTruncatedBody.create");
  if (server == INVALID_HANDLE_VALUE) return;

  auto active = std::make_shared<EngineEventCancellation>();
  std::mutex mutex;
  std::condition_variable delivered;
  bool callback_called = false;
  EngineIpcResult received;
  std::thread reader([&]() {
    StreamEngineEvents(pipe_name, active, [&](EngineIpcResult event) {
      {
        std::lock_guard<std::mutex> lock(mutex);
        received = std::move(event);
        callback_called = true;
      }
      active->Cancel();
      delivered.notify_one();
    });
  });

  const BOOL connected = ::ConnectNamedPipe(server, nullptr);
  const bool connection_ready =
      connected || ::GetLastError() == ERROR_PIPE_CONNECTED;
  Expect(connection_ready,
         "engineEventPipeReportsTruncatedBody.connect");
  const std::vector<uint8_t> frame{0, 0, 0, 4, 1};
  DWORD written = 0;
  const bool wrote =
      connection_ready &&
      ::WriteFile(server, frame.data(), static_cast<DWORD>(frame.size()),
                  &written, nullptr) &&
      written == static_cast<DWORD>(frame.size());
  Expect(wrote, "engineEventPipeReportsTruncatedBody.write");
  ::FlushFileBuffers(server);
  ::DisconnectNamedPipe(server);
  ::CloseHandle(server);

  {
    std::unique_lock<std::mutex> lock(mutex);
    delivered.wait_for(lock, std::chrono::seconds(2),
                       [&]() { return callback_called; });
  }
  active->Cancel();
  reader.join();
  Expect(callback_called,
         "engineEventPipeReportsTruncatedBody.callback");
  if (callback_called) {
    Expect(!received.error.empty(),
           "engineEventPipeReportsTruncatedBody.error");
    Expect(received.response.empty(),
           "engineEventPipeReportsTruncatedBody.frame");
  }
}

void engineEventPipeReportsFatalValidationErrors() {
  auto active = std::make_shared<EngineEventCancellation>();
  std::mutex mutex;
  std::condition_variable delivered;
  bool callback_called = false;
  EngineIpcResult received;
  std::thread reader([&]() {
    StreamEngineEvents("invalid-event-pipe", active,
                       [&](EngineIpcResult event) {
                         {
                           std::lock_guard<std::mutex> lock(mutex);
                           received = std::move(event);
                           callback_called = true;
                         }
                         delivered.notify_one();
                       });
  });
  {
    std::unique_lock<std::mutex> lock(mutex);
    delivered.wait_for(lock, std::chrono::seconds(1),
                       [&]() { return callback_called; });
  }
  active->Cancel();
  reader.join();
  Expect(callback_called,
         "engineEventPipeReportsFatalValidationErrors.callback");
  Expect(received.error.find("outside the Usque namespace") !=
             std::string::npos,
         "engineEventPipeReportsFatalValidationErrors.error");
}

void engineEventPipeScenario(const char* name, std::vector<uint8_t> bytes,
                             bool cancel, bool expect_error, bool eof = false) {
  const std::string pipe_name = TestPipeName(name) + ".events";
  HANDLE server = ::CreateNamedPipeW(
      Wide(pipe_name).c_str(), PIPE_ACCESS_OUTBOUND | FILE_FLAG_OVERLAPPED,
      PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, 1, 4096, 4096, 0,
      nullptr);
  Expect(server != INVALID_HANDLE_VALUE, name);
  if (server == INVALID_HANDLE_VALUE) return;
  HANDLE connected_event = ::CreateEventW(nullptr, TRUE, FALSE, nullptr);
  OVERLAPPED connection{};
  connection.hEvent = connected_event;
  const BOOL connected = ::ConnectNamedPipe(server, &connection);
  const DWORD connection_error = connected ? ERROR_SUCCESS : ::GetLastError();
  auto cancellation = std::make_shared<EngineEventCancellation>();
  std::mutex mutex;
  std::condition_variable finished;
  bool reader_finished = false;
  int callbacks = 0;
  EngineIpcResult received;
  std::thread reader([&]() {
    StreamEngineEvents(pipe_name, cancellation, [&](EngineIpcResult event) {
      received = std::move(event);
      ++callbacks;
      cancellation->Cancel();
    });
    {
      std::lock_guard<std::mutex> lock(mutex);
      reader_finished = true;
    }
    finished.notify_one();
  });
  const bool connection_ready =
      connected || connection_error == ERROR_PIPE_CONNECTED ||
      (connection_error == ERROR_IO_PENDING &&
       ::WaitForSingleObject(connected_event, 2000) == WAIT_OBJECT_0);
  Expect(connection_ready, name);
  if (!connection_ready) {
    ::CancelIoEx(server, &connection);
    DWORD ignored = 0;
    ::GetOverlappedResult(server, &connection, &ignored, TRUE);
  }
  if (connection_ready && !bytes.empty()) {
    HANDLE written_event = ::CreateEventW(nullptr, TRUE, FALSE, nullptr);
    OVERLAPPED write{};
    write.hEvent = written_event;
    DWORD written = 0;
    const BOOL wrote = ::WriteFile(server, bytes.data(),
                                   static_cast<DWORD>(bytes.size()), &written,
                                   &write);
    const DWORD write_error = wrote ? ERROR_SUCCESS : ::GetLastError();
    bool write_completed = wrote;
    if (!wrote && write_error == ERROR_IO_PENDING) {
      if (::WaitForSingleObject(written_event, 2000) == WAIT_OBJECT_0) {
        write_completed =
            ::GetOverlappedResult(server, &write, &written, FALSE) != FALSE;
      } else {
        ::CancelIoEx(server, &write);
        ::GetOverlappedResult(server, &write, &written, TRUE);
      }
    }
    Expect(write_completed && written == bytes.size(), name);
    ::CloseHandle(written_event);
    // Ensure a partial header/body has reached the reader before cancelling
    // or signalling EOF; the pending overlapped read still owns its buffer.
    if (write_completed) ::FlushFileBuffers(server);
  }
  if (cancel || !connection_ready) {
    cancellation->Cancel();
  } else if (eof) {
    ::DisconnectNamedPipe(server);
  }
  {
    std::unique_lock<std::mutex> lock(mutex);
    const bool stopped = finished.wait_for(lock, std::chrono::seconds(2),
                                           [&]() { return reader_finished; });
    Expect(stopped, name);
    if (!stopped) {
      cancellation->Cancel();
      ::DisconnectNamedPipe(server);
    }
  }
  reader.join();
  Expect(callbacks == (cancel ? 0 : 1), name);
  if (!cancel && callbacks == 1) {
    Expect(!received.error.empty() == expect_error, name);
    Expect(expect_error ? received.response.empty() : received.response == bytes,
           name);
  }
  // Validation/error paths must use the same cancellation delivery gate.
  cancellation->Cancel();
  StreamEngineEvents("invalid-event-pipe", cancellation,
                     [&](EngineIpcResult) { ++callbacks; });
  Expect(callbacks == (cancel ? 0 : 1), name);
  ::DisconnectNamedPipe(server);
  ::CloseHandle(connected_event);
  ::CloseHandle(server);
}

void engineEventPipeCancellationAndFrameBounds() {
  engineEventPipeScenario("idle-cancel", {}, true, false);
  engineEventPipeScenario("header-cancel", {0, 0}, true, false);
  engineEventPipeScenario("body-cancel", {0, 0, 0, 4, 1}, true, false);
  engineEventPipeScenario("header-eof", {}, false, true, true);
  engineEventPipeScenario("header-truncated", {0, 0}, false, true, true);
  engineEventPipeScenario("body-truncated", {0, 0, 0, 4, 1}, false, true, true);
  engineEventPipeScenario("oversized", {0, 64, 0, 1}, false, true);
  engineEventPipeScenario("empty-frame", {0, 0, 0, 0}, false, false);
  std::vector<uint8_t> maximum(4 * 1024 * 1024 + 4, 0x5a);
  maximum[0] = 0;
  maximum[1] = 64;
  maximum[2] = 0;
  maximum[3] = 0;
  engineEventPipeScenario("maximum-frame", std::move(maximum), false, false);
}

void maintenanceShutdownMessagesAreClassified() {
  using usque::ClassifyMaintenanceShutdownMessage;
  using usque::MaintenanceShutdownAction;

  Expect(ClassifyMaintenanceShutdownMessage(WM_QUERYENDSESSION, 0,
                                             ENDSESSION_CLOSEAPP) ==
             MaintenanceShutdownAction::kAllow,
         "maintenanceShutdownMessagesAreClassified.query");
  Expect(ClassifyMaintenanceShutdownMessage(WM_ENDSESSION, TRUE,
                                             ENDSESSION_CLOSEAPP) ==
             MaintenanceShutdownAction::kCommit,
         "maintenanceShutdownMessagesAreClassified.commit");
  Expect(ClassifyMaintenanceShutdownMessage(WM_ENDSESSION, FALSE,
                                             ENDSESSION_CLOSEAPP) ==
             MaintenanceShutdownAction::kNone,
         "maintenanceShutdownMessagesAreClassified.cancelled");
  Expect(ClassifyMaintenanceShutdownMessage(WM_QUERYENDSESSION, 0,
                                             ENDSESSION_LOGOFF) ==
             MaintenanceShutdownAction::kAllow,
         "maintenanceShutdownMessagesAreClassified.logoff");
  for (LPARAM flags : {static_cast<LPARAM>(0),
                       static_cast<LPARAM>(ENDSESSION_LOGOFF),
                       static_cast<LPARAM>(ENDSESSION_CRITICAL),
                       static_cast<LPARAM>(ENDSESSION_CLOSEAPP | ENDSESSION_LOGOFF)}) {
    Expect(ClassifyMaintenanceShutdownMessage(WM_QUERYENDSESSION, 0, flags) ==
               MaintenanceShutdownAction::kAllow,
           "sessionEnding.queryDoesNotDisconnect");
    Expect(ClassifyMaintenanceShutdownMessage(WM_ENDSESSION, FALSE, flags) ==
               MaintenanceShutdownAction::kNone,
           "sessionEnding.cancelledDoesNotDisconnect");
    Expect(ClassifyMaintenanceShutdownMessage(WM_ENDSESSION, TRUE, flags) ==
               MaintenanceShutdownAction::kCommit,
           "sessionEnding.confirmedDisconnects");
  }
  Expect(ClassifyMaintenanceShutdownMessage(WM_CLOSE, 0,
                                             ENDSESSION_CLOSEAPP) ==
             MaintenanceShutdownAction::kNone,
         "maintenanceShutdownMessagesAreClassified.close");
}

}  // namespace

int main() {
  g_failures += RunShellIntegrationTests();
  initialWindowStaysWithinMonitorWorkArea();
  firstLaunchCentresAndRestoreRescales();
  defaultWindowOnMixedDpiMonitors();
  windowPlacementRoundTripsAndRejectsForeignValues();
  matchingCallbackIsConsumedOnlyOnce();
  callbackRequiresAnActiveSameTeamLogin();
  cancellationAndProcessReplacementDiscardState();
  malformedCallbacksAndTeamsAreRejected();
  unregisterDeletesOnlyAssociationPointingAtThisExe();
  temporaryAssociationRestoresPreviousHandler();
  enginePipeReadinessRetriesAInitiallyMissingPipe();
  enginePipeReadinessUsesAnOverallDeadline();
  competingControlClientsDoNotReplayFrames();
  stalledEngineRequestEndsAtItsDeadline();
  invalidExchangeDeadlinesAreRejected();
  engineEventPipeReadsFramesWithReadOnlyClientAccess();
  engineEventPipeReportsTruncatedBody();
  engineEventPipeReportsFatalValidationErrors();
  engineEventPipeCancellationAndFrameBounds();
  maintenanceShutdownMessagesAreClassified();
  if (g_failures != 0) {
    std::fprintf(stderr, "%d Windows runner tests failed\n", g_failures);
    return 1;
  }
  std::printf("windows_runner_test: ok\n");
  return 0;
}
