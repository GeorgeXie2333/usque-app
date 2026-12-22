import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/core/app_strings.dart';
import 'package:usque/core/chain_exit_presentation.dart';
import 'package:usque/core/chain_strings.dart';
import 'package:usque/core/user_facing_errors.dart';
import 'package:usque/core/usque_theme.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/services/control_codec.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/state/exit_choice.dart';
import 'package:usque/widgets/exit_region.dart';

import 'congestion_control_test.dart' show decodeProfile;
import 'ui_workflow_test.dart' show WorkflowEngine, pumpWorkflow, workflowHost;

const _node = VpnGateSettings(
  enabled: true,
  serverId: 'server',
  configSha256: 'hash',
);
const _country = VpnGateSettings(enabled: true, country: 'JP');
const _region = ExitRegionSettings(country: 'DE');
const _socks = ChainProfileSummary(
  id: 'socks',
  revision: 'r2',
  editRevision: 'e2',
  name: 'Home',
  source: ChainSource.socks5Proxy,
  protocol: 'socks5',
  host: 'proxy.example.com',
  port: 1080,
);

/// Every exit a user can pick, with the mode it must end in.
Map<ExitChoice, ExitMode> _choices(UsqueProfile base) => {
  const DefaultExit(): ExitMode.automatic,
  const RegionExit(_region): ExitMode.smart,
  ChainExit.gate(_country): ExitMode.chain,
  ChainExit.gate(_node): ExitMode.chain,
  ChainExit.profile(base, _socks): ExitMode.chain,
};

int _active(UsqueProfile profile) =>
    (profile.regionEnabled ? 1 : 0) + (profile.chainEnabled ? 1 : 0);

void main() {
  test('every exit replaces every other one and repeats as no change', () {
    final base = UsqueProfile.defaultProfile();
    for (final from in _choices(base).keys) {
      final first = exitChange(base, from).profile;
      for (final MapEntry(key: to, value: mode) in _choices(first).entries) {
        final change = exitChange(first, to);
        expect(exitMode(change.profile), mode, reason: '$from → $to');
        expect(_active(change.profile), mode == ExitMode.automatic ? 0 : 1);
        // The legacy switch agrees with the chain it belongs to.
        expect(
          change.profile.vpnGate.enabled,
          change.profile.chainEnabled &&
              change.profile.chainSource == ChainSource.vpnGate,
        );
        expect(exitChange(change.profile, to).fields, isEmpty);
      }
    }
  });

  test('the default exit keeps retained choices switched off', () {
    final base = UsqueProfile.defaultProfile().copyWith(
      chainExit: const ChainExitSettings(
        enabled: true,
        source: ChainSource.wireguardCustom,
        profileId: 'wg',
        revision: 'r1',
        endpointOverride: ChainEndpoint('192.0.2.9', 51820),
      ),
      vpnGate: _node.copyWith(enabled: false),
      exitRegion: _region.withEnabled(false),
    );
    final change = exitChange(base, const DefaultExit());
    expect(change.fields, ['vpn_gate', 'chain_exit']);
    expect(change.profile.chainExit, base.chainExit!.copyWith(enabled: false));
    expect(change.profile.vpnGate, base.vpnGate);
    expect(change.profile.exitRegion, base.exitRegion);
  });

  test('choosing the retained configuration keeps its server settings', () {
    const saved = ChainExitSettings(
      source: ChainSource.protonVpn,
      profileId: 'proton',
      revision: 'r1',
      protonServerId: 'logical-1',
      endpointOverride: ChainEndpoint('192.0.2.1', 443),
    );
    ChainProfileSummary proton(String id) => ChainProfileSummary(
      id: id,
      revision: 'r2',
      editRevision: 'e',
      name: 'Account',
      source: ChainSource.protonVpn,
      protocol: 'wireguard',
      host: '192.0.2.1',
      port: 443,
    );
    final base = UsqueProfile.defaultProfile().copyWith(chainExit: saved);
    expect(
      ChainExit.profile(base, proton('proton')).chain,
      saved.copyWith(enabled: true, revision: 'r2'),
    );
    expect(
      ChainExit.profile(base, proton('other')).chain,
      const ChainExitSettings(
        enabled: true,
        source: ChainSource.protonVpn,
        profileId: 'other',
        revision: 'r2',
      ),
    );
  });

  test('edge DNS ends with the proxy that resolves it', () {
    final base = UsqueProfile.defaultProfile().copyWith(
      proxy: const ProxySettings(dnsMode: ProxyDnsMode.edgeResolved),
      chainExit: const ChainExitSettings(
        enabled: true,
        source: ChainSource.socks5Proxy,
        profileId: 'socks',
        revision: 'r2',
      ),
    );
    for (final next in [const DefaultExit(), ChainExit.gate(_country)]) {
      final change = exitChange(base, next);
      expect(change.profile.proxy.dnsMode, ProxyDnsMode.remote);
      expect(change.fields, contains('proxy.dns_mode'));
    }
    // A region only replaces the mode while it is active, and L4 resolves
    // names at the server without a chain.
    final region = exitChange(base, const RegionExit(_region));
    expect(region.fields, isNot(contains('proxy.dns_mode')));
    final l4 = exitChange(
      base.copyWith(dataPlane: DataPlaneMode.l4Proxy),
      const DefaultExit(),
    );
    expect(l4.profile.proxy.dnsMode, ProxyDnsMode.edgeResolved);
    // Leaving that region for the default exit cannot bring the proxy back.
    final left = exitChange(region.profile, const DefaultExit());
    expect(left.fields, ['exit_region', 'proxy.dns_mode']);
    expect(left.profile.chainEnabled, isFalse);
  });

  test('a VPN Gate country survives storage and the control protocol', () {
    expect(_country.configured, isTrue);
    expect(_country.hasSelection, isFalse);
    expect(const VpnGateSettings().configured, isFalse);
    expect(VpnGateSettings.fromMap(_country.toMap()), _country);
    expect(_node.toMap(), isNot(contains('country')));
    const server = VpnGateServer(
      id: 'other',
      ip: '192.0.2.1',
      hostname: 'node',
      configSha256: 'sha',
    );
    expect(_country.copyWith(server: server).country, isEmpty);
    expect(_node.copyWith(country: 'KR').hasSelection, isFalse);
    expect(_country.copyWith(enabled: false).country, 'JP');

    final profile = exitChange(
      UsqueProfile.defaultProfile(),
      ChainExit.gate(_country),
    ).profile;
    final decoded = decodeProfile(const ControlCodec().encodeProfile(profile));
    expect(decoded.vpnGate, _country);
    expect(decoded.chainSource, ChainSource.vpnGate);
    expect(
      ChainExitPresentation.of(
        profile: profile,
        snapshot: const EngineSnapshot(),
      ).selection,
      const ChainSelection(country: 'JP'),
    );
  });

  test('an exhausted country suggests another choice in either error path', () {
    final s = AppStrings(LocalePreference.english);
    expect(
      userFacingFailure(s, sanitizedDetail: 'vpn_gate_no_nodes'),
      s.get('exit_gate_no_nodes'),
    );
    for (final (failure, key) in const [
      ('no_nodes', 'exit_gate_no_nodes'),
      ('directory_unavailable', 'gate_fetch_error'),
    ]) {
      expect(
        userFacingConnectionFailure(
          s,
          EngineSnapshot(
            phase: ConnectionPhase.error,
            chainExit: ChainExitStatus(
              stage: 'error',
              failure: failure,
              failureSource: 'local',
            ),
          ),
        ),
        s.get(key),
      );
    }
  });

  test('a node that never connected is named instead of WARP', () {
    final s = AppStrings(LocalePreference.english);
    expect(
      userFacingConnectionFailure(
        s,
        const EngineSnapshot(
          phase: ConnectionPhase.error,
          errorCode: 'PACKET_RECEIVE_FAILED',
          chainExit: ChainExitStatus(
            stage: 'error',
            failure: 'unreachable',
            failureSource: 'proxy_node',
            warpStage: 'disconnected',
          ),
        ),
      ),
      s.chain('node_error'),
    );
  });

  for (final (size, sheet) in const [
    (Size(390, 844), true),
    (Size(320, 480), true),
    (Size(1280, 900), false),
  ]) {
    testWidgets('the first country exit is explained in full at $size', (
      tester,
    ) async {
      final s = AppStrings(LocalePreference.english);
      tester.view
        ..devicePixelRatio = 1
        ..physicalSize = size;
      addTearDown(tester.view.reset);
      late BuildContext page;
      await tester.pumpWidget(
        MaterialApp(
          theme: UsqueTheme.light(),
          home: Builder(
            builder: (context) {
              page = context;
              return const Scaffold();
            },
          ),
        ),
      );
      Future<bool> ask() => confirmExitChange(page, s, '', explainSmart: true);
      final confirm = find.byKey(const ValueKey('region-confirm'));

      final accepted = ask();
      await tester.pumpAndSettle();
      expect(find.byType(BottomSheet), sheet ? findsOneWidget : findsNothing);
      expect(
        find.byKey(const ValueKey('region-explainer-details')),
        findsOneWidget,
      );
      // Both answers stay in reach while a small screen scrolls the text.
      await tester.scrollUntilVisible(
        find.text(s.get('region_privacy')),
        80,
        scrollable: find.byType(Scrollable).last,
      );
      expect(tester.getRect(confirm).bottom, lessThanOrEqualTo(size.height));
      await tester.tap(confirm);
      await tester.pumpAndSettle();
      expect(await accepted, isTrue);

      final cancelled = ask();
      await tester.pumpAndSettle();
      await tester.tap(find.text(s.get('cancel')));
      await tester.pumpAndSettle();
      expect(await cancelled, isFalse);
      expect(tester.takeException(), isNull);
    });
  }

  testWidgets('the first chain exit explains the node operator once', (
    tester,
  ) async {
    SharedPreferences.setMockInitialValues({'update_checks_enabled': false});
    final engine = WorkflowEngine();
    final app = await pumpWorkflow(tester, engine);
    app
      ..initialized = true
      ..engineCapabilities = const EngineCapabilities(
        tlsFingerprints: TlsFingerprint.values,
        networkSettingsApplication: true,
        automaticEndpoints: true,
        chainProfileImport: true,
      );
    await tester.pumpAndSettle();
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
    final notice = find.text(app.strings.get('exit_chain_notice'));
    Future<bool> apply(ExitChoice choice) async {
      final result = applyExitChoice(page, app, choice);
      await tester.pumpAndSettle();
      if (notice.evaluate().isNotEmpty) return false;
      return result;
    }

    ChainExit socks(AppController app) =>
        ChainExit.profile(app.activeProfile, _socks);
    // WARP via WireGuard never leaves Cloudflare.
    expect(
      await apply(
        const ChainExit(
          ChainExitSettings(
            enabled: true,
            source: ChainSource.warpWireguard,
            profileId: 'warp',
            revision: 'r',
          ),
        ),
      ),
      isTrue,
    );
    expect(await apply(const DefaultExit()), isTrue);

    expect(await apply(socks(app)), isFalse);
    await tester.tap(find.text(app.strings.get('cancel')));
    await tester.pumpAndSettle();
    expect(app.activeProfile.chainEnabled, isFalse);
    expect(app.chainNoticeSeen, isFalse);

    expect(await apply(socks(app)), isFalse);
    await tester.tap(find.byKey(const ValueKey('region-confirm')));
    await tester.pumpAndSettle();
    expect(app.activeProfile.chainEnabled, isTrue);
    expect(app.chainNoticeSeen, isTrue);

    expect(await apply(const DefaultExit()), isTrue);
    expect(await apply(socks(app)), isTrue);
    // Tapping the exit in use changes nothing.
    final saves = engine.writes;
    expect(await apply(socks(app)), isFalse);
    expect(engine.writes, saves);
  });
}
