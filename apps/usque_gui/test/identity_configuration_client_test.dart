import 'dart:convert';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/services/control_codec.dart';
import 'package:usque/services/desktop_engine_client.dart';
import 'package:usque/services/desktop_engine_transport.dart';
import 'package:usque/services/engine_client.dart';

const _channel = MethodChannel('io.github.georgexie2333.usque/engine');

IdentityConfigurationFile _file() => IdentityConfigurationFile(
  name: 'config.json',
  bytes: Uint8List.fromList(utf8.encode('{"id":"wire"}')),
);

Uint8List _provisioning(IdentityConfigurationFile file, {String? team}) {
  final writer = ControlPayloadWriter()
    ..enumeration(1, 2)
    ..bytes(2, file.bytes)
    ..boolean(3, true)
    ..string(4, Platform.localeName);
  if (team != null) {
    writer.message(7, (ControlPayloadWriter()..string(1, team)).takeBytes());
  }
  return writer.takeBytes();
}

DesktopEngineClient _client(
  List<Uint8List> frames,
  Uint8List Function() response,
) {
  final client = DesktopEngineClient.forTest(
    transport: DesktopEngineTransport.forTest(
      exchange: (frame) async {
        frames.add(Uint8List.fromList(frame));
        return response();
      },
      requestIdFactory: () => 'r1',
    ),
  );
  addTearDown(client.dispose);
  return client;
}

Uint8List _ack() => const ControlCodec().frame(
  (ControlPayloadWriter()..string(1, 'r1')).takeBytes(),
);

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  const codec = ControlCodec();

  group('desktop wire encoding', () {
    test('first-run setup carries the file as the secret bytes', () async {
      final profile = UsqueProfile.defaultProfile();
      final state = ControlPayloadWriter()
        ..string(1, 'operation')
        ..string(2, profile.id)
        ..enumeration(3, 2);
      final frames = <Uint8List>[];
      final client = _client(
        frames,
        () => codec.frame(
          (ControlPayloadWriter()
                ..string(1, 'r1')
                ..message(26, state.takeBytes()))
              .takeBytes(),
        ),
      );
      final file = _file();

      final result = await client.initializeIdentityFromConfiguration(
        profile,
        operationId: 'operation',
        file: file,
        teamName: ' example-team ',
      );

      expect(result.phase, InitialIdentityPhase.pending);
      final payload = ControlPayloadWriter()
        ..string(1, 'operation')
        ..string(2, profile.id)
        ..message(3, _provisioning(file, team: 'example-team'));
      expect(
        frames.single,
        codec.buildRequestFrame(
          requestId: 'r1',
          payloadField: 49,
          payload: payload.takeBytes(),
        ),
      );
      // The client never wipes the caller's file: retries reuse it.
      expect(utf8.decode(file.bytes), '{"id":"wire"}');
    });

    test('a Consumer file sends no organization', () async {
      final profile = UsqueProfile.defaultProfile();
      final state = ControlPayloadWriter()
        ..string(1, 'operation')
        ..string(2, profile.id)
        ..enumeration(3, 2);
      final frames = <Uint8List>[];
      final client = _client(
        frames,
        () => codec.frame(
          (ControlPayloadWriter()
                ..string(1, 'r1')
                ..message(26, state.takeBytes()))
              .takeBytes(),
        ),
      );
      final file = _file();

      await client.initializeIdentityFromConfiguration(
        profile,
        operationId: 'operation',
        file: file,
      );

      final payload = ControlPayloadWriter()
        ..string(1, 'operation')
        ..string(2, profile.id)
        ..message(3, _provisioning(file));
      expect(
        frames.single,
        codec.buildRequestFrame(
          requestId: 'r1',
          payloadField: 49,
          payload: payload.takeBytes(),
        ),
      );
    });

    test('a new account request nests the profile and the file', () async {
      final profile = UsqueProfile.defaultProfile();
      final catalog = ControlPayloadWriter()
        ..message(1, codec.encodeProfile(profile))
        ..string(2, profile.id);
      final frames = <Uint8List>[];
      final client = _client(
        frames,
        () => codec.frame(
          (ControlPayloadWriter()
                ..string(1, 'r1')
                ..message(12, catalog.takeBytes()))
              .takeBytes(),
        ),
      );
      final file = _file();

      final result = await client.createProfileFromConfiguration(
        profile,
        file: file,
        teamName: 'example-team',
      );

      expect(result.activeProfileId, profile.id);
      final payload = ControlPayloadWriter()
        ..message(1, codec.encodeProfile(profile))
        ..message(2, _provisioning(file, team: 'example-team'));
      expect(
        frames.single,
        codec.buildRequestFrame(
          requestId: 'r1',
          payloadField: 26,
          payload: payload.takeBytes(),
        ),
      );
    });

    test('a repair puts the file, method and organization in place', () async {
      final profile = UsqueProfile.defaultProfile();
      final frames = <Uint8List>[];
      final client = _client(frames, _ack);
      final file = _file();

      await client.provisionIdentityFromConfiguration(
        profile,
        file: file,
        teamName: 'example-team',
      );

      final payload = ControlPayloadWriter()
        ..string(1, profile.id)
        ..bytes(2, file.bytes)
        ..boolean(3, true)
        ..string(4, Platform.localeName)
        ..enumeration(7, 2)
        ..message(
          8,
          (ControlPayloadWriter()..string(1, 'example-team')).takeBytes(),
        );
      expect(
        frames.single,
        codec.buildRequestFrame(
          requestId: 'r1',
          payloadField: 23,
          payload: payload.takeBytes(),
        ),
      );
    });

    test('a discarded file cannot be sent', () async {
      final frames = <Uint8List>[];
      final client = _client(frames, _ack);
      final file = _file()..wipe();

      await expectLater(
        client.provisionIdentityFromConfiguration(
          UsqueProfile.defaultProfile(),
          file: file,
        ),
        throwsStateError,
      );
      expect(frames, isEmpty);
    });

    test('the import capability is decoded from appended field 64', () async {
      final frames = <Uint8List>[];
      final client = _client(
        frames,
        () => codec.frame(
          (ControlPayloadWriter()
                ..string(1, 'r1')
                ..message(
                  15,
                  (ControlPayloadWriter()..boolean(64, true)).takeBytes(),
                ))
              .takeBytes(),
        ),
      );
      expect((await client.getCapabilities())!.warpConfigImport, isTrue);

      final older = _client(
        <Uint8List>[],
        () => codec.frame(
          (ControlPayloadWriter()
                ..string(1, 'r1')
                ..message(
                  15,
                  (ControlPayloadWriter()..boolean(51, true)).takeBytes(),
                ))
              .takeBytes(),
        ),
      );
      expect((await older.getCapabilities())!.warpConfigImport, isFalse);
    });

    test(
      'the save dialog suggests the name of what the Engine writes',
      () async {
        for (final (importing, expected) in [
          (true, 'config.json'),
          (false, 'usque-warp-secret.json'),
        ]) {
          final frames = <Uint8List>[];
          final suggested = <String>[];
          final client = DesktopEngineClient.forTest(
            transport: DesktopEngineTransport.forTest(
              exchange: (frame) async {
                frames.add(Uint8List.fromList(frame));
                return codec.frame(
                  (ControlPayloadWriter()
                        ..string(1, 'r1')
                        ..message(
                          15,
                          (ControlPayloadWriter()..boolean(64, importing))
                              .takeBytes(),
                        ))
                      .takeBytes(),
                );
              },
              requestIdFactory: () => 'r1',
              selectWarpSecretDestination: (name) async {
                suggested.add(name);
                return '/tmp/chosen.json';
              },
            ),
          );
          addTearDown(client.dispose);

          expect(await client.exportWarpSecret('profile'), '/tmp/chosen.json');
          expect(suggested, <String>[expected]);
          // The capability query, then the export itself.
          expect(frames, hasLength(2));
        }
      },
    );
  });

  group('native picker bridge', () {
    tearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(_channel, null);
    });

    void answer(Future<Object?> Function(MethodCall call) handler) {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(_channel, handler);
    }

    test('returns the name and an owned copy of the bytes', () async {
      MethodCall? seen;
      answer((call) async {
        seen = call;
        return <Object?, Object?>{
          'name': 'config.json',
          'bytes': Uint8List.fromList(utf8.encode('{"id":"picked"}')),
          // A path must never be accepted, even when a platform sends one.
          'path': '/home/someone/config.json',
        };
      });

      final file = (await pickIdentityConfigurationFile())!;

      expect(seen!.method, 'readWarpConfiguration');
      expect(seen!.arguments, isNull);
      expect(file.name, 'config.json');
      expect(utf8.decode(file.bytes), '{"id":"picked"}');
      // The copy is ours: wiping it makes the file unusable.
      file.wipe();
      expect(file.isUsable, isFalse);
    });

    test('a cancelled dialog yields nothing', () async {
      answer((call) async => null);
      expect(await pickIdentityConfigurationFile(), isNull);
    });

    test('oversize, empty and unreadable results carry fixed codes', () async {
      answer(
        (call) async => <Object?, Object?>{
          'name': 'big.json',
          'bytes': Uint8List(identityConfigurationMaxBytes + 1),
        },
      );
      final oversize = (await pickIdentityConfigurationFile())!;
      expect(oversize.errorCode, 'IMPORT_CONFIG_TOO_LARGE');
      expect(oversize.isUsable, isFalse);

      answer(
        (call) async => <Object?, Object?>{
          'name': 'big.json',
          'error': 'IMPORT_CONFIG_TOO_LARGE',
        },
      );
      expect(
        (await pickIdentityConfigurationFile())!.errorCode,
        'IMPORT_CONFIG_TOO_LARGE',
      );

      answer(
        (call) async => <Object?, Object?>{
          'name': 'config.json',
          'bytes': Uint8List(0),
        },
      );
      expect(
        (await pickIdentityConfigurationFile())!.errorCode,
        'IMPORT_FILE_READ_FAILED',
      );

      answer(
        (call) async => <Object?, Object?>{
          'name': 'config.json',
          'error': '/home/someone/private raw error',
        },
      );
      expect(
        (await pickIdentityConfigurationFile())!.errorCode,
        'IMPORT_FILE_READ_FAILED',
      );
    });

    test('display names carry no control characters or directories', () async {
      answer(
        (call) async => <Object?, Object?>{
          'name': 'conf\nig\u0000.json',
          'bytes': Uint8List.fromList(utf8.encode('{}')),
        },
      );
      final file = (await pickIdentityConfigurationFile())!;
      expect(file.name, 'conf ig .json');

      answer(
        (call) async => <Object?, Object?>{
          'name': 'a' * 300,
          'bytes': Uint8List.fromList(utf8.encode('{}')),
        },
      );
      expect((await pickIdentityConfigurationFile())!.name.runes.length, 96);
    });

    test('platform failures become fixed engine errors', () async {
      for (final entry in <String, String>{
        'IMPORT_FILE_BUSY': 'IMPORT_FILE_BUSY',
        'IMPORT_FILE_UNAVAILABLE': 'IMPORT_FILE_UNAVAILABLE',
        'SOMETHING_ELSE': 'IMPORT_FILE_READ_FAILED',
      }.entries) {
        answer(
          (call) async => throw PlatformException(
            code: entry.key,
            message: '/home/someone/private',
          ),
        );
        await expectLater(
          pickIdentityConfigurationFile(),
          throwsA(
            isA<EngineException>()
                .having((error) => error.code, 'code', entry.value)
                .having(
                  (error) => error.message,
                  'message',
                  isNot(contains('someone')),
                ),
          ),
        );
      }
    });

    test('a missing platform plugin is reported as unavailable', () async {
      await expectLater(
        pickIdentityConfigurationFile(),
        throwsA(
          isA<EngineException>().having(
            (error) => error.code,
            'code',
            'IMPORT_FILE_UNAVAILABLE',
          ),
        ),
      );
    });
  });

  group('method channel client', () {
    tearDown(() {
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(_channel, null);
    });

    test('sends the file bytes with each import command', () async {
      final calls = <MethodCall>[];
      TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
          .setMockMethodCallHandler(_channel, (call) async {
            calls.add(call);
            return switch (call.method) {
              'initializeIdentity' => <Object?, Object?>{
                'operation_id': 'operation',
                'profile_id': UsqueProfile.defaultProfileId,
                'phase': 'completed',
              },
              'createProfileWithIdentity' => <Object?, Object?>{
                'profiles': <Object?>[UsqueProfile.defaultProfile().toMap()],
                'active_profile_id': UsqueProfile.defaultProfileId,
              },
              _ => null,
            };
          });
      final client = MethodChannelEngineClient();
      final profile = UsqueProfile.defaultProfile();
      final file = _file();

      await client.initializeIdentityFromConfiguration(
        profile,
        operationId: 'operation',
        file: file,
        teamName: 'example-team',
      );
      await client.createProfileFromConfiguration(profile, file: file);
      await client.provisionIdentityFromConfiguration(profile, file: file);

      expect(calls.map((call) => call.method), <String>[
        'initializeIdentity',
        'createProfileWithIdentity',
        'provisionIdentity',
      ]);
      for (final call in calls) {
        final arguments = (call.arguments as Map).cast<String, Object?>();
        expect(arguments['method'], 'importConfig', reason: call.method);
        expect(
          utf8.decode(arguments['configuration']! as Uint8List),
          '{"id":"wire"}',
          reason: call.method,
        );
        expect(arguments['terms_accepted'], isTrue);
        expect(arguments.containsKey('license_key'), isFalse);
        expect(arguments.containsKey('callback_uri'), isFalse);
      }
      expect((calls.first.arguments as Map)['team_name'], 'example-team');
    });
  });
}
