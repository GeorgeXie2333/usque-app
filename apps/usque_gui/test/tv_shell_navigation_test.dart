import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/chain_proxy_screen.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/widgets/animated_index_stack.dart';
import 'package:usque/widgets/tv_input_scope.dart';

import 'scenarios_test.dart' show SceneEngine;
import 'ui_workflow_test.dart' show workflowHost;

const _up = LogicalKeyboardKey.arrowUp;
const _down = LogicalKeyboardKey.arrowDown;
const _left = LogicalKeyboardKey.arrowLeft;
const _right = LogicalKeyboardKey.arrowRight;
const _ok = LogicalKeyboardKey.select;
final _android = TargetPlatformVariant.only(TargetPlatform.android);

Future<AppController> _start(
  WidgetTester tester, {
  Size size = const Size(1280, 720),
  bool tv = true,
  bool dark = false,
  double scale = 1,
  LocalePreference locale = LocalePreference.english,
}) async {
  tester.view.devicePixelRatio = 1;
  tester.view.physicalSize = size;
  addTearDown(tester.view.resetDevicePixelRatio);
  addTearDown(tester.view.resetPhysicalSize);
  final engine = SceneEngine();
  final app = AppController(engine)
    ..localePreference = locale
    ..engineCapabilities = await engine.getCapabilities()
    ..section = AppSection.home;
  final input = TvInputController(isTv: tv);
  addTearDown(app.dispose);
  addTearDown(input.dispose);
  await tester.pumpWidget(
    TvInputHost(
      controller: input,
      child: workflowHost(app, dark: dark, scale: scale, reducedMotion: false),
    ),
  );
  await tester.pumpAndSettle();
  return app;
}

Future<void> _press(WidgetTester tester, LogicalKeyboardKey key) async {
  await tester.sendKeyEvent(key);
  await tester.pumpAndSettle();
}

FocusNode _rail(WidgetTester tester, AppSection section) {
  final rail = tester.widget<NavigationRail>(find.byType(NavigationRail));
  final label = rail.destinations[section.index].label;
  return Focus.of(tester.element(find.byWidget(label)));
}

void _expectPower(WidgetTester tester) {
  final halo = find.byKey(const ValueKey('power-focus-ring'));
  expect(tester.widget<AnimatedOpacity>(halo).opacity, 1);
  expect(
    (Offset.zero & tester.view.physicalSize).contains(tester.getCenter(halo)),
    isTrue,
  );
}

void main() {
  for (final size in [const Size(960, 540), const Size(1280, 720)]) {
    testWidgets('TV $size starts on power and browses without switching', (
      tester,
    ) async {
      final app = await _start(tester, size: size, dark: size.width == 960);
      _expectPower(tester);
      final center = tester.getCenter(
        find.byKey(const ValueKey('power-focus-ring')),
      );
      await _press(tester, _left);
      expect(_rail(tester, AppSection.home).hasPrimaryFocus, isTrue);
      await tester.sendKeyDownEvent(_down);
      await tester.pump();
      await tester.sendKeyRepeatEvent(_down);
      await tester.pump(const Duration(milliseconds: 100));
      await tester.sendKeyUpEvent(_down);
      await tester.pumpAndSettle();
      expect(_rail(tester, AppSection.proxy).hasPrimaryFocus, isTrue);
      expect(app.section, AppSection.home);
      expect(
        tester.getCenter(find.byKey(const ValueKey('power-focus-ring'))),
        center,
      );
      final outline = find.byKey(const ValueKey('tv-rail-focus'));
      expect(outline, findsOneWidget);
      final decoration =
          tester.widget<DecoratedBox>(outline).decoration as BoxDecoration;
      final border = decoration.border! as Border;
      expect(border.top.width, greaterThanOrEqualTo(2));
      expect(
        border.top.color,
        Theme.of(tester.element(outline)).colorScheme.onSurface,
      );
      await _press(tester, _ok);
      expect(app.section, AppSection.proxy);
      expect(_rail(tester, AppSection.proxy).hasPrimaryFocus, isTrue);
      expect(
        tester
            .widget<AnimatedIndexStack>(find.byType(AnimatedIndexStack))
            .duration,
        Duration.zero,
      );
      await _press(tester, _right);
      final content = FocusManager.instance.primaryFocus!;
      expect(content, isNot(isA<FocusScopeNode>()));
      expect(_rail(tester, AppSection.proxy).hasFocus, isFalse);
      await _press(tester, _left);
      expect(_rail(tester, AppSection.proxy).hasPrimaryFocus, isTrue);
      await _press(tester, _right);
      expect(FocusManager.instance.primaryFocus, same(content));
      await _press(tester, _ok);
      expect(find.byType(ChainProxyScreen), findsOneWidget);
      expect(await tester.binding.handlePopRoute(), isTrue);
      await tester.pumpAndSettle();
      expect(find.byType(ChainProxyScreen), findsNothing);
      expect(_rail(tester, AppSection.proxy).hasFocus, isFalse);
      expect(await tester.binding.handlePopRoute(), isTrue);
      await tester.pumpAndSettle();
      expect(_rail(tester, AppSection.proxy).hasPrimaryFocus, isTrue);
      expect(await tester.binding.handlePopRoute(), isTrue);
      await tester.pumpAndSettle();
      expect(app.section, AppSection.home);
      expect(_rail(tester, AppSection.home).hasPrimaryFocus, isTrue);
      await tester.pumpWidget(const SizedBox.shrink());
    }, variant: _android);
  }

  testWidgets('TV uses the active destination at each content boundary', (
    tester,
  ) async {
    final app = await _start(tester);
    await _press(tester, _left);
    for (final section in [
      AppSection.profiles,
      AppSection.proxy,
      AppSection.settings,
      AppSection.home,
    ]) {
      await _press(tester, _down);
      expect(_rail(tester, section).hasPrimaryFocus, isTrue);
      await _press(tester, _ok);
      expect(app.section, section);
      await _press(tester, _right);
      expect(_rail(tester, section).hasFocus, isFalse);
      expect(FocusManager.instance.primaryFocus, isNot(isA<FocusScopeNode>()));
      if (section == AppSection.home) _expectPower(tester);
      for (var i = 0; i < 4 && !_rail(tester, section).hasFocus; i++) {
        await _press(tester, _left);
      }
      expect(_rail(tester, section).hasPrimaryFocus, isTrue);
    }
    expect(await tester.binding.handlePopRoute(), isFalse);
    await tester.pumpWidget(const SizedBox.shrink());
  }, variant: _android);

  testWidgets('TV keeps short rails visible at 200% in Chinese', (
    tester,
  ) async {
    final app = await _start(
      tester,
      size: const Size(640, 360),
      locale: LocalePreference.simplifiedChinese,
      scale: 2,
    );
    _expectPower(tester);
    await _press(tester, _left);
    await _press(tester, _up);
    final settings = _rail(tester, AppSection.settings);
    expect(settings.hasPrimaryFocus, isTrue);
    expect(
      settings.rect.bottom,
      lessThanOrEqualTo(tester.view.physicalSize.height),
    );
    expect(app.section, AppSection.home);
    await _press(tester, _right);
    expect(app.section, AppSection.home);
    _expectPower(tester);
    await tester.pumpWidget(const SizedBox.shrink());
  }, variant: _android);

  testWidgets('TV mirrors rail direction in RTL', (tester) async {
    await _start(tester, locale: LocalePreference.arabic);
    _expectPower(tester);
    await _press(tester, _right);
    expect(_rail(tester, AppSection.home).hasPrimaryFocus, isTrue);
    await _press(tester, _left);
    _expectPower(tester);
    await tester.pumpWidget(const SizedBox.shrink());
  }, variant: _android);

  testWidgets(
    'Non-TV rails continue to switch pages immediately',
    (tester) async {
      final app = await _start(
        tester,
        tv: defaultTargetPlatform != TargetPlatform.android,
      );
      _rail(tester, AppSection.home).requestFocus();
      await tester.pump();
      await _press(tester, _down);
      expect(app.section, AppSection.profiles);
      expect(_rail(tester, AppSection.profiles).hasPrimaryFocus, isTrue);
      expect(find.byKey(const ValueKey('tv-rail-focus')), findsNothing);
      expect(
        tester
            .widget<AnimatedIndexStack>(find.byType(AnimatedIndexStack))
            .duration,
        isNot(Duration.zero),
      );
      await tester.pumpWidget(const SizedBox.shrink());
    },
    variant: TargetPlatformVariant(<TargetPlatform>{
      TargetPlatform.android,
      TargetPlatform.windows,
      TargetPlatform.macOS,
      TargetPlatform.linux,
    }),
  );

  testWidgets('Phone keeps the bottom bar and immediate selection', (
    tester,
  ) async {
    final app = await _start(tester, size: const Size(390, 844), tv: false);
    final bar = find.byType(NavigationBar);
    expect(find.byType(NavigationRail), findsNothing);
    final home = find.descendant(
      of: bar,
      matching: find.text(app.strings.get('nav_home')),
    );
    Focus.of(tester.element(home)).requestFocus();
    await tester.pump();
    await _press(tester, _right);
    expect(app.section, AppSection.profiles);
    await tester.pumpWidget(const SizedBox.shrink());
  }, variant: _android);
}
