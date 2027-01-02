#pragma once

#include "state.h"

#include <windows.h>
#include <algorithm>
#include <charconv>
#include <cstdint>

namespace usque::setup {

// EXE custom actions do not pass their exit code in MSI error record 1722.
// Burn's verbose package log can supply it. This is presentation only. Never
// copy arbitrary log text or use a log entry to decide installation success.
inline unsigned ValidationExit(std::string_view bytes) {
  constexpr std::string_view marker = "CustomAction ValidateAgentStartup returned actual error code ";
  std::string ascii;
  if (bytes.find('\0') != std::string_view::npos) {
    // UTF-16LE. Replace non-ASCII units rather than dropping their high byte.
    ascii.reserve(bytes.size() / 2);
    for (size_t i = 1; i < bytes.size(); i += 2)
      ascii += bytes[i] == 0 ? bytes[i - 1] : '?';
    bytes = ascii;
  }
  const auto start = bytes.rfind(marker);
  if (start == std::string_view::npos || (start && bytes[start - 1] != '\n')) return 0;
  bytes.remove_prefix(start + marker.size());
  long long value = 0;
  const auto end = bytes.data() + bytes.size();
  const auto parsed = std::from_chars(bytes.data(), end, value);
  if (parsed.ec != std::errc{} || value < INT32_MIN || value > UINT32_MAX) return 0;
  const std::string_view rest(parsed.ptr, static_cast<size_t>(end - parsed.ptr));
  if (!rest.empty() && !rest.starts_with(" (") && !rest.starts_with('\r') && !rest.starts_with('\n')) return 0;
  const auto code = static_cast<unsigned>(value);
  return ValidationFailure{1722, code}.Reason().empty() ? 0 : code;
}

class ValidationLog {
 public:
  void Begin(const std::wstring& path) {
    path_.clear();
    // Only Burn's normal local package log. No directory search, alternate
    // streams, network shares or user-supplied log destinations.
    wchar_t temp[MAX_PATH + 1]{};
    const DWORD length = GetTempPathW(MAX_PATH + 1, temp);
    if (length < 3 || length > MAX_PATH || temp[1] != L':' || temp[2] != L'\\' ||
        path.size() <= length || CompareStringOrdinal(temp, static_cast<int>(length), path.data(),
          static_cast<int>(length), TRUE) != CSTR_EQUAL ||
        path.find_first_of(L"\\/:", length) != std::wstring::npos ||
        !path.ends_with(L"_UsqueMsi.log") || GetDriveTypeW(path.substr(0, 3).c_str()) != DRIVE_FIXED) return;
    WIN32_FILE_ATTRIBUTE_DATA info{};
    if (GetFileAttributesExW(path.c_str(), GetFileExInfoStandard, &info)) {
      if (info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)) return;
      offset_ = (static_cast<LONGLONG>(info.nFileSizeHigh) << 32) | info.nFileSizeLow;
    } else if (GetLastError() == ERROR_FILE_NOT_FOUND) {
      offset_ = 0;
    } else return;
    path_ = path;
  }

  unsigned ReadExit() const {
    if (path_.empty()) return 0;
    const HANDLE file = CreateFileW(path_.c_str(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE |
      FILE_SHARE_DELETE, nullptr, OPEN_EXISTING, FILE_FLAG_OPEN_REPARSE_POINT, nullptr);
    if (file == INVALID_HANDLE_VALUE) return 0;
    struct Close { HANDLE file; ~Close() { CloseHandle(file); } } close{file};
    BY_HANDLE_FILE_INFORMATION info{};
    LARGE_INTEGER size{};
    if (GetFileType(file) != FILE_TYPE_DISK || !GetFileInformationByHandle(file, &info) ||
        (info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)) ||
        !GetFileSizeEx(file, &size) || size.QuadPart <= offset_) return 0;
    // Burn appends on retry. Ignore prior attempts and bound the rollback tail.
    LARGE_INTEGER start{};
    start.QuadPart = (std::max)(offset_, size.QuadPart - 1024 * 1024);
    if (!SetFilePointerEx(file, start, nullptr, FILE_BEGIN)) return 0;
    std::string bytes(static_cast<size_t>(size.QuadPart - start.QuadPart), '\0');
    DWORD read = 0;
    if (!ReadFile(file, bytes.data(), static_cast<DWORD>(bytes.size()), &read, nullptr) ||
        read != bytes.size()) return 0;
    return ValidationExit(bytes);
  }

 private:
  std::wstring path_;
  LONGLONG offset_ = 0;
};
}  // namespace usque::setup
