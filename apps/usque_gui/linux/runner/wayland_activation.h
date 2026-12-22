#ifndef USQUE_LINUX_WAYLAND_ACTIVATION_H_
#define USQUE_LINUX_WAYLAND_ACTIVATION_H_

#include <gtk/gtk.h>
#include <gdk/gdkwayland.h>
#include <wayland-client.h>
#include "xdg-activation-v1-client.h"

#include <cstring>
#include <string>

// Use GTK's existing display and event loop. An initial round trip here
// would stall startup, so fall back to GTK until the global is advertised.
class UsqueWaylandActivation {
 public:
  void Watch(GtkWindow* window) {
    GdkDisplay* display = gtk_widget_get_display(GTK_WIDGET(window));
    if (!GDK_IS_WAYLAND_DISPLAY(display)) return;
    registry_ = wl_display_get_registry(gdk_wayland_display_get_wl_display(display));
    if (!registry_) return;
    static const wl_registry_listener listener = {Global, Removed};
    wl_registry_add_listener(registry_, &listener, this);
    g_signal_connect(window, "destroy", G_CALLBACK(Destroy), this);
  }

  bool Activate(GtkWindow* window, const std::string& token) {
    if (!activation_) return false;
    GdkWindow* native = gtk_widget_get_window(GTK_WIDGET(window));
    if (!native || !GDK_IS_WAYLAND_WINDOW(native)) return false;
    wl_surface* surface = gdk_wayland_window_get_wl_surface(native);
    if (!surface) return false;
    xdg_activation_v1_activate(activation_, token.c_str(), surface);
    return true;
  }

 private:
  static void Global(void* data, wl_registry* registry, uint32_t name,
                     const char* interface, uint32_t version) {
    auto* self = static_cast<UsqueWaylandActivation*>(data);
    if (self->activation_ || version < 1 ||
        std::strcmp(interface, xdg_activation_v1_interface.name) != 0) return;
    self->activation_ = static_cast<xdg_activation_v1*>(
        wl_registry_bind(registry, name, &xdg_activation_v1_interface, 1));
    self->name_ = name;
  }

  static void Removed(void* data, wl_registry*, uint32_t name) {
    auto* self = static_cast<UsqueWaylandActivation*>(data);
    if (self->activation_ && self->name_ == name) {
      xdg_activation_v1_destroy(self->activation_);
      self->activation_ = nullptr;
    }
  }

  static void Destroy(GtkWidget*, gpointer data) {
    auto* self = static_cast<UsqueWaylandActivation*>(data);
    Removed(self, self->registry_, self->name_);
    wl_registry_destroy(self->registry_);
    self->registry_ = nullptr;
  }

  wl_registry* registry_ = nullptr;
  xdg_activation_v1* activation_ = nullptr;
  uint32_t name_ = 0;
};

#endif
