// Windows Settings can start the installed helper as the administrator
// who supplied credentials. Ask this desktop's Explorer to open a fresh
// confirmation instead of acting on that administrator's local data.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <ole2.h>
#include <exdisp.h>
#include <shlobj.h>
#include <shldisp.h>
#include <shlguid.h>
#include <wrl/client.h>

namespace {
using Microsoft::WRL::ComPtr;

struct Handle {
  HANDLE value = nullptr;
  ~Handle() { if (value) CloseHandle(value); }
};

struct User {
  alignas(TOKEN_USER) BYTE bytes[sizeof(TOKEN_USER) + SECURITY_MAX_SID_SIZE]{};
  bool Read(HANDLE process) {
    Handle token;
    DWORD size = 0;
    return OpenProcessToken(process, TOKEN_QUERY, &token.value) &&
           GetTokenInformation(token.value, TokenUser, bytes, sizeof(bytes), &size);
  }
  PSID Sid() { return reinterpret_cast<TOKEN_USER*>(bytes)->User.Sid; }
};

HRESULT OpenConfirmation(const wchar_t* helper) {
  ComPtr<IShellWindows> windows;
  HRESULT hr = CoCreateInstance(CLSID_ShellWindows, nullptr, CLSCTX_LOCAL_SERVER,
                                IID_PPV_ARGS(&windows));
  if (FAILED(hr)) return hr;
  VARIANT location{};
  location.vt = VT_I4;
  location.lVal = CSIDL_DESKTOP;
  VARIANT empty{};
  long window = 0;
  ComPtr<IDispatch> desktop;
  hr = windows->FindWindowSW(&location, &empty, SWC_DESKTOP, &window,
                             SWFO_NEEDDISPATCH, &desktop);
  if (hr != S_OK || !desktop) return E_FAIL;
  ComPtr<IServiceProvider> services;
  hr = desktop.As(&services);
  if (FAILED(hr)) return hr;
  ComPtr<IShellBrowser> browser;
  hr = services->QueryService(SID_STopLevelBrowser, IID_PPV_ARGS(&browser));
  if (FAILED(hr)) return hr;
  ComPtr<IShellView> view;
  hr = browser->QueryActiveShellView(&view);
  if (FAILED(hr)) return hr;
  ComPtr<IDispatch> background;
  hr = view->GetItemObject(SVGIO_BACKGROUND, IID_PPV_ARGS(&background));
  if (FAILED(hr)) return hr;
  ComPtr<IShellFolderViewDual> folder;
  hr = background.As(&folder);
  if (FAILED(hr)) return hr;
  ComPtr<IDispatch> application;
  hr = folder->get_Application(&application);
  if (FAILED(hr)) return hr;
  ComPtr<IShellDispatch2> shell;
  hr = application.As(&shell);
  if (FAILED(hr)) return hr;

  BSTR path = SysAllocString(helper);
  VARIANT args{};
  args.vt = VT_BSTR;
  args.bstrVal = SysAllocString(L"--desktop-confirmation");
  if (path && args.bstrVal) {
    // No URL, elevation verb, data-deletion option or user-supplied argument.
    hr = shell->ShellExecute(path, args, empty, empty, empty);
  } else {
    hr = E_OUTOFMEMORY;
  }
  VariantClear(&args);
  SysFreeString(path);
  return hr;
}
}  // namespace

// S_OK is the desktop user, S_FALSE requests one handoff. Quiet and MSI
// actions never pass through this interactive check.
extern "C" HRESULT UsqueDesktopUser() noexcept {
  DWORD pid = 0;
  HWND desktop = GetShellWindow();
  if (!desktop || !GetWindowThreadProcessId(desktop, &pid) || !pid) return E_FAIL;
  Handle shell;
  shell.value = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid);
  User current;
  User owner;
  if (!shell.value || !current.Read(GetCurrentProcess()) ||
      !owner.Read(shell.value)) return E_FAIL;
  return EqualSid(current.Sid(), owner.Sid()) ? S_OK : S_FALSE;
}

extern "C" HRESULT UsqueOpenDesktopConfirmation(const wchar_t* helper) noexcept {
  const HRESULT hr = CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
  if (FAILED(hr)) return hr;
  const HRESULT result = OpenConfirmation(helper);
  CoUninitialize();
  return result;
}
