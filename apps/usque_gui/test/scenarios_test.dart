import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/core/app_strings.dart';
import 'package:usque/core/chain_strings.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/models/scenarios.dart';
import 'package:usque/screens/advanced_settings_screen.dart';
import 'package:usque/screens/profiles_hub_screen.dart';
import 'package:usque/screens/profiles_screen.dart' show AccountsPage;
import 'package:usque/screens/scenario_editor_screen.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/services/platform_shell_bridge.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/state/scenarios_controller.dart';
import 'package:usque/widgets/common.dart';
import 'package:usque/widgets/usque_dialog.dart';

import 'ui_workflow_test.dart'
    show WorkflowEngine, fieldWithLabel, pumpWorkflow, workflowHost;

const _shellChannel = MethodChannel('io.github.georgexie2333.usque/engine');

Future<Object?> nativeTrayCommand(WidgetTester tester, String command) {
  final reply = Completer<Object?>();
  const codec = StandardMethodCodec();
  tester.binding.channelBuffers.push(
    _shellChannel.name,
    codec.encodeMethodCall(MethodCall('trayCommand', command)),
    (value) {
      try {
        reply.complete(codec.decodeEnvelope(value!));
      } on Object catch (error, stack) {
        reply.completeError(error, stack);
      }
    },
  );
  return reply.future;
}

void attachNativeShell(
  WidgetTester tester,
  AppController app,
  List<Map<Object?, Object?>> published,
) {
  app.initialized = true;
  tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
    _shellChannel,
    (call) async {
      if (call.method == 'getWindowVisibility') return true;
      if (call.method == 'updateTrayState') {
        published.add(Map<Object?, Object?>.from(call.arguments as Map));
      }
      return null;
    },
  );
  final bridge = PlatformShellBridge(app);
  addTearDown(() {
    bridge.dispose();
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      _shellChannel,
      null,
    );
  });
}

Map<String, Object?> fixture({
  String account = 'account-a',
  String? selected,
  bool modified = false,
  bool applied = false,
  String status = 'not_required',
  String? operation,
  bool receipt = false,
  List<Map<String, Object?>>? scenes,
}) => {
  'scenarios':
      scenes ??
      [
        {
          'id': 'scene-a',
          'name': 'Daily',
          'revision': 'revision-a',
          'bound_account_id': null,
          'settings': ScenarioSettings.fromProfile(
            UsqueProfile.defaultProfile(),
          ).toMap(),
        },
      ],
  'current_settings': ScenarioSettings.fromProfile(
    UsqueProfile.defaultProfile(),
  ).toMap(),
  'current_account_id': account,
  'selection': selected == null
      ? null
      : {
          'scenario_id': selected,
          'scenario_revision': 'revision-a',
          'bound_account_id': null,
          'settings': ScenarioSettings.fromProfile(
            UsqueProfile.defaultProfile(),
          ).toMap(),
        },
  'state': {
    'modified': modified,
    'template_updated': false,
    'bound_account_missing': false,
    'applied_matches': applied,
    'apply_status': status,
  },
  'can_restore': false,
  'source_epoch': 'epoch-a',
  'session_id': null,
  'observation_session_id': null,
  'last_operation_id': ?operation,
  if (receipt) 'persisted_operation_id': operation,
};

class SceneEngine extends WorkflowEngine {
  String? launchTarget;
  @override
  Future<String?> consumeLaunchTarget() async => launchTarget;
  Map<String, Object?> extraState = {};
  List<String> actualPreviewFields = [];
  List<String> previewFields = ['endpoint.port'];
  Map<String, Object?>? settingsOverride;
  Map<String, Object?> previewExtra = {};
  final sceneCalls = <Map<String, Object?>>[];
  List<Map<String, Object?>> entries = [
    {
      'id': 'scene-a',
      'name': 'Daily',
      'revision': 'revision-a',
      'bound_account_id': null,
      'settings': ScenarioSettings.fromProfile(
        UsqueProfile.defaultProfile(),
      ).toMap(),
    },
  ];
  String? selected;
  @override
  Future<EngineCapabilities?> getCapabilities() async =>
      const EngineCapabilities(
        networkSettingsApplication: true,
        connectionScenarios: true,
        automaticEndpoints: true,
        endpointPresets: true,
        zeroTrustEndpointEditing: true,
        tlsFingerprints: TlsFingerprint.values,
      );
  @override
  Future<Map<String, Object?>> scenarioCommand(
    Map<String, Object?> command,
  ) async {
    sceneCalls.add(Map.of(command));
    switch (command['action']) {
      case 'save':
        final id = command['id'] as String? ?? 'scene-new';
        entries.removeWhere((e) => e['id'] == id);
        entries.add({
          'id': id,
          'name': command['name'],
          'revision': 'revision-next',
          'bound_account_id': command['bound_account_id'],
          'settings': command['settings'],
        });
      case 'delete':
        entries.removeWhere((e) => e['id'] == command['id']);
      case 'activate':
        selected = command['id'] as String;
      case 'reset':
        selected = null;
    }
    return {
      ...fixture(
        account: storedActiveProfileId,
        scenes: entries,
        selected: selected,
      ),
      'source_epoch': settingsState?.sourceEpoch ?? settingsEpoch,
      'session_id': settingsState?.sessionId,
      'observation_session_id': settingsState?.sessionId,
      if (settingsOverride != null) 'current_settings': settingsOverride,
      ...extraState,
      if (command['action'] == 'save')
        'saved_scenario_id': command['id'] as String? ?? 'scene-new',
      if (!const {
        'list',
        'preview',
        'preview_restore',
        'preview_reset',
      }.contains(command['action']))
        'persisted': true,
      if (command['action'] == 'preview')
        'preview': {
          'scenario_id': command['id'],
          'scenario_revision': command['expected_revision'],
          'account_id': storedActiveProfileId,
          'previous_account_id': storedActiveProfileId,
          'account_changed': false,
          'changed_fields': previewFields,
          'before_settings':
              settingsOverride ??
              ScenarioSettings.fromProfile(
                UsqueProfile.defaultProfile(),
              ).toMap(),
          'target_settings': entries
              .where((entry) => entry['id'] == command['id'])
              .firstOrNull?['settings'],
          'actual_changed_fields': actualPreviewFields,
          'preview_token': 'token-a',
          'restore': false,
          // A running session by default, so a switch asks before applying;
          // tests of the direct path set `select`.
          'apply_kind': 'hot_traffic_policy',
          'needs_reconnect': false,
          ...previewExtra,
        },
      if (command['action'] == 'preview_reset')
        'preview': {
          'scenario_id': null,
          'scenario_revision': null,
          'account_id': storedActiveProfileId,
          'previous_account_id': storedActiveProfileId,
          'account_changed': false,
          'changed_fields': previewFields,
          'before_settings':
              settingsOverride ??
              ScenarioSettings.fromProfile(
                UsqueProfile.defaultProfile(),
              ).toMap(),
          'target_settings': ScenarioSettings.fromProfile(
            UsqueProfile.defaultProfile(),
          ).toMap(),
          'actual_changed_fields': actualPreviewFields,
          'preview_token': 'token-reset',
          'restore': false,
          'reset': true,
          'apply_kind': 'select',
          'needs_reconnect': false,
          ...previewExtra,
        },
    };
  }
}

/// A library whose rows differ by endpoint, transport, IP version and binding,
/// with a modified selection, a confirmed running session and a restore point.
SceneEngine richSceneEngine() {
  final base = UsqueProfile.defaultProfile();
  Map<String, Object?> scene(
    String id,
    String name,
    UsqueProfile profile, {
    String? account,
  }) => {
    'id': id,
    'name': name,
    'revision': 'revision-$id',
    'bound_account_id': account,
    'settings': ScenarioSettings.fromProfile(profile).toMap(),
  };
  return SceneEngine()
    ..selected = 'scene-a'
    ..storedProfiles = [
      base,
      base.copyWith(id: 'account-b', name: 'Work account'),
    ]
    ..entries = [
      scene('scene-a', 'Daily', base),
      scene(
        'scene-b',
        'Germany IPv6',
        base.copyWith(
          endpointSelection: EndpointSelection.custom,
          endpointPresetRegion: EndpointPresetRegion.de,
          ipPolicy: IpPolicy.preferIpv6,
          transport: TransportPolicy.http2,
        ),
      ),
      scene(
        'scene-c',
        'Office',
        base.copyWith(
          endpointSelection: EndpointSelection.custom,
          endpointIpv4: '162.159.198.1',
        ),
        account: 'account-b',
      ),
    ]
    ..extraState = {
      'state': {'modified': true, 'apply_status': 'not_required'},
      'can_restore': true,
      'session_id': 'session-a',
      'observation_session_id': 'session-a',
      'applied_account_id': base.id,
      'applied_scenario_id': 'scene-a',
      'applied_scene_confirmed': true,
    };
}

/// Accounts in each normal identity state, for account screenshots. Normal
/// flows always provision an identity, so none of them needs setup.
void seedGoldenAccounts(SceneEngine engine, AppController app) {
  final base = UsqueProfile.defaultProfile();
  engine.storedProfiles = [
    base,
    base.copyWith(id: 'account-b', name: 'Work laptop'),
    base.copyWith(id: 'account-c', name: 'Acme Corp'),
  ];
  app
    ..profiles = engine.storedProfiles
    ..profileIdentityStates = {
      for (final profile in engine.storedProfiles)
        profile.id: ProfileIdentityState.ready,
    }
    ..profileIdentityStatuses = {
      base.id: const ProfileIdentityStatus(
        state: ProfileIdentityState.ready,
        licenseState: LicenseState.warpPlus,
      ),
      'account-b': const ProfileIdentityStatus(
        state: ProfileIdentityState.ready,
        licenseState: LicenseState.free,
      ),
      'account-c': const ProfileIdentityStatus(
        state: ProfileIdentityState.ready,
        provider: IdentityProvider.zeroTrust,
        organization: 'acme',
      ),
    };
}

/// Confirms [richSceneEngine]'s session so its running summary is shown.
Future<void> confirmRichScenes(SceneEngine engine, AppController app) async {
  app.profiles = engine.storedProfiles;
  engine.settingsState = NetworkSettingsState(
    sourceEpoch: engine.settingsEpoch,
    sequence: 1,
    sessionId: 'session-a',
    appliedProfile: app.profiles.first,
  );
  app.engineCapabilities = await engine.getCapabilities();
  await app.scenarios.refresh();
}

class DelayedSceneEngine extends SceneEngine {
  final previewGate = Completer<void>();
  @override
  Future<Map<String, Object?>> scenarioCommand(
    Map<String, Object?> command,
  ) async {
    final response = await super.scenarioCommand(command);
    if (command['action'] == 'preview') await previewGate.future;
    return response;
  }
}

class UnavailableSceneEngine extends SceneEngine {
  bool unavailable = true;

  @override
  Future<Map<String, Object?>> scenarioCommand(Map<String, Object?> command) {
    if (unavailable && command['action'] == 'list') {
      throw const EngineException(
        'NETWORK_SETTINGS_UNCONFIRMED',
        'The settings result is not confirmed.',
      );
    }
    return super.scenarioCommand(command);
  }
}

class ProtonSceneEngine extends SceneEngine
    implements ChainProfileClient, ProtonVpnClient {
  int serverReads = 0;
  @override
  Future<ChainProfileResult> chainProfile(Map<String, Object?> request) async =>
      const ChainProfileResult(
        profiles: [
          ChainProfileSummary(
            id: 'proton-a',
            revision: 'proton-r1',
            editRevision: 'e1',
            name: 'Saved Proton',
            protocol: 'wireguard',
            host: 'test.invalid',
            port: 443,
            source: ChainSource.protonVpn,
          ),
        ],
      );
  @override
  Future<List<ChainConfigurationFile>> pickChainConfigurations() async => [];
  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> request, {
    Uint8List? sensitiveInput,
  }) async {
    expect(request['action'], 'servers');
    serverReads++;
    return ProtonVpnResult(
      metadata: {
        'servers': [
          <Object?, Object?>{'id': 'opaque-node-a', 'name': 'JP#12'},
          <Object?, Object?>{'id': 'opaque-node-b', 'name': 'US#34'},
        ],
        'server_total': 2,
        'server_offset': 0,
        'server_revision': 'directory-r1',
      },
    );
  }
}

Map<String, Object?> protonSceneSettings(String server) =>
    ScenarioSettings.fromProfile(
      UsqueProfile.defaultProfile().copyWith(
        chainExit: ChainExitSettings(
          enabled: true,
          source: ChainSource.protonVpn,
          profileId: 'proton-a',
          revision: 'proton-r1',
          protonServerId: server,
        ),
      ),
    ).toMap();

void main() {
  testWidgets('failed initial scene read stops loading and can be retried', (
    tester,
  ) async {
    final engine = UnavailableSceneEngine();
    final app = await pumpWorkflow(tester, engine, section: AppSection.home);
    app.engineCapabilities = await engine.getCapabilities();
    app.selectSection(AppSection.profiles);
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(app.scenarios.catalog, isNull);
    expect(find.byType(CircularProgressIndicator), findsNothing);
    final retry = find.byKey(const ValueKey('scenario-retry'));
    expect(retry, findsOneWidget);
    engine.unavailable = false;
    await tester.tap(retry);
    await tester.pumpAndSettle();
    expect(find.text('Daily'), findsOneWidget);
    expect(retry, findsNothing);
    expect(app.scenarios.errorCode, isNull);
    expect(
      tester
          .widget<FilledButton>(find.byKey(const ValueKey('scenario-create')))
          .onPressed,
      isNotNull,
    );
  });

  testWidgets(
    'phone scene readout stays close to the card edge and Kill Switch',
    (tester) async {
      final engine = SceneEngine();
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.home,
        size: const Size(424, 924),
      );
      app.localePreference = LocalePreference.simplifiedChinese;
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      final link = find.byKey(const ValueKey('home-scene-link'));
      await tester.ensureVisible(link);
      await tester.pumpAndSettle();
      final label = find.descendant(
        of: link,
        matching: find.text(app.strings.get('scenario_current')),
      );
      final card = tester.getRect(find.byKey(const ValueKey('home-status')));
      final selected = tester.getRect(label);
      final kill = tester.getRect(
        find.byKey(const ValueKey('home-kill-switch')),
      );
      expect(selected.top - card.top, lessThanOrEqualTo(24));
      expect(kill.top - selected.bottom, lessThanOrEqualTo(20));
      expect(tester.getSize(link).height, greaterThanOrEqualTo(48));
      // With saved scenes the row opens a switcher; Profiles is its last entry.
      await tester.tap(link);
      await tester.pumpAndSettle();
      expect(app.section, AppSection.home);
      expect(find.byKey(const ValueKey('home-scene-scene-a')), findsOneWidget);
      await tester.tap(find.byKey(const ValueKey('home-scene-manage')));
      await tester.pumpAndSettle();
      expect(app.section, AppSection.profiles);
      expect(find.text('Daily'), findsOneWidget);
      expect(tester.takeException(), isNull);
    },
    variant: TargetPlatformVariant.only(TargetPlatform.android),
  );

  testWidgets('leaving Profiles does not open a delayed preview over Home', (
    tester,
  ) async {
    final engine = DelayedSceneEngine();
    final app = await pumpWorkflow(
      tester,
      engine,
      section: AppSection.profiles,
    );
    app.engineCapabilities = await engine.getCapabilities();
    await app.scenarios.refresh();
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('scenario-use-scene-a')));
    await tester.pump();
    app.selectSection(AppSection.home);
    await tester.pumpAndSettle();
    engine.previewGate.complete();
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('scenario-confirm-use')), findsNothing);
    expect(app.section, AppSection.home);
    expect(engine.sceneCalls.where((r) => r['action'] == 'activate'), isEmpty);
  });

  Future<void> primaryKey(WidgetTester tester, LogicalKeyboardKey key) async {
    final modifier = defaultTargetPlatform == TargetPlatform.macOS
        ? LogicalKeyboardKey.metaLeft
        : LogicalKeyboardKey.controlLeft;
    await tester.sendKeyDownEvent(modifier);
    await tester.sendKeyEvent(key);
    await tester.sendKeyUpEvent(modifier);
    await tester.pumpAndSettle();
  }

  testWidgets(
    'macOS native Settings and Cmd navigation preserve unsaved scene edits',
    (tester) async {
      final engine = SceneEngine();
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      final published = <Map<Object?, Object?>>[];
      attachNativeShell(tester, app, published);
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      expect(app.nativeNetworkActionsAllowed, true);
      await tester.tap(find.byKey(const ValueKey('scenario-create')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const ValueKey('scenario-name')),
        'Keep my Mac scene',
      );
      await tester.pumpAndSettle();
      expect(app.nativeNetworkActionsAllowed, false);
      expect(published.last['connection_enabled'], false);
      expect(published.last['outputs_enabled'], false);
      final calls = List.of(engine.calls);
      for (final command in ['toggle', 'toggleTunnel', 'toggleSystemProxy']) {
        await nativeTrayCommand(tester, command);
      }
      expect(engine.calls, calls);
      expect(engine.writes, 0);
      app.setUiVisible(false);
      expect(app.nativeNetworkActionsAllowed, false);
      app.setUiVisible(true);
      app.requestSettingsNavigation();
      await tester.pumpAndSettle();
      expect(
        find.text(app.strings.get('scenario_discard_title')),
        findsOneWidget,
      );
      expect(
        find.text(app.strings.get('scenario_discard_body')),
        findsOneWidget,
      );
      await primaryKey(tester, LogicalKeyboardKey.digit1);
      await primaryKey(tester, LogicalKeyboardKey.keyS);
      expect(app.section, AppSection.profiles);
      expect(engine.sceneCalls.where((r) => r['action'] == 'save'), isEmpty);
      await tester.tap(find.text(app.strings.get('keep_editing')));
      await tester.pumpAndSettle();
      expect(find.text('Keep my Mac scene'), findsOneWidget);
      await primaryKey(tester, LogicalKeyboardKey.comma);
      await tester.tap(find.text(app.strings.get('discard_changes')));
      await tester.pumpAndSettle();
      expect(app.section, AppSection.settings);
      expect(app.nativeNetworkActionsAllowed, true);
      expect(published.last['connection_enabled'], true);
      expect(
        find.byType(ScenarioEditorScreen, skipOffstage: false),
        findsNothing,
      );
      expect(engine.sceneCalls.where((r) => r['action'] == 'save'), isEmpty);
      expect(engine.writes, 0);
    },
    variant: TargetPlatformVariant.only(TargetPlatform.macOS),
  );

  testWidgets(
    'macOS scene preview requires confirmation and blocks shell menu and keys',
    (tester) async {
      final engine = SceneEngine();
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      final published = <Map<Object?, Object?>>[];
      attachNativeShell(tester, app, published);
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('scenario-use-scene-a')));
      await tester.pumpAndSettle();
      expect(app.nativeNetworkActionsAllowed, false);
      expect(published.last['connection_enabled'], false);
      final calls = List.of(engine.calls);
      for (final command in ['toggle', 'toggleTunnel', 'toggleSystemProxy']) {
        await nativeTrayCommand(tester, command);
      }
      expect(engine.calls, calls);
      expect(
        find.byKey(const ValueKey('scenario-confirm-use')),
        findsOneWidget,
      );
      expect(
        engine.sceneCalls.where((r) => r['action'] == 'activate'),
        isEmpty,
      );
      await primaryKey(tester, LogicalKeyboardKey.digit1);
      await primaryKey(tester, LogicalKeyboardKey.comma);
      app.requestSettingsNavigation();
      await tester.pumpAndSettle();
      expect(app.section, AppSection.profiles);
      expect(
        find.byKey(const ValueKey('scenario-confirm-use')),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const ValueKey('scenario-confirm-use')));
      await tester.pumpAndSettle();
      expect(app.nativeNetworkActionsAllowed, true);
      expect(published.last['connection_enabled'], true);
      expect(
        engine.sceneCalls.where((r) => r['action'] == 'activate'),
        hasLength(1),
      );
      expect(engine.writes, 0);
    },
    variant: TargetPlatformVariant.only(TargetPlatform.macOS),
  );

  testWidgets(
    'primary+2 opens scenes while home account and scene entries select their pages',
    (tester) async {
      final engine = SceneEngine();
      final app = await pumpWorkflow(tester, engine, section: AppSection.home);
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      await primaryKey(tester, LogicalKeyboardKey.digit2);
      expect(app.section, AppSection.profiles);
      expect(find.byType(AccountsPage), findsNothing);
      expect(find.text('Daily'), findsOneWidget);
      await primaryKey(tester, LogicalKeyboardKey.digit1);
      await tester.tap(
        find.descendant(
          of: find.byKey(const ValueKey('home-active-account')),
          matching: find.byType(Text),
        ),
      );
      await tester.pumpAndSettle();
      expect(find.byType(AccountsPage), findsOneWidget);
      expect(find.text(app.strings.get('new_profile')), findsOneWidget);
      await primaryKey(tester, LogicalKeyboardKey.digit1);
      final sceneLink = find.byKey(const ValueKey('home-scene-link'));
      await tester.ensureVisible(sceneLink);
      await tester.tap(sceneLink);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('home-scene-manage')));
      await tester.pumpAndSettle();
      expect(app.section, AppSection.profiles);
      expect(find.byType(AccountsPage), findsNothing);
      expect(find.text('Daily'), findsOneWidget);
    },
    variant: TargetPlatformVariant({
      TargetPlatform.windows,
      TargetPlatform.macOS,
    }),
  );

  testWidgets(
    'primary+S saves the visible scene draft once without applying live settings',
    (tester) async {
      final engine = SceneEngine();
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('scenario-create')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const ValueKey('scenario-name')),
        'Work',
      );
      await tester.pumpAndSettle();
      await primaryKey(tester, LogicalKeyboardKey.keyS);
      final saves = engine.sceneCalls.where(
        (request) => request['action'] == 'save',
      );
      expect(saves, hasLength(1));
      expect(saves.single['name'], 'Work');
      expect(engine.writes, 0);
      expect(
        engine.sceneCalls.where((request) => request['action'] == 'activate'),
        isEmpty,
      );
      await primaryKey(tester, LogicalKeyboardKey.keyS);
      expect(saves, hasLength(1));
    },
    variant: TargetPlatformVariant({
      TargetPlatform.windows,
      TargetPlatform.macOS,
    }),
  );

  testWidgets(
    'desktop rail departure keeps a scene draft until the discard choice',
    (tester) async {
      final engine = SceneEngine();
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('scenario-create')));
      await tester.pumpAndSettle();
      final name = find.byKey(const ValueKey('scenario-name'));
      await tester.enterText(name, 'Keep this draft');
      await tester.pumpAndSettle();
      final home = find.descendant(
        of: find.byType(NavigationRail),
        matching: find.text(app.strings.get('nav_home')),
      );
      await tester.tap(home);
      await tester.pumpAndSettle();
      expect(app.section, AppSection.profiles);
      expect(
        find.text(app.strings.get('scenario_discard_title')),
        findsOneWidget,
      );
      await tester.tap(find.text(app.strings.get('keep_editing')));
      await tester.pumpAndSettle();
      expect(
        tester.widget<TextFormField>(name).controller!.text,
        'Keep this draft',
      );
      await tester.tap(home);
      await tester.pumpAndSettle();
      await tester.tap(find.text(app.strings.get('discard_changes')));
      await tester.pumpAndSettle();
      expect(app.section, AppSection.home);
      expect(
        find.byType(ScenarioEditorScreen, skipOffstage: false),
        findsNothing,
      );
      expect(engine.writes, 0);
      expect(
        engine.sceneCalls.where((request) => request['action'] == 'save'),
        isEmpty,
      );
    },
    variant: TargetPlatformVariant({
      TargetPlatform.windows,
      TargetPlatform.macOS,
    }),
  );

  testWidgets(
    'TV D-pad reaches scene use and confirms its preview before activation',
    (tester) async {
      final engine = SceneEngine();
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
        size: const Size(1280, 720),
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      // The row is the use action; the D-pad moves on to its menu.
      final useLabel = find.descendant(
        of: find.byKey(const ValueKey('scenario-use-scene-a')),
        matching: find.text('Daily'),
      );
      Focus.of(tester.element(useLabel)).requestFocus();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
      await tester.pumpAndSettle();
      expect(
        Focus.of(
          tester.element(
            find.descendant(
              of: find.byKey(const ValueKey('scenario-menu-scene-a')),
              matching: find.byType(Icon),
            ),
          ),
        ).hasPrimaryFocus,
        true,
      );
      await tester.sendKeyEvent(LogicalKeyboardKey.arrowLeft);
      await tester.pumpAndSettle();
      expect(Focus.of(tester.element(useLabel)).hasPrimaryFocus, true);
      await tester.sendKeyEvent(LogicalKeyboardKey.gameButtonA);
      await tester.pumpAndSettle();
      expect(
        find.byKey(const ValueKey('scenario-confirm-use')),
        findsOneWidget,
      );
      expect(
        engine.sceneCalls.where((request) => request['action'] == 'activate'),
        isEmpty,
      );
      final confirmLabel = find.descendant(
        of: find.byKey(const ValueKey('scenario-confirm-use')),
        matching: find.byType(Text),
      );
      Focus.of(tester.element(confirmLabel)).requestFocus();
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.gameButtonA);
      await tester.pumpAndSettle();
      expect(
        engine.sceneCalls.where((request) => request['action'] == 'activate'),
        hasLength(1),
      );
      expect(tester.takeException(), isNull);
    },
    variant: TargetPlatformVariant.only(TargetPlatform.android),
  );

  test(
    'native account deletion refreshes the scene account after metadata readback',
    () async {
      final engine = SceneEngine();
      final original = engine.storedProfiles.single;
      engine.storedProfiles = [
        original,
        original.copyWith(id: 'account-b', name: 'Other account'),
      ];
      final app = AppController(engine)
        ..profiles = engine.storedProfiles
        ..section = AppSection.profiles;
      addTearDown(app.dispose);
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      expect(app.scenarios.catalog!.currentAccountId, original.id);
      final refreshed = Completer<void>();
      void observeAccount() {
        if (!refreshed.isCompleted &&
            app.scenarios.catalog?.currentAccountId == 'account-b') {
          refreshed.complete();
        }
      }

      app.scenarios.addListener(observeAccount);
      addTearDown(() => app.scenarios.removeListener(observeAccount));
      expect(app.deleteProfile(original.id), true);
      await app.flushProfileWrites();
      await refreshed.future.timeout(const Duration(seconds: 5));
      expect(app.scenarios.catalog!.currentAccountId, 'account-b');
    },
  );

  test(
    'Proton scene names resolve locally once per profile revision and never expose IDs',
    () async {
      final engine = ProtonSceneEngine();
      final app = AppController(engine)
        ..localePreference = LocalePreference.english;
      addTearDown(app.dispose);
      final before = protonSceneSettings('opaque-node-a'),
          after = protonSceneSettings('opaque-node-b');
      final first = await scenarioExitNames(app, settings: [before, after]);
      final again = await scenarioExitNames(app, settings: [before, after]);
      expect(engine.serverReads, 1);
      expect(first, again);
      expect(
        scenarioValueLabel(app.strings, before, 'chain_exit', exitNames: first),
        contains('JP#12'),
      );
      expect(
        scenarioValueLabel(app.strings, after, 'chain_exit', exitNames: first),
        contains('US#34'),
      );
      expect(
        scenarioValueLabel(app.strings, after, 'chain_exit'),
        isNot(contains('opaque-node-b')),
      );
    },
  );

  testWidgets(
    'unresolved Proton node changes remain explicit in scene preview',
    (tester) async {
      final engine = SceneEngine()
        ..settingsOverride = protonSceneSettings('opaque-node-a')
        ..previewFields = ['chain_exit'];
      engine.entries.single['settings'] = protonSceneSettings('opaque-node-b');
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('scenario-use-scene-a')));
      await tester.pumpAndSettle();
      expect(find.text('Server · Modified'), findsOneWidget);
      expect(find.textContaining('opaque-node-'), findsNothing);
    },
  );

  testWidgets(
    'Profiles separates the selected target from the confirmed running scene',
    (tester) async {
      final engine = SceneEngine()..selected = 'scene-a';
      engine.extraState = {
        'session_id': 'session-a',
        'applied_account_id': 'account-b',
        'applied_scenario_id': 'scene-a',
        'applied_scene_confirmed': true,
      };
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.profiles = [
        app.activeProfile,
        app.activeProfile.copyWith(id: 'account-b', name: 'Work account'),
      ];
      engine.settingsState = NetworkSettingsState(
        sourceEpoch: engine.settingsEpoch,
        sequence: 1,
        sessionId: 'session-a',
        appliedProfile: app.profiles.last,
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      String? running() => tester
          .widget<Text>(find.byKey(const ValueKey('profiles-running')))
          .data;
      expect(find.text('Current connection'), findsOneWidget);
      expect(running(), 'Work account · Daily');
      engine.extraState['applied_scenario_id'] = null;
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      expect(running(), 'Work account · No scene');
      engine.extraState['applied_scene_confirmed'] = false;
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      expect(running(), 'Result not confirmed');
    },
  );

  testWidgets(
    'scene preview includes inherited actual network changes with user labels',
    (tester) async {
      final engine = SceneEngine()
        ..actualPreviewFields = ['mtu', 'endpoint.ipv4'];
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('scenario-use-scene-a')));
      await tester.pumpAndSettle();
      expect(find.text(app.strings.get('mtu')), findsOneWidget);
      expect(find.text(app.strings.get('endpoint_ipv4')), findsOneWidget);
      expect(find.text('endpoint.ipv4'), findsNothing);
      expect(
        engine.sceneCalls.where((request) => request['action'] == 'activate'),
        isEmpty,
      );
    },
  );
  testWidgets(
    'scene editor binds a managed account without capturing device DNS settings',
    (tester) async {
      final current = UsqueProfile.defaultProfile().copyWith(
        dnsIpv4: '9.9.9.9',
        dnsIpv6: '2606:4700:4700::1111',
      );
      final engine = SceneEngine()
        ..settingsOverride = ScenarioSettings.fromProfile(current).toMap();
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.profiles = [
        current,
        current.copyWith(id: 'account-b', name: 'Work account'),
      ];
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('scenario-create')));
      await tester.pumpAndSettle();
      await tester.enterText(
        find.byKey(const ValueKey('scenario-name')),
        'Work scene',
      );
      await tester.tap(
        find.byKey(const ValueKey('scenario-account-management')),
      );
      await tester.pumpAndSettle();
      await tester.tap(
        find.byKey(const ValueKey('scene-select-account-account-b')),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.text(app.strings.get('scenario_save')).last);
      await tester.pumpAndSettle();
      final saved = engine.sceneCalls.singleWhere((r) => r['action'] == 'save');
      expect(saved['bound_account_id'], 'account-b');
      expect((saved['settings'] as Map).containsKey('dns_servers'), false);
      expect(
        engine.sceneCalls.where((r) => r['action'] == 'activate'),
        isEmpty,
      );
      expect(engine.writes, 0);
    },
    variant: TargetPlatformVariant({
      TargetPlatform.android,
      TargetPlatform.macOS,
    }),
  );

  test('late query cannot replace a newer saved catalogue', () async {
    final oldQuery = Completer<Map<String, Object?>>();
    final controller = ScenariosController((request) async {
      if (request['action'] == 'list') return oldQuery.future;
      return {
        ...fixture(
          scenes: [
            {
              'id': 'new',
              'name': 'New scene',
              'revision': 'r',
              'settings': ScenarioSettings.fromProfile(
                UsqueProfile.defaultProfile(),
              ).toMap(),
            },
          ],
        ),
        'persisted': true,
        'saved_scenario_id': 'new',
      };
    })..setSupported(true);
    addTearDown(controller.dispose);
    final query = controller.refresh();
    final saved = await controller.save(
      name: 'New scene',
      boundAccountId: null,
      settings: ScenarioSettings.fromProfile(UsqueProfile.defaultProfile()),
    );
    expect(saved?.id, 'new');
    oldQuery.complete(fixture());
    await query;
    expect(controller.catalog!.scenarios.single.id, 'new');
  });

  test(
    'a rejected stale preview permits a fresh preview without unknown state',
    () async {
      final controller = ScenariosController((request) async {
        if (request['action'] == 'activate') {
          throw const EngineException('SCENARIO_PREVIEW_STALE', 'Expired');
        }
        return {
          ...fixture(),
          if (request['action'] == 'preview')
            'preview': {
              'preview_token': 'fresh',
              'scenario_id': 'scene-a',
              'scenario_revision': 'revision-a',
            },
        };
      })..setSupported(true);
      addTearDown(controller.dispose);
      final old = ScenarioPreview.fromMap({
        ...fixture(),
        'preview': {
          'preview_token': 'old',
          'scenario_id': 'scene-a',
          'scenario_revision': 'revision-a',
        },
      });
      expect(await controller.activate(old), false);
      expect(controller.unconfirmed, false);
      expect(controller.pendingOperationId, isNull);
      await controller.refresh();
      expect(
        (await controller.preview(controller.catalog!.scenarios.single))?.token,
        'fresh',
      );
    },
  );

  test('save transport failure keeps an unconfirmed draft result', () async {
    final controller = ScenariosController(
      (_) async => throw TimeoutException('No reply'),
    )..setSupported(true);
    addTearDown(controller.dispose);
    expect(
      await controller.save(
        name: 'Work',
        boundAccountId: null,
        settings: ScenarioSettings.fromProfile(UsqueProfile.defaultProfile()),
      ),
      isNull,
    );
    expect(controller.unconfirmed, true);
  });

  test(
    'failed status refresh after durable activation does not lose its ACK',
    () async {
      final controller = ScenariosController(
        (request) async => {
          ...fixture(),
          if (request['action'] == 'activate') 'persisted': true,
        },
      )..setSupported(true);
      controller.afterActivation = () async =>
          throw const EngineException('STATUS_FAILED', 'No status');
      addTearDown(controller.dispose);
      final preview = ScenarioPreview.fromMap({
        ...fixture(),
        'preview': {
          'preview_token': 't',
          'scenario_id': 'scene-a',
          'scenario_revision': 'revision-a',
        },
      });
      expect(await controller.activate(preview), true);
      expect(controller.unconfirmed, false);
    },
  );

  test(
    'scene projection includes endpoints but omits secrets and device protection',
    () {
      final profile = UsqueProfile.defaultProfile().copyWith(
        killSwitch: false,
        endpointIpv4: '192.0.2.1',
        autoConnect: true,
        proxy: const ProxySettings(authUsername: 'private-user'),
      );
      final map = ScenarioSettings.fromProfile(profile).toMap();
      expect(
        map.keys,
        unorderedEquals([
          'endpoint',
          'transport',
          'ip_policy',
          'vpn_gate',
          'chain_exit',
        ]),
      );
      expect(map['transport'], 'auto');
      expect(map.toString(), isNot(contains('private-user')));
      expect((map['endpoint'] as Map)['ipv4'], '192.0.2.1');
      final roundTrip = ScenarioSettings(map).toProfile(profile);
      expect(roundTrip.directDns.mode, DirectDnsMode.physicalSystem);
      expect(roundTrip.killSwitch, false);
      expect(roundTrip.proxy.authUsername, 'private-user');
    },
  );

  test(
    'template save sends no activation and does not count missing ACK as saved',
    () async {
      final actions = <String>[];
      var acknowledge = false;
      final c = ScenariosController((request) async {
        actions.add(request['action'] as String);
        return {
          ...fixture(
            scenes: [
              {
                'id': 'new',
                'name': 'New',
                'revision': 'r',
                'settings': ScenarioSettings.fromProfile(
                  UsqueProfile.defaultProfile(),
                ).toMap(),
              },
            ],
          ),
          if (acknowledge) 'persisted': true,
        };
      })..setSupported(true);
      addTearDown(c.dispose);
      final result = await c.save(
        name: 'New',
        boundAccountId: null,
        settings: ScenarioSettings.fromProfile(UsqueProfile.defaultProfile()),
      );
      expect(result, isNull);
      expect(c.unconfirmed, true);
      expect(actions, ['save']);
      acknowledge = true;
    },
  );

  test(
    'activation is a single command with binding resolved by native preview',
    () async {
      final calls = <Map<String, Object?>>[];
      final c = ScenariosController((request) async {
        calls.add(request);
        return {
          ...fixture(selected: 'scene-a'),
          if (request['action'] == 'activate') 'persisted': true,
        };
      })..setSupported(true);
      addTearDown(c.dispose);
      final p = ScenarioPreview.fromMap({
        ...fixture(),
        'preview': {
          'scenario_id': 'scene-a',
          'scenario_revision': 'revision-a',
          'preview_token': 'token-a',
          'account_id': 'account-b',
          'previous_account_id': 'account-a',
          'account_changed': true,
        },
      });
      expect(await c.activate(p), true);
      expect(calls.where((r) => r['action'] == 'activate'), hasLength(1));
      expect(
        calls.any(
          (r) =>
              r['action'] == 'set_active_profile' ||
              r['action'] == 'save_network_settings',
        ),
        false,
      );
      expect(calls.first['preview_token'], 'token-a');
      expect(calls.first['operation_id'], matches(RegExp(r'^[0-9a-f-]{36}$')));
    },
  );

  test(
    'lost activation reply is not replayed; matching durable receipt resolves uncertainty',
    () async {
      String? operation;
      var receipt = false, activations = 0;
      final c = ScenariosController((request) async {
        if (request['action'] == 'activate') {
          activations++;
          operation = request['operation_id'] as String;
          throw const EngineException('SCENARIO_RESULT_UNKNOWN', 'Unconfirmed');
        }
        return fixture(
          selected: 'scene-a',
          operation: operation,
          receipt: receipt,
          status: 'applying',
        );
      })..setSupported(true);
      addTearDown(c.dispose);
      final p = ScenarioPreview.fromMap({
        ...fixture(),
        'preview': {
          'scenario_id': 'scene-a',
          'scenario_revision': 'revision-a',
          'preview_token': 't',
        },
      });
      expect(await c.activate(p), false);
      await c.refresh();
      expect(c.unconfirmed, true);
      expect(activations, 1);
      receipt = true;
      await c.refresh();
      expect(c.unconfirmed, false);
      expect(activations, 1);
      expect(c.catalog!.appliedMatches, false);
    },
  );

  test('reset retires an in-flight mutation result', () async {
    final reply = Completer<Map<String, Object?>>();
    final c = ScenariosController((_) => reply.future)..setSupported(true);
    addTearDown(c.dispose);
    final pending = c.save(
      name: 'New',
      boundAccountId: null,
      settings: ScenarioSettings.fromProfile(UsqueProfile.defaultProfile()),
    );
    c.reset();
    reply.complete({...fixture(), 'persisted': true});
    expect(await pending, isNull);
    expect(c.catalog, isNull);
  });

  testWidgets(
    'only confirming the first Smart scene acknowledges its sources',
    (tester) async {
      SharedPreferences.setMockInitialValues({});
      final engine = SceneEngine()..previewFields = ['exit_region'];
      engine.entries.single['settings'] = ScenarioSettings.fromProfile(
        UsqueProfile.defaultProfile().copyWith(
          exitRegion: const ExitRegionSettings(country: 'JP'),
        ),
      ).toMap();
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.engineCapabilities = const EngineCapabilities(
        connectionScenarios: true,
        networkSettingsApplication: true,
        exitRegion: true,
      );
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      final use = find.byKey(const ValueKey('scenario-use-scene-a'));
      await tester.tap(use);
      await tester.pumpAndSettle();
      expect(
        find.textContaining(app.strings.get('region_privacy')),
        findsOneWidget,
      );
      // The same unfolded explanation as the first quick choice.
      expect(
        find.byKey(const ValueKey('region-explainer-details')),
        findsOneWidget,
      );
      await tester.tap(find.text(app.strings.get('cancel')).last);
      await tester.pumpAndSettle();
      expect(app.regionNoticeSeen, isFalse);
      await tester.tap(use);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('scenario-confirm-use')));
      await tester.pumpAndSettle();
      expect(app.regionNoticeSeen, isTrue);
      expect(
        engine.sceneCalls.where((r) => r['action'] == 'activate'),
        hasLength(1),
      );
    },
  );

  testWidgets(
    'Profiles keeps account management available after one native scene activation',
    (tester) async {
      final engine = SceneEngine();
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      expect(find.text('Daily'), findsOneWidget);
      await tester.tap(find.byKey(const ValueKey('scenario-use-scene-a')));
      await tester.pumpAndSettle();
      expect(
        engine.sceneCalls.where((r) => r['action'] == 'activate'),
        isEmpty,
      );
      await tester.tap(find.byKey(const ValueKey('scenario-confirm-use')));
      await tester.pumpAndSettle();
      expect(
        engine.sceneCalls.where((r) => r['action'] == 'activate'),
        hasLength(1),
      );
      await tester.tap(find.byKey(const ValueKey('profiles-manage-accounts')));
      await tester.pumpAndSettle();
      expect(find.text(app.strings.get('new_profile')), findsOneWidget);
    },
  );

  testWidgets(
    'creating and discarding a scene draft leaves live settings and templates unchanged',
    (tester) async {
      final engine = SceneEngine();
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
        size: const Size(390, 844),
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('scenario-create')));
      await tester.pumpAndSettle();
      expect(find.byType(ScenarioEditorScreen), findsOneWidget);
      expect(find.byType(NavigationBar), findsNothing);
      await tester.enterText(
        find.byKey(const ValueKey('scenario-name')),
        'Work',
      );
      await tester.pumpAndSettle();
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      await tester.tap(find.text(app.strings.get('discard_changes')));
      await tester.pumpAndSettle();
      expect(find.byType(ScenarioEditorScreen), findsNothing);
      expect(find.byType(NavigationBar), findsOneWidget);
      expect(engine.writes, 0);
      expect(engine.sceneCalls.where((r) => r['action'] == 'save'), isEmpty);
    },
  );

  testWidgets('preview warns when a scene ends Kill Switch protection', (
    tester,
  ) async {
    final engine = SceneEngine()
      ..previewExtra = {'kill_switch_output_removed': true};
    final app = await pumpWorkflow(
      tester,
      engine,
      section: AppSection.profiles,
    );
    app.engineCapabilities = await engine.getCapabilities();
    await app.scenarios.refresh();
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('scenario-use-scene-a')));
    await tester.pumpAndSettle();
    expect(
      find.byKey(const ValueKey('scenario-kill-switch-warning')),
      findsOneWidget,
    );
    expect(
      find.text(app.strings.get('scenario_kill_switch_output')),
      findsOneWidget,
    );
  });

  testWidgets('a scene rejected by current rules cannot be used', (
    tester,
  ) async {
    final engine = SceneEngine()
      ..extraState = {
        'invalid_scenario_ids': ['scene-a'],
      };
    final app = await pumpWorkflow(
      tester,
      engine,
      section: AppSection.profiles,
    );
    app.engineCapabilities = await engine.getCapabilities();
    await app.scenarios.refresh();
    await tester.pumpAndSettle();
    final use = tester.widget<ActionRow>(
      find.byKey(const ValueKey('scenario-use-scene-a')),
    );
    expect(use.onTap, isNull);
    expect(
      find.text(app.strings.get('scenario_settings_invalid')),
      findsOneWidget,
    );
    await tester.pump(const Duration(milliseconds: 200));
    await tester.pumpAndSettle();
  });

  testWidgets('a binding to a deleted account is repaired without editing', (
    tester,
  ) async {
    final engine = SceneEngine();
    engine.entries.single['bound_account_id'] = 'deleted-account';
    final app = await pumpWorkflow(
      tester,
      engine,
      section: AppSection.profiles,
    );
    app.engineCapabilities = await engine.getCapabilities();
    await app.scenarios.refresh();
    await tester.pumpAndSettle();
    final use = tester.widget<ActionRow>(
      find.byKey(const ValueKey('scenario-use-scene-a')),
    );
    expect(use.onTap, isNull);
    await tester.tap(find.byKey(const ValueKey('scenario-rebind-scene-a')));
    await tester.pumpAndSettle();
    final save = engine.sceneCalls.lastWhere(
      (call) => call['action'] == 'save',
    );
    expect(save['id'], 'scene-a');
    expect(save['bound_account_id'], isNull);
    expect(save['settings'], engine.entries.single['settings']);
    expect(find.byKey(const ValueKey('scenario-rebind-scene-a')), findsNothing);
  });

  testWidgets(
    'scene states carry their own tone and a modified selection offers its update',
    (tester) async {
      final engine = SceneEngine()..selected = 'scene-a';
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      InlineStatus status(String key) => tester.widget<InlineStatus>(
        find.ancestor(
          of: find.text(app.strings.get(key)),
          matching: find.byType(InlineStatus),
        ),
      );
      // Selection alone is neither a notice nor a success.
      expect(status('scenario_selected').tone, StatusTone.brand);
      expect(status('scenario_selected').icon, LucideIcons.circleDot);
      expect(
        find.byKey(const ValueKey('scenario-update-scene-a')),
        findsNothing,
      );

      engine.extraState = {
        'state': {'modified': true, 'apply_status': 'not_required'},
      };
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      expect(status('scenario_modified').tone, StatusTone.warning);
      expect(
        find.byKey(const ValueKey('scenario-update-scene-a')),
        findsOneWidget,
      );

      engine.extraState = {
        'state': {'modified': false, 'apply_status': 'failed'},
      };
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      expect(status('scenario_failed').tone, StatusTone.danger);
      expect(
        tester.widget<WarningBanner>(find.byType(WarningBanner)).danger,
        isTrue,
      );
    },
  );

  testWidgets(
    'the scene editor reports unsaved template edits and saves and uses from its bar',
    (tester) async {
      final engine = SceneEngine();
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('scenario-create')));
      await tester.pumpAndSettle();
      // A template save never applies, so the bar does not say it would.
      expect(find.text(app.strings.get('scenario_unsaved')), findsOneWidget);
      expect(find.text(app.strings.get('unsaved_changes')), findsNothing);
      await tester.enterText(
        find.byKey(const ValueKey('scenario-name')),
        'Work',
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('scenario-save-use')));
      await tester.pumpAndSettle();
      expect(
        engine.sceneCalls.where((r) => r['action'] == 'save'),
        hasLength(1),
      );
      expect(
        find.byKey(const ValueKey('scenario-confirm-use')),
        findsOneWidget,
      );
      expect(
        engine.sceneCalls.where((r) => r['action'] == 'activate'),
        isEmpty,
      );
      expect(engine.writes, 0);
    },
  );

  testWidgets('scene preview states its effect before the field changes', (
    tester,
  ) async {
    final engine = SceneEngine()
      ..previewExtra = {'apply_kind': 'hot', 'needs_reconnect': true};
    final app = await pumpWorkflow(
      tester,
      engine,
      section: AppSection.profiles,
    );
    app.engineCapabilities = await engine.getCapabilities();
    await app.scenarios.refresh();
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('scenario-use-scene-a')));
    await tester.pumpAndSettle();
    Finder inDialog(String text) => find.descendant(
      of: find.byType(UsqueDialog),
      matching: find.text(text),
    );
    final note = inDialog(app.strings.get('scenario_will_reconnect'));
    final field = inDialog(scenarioFieldLabel(app.strings, 'endpoint.port'));
    expect(note, findsOneWidget);
    expect(field, findsOneWidget);
    expect(tester.getTopLeft(note).dy, lessThan(tester.getTopLeft(field).dy));
  });

  testWidgets(
    'an Engine without scenes keeps account management at the section root',
    (tester) async {
      final app = await pumpWorkflow(
        tester,
        WorkflowEngine(),
        section: AppSection.profiles,
      );
      await tester.pumpAndSettle();
      expect(
        find.byKey(const ValueKey('profiles-manage-accounts')),
        findsNothing,
      );
      expect(find.byKey(const ValueKey('scenario-create')), findsNothing);
      expect(
        find.text(app.strings.get('scenario_unsupported')),
        findsOneWidget,
      );
      expect(find.text(app.strings.get('new_profile')), findsOneWidget);
    },
  );

  testWidgets('deleting a scene confirms with the destructive dialog style', (
    tester,
  ) async {
    final engine = SceneEngine();
    final app = await pumpWorkflow(
      tester,
      engine,
      section: AppSection.profiles,
    );
    app.engineCapabilities = await engine.getCapabilities();
    await app.scenarios.refresh();
    await tester.pumpAndSettle();
    await tester.tap(find.byType(PopupMenuButton<String>));
    await tester.pumpAndSettle();
    await tester.tap(find.text(app.strings.get('delete')).last);
    await tester.pumpAndSettle();
    expect(tester.widget<UsqueDialog>(find.byType(UsqueDialog)).danger, isTrue);
    expect(engine.sceneCalls.where((r) => r['action'] == 'delete'), isEmpty);
  });

  testWidgets(
    'the selected row resolves a modified selection and rows state only what differs',
    (tester) async {
      final engine = richSceneEngine();
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      await confirmRichScenes(engine, app);
      await tester.pumpAndSettle();
      final block = find.byKey(const ValueKey('profiles-scene-status'));
      Finder inBlock(Finder finder) =>
          find.descendant(of: block, matching: finder);
      expect(
        tester
            .widget<Text>(find.byKey(const ValueKey('profiles-selected-scene')))
            .data,
        'Daily',
      );
      // A connection that runs the selection needs no line of its own.
      expect(find.byKey(const ValueKey('profiles-running')), findsNothing);
      // The state and the two actions that resolve it sit in the row: keep
      // the live settings in the scene, or go back to the scene's.
      final modified = tester.widget<InlineStatus>(
        inBlock(find.byKey(const ValueKey('profiles-scene-state'))),
      );
      expect(modified.label, app.strings.get('scenario_modified'));
      expect(modified.tone, StatusTone.warning);
      for (final key in ['scenario-update-scene-a', 'scenario-use-scene-a']) {
        expect(inBlock(find.byKey(ValueKey(key))), findsOneWidget);
      }
      expect(
        inBlock(find.text(app.strings.get('scenario_revert'))),
        findsOneWidget,
      );
      // Undoing the last switch and leaving the selection belong to the
      // list; saving a copy is the page's own create action.
      for (final key in ['scenario-restore', 'scenario-use-custom']) {
        expect(find.byKey(ValueKey(key)), findsOneWidget);
        expect(inBlock(find.byKey(ValueKey(key))), findsNothing);
      }
      expect(find.byKey(const ValueKey('scenario-save-as')), findsNothing);
      // No settled state offers a refresh control.
      expect(find.byKey(const ValueKey('profiles-refresh')), findsNothing);
      expect(
        find.byKey(const ValueKey('scenario-use-scene-b')),
        findsOneWidget,
      );
      for (final fact in [
        'Endpoint: Automatic',
        'Endpoint: Germany',
        'Transport: HTTP/2',
        app.strings.get('prefer_ipv6'),
        'Endpoint: 162.159.198.1',
        'Bound account: Work account',
      ]) {
        expect(find.text(fact), findsOneWidget, reason: fact);
      }
      // Defaults are left unstated rather than repeated on every row.
      expect(
        find.text(app.strings.get('scenario_follow_account')),
        findsNothing,
      );
      expect(find.textContaining('Transport: '), findsOneWidget);

      // A new scene starts from the current settings with a suggested name.
      await tester.tap(find.byKey(const ValueKey('scenario-create')));
      await tester.pumpAndSettle();
      expect(find.byType(ScenarioEditorScreen), findsOneWidget);
      expect(
        tester
            .widget<TextFormField>(find.byKey(const ValueKey('scenario-name')))
            .controller!
            .text,
        'WARP · ${app.strings.get('endpoint_automatic')}',
      );
      expect(engine.sceneCalls.where((r) => r['action'] == 'save'), isEmpty);
    },
  );

  testWidgets(
    'restoring defaults previews Usque defaults and clears only the selection',
    (tester) async {
      final engine = SceneEngine()..selected = 'scene-a';
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      // Leaving the selection is the list's last row, after every scene.
      final custom = find.byKey(const ValueKey('scenario-use-custom'));
      expect(
        tester.getTopLeft(custom).dy,
        greaterThan(tester.getTopLeft(find.text('Daily')).dy),
      );
      await tester.tap(custom);
      await tester.pumpAndSettle();
      // Previewing changes nothing; the dialog states what Custom means.
      expect(
        engine.sceneCalls.where((r) => r['action'] == 'preview_reset'),
        hasLength(1),
      );
      expect(engine.selected, 'scene-a');
      final dialog = find.byType(UsqueDialog);
      expect(
        find.descendant(
          of: dialog,
          matching: find.text(app.strings.get('scenario_use_custom')),
        ),
        findsNWidgets(2),
      );
      expect(
        find.byKey(const ValueKey('scenario-custom-hint')),
        findsOneWidget,
      );
      expect(find.text(app.strings.get('scenario_keep_account')), findsOne);

      // Cancelling sends no switch.
      await tester.tap(find.text(app.strings.get('cancel')));
      await tester.pumpAndSettle();
      expect(engine.sceneCalls.where((r) => r['action'] == 'reset'), isEmpty);

      await tester.tap(custom);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('scenario-confirm-use')));
      await tester.pumpAndSettle();
      final reset = engine.sceneCalls.singleWhere(
        (r) => r['action'] == 'reset',
      );
      expect(reset['preview_token'], 'token-reset');
      expect(reset['operation_id'], isA<String>());
      // A reset names no scene; the owner resolves its own target.
      expect(reset.keys.toSet(), {'action', 'preview_token', 'operation_id'});
      expect(app.scenarios.catalog!.selectedId, isNull);
      expect(
        tester
            .widget<Text>(find.byKey(const ValueKey('profiles-selected-scene')))
            .data,
        app.strings.get('scenario_custom'),
      );
      // Without a selection the row states that, and is no longer an action.
      expect(custom, findsNothing);
    },
  );

  testWidgets(
    'the selected scene offers Use only when using it would change something',
    (tester) async {
      final engine = SceneEngine()..selected = 'scene-a';
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      final use = find.byKey(const ValueKey('scenario-use-scene-a'));
      expect(use, findsNothing);
      // The row already says "selected", so it adds no state tag.
      expect(find.byKey(const ValueKey('profiles-scene-state')), findsNothing);
      for (final state in [
        {'modified': true, 'apply_status': 'not_required'},
        {'modified': false, 'apply_status': 'failed'},
        {'modified': false, 'template_updated': true},
      ]) {
        engine.extraState = {'state': state};
        await app.scenarios.refresh();
        await tester.pumpAndSettle();
        expect(use, findsOneWidget, reason: '$state');
      }
    },
  );

  testWidgets(
    'a disconnected switch applies from the row at once and offers its undo',
    (tester) async {
      final engine = SceneEngine()
        ..previewExtra = {'apply_kind': 'select'}
        ..extraState = {'can_restore': true};
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      await tester.tap(find.text('Daily'));
      await tester.pumpAndSettle();
      // Nothing is running and nothing needs review, so no dialog asks.
      expect(find.byType(UsqueDialog), findsNothing);
      final activate = engine.sceneCalls.singleWhere(
        (r) => r['action'] == 'activate',
      );
      expect(activate['preview_token'], 'token-a');
      expect(app.scenarios.catalog!.selectedId, 'scene-a');
      expect(find.text('Switched to Daily'), findsOneWidget);
      await tester.tap(find.text(app.strings.get('undo')));
      await tester.pumpAndSettle();
      expect(
        engine.sceneCalls.where((r) => r['action'] == 'preview_restore'),
        hasLength(1),
      );
    },
  );

  testWidgets(
    'scene notification is dismissible without undo and never covers another page',
    (tester) async {
      final engine = SceneEngine()
        ..previewExtra = {'apply_kind': 'select'}
        ..extraState = {'can_restore': true};
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      await tester.tap(find.text('Daily'));
      await tester.pumpAndSettle();
      final notice = tester.widget<SnackBar>(find.byType(SnackBar));
      expect(notice.showCloseIcon, isTrue);
      expect(notice.persist, isFalse);
      app.selectSection(AppSection.proxy);
      await tester.pumpAndSettle();
      expect(find.byType(SnackBar), findsNothing);
      expect(
        engine.sceneCalls.where((r) => r['action'] == 'preview_restore'),
        isEmpty,
      );
      expect(app.scenarios.catalog!.selectedId, 'scene-a');
    },
  );

  for (final review in <Map<String, Object?>>[
    {'account_changed': true},
    {'kill_switch_output_removed': true},
    {'zero_trust_endpoint_warning': true},
    {'apply_kind': 'cold_reconnect', 'needs_reconnect': true},
    {'apply_kind': 'unconfirmed', 'needs_reconnect': null},
  ]) {
    testWidgets('a row switch still asks first when $review', (tester) async {
      final engine = SceneEngine()
        ..previewExtra = {'apply_kind': 'select', ...review};
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      await tester.tap(find.text('Daily'));
      await tester.pumpAndSettle();
      expect(find.byType(Dialog), findsOneWidget);
      expect(
        engine.sceneCalls.where((r) => r['action'] == 'activate'),
        isEmpty,
      );
    });
  }

  for (final phone in [false, true]) {
    testWidgets(
      'Home switches scenes in place through the same preview (phone: $phone)',
      (tester) async {
        final engine = richSceneEngine()..extraState = {};
        final app = await pumpWorkflow(
          tester,
          engine,
          section: AppSection.home,
          size: phone ? const Size(424, 924) : const Size(1280, 900),
        );
        if (phone) app.localePreference = LocalePreference.simplifiedChinese;
        app.profiles = engine.storedProfiles;
        app.engineCapabilities = await engine.getCapabilities();
        await app.scenarios.refresh();
        await tester.pumpAndSettle();
        final link = find.byKey(const ValueKey('home-scene-link'));
        await tester.ensureVisible(link);
        await tester.tap(link);
        await tester.pumpAndSettle();
        // The selected scene is marked and is not a target.
        expect(
          tester
              .widget<PopupMenuItem<Object>>(
                find.byKey(const ValueKey('home-scene-scene-a')),
              )
              .enabled,
          isFalse,
        );
        await tester.tap(find.byKey(const ValueKey('home-scene-scene-b')));
        await tester.pumpAndSettle();
        expect(app.section, AppSection.home);
        expect(
          find.byKey(const ValueKey('scenario-confirm-use')),
          findsOneWidget,
        );
        await tester.tap(find.byKey(const ValueKey('scenario-confirm-use')));
        await tester.pumpAndSettle();
        expect(
          engine.sceneCalls.singleWhere((r) => r['action'] == 'activate')['id'],
          'scene-b',
        );
        expect(app.section, AppSection.home);
      },
    );
  }

  testWidgets(
    'duplicating a full length name preserves characters and skips occupied suffixes',
    (tester) async {
      final engine = SceneEngine();
      final name = '🚀' * 64;
      engine.entries.single['name'] = name;
      engine.entries.add({
        ...engine.entries.single,
        'name': '${'🚀' * 62} 2',
        'id': 'scene-b',
      });
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('scenario-menu-scene-a')));
      await tester.pumpAndSettle();
      await tester.tap(find.text(app.strings.get('scenario_duplicate')));
      await tester.pumpAndSettle();
      final field = tester.widget<TextFormField>(
        find.byKey(const ValueKey('scenario-name')),
      );
      expect(field.controller!.text, '${'🚀' * 62} 3');
      expect(engine.entries.first['name'], name);
    },
  );

  test('existing same-name scenes are distinguishable without renaming', () {
    final first = SceneEngine().entries.single;
    final catalog = ScenarioCatalog.fromMap(
      fixture(
        scenes: [
          first,
          {...first, 'id': 'scene-b'},
          {...first, 'id': 'scene-c', 'name': 'Other'},
        ],
      ),
    );
    expect(catalog.scenarios.map(catalog.displayName), [
      '1/2 · Daily',
      '2/2 · Daily',
      'Other',
    ]);
    expect(catalog.scenarios.first.name, 'Daily');
  });

  testWidgets('editing a scene starts from its row menu', (tester) async {
    final engine = SceneEngine();
    final app = await pumpWorkflow(
      tester,
      engine,
      section: AppSection.profiles,
    );
    app.engineCapabilities = await engine.getCapabilities();
    await app.scenarios.refresh();
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('scenario-menu-scene-a')));
    await tester.pumpAndSettle();
    // Overwriting a scene from the menu is gone: only a modified selection
    // offers to take the current settings.
    expect(find.text(app.strings.get('scenario_update_current')), findsNothing);
    await tester.tap(find.byKey(const ValueKey('scenario-edit-scene-a')));
    await tester.pumpAndSettle();
    expect(find.byType(ScenarioEditorScreen), findsOneWidget);
    expect(
      tester
          .widget<TextFormField>(find.byKey(const ValueKey('scenario-name')))
          .controller!
          .text,
      'Daily',
    );
  });

  testWidgets(
    'Advanced says when an edit will leave the selected scene modified',
    (tester) async {
      final engine = SceneEngine()..selected = 'scene-a';
      final app = await pumpWorkflow(tester, engine);
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpWidget(
        workflowHost(app, home: AdvancedSettingsScreen(controller: app)),
      );
      await tester.pumpAndSettle();
      final hint = find.byKey(const ValueKey('scene-drift-hint'));
      // MTU is a device setting: editing it does not concern the scene.
      final mtu = fieldWithLabel(app.strings.get('mtu'));
      await tester.ensureVisible(mtu);
      await tester.enterText(mtu, '1300');
      await tester.pumpAndSettle();
      expect(hint, findsNothing);
      // The port belongs to the scene.
      final port = fieldWithLabel(app.strings.get('port'));
      await tester.ensureVisible(port);
      await tester.enterText(port, '4443');
      await tester.pumpAndSettle();
      expect(
        tester.widget<Text>(hint).data,
        'Applying will mark the scene “Daily” as modified.',
      );
    },
  );

  testWidgets('an empty scene library carries its only create action', (
    tester,
  ) async {
    final engine = SceneEngine()..entries = [];
    final app = await pumpWorkflow(
      tester,
      engine,
      section: AppSection.profiles,
    );
    app.engineCapabilities = await engine.getCapabilities();
    await app.scenarios.refresh();
    await tester.pumpAndSettle();
    final create = find.byKey(const ValueKey('scenario-create'));
    expect(create, findsOneWidget);
    expect(
      tester.getTopLeft(create).dy,
      greaterThan(
        tester.getTopLeft(find.text(app.strings.get('scenario_empty'))).dy,
      ),
    );
    expect(find.text(app.strings.get('scenario_global_hint')), findsOneWidget);
    await tester.tap(create);
    await tester.pumpAndSettle();
    expect(find.byType(ScenarioEditorScreen), findsOneWidget);
  });

  testWidgets(
    'the scene editor states its scope once and aligns the chain switch with its rows',
    (tester) async {
      final engine = SceneEngine();
      final app = await pumpWorkflow(
        tester,
        engine,
        section: AppSection.profiles,
        size: const Size(390, 844),
      );
      app.engineCapabilities = await engine.getCapabilities();
      await app.scenarios.refresh();
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('scenario-create')));
      await tester.pumpAndSettle();
      final scope = find.text(app.strings.get('scenario_global_hint'));
      expect(scope, findsOneWidget);
      expect(
        tester.getTopLeft(scope).dy,
        lessThan(
          tester.getTopLeft(find.byKey(const ValueKey('scenario-name'))).dy,
        ),
      );
      final account = find.text(app.strings.get('scenario_binding'));
      final chain = find.descendant(
        of: find.byKey(const ValueKey('scenario-chain-toggle')),
        matching: find.text(app.strings.chain('enable')),
      );
      expect(tester.getTopLeft(chain).dx, tester.getTopLeft(account).dx);
    },
  );

  test('scene facts use each locale’s own label punctuation', () {
    String fact(LocalePreference locale) {
      final strings = AppStrings(locale);
      return scenarioFact(strings, 'A', 'B');
    }

    for (final locale in [
      LocalePreference.simplifiedChinese,
      LocalePreference.traditionalChineseHongKong,
      LocalePreference.traditionalChineseTaiwan,
      LocalePreference.japanese,
    ]) {
      expect(fact(locale), 'A：B', reason: locale.name);
    }
    expect(fact(LocalePreference.french), 'A : B');
    for (final locale in [
      LocalePreference.english,
      LocalePreference.german,
      LocalePreference.korean,
      LocalePreference.persian,
      LocalePreference.arabic,
    ]) {
      expect(fact(locale), 'A: B', reason: locale.name);
    }
    // A value is inserted once, even if it resembles a placeholder.
    expect(
      scenarioFact(AppStrings(LocalePreference.english), '{value}', 'x'),
      '{value}: x',
    );
  });

  for (final size in const [Size(360, 740), Size(1280, 900)]) {
    for (final locale in LocalePreference.values.where(
      (locale) => locale != LocalePreference.system,
    )) {
      testWidgets(
        'Profiles and the scene editor fit ${locale.name} at 200% text '
        'on a ${size.width.toInt()} px window',
        (tester) async {
          final engine = richSceneEngine();
          final app = await pumpWorkflow(
            tester,
            engine,
            section: AppSection.profiles,
            size: size,
          );
          app.localePreference = locale;
          await confirmRichScenes(engine, app);
          await tester.pumpWidget(workflowHost(app, scale: 2.0));
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
          final create = find.byKey(const ValueKey('scenario-create'));
          await tester.ensureVisible(create);
          await tester.pumpAndSettle();
          await tester.tap(create);
          await tester.pumpAndSettle();
          expect(find.byType(ScenarioEditorScreen), findsOneWidget);
          expect(tester.takeException(), isNull);
        },
      );
    }
  }
}
