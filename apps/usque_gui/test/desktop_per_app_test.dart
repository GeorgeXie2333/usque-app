import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart' show LogicalKeyboardKey, MethodChannel;
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/core/usque_theme.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/per_app_proxy_screen.dart';
import 'package:usque/screens/settings_screen.dart';
import 'package:usque/services/control_codec.dart';
import 'package:usque/services/desktop_engine_client.dart';
import 'package:usque/services/desktop_engine_transport.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/state/app_controller.dart';

import 'app_test.dart' show FakeEngineClient;
import 'ui_workflow_test.dart' show workflowHost;

const _caps = EngineCapabilities(
  desktopPerAppDrafts: true,
  desktopPerAppEnforcement: true,
);
const _selection = PerAppProxySettings(
  mode: PerAppMode.exclude,
  packageNames: ['/opt/protected'],
  bypassPackageNames: ['/opt/direct'],
);
const _op = '55555555-5555-4555-b555-555555555555';
const _codec = ControlCodec();

Uint8List _settings({int mode = 3}) =>
    (ControlPayloadWriter()
          ..enumeration(1, mode)
          ..string(2, '/opt/protected')
          ..string(3, '/opt/direct'))
        .takeBytes();

Uint8List _draft({int mode = 3, String revision = 'old', String op = ''}) =>
    (ControlPayloadWriter()
          ..message(1, _settings(mode: mode))
          ..string(2, revision)
          ..string(3, op))
        .takeBytes();

Uint8List _page(List<String> paths, {int next = 0}) {
  final writer = ControlPayloadWriter();
  for (final path in paths) {
    writer.message(1, (ControlPayloadWriter()..string(1, path)).takeBytes());
  }
  writer.unsigned(2, next);
  return writer.takeBytes();
}

// Compare the complete request, including the expected revision, both lists
// and operation id, instead of echoing a fixture regardless of the payload.
class _Exchange {
  _Exchange({this.events});
  final Stream<Uint8List>? events;
  VoidCallback? duringRequest;
  final requests = <Uint8List>[];
  final replies = <Uint8List>[];
  late final client = DesktopEngineClient.forTest(
    transport: DesktopEngineTransport.forTest(
      requestIdFactory: () => 'test',
      rawEventFrames: events,
      exchange: (request) async {
        requests.add(request);
        duringRequest?.call();
        return replies.removeAt(0);
      },
    ),
  );

  void reply(int field, Uint8List body) {
    replies.add(
      _codec.frame(
        (ControlPayloadWriter()
              ..string(1, 'test')
              ..message(field, body))
            .takeBytes(),
      ),
    );
  }

  Future<void> negotiate({
    bool drafts = true,
    bool enforcement = true,
    bool sessions = false,
  }) async {
    reply(
      15,
      (ControlPayloadWriter()
            ..boolean(65, true)
            ..boolean(66, drafts)
            ..boolean(67, enforcement)
            ..boolean(68, sessions))
          .takeBytes(),
    );
    final caps = await client.getCapabilities();
    expect(caps?.perAppProxy, isTrue);
    expect(caps?.supportsDesktopPerApp, drafts && enforcement);
  }

  Future<DesktopPerAppDraft> save() => client.saveDesktopPerAppDraft(
    _selection,
    expectedRevision: 'old',
    operationId: _op,
  );

  void expectRequest(int index, int field, [Uint8List? payload]) {
    expect(
      requests[index],
      _codec.buildRequestFrame(
        requestId: 'test',
        payloadField: field,
        payload: payload ?? Uint8List(0),
      ),
    );
  }
}

class _DraftEngine extends FakeEngineClient implements DesktopPerAppClient {
  PerAppProxySettings selection = _selection;
  int reads = 0;
  String draftRevision = 'old';
  bool failRead = false;
  bool staleReceipt = false;
  String? savedOperation;
  PerAppProxySettings? saved;

  @override
  Future<EngineCapabilities?> getCapabilities() async => _caps;

  @override
  Future<DesktopPerAppDraft> readDesktopPerAppDraft() async {
    reads++;
    if (failRead) throw StateError('private path');
    return DesktopPerAppDraft(settings: selection, revision: draftRevision);
  }

  @override
  Future<DesktopPerAppDraft> saveDesktopPerAppDraft(
    PerAppProxySettings settings, {
    required String expectedRevision,
    required String operationId,
  }) async {
    if (expectedRevision != 'old') throw StateError('wrong revision');
    savedOperation = operationId;
    saved = settings;
    if (!staleReceipt) {
      selection = settings;
      draftRevision = 'new';
    }
    return DesktopPerAppDraft(
      settings: settings,
      revision: 'new',
      operationId: staleReceipt ? 'wrong' : operationId,
    );
  }
}

const _sessionCaps = EngineCapabilities(
  desktopPerAppDrafts: true,
  desktopPerAppEnforcement: true,
  desktopPerAppSessions: true,
);
const _token = '12121212-1212-4242-8888-121212121212';
const _successor = '34343434-3434-4444-9999-343434343434';
const _direct = r'C:\Program Files\Browser\client.exe';
const _protected = r'C:\Program Files\Work\client.exe';

class _SessionEngine extends _DraftEngine
    implements DesktopPerAppSessionClient {
  _SessionEngine() {
    selection = const PerAppProxySettings(
      mode: PerAppMode.include,
      packageNames: [_protected],
      bypassPackageNames: [_direct, _protected],
    );
    installedApps = [];
  }
  DesktopPerAppStatus status = const DesktopPerAppStatus(
    phase: DesktopPerAppPhase.ready,
    token: _token,
    directLimit: 16,
  );
  int changes = 0;
  bool staleAction = false;
  bool needsPolicies = false;
  bool loseStatus = false;
  bool loseRetirement = false;
  int catalogReads = 0;

  @override
  Future<List<InstalledAppInfo>> listInstalledApps() async {
    catalogReads++;
    return super.listInstalledApps();
  }

  Completer<DesktopPerAppStatus>? nextPoll;
  Completer<DesktopPerAppStatus>? heldPoll;
  DesktopPerAppReview? reviewed;

  @override
  Future<EngineCapabilities?> getCapabilities() async => _sessionCaps;

  @override
  Future<DesktopPerAppStatus> readDesktopPerAppStatus() async {
    if (nextPoll case final poll?) {
      heldPoll = poll;
      nextPoll = null;
      return poll.future;
    }
    if (loseStatus) throw StateError('private test error');
    return status;
  }

  @override
  Future<DesktopPerAppStatus> changeDesktopPerAppSession({
    required String token,
    required String operationId,
    required DesktopPerAppReview? review,
  }) async {
    if (status.token != token) throw StateError('stale command');
    changes++;
    if (review != null && review.revision != draftRevision) {
      throw const EngineException('PER_APP_REVISION_CONFLICT', 'private path');
    }
    if (needsPolicies) {
      throw const EngineException('PER_APP_ROUTE_POLICIES', 'private path');
    }
    if (loseRetirement && review == null) {
      status = const DesktopPerAppStatus(
        phase: DesktopPerAppPhase.interrupted,
        token: _token,
        directLimit: 16,
      );
      throw const EngineException('PER_APP_RETIRE_UNCONFIRMED', 'private path');
    }
    reviewed = review;
    final next = DesktopPerAppStatus(
      phase: review == null
          ? DesktopPerAppPhase.ready
          : DesktopPerAppPhase.active,
      token: token == _token ? _successor : _token,
      operationId: staleAction ? _op : operationId,
      directCount: review?.direct.length ?? 0,
      directLimit: 16,
      appliedRevision: review?.revision ?? '',
    );
    if (!staleAction) status = next;
    return next;
  }
}

Uint8List _sessionMessage({
  int phase = 4,
  String token = _token,
  String revision = '',
  String operation = '',
  int count = 0,
  int limit = 16,
  bool duplicate = false,
}) {
  final body = ControlPayloadWriter()
    ..enumeration(1, phase)
    ..string(2, token)
    ..string(3, revision)
    ..string(4, operation)
    ..unsigned(5, count)
    ..unsigned(6, limit);
  if (duplicate) body.enumeration(1, phase);
  return body.takeBytes();
}

void main() {
  final ipcError = throwsA(
    isA<EngineException>().having(
      (error) => error.code,
      'code',
      'ENGINE_IPC_INVALID_RESPONSE',
    ),
  );
  final unavailable = throwsA(
    isA<EngineException>().having(
      (error) => error.code,
      'code',
      'PER_APP_UNAVAILABLE',
    ),
  );

  test('validates local desktop paths and UTF-8 boundaries per platform', () {
    bool windows(String path) => PerAppProxySettings.isValidDesktopPath(
      path,
      platform: TargetPlatform.windows,
    );
    expect(windows(r'C:\Program Files\App\app.exe'), isTrue);
    expect(windows(r'\\?\c:\Apps\app.EXE'), isTrue);
    for (final path in [
      '/usr/bin/curl',
      r'\\server\share\app.exe',
      r'\\.\c:\app.exe',
      r'\\?\UNC\server\share\app.exe',
      r'C:\bad\.\app.exe',
      r'C:\bad\..\app.exe',
      r'C:\path\\app.exe',
      r'C:\App\CON.exe',
      r'C:\App\.exe',
      r'C:\App\app.cmd',
      r'C:\Apps\app:other.exe',
      r'C:\App.\tool.exe',
    ]) {
      expect(windows(path), isFalse, reason: path);
    }
    bool posix(String path) => PerAppProxySettings.isValidDesktopPath(
      path,
      platform: TargetPlatform.linux,
    );
    expect(posix('/usr/bin/curl'), isTrue);
    expect(
      PerAppProxySettings.isValidDesktopPath(
        '/Applications/App.app',
        platform: TargetPlatform.macOS,
      ),
      isTrue,
    );
    expect(posix('/${'界' * 1365}'), isTrue);
    expect(posix('/${'界' * 1365}a'), isFalse);
    for (final path in [
      r'C:\app.exe',
      '/a/../b',
      '//app',
      '/a/./b',
      '/a/',
      '/a\u0000b',
      '/a\u0085b',
      '/a\ud800',
    ]) {
      expect(posix(path), isFalse);
    }
    expect(_selection.validationError(), 'INVALID_ARGUMENT');
  });

  group('desktop IPC', () {
    setUp(() => debugDefaultTargetPlatformOverride = TargetPlatform.linux);
    tearDown(() => debugDefaultTargetPlatformOverride = null);

    test('bounds both lists before encoding, including inactive entries', () {
      final items = List.generate(512, (i) => '/app$i');
      expect(
        _selection
            .copyWith(packageNames: items)
            .validationError(desktopPaths: true),
        isNull,
      );
      expect(
        _selection
            .copyWith(packageNames: [...items, '/one-more'])
            .validationError(desktopPaths: true),
        'PER_APP_LIMIT',
      );
      final long = List.generate(40, (i) => '/app$i${'界' * 1300}');
      expect(
        _selection
            .copyWith(packageNames: long, bypassPackageNames: long)
            .validationError(desktopPaths: true),
        'PER_APP_LIMIT',
      );
      // The selection alone fits. Once the v2 receipt is included it exceeds
      // the storage budget and should be rejected before sending the RPC.
      final nearLimit = List.generate(
        64,
        (i) => '/${i.toString().padLeft(2, '0')}${'a' * 4087}',
      );
      expect(
        _selection
            .copyWith(packageNames: nearLimit)
            .validationError(desktopPaths: true),
        'PER_APP_LIMIT',
      );
      expect(
        _selection
            .copyWith(packageNames: ['invalid'])
            .validationError(desktopPaths: true),
        'PER_APP_INVALID_PATH',
      );
    });

    test('a Windows review folds only eligible ASCII paths', () {
      const protected = r'C:\Apps\Key.exe';
      const duplicate = r'C:\APPS\KEY.EXE';
      // U+212A is the Kelvin sign. Full Unicode lowercasing maps it to k.
      const nonAscii = 'C:\\Apps\\\u212Aey.exe';

      DesktopPerAppReview review(PerAppMode mode, List<String> apps) =>
          DesktopPerAppReview(
            DesktopPerAppDraft(
              revision: 'saved',
              settings: PerAppProxySettings(
                mode: mode,
                packageNames: apps,
                bypassPackageNames: const [duplicate, _direct],
              ),
            ),
          );

      final overlap = review(PerAppMode.include, [protected]);
      expect(overlap.direct, [_direct]);
      expect(overlap.fits(16), isTrue);
      final mixed = review(PerAppMode.include, [nonAscii]);
      expect(mixed.direct, [duplicate, _direct]);
      expect(mixed.fits(16), isFalse);
      expect(
        review(PerAppMode.include, [duplicate, protected]).fits(16),
        isFalse,
      );
      expect(review(PerAppMode.exclude, [nonAscii]).fits(16), isTrue);
    });

    test(
      'a saved list cannot activate without a fresh session receipt',
      () async {
        final x = _Exchange();
        await x.negotiate();
        await expectLater(x.client.readDesktopPerAppStatus(), unavailable);
        await x.negotiate(sessions: true);
        x.reply(33, _draft(mode: 2));
        final draft = await x.client.readDesktopPerAppDraft();
        final review = DesktopPerAppReview(draft);
        expect(review.scope, ['/opt/protected', '/opt/direct']);
        await expectLater(
          x.client.changeDesktopPerAppSession(
            token: _token,
            operationId: _op,
            review: review,
          ),
          unavailable,
        );
        x.reply(34, _sessionMessage());
        final ready = await x.client.readDesktopPerAppStatus();
        x.expectRequest(3, 60);
        x.reply(
          34,
          _sessionMessage(
            phase: 5,
            token: _successor,
            operation: _op,
            revision: 'old',
            count: 1,
          ),
        );
        final active = await x.client.changeDesktopPerAppSession(
          token: ready.token,
          operationId: _op,
          review: review,
        );
        x.expectRequest(
          4,
          61,
          (ControlPayloadWriter()
                ..string(1, _token)
                ..string(3, _op)
                ..string(2, 'old')
                ..boolean(4, true)
                ..string(5, '/opt/protected')
                ..string(5, '/opt/direct'))
              .takeBytes(),
        );
        expect(active.active, isTrue);
        await expectLater(
          x.client.changeDesktopPerAppSession(
            token: ready.token,
            operationId: _op,
            review: null,
          ),
          unavailable,
        );
        x.reply(34, _sessionMessage(operation: _token));
        final stopped = await x.client.changeDesktopPerAppSession(
          token: active.token,
          operationId: _token,
          review: null,
        );
        x.expectRequest(
          5,
          61,
          (ControlPayloadWriter()
                ..string(1, _successor)
                ..string(3, _token))
              .takeBytes(),
        );
        expect(stopped.ready, isTrue);
      },
    );

    test(
      'bad or conflicting session replies cannot authorize a second write',
      () async {
        final x = _Exchange();
        await x.negotiate(sessions: true);
        for (final bad in [
          _sessionMessage(phase: 5),
          _sessionMessage(duplicate: true),
          _sessionMessage(phase: 0),
          _sessionMessage(phase: 99),
          _sessionMessage(count: 2),
          _sessionMessage(limit: 0),
          _sessionMessage(token: 'invalid'),
          _sessionMessage(phase: 5, count: 18, revision: 'old', operation: _op),
        ]) {
          x.reply(34, bad);
          await expectLater(x.client.readDesktopPerAppStatus(), ipcError);
        }
        x.reply(33, _draft());
        final review = DesktopPerAppReview(
          await x.client.readDesktopPerAppDraft(),
        );
        x.reply(34, _sessionMessage());
        await x.client.readDesktopPerAppStatus();
        x.reply(
          34,
          _sessionMessage(phase: 5, revision: 'old', operation: _op, count: 1),
        );
        await expectLater(
          x.client.changeDesktopPerAppSession(
            token: _token,
            operationId: _op,
            review: review,
          ),
          ipcError,
        );
        final length = x.requests.length;
        await expectLater(
          x.client.changeDesktopPerAppSession(
            token: _token,
            operationId: _op,
            review: review,
          ),
          unavailable,
        );
        expect(x.requests, hasLength(length));
      },
    );

    test(
      'a session-only capability loss invalidates an in-flight receipt',
      () async {
        final events = StreamController<Uint8List>(sync: true);
        final x = _Exchange(events: events.stream);
        final listener = x.client.snapshotEvents.listen((_) {});
        addTearDown(() async {
          await listener.cancel();
          await events.close();
        });
        await x.negotiate(sessions: true);
        x.reply(34, _sessionMessage());
        x.duringRequest = () {
          final flags = ControlPayloadWriter()
            ..boolean(66, true)
            ..boolean(67, true);
          final changed = ControlPayloadWriter()..message(1, flags.takeBytes());
          events.add(
            _codec.frame(
              (ControlPayloadWriter()..message(14, changed.takeBytes()))
                  .takeBytes(),
            ),
          );
        };
        await expectLater(x.client.readDesktopPerAppStatus(), ipcError);
        x.duringRequest = null;
        await expectLater(x.client.readDesktopPerAppStatus(), unavailable);
      },
    );

    test('old and partial capabilities cannot list, read, or write', () async {
      for (final flags in [(false, false), (true, false), (false, true)]) {
        final x = _Exchange();
        await x.negotiate(drafts: flags.$1, enforcement: flags.$2);
        await expectLater(x.client.perAppProxy(), unavailable);
        await expectLater(x.client.setPerAppProxy(_selection), unavailable);
        await expectLater(x.client.listInstalledApps(), unavailable);
        await expectLater(x.client.readDesktopPerAppDraft(), unavailable);
        await expectLater(x.save(), unavailable);
        expect(x.requests, hasLength(1));
        x.expectRequest(0, 24);
      }
    });

    test(
      'versioned save requires a confirmed read, both lists and a receipt',
      () async {
        final x = _Exchange();
        await x.negotiate();
        await expectLater(x.save(), unavailable);
        x.reply(33, _draft());
        expect((await x.client.readDesktopPerAppDraft()).settings, _selection);
        x.reply(33, _draft(revision: 'new', op: _op));
        expect((await x.save()).revision, 'new');
        x.expectRequest(1, 58);
        x.expectRequest(
          2,
          59,
          (ControlPayloadWriter()
                ..message(1, _settings())
                ..string(2, 'old')
                ..string(3, _op))
              .takeBytes(),
        );
        await expectLater(x.save(), unavailable);
        expect(x.requests, hasLength(3));
      },
    );

    test('capability loss retires a previously confirmed revision', () async {
      final x = _Exchange();
      await x.negotiate();
      x.reply(33, _draft());
      await x.client.readDesktopPerAppDraft();
      await expectLater(
        x.client.saveDesktopPerAppDraft(
          _selection,
          expectedRevision: 'old',
          operationId: _op.toUpperCase(),
        ),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'INVALID_ARGUMENT',
          ),
        ),
      );
      await x.negotiate(enforcement: false);
      await x.negotiate();
      await expectLater(x.save(), unavailable);
      expect(x.requests, hasLength(4));
    });

    test(
      'restored capability event rechecks both flags before reading',
      () async {
        final events = StreamController<Uint8List>(sync: true);
        final x = _Exchange(events: events.stream);
        final subscription = x.client.snapshotEvents.listen((_) {});
        addTearDown(() async {
          await subscription.cancel();
          await events.close();
        });
        void signal(bool supported) {
          final caps = ControlPayloadWriter()
            ..boolean(66, true)
            ..boolean(67, supported);
          final changed = ControlPayloadWriter()..message(1, caps.takeBytes());
          events.add(
            _codec.frame(
              (ControlPayloadWriter()..message(14, changed.takeBytes()))
                  .takeBytes(),
            ),
          );
        }

        await x.negotiate();
        x.reply(33, _draft());
        await x.client.readDesktopPerAppDraft();
        signal(false);
        await expectLater(x.client.readDesktopPerAppDraft(), unavailable);
        signal(true);
        await expectLater(x.save(), unavailable);
        expect(x.requests, hasLength(2));
        x.reply(
          15,
          (ControlPayloadWriter()
                ..boolean(66, true)
                ..boolean(67, true))
              .takeBytes(),
        );
        x.reply(33, _draft(revision: 'recovered'));
        expect((await x.client.readDesktopPerAppDraft()).revision, 'recovered');
        x.expectRequest(2, 24);
        x.expectRequest(3, 58);

        // A revocation racing an earlier handshake must win. A response that
        // agrees with the revocation still carries other useful capabilities.
        x.duringRequest = () => signal(false);
        x.reply(
          15,
          (ControlPayloadWriter()
                ..boolean(66, true)
                ..boolean(67, true))
              .takeBytes(),
        );
        expect(await x.client.getCapabilities(), isNull);
        await expectLater(x.client.readDesktopPerAppDraft(), unavailable);
        x.reply(
          15,
          (ControlPayloadWriter()
                ..boolean(25, true)
                ..boolean(66, true))
              .takeBytes(),
        );
        expect(
          (await x.client.getCapabilities())?.networkSettingsApplication,
          isTrue,
        );
      },
    );

    test(
      'capability failure retires the write and permits a fresh handshake on retry',
      () async {
        final x = _Exchange();
        await x.negotiate();
        x.reply(33, _draft());
        await x.client.readDesktopPerAppDraft();
        x.reply(
          2,
          (ControlPayloadWriter()..string(1, 'TEMPORARY')).takeBytes(),
        );
        await expectLater(
          x.client.getCapabilities(),
          throwsA(isA<EngineException>()),
        );
        await expectLater(x.save(), unavailable);
        x.reply(
          15,
          (ControlPayloadWriter()
                ..boolean(66, true)
                ..boolean(67, true))
              .takeBytes(),
        );
        x.reply(33, _draft(revision: 'fresh'));
        expect((await x.client.readDesktopPerAppDraft()).revision, 'fresh');
        x.expectRequest(3, 24);
        x.expectRequest(4, 58);
      },
    );

    test(
      'absent, legacy, incomplete and unknown-mode reads cannot authorize saves',
      () async {
        final x = _Exchange();
        await x.negotiate();
        for (final bad in [
          (31, _settings()),
          (33, Uint8List(0)),
          (33, _draft(mode: 0)),
          (33, _draft(mode: 99)),
          (33, _draft(revision: '')),
          (33, _draft(op: 'invalid')),
        ]) {
          x.reply(bad.$1, bad.$2);
          await expectLater(x.client.readDesktopPerAppDraft(), ipcError);
          await expectLater(x.save(), unavailable);
        }
      },
    );

    test(
      'wrong operation, stale revision and mismatched content never confirm a save',
      () async {
        final x = _Exchange();
        await x.negotiate();
        for (final bad in [
          (31, _settings()),
          (33, _draft(revision: 'new')),
          (33, _draft(op: _op)),
          (33, _draft(revision: 'new', op: 'wrong')),
          (33, _draft(revision: 'new', op: _op, mode: 2)),
        ]) {
          x.reply(33, _draft());
          await x.client.readDesktopPerAppDraft();
          x.reply(bad.$1, bad.$2);
          await expectLater(x.save(), ipcError);
          await expectLater(x.save(), unavailable);
        }
      },
    );

    test(
      'paged discovery verifies offsets, response payload and page bound',
      () async {
        final x = _Exchange();
        await x.negotiate();
        x.reply(32, _page(['/a'], next: 1));
        x.reply(32, _page(['/b']));
        expect((await x.client.listInstalledApps()).map((a) => a.packageName), [
          '/a',
          '/b',
        ]);
        x.expectRequest(1, 57);
        x.expectRequest(
          2,
          57,
          (ControlPayloadWriter()..unsigned(1, 1)).takeBytes(),
        );
        for (final bad in [
          (31, _settings()),
          (32, _page([], next: 1)),
          (32, _page(['/a'], next: 2)),
          (32, _page(List.generate(65, (i) => '/app$i'))),
          (32, _page(List.generate(40, (i) => '/app$i${'a' * 3400}'))),
        ]) {
          x.reply(bad.$1, bad.$2);
          await expectLater(x.client.listInstalledApps(), ipcError);
        }
      },
    );
  });

  group('Windows application sessions', () {
    void sessionTest(String description, WidgetTesterCallback body) {
      testWidgets(description, (tester) async {
        debugDefaultTargetPlatformOverride = TargetPlatform.windows;
        try {
          await body(tester);
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      });
    }

    Future<void> open(
      WidgetTester tester,
      _SessionEngine engine, {
      LocalePreference? locale,
    }) async {
      final app = AppController(engine)..engineCapabilities = _sessionCaps;
      addTearDown(app.dispose);
      if (locale != null) app.localePreference = locale;
      final rtl =
          locale == LocalePreference.arabic ||
          locale == LocalePreference.persian;
      await tester.pumpWidget(
        MaterialApp(
          theme: locale?.index.isOdd == true
              ? UsqueTheme.dark()
              : UsqueTheme.light(),
          builder: (context, child) => MediaQuery(
            data: MediaQuery.of(
              context,
            ).copyWith(textScaler: TextScaler.linear(locale == null ? 1 : 2)),
            child: Directionality(
              textDirection: rtl ? TextDirection.rtl : TextDirection.ltr,
              child: child!,
            ),
          ),
          home: PerAppProxyScreen(controller: app),
        ),
      );
      await tester.pumpAndSettle();
    }

    Future<void> click(WidgetTester tester, String key) async {
      final target = find.byKey(ValueKey(key));
      await tester.ensureVisible(target);
      await tester.pumpAndSettle();
      await tester.tap(target);
      await tester.pumpAndSettle();
    }

    sessionTest('sidebar protects typed application paths and new selections', (
      tester,
    ) async {
      final engine = _SessionEngine();
      final app = AppController(engine)
        ..engineCapabilities = _sessionCaps
        ..section = AppSection.settings;
      addTearDown(app.dispose);
      await tester.pumpWidget(workflowHost(app));
      await tester.pumpAndSettle();
      Future<void> tap(String label) async {
        final target = find.text(app.strings.get(label)).last;
        await tester.ensureVisible(target);
        await tester.pumpAndSettle();
        await tester.tap(target);
        await tester.pumpAndSettle();
      }

      await tap('per_app_proxy');
      const path = r'C:\Apps\viewer.exe';
      final input = find.byKey(const ValueKey('per-app-add-path-input'));
      await tester.enterText(input, path);
      await tester.pump();
      await tap('nav_home');
      await tap('keep_editing');
      expect(tester.widget<TextField>(input).controller!.text, path);
      await click(tester, 'per-app-add-path-button');
      expect(tester.widget<TextField>(input).controller!.text, isEmpty);
      await tap('nav_settings');
      await tap('discard_changes');
      expect(find.byType(SettingsScreen), findsOneWidget);
      expect(engine.saved, isNull);
      expect(engine.changes, 0);
    });

    sessionTest('edit both lists without leaving Include or granting on save', (
      tester,
    ) async {
      final engine = _SessionEngine()
        ..selection = const PerAppProxySettings(
          mode: PerAppMode.include,
          packageNames: [_protected],
        );
      await open(tester, engine);
      final input = find.byKey(const ValueKey('per-app-add-path-input'));
      await tester.enterText(input, _protected);
      await click(tester, 'per-app-edit-direct');
      expect(tester.widget<TextField>(input).controller!.text, isEmpty);
      await tester.enterText(input, _direct);
      await click(tester, 'per-app-add-path-button');
      expect(find.text(_direct), findsOneWidget);
      expect(engine.saved, isNull);
      expect(engine.changes, 0);
      await click(tester, 'per-app-edit-protected');
      expect(find.text(_protected), findsOneWidget);
      final save = find.text('Save');
      await tester.ensureVisible(save);
      await tester.pumpAndSettle();
      await tester.tap(save);
      await tester.pumpAndSettle();
      expect(engine.saved?.mode, PerAppMode.include);
      expect(engine.saved?.packageNames, [_protected]);
      expect(engine.saved?.bypassPackageNames, [_direct]);
      expect(engine.changes, 0);
      await click(tester, 'per-app-review');
      final dialog = find.byType(Dialog);
      for (final path in [_direct, _protected]) {
        expect(
          find.descendant(of: dialog, matching: find.text(path)),
          findsOneWidget,
        );
      }
      await click(tester, 'per-app-confirm');
      expect(engine.changes, 1);
      expect(engine.reviewed?.direct, [_direct]);
      expect(engine.reviewed?.protected, [_protected]);
      expect(find.byKey(const ValueKey('per-app-edit-direct')), findsNothing);
      await tester.pumpWidget(const SizedBox.shrink());
    });

    sessionTest(
      'Include bulk direct editing excludes protected paths and case variants',
      (tester) async {
        final engine = _SessionEngine()
          ..selection = const PerAppProxySettings(
            mode: PerAppMode.include,
            packageNames: [_protected],
          )
          ..installedApps = [
            for (final path in [_direct, _protected.toUpperCase()])
              InstalledAppInfo(
                label: 'Client',
                packageName: path,
                hasInternet: true,
                isSystem: false,
              ),
          ];
        await open(tester, engine);
        await click(tester, 'per-app-edit-direct');
        expect(find.text(_protected.toUpperCase()), findsNothing);
        expect(find.text(_direct), findsOneWidget);
        final strings = tester
            .widget<PerAppProxyScreen>(find.byType(PerAppProxyScreen))
            .controller
            .strings;
        final all = find.text(strings.get('per_app_select_visible'));
        await tester.ensureVisible(all);
        await tester.pumpAndSettle();
        await tester.tap(all);
        await tester.pumpAndSettle();
        final save = find.text(strings.get('save'));
        await tester.ensureVisible(save);
        await tester.pumpAndSettle();
        await tester.tap(save);
        await tester.pumpAndSettle();
        expect(engine.saved?.mode, PerAppMode.include);
        expect(engine.saved?.bypassPackageNames, [_direct]);
        expect(engine.saved?.packageNames, [_protected]);
        expect(engine.changes, 0);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );

    sessionTest(
      'Include list choices work by keyboard and hide masked exceptions',
      (tester) async {
        final engine = _SessionEngine();
        await open(tester, engine);
        final direct = find.byKey(const ValueKey('per-app-edit-direct'));
        await tester.ensureVisible(direct);
        await tester.pumpAndSettle();
        expect(tester.getSemantics(direct).label, contains('Direct'));
        expect(tester.getSemantics(direct).label, contains('1'));
        expect(tester.widget<ChoiceChip>(direct).selected, isFalse);
        bool hasFocus() {
          final ctx = FocusManager.instance.primaryFocus?.context;
          return ctx != null &&
              identical(
                ctx.findAncestorWidgetOfExactType<ChoiceChip>(),
                tester.widget<ChoiceChip>(direct),
              );
        }

        for (var i = 0; i < 24 && !hasFocus(); i++) {
          await tester.sendKeyEvent(LogicalKeyboardKey.tab);
          await tester.pumpAndSettle();
        }
        expect(hasFocus(), isTrue);
        await tester.sendKeyEvent(LogicalKeyboardKey.space);
        await tester.pumpAndSettle();
        expect(tester.widget<ChoiceChip>(direct).selected, isTrue);
        expect(find.text(_protected), findsNothing);
        expect(find.text(_direct), findsOneWidget);
        final input = find.byKey(const ValueKey('per-app-add-path-input'));
        await tester.enterText(input, _protected.toUpperCase());
        await click(tester, 'per-app-add-path-button');
        expect(
          tester.widget<TextField>(input).controller!.text,
          _protected.toUpperCase(),
        );
        expect(engine.saved, isNull);
        expect(engine.changes, 0);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );

    sessionTest(
      'an older Agent permits editing but cannot advertise direct access',
      (tester) async {
        final engine = _SessionEngine()
          ..status = const DesktopPerAppStatus(
            phase: DesktopPerAppPhase.unavailable,
            directLimit: 0,
          );
        await open(tester, engine);
        expect(
          find.textContaining('does not support app routing'),
          findsOneWidget,
        );
        expect(find.text('Save'), findsOneWidget);
        expect(find.byKey(const ValueKey('per-app-review')), findsNothing);
        expect(find.byKey(const ValueKey('per-app-stop')), findsNothing);
        expect(engine.changes, 0);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );

    for (final locale in LocalePreference.values.where(
      (s) => s != LocalePreference.system,
    )) {
      sessionTest(
        'policy guidance in $locale is read-only and never retries an action',
        (tester) async {
          await tester.binding.setSurfaceSize(const Size(550, 850));
          addTearDown(() => tester.binding.setSurfaceSize(null));
          final engine = _SessionEngine()..needsPolicies = true;
          await open(tester, engine, locale: locale);
          await click(tester, 'per-app-review');
          await click(tester, 'per-app-confirm');
          await tester.pump(const Duration(seconds: 4));
          await tester.pumpAndSettle();
          final strings = tester
              .widget<PerAppProxyScreen>(find.byType(PerAppProxyScreen))
              .controller
              .strings;
          expect(
            find.text(strings.get('app_session_policies')),
            findsOneWidget,
          );
          expect(
            find.text(strings.get('app_session_policy_check')),
            findsOneWidget,
          );
          final hint = find.byWidgetPredicate(
            (w) => w is SelectableText && w.data?.startsWith('netsh ') == true,
          );
          final text = tester.widget<SelectableText>(hint);
          expect(text.textDirection, TextDirection.ltr);
          expect(
            text.data,
            'netsh interface ipv4 show global store=active\nnetsh interface ipv6 show global store=active',
          );
          expect(engine.changes, 1);
          expect(find.textContaining('private path'), findsNothing);
          expect(find.byKey(const ValueKey('per-app-stop')), findsNothing);
          expect(tester.takeException(), isNull);
          await tester.pumpWidget(const SizedBox.shrink());
        },
      );
    }

    sessionTest(
      'the Windows picker returns a path without enabling or saving',
      (tester) async {
        const channel = MethodChannel('io.github.georgexie2333.usque/engine');
        final messenger =
            TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
        const candidate = r'C:\Program Files\Reader\reader.exe';
        final responses = <String?>[
          null,
          r'\\example.invalid\share\app.exe',
          candidate,
        ];
        messenger.setMockMethodCallHandler(channel, (call) async {
          expect(call.method, 'chooseApplicationPath');
          expect(call.arguments, isNull);
          return responses.removeAt(0);
        });
        addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
        final engine = _SessionEngine();
        await open(tester, engine);
        await click(tester, 'per-app-choose-file');
        expect(find.text(candidate), findsNothing);
        await click(tester, 'per-app-choose-file');
        expect(find.textContaining('example.invalid'), findsNothing);
        await click(tester, 'per-app-choose-file');
        expect(find.text(candidate), findsOneWidget);
        expect(responses, isEmpty);
        expect(engine.changes, 0);
        expect(engine.saved, isNull);
        expect(
          tester
              .widget<FilledButton>(
                find.byKey(const ValueKey('per-app-review')),
              )
              .onPressed,
          isNull,
        );
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );

    sessionTest(
      'consent shows both full paths and stopping does not read a broken draft first',
      (tester) async {
        final engine = _SessionEngine();
        await open(tester, engine);
        expect(engine.changes, 0);
        await click(tester, 'per-app-review');
        final dialog = find.byType(Dialog);
        expect(
          find.descendant(of: dialog, matching: find.text(_direct)),
          findsOneWidget,
        );
        expect(
          find.descendant(of: dialog, matching: find.text(_protected)),
          findsOneWidget,
        );
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await tester.pumpAndSettle();
        expect(engine.changes, 0);
        await click(tester, 'per-app-review');
        await click(tester, 'per-app-confirm');
        expect(engine.reviewed!.direct, [_direct]);
        expect(engine.reviewed!.protected, [_protected]);
        expect(engine.changes, 1);
        expect(find.byKey(const ValueKey('per-app-stop')), findsOneWidget);
        expect(find.text('Save'), findsNothing);
        engine.failRead = true;
        await click(tester, 'per-app-stop');
        expect(engine.changes, 2);
        expect(engine.status.ready, isTrue);
        expect(find.textContaining('private path'), findsNothing);
        expect(find.byKey(const ValueKey('per-app-stop')), findsNothing);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );

    for (final fails in [true, false]) {
      sessionTest(
        'a pending status poll cannot replace an activation or stop, fails=$fails',
        (tester) async {
          final engine = _SessionEngine();
          await open(tester, engine);
          Future<void> hold() async {
            engine.nextPoll = Completer<DesktopPerAppStatus>();
            await tester.pump(const Duration(seconds: 3));
            await tester.pump();
            expect(engine.heldPoll, isNotNull);
          }

          Future<void> finish(DesktopPerAppStatus old) async {
            final poll = engine.heldPoll!;
            engine.heldPoll = null;
            if (fails) {
              poll.completeError(StateError('delayed read failed'));
            } else {
              poll.complete(old);
            }
            await tester.pumpAndSettle();
          }

          final ready = engine.status;
          await hold();
          await click(tester, 'per-app-review');
          await click(tester, 'per-app-confirm');
          expect(engine.changes, 1);
          await finish(ready);
          expect(find.byKey(const ValueKey('per-app-stop')), findsOneWidget);
          final active = engine.status;
          await hold();
          await click(tester, 'per-app-stop');
          expect(engine.changes, 2);
          await finish(active);
          expect(find.byKey(const ValueKey('per-app-stop')), findsNothing);
          expect(find.byKey(const ValueKey('per-app-review')), findsOneWidget);
          await tester.pumpWidget(const SizedBox.shrink());
        },
      );
    }

    for (final paths in [
      [_direct, _direct.toUpperCase()],
      [r'C:\PROGRA~1\Browser\client.exe'],
      [r'C:\Program Files\程序\client.exe'],
    ]) {
      sessionTest(
        'an unsupported Windows path stays editable for ${paths.last}',
        (tester) async {
          final engine = _SessionEngine()
            ..selection = PerAppProxySettings(
              mode: PerAppMode.exclude,
              bypassPackageNames: paths,
            );
          await open(tester, engine);
          expect(
            tester
                .widget<FilledButton>(
                  find.byKey(const ValueKey('per-app-review')),
                )
                .onPressed,
            isNull,
          );
          expect(find.textContaining('ASCII'), findsOneWidget);
          expect(
            tester
                .widget<FilledButton>(find.widgetWithText(FilledButton, 'Save'))
                .onPressed,
            isNotNull,
          );
          for (final path in paths) {
            expect(find.text(path), findsOneWidget);
          }
          expect(engine.changes, 0);
          expect(tester.takeException(), isNull);
          await tester.pumpWidget(const SizedBox.shrink());
        },
      );
    }

    sessionTest(
      'a changed selection requires a fresh read and a new confirmation',
      (tester) async {
        const other = r'C:\Program Files\Other\client.exe';
        final engine = _SessionEngine()
          ..selection = const PerAppProxySettings(
            mode: PerAppMode.exclude,
            bypassPackageNames: [_direct],
          );
        await open(tester, engine);
        await click(tester, 'per-app-review');
        engine
          ..draftRevision = 'replaced'
          ..selection = const PerAppProxySettings(
            mode: PerAppMode.exclude,
            bypassPackageNames: [other],
          );
        await click(tester, 'per-app-confirm');
        final app = tester
            .widget<PerAppProxyScreen>(find.byType(PerAppProxyScreen))
            .controller;
        expect(app.desktopPerAppRevisionConfirmed('old'), isFalse);
        expect(engine.changes, 1);
        expect(engine.reviewed, isNull);
        expect(find.textContaining('private path'), findsNothing);
        expect(find.text('Use for this connection'), findsNothing);
        expect(
          tester
              .widget<FilledButton>(find.widgetWithText(FilledButton, 'Save'))
              .onPressed,
          isNull,
        );

        // A successful status poll cannot confirm or replay the old list.
        await tester.pump(const Duration(seconds: 4));
        await tester.pumpAndSettle();
        expect(engine.changes, 1);
        expect(engine.reads, 1);
        final refresh = find.text('Refresh status');
        await tester.ensureVisible(refresh);
        await tester.pumpAndSettle();
        await tester.tap(refresh);
        await tester.pumpAndSettle();
        expect(engine.reads, 2);
        expect(engine.changes, 1);
        expect(find.byType(Dialog), findsNothing);
        expect(find.text(_direct), findsNothing);
        await click(tester, 'per-app-review');
        expect(
          find.descendant(of: find.byType(Dialog), matching: find.text(other)),
          findsOneWidget,
        );
        await click(tester, 'per-app-confirm');
        expect(engine.changes, 2);
        expect(engine.reviewed?.revision, 'replaced');
        expect(engine.reviewed?.direct, [other]);
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );

    sessionTest(
      'a stale receipt triggers a read and never paints a false active state',
      (tester) async {
        final engine = _SessionEngine()..staleAction = true;
        await open(tester, engine);
        await click(tester, 'per-app-review');
        await click(tester, 'per-app-confirm');
        expect(engine.changes, 1);
        expect(find.byKey(const ValueKey('per-app-stop')), findsNothing);
        expect(
          find.textContaining('Could not confirm the change'),
          findsOneWidget,
        );
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );

    for (final losePoll in [false, true]) {
      sessionTest(
        'an external disconnect restores the deferred app catalog, lost poll=$losePoll',
        (tester) async {
          final engine = _SessionEngine()
            ..status = const DesktopPerAppStatus(
              phase: DesktopPerAppPhase.active,
              token: _successor,
              operationId: _op,
              directLimit: 16,
              directCount: 1,
              appliedRevision: 'old',
            );
          await open(tester, engine);
          expect(engine.catalogReads, 0);
          expect(find.byKey(const ValueKey('per-app-stop')), findsOneWidget);
          if (losePoll) {
            engine.loseStatus = true;
            await tester.pump(const Duration(seconds: 3));
            await tester.pump(const Duration(milliseconds: 500));
            expect(
              find.textContaining('Could not confirm the current'),
              findsOneWidget,
            );
            expect(find.byKey(const ValueKey('per-app-stop')), findsNothing);
            expect(find.text('Save'), findsNothing);
            expect(engine.catalogReads, 0);
            engine.loseStatus = false;
          }
          engine.status = const DesktopPerAppStatus(
            phase: DesktopPerAppPhase.noTunnel,
            directLimit: 16,
          );
          await tester.pump(const Duration(seconds: 3));
          await tester.pump(const Duration(milliseconds: 500));
          expect(engine.catalogReads, 1);
          await tester.pumpAndSettle();
          expect(find.text('Save'), findsOneWidget);
          expect(find.byType(CircularProgressIndicator), findsNothing);
          await tester.pump(const Duration(seconds: 4));
          expect(engine.catalogReads, 1);
          expect(engine.changes, 0);
          await tester.pumpWidget(const SizedBox.shrink());
        },
      );
    }

    sessionTest(
      'an unconfirmed retirement requires VPN disconnect, including after reopening',
      (tester) async {
        final engine = _SessionEngine()..loseRetirement = true;
        await open(tester, engine);
        await click(tester, 'per-app-review');
        await click(tester, 'per-app-confirm');
        await click(tester, 'per-app-stop');
        expect(engine.changes, 2);
        expect(
          find.textContaining('Disconnect the VPN before'),
          findsOneWidget,
        );
        expect(find.byKey(const ValueKey('per-app-stop')), findsNothing);
        expect(find.byKey(const ValueKey('per-app-review')), findsNothing);
        expect(find.text('Save'), findsNothing);
        await tester.pumpWidget(const SizedBox.shrink());
        await open(tester, engine);
        expect(
          find.textContaining('Disconnect the VPN before'),
          findsOneWidget,
        );
        expect(find.byKey(const ValueKey('per-app-stop')), findsNothing);
        engine.status = const DesktopPerAppStatus(
          phase: DesktopPerAppPhase.noTunnel,
          directLimit: 16,
        );
        await tester.pump(const Duration(seconds: 4));
        await tester.pump(const Duration(milliseconds: 500));
        expect(find.textContaining('Disconnect the VPN before'), findsNothing);
        expect(find.text('Save'), findsOneWidget);
        expect(engine.changes, 2);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );

    sessionTest(
      'interrupted session can be stopped even when the saved list is unreadable',
      (tester) async {
        final engine = _SessionEngine()
          ..failRead = true
          ..status = const DesktopPerAppStatus(
            phase: DesktopPerAppPhase.interrupted,
            token: _successor,
            directLimit: 16,
            appliedRevision: 'a',
            operationId: _op,
          );
        await open(tester, engine);
        await click(tester, 'per-app-stop');
        expect(engine.changes, 1);
        expect(engine.status.ready, isTrue);
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );

    for (final locale in LocalePreference.values.where(
      (s) => s != LocalePreference.system,
    )) {
      sessionTest('review and retirement fit at 200 percent in $locale', (
        tester,
      ) async {
        await tester.binding.setSurfaceSize(const Size(550, 850));
        addTearDown(() => tester.binding.setSurfaceSize(null));
        final engine = _SessionEngine();
        await open(tester, engine, locale: locale);
        await click(tester, 'per-app-review');
        expect(find.textContaining('Kill Switch'), findsAtLeastNWidgets(1));
        await click(tester, 'per-app-confirm');
        expect(engine.status.active, isTrue);
        expect(tester.takeException(), isNull);
        await click(tester, 'per-app-stop');
        expect(engine.status.ready, isTrue);
        await tester.pumpWidget(const SizedBox.shrink());
      });
    }
  });

  testWidgets('settings require both capabilities and do not preload paths', (
    tester,
  ) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    try {
      SharedPreferences.setMockInitialValues({'onboarding_complete': true});
      final engine = _DraftEngine();
      final app = AppController(engine);
      addTearDown(app.dispose);
      await app.initialize();
      await tester.pumpWidget(
        MaterialApp(
          theme: UsqueTheme.light(),
          home: SettingsScreen(controller: app),
        ),
      );
      expect(find.text('Per-app proxy'), findsOneWidget);
      expect(find.text('All apps use the VPN'), findsNothing);
      expect(engine.reads, 0);
      app.engineCapabilities = const EngineCapabilities(
        perAppProxy: true,
        desktopPerAppDrafts: true,
      );
      await tester.pumpWidget(
        MaterialApp(
          theme: UsqueTheme.light(),
          home: SettingsScreen(controller: app),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Per-app proxy'), findsNothing);
    } finally {
      debugDefaultTargetPlatformOverride = null;
    }
  });

  testWidgets('restored support requires new read before showing Save', (
    tester,
  ) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.linux;
    try {
      final engine = _DraftEngine();
      final app = AppController(engine)..engineCapabilities = _caps;
      addTearDown(app.dispose);
      Future<void> show() async {
        await tester.pumpWidget(
          MaterialApp(
            theme: UsqueTheme.light(),
            home: PerAppProxyScreen(controller: app),
          ),
        );
        await tester.pumpAndSettle();
      }

      await show();
      expect(find.text('Save'), findsOneWidget);
      app.engineCapabilities = const EngineCapabilities(
        desktopPerAppDrafts: true,
      );
      await show();
      expect(find.text('Save'), findsNothing);
      app.engineCapabilities = _caps;
      await show();
      expect(find.text('Save'), findsNothing);
      await tester.tap(find.text('Retry'));
      await tester.pumpAndSettle();
      expect(engine.reads, 2);
      expect(find.text('Save'), findsOneWidget);
    } finally {
      debugDefaultTargetPlatformOverride = null;
    }
  });

  testWidgets(
    'desktop additions are atomic at the list limit and Off stays saveable',
    (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.linux;
      try {
        final existing = List.generate(511, (i) => '/opt/system$i');
        final engine = _DraftEngine()
          ..selection = _selection.copyWith(bypassPackageNames: existing)
          ..installedApps = [
            for (final path in existing)
              InstalledAppInfo(
                packageName: path,
                label: path,
                isSystem: true,
                hasInternet: true,
              ),
            for (final path in ['/a', '/b'])
              InstalledAppInfo(
                packageName: path,
                label: path,
                isSystem: false,
                hasInternet: true,
              ),
          ];
        final app = AppController(engine)..engineCapabilities = _caps;
        addTearDown(app.dispose);
        await tester.pumpWidget(
          MaterialApp(
            theme: UsqueTheme.light(),
            home: PerAppProxyScreen(controller: app),
          ),
        );
        await tester.pumpAndSettle();
        Future<void> tap(Finder target) async {
          await tester.ensureVisible(target);
          await tester.pumpAndSettle();
          await tester.tap(target);
          await tester.pumpAndSettle();
        }

        final error = find.text(app.strings.get('desktop_per_app_limit'));
        await tap(find.text(app.strings.get('per_app_select_visible')));
        expect(error, findsOneWidget);
        expect(find.text('511 selected'), findsOneWidget);
        await tap(find.byType(CheckboxListTile).first);
        expect(find.text('512 selected'), findsOneWidget);
        expect(error, findsNothing);
        await tap(find.byType(CheckboxListTile).last);
        expect(error, findsOneWidget);
        expect(find.text('512 selected'), findsOneWidget);
        await tester.enterText(
          find.byKey(const ValueKey('per-app-add-path-input')),
          '/extra',
        );
        await tap(find.byKey(const ValueKey('per-app-add-path-button')));
        expect(error, findsOneWidget);
        expect(find.text('512 selected'), findsOneWidget);
        await tap(find.text('Off'));
        await tap(find.text('Save'));
        expect(engine.saved?.mode, PerAppMode.off);
        expect(engine.saved?.bypassPackageNames, [...existing, '/a']);
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    },
  );

  for (final stale in [true, false]) {
    testWidgets(
      'failed read requires retry and saves only a selection, stale=$stale',
      (tester) async {
        debugDefaultTargetPlatformOverride = TargetPlatform.linux;
        try {
          SharedPreferences.setMockInitialValues({'onboarding_complete': true});
          final engine = _DraftEngine()
            ..failRead = true
            ..staleReceipt = stale;
          final app = AppController(engine);
          addTearDown(app.dispose);
          await app.initialize();
          await tester.pumpWidget(
            MaterialApp(
              theme: UsqueTheme.light(),
              home: PerAppProxyScreen(controller: app),
            ),
          );
          await tester.pumpAndSettle();
          expect(find.text('All apps use the VPN'), findsNothing);
          expect(find.text('Save'), findsNothing);
          expect(find.text('private path'), findsNothing);
          expect(
            find.text(app.strings.get('desktop_per_app_unconfirmed')),
            findsOneWidget,
          );
          engine.failRead = false;
          await tester.tap(find.text('Retry'));
          await tester.pumpAndSettle();
          expect(
            find.text(app.strings.get('per_app_bypass_scope')),
            findsNothing,
          );
          expect(
            find.text(app.strings.get('per_app_bypass_lockdown_help')),
            findsNothing,
          );
          await tester.enterText(
            find.byKey(const ValueKey('per-app-add-path-input')),
            '/opt/new',
          );
          await tester.tap(
            find.byKey(const ValueKey('per-app-add-path-button')),
          );
          await tester.pumpAndSettle();
          await tester.ensureVisible(find.text('Save'));
          await tester.pumpAndSettle();
          await tester.tap(find.text('Save'));
          await tester.pumpAndSettle();
          expect(engine.saved?.packageNames, ['/opt/protected']);
          expect(engine.saved?.bypassPackageNames, ['/opt/direct', '/opt/new']);
          expect(
            engine.savedOperation,
            matches(
              RegExp(
                r'^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$',
              ),
            ),
          );
          expect(engine.calls, isNot(contains('setPerAppProxy')));
          expect(
            find.text(app.strings.get('desktop_per_app_saved')),
            stale ? findsNothing : findsOneWidget,
          );
          if (stale) {
            expect(
              find.text(app.strings.get('desktop_per_app_unconfirmed')),
              findsOneWidget,
            );
            expect(
              tester
                  .widget<FilledButton>(
                    find.widgetWithText(FilledButton, 'Save'),
                  )
                  .onPressed,
              isNull,
            );
            await tester.tap(find.text(app.strings.get('settings_refresh')));
            await tester.pumpAndSettle();
            expect(find.text('/opt/new'), findsOneWidget);
            expect(engine.reads, 3);
          }
        } finally {
          debugDefaultTargetPlatformOverride = null;
        }
      },
    );
  }
}
