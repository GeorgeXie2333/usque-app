import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../core/app_strings.dart';
import '../core/connection_presentation.dart';
import '../models/app_models.dart';
import '../state/app_controller.dart';
import '../state/connection_notice_tracker.dart';
import '../widgets/common.dart';
import 'engine_client.dart';
import 'firefox_region_client.dart';

class PlatformShellBridge {
  PlatformShellBridge(this._controller) {
    _channel.setMethodCallHandler(_handleMethod);
    if (defaultTargetPlatform == TargetPlatform.windows ||
        defaultTargetPlatform == TargetPlatform.macOS) {
      unawaited(_readWindowVisibility());
    }
    if (Platform.isWindows || Platform.isLinux || Platform.isMacOS) {
      _notices = ConnectionNoticeTracker(onNotice: _showNotice);
      _controller.addListener(_publishTrayState);
      _publishTrayState();
    } else if (Platform.isAndroid) {
      _controller.addListener(_publishAndroidLocale);
      _publishAndroidLocale();
    }
  }

  static const MethodChannel _channel = MethodChannel(
    'io.github.georgexie2333.usque/engine',
  );

  final AppController _controller;
  ConnectionNoticeTracker? _notices;
  String? _lastTrayFingerprint;
  String? _lastAndroidLocale;
  int _visibilityRevision = 0;
  bool _disposed = false;

  Future<void> _readWindowVisibility() async {
    final revision = _visibilityRevision;
    try {
      final visible = await _channel.invokeMethod<bool>('getWindowVisibility');
      if (!_disposed && revision == _visibilityRevision) {
        _controller.setUiVisible(visible ?? true);
      }
    } on Object {
      // Older native runners and fake hosts have no visibility method.
      if (!_disposed && revision == _visibilityRevision) {
        _controller.setUiVisible(true);
      }
    }
  }

  Future<Object?> _handleMethod(MethodCall call) async {
    if (call.method == 'openSettings') {
      _controller.requestSettingsNavigation();
      return null;
    }
    if (call.method == 'windowVisibilityChanged') {
      if (call.arguments is bool) {
        _visibilityRevision++;
        _controller.setUiVisible(call.arguments == true);
      }
      return null;
    }
    if (call.method == 'trayAvailabilityChanged') {
      final arguments = call.arguments;
      if (arguments is Map) {
        final closeToTray = arguments['close_to_tray'];
        _controller.noteTrayAvailability(
          arguments['available'] == true,
          closeToTray: closeToTray is bool ? closeToTray : null,
        );
      } else {
        _controller.noteTrayAvailability(arguments == true);
      }
      return null;
    }
    if (call.method == 'zeroTrustCallbackArrived') {
      _controller.noteZeroTrustCallbackArrived();
      return null;
    }
    if (call.method == 'onFirefoxBrowserSession') {
      final arguments = call.arguments;
      if (arguments is Uint8List) {
        FirefoxBrowserBridge.dispatchSession(arguments);
      }
      return null;
    }
    if (call.method == 'onFirefoxBrowserClosed') {
      FirefoxBrowserBridge.dispatchClosed();
      return null;
    }
    if (call.method == 'updateInstallFinished') {
      final arguments = call.arguments;
      if (arguments is Map) {
        _controller.noteUpdateInstallFinished(
          success: arguments['success'] == true,
          message: arguments['message'] as String?,
        );
      }
      return null;
    }
    if (call.method != 'trayCommand') return null;
    switch (call.arguments) {
      case 'toggle':
        if (_controller.initialized &&
            _controller.nativeNetworkActionsAllowed) {
          if (_controller.connectionActionDisconnects) {
            await _controller.disconnect();
          } else {
            await _controller.connectOrDisconnect();
          }
        }
      case 'disconnectAndExit':
        try {
          if (_controller.supportsTunnelHosting &&
              _controller.activeTunnelHosts > 0) {
            await _controller.tunnelHostCommand({'action': 'stop_all'});
          }
          await _controller.disconnectForExit();
        } on EngineException catch (e) {
          if (e.code != 'MACOS_AGENT_RECOVERY_UNCONFIRMED') rethrow;
          return <String, Object>{
            'cleanup_complete': false,
            'service_recovery_message': _controller.strings.get(
              'macos_agent_quit_failed',
            ),
          };
        }
        return const <String, Object>{'cleanup_complete': true};
      case 'stopTunnelHosts':
        await _controller.tunnelHostCommand({'action': 'stop_all'});
      case 'toggleTunnel':
        if (_controller.nativeNetworkActionsAllowed) {
          await toggleTunnelShortcut(_controller);
        }
      case 'toggleSystemProxy':
        if (_controller.nativeNetworkActionsAllowed) {
          await toggleSystemProxyShortcut(_controller);
        }
      default:
        throw PlatformException(
          code: 'INVALID_TRAY_COMMAND',
          message: 'The desktop tray command is not supported.',
        );
    }
    return null;
  }

  void _publishTrayState() {
    final snapshot = _controller.snapshot;
    final strings = _controller.strings;
    final profile = _controller.activeProfile;
    if (!_controller.verifyingMacosCleanup) {
      _notices?.update(
        snapshot,
        killSwitchArmed: profile.frontends.tunnel && profile.killSwitch,
        unexpectedDisconnect: _controller.unexpectedDisconnect,
      );
    }
    final connected = _controller.connectionActionDisconnects;
    final status = strings.get(
      ConnectionPresentation.of(snapshot.phase).labelKey,
    );
    final showOutputs =
        _controller.initialized && _controller.networkSettings.supported;
    final state = <String, Object>{
      'catalog_id': strings.catalogId,
      'phase': snapshot.phase.name,
      'status': _controller.activeTunnelHosts == 0
          ? status
          : '$status · Cloudflare Tunnel × ${_controller.activeTunnelHosts}',
      'stop_tunnel_hosts': _controller.activeTunnelHosts == 0
          ? ''
          : '${strings.get('tunnelStopAll')} (${_controller.activeTunnelHosts})',
      'connected': connected,
      'connection_enabled':
          _controller.initialized &&
          _controller.nativeNetworkActionsAllowed &&
          _controller.connectionActionEnabled,
      'badge': trayBadge(snapshot.phase),
      'open': strings.get('tray_open'),
      'settings': strings.get('settings'),
      'quit_failed': strings.get('macos_quit_failed'),
      'connect': strings.get('tray_connect_profile'),
      'disconnect': strings.get('tray_disconnect_profile'),
      'disconnect_exit': strings.get('tray_disconnect_exit'),
      'tunnel_label': showOutputs
          ? strings.tunnelOutputLabel(defaultTargetPlatform)
          : '',
      'system_proxy_label': showOutputs ? strings.get('home_system_proxy') : '',
      'tunnel': profile.frontends.tunnel,
      'system_proxy': profile.proxy.systemProxy,
      'outputs_enabled':
          _controller.nativeNetworkActionsAllowed &&
          !_controller.networkShortcutsLocked,
      'system_proxy_available':
          profile.frontends.http && _controller.systemProxyOutputSupported,
      'tunnel_available': _controller.tunnelOutputSupported,
    };
    final fingerprint = state.entries
        .map((entry) => '${entry.key}=${entry.value}')
        .join('\u0000');
    if (_lastTrayFingerprint == fingerprint) return;
    _lastTrayFingerprint = fingerprint;
    unawaited(
      _channel
          .invokeMethod<void>('updateTrayState', state)
          .catchError((Object _) {}),
    );
  }

  void _showNotice(ConnectionNotice notice) {
    final strings = _controller.strings;
    final (title, body, level) = connectionNoticeText(strings, notice);
    unawaited(
      _channel
          .invokeMethod<bool>('showTrayNotification', <String, Object>{
            'title': title,
            'body': body,
            'level': level,
          })
          .catchError((Object _) => false),
    );
  }

  void _publishAndroidLocale() {
    if (!_controller.initialized) return;
    final catalogId = _controller.localePreference == LocalePreference.system
        ? 'system'
        : _controller.strings.catalogId;
    if (_lastAndroidLocale == catalogId) return;
    _lastAndroidLocale = catalogId;
    unawaited(
      _channel
          .invokeMethod<void>('updatePlatformLocale', <String, Object>{
            'catalog_id': catalogId,
          })
          .catchError((Object _) {}),
    );
  }

  void dispose() {
    _disposed = true;
    if (Platform.isWindows || Platform.isLinux || Platform.isMacOS) {
      _controller.removeListener(_publishTrayState);
    }
    if (Platform.isAndroid) _controller.removeListener(_publishAndroidLocale);
    _notices?.dispose();
    _channel.setMethodCallHandler(null);
  }
}

/// Tray status dot for [phase]; `idle` keeps the plain application icon.
@visibleForTesting
String trayBadge(ConnectionPhase phase) {
  final presentation = ConnectionPresentation.of(phase);
  if (presentation.mode == RingMode.idle) return 'idle';
  return switch (presentation.tone) {
    StatusTone.success => 'connected',
    StatusTone.warning => 'warning',
    StatusTone.danger => 'error',
    StatusTone.brand || StatusTone.neutral => 'busy',
  };
}

/// Title, body, and Windows notification level for [notice].
///
/// The text is fixed copy: engine error details can carry addresses and stay
/// inside the app instead of the system notification history.
@visibleForTesting
(String, String, String) connectionNoticeText(
  AppStrings strings,
  ConnectionNotice notice,
) {
  String withKillSwitch(String body) => notice.killSwitchBlocking
      ? '$body\n${strings.get('notice_kill_switch_blocking')}'
      : body;
  return switch (notice.kind) {
    ConnectionNoticeKind.interrupted => (
      strings.get('reconnecting'),
      withKillSwitch(strings.get('notice_connection_interrupted')),
      'warning',
    ),
    ConnectionNoticeKind.failed => (
      strings.get('error'),
      withKillSwitch(strings.get('notice_connection_failed')),
      'error',
    ),
    ConnectionNoticeKind.restored => (
      strings.get('connected'),
      strings.get('notice_connection_restored'),
      'info',
    ),
  };
}

/// Flips the saved TUN output through the same apply lifecycle as Home.
Future<bool> toggleTunnelShortcut(AppController app) async {
  final profile = app.activeProfile;
  if (app.networkShortcutsLocked ||
      !profile.frontends.tunnel && !app.tunnelOutputSupported) {
    return false;
  }
  return app.saveNetwork(
    profile.copyWith(
      frontends: profile.frontends.copyWith(tunnel: !profile.frontends.tunnel),
    ),
    changedFields: const ['frontends.tunnel'],
  );
}

/// Flips the saved system proxy; enabling it requires the HTTP local proxy.
Future<bool> toggleSystemProxyShortcut(AppController app) async {
  final profile = app.activeProfile;
  if (app.networkShortcutsLocked ||
      !profile.proxy.systemProxy && !app.systemProxyOutputSupported) {
    return false;
  }
  final enabled = !profile.proxy.systemProxy;
  if (enabled && !profile.frontends.http) return false;
  return app.saveNetwork(
    profile.copyWith(proxy: profile.proxy.copyWith(systemProxy: enabled)),
    changedFields: const ['proxy.system_proxy'],
  );
}
