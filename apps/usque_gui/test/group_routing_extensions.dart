part of 'group_routing_test.dart';

void _extensionTests() {
  const pending = CompatibilityList(
    id: '4effedc1-78c0-4973-99d0-94b3ebfceb87',
    kind: FilterType.full,
    name: 'Full',
  );
  final started = _plan.copyWith(
    preconnect: true,
    options: const RoutingOptions(filters: [pending]),
  );
  final downloaded = RuleSource.fromMap({
    'kind': 'https',
    'subscription_id': 'a699c94a-543b-485b-b66f-dd0f8348e5cd',
    'digest': 'ab' * 32,
  });
  final published = started
      .applySources({pending.id: downloaded})
      .copyWith(revision: started.revision + 1);

  test('only a matching subscription advance can rebase unsaved rules', () {
    final draft = started.copyWith(
      blockUnidentified: true,
      domains: [started.domains.single.updated(name: 'Pinned streaming')],
    );
    final result = draft.rebaseDownloads(base: started, latest: published)!;
    expect(result.revision, published.revision);
    expect(result.extras.filters.single.source?.digest, downloaded.digest);
    expect(result.domains.single.name, 'Pinned streaming');
    expect(result.blockUnidentified, isTrue);
    expect(
      draft.rebaseDownloads(
        base: started,
        latest: published.copyWith(groups: [_group.updated(requireUdp: true)]),
      ),
      isNull,
    );
    expect(
      draft
          .copyWith(options: const RoutingOptions())
          .rebaseDownloads(base: started, latest: published),
      isNull,
    );
    final swapped = RuleSource.fromMap({
      ...downloaded.toMap(),
      'subscription_id': '92069bf6-b1db-46a6-9613-baf81edbb919',
    });
    expect(
      result.rebaseDownloads(
        base: published,
        latest: published
            .applySources({pending.id: swapped})
            .copyWith(revision: published.revision + 1),
      ),
      isNull,
    );
  });

  testWidgets('open shortcut stays live when an approved list arrives', (
    t,
  ) async {
    final engine = _Engine(started)
      ..extended = true
      ..stage = 'ready';
    final app = await _start(t, engine);
    await t.pumpWidget(
      workflowHost(
        app,
        home: Scaffold(body: GroupRoutingShortcut(controller: app)),
      ),
    );
    await t.pumpAndSettle();
    await t.tap(find.byKey(const ValueKey('group-home')));
    await t.pumpAndSettle();
    expect(find.text(_group.name), findsOneWidget);
    expect(
      await app.saveGroups(published.copyWith(revision: started.revision)),
      isTrue,
    );
    await t.pump(const Duration(seconds: 4));
    await t.pumpAndSettle();
    expect(app.activeProfile.groupRouting, published);
    expect(find.text(app.strings.get('gr_outdated')), findsNothing);
    expect(find.text(_group.name), findsOneWidget);
    expect(find.textContaining(app.strings.get('gr_prepared')), findsWidgets);
    await t.pumpWidget(const SizedBox.shrink());
    expect(await app.saveGroups(published.copyWith(preconnect: false)), isTrue);
    await t.pumpAndSettle();
    expect(engine.owners, isEmpty);
  });

  Future<void> show(
    WidgetTester t,
    AppController app, {
    double scale = 1,
    bool dark = false,
  }) async {
    await t.pumpWidget(
      workflowHost(
        app,
        dark: dark,
        scale: scale,
        home: GroupRoutingScreen(controller: app),
      ),
    );
    await t.pumpAndSettle();
  }

  Finder key(String id) => find.byKey(ValueKey(id));
  Future<void> tap(WidgetTester t, Finder finder) async {
    await t.ensureVisible(finder);
    await t.pumpAndSettle();
    await t.tap(finder);
    await t.pumpAndSettle();
  }

  testWidgets(
    'live decisions distinguish policy blocks, pauses and unavailable exits',
    (t) async {
      final engine = _Engine(_plan)
        ..extended = true
        ..admitted = true;
      void event(String action, String? refused, {bool paused = false}) {
        engine.traceEvents.add({
          'protocol': 'dns',
          'evidence': 'domain',
          'preference': refused == 'verifying' ? 'fake' : 'real',
          'refused': refused,
          'revision': _plan.revision,
          'choice': {
            'action': action,
            'reason': paused ? 'group_paused' : 'rule_set',
            'matched': {'group': _group.id, 'binding': _plan.domains.single.id},
          },
        });
      }

      event('group', null);
      event('reject', 'blocked');
      event('reject', 'blocked', paused: true);
      event('group', 'verifying');
      event('group', 'unavailable');
      final app = await _start(t, engine);
      final s = app.strings;
      await show(t, app);
      await tap(t, key('routing-section-1'));
      await tap(t, find.text(s.get('gr_trace')));
      final dns = "DNS · ${s.get('gr_domain')} · ";
      expect(find.text("$dns${s.get('gr_block')}"), findsNWidgets(4));
      expect(find.text("$dns${s.get('gr_answer_real')}"), findsOneWidget);
      expect(find.textContaining(s.get('gr_answer_fake')), findsNothing);
      for (final reason in ['gr_paused', 'gr_verifying', 'gr_missing']) {
        expect(
          find.text('YouTube · Video · ${s.get(reason)} · #3'),
          findsOneWidget,
        );
      }
      await t.pumpWidget(const SizedBox.shrink());
      await t.pumpAndSettle();
      expect(engine.operations.lastWhere((c) => c['op'] == 'diagnostics'), {
        'op': 'diagnostics',
        'enabled': false,
      });
    },
  );

  testWidgets(
    'DNS-only updates describe answers and distinguish saved from running',
    (t) async {
      final engine = _Engine(published.copyWith(preconnect: false))
        ..extended = true;
      final app = await _start(t, engine);
      final s = app.strings;
      await show(t, app);
      await tap(t, key('routing-section-1'));
      await tap(t, key('group-subscriptions'));
      expect(find.textContaining(s.get('gr_trust')), findsNothing);
      expect(find.textContaining(s.get('gr_no_direct')), findsOneWidget);
      expect(find.textContaining(s.get('gr_private_ip_hint')), findsNothing);
      expect(find.textContaining("${s.get('gr_running')} #"), findsNothing);
      expect(find.textContaining("${s.get('gr_saved')} #4"), findsOneWidget);
      expect(find.textContaining(s.get('disconnected')), findsOneWidget);
      engine.admitted = true;
      await t.pump(const Duration(seconds: 5));
      await t.pumpAndSettle();
      expect(find.textContaining("${s.get('gr_running')} #4"), findsOneWidget);
      expect(find.textContaining(s.get('disconnected')), findsNothing);
      expect(engine.writesTo, isEmpty);
      await t.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets('subscription draft resumes despite a paused automatic check', (
    t,
  ) async {
    final original = published.copyWith(
      preconnect: false,
      options: published.extras.copyWith(pausedUpdates: [pending.id]),
    );
    final engine = _Engine(original)
      ..extended = true
      ..admitted = true
      ..checks.add({
        'binding': pending.id,
        'id': pending.id,
        'batch': pending.id,
        'active': false,
        'result': 'current',
        'count': 117,
        'previous_count': 0,
        'success': 1798400000,
        'next': 0,
      });
    final app = await _start(t, engine);
    final s = app.strings;
    await show(t, app);
    await tap(t, key('routing-section-1'));
    await tap(t, key('group-subscriptions'));
    final row = key('update-${pending.id}');
    Finder label(String k) =>
        find.descendant(of: row, matching: find.textContaining(s.get(k)));
    expect(label('gr_paused'), findsOneWidget);
    await tap(t, row);
    await tap(t, find.byType(SwitchListTile).last);
    await t.pump(const Duration(seconds: 5));
    await t.pumpAndSettle();
    expect(label('gr_paused'), findsNothing);
    expect(label('gr_auto'), findsOneWidget);
    expect(label('gr_planned'), findsOneWidget);
    await tap(t, row);
    expect(
      find.textContaining('Last successful automatic check'),
      findsOneWidget,
    );
    expect(find.text('MRS · 117'), findsOneWidget);
    expect(find.textContaining(s.get('gr_next')), findsNothing);
    expect(engine.writesTo, isEmpty);
    await t.pumpWidget(const SizedBox.shrink());
  });

  testWidgets(
    'subscription draft separates linked totals from single-file counts',
    (t) async {
      final first = _plan.domains.single.updated(source: downloaded);
      final second = RuleBinding(
        id: 'a4f05955-c3df-4702-9892-117fed9b2d69',
        name: 'Second',
        group: first.group,
        source: RuleSource.fromMap({
          ...downloaded.toMap(),
          'subscription_id': 'c49fc97e-e216-42d8-b331-41563f4cf995',
          'digest': 'cd' * 32,
        }),
      );
      final pair = RoutingLink(
        id: '4729bade-fd00-454e-a81a-c099716a785b',
        name: 'Video lists',
        members: [first.id, second.id],
      );
      final engine =
          _Engine(
              _plan.copyWith(
                domains: [first, second],
                options: RoutingOptions(bundles: [pair]),
              ),
            )
            ..extended = true
            ..admitted = true;
      for (final file in [first, second]) {
        engine.checks.add({
          'binding': file.id,
          'id': file.source.subscriptionId,
          'batch': pair.id,
          'active': true,
          'result': 'current',
          'count': 150,
          'previous_count': 144,
          'success': 1798400000,
          'next': 1798486400,
        });
      }
      final app = await _start(t, engine);
      final s = app.strings;
      await show(t, app);
      await tap(t, key('routing-section-1'));
      await tap(t, key('group-subscriptions'));
      await tap(t, key('update-${first.id}'));
      expect(find.text('MRS · 144 → 150'), findsNothing);
      expect(find.textContaining('Linked total · 144 → 150'), findsOneWidget);
      expect(find.textContaining('Next automatic check'), findsOneWidget);
      await tap(t, find.text(s.get('gr_detach')));
      await tap(t, key('update-${second.id}'));
      expect(find.textContaining('150'), findsNothing);
      expect(find.textContaining(s.get('gr_next')), findsNothing);
      await tap(t, find.text(s.get('cancel')).last);
      await tap(t, find.text(s.get('continue')).last);
      await tap(t, key('group-apply'));
      expect(
        find.text(
          "${s.get('gr_pair')} · Video lists · YouTube + Second → ${s.get('off')}",
        ),
        findsOneWidget,
      );
      expect(engine.writesTo, isEmpty);
      await t.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets('impact review identifies strict IP and preparation changes', (
    t,
  ) async {
    final engine = _Engine(_plan)..extended = true;
    final app = await _start(t, engine);
    final s = app.strings;
    await show(t, app);
    await tap(t, key('groups-preconnect'));
    await tap(t, key('group-strict-ip'));
    await tap(t, key('group-apply'));
    for (final k in ['gr_warm', 'gr_unknown']) {
      expect(find.text("${s.get(k)} · ${s.get('on')}"), findsOneWidget);
    }
    expect(engine.writesTo, isEmpty);
    await t.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('impact review names the members when leaving a shared exit', (
    t,
  ) async {
    const other = RoutingGroup(
      id: '911df02f-8278-478f-a31f-ccfdc5afdae1',
      name: 'Calls',
      primary: GroupExit.country('DE'),
    );
    final policy = RoutingLink(
      id: '130de042-c86b-41fc-b031-2d05340267db',
      name: 'Together',
      members: [_group.id, other.id],
    );
    final engine = _Engine(_plan.replace(other).share(policy, _group))
      ..extended = true;
    final app = await _start(t, engine);
    final s = app.strings;
    await show(t, app);
    await tap(t, key('routing-section-2'));
    await tap(t, find.text('Together'));
    await tap(t, find.text(other.name).last);
    await tap(t, key('group-apply'));
    expect(
      find.text("${s.get('gr_share')} · Together · Video + Calls → Video"),
      findsOneWidget,
    );
    expect(engine.writesTo, isEmpty);
    await t.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('review and save explain DNS-only changes before committing', (
    t,
  ) async {
    final engine = _Engine(_plan)
      ..extended = true
      ..admitted = true;
    final app = await _start(t, engine);
    engine.current = const EngineSnapshot(phase: ConnectionPhase.connected);
    await app.refreshSnapshot();
    await t.pump();
    final s = app.strings;
    await show(t, app);
    await tap(t, key('group-real-ip'));
    for (final action in ['review-policy', 'group-apply']) {
      await tap(t, key(action));
      expect(find.textContaining(s.get('gr_dns_effect')), findsOneWidget);
      expect(find.textContaining(s.get('gr_rule_effect')), findsNothing);
      expect(find.text("DNS · ${s.get('gr_real')}"), findsOneWidget);
      await tap(
        t,
        find.text(s.get(action == 'review-policy' ? 'close' : 'cancel')).last,
      );
      expect(engine.writesTo, isEmpty);
      expect(app.activeProfile.groupRouting!.realIp, isFalse);
    }
    await t.pumpWidget(const SizedBox.shrink());
  });

  testWidgets(
    'special address classification does not claim to select routes or DNS responses',
    (t) async {
      const ip = CompatibilityList(
        id: '652d32e7-f77b-4ee5-baa8-cef7d08afc9f',
        kind: FilterType.special,
        name: 'Private IP',
      );
      final engine = _Engine(
        _plan.copyWith(options: const RoutingOptions(filters: [ip])),
      )..extended = true;
      final app = await _start(t, engine);
      final s = app.strings;
      await show(t, app);
      await tap(t, key('routing-section-1'));
      await tap(t, key('group-subscriptions'));
      expect(find.textContaining(s.get('gr_private_ip_hint')), findsOneWidget);
      expect(find.textContaining(s.get('gr_trust')), findsNothing);
      expect(find.textContaining(s.get('gr_no_direct')), findsNothing);
      await tap(t, key('update-${ip.id}'));
      expect(find.text(s.get('gr_private_ip_hint')), findsOneWidget);
      expect(engine.writesTo, isEmpty);
      await t.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets(
    'mixed sources keep the routing risk and never label an inactive list running',
    (t) async {
      final routing = _plan.domains.single.updated(
        source: RuleSource.fromMap({
          ...downloaded.toMap(),
          'subscription_id': 'fc0421ca-53fd-4e6c-9565-f6ea281c4a10',
        }),
      );
      final engine =
          _Engine(
              published.copyWith(
                realIp: true,
                preconnect: false,
                domains: [routing],
              ),
            )
            ..extended = true
            ..admitted = true;
      final app = await _start(t, engine);
      final s = app.strings;
      await show(t, app);
      await tap(t, key('routing-section-1'));
      await tap(t, key('group-subscriptions'));
      expect(find.textContaining(s.get('gr_trust')), findsOneWidget);
      expect(find.textContaining(s.get('gr_no_direct')), findsOneWidget);
      Finder label(String row, String keyName) => find.descendant(
        of: key('update-$row'),
        matching: find.textContaining(s.get(keyName)),
      );
      expect(label(routing.id, 'gr_running'), findsOneWidget);
      expect(label(pending.id, 'gr_running'), findsNothing);
      expect(label(pending.id, 'off'), findsOneWidget);
      expect(engine.writesTo, isEmpty);
      await t.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets('the impact review shows moves and exits for same-named groups', (
    t,
  ) async {
    t.view.physicalSize = const Size(1280, 860);
    t.view.devicePixelRatio = 1;
    addTearDown(t.view.reset);
    const google = RoutingGroup(
      id: '18ab4e03-e8d4-4cbb-ae9d-bc277fe47d8e',
      name: 'Google',
      primary: GroupExit.home(),
    );
    final engine = _Engine(
      _plan.copyWith(
        groups: [
          google,
          _group.updated(name: 'YouTube', primary: const GroupExit.reject()),
        ],
        domains: [
          const RuleBinding(
            id: 'aa6ff3a1-b46c-4299-8247-efd3e27bfd11',
            group: '18ab4e03-e8d4-4cbb-ae9d-bc277fe47d8e',
            source: RuleSource.builtin('google'),
            name: 'Google',
          ),
          _plan.domains.single,
        ],
      ),
    )..extended = true;
    final app = await _start(t, engine);
    final s = app.strings;
    await show(t, app);
    await tap(t, key('routing-section-1'));
    await tap(t, find.byTooltip("${s.get('gr_up')} · YouTube"));
    await tap(t, key('review-policy'));
    expect(
      find.textContaining("#2 → #1 · YouTube → ${s.get('gr_block')}"),
      findsOneWidget,
    );
    expect(
      find.textContaining("#1 → #2 · Google → ${s.get('region_home_default')}"),
      findsOneWidget,
    );
    expect(find.textContaining('Google → Google'), findsNothing);
    expect(engine.writesTo, isEmpty);
    await t.pumpWidget(const SizedBox.shrink());
  });

  testWidgets(
    'moving an override retains the reject and writes both fields once',
    (t) async {
      final old = RoutingRule.create('legacy.example', RoutingAction.direct);
      final deny = RoutingRule.create('deny.example', RoutingAction.reject);
      final engine = _Engine(_plan)..extended = true;
      engine.storedProfiles = [
        engine.storedProfiles.single.copyWith(
          routing: RoutingSettings(adsEnabled: false, rules: [old, deny]),
        ),
      ];
      final app = await _start(t, engine);
      await show(t, app);
      await tap(t, key('move-custom-rules'));
      expect(t.widget<ListTile>(key('transfer-${deny.id}')).enabled, isFalse);
      await tap(t, key('transfer-${old.id}'));
      await tap(t, key('bind-${_group.id}'));
      await tap(t, find.text(app.strings.get('continue')).last);
      expect(engine.writesTo, isEmpty);
      expect(app.activeProfile.routing.rules, [old, deny]);
      await tap(t, key('group-apply'));
      await tap(t, key('confirm-routing-plan'));
      expect(engine.writesTo.single, containsAll(['group_routing', 'routing']));
      expect(app.activeProfile.routing.rules, [deny]);
      expect(
        app.activeProfile.groupRouting!.extras.targets.single.kind,
        TargetType.suffix,
      );
      await t.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets(
    'recovery needs explicit confirmation and never saves or connects',
    (t) async {
      final engine = _Engine(_plan)
        ..extended = true
        ..canRecover = true;
      final app = await _start(t, engine);
      await show(t, app);
      await tap(t, key('routing-section-1'));
      await tap(t, key('routing-compat-copy'));
      await tap(t, find.text(app.strings.get('cancel')).last);
      expect(engine.operations.where((v) => v['approve'] != null), isEmpty);
      await tap(t, key('routing-compat-copy'));
      await tap(t, key('prepare-compat-copy'));
      expect(
        engine.operations.where((v) => v['approve'] == 'checked'),
        hasLength(1),
      );
      expect(find.text(app.strings.get('gr_recover_ready')), findsOneWidget);
      expect(engine.writesTo, isEmpty);
      expect(engine.prepared, isFalse);
      expect(app.activeProfile.groupRouting, _plan);
      await t.pumpWidget(const SizedBox.shrink());
    },
  );

  test(
    'linked groups require an explicit shared edit and preserve individual overrides',
    () {
      const other = RoutingGroup(
        id: '26c77a7d-728e-4ee3-a6a8-1a355f425e73',
        name: 'Music',
        primary: GroupExit.country('JP'),
        requireUdp: true,
      );
      final initial = _plan.replace(other);
      final policy = RoutingLink(
        id: 'bb06e499-553a-44e9-a03c-480392bbdd3d',
        name: 'Shared',
        members: [_group.id, other.id],
      );
      final shared = initial.share(policy, _group);
      expect(shared.group(other.id)!.primary, _group.primary);
      expect(shared.group(other.id)!.requireUdp, isTrue);
      final local = shared.replace(other);
      expect(local.extras.policy(other.id), isNull);
      expect(local.extras.policy(_group.id)!.members, [_group.id]);
      expect(local.group(_group.id)!.primary, _group.primary);
      final result = local
          .add(const RuleSource.builtin('google'), 'Google', other.id)
          .add(const RuleSource.builtin('google-gemini'), 'Gemini', other.id);
      expect(result.domains.map((e) => e.name), [
        'YouTube',
        'Gemini',
        'Google',
      ]);
      final moved = result.moveGroup(other.id, _group.id);
      expect(moved.groups.length, 1);
      expect(moved.bindings.every((b) => b.group == _group.id), isTrue);
      expect(
        GroupRoutingPlan.fromMap(jsonDecode(jsonEncode(moved.toMap())) as Map),
        moved,
      );
      expect(
        () => RoutingOptions.fromMap({'version': 0}),
        throwsFormatException,
      );
    },
  );

  testWidgets(
    'TV and accessibility can distinguish and cancel the suggested list',
    (t) async {
      t.view.physicalSize = const Size(1280, 720);
      t.view.devicePixelRatio = 1;
      addTearDown(t.view.resetPhysicalSize);
      addTearDown(t.view.resetDevicePixelRatio);
      final engine = _Engine()
        ..extended = true
        ..newInstall = true;
      final app = await _start(t, engine);
      final input = TvInputController(isTv: true);
      addTearDown(input.dispose);
      await t.pumpWidget(
        TvInputHost(
          controller: input,
          child: workflowHost(
            app,
            dark: true,
            home: GroupRoutingScreen(controller: app),
          ),
        ),
      );
      await t.pumpAndSettle();
      await tap(t, key('groups-enable'));
      final handle = t.ensureSemantics();
      await t.pump();
      final full = key('dns-preset-full');
      final lite = key('dns-preset-lite');
      final selected = t.getSemantics(full).getSemanticsData();
      expect(selected.label, contains('DustinWin'));
      expect(selected.flagsCollection.isSelected, Tristate.isTrue);
      expect(
        t.getSemantics(lite).getSemanticsData().flagsCollection.isSelected,
        isNot(Tristate.isTrue),
      );
      handle.dispose();
      Focus.of(
        t.element(find.descendant(of: full, matching: find.byType(Text)).first),
      ).requestFocus();
      await t.pumpAndSettle();
      await t.sendKeyEvent(LogicalKeyboardKey.arrowDown);
      await t.pumpAndSettle();
      await t.sendKeyEvent(LogicalKeyboardKey.select);
      await t.pumpAndSettle();
      expect(t.widget<ListTile>(lite).selected, isTrue);
      await t.binding.handlePopRoute();
      await t.pumpAndSettle();
      expect(engine.writesTo, isEmpty);
      expect(app.activeProfile.groupRouting, isNull);
      expect(engine.operations.where((e) => e['op'] == 'subscribe'), isEmpty);
      await t.pumpWidget(const SizedBox.shrink());
    },
    variant: TargetPlatformVariant.only(TargetPlatform.android),
  );

  for (final choice in ['full', 'lite', 'skip', 'off']) {
    testWidgets(
      'fresh configuration preselects Full, $choice cannot subscribe until applying',
      (t) async {
        final engine = _Engine()
          ..extended = true
          ..newInstall = true;
        final app = await _start(t, engine);
        await show(t, app);
        await tap(t, key('groups-enable'));
        expect(t.widget<ListTile>(key('dns-preset-full')).selected, isTrue);
        expect(find.textContaining('testingcf.jsdelivr.net'), findsOneWidget);
        expect(key('dns-private'), findsNothing);
        expect(key('dns-special'), findsNothing);
        if (choice == 'lite' || choice == 'off') {
          await tap(t, key('dns-preset-$choice'));
        }
        await tap(
          t,
          key(choice == 'skip' ? 'dns-skip' : 'dns-preset-continue'),
        );
        expect(engine.writesTo, isEmpty);
        await tap(t, key('group-apply'));
        expect(key('confirm-routing-plan'), findsOneWidget);
        expect(
          find.textContaining('testingcf.jsdelivr.net'),
          choice == 'skip' || choice == 'off' ? findsNothing : findsWidgets,
        );
        await tap(t, find.text(app.strings.get('cancel')).last);
        expect(engine.writesTo, isEmpty);
        await tap(t, key('group-apply'));
        await tap(t, key('confirm-routing-plan'));
        expect(engine.writesTo, [
          ['group_routing'],
        ]);
        final plan = app.activeProfile.groupRouting!;
        expect(plan.enabled, isTrue);
        expect(plan.realIp, isFalse);
        expect(
          plan.extras.filters.map((e) => e.kind.name),
          choice == 'skip' || choice == 'off' ? isEmpty : [choice],
        );
        expect(plan.extras.filters.every((f) => f.pending), isTrue);
        expect(engine.operations.where((e) => e['op'] == 'subscribe'), isEmpty);
        await t.pumpWidget(const SizedBox.shrink());
      },
    );
  }

  testWidgets(
    'migrated disabled plans do not get a new subscription and pool collisions block apply',
    (t) async {
      final engine =
          _Engine(_plan.copyWith(enabled: false, realIpDomains: ['keep.test']))
            ..extended = true
            ..blocked = true;
      final app = await _start(t, engine);
      await show(t, app);
      await tap(t, key('groups-enable'));
      expect(key('dns-preset-full'), findsNothing);
      await tap(t, key('group-apply'));
      expect(find.textContaining(app.strings.get('gr_pool')), findsOneWidget);
      expect(
        t.widget<FilledButton>(key('confirm-routing-plan')).onPressed,
        isNull,
      );
      expect(engine.writesTo, isEmpty);
      expect(app.activeProfile.groupRouting!.realIpDomains, ['keep.test']);
      await t.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets(
    'import rejects partial results before selecting a group and saves canonical targets',
    (t) async {
      final engine = _Engine(_plan)..extended = true;
      final app = await _start(t, engine);
      await show(t, app);
      await tap(t, key('group-targets'));
      await t.enterText(
        key('routing-target-input'),
        'example.org\nPROCESS-NAME,example',
      );
      await t.pumpAndSettle();
      await tap(t, key('check-targets'));
      expect(find.textContaining('#2'), findsWidgets);
      expect(t.widget<FilledButton>(key('finish-targets')).onPressed, isNull);
      await t.enterText(key('routing-target-input'), 'example.org');
      await t.pumpAndSettle();
      await tap(t, key('check-targets'));
      await tap(t, key('finish-targets'));
      await tap(t, key('bind-${_group.id}'));
      expect(engine.writesTo, isEmpty);
      await tap(t, key('group-apply'));
      await tap(t, key('confirm-routing-plan'));
      expect(
        app.activeProfile.groupRouting!.extras.targets.single.value,
        'example.org',
      );
      expect(
        app.activeProfile.groupRouting!.extras.targets.single.group,
        _group.id,
      );
      await t.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets(
    'the three workspaces and consent dialog fit at 200% and 360 logical pixels',
    (t) async {
      t.view.physicalSize = const Size(360, 790);
      t.view.devicePixelRatio = 1;
      addTearDown(t.view.resetPhysicalSize);
      addTearDown(t.view.resetDevicePixelRatio);
      final engine = _Engine(_plan)..extended = true;
      final app = await _start(t, engine);
      for (final locale in LocalePreference.values.skip(1)) {
        app.localePreference = locale;
        await show(t, app, scale: 2, dark: locale.index.isEven);
        for (final n in [1, 2, 0]) {
          await tap(t, key('routing-section-$n'));
          expect(
            t.takeException(),
            isNull,
            reason: '${locale.name} section $n',
          );
        }
        await tap(t, key('compatibility-settings'));
        expect(find.byKey(const ValueKey('dns-preset-full')), findsOneWidget);
        expect(t.takeException(), isNull, reason: locale.name);
        await tap(t, find.text(app.strings.get('cancel')).last);
      }
      await t.pumpWidget(const SizedBox.shrink());
    },
  );
}
