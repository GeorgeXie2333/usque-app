import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:usque/core/l10n/exit_region.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/chain_proxy_screen.dart';
import 'package:usque/screens/exit_region_screen.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/services/firefox_region_client.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/state/exit_region_sources.dart';
import 'package:usque/widgets/common.dart';
import 'package:usque/widgets/exit_picker.dart';

import 'ui_workflow_test.dart' show WorkflowEngine, pumpWorkflow, workflowHost;

FirefoxPool _pool(
  String id, {
  int version = firefoxNoticeVersion,
  Map<String, int> countries = const {'JP': 2, 'CA': 1},
  int? remaining = 1024,
}) => FirefoxPool(
  profileId: id,
  version: version,
  maskedAccount: 'a***@example.test',
  remainingBytes: remaining,
  countries: countries,
);

class _Engine extends WorkflowEngine
    implements FirefoxRegionClient, VpnGateClient {
  List<VpnGateCountry> gate = const [];

  @override
  Future<VpnGateDirectory> listVpnGate({
    String? countryCode,
    bool unknownCountry = false,
    int offset = 0,
    int limit = 50,
    bool favoritesOnly = false,
    bool statusOnly = false,
    VpnGateSort sort = VpnGateSort.status,
  }) async => VpnGateDirectory(countries: gate, refreshStage: 'complete');

  @override
  Future<void> refreshVpnGate({bool cancel = false}) async =>
      fail('unexpected refresh');

  @override
  Future<void> vpnGateNode(VpnGateNodeRequest request) async =>
      fail('unexpected node request');

  final pool = ValueNotifier<FirefoxPool?>(null);
  final decisions = <String>[];
  Completer<FirefoxPool>? pending;

  @override
  ValueNotifier<FirefoxPool?> firefoxPool(String profileId) => pool;
  @override
  FirefoxEnrollment firefoxEnrollment(String profileId) =>
      _Attempt(this, profileId);
  @override
  Future<void> removeFirefoxPool(String profileId) async {
    decisions.add('remove');
    pool.value = null;
  }
}

class _Attempt implements FirefoxEnrollment {
  _Attempt(this.engine, this.profileId);
  final _Engine engine;
  final String profileId;
  bool cancelled = false;
  @override
  Future<void> enroll({required int acceptedVersion}) async {
    expect(acceptedVersion, 3);
    engine.decisions.add('enroll');
    final result =
        await (engine.pending?.future ?? Future.value(_pool(profileId)));
    if (!cancelled) engine.pool.value = result;
  }

  @override
  void cancel() {
    cancelled = true;
    engine.decisions.add('cancel');
  }
}

Finder _key(String name) => find.byKey(ValueKey(name));

class _Loopback {
  _Loopback(this.binary);
  final String binary;
  Process? _process;
  late final StreamIterator<String> _lines;

  Future<Map<String, dynamic>> _read(String prefix) async {
    while (await _lines.moveNext().timeout(const Duration(seconds: 20))) {
      final line = _lines.current;
      if (line.startsWith(prefix)) {
        expect(line, isNot(contains('mock-account-only')));
        expect(line, isNot(contains('mock-proxy-only')));
        return jsonDecode(line.substring(prefix.length))
            as Map<String, dynamic>;
      }
    }
    throw StateError('Loopback test ended without its expected reply');
  }

  Future<FirefoxPool> enroll(String profileId) async {
    final process = await Process.start(binary, const [
      '--ignored',
      '--exact',
      '--nocapture',
      'exit_region::firefox::tests::flutter_handshake_fixture',
    ]);
    _process = process;
    _lines = StreamIterator(
      process.stdout.transform(utf8.decoder).transform(const LineSplitter()),
    );
    unawaited(process.stderr.drain<void>());
    process.stdin.writeln(jsonEncode({'enroll': firefoxNoticeVersion}));
    final view = await _read('FIREFOX_POOL ');
    expect(view['version'], firefoxNoticeVersion);
    return FirefoxPool(
      profileId: profileId,
      version: view['version'] as int,
      maskedAccount: view['account'] as String,
      remainingBytes: view['remaining'] as int?,
      countries: (view['countries'] as Map).cast<String, int>(),
    );
  }

  Future<RegionStatus?> connect(String country) async {
    final process = _process!;
    process.stdin.writeln(jsonEncode({'country': country}));
    await process.stdin.close();
    final status = RegionStatus.fromMap(await _read('FIREFOX_RESULT '));
    while (await _lines.moveNext()) {
      // Drain libtest's final summary.
    }
    expect(await process.exitCode, 0);
    _process = null;
    return status;
  }

  void close() {
    _process?.kill();
  }
}

Future<void> _tap(WidgetTester tester, String key, {bool busy = false}) async {
  final item = _key(key);
  await tester.ensureVisible(item);
  await tester.pump();
  await tester.tap(item);
  if (busy) {
    await tester.pump();
  } else {
    await tester.pumpAndSettle();
  }
}

Future<AppController> _page(WidgetTester tester, WorkflowEngine engine) async {
  final app = await pumpWorkflow(tester, engine);
  await tester.pumpWidget(
    workflowHost(app, home: ExitRegionScreen(controller: app)),
  );
  await tester.pumpAndSettle();
  return app;
}

Future<void> _addSource(WidgetTester tester, {bool busy = false}) async {
  await _tap(tester, 'region-firefox');
  expect(find.byType(Checkbox), findsNothing);
  expect(_key('firefox-risk'), findsOneWidget);
  await _tap(tester, 'firefox-submit', busy: busy);
}

Future<String> _choose(WidgetTester tester, String country) async {
  await _tap(tester, 'region-country');
  await _tap(tester, 'region-country-$country');
  return tester.widget<LinkRow>(_key('region-country')).value!;
}

void main() {
  const fixture = String.fromEnvironment('USQUE_FIREFOX_TEST_BINARY');
  if (fixture.isNotEmpty) {
    testWidgets(
      'enroll once then use the normal country picker for the native Smart race',
      (tester) async {
        final engine = _Engine()..pending = Completer<FirefoxPool>();
        final app = await _page(tester, engine);
        await _addSource(tester, busy: true);
        final bridge = _Loopback(fixture);
        addTearDown(bridge.close);
        final pool = await tester.runAsync(
          () => bridge.enroll(app.activeProfile.id),
        );
        engine.pending!.complete(pool);
        await tester.pumpAndSettle();
        await _tap(tester, 'region-auto');
        final country = await _choose(tester, 'JP');
        final result = await tester.runAsync(() => bridge.connect(country));
        expect(result?.source, 'firefox');
        expect(result?.targetCountry, 'JP');
        expect(result?.verifiedCountry, 'JP');
        expect(engine.decisions, ['enroll']);
      },
    );
  }

  test(
    'Firefox status is scoped to a country and only accepts Smart sources',
    () {
      final status = <String, Object?>{
        'target_country': 'JP',
        'sources': ['ipv6', 'firefox', 'proton', 'vpngate'],
        'source': 'firefox',
        'max_attempts': 5,
        'attempts': 2,
        'verified_country': 'JP',
        'searching': false,
        'credential': 'private',
      };
      for (final source in ['firefox', 'proton']) {
        final region = RegionStatus.fromMap({...status, 'source': source});
        expect(region?.source, source);
        expect(region!.toMap().containsKey('credential'), isFalse);
      }
      expect(RegionStatus.fromMap({...status, 'target_country': ''}), isNull);
      expect(
        RegionStatus.fromMap({
          ...status,
          'sources': ['firefox', 'socks5'],
        }),
        isNull,
      );
      expect(
        RegionStatus.fromMap({
          ...status,
          'sources': ['proton'],
        }),
        isNull,
      );
      expect(
        ChainSource.values.any((v) => v.name.toLowerCase().contains('firefox')),
        isFalse,
      );
    },
  );

  test(
    'all locales support enrollment and removal without per-connection copy',
    () {
      expect(kExitRegionCatalogs.length, 21);
      for (final catalog in kExitRegionCatalogs.values) {
        for (final key in [
          'firefox_accept',
          'firefox_remove',
          'firefox_pool',
          'firefox_browser',
          'firefox_risk',
        ]) {
          expect(catalog[key], isNotEmpty);
        }
        expect(catalog['firefox_pool'], contains('WARP'));
        expect(catalog['firefox_risk'], contains('Mozilla'));
        expect(catalog['firefox_risk'], contains('usque-app'));
        expect(catalog['firefox_quota'], contains('{n}'));
      }
    },
  );

  testWidgets(
    'an unregistered client offers no placeholder or synthetic inventory',
    (tester) async {
      final app = await _page(tester, WorkflowEngine());
      expect(app.firefoxRegionClient, isNull);
      expect(_key('region-firefox'), findsNothing);
      expect(find.text('Firefox IP Protection'), findsNothing);
      expect(_key('region-auto'), findsNothing);
    },
  );

  testWidgets(
    'enrollment is optional and cancellation does not record anything',
    (tester) async {
      final engine = _Engine();
      final app = await _page(tester, engine);
      await _tap(tester, 'region-firefox');
      expect(find.text(app.strings.get('firefox_pool')), findsOneWidget);
      expect(_key('firefox-risk'), findsOneWidget);
      await _tap(tester, 'firefox-policies');
      expect(find.text(app.strings.get('firefox_aup')), findsOneWidget);
      await _tap(tester, 'firefox-cancel');
      expect(engine.decisions, isEmpty);
      expect(engine.writes, 0);
    },
  );

  testWidgets(
    'a single consent populates Smart and repeated selections need no dialog',
    (tester) async {
      final engine = _Engine();
      final app = await _page(tester, engine);
      await _addSource(tester);
      expect(find.text(app.strings.get('firefox_path')), findsOneWidget);
      expect(find.text(app.strings.get('region_vs_privacy')), findsNothing);
      await _tap(tester, 'region-auto');
      await _tap(tester, 'region-country');
      expect(find.textContaining('Firefox IP Protection'), findsWidgets);
      await _tap(tester, 'region-country-JP');
      expect(await _choose(tester, 'CA'), 'CA');
      expect(await _choose(tester, 'JP'), 'JP');
      expect(_key('firefox-submit'), findsNothing);
      expect(engine.decisions, ['enroll']);
      expect(engine.writes, 0);
      await _tap(tester, 'region-firefox');
      expect(find.text('a***@example.test'), findsOneWidget);
      expect(find.byType(Checkbox), findsNothing);
      await _tap(tester, 'firefox-remove');
      expect(engine.decisions, ['enroll', 'remove']);
      expect(engine.pool.value, isNull);
      expect(_key('region-firefox'), findsOneWidget);
      expect(app.regionNoticeSeen, isFalse);
    },
  );

  testWidgets(
    'the home WARP picker reads the same account pool and withdraws stale rows',
    (tester) async {
      final engine = _Engine();
      final app = await pumpWorkflow(tester, engine);
      app.engineCapabilities = const EngineCapabilities(exitRegion: true);
      engine.pool.value = _pool(app.activeProfile.id);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Builder(
            builder: (context) => Scaffold(
              body: TextButton(
                onPressed: () => showExitPicker(context, app),
                child: const Text('Open picker'),
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Open picker'));
      await tester.pumpAndSettle();
      expect(_key('exit-region-JP'), findsOneWidget);
      engine.pool.value = null;
      await tester.pumpAndSettle();
      expect(_key('exit-region-JP'), findsNothing);
      expect(engine.decisions, isEmpty);
    },
  );

  testWidgets(
    'expiry, wrong profile, invalid counts and old consent cannot enter Smart',
    (tester) async {
      final engine = _Engine();
      final app = await pumpWorkflow(tester, engine);
      final id = app.activeProfile.id;
      final inventory = ExitRegionSources(app, id);
      final excluded = ExitRegionSources(app, id, includeFirefox: false);
      addTearDown(inventory.dispose);
      addTearDown(excluded.dispose);
      for (final invalid in [
        _pool(id, version: 2),
        _pool('another'),
        _pool(id, remaining: 0),
        _pool(id, countries: {'ZZ': 2}),
        _pool(id, countries: {'JP': -1}),
        _pool(id, countries: {'JP': 513}),
      ]) {
        engine.pool.value = invalid;
        expect(inventory.totals(), isEmpty);
      }
      engine.pool.value = _pool(id);
      expect(inventory.totals(), {'JP': 2, 'CA': 1});
      expect(inventory.sourcesFor('JP'), ['Firefox IP Protection']);
      expect(inventory.rankedCountries(app.strings, query: 'Japan'), ['JP']);
      expect(excluded.totals(), isEmpty);
      engine.gate = const [
        VpnGateCountry(code: 'JP', count: 10, verifiedCount: 3),
        VpnGateCountry(code: 'DE', count: 4, verifiedCount: 4),
      ];
      await inventory.readGate();
      expect(inventory.totals(), {'JP': 5, 'CA': 1, 'DE': 4});
      expect(inventory.rankedCountries(app.strings), ['JP', 'DE', 'CA']);
      expect(inventory.sourcesFor('JP'), ['VPN Gate', 'Firefox IP Protection']);
      engine.pool.value = null;
      expect(inventory.totals(), {'JP': 3, 'DE': 4});
      expect(inventory.sourcesFor('JP'), ['VPN Gate']);
      expect(engine.decisions, isEmpty);
    },
  );

  testWidgets('no Firefox action for scenes or chains', (tester) async {
    final engine = _Engine();
    final app = await _page(tester, engine);
    await tester.pumpWidget(
      workflowHost(app, home: ChainProxyScreen(controller: app)),
    );
    await tester.pumpAndSettle();
    expect(find.text('Firefox IP Protection'), findsNothing);
    await tester.pumpWidget(
      workflowHost(
        app,
        home: ExitRegionScreen(controller: app, scene: app.activeProfile),
      ),
    );
    await tester.pumpAndSettle();
    expect(_key('region-firefox'), findsNothing);
  });

  testWidgets('late login cannot add a withdrawn source', (tester) async {
    final engine = _Engine()..pending = Completer<FirefoxPool>();
    final app = await _page(tester, engine);
    await _addSource(tester, busy: true);
    expect(find.text(app.strings.get('firefox_browser')), findsOneWidget);
    await _tap(tester, 'firefox-cancel');
    engine.pending!.complete(_pool(app.activeProfile.id));
    await tester.pumpAndSettle();
    expect(engine.pool.value, isNull);
    expect(engine.decisions, ['enroll', 'cancel']);
  });

  testWidgets('provider errors never expose sensitive text', (tester) async {
    final engine = _Engine()..pending = Completer<FirefoxPool>();
    await _page(tester, engine);
    await _addSource(tester, busy: true);
    engine.pending!.completeError(StateError('sensitive-provider-response'));
    await tester.pumpAndSettle();
    expect(_key('firefox-failed'), findsOneWidget);
    expect(find.textContaining('sensitive-provider-response'), findsNothing);
    expect(engine.pool.value, isNull);
  });

  testWidgets('enrollment works with large text and right-to-left layouts', (
    tester,
  ) async {
    final engine = _Engine();
    final app = await pumpWorkflow(tester, engine, size: const Size(390, 844));
    for (final language in [
      LocalePreference.simplifiedChinese,
      LocalePreference.arabic,
      LocalePreference.german,
    ]) {
      app.localePreference = language;
      await tester.pumpWidget(
        workflowHost(app, scale: 2, home: ExitRegionScreen(controller: app)),
      );
      await tester.pumpAndSettle();
      await _tap(tester, 'region-firefox');
      expect(_key('firefox-risk'), findsOneWidget);
      await _tap(tester, 'firefox-cancel');
      expect(tester.takeException(), isNull);
    }
    expect(engine.decisions, isEmpty);
  });

  testWidgets(
    'interactive auth client supports email+password+2FA and browser WebChannel sign-in',
    (tester) async {
      final engine = _InteractiveEngine();
      final app = await pumpWorkflow(tester, engine);
      app.engineCapabilities = const EngineCapabilities(
        exitRegion: true,
        firefoxIpProtection: true,
      );
      await tester.pumpWidget(
        workflowHost(app, home: ExitRegionScreen(controller: app)),
      );
      await tester.pumpAndSettle();

      // Flow 1: Email/password + 2FA code.
      await _tap(tester, 'region-firefox');
      await _tap(tester, 'firefox-submit');
      await tester.enterText(_key('firefox-email'), 'alice@example.com');
      await tester.enterText(_key('firefox-password'), 'secret-pass');
      await _tap(tester, 'firefox-password-submit');
      await tester.pump(const Duration(milliseconds: 600));
      await tester.pumpAndSettle();
      expect(_key('firefox-code'), findsOneWidget);
      await tester.enterText(_key('firefox-code'), '123456');
      await _tap(tester, 'firefox-code-submit');
      await tester.pump(const Duration(milliseconds: 600));
      await tester.pumpAndSettle();
      expect(engine.pool.value?.maskedAccount, 'a***@example.test');

      // Remove source.
      await _tap(tester, 'region-firefox');
      await _tap(tester, 'firefox-remove');
      expect(engine.pool.value, isNull);

      // Flow 2: In-app browser WebChannel sign-in.
      await _tap(tester, 'region-firefox');
      await _tap(tester, 'firefox-submit');
      await _tap(tester, 'firefox-browser-signin', busy: true);
      expect(engine.browserOpened, isTrue);
      final token = 'ab' * 32;
      FirefoxBrowserBridge.dispatchSession(
        Uint8List.fromList(
          utf8.encode(
            jsonEncode({'email': 'alice@example.com', 'session_token': token}),
          ),
        ),
      );
      await tester.pump(const Duration(milliseconds: 600));
      await tester.pumpAndSettle();
      expect(engine.browserClosed, isTrue);
      expect(engine.pool.value?.maskedAccount, 'a***@example.test');
    },
  );

  testWidgets(
    'Firefox IP Protection appears when capabilities arrive after screen opens',
    (tester) async {
      final engine = _InteractiveEngine();
      final app = await pumpWorkflow(tester, engine);
      app.engineCapabilities = const EngineCapabilities(
        exitRegion: true,
        firefoxIpProtection: false,
      );
      await tester.pumpWidget(
        workflowHost(app, home: ExitRegionScreen(controller: app)),
      );
      await tester.pumpAndSettle();
      expect(_key('region-firefox'), findsNothing);
      expect(engine.refreshes, 0);

      app.engineCapabilities = const EngineCapabilities(
        exitRegion: true,
        firefoxIpProtection: true,
      );
      // ignore: invalid_use_of_protected_member, invalid_use_of_visible_for_testing_member
      app.notifyListeners();
      await tester.pumpAndSettle();
      expect(_key('region-firefox'), findsOneWidget);
      expect(engine.refreshes, 1);
    },
  );
}

class _InteractiveEngine extends _Engine implements FirefoxRegionAuthClient {
  bool browserOpened = false;
  bool browserClosed = false;
  int refreshes = 0;
  String? _step;
  String? _profileId;

  @override
  bool get supportsFirefoxBrowserSignIn => true;

  @override
  String get firefoxBrowserLoginUrl => kFirefoxBrowserLoginUrl;

  @override
  String get firefoxUserAgent => 'Mozilla/5.0 Test Firefox/158.0';

  @override
  Future<void> refreshFirefoxPool(String profileId) async {
    refreshes++;
  }

  @override
  Future<FirefoxJobState> startFirefoxPasswordLogin({
    required String profileId,
    required int acceptedVersion,
    required String email,
    required String password,
  }) async {
    expect(acceptedVersion, firefoxNoticeVersion);
    _profileId = profileId;
    _step = 'need_email_code';
    return const FirefoxJobState(jobId: 'job-pw', step: 'working');
  }

  @override
  Future<FirefoxJobState> startFirefoxBrowserLogin({
    required String profileId,
    required int acceptedVersion,
    required String email,
    required String sessionToken,
  }) async {
    expect(acceptedVersion, firefoxNoticeVersion);
    _profileId = profileId;
    _step = 'done';
    return const FirefoxJobState(jobId: 'job-web', step: 'working');
  }

  @override
  Future<FirefoxJobState> submitFirefoxCode({
    required String jobId,
    required String code,
  }) async {
    expect(code, '123456');
    _step = 'done';
    return FirefoxJobState(jobId: jobId, step: 'working');
  }

  @override
  Future<FirefoxJobState> pollFirefoxJob(String jobId) async {
    if (_step == 'done') {
      final enrolled = _pool(_profileId!);
      pool.value = enrolled;
      return FirefoxJobState(jobId: jobId, step: 'done', pool: enrolled);
    }
    return FirefoxJobState(jobId: jobId, step: _step ?? 'working');
  }

  @override
  Future<void> cancelFirefoxJob(String jobId) async {}

  @override
  Future<bool> openFirefoxBrowserSignIn({
    required String url,
    required String userAgent,
  }) async {
    browserOpened = true;
    return true;
  }

  @override
  Future<void> closeFirefoxBrowserSignIn() async {
    browserClosed = true;
  }
}
