import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import 'control_codec.dart';
import 'engine_client.dart';
import 'gui_startup_observation.dart';

const String _pipePrefix =
    r'\\.\pipe\io.github.georgexie2333.usque.engine.v1-ui-';
const Duration _windowsEngineReadyTimeout = Duration(seconds: 30);
const int _maximumStartupStderrBytes = 4096;

class _EngineStartupOutcome {
  const _EngineStartupOutcome.ready() : exitCode = null;
  const _EngineStartupOutcome.exited(this.exitCode);

  final int? exitCode;
}

class _BoundedStderrCapture {
  final BytesBuilder _bytes = BytesBuilder(copy: false);
  bool _truncated = false;

  void add(List<int> chunk) {
    final remaining = _maximumStartupStderrBytes - _bytes.length;
    if (remaining <= 0) {
      _truncated = true;
      return;
    }
    if (chunk.length <= remaining) {
      _bytes.add(chunk);
      return;
    }
    _bytes.add(chunk.sublist(0, remaining));
    _truncated = true;
  }

  String text() {
    final value = utf8.decode(_bytes.takeBytes(), allowMalformed: true).trim();
    if (value.isEmpty) return '';
    return _truncated ? '$value…' : value;
  }
}

/// Process lifecycle, IPC endpoint, framed exchange, and request sequence
/// numbers for the desktop engine sidecar.
///
/// MethodChannel / EventChannel names and named-pipe / unix-socket framing are
/// part of the public transport contract and must not change.
class DesktopEngineTransport {
  DesktopEngineTransport()
    : _testExchange = null,
      _testEnsureStarted = null,
      _testRawEvents = null,
      _testSupportsSnapshotEvents = null,
      _testRequestIdFactory = null,
      _testSelectDiagnostics = null,
      _testSelectWarpSecret = null,
      _isTestTransport = false,
      _fixedEndpoint = Platform.isWindows
          ? '$_pipePrefix$pid-${DateTime.now().microsecondsSinceEpoch}'
          : Platform.isLinux
          ? null
          : _macSocketPath();

  /// Fully controlled transport for unit tests (no process spawn).
  @visibleForTesting
  DesktopEngineTransport.forTest({
    required Future<Uint8List> Function(Uint8List request) exchange,
    Future<void> Function()? ensureStarted,
    Stream<Uint8List>? rawEventFrames,
    bool supportsSnapshotEvents = false,
    String Function()? requestIdFactory,
    Future<String?> Function()? selectDiagnosticsDestination,
    Future<String?> Function(String suggestedName)? selectWarpSecretDestination,
  }) : _testExchange = exchange,
       _testEnsureStarted = ensureStarted,
       _testRawEvents = rawEventFrames,
       _testSupportsSnapshotEvents = supportsSnapshotEvents,
       _testRequestIdFactory = requestIdFactory,
       _testSelectDiagnostics = selectDiagnosticsDestination,
       _testSelectWarpSecret = selectWarpSecretDestination,
       _isTestTransport = true,
       _fixedEndpoint = 'test-endpoint';

  static const MethodChannel _nativeTransport = MethodChannel(
    'io.github.georgexie2333.usque/engine',
  );
  static const EventChannel _nativeEvents = EventChannel(
    'io.github.georgexie2333.usque/engine_events',
  );

  final Future<Uint8List> Function(Uint8List request)? _testExchange;
  final Future<void> Function()? _testEnsureStarted;
  final Stream<Uint8List>? _testRawEvents;
  final bool? _testSupportsSnapshotEvents;
  final String Function()? _testRequestIdFactory;
  final Future<String?> Function()? _testSelectDiagnostics;
  final Future<String?> Function(String suggestedName)? _testSelectWarpSecret;
  final bool _isTestTransport;

  final String? _fixedEndpoint;

  /// Linux resolves its socket on first use, so a root launch or a missing
  /// user session becomes a startup error instead of failing in the first
  /// frame and leaving an empty window.
  late final String _endpoint =
      _fixedEndpoint ??
      linuxSocketPath(Platform.environment, effectiveUid: linuxEffectiveUid());

  Process? _process;
  Future<void>? _starting;
  int _requestSequence = 0;
  int _startCount = 0;
  bool _disposed = false;
  bool _relaunching = false;
  StreamController<Uint8List>? _rawEventController;
  StreamSubscription<dynamic>? _rawEventSubscription;
  Stream<Uint8List>? _rawEventFrames;
  Socket? _eventSocket;

  /// Number of times the engine process start path has completed successfully.
  @visibleForTesting
  int get startCount => _startCount;

  @visibleForTesting
  String get endpoint => _endpoint;

  bool get isDisposed => _disposed;

  bool get supportsSnapshotEvents =>
      _testSupportsSnapshotEvents ??
      (Platform.isWindows || Platform.isLinux || Platform.isMacOS);

  /// Raw length-prefixed event frames from the native event bridge.
  ///
  /// Recoverable Windows pipe disconnects are handled by the native bridge.
  /// A fatal native EndOfStream clears this cache so a later subscription can
  /// open a fresh EventChannel while snapshot polling remains available.
  Stream<Uint8List> get rawEventFrames {
    if (_isTestTransport) {
      return _testRawEvents ?? const Stream<Uint8List>.empty();
    }
    if (_disposed ||
        !(Platform.isWindows || Platform.isLinux || Platform.isMacOS) ||
        (Platform.isLinux || Platform.isMacOS) && _process == null) {
      return const Stream<Uint8List>.empty();
    }
    return _rawEventFrames ??
        (Platform.isMacOS
            ? _listenMacEventFrames()
            : _listenNativeEventFrames());
  }

  Stream<Uint8List> _listenMacEventFrames() {
    final controller = StreamController<Uint8List>.broadcast();
    _rawEventController = controller;
    _rawEventFrames = controller.stream;
    unawaited(() async {
      Socket? socket;
      try {
        socket = await Socket.connect(
          InternetAddress('$_endpoint.events', type: InternetAddressType.unix),
          0,
          timeout: const Duration(seconds: 2),
        );
        if (_disposed || !identical(_rawEventController, controller)) {
          socket.destroy();
          return;
        }
        _eventSocket = socket;
        _rawEventSubscription = readEventFrames(socket).listen(
          (frame) {
            if (!controller.isClosed) controller.add(frame);
          },
          onError: (Object error, StackTrace stack) {
            if (!controller.isClosed) controller.addError(error, stack);
          },
          onDone: () {
            socket?.destroy();
            if (identical(_rawEventController, controller)) {
              _eventSocket = null;
              _rawEventSubscription = null;
              _rawEventController = null;
              _rawEventFrames = null;
            }
            if (!controller.isClosed) unawaited(controller.close());
          },
          cancelOnError: false,
        );
      } on Object catch (error, stack) {
        socket?.destroy();
        if (!controller.isClosed) controller.addError(error, stack);
        if (identical(_rawEventController, controller)) {
          _rawEventController = null;
          _rawEventFrames = null;
        }
        if (!controller.isClosed) unawaited(controller.close());
      }
    }());
    return controller.stream;
  }

  Stream<Uint8List> _listenNativeEventFrames() {
    final controller = StreamController<Uint8List>.broadcast();
    final stream = controller.stream;
    _rawEventController = controller;
    _rawEventFrames = stream;
    final subscription = _nativeEvents
        .receiveBroadcastStream(<String, Object>{
          'pipe_name': '$_endpoint.events',
          if (Platform.isLinux) 'engine_pid': _process!.pid,
        })
        .listen(
          (Object? value) {
            if (value is! Uint8List) {
              debugPrint('Usque: ignored invalid engine event frame type.');
              return;
            }
            if (!controller.isClosed) {
              controller.add(value);
            }
          },
          onError: (Object error, StackTrace stackTrace) {
            if (!controller.isClosed) {
              controller.addError(error, stackTrace);
            }
          },
          onDone: () {
            if (identical(_rawEventController, controller)) {
              _rawEventController = null;
              _rawEventSubscription = null;
              _rawEventFrames = null;
            }
            if (!controller.isClosed) {
              unawaited(controller.close());
            }
          },
          cancelOnError: false,
        );
    _rawEventSubscription = subscription;
    return stream;
  }

  String allocateRequestId() {
    final factory = _testRequestIdFactory;
    if (factory != null) {
      return factory();
    }
    return '$pid-${++_requestSequence}';
  }

  Future<void> ensureStarted() async {
    _throwIfDisposed();
    if (_relaunching) {
      throw const EngineException('ENGINE_CLOSED', 'Usque is restarting.');
    }
    if (_isTestTransport && _startCount > 0) return;
    final existing = _starting;
    if (existing != null) {
      await existing;
      _throwIfDisposed();
      return;
    }
    if (!_isTestTransport && _process != null) return;
    final start = _isTestTransport ? _startTestTransport() : _startEngine();
    _starting = start;
    try {
      await start;
      if (!_isTestTransport && !_disposed) {
        _startCount++;
      }
    } on Object {
      GuiStartupObservation.instance.mark(4, failed: true);
      rethrow;
    } finally {
      _starting = null;
    }
    _throwIfDisposed();
  }

  Future<void> _startTestTransport() async {
    final testStart = _testEnsureStarted;
    if (testStart != null) await testStart();
    _throwIfDisposed();
    _startCount++;
  }

  Future<Uint8List> exchangeFrame(
    Uint8List request, {
    Duration timeout = const Duration(seconds: 5),
  }) async {
    _throwIfDisposed();
    final testExchange = _testExchange;
    if (testExchange != null) {
      return testExchange(request);
    }
    if (Platform.isWindows || Platform.isLinux) {
      try {
        final response = await _nativeTransport.invokeMethod<Uint8List>(
          'exchangeFrame',
          <String, Object>{
            'pipe_name': _endpoint,
            'request': request,
            if (Platform.isLinux) 'engine_pid': _process!.pid,
            // The native deadline releases its I/O thread if the Engine
            // stalls; Dart's own timeout alone cannot cancel a pipe read.
            'timeout_ms': timeout.inMilliseconds,
          },
        );
        if (response == null) {
          throw const EngineException(
            'ENGINE_IPC_INVALID_RESPONSE',
            'The native Named Pipe bridge returned no response.',
          );
        }
        return response;
      } on PlatformException catch (error) {
        throw EngineException(
          error.code,
          error.message ?? 'The native Named Pipe bridge failed.',
        );
      }
    }

    final socket = await Socket.connect(
      InternetAddress(_endpoint, type: InternetAddressType.unix),
      0,
      timeout: const Duration(seconds: 1),
    );
    try {
      socket.add(request);
      await socket.flush();
      return await readFrame(socket).timeout(timeout);
    } finally {
      socket.destroy();
    }
  }

  /// Whether a live process handle is currently held (production path only).
  bool get hasLiveProcess => _process != null;

  Future<String?> selectDiagnosticsDestination() async {
    try {
      final testSelect = _testSelectDiagnostics;
      if (testSelect != null) return await testSelect();
      return await _nativeTransport.invokeMethod<String>(
        'selectDiagnosticsDestination',
      );
    } on PlatformException catch (error) {
      throw EngineException(
        error.code,
        error.message ?? 'The diagnostic destination dialog failed.',
      );
    }
  }

  /// Asks the native save dialog for a destination, starting with
  /// [suggestedName]. The runners accept only `config.json` and
  /// `usque-warp-secret.json`; anything else starts as `config.json`.
  Future<String?> selectWarpSecretDestination({
    required String suggestedName,
  }) async {
    final testSelect = _testSelectWarpSecret;
    if (testSelect != null) return testSelect(suggestedName);
    return _nativeTransport.invokeMethod<String>(
      'selectWarpSecretDestination',
      <String, Object?>{'suggested_name': suggestedName},
    );
  }

  Future<T?> invokePlatformMethod<T>(
    String method, [
    Map<String, Object?>? arguments,
  ]) => _nativeTransport.invokeMethod<T>(method, arguments);

  Future<void> resetEventStream() async {
    _eventSocket?.destroy();
    _eventSocket = null;
    final subscription = _rawEventSubscription;
    final events = _rawEventController;
    _rawEventSubscription = null;
    _rawEventController = null;
    _rawEventFrames = null;
    try {
      await subscription?.cancel();
    } finally {
      if (events != null && !events.isClosed) await events.close();
    }
  }

  void dispose() {
    _disposed = true;
    _eventSocket?.destroy();
    _eventSocket = null;
    unawaited(_rawEventSubscription?.cancel());
    _rawEventSubscription = null;
    final events = _rawEventController;
    _rawEventController = null;
    _rawEventFrames = null;
    if (events != null && !events.isClosed) {
      unawaited(events.close());
    }
    final process = _process;
    _process = null;
    process?.kill();
  }

  /// The controller has confirmed Disconnect. Do not start a second Engine
  /// until this window's child has released its per-user lease.
  Future<void> _stopMacosEngineAfterCleanup() async {
    _throwIfDisposed();
    if (_relaunching) {
      throw const EngineException('MACOS_AGENT_BUSY', 'Usque is restarting.');
    }
    _relaunching = true;
    try {
      await _starting;
      final process = _process;
      if (process != null) {
        process.kill(ProcessSignal.sigterm);
        final code = await process.exitCode.timeout(
          const Duration(seconds: 30),
        );
        if (code != 0) {
          throw const EngineException(
            'ENGINE_SHUTDOWN_FAILED',
            'The Engine did not exit cleanly.',
          );
        }
      }
      if (identical(_process, process)) _process = null;
      _throwIfDisposed();
    } catch (_) {
      _relaunching = false;
      rethrow;
    }
  }

  /// A repaired installation replaces the executable, even at the same
  /// version. Reopen the pinned sidecar and its event socket, keeping the UI.
  Future<void> restartMacosEngineAfterCleanup() async {
    await _stopMacosEngineAfterCleanup();
    try {
      await resetEventStream();
    } finally {
      _relaunching = false;
    }
    await ensureStarted();
  }

  Future<void> relaunchMacosAppAfterCleanup() async {
    await _stopMacosEngineAfterCleanup();
    try {
      await _nativeTransport.invokeMethod<void>('relaunchMacosApp', {
        'cleanup_complete': true,
      });
    } catch (_) {
      _relaunching = false;
      rethrow;
    }
  }

  void _throwIfDisposed() {
    if (_disposed) {
      throw const EngineException(
        'ENGINE_CLOSED',
        'The Usque Engine client has already closed.',
      );
    }
  }

  Future<void> _startEngine() async {
    var executable = _engineExecutable();
    if (Platform.isMacOS &&
        !(kDebugMode &&
            (Platform.environment['USQUE_ENGINE_PATH'] ?? '')
                .trim()
                .isNotEmpty) &&
        await _nativeTransport.invokeMethod<bool>('macosUseInstalledEngine') ==
            true) {
      executable =
          '/Library/PrivilegedHelperTools/com.usque.agent/usque-engine';
    }
    if (Platform.isLinux && !kDebugMode) {
      executable =
          await _nativeTransport.invokeMethod<String>(
            'linuxEngineExecutable',
          ) ??
          executable;
    }
    if (!await File(executable).exists()) {
      throw EngineException(
        'ENGINE_BINARY_MISSING',
        'The Rust Engine sidecar is missing at $executable.',
      );
    }
    final configPath = _configPath();
    if (!Platform.isLinux) {
      await Directory(File(configPath).parent.path).create(recursive: true);
    }
    if (Platform.isMacOS) {
      await Directory(File(_endpoint).parent.path).create(recursive: true);
    }
    final arguments = <String>[
      '--config',
      configPath,
      if (Platform.isWindows) ...<String>[
        '--pipe',
        _endpoint,
        '--parent-pid',
        '$pid',
      ],
      if (Platform.isMacOS || Platform.isLinux) ...<String>[
        '--socket',
        _endpoint,
      ],
      if (Platform.isLinux || Platform.isMacOS) ...<String>[
        '--parent-pid',
        '$pid',
      ],
    ];
    final process = await Process.start(
      executable,
      arguments,
      mode: ProcessStartMode.normal,
      environment:
          Platform.isLinux && executable == '/usr/lib/usque/usque-engine'
          ? linuxInstalledEngineEnvironment(Platform.environment)
          : null,
      includeParentEnvironment:
          !(Platform.isLinux && executable == '/usr/lib/usque/usque-engine'),
    );
    final stderrCapture = _BoundedStderrCapture();
    final stderrDone = Completer<void>();
    unawaited(process.stdout.drain<void>());
    process.stderr.listen(
      stderrCapture.add,
      onError: (Object _, StackTrace _) {
        if (!stderrDone.isCompleted) stderrDone.complete();
      },
      onDone: () {
        if (!stderrDone.isCompleted) stderrDone.complete();
      },
      cancelOnError: true,
    );
    final exitCode = process.exitCode;
    // Dispose may race Process.start. Never publish an orphaned sidecar.
    if (_disposed) {
      process.kill();
      throw const EngineException(
        'ENGINE_CLOSED',
        'The Usque Engine client has already closed.',
      );
    }
    _process = process;
    unawaited(
      exitCode.then((_) {
        if (identical(_process, process)) {
          _process = null;
          final events = _rawEventController;
          if (!_disposed &&
              !_relaunching &&
              events != null &&
              !events.isClosed) {
            events.addError(
              const EngineException(
                'ENGINE_EVENT_UNAVAILABLE',
                'The Engine exited. Status will be checked again.',
              ),
            );
          }
        }
      }),
    );

    if (Platform.isWindows || Platform.isLinux || Platform.isMacOS) {
      _EngineStartupOutcome outcome;
      try {
        outcome = await Future.any<_EngineStartupOutcome>(
          <Future<_EngineStartupOutcome>>[
            (Platform.isMacOS
                    ? _waitForMacEngineSocket()
                    : _waitForWindowsEnginePipe())
                .then((_) => const _EngineStartupOutcome.ready()),
            exitCode.then(_EngineStartupOutcome.exited),
          ],
        );
      } on Object {
        if (identical(_process, process)) _process = null;
        process.kill();
        _throwIfDisposed();
        rethrow;
      }
      _throwIfDisposed();
      final code = outcome.exitCode;
      if (code != null) {
        if (identical(_process, process)) _process = null;
        await stderrDone.future;
        final stderr = stderrCapture.text();
        throw EngineException(
          'ENGINE_START_FAILED',
          'The local Usque Engine exited during startup with code $code'
              '${stderr.isEmpty ? '.' : ': $stderr'}',
        );
      }
      GuiStartupObservation.instance.mark(4);
    }
  }

  Future<void> _waitForMacEngineSocket() async {
    final deadline = DateTime.now().add(_windowsEngineReadyTimeout);
    while (!_disposed && DateTime.now().isBefore(deadline)) {
      try {
        final socket = await Socket.connect(
          InternetAddress(_endpoint, type: InternetAddressType.unix),
          0,
          timeout: const Duration(milliseconds: 200),
        );
        socket.destroy();
        return;
      } on SocketException {
        await Future<void>.delayed(const Duration(milliseconds: 50));
      }
    }
    _throwIfDisposed();
    throw const EngineException(
      'ENGINE_START_TIMEOUT',
      'The local Engine did not become ready in time.',
    );
  }

  Future<void> _waitForWindowsEnginePipe() async {
    try {
      await _nativeTransport
          .invokeMethod<void>('waitForEnginePipe', <String, Object>{
            'pipe_name': _endpoint,
            'timeout_ms': _windowsEngineReadyTimeout.inMilliseconds,
            if (Platform.isLinux) 'engine_pid': _process!.pid,
          });
    } on PlatformException catch (error) {
      throw EngineException(
        error.code,
        error.message ??
            'The local Usque Engine did not create its Named Pipe in time.',
      );
    }
  }
}

/// A persistent event socket can split or combine frames arbitrarily. Keep at
/// most one bounded frame, reject a malformed length before allocating its body,
/// and report EOF only when it interrupts a frame.
@visibleForTesting
Stream<Uint8List> readEventFrames(Stream<List<int>> input) async* {
  final header = Uint8List(4);
  var headerBytes = 0;
  Uint8List? frame;
  var used = 0;
  await for (final chunk in input) {
    var offset = 0;
    while (offset < chunk.length) {
      if (frame == null) {
        final count = (4 - headerBytes).clamp(0, chunk.length - offset);
        header.setRange(headerBytes, headerBytes + count, chunk, offset);
        headerBytes += count;
        offset += count;
        if (headerBytes < 4) continue;
        final length = ByteData.sublistView(header).getUint32(0, Endian.big);
        if (length == 0 || length > kMaximumFrameBytes) {
          throw const EngineException(
            'ENGINE_EVENT_FRAME_INVALID',
            'The Engine event frame length is invalid.',
          );
        }
        frame = Uint8List(length + 4)..setRange(0, 4, header);
        used = 4;
      }
      final count = (frame.length - used).clamp(0, chunk.length - offset);
      frame.setRange(used, used + count, chunk, offset);
      used += count;
      offset += count;
      if (used == frame.length) {
        yield frame;
        frame = null;
        used = 0;
        headerBytes = 0;
      }
    }
  }
  if (frame != null || headerBytes != 0) {
    throw const EngineException(
      'ENGINE_EVENT_TRUNCATED',
      'The Engine closed an incomplete event frame.',
    );
  }
}

/// Reads one length-prefixed frame from a byte stream (unix socket path).
@visibleForTesting
Future<Uint8List> readFrame(Stream<List<int>> stream) async {
  final iterator = StreamIterator<List<int>>(stream);
  final header = Uint8List(4);
  Uint8List? frame;
  var used = 0;
  try {
    while (await iterator.moveNext()) {
      final chunk = iterator.current;
      var offset = 0;
      if (frame == null) {
        offset = (4 - used).clamp(0, chunk.length);
        header.setRange(used, used + offset, chunk);
        used += offset;
        if (used < 4) continue;
        final expected = ByteData.sublistView(header).getUint32(0, Endian.big);
        if (expected > kMaximumFrameBytes) {
          throw const EngineException(
            'ENGINE_IPC_FRAME_TOO_LARGE',
            'The local Engine response exceeded 4 MiB.',
          );
        }
        frame = Uint8List(expected + 4)..setRange(0, 4, header);
      }
      final end = used + chunk.length - offset;
      if (end > frame.length) {
        throw const EngineException(
          'ENGINE_IPC_INVALID_RESPONSE',
          'The local Engine returned trailing frame bytes.',
        );
      }
      frame.setRange(used, end, chunk, offset);
      used = end;
      if (used == frame.length) return frame;
    }
    throw const EngineException(
      'ENGINE_IPC_TRUNCATED',
      'The local Engine closed an incomplete response.',
    );
  } finally {
    await iterator.cancel();
  }
}

String _engineExecutable() {
  final override = Platform.environment['USQUE_ENGINE_PATH'];
  if (kDebugMode && override != null && override.trim().isNotEmpty) {
    return override;
  }
  final appExecutable = File(Platform.resolvedExecutable);
  if (Platform.isWindows) {
    return '${appExecutable.parent.path}${Platform.pathSeparator}'
        'usque-engine.exe';
  }
  if (Platform.isLinux) {
    return '${appExecutable.parent.path}/usque-engine';
  }
  final contents = appExecutable.parent.parent;
  return '${contents.path}${Platform.pathSeparator}Resources'
      '${Platform.pathSeparator}usque-engine';
}

String _configPath() {
  if (Platform.isLinux) return linuxConfigPath(Platform.environment);
  if (Platform.isWindows) {
    final localAppData = Platform.environment['LOCALAPPDATA'];
    if (localAppData == null || localAppData.isEmpty) {
      throw const EngineException(
        'APP_DATA_UNAVAILABLE',
        'LOCALAPPDATA is unavailable.',
      );
    }
    return '$localAppData${Platform.pathSeparator}Usque'
        '${Platform.pathSeparator}config.json';
  }
  final home = Platform.environment['HOME'];
  if (home == null || home.isEmpty) {
    throw const EngineException('APP_DATA_UNAVAILABLE', 'HOME is unavailable.');
  }
  return '$home/Library/Application Support/Usque/config.json';
}

String _macSocketPath() {
  final home = Platform.environment['HOME'];
  if (home == null || home.isEmpty) {
    throw const EngineException('APP_DATA_UNAVAILABLE', 'HOME is unavailable.');
  }
  return '$home/Library/Caches/Usque/engine-$pid.sock';
}

/// XDG paths are absolute; relative environment values are ignored by spec.
@visibleForTesting
String linuxConfigPath(Map<String, String> environment) {
  final configured = environment['XDG_CONFIG_HOME'];
  if (configured != null && configured.startsWith('/')) {
    return '$configured/usque/config.json';
  }
  final home = environment['HOME'];
  if (home == null || !home.startsWith('/')) {
    throw const EngineException('APP_DATA_UNAVAILABLE', 'HOME is unavailable.');
  }
  return '$home/.config/usque/config.json';
}

/// The Engine creates and verifies its private 0700 runtime directory. The
/// privileged Agent rejects a root Engine, so root is refused before startup.
@visibleForTesting
String linuxSocketPath(Map<String, String> environment, {int? effectiveUid}) {
  if (effectiveUid == 0) {
    throw const EngineException(
      'LINUX_USER_SESSION_REQUIRED',
      'Usque cannot run as root.',
    );
  }
  final runtime = environment['XDG_RUNTIME_DIR'];
  if (runtime == null || !runtime.startsWith('/')) {
    throw const EngineException(
      'LINUX_USER_SESSION_REQUIRED',
      'The user session has no absolute XDG_RUNTIME_DIR.',
    );
  }
  final path = '$runtime/usque/engine-v1.sock';
  if (utf8.encode('$path.events').length >= 108) {
    throw const EngineException(
      'APP_DATA_UNAVAILABLE',
      'The user runtime directory is too long for a Unix socket.',
    );
  }
  return path;
}

/// Effective UID of this process from procfs, or null when unavailable.
@visibleForTesting
int? linuxEffectiveUid([String status = '/proc/self/status']) {
  final List<String> lines;
  try {
    lines = File(status).readAsLinesSync();
  } on FileSystemException {
    return null;
  }
  for (final line in lines) {
    if (!line.startsWith('Uid:')) continue;
    final ids = line.substring(4).trim().split(RegExp(r'\s+'));
    return ids.length == 4 ? int.tryParse(ids[1]) : null;
  }
  return null;
}

/// The installed Engine must load system libraries, not libraries inherited
/// from an AppImage mount or caller-controlled loader/plugin search variables.
@visibleForTesting
Map<String, String> linuxInstalledEngineEnvironment(
  Map<String, String> environment,
) => {
  'PATH': '/usr/sbin:/usr/bin:/sbin:/bin',
  if (environment['APPIMAGE'] case final String appImage
      when appImage.startsWith('/') && !appImage.contains('\u0000'))
    'APPIMAGE': appImage,
  for (final key in const [
    'HOME',
    'USER',
    'LOGNAME',
    'XDG_CONFIG_HOME',
    'XDG_DATA_HOME',
    'XDG_CACHE_HOME',
    'XDG_STATE_HOME',
    'XDG_RUNTIME_DIR',
    'XDG_CURRENT_DESKTOP',
    'XDG_SESSION_DESKTOP',
    'XDG_SESSION_TYPE',
    'DBUS_SESSION_BUS_ADDRESS',
    'DISPLAY',
    'WAYLAND_DISPLAY',
    'XAUTHORITY',
    'LANG',
    'LANGUAGE',
    'LC_ALL',
  ])
    key: ?environment[key],
};
