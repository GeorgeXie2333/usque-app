import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/app.dart';
import 'package:usque/core/user_facing_errors.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/models/scenarios.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/widgets/common.dart' show WarningBanner;

import 'app_test.dart' show FakeEngineClient, advanceToOnboardingIdentity;

/// One request that reached the Engine's import surface. The bytes are copied
/// at call time because the controller's caller wipes the file afterwards.
class _ImportCall {
  _ImportCall(this.kind, this.bytes, this.teamName);

  final String kind;
  final List<int> bytes;
  final String? teamName;
}

class _ImportEngine extends FakeEngineClient
    implements IdentityConfigurationClient {
  _ImportEngine({this.importCapability = true, this.scenes = false});

  final bool importCapability;

  /// Whether the Engine offers scenes, where a Consumer file's pair is saved.
  final bool scenes;
  IdentityConfigurationFile? nextPick;
  Object? pickError;
  int pickCalls = 0;
  final List<_ImportCall> imports = <_ImportCall>[];
  final List<String> exported = <String>[];
  final Set<String> missingIdentities = <String>{};

  /// Whether a Consumer import saves a scene, as the Engine does for a file
  /// with a custom pair and room in the library.
  bool savesScene = false;
  final List<Map<String, Object?>> sceneLibrary = <Map<String, Object?>>[];
  int sceneLists = 0;

  @override
  Future<EngineCapabilities?> getCapabilities() async => EngineCapabilities(
    networkSettingsApplication: true,
    maxMasqueConnections: 8,
    l4MasqueConnections: true,
    tlsFingerprints: TlsFingerprint.values,
    automaticEndpoints: true,
    warpConfigImport: importCapability,
    connectionScenarios: scenes,
  );

  @override
  Future<Map<String, Object?>> scenarioCommand(
    Map<String, Object?> command,
  ) async {
    if (!scenes || command['action'] != 'list') {
      return super.scenarioCommand(command);
    }
    sceneLists++;
    return <String, Object?>{
      'scenarios': List<Object?>.of(sceneLibrary),
      'catalogue_revision': 'library-${sceneLibrary.length}',
      'source_epoch': 'epoch',
      'observation_session_id': null,
    };
  }

  Map<String, Object?> scene(String id, String name, {String? account}) =>
      <String, Object?>{
        'id': id,
        'name': name,
        'revision': 'r-$id',
        'bound_account_id': account,
        'settings': ScenarioSettings.fromProfile(
          UsqueProfile.defaultProfile(),
        ).toMap(),
      };

  @override
  Future<ProfileCatalog> importLegacyProfiles(
    List<UsqueProfile> profiles,
    String activeProfileId,
  ) async {
    final base = await super.importLegacyProfiles(profiles, activeProfileId);
    return ProfileCatalog(
      profiles: base.profiles,
      activeProfileId: base.activeProfileId,
      identityStates: <String, ProfileIdentityState>{
        for (final entry in base.identityStates.entries)
          entry.key: missingIdentities.contains(entry.key)
              ? ProfileIdentityState.missing
              : entry.value,
      },
      identityStatuses: base.identityStatuses,
    );
  }

  /// The Engine saves the file's pair as a scene bound to [profile]; the
  /// shared endpoint every account dials stays as it was.
  void _saveImportedScene(UsqueProfile profile) {
    if (!savesScene) return;
    sceneLibrary.add(
      scene(
        'imported-${sceneLibrary.length}',
        '${profile.name} · config.json',
        account: profile.id,
      ),
    );
  }

  _ImportCall _record(
    String kind,
    IdentityConfigurationFile file,
    String? teamName,
  ) {
    final call = _ImportCall(kind, List<int>.of(file.bytes), teamName);
    imports.add(call);
    return call;
  }

  @override
  Future<IdentityConfigurationFile?> pickIdentityConfiguration() async {
    pickCalls++;
    final error = pickError;
    if (error != null) throw error;
    final picked = nextPick;
    nextPick = null;
    return picked;
  }

  @override
  Future<InitialIdentityState> initializeIdentityFromConfiguration(
    UsqueProfile profile, {
    required String operationId,
    required IdentityConfigurationFile file,
    String? teamName,
  }) async {
    _record('initialize', file, teamName);
    final state = await initializeIdentity(
      profile,
      operationId: operationId,
      method: IdentityProvisioningMethod.importConfig,
      teamName: teamName,
    );
    _saveImportedScene(profile);
    return state;
  }

  @override
  Future<ProfileCatalog> createProfileFromConfiguration(
    UsqueProfile profile, {
    required IdentityConfigurationFile file,
    String? teamName,
  }) async {
    _record('create', file, teamName);
    final catalog = await createProfileWithIdentity(
      profile,
      method: IdentityProvisioningMethod.importConfig,
      teamName: teamName,
    );
    _saveImportedScene(profile);
    return ProfileCatalog(
      profiles: List<UsqueProfile>.unmodifiable(storedProfiles),
      activeProfileId: catalog.activeProfileId,
      identityStates: catalog.identityStates,
      identityStatuses: catalog.identityStatuses,
    );
  }

  @override
  Future<void> provisionIdentityFromConfiguration(
    UsqueProfile profile, {
    required IdentityConfigurationFile file,
    String? teamName,
  }) async {
    _record('provision', file, teamName);
    await provisionIdentity(
      profile,
      method: IdentityProvisioningMethod.importConfig,
      teamName: teamName,
    );
    missingIdentities.remove(profile.id);
    _saveImportedScene(profile);
  }

  @override
  Future<String?> exportWarpSecret(String profileId) async {
    exported.add(profileId);
    return 'config.json';
  }
}

IdentityConfigurationFile _file([String body = '{"id":"device"}']) =>
    IdentityConfigurationFile(
      name: 'config.json',
      bytes: Uint8List.fromList(utf8.encode(body)),
    );

Future<AppController> _controller(
  _ImportEngine engine, {
  bool onboardingComplete = true,
}) async {
  SharedPreferences.setMockInitialValues(<String, Object>{
    if (onboardingComplete) 'onboarding_complete': true,
  });
  final controller = AppController(engine);
  await controller.initialize();
  controller.engineCapabilities = await engine.getCapabilities();
  addTearDown(controller.dispose);
  return controller;
}

void main() {
  group('controller', () {
    test('import needs both the client surface and the capability', () async {
      final supported = await _controller(_ImportEngine());
      expect(supported.supportsConfigImport, isTrue);

      final withoutCapability = await _controller(
        _ImportEngine(importCapability: false),
      );
      expect(withoutCapability.supportsConfigImport, isFalse);

      SharedPreferences.setMockInitialValues(<String, Object>{});
      final plain = AppController(FakeEngineClient());
      addTearDown(plain.dispose);
      await plain.initialize();
      expect(plain.supportsConfigImport, isFalse);
      expect(
        () => plain.pickIdentityConfiguration(),
        throwsA(
          isA<EngineException>().having(
            (error) => error.code,
            'code',
            'IMPORT_UNAVAILABLE',
          ),
        ),
      );
    });

    test(
      'first-run import sends the file once and keeps the shared endpoint',
      () async {
        final engine = _ImportEngine()..savesScene = true;
        final controller = await _controller(engine, onboardingComplete: false);
        await controller.setOnboardingTermsAccepted(true);
        final shared = controller.sharedNetwork;
        final file = _file('{"id":"first-run"}');

        expect(
          await controller.finishOnboarding(
            method: IdentityProvisioningMethod.importConfig,
            configuration: file,
          ),
          isTrue,
        );

        expect(engine.imports, hasLength(1));
        expect(engine.imports.single.kind, 'initialize');
        expect(utf8.decode(engine.imports.single.bytes), '{"id":"first-run"}');
        expect(
          engine.lastProvisioningMethod,
          IdentityProvisioningMethod.importConfig,
        );
        expect(controller.onboardingComplete, isTrue);
        // The file's pair went into a scene; the shared endpoint is unchanged.
        expect(controller.sharedNetwork.endpointIpv4, shared.endpointIpv4);
        expect(controller.sharedNetwork.endpointIpv6, shared.endpointIpv6);
      },
    );

    test(
      'an unusable file never reaches the Engine or changes setup',
      () async {
        final engine = _ImportEngine();
        final controller = await _controller(engine, onboardingComplete: false);
        await controller.setOnboardingTermsAccepted(true);

        expect(
          await controller.finishOnboarding(
            method: IdentityProvisioningMethod.importConfig,
            configuration: IdentityConfigurationFile.failed(
              name: 'big.json',
              errorCode: 'IMPORT_CONFIG_TOO_LARGE',
            ),
          ),
          isFalse,
        );
        expect(
          controller.lastError,
          controller.strings.get('cfg_err_too_large'),
        );
        expect(
          await controller.finishOnboarding(
            method: IdentityProvisioningMethod.importConfig,
          ),
          isFalse,
        );
        expect(
          controller.lastError,
          controller.strings.get('cfg_err_file_required'),
        );
        expect(engine.imports, isEmpty);
        expect(controller.onboardingComplete, isFalse);
        expect(controller.onboardingPhase, OnboardingPhase.idle);
      },
    );

    test('import is refused when the Engine does not offer it', () async {
      final engine = _ImportEngine(importCapability: false);
      final controller = await _controller(engine);

      expect(
        await controller.createProfileWithIdentity(
          'Work',
          method: IdentityProvisioningMethod.importConfig,
          configuration: _file(),
        ),
        isFalse,
      );
      expect(
        controller.lastError,
        controller.strings.get('cfg_err_unavailable'),
      );
      expect(engine.imports, isEmpty);
    });

    test(
      'a new account imported from a file names the scene it saved',
      () async {
        final engine = _ImportEngine(scenes: true)..savesScene = true;
        final controller = await _controller(engine);
        final shared = controller.sharedNetwork;
        final endpoints = controller.profiles
            .map((profile) => profile.endpointIpv4)
            .toList();

        expect(
          await controller.createProfileWithIdentity(
            'Imported',
            method: IdentityProvisioningMethod.importConfig,
            configuration: _file(),
          ),
          isTrue,
        );

        expect(engine.imports.single.kind, 'create');
        expect(controller.profiles.last.name, 'Imported');
        // No account's endpoint moved.
        expect(controller.sharedNetwork.endpointIpv4, shared.endpointIpv4);
        expect(
          controller.profiles.take(endpoints.length).map((p) => p.endpointIpv4),
          endpoints,
        );
        expect(
          controller.lastNotice,
          controller.strings
              .get('cfg_scene_saved')
              .replaceAll('{scene}', 'Imported · config.json'),
        );
      },
    );

    test(
      'no scene notice when the import saved none or scenes are off',
      () async {
        // A file without a custom pair saves no scene.
        final engine = _ImportEngine(scenes: true);
        final controller = await _controller(engine);
        expect(
          await controller.createProfileWithIdentity(
            'Imported',
            method: IdentityProvisioningMethod.importConfig,
            configuration: _file(),
          ),
          isTrue,
        );
        expect(controller.lastNotice, isNull);

        // An Engine without scenes is never asked about them.
        final plain = _ImportEngine()..savesScene = true;
        final withoutScenes = await _controller(plain);
        expect(
          await withoutScenes.createProfileWithIdentity(
            'Imported',
            method: IdentityProvisioningMethod.importConfig,
            configuration: _file(),
          ),
          isTrue,
        );
        expect(withoutScenes.lastNotice, isNull);
        expect(plain.sceneLists, 0);
      },
    );

    test('a full scene library is reported before the import', () async {
      final engine = _ImportEngine(scenes: true);
      for (var index = 0; index < kMaxScenarios; index++) {
        engine.sceneLibrary.add(engine.scene('scene-$index', 'Scene $index'));
      }
      final controller = await _controller(engine);
      await controller.scenarios.refresh();
      expect(controller.importSceneLibraryFull, isTrue);

      engine.sceneLibrary.removeLast();
      await controller.scenarios.refresh();
      expect(controller.importSceneLibraryFull, isFalse);
    });

    test(
      'a Zero Trust file carries the organization, never a callback',
      () async {
        final engine = _ImportEngine();
        final controller = await _controller(engine);

        expect(
          await controller.createProfileWithIdentity(
            'Work',
            method: IdentityProvisioningMethod.importConfig,
            teamName: 'example-team',
            configuration: _file(),
          ),
          isTrue,
        );

        expect(engine.imports.single.teamName, 'example-team');
        expect(engine.lastZeroTrustCallback, isNull);
      },
    );

    test(
      'repairing an identity from a file announces only its new scene',
      () async {
        final engine = _ImportEngine(scenes: true)
          ..savesScene = true
          ..missingIdentities.add(UsqueProfile.defaultProfileId);
        // A scene the account already had is not the one the import saved.
        engine.sceneLibrary.add(
          engine.scene(
            'existing',
            'Existing',
            account: UsqueProfile.defaultProfileId,
          ),
        );
        final controller = await _controller(engine);
        final shared = controller.sharedNetwork;
        expect(
          controller.identityState(UsqueProfile.defaultProfileId),
          ProfileIdentityState.missing,
        );

        expect(
          await controller.provisionProfileIdentity(
            controller.activeProfile,
            method: IdentityProvisioningMethod.importConfig,
            configuration: _file(),
          ),
          isTrue,
        );

        expect(engine.imports.single.kind, 'provision');
        expect(
          controller.identityState(UsqueProfile.defaultProfileId),
          ProfileIdentityState.ready,
        );
        expect(controller.sharedNetwork.endpointIpv4, shared.endpointIpv4);
        expect(controller.activeProfile.endpointIpv4, shared.endpointIpv4);
        final saved = engine.sceneLibrary.last['name']! as String;
        expect(
          controller.lastNotice,
          controller.strings
              .get('cfg_scene_saved')
              .replaceAll('{scene}', saved),
        );
      },
    );

    test('Engine failures reach the user as fixed localized text', () async {
      const cases = <String, String>{
        'IMPORT_CONFIG_INVALID': 'cfg_err_invalid',
        'IMPORT_ZERO_TRUST_TEAM_REQUIRED': 'cfg_err_team_required',
        'IMPORT_ZERO_TRUST_ENDPOINT_REQUIRED': 'cfg_err_zero_trust_endpoint',
        'IMPORT_CREDENTIALS_REJECTED': 'cfg_err_rejected',
        'IMPORT_IDENTITY_EXISTS': 'cfg_err_exists',
        'IDENTITY_PROVIDER_CHANGE_UNSUPPORTED': 'cfg_err_provider_mismatch',
        'ZERO_TRUST_TEAM_INVALID': 'zero_trust_team_invalid',
      };
      for (final entry in cases.entries) {
        final controller = await _controller(_FailingImportEngine(entry.key));
        expect(
          await controller.createProfileWithIdentity(
            'Failing',
            method: IdentityProvisioningMethod.importConfig,
            configuration: _file(),
          ),
          isFalse,
          reason: entry.key,
        );
        expect(
          controller.lastError,
          controller.strings.get(entry.value),
          reason: entry.key,
        );
        // The message never echoes backend text.
        expect(controller.lastError, isNot(contains('secret detail')));
      }
    });

    test('only an import names the account type of a file', () async {
      final controller = await _controller(_ImportEngine());
      // The same refusal from any other path does not mention a file.
      expect(
        userFacingFailure(
          controller.strings,
          code: 'IDENTITY_PROVIDER_CHANGE_UNSUPPORTED',
        ),
        controller.strings.get('identity_provider_change_unsupported'),
      );
      expect(
        userFacingFailure(controller.strings, code: 'IMPORT_PROVIDER_MISMATCH'),
        controller.strings.get('cfg_err_provider_mismatch'),
      );

      // A repair import gets the file wording as well.
      final failing = await _controller(
        _FailingImportEngine('IDENTITY_PROVIDER_CHANGE_UNSUPPORTED'),
      );
      expect(
        await failing.provisionProfileIdentity(
          failing.activeProfile,
          method: IdentityProvisioningMethod.importConfig,
          configuration: _file(),
        ),
        isFalse,
      );
      expect(
        failing.lastError,
        failing.strings.get('cfg_err_provider_mismatch'),
      );
    });
  });

  group('picker file', () {
    test('wipes its bytes and refuses to be read afterwards', () {
      final bytes = Uint8List.fromList(utf8.encode('secret'));
      final file = IdentityConfigurationFile(name: 'config.json', bytes: bytes);
      expect(file.isUsable, isTrue);
      file.wipe();
      expect(bytes, everyElement(0));
      expect(file.isUsable, isFalse);
      expect(() => file.bytes, throwsStateError);
      file.wipe();
    });

    test('a failed pick carries a code and no bytes', () {
      final file = IdentityConfigurationFile.failed(
        name: 'config.json',
        errorCode: 'IMPORT_FILE_READ_FAILED',
      );
      expect(file.isUsable, isFalse);
      expect(file.errorCode, 'IMPORT_FILE_READ_FAILED');
      expect(() => file.bytes, throwsStateError);
    });
  });

  group('new account dialog', () {
    Future<void> openNewAccount(
      WidgetTester tester,
      _ImportEngine engine,
    ) async {
      tester.view.devicePixelRatio = 1;
      tester.view.physicalSize = const Size(1280, 1000);
      addTearDown(tester.view.resetDevicePixelRatio);
      addTearDown(tester.view.resetPhysicalSize);
      SharedPreferences.setMockInitialValues(<String, Object>{
        'onboarding_complete': true,
      });
      await tester.pumpWidget(UsqueBootstrap(engine: engine));
      await tester.pumpAndSettle();
      await tester.tap(
        find.descendant(
          of: find.byType(NavigationRail),
          matching: find.text('Profiles'),
        ),
      );
      await tester.pumpAndSettle();
      // With scenes, accounts live on their own page.
      if (find.text('Manage accounts').evaluate().isNotEmpty) {
        await tester.tap(find.text('Manage accounts'));
        await tester.pumpAndSettle();
      }
      await tester.tap(find.text('Add account'));
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(TextField), 'Imported');
      await tester.tap(find.text('Continue'));
      await tester.pumpAndSettle();
    }

    testWidgets('the small dialog reveals the full required field on reentry', (
      tester,
    ) async {
      await openNewAccount(tester, _ImportEngine());
      tester.view.physicalSize = const Size(640, 480);
      await tester.pumpAndSettle();
      final method = find.text('Use a WARP License Key');
      await tester.ensureVisible(method);
      await tester.tap(method);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Back'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Continue'));
      await tester.pumpAndSettle();
      final field = find.byType(TextField);
      expect(field.hitTestable(), findsOneWidget);
      await tester.tap(find.text('Create'));
      await tester.pumpAndSettle();
      final error = find.text('Required');
      final viewport = find
          .ancestor(of: field, matching: find.byType(SingleChildScrollView))
          .first;
      expect(error.hitTestable(), findsOneWidget);
      expect(
        tester.getBottomLeft(error).dy,
        lessThanOrEqualTo(tester.getBottomLeft(viewport).dy),
      );
      expect(
        tester.getTopLeft(field).dy,
        greaterThanOrEqualTo(tester.getTopLeft(viewport).dy),
      );
      expect(tester.takeException(), isNull);
    });

    testWidgets('warns before importing into a full scene library', (
      tester,
    ) async {
      final engine = _ImportEngine(scenes: true);
      for (var index = 0; index < kMaxScenarios; index++) {
        engine.sceneLibrary.add(engine.scene('scene-$index', 'Scene $index'));
      }
      await openNewAccount(tester, engine);

      await tester.tap(find.text('Import config.json'));
      await tester.pumpAndSettle();
      expect(find.textContaining('The scene library is full'), findsOneWidget);

      // An organization file saves no scene, so the warning does not apply.
      await tester.tap(find.byType(Switch));
      await tester.pumpAndSettle();
      expect(find.textContaining('The scene library is full'), findsNothing);
    });

    testWidgets('offers the import only when the Engine supports it', (
      tester,
    ) async {
      await openNewAccount(tester, _ImportEngine(importCapability: false));
      expect(find.text('Import config.json'), findsNothing);
      expect(find.text('Cloudflare Zero Trust'), findsOneWidget);
    });

    testWidgets('chooses a file and creates a WARP account from it', (
      tester,
    ) async {
      final engine = _ImportEngine()..nextPick = _file('{"id":"picked"}');
      await openNewAccount(tester, engine);

      await tester.tap(find.text('Import config.json'));
      await tester.pumpAndSettle();
      expect(find.text('No file chosen.'), findsOneWidget);
      // The endpoint consequence is always visible before choosing.
      expect(
        find.textContaining('saved as a new scene bound to this account'),
        findsOneWidget,
      );
      await tester.tap(find.text('Create'));
      await tester.pumpAndSettle();
      expect(engine.imports, isEmpty);
      expect(find.text('Choose a config.json first.'), findsOneWidget);

      await tester.tap(find.text('Choose config.json…'));
      await tester.pumpAndSettle();
      expect(engine.pickCalls, 1);
      expect(find.text('Selected file: config.json'), findsOneWidget);
      // A file name only, never a directory.
      expect(find.textContaining('/'), findsNothing);

      await tester.tap(find.text('Create'));
      await tester.pumpAndSettle();

      expect(engine.imports.single.kind, 'create');
      expect(utf8.decode(engine.imports.single.bytes), '{"id":"picked"}');
      expect(engine.imports.single.teamName, isNull);
      expect(find.text('Import config.json'), findsNothing);
      expect(tester.takeException(), isNull);
    });

    testWidgets('an organization file needs a valid team name', (tester) async {
      final engine = _ImportEngine()..nextPick = _file();
      await openNewAccount(tester, engine);

      await tester.tap(find.text('Import config.json'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Choose config.json…'));
      await tester.pumpAndSettle();
      expect(
        find.widgetWithText(TextField, 'Organization team name'),
        findsNothing,
      );

      await tester.tap(find.byType(Switch));
      await tester.pumpAndSettle();
      expect(
        find.textContaining('without checking that they belong to Cloudflare'),
        findsOneWidget,
      );
      await tester.tap(find.text('Create'));
      await tester.pumpAndSettle();
      expect(engine.imports, isEmpty);

      await tester.enterText(
        find.widgetWithText(TextField, 'Organization team name'),
        'Example-Team',
      );
      await tester.tap(find.text('Create'));
      await tester.pumpAndSettle();

      expect(engine.imports.single.teamName, 'example-team');
      expect(tester.takeException(), isNull);
    });

    testWidgets('a failed pick shows a fixed message and keeps the dialog', (
      tester,
    ) async {
      final engine = _ImportEngine()
        ..pickError = const EngineException(
          'IMPORT_FILE_UNAVAILABLE',
          '/home/someone/private/path',
        );
      await openNewAccount(tester, engine);

      await tester.tap(find.text('Import config.json'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Choose config.json…'));
      await tester.pumpAndSettle();

      expect(
        find.text('The file picker is unavailable or already open.'),
        findsOneWidget,
      );
      expect(find.textContaining('/home/someone'), findsNothing);
      expect(find.text('No file chosen.'), findsOneWidget);
    });

    testWidgets('an oversized pick is reported without being submitted', (
      tester,
    ) async {
      final engine = _ImportEngine()
        ..nextPick = IdentityConfigurationFile.failed(
          name: 'huge.json',
          errorCode: 'IMPORT_CONFIG_TOO_LARGE',
        );
      await openNewAccount(tester, engine);

      await tester.tap(find.text('Import config.json'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Choose config.json…'));
      await tester.pumpAndSettle();

      expect(
        find.text(
          'The file is too large to be a config.json (the limit is 32 KiB).',
        ),
        findsOneWidget,
      );
      await tester.tap(find.text('Create'));
      await tester.pumpAndSettle();
      expect(engine.imports, isEmpty);
    });

    testWidgets('a refused import keeps the file for another attempt', (
      tester,
    ) async {
      final engine = _ImportEngine()
        ..nextPick = _file()
        ..failProfileIdentityCreation = true;
      await openNewAccount(tester, engine);

      await tester.tap(find.text('Import config.json'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Choose config.json…'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Create'));
      await tester.pumpAndSettle();

      // The Engine saw the request and refused it; the dialog stays open with
      // the same file so the user can fix a setting and try again.
      expect(engine.imports, hasLength(1));
      expect(find.text('Selected file: config.json'), findsOneWidget);
      expect(find.text('Create'), findsOneWidget);
      engine.failProfileIdentityCreation = false;
      await tester.tap(find.text('Create'));
      await tester.pumpAndSettle();
      expect(engine.imports, hasLength(2));
      expect(utf8.decode(engine.imports.last.bytes), '{"id":"device"}');
      expect(find.text('Import config.json'), findsNothing);
    });
  });

  group('repair dialog', () {
    Future<void> openRepair(
      WidgetTester tester,
      _ImportEngine engine,
      String profileId,
    ) async {
      tester.view.devicePixelRatio = 1;
      tester.view.physicalSize = const Size(1280, 1000);
      addTearDown(tester.view.resetDevicePixelRatio);
      addTearDown(tester.view.resetPhysicalSize);
      SharedPreferences.setMockInitialValues(<String, Object>{
        'onboarding_complete': true,
      });
      await tester.pumpWidget(UsqueBootstrap(engine: engine));
      await tester.pumpAndSettle();
      await tester.tap(
        find.descendant(
          of: find.byType(NavigationRail),
          matching: find.text('Profiles'),
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(ValueKey('profile-menu-$profileId')));
      await tester.pumpAndSettle();
      await tester.tap(
        find.byKey(ValueKey('profile-menu-identity-$profileId')),
      );
      await tester.pumpAndSettle();
    }

    testWidgets('a Consumer account is repaired without a Zero Trust choice', (
      tester,
    ) async {
      final engine = _ImportEngine()
        ..missingIdentities.add(UsqueProfile.defaultProfileId)
        ..nextPick = _file();
      await openRepair(tester, engine, UsqueProfile.defaultProfileId);

      expect(find.text('Cloudflare Zero Trust'), findsNothing);
      expect(find.text('Import config.json'), findsOneWidget);
      await tester.tap(find.text('Import config.json'));
      await tester.pumpAndSettle();
      // The account type is fixed by the account, so there is no switch.
      expect(find.byType(Switch), findsNothing);
      await tester.tap(find.text('Choose config.json…'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Save'));
      await tester.pumpAndSettle();

      expect(engine.imports.single.kind, 'provision');
      expect(engine.imports.single.teamName, isNull);
    });

    testWidgets('a Zero Trust account keeps its organization on import', (
      tester,
    ) async {
      final engine = _ImportEngine();
      final id = UsqueProfile.defaultProfileId;
      engine
        ..missingIdentities.add(id)
        ..storedIdentityStatuses = <String, ProfileIdentityStatus>{
          id: const ProfileIdentityStatus(
            state: ProfileIdentityState.missing,
            licenseState: LicenseState.notApplicable,
            accountType: 'Zero Trust',
            provider: IdentityProvider.zeroTrust,
            organization: 'example-team',
          ),
        }
        ..nextPick = _file();
      await openRepair(tester, engine, id);

      expect(find.text('Sign in again'), findsOneWidget);
      expect(find.text('Create a free WARP account'), findsNothing);
      await tester.tap(find.text('Import config.json'));
      await tester.pumpAndSettle();
      final team = tester.widget<TextField>(
        find.widgetWithText(TextField, 'Organization team name'),
      );
      expect(team.controller!.text, 'example-team');
      expect(team.readOnly, isTrue);
      expect(find.byType(Switch), findsNothing);
      await tester.tap(find.text('Choose config.json…'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Save'));
      await tester.pumpAndSettle();

      expect(engine.imports.single.kind, 'provision');
      expect(engine.imports.single.teamName, 'example-team');
    });

    testWidgets('without import support the Zero Trust repair is unchanged', (
      tester,
    ) async {
      final engine = _ImportEngine(importCapability: false);
      final id = UsqueProfile.defaultProfileId;
      engine
        ..missingIdentities.add(id)
        ..storedIdentityStatuses = <String, ProfileIdentityStatus>{
          id: const ProfileIdentityStatus(
            state: ProfileIdentityState.missing,
            licenseState: LicenseState.notApplicable,
            accountType: 'Zero Trust',
            provider: IdentityProvider.zeroTrust,
            organization: 'example-team',
          ),
        };
      await openRepair(tester, engine, id);

      expect(find.text('Import config.json'), findsNothing);
      expect(find.text('Sign in again'), findsNothing);
      expect(find.text('Cloudflare Zero Trust'), findsOneWidget);
    });

    testWidgets(
      'a Zero Trust account without its organization offers no import',
      (tester) async {
        final engine = _ImportEngine();
        final id = UsqueProfile.defaultProfileId;
        engine
          ..missingIdentities.add(id)
          ..storedIdentityStatuses = <String, ProfileIdentityStatus>{
            id: const ProfileIdentityStatus(
              state: ProfileIdentityState.missing,
              licenseState: LicenseState.notApplicable,
              accountType: 'Zero Trust',
              provider: IdentityProvider.zeroTrust,
            ),
          };
        await openRepair(tester, engine, id);

        // An imported file could not be checked against the organization, so
        // the dialog explains the missing record instead of offering a file.
        expect(find.text('Import config.json'), findsNothing);
        expect(find.text('Sign in again'), findsNothing);
        expect(find.text('Cloudflare Zero Trust'), findsOneWidget);
        expect(
          find.textContaining('The saved organization details are incomplete'),
          findsOneWidget,
        );
        expect(engine.pickCalls, 0);
      },
    );
  });

  group('export', () {
    Future<void> openIdentity(WidgetTester tester, _ImportEngine engine) async {
      tester.view.devicePixelRatio = 1;
      tester.view.physicalSize = const Size(1280, 1000);
      addTearDown(tester.view.resetDevicePixelRatio);
      addTearDown(tester.view.resetPhysicalSize);
      SharedPreferences.setMockInitialValues(<String, Object>{
        'onboarding_complete': true,
      });
      await tester.pumpWidget(UsqueBootstrap(engine: engine));
      await tester.pumpAndSettle();
      await tester.tap(
        find.descendant(
          of: find.byType(NavigationRail),
          matching: find.text('Profiles'),
        ),
      );
      await tester.pumpAndSettle();
      const id = UsqueProfile.defaultProfileId;
      await tester.tap(find.byKey(const ValueKey('profile-menu-$id')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('profile-menu-identity-$id')));
      await tester.pumpAndSettle();
    }

    testWidgets('asks before writing secrets for a Consumer account', (
      tester,
    ) async {
      final engine = _ImportEngine();
      await openIdentity(tester, engine);

      await tester.tap(find.byKey(const ValueKey('config-export')));
      await tester.pumpAndSettle();
      expect(find.text('Export config.json?'), findsOneWidget);
      expect(
        find.textContaining('private key and access token'),
        findsOneWidget,
      );
      await tester.tap(find.text('Cancel'));
      await tester.pumpAndSettle();
      expect(engine.exported, isEmpty);

      await tester.tap(find.byKey(const ValueKey('config-export')));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('config-export-confirm')));
      await tester.pumpAndSettle();
      expect(engine.exported, const <String>[UsqueProfile.defaultProfileId]);
    });

    testWidgets('a Zero Trust account can export too, with its own warning', (
      tester,
    ) async {
      final engine = _ImportEngine()
        ..storedIdentityStatuses = <String, ProfileIdentityStatus>{
          UsqueProfile.defaultProfileId: const ProfileIdentityStatus(
            state: ProfileIdentityState.ready,
            licenseState: LicenseState.notApplicable,
            accountType: 'Zero Trust',
            provider: IdentityProvider.zeroTrust,
            organization: 'example-team',
          ),
        };
      await openIdentity(tester, engine);

      await tester.tap(find.byKey(const ValueKey('config-export')));
      await tester.pumpAndSettle();
      expect(
        find.textContaining('organization-issued credentials'),
        findsOneWidget,
      );
      expect(
        find.textContaining('ask your administrator to remove the device'),
        findsOneWidget,
      );
      await tester.tap(find.byKey(const ValueKey('config-export-confirm')));
      await tester.pumpAndSettle();
      expect(engine.exported, hasLength(1));
    });

    testWidgets('a Zero Trust account hides export on an older Engine', (
      tester,
    ) async {
      final engine = _ImportEngine(importCapability: false)
        ..storedIdentityStatuses = <String, ProfileIdentityStatus>{
          UsqueProfile.defaultProfileId: const ProfileIdentityStatus(
            state: ProfileIdentityState.ready,
            licenseState: LicenseState.notApplicable,
            accountType: 'Zero Trust',
            provider: IdentityProvider.zeroTrust,
            organization: 'example-team',
          ),
        };
      await openIdentity(tester, engine);

      expect(find.byKey(const ValueKey('config-export')), findsNothing);
    });

    testWidgets('a Consumer account on an older Engine exports directly', (
      tester,
    ) async {
      final engine = _ImportEngine(importCapability: false);
      await openIdentity(tester, engine);

      // That Engine writes its own secret file, which the config.json warning
      // does not describe.
      await tester.tap(find.byKey(const ValueKey('config-export')));
      await tester.pumpAndSettle();
      expect(find.text('Export config.json?'), findsNothing);
      expect(engine.exported, const <String>[UsqueProfile.defaultProfileId]);
    });
  });

  group('onboarding', () {
    testWidgets(
      'new license and failed import are visible above the pinned footer',
      (tester) async {
        tester.view.devicePixelRatio = 1;
        tester.view.physicalSize = const Size(1040, 720);
        addTearDown(tester.view.resetDevicePixelRatio);
        addTearDown(tester.view.resetPhysicalSize);
        SharedPreferences.setMockInitialValues(<String, Object>{});
        final engine = _FailingImportEngine('IMPORT_CONFIG_INVALID')
          ..nextPick = _file();
        await tester.pumpWidget(UsqueBootstrap(engine: engine));
        await tester.pumpAndSettle();
        await advanceToOnboardingIdentity(tester);
        await tester.tap(find.text('Use a WARP License Key'));
        await tester.pumpAndSettle();
        final field = find.byType(TextField);
        final finish = find.widgetWithText(FilledButton, 'Finish setup');
        expect(field.hitTestable(), findsOneWidget);
        expect(
          tester
              .widget<EditableText>(find.byType(EditableText))
              .focusNode
              .hasFocus,
          isTrue,
        );
        expect(
          tester.getBottomLeft(field).dy,
          lessThan(tester.getTopLeft(finish).dy),
        );
        final method = find.text('Import config.json');
        await tester.ensureVisible(method);
        await tester.tap(method);
        await tester.pumpAndSettle();
        final choose = find.text('Choose config.json…');
        await tester.ensureVisible(choose);
        await tester.tap(choose);
        await tester.pumpAndSettle();
        await tester.tap(finish);
        await tester.pumpAndSettle();
        final banner = find.byType(WarningBanner);
        expect(find.text('Setup could not be completed'), findsOneWidget);
        expect(
          tester.getBottomLeft(banner).dy,
          lessThan(tester.getTopLeft(finish).dy),
        );
        expect(find.textContaining('secret detail'), findsNothing);
        expect(tester.takeException(), isNull);
      },
    );

    testWidgets('finishes setup from a chosen file', (tester) async {
      tester.view.devicePixelRatio = 1;
      tester.view.physicalSize = const Size(1280, 1000);
      addTearDown(tester.view.resetDevicePixelRatio);
      addTearDown(tester.view.resetPhysicalSize);
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final engine = _ImportEngine()..nextPick = _file('{"id":"onboarding"}');
      await tester.pumpWidget(UsqueBootstrap(engine: engine));
      await tester.pumpAndSettle();
      await advanceToOnboardingIdentity(tester);

      await tester.tap(find.text('Import config.json'));
      await tester.pumpAndSettle();
      FilledButton finish() => tester.widget<FilledButton>(
        find.widgetWithText(FilledButton, 'Finish setup'),
      );
      expect(finish().onPressed, isNull);

      await tester.tap(find.text('Choose config.json…'));
      await tester.pumpAndSettle();
      expect(finish().onPressed, isNotNull);
      await tester.tap(find.text('Finish setup'));
      await tester.pumpAndSettle();

      expect(engine.imports.single.kind, 'initialize');
      expect(utf8.decode(engine.imports.single.bytes), '{"id":"onboarding"}');
      expect(find.text('Home'), findsWidgets);
      final preferences = await SharedPreferences.getInstance();
      expect(preferences.getBool('onboarding_complete'), isTrue);
      expect(tester.takeException(), isNull);
    });

    testWidgets('switching away from import discards the chosen file', (
      tester,
    ) async {
      tester.view.devicePixelRatio = 1;
      tester.view.physicalSize = const Size(1280, 1000);
      addTearDown(tester.view.resetDevicePixelRatio);
      addTearDown(tester.view.resetPhysicalSize);
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final bytes = Uint8List.fromList(utf8.encode('{"id":"discarded"}'));
      final engine = _ImportEngine()
        ..nextPick = IdentityConfigurationFile(
          name: 'config.json',
          bytes: bytes,
        );
      await tester.pumpWidget(UsqueBootstrap(engine: engine));
      await tester.pumpAndSettle();
      await advanceToOnboardingIdentity(tester);

      await tester.tap(find.text('Import config.json'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Choose config.json…'));
      await tester.pumpAndSettle();
      expect(find.text('Selected file: config.json'), findsOneWidget);

      await tester.tap(find.text('Create a free WARP account'));
      await tester.pumpAndSettle();

      expect(bytes, everyElement(0));
      expect(engine.imports, isEmpty);
    });
  });
}

/// An Engine whose import always fails with one structured code. The message
/// carries text that must never be shown.
class _FailingImportEngine extends _ImportEngine {
  _FailingImportEngine(this.code);

  final String code;

  @override
  Future<InitialIdentityState> initializeIdentityFromConfiguration(
    UsqueProfile profile, {
    required String operationId,
    required IdentityConfigurationFile file,
    String? teamName,
  }) async => throw EngineException(code, 'secret detail from the backend');

  @override
  Future<ProfileCatalog> createProfileFromConfiguration(
    UsqueProfile profile, {
    required IdentityConfigurationFile file,
    String? teamName,
  }) async => throw EngineException(code, 'secret detail from the backend');

  @override
  Future<void> provisionIdentityFromConfiguration(
    UsqueProfile profile, {
    required IdentityConfigurationFile file,
    String? teamName,
  }) async => throw EngineException(code, 'secret detail from the backend');
}
