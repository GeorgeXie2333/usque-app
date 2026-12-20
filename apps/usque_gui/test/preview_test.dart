import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/core/app_strings.dart';
import 'package:usque/dev/preview_app.dart';
import 'package:usque/dev/preview_engine.dart';
import 'package:usque/dev/preview_update_downloader.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/onboarding_screen.dart';
import 'package:usque/screens/shell_screen.dart';
import 'package:usque/services/desktop_engine_client.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/services/engine_client_factory.dart';

void main() {
  testWidgets('disconnect cancels a pending simulated connection', (
    tester,
  ) async {
    final engine = PreviewEngine();
    addTearDown(engine.dispose);
    final pending = engine.connect(UsqueProfile.defaultProfile());
    expect((await engine.snapshot()).phase, ConnectionPhase.connectingH3);
    await engine.disconnect();
    await tester.pump(const Duration(milliseconds: 400));
    expect((await pending).phase, ConnectionPhase.disconnected);
    engine.dispose();
    await tester.pump();
  });

  testWidgets('a simulated Smart round reports progress, then verifies', (
    tester,
  ) async {
    final engine = PreviewEngine();
    addTearDown(engine.dispose);
    final profile = UsqueProfile.defaultProfile();
    await engine.saveNetworkSettings(
      'preview-region',
      profile.id,
      profile.copyWith(exitRegion: const ExitRegionSettings(country: 'KR')),
      const ['exit_region'],
    );
    final directory = await engine.listVpnGate();
    expect(directory.countries.map((c) => c.code), contains('KR'));
    final pending = engine.connect(profile);
    await tester.pump();
    final searching = await engine.snapshot();
    expect(searching.phase, ConnectionPhase.connectingH3);
    expect(searching.region?.searching, isTrue);
    expect(searching.region?.targetCountry, 'KR');
    expect(searching.region?.attempts, 1);
    await tester.pump(const Duration(milliseconds: 1500));
    expect((await engine.snapshot()).region?.attempts, 2);
    await tester.pump(const Duration(milliseconds: 1500));
    final connected = await pending;
    expect(connected.isConnected, isTrue);
    expect(connected.region?.verifiedCountry, 'KR');
    expect(connected.region?.source, 'vpngate');
    expect(connected.exit.countryCode, 'KR');
    expect((await engine.disconnect()).region, isNull);
    engine.dispose();
    await tester.pump();
  });

  testWidgets('disposal stops traffic and prevents late reconnection', (
    tester,
  ) async {
    final engine = PreviewEngine();
    addTearDown(engine.dispose);
    final frames = <EngineSnapshotEvent>[];
    var streamClosed = false;
    engine.snapshotEvents.listen(frames.add, onDone: () => streamClosed = true);
    engine.showPhase(ConnectionPhase.connected);
    await tester.pump(const Duration(milliseconds: 1100));
    expect((await engine.snapshot()).downloadedBytes, greaterThan(0));
    final pending = engine.connect(UsqueProfile.defaultProfile());
    engine.dispose();
    await tester.pump(const Duration(milliseconds: 400));
    expect(streamClosed, isTrue);
    expect((await pending).isConnected, isFalse);
    final count = frames.length;
    await tester.pump(const Duration(minutes: 2));
    expect(frames.length, count);
  });

  testWidgets('preview only samples traffic while connected', (tester) async {
    final engine = PreviewEngine();
    addTearDown(engine.dispose);
    final frames = <EngineSnapshotEvent>[];
    var streamClosed = false;
    engine.snapshotEvents.listen(frames.add, onDone: () => streamClosed = true);
    await tester.pump(const Duration(minutes: 2));
    expect(frames, isEmpty);

    engine.showPhase(ConnectionPhase.connected);
    await tester.pump(const Duration(seconds: 1));
    expect((await engine.snapshot()).downloadedBytes, greaterThan(0));
    await engine.disconnect();
    await tester.pump();
    final count = frames.length;
    await tester.pump(const Duration(minutes: 2));
    expect(frames.length, count);

    engine.showPhase(ConnectionPhase.connected);
    await tester.pump(const Duration(seconds: 1));
    expect((await engine.snapshot()).downloadedBytes, greaterThan(0));
    engine.showPhase(ConnectionPhase.error);
    await tester.pump();
    final failedCount = frames.length;
    await tester.pump(const Duration(minutes: 2));
    expect(frames.length, failedCount);
    engine.dispose();
    await tester.pump();
    expect(streamClosed, isTrue);
  });

  test('update cleanup cannot inspect or delete files', () async {
    final engine = PreviewEngine();
    final directory = await Directory.systemTemp.createTemp(
      'usque-preview-test-',
    );
    final existing = File('${directory.path}/usque-v1.msi');
    try {
      await existing.writeAsString('sentinel');
      final downloader = PreviewUpdateDownloader(engine);
      await downloader.cleanupStale(directory: directory);
      await downloader.discard(existing.path);
      expect(await existing.readAsString(), 'sentinel');
      await expectLater(
        engine.getUpdateCacheDirectory(),
        throwsA(isA<EngineException>()),
      );
    } finally {
      engine.dispose();
      await directory.delete(recursive: true);
    }
  });

  test('Linux production entry uses the real desktop engine', () {
    if (Platform.isLinux && Platform.environment['XDG_RUNTIME_DIR'] != null) {
      final engine = createDefaultEngineClient();
      addTearDown(engine.dispose);
      expect(engine, isA<DesktopEngineClient>());
    }
  });

  testWidgets('preview resets accounts and preferences before onboarding', (
    tester,
  ) async {
    await tester.pumpWidget(const PreviewApp());
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 100));
    expect(find.text('UI preview · simulated data · no VPN'), findsOneWidget);
    expect(find.byType(ShellScreen), findsOneWidget);
    final controller = tester
        .widget<ShellScreen>(find.byType(ShellScreen))
        .controller;
    controller.renameProfile(controller.activeProfileId, 'Changed account');
    await controller.flushProfileWrites();
    expect(controller.activeProfile.name, 'Changed account');
    final preferences = await SharedPreferences.getInstance();
    await preferences.setString('theme', 'dark');
    await tester.tap(find.text('Restart onboarding'));
    for (var frame = 0; frame < 5; frame++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(find.byType(OnboardingScreen), findsOneWidget);
    expect(preferences.getString('theme'), isNull);
    await tester.tap(find.text('Reset preview'));
    for (var frame = 0; frame < 5; frame++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(find.byType(ShellScreen), findsOneWidget);
    expect(
      tester
          .widget<ShellScreen>(find.byType(ShellScreen))
          .controller
          .activeProfile
          .name,
      'Preview account',
    );
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump(const Duration(seconds: 1));
    expect(tester.takeException(), isNull);
  });

  testWidgets('preview controls fit a narrow window at large text', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(360, 800);
    tester.view.devicePixelRatio = 1;
    tester.platformDispatcher.textScaleFactorTestValue = 2;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await tester.pumpWidget(const PreviewApp());
    await tester.pump(const Duration(milliseconds: 100));
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('preview toolbar follows the app language and RTL direction', (
    tester,
  ) async {
    await tester.pumpWidget(const PreviewApp());
    for (var frame = 0; frame < 5; frame++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    final controller = tester
        .widget<ShellScreen>(find.byType(ShellScreen))
        .controller;
    for (final locale in [
      LocalePreference.simplifiedChinese,
      LocalePreference.arabic,
    ]) {
      await controller.setLocale(locale);
      await tester.pumpAndSettle();
      final strings = AppStrings(locale);
      expect(find.text(strings.get('preview_banner')), findsOneWidget);
      expect(find.text(strings.get('preview_reset')), findsOneWidget);
      expect(
        find.text(strings.get('preview_restart_onboarding')),
        findsOneWidget,
      );
      expect(find.text('UI preview · simulated data · no VPN'), findsNothing);
      expect(
        Directionality.of(
          tester.element(find.byKey(const ValueKey('preview-reset'))),
        ),
        locale == LocalePreference.arabic
            ? TextDirection.rtl
            : TextDirection.ltr,
      );
    }
    await tester.tap(find.byKey(const ValueKey('preview-restart-onboarding')));
    for (var frame = 0; frame < 5; frame++) {
      await tester.pump(const Duration(milliseconds: 100));
    }
    expect(find.byType(OnboardingScreen), findsOneWidget);
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump(const Duration(seconds: 1));
    expect(tester.takeException(), isNull);
  });
}
