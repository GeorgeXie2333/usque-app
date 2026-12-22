import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/chain_proxy_screen.dart';
import 'package:usque/state/scenario_gate_leases.dart';
import 'package:usque/widgets/vpn_gate_summary.dart';

import 'ui_workflow_test.dart' show workflowHost;
import 'vpngate_test.dart' show GateEngine, host, server, showGateControl;

class _CountryEngine extends GateEngine {
  List<VpnGateCountry> countries = const [
    VpnGateCountry(code: 'KR', count: 20, verifiedCount: 11),
    VpnGateCountry(code: 'JP', count: 40, verifiedCount: 21),
    // Never offered: nothing there passed a recent test.
    VpnGateCountry(code: 'DE', count: 3),
  ];

  @override
  Future<EngineCapabilities?> getCapabilities() async =>
      const EngineCapabilities(
        tlsFingerprints: TlsFingerprint.values,
        automaticEndpoints: true,
        vpnGateTcp: true,
        vpnGatePoolFavorites: true,
        vpnGateCountry: true,
        networkSettingsApplication: true,
      );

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
    servers: statusOnly ? const [] : const [server],
    // As the engine reports them: favorites carry no current results.
    countries: [
      for (final country in countries)
        VpnGateCountry(
          code: country.code,
          count: country.count,
          verifiedCount: favoritesOnly ? 0 : country.verifiedCount,
        ),
    ],
    total: 1,
    fetchedAt: DateTime.now(),
    refreshStage: 'complete',
    nodeProgress: nodeProgress,
  );
}

Finder _key(String key) => find.byKey(ValueKey(key));

Future<void> _tap(WidgetTester tester, String key) async {
  await showGateControl(tester, _key(key));
  await tester.tap(_key(key));
  await tester.pumpAndSettle();
}

VpnGateSelectionBar _bar(WidgetTester tester) =>
    tester.widget<VpnGateSelectionBar>(find.byType(VpnGateSelectionBar));

void main() {
  testWidgets('a country is saved without preparing a node', (tester) async {
    for (final (size, scale) in const [
      (Size(980, 1000), 1.0),
      (Size(390, 844), 2.0),
    ]) {
      final engine = _CountryEngine();
      final app = await host(tester, engine, size: size, scale: scale);
      // Countries come first, most tested nodes on top.
      expect(_key('vpn-gate-country-DE'), findsNothing);
      await showGateControl(tester, _key('vpn-gate-country-KR'));
      expect(
        tester.getTopLeft(_key('vpn-gate-country-JP')).dy,
        lessThan(tester.getTopLeft(_key('vpn-gate-country-KR')).dy),
      );
      await _tap(tester, 'vpn-gate-country-JP');
      expect(_bar(tester).draft.country, 'JP');
      expect(find.byType(VpnGateCountryIdentity), findsOneWidget);
      await tester.tap(_key('vpn-gate-apply'));
      await tester.pumpAndSettle();
      expect(engine.nodeRequests, isEmpty);
      expect(engine.fields, ['vpn_gate', 'chain_exit']);
      expect(
        app.activeProfile.vpnGate,
        const VpnGateSettings(enabled: true, country: 'JP'),
      );
      expect(app.activeProfile.chainEnabled, isTrue);
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox.shrink());
    }
  });

  testWidgets('a pinned node replaces the country and the reverse', (
    tester,
  ) async {
    final engine = _CountryEngine();
    final app = await host(tester, engine);
    await _tap(tester, 'vpn-gate-country-JP');
    await tester.tap(_key('vpn-gate-apply'));
    await tester.pumpAndSettle();

    await tester.tap(
      find.descendant(
        of: _key('vpn-gate-mode'),
        matching: find.text(app.strings.get('region_mode_manual')),
      ),
    );
    await tester.pumpAndSettle();
    expect(_key('vpn-gate-country-JP'), findsNothing);
    // Opening the other list is not an edit.
    expect(app.activeProfile.vpnGate.country, 'JP');
    await _tap(tester, 'vpn-gate-node-${server.id}');
    await tester.tap(_key('vpn-gate-apply'));
    await tester.pumpAndSettle();
    expect(engine.nodeRequests.first.action, 'prepare');
    expect(app.activeProfile.vpnGate.country, isEmpty);
    expect(app.activeProfile.vpnGate.serverId, server.id);

    // A pinned node opens its own list next time.
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpWidget(
      workflowHost(app, home: ChainProxyScreen(controller: app)),
    );
    await tester.pumpAndSettle();
    expect(_key('vpn-gate-country-JP'), findsNothing);
    expect(_key('vpn-gate-node-${server.id}'), findsOneWidget);
  });

  testWidgets('countries return after looking at favorites', (tester) async {
    final app = await host(tester, _CountryEngine());
    Future<void> show(String mode) async {
      await tester.tap(
        find.descendant(
          of: _key('vpn-gate-mode'),
          matching: find.text(app.strings.get(mode)),
        ),
      );
      await tester.pumpAndSettle();
    }

    await show('region_mode_manual');
    final favorites = find.textContaining(app.strings.get('gate_favorites'));
    await tester.ensureVisible(favorites.first);
    await tester.tap(favorites.first);
    await tester.pumpAndSettle();
    await show('region_mode_smart');
    await showGateControl(tester, _key('vpn-gate-country-JP'));
    expect(_key('vpn-gate-country-KR'), findsOneWidget);
  });

  testWidgets('a saved country stays selectable after leaving the list', (
    tester,
  ) async {
    final engine = _CountryEngine()
      ..countries = const [
        VpnGateCountry(code: 'KR', count: 20, verifiedCount: 11),
      ];
    engine.storedProfiles[0] = engine.storedProfiles[0].copyWith(
      vpnGate: const VpnGateSettings(country: 'FR'),
    );
    final app = await host(tester, engine);
    await showGateControl(tester, _key('vpn-gate-country-FR'));
    expect(
      find.descendant(
        of: _key('vpn-gate-country-FR'),
        matching: find.text(app.strings.get('region_none_now')),
      ),
      findsOneWidget,
    );
    await _tap(tester, 'vpn-gate-country-KR');
    expect(_bar(tester).draft.country, 'KR');
    expect(_key('vpn-gate-country-FR'), findsNothing);
  });

  testWidgets('a scene keeps a country without a configuration lease', (
    tester,
  ) async {
    final engine = _CountryEngine();
    final app = await host(tester, engine);
    UsqueProfile? result;
    ScenarioGateLease? lease;
    var leaseReports = 0;
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpWidget(
      workflowHost(
        app,
        home: ChainProxyScreen(
          controller: app,
          draftProfile: app.activeProfile,
          onDraftGateLease: (value) {
            leaseReports++;
            lease = value;
          },
          onDraftSelected: (value) => result = value,
        ),
      ),
    );
    await tester.pumpAndSettle();
    await _tap(tester, 'vpn-gate-country-JP');
    await tester.tap(_key('vpn-gate-apply'));
    await tester.pumpAndSettle();
    expect(result!.vpnGate.country, 'JP');
    expect(result!.chainSource, ChainSource.vpnGate);
    expect((leaseReports, lease), (1, null));
    expect(engine.nodeRequests, isEmpty);
    expect(engine.saves, 0);
  });

  testWidgets('a region helper is always one known server', (tester) async {
    final engine = _CountryEngine();
    final app = await host(tester, engine);
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpWidget(
      workflowHost(
        app,
        home: ChainProxyScreen(
          controller: app,
          regionHelper: true,
          draftProfile: app.activeProfile.copyWith(
            chainExit: const ChainExitSettings(
              enabled: true,
              source: ChainSource.vpnGate,
            ),
          ),
          onDraftSelected: (_) {},
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(_key('vpn-gate-mode'), findsNothing);
    expect(_key('vpn-gate-country-JP'), findsNothing);
  });

  testWidgets('an older engine keeps the server list only', (tester) async {
    await host(tester, GateEngine());
    expect(_key('vpn-gate-mode'), findsNothing);
  });
}
