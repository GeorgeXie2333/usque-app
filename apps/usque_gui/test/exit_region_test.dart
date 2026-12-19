import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:usque/core/app_strings.dart';
import 'package:usque/core/user_facing_errors.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/models/scenarios.dart';
import 'package:usque/screens/exit_region_screen.dart';
import 'package:usque/services/control_codec.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/widgets/chain_source_picker.dart';
import 'package:usque/widgets/tv_input_scope.dart';

import 'chain_proxy_test.dart' show ChainEngine;
import 'ui_workflow_test.dart' show WorkflowEngine, pumpWorkflow, workflowHost;

const _capabilities = EngineCapabilities(
  tlsFingerprints: TlsFingerprint.values,
  exitRegion: true,
  networkSettingsApplication: true,
  automaticEndpoints: true,
  chainProfileImport: true,
  vpnGateTcp: true,
  chainWireguard: true,
  chainSocks5Proxy: true,
  chainHttpProxy: true,
  chainProtonVpn: true,
  chainWarpWireguard: true,
);

const _auto = ExitRegionSettings(country: 'JP');
const _custom = ExitRegionSettings(
  country: 'KR',
  direct: true,
  custom: ChainExitSettings(
    enabled: true,
    source: ChainSource.socks5Proxy,
    profileId: 'custom-node',
    revision: 'fixed',
  ),
);
const _gate = ExitRegionSettings(
  country: 'JP',
  node: VpnGateSettings(
    enabled: true,
    serverId: 'server',
    configSha256: 'hash',
  ),
);

class _Engine extends WorkflowEngine {
  @override
  Future<EngineCapabilities?> getCapabilities() async => _capabilities;
}

Finder _key(String key) => find.byKey(ValueKey(key));

Future<void> _tap(WidgetTester tester, String key) async {
  final finder = _key(key);
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

void main() {
  test(
    'Android, desktop IPC and scenes retain region selections independently of chain settings',
    () {
      const codec = ControlCodec();
      for (final region in [
        _auto,
        _gate,
        _custom,
        _auto.withEnabled(false),
        null,
      ]) {
        final p = UsqueProfile.defaultProfile().copyWith(
          exitRegion: region,
          masqueConnections: 4,
          chainExit: const ChainExitSettings(
            source: ChainSource.wireguardCustom,
            profileId: 'saved',
            revision: 'older',
          ),
        );
        final payload = ControlPayloadWriter()
          ..message(1, codec.encodeProfile(p))
          ..string(2, p.id);
        final envelope = ControlPayloadWriter()
          ..string(1, 'region')
          ..message(12, payload.takeBytes());
        final desktop = debugDecodeProfileCatalogFrame(
          codec.frame(envelope.takeBytes()),
          'region',
        ).profiles.single;
        final android = UsqueProfile.fromMap(p.toMap());
        final scene = ScenarioSettings.fromProfile(
          p,
        ).toProfile(p.copyWith(exitRegion: _custom));
        for (final result in [desktop, android, scene]) {
          expect(result.exitRegion, region);
          expect(result.chainExit, p.chainExit);
          expect(result.masqueConnections, 4);
        }
      }
    },
  );

  test(
    'invalid helper references cannot silently turn into automatic selection',
    () {
      for (final bad in [
        {..._auto.toMap(), 'country': 'jp'},
        {..._auto.toMap(), 'direct': 'true'},
        {..._auto.toMap(), 'enabled': 1},
        {..._auto.toMap(), 'direct': true},
        {..._auto.toMap(), 'node': <String, Object?>{}},
        {..._gate.toMap(), 'custom': _custom.custom!.toMap()},
        {
          ..._auto.toMap(),
          'custom': const ChainExitSettings(
            source: ChainSource.httpProxy,
            enabled: true,
          ).toMap(),
        },
      ]) {
        expect(() => ExitRegionSettings.fromMap(bad), throwsFormatException);
      }
      final strings = AppStrings(LocalePreference.english);
      expect(
        userFacingFailure(
          strings,
          code: 'CONFIGURATION_INVALID',
          sanitizedDetail: 'exit_region_wrong_country',
        ),
        strings.get('region_unverified'),
      );
      expect(
        userFacingFailure(
          strings,
          code: 'CONFIGURATION_INVALID',
          sanitizedDetail: 'exit_region_no_verified_nodes',
        ),
        strings.get('region_no_nodes'),
      );
    },
  );

  testWidgets(
    'older engines have no entry, current engines confirm before saving a region',
    (tester) async {
      final engine = _Engine();
      final app = await pumpWorkflow(tester, engine);
      app.engineCapabilities = const EngineCapabilities();
      await tester.pumpWidget(workflowHost(app));
      await tester.pumpAndSettle();
      expect(_key('exit-region-entry'), findsNothing);
      app.engineCapabilities = _capabilities;
      await tester.pumpWidget(workflowHost(app));
      await tester.pumpAndSettle();
      await _tap(tester, 'exit-region-entry');
      await _tap(tester, 'region-toggle');
      await _tap(tester, 'region-country');
      await tester.enterText(_key('region-search'), 'Japan');
      await tester.pumpAndSettle();
      await _tap(tester, 'region-country-JP');
      await _tap(tester, 'region-apply');
      expect(_key('region-confirm'), findsOneWidget);
      await tester.tap(find.text(app.strings.get('cancel')).last);
      await tester.pumpAndSettle();
      expect(engine.writes, 0);
      await _tap(tester, 'region-apply');
      await _tap(tester, 'region-confirm');
      expect(engine.writes, 1);
      expect(engine.storedProfiles.first.exitRegion, _auto);
      expect(engine.storedProfiles.first.transport, TransportPolicy.automatic);
      expect(engine.lastConnectedProfile, isNull);
    },
  );

  testWidgets(
    'TV can select, cancel and reopen a country with the remote and IME',
    (tester) async {
      final engine = _Engine();
      final app = await pumpWorkflow(
        tester,
        engine,
        size: const Size(1280, 720),
      );
      app.engineCapabilities = _capabilities;
      final input = TvInputController(isTv: true);
      addTearDown(input.dispose);
      await tester.pumpWidget(
        TvInputHost(controller: input, child: workflowHost(app, dark: true)),
      );
      await tester.pumpAndSettle();
      Future<void> press(LogicalKeyboardKey key) async {
        await tester.sendKeyEvent(key);
        await tester.pumpAndSettle();
      }

      await _tap(tester, 'exit-region-entry');
      await _tap(tester, 'region-toggle');
      await _tap(tester, 'region-country');
      final search = tester.widget<TextField>(_key('region-search'));
      search.focusNode!.requestFocus();
      await tester.pumpAndSettle();
      await press(LogicalKeyboardKey.select);
      expect(tester.testTextInput.isVisible, isTrue);
      tester.testTextInput.enterText('JP');
      await tester.pumpAndSettle();
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(tester.testTextInput.isVisible, isFalse);
      expect(search.focusNode!.hasFocus, isTrue);
      await press(LogicalKeyboardKey.arrowDown);
      await press(LogicalKeyboardKey.select);
      expect(_key('region-search'), findsNothing);
      expect(find.text('Japan'), findsOneWidget);
      await _tap(tester, 'region-country');
      expect(_key('region-country-JP').hitTestable(), findsOneWidget);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      await _tap(tester, 'region-apply');
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(engine.writes, 0);
      expect(_key('region-apply'), findsOneWidget);
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox.shrink());
    },
    variant: TargetPlatformVariant.only(TargetPlatform.android),
  );

  testWidgets(
    'Chinese manual and automatic region choices fit narrow screens at 200%',
    (tester) async {
      final engine = _Engine();
      final app = await pumpWorkflow(
        tester,
        engine,
        size: const Size(360, 800),
      );
      app.engineCapabilities = _capabilities;
      app.localePreference = LocalePreference.simplifiedChinese;
      final profile = app.activeProfile.copyWith(exitRegion: _custom);
      await tester.pumpWidget(
        workflowHost(
          app,
          scale: 2,
          dark: true,
          home: ExitRegionScreen(controller: app, scene: profile),
        ),
      );
      await tester.pumpAndSettle();
      expect(_key('region-direct'), findsOneWidget);
      expect(find.text(app.strings.get('region_socks')), findsOneWidget);
      await _tap(tester, 'region-auto');
      expect(_key('region-direct'), findsNothing);
      expect(_key('region-apply'), findsOneWidget);
      await _tap(tester, 'region-country');
      await tester.enterText(_key('region-search'), '日本');
      await tester.pumpAndSettle();
      await _tap(tester, 'region-country-JP');
      expect(find.text('日本'), findsOneWidget);
      expect(engine.writes, 0);
      expect(tester.takeException(), isNull);
    },
  );

  testWidgets(
    'turning off region with proxy-only edge DNS offers an explicit return to the retained proxy',
    (tester) async {
      final engine = _Engine();
      final app = AppController(engine)..engineCapabilities = _capabilities;
      addTearDown(app.dispose);
      final draft = app.activeProfile.copyWith(
        exitRegion: _auto,
        chainExit: _custom.custom!.copyWith(enabled: false),
        dataPlane: DataPlaneMode.connectIp,
        proxy: app.activeProfile.proxy.copyWith(
          dnsMode: ProxyDnsMode.edgeResolved,
        ),
      );
      RegionChoice? result;
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Builder(
            builder: (context) => Scaffold(
              body: TextButton(
                onPressed: () async {
                  result = await Navigator.push<RegionChoice>(
                    context,
                    MaterialPageRoute(
                      builder: (_) =>
                          ExitRegionScreen(controller: app, scene: draft),
                    ),
                  );
                },
                child: const Text('edit'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('edit'));
      await tester.pumpAndSettle();
      await _tap(tester, 'region-toggle');
      await _tap(tester, 'region-apply');
      expect(find.text(app.strings.get('region_disable')), findsOneWidget);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(result, isNull);
      await _tap(tester, 'region-apply');
      await _tap(tester, 'region-confirm');
      expect(result!.profile.regionEnabled, isFalse);
      expect(result!.profile.chainEnabled, isTrue);
      expect(result!.profile.chainExit, _custom.custom);
      expect(result!.profile.proxy.dnsMode, ProxyDnsMode.edgeResolved);
      expect(engine.writes, 0);
    },
  );

  testWidgets(
    'manual SOCKS5 uses MASQUE by default and keeps direct access opt-in',
    (tester) async {
      final engine = ChainEngine()
        ..library = const [
          ChainProfileSummary(
            id: 'node',
            revision: 'udp',
            editRevision: 'edited',
            name: 'Regional SOCKS',
            source: ChainSource.socks5Proxy,
            protocol: 'socks5',
            host: 'socks.example.com',
            port: 1080,
          ),
        ];
      final app = AppController(engine)
        ..engineCapabilities = _capabilities
        ..localePreference = LocalePreference.english;
      addTearDown(app.dispose);
      RegionChoice? choice;
      final scene = app.activeProfile.copyWith(exitRegion: _auto);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Builder(
            builder: (context) => Scaffold(
              body: TextButton(
                onPressed: () async {
                  choice = await Navigator.push<RegionChoice>(
                    context,
                    MaterialPageRoute(
                      builder: (_) =>
                          ExitRegionScreen(controller: app, scene: scene),
                    ),
                  );
                },
                child: const Text('edit'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('edit'));
      await tester.pumpAndSettle();
      await _tap(tester, 'region-manual');
      await _tap(tester, 'region-node');
      await _tap(tester, 'chain-source-socks5_proxy');
      final item = find.text('Regional SOCKS').first;
      await tester.ensureVisible(item);
      await tester.pumpAndSettle();
      await tester.tap(item);
      await tester.pumpAndSettle();
      await tester.tap(find.text(app.strings.get('scenario_choose_exit')).last);
      await tester.pumpAndSettle();
      expect(
        tester.widget<SwitchListTile>(_key('region-direct')).value,
        isFalse,
      );
      await _tap(tester, 'region-direct');
      await _tap(tester, 'region-apply');
      expect(_key('region-confirm'), findsOneWidget);
      await _tap(tester, 'region-confirm');
      final region = choice!.profile.exitRegion!;
      expect(region.country, 'JP');
      expect(region.direct, isTrue);
      expect(region.custom?.profileId, 'node');
      expect(region.custom?.revision, 'udp');
      expect(choice!.profile.chainEnabled, isFalse);
      expect(choice!.profile.chainExit, scene.chainExit);
    },
  );

  testWidgets('helper selection only offers supported datagram sources', (
    tester,
  ) async {
    final app = AppController(_Engine())..engineCapabilities = _capabilities;
    addTearDown(app.dispose);
    await tester.pumpWidget(
      workflowHost(
        app,
        home: Scaffold(
          body: ChainSourcePicker(
            controller: app,
            source: ChainSource.vpnGate,
            onChanged: (_) {},
            regionHelper: true,
          ),
        ),
      ),
    );
    await tester.pumpAndSettle();
    for (final s in ChainSource.values) {
      expect(
        _key('chain-source-${s.wire}'),
        s == ChainSource.vpnGate || ExitRegionSettings.sources.contains(s)
            ? findsOneWidget
            : findsNothing,
      );
    }
  });

  testWidgets(
    'scene choice disables the long-lived chain without writing the active profile',
    (tester) async {
      final engine = _Engine();
      final app = AppController(engine)..engineCapabilities = _capabilities;
      addTearDown(app.dispose);
      final scene = app.activeProfile.copyWith(
        exitRegion: _auto.withEnabled(false),
        chainExit: const ChainExitSettings(
          enabled: true,
          source: ChainSource.vpnGate,
        ),
        vpnGate: _gate.node,
      );
      RegionChoice? choice;
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Builder(
            builder: (context) => Scaffold(
              body: TextButton(
                onPressed: () async {
                  choice = await Navigator.push<RegionChoice>(
                    context,
                    MaterialPageRoute(
                      builder: (_) =>
                          ExitRegionScreen(controller: app, scene: scene),
                    ),
                  );
                },
                child: const Text('edit'),
              ),
            ),
          ),
        ),
      );
      await tester.tap(find.text('edit'));
      await tester.pumpAndSettle();
      await _tap(tester, 'region-toggle');
      await _tap(tester, 'region-apply');
      await _tap(tester, 'region-confirm');
      expect(choice!.profile.exitRegion, _auto);
      expect(choice!.profile.chainEnabled, isFalse);
      expect(choice!.profile.vpnGate.serverId, _gate.node!.serverId);
      expect(engine.writes, 0);
    },
  );
}
