import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/services/engine_client.dart';

import 'vpngate_test.dart' show GateEngine, host, showGateControl;

class RetainedProtectionEngine extends GateEngine {
  @override
  Future<void> refreshVpnGate({bool cancel = false}) async {
    if (!cancel) {
      throw const EngineException(
        'MACOS_WARP_CONNECTION_REQUIRED',
        'private backend detail',
      );
    }
  }
}

void main() {
  testWidgets('a failed first refresh is not an empty filter result', (
    tester,
  ) async {
    final engine = GateEngine()
      ..pending = (Completer<VpnGateDirectory>()
        ..complete(
          const VpnGateDirectory(
            refreshStage: 'failed',
            failures: ['PreparingWarp: WARP: service unavailable'],
          ),
        ));
    final app = await host(tester, engine);
    await showGateControl(
      tester,
      find.textContaining(app.strings.get('gate_download_help')),
    );
    expect(find.textContaining(' · WARP'), findsWidgets);
    expect(find.text(app.strings.get('gate_empty')), findsNothing);
    expect(
      find.textContaining(app.strings.get('gate_no_cache')),
      findsOneWidget,
    );
    expect(tester.takeException(), isNull);
  });

  test('only a failed refresh advertises its last recognized source', () {
    const failure = 'WarpCdn: https://example.invalid: request failed';
    expect(
      const VpnGateDirectory(
        refreshStage: 'failed',
        failures: [failure],
      ).failedSource,
      'WARP · CDN',
    );
    expect(
      const VpnGateDirectory(
        refreshStage: 'complete',
        failures: [failure],
      ).failedSource,
      isNull,
    );
    expect(
      const VpnGateDirectory(
        refreshStage: 'failed',
        failures: ['other: private'],
      ).failedSource,
      isNull,
    );
  });
  testWidgets('macOS catalogue refresh explains retained VPN protection', (
    tester,
  ) async {
    final app = await host(
      tester,
      RetainedProtectionEngine(),
      locale: LocalePreference.english,
    );
    await showGateControl(
      tester,
      find.byKey(const ValueKey('vpn-gate-refresh')),
    );
    await tester.tap(find.text(app.strings.get('gate_refresh')));
    await tester.pumpAndSettle();
    await showGateControl(
      tester,
      find.text(app.strings.get('macos_warp_connection_required')),
      delta: -200,
    );
    expect(
      find.text(app.strings.get('macos_warp_connection_required')),
      findsOneWidget,
    );
    expect(find.textContaining('private backend detail'), findsNothing);
    // A rejected request is not polled as an active download.
    await tester.pump(const Duration(seconds: 3));
    expect(
      find.text(app.strings.get('macos_warp_connection_required')),
      findsOneWidget,
    );
    expect(tester.takeException(), isNull);
  });
  for (final platform in [TargetPlatform.windows, TargetPlatform.android]) {
    testWidgets(
      'directory failures after scrolling preserve page and text state: $platform',
      (tester) async {
        final phone = platform == TargetPlatform.android;
        final engine = GateEngine()
          ..nodes = List.generate(
            12,
            (i) => VpnGateServer(
              id: 'node-$i',
              ip: '203.0.113.${i + 1}',
              hostname: 'node-$i.example',
              configSha256: 'config-$i',
              countryCode: 'JP',
            ),
          );
        final app = await host(
          tester,
          engine,
          dark: phone,
          scale: phone ? 2 : 1,
          locale: phone
              ? LocalePreference.simplifiedChinese
              : LocalePreference.english,
          size: phone ? const Size(390, 844) : const Size(1280, 800),
        );
        // Start a refresh, then scroll while its response is pending.
        await showGateControl(
          tester,
          find.byKey(const ValueKey('vpn-gate-refresh')),
        );
        await tester.tap(find.text(app.strings.get('gate_refresh')));
        await tester.pump();
        expect(engine.refreshes, 1);
        final page = tester.state<ScrollableState>(
          find
              .descendant(
                of: find.byType(CustomScrollView),
                matching: find.byType(Scrollable),
              )
              .first,
        );
        page.position.jumpTo(page.position.maxScrollExtent);
        await tester.pump();
        final offset = page.position.pixels;
        expect(offset, greaterThan(0));
        final storage = PageStorage.of(page.context);
        expect(storage.readState(page.context), offset);

        const failure = 'primary_raw: https://example.invalid: timeout';
        engine.failures = const [failure, 'primary_cdn: request failed'];
        await tester.pump(const Duration(seconds: 2));
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        expect(find.byType(ErrorWidget), findsNothing);
        expect(page.position.pixels, offset);

        final details = find.widgetWithText(
          ExpansionTile,
          app.strings.get('gate_fetch_error'),
        );
        await tester.ensureVisible(details);
        await tester.pumpAndSettle();
        expect(tester.getSize(details).height, lessThan(160));
        final beforeExpansion = page.position.pixels;
        await tester.tap(details);
        await tester.pumpAndSettle();
        expect(tester.takeException(), isNull);
        expect(find.byType(ErrorWidget), findsNothing);
        expect(find.text(failure), findsOneWidget);
        expect(storage.readState(page.context), beforeExpansion);

        final sourceDetails = find.byKey(
          const PageStorageKey<String>('vpn-gate-source-details'),
        );
        expect(find.text('${app.strings.get('gate_source')}: —'), findsNothing);
        await tester.ensureVisible(sourceDetails);
        await tester.tap(sourceDetails);
        await tester.pumpAndSettle();
        final afterSourceExpansion = page.position.pixels;

        // Text selection can scroll its internal viewport. It must not save
        // over either the page offset or the enclosing tile's expansion flag.
        for (final text in [
          find.widgetWithText(
            SelectableText,
            '${app.strings.get('gate_source')}: —',
          ),
          find.widgetWithText(SelectableText, failure),
        ]) {
          final textScroll = tester.state<ScrollableState>(
            find.descendant(of: text, matching: find.byType(Scrollable)),
          );
          textScroll.position.jumpTo(1);
          await tester.pumpAndSettle();
          expect(storage.readState(page.context), afterSourceExpansion);
        }

        await tester.ensureVisible(details);
        await tester.pumpAndSettle();
        await tester.tap(details);
        await tester.pumpAndSettle();
        await tester.tap(details);
        await tester.pumpAndSettle();
        expect(find.text(failure), findsOneWidget);
        expect(tester.takeException(), isNull);
        expect(find.byType(ErrorWidget), findsNothing);
        await tester.pumpWidget(const SizedBox());
      },
      variant: TargetPlatformVariant({platform}),
    );
  }
}
