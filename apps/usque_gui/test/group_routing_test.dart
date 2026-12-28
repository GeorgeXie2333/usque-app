import 'dart:async';
import 'dart:convert';
import 'dart:ui' show Tristate;

import 'package:flutter/gestures.dart' show PointerDeviceKind, kBackMouseButton;
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/chain_proxy_screen.dart';
import 'package:usque/screens/exit_region_screen.dart';
import 'package:usque/screens/group_routing_screen.dart';
import 'package:usque/screens/home_screen.dart';
import 'package:usque/screens/proxy_screen.dart';
import 'package:usque/screens/settings_screen.dart';
import 'package:usque/services/control_codec.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/widgets/tv_input_scope.dart';
import 'package:usque/widgets/tv_shell_navigation.dart';
import 'package:usque/widgets/usque_dialog.dart';

import 'ui_workflow_test.dart' show WorkflowEngine, workflowHost;

part 'group_routing_extensions.dart';
part 'group_routing_navigation.dart';

const _caps = EngineCapabilities(
  tlsFingerprints: TlsFingerprint.values,
  groupRouting: true,
  groupRuntime: true,
  groupPreconnect: true,
  networkSettingsApplication: true,
  maxMasqueConnections: 8,
  l4MasqueConnections: true,
  automaticEndpoints: true,
);
const _group = RoutingGroup(
  id: '975466e9-5088-4019-a1fd-b0653deef9cb',
  name: 'Video',
  primary: GroupExit.country('DE'),
);
const _plan = GroupRoutingPlan(
  enabled: true,
  revision: 3,
  groups: [_group],
  domains: [
    RuleBinding(
      id: 'ff40e72b-27cd-4098-b05e-449610b7780c',
      group: '975466e9-5088-4019-a1fd-b0653deef9cb',
      source: RuleSource.builtin('youtube'),
      name: 'YouTube',
    ),
  ],
);

class _Engine extends WorkflowEngine
    implements GroupRoutingClient, ControlOperationClient {
  _Engine([GroupRoutingPlan? plan]) {
    legacyProfilesImported = true;
    storedProfiles = [
      UsqueProfile.defaultProfile().copyWith(groupRouting: plan),
    ];
  }
  final operations = <Map<String, Object?>>[];
  final writesTo = <List<String>>[];
  final owners = <String>{};
  int count = 0;
  bool prepared = false;
  String? stage;
  String? udpState;
  String? observedCountry;
  bool? admitted;
  Completer<Map<String, Object?>>? heldStatus;
  final checks = <Map<String, Object?>>[];
  final traceEvents = <Map<String, Object?>>[];
  bool extended = false;
  bool newInstall = false;
  bool canRecover = false;
  bool blocked = false;
  @override
  Future<String> beginControlOperation() async {
    final key = 'token-${++count}';
    owners.add(key);
    return key;
  }

  @override
  Future<void> endControlOperation(String ownerToken) async {
    owners.remove(ownerToken);
  }

  @override
  Future<EngineCapabilities> getCapabilities() async => _caps;
  @override
  Future<NetworkSettingsState> saveNetworkSettings(
    String operationId,
    String accountId,
    UsqueProfile values,
    List<String> changedFields,
  ) {
    writesTo.add(changedFields);
    return super.saveNetworkSettings(
      operationId,
      accountId,
      values,
      changedFields,
    );
  }

  @override
  Future<Map<String, Object?>> groupRoutingCommand(
    Map<String, Object?> command,
  ) async {
    operations.add(command);
    switch (command['op']) {
      case 'setup':
        return {
          'version': 2,
          'recommend_full': newInstall,
          if (canRecover) 'backup_schema': 32,
        };
      case 'transfer':
        final rule = storedProfiles.first.routing.rules.firstWhere(
          (r) => r.id == command['id'],
        );
        return {
          'rule': rule.toMap(),
          'destination': GroupTarget(
            id: '27f46f5c-1722-4d0d-8a5e-4931b85b4648',
            group: command['group'] as String,
            kind: TargetType.suffix,
            value: rule.target,
          ).toMap(),
        };
      case 'recovery':
        if (command['approve'] == 'checked') return {'prepared': true};
        return {'schema': 32, 'receipt': 'checked', 'plan': _plan.toMap()};
      case 'review':
        return {
          'revision': storedProfiles.first.groupRouting?.revision ?? 0,
          'stale': false,
          'blocked': blocked,
          'affected': 1,
          'conflicts': {
            'overlaps': <Object?>[],
            'pools': {'contributors': <Object?>[]},
          },
        };
      case 'convert':
        final valid = command['text'] == 'example.org';
        return {
          'ready': valid,
          'issues': [
            if (!valid) {'line': 2, 'code': 'process'},
          ],
          'errors': valid ? 0 : 1,
          'rows': [
            {'line': 1, 'kind': 'exact', 'value': 'example.org'},
          ],
        };
      case 'migration':
        return {
          'regions': ['PT', 'JP', 'ST'],
        };
      case 'prepare':
        prepared = true;
        return {'prepared': true};
      case 'release':
        prepared = false;
        return {'prepared': false};
      case 'diagnostics':
        return {
          'total': traceEvents.length,
          'refused': traceEvents.where((e) => e['refused'] != null).length,
          'remaining': 30,
          'events': traceEvents,
        };
      case 'status':
        if (heldStatus case final response?) {
          heldStatus = null;
          return response.future;
        }
        final plan = storedProfiles.first.groupRouting;
        return {
          if (extended) ...{
            'schema': 2,
            'saved_revision': plan?.revision ?? 0,
            'protected_updates': true,
          },
          'revision': plan?.revision,
          'checked': checks,
          'admitted': admitted ?? current.isConnected,
          'groups': [
            for (final g in plan?.groups ?? const <RoutingGroup>[])
              {
                'id': g.id,
                'stage': stage ?? (prepared ? 'ready' : 'connecting'),
                'udp_state': udpState,
                'ipv4_country': observedCountry,
              },
          ],
        };
      case 'preview':
        return {
          'decision': {
            'choice': {
              'action': 'group',
              'matched': {
                'binding': _plan.domains.first.id,
                'origin': 'domain',
                'method': 'suffix',
                'group': _group.id,
              },
            },
            'domain_matches': [
              {
                'binding': _plan.domains.first.id,
                'origin': 'domain',
                'method': 'suffix',
              },
            ],
            'ip_matches': <Object?>[],
            'address_checked': false,
          },
        };
      case 'import':
        return {
          'kind': 'domain',
          'count': 2,
          'source': {'kind': 'local', 'digest': 'a' * 64},
        };
      case 'subscribe':
        return {
          'kind': 'ipcidr',
          'count': 13,
          'source': {
            'kind': 'https',
            'geoip': command['geoip'],
            'digest': 'a' * 64,
            'subscription_id': 'f6e3689c-fa39-4197-9842-0406b94bee7d',
          },
        };
      default:
        throw const EngineException('MRS_INVALID_REQUEST', 'Invalid request');
    }
  }
}

Future<AppController> _start(WidgetTester t, _Engine engine) async {
  SharedPreferences.setMockInitialValues({'onboarding_complete': true});
  final app = AppController(engine);
  addTearDown(app.dispose);
  await app.initialize();
  await t.pump();
  app.localePreference = LocalePreference.english;
  return app;
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  _extensionTests();
  _navigationTests();
  const channel = 'io.github.georgexie2333.usque/engine';
  const codec = StandardMethodCodec();
  final messenger =
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
  tearDown(() => messenger.setMockMessageHandler(channel, null));
  testWidgets(
    'stacked desktop shows prepared exits below the connection controls without scrolling',
    (t) async {
      await t.binding.setSurfaceSize(const Size(688, 560));
      addTearDown(() => t.binding.setSurfaceSize(null));
      final app = await _start(
        t,
        _Engine(_plan.copyWith(preconnect: true))..stage = 'ready',
      );
      await t.pumpWidget(workflowHost(app, home: HomeScreen(controller: app)));
      await t.pumpAndSettle();
      final shortcut = find.byKey(const ValueKey('group-home'));
      expect(shortcut.hitTestable(), findsOneWidget);
      expect(t.getBottomRight(shortcut).dy, lessThanOrEqualTo(560));
      expect(
        find.textContaining(app.strings.get('gr_prepared')),
        findsOneWidget,
      );
      expect(t.takeException(), isNull);
      await t.pumpWidget(const SizedBox.shrink());
      expect(await app.saveGroups(_plan.copyWith(preconnect: false)), isTrue);
      await t.pumpAndSettle();
    },
    variant: const TargetPlatformVariant({
      TargetPlatform.linux,
      TargetPlatform.windows,
    }),
  );

  test('desktop codec agrees with the Go grouped routing wire fixture', () {
    const control = ControlCodec();
    final req = control.buildRequestFrame(
      requestId: 'g',
      payloadField: 63,
      payload: (ControlPayloadWriter()..string(1, '{"op":"status"}'))
          .takeBytes(),
    );
    expect(req.sublist(7), [
      0xfa,
      3,
      17,
      10,
      15,
      ...utf8.encode('{"op":"status"}'),
    ]);
    final response = control.frame(
      Uint8List.fromList([
        10,
        1,
        103,
        0xa2,
        2,
        15,
        10,
        13,
        ...utf8.encode('{"groups":[]}'),
      ]),
    );
    expect(
      control.decodeResponse(response, 'g').groupRouting?['groups'],
      isEmpty,
    );
    final flags = control.frame(
      Uint8List.fromList([
        10,
        1,
        103,
        0x7a,
        9,
        0xd8,
        4,
        1,
        0xe0,
        4,
        1,
        0xe8,
        4,
        1,
      ]),
    );
    final cap = control.decodeResponse(flags, 'g').capabilities!;
    expect(cap.groupRouting && cap.groupRuntime && cap.groupPreconnect, isTrue);
    final old = control.frame(Uint8List.fromList([10, 1, 103, 0x7a, 0]));
    expect(
      control.decodeResponse(old, 'g').capabilities!.groupRouting,
      isFalse,
    );
    expect(
      () => control.decodeResponse(response, 'g', requireEmptyAck: true),
      throwsA(isA<EngineException>()),
    );
  });
  test(
    'an immutable platform MRS becomes an independently wipeable buffer',
    () async {
      final data = Uint8List.fromList([0x28, 0xb5, 0x2f, 0xfd]);
      messenger.setMockMessageHandler(channel, (message) async {
        expect(codec.decodeMethodCall(message!).method, 'readMrsRuleSet');
        return codec.encodeSuccessEnvelope({
          'name': 'video.mrs',
          'bytes': data,
        }).asUnmodifiableView();
      });
      final file = (await pickMrsRuleSet())!;
      expect(file.name, 'video');
      final picked = file.bytes;
      expect(picked, data);
      picked.fillRange(0, picked.length, 0);
      expect(picked, [0, 0, 0, 0]);
      expect(data.first, 0x28);
    },
  );

  test('old profiles stay opt-in, rule lists remain independent', () {
    final old = UsqueProfile.defaultProfile();
    expect(old.toMap().containsKey('group_routing'), isFalse);
    final plan = _plan
        .add(const RuleSource.builtin('naver'), 'NAVER', _group.id)
        .add(const RuleSource.builtin('line'), 'LINE', _group.id)
        .add(
          RuleSource.fromMap({'kind': 'local', 'digest': 'a' * 64}),
          'addresses',
          _group.id,
          ip: true,
        );
    expect(plan.domains.map((r) => r.name), ['YouTube', 'LINE', 'NAVER']);
    expect(plan.ips.single.name, 'addresses');
    expect(
      GroupRoutingPlan.fromMap(jsonDecode(jsonEncode(plan.toMap())) as Map),
      plan,
    );
    expect(plan.removeGroup(_group.id).domains, isEmpty);
    expect(plan.removeGroup(_group.id).ips, isEmpty);
    expect(() => GroupExit.fromMap({'kind': 'unknown'}), throwsArgumentError);
  });

  testWidgets(
    'a subscription can be renamed without a new download or routing change',
    (t) async {
      const id = '70fabe20-4a41-4133-83fc-cd9e47ef10ae';
      final source = RuleSource.fromMap({
        'kind': 'https',
        'subscription_id': id,
        'digest': 'a' * 64,
        'previous': 'b' * 64,
      });
      final binding = _plan.domains.first.updated(source: source);
      final engine = _Engine(_plan.copyWith(domains: [binding]));
      engine.checks.add({
        'id': id,
        'result': 'MRS_DOWNLOAD_FAILED',
        'timestamp': 10000,
      });
      final app = await _start(t, engine);
      await t.pumpWidget(
        workflowHost(app, home: GroupRoutingScreen(controller: app)),
      );
      await t.pumpAndSettle();
      Future<void> tap(Finder item) async {
        await t.ensureVisible(item);
        await t.pumpAndSettle();
        await t.tap(item);
        await t.pumpAndSettle();
      }

      await tap(find.text('YouTube').first);
      expect(
        find.textContaining(app.strings.get('gr_download_failed')),
        findsOneWidget,
      );
      expect(
        find.textContaining(app.strings.get('gr_no_update')),
        findsOneWidget,
      );
      await tap(find.byKey(const ValueKey('rule-rename')));
      final field = find.byKey(const ValueKey('group-text'));
      final ok = find.widgetWithText(FilledButton, app.strings.get('continue'));
      await t.enterText(field, '影' * 43);
      await tap(ok);
      expect(find.text(app.strings.get('gr_name_error')), findsOneWidget);
      await t.enterText(field, '  视频  ');
      await tap(ok);
      expect(engine.writesTo, isEmpty);
      await tap(find.byKey(const ValueKey('group-apply')));
      expect(app.activeProfile.groupRouting!.domains.single.toMap(), {
        ...binding.toMap(),
        'name': '视频',
      });
      expect(
        engine.operations.where(
          (op) => {'refresh', 'subscribe', 'rollback'}.contains(op['op']),
        ),
        isEmpty,
      );
      await t.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets('region IP rules require consent and a separate exit binding', (
    t,
  ) async {
    final engine = _Engine(_plan);
    final app = await _start(t, engine);
    await t.pumpWidget(
      workflowHost(app, home: GroupRoutingScreen(controller: app)),
    );
    await t.pumpAndSettle();
    Future<void> tap(Finder item) async {
      await t.ensureVisible(item);
      await t.pumpAndSettle();
      await t.tap(item);
      await t.pumpAndSettle();
    }

    await tap(find.byKey(const ValueKey('open-rule-library')));
    await tap(find.byKey(const ValueKey('geoip-library')));
    final search = find.byKey(const ValueKey('geoip-search'));
    await t.enterText(search, 'Portugal');
    await t.pumpAndSettle();
    expect(find.byKey(const ValueKey('geoip-JP')), findsNothing);
    await tap(find.byKey(const ValueKey('geoip-PT')));
    expect(engine.operations.where((op) => op['op'] == 'subscribe'), isEmpty);
    await tap(
      find.widgetWithText(FilledButton, app.strings.get('gr_subscribe')),
    );
    expect(engine.operations.last, {'op': 'subscribe', 'geoip': 'PT'});
    await tap(find.widgetWithText(FilledButton, app.strings.get('continue')));
    await tap(find.byKey(ValueKey('bind-${_group.id}')));
    expect(engine.writesTo, isEmpty);
    await tap(find.byKey(const ValueKey('group-apply')));
    final next = app.activeProfile.groupRouting!;
    expect(next.ips.single.group, _group.id);
    expect(next.ips.single.source.geoip, 'PT');
    expect(next.groups.single.primary.country, 'DE');
    expect(next.domains.single.name, 'YouTube');
    expect(jsonEncode(next.toMap()), isNot(contains('https://')));
    await t.pumpWidget(const SizedBox.shrink());
  });

  testWidgets(
    'an affected upgrade shows one dismissible notice without enabling groups',
    (t) async {
      final engine = _Engine();
      engine.storedProfiles = [
        engine.storedProfiles.first.copyWith(geoDirectCountries: ['PT', 'JP']),
      ];
      final app = await _start(t, engine);
      await t.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(body: GroupRoutingShortcut(controller: app)),
        ),
      );
      await t.pumpAndSettle();
      expect(app.correctedRegions, ['PT']);
      expect(app.strings.bypassSummary(1, 1), '1 region · 1 custom target');
      expect(
        app.strings.bypassSummary(11, 21),
        '11 regions · 21 custom targets',
      );
      expect(
        find.byKey(const ValueKey('group-migration-notice')),
        findsOneWidget,
      );
      await app.dismissRegionCorrection();
      await t.pumpAndSettle();
      expect(
        find.byKey(const ValueKey('group-migration-notice')),
        findsNothing,
      );
      expect(app.activeProfile.groupRouting, isNull);
      expect(engine.writesTo, isEmpty);
      expect(engine.operations.where((e) => e['op'] == 'prepare'), isEmpty);
      await t.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets(
    'Home refreshes group admission on connection and ignores the previous read',
    (t) async {
      final engine = _Engine(_plan);
      final app = await _start(t, engine);
      engine.current = const EngineSnapshot(
        phase: ConnectionPhase.connectingH2,
      );
      await app.refreshSnapshot();
      final old = Completer<Map<String, Object?>>();
      engine.heldStatus = old;
      await t.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(body: GroupRoutingShortcut(controller: app)),
        ),
      );
      await t.pumpAndSettle();
      expect(engine.heldStatus, isNull);

      engine.stage = 'ready';
      engine.current = const EngineSnapshot(phase: ConnectionPhase.connected);
      await app.refreshSnapshot();
      expect(app.snapshot.isConnected, isTrue);
      await t.pump();
      await t.pumpAndSettle();
      expect(find.textContaining('1/1 · Ready'), findsOneWidget);

      old.complete({'revision': _plan.revision, 'admitted': false});
      await t.pumpAndSettle();
      expect(find.textContaining('1/1 · Ready'), findsOneWidget);
      int reads() =>
          engine.operations.where((op) => op['op'] == 'status').length;
      final before = reads();
      await t.pump(const Duration(seconds: 4));
      await t.pumpAndSettle();
      expect(reads(), before + 1);
      await t.pumpWidget(const SizedBox.shrink());
    },
    variant: const TargetPlatformVariant({
      TargetPlatform.linux,
      TargetPlatform.windows,
    }),
  );

  testWidgets(
    'groups show admission during a cold Home retry without enabling standby',
    (t) async {
      final engine = _Engine(_plan)
        ..stage = 'ready'
        ..admitted = true;
      final app = await _start(t, engine);
      engine.current = const EngineSnapshot(
        phase: ConnectionPhase.connectingH3,
      );
      await app.refreshSnapshot();
      await t.pump();
      await t.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(body: GroupRoutingShortcut(controller: app)),
        ),
      );
      await t.pumpAndSettle();
      expect(find.textContaining('1/1 · Ready'), findsOneWidget);
      await t.tap(find.byKey(const ValueKey('group-home')));
      await t.pumpAndSettle();
      expect(find.textContaining('Ready'), findsWidgets);
      expect(find.textContaining('Prepared · Not connected'), findsNothing);
      engine.stage = 'mismatch';
      engine.observedCountry = 'JP';
      await t.pump(const Duration(seconds: 4));
      await t.pumpAndSettle();
      expect(
        find.textContaining(app.strings.get('gr_mismatch')),
        findsOneWidget,
      );
      expect(find.textContaining('IPv4 · Japan'), findsOneWidget);
      expect(engine.prepared, isFalse);
      await t.pumpWidget(const SizedBox.shrink());
    },
  );

  testWidgets(
    'an open shortcut follows probes and keyboard dismissal releases its timer',
    (t) async {
      final engine = _Engine(
        _plan.copyWith(
          preconnect: true,
          groups: [_group.updated(requireUdp: true)],
        ),
      )..stage = 'verifying';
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
      expect(find.textContaining('Verifying exit'), findsWidgets);
      engine.stage = 'udp_required';
      engine.udpState = 'accepted';
      await t.pump(const Duration(seconds: 4));
      await t.pumpAndSettle();
      expect(find.textContaining('UDP accepted'), findsOneWidget);
      engine.stage = 'ready';
      engine.udpState = 'verified';
      await t.pump(const Duration(seconds: 4));
      await t.pumpAndSettle();
      expect(find.textContaining('UDP verified'), findsOneWidget);
      expect(find.textContaining('Prepared · Not connected'), findsWidgets);
      await t.sendKeyEvent(LogicalKeyboardKey.escape);
      await t.pumpAndSettle();
      expect(find.byKey(ValueKey('quick-${_group.id}')), findsNothing);
      await t.pumpWidget(const SizedBox.shrink());
      final count = engine.operations
          .where((op) => op['op'] == 'status')
          .length;
      await t.pump(const Duration(seconds: 8));
      expect(
        engine.operations.where((op) => op['op'] == 'status').length,
        count,
      );
      app.setUiVisible(false);
      await t.pump(const Duration(seconds: 28));
      expect(engine.prepared, isTrue);
      expect(engine.owners, isNotEmpty);
      app.setUiVisible(true);
      expect(await app.saveGroups(_plan.copyWith(preconnect: false)), isTrue);
      await t.pumpAndSettle();
      expect(engine.prepared, isFalse);
      expect(engine.owners, isEmpty);
    },
    variant: TargetPlatformVariant.only(TargetPlatform.windows),
  );

  testWidgets(
    'a shortcut warns before dropping country checks or exposing a direct address',
    (t) async {
      final engine = _Engine(_plan);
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
      await t.tap(find.byKey(ValueKey('quick-${_group.id}')));
      await t.pumpAndSettle();
      final direct = find.widgetWithText(
        ChoiceChip,
        app.strings.get('gr_direct'),
      );
      await t.ensureVisible(direct);
      await t.tap(direct);
      await t.pumpAndSettle();
      expect(
        find.textContaining(app.strings.get('gr_direct_warning')),
        findsOneWidget,
      );
      expect(
        find.textContaining(
          app.strings
              .get('gr_release_country')
              .replaceAll('{country}', 'Germany'),
        ),
        findsOneWidget,
      );
      await t.tap(find.text(app.strings.get('cancel')).last);
      await t.pumpAndSettle();
      expect(engine.writesTo, isEmpty);
      expect(app.activeProfile.groupRouting, _plan);
      await t.pumpWidget(const SizedBox.shrink());
    },
  );

  for (final enabled in [false, true]) {
    testWidgets(
      'switching group routing from $enabled explains reconnection before applying',
      (t) async {
        final saved = _plan.copyWith(enabled: enabled, preconnect: true);
        final engine = _Engine(saved)
          ..current = EngineSnapshot(
            phase: enabled
                ? ConnectionPhase.connectingH3
                : ConnectionPhase.connected,
          );
        final app = await _start(t, engine);
        await t.pumpWidget(
          workflowHost(app, home: GroupRoutingScreen(controller: app)),
        );
        await t.pumpAndSettle();
        Future<void> tapKey(String id) async {
          final target = find.byKey(ValueKey(id));
          await t.ensureVisible(target);
          await t.pumpAndSettle();
          await t.tap(target);
          await t.pumpAndSettle();
        }

        SwitchListTile standby() => t.widget<SwitchListTile>(
          find.byKey(const ValueKey('groups-preconnect')),
        );
        expect(standby().value, enabled);
        expect(standby().onChanged != null, enabled);
        await tapKey('groups-enable');
        expect(standby().value, !enabled);
        expect(standby().onChanged != null, !enabled);
        await tapKey('group-apply');
        expect(find.text(app.strings.get('gr_reconnect')), findsOneWidget);
        expect(find.text(app.strings.get('gr_stop')), findsNothing);
        await t.tap(find.text(app.strings.get('cancel')).last);
        await t.pumpAndSettle();
        expect(engine.writesTo, isEmpty);
        expect(app.activeProfile.groupRouting!.enabled, enabled);
        await tapKey('groups-enable');
        expect(standby().value, enabled);
        expect(app.activeProfile.groupRouting!.preconnect, isTrue);
        await t.pumpWidget(const SizedBox.shrink());
      },
    );
  }

  testWidgets('DNS choices and a UDP disclosure stay inside the draft', (
    t,
  ) async {
    final engine = _Engine(_plan);
    final app = await _start(t, engine);
    await t.pumpWidget(
      workflowHost(app, home: GroupRoutingScreen(controller: app)),
    );
    await t.pumpAndSettle();
    Future<void> tapKey(String id) async {
      final item = find.byKey(ValueKey(id));
      await t.ensureVisible(item);
      await t.pumpAndSettle();
      await t.tap(item);
      await t.pumpAndSettle();
    }

    final exceptions = find.text(app.strings.get('gr_real_exceptions'));
    expect(exceptions, findsOneWidget);
    await tapKey('group-real-ip');
    expect(exceptions, findsNothing);
    await tapKey('group-fake-ip');
    expect(exceptions, findsOneWidget);
    await tapKey(_group.id);
    expect(find.textContaining('Cloudflare STUN'), findsOneWidget);
    await tapKey('group-require-udp');
    await tapKey('group-finish');
    expect(engine.writesTo, isEmpty);
    await tapKey('group-apply');
    expect(app.activeProfile.groupRouting!.groups.first.requireUdp, isTrue);
    expect(app.activeProfile.groupRouting!.realIp, isFalse);
    await t.pumpWidget(const SizedBox.shrink());
  });

  testWidgets('all supported locales fit at 200 percent in both themes', (
    t,
  ) async {
    t.view.physicalSize = const Size(360, 790);
    t.view.devicePixelRatio = 1;
    addTearDown(t.view.resetPhysicalSize);
    addTearDown(t.view.resetDevicePixelRatio);
    final app = await _start(t, _Engine(_plan));
    for (final locale in LocalePreference.values.skip(1)) {
      app.localePreference = locale;
      for (final dark in [false, true]) {
        await t.pumpWidget(
          workflowHost(
            app,
            scale: 2,
            dark: dark,
            home: GroupRoutingScreen(controller: app),
          ),
        );
        await t.pumpAndSettle();
        expect(find.text(app.strings.get('gr_title')), findsWidgets);
        expect(t.takeException(), isNull, reason: '${locale.name}, dark=$dark');
      }
    }
    await t.pumpWidget(const SizedBox.shrink());
  });

  testWidgets(
    'standby is opt-in, keyed to the account and released after Android background grace',
    (t) async {
      final engine = _Engine(_plan.copyWith(preconnect: true));
      final app = await _start(t, engine);
      await t.pumpAndSettle();
      expect(engine.operations.single, {
        'op': 'prepare',
        'account': app.activeProfileId,
        'revision': 3,
      });
      expect(engine.prepared, isTrue);
      expect(engine.owners, isNotEmpty);
      expect(engine.lastConnectedProfile, isNull);
      expect(app.snapshot.phase, ConnectionPhase.disconnected);
      app.setObservationVisible(false);
      await t.pump(const Duration(seconds: 12));
      app.setObservationVisible(true);
      await t.pumpAndSettle();
      expect(engine.prepared, isTrue);
      app.setObservationVisible(false);
      await t.pump(const Duration(seconds: 31));
      expect(engine.prepared, isFalse);
      expect(engine.owners, isEmpty);
      app.setObservationVisible(true);
      await t.pumpAndSettle();
      expect(engine.prepared, isTrue);
      expect(engine.lastConnectedProfile, isNull);
      app.setObservationVisible(false);
      await t.pump(const Duration(seconds: 31));
      expect(engine.owners, isEmpty);
      await t.pumpWidget(const SizedBox.shrink());
    },
    variant: TargetPlatformVariant.only(TargetPlatform.android),
  );

  testWidgets(
    'saved revisions reject stale edits and do not write home exits',
    (t) async {
      final engine = _Engine(_plan);
      final app = await _start(t, engine);
      final original = app.activeProfile;
      final change = _plan.replace(
        _group.updated(primary: const GroupExit.country('JP')),
      );
      expect(await app.saveGroups(change), isTrue, reason: app.lastError);
      expect(engine.writesTo, [
        ['group_routing'],
      ]);
      expect(app.activeProfile.groupRouting?.revision, 4);
      expect(app.activeProfile.exitRegion, original.exitRegion);
      expect(await app.saveGroups(change), isFalse);
      expect(engine.writesTo.length, 1);
      expect(engine.prepared, isFalse);
    },
  );
  testWidgets(
    'standby does not turn on when the app only shows the settings or checks a match',
    (t) async {
      final engine = _Engine(_plan);
      final app = await _start(t, engine);
      t.view.physicalSize = const Size(390, 800);
      t.view.devicePixelRatio = 1;
      addTearDown(t.view.resetPhysicalSize);
      addTearDown(t.view.resetDevicePixelRatio);
      await t.pumpWidget(
        workflowHost(app, home: GroupRoutingScreen(controller: app)),
      );
      await t.pumpAndSettle();
      final field = find.byKey(const ValueKey('group-test-domain'));
      await t.ensureVisible(field);
      await t.enterText(field, 'www.youtube.com');
      await t.pumpAndSettle();
      final check = find.text(app.strings.get('gr_preview')).last;
      await t.ensureVisible(check);
      await t.tap(check);
      await t.pumpAndSettle();
      expect(engine.operations.any((e) => e['op'] == 'preview'), isTrue);
      expect(engine.operations.any((e) => e['op'] == 'prepare'), isFalse);
      expect(engine.writesTo, isEmpty);
      expect(find.textContaining('YouTube → Video'), findsOneWidget);
      expect(find.textContaining('Domain suffix · #1'), findsOneWidget);
      await t.pumpWidget(const SizedBox.shrink());
    },
  );
}
