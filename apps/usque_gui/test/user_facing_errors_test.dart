import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/core/app_strings.dart';
import 'package:usque/core/chain_strings.dart';
import 'package:usque/core/user_facing_errors.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/proxy_screen.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/widgets/direct_dns_editor.dart';

import 'app_test.dart' show FakeEngineClient;

const _privateError =
    'decode failed: C:/Users/private/token 192.0.2.1 secret=123';

class _FailingConnection extends FakeEngineClient {
  _FailingConnection([
    this.error = const EngineException(
      'ENGINE_IPC_INVALID_RESPONSE',
      _privateError,
    ),
  ]);

  final Object error;

  @override
  Future<EngineSnapshot> retry() async => throw error;
}

class _LockedAccountEngine extends FakeEngineClient {
  @override
  Future<ProfileCatalog> importLegacyProfiles(
    List<UsqueProfile> profiles,
    String activeProfileId,
  ) async {
    final catalog = await super.importLegacyProfiles(profiles, activeProfileId);
    if (calls.contains('connect')) return catalog;
    return ProfileCatalog(
      profiles: catalog.profiles,
      activeProfileId: catalog.activeProfileId,
      identityStates: {catalog.activeProfileId: ProfileIdentityState.locked},
    );
  }
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('chain errors keep the failed hop after cleanup and dismissal', () {
    for (final locale in [
      LocalePreference.english,
      LocalePreference.simplifiedChinese,
    ]) {
      final app = AppController(FakeEngineClient())..localePreference = locale;
      addTearDown(app.dispose);
      EngineSnapshot failed(String? source, String reason, String? code) =>
          EngineSnapshot.fromMap({
            'phase': 'error',
            'error_code': ?code,
            'warning': code == null ? null : _privateError,
            'vpn_gate': {
              'stage': 'error',
              'warp_stage': 'disconnected',
              'failure': reason,
              'failure_source': ?source,
            },
          });
      const auth = 'AUTHENTICATION_FAILED';
      final node = failed('proxy_node', 'authentication', auth);
      app.snapshot = node;
      expect(app.lastError, app.strings.chain('node_auth_error'));
      expect(app.lastError, isNot(contains(_privateError)));
      app.clearError();
      app.snapshot = node;
      expect(app.lastError, isNull);
      app.snapshot = failed('warp', 'transport', auth);
      expect(
        app.lastError,
        app.strings.get('diag_fix_refresh_or_replace_identity'),
      );
      app.snapshot = failed(null, 'authentication', auth);
      expect(app.lastError, app.strings.chain('unknown_chain_error'));
      app.snapshot = failed(
        'proxy_node',
        'certificate',
        'ENDPOINT_PIN_MISMATCH',
      );
      expect(app.lastError, app.strings.chain('node_certificate_error'));
      app.snapshot = failed('proxy_node', 'protocol', 'CONFIGURATION_INVALID');
      expect(app.lastError, app.strings.chain('node_protocol_error'));
      app.snapshot = failed('proxy_node', 'transport', null);
      expect(app.lastError, app.strings.chain('node_error'));
      app.snapshot = const EngineSnapshot(
        phase: ConnectionPhase.reconnecting,
        chainExit: ChainExitStatus(
          stage: 'connecting_server',
          warpStage: 'connected',
        ),
      );
      expect(app.lastError, isNull);
      for (final code in [
        'PROTON_AUTHENTICATION_FAILED',
        'DISCONNECT_CLEANUP_FAILED',
      ]) {
        app.snapshot = failed('proxy_node', 'authentication', code);
        expect(app.lastError, userFacingFailure(app.strings, code: code));
      }
      app.snapshot = EngineSnapshot.fromMap({
        'phase': 'error',
        'error_code': 'LINUX_PLATFORM_FAILED',
        'warning': _privateError,
        'chain_exit': {
          'stage': 'error',
          'failure': 'authentication',
          'failure_source': 'proxy_node',
        },
        'failure': {
          'code': 'LINUX_PLATFORM_FAILED',
          'stage': 'tunnel_startup',
          'sanitized_detail': 'LINUX_SERVICE_SOCKET_MISSING',
        },
      });
      expect(
        app.lastError,
        contains(app.strings.get('linux_service_socket_missing')),
      );
      expect(app.lastError, isNot(contains(_privateError)));
      app.snapshot = const EngineSnapshot();
      expect(app.lastError, isNull);
    }
  });

  test(
    'unusable H3 datagrams suggest HTTP/2 without exposing backend text',
    () {
      for (final locale in [
        LocalePreference.english,
        LocalePreference.simplifiedChinese,
      ]) {
        final strings = AppStrings(locale);
        final message = userFacingFailure(
          strings,
          code: 'H3_DATAGRAM_UNAVAILABLE',
          details: _privateError,
        );
        expect(message, contains(strings.get('diag_fix_try_http2')));
        expect(message, isNot(contains(_privateError)));
      }
    },
  );

  test(
    'startup skips the locked account and a manual connection refreshes its status',
    () async {
      SharedPreferences.setMockInitialValues({'onboarding_complete': true});
      final engine = _LockedAccountEngine()
        ..legacyProfilesImported = true
        ..storedProfiles = [
          UsqueProfile.defaultProfile().copyWith(autoConnect: true),
        ];
      final controller = AppController(engine);
      addTearDown(controller.dispose);
      await controller.initialize();
      expect(
        controller.identityState(controller.activeProfileId),
        ProfileIdentityState.locked,
      );
      expect(engine.calls, isNot(contains('connect')));
      await controller.connectOrDisconnect();
      await Future<void>.delayed(Duration.zero);
      expect(engine.calls.where((action) => action == 'connect'), hasLength(1));
      expect(
        controller.identityState(controller.activeProfileId),
        ProfileIdentityState.ready,
      );
    },
  );

  test(
    'a locked account permits manual connection and explains authorization',
    () {
      expect(ProfileIdentityState.locked.canConnect, isTrue);
      expect(ProfileIdentityState.missing.canConnect, isFalse);
      expect(ProfileIdentityState.invalid.canConnect, isFalse);
      final strings = AppStrings(LocalePreference.simplifiedChinese);
      final message = userFacingError(
        strings,
        const EngineException('MACOS_KEYCHAIN_ACCESS_REQUIRED', _privateError),
      );
      expect(message, contains('钥匙串'));
      expect(message, isNot(contains(_privateError)));
    },
  );

  test(
    'missing macOS system proxy service points to the localized Settings section',
    () {
      for (final locale in [
        LocalePreference.english,
        LocalePreference.simplifiedChinese,
        LocalePreference.traditionalChineseHongKong,
        LocalePreference.traditionalChineseTaiwan,
      ]) {
        final strings = AppStrings(locale);
        final message = userFacingError(
          strings,
          const EngineException('MACOS_PROXY_AGENT_REQUIRED', _privateError),
        );
        expect(message, strings.get('macos_proxy_agent_required'));
        expect(message, contains(strings.get('macos_service_title')));
        expect(message, isNot(contains(_privateError)));
      }
    },
  );

  test(
    'macOS protected bootstrap refusal explains the retry without secrets',
    () {
      for (final locale in [
        LocalePreference.english,
        LocalePreference.simplifiedChinese,
        LocalePreference.traditionalChineseHongKong,
        LocalePreference.traditionalChineseTaiwan,
      ]) {
        final strings = AppStrings(locale);
        final expected = strings.get('macos_warp_connection_required');
        expect(expected, contains('WARP'));
        expect(expected, isNot(strings.get('operation_failed')));
        for (final error in [
          const EngineException(
            'MACOS_WARP_CONNECTION_REQUIRED',
            _privateError,
          ),
          PlatformException(
            code: 'MACOS_WARP_CONNECTION_REQUIRED',
            message: _privateError,
          ),
        ]) {
          expect(userFacingError(strings, error), expected);
          expect(
            userFacingError(strings, error),
            isNot(contains(_privateError)),
          );
        }
      }
    },
  );

  test(
    'update errors are localized on both native bridges without private text',
    () {
      const codes = {
        'UPDATE_CHECK_FAILED': 'update_check_failed',
        'UPDATE_CHECK_NETWORK': 'update_check_network',
        'UPDATE_CHECK_RATE_LIMITED': 'update_check_rate_limited',
        'UPDATE_CHECK_UNAVAILABLE': 'update_check_unavailable',
        'UPDATE_CHECK_RESPONSE_TOO_LARGE': 'update_check_response_too_large',
        'UPDATE_CHECK_INVALID_RESPONSE': 'update_check_invalid_response',
      };
      for (final locale in LocalePreference.values.where(
        (l) => l != LocalePreference.system,
      )) {
        final strings = AppStrings(locale);
        final messages = <String>{};
        for (final entry in codes.entries) {
          final expected = strings.get(entry.value);
          expect(expected, isNot(entry.value));
          expect(expected, isNot(strings.get('operation_failed')));
          messages.add(expected);
          for (final error in [
            EngineException(entry.key, _privateError),
            PlatformException(code: entry.key, message: _privateError),
          ]) {
            expect(userFacingError(strings, error), expected);
            expect(
              userFacingError(strings, error),
              isNot(contains(_privateError)),
            );
          }
          if (locale != LocalePreference.english) {
            expect(
              expected,
              isNot(AppStrings(LocalePreference.english).get(entry.value)),
            );
          }
        }
        expect(messages, hasLength(codes.length));
      }
    },
  );

  test('credential persistence and application failures remain distinct', () {
    for (final locale in [
      LocalePreference.english,
      LocalePreference.simplifiedChinese,
    ]) {
      final strings = AppStrings(locale);
      expect(
        userFacingFailure(strings, code: 'PROXY_AUTH_APPLY_FAILED'),
        strings.get('settings_failed'),
      );
      expect(
        userFacingFailure(strings, code: 'PROXY_AUTH_SAVE_FAILED'),
        strings.get('settings_save_failed'),
      );
      expect(
        userFacingFailure(strings, code: 'PROXY_AUTH_UNSUPPORTED'),
        strings.get('settings_unsupported'),
      );
    }
  });

  test('replies and asynchronous failures never expose backend text', () async {
    for (final locale in [
      LocalePreference.english,
      LocalePreference.simplifiedChinese,
    ]) {
      final app = AppController(_FailingConnection())
        ..localePreference = locale;
      addTearDown(app.dispose);
      await app.retry();
      expect(app.lastError, app.strings.get('engine_unavailable'));
      app.snapshot = const EngineSnapshot(
        phase: ConnectionPhase.error,
        errorCode: 'FUTURE_PRIVATE_ERROR',
        warning: _privateError,
      );
      expect(app.lastError, app.strings.get('operation_failed'));
      expect(app.lastError, isNot(contains('192.0.2.1')));
      expect(app.lastError, isNot(contains('secret')));
      expect(app.lastError, isNot(contains('FUTURE_PRIVATE_ERROR')));
    }
  });

  test(
    'unknown failures and timeouts have translated, actionable messages',
    () {
      for (final locale in LocalePreference.values.where(
        (l) => l != LocalePreference.system,
      )) {
        final strings = AppStrings(locale);
        final unknown = userFacingError(strings, StateError(_privateError));
        expect(unknown, strings.get('operation_failed'));
        expect(unknown, isNot('operation_failed'));
        expect(unknown, isNot(contains(_privateError)));
        expect(
          userFacingError(strings, TimeoutException(_privateError)),
          strings.get('operation_timeout'),
        );
        if (locale != LocalePreference.english) {
          expect(
            unknown,
            isNot(AppStrings(LocalePreference.english).get('operation_failed')),
          );
        }
      }
    },
  );

  test('a transitional failure keeps timeout and recovery context', () async {
    for (final error in [
      TimeoutException(_privateError),
      const EngineException(
        'WINDOWS_RECOVERY_EXHAUSTED',
        'Wintun: $_privateError',
      ),
    ]) {
      final app = AppController(_FailingConnection(error))
        ..localePreference = LocalePreference.simplifiedChinese
        ..snapshot = const EngineSnapshot(phase: ConnectionPhase.preparing);
      addTearDown(app.dispose);
      await app.retry();
      expect(app.snapshot.phase, ConnectionPhase.error);
      expect(app.lastError, userFacingError(app.strings, error));
      expect(app.lastError, isNot(contains(_privateError)));
    }
  });

  test('credential errors identify the field and retain UTF-8 byte limits', () {
    expect(proxyAuthError('', ''), isNull);
    expect(proxyAuthError('', 'password'), (key: 'required', username: true));
    expect(proxyAuthError('user', ''), (key: 'required', username: false));
    expect(proxyAuthError('user:name', 'password')?.key, 'username_colon');
    expect(proxyAuthError('user\u0000name', 'password')?.key, 'username_null');
    expect(proxyAuthError('名' * 85, '密' * 85), isNull);
    expect(proxyAuthError('名' * 86, 'password'), (
      key: 'input_too_long_bytes',
      username: true,
    ));
    expect(proxyAuthError('user', '密' * 86), (
      key: 'input_too_long_bytes',
      username: false,
    ));
  });

  test(
    'DNS errors distinguish syntax, duplicate, count and prohibited addresses',
    () {
      expect(directDnsBootstrapError(''), 'required');
      expect(directDnsBootstrapError('dns.example'), 'invalid_address');
      expect(
        directDnsBootstrapError('::1 0:0:0:0:0:0:0:1'),
        'dns_duplicate_address',
      );
      for (final address in [
        '0.0.0.0',
        '224.0.0.1',
        '255.255.255.255',
        '::',
        'ff02::1',
        'fe80::1',
      ]) {
        expect(directDnsBootstrapError(address), 'dns_address_not_allowed');
      }
      expect(
        directDnsBootstrapError(
          List.generate(9, (i) => '192.0.2.${i + 1}').join('\n'),
        ),
        'nq_dns_invalid_bootstrap',
      );
      expect(directDnsBootstrapError('192.0.2.1\n2001:db8::1'), isNull);
    },
  );
  test(
    'Proton connection failures retain their provider and accept numeric context only',
    () {
      for (final locale in [
        LocalePreference.english,
        LocalePreference.simplifiedChinese,
      ]) {
        final strings = AppStrings(locale);
        for (final suffix in [
          'AUTHENTICATION_FAILED',
          'CERTIFICATE_FAILED',
          'SERVER_RESTRICTED',
          'SESSION_LIMIT',
          'KEY_REUSED',
          'POLICY_RESTRICTED',
          'SERVER_FAILED',
          'RATE_LIMITED',
          'API_FAILED',
          'PROTOCOL_FAILED',
          'TRANSPORT_FAILED',
          'RECONNECT_REQUIRED',
        ]) {
          final message = userFacingFailure(
            strings,
            code: 'PROTON_$suffix',
            details: _privateError,
          );
          expect(message, contains('Proton'));
          expect(message, isNot(contains(_privateError)));
          expect(message, isNot(contains('设置 WARP 账号')));
          expect(message, isNot(contains('Set up WARP')));
        }
        expect(
          userFacingFailure(
            strings,
            code: 'PROTON_AUTHENTICATION_FAILED',
            sanitizedDetail: 'proton api 401 http 401',
          ),
          contains('Proton API 401 · HTTP 401'),
        );
        expect(
          userFacingFailure(
            strings,
            code: 'PROTON_CERTIFICATE_FAILED',
            sanitizedDetail: 'proton agent 86102',
          ),
          contains('Proton agent 86102'),
        );
        for (final value in [
          _privateError,
          'proton agent uid',
          'proton api 401 http 401 token',
        ]) {
          expect(
            userFacingFailure(
              strings,
              code: 'PROTON_API_FAILED',
              sanitizedDetail: value,
            ),
            isNot(contains(value)),
          );
        }
        expect(
          userFacingFailure(strings, code: 'AUTHENTICATION_FAILED'),
          strings.get('diag_fix_refresh_or_replace_identity'),
        );
      }
    },
  );
}
