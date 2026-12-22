import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/core/chain_strings.dart';
import 'package:usque/core/proton_strings.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/chain_proxy_screen.dart';
import 'package:usque/screens/exit_region_screen.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/widgets/exit_picker.dart';

import 'ui_workflow_test.dart' show WorkflowEngine, pumpWorkflow, workflowHost;

const _server = VpnGateServer(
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
  name: 'Home',
  source: ChainSource.wireguardCustom,
  protocol: 'wireguard',
  host: '192.0.2.2',
  port: 51820,
);
const _proton = ChainProfileSummary(
  id: 'proton',
  revision: 'r1',
  editRevision: 'e1',
  name: 'Account',
  source: ChainSource.protonVpn,
  protocol: 'wireguard',
  host: '192.0.2.1',
  port: 443,
);

const _udpServer = VpnGateServer(
  id: 'v1:node',
  ip: '203.0.113.7',
  hostname: 'node',
  configSha256: 'sha',
  countryCode: 'JP',
  protocol: 'udp',
);
const _warp = ChainProfileSummary(
  id: 'warp',
  revision: 'r1',
  editRevision: 'e1',
  name: 'Second WARP',
  source: ChainSource.warpWireguard,
  protocol: 'wireguard',
  host: '192.0.2.3',
  port: 2408,
);

class _Engine extends WorkflowEngine
    implements VpnGateClient, ChainProfileClient, ProtonVpnClient {
  List<ChainProfileSummary> library = const [_proton, _wireguard];
  Map<String, Object?>? libraryError;
  bool downloaded = true;
  bool protonNeedsLogin = false;
  bool protonListFails = false;

  /// Servers of the Proton account as (ID, name, country, city).
  List<(String, String, String, String)> protonServers = const [
    ('us1', 'US-FREE#1', 'US', 'New York'),
    ('jp1', 'JP-FREE#1', 'JP', 'Tokyo'),
    ('jp2', 'JP-FREE#2', 'JP', 'Osaka'),
  ];
  VpnGateServer? saved;
  int refreshes = 0;
  final nodeRequests = <VpnGateNodeRequest>[];
  String? rejection;

  @override
  Future<NetworkSettingsState> saveNetworkSettings(
    String operationId,
    String accountId,
    UsqueProfile values,
    List<String> changedFields,
  ) async {
    if (rejection case final code?) throw EngineException(code, '');
    return super.saveNetworkSettings(
      operationId,
      accountId,
      values,
      changedFields,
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
  }) async => VpnGateDirectory(
    countries: [
      if (downloaded) ...const [
        VpnGateCountry(code: 'KR', count: 90, verifiedCount: 52),
        VpnGateCountry(code: 'JP', count: 80, verifiedCount: 42),
        VpnGateCountry(code: 'DE', count: 3),
      ],
    ],
    fetchedAt: downloaded ? DateTime.now() : null,
    savedServer: saved,
    refreshStage: 'complete',
  );

  @override
  Future<void> refreshVpnGate({bool cancel = false}) async {
    refreshes++;
    downloaded = true;
  }

  @override
  Future<void> vpnGateNode(VpnGateNodeRequest request) async =>
      nodeRequests.add(request);

  @override
  Future<List<ChainConfigurationFile>> pickChainConfigurations() async => [];

  @override
  Future<ChainProfileResult> chainProfile(Map<String, Object?> request) async =>
      ChainProfileResult(profiles: library, error: libraryError);

  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async => ProtonVpnResult(
    metadata: {
      if (command['action'] == 'servers') ...{
        if (protonListFails) 'error': 'invalid_request',
        'server_total': protonServers.length,
        'server_revision': 'r1',
        'server_offset': 0,
        'servers': [
          for (final (id, name, country, city) in protonServers)
            {'id': id, 'name': name, 'country': country, 'city': city},
        ],
      },
      'region_counts': <String, Object?>{},
      'profiles': [
        {
          'id': 'proton',
          'name': 'Account',
          'needs_login': protonNeedsLogin,
          'server_id': null,
          'node_name': '',
          'server_count': protonServers.length,
          'related_ids': ['proton'],
        },
      ],
    },
  );
}

EngineCapabilities _capabilities({bool region = true, bool chain = true}) =>
    EngineCapabilities(
      tlsFingerprints: TlsFingerprint.values,
      networkSettingsApplication: true,
      automaticEndpoints: true,
      l4Tcp: true,
      exitRegion: region,
      vpnGateTcp: chain,
      vpnGateCountry: chain,
      chainProfileImport: chain,
      chainWireguard: chain,
      chainWarpWireguard: chain,
      chainProtonVpn: chain,
      protonServerSwitching: chain,
    );

Finder _key(String key) => find.byKey(ValueKey(key));

Future<void> _tap(WidgetTester tester, String key) async {
  await tester.ensureVisible(_key(key));
  await tester.pumpAndSettle();
  await tester.tap(_key(key));
  await tester.pumpAndSettle();
}

ListTile _tile(WidgetTester tester, String key) => tester.widget<ListTile>(
  find.descendant(of: _key(key), matching: find.byType(ListTile)),
);

Future<(AppController, Future<void> Function())> _open(
  WidgetTester tester,
  _Engine engine, {
  EngineCapabilities? capabilities,
  UsqueProfile Function(UsqueProfile profile)? profile,
  EngineSnapshot snapshot = const EngineSnapshot(),
  Size size = const Size(1280, 900),
}) async {
  SharedPreferences.setMockInitialValues({'update_checks_enabled': false});
  final app = await pumpWorkflow(tester, engine, size: size);
  if (profile != null) {
    engine.storedProfiles = engine.storedProfiles.map(profile).toList();
  }
  app
    ..engineCapabilities = capabilities ?? _capabilities()
    ..initialized = true;
  await tester.pumpAndSettle();
  if (profile != null) app.sharedNetwork = profile(app.sharedNetwork);
  app.snapshot = snapshot;
  Future<void> open() async {
    await tester.pumpWidget(const SizedBox.shrink());
    late BuildContext page;
    await tester.pumpWidget(
      workflowHost(
        app,
        home: Builder(
          builder: (context) {
            page = context;
            return const Scaffold();
          },
        ),
      ),
    );
    showExitPicker(page, app).ignore();
    await tester.pumpAndSettle();
  }

  await open();
  return (app, open);
}

UsqueProfile _gateCountry(UsqueProfile profile) => profile.copyWith(
  vpnGate: const VpnGateSettings(enabled: true, country: 'JP'),
  chainExit: const ChainExitSettings(
    enabled: true,
    source: ChainSource.vpnGate,
  ),
);

void main() {
  for (final size in const [Size(1280, 900), Size(390, 844)]) {
    testWidgets('one tap moves between WARP and a VPN Gate country ($size)', (
      tester,
    ) async {
      final engine = _Engine();
      final (app, open) = await _open(tester, engine, size: size);
      expect(_tile(tester, 'exit-default').selected, isTrue);
      expect(_key('exit-gate-JP'), findsNothing);

      await _tap(tester, 'exit-side-chain');
      // A country whose nodes all failed their test is not offered.
      expect(_key('exit-gate-DE'), findsNothing);
      await _tap(tester, 'exit-gate-JP');
      expect(find.text(app.strings.get('exit_chain_notice')), findsOneWidget);
      await _tap(tester, 'region-confirm');
      expect(
        engine.storedProfiles.first.vpnGate,
        const VpnGateSettings(enabled: true, country: 'JP'),
      );
      expect(engine.storedProfiles.first.chainEnabled, isTrue);
      expect(engine.nodeRequests, isEmpty);

      // It opens where the exit in use is, listed first.
      await open();
      expect(_tile(tester, 'exit-gate-JP').selected, isTrue);
      expect(
        tester.getTopLeft(_key('exit-gate-JP')).dy,
        lessThan(tester.getTopLeft(_key('exit-gate-KR')).dy),
      );
      // The next country needs no second explanation.
      await _tap(tester, 'exit-gate-KR');
      expect(_key('region-confirm'), findsNothing);
      expect(engine.storedProfiles.first.vpnGate.country, 'KR');

      await open();
      await _tap(tester, 'exit-side-warp');
      await _tap(tester, 'exit-default');
      expect(_key('region-confirm'), findsNothing);
      expect(engine.storedProfiles.first.chainEnabled, isFalse);
      expect(engine.storedProfiles.first.vpnGate.country, 'KR');
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets('a saved configuration is applied from the picker', (
    tester,
  ) async {
    final engine = _Engine();
    final (app, open) = await _open(tester, engine, profile: _gateCountry);
    await _tap(tester, 'exit-chain-wg');
    expect(_key('region-confirm'), findsNothing);
    final exit = engine.storedProfiles.first.chainExit!;
    expect(
      (exit.source, exit.profileId, exit.revision, exit.enabled),
      (ChainSource.wireguardCustom, 'wg', 'r1', true),
    );
    expect(engine.storedProfiles.first.vpnGate.enabled, isFalse);
    await open();
    expect(_tile(tester, 'exit-chain-wg').selected, isTrue);
    expect(_tile(tester, 'exit-gate-JP').selected, isFalse);
    expect(app.activeProfile.chainSource, ChainSource.wireguardCustom);
  });

  for (final size in const [Size(1280, 900), Size(390, 844)]) {
    testWidgets('a Proton server is one search or country away ($size)', (
      tester,
    ) async {
      final engine = _Engine();
      final (app, open) = await _open(
        tester,
        engine,
        profile: _gateCountry,
        size: size,
      );
      final automatic = app.strings.proton('automatic_server');
      Finder row(String text) => find.descendant(
        of: _key('exit-proton-servers-proton'),
        matching: find.text(text),
      );
      expect(row(automatic), findsOneWidget);
      await _tap(tester, 'exit-proton-servers-proton');
      expect(_key('exit-chain-wg'), findsNothing);
      expect(_tile(tester, 'exit-proton-automatic').selected, isTrue);
      expect(_key('exit-proton-server-jp2'), findsNothing);
      await _tap(tester, 'exit-proton-country-JP');
      expect(_key('exit-proton-server-us1'), findsNothing);
      await _tap(tester, 'exit-proton-server-jp2');
      ChainExitSettings saved() => engine.storedProfiles.first.chainExit!;
      expect(
        (saved().source, saved().profileId, saved().protonServerId),
        (ChainSource.protonVpn, 'proton', 'jp2'),
      );
      expect(app.activeProfile.chainEnabled, isTrue);

      // The row names the choice, and its country is open on return.
      await open();
      expect(_tile(tester, 'exit-chain-proton').selected, isTrue);
      expect(row('JP-FREE#2'), findsOneWidget);
      await _tap(tester, 'exit-proton-servers-proton');
      expect(_tile(tester, 'exit-proton-server-jp2').selected, isTrue);
      await tester.enterText(_key('exit-proton-search'), 'york');
      await tester.pumpAndSettle();
      expect(_key('exit-proton-server-jp2'), findsNothing);
      await _tap(tester, 'exit-proton-server-us1');
      expect(saved().protonServerId, 'us1');

      // Automatic replaces a server instead of restoring an older one.
      await open();
      await _tap(tester, 'exit-proton-servers-proton');
      await _tap(tester, 'exit-proton-automatic');
      expect(saved().protonServerId, '');
      await open();
      expect(row(automatic), findsOneWidget);
    });
  }

  testWidgets('back leaves the Proton servers before the picker', (
    tester,
  ) async {
    final engine = _Engine();
    await _open(tester, engine, profile: _gateCountry);
    for (final back in [
      () => _tap(tester, 'exit-proton-back'),
      () async {
        await tester.binding.handlePopRoute();
        await tester.pumpAndSettle();
      },
    ]) {
      await _tap(tester, 'exit-proton-servers-proton');
      expect(_key('exit-proton-automatic'), findsOneWidget);
      await back();
      expect(_key('exit-chain-proton'), findsOneWidget);
    }
    expect(engine.writes, 0);
  });

  testWidgets('Proton servers that cannot be offered say why', (tester) async {
    final engine = _Engine()..protonListFails = true;
    final (app, open) = await _open(tester, engine, profile: _gateCountry);
    await _tap(tester, 'exit-proton-servers-proton');
    expect(find.text(app.strings.proton('invalid_directory')), findsOneWidget);
    expect(_tile(tester, 'exit-proton-automatic').enabled, isTrue);

    // Without a saved list the editor loads it first.
    engine.protonServers = const [];
    await open();
    await _tap(tester, 'exit-proton-servers-proton');
    expect(find.byType(ChainProxyScreen), findsOneWidget);

    engine.protonNeedsLogin = true;
    await open();
    expect(_tile(tester, 'exit-chain-proton').enabled, isFalse);
    await tester.tap(_key('exit-proton-servers-proton'), warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(_key('exit-proton-automatic'), findsNothing);
    expect(engine.writes, 0);
  });

  testWidgets('a pinned node keeps its own row until a country replaces it', (
    tester,
  ) async {
    final engine = _Engine()..saved = _server;
    final (_, open) = await _open(
      tester,
      engine,
      profile: (profile) => profile.copyWith(
        vpnGate: const VpnGateSettings().copyWith(server: _server),
        chainExit: const ChainExitSettings(source: ChainSource.vpnGate),
      ),
    );
    await _tap(tester, 'exit-side-chain');
    expect(find.text('JP · 203.0.113.7'), findsOneWidget);
    await _tap(tester, 'exit-gate-node');
    await _tap(tester, 'region-confirm');
    expect(engine.storedProfiles.first.vpnGate.serverId, _server.id);
    expect(engine.storedProfiles.first.chainEnabled, isTrue);
    await open();
    expect(_tile(tester, 'exit-gate-node').selected, isTrue);
    await _tap(tester, 'exit-gate-KR');
    engine.saved = null;
    await open();
    expect(_key('exit-gate-node'), findsNothing);
  });

  testWidgets('limits are named on the row they block', (tester) async {
    final engine = _Engine()..protonNeedsLogin = true;
    final (app, _) = await _open(
      tester,
      engine,
      profile: (profile) => profile.copyWith(dataPlane: DataPlaneMode.l4Proxy),
    );
    await _tap(tester, 'exit-side-chain');
    for (final (key, reason) in [
      ('exit-chain-wg', app.strings.chain('requires_connect_ip')),
      ('exit-chain-proton', app.strings.proton('needs_login')),
    ]) {
      expect(_tile(tester, key).enabled, isFalse);
      expect(
        find.descendant(of: _key(key), matching: find.textContaining(reason)),
        findsOneWidget,
      );
    }
    expect(_tile(tester, 'exit-gate-JP').enabled, isTrue);
  });

  testWidgets('a pinned UDP server is blocked with the L4 data plane', (
    tester,
  ) async {
    final engine = _Engine()..saved = _udpServer;
    final (app, _) = await _open(
      tester,
      engine,
      profile: (profile) => profile.copyWith(
        dataPlane: DataPlaneMode.l4Proxy,
        vpnGate: const VpnGateSettings().copyWith(server: _udpServer),
        chainExit: const ChainExitSettings(source: ChainSource.vpnGate),
      ),
    );
    await _tap(tester, 'exit-side-chain');
    expect(_tile(tester, 'exit-gate-node').enabled, isFalse);
    expect(
      find.descendant(
        of: _key('exit-gate-node'),
        matching: find.textContaining(app.strings.chain('requires_connect_ip')),
      ),
      findsOneWidget,
    );
  });

  testWidgets('a rejected choice says so where it was made', (tester) async {
    final engine = _Engine()..rejection = 'VPN_GATE_SELECTION_STALE';
    final (app, _) = await _open(
      tester,
      engine,
      profile: _gateCountry,
      size: const Size(390, 844),
    );
    await _tap(tester, 'exit-gate-KR');
    expect(app.activeProfile.vpnGate.country, 'JP');
    expect(find.byType(SnackBar), findsOneWidget);
    expect(find.text(app.strings.get('settings_save_failed')), findsOneWidget);
  });

  testWidgets('another chain in between keeps a configuration as it was set', (
    tester,
  ) async {
    const customized = ChainExitSettings(
      enabled: true,
      source: ChainSource.warpWireguard,
      profileId: 'warp',
      revision: 'r0',
      endpointOverride: ChainEndpoint('198.51.100.9', 500),
    );
    final engine = _Engine()..library = const [_warp, _wireguard];
    final (app, open) = await _open(
      tester,
      engine,
      profile: (profile) => profile.copyWith(chainExit: customized),
    );
    await _tap(tester, 'exit-gate-JP');
    await open();
    await _tap(tester, 'exit-chain-wg');
    expect(app.rememberedChain('wg'), isNull);
    await open();
    await _tap(tester, 'exit-chain-warp');
    expect(
      engine.storedProfiles.first.chainExit,
      customized.copyWith(revision: 'r1'),
    );
    // The settings hold it again; removing the endpoint there is final.
    expect(app.rememberedChain('warp'), isNull);
  });

  testWidgets('missing sources offer the one step that adds them', (
    tester,
  ) async {
    final engine = _Engine()
      ..library = const []
      ..downloaded = false;
    final (app, open) = await _open(tester, engine);
    await _tap(tester, 'exit-side-chain');
    expect(engine.refreshes, 0);
    await _tap(tester, 'exit-gate-download');
    expect(engine.refreshes, 1);
    expect(_key('exit-gate-JP'), findsOneWidget);
    await _tap(tester, 'exit-chain-add');
    expect(find.byType(ChainProxyScreen), findsOneWidget);

    engine.libraryError = {'reason': 'secure_storage_failed'};
    await open();
    await _tap(tester, 'exit-side-chain');
    expect(
      find.text(app.strings.chain('secure_storage_failed')),
      findsOneWidget,
    );
    // A locked library never hides the other exits.
    expect(_tile(tester, 'exit-gate-JP').enabled, isTrue);
    await _tap(tester, 'exit-chain-manage');
    expect(find.byType(ChainProxyScreen), findsOneWidget);
    await open();
    await _tap(tester, 'exit-warp-more');
    expect(find.byType(ExitRegionScreen), findsOneWidget);
  });

  testWidgets('each side stands alone when the engine lacks the other', (
    tester,
  ) async {
    final engine = _Engine();
    final (app, open) = await _open(
      tester,
      engine,
      capabilities: _capabilities(region: false),
      profile: _gateCountry,
    );
    await _tap(tester, 'exit-side-warp');
    expect(_key('exit-region-JP'), findsNothing);
    expect(_key('exit-warp-more'), findsNothing);
    await _tap(tester, 'exit-default');
    expect(engine.storedProfiles.first.chainEnabled, isFalse);

    app.engineCapabilities = _capabilities(chain: false);
    await open();
    expect(_key('exit-region-JP'), findsOneWidget);
    app.engineCapabilities = _capabilities(region: false, chain: false);
    await open();
    expect(_key('exit-picker-side'), findsNothing);
  });

  testWidgets('nothing can be chosen while the connection changes', (
    tester,
  ) async {
    final engine = _Engine();
    await _open(
      tester,
      engine,
      profile: _gateCountry,
      snapshot: const EngineSnapshot(phase: ConnectionPhase.connectingH3),
    );
    expect(_key('exit-picker-locked'), findsOneWidget);
    expect(_key('exit-picker-note'), findsNothing);
    final writes = engine.writes;
    await tester.tap(_key('exit-gate-KR'), warnIfMissed: false);
    await tester.tap(_key('exit-chain-wg'), warnIfMissed: false);
    await tester.pumpAndSettle();
    expect(engine.writes, writes);
    expect(_tile(tester, 'exit-gate-JP').selected, isTrue);
  });
}
