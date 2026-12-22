#ifndef USQUE_LINUX_TRAY_ACTIVATION_H_
#define USQUE_LINUX_TRAY_ACTIVATION_H_

#include <chrono>
#include <string>
#include <string_view>
#include <utility>

// Plasma sends a Wayland activation token just before activating a tray item
// or opening its menu. Only the same session-bus client can finish that action.
class UsqueTrayActivation {
 public:
  using Clock = std::chrono::steady_clock;
  enum class Action { Icon, Menu };

  void Offer(const char* sender, std::string_view token, Clock::time_point now) {
    Clear();
    if (!sender || !*sender || token.empty() || token.size() > 2048) return;
    sender_ = sender;
    token_ = token;
    expires_ = now + std::chrono::seconds(5);
  }

  void MenuOpened(const char* sender, Clock::time_point now) {
    if (!sender || sender_ != sender || now >= expires_) return;
    // A menu can stay open as long as the user needs to read it.
    menu_ = true;
    expires_ = Clock::time_point::max();
  }

  void MenuClosed(const char* sender, Clock::time_point now) {
    if (!sender || sender_ != sender || !menu_ || now >= expires_) return;
    // Plasma 6.3 sends "closed" immediately before the selected item's
    // "clicked". Keep it for that follow-up, never for a new icon activation.
    expires_ = now + std::chrono::seconds(1);
  }

  std::string Take(const char* sender, Clock::time_point now, Action action = Action::Icon) {
    if (now >= expires_) Clear();
    if (!sender || sender_ != sender || (menu_ && action != Action::Menu)) return {};
    sender_.clear();
    return std::exchange(token_, {});
  }

  void Clear() {
    sender_.clear();
    token_.clear();
    menu_ = false;
  }

 private:
  std::string sender_;
  std::string token_;
  bool menu_ = false;
  Clock::time_point expires_{};
};

#endif
