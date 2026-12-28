import 'dart:async';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/tunnel_hosts_screen.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/state/app_controller.dart';

import 'endpoint_selection_test.dart' show EndpointEngine, screen;
import 'ui_workflow_test.dart' show fieldWithLabel, workflowHost;

class _HostEngine extends EndpointEngine implements TunnelHostClient {
  Completer<void>? pendingSave;
  Completer<Map<String, Object?>>? pendingList;
  Object? listError;
  Object? saveError;
  final hostCalls = <String>[];
  final host = <String, Object?>{
    'id': 'host-1',
    'revision': 2,
    'name': 'Docs',
    'kind': 'public',
    'hostname': 'docs.example.org',
    'origin': '127.0.0.1:3100',
    'https': false,
    'account': '',
    'zone': '',
    'managed': false,
    'tunnel_id': 'test-tunnel',
    'egress': 'warp',
  };
  @override
  Future<Map<String, Object?>> tunnelHostCommand(
    Map<String, Object?> command, {
    String token = '',
    String apiToken = '',
  }) async {
    expect(token, isEmpty);
    expect(apiToken, isEmpty);
    hostCalls.add(command['action']! as String);
    switch (command['action']) {
      case 'list':
        if (listError case final error?) throw error;
        if (pendingList != null) return pendingList!.future;
        return {
          'hosts': [
            {
              'draft': host,
              'status': {'phase': 'stopped', 'protocol': ''},
              'journal': false,
            },
          ],
          'installed': true,
          'active': 0,
          'epoch': 'fresh',
        };
      case 'save':
        await pendingSave?.future;
        if (saveError case final error?) throw error;
        return {};
      case 'review':
        expect(command['purpose'], 'start');
        return {'draft': host, 'approval': 'receipt', 'sha256': 'abc'};
      case 'start':
        expect(command['id'], 'host-1');
        expect(command['revision'], 2);
        expect(command['approval'], 'receipt');
        return {};
      default:
        throw StateError('Unexpected request');
    }
  }
}

void main() {
  testWidgets(
    'desktop tunnel draft guards Back, rail and an in-flight save',
    (t) async {
      final engine = _HostEngine();
      final app = await screen(t, engine)
        ..section = AppSection.settings;
      await t.pumpWidget(workflowHost(app));
      await t.pumpAndSettle();
      final s = app.strings;
      Future<void> tap(String text) async {
        final control = find.text(text).last;
        await t.ensureVisible(control);
        await t.pumpAndSettle();
        await t.tap(control);
        await t.pumpAndSettle();
      }

      await tap('Cloudflare Tunnel');
      await tap(s.get('edit'));
      final name = fieldWithLabel(s.get('tunnelName'));
      await t.enterText(name, 'Work');
      await t.pump();
      await tap(s.get('nav_home'));
      await tap(s.get('keep_editing'));
      expect(find.text('Work'), findsOneWidget);
      await t.enterText(name, 'Docs');
      await t.pumpAndSettle();
      await t.binding.handlePopRoute();
      await t.pumpAndSettle();
      expect(find.text(s.get('discard_changes_title')), findsNothing);
      await tap(s.get('edit'));
      await t.enterText(name, 'New title');
      engine.pendingSave = Completer<void>();
      await tap(s.get('tunnelOffline'));
      expect(engine.hostCalls, contains('save'));
      await tap(s.get('nav_home'));
      expect(app.section, AppSection.settings);
      expect(find.text('New title'), findsOneWidget);
      engine.pendingSave!.complete();
      await t.pumpAndSettle();
      expect(find.text('New title'), findsNothing);
      await tap(s.get('nav_home'));
      expect(app.section, AppSection.home);
    },
    variant: TargetPlatformVariant.only(TargetPlatform.windows),
  );

  testWidgets('audit3 no editor with a permanently missing epoch', (
    tester,
  ) async {
    final engine = _HostEngine()
      ..pendingList = Completer<Map<String, Object?>>();
    final app = await screen(tester, engine);
    await tester.pumpWidget(
      workflowHost(
        app,
        dark: false,
        scale: 1,
        home: TunnelHostsScreen(controller: app),
      ),
    );
    await tester.pump();
    final button = find.ancestor(
      of: find.text(app.strings.get('tunnelHost')),
      matching: find.byWidgetPredicate((w) => w is FilledButton),
    );
    final enabled = tester.widget<FilledButton>(button.first).onPressed != null;
    engine.pendingList!.complete({'hosts': [], 'active': 0, 'epoch': 'fresh'});
    await tester.pumpAndSettle();
    expect(enabled, false, reason: 'opening now captures null epoch');
  });
  test('port ranges are explicit and naked addresses mean one host', () {
    final rules = parseTunnelRules('10.0.0.2 TCP 22\nfd00::1 udp 1000-2000');
    expect(rules.first['cidr'], '10.0.0.2/32');
    expect(rules.last['cidr'], 'fd00::1/128');
    expect(rules.last['last'], 2000);
    for (final line in [
      '',
      '10.0.0.1 TCP',
      '10.0.0.1 ANY 53',
      '10.0.0.1 TCP 1-65535',
      '10.0.0.1 UDP 0',
      '10.0.0.1 UDP 6-5',
    ]) {
      expect(() => parseTunnelRules(line), throwsFormatException);
    }
  });
  testWidgets(
    'no implicit start, cancel review, then explicitly approve a public site',
    (tester) async {
      final engine = _HostEngine();
      final AppController app = await screen(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          dark: false,
          scale: 1,
          home: TunnelHostsScreen(controller: app),
        ),
      );
      await tester.pumpAndSettle();
      final start = app.strings.get('tunnelStart');
      expect(engine.hostCalls, ['list']);
      expect(find.text('Docs'), findsOneWidget);
      await tester.tap(find.text(start));
      await tester.pumpAndSettle();
      expect(find.text(app.strings.get('tunnelWarnPublic')), findsOneWidget);
      expect(
        tester
            .widget<FilledButton>(find.widgetWithText(FilledButton, start).last)
            .onPressed,
        isNull,
      );
      await tester.tap(find.text(app.strings.get('cancel')));
      await tester.pumpAndSettle();
      expect(engine.hostCalls, isNot(contains('start')));
      await tester.tap(find.text(start));
      await tester.pumpAndSettle();
      await tester.tap(find.byType(Checkbox).last);
      await tester.pumpAndSettle();
      await tester.tap(find.text(start).last);
      await tester.pumpAndSettle();
      expect(engine.hostCalls.where((a) => a == 'start'), hasLength(1));
      expect(tester.takeException(), isNull);
    },
  );
  testWidgets('only a missing feature blames the version', (tester) async {
    final engine = _HostEngine();
    final app = await screen(tester, engine);
    for (final (error, message) in [
      (
        const EngineException('TUNNEL_UNAVAILABLE', ''),
        app.strings.get('tunnelUnknown'),
      ),
      (
        const EngineException('ENGINE_REQUEST_TIMEOUT', ''),
        app.strings.get('operation_timeout'),
      ),
      (
        const EngineException('TUNNEL_STORAGE_FAILED', ''),
        '${app.strings.get('tunnelFailed')} (TUNNEL_STORAGE_FAILED)',
      ),
    ]) {
      engine.listError = error;
      await tester.pumpWidget(
        workflowHost(
          app,
          dark: false,
          scale: 1,
          home: TunnelHostsScreen(key: ValueKey(error.code), controller: app),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text(message), findsOneWidget, reason: error.code);
    }
  });
  testWidgets('the editor names its fields and explains invalid input', (
    tester,
  ) async {
    final engine = _HostEngine();
    final app = await screen(tester, engine);
    final s = app.strings;
    await tester.pumpWidget(
      workflowHost(
        app,
        dark: false,
        scale: 1,
        home: TunnelHostsScreen(controller: app),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text(s.get('edit')));
    await tester.pumpAndSettle();
    expect(find.text(s.get('tunnelName')), findsOneWidget);
    expect(find.text(s.get('tunnelAddress')), findsOneWidget);

    final save = find.text(s.get('tunnelOffline'));
    Future<void> submit() async {
      await tester.ensureVisible(save);
      await tester.tap(save);
      await tester.pumpAndSettle();
    }

    await tester.enterText(find.widgetWithText(TextField, 'Docs'), '');
    await submit();
    expect(find.text(s.get('tunnelInvalid')), findsOneWidget);
    expect(engine.hostCalls, isNot(contains('save')));

    await tester.enterText(find.byType(TextField).first, 'Docs');
    for (final (code, key) in [
      ('TUNNEL_INVALID_DRAFT', 'tunnelInvalid'),
      ('TUNNEL_STORAGE_FAILED', 'tunnelFailed'),
    ]) {
      engine.saveError = EngineException(code, '');
      await submit();
      expect(find.text('${s.get(key)} ($code)'), findsOneWidget);
    }
  });
  testWidgets('the existing tunnel line is shown only while it applies', (
    tester,
  ) async {
    final engine = _HostEngine();
    final app = await screen(tester, engine);
    await tester.pumpWidget(
      workflowHost(
        app,
        dark: false,
        scale: 1,
        home: TunnelHostsScreen(controller: app),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text(app.strings.get('tunnelHost')));
    await tester.pumpAndSettle();
    final managed = find.text(app.strings.get('tunnelManaged'));
    final existing = find.text(app.strings.get('tunnelExisting'));
    expect(existing, findsOneWidget);
    await tester.ensureVisible(managed);
    await tester.tap(managed);
    await tester.pumpAndSettle();
    expect(managed, findsOneWidget);
    expect(existing, findsNothing);
  });
}
