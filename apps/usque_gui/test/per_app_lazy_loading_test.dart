import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/core/usque_theme.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/per_app_proxy_screen.dart';
import 'package:usque/state/app_controller.dart';

import 'app_test.dart' show FakeEngineClient;

Uint8List _png() => base64Decode(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8A'
  'AQUBAScY42YAAAAASUVORK5CYII=',
);

class _Icons extends FakeEngineClient {
  _Icons() {
    installedApps = List.generate(
      480,
      (i) => InstalledAppInfo(
        packageName: 'org.example.package$i',
        label: 'Demo $i',
        isSystem: i % 3 == 0,
        hasInternet: i % 4 != 0,
      ),
    );
  }

  final requests = <String>[];
  final images = <MemoryImage>[];
  Completer<void>? gate;
  bool withImages = false;

  @override
  Future<Uint8List?> getAppIcon(String packageName) async {
    requests.add(packageName);
    if (gate != null) await gate!.future;
    if (!withImages) return null;
    final bytes = _png();
    images.add(MemoryImage(bytes));
    return bytes;
  }
}

Future<void> _open(WidgetTester tester, _Icons engine) async {
  SharedPreferences.setMockInitialValues({'onboarding_complete': true});
  final app = AppController(engine);
  await app.initialize();
  addTearDown(app.dispose);
  await tester.pumpWidget(
    MaterialApp(
      theme: UsqueTheme.light(),
      home: PerAppProxyScreen(controller: app),
    ),
  );
  await tester.pumpAndSettle();
  expect(engine.requests, isEmpty);
  await tester.tap(find.text('Proxy only selected apps'));
  await tester.pumpAndSettle();
}

int _iconCount(WidgetTester tester, String name) {
  final state = tester.state(find.byType(PerAppProxyScreen));
  return state
          .toDiagnosticsNode()
          .getProperties()
          .singleWhere((entry) => entry.name == name)
          .value!
      as int;
}

void main() {
  final android = TargetPlatformVariant.only(TargetPlatform.android);

  testWidgets('filtering drops queued work and late icon replies', (
    tester,
  ) async {
    final engine = _Icons()
      ..withImages = true
      ..gate = Completer<void>();
    await _open(tester, engine);
    expect(_iconCount(tester, 'iconRequestsInFlight'), 3);
    expect(_iconCount(tester, 'iconRequestsQueued'), greaterThan(0));
    expect(engine.requests, [
      'org.example.package1',
      'org.example.package2',
      'org.example.package5',
    ]);
    await tester.enterText(find.byType(EditableText), 'Demo 479');
    await tester.pumpAndSettle();
    expect(find.byType(CheckboxListTile), findsOneWidget);
    expect(engine.requests, hasLength(3));
    final first = engine.gate!;
    engine.gate = Completer<void>();
    first.complete();
    await tester.pumpAndSettle();
    expect(engine.requests, hasLength(4));
    expect(engine.requests.last, 'org.example.package479');
    expect(find.byType(Image), findsNothing);
    await tester.pumpWidget(const SizedBox.shrink());
    engine.gate!.complete();
    await tester.pumpAndSettle();
    expect(engine.requests, hasLength(4));
    expect(
      engine.images.where(PaintingBinding.instance.imageCache.containsKey),
      isEmpty,
    );
  }, variant: android);

  testWidgets(
    'system filter respects internet access and off retires pending work',
    (tester) async {
      final engine = _Icons();
      await _open(tester, engine);
      expect(engine.requests, isNot(contains('org.example.package3')));
      engine.gate = Completer<void>();
      engine.withImages = true;
      await tester.tap(find.text('Show system apps'));
      await tester.pumpAndSettle();
      expect(engine.requests, contains('org.example.package3'));
      expect(engine.requests, isNot(contains('org.example.package0')));
      await tester.tap(find.text('All apps use the VPN'));
      await tester.pumpAndSettle();
      final count = engine.requests.length;
      engine.gate!.complete();
      await tester.pumpAndSettle();
      expect(engine.requests, hasLength(count));
      expect(find.byType(CheckboxListTile), findsNothing);
      expect(
        engine.images.where(PaintingBinding.instance.imageCache.containsKey),
        isEmpty,
      );
    },
    variant: android,
  );

  testWidgets(
    'D-pad traverses lazy rows and search preserves the selection',
    (tester) async {
      final engine = _Icons();
      await _open(tester, engine);
      final visible = engine.installedApps
          .where((app) => !app.isSystem && app.hasInternet)
          .toList();
      expect(visible, hasLength(240));
      final first = find.text(visible.first.label);
      await tester.ensureVisible(first);
      await tester.pumpAndSettle();
      Focus.of(tester.element(first)).requestFocus();
      await tester.pumpAndSettle();
      for (final app in visible.take(26)) {
        final focused = FocusManager.instance.primaryFocus!.context!;
        final tile = focused.findAncestorWidgetOfExactType<CheckboxListTile>();
        expect(tile?.key, ValueKey(app.packageName));
        await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
        await tester.pumpAndSettle();
      }
      expect(
        find.byType(CheckboxListTile, skipOffstage: false).evaluate().length,
        lessThan(40),
      );
      expect(
        engine.requests,
        everyElement(isIn(visible.map((app) => app.packageName))),
      );
      await tester.sendKeyEvent(LogicalKeyboardKey.space);
      await tester.pumpAndSettle();
      tester
          .state<ScrollableState>(find.byType(Scrollable).first)
          .position
          .jumpTo(0);
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(EditableText), 'Demo 479');
      await tester.pumpAndSettle();
      expect(
        tester.widget<CheckboxListTile>(find.byType(CheckboxListTile)).value,
        isFalse,
      );
      await tester.ensureVisible(find.text('Save'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Save'));
      await tester.pumpAndSettle();
      expect(engine.storedPerAppProxy.packageNames, [visible[26].packageName]);
    },
    variant: android,
  );

  testWidgets(
    'scrolling bounds image entries and leaving preserves unrelated images',
    (tester) async {
      final cache = PaintingBinding.instance.imageCache;
      final sentinel = MemoryImage(_png());
      await tester.pumpWidget(
        MaterialApp(
          theme: UsqueTheme.light(),
          home: Image(image: sentinel),
        ),
      );
      await tester.runAsync(
        () => precacheImage(sentinel, tester.element(find.byType(Image))),
      );
      await tester.pumpAndSettle();
      expect(cache.containsKey(sentinel), isTrue);
      final engine = _Icons()..withImages = true;
      await _open(tester, engine);
      final scroll = tester
          .state<ScrollableState>(find.byType(Scrollable).first)
          .position;
      for (var i = 1; i <= 8; i++) {
        scroll.jumpTo(scroll.maxScrollExtent * i / 8);
        await tester.pumpAndSettle();
      }
      expect(engine.images.length, greaterThan(64));
      expect(_iconCount(tester, 'iconCacheEntries'), 64);
      expect(_iconCount(tester, 'iconCacheBytes'), 64 * _png().length);
      final cached = engine.images.where(cache.containsKey);
      expect(cached.length, inInclusiveRange(1, 64));
      await tester.pumpWidget(const SizedBox.shrink());
      await tester.pumpAndSettle();
      expect(cached, isEmpty);
      expect(cache.containsKey(sentinel), isTrue);
    },
    variant: android,
  );
}
