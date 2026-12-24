import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:usque/core/proton_strings.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/screens/chain_proxy_screen.dart';
import 'package:usque/screens/profiles_hub_screen.dart' show scenarioExitNames;
import 'package:usque/services/control_codec.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/widgets/common.dart';
import 'package:usque/widgets/country_flag.dart';
import 'package:usque/widgets/proton_vpn_panel.dart';
import 'package:usque/widgets/tv_input_scope.dart';

import 'chain_proxy_test.dart' show ChainEngine, hostChain;
import 'ui_workflow_test.dart' show workflowHost;

class ProtonEngine extends ChainEngine
    implements ProtonVpnClient, ProtonHumanVerificationClient {
  final requests = <Map<String, Object?>>[];
  final inputs = <String>[];
  bool nativeCancelled = false;
  int nativeVerifications = 0;
  bool cancelPuzzle = false;
  bool loginNeedsVerification = false;
  Map<Object?, Object?> job = const {};
  List<Map<Object?, Object?>> profiles = [];
  static const success =
      '{"type":"HUMAN_VERIFICATION_SUCCESS","payload":{"type":"captcha","token":"synthetic-private-result"}}';

  @override
  Future<EngineCapabilities?> getCapabilities() async =>
      const EngineCapabilities(
        tlsFingerprints: TlsFingerprint.values,
        vpnGateTcp: true,
        automaticEndpoints: true,
        chainProfileImport: true,
        chainWireguard: true,
        chainProtonVpn: true,
        networkSettingsApplication: true,
      );

  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async {
    requests.add(Map.of(command));
    if (sensitiveInput != null) inputs.add(utf8.decode(sensitiveInput));
    switch (command['action']) {
      case 'guest':
        job = {
          'id': 'synthetic-job',
          'state': 'waiting_verification',
          'phase': 'credentialless',
          'challenge_id': 'synthetic-challenge',
        };
      case 'login':
        job = loginNeedsVerification
            ? {
                'id': 'synthetic-job',
                'state': 'waiting_verification',
                'phase': 'srp_proof',
                'challenge_id': 'synthetic-challenge',
              }
            : {'id': 'synthetic-job', 'state': 'waiting_totp', 'phase': 'totp'};
      case 'totp':
      case 'verify':
        job = {
          'id': 'synthetic-job',
          'state': 'waiting_node',
          'phase': 'directory',
          'nodes': [
            {
              'id': 'node-1',
              'name': 'Free server',
              'country': 'JP',
              'city': '',
            },
          ],
        };
      case 'select_node':
        job = {
          'id': 'synthetic-job',
          'state': 'completed',
          'phase': 'complete',
          'profile_id': 'proton-profile',
        };
      case 'cancel':
        job = {'id': 'synthetic-job', 'state': 'cancelled', 'phase': 'cleanup'};
      case 'forget':
        profiles = [];
        job = {'id': 'forget-job', 'state': 'completed', 'phase': 'complete'};
      case 'handoff':
        return ProtonVpnResult(
          metadata: const {},
          sensitiveHandoff: Uint8List.fromList(
            utf8.encode(
              '{"job_id":"synthetic-job","challenge_id":"synthetic-challenge","url":"https://verify.proton.me/?token=synthetic-private-challenge"}',
            ),
          ),
        );
    }
    return ProtonVpnResult(
      metadata: {
        'job': job.isEmpty ? null : job,
        'profiles': profiles,
        'error': null,
      },
    );
  }

  @override
  Future<Uint8List?> completeProtonHumanVerification(Uint8List handoff) async {
    nativeVerifications++;
    final value = jsonDecode(utf8.decode(handoff)) as Map<String, dynamic>;
    expect(value['job_id'], 'synthetic-job');
    expect(value['challenge_id'], 'synthetic-challenge');
    return cancelPuzzle ? null : Uint8List.fromList(utf8.encode(success));
  }

  @override
  Future<void> cancelProtonHumanVerification() async {
    nativeCancelled = true;
  }
}

class FallbackEngine extends ProtonEngine {
  FallbackEngine({this.staleReply = false});
  final bool staleReply;
  final consumed = <Object?>{};
  int windows = 0;
  @override
  Future<EngineCapabilities?> getCapabilities() async =>
      const EngineCapabilities(
        chainProtonVpn: true,
        protonAccountWarpFallback: true,
      );
  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async {
    if (command['action'] == 'handoff' &&
        !consumed.add(command['challenge_id'])) {
      throw const EngineException(
        'PROTON_HANDOFF_ALREADY_CONSUMED',
        'Consumed',
      );
    }
    if (command['action'] == 'verification_failed') {
      requests.add(Map.of(command));
      if (staleReply) {
        return ProtonVpnResult(metadata: {'job': job, 'profiles': profiles});
      }
      job = {
        'id': 'synthetic-job',
        'state': 'waiting_verification',
        'phase': 'credentialless',
        'challenge_id': 'replacement-challenge',
        'account_network': 'warp',
        'network_phase': 'active',
      };
      return ProtonVpnResult(metadata: {'job': job, 'profiles': profiles});
    }
    return super.protonVpn(command, sensitiveInput: sensitiveInput);
  }

  @override
  Future<Uint8List?> completeProtonHumanVerification(Uint8List handoff) async {
    windows++;
    return Uint8List.fromList(
      utf8.encode(
        windows == 1
            ? '{"type":"USQUE_VERIFICATION_NETWORK_FAILED","route_epoch":0}'
            : ProtonEngine.success,
      ),
    );
  }
}

class PendingLogoutEngine extends ProtonEngine {
  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async {
    if (command['action'] == 'logout') {
      requests.add(Map.of(command));
      job = {'id': 'logout-job', 'state': 'running', 'phase': 'revoke'};
      return ProtonVpnResult(metadata: {'job': job, 'profiles': <Object?>[]});
    }
    return super.protonVpn(command, sensitiveInput: sensitiveInput);
  }
}

class PendingPuzzleEngine extends ProtonEngine {
  final answer = Completer<Uint8List?>();
  int nativeCloses = 0;
  @override
  Future<Uint8List?> completeProtonHumanVerification(Uint8List handoff) =>
      answer.future;
  @override
  Future<void> cancelProtonHumanVerification() async {
    nativeCloses++;
  }
}

class ReadOnlyPuzzleEngine extends ProtonEngine {
  ReadOnlyPuzzleEngine({required this.readOnlyHandoff});
  final bool readOnlyHandoff;

  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async {
    final result = await super.protonVpn(
      command,
      sensitiveInput: sensitiveInput,
    );
    if (readOnlyHandoff && command['action'] == 'handoff') {
      return ProtonVpnResult(
        metadata: result.metadata,
        sensitiveHandoff: result.sensitiveHandoff.asUnmodifiableView(),
      );
    }
    return result;
  }

  @override
  Future<Uint8List?> completeProtonHumanVerification(Uint8List handoff) async =>
      Uint8List.fromList(
        utf8.encode(ProtonEngine.success),
      ).asUnmodifiableView();
}

class CleaningPuzzleEngine extends PendingPuzzleEngine {
  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async {
    if (command['action'] == 'cancel') {
      requests.add(Map.of(command));
      job = {'id': 'synthetic-job', 'state': 'running', 'phase': 'cleanup'};
      return ProtonVpnResult(metadata: {'job': job});
    }
    return super.protonVpn(command, sensitiveInput: sensitiveInput);
  }
}

class RejectedTotpEngine extends ProtonEngine {
  bool rejectNext = true;

  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async {
    if (command['action'] == 'totp' && rejectNext) {
      rejectNext = false;
      requests.add(Map.of(command));
      return ProtonVpnResult(
        metadata: const {
          'job': null,
          'profiles': [],
          'error': 'unexpected_interaction',
        },
      );
    }
    return super.protonVpn(command, sensitiveInput: sensitiveInput);
  }
}

class DelayedProtonEngine extends ProtonEngine {
  final reply = Completer<ProtonVpnResult>();
  String? delayedAction;

  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async {
    if (command['action'] == delayedAction) {
      delayedAction = null;
      requests.add(Map.of(command));
      return reply.future;
    }
    return super.protonVpn(command, sensitiveInput: sensitiveInput);
  }
}

class LostProtonLaunchEngine extends ProtonEngine {
  LostProtonLaunchEngine(this.action);

  final String action;
  Completer<void>? launchAcknowledgement;
  Completer<ProtonVpnResult>? recoveryReply;
  Object? launchFailure;
  Uint8List? launchInput;
  bool lostLaunch = false;
  int recoveryReads = 0;
  int failedRecoveryReads = 0;
  Map<Object?, Object?>? nextRecoveryMetadata;

  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async {
    if (command['action'] == action && !lostLaunch) {
      final result = await super.protonVpn(
        command,
        sensitiveInput: sensitiveInput,
      );
      result.clearHandoff();
      launchInput = sensitiveInput;
      lostLaunch = true;
      await launchAcknowledgement?.future;
      if (launchFailure case final Object failure) throw failure;
      throw const EngineException(
        'PROTON_RESULT_UNCONFIRMED',
        'Refresh Proton status before retrying.',
      );
    }
    if (command['action'] == 'get' && lostLaunch) {
      requests.add(Map.of(command));
      recoveryReads++;
      final pending = recoveryReply;
      if (pending != null) {
        recoveryReply = null;
        return pending.future;
      }
      if (failedRecoveryReads > 0) {
        failedRecoveryReads--;
        throw const EngineException(
          'PROTON_UNAVAILABLE',
          'Status unavailable.',
        );
      }
      final metadata = nextRecoveryMetadata;
      nextRecoveryMetadata = null;
      return ProtonVpnResult(
        metadata:
            metadata ??
            {
              'job': job.isEmpty ? null : job,
              'profiles': profiles,
              'error': null,
            },
      );
    }
    return super.protonVpn(command, sensitiveInput: sensitiveInput);
  }
}

class CatalogueEngine extends ProtonEngine {
  /// Puts every server in one city, as a paid account can have.
  bool oneCity = false;
  bool serverSwitching = false;
  @override
  Future<EngineCapabilities?> getCapabilities() async => EngineCapabilities(
    chainProtonVpn: true,
    chainWireguard: true,
    chainProfileImport: true,
    networkSettingsApplication: true,
    protonServerSwitching: serverSwitching,
    tlsFingerprints: TlsFingerprint.values,
    automaticEndpoints: true,
  );
  bool stalePage = false;
  int? duplicateAt;
  Completer<void>? holdNextServerPage;
  int get serverPages => requests.where((r) => r['action'] == 'servers').length;
  CatalogueEngine() {
    profiles = [
      {
        'id': 'proton-profile',
        'name': 'Account',
        'needs_login': false,
        'related_ids': ['proton-profile'],
        'server_count': 301,
      },
    ];
  }
  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async {
    if (command['action'] == 'servers') {
      requests.add(Map.of(command));
      final gate = holdNextServerPage;
      holdNextServerPage = null;
      if (gate != null) await gate.future;
      final offset = command['offset']! as int;
      return ProtonVpnResult(
        metadata: {
          'server_offset': offset,
          'server_total': 301,
          'server_revision': stalePage && offset > 0
              ? 'changed'
              : 'catalogue-revision',
          'servers': [
            for (var i = offset; i < 301 && i < offset + 128; i++)
              {
                'id': 'logical-${i == duplicateAt ? 0 : i}',
                'name': 'Server $i',
                'country': 'IS',
                'city': oneCity ? 'Reykjavik' : 'City $i',
                'load': 0,
              },
          ],
        },
      );
    }
    if (command['action'] == 'choose_server') {
      requests.add(Map.of(command));
      final id = command['node_id'] as String?;
      profiles = [
        {
          ...profiles.first,
          'server_id': id,
          'node_name': id == null ? '' : 'Server ${id.split('-').last}',
        },
      ];
      job = {
        'id': 'choice',
        'state': 'completed',
        'phase': 'complete',
        'profile_id': 'proton-profile',
      };
      return ProtonVpnResult(metadata: {'job': job, 'profiles': profiles});
    }
    return super.protonVpn(command, sensitiveInput: sensitiveInput);
  }
}

Future<Map<String, String>> _scenarioNames(
  AppController app,
  String revision,
  List<int> ids,
) => scenarioExitNames(
  app,
  settings: [
    for (final id in ids)
      {
        'chain_exit': {
          'source': 'proton_vpn',
          'profile_id': 'proton-profile',
          'revision': revision,
          'proton_server_id': 'logical-$id',
        },
      },
  ],
);

class RemovalEngine extends CatalogueEngine {
  bool? selectionWasCleared;
  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async {
    if (command['action'] == 'forget') {
      selectionWasCleared = storedProfiles.every(
        (profile) => profile.chainExit?.profileId != 'proton-profile',
      );
      library = [];
    }
    return super.protonVpn(command, sensitiveInput: sensitiveInput);
  }
}

void _protonWidgetTest(
  String description,
  WidgetTesterCallback callback, {
  TargetPlatform platform = TargetPlatform.windows,
}) {
  testWidgets(
    description,
    callback,
    variant: TargetPlatformVariant.only(platform),
  );
}

/// The action of the labelled button, whichever button style shows it.
VoidCallback? _action(WidgetTester tester, String label) => tester
    .widget<ButtonStyleButton>(
      find
          .ancestor(
            of: find.text(label),
            matching: find.bySubtype<ButtonStyleButton>(),
          )
          .first,
    )
    .onPressed;

Finder _keyed(String prefix) => find
    .byWidgetPredicate(
      (widget) =>
          widget.key is ValueKey<String> &&
          (widget.key! as ValueKey<String>).value.startsWith(prefix),
    )
    .first;

/// Chooses [label] from the first account's action menu.
Future<void> _accountAction(WidgetTester tester, String label) async {
  final menu = _keyed('proton-account-menu-');
  await tester.ensureVisible(menu);
  await tester.pumpAndSettle();
  await tester.tap(menu);
  await tester.pumpAndSettle();
  await tester.tap(find.text(label).last);
  await tester.pumpAndSettle();
}

Future<void> _tapKey(WidgetTester tester, String key) async {
  final target = find.byKey(ValueKey(key));
  await tester.ensureVisible(target);
  await tester.pumpAndSettle();
  await tester.tap(target);
  await tester.pumpAndSettle();
}

/// Finds a server by name and chooses it from the menu of its city.
Future<void> _chooseServer(WidgetTester tester, int server) async {
  await _tapKey(tester, 'proton-server-search');
  await tester.enterText(
    find.byKey(const ValueKey('proton-server-search')),
    'Server $server',
  );
  await tester.pumpAndSettle();
  await _tapKey(tester, 'proton-city-IS-City $server');
  await _tapKey(tester, 'proton-server-logical-$server');
}

Future<void> _startProtonAuthentication(
  WidgetTester tester,
  String action,
) async {
  // With saved accounts, both ways to add one sit under Add account.
  final add = find.byKey(const ValueKey('proton-add-account'));
  if (add.evaluate().isNotEmpty) {
    await tester.tap(add);
    await tester.pumpAndSettle();
  }
  await tester.tap(
    find.text(action == 'guest' ? 'Continue as guest' : 'Sign in to Proton'),
  );
  await tester.pumpAndSettle();
  if (action == 'login') {
    await tester.enterText(find.byType(TextField).at(0), 'synthetic-user');
    await tester.enterText(find.byType(TextField).at(1), 'synthetic-password');
  }
  await _acceptProtonTerms(tester);
}

Future<void> _acceptProtonTerms(WidgetTester tester) async {
  await _tapKey(tester, 'proton-consent');
  await tester.tap(find.byKey(const ValueKey('proton-auth-submit')));
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 300));
}

void main() {
  _protonWidgetTest(
    'guest consent is explicit and resets after dismissal',
    (tester) async {
      final engine = ProtonEngine();
      final app = await hostChain(tester, engine);
      final tv = TvInputController(isTv: true);
      final links = <Uri>[];
      addTearDown(tv.dispose);
      await tester.pumpWidget(
        TvInputScope(
          controller: tv,
          child: workflowHost(
            app,
            home: Scaffold(
              body: SingleChildScrollView(
                child: ProtonVpnPanel(
                  controller: app,
                  onChanged: () {},
                  externalLinkLauncher: (uri) async {
                    links.add(uri);
                    return false;
                  },
                ),
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Continue as guest'));
      await tester.pumpAndSettle();
      expect(
        find.text(app.strings.proton('guest_explanation')),
        findsOneWidget,
      );
      expect(find.byType(TextField), findsNothing);
      expect(_action(tester, 'Agree and continue'), isNull);
      for (final key in ['terms', 'privacy_policy', 'vpn_privacy']) {
        expect(
          find.widgetWithText(ActionRow, app.strings.proton(key)),
          findsOneWidget,
        );
        await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
        await tester.pumpAndSettle();
        expect(
          Focus.of(tester.element(find.text(app.strings.proton(key)))).hasFocus,
          isTrue,
        );
      }
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
      await tester.pumpAndSettle();
      await tester.sendKeyEvent(LogicalKeyboardKey.select);
      await tester.pumpAndSettle();
      expect(_action(tester, 'Agree and continue'), isNotNull);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      await tester.tap(find.text('Continue as guest'));
      await tester.pumpAndSettle();
      expect(_action(tester, 'Agree and continue'), isNull);
      // The test host has no browser. Each document must remain accessible
      // by its address without changing consent or starting registration.
      for (final (key, address) in const [
        ('terms', 'https://proton.me/legal/terms'),
        ('privacy_policy', 'https://proton.me/legal/privacy'),
        ('vpn_privacy', 'https://protonvpn.com/privacy-policy'),
      ]) {
        await tester.tap(find.text(app.strings.proton(key)));
        await tester.pumpAndSettle();
        expect(links.last, Uri.parse(address));
        expect(
          tester.widget<SelectableText>(find.byType(SelectableText)).data,
          address,
        );
        expect(_action(tester, 'Agree and continue'), isNull);
      }
      await _tapKey(tester, 'proton-consent');
      await _tapKey(tester, 'proton-consent');
      expect(_action(tester, 'Agree and continue'), isNull);
      await tester.tap(find.widgetWithText(TextButton, 'Cancel'));
      await tester.pumpAndSettle();
      expect(engine.requests.where((r) => r['action'] != 'get'), isEmpty);
      expect(engine.inputs, isEmpty);
    },
    platform: TargetPlatform.android,
  );

  _protonWidgetTest(
    'signing in again requires fresh consent for the saved profile',
    (tester) async {
      final engine = ProtonEngine()
        ..profiles = [
          {'id': 'saved', 'name': 'Saved Proton', 'needs_login': true},
        ];
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _accountAction(tester, 'Sign in again');
      expect(_action(tester, 'Continue'), isNull);
      await tester.enterText(find.byType(TextField).at(0), 'synthetic-user');
      await tester.enterText(
        find.byType(TextField).at(1),
        'synthetic-password',
      );
      await _acceptProtonTerms(tester);
      await tester.pumpAndSettle();
      expect(
        engine.requests.singleWhere(
          (r) => r['action'] == 'login',
        )['profile_id'],
        'saved',
      );
      await tester.pumpWidget(const SizedBox.shrink());
    },
    platform: TargetPlatform.linux,
  );

  _protonWidgetTest(
    'polling runs only during active jobs and restarts after terminal states',
    (tester) async {
      final engine = PendingLogoutEngine();
      final app = await hostChain(tester, engine);
      final key = GlobalKey<ProtonVpnPanelState>();
      final pollTimers = <Timer>[];
      int activeTimers() => pollTimers.where((timer) => timer.isActive).length;
      int reads() =>
          engine.requests.where((request) => request['action'] == 'get').length;
      await runZoned(
        () async {
          await tester.pumpWidget(
            workflowHost(
              app,
              home: Scaffold(
                body: SingleChildScrollView(
                  child: ProtonVpnPanel(
                    key: key,
                    controller: app,
                    onChanged: () {},
                  ),
                ),
              ),
            ),
          );
          await tester.pumpAndSettle();
          expect(activeTimers(), 0);
          await tester.pump(const Duration(seconds: 12));
          expect(reads(), 1);

          for (final state in ['completed', 'cancelled', 'failed']) {
            await key.currentState!.logout('proton-profile');
            await tester.pump();
            expect(activeTimers(), 1);
            final before = reads();
            await tester.pump(const Duration(seconds: 2));
            await tester.pump();
            expect(reads(), before + 1);
            expect(activeTimers(), 1);

            engine.job = {'id': 'logout-job', 'state': state};
            await tester.pump(const Duration(seconds: 2));
            await tester.pumpAndSettle();
            expect(reads(), before + 2);
            expect(activeTimers(), 0);
            await tester.pump(const Duration(seconds: 12));
            expect(reads(), before + 2);
          }

          await key.currentState!.logout('proton-profile');
          await tester.pump();
          expect(activeTimers(), 1);
          await tester.pumpWidget(const SizedBox.shrink());
          expect(activeTimers(), 0);
        },
        zoneSpecification: ZoneSpecification(
          createPeriodicTimer: (self, parent, zone, duration, callback) {
            final timer = parent.createPeriodicTimer(zone, duration, callback);
            if (duration == const Duration(seconds: 2)) pollTimers.add(timer);
            return timer;
          },
        ),
      );
    },
  );

  _protonWidgetTest(
    'macOS rejects guest and browser verification before reaching the engine',
    (tester) async {
      final engine = ProtonEngine();
      final app = await hostChain(tester, engine);
      expect(app.protonGuestLoginSupported, isFalse);
      expect(app.protonHumanVerificationSupported, isFalse);
      await expectLater(
        app.protonVpn({'action': 'guest'}),
        throwsA(
          isA<EngineException>().having(
            (error) => error.code,
            'code',
            'PROTON_GUEST_UNAVAILABLE',
          ),
        ),
      );
      for (final action in ['handoff', 'verify', 'verification_failed']) {
        await expectLater(
          app.protonVpn({'action': action}),
          throwsA(
            isA<EngineException>().having(
              (error) => error.code,
              'code',
              'PROTON_VERIFICATION_UNAVAILABLE',
            ),
          ),
        );
      }
      expect(
        () => app.completeProtonHumanVerification(Uint8List(0)),
        throwsA(
          isA<EngineException>().having(
            (error) => error.code,
            'code',
            'PROTON_VERIFICATION_UNAVAILABLE',
          ),
        ),
      );
      await app.cancelProtonHumanVerification();
      expect(engine.requests, isEmpty);
      expect(engine.nativeVerifications, 0);
      expect(engine.nativeCancelled, isFalse);
      await tester.pumpWidget(const SizedBox.shrink());
    },
    platform: TargetPlatform.macOS,
  );

  _protonWidgetTest(
    'macOS hides guest setup and retains account sign-in and authenticator codes',
    (tester) async {
      final engine = ProtonEngine();
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Continue as guest'), findsNothing);
      expect(find.text('Sign in to add a Proton account.'), findsOneWidget);
      expect(find.text(app.strings.proton('empty')), findsNothing);
      await _startProtonAuthentication(tester, 'login');
      await tester.pumpAndSettle();
      expect(
        find.text('Enter your authenticator code to continue.'),
        findsOneWidget,
      );
      await tester.enterText(find.byType(TextField), '123456');
      await tester.tap(find.widgetWithText(TextButton, 'Continue'));
      await tester.pumpAndSettle();
      expect(find.text('Choose a server to finish setup.'), findsOneWidget);
      await tester.tap(find.text('Free server'));
      await tester.pumpAndSettle();
      expect(find.text(app.strings.proton('completed')), findsOneWidget);
      expect(engine.requests.map((request) => request['action']), [
        'get',
        'login',
        'totp',
        'select_node',
      ]);
      expect(engine.inputs, [
        '{"username":"synthetic-user","password":"synthetic-password"}',
        '123456',
      ]);
      expect(engine.nativeVerifications, 0);
      await tester.pumpWidget(const SizedBox.shrink());
      expect(engine.nativeCancelled, isFalse);
    },
    platform: TargetPlatform.macOS,
  );

  _protonWidgetTest(
    'macOS saved accounts offer account sign-in without a guest menu item',
    (tester) async {
      final engine = CatalogueEngine();
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Account'), findsOneWidget);
      await tester.tap(find.byKey(const ValueKey('proton-add-account')));
      await tester.pumpAndSettle();
      expect(find.text('Continue as guest'), findsNothing);
      expect(find.text('Sign in to Proton'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    },
    platform: TargetPlatform.macOS,
  );

  _protonWidgetTest(
    'macOS cancels account verification once without requesting or opening a browser',
    (tester) async {
      final engine = ProtonEngine()..loginNeedsVerification = true;
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _startProtonAuthentication(tester, 'login');
      await tester.pumpAndSettle();
      expect(
        find.text(app.strings.proton('verification_unavailable_macos')),
        findsOneWidget,
      );
      expect(find.text('Complete verification'), findsNothing);
      expect(find.text(app.strings.proton('verification_hint')), findsNothing);
      expect(engine.job['state'], 'cancelled');
      expect(_action(tester, 'Sign in to Proton'), isNotNull);
      await tester.pump(const Duration(seconds: 6));
      await tester.pumpAndSettle();
      expect(engine.requests.map((request) => request['action']), [
        'get',
        'login',
        'cancel',
      ]);
      expect(engine.nativeVerifications, 0);
      expect(engine.nativeCancelled, isFalse);
      await tester.pumpWidget(const SizedBox.shrink());
    },
    platform: TargetPlatform.macOS,
  );

  _protonWidgetTest(
    'macOS explains engine verification unavailability without suggesting a retry',
    (tester) async {
      final engine = ProtonEngine()
        ..job = {
          'id': 'synthetic-job',
          'state': 'failed',
          'failure': 'verification_unavailable',
        };
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(
        find.text(app.strings.proton('verification_unavailable_macos')),
        findsOneWidget,
      );
      expect(
        find.text(app.strings.proton('verification_failed')),
        findsNothing,
      );
      expect(find.text('Complete verification'), findsNothing);
      expect(engine.requests.map((request) => request['action']), ['get']);
      await tester.pumpWidget(const SizedBox.shrink());
    },
    platform: TargetPlatform.macOS,
  );

  for (final platform in [
    TargetPlatform.windows,
    TargetPlatform.android,
    TargetPlatform.linux,
    TargetPlatform.macOS,
  ]) {
    _protonWidgetTest(
      'connected server choice is staged and applied, $platform',
      (tester) async {
        const summary = ChainProfileSummary(
          id: 'proton-profile',
          revision: 'r1',
          editRevision: 'r1',
          name: 'Account',
          protocol: 'wireguard',
          source: ChainSource.protonVpn,
          host: '192.0.2.1',
          port: 443,
        );
        final engine = CatalogueEngine()
          ..serverSwitching = true
          ..library = [summary];
        final app = await hostChain(
          tester,
          engine,
          source: ChainSource.protonVpn,
        );
        await app.saveNetwork(
          app.activeProfile.copyWith(
            chainExit: const ChainExitSettings(
              enabled: true,
              source: ChainSource.protonVpn,
              profileId: 'proton-profile',
              revision: 'r1',
            ),
          ),
          changedFields: ['chain_exit'],
        );
        engine.current = const EngineSnapshot(
          phase: ConnectionPhase.connected,
          chainExit: ChainExitStatus(
            stage: 'connected',
            currentProfile: summary,
          ),
        );
        await app.refreshSnapshot();
        await tester.pumpWidget(const SizedBox.shrink());
        await tester.pumpWidget(
          workflowHost(app, home: ChainProxyScreen(controller: app)),
        );
        await tester.pumpAndSettle();
        final saves = engine.saves;
        // The selected account lists its servers in the page.
        expect(find.text('IS · City 0'), findsOneWidget);
        await _tapKey(tester, 'proton-city-IS-City 0');
        expect(
          find.byKey(const ValueKey('proton-server-logical-0')),
          findsOneWidget,
        );
        // Closing the menu leaves the running selection untouched.
        await tester.tapAt(const Offset(4, 4));
        await tester.pumpAndSettle();
        expect(find.byKey(const ValueKey('proton-server-menu')), findsNothing);
        expect(engine.saves, saves);
        await _chooseServer(tester, 300);
        expect(engine.saves, saves);
        final chosen = find.descendant(
          of: find.byKey(const ValueKey('proton-city-IS-City 300')),
          matching: find.text('Server 300'),
        );
        expect(chosen, findsOneWidget);
        expect(
          engine.requests.where((r) => r['action'] == 'choose_server'),
          isEmpty,
        );
        engine.failSave = true;
        await tester.tap(
          find.widgetWithText(FilledButton, 'Apply and reconnect'),
        );
        await tester.pumpAndSettle();
        expect(app.activeProfile.chainExit!.protonServerId, isNull);
        expect(chosen, findsOneWidget);
        engine.failSave = false;
        await tester.tap(
          find.widgetWithText(FilledButton, 'Apply and reconnect'),
        );
        await tester.pumpAndSettle();
        expect(app.activeProfile.chainExit!.protonServerId, 'logical-300');
        expect(engine.fields, ['vpn_gate', 'chain_exit']);
        await tester.enterText(
          find.byKey(const ValueKey('proton-server-search')),
          '',
        );
        await tester.pumpAndSettle();
        await _tapKey(tester, 'proton-server-automatic');
        await tester.tap(
          find.widgetWithText(FilledButton, 'Apply and reconnect'),
        );
        await tester.pumpAndSettle();
        expect(app.activeProfile.chainExit!.protonServerId, '');
        expect(engine.inputs, isEmpty);
        await tester.pumpWidget(const SizedBox.shrink());
      },
      platform: platform,
    );
  }

  test(
    'server choice wire presence and capability survive desktop and Android mappings',
    () {
      const codec = ControlCodec();
      for (final server in [null, '', 'logical-2']) {
        final chain = ChainExitSettings(
          enabled: true,
          source: ChainSource.protonVpn,
          profileId: 'account',
          revision: 'revision',
          protonServerId: server,
        );
        expect(ChainExitSettings.fromMap(chain.toMap()), chain);
        expect(chain.copyWith(profileId: 'other').protonServerId, isNull);
        expect(chain.copyWith(clearSelection: true).protonServerId, isNull);
        final profile = UsqueProfile.defaultProfile().copyWith(
          chainExit: chain,
        );
        final catalog = ControlPayloadWriter()
          ..message(1, codec.encodeProfile(profile))
          ..string(2, profile.id);
        final envelope = ControlPayloadWriter()
          ..string(1, 'wire')
          ..message(12, catalog.takeBytes());
        expect(
          debugDecodeProfileCatalogFrame(
            codec.frame(envelope.takeBytes()),
            'wire',
          ).profiles.single.chainExit,
          chain,
        );
      }
      for (final enabled in [false, true]) {
        final caps = ControlPayloadWriter()..boolean(53, enabled);
        final envelope = ControlPayloadWriter()
          ..string(1, 'caps')
          ..message(15, caps.takeBytes());
        expect(
          codec
              .decodeResponse(codec.frame(envelope.takeBytes()), 'caps')
              .capabilities!
              .protonServerSwitching,
          enabled,
        );
        expect(
          EngineCapabilities.fromMap({
            'proton_server_switching': enabled,
          }).protonServerSwitching,
          enabled,
        );
      }
    },
  );
  _protonWidgetTest(
    'fallback waits for a fresh challenge after a stale command reply',
    (tester) async {
      final engine = FallbackEngine(staleReply: true);
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _startProtonAuthentication(tester, 'guest');
      await tester.pumpAndSettle();
      await tester.tap(find.text('Complete verification'));
      await tester.pumpAndSettle();
      expect(engine.windows, 1);
      expect(engine.consumed, {'synthetic-challenge'});
      expect(engine.requests.where((r) => r['action'] == 'cancel'), isEmpty);
      engine.job = {
        'id': 'synthetic-job',
        'state': 'running',
        'phase': 'credentialless',
      };
      await tester.pump(const Duration(seconds: 2));
      await tester.pump();
      engine.job = {
        'id': 'synthetic-job',
        'state': 'waiting_verification',
        'phase': 'credentialless',
        'challenge_id': 'replacement-challenge',
        'account_network': 'warp',
        'network_phase': 'active',
      };
      await tester.pump(const Duration(seconds: 2));
      await tester.pumpAndSettle();
      expect(engine.windows, 2);
      expect(engine.consumed, {'synthetic-challenge', 'replacement-challenge'});
      expect(engine.requests.where((r) => r['action'] == 'cancel'), isEmpty);
      expect(
        engine.requests.singleWhere(
          (r) => r['action'] == 'verify',
        )['challenge_id'],
        'replacement-challenge',
      );
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  test(
    'desktop protobuf capability 52 opts in while legacy responses stay disabled',
    () {
      const codec = ControlCodec();
      for (final enabled in [false, true]) {
        final caps = ControlPayloadWriter()..boolean(50, true);
        if (enabled) caps.boolean(52, true);
        final frame = ControlPayloadWriter()
          ..string(1, 'caps')
          ..message(15, caps.takeBytes());
        final decoded = codec
            .decodeResponse(codec.frame(frame.takeBytes()), 'caps')
            .capabilities!;
        expect(decoded.chainProtonVpn, isTrue);
        expect(decoded.protonAccountWarpFallback, enabled);
      }
    },
  );
  _protonWidgetTest(
    'capability opts in and desktop automatically opens the replacement challenge',
    (tester) async {
      final engine = FallbackEngine();
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _startProtonAuthentication(tester, 'guest');
      await tester.pumpAndSettle();
      expect(
        engine.requests.singleWhere(
          (r) => r['action'] == 'guest',
        )['network_policy_version'],
        1,
      );
      await tester.tap(find.text('Complete verification'));
      await tester.pumpAndSettle();
      expect(engine.windows, 2);
      expect(
        engine.requests.singleWhere(
          (r) => r['action'] == 'verification_failed',
        )['challenge_id'],
        'synthetic-challenge',
      );
      expect(
        engine.requests.singleWhere(
          (r) => r['action'] == 'verify',
        )['challenge_id'],
        'replacement-challenge',
      );
      expect(engine.requests.where((r) => r['action'] == 'cancel'), isEmpty);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  for (final (action, invalidResponse) in [
    ('guest', false),
    ('login', false),
    ('guest', true),
  ]) {
    _protonWidgetTest(
      '$action with a ${invalidResponse ? 'malformed' : 'lost'} launch reply recovers the existing job without replay',
      (tester) async {
        final engine = LostProtonLaunchEngine(action)
          ..launchFailure = invalidResponse
              ? const FormatException('Invalid Proton response')
              : null
          ..job = {
            'id': 'older-job',
            'state': 'completed',
            'phase': 'complete',
          };
        final app = await hostChain(tester, engine);
        await tester.pumpWidget(
          workflowHost(
            app,
            home: Scaffold(
              body: SingleChildScrollView(
                child: ProtonVpnPanel(controller: app, onChanged: () {}),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        await _startProtonAuthentication(tester, action);
        await tester.pumpAndSettle();
        expect(
          engine.requests.where((r) => r['action'] == action),
          hasLength(1),
        );
        expect(engine.recoveryReads, 1);
        expect(engine.requests.last, {'action': 'get'});
        expect(
          find.text(
            action == 'guest'
                ? 'Verification required'
                : 'Enter your authenticator code to continue.',
          ),
          findsOneWidget,
        );
        if (action == 'login') {
          expect(engine.inputs, hasLength(1));
          expect(engine.launchInput!.every((byte) => byte == 0), isTrue);
        }
        await tester.pump(const Duration(seconds: 2));
        await tester.pumpAndSettle();
        expect(engine.requests.last, {
          'action': 'get',
          'job_id': 'synthetic-job',
        });
        await tester.tap(find.widgetWithText(TextButton, 'Cancel'));
        await tester.pumpAndSettle();
        expect(engine.requests.last, {
          'action': 'cancel',
          'job_id': 'synthetic-job',
        });
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );
  }

  for (final code in ['PROTON_INPUT_TOO_LARGE', 'PROTON_INVALID_REQUEST']) {
    _protonWidgetTest(
      'a definitive $code launch rejection does not query or replay setup',
      (tester) async {
        final engine = DelayedProtonEngine()..delayedAction = 'guest';
        final app = await hostChain(tester, engine);
        await tester.pumpWidget(
          workflowHost(
            app,
            home: Scaffold(
              body: SingleChildScrollView(
                child: ProtonVpnPanel(controller: app, onChanged: () {}),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        await _startProtonAuthentication(tester, 'guest');
        await tester.pump();
        engine.reply.completeError(EngineException(code, 'Invalid input.'));
        await tester.pumpAndSettle();
        expect(
          engine.requests.where((r) => r['action'] == 'get'),
          hasLength(1),
        );
        expect(
          engine.requests.where((r) => r['action'] == 'guest'),
          hasLength(1),
        );
        expect(find.text('Refresh status'), findsNothing);
        expect(find.text(app.strings.proton('failed')), findsOneWidget);
        expect(_action(tester, 'Continue as guest'), isNotNull);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );
  }

  _protonWidgetTest(
    'deferred lost launch and recovery keep duplicate authentication disabled',
    (tester) async {
      final acknowledgement = Completer<void>();
      final recovery = Completer<ProtonVpnResult>();
      final engine = LostProtonLaunchEngine('guest')
        ..launchAcknowledgement = acknowledgement
        ..recoveryReply = recovery;
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _startProtonAuthentication(tester, 'guest');
      await tester.pump();
      for (final label in ['Continue as guest', 'Sign in to Proton']) {
        expect(_action(tester, label), isNull);
      }
      acknowledgement.complete();
      await tester.pump();
      expect(engine.recoveryReads, 1);
      expect(
        find.text(app.strings.proton('result_unconfirmed')),
        findsOneWidget,
      );
      await tester.tap(find.text('Continue as guest'));
      await tester.pump(const Duration(seconds: 4));
      expect(
        engine.requests.where((r) => r['action'] == 'guest'),
        hasLength(1),
      );
      expect(engine.recoveryReads, 1);
      recovery.complete(
        ProtonVpnResult(metadata: {'job': engine.job, 'profiles': []}),
      );
      await tester.pumpAndSettle();
      expect(find.text('Verification required'), findsOneWidget);
      expect(find.text(app.strings.proton('result_unconfirmed')), findsNothing);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  _protonWidgetTest(
    'failed recovery reads retain the catalogue and offer read-only status retry',
    (tester) async {
      final engine = LostProtonLaunchEngine('guest')
        ..failedRecoveryReads = 1
        ..profiles = [
          {
            'id': 'existing-profile',
            'name': 'Existing account',
            'server_count': 1,
          },
        ];
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _startProtonAuthentication(tester, 'guest');
      await tester.pumpAndSettle();
      expect(find.text('Existing account'), findsOneWidget);
      expect(
        find.text(app.strings.proton('result_unconfirmed')),
        findsOneWidget,
      );
      // With an account saved, adding another sits behind one button.
      expect(_action(tester, 'Add account'), isNull);
      expect(
        tester
            .widget<PopupMenuButton<String>>(_keyed('proton-account-menu-'))
            .enabled,
        isFalse,
      );
      await tester.pump(const Duration(seconds: 10));
      expect(engine.recoveryReads, 1);
      engine.nextRecoveryMetadata = {
        'job': null,
        'profiles': [],
        'error': 'secure_storage_failed',
      };
      await tester.tap(find.text('Refresh status'));
      await tester.pumpAndSettle();
      expect(find.text('Existing account'), findsOneWidget);
      expect(
        find.text(app.strings.proton('result_unconfirmed')),
        findsOneWidget,
      );
      await tester.tap(find.text('Refresh status'));
      await tester.pumpAndSettle();
      expect(engine.recoveryReads, 3);
      expect(
        engine.requests.where((r) => r['action'] == 'guest'),
        hasLength(1),
      );
      expect(find.text('Verification required'), findsOneWidget);
      expect(find.text('Refresh status'), findsNothing);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  _protonWidgetTest(
    'a recovered job remains cancellable when its catalogue read failed',
    (tester) async {
      final engine = LostProtonLaunchEngine('guest')
        ..nextRecoveryMetadata = {
          'job': {
            'id': 'synthetic-job',
            'state': 'waiting_verification',
            'challenge_id': 'synthetic-challenge',
          },
          'profiles': [],
          'error': 'secure_storage_failed',
        };
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _startProtonAuthentication(tester, 'guest');
      await tester.pumpAndSettle();
      expect(find.text('Verification required'), findsOneWidget);
      expect(find.text(app.strings.proton('failed')), findsOneWidget);
      expect(find.text(app.strings.proton('result_unconfirmed')), findsNothing);
      await tester.tap(find.widgetWithText(TextButton, 'Cancel'));
      await tester.pumpAndSettle();
      expect(engine.requests.last, {
        'action': 'cancel',
        'job_id': 'synthetic-job',
      });
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  _protonWidgetTest(
    'Android automatically resumes a recovered guest challenge exactly once',
    (tester) async {
      final engine = LostProtonLaunchEngine('guest');
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _startProtonAuthentication(tester, 'guest');
      await tester.pumpAndSettle();
      expect(find.text('Choose a server to finish setup.'), findsOneWidget);
      for (final action in ['guest', 'handoff', 'verify']) {
        expect(
          engine.requests.where((r) => r['action'] == action),
          hasLength(1),
        );
      }
      expect(engine.inputs, [ProtonEngine.success]);
      await tester.pumpWidget(const SizedBox.shrink());
    },
    platform: TargetPlatform.android,
  );

  for (final state in [
    'missing',
    'completed',
    'missing-job',
    'unknown-state',
    'missing-id',
  ]) {
    _protonWidgetTest(
      'lost launch recovery handles $state status without replaying setup',
      (tester) async {
        final engine = LostProtonLaunchEngine('guest')
          ..nextRecoveryMetadata = {
            if (state != 'missing-job')
              'job': switch (state) {
                'missing' => null,
                'unknown-state' => {'id': 'saved-job', 'state': 'unsupported'},
                'missing-id' => {'state': 'running'},
                _ => {
                  'id': 'saved-job',
                  'state': 'completed',
                  'profile_id': 'saved-profile',
                },
              },
            'profiles': <Object?>[],
          };
        final app = await hostChain(tester, engine);
        var changed = 0;
        await tester.pumpWidget(
          workflowHost(
            app,
            home: Scaffold(
              body: SingleChildScrollView(
                child: ProtonVpnPanel(
                  controller: app,
                  onChanged: () => changed++,
                ),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        await _startProtonAuthentication(tester, 'guest');
        await tester.pumpAndSettle();
        final blocked = !const {'missing', 'completed'}.contains(state);
        expect(_action(tester, 'Continue as guest') == null, blocked);
        expect(
          find.text('Refresh status'),
          blocked ? findsOneWidget : findsNothing,
        );
        expect(changed, state == 'completed' ? 1 : 0);
        expect(
          engine.requests.where((r) => r['action'] == 'guest'),
          hasLength(1),
        );
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );
  }

  _protonWidgetTest(
    'an old recovery reply cannot cancel a newer panel job after disposal',
    (tester) async {
      final recovery = Completer<ProtonVpnResult>();
      final engine = LostProtonLaunchEngine('guest')..recoveryReply = recovery;
      final app = await hostChain(tester, engine);
      Widget panel() => workflowHost(
        app,
        home: Scaffold(
          body: SingleChildScrollView(
            child: ProtonVpnPanel(controller: app, onChanged: () {}),
          ),
        ),
      );
      await tester.pumpWidget(panel());
      await tester.pumpAndSettle();
      await _startProtonAuthentication(tester, 'guest');
      await tester.pump();
      expect(engine.recoveryReads, 1);
      await tester.pumpWidget(const SizedBox.shrink());
      engine.job = const {};
      await tester.pumpWidget(panel());
      await tester.pumpAndSettle();
      await _startProtonAuthentication(tester, 'guest');
      await tester.pumpAndSettle();
      recovery.complete(
        ProtonVpnResult(metadata: {'job': engine.job, 'profiles': []}),
      );
      await tester.pumpAndSettle();
      expect(engine.requests.where((r) => r['action'] == 'cancel'), isEmpty);
      expect(find.text('Verification required'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
      await tester.pumpAndSettle();
      expect(
        engine.requests.where((r) => r['action'] == 'cancel'),
        hasLength(1),
      );
    },
  );

  _protonWidgetTest(
    'a lost launch reply after disposal does not read or cancel an unknown job',
    (tester) async {
      final acknowledgement = Completer<void>();
      final engine = LostProtonLaunchEngine('guest')
        ..launchAcknowledgement = acknowledgement;
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _startProtonAuthentication(tester, 'guest');
      await tester.pump();
      await tester.pumpWidget(const SizedBox.shrink());
      acknowledgement.complete();
      await tester.pumpAndSettle();
      expect(engine.recoveryReads, 0);
      expect(engine.requests.where((r) => r['action'] == 'cancel'), isEmpty);
      expect(tester.takeException(), isNull);
    },
  );

  for (final locale in LocalePreference.values.where(
    (value) => value != LocalePreference.system,
  )) {
    _protonWidgetTest(
      'Android account and server picker support 200 percent text: $locale',
      (tester) async {
        final engine = CatalogueEngine();
        final app = await hostChain(tester, engine, width: 390);
        app.localePreference = locale;
        await tester.pumpWidget(
          workflowHost(
            app,
            dark: locale.index.isEven,
            scale: 2,
            home: Scaffold(
              body: SingleChildScrollView(
                child: ProtonVpnPanel(
                  controller: app,
                  onChanged: () {},
                  selectedProfileId: 'proton-profile',
                ),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        final automatic = find.text(app.strings.proton('automatic_server'));
        expect(automatic, findsOneWidget);
        expect(find.text(app.strings.proton('automatic_hint')), findsOneWidget);
        for (final action in ['guest', 'login']) {
          await _tapKey(tester, 'proton-add-account');
          await tester.tap(find.text(app.strings.proton(action)));
          await tester.pumpAndSettle();
          expect(find.text(app.strings.proton('consent')), findsOneWidget);
          final submit = find.byKey(const ValueKey('proton-auth-submit'));
          expect(tester.widget<FilledButton>(submit).onPressed, isNull);
          await _tapKey(tester, 'proton-consent');
          expect(tester.widget<FilledButton>(submit).onPressed, isNotNull);
          await tester.binding.handlePopRoute();
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
        }
        expect(
          Directionality.of(tester.element(automatic)),
          [LocalePreference.arabic, LocalePreference.persian].contains(locale)
              ? TextDirection.rtl
              : TextDirection.ltr,
        );
        await tester.enterText(
          find.byKey(const ValueKey('proton-server-search')),
          'Server 300',
        );
        await tester.pumpAndSettle();
        final city = find.byKey(const ValueKey('proton-city-IS-City 300'));
        await _tapKey(tester, 'proton-city-IS-City 300');
        final server = find.byKey(const ValueKey('proton-server-logical-300'));
        // The menu opens under its row and shows a flag and a name only.
        final menu = tester.getRect(
          find.byKey(const ValueKey('proton-server-menu')),
        );
        final row = tester.getRect(city);
        expect(
          menu.top >= row.bottom - 1 || menu.bottom <= row.top + 1,
          isTrue,
        );
        expect(menu.left, greaterThanOrEqualTo(0));
        expect(menu.right, lessThanOrEqualTo(390));
        expect(
          tester
              .widgetList<Text>(
                find.descendant(of: server, matching: find.byType(Text)),
              )
              .map((text) => text.data),
          ['Server 300'],
        );
        final flag = find.descendant(
          of: server,
          matching: find.byType(CountryFlag),
        );
        expect(tester.widget<CountryFlag>(flag).countryCode, 'IS');
        expect(tester.getSize(flag), const Size(24, 18));
        await tester.tap(server);
        await tester.pumpAndSettle();
        expect(engine.requests.last['node_id'], 'logical-300');
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      },
      platform: TargetPlatform.android,
    );
  }

  for (final reduced in [false, true]) {
    _protonWidgetTest(
      'the last city scrolls up and opens its menu below, reduced=$reduced',
      (tester) async {
        final engine = CatalogueEngine();
        final app = await hostChain(tester, engine, width: 390);
        tester.platformDispatcher.accessibilityFeaturesTestValue =
            FakeAccessibilityFeatures(disableAnimations: reduced);
        addTearDown(
          tester.platformDispatcher.clearAccessibilityFeaturesTestValue,
        );
        await tester.pumpWidget(
          workflowHost(
            app,
            home: Scaffold(
              body: ListView(
                children: [
                  ProtonVpnPanel(
                    controller: app,
                    onChanged: () {},
                    selectedProfileId: 'proton-profile',
                  ),
                ],
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        // A keyboard covers the lower part of the window after a search.
        final ratio = tester.view.devicePixelRatio;
        tester.view.viewInsets = FakeViewPadding(bottom: 300 * ratio);
        addTearDown(tester.view.resetViewInsets);
        await tester.pumpAndSettle();
        final city = find.byKey(const ValueKey('proton-city-IS-City 99'));
        await Scrollable.ensureVisible(tester.element(city), alignment: 1);
        await tester.pumpAndSettle();
        final before = tester.getRect(city);
        await tester.tap(city);
        await tester.pumpAndSettle();
        final menu = find.byKey(const ValueKey('proton-server-menu'));
        expect(tester.getRect(city).top, lessThan(before.top));
        expect(tester.getRect(menu).top, tester.getRect(city).bottom);
        // The menu follows its row when the keyboard closes or the window
        // changes.
        tester.view.resetViewInsets();
        await tester.pumpAndSettle();
        expect(tester.getRect(menu).top, tester.getRect(city).bottom);
        tester.view.physicalSize = Size(
          tester.view.physicalSize.width,
          tester.view.physicalSize.height + 90 * ratio,
        );
        await tester.pumpAndSettle();
        expect(tester.getRect(menu).top, tester.getRect(city).bottom);
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );
  }

  _protonWidgetTest(
    'a refreshed list replaces the old one, which stays visible until then',
    (tester) async {
      final engine = CatalogueEngine()..oneCity = true;
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(
                controller: app,
                onChanged: () {},
                selectedProfileId: 'proton-profile',
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      final city = find.text('IS · Reykjavik');
      expect(city, findsOneWidget);
      int reads() =>
          engine.requests.where((r) => r['action'] == 'servers').length;
      final before = reads();
      final page = Completer<void>();
      engine
        ..oneCity = false
        ..job = {
          'id': 'refresh',
          'state': 'completed',
          'phase': 'complete',
          'profile_id': 'proton-profile',
        }
        ..holdNextServerPage = page;
      await _tapKey(tester, 'proton-servers-refresh');
      expect(reads(), before + 1);
      expect(city, findsOneWidget);
      page.complete();
      await tester.pumpAndSettle();
      expect(city, findsNothing);
      expect(find.text('IS · City 0'), findsOneWidget);
      // Reading it again is not needed for a mere choice.
      final after = reads();
      await _chooseServer(tester, 300);
      expect(engine.requests.last['action'], 'choose_server');
      expect(reads(), after);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  for (final platform in [TargetPlatform.windows, TargetPlatform.android]) {
    _protonWidgetTest(
      'a city with hundreds of servers scrolls in its menu on $platform',
      (tester) async {
        final engine = CatalogueEngine()..oneCity = true;
        final app = await hostChain(tester, engine, width: 390);
        await tester.pumpWidget(
          workflowHost(
            app,
            home: Scaffold(
              body: SingleChildScrollView(
                child: ProtonVpnPanel(
                  controller: app,
                  onChanged: () {},
                  selectedProfileId: 'proton-profile',
                ),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        // One place needs no search field.
        expect(
          find.byKey(const ValueKey('proton-server-search')),
          findsNothing,
        );
        await _tapKey(tester, 'proton-city-IS-Reykjavik');
        final list = find.descendant(
          of: find.byKey(const ValueKey('proton-server-menu')),
          matching: find.byType(ListView),
        );
        final controller = tester.widget<ListView>(list).controller!;
        final scrollbar = find.ancestor(
          of: list,
          matching: find.byWidgetPredicate(
            (widget) => widget is Scrollbar && widget.controller == controller,
          ),
        );
        expect(scrollbar, findsOneWidget);
        // Only the visible part of the list exists.
        final built = find.descendant(
          of: list,
          matching: find.byType(CountryFlag),
        );
        expect(built.evaluate().length, inExclusiveRange(4, 40));
        // Numbers are in order, not in the order of their digits.
        double top(int server) => tester
            .getTopLeft(find.byKey(ValueKey('proton-server-logical-$server')))
            .dy;
        expect(top(1), lessThan(top(2)));
        expect(top(2), lessThan(top(3)));
        final flag = built.first;
        expect(tester.widget<CountryFlag>(flag).countryCode, 'IS');
        expect(
          tester
              .widget<Image>(
                find.descendant(of: flag, matching: find.byType(Image)),
              )
              .image,
          isA<AssetImage>().having(
            (asset) => asset.assetName,
            'assetName',
            'assets/flags/w80/is.png',
          ),
        );
        // The thumb remains painted after the usual idle fade-out interval.
        await tester.pump(const Duration(seconds: 3));
        final painter = tester
            .widgetList<CustomPaint>(
              find.descendant(
                of: scrollbar,
                matching: find.byType(CustomPaint),
              ),
            )
            .map((paint) => paint.foregroundPainter)
            .whereType<ScrollbarPainter>()
            .single;
        expect(painter.fadeoutOpacityAnimation.value, 1);
        final bounds = tester.getRect(scrollbar);
        await tester.dragFrom(
          Offset(bounds.right - 4, bounds.top + 12),
          const Offset(0, 120),
        );
        await tester.pumpAndSettle();
        expect(controller.offset, greaterThan(0));
        controller.jumpTo(controller.position.maxScrollExtent);
        await tester.pumpAndSettle();
        await tester.tap(
          find.byKey(const ValueKey('proton-server-logical-300')),
        );
        await tester.pumpAndSettle();
        expect(engine.requests.last['node_id'], 'logical-300');
        // It opens again where the choice is.
        await _tapKey(tester, 'proton-city-IS-Reykjavik');
        expect(
          find.byKey(const ValueKey('proton-server-logical-300')).hitTestable(),
          findsOneWidget,
        );
        await tester.sendKeyEvent(LogicalKeyboardKey.escape);
        await tester.pumpAndSettle();
        expect(find.byKey(const ValueKey('proton-server-menu')), findsNothing);
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      },
      platform: platform,
    );
  }
  for (final fail in [false, true]) {
    _protonWidgetTest(
      'account removal clears the saved selection before deleting, save fails=$fail',
      (tester) async {
        final engine = RemovalEngine()
          ..library = [
            const ChainProfileSummary(
              id: 'proton-profile',
              revision: 'r1',
              editRevision: 'e1',
              name: 'Account',
              source: ChainSource.protonVpn,
              protocol: 'wireguard',
              host: '192.0.2.1',
              port: 443,
            ),
          ];
        final app = await hostChain(
          tester,
          engine,
          source: ChainSource.protonVpn,
          chainEnabled: true,
        );
        expect(
          await app.saveNetwork(
            app.activeProfile.copyWith(
              chainExit: const ChainExitSettings(
                enabled: true,
                source: ChainSource.protonVpn,
                profileId: 'proton-profile',
                revision: 'r1',
              ),
            ),
            changedFields: ['chain_exit'],
          ),
          isTrue,
          reason: app.lastError,
        );
        await tester.pumpWidget(const SizedBox.shrink());
        await tester.pumpWidget(
          workflowHost(app, home: ChainProxyScreen(controller: app)),
        );
        await tester.pumpAndSettle();
        expect(find.text('Saved configurations'), findsNothing);
        engine.failSave = fail;
        await _accountAction(tester, 'Remove account');
        await tester.tap(find.text('Forget locally'));
        await tester.pumpAndSettle();
        if (fail) {
          expect(engine.selectionWasCleared, isNull);
          expect(
            engine.requests.where((r) => r['action'] == 'forget'),
            isEmpty,
          );
          expect(app.activeProfile.chainExit?.profileId, 'proton-profile');
        } else {
          expect(engine.selectionWasCleared, isTrue);
          expect(app.activeProfile.chainExit?.profileId, isNull);
        }
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      },
      platform: TargetPlatform.android,
    );
  }

  _protonWidgetTest('catalogue rejects duplicates even outside selected IDs', (
    tester,
  ) async {
    final engine = CatalogueEngine();
    final app = await hostChain(tester, engine, width: 390);
    for (final duplicate in [1, 128, 300]) {
      engine.duplicateAt = duplicate;
      await expectLater(
        loadCachedProtonServers(
          app,
          'proton-profile',
          selectedIds: {'logical-42'},
        ),
        throwsFormatException,
      );
    }
    await tester.pumpWidget(const SizedBox.shrink());
  });

  _protonWidgetTest(
    'scenario names retain only referenced IDs and the current revision',
    (tester) async {
      final engine = CatalogueEngine();
      final app = await hostChain(tester, engine, width: 390);
      final before = engine.serverPages;
      final first = await _scenarioNames(app, 'a', [1, 300]);
      expect(first['proton:proton-profile:logical-1'], 'Server 1');
      expect(first['proton:proton-profile:logical-300'], 'Server 300');
      expect(first.containsKey('proton:proton-profile:logical-42'), isFalse);
      final subset = await _scenarioNames(app, 'a', [1]);
      expect(subset.containsKey('proton:proton-profile:logical-300'), isFalse);
      expect(engine.serverPages - before, 3);
      await _scenarioNames(app, 'a', [42]);
      await _scenarioNames(app, 'a', [1]);
      expect(engine.serverPages - before, 6);
      await _scenarioNames(app, 'b', [1]);
      await _scenarioNames(app, 'a', [1]);
      expect(engine.serverPages - before, 12);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  _protonWidgetTest(
    'concurrent scene name misses share one follow-up and retire older revisions',
    (tester) async {
      final engine = CatalogueEngine();
      final app = await hostChain(tester, engine, width: 390);
      final before = engine.serverPages;
      final gate = Completer<void>();
      engine.holdNextServerPage = gate;
      final first = _scenarioNames(app, 'a', [1]);
      await tester.pump();
      final second = _scenarioNames(app, 'a', [200]);
      final third = _scenarioNames(app, 'a', [300]);
      await tester.pump();
      expect(engine.serverPages - before, 1);
      gate.complete();
      expect((await first)['proton:proton-profile:logical-1'], 'Server 1');
      expect((await second)['proton:proton-profile:logical-200'], 'Server 200');
      expect((await third)['proton:proton-profile:logical-300'], 'Server 300');
      expect(engine.serverPages - before, 6);
      final late = Completer<void>();
      engine.holdNextServerPage = late;
      final stale = _scenarioNames(app, 'a', [4]);
      await tester.pump();
      await _scenarioNames(app, 'b', [5]);
      late.complete();
      expect(
        (await stale).containsKey('proton:proton-profile:logical-4'),
        isFalse,
      );
      final fresh = await _scenarioNames(app, 'b', [5]);
      expect(fresh['proton:proton-profile:logical-5'], 'Server 5');
      expect(engine.serverPages - before, 10);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  _protonWidgetTest(
    'an inconsistent page never commits partial scene names or blocks retry',
    (tester) async {
      final engine = CatalogueEngine()..stalePage = true;
      final app = await hostChain(tester, engine, width: 390);
      final before = engine.serverPages;
      final failed = await _scenarioNames(app, 'a', [1]);
      expect(failed.containsKey('proton:proton-profile:logical-1'), isFalse);
      engine.stalePage = false;
      final fresh = await _scenarioNames(app, 'a', [1]);
      expect(fresh['proton:proton-profile:logical-1'], 'Server 1');
      expect(engine.serverPages - before, 5);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  _protonWidgetTest(
    'scene names evict the least recently used ID after 64 names',
    (tester) async {
      final engine = CatalogueEngine();
      final app = await hostChain(tester, engine, width: 390);
      final before = engine.serverPages;
      await _scenarioNames(app, 'a', List.generate(32, (i) => i));
      await _scenarioNames(app, 'a', List.generate(32, (i) => i + 32));
      await _scenarioNames(app, 'a', [0]);
      await _scenarioNames(app, 'a', [64]);
      await _scenarioNames(app, 'a', [0]);
      expect(engine.serverPages - before, 9);
      await _scenarioNames(app, 'a', [1]);
      expect(engine.serverPages - before, 12);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  for (final stale in [false, true]) {
    _protonWidgetTest(
      'complete searchable server catalogue rejects stale pages=$stale',
      (tester) async {
        final engine = CatalogueEngine()..stalePage = stale;
        final app = await hostChain(tester, engine, width: 390);
        await tester.pumpWidget(
          workflowHost(
            app,
            home: Scaffold(
              body: SingleChildScrollView(
                child: ProtonVpnPanel(
                  controller: app,
                  onChanged: () {},
                  selectedProfileId: 'proton-profile',
                ),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        final pages = engine.requests
            .where((r) => r['action'] == 'servers')
            .toList();
        expect(pages.map((r) => r['offset']), stale ? [0, 128] : [0, 128, 256]);
        if (stale) {
          expect(
            find.text(app.strings.proton('invalid_directory')),
            findsOneWidget,
          );
          expect(
            engine.requests.where((r) => r['action'] == 'choose_server'),
            isEmpty,
          );
        } else {
          await _chooseServer(tester, 300);
          expect(engine.requests.last, {
            'action': 'choose_server',
            'profile_id': 'proton-profile',
            'node_id': 'logical-300',
          });
          expect(
            find.text('Server preference saved for the next connection.'),
            findsOneWidget,
          );
          await tester.enterText(
            find.byKey(const ValueKey('proton-server-search')),
            '',
          );
          await tester.pumpAndSettle();
          await _tapKey(tester, 'proton-server-automatic');
          expect(engine.requests.last, {
            'action': 'choose_server',
            'profile_id': 'proton-profile',
            'node_id': null,
          });
          expect(engine.inputs, isEmpty);
        }
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );
  }
  _protonWidgetTest(
    'removal waits for selection cleanup and stops when it fails',
    (tester) async {
      final engine = CatalogueEngine();
      final app = await hostChain(tester, engine);
      var allowed = false, calls = 0;
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(
                controller: app,
                onChanged: () {},
                beforeRemove: (ids) async {
                  expect(ids, ['proton-profile']);
                  calls++;
                  return allowed;
                },
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      for (var i = 0; i < 2; i++) {
        await _accountAction(tester, 'Remove account');
        await tester.tap(find.text('Forget locally'));
        await tester.pumpAndSettle();
        expect(engine.requests.where((r) => r['action'] == 'forget').length, i);
        allowed = true;
      }
      expect(calls, 2);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  test(
    'Proton handoffs own mutable bytes from read-only platform envelopes',
    () {
      const codec = StandardMethodCodec();
      final native = Uint8List.fromList(
        utf8.encode('synthetic-private-handoff'),
      );
      final message = codec.encodeSuccessEnvelope(native).asUnmodifiableView();
      final borrowed = codec.decodeEnvelope(message) as Uint8List;
      final result = ProtonVpnResult(
        metadata: const {},
        sensitiveHandoff: borrowed,
      );
      expect(utf8.decode(result.sensitiveHandoff), 'synthetic-private-handoff');
      result.clearHandoff();
      result.clearHandoff();
      expect(result.sensitiveHandoff.every((byte) => byte == 0), isTrue);

      final transferred = Uint8List.fromList(native);
      final writable = ProtonVpnResult(
        metadata: const {},
        sensitiveHandoff: transferred,
      );
      expect(transferred.every((byte) => byte == 0), isTrue);
      expect(
        utf8.decode(writable.sensitiveHandoff),
        'synthetic-private-handoff',
      );
      writable.clearHandoff();
    },
  );

  for (final readOnlyHandoff in [true, false]) {
    _protonWidgetTest(
      'Android resumes verification with read-only platform bytes, handoff=$readOnlyHandoff',
      (tester) async {
        final engine = ReadOnlyPuzzleEngine(readOnlyHandoff: readOnlyHandoff);
        final app = await hostChain(tester, engine);
        await tester.pumpWidget(
          workflowHost(
            app,
            home: Scaffold(
              body: SingleChildScrollView(
                child: ProtonVpnPanel(controller: app, onChanged: () {}),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        await _startProtonAuthentication(tester, 'guest');
        await tester.pumpAndSettle();
        expect(engine.requests.where((r) => r['action'] == 'verify').length, 1);
        expect(engine.requests.where((r) => r['action'] == 'cancel'), isEmpty);
        expect(engine.inputs, [ProtonEngine.success]);
        expect(find.text('Free server'), findsOneWidget);
        expect(
          find.text(app.strings.proton('verification_failed')),
          findsNothing,
        );
        expect(tester.takeException(), isNull);
        await tester.pumpWidget(const SizedBox.shrink());
      },
      platform: TargetPlatform.android,
    );
  }

  for (final failure in ['BRIDGE', 'EXPIRED', 'unknown']) {
    final expired = failure == 'EXPIRED';
    _protonWidgetTest(
      'Android verification $failure survives cleanup polling without reporting user cancellation',
      (tester) async {
        final engine = CleaningPuzzleEngine();
        final app = await hostChain(tester, engine);
        await tester.pumpWidget(
          workflowHost(
            app,
            home: Scaffold(
              body: SingleChildScrollView(
                child: ProtonVpnPanel(controller: app, onChanged: () {}),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        await _startProtonAuthentication(tester, 'guest');
        await tester.pump();
        engine.answer.completeError(
          EngineException(
            failure == 'unknown'
                ? 'synthetic-private-unrecognized-code'
                : 'PROTON_VERIFICATION_$failure',
            'synthetic-private-window-error',
          ),
        );
        await tester.pump();
        await tester.pump(const Duration(milliseconds: 100));
        expect(engine.requests.where((r) => r['action'] == 'cancel').length, 1);
        expect(engine.requests.where((r) => r['action'] == 'verify'), isEmpty);
        engine.job = {
          'id': 'synthetic-job',
          'state': 'cancelled',
          'phase': 'cleanup',
          if (!expired) 'failure': 'cleanup_failed_remote_state_unknown',
        };
        await tester.pump(const Duration(seconds: 2));
        await tester.pumpAndSettle();
        expect(find.text('Setup cancelled'), findsNothing);
        if (failure == 'unknown') {
          expect(find.textContaining('Verification error:'), findsNothing);
        } else {
          expect(find.text('Verification error: $failure'), findsOneWidget);
        }
        expect(
          find.text(
            expired
                ? app.strings.proton('expired')
                : app.strings.proton('verification_failed'),
          ),
          findsOneWidget,
        );
        if (!expired) {
          expect(
            find.text(app.strings.proton('cancelled_remote_unknown')),
            findsOneWidget,
          );
        }
        expect(find.textContaining('synthetic-private'), findsNothing);
        await tester.pumpWidget(const SizedBox.shrink());
      },
      platform: TargetPlatform.android,
    );
  }

  _protonWidgetTest(
    'Android cancellation closes the automatic puzzle and rejects a late result',
    (tester) async {
      final engine = PendingPuzzleEngine();
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _startProtonAuthentication(tester, 'guest');
      await tester.pump();
      expect(engine.requests.where((r) => r['action'] == 'handoff').length, 1);
      await tester.tap(find.widgetWithText(TextButton, 'Cancel'));
      await tester.pump();
      expect(engine.nativeCloses, 1);
      expect(engine.requests.where((r) => r['action'] == 'cancel').length, 1);
      engine.answer.complete(
        Uint8List.fromList(
          utf8.encode(ProtonEngine.success),
        ).asUnmodifiableView(),
      );
      await tester.pumpAndSettle();
      expect(engine.requests.where((r) => r['action'] == 'verify'), isEmpty);
      await tester.pumpWidget(const SizedBox.shrink());
    },
    platform: TargetPlatform.android,
  );

  _protonWidgetTest(
    'Android opens each native challenge once and resumes after manual success',
    (tester) async {
      final engine = PendingPuzzleEngine();
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _startProtonAuthentication(tester, 'guest');
      await tester.pump();
      expect(engine.requests.where((r) => r['action'] == 'handoff').length, 1);
      await tester.pump(const Duration(seconds: 2));
      expect(engine.requests.where((r) => r['action'] == 'handoff').length, 1);
      engine.answer.complete(
        Uint8List.fromList(utf8.encode(ProtonEngine.success)),
      );
      await tester.pumpAndSettle();
      expect(engine.requests.where((r) => r['action'] == 'verify').length, 1);
      expect(find.text('Free server'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    },
    platform: TargetPlatform.android,
  );
  test('Proton fields append and keep handoffs separate from metadata', () {
    expect(
      () => encodeProtonVpnCommand({
        'action': 'login',
        'password': 'synthetic-secret',
      }),
      throwsFormatException,
    );
    const codec = ControlCodec();
    final caps = ControlPayloadWriter()
      ..string(1, 'caps')
      ..message(15, (ControlPayloadWriter()..boolean(50, true)).takeBytes());
    expect(
      codec
          .decodeResponse(codec.frame(caps.takeBytes()), 'caps')
          .capabilities!
          .chainProtonVpn,
      isTrue,
    );
    final body = ControlPayloadWriter()
      ..string(1, 'result')
      ..message(
        28,
        (ControlPayloadWriter()
              ..string(1, '{"profiles":[]}')
              ..bytes(
                2,
                Uint8List.fromList(utf8.encode('synthetic-private-handoff')),
              ))
            .takeBytes(),
      );
    final result = codec
        .decodeResponse(codec.frame(body.takeBytes()), 'result')
        .protonVpn!;
    expect(result.metadata, {'profiles': <Object?>[]});
    expect(result.toString(), isNot(contains('synthetic-private-handoff')));
    expect(utf8.decode(result.sensitiveHandoff), 'synthetic-private-handoff');
    result.clearHandoff();
    expect(result.sensitiveHandoff.every((byte) => byte == 0), isTrue);
  });

  _protonWidgetTest(
    'guest puzzle and server selection prepare without applying network settings',
    (tester) async {
      final engine = ProtonEngine();
      final app = await hostChain(tester, engine);
      var changed = 0;
      final before = app.activeProfile.chainExit;
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(
                controller: app,
                onChanged: () => changed++,
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _startProtonAuthentication(tester, 'guest');
      await tester.pumpAndSettle();
      expect(find.text('Verification required'), findsOneWidget);
      await tester.tap(find.text('Complete verification'));
      await tester.pumpAndSettle();
      expect(engine.inputs, [ProtonEngine.success]);
      expect(engine.requests.where((r) => r['action'] == 'verify').single, {
        'action': 'verify',
        'job_id': 'synthetic-job',
        'challenge_id': 'synthetic-challenge',
      });
      expect(find.textContaining('synthetic-private'), findsNothing);
      await tester.tap(find.text('Free server'));
      await tester.pumpAndSettle();
      expect(changed, 1);
      expect(app.activeProfile.chainExit, before);
      expect(engine.saves, 0);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  _protonWidgetTest(
    'password and TOTP use sensitive input only and clear native input controls',
    (tester) async {
      final engine = ProtonEngine();
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text('Sign in to Proton'));
      await tester.pumpAndSettle();
      final fields = find.byType(TextField);
      await tester.enterText(fields.at(0), 'synthetic-private-user');
      await tester.enterText(fields.at(1), 'synthetic-private-password');
      expect(tester.widget<TextField>(fields.at(1)).obscureText, isTrue);
      expect(_action(tester, 'Continue'), isNull);
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(engine.inputs, isEmpty);
      expect(engine.requests.where((r) => r['action'] == 'login'), isEmpty);
      await _acceptProtonTerms(tester);
      await tester.pumpAndSettle();
      expect(jsonDecode(engine.inputs.single), {
        'username': 'synthetic-private-user',
        'password': 'synthetic-private-password',
      });
      expect(
        engine.requests.any(
          (r) => r.containsKey('password') || r.containsKey('username'),
        ),
        isFalse,
      );
      expect(find.text('synthetic-private-password'), findsNothing);
      await tester.enterText(find.byType(TextField), '123456');
      await tester.tap(find.text('Continue'));
      await tester.pumpAndSettle();
      expect(engine.inputs.last, '123456');
      expect(engine.requests.last, {
        'action': 'totp',
        'job_id': 'synthetic-job',
      });
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  _protonWidgetTest(
    'closing the native puzzle cancels exactly its authentication job',
    (tester) async {
      final engine = ProtonEngine()..cancelPuzzle = true;
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _startProtonAuthentication(tester, 'guest');
      await tester.pumpAndSettle();
      await tester.tap(find.text('Complete verification'));
      await tester.pumpAndSettle();
      expect(engine.requests.last, {
        'action': 'cancel',
        'job_id': 'synthetic-job',
      });
      expect(engine.requests.any((r) => r['action'] == 'verify'), isFalse);
      await tester.pumpWidget(const SizedBox.shrink());
      expect(engine.nativeCancelled, isTrue);
    },
  );

  _protonWidgetTest(
    'short TOTP stays editable without submitting an interaction',
    (tester) async {
      final engine = ProtonEngine()
        ..job = {
          'id': 'synthetic-job',
          'state': 'waiting_totp',
          'phase': 'totp',
        };
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(TextField), '12345');
      await tester.tap(find.text('Continue'));
      await tester.pumpAndSettle();
      expect(engine.requests.where((r) => r['action'] == 'totp'), isEmpty);
      expect(find.byType(TextField), findsOneWidget);
      expect(find.text('12345'), findsOneWidget);
      expect(find.widgetWithText(TextButton, 'Cancel'), findsOneWidget);
      await tester.enterText(find.byType(TextField), '123456');
      await tester.tap(find.text('Continue'));
      await tester.pumpAndSettle();
      expect(engine.inputs.single, '123456');
      expect(find.text('Free server'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  _protonWidgetTest(
    'an interaction rejection preserves the job, profiles and polling',
    (tester) async {
      final engine = RejectedTotpEngine()
        ..job = {
          'id': 'synthetic-job',
          'state': 'waiting_totp',
          'phase': 'totp',
        }
        ..profiles = [
          {
            'id': 'saved-proton',
            'name': 'Saved Proton',
            'node_name': 'Free server',
          },
        ];
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(TextField), '123456');
      await tester.tap(find.text('Continue'));
      await tester.pumpAndSettle();
      expect(find.byType(TextField), findsOneWidget);
      expect(find.text('Saved Proton'), findsOneWidget);
      expect(find.widgetWithText(TextButton, 'Cancel'), findsOneWidget);
      expect(
        find.text('Proton setup failed. Retry when you are ready.'),
        findsOneWidget,
      );
      final before = engine.requests.where((r) => r['action'] == 'get').length;
      await tester.pump(const Duration(seconds: 2));
      await tester.pumpAndSettle();
      expect(
        engine.requests.where((r) => r['action'] == 'get').length,
        before + 1,
      );
      await tester.enterText(find.byType(TextField), '654321');
      await tester.tap(find.text('Continue'));
      await tester.pumpAndSettle();
      expect(find.byType(TextField), findsNothing);
      expect(find.text('Choose a server to finish setup.'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  _protonWidgetTest(
    'a missing native job releases stale controls after a restart',
    (tester) async {
      final engine = DelayedProtonEngine()
        ..job = {
          'id': 'synthetic-job',
          'state': 'waiting_totp',
          'phase': 'totp',
        };
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      engine.delayedAction = 'get';
      await tester.pump(const Duration(seconds: 2));
      engine.reply.complete(
        ProtonVpnResult(
          metadata: const {
            'job': null,
            'profiles': [],
            'error': 'job_not_found',
          },
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byType(TextField), findsNothing);
      expect(find.widgetWithText(TextButton, 'Cancel'), findsNothing);
      await _startProtonAuthentication(tester, 'guest');
      await tester.pumpAndSettle();
      expect(
        engine.requests.where((r) => r['action'] == 'guest'),
        hasLength(1),
      );
      expect(find.text('Verification required'), findsOneWidget);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  for (final completed in [false, true]) {
    _protonWidgetTest(
      'leaving during launch ${completed ? 'preserves a completed job' : 'cancels a late live job'}',
      (tester) async {
        final engine = DelayedProtonEngine()..delayedAction = 'guest';
        final app = await hostChain(tester, engine);
        await tester.pumpWidget(
          workflowHost(
            app,
            home: Scaffold(
              body: SingleChildScrollView(
                child: ProtonVpnPanel(controller: app, onChanged: () {}),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        await _startProtonAuthentication(tester, 'guest');
        await tester.pump();
        expect(
          engine.requests.where((r) => r['action'] == 'guest'),
          hasLength(1),
        );
        await tester.pumpWidget(const SizedBox.shrink());
        engine.job = {
          'id': 'late-job',
          'state': completed ? 'completed' : 'waiting_node',
          'phase': completed ? 'complete' : 'directory',
        };
        final handoff = Uint8List.fromList([1, 2, 3]);
        engine.reply.complete(
          ProtonVpnResult(
            metadata: {'job': engine.job, 'profiles': <Object?>[]},
            sensitiveHandoff: handoff,
          ),
        );
        await tester.pumpAndSettle();
        expect(
          engine.requests.where(
            (r) => r['action'] == 'cancel' && r['job_id'] == 'late-job',
          ),
          hasLength(completed ? 0 : 1),
        );
        expect(handoff, [0, 0, 0]);
        expect(tester.takeException(), isNull);
      },
    );
  }

  _protonWidgetTest(
    'a late poll does not cancel an already cancelled job twice',
    (tester) async {
      final engine = DelayedProtonEngine()
        ..job = {
          'id': 'synthetic-job',
          'state': 'waiting_totp',
          'phase': 'totp',
        };
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      final snapshot = Map<Object?, Object?>.of(engine.job);
      engine.delayedAction = 'get';
      await tester.pump(const Duration(seconds: 2));
      await tester.pumpWidget(const SizedBox.shrink());
      engine.reply.complete(
        ProtonVpnResult(metadata: {'job': snapshot, 'profiles': []}),
      );
      await tester.pumpAndSettle();
      expect(
        engine.requests.where(
          (r) => r['action'] == 'cancel' && r['job_id'] == 'synthetic-job',
        ),
        hasLength(1),
      );
      expect(tester.takeException(), isNull);
    },
  );

  _protonWidgetTest(
    'asynchronous logout refreshes the library only after its job completes',
    (tester) async {
      final engine = PendingLogoutEngine();
      final app = await hostChain(tester, engine);
      final key = GlobalKey<ProtonVpnPanelState>();
      var changed = 0;
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(
                key: key,
                controller: app,
                onChanged: () => changed++,
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      final before = app.chainLibraryRevision;
      await key.currentState!.logout('proton-profile');
      await tester.pump();
      expect(changed, 0);
      expect(app.chainLibraryRevision, before);
      engine.job = {
        'id': 'logout-job',
        'state': 'completed',
        'phase': 'complete',
        'profile_id': null,
      };
      await tester.pump(const Duration(seconds: 2));
      await tester.pumpAndSettle();
      expect(changed, 1);
      expect(app.chainLibraryRevision, before + 1);
      await key.currentState!.logout('proton-profile');
      engine.job = {
        'id': 'logout-job',
        'state': 'completed',
        'phase': 'complete',
        'profile_id': null,
      };
      await tester.pump(const Duration(seconds: 2));
      await tester.pumpAndSettle();
      expect(changed, 1);
      expect(app.chainLibraryRevision, before + 1);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  for (final failure in [
    'api_timeout',
    'api_transport_failed',
    'api_tls_failed',
  ]) {
    _protonWidgetTest(
      '$failure points to the current network and VPN',
      (tester) async {
        final engine = ProtonEngine()
          ..job = {
            'id': 'failed-job',
            'state': 'failed',
            'phase': 'directory',
            'failure': failure,
          };
        final app = await hostChain(tester, engine);
        await tester.pumpWidget(
          workflowHost(
            app,
            home: Scaffold(
              body: SingleChildScrollView(
                child: ProtonVpnPanel(controller: app, onChanged: () {}),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        expect(find.text(app.strings.proton('network')), findsOneWidget);
        expect(find.text('Failed step: Load servers'), findsOneWidget);
        expect(find.textContaining('Check your WARP account'), findsNothing);
        await tester.pumpWidget(const SizedBox.shrink());
      },
      platform: TargetPlatform.android,
    );
  }

  _protonWidgetTest(
    'session refusal shows the failed step without opening captcha',
    (tester) async {
      final engine = ProtonEngine()
        ..job = {
          'id': 'failed-job',
          'state': 'failed',
          'phase': 'credentialless',
          'failure': 'session_not_allowed',
          'api_code': 8004,
          'http_status': 422,
          'server_error': 'synthetic-private-error',
        };
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('API 8004 · HTTP 422'), findsOneWidget);
      expect(
        find.text('Proton does not allow this client to create a session.'),
        findsOneWidget,
      );
      expect(find.text('Failed step: Create a guest account'), findsOneWidget);
      expect(find.text('Verification required'), findsNothing);
      expect(engine.requests.any((r) => r['action'] == 'handoff'), isFalse);
      expect(find.textContaining('synthetic-private'), findsNothing);
      await tester.pumpWidget(const SizedBox.shrink());
    },
    platform: TargetPlatform.android,
  );

  _protonWidgetTest(
    'saved accounts keep setup under Add account and show the session state',
    (tester) async {
      final engine = ProtonEngine()
        ..profiles = [
          {
            'id': 'proton-profile',
            'name': 'Saved Proton',
            'node_name': 'Free server',
            'server_id': 'logical-1',
            'server_count': 3,
          },
        ];
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(
                controller: app,
                onChanged: () {},
                currentProfileId: 'proton-profile',
                savedProfileId: 'proton-profile',
                currentStatus: ('Connection failed', StatusTone.danger),
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.text('Proton accounts'), findsOneWidget);
      expect(find.text('Continue as guest'), findsNothing);
      // A failed session keeps the saved choice visible beside the failure.
      expect(find.text('Connection failed'), findsOneWidget);
      expect(find.text('Saved selection'), findsOneWidget);
      expect(find.text('Connected account'), findsNothing);
      // Servers are listed for the account chosen for the chain only.
      expect(
        find.byKey(const ValueKey('proton-server-automatic')),
        findsNothing,
      );
      await tester.tap(find.byKey(const ValueKey('proton-add-account')));
      await tester.pumpAndSettle();
      expect(find.text('Continue as guest'), findsOneWidget);
      expect(find.text('Sign in to Proton'), findsOneWidget);
      expect(engine.requests.where((r) => r['action'] != 'get'), isEmpty);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  _protonWidgetTest(
    'local forget requires confirmation and refreshes on completion',
    (tester) async {
      final engine = ProtonEngine()
        ..profiles = [
          {
            'id': 'proton-profile',
            'name': 'Saved Proton',
            'node_name': 'Free server',
            'needs_login': true,
          },
        ];
      final app = await hostChain(tester, engine);
      var changed = 0;
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(
                controller: app,
                onChanged: () => changed++,
              ),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await _accountAction(tester, 'Remove account');
      expect(
        find.textContaining('Forget locally leaves remote sessions unchanged'),
        findsOneWidget,
      );
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(engine.requests.where((r) => r['action'] == 'forget'), isEmpty);
      await _accountAction(tester, 'Remove account');
      await tester.tap(find.widgetWithText(TextButton, 'Forget locally'));
      await tester.pumpAndSettle();
      expect(engine.requests.last, {
        'action': 'forget',
        'profile_id': 'proton-profile',
      });
      expect(engine.inputs, isEmpty);
      expect(changed, 1);
      expect(find.text('Saved Proton'), findsNothing);
      expect(
        find.text('The Proton account was removed from this device.'),
        findsOneWidget,
      );
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );

  for (final closeFromEngine in [false, true]) {
    _protonWidgetTest(
      'pending native puzzle closes on ${closeFromEngine ? 'terminal poll' : 'Cancel'} and ignores a late answer',
      (tester) async {
        final engine = PendingPuzzleEngine();
        final app = await hostChain(tester, engine);
        await tester.pumpWidget(
          workflowHost(
            app,
            home: Scaffold(
              body: SingleChildScrollView(
                child: ProtonVpnPanel(controller: app, onChanged: () {}),
              ),
            ),
          ),
        );
        await tester.pumpAndSettle();
        await _startProtonAuthentication(tester, 'guest');
        await tester.pumpAndSettle();
        await tester.tap(find.text('Complete verification'));
        await tester.pump();
        expect(_action(tester, 'Continue as guest'), isNull);
        if (closeFromEngine) {
          engine.job = {
            'id': 'synthetic-job',
            'state': 'failed',
            'phase': 'cleanup',
            'failure': 'verification_expired',
          };
          await tester.pump(const Duration(seconds: 2));
        } else {
          await tester.tap(find.widgetWithText(TextButton, 'Cancel'));
        }
        await tester.pump();
        expect(engine.nativeCloses, 1);
        expect(_action(tester, 'Continue as guest'), isNotNull);
        expect(
          engine.requests.where((r) => r['action'] == 'cancel').length,
          closeFromEngine ? 0 : 1,
        );
        await _startProtonAuthentication(tester, 'guest');
        await tester.pump();
        engine.answer.complete(
          Uint8List.fromList(utf8.encode(ProtonEngine.success)),
        );
        await tester.pump();
        expect(engine.requests.where((r) => r['action'] == 'verify'), isEmpty);
        await tester.pumpWidget(const SizedBox.shrink());
      },
    );
  }

  _protonWidgetTest(
    'cancelled cleanup uncertainty stays visible without raw errors',
    (tester) async {
      final engine = ProtonEngine()
        ..job = {
          'id': 'cancelled-job',
          'state': 'cancelled',
          'phase': 'cleanup',
          'failure': 'cleanup_failed_remote_state_unknown',
          'server_error': 'synthetic-private-error',
        };
      final app = await hostChain(tester, engine);
      await tester.pumpWidget(
        workflowHost(
          app,
          home: Scaffold(
            body: SingleChildScrollView(
              child: ProtonVpnPanel(controller: app, onChanged: () {}),
            ),
          ),
        ),
      );
      await tester.pumpAndSettle();
      expect(
        find.text(
          'Cancelled on this device. Remote session revocation could not be confirmed.',
        ),
        findsOneWidget,
      );
      expect(find.textContaining('synthetic-private'), findsNothing);
      await tester.pumpWidget(const SizedBox.shrink());
    },
  );
}
