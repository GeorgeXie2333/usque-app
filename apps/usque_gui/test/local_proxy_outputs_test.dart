import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';
import 'package:usque/core/frontend_presentation.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/proxy_screen.dart';
import 'package:usque/screens/settings_screen.dart';
import 'package:usque/widgets/common.dart';
import 'package:usque/widgets/home/home_local_proxies.dart';

import 'ui_workflow_test.dart';

void main() {
  test('inactive and missing listener observations are distinct', () {
    const disconnected = EngineSnapshot();
    expect(disconnected.boundListeners(FrontendKind.http), isNull);
    const legacy = EngineSnapshot(phase: ConnectionPhase.connected);
    expect(legacy.boundListeners(FrontendKind.http), isNull);
    const empty = EngineSnapshot(
      phase: ConnectionPhase.connected,
      frontends: [
        FrontendRuntimeStatus(
          kind: FrontendKind.http,
          phase: FrontendPhase.active,
        ),
      ],
    );
    expect(empty.boundListeners(FrontendKind.http), isEmpty);
    const observed = EngineSnapshot(
      phase: ConnectionPhase.connected,
      frontends: [
        FrontendRuntimeStatus(
          kind: FrontendKind.http,
          phase: FrontendPhase.error,
          listeners: ['127.0.0.1:9999'],
        ),
        FrontendRuntimeStatus(
          kind: FrontendKind.socks5,
          phase: FrontendPhase.degraded,
          listeners: ['[::1]:1080'],
        ),
      ],
    );
    expect(observed.boundListeners(FrontendKind.http), isEmpty);
    expect(observed.boundListeners(FrontendKind.socks5), ['[::1]:1080']);
  });

  testWidgets(
    'failed port change shows the bound endpoints and preserves edits',
    (tester) async {
      final app = await pumpWorkflow(
        tester,
        WorkflowEngine(),
        section: AppSection.home,
      );
      app.sharedNetwork = app.sharedNetwork.copyWith(
        frontends: app.sharedNetwork.frontends.copyWith(
          http: true,
          socks5: true,
        ),
        proxy: app.sharedNetwork.proxy.copyWith(
          httpPort: 8081,
          socksPort: 1090,
        ),
      );
      app.snapshot = const EngineSnapshot(
        phase: ConnectionPhase.connected,
        frontends: [
          FrontendRuntimeStatus(
            kind: FrontendKind.http,
            phase: FrontendPhase.active,
            listeners: ['127.0.0.1:8080', '[::1]:8080'],
          ),
          FrontendRuntimeStatus(
            kind: FrontendKind.socks5,
            phase: FrontendPhase.active,
            listeners: ['127.0.0.1:1080'],
          ),
        ],
      );
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(body: HomeLocalProxies(controller: app)),
        ),
      );
      await tester.pumpAndSettle();
      final home = tester
          .widgetList<SelectableText>(find.byType(SelectableText))
          .map((w) => w.textSpan?.toPlainText() ?? w.data)
          .toList();
      expect(home, ['127.0.0.1:8080, [::1]:8080', '127.0.0.1:1080']);
      app.selectSection(AppSection.proxy);
      await tester.pumpWidget(
        workflowHost(app, home: ProxyScreen(controller: app)),
      );
      await tester.pumpAndSettle();
      expect(
        tester
            .widget<MonoValue>(
              find.byKey(const ValueKey('http-bound-addresses')),
            )
            .value,
        '127.0.0.1:8080, [::1]:8080',
      );
      expect(
        tester
            .widget<MonoValue>(
              find.byKey(const ValueKey('socks-bound-addresses')),
            )
            .value,
        '127.0.0.1:1080',
      );
      expect(find.widgetWithText(TextField, '8081'), findsOneWidget);
      expect(find.widgetWithText(TextField, '1090'), findsOneWidget);
      expect(tester.takeException(), isNull);
    },
    variant: TargetPlatformVariant.only(TargetPlatform.windows),
  );

  for (final platform in [TargetPlatform.windows, TargetPlatform.android]) {
    testWidgets(
      'proxy entry groups switches and preserves unapplied listener edits: ${platform.name}',
      (tester) async {
        final engine = WorkflowEngine();
        final app = await pumpWorkflow(
          tester,
          engine,
          section: AppSection.settings,
        );
        final settings = find.byType(SettingsScreen);
        for (final output in [
          'SOCKS5',
          app.strings.tunnelOutputLabel(platform),
        ]) {
          expect(
            find.descendant(
              of: settings,
              matching: find.widgetWithText(SwitchListTile, output),
            ),
            findsNothing,
          );
        }
        app.selectSection(AppSection.proxy);
        await tester.pumpAndSettle();
        expect(find.byType(ProxyScreen), findsOneWidget);
        expect(
          find.text(app.strings.get('proxy_switches_hint')),
          findsOneWidget,
        );
        // Each listener's switch is its section heading, listed once.
        for (final listener in ['socks_listener', 'http_listener']) {
          expect(
            find.widgetWithText(SwitchListTile, app.strings.get(listener)),
            findsOneWidget,
          );
        }
        expect(find.widgetWithText(SwitchListTile, 'SOCKS5'), findsNothing);
        expect(find.widgetWithText(SwitchListTile, 'HTTP'), findsNothing);
        final systemProxy = find.widgetWithText(
          SwitchListTile,
          app.strings.get('home_system_proxy'),
        );
        expect(
          systemProxy,
          platform == TargetPlatform.windows ? findsOneWidget : findsNothing,
        );
        // Each output keeps the icon Home uses for the same concept.
        Finder rowIcon(Finder row, IconData icon) =>
            find.descendant(of: row, matching: find.byIcon(icon));
        expect(
          rowIcon(
            find.widgetWithText(
              SwitchListTile,
              app.strings.tunnelOutputLabel(platform),
            ),
            LucideIcons.ethernetPort,
          ),
          findsOneWidget,
        );
        expect(
          rowIcon(
            find.widgetWithText(
              SwitchListTile,
              app.strings.get('http_listener'),
            ),
            LucideIcons.globe,
          ),
          findsOneWidget,
        );
        if (platform == TargetPlatform.windows) {
          expect(rowIcon(systemProxy, LucideIcons.monitorCog), findsOneWidget);
        }
        final port = fieldWithLabel(app.strings.get('port'));
        await tester.ensureVisible(port);
        await tester.enterText(port, '9090');
        await tester.pumpAndSettle();
        expect(engine.writes, 0);
        final http = find.widgetWithText(
          SwitchListTile,
          app.strings.get('http_listener'),
        );
        await tester.ensureVisible(http);
        await tester.pumpAndSettle();
        await tester.tap(http);
        await tester.pumpAndSettle();
        expect(engine.writes, 1);
        expect(app.activeProfile.frontends.http, isFalse);
        expect(app.activeProfile.proxy.socksPort, 1080);
        expect(tester.widget<TextField>(port).controller!.text, '9090');
        if (platform == TargetPlatform.windows) {
          expect(tester.widget<SwitchListTile>(systemProxy).onChanged, isNull);
        }
        await tester.tap(
          find.widgetWithText(FilledButton, app.strings.get('save_changes')),
        );
        await tester.pumpAndSettle();
        expect(app.activeProfile.proxy.socksPort, 9090);
        expect(app.activeProfile.frontends.http, isFalse);
      },
      variant: TargetPlatformVariant.only(platform),
    );
  }

  testWidgets(
    'system proxy explains its HTTP requirement and can always be turned off',
    (tester) async {
      final app = await pumpWorkflow(tester, WorkflowEngine());
      Future<SwitchListTile> show({
        required bool http,
        required bool systemProxy,
      }) async {
        app.sharedNetwork = app.sharedNetwork.copyWith(
          frontends: app.sharedNetwork.frontends.copyWith(http: http),
          proxy: app.sharedNetwork.proxy.copyWith(systemProxy: systemProxy),
        );
        await tester.pumpWidget(
          workflowHost(app, home: ProxyScreen(controller: app)),
        );
        await tester.pumpAndSettle();
        return tester.widget<SwitchListTile>(
          find.widgetWithText(
            SwitchListTile,
            app.strings.get('home_system_proxy'),
          ),
        );
      }

      Finder hint(String key) => find.descendant(
        of: find.widgetWithText(
          SwitchListTile,
          app.strings.get('home_system_proxy'),
        ),
        matching: find.text(app.strings.get(key)),
      );

      var tile = await show(http: true, systemProxy: false);
      expect(tile.onChanged, isNotNull);
      expect(hint('home_system_proxy_hint'), findsOneWidget);

      tile = await show(http: false, systemProxy: false);
      expect(tile.onChanged, isNull);
      expect(hint('home_system_proxy_requires_http'), findsOneWidget);

      // Matches Home: an enabled system proxy stays switchable off.
      tile = await show(http: false, systemProxy: true);
      expect(tile.onChanged, isNotNull);
      expect(hint('home_system_proxy_hint'), findsOneWidget);
      expect(
        find.descendant(
          of: find.widgetWithText(
            SwitchListTile,
            app.strings.tunnelOutputLabel(TargetPlatform.windows),
          ),
          matching: find.text(app.strings.get('home_tun_hint')),
        ),
        findsOneWidget,
      );
    },
    variant: TargetPlatformVariant.only(TargetPlatform.windows),
  );
}
