import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';

import '../core/iso_countries.dart';

/// An account-scoped source for the existing WARP country picker. This surface
/// never accepts a selected endpoint, proxy credentials or a connection intent.
abstract interface class FirefoxRegionClient {
  /// Local only. The engine clears the value on expiry, logout or revocation.
  ValueListenable<FirefoxPool?> firefoxPool(String profileId);
  FirefoxEnrollment firefoxEnrollment(String profileId);
  Future<void> removeFirefoxPool(String profileId);
}

abstract interface class FirefoxEnrollment {
  /// Publish the pool only after authentication and eligibility checks succeed.
  Future<void> enroll({required int acceptedVersion});

  /// Invalidate any pending callback before returning.
  void cancel();
}

// v2 authorized one specific handshake, never automatic country selection.
const firefoxNoticeVersion = 3;

const kFirefoxBrowserLoginUrl =
    'https://accounts.firefox.com/?context=fx_desktop_v3&service=sync&action=email';

enum FirefoxRegionFailure implements Exception {
  account,
  quota,
  rateLimited,
  changed,
  timeout,
}

/// Sanitized state of an interactive FxA sign-in job. Never carries secrets.
@immutable
class FirefoxJobState {
  const FirefoxJobState({
    this.jobId,
    this.step,
    this.error,
    this.pool,
    this.browserLoginUrl,
    this.userAgent,
  });

  final String? jobId;
  final String? step;
  final String? error;
  final FirefoxPool? pool;
  final String? browserLoginUrl;
  final String? userAgent;

  bool get isTerminal =>
      step == 'done' || step == 'failed' || step == 'cancelled';
}

/// Extended interactive authentication interface implemented by production
/// Desktop and Android engine clients.
abstract interface class FirefoxRegionAuthClient
    implements FirefoxRegionClient {
  bool get supportsFirefoxBrowserSignIn;

  Future<void> refreshFirefoxPool(String profileId);

  Future<FirefoxJobState> startFirefoxPasswordLogin({
    required String profileId,
    required int acceptedVersion,
    required String email,
    required String password,
  });

  Future<FirefoxJobState> startFirefoxBrowserLogin({
    required String profileId,
    required int acceptedVersion,
    required String email,
    required String sessionToken,
  });

  Future<FirefoxJobState> submitFirefoxCode({
    required String jobId,
    required String code,
  });

  Future<FirefoxJobState> pollFirefoxJob(String jobId);

  Future<void> cancelFirefoxJob(String jobId);

  Future<bool> openFirefoxBrowserSignIn({
    required String url,
    required String userAgent,
  });

  Future<void> closeFirefoxBrowserSignIn();

  String get firefoxBrowserLoginUrl;
  String get firefoxUserAgent;
}

/// Receives native WebView WebChannel callbacks forwarded by PlatformShellBridge.
class FirefoxBrowserBridge {
  static void Function(String email, String sessionToken)? _onSession;
  static VoidCallback? _onClosed;

  static void attach({
    required void Function(String email, String sessionToken) onSession,
    required VoidCallback onClosed,
  }) {
    _onSession = onSession;
    _onClosed = onClosed;
  }

  static void detach() {
    _onSession = null;
    _onClosed = null;
  }

  static void dispatchSession(Uint8List rawBytes) {
    try {
      final decoded = jsonDecode(utf8.decode(rawBytes));
      if (decoded is! Map) return;
      final token = decoded['session_token'];
      final email = decoded['email'];
      if (token is String && token.isNotEmpty) {
        _onSession?.call(email is String ? email : '', token);
      }
    } on Object {
      // Malformed WebView payload is ignored.
    } finally {
      rawBytes.fillRange(0, rawBytes.length, 0);
    }
  }

  static void dispatchClosed() {
    _onClosed?.call();
  }
}

/// Shared engine-backed implementation for Desktop IPC and Android JNI clients.
class FirefoxRegionController {
  FirefoxRegionController({
    required this.sendCommand,
    required this.openBrowser,
    required this.closeBrowser,
  });

  final Future<Map<String, Object?>> Function(
    Map<String, Object?> command,
    Uint8List sensitiveInput,
  )
  sendCommand;
  final Future<bool> Function(String url, String userAgent) openBrowser;
  final Future<void> Function() closeBrowser;

  final _pools = <String, ValueNotifier<FirefoxPool?>>{};
  String _browserLoginUrl = kFirefoxBrowserLoginUrl;
  String _userAgent = _defaultFirefoxUserAgent();

  static String _defaultFirefoxUserAgent() {
    if (Platform.isAndroid || Platform.isWindows) {
      return 'Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:158.0) Gecko/20100101 Firefox/158.0';
    }
    if (Platform.isMacOS) {
      return 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:158.0) Gecko/20100101 Firefox/158.0';
    }
    return 'Mozilla/5.0 (X11; Linux x86_64; rv:158.0) Gecko/20100101 Firefox/158.0';
  }

  bool get supportsBrowserSignIn =>
      Platform.isWindows || Platform.isLinux || Platform.isAndroid;

  String get browserLoginUrl => _browserLoginUrl;
  String get userAgent => _userAgent;

  ValueNotifier<FirefoxPool?> poolFor(String profileId) =>
      _pools.putIfAbsent(profileId, () => ValueNotifier<FirefoxPool?>(null));

  FirefoxEnrollment enrollmentFor(String profileId) =>
      _ControllerFirefoxEnrollment(this, profileId);

  void clearAll() {
    for (final notifier in _pools.values) {
      notifier.value = null;
    }
  }

  Future<void> refreshPool(String profileId) async {
    if (profileId.isEmpty) return;
    try {
      final state = await _invoke({
        'action': 'status',
        'profile_id': profileId,
      });
      final pool = state.pool;
      poolFor(profileId).value = pool != null && pool.availableFor(profileId)
          ? pool
          : null;
    } on Object {
      // Transient status check failure leaves the current UI state intact.
    }
  }

  Future<void> removePool(String profileId) async {
    await _invoke({'action': 'remove', 'profile_id': profileId});
    poolFor(profileId).value = null;
  }

  Future<FirefoxJobState> startPasswordLogin({
    required String profileId,
    required int acceptedVersion,
    required String email,
    required String password,
  }) => _invoke(
    {
      'action': 'login_password',
      'profile_id': profileId,
      'accepted_version': acceptedVersion,
    },
    secretPayload: {'email': email, 'password': password},
  );

  Future<FirefoxJobState> startBrowserLogin({
    required String profileId,
    required int acceptedVersion,
    required String email,
    required String sessionToken,
  }) => _invoke(
    {
      'action': 'login_browser',
      'profile_id': profileId,
      'accepted_version': acceptedVersion,
    },
    secretPayload: {'email': email, 'session_token': sessionToken},
  );

  Future<FirefoxJobState> submitCode({
    required String jobId,
    required String code,
  }) => _invoke(
    {'action': 'submit_code', 'job_id': jobId},
    secretPayload: {'code': code},
  );

  Future<FirefoxJobState> pollJob(String jobId, {String? profileId}) async {
    final state = await _invoke({'action': 'poll', 'job_id': jobId});
    if (state.step == 'done' && state.pool != null) {
      final pool = state.pool!;
      final targetProfile = profileId ?? pool.profileId;
      if (pool.availableFor(targetProfile)) {
        poolFor(targetProfile).value = pool;
      }
    }
    return state;
  }

  Future<void> cancelJob(String jobId) async {
    try {
      await _invoke({'action': 'cancel', 'job_id': jobId});
    } on Object {
      // Best-effort cancellation.
    }
  }

  Future<FirefoxJobState> _invoke(
    Map<String, Object?> command, {
    Map<String, Object?>? secretPayload,
  }) async {
    final bytes = secretPayload == null
        ? Uint8List(0)
        : Uint8List.fromList(utf8.encode(jsonEncode(secretPayload)));
    try {
      final raw = await sendCommand(command, bytes);
      return _parseState(raw);
    } finally {
      bytes.fillRange(0, bytes.length, 0);
    }
  }

  FirefoxJobState _parseState(Map<String, Object?> raw) {
    final loginUrl = raw['browser_login_url'];
    if (loginUrl is String &&
        loginUrl.startsWith('https://accounts.firefox.com/')) {
      _browserLoginUrl = loginUrl;
    }
    final ua = raw['user_agent'];
    if (ua is String && ua.isNotEmpty && ua.length <= 512) {
      _userAgent = ua;
    }
    FirefoxPool? pool;
    final rawPool = raw['pool'];
    if (rawPool is Map) {
      final profileId = rawPool['profile_id'];
      final version = rawPool['version'];
      final masked = rawPool['masked_account'];
      final remaining = rawPool['remaining_bytes'];
      final rawCountries = rawPool['countries'];
      if (profileId is String &&
          version is int &&
          masked is String &&
          rawCountries is Map) {
        final countries = <String, int>{};
        for (final entry in rawCountries.entries) {
          if (entry.key is String && entry.value is num) {
            countries[entry.key as String] = (entry.value as num).toInt();
          }
        }
        pool = FirefoxPool(
          profileId: profileId,
          version: version,
          maskedAccount: masked,
          remainingBytes: remaining is num ? remaining.toInt() : null,
          countries: countries,
        );
      }
    }
    return FirefoxJobState(
      jobId: raw['job_id'] as String?,
      step: raw['step'] as String?,
      error: raw['error'] as String?,
      pool: pool,
      browserLoginUrl: loginUrl is String ? loginUrl : null,
      userAgent: ua is String ? ua : null,
    );
  }
}

class _ControllerFirefoxEnrollment implements FirefoxEnrollment {
  _ControllerFirefoxEnrollment(this._controller, this._profileId);
  final FirefoxRegionController _controller;
  final String _profileId;
  bool _cancelled = false;

  @override
  Future<void> enroll({required int acceptedVersion}) async {
    if (_cancelled) return;
    await _controller.refreshPool(_profileId);
    if (_cancelled) return;
    final pool = _controller.poolFor(_profileId).value;
    if (pool == null || !pool.availableFor(_profileId)) {
      throw FirefoxRegionFailure.account;
    }
  }

  @override
  void cancel() {
    _cancelled = true;
  }
}

/// Snapshot from the engine. No server identifiers, bearer tokens or WARP IPs.
@immutable
class FirefoxPool {
  static final _codes = kIsoCountries.map((country) => country.code).toSet();

  FirefoxPool({
    required this.profileId,
    required this.version,
    required this.maskedAccount,
    required this.remainingBytes,
    required Map<String, int> countries,
  }) : countries = Map.unmodifiable(countries);

  final String profileId;
  final int version;
  final String maskedAccount;
  final int? remainingBytes;
  final Map<String, int> countries;

  bool availableFor(String profile) =>
      version == firefoxNoticeVersion &&
      profileId == profile &&
      maskedAccount.trim().isNotEmpty &&
      maskedAccount.length <= 128 &&
      !maskedAccount.contains(RegExp(r'[\x00-\x1f\x7f]')) &&
      (remainingBytes ?? 1) > 0 &&
      countries.isNotEmpty &&
      countries.keys.every(_codes.contains) &&
      countries.values.every((count) => count > 0 && count <= 512) &&
      countries.values.fold(0, (sum, n) => sum + n) <= 512;
}
