import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/core/app_strings.dart';
import 'package:usque/core/proton_strings.dart';
import 'package:usque/core/user_facing_errors.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/models/diagnostics_models.dart';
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
import 'package:usque/widgets/exit_picker.dart' show pickGroupExit;
import 'package:usque/widgets/exit_region.dart';
import 'package:usque/widgets/home/home_exit_location.dart';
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

class _Engine extends WorkflowEngine
    implements VpnGateClient, ProtonVpnClient, RegionCoverClient {
  Map<String, int> proton = {};
  bool signedOut = false;
  bool readyDuplicate = false;
  bool stale = false;
  bool localIpv6 = false;
  bool directoryError = false;
  final protonCalls = <String>[];
  final Map<String, RegionCoverMetadata> covers = {};
  RegionCoverFile? nextCoverFile;
  bool failCoverImport = false;
  final deletedCovers = <String>[];

  @override
  Future<RegionCoverFile?> pickRegionCoverFile() async => nextCoverFile;

  @override
  Future<List<RegionCoverMetadata>> listRegionCovers() async =>
      covers.values.toList(growable: false);

  @override
  Future<RegionCoverMetadata> importRegionCover(RegionCoverFile file) async {
    if (failCoverImport || !file.isUsable) {
      throw const EngineException('REGION_COVER_INVALID_FORMAT', 'Invalid');
    }
    const id = '11111111-2222-4333-8444-555555555555';
    final meta = RegionCoverMetadata(
      id: id,
      displayName: file.name,
      packetCount: 2,
      totalBytes: file.bytes.length,
      durationMs: 40,
    );
    covers[id] = meta;
    return meta;
  }

  @override
  Future<bool> deleteRegionCover(String coverId) async {
    deletedCovers.add(coverId);
    return covers.remove(coverId) != null;
  }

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
  List<String> refreshStages = const [];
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
    if (statusOnly) polls++;
    if (directoryError && !statusOnly) throw StateError('unavailable');
    if (cold && refreshes == 0) {
      return VpnGateDirectory(regionIpv6Available: localIpv6);
    }
    if (polls > 0 && polls <= refreshStages.length) {
      return VpnGateDirectory(refreshStage: refreshStages[polls - 1]);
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

  final saved = <(UsqueProfile, List<String>)>[];
  @override
  Future<NetworkSettingsState> saveNetworkSettings(
    String operationId,
    String accountId,
    UsqueProfile values,
    List<String> changedFields,
  ) {
    saved.add((values, changedFields));
    return super.saveNetworkSettings(
      operationId,
      accountId,
      values,
      changedFields,
    );
  }

  final hints = <VpnGateNodeRequest>[];
  @override
  Future<void> vpnGateNode(VpnGateNodeRequest request) async {
    hints.add(request);
    throw UnimplementedError();
  }

  EngineCapabilities? customCapabilities;
  @override
  Future<EngineCapabilities?> getCapabilities() async =>
      customCapabilities ?? _capabilities;
}

Finder _key(String key) => find.byKey(ValueKey(key));

Future<void> _tap(WidgetTester tester, String key) async {
  final finder = _key(key);
  await tester.ensureVisible(finder);
  await tester.pumpAndSettle();
  await tester.tap(finder);
  await tester.pumpAndSettle();
}

String? _modeHint(WidgetTester tester) => tester
    .widget<Text>(
      find.descendant(
        of: _key('region-mode-hint'),
        matching: find.byType(Text),
      ),
    )
    .data;

/// The tag beside the exit on Home.
String? _badge(WidgetTester tester) {
  final text = find.descendant(
    of: _key('home-exit-badge'),
    matching: find.byType(Text),
  );
  return text.evaluate().isEmpty ? null : tester.widget<Text>(text).data;
}

/// Taps a quick picker row, scrolling the lazily built list to it first.
Future<void> _pickRow(WidgetTester tester, String key) async {
  await tester.scrollUntilVisible(
    _key(key),
    120,
    scrollable: find
        .ancestor(of: _key('exit-default'), matching: find.byType(Scrollable))
        .first,
  );
  await _tap(tester, key);
}

void main() {
  test(
    'strict Smart settings round trip without allowing a manual downgrade',
    () {
      const value = ExitRegionSettings(country: 'JP', strict: true);
      expect(ExitRegionSettings.fromMap(value.toMap()), value);
      expect(value.withEnabled(false).strict, isTrue);
      expect(
        const ExitRegionSettings(country: 'JP').toMap(),
        isNot(contains('strict')),
      );
      expect(
        () => ExitRegionSettings.fromMap({
          'strict': true,
          'node': <String, Object?>{},
        }),
        throwsFormatException,
      );
      expect(
        RegionStatus.fromMap({
          'searching': true,
          'max_attempts': 1,
          'stage': 'untrusted',
        }),
        isNull,
      );
    },
  );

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
      await _tap(tester, 'region-auto');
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
      expect(_key('region-auto'), findsNothing);
      expect(engine.protonCalls, ['list']);
      await _tap(tester, 'region-proton-setup');
      await tester.tap(find.text(app.strings.proton('guest')));
      await tester.pumpAndSettle();
      expect(engine.protonCalls, isNot(contains('guest')));
      await _tap(tester, 'proton-consent');
      await _tap(tester, 'proton-auth-submit');
      await _tap(tester, 'region-proton-continue');
      expect(_key('region-auto'), findsOneWidget);
      await _tap(tester, 'region-auto');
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
      // Each row counts the temporary servers that can set up the session;
      // the sources name where they come from, not where traffic goes.
      expect(
        find.text(
          'Temporary servers: 32 · Built-in IPv6 · Proton VPN · VPN Gate',
        ),
        findsOneWidget,
      );
      expect(
        find.text('Temporary servers: 19 · Built-in IPv6 · Proton VPN'),
        findsOneWidget,
      );
      expect(find.text('32'), findsNothing);
      expect(_key('region-country-CA'), findsNothing);
      expect(_key('region-country-QQ'), findsNothing);
      await tester.enterText(_key('region-search'), 'fi');
      await tester.pumpAndSettle();
      expect(_key('region-country-FI'), findsOneWidget);
      expect(_key('region-country-US'), findsNothing);
    },
  );

  testWidgets(
    'only a connected, acknowledged Smart choice hints a public node',
    (tester) async {
      SharedPreferences.setMockInitialValues({});
      final engine = _Engine()..proton = {'US': 2};
      final app = await pumpWorkflow(tester, engine);
      app.engineCapabilities = const EngineCapabilities(
        networkSettingsApplication: true,
        vpnGateTcp: true,
        vpnGatePoolFavorites: true,
        vpnGateEpochRequests: true,
        chainProtonVpn: true,
        exitRegion: true,
      );
      app.networkSettings.accept(await engine.getNetworkSettingsState());
      final sources = ExitRegionSources(app, app.activeProfile.id);
      addTearDown(sources.dispose);
      await sources.load();
      app.snapshot = const EngineSnapshot(phase: ConnectionPhase.connected);
      await sources.prefetch('JP');
      expect(engine.hints, isEmpty);
      await app.acknowledgeRegionNotice();
      app.snapshot = const EngineSnapshot(phase: ConnectionPhase.disconnected);
      await sources.prefetch('JP');
      app.snapshot = const EngineSnapshot(phase: ConnectionPhase.connected);
      await sources.prefetch('US');
      expect(engine.hints, isEmpty);
      await sources.prefetch('JP');
      final hint = engine.hints.single;
      expect(hint.action, 'prefetch_region');
      expect(hint.countryCode, 'JP');
      expect(hint.accountId, app.activeProfile.id);
      expect(hint.expectedSourceEpoch, engine.settingsEpoch);
      expect(engine.saved, isEmpty);
      expect(engine.refreshes, 0);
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
            find.descendant(
              of: location,
              matching: find.textContaining(country),
            ),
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
        strings.get('region_wrong_country'),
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
    'a saved region folds the explanation and each mode shows only its own rows',
    (tester) async {
      final engine = _Engine()
        ..countries = const [
          VpnGateCountry(code: 'JP', count: 3, verifiedCount: 1),
        ];
      engine.storedProfiles = [
        for (final profile in engine.storedProfiles)
          profile.copyWith(exitRegion: _auto),
      ];
      final app = await pumpWorkflow(tester, engine);
      app.engineCapabilities = _capabilities;
      app.sharedNetwork = app.sharedNetwork.copyWith(exitRegion: _auto);
      await tester.pumpWidget(
        workflowHost(app, home: ExitRegionScreen(controller: app)),
      );
      await tester.pumpAndSettle();
      expect(_key('region-explainer'), findsOneWidget);
      expect(_key('region-explainer-details'), findsNothing);
      await _tap(tester, 'region-explainer-toggle');
      expect(_key('region-explainer-details'), findsOneWidget);
      expect(find.text(app.strings.get('region_vs_speed')), findsOneWidget);

      expect(_modeHint(tester), app.strings.get('region_mode_smart_hint'));
      expect(_key('region-country'), findsOneWidget);
      expect(_key('region-node'), findsNothing);
      await _tap(tester, 'region-manual');
      expect(_modeHint(tester), app.strings.get('region_mode_manual_hint'));
      expect(_key('region-country'), findsNothing);
      expect(_key('region-node'), findsOneWidget);
      await _tap(tester, 'region-off');
      expect(_modeHint(tester), app.strings.get('region_default_hint'));
      expect(_key('region-country'), findsNothing);
      expect(_key('region-node'), findsNothing);
      expect(_key('region-apply'), findsOneWidget);
      await _tap(tester, 'region-auto');
      // Back to the saved choice: nothing to save.
      expect(_key('region-apply'), findsNothing);
      expect(engine.writes, 0);
      expect(tester.takeException(), isNull);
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
      // The Proxy entry sets it apart from a chain proxy at a glance.
      expect(
        find.descendant(
          of: _key('exit-region-entry'),
          matching: find.text(app.strings.get('region_entry_hint')),
        ),
        findsOneWidget,
      );
      await _tap(tester, 'exit-region-entry');
      await _tap(tester, 'region-auto');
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
      await _tap(tester, 'region-auto');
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
    'turning off a region in a scene never restores the retained proxy',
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
      await _tap(tester, 'region-off');
      await _tap(tester, 'region-apply');
      expect(_key('region-confirm'), findsNothing);
      expect(result!.profile.regionEnabled, isFalse);
      expect(result!.profile.chainEnabled, isFalse);
      expect(
        result!.profile.chainExit,
        _custom.custom!.copyWith(enabled: false),
      );
      // Scenes do not store the shared DNS choice, so they never pretend to
      // change it. Their editor names the conflict.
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
        ..refreshStages = const ['idle', 'primary_raw']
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
      expect(app.snapshot.phase, ConnectionPhase.disconnected);
      expect(engine.refreshes, 0);
      expect(_key('region-auto'), findsNothing);
      // Before any source exists, the page says what the sources are for.
      expect(_key('region-explainer-details'), findsOneWidget);
      expect(find.text(app.strings.get('region_entry_hint')), findsOneWidget);
      await _tap(tester, 'region-gate-setup');
      expect(engine.polls, 3);
      expect(_key('region-auto'), findsOneWidget);
      expect(_modeHint(tester), app.strings.get('region_default_hint'));
      await _tap(tester, 'region-auto');
      expect(_modeHint(tester), app.strings.get('region_mode_smart_hint'));
      await _tap(tester, 'region-country');
      expect(engine.refreshes, 1);
      expect(_key('region-country-US'), findsOneWidget);
      expect(_key('region-country-VN'), findsOneWidget);
      expect(find.text('Temporary servers: 26 · VPN Gate'), findsOneWidget);
      expect(find.text('Temporary servers: 15 · VPN Gate'), findsOneWidget);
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

  for (final stage in ['cancelled', 'failed', 'complete']) {
    testWidgets('first download ending in $stage without a list can retry', (
      tester,
    ) async {
      final engine = _Engine()
        ..cold = true
        // The first poll of the retry still sees the old result.
        ..refreshStages = ['idle', stage, stage, 'primary_raw'];
      final app = await pumpWorkflow(tester, engine);
      app.engineCapabilities = _capabilities;
      await tester.pumpWidget(
        workflowHost(app, home: ExitRegionScreen(controller: app)),
      );
      await tester.pumpAndSettle();
      await _tap(tester, 'region-gate-setup');
      expect(find.text(app.strings.get('gate_fetch_error')), findsOneWidget);
      expect(_key('region-auto'), findsNothing);
      await _tap(tester, 'region-gate-setup');
      expect(engine.refreshes, 2);
      expect(find.text(app.strings.get('gate_fetch_error')), findsNothing);
      expect(_key('region-auto'), findsOneWidget);
    });
  }

  testWidgets('first download cannot wait indefinitely for an idle worker', (
    tester,
  ) async {
    final engine = _Engine()
      ..cold = true
      ..refreshStages = List.filled(130, 'idle');
    final app = await pumpWorkflow(tester, engine);
    app.engineCapabilities = _capabilities;
    final sources = ExitRegionSources(app, app.activeProfile.id);
    addTearDown(sources.dispose);
    await sources.load();
    await sources.readGate(refresh: true);
    expect(sources.refreshing, isTrue);
    await sources.readGate(refresh: true);
    expect(engine.refreshes, 1);
    for (var i = 0; i < 120; i++) {
      await tester.pump(const Duration(milliseconds: 500));
    }
    expect(sources.refreshing, isFalse);
    expect(sources.gateFailed, isTrue);
    expect(sources.gateDownloaded, isFalse);
  });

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
      // Servers belong to an account, so they are listed once it is chosen.
      expect(_key('proton-server-automatic'), findsNothing);
      await _tap(tester, 'proton-account-proton-profile');
      await tester.ensureVisible(_key('proton-server-search'));
      await tester.enterText(_key('proton-server-search'), 'Server 300');
      await tester.pumpAndSettle();
      await _tap(tester, 'proton-city-IS-City 300');
      await _tap(tester, 'proton-server-logical-300');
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
      await _tap(tester, 'region-auto');
      await _tap(tester, 'region-apply');
      expect(_key('region-confirm'), findsNothing);
      expect(choice!.profile.exitRegion, _auto);
      expect(choice!.profile.chainEnabled, isFalse);
      expect(choice!.profile.vpnGate.serverId, _gate.node!.serverId);
      expect(engine.writes, 0);
    },
  );

  group('Home quick exit region', () {
    const countries = [
      VpnGateCountry(code: 'JP', count: 10, verifiedCount: 3),
      VpnGateCountry(code: 'US', count: 9, verifiedCount: 5),
      VpnGateCountry(code: 'DE', count: 4, verifiedCount: 2),
    ];

    Future<AppController> home(
      WidgetTester tester,
      _Engine engine, {
      Size size = const Size(1280, 900),
      ExitRegionSettings? region,
    }) async {
      SharedPreferences.setMockInitialValues({});
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.home,
        size: size,
      );
      // The settings refresh that follows the capabilities reads the
      // engine's stored copy, so the region must live there too.
      if (region != null) {
        engine.storedProfiles = [
          for (final profile in engine.storedProfiles)
            profile.copyWith(exitRegion: region),
        ];
      }
      app
        ..engineCapabilities = _capabilities
        ..initialized = true;
      await tester.pumpAndSettle();
      if (region != null) {
        app.sharedNetwork = app.sharedNetwork.copyWith(exitRegion: region);
      }
      await tester.pumpWidget(workflowHost(app));
      await tester.pumpAndSettle();
      return app;
    }

    Finder inLocation(String text) => find.descendant(
      of: _key('home-exit-location'),
      matching: find.textContaining(text, findRichText: true),
    );

    Future<void> show(
      WidgetTester tester,
      AppController app,
      EngineSnapshot snapshot,
    ) async {
      app.snapshot = snapshot;
      await tester.pumpWidget(const SizedBox.shrink());
      await tester.pumpWidget(workflowHost(app));
      await tester.pumpAndSettle();
    }

    testWidgets(
      'location shows the next, searching and verified exit on desktop and phone',
      (tester) async {
        for (final size in const [Size(1280, 900), Size(390, 844)]) {
          final app = await home(tester, _Engine(), size: size, region: _auto);
          final deadline = DateTime.now().add(const Duration(seconds: 95));
          await show(tester, app, const EngineSnapshot());
          expect(inLocation('Japan'), findsOneWidget);
          expect(_badge(tester), isNull);

          await show(
            tester,
            app,
            EngineSnapshot(
              phase: ConnectionPhase.connectingH3,
              region: RegionStatus(
                searching: true,
                targetCountry: 'JP',
                attempts: 2,
                maxAttempts: 5,
                deadline: deadline,
                sources: const ['ipv6', 'proton', 'vpngate'],
              ),
            ),
          );
          expect(inLocation('Finding an exit in Japan'), findsOneWidget);
          expect(_badge(tester), isNull);
          final detail = tester.widget<Text>(_key('home-exit-detail')).data!;
          expect(detail, startsWith('Server 2 of 5 · 1:3'));
          expect(detail, endsWith(' left'));
          await show(
            tester,
            app,
            EngineSnapshot(
              phase: ConnectionPhase.disconnecting,
              region: RegionStatus(
                searching: true,
                targetCountry: 'JP',
                maxAttempts: 5,
                deadline: deadline,
              ),
            ),
          );
          expect(inLocation('Finding'), findsNothing);

          // Cloudflare verified Japan; another lookup's answer is not shown.
          await show(
            tester,
            app,
            const EngineSnapshot(
              phase: ConnectionPhase.connected,
              exit: ExitInfo(country: 'United States', countryCode: 'US'),
              region: RegionStatus(
                targetCountry: 'JP',
                attempts: 1,
                maxAttempts: 5,
                verifiedCountry: 'JP',
                source: 'proton',
              ),
            ),
          );
          expect(inLocation('Japan'), findsOneWidget);
          expect(_badge(tester), 'WARP');
          expect(
            tester
                .widget<CountryFlag>(
                  find.descendant(
                    of: _key('home-exit-location'),
                    matching: find.byType(CountryFlag),
                  ),
                )
                .countryCode,
            'JP',
          );
          expect(find.textContaining('United States'), findsNothing);
          final direct = app.strings.get('region_direct_warp');
          expect(tester.widget<Text>(_key('home-exit-detail')).data, direct);

          // A requested country is not an observation. Keep the target in
          // the detail until the session's own verification finishes.
          await show(
            tester,
            app,
            const EngineSnapshot(
              phase: ConnectionPhase.connected,
              region: RegionStatus(
                targetCountry: 'JP',
                attempts: 1,
                maxAttempts: 5,
                source: 'proton',
              ),
            ),
          );
          expect(inLocation(app.strings.get('gr_verifying')), findsOneWidget);
          expect(_badge(tester), isNull);
          expect(find.text('WARP · Japan'), findsOneWidget);
          await show(
            tester,
            app,
            const EngineSnapshot(
              phase: ConnectionPhase.connected,
              region: RegionStatus(
                targetCountry: 'JP',
                source: 'vpngate',
                stage: 'unconfirmed',
                maxAttempts: 1,
                attempts: 1,
              ),
            ),
          );
          expect(
            inLocation(app.strings.get('exit_unconfirmed')),
            findsOneWidget,
          );
          await show(
            tester,
            app,
            const EngineSnapshot(
              phase: ConnectionPhase.connected,
              region: RegionStatus(
                targetCountry: 'JP',
                verifiedCountry: 'JP',
                source: 'vpngate',
                stage: 'verified',
                dnsFailed: true,
                maxAttempts: 1,
                attempts: 1,
              ),
            ),
          );
          expect(
            inLocation(app.strings.get('region_dns_failed')),
            findsOneWidget,
          );

          const systemFailure = RegionStatus(
            targetCountry: 'JP',
            verifiedCountry: 'JP',
            source: 'vpngate',
            stage: 'verified',
            systemDns: 'failed',
            maxAttempts: 1,
            attempts: 1,
          );
          await show(
            tester,
            app,
            const EngineSnapshot(
              phase: ConnectionPhase.connected,
              region: systemFailure,
            ),
          );
          expect(
            inLocation("Android · ${app.strings.get('region_dns_failed')}"),
            findsOneWidget,
          );

          // A GeoIP match alone cannot verify the requested exit.
          await show(
            tester,
            app,
            const EngineSnapshot(
              phase: ConnectionPhase.connected,
              exit: ExitInfo(country: 'Japan', countryCode: 'JP'),
            ),
          );
          expect(inLocation(app.strings.get('gr_verifying')), findsOneWidget);
          expect(_badge(tester), isNull);

          app.sharedNetwork = app.sharedNetwork.copyWith(clearExitRegion: true);
          await show(tester, app, const EngineSnapshot());
          expect(inLocation(app.strings.get('region_home_default')), findsOne);
          // A default-exit session ignores a report left from an old round.
          await show(
            tester,
            app,
            const EngineSnapshot(
              phase: ConnectionPhase.connected,
              exit: ExitInfo(country: 'United States', countryCode: 'US'),
              region: RegionStatus(
                targetCountry: 'JP',
                maxAttempts: 5,
                verifiedCountry: 'JP',
              ),
            ),
          );
          expect(inLocation('United States'), findsOneWidget);
          expect(_badge(tester), 'WARP');
          expect(_key('home-exit-detail'), findsNothing);
          // There is nothing to tag until the exit has been detected.
          await show(
            tester,
            app,
            const EngineSnapshot(phase: ConnectionPhase.connected),
          );
          expect(inLocation(app.strings.get('home_exit_unknown')), findsOne);
          expect(_badge(tester), isNull);

          app.engineCapabilities = const EngineCapabilities();
          await show(tester, app, const EngineSnapshot());
          expect(inLocation('Waiting to connect'), findsOneWidget);
          await tester.tap(_key('home-exit-location'));
          await tester.pumpAndSettle();
          expect(_key('exit-default'), findsNothing);
          expect(tester.takeException(), isNull);
          await tester.pumpWidget(const SizedBox.shrink());
        }
      },
    );

    for (final size in const [Size(1280, 900), Size(390, 844)]) {
      testWidgets(
        'picker switches countries, explains first use once and restores the default exit (${size.width})',
        (tester) async {
          final engine = _Engine()..countries = countries;
          final app = await home(tester, engine, size: size);
          await _tap(tester, 'home-exit-location');
          expect(
            find.byType(size.width < 600 ? BottomSheet : Dialog),
            findsOneWidget,
          );
          final rows = tester
              .widgetList(
                find.descendant(
                  of: find.byType(size.width < 600 ? BottomSheet : Dialog),
                  matching: find.byWidgetPredicate((widget) {
                    final key = widget.key;
                    return key is ValueKey<String> &&
                        (key.value.startsWith('exit-region-') ||
                            key.value == 'exit-default');
                  }),
                ),
              )
              .map((row) => (row.key! as ValueKey<String>).value)
              .toList();
          expect(rows, [
            'exit-default',
            'exit-region-US',
            'exit-region-JP',
            'exit-region-DE',
          ]);
          expect(
            tester
                .widget<ListTile>(
                  find.descendant(
                    of: _key('exit-default'),
                    matching: find.byType(ListTile),
                  ),
                )
                .selected,
            isTrue,
          );
          expect(
            find.text(app.strings.get('region_switch_idle')),
            findsOneWidget,
          );
          // The default exit says how it differs, apart from the countries.
          final heading = find.text(app.strings.get('region_choose'));
          expect(
            find.descendant(
              of: _key('exit-default'),
              matching: find.text(app.strings.get('region_default_hint')),
            ),
            findsOneWidget,
          );
          expect(
            tester.getBottomLeft(_key('exit-default')).dy,
            lessThan(tester.getTopLeft(heading).dy),
          );
          expect(
            tester.getBottomLeft(heading).dy,
            lessThan(tester.getTopLeft(_key('region-explainer')).dy),
          );
          // Without recent countries one heading names the whole list.
          expect(find.text(app.strings.get('region_all')), findsNothing);
          await _tap(tester, 'exit-region-JP');
          // Enabling from the default exit explains the temporary transport
          // and, once, the helper sources Smart may contact.
          expect(_key('region-confirm'), findsOneWidget);
          expect(
            find.textContaining(app.strings.get('region_privacy')),
            findsOneWidget,
          );
          expect(
            find.textContaining(app.strings.get('region_transport')),
            findsOneWidget,
          );
          await tester.tap(find.text(app.strings.get('cancel')).last);
          await tester.pumpAndSettle();
          expect(engine.writes, 0);

          await _tap(tester, 'home-exit-location');
          await _tap(tester, 'exit-region-JP');
          await _tap(tester, 'region-confirm');
          expect(engine.writes, 1);
          expect(engine.storedProfiles.first.exitRegion, _auto);
          expect(app.regionNoticeSeen, isTrue);
          expect(inLocation('Japan'), findsOneWidget);

          // Changing only the country keeps the transport already in effect.
          await _tap(tester, 'home-exit-location');
          expect(
            tester
                .widget<ListTile>(
                  find.descendant(
                    of: _key('exit-region-JP'),
                    matching: find.byType(ListTile),
                  ),
                )
                .selected,
            isTrue,
          );
          await _tap(tester, 'exit-region-US');
          expect(_key('region-confirm'), findsNothing);
          expect(engine.writes, 2);
          expect(
            engine.storedProfiles.first.exitRegion,
            const ExitRegionSettings(country: 'US'),
          );

          await _tap(tester, 'home-exit-location');
          await _tap(tester, 'exit-default');
          expect(_key('region-confirm'), findsNothing);
          expect(engine.writes, 3);
          expect(
            engine.storedProfiles.first.exitRegion,
            const ExitRegionSettings(country: 'US', enabled: false),
          );
          expect(inLocation(app.strings.get('region_home_default')), findsOne);
          expect(engine.lastConnectedProfile, isNull);
          expect(tester.takeException(), isNull);
          await tester.pumpWidget(const SizedBox.shrink());
        },
      );
    }

    testWidgets(
      'switching country while connected names the new country until the new session is up',
      (tester) async {
        final engine = _Engine()..countries = countries;
        final app = await home(tester, engine, region: _auto);
        final japan = app.activeProfile;
        // The running session applied Japan; the Engine keeps reporting it
        // until a new session applies the saved country.
        void applied() => app.networkSettings.accept(
          NetworkSettingsState(
            sourceEpoch: engine.settingsEpoch,
            sequence: ++engine.settingsSequence,
            sharedNetwork: app.sharedNetwork,
            appliedProfile: japan,
          ),
        );
        applied();
        await show(
          tester,
          app,
          const EngineSnapshot(
            phase: ConnectionPhase.connected,
            region: RegionStatus(
              targetCountry: 'JP',
              verifiedCountry: 'JP',
              maxAttempts: 5,
              attempts: 1,
              source: 'proton',
            ),
          ),
        );
        expect(_badge(tester), 'WARP');

        await _tap(tester, 'home-exit-location');
        // The note says what happens now, not "on the next connection".
        expect(
          tester.widget<Text>(_key('exit-picker-note')).data,
          app.strings.get('region_switch_connected'),
        );
        // How the exit works folds under one link in the picker.
        expect(_key('region-explainer'), findsOneWidget);
        expect(
          find.text(app.strings.get('region_explain_title')),
          findsOneWidget,
        );
        expect(_key('region-explainer-details'), findsNothing);
        await _tap(tester, 'region-explainer-toggle');
        expect(_key('region-explainer-details'), findsOneWidget);
        expect(find.text(app.strings.get('region_vs_chain')), findsOneWidget);
        await _tap(tester, 'region-explainer-toggle');
        expect(_key('region-explainer-details'), findsNothing);

        // The first Smart choice shows the whole explanation, unfolded.
        await _tap(tester, 'exit-region-US');
        expect(_key('region-confirm'), findsOneWidget);
        final dialog = find.ancestor(
          of: _key('region-confirm'),
          matching: find.byType(Dialog),
        );
        expect(
          find.descendant(
            of: dialog,
            matching: _key('region-explainer-details'),
          ),
          findsOneWidget,
        );
        expect(_key('region-explainer-toggle'), findsNothing);
        await _tap(tester, 'region-confirm');
        expect(
          engine.storedProfiles.first.exitRegion,
          const ExitRegionSettings(country: 'US'),
        );

        // The engine reports the replaced session until the new one is up.
        applied();
        expect(
          app.networkSettings.state?.appliedProfile?.exitRegion?.country,
          'JP',
        );
        for (final region in const [
          null,
          // A status left from the replaced session.
          RegionStatus(
            targetCountry: 'JP',
            verifiedCountry: 'JP',
            maxAttempts: 5,
            attempts: 1,
            source: 'proton',
          ),
          RegionStatus(
            searching: true,
            targetCountry: 'US',
            attempts: 1,
            maxAttempts: 5,
          ),
        ]) {
          await show(
            tester,
            app,
            EngineSnapshot(phase: ConnectionPhase.reconnecting, region: region),
          );
          expect(inLocation('Finding an exit in United States'), findsOne);
          expect(inLocation('Japan'), findsNothing);
          expect(
            tester
                .widget<CountryFlag>(
                  find.descendant(
                    of: _key('home-exit-location'),
                    matching: find.byType(CountryFlag),
                  ),
                )
                .countryCode,
            'US',
          );
        }
        // A round already under way names its own target.
        await show(
          tester,
          app,
          const EngineSnapshot(
            phase: ConnectionPhase.connectingH3,
            region: RegionStatus(
              searching: true,
              targetCountry: 'DE',
              attempts: 1,
              maxAttempts: 5,
            ),
          ),
        );
        expect(inLocation('Finding an exit in Germany'), findsOne);
        await show(tester, app, const EngineSnapshot());
        expect(inLocation('Finding'), findsNothing);
        expect(inLocation('United States'), findsOne);
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );

    testWidgets(
      'picker replaces a chain and stays read-only while connecting',
      (tester) async {
        final engine = _Engine()..countries = countries;
        final app = await home(tester, engine);
        app.sharedNetwork = app.sharedNetwork.copyWith(
          transport: TransportPolicy.http3,
          chainExit: _custom.custom!.copyWith(enabled: true),
        );
        await show(tester, app, const EngineSnapshot());
        expect(inLocation(_custom.custom!.source.label), findsOneWidget);
        await _tap(tester, 'home-exit-location');
        // The picker opens where the exit in use is.
        expect(_key('exit-default'), findsNothing);
        await _tap(tester, 'exit-side-warp');
        await _pickRow(tester, 'exit-region-DE');
        // The first country is explained, replacing the chain is not, and
        // HTTP/3 needs no temporary transport explanation.
        expect(
          find.textContaining(replaceChainHint(app.strings)),
          findsNothing,
        );
        expect(
          find.textContaining(app.strings.get('region_transport')),
          findsNothing,
        );
        await _tap(tester, 'region-confirm');
        expect(engine.saved.single.$2, [
          'exit_region',
          'vpn_gate',
          'chain_exit',
        ]);
        final stored = engine.storedProfiles.first;
        expect(stored.exitRegion, const ExitRegionSettings(country: 'DE'));
        expect(stored.chainEnabled, isFalse);
        expect(stored.chainExit?.profileId, _custom.custom!.profileId);

        final writes = engine.writes;
        await show(
          tester,
          app,
          const EngineSnapshot(phase: ConnectionPhase.reconnecting),
        );
        await _tap(tester, 'home-exit-location');
        expect(_key('exit-picker-locked'), findsOneWidget);
        // Nothing can be chosen, so no note describes what a choice does.
        expect(_key('exit-picker-note'), findsNothing);
        await tester.tap(_key('exit-region-JP'));
        await tester.pumpAndSettle();
        expect(engine.writes, writes);
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );

    testWidgets(
      'group country search keeps its first result visible in a short window',
      (tester) async {
        final engine = _Engine()
          ..countries = [
            for (final code in 'JP US DE KR TH VN GB FR CA'.split(' '))
              VpnGateCountry(code: code, count: 9, verifiedCount: 3),
          ];
        final app = await home(tester, engine, size: const Size(768, 560));
        app.engineCapabilities = const EngineCapabilities(
          tlsFingerprints: TlsFingerprint.values,
          exitRegion: true,
          vpnGateTcp: true,
          vpnGateCountry: true,
          chainProfileImport: true,
        );
        final result = pickGroupExit(
          tester.element(_key('home-exit-location')),
          app,
          current: const GroupExit.country('US'),
          immediate: true,
        );
        await tester.pumpAndSettle();
        final field = _key('exit-picker-search');
        // Font metrics vary between desktop builds. Recreate the position
        // where the search box just fits above the fixed action bar.
        final list = find.descendant(
          of: find.byType(Dialog),
          matching: find.byType(ListView),
        );
        for (final side in ['region', 'gate']) {
          if (side == 'gate') await _tap(tester, 'exit-side-chain');
          for (var n = 0; n < 6 && field.evaluate().isEmpty; n++) {
            await tester.drag(list, const Offset(0, -90));
            await tester.pumpAndSettle();
          }
          await Scrollable.ensureVisible(tester.element(field), alignment: 1);
          await tester.pumpAndSettle();
          await tester.tap(field);
          await tester.enterText(field, 'Japan');
          await tester.pumpAndSettle();
          expect(field.hitTestable(), findsOneWidget);
          expect(_key('exit-$side-JP').hitTestable(), findsOneWidget);
          expect(tester.testTextInput.isVisible, isTrue);
          await tester.enterText(field, 'zzz-no-country');
          await tester.pumpAndSettle();
          expect(
            find.text(app.strings.get('gate_empty')).hitTestable(),
            findsOneWidget,
          );
        }
        await _tap(tester, 'exit-picker-close');
        expect(await result, isNull);
        expect(engine.saved, isEmpty);
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      },
      variant: TargetPlatformVariant(<TargetPlatform>{
        TargetPlatform.windows,
        TargetPlatform.linux,
      }),
    );

    testWidgets('phone IME leaves exact code and first result usable', (
      tester,
    ) async {
      final engine = _Engine()
        ..countries = [
          for (final code in 'JP US DE KR TH VN GB FR CA AU RU'.split(' '))
            VpnGateCountry(
              code: code,
              count: 10,
              verifiedCount: code == 'US' ? 1 : 8,
            ),
        ];
      final app = await home(
        tester,
        engine,
        size: const Size(412, 923),
        region: _auto,
      );
      await show(tester, app, const EngineSnapshot());
      await _tap(tester, 'home-exit-location');
      final field = _key('exit-picker-search');
      await tester.ensureVisible(field);
      await tester.showKeyboard(field);
      tester.view.viewInsets = const FakeViewPadding(bottom: 335);
      addTearDown(tester.view.resetViewInsets);
      await tester.pumpAndSettle();
      tester.testTextInput.enterText('US');
      await tester.pumpAndSettle();
      expect(field.hitTestable(), findsOneWidget);
      expect(_key('exit-region-US').hitTestable(), findsOneWidget);
      expect(
        tester.getTopLeft(_key('exit-region-US')).dy,
        lessThan(tester.getTopLeft(_key('exit-region-AU')).dy),
      );
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(_key('region-confirm'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    testWidgets(
      'searching hides recent countries without closing the keyboard',
      (tester) async {
        final engine = _Engine()
          ..countries = [
            for (final code in 'JP US DE KR TH VN GB FR CA'.split(' '))
              VpnGateCountry(code: code, count: 9, verifiedCount: 3),
          ];
        final app = await home(tester, engine, region: _auto);
        await show(
          tester,
          app,
          const EngineSnapshot(
            phase: ConnectionPhase.connected,
            region: RegionStatus(
              targetCountry: 'JP',
              verifiedCountry: 'JP',
              maxAttempts: 5,
              attempts: 1,
              source: 'proton',
            ),
          ),
        );
        app.sharedNetwork = app.sharedNetwork.copyWith(
          exitRegion: const ExitRegionSettings(country: 'US'),
        );
        await show(tester, app, const EngineSnapshot());
        await _tap(tester, 'home-exit-location');
        expect(_key('exit-recent-JP'), findsOneWidget);
        expect(find.text(app.strings.get('region_all')), findsOneWidget);
        await tester.ensureVisible(_key('exit-picker-search'));
        await tester.showKeyboard(_key('exit-picker-search'));
        for (final text in ['F', 'Fr']) {
          tester.testTextInput.enterText(text);
          await tester.pumpAndSettle();
          expect(tester.testTextInput.isVisible, isTrue);
        }
        expect(_key('exit-recent-JP'), findsNothing);
        await _tap(tester, 'exit-region-FR');
        expect(_key('region-confirm'), findsOneWidget);
      },
    );

    testWidgets(
      'an old or missing observation cannot verify a new Smart target',
      (tester) async {
        final app = await home(
          tester,
          _Engine(),
          region: const ExitRegionSettings(country: 'CA'),
        );
        await show(
          tester,
          app,
          const EngineSnapshot(
            phase: ConnectionPhase.connected,
            exit: ExitInfo(country: 'Canada', countryCode: 'CA'),
            region: RegionStatus(
              targetCountry: 'JP',
              verifiedCountry: 'JP',
              maxAttempts: 5,
              attempts: 1,
              source: 'proton',
            ),
          ),
        );
        expect(inLocation('Canada'), findsOneWidget);
        expect(app.recentRegions, isEmpty);
        await show(
          tester,
          app,
          const EngineSnapshot(phase: ConnectionPhase.reconnecting),
        );
        await show(
          tester,
          app,
          const EngineSnapshot(phase: ConnectionPhase.degraded),
        );
        expect(app.recentRegions, isEmpty);
        await show(
          tester,
          app,
          const EngineSnapshot(
            phase: ConnectionPhase.connected,
            region: RegionStatus(
              targetCountry: 'CA',
              verifiedCountry: 'CA',
              maxAttempts: 5,
              attempts: 1,
              source: 'proton',
            ),
          ),
        );
        expect(app.recentRegions, ['CA']);
      },
    );

    testWidgets(
      'manual selection does not acknowledge the first Smart notice',
      (tester) async {
        final engine = _Engine()..countries = countries;
        final app = await home(
          tester,
          engine,
          region: _custom.withEnabled(false),
        );
        final preferences = await SharedPreferences.getInstance();
        // A previous build could have acknowledged a manual selection.
        await preferences.setBool('exit_region_notice_seen', true);
        expect(app.regionNoticeSeen, isFalse);
        await tester.pumpWidget(
          workflowHost(
            app,
            home: Builder(
              builder: (context) => Scaffold(
                body: TextButton(
                  onPressed: () => Navigator.push<void>(
                    context,
                    MaterialPageRoute(
                      builder: (_) => ExitRegionScreen(controller: app),
                    ),
                  ),
                  child: const Text('Review'),
                ),
              ),
            ),
          ),
        );
        await tester.tap(find.text('Review'));
        await tester.pumpAndSettle();
        await _tap(tester, 'region-manual');
        await _tap(tester, 'region-apply');
        // The page explains every mode; the confirmation of a manual server
        // carries no country disclosure.
        expect(
          find.descendant(
            of: find.ancestor(
              of: _key('region-confirm'),
              matching: find.byType(Dialog),
            ),
            matching: find.textContaining(app.strings.get('region_privacy')),
          ),
          findsNothing,
        );
        expect(_key('region-explainer-details'), findsOneWidget);
        await _tap(tester, 'region-confirm');
        expect(engine.storedProfiles.first.exitRegion, _custom);
        expect(app.regionNoticeSeen, isFalse);
        await tester.pumpWidget(workflowHost(app));
        await tester.pumpAndSettle();
        await _tap(tester, 'home-exit-location');
        await _pickRow(tester, 'exit-region-JP');
        expect(
          find.textContaining(app.strings.get('region_privacy')),
          findsOneWidget,
        );
        await _tap(tester, 'region-confirm');
        expect(app.regionNoticeSeen, isTrue);
        expect(preferences.getBool('exit_region_smart_notice_seen'), isTrue);
      },
    );

    testWidgets(
      'the empty picker distinguishes Proton sign-in from managing sources',
      (tester) async {
        final engine = _Engine()..cold = true;
        final app = await home(tester, engine);
        await _tap(tester, 'home-exit-location');
        expect(
          find.descendant(
            of: _key('exit-region-proton'),
            matching: find.textContaining(app.strings.proton('login')),
          ),
          findsOneWidget,
        );
        expect(find.text(app.strings.get('region_more')), findsOneWidget);
        expect(engine.refreshes, 0);
      },
      variant: TargetPlatformVariant.only(TargetPlatform.macOS),
    );

    testWidgets(
      'verified Smart exits become recent choices and Ctrl+L opens the picker',
      (tester) async {
        final engine = _Engine()..countries = countries;
        final app = await home(tester, engine, region: _auto);
        await show(
          tester,
          app,
          const EngineSnapshot(
            phase: ConnectionPhase.connected,
            region: RegionStatus(
              targetCountry: 'JP',
              attempts: 1,
              maxAttempts: 5,
              verifiedCountry: 'JP',
              source: 'vpngate',
            ),
          ),
        );
        expect(app.recentRegions, ['JP']);
        // A searching or unverified round is never remembered.
        await show(
          tester,
          app,
          const EngineSnapshot(
            phase: ConnectionPhase.connected,
            region: RegionStatus(
              targetCountry: 'DE',
              attempts: 1,
              maxAttempts: 5,
              verifiedCountry: 'US',
            ),
          ),
        );
        expect(app.recentRegions, ['JP']);
        app.sharedNetwork = app.sharedNetwork.copyWith(
          exitRegion: const ExitRegionSettings(country: 'US'),
        );
        await show(tester, app, const EngineSnapshot());
        await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
        await tester.sendKeyEvent(LogicalKeyboardKey.keyL);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
        await tester.pumpAndSettle();
        expect(_key('exit-recent-JP'), findsOneWidget);
        expect(find.text(app.strings.get('region_recent')), findsOneWidget);
        await _tap(tester, 'exit-warp-more');
        expect(find.byType(ExitRegionScreen), findsOneWidget);
        expect(_key('region-current-exit'), findsNothing);
        expect(tester.takeException(), isNull);
      },
      variant: TargetPlatformVariant.only(TargetPlatform.windows),
    );

    testWidgets('a failed region offers another region or the default exit', (
      tester,
    ) async {
      final engine = _Engine()..countries = countries;
      final app = await home(tester, engine, region: _auto);
      app.lastError = app.strings.get('region_wrong_country');
      await show(
        tester,
        app,
        const EngineSnapshot(
          phase: ConnectionPhase.error,
          failure: TransportFailureInfo(
            code: 'CONFIGURATION_INVALID',
            stage: 'connect',
            sanitizedDetail: 'exit_region_wrong_country',
          ),
        ),
      );
      expect(_key('home-error-exit-change'), findsOneWidget);
      expect(_key('home-error-diagnostics'), findsOneWidget);
      await _tap(tester, 'home-error-exit-change');
      expect(_key('exit-region-JP'), findsOneWidget);
      await tester.tap(_key('exit-picker-close'));
      await tester.pumpAndSettle();
      await _tap(tester, 'home-error-region-default');
      // Saved before reconnecting; the requested country is kept for later.
      expect(engine.saved.single.$1.exitRegion, _auto.withEnabled(false));
      expect(engine.saved.single.$2, ['exit_region']);
      expect(engine.calls, contains('retry'));
      expect(tester.takeException(), isNull);
      await app.disconnect();
      await tester.pumpWidget(const SizedBox.shrink());
    });

    test(
      'region status accepts only kinds, country codes and bounded counts',
      () {
        final valid = {
          'searching': true,
          'target_country': 'JP',
          'attempts': 2,
          'max_attempts': 5,
          'deadline_unix_ms': 1800000000000,
          'sources': ['ipv6', 'vpngate'],
          'verified_country': '',
          'source': '',
        };
        final status = RegionStatus.fromMap(valid)!;
        expect(status.searching, isTrue);
        expect(status.deadline!.millisecondsSinceEpoch, 1800000000000);
        expect(RegionStatus.fromMap(status.toMap()), status);
        expect(
          EngineSnapshot.fromMap({
            'phase': 'connected',
            'region': valid,
          }).region,
          status,
        );
        for (final bad in <Map<String, Object?>>[
          {...valid, 'target_country': 'jp'},
          {...valid, 'verified_country': 'Japan'},
          {...valid, 'source': 'gate.example'},
          {...valid, 'attempts': 6},
          {...valid, 'max_attempts': 0},
          {...valid, 'deadline_unix_ms': -1},
          {...valid, 'retry_at_unix_ms': -1},
          {...valid, 'round': -1},
          {...valid, 'refreshing': 'yes'},
          {...valid, 'searching': 'yes'},
          {
            ...valid,
            'sources': ['vpngate', 'vpngate'],
          },
          {
            ...valid,
            'sources': ['198.51.100.7'],
          },
        ]) {
          expect(RegionStatus.fromMap(bad), isNull, reason: '$bad');
        }

        const codec = ControlCodec();
        final region = ControlPayloadWriter()
          ..boolean(1, false)
          ..string(2, 'JP')
          ..unsigned(3, 1)
          ..unsigned(4, 5)
          ..string(6, 'ipv6')
          ..string(6, 'proton')
          ..string(7, 'JP')
          ..string(8, 'proton')
          ..unsigned(9, 3)
          ..unsigned(
            10,
            DateTime.utc(2030, 1, 1, 0, 0, 5).millisecondsSinceEpoch,
          )
          ..boolean(11, false);
        final snapshot = ControlPayloadWriter()
          ..enumeration(1, 3)
          ..message(26, region.takeBytes());
        final response = ControlPayloadWriter()
          ..string(1, 'r1')
          ..message(11, snapshot.takeBytes());
        final decoded = debugDecodeStatusFrame(
          codec.frame(response.takeBytes()),
          'r1',
        ).region!;
        expect(decoded.verifiedCountry, 'JP');
        expect(decoded.source, 'proton');
        expect(decoded.sources, ['ipv6', 'proton']);
        expect(decoded.deadline, isNull);
        expect(decoded.round, 3);
        expect(RegionStatus.fromMap(decoded.toMap()), decoded);
        expect(
          ExitLocationView.progressLabel(
            AppStrings(LocalePreference.english),
            decoded,
            now: DateTime.utc(2030),
          ),
          'DIRECT rules apply · Retrying in 5 s',
        );
        expect(
          ExitLocationView.progressLabel(
            AppStrings(LocalePreference.english),
            const RegionStatus(searching: true, refreshing: true),
          ),
          'Refreshing servers',
        );
        expect(
          ExitLocationView.progressLabel(
            AppStrings(LocalePreference.english),
            RegionStatus(
              searching: true,
              attempts: 0,
              maxAttempts: 5,
              deadline: DateTime.utc(2030, 1, 1, 0, 1, 5),
            ),
            now: DateTime.utc(2030),
          ),
          '1:05 left',
        );
      },
    );

    test(
      'restricted-network exit region settings, capabilities and viaH2Relay round-trip over protobuf',
      () {
        const coverId = '11111111-2222-4333-8444-555555555555';
        const settings = ExitRegionSettings(
          enabled: true,
          country: 'US',
          carrier: RegionCarrierMode.autoH2Fallback,
          nearEdgePin: false,
          greaseProbes: 6,
          coverId: coverId,
        );
        expect(ExitRegionSettings.fromMap(settings.toMap()), settings);
        expect(
          () => ExitRegionSettings.fromMap({
            'enabled': true,
            'country': 'US',
            'grease_probes': 17,
          }),
          throwsFormatException,
        );
        expect(
          () => ExitRegionSettings.fromMap({
            'enabled': true,
            'country': 'US',
            'cover_id': '00000000-0000-0000-0000-000000000000',
          }),
          throwsFormatException,
        );

        const codec = ControlCodec();
        final profile = UsqueProfile.defaultProfile().copyWith(
          exitRegion: settings,
        );
        final encodedProfile = codec.encodeProfile(profile);
        final catalogPayload = ControlPayloadWriter()
          ..message(1, encodedProfile)
          ..string(2, profile.id);
        final catalogResponse = ControlPayloadWriter()
          ..string(1, 'p1')
          ..message(12, catalogPayload.takeBytes());
        final decodedProfile = codec
            .decodeResponse(codec.frame(catalogResponse.takeBytes()), 'p1')
            .profileCatalog!
            .profiles
            .single;
        expect(decodedProfile.exitRegion, settings);

        final region = ControlPayloadWriter()
          ..boolean(1, false)
          ..string(2, 'US')
          ..unsigned(3, 1)
          ..unsigned(4, 5)
          ..string(6, 'proton')
          ..string(7, 'US')
          ..string(8, 'proton')
          ..boolean(14, true);
        final snapshot = ControlPayloadWriter()
          ..enumeration(1, 3)
          ..message(26, region.takeBytes());
        final statusResponse = ControlPayloadWriter()
          ..string(1, 's1')
          ..message(11, snapshot.takeBytes());
        final decodedStatus = debugDecodeStatusFrame(
          codec.frame(statusResponse.takeBytes()),
          's1',
        ).region!;
        expect(decodedStatus.viaH2Relay, isTrue);
        expect(RegionStatus.fromMap(decodedStatus.toMap()), decodedStatus);

        final caps = ControlPayloadWriter()
          ..boolean(71, true)
          ..boolean(79, true);
        final capsResponse = ControlPayloadWriter()
          ..string(1, 'c1')
          ..message(15, caps.takeBytes());
        final decodedCaps = codec
            .decodeResponse(codec.frame(capsResponse.takeBytes()), 'c1')
            .capabilities!;
        expect(decodedCaps.exitRegionRestrictedNetwork, isTrue);
      },
    );

    testWidgets(
      'restricted-network controls gate on capability, manage cover import/remove and render viaH2Relay status',
      (tester) async {
        SharedPreferences.setMockInitialValues({'region_notice_seen': true});
        const restrictedCaps = EngineCapabilities(
          tlsFingerprints: TlsFingerprint.values,
          exitRegion: true,
          exitRegionRestrictedNetwork: true,
          networkSettingsApplication: true,
          automaticEndpoints: true,
          vpnGateTcp: true,
          chainProtonVpn: true,
          protonServerSwitching: true,
        );
        final engine = _Engine()
          ..proton = {'US': 3}
          ..customCapabilities = restrictedCaps
          ..nextCoverFile = RegionCoverFile(
            name: 'warm.hex',
            bytes: Uint8List.fromList([0xde, 0xad, 0xbe, 0xef]),
          );
        final app = await home(
          tester,
          engine,
          region: const ExitRegionSettings(country: 'US'),
        );
        app.engineCapabilities = restrictedCaps;
        await show(
          tester,
          app,
          const EngineSnapshot(
            phase: ConnectionPhase.connected,
            transport: 'h3',
            region: RegionStatus(
              targetCountry: 'US',
              attempts: 1,
              maxAttempts: 5,
              sources: ['proton'],
              verifiedCountry: 'US',
              source: 'proton',
              viaH2Relay: true,
            ),
          ),
        );

        expect(
          ExitLocationView.of(app).detail,
          app.strings.get('region_h2_warp'),
        );

        final pushed = Navigator.of(tester.element(_key('home-exit-location')))
            .push<void>(
              MaterialPageRoute<void>(
                builder: (_) => ExitRegionScreen(controller: app),
              ),
            );
        await tester.pumpAndSettle();

        expect(find.text(app.strings.get('region_h2_warp')), findsOneWidget);
        // Scroll the SubPage first so PageStorage records a double offset,
        // proving ExpansionTile uses its own PageStorageKey without crashing.
        await tester.drag(find.byType(Scrollable).first, const Offset(0, -180));
        await tester.pumpAndSettle();
        final restrictedSection = find.byKey(
          const PageStorageKey<String>('region-restricted-section'),
        );
        expect(restrictedSection, findsOneWidget);
        await tester.ensureVisible(restrictedSection);
        await tester.pumpAndSettle();
        await tester.tap(restrictedSection);
        await tester.pumpAndSettle();

        // Increment GREASE probes to 2 and import a cover file.
        await _tap(tester, 'region-grease-inc');
        await _tap(tester, 'region-grease-inc');
        expect(tester.widget<Text>(_key('region-grease-value')).data, '2');

        await _tap(tester, 'region-cover-import');
        expect(find.textContaining('warm.hex'), findsOneWidget);

        // Switch to Auto HTTP/2 fallback and save.
        await _tap(tester, 'region-carrier-auto-h2');
        await _tap(tester, 'region-apply');
        if (_key('region-confirm').evaluate().isNotEmpty) {
          await _tap(tester, 'region-confirm');
        }
        await pushed;

        final saved = app.activeProfile.exitRegion!;
        expect(saved.carrier, RegionCarrierMode.autoH2Fallback);
        expect(saved.nearEdgePin, isTrue);
        expect(saved.greaseProbes, 2);
        expect(saved.coverId, '11111111-2222-4333-8444-555555555555');

        // When capability is false, restricted-network section stays hidden.
        app.engineCapabilities = _capabilities;
        await tester.pumpWidget(const SizedBox.shrink());
        await tester.pumpWidget(
          workflowHost(app, home: ExitRegionScreen(controller: app)),
        );
        await tester.pumpAndSettle();
        expect(
          find.byKey(const PageStorageKey<String>('region-restricted-section')),
          findsNothing,
        );
      },
    );
  });
}
