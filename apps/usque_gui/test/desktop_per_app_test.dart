import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/core/usque_theme.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/per_app_proxy_screen.dart';
import 'package:usque/screens/settings_screen.dart';
import 'package:usque/services/control_codec.dart';
import 'package:usque/services/desktop_engine_client.dart';
import 'package:usque/services/desktop_engine_transport.dart';
import 'package:usque/state/app_controller.dart';

import 'app_test.dart' show FakeEngineClient;

Uint8List _frame(Uint8List payload) {
  final header = ByteData(4)..setUint32(0, payload.length, Endian.big);
  return Uint8List.fromList(<int>[...header.buffer.asUint8List(), ...payload]);
}

String _extractRequestId(Uint8List frame) {
  var offset = 4;
  while (offset < frame.length) {
    final tag = frame[offset++];
    final field = tag >> 3;
    final wire = tag & 0x07;
    if (wire == 2) {
      var length = 0;
      var shift = 0;
      while (true) {
        final byte = frame[offset++];
        length |= (byte & 0x7f) << shift;
        if ((byte & 0x80) == 0) break;
        shift += 7;
      }
      final slice = frame.sublist(offset, offset + length);
      offset += length;
      if (field == 1) {
        return String.fromCharCodes(slice);
      }
    } else {
      break;
    }
  }
  throw StateError('missing request_id');
}

void main() {
  test('PerAppProxySettings validates canonical desktop paths per OS', () {
    expect(
      PerAppProxySettings.isValidDesktopPath(
        r'C:\Program Files\Mozilla Firefox\firefox.exe',
      ),
      isTrue,
    );
    expect(
      PerAppProxySettings.isValidDesktopPath('/Applications/Firefox.app'),
      isTrue,
    );
    expect(PerAppProxySettings.isValidDesktopPath('/usr/bin/curl'), isTrue);
    expect(PerAppProxySettings.isValidDesktopPath('firefox.exe'), isFalse);
    expect(PerAppProxySettings.isValidDesktopPath('/usr/../bin/curl'), isFalse);

    const settings = PerAppProxySettings(
      mode: PerAppMode.include,
      packageNames: <String>['/usr/bin/curl', '/Applications/Firefox.app'],
    );
    expect(settings.validationError(desktopPaths: true), isNull);
    expect(settings.validationError(desktopPaths: false), 'INVALID_ARGUMENT');
  });

  test(
    'DesktopEngineClient roundtrips per-app IPC and capability 65',
    () async {
      final seenPayloads = <int>[];
      final client = DesktopEngineClient.forTest(
        transport: DesktopEngineTransport.forTest(
          exchange: (frame) async {
            final reqId = _extractRequestId(frame);
            var offset = 4;
            var payloadField = 0;
            while (offset < frame.length) {
              var tag = 0;
              var shift = 0;
              while (true) {
                final byte = frame[offset++];
                tag |= (byte & 0x7f) << shift;
                if ((byte & 0x80) == 0) break;
                shift += 7;
              }
              final field = tag >> 3;
              final wire = tag & 0x07;
              if (wire == 2) {
                var length = 0;
                shift = 0;
                while (true) {
                  final byte = frame[offset++];
                  length |= (byte & 0x7f) << shift;
                  if ((byte & 0x80) == 0) break;
                  shift += 7;
                }
                offset += length;
                if (field != 1) payloadField = field;
              }
            }
            seenPayloads.add(payloadField);

            final reply = ControlPayloadWriter()..string(1, reqId);
            if (payloadField == 24) {
              final caps = ControlPayloadWriter()
                ..boolean(1, true)
                ..boolean(65, true);
              reply.message(15, caps.takeBytes());
            } else if (payloadField == 55 || payloadField == 56) {
              final perApp = ControlPayloadWriter()
                ..enumeration(1, 3)
                ..string(3, '/usr/bin/curl');
              reply.message(31, perApp.takeBytes());
            } else if (payloadField == 57) {
              final entry = ControlPayloadWriter()
                ..string(1, '/usr/bin/firefox')
                ..string(2, 'Firefox')
                ..boolean(3, false);
              final list = ControlPayloadWriter()
                ..message(1, entry.takeBytes());
              reply.message(32, list.takeBytes());
            }
            return _frame(reply.takeBytes());
          },
        ),
      );

      final caps = await client.getCapabilities();
      expect(caps?.perAppProxy, isTrue);

      final loaded = await client.perAppProxy();
      expect(loaded.mode, PerAppMode.exclude);
      expect(loaded.bypassPackageNames, const <String>['/usr/bin/curl']);

      final saved = await client.setPerAppProxy(
        const PerAppProxySettings(
          mode: PerAppMode.exclude,
          bypassPackageNames: <String>['/usr/bin/curl'],
        ),
      );
      expect(saved.mode, PerAppMode.exclude);
      expect(saved.bypassPackageNames, const <String>['/usr/bin/curl']);

      final apps = await client.listInstalledApps();
      expect(apps, hasLength(1));
      expect(apps.single.packageName, '/usr/bin/firefox');
      expect(apps.single.label, 'Firefox');
      expect(seenPayloads, const <int>[24, 55, 56, 57]);
    },
  );

  testWidgets(
    'Desktop Settings shows Per-app proxy when capability is enabled',
    (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      try {
        SharedPreferences.setMockInitialValues(<String, Object>{
          'onboarding_complete': true,
        });
        final engine = FakeEngineClient();
        final controller = AppController(engine);
        await controller.initialize();
        addTearDown(controller.dispose);

        controller.engineCapabilities = const EngineCapabilities(
          perAppProxy: false,
        );
        await tester.pumpWidget(
          MaterialApp(
            theme: UsqueTheme.light(),
            home: SettingsScreen(controller: controller),
          ),
        );
        await tester.pumpAndSettle();
        expect(find.text('Per-app proxy'), findsNothing);

        controller.engineCapabilities = const EngineCapabilities(
          perAppProxy: true,
        );
        await tester.pumpWidget(
          MaterialApp(
            theme: UsqueTheme.light(),
            home: SettingsScreen(controller: controller),
          ),
        );
        await tester.pumpAndSettle();
        expect(find.text('Per-app proxy'), findsOneWidget);
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    },
  );

  testWidgets('Desktop PerAppProxyScreen adds custom paths and saves', (
    tester,
  ) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
    try {
      SharedPreferences.setMockInitialValues(<String, Object>{
        'onboarding_complete': true,
      });
      final engine = _DesktopPerAppFakeEngineClient()
        ..installedApps = const <InstalledAppInfo>[
          InstalledAppInfo(
            packageName: '/Applications/Safari.app',
            label: 'Safari',
            isSystem: false,
            hasInternet: true,
          ),
        ];
      final controller = AppController(engine)
        ..engineCapabilities = const EngineCapabilities(perAppProxy: true);
      await controller.initialize();
      addTearDown(controller.dispose);

      await tester.pumpWidget(
        MaterialApp(
          theme: UsqueTheme.light(),
          home: PerAppProxyScreen(controller: controller),
        ),
      );
      await tester.pumpAndSettle();

      await tester.tap(find.text('Proxy only selected apps'));
      await tester.pumpAndSettle();

      // Android Lockdown warning is hidden on desktop.
      expect(
        find.text(controller.strings.get('per_app_proxy_lockdown_help')),
        findsNothing,
      );

      await tester.enterText(
        find.byKey(const ValueKey('per-app-add-path-input')),
        '/Applications/Firefox.app',
      );
      await tester.tap(find.byKey(const ValueKey('per-app-add-path-button')));
      await tester.pumpAndSettle();

      expect(find.text('/Applications/Firefox.app'), findsOneWidget);

      await tester.ensureVisible(find.text('Save'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Save'));
      await tester.pumpAndSettle();

      expect(engine.storedPerAppProxy.mode, PerAppMode.include);
      expect(engine.storedPerAppProxy.packageNames, const <String>[
        '/Applications/Firefox.app',
      ]);
    } finally {
      debugDefaultTargetPlatformOverride = null;
    }
  });
}

class _DesktopPerAppFakeEngineClient extends FakeEngineClient {
  @override
  Future<PerAppProxySettings> setPerAppProxy(
    PerAppProxySettings settings,
  ) async {
    calls.add('setPerAppProxy');
    final error = settings.validationError(desktopPaths: true);
    if (error != null) {
      throw StateError(error);
    }
    storedPerAppProxy = PerAppProxySettings(
      mode: settings.mode,
      packageNames: PerAppProxySettings.sanitizePackages(
        settings.packageNames,
        desktopPaths: true,
      ),
      bypassPackageNames: PerAppProxySettings.sanitizePackages(
        settings.bypassPackageNames,
        desktopPaths: true,
      ),
    );
    return storedPerAppProxy;
  }
}
