import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:usque/core/app_strings.dart';
import 'package:usque/core/chain_strings.dart';
import 'package:usque/core/proton_strings.dart';
import 'package:usque/core/user_facing_errors.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/models/scenarios.dart';
import 'package:usque/screens/exit_region_screen.dart';
import 'package:usque/screens/profiles_hub_screen.dart'
    show scenarioExitNames, scenarioValueLabel;
import 'package:usque/services/control_codec.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/state/exit_region_sources.dart';
import 'package:usque/widgets/chain_source_picker.dart';
import 'package:usque/widgets/country_flag.dart';
import 'package:usque/widgets/exit_region.dart';
import 'package:usque/widgets/tv_input_scope.dart';

import 'chain_proxy_test.dart' show ChainEngine;
import 'proton_vpn_test.dart' show CatalogueEngine;
import 'ui_workflow_test.dart' show WorkflowEngine, pumpWorkflow, workflowHost;

const _capabilities = EngineCapabilities(
  tlsFingerprints: TlsFingerprint.values,
  exitRegion: true,
  networkSettingsApplication: true,
  automaticEndpoints: true,
  endpointPresets: true,
  chainProfileImport: true,
  vpnGateTcp: true,
  chainWireguard: true,
  chainSocks5Proxy: true,
  chainHttpProxy: true,
  chainProtonVpn: true,
  protonServerSwitching: true,
  chainWarpWireguard: true,
);

const _auto = ExitRegionSettings(country: 'JP');
const _custom = ExitRegionSettings(
  direct: true,
  custom: ChainExitSettings(
    enabled: true,
    source: ChainSource.socks5Proxy,
    profileId: 'custom-node',
    revision: 'fixed',
  ),
);
const _gate = ExitRegionSettings(
  node: VpnGateSettings(
    enabled: true,
    serverId: 'server',
    configSha256: 'hash',
  ),
);

const _proton = ExitRegionSettings(
  custom: ChainExitSettings(
    enabled: true,
    source: ChainSource.protonVpn,
    profileId: 'proton-profile',
    revision: 'r1',
    protonServerId: 'logical-300',
  ),
);

class _Engine extends WorkflowEngine implements VpnGateClient, ProtonVpnClient {
  Map<String, int> proton = {};
  bool signedOut = false;
  bool readyDuplicate = false;
  bool stale = false;
  bool localIpv6 = false;
  bool directoryError = false;
  final protonCalls = <String>[];
  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async {
    final action = command['action'] as String;
    protonCalls.add(action);
    if (action == 'guest') proton = {'JP': 2};
    return ProtonVpnResult(
      metadata: {
        if (action == 'guest') 'job': {'id': 'fixture', 'state': 'completed'},
        'profiles': [
          if (proton.isNotEmpty)
            {
              'id': 'test-account',
              'needs_login': signedOut,
              if (readyDuplicate)
                'related_ids': ['test-account', 'other-record'],
              'name': 'Account',
              'server_count': 2,
            },
        ],
        'region_counts': signedOut && !readyDuplicate
            ? <String, int>{}
            : proton,
      },
    );
  }

  List<VpnGateCountry> countries = const [
    VpnGateCountry(code: 'JP', count: 10, verifiedCount: 3),
  ];
  int refreshes = 0;
  int polls = 0;
  bool cold = false;
  bool failRefresh = false;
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
    if (statusOnly && polls++ == 0 && cold) {
      return const VpnGateDirectory(refreshStage: 'downloading');
    }
    if (directoryError && !statusOnly) throw StateError('unavailable');
    if (cold && refreshes == 0) {
      return VpnGateDirectory(regionIpv6Available: localIpv6);
    }
    return VpnGateDirectory(
      regionIpv6Available: localIpv6,
      countries: countries,
      fetchedAt: stale && refreshes == 0
          ? DateTime.now().subtract(const Duration(hours: 2))
          : DateTime.now(),
      refreshStage: failRefresh ? 'failed' : 'complete',
    );
  }

  @override
  Future<void> refreshVpnGate({bool cancel = false}) async {
    refreshes++;
  }

  @override
  Future<void> vpnGateNode(VpnGateNodeRequest request) async =>
      throw UnimplementedError();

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
  testWidgets(
    'manual helper editor waits for an explicit first VPN Gate download',
    (tester) async {
      final engine = _Engine()
        ..cold = true
        ..proton = {'JP': 2};
      final app = await pumpWorkflow(tester, engine);
      app.engineCapabilities = _capabilities;
      await tester.pumpWidget(
        workflowHost(app, home: ExitRegionScreen(controller: app)),
      );
      await tester.pumpAndSettle();
      await _tap(tester, 'region-toggle');
      await _tap(tester, 'region-manual');
      await _tap(tester, 'region-node');
      expect(engine.refreshes, 0);
      await tester.pump(const Duration(hours: 1));
      expect(engine.refreshes, 0);
      await _tap(tester, 'vpn-gate-refresh');
      expect(engine.refreshes, 1);
    },
  );

  testWidgets(
    'first setup can use Proton alone and never fetches VPN Gate implicitly',
    (tester) async {
      final engine = _Engine()
        ..cold = true
        ..localIpv6 = true;
      final app = await pumpWorkflow(tester, engine);
      app.engineCapabilities = _capabilities;
      app.profileIdentityStatuses[app.activeProfile.id] =
          const ProfileIdentityStatus(
            state: ProfileIdentityState.ready,
            licenseState: LicenseState.free,
          );
      await tester.pumpWidget(
        workflowHost(app, home: ExitRegionScreen(controller: app)),
      );
      await tester.pumpAndSettle();
      expect(find.text(app.strings.get('region_setup')), findsOneWidget);
      expect(_key('region-toggle'), findsNothing);
      expect(engine.protonCalls, ['list']);
      await _tap(tester, 'region-proton-setup');
      await tester.tap(find.text(app.strings.proton('guest')));
      await tester.pumpAndSettle();
      await _tap(tester, 'region-proton-continue');
      expect(_key('region-toggle'), findsOneWidget);
      await _tap(tester, 'region-toggle');
      await _tap(tester, 'region-country');
      expect(_key('region-country-JP'), findsOneWidget);
      for (final preset in EndpointPresetRegion.values) {
        expect(
          _key('region-country-${preset.name.toUpperCase()}'),
          findsOneWidget,
        );
      }
      expect(engine.refreshes, 0);
      expect(engine.writes, 0);
    },
  );

  testWidgets(
    'Smart ranks the union by distinct count even with a selected country',
    (tester) async {
      final engine = _Engine()
        ..countries = const [
          VpnGateCountry(code: 'JP', count: 70, verifiedCount: 2),
          VpnGateCountry(code: 'US', count: 30, verifiedCount: 26),
          VpnGateCountry(code: 'VN', count: 17, verifiedCount: 15),
          VpnGateCountry(code: 'CA', count: 5, verifiedCount: 7),
        ]
        ..proton = {'US': 5, 'FI': 18, 'JP': 3, 'QQ': 100}
        ..localIpv6 = true;
      final app = await pumpWorkflow(tester, engine);
      app.engineCapabilities = _capabilities;
      app.profileIdentityStatuses[app.activeProfile.id] =
          const ProfileIdentityStatus(
            state: ProfileIdentityState.ready,
            licenseState: LicenseState.warpPlus,
          );
      await tester.pumpWidget(
        workflowHost(
          app,
          home: ExitRegionScreen(
            controller: app,
            scene: app.activeProfile.copyWith(exitRegion: _auto),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _tap(tester, 'region-country');
      final rows = tester.widgetList<ListTile>(find.byType(ListTile)).toList();
      expect(
        rows.take(4).map((r) => r.key),
        [
          'US',
          'FI',
          'VN',
          'JP',
        ].map((code) => ValueKey('region-country-$code')),
      );
      expect(find.textContaining('(32)'), findsOneWidget);
      expect(find.textContaining('(19)'), findsOneWidget);
      expect(
        find.textContaining('IPv6 · Proton VPN · VPN Gate'),
        findsOneWidget,
      );
      expect(_key('region-country-CA'), findsNothing);
      expect(_key('region-country-QQ'), findsNothing);
      await tester.enterText(_key('region-search'), 'fi');
      await tester.pumpAndSettle();
      expect(_key('region-country-FI'), findsOneWidget);
      expect(_key('region-country-US'), findsNothing);
    },
  );

  testWidgets(
    'stale caches refresh, missing sources never mask other sources',
    (tester) async {
      final engine = _Engine()
        ..stale = true
        ..proton = {'US': 5};
      final app = await pumpWorkflow(tester, engine);
      app.engineCapabilities = _capabilities;
      final sources = ExitRegionSources(app, app.activeProfile.id);
      addTearDown(sources.dispose);
      await sources.load();
      expect(sources.totals(), {'JP': 3, 'US': 5});
      expect(engine.refreshes, 1);
      engine.directoryError = true;
      final independent = ExitRegionSources(app, app.activeProfile.id);
      addTearDown(independent.dispose);
      await independent.load();
      expect(independent.totals(), {'US': 5});
      expect(independent.ready, isTrue);
      expect(engine.refreshes, 1);
      engine.signedOut = true;
      await independent.readProton();
      expect(independent.ready, isFalse);
      expect(independent.totals(), isEmpty);
      engine.readyDuplicate = true;
      await independent.readProton();
      expect(independent.totals(), {'US': 5});
      expect(engine.writes, 0);
    },
  );

  testWidgets(
    'manual Home shows the WARP exit country and flag on desktop and phone',
    (tester) async {
      final app = await pumpWorkflow(
        tester,
        _Engine(),
        section: AppSection.home,
      );
      app.engineCapabilities = _capabilities;
      app.sharedNetwork = app.sharedNetwork.copyWith(exitRegion: _gate);
      const us = ExitInfo(country: 'United States', countryCode: 'US');
      for (final width in [1280.0, 390.0]) {
        tester.view.physicalSize = Size(width, 900);
        for (final (helper, exit) in const [
          ('CA', ExitInfo()),
          ('CA', us),
          ('', us),
        ]) {
          app.snapshot = EngineSnapshot(
            phase: ConnectionPhase.connected,
            regionHelperCountry: helper,
            exit: exit,
          );
          await tester.pumpWidget(const SizedBox.shrink());
          await tester.pumpWidget(workflowHost(app, dark: width < 400));
          await tester.pumpAndSettle();
          final location = _key('home-exit-location');
          final country = exit.country ?? app.strings.get('home_exit_unknown');
          final flag = find.descendant(
            of: location,
            matching: find.byType(CountryFlag),
          );
          expect(
            tester.widget<CountryFlag>(flag).countryCode,
            exit.countryCode,
          );
          expect(
            find.descendant(of: location, matching: find.text(country)),
            findsOneWidget,
          );
          expect(
            find.text(observedHelperLabel(app.strings, helper)),
            findsNothing,
          );
          if (width < 400) {
            expect(
              find.byTooltip(
                '${app.strings.get('home_exit_region')}: $country',
              ),
              findsOneWidget,
            );
          }
        }
      }
    },
  );

  test(
    'Android, desktop IPC and scenes retain region selections independently of chain settings',
    () {
      const codec = ControlCodec();
      for (final region in [
        _auto,
        _gate,
        _custom,
        _proton,
        ExitRegionSettings(
          custom: _proton.custom!.copyWith(protonServerId: ''),
        ),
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
        {'enabled': true},
        {..._gate.toMap(), 'country': 'JP'},
        {..._auto.toMap(), 'country': 'jp'},
        {..._auto.toMap(), 'direct': 'true'},
        {..._auto.toMap(), 'enabled': 1},
        {..._auto.toMap(), 'direct': true},
        {..._proton.toMap(), 'direct': true},
        {
          ..._custom.toMap(),
          'custom': _custom.custom!.copyWith(protonServerId: 'invalid').toMap(),
        },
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
          sanitizedDetail: 'exit_region_warp_unavailable',
        ),
        strings.chain('warp_failed'),
      );
      expect(
        userFacingFailure(
          strings,
          code: 'CONFIGURATION_INVALID',
          sanitizedDetail: 'exit_region_no_verified_nodes',
        ),
        strings.get('region_no_nodes'),
      );
      expect(
        userFacingFailure(
          strings,
          code: 'CONFIGURATION_INVALID',
          sanitizedDetail: 'exit_region_directory_unavailable',
        ),
        strings.get('gate_fetch_error'),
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
      expect(_key('region-country'), findsNothing);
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
      expect(region.country, isEmpty);
      expect(region.toMap(), isNot(contains('country')));
      expect(region.direct, isTrue);
      expect(region.custom?.profileId, 'node');
      expect(region.custom?.revision, 'udp');
      expect(choice!.profile.chainEnabled, isFalse);
      expect(choice!.profile.chainExit, scene.chainExit);
    },
  );

  test(
    'verified counts reach desktop and Android without trusting legacy totals',
    () {
      final android = VpnGateDirectory.fromMap({
        'region_ipv6_available': true,
        'countries': [
          {'country_code': 'US', 'server_count': 179, 'verified_count': 26},
          {'country_code': 'DE', 'server_count': 18},
        ],
      });
      const codec = ControlCodec();
      final country = ControlPayloadWriter()
        ..string(1, 'US')
        ..unsigned(3, 179)
        ..unsigned(4, 26);
      final old = ControlPayloadWriter()
        ..string(1, 'DE')
        ..unsigned(3, 18);
      final directory = ControlPayloadWriter()
        ..boolean(15, true)
        ..message(2, country.takeBytes())
        ..message(2, old.takeBytes());
      final response = ControlPayloadWriter()
        ..string(1, 'test')
        ..message(23, directory.takeBytes());
      final desktop = codec
          .decodeResponse(codec.frame(response.takeBytes()), 'test')
          .vpnGateDirectory!;
      for (final page in [android, desktop]) {
        expect(page.regionIpv6Available, isTrue);
        expect(page.countries.map((c) => c.count), [179, 18]);
        expect(page.countries.map((c) => c.verifiedCount), [26, 0]);
      }
    },
  );

  testWidgets(
    'first download is explicit and the picker uses verified counts before paging',
    (tester) async {
      final engine = _Engine()
        ..cold = true
        ..countries = const [
          VpnGateCountry(code: 'US', count: 179, verifiedCount: 26),
          VpnGateCountry(code: 'VN', count: 89, verifiedCount: 15),
          VpnGateCountry(code: 'JP', count: 200),
          VpnGateCountry(count: 20, verifiedCount: 2),
        ];
      final app = await pumpWorkflow(tester, engine);
      app.engineCapabilities = _capabilities;
      await tester.pumpWidget(
        workflowHost(app, home: ExitRegionScreen(controller: app)),
      );
      await tester.pumpAndSettle();
      expect(engine.refreshes, 0);
      expect(_key('region-toggle'), findsNothing);
      await _tap(tester, 'region-gate-setup');
      await _tap(tester, 'region-toggle');
      await _tap(tester, 'region-country');
      expect(engine.refreshes, 1);
      expect(engine.polls, 2);
      expect(_key('region-country-US'), findsOneWidget);
      expect(_key('region-country-VN'), findsOneWidget);
      expect(find.textContaining('(26)'), findsOneWidget);
      expect(find.textContaining('(15)'), findsOneWidget);
      expect(_key('region-country-JP'), findsNothing);
      expect(_key('region-country-DE'), findsNothing);
      expect(find.byType(ListTile), findsNWidgets(2));
      await tester.enterText(_key('region-search'), 'Japan');
      await tester.pumpAndSettle();
      expect(_key('region-country-JP'), findsNothing);
      await tester.enterText(_key('region-search'), '');
      engine.failRefresh = true;
      await _tap(tester, 'region-refresh');
      expect(find.text(app.strings.get('gate_fetch_error')), findsOneWidget);
      expect(_key('region-country-US'), findsOneWidget);
      engine.failRefresh = false;
      engine.countries = const [
        VpnGateCountry(code: 'JP', count: 2, verifiedCount: 1),
      ];
      await _tap(tester, 'region-refresh');
      expect(_key('region-country-US'), findsNothing);
      expect(_key('region-country-JP'), findsOneWidget);
    },
  );

  testWidgets(
    'a Proton helper stages a logical server without changing the long-lived chain',
    (tester) async {
      final engine = CatalogueEngine()
        ..serverSwitching = true
        ..library = const [
          ChainProfileSummary(
            id: 'proton-profile',
            revision: 'r1',
            editRevision: 'r1',
            name: 'Account',
            protocol: 'wireguard',
            source: ChainSource.protonVpn,
            host: '192.0.2.1',
            port: 443,
          ),
        ];
      final app = AppController(engine)
        ..engineCapabilities = _capabilities
        ..localePreference = LocalePreference.english;
      addTearDown(app.dispose);
      final scene = app.activeProfile.copyWith(
        exitRegion: const ExitRegionSettings(country: 'IS'),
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
      await _tap(tester, 'chain-source-proton_vpn');
      final row = find.byWidgetPredicate(
        (w) =>
            w.key is ValueKey<String> &&
            (w.key! as ValueKey<String>).value.startsWith(
              'proton-account-server-',
            ),
      );
      await tester.ensureVisible(row);
      await tester.pumpAndSettle();
      await tester.tap(row);
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(TextField), 'Server 300');
      await tester.pumpAndSettle();
      await tester.tap(
        find.widgetWithText(RadioListTile<String>, 'Server 300'),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text(app.strings.get('scenario_choose_exit')).last);
      await tester.pumpAndSettle();
      expect(_key('region-direct'), findsNothing);
      expect(find.textContaining('Server 300'), findsOneWidget);
      await _tap(tester, 'region-apply');
      expect(result!.profile.exitRegion, _proton);
      final settings = <String, Object?>{
        'exit_region': result!.profile.exitRegion!.toMap(),
      };
      final names = await scenarioExitNames(app, settings: [settings]);
      final label = scenarioValueLabel(
        app.strings,
        settings,
        'exit_region',
        exitNames: names,
      );
      expect(label, contains('Server 300'));
      expect(label, isNot(contains('logical-300')));
      expect(result!.profile.chainExit, scene.chainExit);
      expect(
        engine.requests.where((r) => r['action'] == 'choose_server'),
        isEmpty,
      );
      expect(engine.saves, 0);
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
