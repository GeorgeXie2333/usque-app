import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/app.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/shell_screen.dart';

import 'app_test.dart' show EventEngineClient;

void main() {
  testWidgets(
    'a tray launch defers the shell only until the first show',
    (tester) async {
      SharedPreferences.setMockInitialValues({
        'onboarding_complete': true,
        'update_checks_enabled': false,
      });
      const channel = MethodChannel('io.github.georgexie2333.usque/engine');
      final messenger = tester.binding.defaultBinaryMessenger;
      messenger.setMockMethodCallHandler(channel, (call) async {
        if (call.method == 'getWindowVisibility') return false;
        return null;
      });
      addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
      Future<void> nativeCall(String method, Object value) async {
        final delivered = Completer<void>();
        tester.binding.channelBuffers.push(
          channel.name,
          const StandardMethodCodec().encodeMethodCall(
            MethodCall(method, value),
          ),
          (_) => delivered.complete(),
        );
        await delivered.future;
        await tester.pumpAndSettle();
      }

      final engine = EventEngineClient();
      await tester.pumpWidget(UsqueBootstrap(engine: engine));
      await tester.pumpAndSettle();
      final shell = find.byType(ShellScreen, skipOffstage: false);
      expect(shell, findsNothing);
      expect(engine.eventControllers.single.hasListener, isTrue);
      await nativeCall('windowVisibilityChanged', true);
      final first = tester.state(shell);
      final controller = tester.widget<ShellScreen>(shell).controller;
      controller.selectSection(AppSection.settings);
      await tester.pumpAndSettle();
      await nativeCall('windowVisibilityChanged', false);
      expect(tester.state(shell), same(first));
      await nativeCall('windowVisibilityChanged', true);
      expect(tester.state(shell), same(first));
      expect(controller.section, AppSection.settings);
      expect(engine.eventControllers, hasLength(1));
      await tester.pumpWidget(const SizedBox.shrink());
    },
    variant: TargetPlatformVariant.only(TargetPlatform.windows),
  );
}
