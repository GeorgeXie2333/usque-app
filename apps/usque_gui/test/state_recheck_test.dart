import 'dart:async';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/services/update_downloader.dart';
import 'package:usque/state/app_controller.dart';
import 'app_test.dart' show EventEngineClient, RecordingUpdateDownloader;

class RecheckEngine extends EventEngineClient implements TunnelHostClient {
  @override
  Future<EngineSnapshot> disconnect() async {
    calls.add('disconnect');
    return const EngineSnapshot(phase: ConnectionPhase.disconnecting);
  }

  final oldList = Completer<Map<String, Object?>>();
  @override
  Future<Map<String, Object?>> tunnelHostCommand(
    Map<String, Object?> command, {
    String token = '',
    String apiToken = '',
  }) => oldList.future;
}

void prepareUpdate(AppController app) {
  app.updateResult = const UpdateCheckResult(
    available: true,
    version: 'v0.4.1',
    package: UpdatePackage(
      name: 'test-only.msi',
      downloadUrl: 'https://example.invalid/test-only.msi',
      size: 1024,
      sha256:
          'a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5',
      platform: 'windows',
      variant: 'x64-v2',
    ),
  );
  app.downloadedUpdatePath = 'test-only.msi';
  app.updatePhase = UpdateOperationPhase.ready;
}

class Audit3BusyEngine extends EventEngineClient implements TunnelHostClient {
  final bus = StreamController<EngineSnapshotEvent>.broadcast();
  @override
  Stream<EngineSnapshotEvent> get snapshotEvents => bus.stream;
  @override
  Future<void> clearAllData({required bool confirmed}) async {
    bus.add(const EngineSnapshotEvent(activeTunnelHosts: 0));
    throw const EngineException('TUNNEL_CLOUD_CLEANUP_REQUIRED', 'test');
  }

  @override
  Future<Map<String, Object?>> tunnelHostCommand(
    Map<String, Object?> command, {
    String token = '',
    String apiToken = '',
  }) async => {'active': 0};
}

class Audit3Download extends RecordingUpdateDownloader {
  Audit3Download(super.engine);
  final started = Completer<void>();
  final release = Completer<String>();
  @override
  Future<String> download(
    UpdatePackage package, {
    required UpdateProgressCallback onProgress,
    required UpdateDownloadCancellation cancellation,
  }) {
    started.complete();
    return release.future;
  }
}

class Audit3Android extends EventEngineClient {
  @override
  Future<EngineSnapshot> disconnect() async {
    calls.add('disconnect');
    return EngineSnapshot.fromMap({
      'phase': 'disconnected',
      'pending_cleanup': true,
      'native_runtime_state': 'unknown',
    });
  }
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  test('audit3 failed reset resynchronizes the count', () async {
    SharedPreferences.setMockInitialValues({'update_checks_enabled': false});
    final engine = Audit3BusyEngine();
    final app = AppController(engine);
    addTearDown(engine.bus.close);
    addTearDown(app.dispose);
    await app.initialize();
    await Future<void>.delayed(Duration.zero);
    engine.bus.add(const EngineSnapshotEvent(activeTunnelHosts: 1));
    await Future<void>.delayed(Duration.zero);
    expect(app.activeTunnelHosts, 1);
    expect(await app.clearAllData(), false);
    await Future<void>.delayed(Duration.zero);
    expect(app.activeTunnelHosts, 0);
  });
  test('audit3 failed clear releases the update state', () async {
    SharedPreferences.setMockInitialValues({'update_checks_enabled': false});
    final engine = Audit3BusyEngine();
    final download = Audit3Download(engine);
    final app = AppController(engine, updateDownloader: download);
    addTearDown(engine.bus.close);
    addTearDown(app.dispose);
    await app.initialize();
    await Future<void>.delayed(Duration.zero);
    prepareUpdate(app);
    app.downloadedUpdatePath = null;
    app.updatePhase = UpdateOperationPhase.available;
    final running = app.downloadUpdate();
    await download.started.future;
    expect(app.busy, false);
    final clear = app.clearAllData();
    download.release.complete('dummy');
    expect(await clear, false);
    await running;
    expect(app.updateOperationActive, false, reason: app.updatePhase.name);
  });
  test('only the final Android cleanup event permits update handoff', () async {
    SharedPreferences.setMockInitialValues({'update_checks_enabled': false});
    final engine = Audit3Android();
    final app = AppController(engine);
    addTearDown(app.dispose);
    await app.initialize();
    await Future<void>.delayed(Duration.zero);
    app.snapshot = const EngineSnapshot(phase: ConnectionPhase.connected);
    prepareUpdate(app);
    final installing = app.installDownloadedUpdate();
    await Future<void>.delayed(const Duration(milliseconds: 10));
    expect(app.snapshot.pendingCleanup, isTrue);
    expect(engine.calls, isNot(contains('installUpdatePackage')));
    engine.current = const EngineSnapshot();
    engine.emitSnapshot(engine.current);
    await installing;
    expect(app.snapshot.pendingCleanup, isFalse);
    expect(
      engine.calls.where((c) => c == 'installUpdatePackage'),
      hasLength(1),
    );
  });

  test('audit3 update cannot use Android pending cleanup', () async {
    SharedPreferences.setMockInitialValues({'update_checks_enabled': false});
    final engine = Audit3Android();
    final app = AppController(engine);
    addTearDown(app.dispose);
    await app.initialize();
    await Future<void>.delayed(Duration.zero);
    app.snapshot = const EngineSnapshot(phase: ConnectionPhase.connected);
    app.updateResult = const UpdateCheckResult(
      available: true,
      version: "v0.4.1",
      package: UpdatePackage(
        name: "test-only.apk",
        downloadUrl: "https://example.invalid/test-only.apk",
        size: 1024,
        sha256:
            "a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5",
        platform: "android",
        variant: "arm64-v8a",
      ),
    );
    app.downloadedUpdatePath = "test-only.apk";
    app.updatePhase = UpdateOperationPhase.ready;
    await app.installDownloadedUpdate();
    expect(engine.calls, contains('disconnect'));
    expect(engine.calls, isNot(contains('installUpdatePackage')));
  });
  test('audit3 failed live readback must block a second install', () async {
    SharedPreferences.setMockInitialValues({'update_checks_enabled': false});
    final engine = RecheckEngine();
    final app = AppController(engine);
    addTearDown(app.dispose);
    await app.initialize();
    await Future<void>.delayed(Duration.zero);
    engine.current = const EngineSnapshot(phase: ConnectionPhase.connected);
    app.snapshot = engine.current;
    prepareUpdate(app);
    final installing = app.installDownloadedUpdate();
    while (!engine.calls.contains('disconnect')) {
      await Future<void>.delayed(Duration.zero);
    }
    engine.emitSnapshot(
      const EngineSnapshot(phase: ConnectionPhase.disconnected),
    );
    await installing;
    expect(app.updatePhase, UpdateOperationPhase.ready);
    expect(engine.calls, isNot(contains('installUpdatePackage')));
    await app.installDownloadedUpdate();
    expect(engine.current.phase, ConnectionPhase.connected);
    expect(engine.calls, isNot(contains('installUpdatePackage')));
  });
  test(
    'recheck a pending disconnect must not discard a verified package',
    () async {
      SharedPreferences.setMockInitialValues({'update_checks_enabled': false});
      final engine = RecheckEngine();
      final downloads = RecordingUpdateDownloader(engine);
      final app = AppController(engine, updateDownloader: downloads);
      addTearDown(app.dispose);
      await app.initialize();
      await Future<void>.delayed(Duration.zero);
      app.snapshot = const EngineSnapshot(phase: ConnectionPhase.connected);
      prepareUpdate(app);
      await app.installDownloadedUpdate();
      expect(engine.calls, contains('disconnect'));
      expect(engine.calls, isNot(contains('installUpdatePackage')));
      expect(downloads.discardedPath, isNull);
      expect(app.downloadedUpdatePath, 'test-only.msi');
      expect(app.updatePhase, UpdateOperationPhase.ready);
    },
  );
  test(
    'installation waits for the final stop event and confirms live state',
    () async {
      SharedPreferences.setMockInitialValues({'update_checks_enabled': false});
      final engine = RecheckEngine();
      final app = AppController(engine);
      addTearDown(app.dispose);
      await app.initialize();
      await Future<void>.delayed(Duration.zero);
      app.snapshot = const EngineSnapshot(phase: ConnectionPhase.connected);
      prepareUpdate(app);
      final installing = app.installDownloadedUpdate();
      while (!engine.calls.contains('disconnect')) {
        await Future<void>.delayed(Duration.zero);
      }
      expect(engine.calls, isNot(contains('installUpdatePackage')));
      engine.current = const EngineSnapshot(
        phase: ConnectionPhase.disconnected,
      );
      engine.emitSnapshot(engine.current);
      await installing;
      expect(
        engine.calls.where((call) => call == 'installUpdatePackage'),
        hasLength(1),
      );
    },
  );
  test(
    'recheck newer stopped event takes precedence over earlier list',
    () async {
      SharedPreferences.setMockInitialValues({'update_checks_enabled': false});
      final engine = RecheckEngine();
      final app = AppController(engine);
      addTearDown(app.dispose);
      await app.initialize();
      await Future<void>.delayed(Duration.zero);
      engine.eventControllers.last.add(
        const EngineSnapshotEvent(activeTunnelHosts: 1),
      );
      await Future<void>.delayed(Duration.zero);
      expect(app.activeTunnelHosts, 1);
      final old = app.tunnelHostCommand({'action': 'list'});
      engine.eventControllers.last.add(
        const EngineSnapshotEvent(activeTunnelHosts: 0),
      );
      await Future<void>.delayed(Duration.zero);
      expect(app.activeTunnelHosts, 0);
      engine.oldList.complete({'active': 1});
      await old;
      expect(app.activeTunnelHosts, 0);
    },
  );
}
