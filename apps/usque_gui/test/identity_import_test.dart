import 'dart:convert';
import 'dart:typed_data';

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/app.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/state/app_controller.dart';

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
  _ImportEngine({this.importCapability = true});

  final bool importCapability;
  IdentityConfigurationFile? nextPick;
  Object? pickError;
  int pickCalls = 0;
  final List<_ImportCall> imports = <_ImportCall>[];
  final List<String> exported = <String>[];
  final Set<String> missingIdentities = <String>{};

  /// The shared endpoint a Consumer import leaves behind, as the Engine would
  /// report it in the catalog.
  UsqueProfile? importedShared;

  @override
  Future<EngineCapabilities?> getCapabilities() async => EngineCapabilities(
    networkSettingsApplication: true,
    maxMasqueConnections: 8,
    l4MasqueConnections: true,
    tlsFingerprints: TlsFingerprint.values,
    automaticEndpoints: true,
    warpConfigImport: importCapability,
  );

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
      sharedNetwork: importedShared,
    );
  }

  void _applyImportedEndpoint() {
    final shared = importedShared;
    if (shared == null) return;
    storedProfiles = storedProfiles
        .map(
          (profile) =>
              storedIdentityStatuses[profile.id]?.provider ==
                  IdentityProvider.zeroTrust
              ? profile
              : profile.copyWith(
                  endpointIpv4: shared.endpointIpv4,
                  endpointIpv6: shared.endpointIpv6,
                ),
        )
        .toList(growable: false);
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
    _applyImportedEndpoint();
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
    _applyImportedEndpoint();
    return ProfileCatalog(
      profiles: List<UsqueProfile>.unmodifiable(storedProfiles),
      activeProfileId: catalog.activeProfileId,
      identityStates: catalog.identityStates,
      identityStatuses: catalog.identityStatuses,
      sharedNetwork: importedShared,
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
    _applyImportedEndpoint();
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

UsqueProfile _importedNetwork() => UsqueProfile.defaultProfile().copyWith(
  endpointSelection: EndpointSelection.custom,
  endpointIpv4: '192.0.2.10',
  endpointIpv6: '2001:db8::10',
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
      'first-run import sends the file once and adopts the endpoint',
      () async {
        final engine = _ImportEngine()..importedShared = _importedNetwork();
        final controller = await _controller(engine, onboardingComplete: false);
        await controller.setOnboardingTermsAccepted(true);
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
        // The file's endpoints replaced the shared endpoint in the Engine; the
        // controller must show them, not the pre-import default.
        expect(controller.sharedNetwork.endpointIpv4, '192.0.2.10');
        expect(controller.sharedNetwork.endpointIpv6, '2001:db8::10');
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
      'a new account imported from a file syncs the shared endpoint',
      () async {
        final engine = _ImportEngine()..importedShared = _importedNetwork();
        final controller = await _controller(engine);
        final before = controller.sharedNetwork.endpointIpv4;
        expect(before, isNot('192.0.2.10'));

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
        expect(controller.sharedNetwork.endpointIpv4, '192.0.2.10');
        // Every Consumer account shows the shared pair.
        expect(
          controller.profiles.map((profile) => profile.endpointIpv4).toSet(),
          <String>{'192.0.2.10'},
        );
      },
    );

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
      'repairing an identity from a file refreshes the shared endpoint',
      () async {
        final engine = _ImportEngine()
          ..importedShared = _importedNetwork()
          ..missingIdentities.add(UsqueProfile.defaultProfileId);
        final controller = await _controller(engine);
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
        expect(controller.sharedNetwork.endpointIpv4, '192.0.2.10');
        expect(controller.activeProfile.endpointIpv4, '192.0.2.10');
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
      await tester.tap(find.text('Add account'));
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(TextField), 'Imported');
      await tester.tap(find.text('Continue'));
      await tester.pumpAndSettle();
    }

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
      final engine = _ImportEngine()
        ..importedShared = _importedNetwork()
        ..nextPick = _file('{"id":"picked"}');
      await openNewAccount(tester, engine);

      await tester.tap(find.text('Import config.json'));
      await tester.pumpAndSettle();
      expect(find.text('No file chosen.'), findsOneWidget);
      // The endpoint consequence is always visible before choosing.
      expect(
        find.textContaining('become the shared endpoint of all WARP accounts'),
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
        ..importedShared = _importedNetwork()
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
  });

  group('onboarding', () {
    testWidgets('finishes setup from a chosen file', (tester) async {
      tester.view.devicePixelRatio = 1;
      tester.view.physicalSize = const Size(1280, 1000);
      addTearDown(tester.view.resetDevicePixelRatio);
      addTearDown(tester.view.resetPhysicalSize);
      SharedPreferences.setMockInitialValues(<String, Object>{});
      final engine = _ImportEngine()
        ..importedShared = _importedNetwork()
        ..nextPick = _file('{"id":"onboarding"}');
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
  Future<ProfileCatalog> createProfileFromConfiguration(
    UsqueProfile profile, {
    required IdentityConfigurationFile file,
    String? teamName,
  }) async => throw EngineException(code, 'secret detail from the backend');
}
