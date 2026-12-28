import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:usque/core/l10n/exit_region.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/chain_proxy_screen.dart';
import 'package:usque/screens/exit_region_screen.dart';
import 'package:usque/services/firefox_region_client.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/widgets/exit_region.dart';

import 'ui_workflow_test.dart' show WorkflowEngine, pumpWorkflow, workflowHost;

const _review = (
  maskedAccount: 'a***@example.test',
  remainingBytes: 1024,
  validFor: Duration(seconds: 60),
  nodes: <FirefoxNode>[
    (id: 'one', operation: 'fixture', country: 'JP', peer: '192.0.2.2:443'),
    (id: 'two', operation: 'fixture', country: 'CA', peer: '192.0.2.2:443'),
  ],
);

class _Engine extends WorkflowEngine implements FirefoxRegionClient {
  final decisions = <String>[];
  Completer<FirefoxReview>? pending;
  Completer<void>? pendingConnection;
  FirefoxNode? confirmed;

  @override
  FirefoxRegionAttempt firefoxRegionAttempt(String profileId) {
    decisions.add('open');
    return _Attempt(this);
  }
}

class _Attempt implements FirefoxRegionAttempt {
  _Attempt(this.engine);
  final _Engine engine;

  @override
  Future<FirefoxReview> review({required int acceptedVersion}) async {
    expect(acceptedVersion, firefoxNoticeVersion);
    engine.decisions.add('login');
    final pending = engine.pending;
    if (pending != null) return pending.future;
    return _review;
  }

  @override
  Future<void> connect(
    FirefoxNode selected, {
    required int acceptedVersion,
  }) async {
    expect(acceptedVersion, firefoxNoticeVersion);
    engine.confirmed = selected;
    engine.decisions.add('connect-${selected.id}');
    await engine.pendingConnection?.future;
  }

  @override
  void cancel() => engine.decisions.add('cancel');
}

Finder _key(String name) => find.byKey(ValueKey(name));

/// Exchanges only the synthetic review and a single exact approval over pipes
/// with the test binary. Even the test never accepts an upstream from Flutter.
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

  Future<FirefoxReview> review() async {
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
    process.stdin.writeln(jsonEncode({'review': firefoxNoticeVersion}));
    final view = await _read('FIREFOX_REVIEW ');
    expect(view['version'], firefoxNoticeVersion);
    return (
      maskedAccount: view['account'] as String,
      remainingBytes: view['remaining'] as int?,
      validFor: Duration(seconds: view['seconds'] as int),
      nodes: <FirefoxNode>[
        (
          id: view['id'] as String,
          operation: view['operation'] as String,
          country: view['country'] as String,
          peer: view['peer'] as String,
        ),
      ],
    );
  }

  Future<RegionStatus?> connect(FirefoxNode selected) async {
    final process = _process!;
    process.stdin.writeln(
      jsonEncode({
        'connect': firefoxNoticeVersion,
        'operation': selected.operation,
        'node': selected.id,
        'peer': selected.peer,
      }),
    );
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

Future<void> _approveAccount(WidgetTester tester, {bool busy = false}) async {
  await _tap(tester, 'region-firefox');
  await _tap(tester, 'firefox-account-consent');
  await _tap(tester, 'firefox-submit', busy: busy);
}

void main() {
  // A fixture path is supplied only to this test. It is never read by the app.
  const fixture = String.fromEnvironment('USQUE_FIREFOX_TEST_BINARY');
  if (fixture.isNotEmpty) {
    testWidgets(
      'both Flutter decisions drive the native loopback WARP handshake',
      (tester) async {
        final engine = _Engine()
          ..pending = Completer<FirefoxReview>()
          ..pendingConnection = Completer<void>();
        await _page(tester, engine);
        await _approveAccount(tester, busy: true);
        expect(engine.decisions, ['open', 'login']);
        final bridge = _Loopback(fixture);
        addTearDown(bridge.close);
        final review = await tester.runAsync(bridge.review);
        engine.pending!.complete(review!);
        await tester.pumpAndSettle();
        expect(find.text(review.maskedAccount), findsOneWidget);
        expect(engine.confirmed, isNull);
        await _tap(tester, 'firefox-handshake-consent');
        await _tap(tester, 'firefox-submit', busy: true);
        expect(engine.confirmed, review.nodes.single);
        final result = await tester.runAsync(
          () => bridge.connect(engine.confirmed!),
        );
        expect(result?.source, 'firefox');
        expect(result?.verifiedCountry, 'JP');
        expect(result?.attempts, 1);
        engine.pendingConnection!.complete();
        await tester.pumpAndSettle();
        expect(_key('firefox-submit'), findsNothing);
        expect(engine.writes, 0);
      },
    );
  }

  test(
    'native Firefox status is manual and admits no credential or chain metadata',
    () {
      final status = <String, Object>{
        'source': 'firefox',
        'sources': ['firefox'],
        'max_attempts': 1,
        'attempts': 1,
        'verified_country': 'JP',
        'searching': false,
        'credential': 'private',
      };
      final region = RegionStatus.fromMap(status)!;
      expect(region.verifiedCountry, 'JP');
      expect(region.toMap(), isNot(contains('credential')));
      expect(RegionStatus.fromMap({...status, 'target_country': 'JP'}), isNull);
      expect(
        RegionStatus.fromMap({
          ...status,
          'sources': ['firefox', 'ipv6'],
        }),
        isNull,
      );
      expect(
        RegionStatus.fromMap({...status, 'retry_at_unix_ms': 100}),
        isNull,
      );
    },
  );

  test('all locale catalogs cover the independent consent decisions', () {
    expect(kExitRegionCatalogs.length, 21);
    for (final catalog in kExitRegionCatalogs.values) {
      final keys = catalog.keys.where((k) => k.startsWith('firefox_'));
      expect(keys.length, 13);
      for (final k in keys) {
        expect(catalog[k], isNotEmpty);
      }
      expect(catalog['firefox_quota'], contains('{n}'));
      expect(catalog['firefox_risk'], contains('usque-app'));
      expect(catalog['firefox_risk'], contains('Mozilla'));
      expect(catalog['firefox_info'], contains('WARP'));
      expect(catalog['firefox_unavailable'], isNotEmpty);
    }
    expect(regionSourceLabel('firefox'), 'Firefox IP Protection');
    expect(
      ChainSource.values.any(
        (source) => source.name.toLowerCase().contains('firefox'),
      ),
      isFalse,
    );
  });

  testWidgets('unregistered builds show a read-only notice during setup', (
    tester,
  ) async {
    final engine = WorkflowEngine();
    final app = await _page(tester, engine);
    expect(app.firefoxRegionClient, isNull);
    final initial = app.activeProfile.toMap();
    expect(find.text(app.strings.get('firefox_unavailable')), findsOneWidget);
    await _tap(tester, 'region-firefox');
    expect(_key('firefox-risk'), findsOneWidget);
    expect(find.text(app.strings.get('firefox_info')), findsOneWidget);
    expect(find.text(app.strings.get('firefox_notice')), findsNothing);
    expect(_key('firefox-account-consent'), findsNothing);
    expect(_key('firefox-handshake-consent'), findsNothing);
    expect(_key('firefox-submit'), findsNothing);
    await _tap(tester, 'firefox-close');
    expect(_key('firefox-risk'), findsNothing);
    expect(engine.writes, 0);
    expect(app.activeProfile.toMap(), initial);
  });

  testWidgets(
    'production notice is available in manual WARP only after setup',
    (tester) async {
      final engine = WorkflowEngine();
      final app = await pumpWorkflow(
        tester,
        engine,
        size: const Size(390, 844),
      );
      app.localePreference = LocalePreference.simplifiedChinese;
      app.sharedNetwork = app.sharedNetwork.copyWith(
        exitRegion: const ExitRegionSettings(country: 'JP'),
      );
      await tester.pumpWidget(
        workflowHost(app, scale: 2, home: ExitRegionScreen(controller: app)),
      );
      await tester.pumpAndSettle();
      expect(_key('region-country'), findsOneWidget);
      expect(_key('region-firefox'), findsNothing);
      await _tap(tester, 'region-manual');
      expect(find.text('原生登录暂不可用'), findsOneWidget);
      await _tap(tester, 'region-firefox');
      expect(find.textContaining('usque-app 未获得 Mozilla 授权'), findsOneWidget);
      expect(find.textContaining('须自行承担'), findsOneWidget);
      expect(find.textContaining('查看说明不会登录'), findsOneWidget);
      expect(_key('firefox-submit'), findsNothing);
      await _tap(tester, 'firefox-close');
      await _tap(tester, 'region-auto');
      expect(_key('region-firefox'), findsNothing);
      expect(engine.writes, 0);
      expect(tester.takeException(), isNull);
    },
  );

  testWidgets('only manual WARP has the action, never a scene or chain', (
    tester,
  ) async {
    final engine = _Engine();
    final app = await _page(tester, engine);
    expect(_key('region-firefox'), findsOneWidget);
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
    expect(engine.decisions, isEmpty);
  });

  testWidgets('disclose the lack of authorization before any login', (
    tester,
  ) async {
    final engine = _Engine();
    final app = await _page(tester, engine);
    app.localePreference = LocalePreference.simplifiedChinese;
    await tester.pumpWidget(
      workflowHost(app, home: ExitRegionScreen(controller: app)),
    );
    await tester.pumpAndSettle();
    await _tap(tester, 'region-firefox');
    expect(firefoxNoticeVersion, 2);
    final warning = tester.widget<Text>(_key('firefox-risk')).data;
    expect(warning, contains('usque-app 未获得 Mozilla 授权'));
    expect(warning, contains('须自行承担'));
    expect(find.textContaining('自愿承担上述风险'), findsOneWidget);
    expect(find.textContaining('查询额度'), findsOneWidget);
    expect(
      tester.widget<CheckboxListTile>(_key('firefox-account-consent')).value,
      isFalse,
    );
    await _tap(tester, 'firefox-account-consent');
    expect(engine.decisions, isEmpty);
    await _tap(tester, 'firefox-cancel');
    expect(engine.decisions, isEmpty);
  });

  testWidgets(
    'two approvals, changing nodes clears approval and never writes a profile',
    (tester) async {
      final engine = _Engine();
      final app = await _page(tester, engine);
      final initial = app.activeProfile;
      bool submitEnabled() =>
          tester.widget<FilledButton>(_key('firefox-submit')).onPressed != null;
      await _tap(tester, 'region-firefox');
      expect(submitEnabled(), isFalse);
      await _tap(tester, 'firefox-cancel');
      expect(engine.decisions, isEmpty);
      await _approveAccount(tester);
      expect(engine.decisions, ['open', 'login']);
      expect(submitEnabled(), isFalse);
      expect(find.text(_review.maskedAccount), findsOneWidget);
      await _tap(tester, 'firefox-handshake-consent');
      expect(submitEnabled(), isTrue);
      await _tap(tester, 'firefox-node');
      await tester.tap(find.textContaining('Canada').last);
      await tester.pumpAndSettle();
      expect(submitEnabled(), isFalse);
      await _tap(tester, 'firefox-handshake-consent');
      await _tap(tester, 'firefox-submit');
      expect(engine.decisions, ['open', 'login', 'connect-two']);
      expect(engine.confirmed, _review.nodes.last);
      expect(engine.writes, 0);
      expect(app.activeProfile.toMap(), initial.toMap());
      expect(_key('firefox-submit'), findsNothing);
    },
  );

  testWidgets('late login cannot reopen a withdrawn operation', (tester) async {
    final engine = _Engine()..pending = Completer<FirefoxReview>();
    await _page(tester, engine);
    await _approveAccount(tester, busy: true);
    await _tap(tester, 'firefox-cancel');
    engine.pending!.complete(_review);
    await tester.pumpAndSettle();
    expect(engine.decisions, ['open', 'login', 'cancel']);
    expect(_key('firefox-handshake-consent'), findsNothing);
    expect(engine.writes, 0);
  });

  testWidgets('rate limit does not imply an exhausted quota or a retry', (
    tester,
  ) async {
    final engine = _Engine()..pending = Completer<FirefoxReview>();
    final app = await _page(tester, engine);
    await _approveAccount(tester, busy: true);
    engine.pending!.completeError(FirefoxRegionFailure.rateLimited);
    await tester.pumpAndSettle();
    expect(find.text(app.strings.get('firefox_rate')), findsOneWidget);
    expect(_key('firefox-submit'), findsNothing);
    expect(engine.decisions, ['open', 'login', 'cancel']);
    await _tap(tester, 'firefox-cancel');
  });

  testWidgets('provider errors never expose response text', (tester) async {
    final engine = _Engine()..pending = Completer<FirefoxReview>();
    await _page(tester, engine);
    await _approveAccount(tester, busy: true);
    engine.pending!.completeError(StateError('sensitive-provider-response'));
    await tester.pumpAndSettle();
    expect(_key('firefox-failed'), findsOneWidget);
    expect(find.textContaining('sensitive-provider-response'), findsNothing);
    expect(engine.decisions, ['open', 'login', 'cancel']);
    await _tap(tester, 'firefox-cancel');
  });

  testWidgets('a different WARP endpoint invalidates the open confirmation', (
    tester,
  ) async {
    final engine = _Engine();
    final app = await _page(tester, engine);
    await _approveAccount(tester);
    final profile = app.activeProfile;
    app.sharedNetwork = profile.copyWith(
      endpointPort: profile.endpointPort + 1,
    );
    expect(app.activeProfile.endpointPort, isNot(profile.endpointPort));
    app.notifyNativeNetworkActionGuardChanged();
    await tester.pumpAndSettle();
    expect(engine.decisions, ['open', 'login', 'cancel']);
    expect(_key('firefox-submit'), findsNothing);
    await _tap(tester, 'firefox-cancel');
  });

  testWidgets(
    'consent on a narrow screen remains cancellable at double text size',
    (tester) async {
      final engine = _Engine();
      final app = await pumpWorkflow(
        tester,
        engine,
        size: const Size(390, 844),
      );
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
        await _approveAccount(tester);
        expect(_key('firefox-handshake-consent'), findsOneWidget);
        await _tap(tester, 'firefox-cancel');
        expect(tester.takeException(), isNull);
      }
      expect(engine.decisions.where((v) => v == 'cancel'), hasLength(3));
    },
  );

  testWidgets('expiry forgets the review without issuing a proxy credential', (
    tester,
  ) async {
    final engine = _Engine();
    await _page(tester, engine);
    await _approveAccount(tester);
    await tester.pump(const Duration(seconds: 61));
    await tester.pumpAndSettle();
    expect(engine.decisions, ['open', 'login', 'cancel']);
    expect(_key('firefox-failed'), findsOneWidget);
    expect(find.text(_review.maskedAccount), findsNothing);
    await _tap(tester, 'firefox-cancel');
    expect(engine.decisions.where((s) => s == 'cancel'), hasLength(1));
  });

  testWidgets('withdrawal during the handshake ignores stale success', (
    tester,
  ) async {
    final engine = _Engine()..pendingConnection = Completer<void>();
    await _page(tester, engine);
    await _approveAccount(tester);
    await _tap(tester, 'firefox-handshake-consent');
    await _tap(tester, 'firefox-submit', busy: true);
    await _tap(tester, 'firefox-cancel');
    engine.pendingConnection!.complete();
    await tester.pumpAndSettle();
    expect(engine.decisions, ['open', 'login', 'connect-one', 'cancel']);
    expect(_key('region-firefox'), findsOneWidget);
  });
}
