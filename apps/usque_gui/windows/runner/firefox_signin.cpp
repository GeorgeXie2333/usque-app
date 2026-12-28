#include "firefox_signin.h"

#include <WebView2.h>
#include <WebView2EnvironmentOptions.h>
#include <bcrypt.h>
#include <sddl.h>
#include <wrl.h>

#include <filesystem>
#include <vector>

using Microsoft::WRL::Callback;
using Microsoft::WRL::ComPtr;

namespace {

std::wstring Wide(const std::string& text) {
  if (text.empty() || text.size() > 65536) return {};
  int count = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, text.data(),
                                  static_cast<int>(text.size()), nullptr, 0);
  if (!count) return {};
  std::wstring result(count, L'\0');
  if (!MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, text.data(),
                           static_cast<int>(text.size()), result.data(),
                           count)) {
    return {};
  }
  return result;
}

std::string Utf8(const wchar_t* text) {
  if (!text) return {};
  const size_t length = wcsnlen_s(text, 65537);
  if (length > 65536) return {};
  int count = WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, text,
                                  static_cast<int>(length), nullptr, 0, nullptr,
                                  nullptr);
  if (!count) return {};
  std::string result(count, '\0');
  if (!WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, text,
                           static_cast<int>(length), result.data(), count,
                           nullptr, nullptr)) {
    return {};
  }
  return result;
}

std::string Hex(const unsigned char* bytes, size_t size) {
  constexpr char hex[] = "0123456789abcdef";
  std::string result;
  result.reserve(size * 2);
  for (size_t i = 0; i < size; ++i) {
    result += hex[bytes[i] >> 4];
    result += hex[bytes[i] & 15];
  }
  return result;
}

std::wstring PrivateDirectory() {
  HANDLE token = nullptr;
  if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) return {};
  DWORD count = 0;
  GetTokenInformation(token, TokenUser, nullptr, 0, &count);
  std::vector<unsigned char> storage(count);
  bool ok =
      count && GetTokenInformation(token, TokenUser, storage.data(), count, &count);
  CloseHandle(token);
  if (!ok) return {};
  LPWSTR sid = nullptr;
  if (!ConvertSidToStringSidW(
          reinterpret_cast<TOKEN_USER*>(storage.data())->User.Sid, &sid)) {
    return {};
  }
  const std::wstring sddl =
      L"D:P(A;;FA;;;SY)(A;;FA;;;" + std::wstring(sid) + L")";
  LocalFree(sid);
  PSECURITY_DESCRIPTOR descriptor = nullptr;
  if (!ConvertStringSecurityDescriptorToSecurityDescriptorW(
          sddl.c_str(), SDDL_REVISION_1, &descriptor, nullptr)) {
    return {};
  }
  wchar_t base[MAX_PATH + 1]{};
  unsigned char random[16];
  std::wstring directory;
  if (GetTempPathW(MAX_PATH, base) &&
      BCryptGenRandom(nullptr, random, sizeof(random),
                      BCRYPT_USE_SYSTEM_PREFERRED_RNG) >= 0) {
    directory =
        std::wstring(base) + L"usque-firefox-" + Wide(Hex(random, sizeof(random)));
    SECURITY_ATTRIBUTES attributes{sizeof(attributes), descriptor, FALSE};
    if (!CreateDirectoryW(directory.c_str(), &attributes)) directory.clear();
  }
  LocalFree(descriptor);
  return directory;
}

// WebChannel bridge matching accounts.firefox.com desktop sync protocol.
constexpr wchar_t kWebChannelScript[] = LR"JS(
(function() {
  if (window.__usqueFxaHooked) return;
  window.__usqueFxaHooked = true;
  var allowedHost = function() {
    var h = (window.location.hostname || '').toLowerCase();
    return h === 'accounts.firefox.com' || h.endsWith('.firefox.com');
  };
  var reply = function(id, messageId, command, data) {
    var detail = { id: id, message: { messageId: messageId, command: command, data: data } };
    window.dispatchEvent(new CustomEvent('WebChannelMessageToContent', { detail: detail }));
    document.dispatchEvent(new CustomEvent('WebChannelMessageToContent', { detail: detail }));
  };
  var lastToken = '';
  var onChannel = function(e) {
    if (!allowedHost()) return;
    var d = e.detail;
    if (typeof d === 'string') { try { d = JSON.parse(d); } catch (err) { return; } }
    if (!d || !d.message) return;
    var id = d.id || 'account_updates';
    var msg = d.message;
    var cmd = msg.command;
    var mid = msg.messageId;
    if (cmd === 'fxaccounts:fxa_status') {
      reply(id, mid, cmd, { capabilities: {}, signedInUser: null });
    } else if (cmd === 'fxaccounts:can_link_account') {
      reply(id, mid, cmd, { ok: true });
    } else if (cmd === 'fxaccounts:login' || cmd === 'fxaccounts:oauth_login') {
      var data = msg.data || {};
      var token = (data.sessionToken || data.token || '').trim().toLowerCase();
      var email = typeof data.email === 'string' ? data.email : '';
      if (/^[0-9a-f]{64}$/.test(token) && token !== lastToken) {
        lastToken = token;
        try {
          window.chrome.webview.postMessage(JSON.stringify({ email: email, session_token: token }));
        } catch (err) {}
      }
      if (mid) reply(id, mid, cmd, { ok: true });
    } else if (mid) {
      reply(id, mid, cmd, { ok: true });
    }
  };
  window.addEventListener('WebChannelMessageToChrome', onChannel);
  document.addEventListener('WebChannelMessageToChrome', onChannel);
})();
)JS";

bool AllowedStartUrl(const std::string& url) {
  return url.rfind("https://accounts.firefox.com/", 0) == 0;
}

}  // namespace

struct FirefoxSignIn::Session : std::enable_shared_from_this<Session> {
  flutter::MethodChannel<flutter::EncodableValue>* channel = nullptr;
  std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>> open_result;
  std::string url;
  std::string user_agent;
  HWND window = nullptr;
  ComPtr<ICoreWebView2Environment> environment;
  ComPtr<ICoreWebView2Controller> controller;
  ComPtr<ICoreWebView2> webview;
  std::wstring directory;
  bool closed = false;

  ~Session() {
    if (controller) controller->Close();
    webview.Reset();
    controller.Reset();
    environment.Reset();
    if (!directory.empty()) {
      std::error_code ec;
      std::filesystem::remove_all(directory, ec);
    }
  }

  void ReplyOpen(bool ok) {
    if (!open_result) return;
    auto reply = std::move(open_result);
    if (ok) {
      reply->Success(flutter::EncodableValue(true));
    } else {
      reply->Error("FIREFOX_BROWSER_UNAVAILABLE",
                   "In-app browser sign-in is unavailable.");
    }
  }

  void Close(bool notify_user_closed) {
    if (closed) return;
    auto keep = shared_from_this();
    closed = true;
    ReplyOpen(false);
    if (window) {
      HWND target = window;
      window = nullptr;
      DestroyWindow(target);
    }
    if (controller) controller->Close();
    webview.Reset();
    controller.Reset();
    environment.Reset();
    if (notify_user_closed && channel) {
      channel->InvokeMethod("onFirefoxBrowserClosed", nullptr);
    }
  }

  static LRESULT CALLBACK Proc(HWND window,
                               UINT message,
                               WPARAM wparam,
                               LPARAM lparam) {
    auto* self =
        reinterpret_cast<Session*>(GetWindowLongPtrW(window, GWLP_USERDATA));
    if (message == WM_NCCREATE) {
      self = static_cast<Session*>(
          reinterpret_cast<CREATESTRUCTW*>(lparam)->lpCreateParams);
      SetWindowLongPtrW(window, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(self));
    }
    if (self) {
      if (message == WM_SIZE && self->controller) {
        RECT bounds;
        GetClientRect(window, &bounds);
        self->controller->put_Bounds(bounds);
        return 0;
      }
      if (message == WM_CLOSE) {
        self->Close(true);
        return 0;
      }
      if (message == WM_NCDESTROY) {
        SetWindowLongPtrW(window, GWLP_USERDATA, 0);
      }
    }
    return DefWindowProcW(window, message, wparam, lparam);
  }

  void Setup() {
    const std::weak_ptr<Session> weak = shared_from_this();
    ComPtr<ICoreWebView2Settings> settings;
    if (SUCCEEDED(webview->get_Settings(&settings))) {
      settings->put_AreDevToolsEnabled(FALSE);
      settings->put_AreDefaultContextMenusEnabled(FALSE);
      settings->put_IsStatusBarEnabled(FALSE);
      ComPtr<ICoreWebView2Settings2> settings2;
      if (!user_agent.empty() && SUCCEEDED(settings.As(&settings2))) {
        settings2->put_UserAgent(Wide(user_agent).c_str());
      }
    }
    EventRegistrationToken token{};
    webview->add_WebMessageReceived(
        Callback<ICoreWebView2WebMessageReceivedEventHandler>(
            [weak](ICoreWebView2*,
                   ICoreWebView2WebMessageReceivedEventArgs* args) -> HRESULT {
              auto self = weak.lock();
              if (!self || self->closed || !self->channel) return S_OK;
              LPWSTR raw_source = nullptr;
              LPWSTR raw_msg = nullptr;
              const bool ok =
                  SUCCEEDED(args->get_Source(&raw_source)) &&
                  SUCCEEDED(args->TryGetWebMessageAsString(&raw_msg));
              std::string source = raw_source ? Utf8(raw_source) : "";
              std::string payload = raw_msg ? Utf8(raw_msg) : "";
              if (raw_source) CoTaskMemFree(raw_source);
              if (raw_msg) {
                SecureZeroMemory(raw_msg, wcslen(raw_msg) * sizeof(wchar_t));
                CoTaskMemFree(raw_msg);
              }
              if (ok &&
                  source.rfind("https://accounts.firefox.com/", 0) == 0 &&
                  !payload.empty() && payload.size() <= 4096) {
                std::vector<uint8_t> bytes(payload.begin(), payload.end());
                auto arg = std::make_unique<flutter::EncodableValue>(
                    std::move(bytes));
                self->channel->InvokeMethod("onFirefoxBrowserSession",
                                            std::move(arg));
              }
              if (!payload.empty()) {
                SecureZeroMemory(payload.data(), payload.size());
              }
              return S_OK;
            })
            .Get(),
        &token);
    webview->AddScriptToExecuteOnDocumentCreated(
        kWebChannelScript,
        Callback<ICoreWebView2AddScriptToExecuteOnDocumentCreatedCompletedHandler>(
            [weak](HRESULT error, LPCWSTR) -> HRESULT {
              auto self = weak.lock();
              if (!self || self->closed) return S_OK;
              if (FAILED(error)) {
                self->Close(false);
                return S_OK;
              }
              RECT bounds;
              GetClientRect(self->window, &bounds);
              self->controller->put_Bounds(bounds);
              self->controller->put_IsVisible(TRUE);
              if (FAILED(self->webview->Navigate(Wide(self->url).c_str()))) {
                self->Close(false);
                return S_OK;
              }
              self->ReplyOpen(true);
              return S_OK;
            })
            .Get());
  }

  void Start(HWND parent) {
    directory = PrivateDirectory();
    if (directory.empty()) {
      Close(false);
      return;
    }
    WNDCLASSW type{};
    type.lpfnWndProc = Proc;
    type.hInstance = GetModuleHandleW(nullptr);
    type.lpszClassName = L"UsqueFirefoxSignIn";
    type.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    if (!RegisterClassW(&type) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) {
      Close(false);
      return;
    }
    window = CreateWindowExW(
        WS_EX_DLGMODALFRAME, type.lpszClassName,
        L"Usque \u00b7 Firefox IP Protection",
        WS_OVERLAPPEDWINDOW | WS_VISIBLE, CW_USEDEFAULT, CW_USEDEFAULT, 520,
        720, parent, nullptr, type.hInstance, this);
    if (!window) {
      Close(false);
      return;
    }
    const std::weak_ptr<Session> weak = shared_from_this();
    auto options = Microsoft::WRL::Make<CoreWebView2EnvironmentOptions>();
    if (!options ||
        FAILED(options->put_AllowSingleSignOnUsingOSPrimaryAccount(FALSE)) ||
        FAILED(options->put_ExclusiveUserDataFolderAccess(TRUE)) ||
        FAILED(options->put_IsCustomCrashReportingEnabled(TRUE)) ||
        FAILED(options->put_ReleaseChannels(
            COREWEBVIEW2_RELEASE_CHANNELS_STABLE))) {
      Close(false);
      return;
    }
    const HRESULT status = CreateCoreWebView2EnvironmentWithOptions(
        nullptr, directory.c_str(), options.Get(),
        Callback<ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler>(
            [weak](HRESULT error,
                   ICoreWebView2Environment* environment) -> HRESULT {
              auto self = weak.lock();
              if (!self || self->closed) return S_OK;
              if (FAILED(error) || !environment) {
                self->Close(false);
                return S_OK;
              }
              self->environment = environment;
              ComPtr<ICoreWebView2Environment10> modern;
              ComPtr<ICoreWebView2ControllerOptions> ctrl_options;
              if (FAILED(environment->QueryInterface(IID_PPV_ARGS(&modern))) ||
                  FAILED(modern->CreateCoreWebView2ControllerOptions(
                      &ctrl_options)) ||
                  FAILED(ctrl_options->put_IsInPrivateModeEnabled(TRUE))) {
                self->Close(false);
                return S_OK;
              }
              if (FAILED(modern->CreateCoreWebView2ControllerWithOptions(
                      self->window, ctrl_options.Get(),
                      Callback<ICoreWebView2CreateCoreWebView2ControllerCompletedHandler>(
                          [weak](HRESULT err,
                                 ICoreWebView2Controller* controller) -> HRESULT {
                            auto live = weak.lock();
                            if (!live || live->closed) {
                              if (controller) controller->Close();
                              return S_OK;
                            }
                            if (FAILED(err) || !controller) {
                              if (controller) controller->Close();
                              live->Close(false);
                              return S_OK;
                            }
                            live->controller = controller;
                            if (FAILED(controller->get_CoreWebView2(
                                    &live->webview))) {
                              live->Close(false);
                            } else {
                              live->Setup();
                            }
                            return S_OK;
                          })
                          .Get()))) {
                self->Close(false);
              }
              return S_OK;
            })
            .Get());
    if (FAILED(status)) Close(false);
  }
};

FirefoxSignIn::FirefoxSignIn(
    HWND parent,
    flutter::MethodChannel<flutter::EncodableValue>* channel)
    : parent_(parent), channel_(channel) {}

FirefoxSignIn::~FirefoxSignIn() { Close(); }

void FirefoxSignIn::Close() {
  if (current_) {
    current_->Close(false);
    current_.reset();
  }
}

void FirefoxSignIn::Open(
    const std::string& url,
    const std::string& user_agent,
    std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>> result) {
  Close();
  if (!AllowedStartUrl(url) || user_agent.size() > 512) {
    result->Error("FIREFOX_BROWSER_UNAVAILABLE",
                  "Invalid Firefox sign-in URL.");
    return;
  }
  current_ = std::make_shared<Session>();
  current_->channel = channel_;
  current_->url = url;
  current_->user_agent = user_agent;
  current_->open_result = std::move(result);
  current_->Start(parent_);
}
