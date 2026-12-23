import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/home_screen.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/widgets/connection_ring.dart';
import 'package:usque/widgets/country_flag.dart';
import 'package:usque/widgets/home/home_exit_location.dart';

import 'ui_workflow_test.dart' show WorkflowEngine, pumpWorkflow, workflowHost;

const _node = VpnGateServer(
  id: 'v1:node',
  ip: '203.0.113.7',
  hostname: 'node',
  configSha256: 'sha',
  countryCode: 'JP',
  protocol: 'tcp',
);
const _wireguard = ChainProfileSummary(
  id: 'wg',
  revision: 'r1',
  editRevision: 'e1',
  name: 'Office',
  source: ChainSource.wireguardCustom,
  protocol: 'wireguard',
  host: '192.0.2.2',
  port: 51820,
);
const _proton = ChainProfileSummary(
  id: 'proton',
  revision: 'r1',
  editRevision: 'e1',
  name: 'Personal',
  source: ChainSource.protonVpn,
  protocol: 'wireguard',
  host: '192.0.2.1',
  port: 443,
);
const _capabilities = EngineCapabilities(
  tlsFingerprints: TlsFingerprint.values,
  networkSettingsApplication: true,
  automaticEndpoints: true,
  exitRegion: true,
  vpnGateTcp: true,
  vpnGateCountry: true,
  chainProfileImport: true,
  chainWireguard: true,
  chainProtonVpn: true,
  protonServerSwitching: true,
);

class _Engine extends WorkflowEngine
    implements VpnGateClient, ChainProfileClient, ProtonVpnClient {
  int directoryReads = 0;
  int libraryReads = 0;

  /// The server the Proton account itself is set to.
  String? protonDefault;

  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async {
    if (command['action'] == 'list') {
      return ProtonVpnResult(
        metadata: {
          'profiles': [
            {
              'id': 'proton',
              'related_ids': ['proton'],
              'server_id': protonDefault,
            },
          ],
        },
      );
    }
    // The engine looks up the one server that is asked for.
    final servers = [
      {'id': 'ca', 'name': 'CA#12', 'country': 'CA', 'city': 'Toronto'},
      {'id': 'uk', 'name': 'UK#4', 'country': 'UK', 'city': 'London'},
      {'id': 'is', 'name': 'IS#1', 'country': 'IS', 'city': ''},
    ].where((server) => server['id'] == command['node_id']).toList();
    return ProtonVpnResult(
      metadata: {
        'servers': servers,
        'server_total': servers.length,
        'server_offset': 0,
        'server_revision': 'r1',
      },
    );
  }

  @override
  Future<VpnGateDirectory> listVpnGate({
    String? countryCode,
    bool unknownCountry = false,
    int offset = 0,
    int limit = 50,
    bool favoritesOnly = false,
    bool statusOnly = false,
    VpnGateSort sort = VpnGateSort.status,
  }) async {
    directoryReads++;
    return const VpnGateDirectory(savedServer: _node);
  }

  @override
  Future<void> refreshVpnGate({bool cancel = false}) async {}

  @override
  Future<void> vpnGateNode(VpnGateNodeRequest request) async {}

  @override
  Future<List<ChainConfigurationFile>> pickChainConfigurations() async => [];

  @override
  Future<ChainProfileResult> chainProfile(Map<String, Object?> request) async {
    libraryReads++;
    return const ChainProfileResult(profiles: [_wireguard, _proton]);
  }
}

UsqueProfile _country(UsqueProfile p, [String code = 'JP']) => p.copyWith(
  vpnGate: VpnGateSettings(enabled: true, country: code),
  chainExit: const ChainExitSettings(
    enabled: true,
    source: ChainSource.vpnGate,
  ),
);
UsqueProfile _pinned(UsqueProfile p) => p.copyWith(
  vpnGate: const VpnGateSettings(
    enabled: true,
    serverId: 'v1:node',
    configSha256: 'sha',
  ),
  chainExit: const ChainExitSettings(
    enabled: true,
    source: ChainSource.vpnGate,
  ),
);
UsqueProfile _config(UsqueProfile p) => p.copyWith(
  chainExit: const ChainExitSettings(
    enabled: true,
    source: ChainSource.wireguardCustom,
    profileId: 'wg',
    revision: 'r1',
  ),
);
UsqueProfile Function(UsqueProfile) _account([String? server]) =>
    (p) => p.copyWith(
      chainExit: ChainExitSettings(
        enabled: true,
        source: ChainSource.protonVpn,
        profileId: 'proton',
        revision: 'r1',
        protonServerId: server,
      ),
    );
UsqueProfile _default(UsqueProfile p) => p;

Finder _key(String key) => find.byKey(ValueKey(key));

/// The row's words without its flag and badge.
String _label(WidgetTester tester) => tester
    .widget<Text>(
      find
          .descendant(
            of: _key('home-exit-location'),
            matching: find.byType(Text),
          )
          .first,
    )
    .textSpan!
    .toPlainText(includePlaceholders: false);

String? _text(WidgetTester tester, String key) {
  final match = find.descendant(
    of: _key(key),
    matching: find.byType(Text),
    matchRoot: true,
  );
  return match.evaluate().isEmpty ? null : tester.widget<Text>(match).data;
}

String? _flag(WidgetTester tester) {
  final match = find.descendant(
    of: _key('home-exit-location'),
    matching: find.byType(CountryFlag),
  );
  return match.evaluate().isEmpty
      ? null
      : tester.widget<CountryFlag>(match).countryCode;
}

Future<AppController> _home(
  WidgetTester tester,
  _Engine engine, {
  Size size = const Size(1280, 900),
}) async {
  final app = await pumpWorkflow(
    tester,
    engine,
    section: AppSection.home,
    size: size,
  );
  // Initialization finishes with the first frames and reads capabilities.
  app
    ..engineCapabilities = _capabilities
    ..initialized = true;
  // The first settings refresh replaces the shared network.
  await _show(tester, app, _default);
  return app;
}

Future<void> _show(
  WidgetTester tester,
  AppController app,
  UsqueProfile Function(UsqueProfile) profile, [
  EngineSnapshot snapshot = const EngineSnapshot(),
]) async {
  app
    ..sharedNetwork = profile(UsqueProfile.defaultProfile())
    ..snapshot = snapshot;
  await tester.pumpWidget(const SizedBox.shrink());
  await tester.pumpWidget(workflowHost(app, home: HomeScreen(controller: app)));
  await tester.pumpAndSettle();
}

EngineSnapshot _gate(
  ConnectionPhase phase,
  String stage, {
  int attempt = 0,
  int candidates = 0,
  ExitInfo exit = const ExitInfo(),
  String? failure,
  String? source,
}) => EngineSnapshot(
  phase: phase,
  exit: exit,
  vpnGate: VpnGateStatus(stage: stage, server: _node, warpStage: 'connected'),
  chainExit: ChainExitStatus(
    stage: stage,
    warpStage: 'connected',
    attemptCount: attempt,
    candidateCount: candidates,
    failure: failure,
    failureSource: source,
  ),
);

void main() {
  setUp(() => SharedPreferences.setMockInitialValues({}));

  for (final size in const [Size(1280, 900), Size(390, 844)]) {
    testWidgets(
      'the row describes every chain state (${size.width})',
      (tester) async {
        final engine = _Engine();
        final app = await _home(tester, engine, size: size);

        // Nothing about a chain is looked up for another exit.
        await _show(tester, app, _default);
        expect(_label(tester), 'Default exit');
        // The engine reports a country code; the row names it.
        app.localePreference = LocalePreference.simplifiedChinese;
        await _show(
          tester,
          app,
          _default,
          const EngineSnapshot(
            phase: ConnectionPhase.connected,
            exit: ExitInfo(countryCode: 'SG', ipv4: '198.51.100.4'),
          ),
        );
        expect(_label(tester), '新加坡');
        expect(_flag(tester), 'SG');
        expect(_text(tester, 'home-exit-badge'), 'WARP');
        app.localePreference = LocalePreference.english;
        expect((engine.directoryReads, engine.libraryReads), (0, 0));

        await _show(tester, app, _country);
        expect(_label(tester), 'Japan');
        expect(_flag(tester), 'JP');
        expect(_text(tester, 'home-exit-badge'), 'VPN Gate');
        expect(_text(tester, 'home-exit-detail'), isNull);
        expect(engine.directoryReads, 0);

        await _show(tester, app, _pinned);
        expect(_label(tester), 'Japan');
        expect(_text(tester, 'home-exit-detail'), '203.0.113.7');

        await _show(tester, app, _config);
        expect(_label(tester), 'Office');
        expect(_flag(tester), isNull);
        expect(_text(tester, 'home-exit-badge'), 'WireGuard');

        await _show(
          tester,
          app,
          _country,
          _gate(
            ConnectionPhase.connectingH3,
            'negotiating',
            attempt: 2,
            candidates: 8,
          ),
        );
        expect(_label(tester), 'Japan');
        expect(_text(tester, 'home-exit-badge'), 'VPN Gate');
        expect(_text(tester, 'home-exit-detail'), 'Server 2 of 8');

        // The measured country wins over the one the directory lists.
        await _show(
          tester,
          app,
          _country,
          _gate(
            ConnectionPhase.connected,
            'connected',
            exit: const ExitInfo(
              country: 'Singapore',
              countryCode: 'SG',
              ipv4: '198.51.100.4',
            ),
          ),
        );
        expect(_label(tester), 'Singapore');
        expect(_flag(tester), 'SG');
        expect(_text(tester, 'home-exit-detail'), '198.51.100.4');

        await _show(
          tester,
          app,
          _country,
          _gate(ConnectionPhase.connected, 'connected'),
        );
        expect(_label(tester), 'Japan');
        expect(
          _text(tester, 'home-exit-detail'),
          app.strings.get('exit_unconfirmed'),
        );

        const live = ChainExitStatus(
          stage: 'connected',
          currentProfile: _wireguard,
        );
        await _show(
          tester,
          app,
          _config,
          const EngineSnapshot(
            phase: ConnectionPhase.connected,
            exit: ExitInfo(countryCode: 'NL', ipv4: '198.51.100.4'),
            chainExit: live,
          ),
        );
        expect(_label(tester), 'Netherlands');
        expect(_text(tester, 'home-exit-badge'), 'WireGuard');
        expect(_text(tester, 'home-exit-detail'), 'Office · 198.51.100.4');
        await _show(
          tester,
          app,
          _config,
          const EngineSnapshot(
            phase: ConnectionPhase.connected,
            chainExit: live,
          ),
        );
        expect(_label(tester), 'Office');
        expect(_flag(tester), isNull);
        expect(
          _text(tester, 'home-exit-detail'),
          app.strings.get('exit_unconfirmed'),
        );
        expect(find.byType(Switch), findsNWidgets(size.width < 760 ? 0 : 2));
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      },
      variant: _platform(size),
    );

    testWidgets(
      'a Proton account is shown by the place of its server (${size.width})',
      (tester) async {
        final engine = _Engine();
        final app = await _home(tester, engine, size: size);
        for (final (server, label, flag) in [
          ('ca', 'Toronto', 'CA'),
          // Proton's own code for the United Kingdom.
          ('uk', 'London', 'GB'),
          ('is', 'Iceland', 'IS'),
          ('', 'Automatic', null),
          // A list that lost the server still names the source.
          ('gone', 'Proton VPN', null),
        ]) {
          await _show(tester, app, _account(server));
          expect(_label(tester), label);
          expect(_flag(tester), flag);
          expect(
            _text(tester, 'home-exit-badge'),
            label == 'Proton VPN' ? isNull : 'Proton VPN',
          );
          expect(_text(tester, 'home-exit-detail'), isNull);
        }
        // Without a choice of its own the chain follows the account.
        engine.protonDefault = 'ca';
        await _show(tester, app, _account());
        expect(_label(tester), 'Toronto');

        // Automatic is resolved while connecting, and open again afterwards.
        EngineSnapshot running(ConnectionPhase phase, ExitInfo exit) =>
            EngineSnapshot(
              phase: phase,
              exit: exit,
              chainExit: ChainExitStatus(
                stage: phase == ConnectionPhase.connected
                    ? 'connected'
                    : 'negotiating',
                warpStage: 'connected',
                currentProfile: _proton,
                currentNode: chainNodeLocation({
                  'country': 'CA',
                  'city': 'Toronto',
                }),
              ),
            );
        await _show(
          tester,
          app,
          _account(''),
          running(ConnectionPhase.connectingH3, const ExitInfo()),
        );
        expect((_label(tester), _flag(tester)), ('Toronto', 'CA'));
        await _show(
          tester,
          app,
          _account(''),
          running(
            ConnectionPhase.connected,
            // Another database places the same address elsewhere.
            const ExitInfo(countryCode: 'US', ipv4: '198.51.100.4'),
          ),
        );
        expect((_label(tester), _flag(tester)), ('Toronto', 'CA'));
        expect(_text(tester, 'home-exit-badge'), 'Proton VPN');
        expect(_text(tester, 'home-exit-detail'), '198.51.100.4');
        app.snapshot = const EngineSnapshot();
        await _show(tester, app, _account(''));
        expect(_label(tester), 'Automatic');
        expect(find.textContaining('Personal'), findsNothing);
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      },
      variant: _platform(size),
    );

    testWidgets(
      'a new choice replaces the exit that failed (${size.width})',
      (tester) async {
        final app = await _home(tester, _Engine(), size: size);
        final failed = _gate(
          ConnectionPhase.error,
          'error',
          failure: 'timeout',
          source: 'proxy_node',
        );
        await _show(tester, app, _country, failed);
        expect(_label(tester), 'Japan');
        // The snapshot still names the Japanese node that failed.
        await _show(tester, app, (p) => _country(p, 'KR'), failed);
        expect(_label(tester), 'South Korea');
        expect(_flag(tester), 'KR');
        await _show(tester, app, _config, failed);
        expect(_label(tester), 'Office');
        expect(_text(tester, 'home-exit-badge'), 'WireGuard');
        await tester.pumpWidget(const SizedBox.shrink());
      },
      variant: _platform(size),
    );
  }

  testWidgets('only a failure of the exit offers another one', (tester) async {
    final app = await _home(tester, _Engine());
    for (final (source, offered) in [
      ('proxy_node', true),
      (null, true),
      ('warp', false),
      ('local', false),
    ]) {
      app.lastError = 'Connection failed';
      await _show(
        tester,
        app,
        _country,
        _gate(ConnectionPhase.error, 'error', source: source),
      );
      expect(
        _key('home-error-exit-change'),
        offered ? findsOneWidget : findsNothing,
        reason: '$source',
      );
      expect(_key('home-error-diagnostics'), findsOneWidget);
      // Leaving the chosen exit stays a choice in the picker.
      expect(_key('home-error-region-default'), findsNothing);
    }
    app.lastError = 'Connection failed';
    await _show(
      tester,
      app,
      _country,
      _gate(ConnectionPhase.error, 'error', source: 'proxy_node'),
    );
    await tester.tap(_key('home-error-exit-change'));
    await tester.pumpAndSettle();
    expect(_key('exit-picker-side'), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('the phone names the status and the exit under the ring', (
    tester,
  ) async {
    final app = await _home(tester, _Engine(), size: const Size(390, 844));
    Rect? ring;
    for (final (snapshot, key) in [
      (const EngineSnapshot(), ConnectionPhase.disconnected),
      (_gate(ConnectionPhase.connected, 'connected'), 'connected'),
      (
        _gate(ConnectionPhase.error, 'error', source: 'proxy_node'),
        'node_failed',
      ),
    ]) {
      app.lastError = snapshot.phase == ConnectionPhase.error ? 'Failed' : null;
      await _show(tester, app, _country, snapshot);
      final rect = tester.getRect(find.byType(ConnectionRing));
      final status = tester.getRect(find.byKey(ValueKey(key)));
      final exit = tester.getRect(_key('home-exit-location'));
      expect(rect, ring ??= rect, reason: '${snapshot.phase}');
      expect(status.top, greaterThan(rect.bottom));
      // A failed exit can be changed right where it is named.
      expect(exit.top, greaterThan(status.bottom - 0.1));
      if (app.lastError != null) {
        expect(
          tester.getRect(_key('home-error-exit-change')).top,
          greaterThan(exit.bottom),
        );
      }
    }
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('enlarged and right-to-left text wraps inside the row', (
    tester,
  ) async {
    for (final locale in [LocalePreference.german, LocalePreference.arabic]) {
      final app = await _home(tester, _Engine(), size: const Size(360, 844));
      app
        ..localePreference = locale
        ..sharedNetwork = _country(UsqueProfile.defaultProfile())
        ..snapshot = const EngineSnapshot();
      await tester.pumpWidget(const SizedBox.shrink());
      await tester.pumpWidget(
        workflowHost(app, scale: 2, home: HomeScreen(controller: app)),
      );
      await tester.pumpAndSettle();
      expect(_key('home-exit-badge'), findsOneWidget);
      expect(
        tester.getRect(_key('home-exit-location')).width,
        lessThanOrEqualTo(360),
      );
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox.shrink());
    }
  });

  testWidgets(
    'the keyboard opens the picker from the row',
    (tester) async {
      final app = await _home(tester, _Engine());
      await _show(tester, app, _country);
      Focus.of(
        tester.element(
          find
              .descendant(
                of: find.byType(HomeExitLocation),
                matching: find.byType(CountryFlag),
              )
              .first,
        ),
      ).requestFocus();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pumpAndSettle();
      expect(_key('exit-picker-side'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    },
    variant: TargetPlatformVariant.only(TargetPlatform.windows),
  );
}

TargetPlatformVariant _platform(Size size) => TargetPlatformVariant.only(
  size.width < 760 ? TargetPlatform.android : TargetPlatform.windows,
);
