import 'dart:ffi' show Abi;
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_localizations/flutter_localizations.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/core/usque_theme.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/chain_proxy_screen.dart';
import 'package:usque/screens/exit_region_screen.dart';
import 'package:usque/screens/shell_screen.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/widgets/usque_logo.dart';

import 'support/linux_golden_support.dart';
import 'ui_workflow_test.dart' show WorkflowEngine;

const _capabilities = EngineCapabilities(
  tlsFingerprints: TlsFingerprint.values,
  exitRegion: true,
  networkSettingsApplication: true,
  automaticEndpoints: true,
  vpnGateTcp: true,
  vpnGateCountry: true,
  vpnGatePoolFavorites: true,
  chainProfileImport: true,
  chainWireguard: true,
  chainProtonVpn: true,
  protonServerSwitching: true,
);
const _node = VpnGateServer(
  id: 'v1:node',
  ip: '203.0.113.7',
  hostname: 'public-vpn-7',
  configSha256: 'sha',
  countryCode: 'JP',
  countryName: 'Japan',
  protocol: 'tcp',
);

/// A fixed public inventory. No helper is contacted and nothing is refreshed.
class _RegionGoldenEngine extends WorkflowEngine
    implements VpnGateClient, ChainProfileClient, ProtonVpnClient {
  static const _servers = [
    ('us1', 'US-FREE#12', 'US', 'New York'),
    ('us2', 'US-FREE#31', 'US', 'Los Angeles'),
    ('jp1', 'JP-FREE#3', 'JP', 'Tokyo'),
    ('jp2', 'JP-FREE#8', 'JP', 'Osaka'),
    ('jp3', 'JP-FREE#21', 'JP', 'Tokyo'),
    ('de1', 'DE-FREE#5', 'DE', 'Frankfurt'),
  ];

  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async => ProtonVpnResult(
    metadata: {
      if (command['action'] == 'servers') ...{
        'server_total': _servers.length,
        'server_revision': 'r1',
        'server_offset': 0,
        'servers': [
          for (final (id, name, country, city) in _servers)
            {'id': id, 'name': name, 'country': country, 'city': city},
        ],
      } else
        'profiles': [
          {
            'id': 'proton',
            'name': 'Personal',
            'server_id': 'jp2',
            'node_name': 'JP-FREE#8',
            'server_count': _servers.length,
          },
        ],
    },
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
    countries: const [
      VpnGateCountry(code: 'US', count: 52, verifiedCount: 34),
      VpnGateCountry(code: 'JP', count: 38, verifiedCount: 21),
      VpnGateCountry(code: 'KR', count: 19, verifiedCount: 11),
      VpnGateCountry(code: 'TH', count: 9, verifiedCount: 4),
      VpnGateCountry(code: 'DE', count: 6, verifiedCount: 2),
    ],
    // Fresh enough that opening the picker never starts a refresh.
    fetchedAt: DateTime.now(),
    sourceFetchedAt: DateTime.now(),
    refreshStage: 'complete',
  );

  @override
  Future<void> refreshVpnGate({bool cancel = false}) async =>
      throw StateError('Golden fixtures never refresh VPN Gate.');

  @override
  Future<void> vpnGateNode(VpnGateNodeRequest request) async =>
      throw StateError('Golden fixtures never prepare a node.');

  @override
  Future<List<ChainConfigurationFile>> pickChainConfigurations() async =>
      throw StateError('Golden fixtures never open a file picker.');

  @override
  Future<ChainProfileResult> chainProfile(Map<String, Object?> request) async =>
      const ChainProfileResult(
        profiles: [
          ChainProfileSummary(
            id: 'proton',
            revision: 'r1',
            editRevision: 'e1',
            name: 'Personal',
            source: ChainSource.protonVpn,
            protocol: 'wireguard',
            host: '192.0.2.1',
            port: 443,
          ),
          ChainProfileSummary(
            id: 'wireguard',
            revision: 'r1',
            editRevision: 'e1',
            name: 'Office',
            source: ChainSource.wireguardCustom,
            protocol: 'wireguard',
            host: '192.0.2.2',
            port: 51820,
          ),
        ],
      );

  @override
  Future<EngineCapabilities?> getCapabilities() async => _capabilities;
}

enum _Scene {
  homeVerified,
  homeSearchingPhone,
  picker,
  pickerPhone,
  pickerDefaultPhone,
  confirm,
  confirmPhone,
  editor,
  chainHome,
  chainConnectingPhone,
  chainFailedPhone,
  chainPicker,
  chainPickerPhone,
  chainCountries,
  protonServers,
  protonServersPhone;

  /// Uses a VPN Gate country instead of a WARP exit region.
  bool get chain => index >= chainHome.index;

  /// The first country choice, which starts from the default exit.
  bool get confirms => this == confirm || this == confirmPhone;
  bool get startsDefault => confirms || this == pickerDefaultPhone;
  bool get proton => this == protonServers || this == protonServersPhone;
}

typedef _Fixture = ({
  String name,
  _Scene scene,
  Size size,
  bool dark,
  LocalePreference locale,
  TargetPlatform platform,
});

const List<_Fixture> _fixtures = [
  (
    name: 'exit_region_home_verified_en_light',
    scene: _Scene.homeVerified,
    size: Size(1100, 760),
    dark: false,
    locale: LocalePreference.english,
    platform: TargetPlatform.linux,
  ),
  (
    name: 'exit_region_home_searching_zh_phone',
    scene: _Scene.homeSearchingPhone,
    size: Size(390, 844),
    dark: true,
    locale: LocalePreference.simplifiedChinese,
    platform: TargetPlatform.android,
  ),
  (
    name: 'exit_region_picker_zh_dark',
    scene: _Scene.picker,
    size: Size(1100, 760),
    dark: true,
    locale: LocalePreference.simplifiedChinese,
    platform: TargetPlatform.linux,
  ),
  (
    name: 'exit_region_picker_en_phone',
    scene: _Scene.pickerPhone,
    size: Size(390, 844),
    dark: false,
    locale: LocalePreference.english,
    platform: TargetPlatform.android,
  ),
  (
    name: 'exit_region_picker_default_zh_phone',
    scene: _Scene.pickerDefaultPhone,
    size: Size(390, 844),
    dark: false,
    locale: LocalePreference.simplifiedChinese,
    platform: TargetPlatform.android,
  ),
  (
    name: 'exit_region_confirm_en_dark',
    scene: _Scene.confirm,
    size: Size(1100, 900),
    dark: true,
    locale: LocalePreference.english,
    platform: TargetPlatform.linux,
  ),
  (
    name: 'exit_region_confirm_zh_phone',
    scene: _Scene.confirmPhone,
    size: Size(390, 844),
    dark: false,
    locale: LocalePreference.simplifiedChinese,
    platform: TargetPlatform.android,
  ),
  (
    name: 'exit_region_editor_en_light',
    scene: _Scene.editor,
    size: Size(1100, 900),
    dark: false,
    locale: LocalePreference.english,
    platform: TargetPlatform.linux,
  ),
  (
    name: 'exit_chain_home_connected_zh_light',
    scene: _Scene.chainHome,
    size: Size(1100, 760),
    dark: false,
    locale: LocalePreference.simplifiedChinese,
    platform: TargetPlatform.linux,
  ),
  (
    name: 'exit_chain_home_connecting_zh_phone',
    scene: _Scene.chainConnectingPhone,
    size: Size(390, 844),
    dark: true,
    locale: LocalePreference.simplifiedChinese,
    platform: TargetPlatform.android,
  ),
  (
    name: 'exit_chain_home_failed_en_phone',
    scene: _Scene.chainFailedPhone,
    size: Size(390, 844),
    dark: false,
    locale: LocalePreference.english,
    platform: TargetPlatform.android,
  ),
  (
    name: 'exit_chain_picker_en_light',
    scene: _Scene.chainPicker,
    size: Size(1100, 900),
    dark: false,
    locale: LocalePreference.english,
    platform: TargetPlatform.linux,
  ),
  (
    name: 'exit_chain_picker_zh_phone',
    scene: _Scene.chainPickerPhone,
    size: Size(390, 844),
    dark: true,
    locale: LocalePreference.simplifiedChinese,
    platform: TargetPlatform.android,
  ),
  (
    name: 'exit_chain_countries_zh_dark',
    scene: _Scene.chainCountries,
    size: Size(1100, 900),
    dark: true,
    locale: LocalePreference.simplifiedChinese,
    platform: TargetPlatform.linux,
  ),
  (
    name: 'exit_chain_proton_servers_en_light',
    scene: _Scene.protonServers,
    size: Size(1100, 900),
    dark: false,
    locale: LocalePreference.english,
    platform: TargetPlatform.linux,
  ),
  (
    name: 'exit_chain_proton_servers_zh_phone',
    scene: _Scene.protonServersPhone,
    size: Size(390, 844),
    dark: true,
    locale: LocalePreference.simplifiedChinese,
    platform: TargetPlatform.android,
  ),
];

const _chainConnected = EngineSnapshot(
  phase: ConnectionPhase.connected,
  transport: 'h3',
  addressFamily: 'IPv4',
  exit: ExitInfo(country: 'Japan', countryCode: 'JP', ipv4: '203.0.113.7'),
  vpnGate: VpnGateStatus(
    stage: 'connected',
    server: _node,
    warpStage: 'connected',
  ),
  chainExit: ChainExitStatus(stage: 'connected', warpStage: 'connected'),
);

const _verified = EngineSnapshot(
  phase: ConnectionPhase.connected,
  transport: 'h3',
  addressFamily: 'IPv4',
  exit: ExitInfo(country: 'United States', countryCode: 'US'),
  region: RegionStatus(
    targetCountry: 'JP',
    attempts: 2,
    maxAttempts: 5,
    sources: ['proton', 'vpngate'],
    verifiedCountry: 'JP',
    source: 'proton',
  ),
);

Widget _host(AppController app, _Fixture fixture, GlobalKey boundary) {
  final locale = fixture.locale == LocalePreference.simplifiedChinese
      ? const Locale('zh', 'CN')
      : const Locale('en');
  return RepaintBoundary(
    key: boundary,
    child: MaterialApp(
      debugShowCheckedModeBanner: false,
      theme: fixture.dark ? UsqueTheme.dark() : UsqueTheme.light(),
      locale: locale,
      supportedLocales: const [Locale('en'), Locale('zh', 'CN')],
      localizationsDelegates: const [
        GlobalMaterialLocalizations.delegate,
        GlobalWidgetsLocalizations.delegate,
        GlobalCupertinoLocalizations.delegate,
      ],
      builder: (context, child) => MediaQuery(
        data: MediaQuery.of(context).copyWith(disableAnimations: true),
        child: child!,
      ),
      home: switch (fixture.scene) {
        _Scene.editor => ExitRegionScreen(controller: app),
        _Scene.chainCountries => ChainProxyScreen(controller: app),
        _ => ShellScreen(controller: app),
      },
    ),
  );
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  final supportedHost = Platform.isLinux && Abi.current() == Abi.linuxX64;
  group(
    'exit exact goldens',
    () {
      setUpAll(loadLinuxGoldenFonts);
      for (final fixture in _fixtures) {
        testWidgets(
          fixture.name,
          (tester) async {
            SharedPreferences.setMockInitialValues({});
            tester.view.devicePixelRatio = 1;
            tester.view.physicalSize = fixture.size;
            addTearDown(tester.view.resetDevicePixelRatio);
            addTearDown(tester.view.resetPhysicalSize);
            const region = ExitRegionSettings(country: 'JP');
            UsqueProfile configured(UsqueProfile profile) => fixture.scene.chain
                ? profile.copyWith(
                    vpnGate: const VpnGateSettings(
                      enabled: true,
                      country: 'JP',
                    ),
                    chainExit: const ChainExitSettings(
                      enabled: true,
                      source: ChainSource.vpnGate,
                    ),
                  )
                : profile.copyWith(exitRegion: region);
            final engine = _RegionGoldenEngine();
            engine.storedProfiles = engine.storedProfiles
                .map(configured)
                .toList();
            final app = AppController(engine)
              ..localePreference = fixture.locale
              ..section = AppSection.home;
            addTearDown(app.dispose);
            app
              ..engineCapabilities = _capabilities
              ..initialized = true;
            final boundary = GlobalKey();
            await tester.pumpWidget(_host(app, fixture, boundary));
            await tester.pumpAndSettle();
            app.sharedNetwork = configured(app.sharedNetwork);
            if (fixture.scene == _Scene.picker) {
              // A verified United States exit becomes a recent choice.
              app.sharedNetwork = app.sharedNetwork.copyWith(
                exitRegion: const ExitRegionSettings(country: 'US'),
              );
              app.snapshot = _verified.copyWithRegion(
                const RegionStatus(
                  targetCountry: 'US',
                  attempts: 1,
                  maxAttempts: 5,
                  verifiedCountry: 'US',
                  source: 'vpngate',
                ),
              );
              await tester.pumpAndSettle();
              expect(app.recentRegions, ['US']);
              app.sharedNetwork = app.sharedNetwork.copyWith(
                exitRegion: region,
              );
            }
            app.snapshot = switch (fixture.scene) {
              _Scene.homeVerified ||
              _Scene.pickerPhone ||
              _Scene.editor => _verified,
              _Scene.homeSearchingPhone => const EngineSnapshot(
                phase: ConnectionPhase.connectingH3,
                region: RegionStatus(
                  searching: true,
                  targetCountry: 'JP',
                  attempts: 2,
                  maxAttempts: 5,
                  sources: ['ipv6', 'vpngate'],
                ),
              ),
              _Scene.chainHome ||
              _Scene.chainPicker ||
              _Scene.chainPickerPhone ||
              _Scene.protonServers ||
              _Scene.protonServersPhone => _chainConnected,
              _Scene.chainConnectingPhone => const EngineSnapshot(
                phase: ConnectionPhase.connectingH3,
                vpnGate: VpnGateStatus(
                  stage: 'negotiating',
                  server: _node,
                  warpStage: 'connected',
                ),
                chainExit: ChainExitStatus(
                  stage: 'negotiating',
                  warpStage: 'connected',
                  attemptCount: 2,
                  candidateCount: 8,
                ),
              ),
              _Scene.chainFailedPhone => const EngineSnapshot(
                phase: ConnectionPhase.error,
                errorCode: 'PACKET_RECEIVE_FAILED',
                errorRetryable: true,
                vpnGate: VpnGateStatus(stage: 'error', failure: 'no_nodes'),
                chainExit: ChainExitStatus(
                  stage: 'error',
                  failure: 'no_nodes',
                  failureSource: 'proxy_node',
                ),
              ),
              _Scene.picker ||
              _Scene.pickerDefaultPhone ||
              _Scene.confirm ||
              _Scene.confirmPhone ||
              _Scene.chainCountries => const EngineSnapshot(),
            };
            if (fixture.scene.startsDefault) {
              app.sharedNetwork = app.sharedNetwork.copyWith(
                exitRegion: const ExitRegionSettings(
                  country: 'JP',
                  enabled: false,
                ),
              );
            }
            await tester.pumpWidget(_host(app, fixture, boundary));
            await tester.runAsync(() async {
              final context = tester.element(find.byType(MaterialApp));
              await Future.wait([
                precacheImage(
                  AssetImage(
                    UsqueLogo.assetFor(
                      fixture.dark ? Brightness.dark : Brightness.light,
                    ),
                  ),
                  context,
                ),
                for (final code in ['jp', 'us', 'kr', 'th', 'de'])
                  precacheImage(
                    AssetImage('assets/flags/w80/$code.png'),
                    context,
                  ),
              ]);
            });
            await tester.pumpAndSettle();
            if (fixture.scene == _Scene.picker) {
              await tester.tap(
                find.byKey(const ValueKey('home-exit-location')),
              );
              await tester.pumpAndSettle();
              expect(
                find.byKey(const ValueKey('exit-recent-US')),
                findsOneWidget,
              );
            }
            if (fixture.scene == _Scene.chainPicker ||
                fixture.scene == _Scene.chainPickerPhone ||
                fixture.scene.proton) {
              await tester.tap(
                find.byKey(const ValueKey('home-exit-location')),
              );
              await tester.pumpAndSettle();
              // The picker opens on the side in use.
              expect(
                find.byKey(const ValueKey('exit-chain-wireguard')),
                findsOneWidget,
              );
            }
            if (fixture.scene.proton) {
              await tester.tap(
                find.byKey(const ValueKey('exit-proton-servers-proton')),
              );
              await tester.pumpAndSettle();
              expect(
                find.byKey(const ValueKey('exit-proton-server-jp2')),
                findsOneWidget,
              );
            }
            if (fixture.scene == _Scene.pickerPhone ||
                fixture.scene == _Scene.pickerDefaultPhone) {
              // The note says whether a choice reconnects right away.
              await tester.tap(
                find.byKey(const ValueKey('home-exit-location')),
              );
              await tester.pumpAndSettle();
              expect(find.byType(BottomSheet), findsOneWidget);
              expect(
                find.byKey(const ValueKey('exit-picker-note')),
                findsOneWidget,
              );
            }
            if (fixture.scene.confirms) {
              await tester.tap(
                find.byKey(const ValueKey('home-exit-location')),
              );
              await tester.pumpAndSettle();
              await tester.tap(find.byKey(const ValueKey('exit-region-US')));
              await tester.pumpAndSettle();
              expect(
                find.byKey(const ValueKey('region-explainer-details')),
                findsOneWidget,
              );
            }
            expect(tester.takeException(), isNull);
            await expectLater(
              find.byKey(boundary),
              matchesGoldenFile('goldens/linux/${fixture.name}.png'),
            );
            await tester.pumpWidget(const SizedBox.shrink());
          },
          variant: TargetPlatformVariant.only(fixture.platform),
          tags: const ['golden', 'linux-golden'],
        );
      }
    },
    skip: supportedHost ? false : 'Linux amd64 rasterization baseline only.',
  );
}

extension on EngineSnapshot {
  EngineSnapshot copyWithRegion(RegionStatus region) => EngineSnapshot(
    phase: phase,
    transport: transport,
    addressFamily: addressFamily,
    exit: this.exit,
    region: region,
  );
}
