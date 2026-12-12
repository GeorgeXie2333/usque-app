import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:usque/core/app_strings.dart';
import 'package:usque/core/chain_home_status.dart';
import 'package:usque/core/chain_strings.dart';
import 'package:usque/core/connection_presentation.dart';
import 'package:usque/core/usque_motion.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/home_screen.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/widgets/common.dart';
import 'package:usque/widgets/connection_ring.dart';

import 'app_test.dart' show FakeEngineClient;
import 'ui_workflow_test.dart' show workflowHost;

void main() {
  const vpnGate = ChainExitSettings(enabled: true, source: ChainSource.vpnGate);
  const custom = ChainExitSettings(
    enabled: true,
    source: ChainSource.wireguardCustom,
  );
  final strings = AppStrings(LocalePreference.english);

  ChainHomeStatus status({
    required ConnectionPhase phase,
    String chainStage = 'disabled',
    String gateStage = 'disabled',
    String? warpStage,
    String? failureSource,
    bool enabled = true,
    bool profile = false,
    bool server = false,
  }) => ChainHomeStatus.of(
    phase: phase,
    chainEnabled: enabled,
    chainStage: chainStage,
    gateStage: gateStage,
    warpStage: warpStage,
    failureSource: failureSource,
    hasCurrentProfile: profile,
    hasGateServer: server,
  );

  test('home names the same steps for legacy and current exits', () {
    final preparing = status(
      phase: ConnectionPhase.preparing,
      gateStage: 'connecting_server',
    );
    final connecting = status(
      phase: ConnectionPhase.connectingH3,
      gateStage: 'connecting_warp',
    );
    final negotiating = status(
      phase: ConnectionPhase.connectingH3,
      chainStage: 'negotiating',
      gateStage: 'disabled',
    );
    expect(preparing.labelKey, 'connecting_node');
    expect(preparing.chainCatalog, isTrue);
    expect(connecting.labelKey, 'connecting_warp');
    expect(negotiating.labelKey, preparing.labelKey);
    expect(preparing.mode, RingMode.scan);
    expect(preparing.label(strings), strings.chain('connecting_node'));
    expect(preparing.label(strings), isNot(strings.get('preparing')));
    expect(preparing.label(strings), isNot('Connecting to VPN Gate'));

    final applying = status(
      phase: ConnectionPhase.connected,
      gateStage: 'configuring_network',
    );
    final reapplying = status(
      phase: ConnectionPhase.reconnecting,
      gateStage: 'configuring_network',
    );
    expect(applying.labelKey, 'configuring_network');
    expect(reapplying.labelKey, applying.labelKey);
    expect(applying.mode, RingMode.scan);
    expect(applying.drivesHome, isTrue);

    final idle = status(phase: ConnectionPhase.disconnected);
    expect(idle.labelKey, 'enabled_idle');
    expect(idle.chainCatalog, isTrue);
    expect(idle.drivesHome, isFalse);
    expect(idle.showChainRow, isTrue);
    expect(idle.mode, RingMode.idle);
    expect(idle.label(strings), 'Enabled · not connected');

    final restored = status(
      phase: ConnectionPhase.connected,
      chainStage: 'connected',
      gateStage: 'disabled',
    );
    expect(restored.labelKey, 'connected');
    expect(restored.mode, RingMode.steady);
    expect(restored.tone, StatusTone.success);

    final limited = status(
      phase: ConnectionPhase.degraded,
      gateStage: 'connected',
    );
    expect(limited.labelKey, 'degraded');
    expect(limited.mode, RingMode.steady);

    final missing = status(phase: ConnectionPhase.connected);
    expect(missing.drivesHome, isFalse);
    expect(missing.showChainRow, isFalse);

    final off = status(phase: ConnectionPhase.disconnected, enabled: false);
    expect(off.showChainRow, isFalse);
    expect(off.drivesHome, isFalse);
  });

  test('recovery and partial progress do not invent a healthy WARP hop', () {
    for (final (stage, warp, key) in [
      ('reconnecting', 'reconnecting', 'reconnecting_warp'),
      ('reconnecting', 'connecting', 'reconnecting_warp'),
      ('reconnecting', 'connected', 'reconnecting_node'),
      ('reconnecting', null, 'reconnecting'),
      ('reconnecting', 'unknown', 'reconnecting'),
      ('negotiating', 'reconnecting', 'reconnecting_warp'),
      ('connected', 'reconnecting', 'reconnecting_warp'),
      ('connecting_server', 'connecting', 'reconnecting_warp'),
      ('connecting_server', 'error', 'reconnecting'),
      ('negotiating', 'disconnected', 'reconnecting'),
      ('connecting_server', null, 'reconnecting_node'),
      ('negotiating', 'connected', 'reconnecting_node'),
    ]) {
      final reading = status(
        phase: ConnectionPhase.reconnecting,
        chainStage: stage,
        warpStage: warp,
      );
      expect(reading.labelKey, key, reason: '$stage / $warp');
      expect(reading.mode, RingMode.scan);
    }
  });

  test(
    'failure attribution survives cleanup and falls back on old engines',
    () {
      for (final field in ['chain_exit', 'vpn_gate']) {
        for (final (source, expected) in [
          ('warp', 'warp_failed'),
          ('proxy_node', 'node_failed'),
          ('local', 'error'),
          ('unknown', 'error'),
          (12, 'error'),
          (null, 'error'),
        ]) {
          final chain = EngineSnapshot.fromMap({
            'phase': 'error',
            field: {
              'stage': 'error',
              'warp_stage': 'disconnected',
              'failure': 'transport',
              'failure_source': ?source,
            },
          }).chainExit;
          final reading = status(
            phase: ConnectionPhase.error,
            chainStage: chain.stage,
            warpStage: chain.warpStage,
            failureSource: chain.failureSource,
          );
          expect(reading.labelKey, expected, reason: '$field / $source');
          expect(reading.mode, RingMode.fault);
          expect(reading.tone, StatusTone.danger);
        }
      }
      expect(
        status(phase: ConnectionPhase.error, failureSource: 'warp').labelKey,
        'warp_failed',
      );
      expect(
        status(
          phase: ConnectionPhase.error,
          chainStage: 'error',
          warpStage: 'connected',
        ).labelKey,
        'error',
      );
      expect(
        status(
          phase: ConnectionPhase.connected,
          chainStage: 'connected',
          failureSource: 'proxy_node',
        ).labelKey,
        'connected',
      );
    },
  );

  for (final legacyGate in [false, true]) {
    for (final phase in [
      ConnectionPhase.preparing,
      ConnectionPhase.connectingH3,
      ConnectionPhase.connectingH2,
      ConnectionPhase.reconnecting,
    ]) {
      testWidgets(
        'chain success quiets the power button as the ring starts closing: '
        'legacyGate=$legacyGate, phase=$phase',
        (tester) async {
          tester.view.devicePixelRatio = 1;
          tester.view.physicalSize =
              defaultTargetPlatform == TargetPlatform.android
              ? const Size(390, 1000)
              : const Size(1280, 900);
          addTearDown(tester.view.resetDevicePixelRatio);
          addTearDown(tester.view.resetPhysicalSize);

          EngineSnapshot sample(String stage, ConnectionPhase phase) =>
              EngineSnapshot(
                phase: phase,
                chainExit: ChainExitStatus(
                  stage: legacyGate ? 'disabled' : stage,
                ),
                vpnGate: VpnGateStatus(stage: legacyGate ? stage : 'disabled'),
              );

          final app = AppController(FakeEngineClient())
            ..sharedNetwork = UsqueProfile.defaultProfile().copyWith(
              chainExit: legacyGate ? vpnGate : custom,
            )
            ..busy = true
            ..snapshot = sample('configuring_network', phase);
          addTearDown(app.dispose);
          await tester.pumpWidget(
            workflowHost(
              app,
              reducedMotion: false,
              home: HomeScreen(controller: app),
            ),
          );
          final ring = find.byType(ConnectionRing);
          final powerSurface = find.descendant(
            of: ring,
            matching: find.byWidgetPredicate(
              (widget) => widget is Material && widget.shape is CircleBorder,
            ),
          );
          final scheme = Theme.of(tester.element(ring)).colorScheme;
          final animation = tester
              .widgetList<AnimatedBuilder>(
                find.descendant(
                  of: ring,
                  matching: find.byType(AnimatedBuilder),
                ),
              )
              .map((widget) => widget.animation)
              .whereType<AnimationController>()
              .first;
          expect(tester.widget<Material>(powerSurface).color, scheme.primary);

          app.snapshot = sample('connected', phase);
          app.selectSection(AppSection.home);
          await tester.pump();

          // Check the first closing frame, before either the phase or the
          // animation has caught up with the final exit's connected stage.
          expect(animation.duration, UsqueMotion.lock);
          expect(animation.isAnimating, isTrue);
          expect(animation.value, 0);
          expect(
            tester.widget<Material>(powerSurface).color,
            scheme.surfaceContainerHigh,
          );
          expect(tester.widget<ConnectionRing>(ring).phase, phase);
          expect(tester.widget<ConnectionRing>(ring).onPressed, isNotNull);

          await tester.pump(const Duration(milliseconds: 200));
          final closingProgress = animation.value;
          expect(closingProgress, greaterThan(0));
          expect(closingProgress, lessThan(1));
          app.snapshot = sample('connected', ConnectionPhase.connected);
          app.busy = false;
          app.selectSection(AppSection.home);
          await tester.pump();
          expect(animation.value, closingProgress);
          expect(
            tester.widget<Material>(powerSurface).color,
            scheme.surfaceContainerHigh,
          );
          expect(tester.widget<ConnectionRing>(ring).onPressed, isNotNull);
          await tester.pumpWidget(const SizedBox());
        },
        variant: TargetPlatformVariant({
          TargetPlatform.android,
          TargetPlatform.windows,
        }),
      );
    }
  }

  for (final source in [ChainSource.httpProxy, ChainSource.socks5Proxy]) {
    for (final locale in [
      LocalePreference.english,
      LocalePreference.simplifiedChinese,
    ]) {
      testWidgets(
        'mobile $source/$locale keeps WARP status stable across sparse snapshots',
        (tester) async {
          tester.view.devicePixelRatio = 1;
          tester.view.physicalSize = const Size(390, 1000);
          addTearDown(tester.view.resetDevicePixelRatio);
          addTearDown(tester.view.resetPhysicalSize);

          EngineSnapshot sample({
            String? warp,
            String? legacyWarp,
            String? failureSource,
            String phase = 'connected',
            String stage = 'connected',
          }) => EngineSnapshot.fromMap({
            'phase': phase,
            'kill_switch_state': 'active',
            'chain_exit': {
              'stage': stage,
              'warp_stage': ?warp,
              'failure_source': ?failureSource,
              'current_profile': {
                'id': 'exit',
                'revision': 'r1',
                'name': 'NY ${source.label}',
                'source': source.wire,
                'protocol': source == ChainSource.httpProxy ? 'http' : 'socks5',
                'endpoint': {'host': 'proxy.example', 'port': 1080},
              },
            },
            'vpn_gate': {'stage': 'disabled', 'warp_stage': ?legacyWarp},
            'frontends': [
              {'kind': 'tunnel', 'phase': 'active'},
            ],
          });

          final app = AppController(FakeEngineClient())
            ..localePreference = locale
            ..sharedNetwork = UsqueProfile.defaultProfile().copyWith(
              chainExit: ChainExitSettings(enabled: true, source: source),
            )
            ..snapshot = sample(legacyWarp: 'connected');
          addTearDown(app.dispose);
          await tester.pumpWidget(
            workflowHost(app, home: HomeScreen(controller: app)),
          );
          await tester.pumpAndSettle();
          final connected = 'WARP: ${app.strings.get('connected')}';
          expect(find.text(connected), findsOneWidget);
          final ring = tester.getRect(find.byType(ConnectionRing));
          for (final next in [
            sample(),
            sample(warp: 'connected'),
            sample(legacyWarp: 'connected'),
            sample(),
          ]) {
            app.snapshot = next;
            app.selectSection(AppSection.home);
            await tester.pumpAndSettle();
            expect(find.text(connected), findsOneWidget);
            expect(tester.getRect(find.byType(ConnectionRing)), ring);
          }
          expect(find.byKey(const ValueKey('home-chain-scope')), findsNothing);

          for (final (snapshot, label) in [
            (
              sample(phase: 'preparing', stage: 'connecting_server'),
              app.strings.chain('node_progress'),
            ),
            (
              sample(
                phase: 'reconnecting',
                stage: 'reconnecting',
                warp: 'connected',
              ),
              app.strings.chain('node_retry'),
            ),
            (
              sample(
                phase: 'reconnecting',
                stage: 'reconnecting',
                warp: 'reconnecting',
                legacyWarp: 'connected',
              ),
              'WARP: ${app.strings.get('reconnecting')}',
            ),
            (
              sample(
                phase: 'error',
                stage: 'error',
                warp: 'disconnected',
                failureSource: 'proxy_node',
              ),
              app.strings.chain('node_failure_summary'),
            ),
            (
              sample(
                phase: 'error',
                stage: 'error',
                warp: 'disconnected',
                legacyWarp: 'connected',
              ),
              'WARP: ${app.strings.get('disconnected')}',
            ),
            (sample(phase: 'error', stage: 'error'), 'WARP: —'),
            (
              sample(phase: 'disconnected', legacyWarp: 'connected'),
              'WARP: ${app.strings.get('disconnected')}',
            ),
          ]) {
            app.snapshot = snapshot;
            app.selectSection(AppSection.home);
            await tester.pumpAndSettle();
            expect(find.text(label), findsOneWidget);
            expect(tester.takeException(), isNull);
          }
          await tester.pumpWidget(const SizedBox());
        },
        variant: TargetPlatformVariant.only(TargetPlatform.android),
      );
    }
  }

  for (final locale in LocalePreference.values) {
    if (locale == LocalePreference.system) continue;
    testWidgets(
      'failed hop survives banner dismissal at 200% text in ${locale.name}',
      (tester) async {
        tester.view.devicePixelRatio = 1;
        tester.view.physicalSize = const Size(360, 820);
        addTearDown(tester.view.resetDevicePixelRatio);
        addTearDown(tester.view.resetPhysicalSize);
        final app = AppController(FakeEngineClient())
          ..localePreference = locale
          ..sharedNetwork = UsqueProfile.defaultProfile().copyWith(
            chainExit: custom,
          )
          ..snapshot = const EngineSnapshot(
            phase: ConnectionPhase.error,
            errorCode: 'AUTHENTICATION_FAILED',
            chainExit: ChainExitStatus(
              stage: 'error',
              warpStage: 'disconnected',
              failure: 'authentication',
              failureSource: 'proxy_node',
            ),
          );
        addTearDown(app.dispose);
        await tester.pumpWidget(
          workflowHost(
            app,
            dark: true,
            scale: 2,
            home: HomeScreen(controller: app),
          ),
        );
        await tester.pumpAndSettle();
        expect(find.text(app.strings.chain('node_auth_error')), findsOneWidget);
        app.clearError();
        await tester.pumpAndSettle();
        expect(find.text(app.strings.chain('node_auth_error')), findsNothing);
        expect(find.text(app.strings.chain('node_failed')), findsOneWidget);
        expect(tester.takeException(), isNull);
      },
      variant: TargetPlatformVariant.only(TargetPlatform.android),
    );
  }

  testWidgets('Home names the chain once beside each layout\'s headline', (
    tester,
  ) async {
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.resetDevicePixelRatio);
    addTearDown(tester.view.resetPhysicalSize);

    Future<void> expectStatus(
      Size size,
      EngineSnapshot snapshot,
      ChainExitSettings chain,
      String label, {
      int? copies,
      List<String> present = const [],
      List<String> absent = const [],
      bool row = true,
    }) async {
      tester.view.physicalSize = size;
      final mobile = defaultTargetPlatform == TargetPlatform.android;
      final app = AppController(FakeEngineClient())
        ..localePreference = LocalePreference.english
        ..sharedNetwork = UsqueProfile.defaultProfile().copyWith(
          chainExit: chain,
        )
        ..snapshot = snapshot;
      addTearDown(app.dispose);
      await tester.pumpWidget(
        workflowHost(app, home: HomeScreen(controller: app)),
      );
      await tester.pumpAndSettle();
      // While the exit is being reached, both layouts use the existing
      // status line to show the result of the first hop.
      expect(
        find.text(label),
        findsNWidgets(copies ?? (mobile ? 1 : 2)),
        reason: '$size $label',
      );
      for (final other in present) {
        expect(find.text(other), findsOneWidget, reason: '$size $other');
      }
      for (final other in absent) {
        expect(find.text(other), findsNothing, reason: '$size $other');
      }
      expect(
        find.byKey(const ValueKey('home-vpn-gate-settings')),
        row && mobile ? findsOneWidget : findsNothing,
        reason: '$size top block',
      );
      expect(
        find.textContaining('WARP →'),
        row && mobile ? findsOneWidget : findsNothing,
      );
      expect(tester.takeException(), isNull);
      await tester.pumpWidget(const SizedBox());
    }

    const sizes = [
      (Size(390, 844), TargetPlatform.android),
      (Size(1220, 1000), TargetPlatform.windows),
      (Size(640, 900), TargetPlatform.windows),
    ];
    try {
      for (final (size, platform) in sizes) {
        debugDefaultTargetPlatformOverride = platform;
        final mobile = platform == TargetPlatform.android;
        await expectStatus(
          size,
          const EngineSnapshot(
            phase: ConnectionPhase.preparing,
            vpnGate: VpnGateStatus(stage: 'connecting_server'),
          ),
          vpnGate,
          strings.chain('connecting_node'),
          copies: 1,
          present: [strings.chain('node_progress')],
          absent: [strings.get('preparing'), 'Connecting to VPN Gate'],
        );
        await expectStatus(
          size,
          const EngineSnapshot(
            phase: ConnectionPhase.connectingH3,
            vpnGate: VpnGateStatus(stage: 'connecting_warp'),
          ),
          vpnGate,
          strings.chain('connecting_warp'),
          absent: [strings.get('preparing'), strings.chain('node_progress')],
        );
        await expectStatus(
          size,
          const EngineSnapshot(
            phase: ConnectionPhase.connected,
            vpnGate: VpnGateStatus(stage: 'configuring_network'),
          ),
          vpnGate,
          strings.chain('configuring_network'),
          absent: [strings.get('connected'), 'Applying network settings'],
        );
        await expectStatus(
          size,
          const EngineSnapshot(
            phase: ConnectionPhase.reconnecting,
            chainExit: ChainExitStatus(stage: 'negotiating'),
          ),
          custom,
          strings.chain('reconnecting_node'),
          copies: 1,
          present: [strings.chain('node_retry')],
          absent: [strings.get('reconnecting'), 'Connecting to VPN Gate'],
        );
        await expectStatus(
          size,
          const EngineSnapshot(
            phase: ConnectionPhase.error,
            chainExit: ChainExitStatus(
              stage: 'error',
              warpStage: 'disconnected',
              failureSource: 'warp',
            ),
          ),
          custom,
          strings.chain('warp_failed'),
          absent: [strings.chain('node_failure_summary')],
        );
        await expectStatus(
          size,
          const EngineSnapshot(
            phase: ConnectionPhase.error,
            chainExit: ChainExitStatus(
              stage: 'error',
              warpStage: 'disconnected',
              failureSource: 'proxy_node',
            ),
          ),
          custom,
          strings.chain('node_failed'),
          copies: 1,
          present: [strings.chain('node_failure_summary')],
          absent: [strings.chain('warp_failed'), 'WARP: Disconnected'],
        );
        await expectStatus(
          size,
          const EngineSnapshot(),
          vpnGate,
          strings.get('disconnected'),
          copies: 1,
          present: !mobile ? [strings.chain('enabled_idle')] : const [],
          absent: mobile ? [strings.chain('enabled_idle')] : const [],
        );
        await expectStatus(
          size,
          const EngineSnapshot(
            phase: ConnectionPhase.connected,
            chainExit: ChainExitStatus(stage: 'connected'),
            vpnGate: VpnGateStatus(stage: 'disabled'),
          ),
          custom,
          strings.get('connected'),
        );
        await expectStatus(
          size,
          const EngineSnapshot(phase: ConnectionPhase.connected),
          vpnGate,
          strings.get('connected'),
          copies: 1,
          row: false,
        );
        await expectStatus(
          size,
          const EngineSnapshot(),
          const ChainExitSettings(),
          strings.get('disconnected'),
          copies: 1,
          row: false,
        );
      }
    } finally {
      debugDefaultTargetPlatformOverride = null;
    }
  });
}
