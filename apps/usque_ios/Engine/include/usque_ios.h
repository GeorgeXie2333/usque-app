#ifndef USQUE_IOS_H
#define USQUE_IOS_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/// Engine -> device IP packet. Called on a Rust thread; copy before
/// returning, never block.
typedef void (*usque_packet_callback)(void *context,
                                      const uint8_t *packet, size_t len);
/// Status/error JSON, e.g. {"phase":"connected","ipv4":...,"ipv6":...}.
typedef void (*usque_status_callback)(void *context, const char *json);

/// Stored configuration is an opaque JSON envelope produced by the
/// register/import/bind functions below; the main app stores it verbatim
/// and hands it to the extension (startVPNTunnel options) and back to
/// these functions. A bare portable secret or upstream config.json is
/// also accepted wherever config_json is taken.

/// Starts the engine with config_json. Blocks until connected.
/// Returns 0 on success, negative error code otherwise.
int32_t usque_ios_start(const char *config_json,
                        usque_packet_callback packet_cb,
                        usque_status_callback status_cb,
                        void *context);

/// Device -> engine IP packet. Non-blocking; drops when the queue is full.
int32_t usque_ios_inject_packet(const uint8_t *packet, size_t len);

/// Blocks until the engine thread exits. Safe when not running.
void usque_ios_stop(void);

/// Connection/traffic snapshot JSON: running, phase, uptime_seconds,
/// tx/rx bytes+packets, dropped_packets, network_changes. No secrets.
/// Free with usque_ios_free_string.
char *usque_ios_snapshot_json(void);

/// Underlay network changed (NWPathMonitor): asks the transport to
/// recover in place. Returns 1 if a running engine was notified.
int32_t usque_ios_notify_network_changed(void);

/// The functions below return a heap string (free with
/// usque_ios_free_string) or NULL on failure (see usque_ios_last_error).
/// Registration/account/import functions block on network I/O: call from
/// a background queue in the main app, never from the extension.

/// Registers a free consumer WARP account; returns the config envelope
/// JSON to store.
char *usque_ios_register_consumer(const char *locale);

/// Registers a new consumer device bound to an existing WARP+ license;
/// returns the config envelope JSON.
char *usque_ios_register_consumer_with_license(const char *locale,
                                               const char *license);

/// Binds a WARP+ license to the stored consumer account; returns the
/// updated config envelope JSON.
char *usque_ios_bind_license(const char *config_json, const char *license);

/// Unbinds the WARP+ license; returns the updated config envelope JSON.
char *usque_ios_unbind_license(const char *config_json);

/// Cloudflare Access login URL for a Zero Trust team, or NULL if the
/// team name is invalid. No network I/O.
char *usque_ios_zero_trust_login_url(const char *team);

/// Exchanges a Zero Trust callback URI
/// (com.cloudflare.warp://<team>.cloudflareaccess.com/auth?token=...)
/// for a registration; returns the config envelope JSON including the
/// registered endpoint pair.
char *usque_ios_register_zero_trust(const char *locale, const char *team,
                                    const char *callback_uri);

/// Imports an upstream usque config.json text; returns the config
/// envelope JSON. requested_team may be NULL/empty (pass it to import a
/// plain file as Zero Trust). Consumer imports may block on a bounded
/// online credential check.
char *usque_ios_import_upstream_config(const char *file_text,
                                       const char *requested_team);

/// Exports the stored account as upstream config.json text. Contains the
/// account secret. No network I/O.
char *usque_ios_export_upstream_config(const char *config_json);

/// Offline account summary JSON (provider, organization, entitlement,
/// license_present, ipv4/ipv6, endpoint). No secret material.
char *usque_ios_inspect_config(const char *config_json);

/// Online account status JSON (account_type, entitlement, updated config
/// envelope when learned). Blocks on network I/O.
char *usque_ios_account_status(const char *config_json);

/// Last error message (no secret material) or NULL. Free with
/// usque_ios_free_string.
char *usque_ios_last_error(void);

void usque_ios_free_string(char *ptr);

#ifdef __cplusplus
}
#endif

#endif
