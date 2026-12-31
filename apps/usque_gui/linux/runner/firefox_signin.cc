#include "firefox_signin.h"

#include <cstring>

#ifndef USQUE_PREVIEW
#include <dlfcn.h>
#include <memory>
#include <string>

namespace {

struct WebKitApi {
  void* library = nullptr;
  void* (*context_new)() = nullptr;
  void* (*manager_new)() = nullptr;
  void* (*script_new)(const char*, int, int, const char* const*,
                      const char* const*) = nullptr;
  void (*script_unref)(void*) = nullptr;
  void (*add_script)(void*, void*) = nullptr;
  gboolean (*register_handler)(void*, const char*) = nullptr;
  GType (*view_type)() = nullptr;
  void* (*settings)(void*) = nullptr;
  void (*load)(void*, const char*) = nullptr;
  const char* (*uri)(void*) = nullptr;
  void* (*js_value)(void*) = nullptr;
  gboolean (*is_string)(void*) = nullptr;
  char* (*to_string)(void*) = nullptr;

  template <class T>
  bool Symbol(T& target, const char* name) {
    target = reinterpret_cast<T>(dlsym(library, name));
    return target != nullptr;
  }

  bool Load() {
    if (library) return true;
    for (const char* name :
         {"libwebkit2gtk-4.1.so.0", "libwebkit2gtk-4.0.so.37"}) {
      library = dlopen(name, RTLD_NOW | RTLD_LOCAL);
      if (!library) continue;
      if (Symbol(context_new, "webkit_web_context_new_ephemeral") &&
          Symbol(manager_new, "webkit_user_content_manager_new") &&
          Symbol(script_new, "webkit_user_script_new") &&
          Symbol(script_unref, "webkit_user_script_unref") &&
          Symbol(add_script, "webkit_user_content_manager_add_script") &&
          Symbol(register_handler,
                 "webkit_user_content_manager_register_script_message_handler") &&
          Symbol(view_type, "webkit_web_view_get_type") &&
          Symbol(settings, "webkit_web_view_get_settings") &&
          Symbol(load, "webkit_web_view_load_uri") &&
          Symbol(uri, "webkit_web_view_get_uri") &&
          Symbol(js_value, "webkit_javascript_result_get_js_value") &&
          Symbol(is_string, "jsc_value_is_string") &&
          Symbol(to_string, "jsc_value_to_string")) {
        return true;
      }
      dlclose(library);
      library = nullptr;
    }
    return false;
  }
};

WebKitApi api;

constexpr char kWebChannelScript[] = R"JS(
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
          window.webkit.messageHandlers.usqueFxa.postMessage(
            JSON.stringify({ email: email, session_token: token })
          );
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

struct Session {
  FlMethodChannel* channel = nullptr;
  GtkWidget* window = nullptr;
  GtkWidget* view = nullptr;
  GObject* context = nullptr;
  GObject* manager = nullptr;
  bool closing = false;
};

std::unique_ptr<Session> current;

void CloseInternal(bool notify) {
  if (!current || current->closing) return;
  auto session = std::move(current);
  session->closing = true;
  if (session->view) g_signal_handlers_disconnect_by_data(session->view, session.get());
  if (session->manager) g_signal_handlers_disconnect_by_data(session->manager, session.get());
  if (session->window) {
    g_signal_handlers_disconnect_by_data(session->window, session.get());
    gtk_widget_destroy(session->window);
  }
  if (session->manager) g_object_unref(session->manager);
  if (session->context) g_object_unref(session->context);
  if (notify && session->channel) {
    fl_method_channel_invoke_method(session->channel, "onFirefoxBrowserClosed",
                                    nullptr, nullptr, nullptr, nullptr);
  }
  if (session->channel) g_object_unref(session->channel);
}

gboolean OnDelete(GtkWidget*, GdkEvent*, gpointer) {
  CloseInternal(true);
  return TRUE;
}

void OnDestroy(GtkWidget*, gpointer) { CloseInternal(true); }

void OnMessage(void*, void* result, gpointer data) {
  auto* session = static_cast<Session*>(data);
  if (!current || current.get() != session || session->closing) return;
  const char* current_uri = api.uri(session->view);
  if (!current_uri ||
      strncmp(current_uri, "https://accounts.firefox.com/", 29) != 0) {
    return;
  }
  void* value = api.js_value(result);
  if (!value || !api.is_string(value)) return;
  gchar* text = api.to_string(value);
  if (!text) return;
  const size_t len = strlen(text);
  if (len > 0 && len <= 4096 && session->channel) {
    g_autoptr(FlValue) bytes =
        fl_value_new_uint8_list(reinterpret_cast<const uint8_t*>(text), len);
    fl_method_channel_invoke_method(session->channel, "onFirefoxBrowserSession",
                                    bytes, nullptr, nullptr, nullptr);
  }
  memset(text, 0, len);
  g_free(text);
}

void SetString(void* settings, const char* name, const char* value) {
  if (g_object_class_find_property(G_OBJECT_GET_CLASS(settings), name)) {
    g_object_set(settings, name, value, nullptr);
  }
}

void SetBool(void* settings, const char* name, gboolean value) {
  if (g_object_class_find_property(G_OBJECT_GET_CLASS(settings), name)) {
    g_object_set(settings, name, value, nullptr);
  }
}

}  // namespace
#endif  // !USQUE_PREVIEW

bool usque_firefox_signin_method(GtkWindow* parent,
                                 FlMethodChannel* channel,
                                 FlMethodCall* call) {
  const char* name = fl_method_call_get_name(call);
  if (strcmp(name, "closeFirefoxBrowserSignIn") == 0) {
    usque_firefox_signin_close();
    fl_method_call_respond_success(call, nullptr, nullptr);
    return true;
  }
  if (strcmp(name, "openFirefoxBrowserSignIn") != 0) return false;
#ifdef USQUE_PREVIEW
  (void)parent;
  (void)channel;
  fl_method_call_respond_error(call, "FIREFOX_BROWSER_UNAVAILABLE",
                               "In-app browser sign-in is unavailable in preview.",
                               nullptr, nullptr);
  return true;
#else
  CloseInternal(false);
  FlValue* args = fl_method_call_get_args(call);
  FlValue* url_val =
      args && fl_value_get_type(args) == FL_VALUE_TYPE_MAP
          ? fl_value_lookup_string(args, "url")
          : nullptr;
  FlValue* ua_val =
      args && fl_value_get_type(args) == FL_VALUE_TYPE_MAP
          ? fl_value_lookup_string(args, "user_agent")
          : nullptr;
  if (!url_val || fl_value_get_type(url_val) != FL_VALUE_TYPE_STRING ||
      !api.Load()) {
    fl_method_call_respond_error(call, "FIREFOX_BROWSER_UNAVAILABLE",
                                 "In-app browser sign-in is unavailable.",
                                 nullptr, nullptr);
    return true;
  }
  const char* url = fl_value_get_string(url_val);
  if (!url || strncmp(url, "https://accounts.firefox.com/", 29) != 0) {
    fl_method_call_respond_error(call, "FIREFOX_BROWSER_UNAVAILABLE",
                                 "Invalid Firefox sign-in URL.", nullptr,
                                 nullptr);
    return true;
  }
  const char* ua =
      ua_val && fl_value_get_type(ua_val) == FL_VALUE_TYPE_STRING
          ? fl_value_get_string(ua_val)
          : nullptr;

  current = std::make_unique<Session>();
  current->channel = FL_METHOD_CHANNEL(g_object_ref(channel));
  auto* session = current.get();
  session->context = G_OBJECT(api.context_new());
  session->manager = G_OBJECT(api.manager_new());
  if (!session->context || !session->manager ||
      !api.register_handler(session->manager, "usqueFxa")) {
    CloseInternal(false);
    fl_method_call_respond_error(call, "FIREFOX_BROWSER_UNAVAILABLE",
                                 "In-app browser sign-in is unavailable.",
                                 nullptr, nullptr);
    return true;
  }
  void* user_script =
      api.script_new(kWebChannelScript, 1, 0, nullptr, nullptr);
  if (!user_script) {
    CloseInternal(false);
    fl_method_call_respond_error(call, "FIREFOX_BROWSER_UNAVAILABLE",
                                 "In-app browser sign-in is unavailable.",
                                 nullptr, nullptr);
    return true;
  }
  api.add_script(session->manager, user_script);
  api.script_unref(user_script);
  session->view = GTK_WIDGET(g_object_new(api.view_type(), "web-context",
                                          session->context,
                                          "user-content-manager",
                                          session->manager, nullptr));
  if (!session->view) {
    CloseInternal(false);
    fl_method_call_respond_error(call, "FIREFOX_BROWSER_UNAVAILABLE",
                                 "In-app browser sign-in is unavailable.",
                                 nullptr, nullptr);
    return true;
  }
  void* settings = api.settings(session->view);
  SetBool(settings, "enable-developer-extras", FALSE);
  SetBool(settings, "allow-file-access-from-file-urls", FALSE);
  SetBool(settings, "allow-universal-access-from-file-urls", FALSE);
  if (ua && ua[0] != '\0') {
    SetString(settings, "user-agent", ua);
  }
  session->window = gtk_window_new(GTK_WINDOW_TOPLEVEL);
  gtk_window_set_title(GTK_WINDOW(session->window),
                       "Usque · Firefox IP Protection");
  gtk_window_set_default_size(GTK_WINDOW(session->window), 520, 720);
  gtk_window_set_transient_for(GTK_WINDOW(session->window), parent);
  gtk_window_set_modal(GTK_WINDOW(session->window), TRUE);
  gtk_window_set_destroy_with_parent(GTK_WINDOW(session->window), TRUE);
  gtk_container_add(GTK_CONTAINER(session->window), session->view);
  g_signal_connect(session->window, "delete-event", G_CALLBACK(OnDelete),
                   session);
  g_signal_connect(session->window, "destroy", G_CALLBACK(OnDestroy), session);
  g_signal_connect(session->manager, "script-message-received::usqueFxa",
                   G_CALLBACK(OnMessage), session);
  gtk_widget_show_all(session->window);
  api.load(session->view, url);
  g_autoptr(FlValue) ok = fl_value_new_bool(TRUE);
  fl_method_call_respond_success(call, ok, nullptr);
  return true;
#endif
}

void usque_firefox_signin_close() {
#ifndef USQUE_PREVIEW
  CloseInternal(false);
#endif
}
