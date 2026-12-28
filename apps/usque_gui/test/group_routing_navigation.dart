part of 'group_routing_test.dart';

class _NavigationEngine extends _Engine {
  _NavigationEngine(super.plan);

  @override
  Future<EngineCapabilities> getCapabilities() async =>
      const EngineCapabilities(
        tlsFingerprints: TlsFingerprint.values,
        groupRouting: true,
        groupRuntime: true,
        groupPreconnect: true,
        networkSettingsApplication: true,
        exitRegion: true,
        vpnGateTcp: true,
        automaticEndpoints: true,
      );
}

void _navigationTests() {
  final desktop = TargetPlatformVariant({
    TargetPlatform.windows,
    TargetPlatform.macOS,
    TargetPlatform.linux,
  });
  Finder key(String id) => find.byKey(ValueKey(id));
  Future<void> tap(WidgetTester t, Finder finder) async {
    await t.ensureVisible(finder);
    await t.pumpAndSettle();
    await t.tap(finder);
    await t.pumpAndSettle();
  }

  Future<AppController> start(
    WidgetTester t, {
    bool configured = true,
    double width = 1240,
    double scale = 1,
    bool tv = false,
    bool chinese = false,
  }) async {
    await t.binding.setSurfaceSize(Size(width, 800));
    addTearDown(() => t.binding.setSurfaceSize(null));
    final app = await _start(
      t,
      _NavigationEngine(configured ? _plan : null)..extended = true,
    );
    app.section = AppSection.home;
    if (chinese) app.localePreference = LocalePreference.simplifiedChinese;
    final host = workflowHost(app, scale: scale, dark: chinese);
    if (tv) {
      final input = TvInputController(isTv: true);
      addTearDown(input.dispose);
      await t.pumpWidget(TvInputHost(controller: input, child: host));
    } else {
      await t.pumpWidget(host);
    }
    await t.pumpAndSettle();
    return app;
  }

  void rail(WidgetTester t, AppController app, AppSection section) {
    expect(app.section, section);
    final finder = find.byType(NavigationRail).hitTestable();
    expect(finder, findsOneWidget);
    expect(
      t.widget<NavigationRail>(finder).selectedIndex,
      app.availableSections.indexOf(section),
    );
    expect(find.byType(NavigationBar), findsNothing);
  }

  Future<void> openGroups(WidgetTester t, AppController app) async {
    await tap(t, key('group-home'));
    await tap(t, find.text(app.strings.get('gr_title')));
    expect(find.byType(GroupRoutingScreen), findsOneWidget);
    rail(t, app, AppSection.settings);
  }

  testWidgets('desktop icon rail keeps focus through first visits', (t) async {
    final app = await start(t, width: 520, scale: 2, chinese: true);
    Finder icon(String name) => find
        .descendant(
          of: find.byType(NavigationRail),
          matching: find.byTooltip(app.strings.get(name)),
        )
        .hitTestable();
    expect(
      find.bySemanticsLabel(RegExp(RegExp.escape(app.strings.get('settings')))),
      findsWidgets,
    );
    Focus.of(t.element(icon('home'))).requestFocus();
    await t.pumpAndSettle();
    for (final section in [
      AppSection.profiles,
      AppSection.proxy,
      AppSection.settings,
      AppSection.home,
    ]) {
      await t.sendKeyEvent(LogicalKeyboardKey.arrowDown);
      await t.pumpAndSettle();
      rail(t, app, section);
      expect(Focus.of(t.element(icon(section.name))).hasFocus, isTrue);
    }
  }, variant: desktop);

  testWidgets('desktop Home opens unconfigured groups within Settings', (
    t,
  ) async {
    final app = await start(t, configured: false, width: 600, scale: 2);
    await tap(t, key('group-home'));
    expect(find.byType(GroupRoutingScreen), findsOneWidget);
    rail(t, app, AppSection.settings);
    await t.sendKeyEvent(LogicalKeyboardKey.escape);
    await t.pumpAndSettle();
    expect(find.byType(SettingsScreen), findsOneWidget);
    expect(app.activeProfile.groupRouting, isNull);
  }, variant: desktop);

  testWidgets(
    'desktop group drafts survive resize and cancelled departures',
    (t) async {
      final app = await start(t);
      await openGroups(t, app);
      await tap(t, key('groups-preconnect'));
      await tap(t, key('new-routing-group'));
      await t.enterText(key('group-name'), 'Draft');
      await t.pumpAndSettle();
      for (final width in [759.0, 520.0, 760.0, 1180.0]) {
        await t.binding.setSurfaceSize(Size(width, 760));
        await t.pumpAndSettle();
        rail(t, app, AppSection.settings);
        final bar = t.widget<NavigationRail>(find.byType(NavigationRail));
        expect(bar.extended, width >= 1180);
        if (width < 760) expect(bar.labelType, NavigationRailLabelType.none);
        expect(find.text('Draft'), findsOneWidget);
      }
      final home = find.descendant(
        of: find.byType(NavigationRail),
        matching: find.text(app.strings.get('nav_home')),
      );
      await tap(t, home);
      Finder prompt(String name) => find.descendant(
        of: find.byType(UsqueDialog),
        matching: find.text(app.strings.get(name)),
      );
      expect(prompt('gr_new'), findsOneWidget);
      await tap(t, find.text(app.strings.get('discard_changes')));
      expect(prompt('gr_title'), findsOneWidget);
      await tap(t, find.text(app.strings.get('keep_editing')));
      rail(t, app, AppSection.settings);
      expect(find.text('Draft'), findsOneWidget);
      await t.binding.handlePopRoute();
      await t.pumpAndSettle();
      await tap(t, find.text(app.strings.get('discard_changes')));
      expect(find.byType(GroupRoutingScreen), findsOneWidget);
      expect(t.widget<SwitchListTile>(key('groups-preconnect')).value, isTrue);
      await tap(t, home);
      await tap(t, find.text(app.strings.get('discard_changes')));
      rail(t, app, AppSection.home);
      expect(app.activeProfile.groupRouting, _plan);
      expect(
        find.byType(GroupRoutingScreen, skipOffstage: false),
        findsNothing,
      );
    },
    variant: desktop,
  );

  testWidgets('desktop Home routes WARP details to Proxy', (t) async {
    final app = await start(t);
    await tap(t, key('home-exit-location'));
    await tap(t, key('exit-warp-more'));
    rail(t, app, AppSection.proxy);
    expect(find.byType(ExitRegionScreen), findsOneWidget);
    await tap(t, find.text(app.strings.get('back')));
    expect(find.byType(ProxyScreen), findsOneWidget);
  }, variant: desktop);

  testWidgets('desktop nested exit picker returns to the active editor', (
    t,
  ) async {
    final app = await start(t, width: 620, chinese: true);
    await openGroups(t, app);
    await tap(t, key('new-routing-group'));
    await t.enterText(key('group-name'), '编辑中的分组');
    await tap(t, key('group-primary'));
    await tap(t, key('exit-warp-more'));
    rail(t, app, AppSection.settings);
    expect(find.byType(ExitRegionScreen), findsOneWidget);
    await t.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
    await t.sendKeyEvent(LogicalKeyboardKey.arrowLeft);
    await t.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
    await t.pumpAndSettle();
    expect(find.text('编辑中的分组'), findsOneWidget);
    final icon = find
        .descendant(
          of: find.byType(NavigationRail),
          matching: find.byTooltip(app.strings.get('home')),
        )
        .hitTestable();
    expect(icon, findsOneWidget);
    await t.tap(icon);
    await t.pumpAndSettle();
    await tap(t, find.text(app.strings.get('keep_editing')));
    expect(find.text('编辑中的分组'), findsOneWidget);
    rail(t, app, AppSection.settings);
  }, variant: desktop);

  testWidgets(
    'desktop library Back pops once and same section returns to root',
    (t) async {
      final app = await start(t, width: 680);
      await openGroups(t, app);
      await tap(t, key('choose-service'));
      await t.enterText(key('service-search'), 'github');
      await tap(t, key('geoip-library'));
      rail(t, app, AppSection.settings);
      expect(key('geoip-search'), findsOneWidget);
      final mouse = await t.createGesture(
        kind: PointerDeviceKind.mouse,
        buttons: kBackMouseButton,
      );
      await mouse.down(t.getCenter(key('geoip-search')));
      await mouse.up();
      await t.pumpAndSettle();
      expect(find.text('github'), findsOneWidget);
      await t.tap(
        find
            .descendant(
              of: find.byType(NavigationRail),
              matching: find.byTooltip(app.strings.get('settings')),
            )
            .hitTestable(),
      );
      await t.pumpAndSettle();
      expect(find.byType(SettingsScreen), findsOneWidget);
      expect(
        find.byType(GroupRoutingScreen, skipOffstage: false),
        findsNothing,
      );
    },
    variant: desktop,
  );

  for (final tv in [false, true]) {
    testWidgets(
      'Android ${tv ? "TV" : "phone"} Home keeps direct group Back',
      (t) async {
        final app = await start(
          t,
          width: tv ? 1280 : 390,
          tv: tv,
          configured: false,
        );
        final navigation = find.byType(tv ? TvShellNavigation : NavigationBar);
        expect(navigation, findsOneWidget);
        await tap(t, key('group-home'));
        expect(app.section, AppSection.home);
        expect(find.byType(GroupRoutingScreen), findsOneWidget);
        expect(find.byType(NavigationRail), findsNothing);
        expect(find.byType(NavigationBar), findsNothing);
        await t.binding.handlePopRoute();
        await t.pumpAndSettle();
        expect(navigation, findsOneWidget);
        expect(find.byType(HomeScreen), findsOneWidget);
      },
      variant: TargetPlatformVariant.only(TargetPlatform.android),
    );
  }

  testWidgets(
    'desktop group quick picker opens chain management under Proxy',
    (t) async {
      final app = await start(t);
      await tap(t, key('group-home'));
      await tap(t, key('quick-${_group.id}'));
      await tap(t, key('exit-side-chain'));
      await tap(t, key('exit-chain-manage'));
      rail(t, app, AppSection.proxy);
      expect(find.byType(ChainProxyScreen), findsOneWidget);
      expect(app.activeProfile.groupRouting, _plan);
    },
    variant: desktop,
  );
}
