import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/services/control_codec.dart';
import 'package:usque/services/desktop_engine_client.dart';
import 'package:usque/services/desktop_engine_transport.dart';
import 'package:usque/services/engine_client.dart';

/// Compact profile used only for fixed encode goldens (short wire fields).
const UsqueProfile _goldenProfile = UsqueProfile(
  id: 'p',
  name: 'X',
  endpointSelection: EndpointSelection.custom,
  endpointIpv4: 'a',
  endpointIpv6: 'b',
  endpointPort: 1,
  sni: 'c',
  mtu: 1280,
  masqueConnections: 3,
  dnsIpv4: 'd',
  dnsIpv6: 'e',
  killSwitch: true,
  allowLan: false,
  autoConnect: false,
  proxy: ProxySettings(
    socksIpv4: 's',
    socksIpv6: 't',
    socksPort: 1,
    httpIpv4: 'h',
    httpIpv6: 'i',
    httpPort: 1,
    dnsIpv4: 'j.j',
    dnsIpv6: 'k:k',
  ),
);

/// Fixed protobuf bytes for [_goldenProfile] encode (pins v1 field layout).
const List<int> _goldenProfileBytes = <int>[
  0x0a, 0x01, 0x70, // id "p"
  0x12, 0x01, 0x58, // name "X"
  0x18, 0x01, // mode VPN
  0x20, 0x01, // transport AUTO
  0x2a, 0x0d, // endpoint { (13 bytes)
  0x0a, 0x01, 0x61, //   ipv4 "a"
  0x12, 0x01, 0x62, //   ipv6 "b"
  0x18, 0x01, //   port 1
  0x22, 0x01, 0x63, //   sni "c"
  0x28, 0x02, //   selection CUSTOM (appended field 5)
  // }
  0x30, 0x01, // ip policy AUTO
  0x38, 0x80, 0x0a, // mtu 1280
  0x42, 0x01, 0x64, // dns "d"
  0x42, 0x01, 0x65, // dns "e"
  0x58, 0x01, // kill_switch true
  0x6a, 0x26, // proxy {
  0x0a, 0x03, 0x73, 0x3a, 0x31, //   socks "s:1"
  0x0a, 0x05, 0x5b, 0x74, 0x5d, 0x3a, 0x31, //   socks "[t]:1"
  0x12, 0x03, 0x68, 0x3a, 0x31, //   http "h:1"
  0x12, 0x05, 0x5b, 0x69, 0x5d, 0x3a, 0x31, //   http "[i]:1"
  0x20, 0x3c, //   udp idle 60
  0x28, 0x01, //   dns mode REMOTE
  0x32, 0x03, 0x6a, 0x2e, 0x6a, //   dns "j.j"
  0x32, 0x03, 0x6b, 0x3a, 0x6b, //   dns "k:k"
  // }
  0x70, 0x01, // dns mode TUNNEL
  0x7a, 0x06, // frontends {
  0x08, 0x01, //   tunnel true
  0x10, 0x01, //   socks5 true
  0x18, 0x01, //   http true
  // }
  0xca,
  0x01,
  0x00, // routing {} (field 25 present even when explicitly clearing rules)
  0xd0, 0x01, 0x03, // tls_fingerprint CHROME155 (appended field 26)
  0xd8, 0x01, 0x03, // optional masque_connections 3 (appended field 27)
  0x8a, 0x01, 0x02, // direct_dns { (field 17, 2 bytes)
  0x08, 0x01, //   mode PHYSICAL_SYSTEM
  // }
  0x90, 0x01, 0x01, // congestion_control CUBIC (field 18)
  0x98, 0x01, 0x01, // data_plane CONNECT_IP (appended field 19)
];

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test(
    'subscription pages restart a changed catalog without replaying a mutation',
    () async {
      var calls = 0;
      Uint8List reply(Map<String, Object?> metadata) {
        final payload = ControlPayloadWriter()..string(1, jsonEncode(metadata));
        return const ControlCodec().frame(
          (ControlPayloadWriter()
                ..string(1, 'subscription-request')
                ..message(30, payload.takeBytes()))
              .takeBytes(),
        );
      }

      final client = DesktopEngineClient.forTest(
        transport: DesktopEngineTransport.forTest(
          requestIdFactory: () => 'subscription-request',
          exchange: (frame) async {
            final wireText = utf8.decode(frame, allowMalformed: true);
            switch (++calls) {
              case 1:
                expect(wireText, contains('"action":"add"'));
                return reply({
                  'subscription': {'id': 'saved'},
                  'catalog_revision': 'old',
                  'subscriptions': [
                    {'id': 'old'},
                  ],
                  'next_offset': 1,
                });
              case 2:
                expect(wireText, contains('"action":"list_page"'));
                expect(wireText, contains('"catalog_revision":"old"'));
                final error = ControlPayloadWriter()
                  ..string(1, 'SUBSCRIPTION_STALE_REVISION');
                return const ControlCodec().frame(
                  (ControlPayloadWriter()
                        ..string(1, 'subscription-request')
                        ..message(2, error.takeBytes()))
                      .takeBytes(),
                );
              case 3:
                expect(wireText, contains('"action":"list"'));
                return reply({
                  'catalog_revision': 'new',
                  'subscriptions': [
                    {'id': 'first'},
                  ],
                  'next_offset': 1,
                });
              default:
                expect(wireText, contains('"action":"list_page"'));
                expect(wireText, contains('"catalog_revision":"new"'));
                expect(wireText, contains('"offset":1'));
                return reply({
                  'catalog_revision': 'new',
                  'subscriptions': [
                    {'id': 'second'},
                  ],
                });
            }
          },
        ),
      );
      addTearDown(client.dispose);
      final result = await client.endpointSubscriptionCommand({
        'action': 'add',
      });
      expect(calls, 4);
      expect(result['subscription'], {'id': 'saved'});
      expect(result['subscriptions'], [
        {'id': 'first'},
        {'id': 'second'},
      ]);
      expect(result['next_offset'], isNull);
    },
  );

  test('scenario command uses its own request and response boundary', () async {
    Uint8List? request;
    final client = DesktopEngineClient.forTest(
      transport: DesktopEngineTransport.forTest(
        requestIdFactory: () => 'scene-request',
        exchange: (frame) async {
          request = frame;
          final result = ControlPayloadWriter()
            ..string(1, '{"scenarios":[],"operation_id":"scene-operation"}');
          return const ControlCodec().frame(
            (ControlPayloadWriter()
                  ..string(1, 'scene-request')
                  ..message(29, result.takeBytes()))
                .takeBytes(),
          );
        },
      ),
    );
    addTearDown(client.dispose);
    final response = await client.scenarioCommand({'action': 'list'});
    expect(response['scenarios'], isEmpty);
    expect(response['operation_id'], 'scene-operation');
    expect(request, containsAllInOrder([0xaa, 0x03]));
  });
  test(
    'missing scenario response stays unknown and is never replayed',
    () async {
      var requests = 0;
      final client = DesktopEngineClient.forTest(
        transport: DesktopEngineTransport.forTest(
          requestIdFactory: () => 'scene-request',
          exchange: (_) async {
            requests++;
            return const ControlCodec().frame(
              (ControlPayloadWriter()..string(1, 'scene-request')).takeBytes(),
            );
          },
        ),
      );
      addTearDown(client.dispose);
      await expectLater(
        client.scenarioCommand({'action': 'activate'}),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'SCENARIO_RESULT_UNKNOWN',
          ),
        ),
      );
      expect(requests, 1);
      expect(const EngineCapabilities().connectionScenarios, isFalse);
      expect(
        EngineCapabilities.fromMap({
          'connection_scenarios': true,
        }).connectionScenarios,
        isTrue,
      );
    },
  );
  test('startup requests only non-secret profile metadata', () async {
    Uint8List? request;
    final client = DesktopEngineClient.forTest(
      transport: DesktopEngineTransport.forTest(
        requestIdFactory: () => 'r',
        exchange: (frame) async {
          request = frame;
          final catalog = ControlPayloadWriter()
            ..message(1, const ControlCodec().encodeProfile(_goldenProfile))
            ..string(2, 'p');
          return const ControlCodec().frame(
            (ControlPayloadWriter()
                  ..string(1, 'r')
                  ..message(12, catalog.takeBytes()))
                .takeBytes(),
          );
        },
      ),
    );
    addTearDown(client.dispose);
    final catalog = await client.readStartupProfiles();
    expect(request!.sublist(4), [10, 1, 114, 90, 2, 8, 1]);
    expect(catalog.profiles.single.name, 'X');
    expect(catalog.identityStates, isEmpty);
    expect(catalog.identityStatuses, isEmpty);
  });
  test('continuous capability appends connect and retry flags', () async {
    final frames = <Uint8List>[];
    final client = DesktopEngineClient.forTest(
      transport: DesktopEngineTransport.forTest(
        requestIdFactory: () => 'r1',
        exchange: (frame) async {
          frames.add(frame);
          if (frames.length == 1) {
            final caps = ControlPayloadWriter()..boolean(51, true);
            final response = ControlPayloadWriter()
              ..string(1, 'r1')
              ..message(15, caps.takeBytes());
            return const ControlCodec().frame(response.takeBytes());
          }
          return _statusResponse('r1');
        },
      ),
    );
    addTearDown(client.dispose);
    expect((await client.getCapabilities())!.continuousConnection, isTrue);
    await client.connect(UsqueProfile.defaultProfile());
    await client.retry();
    expect(frames[1].sublist(frames[1].length - 2), [16, 1]);
    expect(frames[2].sublist(frames[2].length - 2), [8, 1]);
  });

  test(
    'lost continuous acknowledgement queries status without resubmission',
    () async {
      var exchanges = 0;
      final frames = <Uint8List>[];
      final client = DesktopEngineClient.forTest(
        requestTimeout: (_) => const Duration(milliseconds: 30),
        transport: DesktopEngineTransport.forTest(
          requestIdFactory: () => 'r1',
          exchange: (frame) async {
            frames.add(frame);
            exchanges++;
            if (exchanges == 1) {
              final caps = ControlPayloadWriter()..boolean(51, true);
              final response = ControlPayloadWriter()
                ..string(1, 'r1')
                ..message(15, caps.takeBytes());
              return const ControlCodec().frame(response.takeBytes());
            }
            if (exchanges == 2) {
              return Completer<Uint8List>().future;
            }
            final status = ControlPayloadWriter()..enumeration(1, 2);
            final response = ControlPayloadWriter()
              ..string(1, 'r1')
              ..message(11, status.takeBytes());
            return const ControlCodec().frame(response.takeBytes());
          },
        ),
      );
      addTearDown(client.dispose);
      await client.getCapabilities();
      final snapshot = await client.connect(UsqueProfile.defaultProfile());
      expect(snapshot.phase, ConnectionPhase.preparing);
      expect(exchanges, 3);
      expect(frames.last.sublist(frames.last.length - 2), [0x52, 0]);
    },
  );

  test('LAN bypass defaults on but preserves saved settings', () {
    const profile = UsqueProfile(
      id: UsqueProfile.defaultProfileId,
      name: 'Default',
    );
    expect(profile.allowLan, isTrue);
    final saved = profile.copyWith(allowLan: false).toMap();
    expect(UsqueProfile.fromMap(saved).allowLan, isFalse);
  });
  test(
    'settings submission bypasses a pending connection and connect never upserts',
    () async {
      final connecting = Completer<Uint8List>();
      final frames = <Uint8List>[];
      final client = DesktopEngineClient.forTest(
        transport: DesktopEngineTransport.forTest(
          requestIdFactory: () => '1',
          exchange: (request) async {
            frames.add(request);
            if (frames.length == 1) return connecting.future;
            const codec = ControlCodec();
            final state = ControlPayloadWriter()
              ..string(1, 'one')
              ..unsigned(2, 1)
              ..boolean(10, true)
              ..enumeration(7, 4);
            return codec.frame(
              (ControlPayloadWriter()
                    ..string(1, '1')
                    ..message(22, state.takeBytes()))
                  .takeBytes(),
            );
          },
        ),
      );
      addTearDown(client.dispose);
      final connection = client.connect(UsqueProfile.defaultProfile());
      await Future<void>.delayed(Duration.zero);
      expect(frames.single[7], 0x62); // Connect, not UpsertProfile.
      final saved = await client.saveNetworkSettings(
        'op',
        UsqueProfile.defaultProfileId,
        UsqueProfile.defaultProfile(),
        ['mtu'],
      );
      expect(saved.persisted, isTrue);
      expect(frames, hasLength(2));
      connecting.complete(_statusResponse('1'));
      await connection;
    },
  );

  group('ControlCodec protobuf golden bytes', () {
    const codec = ControlCodec();

    test('GetStatus request frame matches the fixed Rust v1 snapshot', () {
      expect(debugEncodeGetStatusFrame('r1'), <int>[
        0,
        0,
        0,
        6,
        0x0a,
        2,
        0x72,
        0x31,
        0x52,
        0,
      ]);
    });

    test('status response golden decodes disconnected phase', () {
      final snapshot = debugDecodeStatusFrame(
        Uint8List.fromList(<int>[
          0,
          0,
          0,
          8,
          0x0a,
          2,
          0x72,
          0x31,
          0x5a,
          2,
          0x08,
          1,
        ]),
        'r1',
      );
      expect(snapshot.phase, ConnectionPhase.disconnected);
    });

    test('snapshot preserves structured recovery code and retryability', () {
      final error = ControlPayloadWriter()
        ..string(1, 'WINDOWS_RECOVERY_EXHAUSTED')
        ..string(2, 'sanitized')
        ..boolean(3, true);
      final snapshotBody = ControlPayloadWriter()
        ..enumeration(1, 10)
        ..message(8, error.takeBytes());
      final responseBody = ControlPayloadWriter()
        ..string(1, 'r1')
        ..message(11, snapshotBody.takeBytes());
      final snapshot = debugDecodeStatusFrame(
        codec.frame(responseBody.takeBytes()),
        'r1',
      );
      expect(snapshot.phase, ConnectionPhase.error);
      expect(snapshot.errorCode, 'WINDOWS_RECOVERY_EXHAUSTED');
      expect(snapshot.errorRetryable, isTrue);
      expect(snapshot.warning, 'sanitized');
    });

    test('buildRequestFrame is stable for empty GetStatus payload', () {
      final frame = codec.buildRequestFrame(
        requestId: 'r1',
        payloadField: 10,
        payload: Uint8List(0),
      );
      expect(frame, debugEncodeGetStatusFrame('r1'));
    });

    test('minimal profile encode matches fixed golden bytes', () {
      expect(codec.encodeProfile(_goldenProfile), _goldenProfileBytes);
    });

    test('encoded profile decodes through a catalog response frame', () {
      final profileBytes = codec.encodeProfile(_goldenProfile);
      final catalogBody = ControlPayloadWriter()
        ..message(1, Uint8List.fromList(profileBytes))
        ..string(2, 'p');
      final responseBody = ControlPayloadWriter()
        ..string(1, 'r2')
        ..message(12, catalogBody.takeBytes());
      final framed = codec.frame(responseBody.takeBytes());
      final catalog = debugDecodeProfileCatalogFrame(framed, 'r2');
      expect(catalog.activeProfileId, 'p');
      expect(catalog.profiles, hasLength(1));
      expect(catalog.profiles.single.id, 'p');
      expect(catalog.profiles.single.name, 'X');
      expect(catalog.profiles.single.endpointIpv4, 'a');
      expect(catalog.profiles.single.endpointPort, 1);
      expect(catalog.profiles.single.sni, 'c');
      expect(catalog.profiles.single.mtu, 1280);
      expect(catalog.profiles.single.killSwitch, isTrue);
      expect(catalog.profiles.single.allowLan, isFalse);
      expect(catalog.profiles.single.proxy.socksPort, 1);
      expect(catalog.profiles.single.proxy.httpPort, 1);
      expect(catalog.profiles.single.proxy.dnsIpv4, 'j.j');
      expect(catalog.profiles.single.proxy.dnsIpv6, 'k:k');
      expect(catalog.profiles.single.directDns, const DirectDnsSettings());
      expect(catalog.profiles.single.geoDirectCountries, isEmpty);
    });

    test(
      'legacy profile bytes without field 16 decode empty geo countries',
      () {
        final catalogBody = ControlPayloadWriter()
          ..message(1, Uint8List.fromList(_goldenProfileBytes))
          ..string(2, 'p');
        final responseBody = ControlPayloadWriter()
          ..string(1, 'r2')
          ..message(12, catalogBody.takeBytes());
        final catalog = debugDecodeProfileCatalogFrame(
          codec.frame(responseBody.takeBytes()),
          'r2',
        );
        expect(catalog.profiles.single.geoDirectCountries, isEmpty);
      },
    );

    test('geo_direct_countries field 16 round-trips', () {
      const profile = UsqueProfile(
        id: 'p',
        name: 'X',
        geoDirectCountries: <String>['CN'],
      );
      final encoded = codec.encodeProfile(profile);
      expect(encoded, containsAllInOrder(<int>[0x82, 0x01, 0x02, 0x43, 0x4e]));
      final catalogBody = ControlPayloadWriter()
        ..message(1, encoded)
        ..string(2, 'p');
      final responseBody = ControlPayloadWriter()
        ..string(1, 'r3')
        ..message(12, catalogBody.takeBytes());
      final catalog = debugDecodeProfileCatalogFrame(
        codec.frame(responseBody.takeBytes()),
        'r3',
      );
      expect(catalog.profiles.single.geoDirectCountries, <String>['CN']);
    });
    test('bypass_domains field 23 round-trips', () {
      const profile = UsqueProfile(
        id: 'p',
        name: 'X',
        bypassDomains: <String>['example.com'],
      );
      final encoded = codec.encodeProfile(profile);
      expect(encoded, containsAllInOrder(<int>[0xba, 0x01, 11]));
      final catalogBody = ControlPayloadWriter()
        ..message(1, encoded)
        ..string(2, 'p');
      final responseBody = ControlPayloadWriter()
        ..string(1, 'r3')
        ..message(12, catalogBody.takeBytes());
      final catalog = debugDecodeProfileCatalogFrame(
        codec.frame(responseBody.takeBytes()),
        'r3',
      );
      expect(catalog.profiles.single.bypassDomains, <String>['example.com']);
    });
  });

  group('ControlCodec truncated / oversized handling', () {
    const codec = ControlCodec();

    test('truncated response header throws ENGINE_IPC_TRUNCATED', () {
      expect(
        () => codec.decodeResponse(Uint8List.fromList(<int>[0, 0]), 'r1'),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'ENGINE_IPC_TRUNCATED',
          ),
        ),
      );
    });

    test('length mismatch throws ENGINE_IPC_INVALID_RESPONSE', () {
      // Claims 8 payload bytes but only provides 2 after the header.
      final frame = Uint8List.fromList(<int>[0, 0, 0, 8, 0x0a, 0]);
      expect(
        () => codec.decodeResponse(frame, 'r1'),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'ENGINE_IPC_INVALID_RESPONSE',
          ),
        ),
      );
    });

    test('oversized framed length throws ENGINE_IPC_INVALID_RESPONSE', () {
      final frame = Uint8List(8);
      ByteData.sublistView(frame).setUint32(0, kMaximumFrameBytes + 1);
      expect(
        () => codec.decodeResponse(frame, 'r1'),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'ENGINE_IPC_INVALID_RESPONSE',
          ),
        ),
      );
    });

    test('malformed protobuf payload throws ENGINE_IPC_INVALID_RESPONSE', () {
      // Request id "r1" followed by wire type 3 (start-group), which the reader
      // rejects as an invalid protobuf field.
      expect(
        () => codec.decodeResponse(
          _framed(<int>[0x0a, 2, 0x72, 0x31, 0x1b]),
          'r1',
        ),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'ENGINE_IPC_INVALID_RESPONSE',
          ),
        ),
      );
    });

    test('non-numeric listener port throws ENGINE_IPC_INVALID_RESPONSE', () {
      final proxy = ControlPayloadWriter()..string(1, '127.0.0.1:notaport');
      final profile = ControlPayloadWriter()
        ..string(1, 'p')
        ..string(2, 'X')
        ..message(13, proxy.takeBytes());
      final catalog = ControlPayloadWriter()
        ..message(1, profile.takeBytes())
        ..string(2, 'p');
      final response = ControlPayloadWriter()
        ..string(1, 'r1')
        ..message(12, catalog.takeBytes());
      expect(
        () => codec.decodeResponse(codec.frame(response.takeBytes()), 'r1'),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'ENGINE_IPC_INVALID_RESPONSE',
          ),
        ),
      );
    });

    test('malformed event payload throws ENGINE_IPC_INVALID_RESPONSE', () {
      expect(
        () => codec.decodeEventSnapshot(_framed(<int>[0x1b])),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'ENGINE_IPC_INVALID_RESPONSE',
          ),
        ),
      );
    });

    test('request frame larger than 4 MiB is rejected', () {
      final huge = Uint8List(kMaximumFrameBytes + 1);
      expect(
        () => codec.frame(huge),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'ENGINE_IPC_FRAME_TOO_LARGE',
          ),
        ),
      );
    });

    test('truncated event header throws ENGINE_EVENT_TRUNCATED', () {
      expect(
        () => codec.decodeEventSnapshot(Uint8List.fromList(<int>[0, 0, 0])),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'ENGINE_EVENT_TRUNCATED',
          ),
        ),
      );
    });

    test('readFrame accepts every header/body split and zero length', () async {
      for (final length in [0, 1, 255, 1024]) {
        final bytes = Uint8List(length + 4);
        ByteData.sublistView(bytes).setUint32(0, length);
        for (var i = 4; i < bytes.length; i++) {
          bytes[i] = i % 251;
        }
        for (var split = 0; split <= bytes.length; split++) {
          final response = await readFrame(
            Stream<List<int>>.fromIterable([
              Uint8List.sublistView(bytes, 0, split),
              const [],
              Uint8List.sublistView(bytes, split),
            ]),
          );
          expect(response, orderedEquals(bytes));
        }
      }
    });

    test('readFrame stops listening after the first complete frame', () async {
      var cancelled = false;
      final stream = StreamController<List<int>>(
        onCancel: () => cancelled = true,
      );
      final response = readFrame(stream.stream);
      final bytes = [0, 0, 0, 3, 255, 42, 127];
      for (final byte in bytes) {
        stream.add([byte]);
      }
      expect(await response, orderedEquals(bytes));
      expect(cancelled, isTrue);
      await stream.close();
    });

    test('readFrame rejects trailing bytes in the completing chunk', () async {
      await expectLater(
        readFrame(
          Stream<List<int>>.fromIterable([
            [0, 0, 0],
            [2, 23],
            [44, 0],
          ]),
        ),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'ENGINE_IPC_INVALID_RESPONSE',
          ),
        ),
      );
    });

    test('readFrame rejects oversized declared length', () async {
      final header = Uint8List(4);
      ByteData.sublistView(header).setUint32(0, kMaximumFrameBytes + 1);
      expect(
        () => readFrame(Stream<List<int>>.value(header)),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'ENGINE_IPC_FRAME_TOO_LARGE',
          ),
        ),
      );
    });

    test('readFrame rejects truncated stream', () async {
      final header = Uint8List(4);
      ByteData.sublistView(header).setUint32(0, 10);
      expect(
        () => readFrame(Stream<List<int>>.value(header)),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'ENGINE_IPC_TRUNCATED',
          ),
        ),
      );
    });
  });

  group('DesktopEngineClient coordination', () {
    test('native event channel reopens after end of stream', () async {
      if (!Platform.isWindows) return;

      const events = EventChannel(
        'io.github.georgexie2333.usque/engine_events',
      );
      var listens = 0;
      final messenger =
          TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
      void installHandler({required bool endImmediately}) {
        messenger.setMockStreamHandler(
          events,
          MockStreamHandler.inline(
            onListen: (_, MockStreamHandlerEventSink sink) {
              listens += 1;
              scheduleMicrotask(
                endImmediately
                    ? sink.endOfStream
                    : () => sink.success(Uint8List.fromList(<int>[0, 0, 0, 0])),
              );
            },
          ),
        );
      }

      installHandler(endImmediately: true);
      addTearDown(() {
        messenger.setMockStreamHandler(events, null);
      });

      final transport = DesktopEngineTransport();
      addTearDown(transport.dispose);
      await transport.rawEventFrames.drain<void>();
      messenger.setMockStreamHandler(events, null);
      installHandler(endImmediately: false);
      final frame = await transport.rawEventFrames.first;

      expect(frame, <int>[0, 0, 0, 0]);
      expect(listens, 2);
    });

    test(
      'start-once: concurrent ensureStarted runs the start path once',
      () async {
        var starts = 0;
        final entered = Completer<void>();
        final release = Completer<void>();
        final transport = DesktopEngineTransport.forTest(
          exchange: (_) async => _statusResponse('1'),
          ensureStarted: () async {
            starts++;
            if (!entered.isCompleted) {
              entered.complete();
            }
            await release.future;
          },
          requestIdFactory: () => '1',
        );

        final a = transport.ensureStarted();
        await entered.future;
        final b = transport.ensureStarted();
        final c = transport.ensureStarted();
        release.complete();
        await Future.wait(<Future<void>>[a, b, c]);
        expect(starts, 1);
        expect(transport.startCount, 1);

        // Subsequent ensureStarted is a no-op after a successful start.
        await transport.ensureStarted();
        expect(starts, 1);
        expect(transport.startCount, 1);
      },
    );

    test('failed startup can retry without retaining its future', () async {
      var starts = 0;
      final failure = StateError('startup failed');
      final transport = DesktopEngineTransport.forTest(
        exchange: (_) async => _statusResponse('1'),
        ensureStarted: () async {
          if (++starts == 1) throw failure;
        },
      );
      addTearDown(transport.dispose);

      await expectLater(transport.ensureStarted(), throwsA(same(failure)));
      expect(transport.startCount, 0);

      await transport.ensureStarted();
      expect(starts, 2);
      expect(transport.startCount, 1);

      await transport.ensureStarted();
      expect(starts, 2);
      expect(transport.startCount, 1);
    });

    test('client requests share a single transport start', () async {
      var starts = 0;
      var idSeq = 0;
      final client = DesktopEngineClient.forTest(
        transport: DesktopEngineTransport.forTest(
          exchange: (_) async => _statusResponse('$idSeq'),
          ensureStarted: () async {
            starts++;
          },
          requestIdFactory: () => '${++idSeq}',
        ),
      );
      await client.snapshot();
      await client.snapshot();
      expect(starts, 1);
      client.dispose();
    });

    test(
      'dispose marks transport closed and blocks subsequent requests',
      () async {
        final transport = DesktopEngineTransport.forTest(
          exchange: (_) async => _statusResponse('1'),
          requestIdFactory: () => '1',
        );
        final client = DesktopEngineClient.forTest(transport: transport);
        client.dispose();
        expect(transport.isDisposed, isTrue);
        await expectLater(
          client.snapshot(),
          throwsA(
            isA<EngineException>().having(
              (e) => e.code,
              'code',
              'ENGINE_CLOSED',
            ),
          ),
        );
      },
    );

    test(
      'dispose during ensureStarted closes waiters with ENGINE_CLOSED',
      () async {
        final entered = Completer<void>();
        final release = Completer<void>();
        final transport = DesktopEngineTransport.forTest(
          exchange: (_) async => _statusResponse('1'),
          ensureStarted: () async {
            entered.complete();
            await release.future;
          },
          requestIdFactory: () => '1',
        );
        final client = DesktopEngineClient.forTest(transport: transport);
        final pending = client.snapshot();
        await entered.future;
        final waiting = transport.ensureStarted();
        final closed = throwsA(
          isA<EngineException>().having((e) => e.code, 'code', 'ENGINE_CLOSED'),
        );
        final expectations = Future.wait(<Future<void>>[
          expectLater(pending, closed),
          expectLater(waiting, closed),
        ]);
        client.dispose();
        release.complete();
        await expectations;
        expect(transport.startCount, 0);
      },
    );

    test('concurrent requests are serialized on the client queue', () async {
      final order = <String>[];
      final firstEntered = Completer<void>();
      final releaseFirst = Completer<void>();
      var requestIds = 0;
      final transport = DesktopEngineTransport.forTest(
        exchange: (Uint8List request) async {
          final id = ++requestIds;
          order.add('start-$id');
          if (id == 1) {
            firstEntered.complete();
            await releaseFirst.future;
          }
          order.add('end-$id');
          return _statusResponse('$id');
        },
        requestIdFactory: () => '${requestIds + 1}',
      );
      final client = DesktopEngineClient.forTest(transport: transport);

      final first = client.snapshot();
      final second = client.snapshot();
      await firstEntered.future;
      expect(order, <String>['start-1']);
      releaseFirst.complete();
      await Future.wait(<Future<EngineSnapshot>>[first, second]);
      expect(order, <String>['start-1', 'end-1', 'start-2', 'end-2']);
      client.dispose();
    });

    test('update discovery does not wait behind the mutation queue', () async {
      final firstEntered = Completer<void>();
      final releaseFirst = Completer<void>();
      final updateFinished = Completer<void>();
      var requestIds = 0;
      final transport = DesktopEngineTransport.forTest(
        exchange: (Uint8List request) async {
          final requestId = utf8RequestIdHint(request)!;
          if (requestId == '1') {
            firstEntered.complete();
            await releaseFirst.future;
            return _statusResponse(requestId);
          }
          updateFinished.complete();
          return _updateResponse(requestId);
        },
        requestIdFactory: () => '${++requestIds}',
      );
      final client = DesktopEngineClient.forTest(transport: transport);

      final status = client.snapshot();
      await firstEntered.future;
      final update = client.checkForUpdates(manual: false);
      await updateFinished.future.timeout(const Duration(seconds: 1));
      expect((await update).available, isFalse);
      releaseFirst.complete();
      await status;
      client.dispose();
    });

    test(
      'structured engine errors map to EngineException without retry mask',
      () async {
        final transport = DesktopEngineTransport.forTest(
          exchange: (_) async => Uint8List.fromList(<int>[
            0,
            0,
            0,
            18,
            0x0a,
            2,
            0x72,
            0x31,
            0x12,
            12,
            0x0a,
            1,
            0x45,
            0x12,
            7,
            0x62,
            0x6c,
            0x6f,
            0x63,
            0x6b,
            0x65,
            0x64,
          ]),
          requestIdFactory: () => 'r1',
        );
        final client = DesktopEngineClient.forTest(transport: transport);
        await expectLater(
          client.snapshot(),
          throwsA(
            isA<EngineException>()
                .having((e) => e.code, 'code', 'E')
                .having((e) => e.message, 'message', 'blocked'),
          ),
        );
        client.dispose();
      },
    );

    test('structured engine retryability reaches EngineException', () async {
      const codec = ControlCodec();
      final error = ControlPayloadWriter()
        ..string(1, 'WINDOWS_RECOVERY_EXHAUSTED')
        ..string(2, 'sanitized')
        ..boolean(3, true);
      final response = ControlPayloadWriter()
        ..string(1, 'r1')
        ..message(2, error.takeBytes());
      final transport = DesktopEngineTransport.forTest(
        exchange: (_) async => codec.frame(response.takeBytes()),
        requestIdFactory: () => 'r1',
      );
      final client = DesktopEngineClient.forTest(transport: transport);
      await expectLater(
        client.snapshot(),
        throwsA(
          isA<EngineException>()
              .having(
                (error) => error.code,
                'code',
                'WINDOWS_RECOVERY_EXHAUSTED',
              )
              .having((error) => error.retryable, 'retryable', isTrue),
        ),
      );
      client.dispose();
    });

    test('transport exchange failures map to ENGINE_IPC_UNAVAILABLE', () async {
      final transport = DesktopEngineTransport.forTest(
        exchange: (_) async {
          throw StateError('pipe broken');
        },
        requestIdFactory: () => 'r1',
      );
      final client = DesktopEngineClient.forTest(transport: transport);
      await expectLater(
        client.snapshot(),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'ENGINE_IPC_UNAVAILABLE',
          ),
        ),
      );
      client.dispose();
    });

    test('malformed poll frame maps to ENGINE_IPC_INVALID_RESPONSE', () async {
      final transport = DesktopEngineTransport.forTest(
        exchange: (_) async => _framed(<int>[0x0a, 2, 0x72, 0x31, 0x1b]),
        requestIdFactory: () => 'r1',
      );
      final client = DesktopEngineClient.forTest(transport: transport);
      await expectLater(
        client.snapshot(),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'ENGINE_IPC_INVALID_RESPONSE',
          ),
        ),
      );
      client.dispose();
    });

    test('request id mismatch is mapped by the codec', () async {
      final transport = DesktopEngineTransport.forTest(
        exchange: (_) async => _statusResponse('other'),
        requestIdFactory: () => 'expected',
      );
      final client = DesktopEngineClient.forTest(transport: transport);
      await expectLater(
        client.snapshot(),
        throwsA(
          isA<EngineException>().having(
            (e) => e.code,
            'code',
            'ENGINE_IPC_REQUEST_MISMATCH',
          ),
        ),
      );
      client.dispose();
    });

    test('tunnel host is a single payload alongside future extensions', () {
      const codec = ControlCodec();
      Uint8List response(List<int> fields) {
        final writer = ControlPayloadWriter()..string(1, 'r1');
        for (final field in fields) {
          writer.message(field, Uint8List(0));
        }
        return codec.frame(writer.takeBytes());
      }

      for (final fields in const [
        [32, 35],
        [35, 32],
        [35, 35],
        [10, 35],
        [11, 11],
      ]) {
        expect(
          () => codec.decodeResponse(response(fields), 'r1'),
          throwsA(isA<EngineException>()),
        );
      }
      expect(
        codec.decodeResponse(response([35, 99]), 'r1').tunnelHost,
        isEmpty,
      );
      expect(
        () => codec.decodeResponse(
          response([10, 99]),
          'r1',
          requireEmptyAck: true,
        ),
        throwsA(isA<EngineException>()),
      );
    });

    test('reset acknowledgements must have exactly one empty response', () {
      const codec = ControlCodec();
      for (final suffix in const [
        [90, 2, 8, 1],
        [82, 0, 82, 0],
        [82, 2, 8, 1],
        [82, 0, 90, 2, 8, 1],
        [10, 2, 114, 49, 82, 0],
      ]) {
        final frame = codec.frame(
          Uint8List.fromList([10, 2, 114, 49, ...suffix]),
        );
        expect(
          () => codec.decodeResponse(frame, 'r1', requireEmptyAck: true),
          throwsA(isA<EngineException>()),
        );
      }
    });

    test(
      'audit3 query cannot accept an ID-only frame as reset success',
      () async {
        var calls = 0;
        final transport = DesktopEngineTransport.forTest(
          exchange: (frame) async {
            if (++calls == 1) throw TimeoutException('no reply');
            return Uint8List.fromList([0, 0, 0, 4, 10, 2, 114, 49]);
          },
          requestIdFactory: () => 'r1',
        );
        final client = DesktopEngineClient.forTest(transport: transport);
        addTearDown(client.dispose);
        await expectLater(
          client.clearAllData(confirmed: true),
          throwsA(isA<EngineException>()),
        );
      },
    );
    test(
      'clear timeout sends only an unconfirmed query for the same operation',
      () async {
        final frames = <Uint8List>[];
        final transport = DesktopEngineTransport.forTest(
          exchange: (frame) async {
            frames.add(Uint8List.fromList(frame));
            if (frames.length == 1) throw TimeoutException('reply lost');
            return Uint8List.fromList([0, 0, 0, 6, 10, 2, 114, 49, 82, 0]);
          },
          requestIdFactory: () => 'r1',
        );
        final client = DesktopEngineClient.forTest(transport: transport);
        addTearDown(client.dispose);
        await client.clearAllData(confirmed: true);
        expect(frames, hasLength(2));
        // ControlRequest #22. The first request has confirmed=true, the
        // second omits confirmation entirely and sets only query_only.
        final id = frames.first.sublist(15);
        expect(id, hasLength(36));
        expect(frames.first.sublist(8, 15), [178, 1, 40, 8, 1, 18, 36]);
        expect(frames.last.sublist(8), [178, 1, 40, 18, 36, ...id, 24, 1]);
      },
    );

    test(
      'hanging exchange maps to ENGINE_REQUEST_TIMEOUT without retry',
      () async {
        var exchanges = 0;
        final transport = DesktopEngineTransport.forTest(
          exchange: (_) async {
            exchanges++;
            // Never complete — client timeout must abort without a second attempt.
            return Completer<Uint8List>().future;
          },
          requestIdFactory: () => 'r1',
        );
        final client = DesktopEngineClient.forTest(
          transport: transport,
          requestTimeout: (_) => const Duration(milliseconds: 30),
        );
        await expectLater(
          client.snapshot(),
          throwsA(
            isA<EngineException>().having(
              (e) => e.code,
              'code',
              'ENGINE_REQUEST_TIMEOUT',
            ),
          ),
        );
        expect(exchanges, 1);
        client.dispose();
      },
    );

    for (final seconds in [6, 181]) {
      testWidgets('Ads download accepts a reply after $seconds seconds', (
        tester,
      ) async {
        final response = Completer<Uint8List>();
        final requests = <Uint8List>[];
        final client = DesktopEngineClient.forTest(
          transport: DesktopEngineTransport.forTest(
            requestIdFactory: () => 'ads',
            exchange: (request) {
              requests.add(request);
              return response.future;
            },
          ),
        );
        addTearDown(client.dispose);
        List<GeoRulesUpdateResult>? result;
        Object? failure;
        final download = client.updateAdsRules().then<void>(
          (value) => result = value,
          onError: (Object error) => failure = error,
        );
        await tester.pump();
        await tester.pump(Duration(seconds: seconds));
        expect(failure, isNull);
        expect(result, isNull);
        expect(requests, [
          const ControlCodec().buildRequestFrame(
            requestId: 'ads',
            payloadField: 51,
            payload: Uint8List(0),
          ),
        ]);
        response.complete(_geoRulesUpdateResponse('ads'));
        await tester.pump();
        await download;
        expect(failure, isNull);
        expect(result, hasLength(1));
        expect(result!.single.status, GeoRulesUpdateStatus.updated);
        expect(result!.single.artifactKind, 'geosite');
        expect(result!.single.artifactScope, 'global');
      });
    }

    testWidgets('Ads download deadline is bounded and never replays a mutation', (
      tester,
    ) async {
      var exchanges = 0;
      final response = Completer<Uint8List>();
      final client = DesktopEngineClient.forTest(
        transport: DesktopEngineTransport.forTest(
          requestIdFactory: () => 'ads',
          exchange: (_) {
            exchanges++;
            return response.future;
          },
        ),
      );
      addTearDown(client.dispose);
      List<GeoRulesUpdateResult>? result;
      Object? failure;
      final download = client.updateAdsRules().then<void>(
        (value) => result = value,
        onError: (Object error) => failure = error,
      );
      await tester.pump();
      await tester.pump(const Duration(seconds: 194));
      expect(failure, isNull);
      expect(result, isNull);
      await tester.pump(const Duration(seconds: 1));
      await download;
      expect(
        failure,
        isA<EngineException>().having(
          (error) => error.code,
          'code',
          'ENGINE_REQUEST_TIMEOUT',
        ),
      );
      // A late native completion cannot turn a timed-out mutation into success.
      response.complete(_geoRulesUpdateResponse('ads'));
      await tester.pump();
      expect(result, isNull);
      expect(exchanges, 1);
    });

    test(
      'request deadlines cover native operations and their reporting margin',
      () {
        expect(requestTimeoutForPayload(12), const Duration(seconds: 715));
        expect(requestTimeoutForPayload(14), const Duration(seconds: 715));
        expect(requestTimeoutForPayload(27), const Duration(seconds: 1415));
        expect(requestTimeoutForPayload(17), requestTimeoutForPayload(27));
        expect(
          macRequestTimeoutForPayload(17),
          macRequestTimeoutForPayload(27),
        );
        expect(
          linuxRequestTimeoutForPayload(17),
          linuxRequestTimeoutForPayload(27),
        );
        expect(requestTimeoutForPayload(23), const Duration(seconds: 240));
        expect(requestTimeoutForPayload(26), const Duration(seconds: 180));
        expect(requestTimeoutForPayload(20), const Duration(seconds: 20));
        expect(requestTimeoutForPayload(21), const Duration(seconds: 15));
        expect(requestTimeoutForPayload(22), const Duration(seconds: 30));
        expect(requestTimeoutForPayload(34), const Duration(seconds: 90));
        expect(requestTimeoutForPayload(35), const Duration(seconds: 180));
        expect(requestTimeoutForPayload(51), const Duration(seconds: 195));
        expect(requestTimeoutForPayload(10), const Duration(seconds: 5));
        expect(requestTimeoutForPayload(41), const Duration(seconds: 5));
        expect(requestTimeoutForPayload(42), const Duration(seconds: 5));
        expect(requestTimeoutForPayload(13), const Duration(seconds: 5));
        expect(macRequestTimeoutForPayload(13), const Duration(seconds: 120));
        expect(macRequestTimeoutForPayload(10), const Duration(seconds: 5));
        expect(macRequestTimeoutForPayload(12), const Duration(seconds: 715));
        expect(macRequestTimeoutForPayload(27), const Duration(seconds: 1415));
      },
    );

    test(
      'disconnect is not blocked by an in-flight serialized request',
      () async {
        final exchangeStarted = Completer<void>();
        final releaseSnapshot = Completer<void>();
        final ids = <String>[];
        var seq = 0;
        final transport = DesktopEngineTransport.forTest(
          exchange: (Uint8List request) async {
            final id = utf8RequestIdHint(request) ?? 'unknown';
            ids.add(id);
            if (id == 'snap') {
              if (!exchangeStarted.isCompleted) {
                exchangeStarted.complete();
              }
              await releaseSnapshot.future;
            }
            return _statusResponse(id);
          },
          requestIdFactory: () {
            seq++;
            return seq == 1 ? 'snap' : 'disc';
          },
        );
        final client = DesktopEngineClient.forTest(transport: transport);

        final snapFuture = client.snapshot();
        await exchangeStarted.future;
        final discFuture = client.disconnect();
        // Disconnect should reach exchange while snapshot is still held.
        await Future<void>.delayed(const Duration(milliseconds: 20));
        expect(ids, containsAll(<String>['snap', 'disc']));
        releaseSnapshot.complete();
        await Future.wait(<Future<EngineSnapshot>>[snapFuture, discFuture]);
        client.dispose();
      },
    );

    test(
      'capabilities frames are heartbeats and invalid frames stay open',
      () async {
        final events = StreamController<Uint8List>.broadcast();
        final client = DesktopEngineClient.forTest(
          transport: DesktopEngineTransport.forTest(
            exchange: (_) async => throw StateError('unused'),
            rawEventFrames: events.stream,
            supportsSnapshotEvents: true,
          ),
        );
        final received = <EngineSnapshotEvent>[];
        final errors = <Object>[];
        final sub = client.snapshotEvents.listen(
          received.add,
          onError: errors.add,
        );

        events.add(Uint8List.fromList(<int>[0, 0, 0, 4, 0x08, 1, 0x72, 0]));
        await Future<void>.delayed(Duration.zero);
        expect(received, hasLength(1));
        expect(received.single.snapshot, isNull);

        events.add(_framed(<int>[0x1b]));
        await Future<void>.delayed(Duration.zero);
        expect(errors, isEmpty);
        expect(received, hasLength(1));

        events.add(
          Uint8List.fromList(<int>[
            0,
            0,
            0,
            18,
            0x08,
            7,
            0x52,
            14,
            0x0a,
            12,
            0x08,
            5,
            0x12,
            2,
            0x68,
            0x33,
            0x1a,
            4,
            0x69,
            0x70,
            0x76,
            0x36,
          ]),
        );
        await Future<void>.delayed(Duration.zero);
        expect(errors, isEmpty);
        expect(received, hasLength(2));
        expect(received.last.snapshot, isNotNull);
        expect(received.last.snapshot!.phase, ConnectionPhase.connected);
        expect(received.last.snapshot!.transport, 'h3');

        await sub.cancel();
        await events.close();
        client.dispose();
      },
    );

    test('only automatic connect sets the background keychain flag', () async {
      final seen = <Uint8List>[];
      final client = DesktopEngineClient.forTest(
        transport: DesktopEngineTransport.forTest(
          exchange: (request) async {
            seen.add(request);
            return _statusResponse('1');
          },
          requestIdFactory: () => '1',
        ),
      );
      addTearDown(client.dispose);
      for (final background in [true, false]) {
        await client.connect(_goldenProfile, background: background);
        final payload = ControlPayloadWriter()..string(1, _goldenProfile.id);
        if (background) payload.boolean(3, true);
        expect(
          seen.last,
          const ControlCodec().buildRequestFrame(
            requestId: '1',
            payloadField: 12,
            payload: payload.takeBytes(),
          ),
        );
      }
    });

    test('retry encodes control request payload field 14', () async {
      Uint8List? seen;
      final client = DesktopEngineClient.forTest(
        transport: DesktopEngineTransport.forTest(
          exchange: (Uint8List request) async {
            seen = request;
            return _statusResponse('1');
          },
          requestIdFactory: () => '1',
        ),
      );
      await client.retry();
      expect(seen, isNotNull);
      // ControlRequest.retry is protobuf field 14, wire type 2 (tag 0x72).
      expect(seen!.sublist(4), contains(0x72));
      expect(
        const ControlCodec().buildRequestFrame(
          requestId: '1',
          payloadField: 14,
          payload: Uint8List(0),
        ),
        seen,
      );
      client.dispose();
    });

    test(
      'continuous connect timeout preserves observed recovery-blocked or fresh errors without swallowing stale errors',
      () async {
        Uint8List capabilitiesResponse(String requestId) {
          final caps = ControlPayloadWriter()..boolean(51, true);
          return const ControlCodec().frame(
            (ControlPayloadWriter()
                  ..string(1, requestId)
                  ..message(15, caps.takeBytes()))
                .takeBytes(),
          );
        }

        Uint8List errorStatusResponse(
          String requestId,
          String code,
          String message,
        ) {
          final error = ControlPayloadWriter()
            ..string(1, code)
            ..string(2, message)
            ..boolean(3, false);
          final snapshot = ControlPayloadWriter()
            ..enumeration(1, 10) // CONNECTION_PHASE_ERROR
            ..message(8, error.takeBytes());
          return const ControlCodec().frame(
            (ControlPayloadWriter()
                  ..string(1, requestId)
                  ..message(11, snapshot.takeBytes()))
                .takeBytes(),
          );
        }

        var nextId = 1;
        var mode = 'blocked';
        final client = DesktopEngineClient.forTest(
          transport: DesktopEngineTransport.forTest(
            exchange: (Uint8List request) async {
              final id = utf8RequestIdHint(request) ?? '1';
              final body = request.sublist(4);
              final tagOffset = 2 + body[1];
              final tag = body[tagOffset];
              // field 24 = GetCapabilities (tag 0xc2 0x01)
              if (tag == 0xc2 && body[tagOffset + 1] == 0x01) {
                return capabilitiesResponse(id);
              }
              // field 12 = Connect (tag 0x62), field 14 = Retry (tag 0x72)
              if (tag == 0x62 || tag == 0x72) {
                return Completer<Uint8List>().future;
              }
              // field 10 = GetStatus
              return switch (mode) {
                'blocked' => errorStatusResponse(
                  id,
                  'WINDOWS_RECOVERY_BLOCKED',
                  'recovery blocked',
                ),
                'stale' => errorStatusResponse(id, 'DNS_UNAVAILABLE', 'old'),
                _ => errorStatusResponse(
                  id,
                  'AUTHENTICATION_FAILED',
                  'fresh failure',
                ),
              };
            },
            requestIdFactory: () => '${nextId++}',
          ),
          requestTimeout: (field) => field == 12 || field == 14
              ? const Duration(milliseconds: 25)
              : const Duration(seconds: 2),
        );
        addTearDown(client.dispose);
        await client.getCapabilities();

        final blocked = await client.connect(_goldenProfile);
        expect(blocked.phase, ConnectionPhase.error);
        expect(blocked.errorCode, 'WINDOWS_RECOVERY_BLOCKED');

        // Seed a non-recovery error via snapshot(), then verify a timed-out
        // retry that observes the exact same stale error still throws timeout.
        mode = 'stale';
        final initial = await client.snapshot();
        expect(initial.errorCode, 'DNS_UNAVAILABLE');
        await expectLater(
          client.retry(),
          throwsA(
            isA<EngineException>().having(
              (e) => e.code,
              'code',
              'ENGINE_REQUEST_TIMEOUT',
            ),
          ),
        );

        // When the observed error changes, return the newly identified error.
        mode = 'fresh';
        final fresh = await client.retry();
        expect(fresh.phase, ConnectionPhase.error);
        expect(fresh.errorCode, 'AUTHENTICATION_FAILED');
      },
    );

    test(
      'repeated identical auth failure after a Preparing event is returned instead of timeout',
      () async {
        final rawEvents = StreamController<Uint8List>.broadcast();
        addTearDown(rawEvents.close);

        Uint8List capabilitiesResponse(String requestId) {
          final caps = ControlPayloadWriter()..boolean(51, true);
          return const ControlCodec().frame(
            (ControlPayloadWriter()
                  ..string(1, requestId)
                  ..message(15, caps.takeBytes()))
                .takeBytes(),
          );
        }

        Uint8List authErrorSnapshotBytes() {
          final error = ControlPayloadWriter()
            ..string(1, 'AUTHENTICATION_FAILED')
            ..string(2, 'auth failed')
            ..boolean(3, false);
          return (ControlPayloadWriter()
                ..enumeration(1, 10) // CONNECTION_PHASE_ERROR
                ..message(8, error.takeBytes()))
              .takeBytes();
        }

        Uint8List stateChangedEventFrame(int seq, Uint8List snapshotBytes) {
          final changed = ControlPayloadWriter()..message(1, snapshotBytes);
          return const ControlCodec().frame(
            (ControlPayloadWriter()
                  ..unsigned(1, seq)
                  ..message(10, changed.takeBytes()))
                .takeBytes(),
          );
        }

        var nextId = 1;
        final client = DesktopEngineClient.forTest(
          transport: DesktopEngineTransport.forTest(
            rawEventFrames: rawEvents.stream,
            exchange: (Uint8List request) async {
              final id = utf8RequestIdHint(request) ?? '1';
              final body = request.sublist(4);
              final tagOffset = 2 + body[1];
              final tag = body[tagOffset];
              if (tag == 0xc2 && body[tagOffset + 1] == 0x01) {
                return capabilitiesResponse(id);
              }
              if (tag == 0x72) {
                // Simulate new attempt transitioning Preparing -> Error before
                // the Retry RPC itself times out.
                rawEvents.add(
                  stateChangedEventFrame(
                    1,
                    (ControlPayloadWriter()..enumeration(1, 2)).takeBytes(),
                  ),
                );
                rawEvents.add(
                  stateChangedEventFrame(2, authErrorSnapshotBytes()),
                );
                return Completer<Uint8List>().future;
              }
              return const ControlCodec().frame(
                (ControlPayloadWriter()
                      ..string(1, id)
                      ..message(11, authErrorSnapshotBytes()))
                    .takeBytes(),
              );
            },
            requestIdFactory: () => '${nextId++}',
          ),
          requestTimeout: (field) => field == 14
              ? const Duration(milliseconds: 30)
              : const Duration(seconds: 2),
        );
        addTearDown(client.dispose);
        final sub = client.snapshotEvents.listen((_) {});
        addTearDown(sub.cancel);
        await client.getCapabilities();

        final first = await client.snapshot();
        expect(first.errorCode, 'AUTHENTICATION_FAILED');

        final second = await client.retry();
        expect(second.phase, ConnectionPhase.error);
        expect(second.errorCode, 'AUTHENTICATION_FAILED');
      },
    );
  });
}

Uint8List _framed(List<int> payload) {
  final frame = Uint8List(payload.length + 4);
  ByteData.sublistView(frame).setUint32(0, payload.length);
  frame.setRange(4, frame.length, payload);
  return frame;
}

/// Minimal GetStatus-style success response for [requestId].
Uint8List _statusResponse(String requestId) {
  final idBytes = requestId.codeUnits;
  final payload = <int>[
    0x0a,
    idBytes.length,
    ...idBytes,
    0x5a,
    2,
    0x08,
    1, // snapshot phase = disconnected
  ];
  final frame = Uint8List(payload.length + 4);
  ByteData.sublistView(frame).setUint32(0, payload.length);
  frame.setRange(4, frame.length, payload);
  return frame;
}

Uint8List _updateResponse(String requestId) {
  final codec = ControlCodec();
  final payload = ControlPayloadWriter()
    ..string(1, requestId)
    ..message(14, Uint8List(0));
  return codec.frame(payload.takeBytes());
}

Uint8List _geoRulesUpdateResponse(String requestId) {
  final result = ControlPayloadWriter()
    ..enumeration(2, 2)
    ..string(4, 'geosite')
    ..string(5, 'global');
  final results = ControlPayloadWriter()..message(1, result.takeBytes());
  return const ControlCodec().frame(
    (ControlPayloadWriter()
          ..string(1, requestId)
          ..message(18, results.takeBytes()))
        .takeBytes(),
  );
}

String? utf8RequestIdHint(Uint8List frame) {
  // Framed envelope: skip 4-byte length, then field 1 string.
  if (frame.length < 6) {
    return null;
  }
  final payload = Uint8List.sublistView(frame, 4);
  if (payload.isEmpty || payload[0] != 0x0a) {
    return null;
  }
  final len = payload[1];
  if (payload.length < 2 + len) {
    return null;
  }
  return String.fromCharCodes(payload.sublist(2, 2 + len));
}
