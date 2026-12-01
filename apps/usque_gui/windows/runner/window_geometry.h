#ifndef RUNNER_WINDOW_GEOMETRY_H_
#define RUNNER_WINDOW_GEOMETRY_H_

#include <windows.h>

#include <algorithm>
#include <optional>

namespace usque {

// Logical client size, including the Flutter-drawn caption.
inline constexpr int kDefaultWindowWidth = 1040;
inline constexpr int kDefaultWindowHeight = 760;
inline constexpr int kMinimumWindowWidth = 520;
inline constexpr int kMinimumWindowHeight = 600;

// Leave a quarter of each work-area dimension free where the minimum usable
// size permits it. All dimensions returned to Win32 are physical pixels.
inline SIZE DefaultWindowSize(UINT dpi, const RECT& work_area) {
  const auto extent = [dpi](int preferred, int minimum, LONG available) -> LONG {
    // Match the original first-launch rounding for legacy placements.
    const LONG full = static_cast<LONG>(preferred * dpi / USER_DEFAULT_SCREEN_DPI);
    if (available <= 0) return full;
    const LONG usable = ::MulDiv(minimum, dpi, USER_DEFAULT_SCREEN_DPI);
    const LONG target = std::max<LONG>(usable, ::MulDiv(available, 3, 4));
    return std::min({full, target, available});
  };
  return {extent(kDefaultWindowWidth, kMinimumWindowWidth,
                 work_area.right - work_area.left),
          extent(kDefaultWindowHeight, kMinimumWindowHeight,
                 work_area.bottom - work_area.top)};
}

inline bool HasWindowSize(const RECT& bounds, SIZE size) {
  return bounds.right - bounds.left == size.cx &&
         bounds.bottom - bounds.top == size.cy;
}

// Windows supplies the drag position and the scaled size of a custom window.
// Only a window still at its automatic size follows the next monitor's default.
inline RECT DpiChangedWindowBounds(const RECT& previous, SIZE previous_default,
                                   RECT suggested, SIZE next_default) {
  if (HasWindowSize(previous, previous_default)) {
    suggested.right = suggested.left + next_default.cx;
    suggested.bottom = suggested.top + next_default.cy;
  }
  return suggested;
}

// Physical pixels. Keep the initial window and its minimum tracking size
// inside the monitor's usable area, including at high DPI or above a taskbar.
inline RECT FitWindowBounds(RECT bounds, const RECT& work_area) {
  const LONG work_width = work_area.right - work_area.left;
  const LONG work_height = work_area.bottom - work_area.top;
  if (work_width <= 0 || work_height <= 0) return bounds;

  const LONG width =
      std::clamp<LONG>(bounds.right - bounds.left, 1, work_width);
  const LONG height =
      std::clamp<LONG>(bounds.bottom - bounds.top, 1, work_height);
  const LONG left =
      std::clamp(bounds.left, work_area.left, work_area.right - width);
  const LONG top =
      std::clamp(bounds.top, work_area.top, work_area.bottom - height);
  return {left, top, left + width, top + height};
}

// Physical pixels. Centres a window of |width| x |height| in |work_area|.
inline RECT CenterWindowBounds(LONG width, LONG height, const RECT& work_area) {
  if (::IsRectEmpty(&work_area)) return {0, 0, width, height};
  const LONG left = work_area.left + (work_area.right - work_area.left - width) / 2;
  const LONG top = work_area.top + (work_area.bottom - work_area.top - height) / 2;
  return FitWindowBounds({left, top, left + width, top + height}, work_area);
}

// Keep the saved origin. Default-sized windows adapt to the work area, while
// custom sizes retain their logical dimensions across DPI changes.
inline RECT RestoreWindowBounds(const RECT& saved, UINT saved_dpi, UINT dpi,
                                const RECT& work_area,
                                std::optional<SIZE> default_size = std::nullopt) {
  LONG width = saved.right - saved.left;
  LONG height = saved.bottom - saved.top;
  if (default_size) {
    width = default_size->cx;
    height = default_size->cy;
  } else if (saved_dpi != 0 && dpi != 0 && saved_dpi != dpi) {
    width = ::MulDiv(width, static_cast<int>(dpi), static_cast<int>(saved_dpi));
    height =
        ::MulDiv(height, static_cast<int>(dpi), static_cast<int>(saved_dpi));
  }
  return FitWindowBounds(
      {saved.left, saved.top, saved.left + width, saved.top + height},
      work_area);
}

}  // namespace usque

#endif  // RUNNER_WINDOW_GEOMETRY_H_
