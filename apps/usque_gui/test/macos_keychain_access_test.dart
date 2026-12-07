import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/core/app_strings.dart';
import 'package:usque/core/usque_theme.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/widgets/profiles_status.dart';

import 'app_test.dart' show FakeEngineClient;

/// After an update every saved account is locked until macOS approves the
/// Engine's single Keychain item. One approval opens all of them.
class _KeychainEngine extends FakeEngineClient implements MacosKeychainClient {
  bool unlocked = false;
  bool deny = false;
  final List<(String, bool)> identityReads = [];

  @override
  Future<ProfileCatalog> importLegacyProfiles(
    List<UsqueProfile> profiles,
    String activeProfileId,
  ) async {
    final catalog = await super.importLegacyProfiles(profiles, activeProfileId);
    return ProfileCatalog(
      profiles: catalog.profiles,
      activeProfileId: catalog.activeProfileId,
      identityStates: {
        for (final profile in catalog.profiles)
          profile.id: unlocked
              ? ProfileIdentityState.ready
              : ProfileIdentityState.locked,
      },
    );
  }

  @override
  Future<InitialIdentityState> getInitialIdentityState(
    String profileId, {
    bool allowKeychainInteraction = false,
  }) async {
    identityReads.add((profileId, allowKeychainInteraction));
    if (allowKeychainInteraction) {
      if (deny) {
        throw const EngineException(
          'MACOS_KEYCHAIN_ACCESS_REQUIRED',
          'Keychain access was not granted.',
        );
      }
      unlocked = true;
    }
    return super.getInitialIdentityState(profileId);
  }

  @override
  Future<EngineSnapshot> connect(
    UsqueProfile profile, {
    bool background = false,
  }) => super.connect(profile);
}

Future<(AppController, _KeychainEngine)> _lockedController() async {
  SharedPreferences.setMockInitialValues({'onboarding_complete': true});
  final second = UsqueProfile.defaultProfile().copyWith(
    id: '5d0f6a43-2a53-4e0e-9a43-6ad5f1a8b0c2',
    name: 'Second',
  );
  final engine = _KeychainEngine()
    ..legacyProfilesImported = true
    ..storedProfiles = [UsqueProfile.defaultProfile(), second];
  final controller = AppController(engine);
  await controller.initialize();
  return (controller, engine);
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  setUp(() => debugDefaultTargetPlatformOverride = TargetPlatform.macOS);
  tearDown(() => debugDefaultTargetPlatformOverride = null);

  test('one explained approval opens every locked account', () async {
    final (controller, engine) = await _lockedController();
    addTearDown(controller.dispose);
    expect(controller.keychainAccessPending, isTrue);
    expect(engine.identityReads.where((read) => read.$2), isEmpty);

    expect(await controller.allowKeychainAccess(), isTrue);

    // Only the active account is read interactively; the catalog refresh
    // then reports every account ready from the same approval.
    expect(engine.identityReads.where((read) => read.$2).toList(), [
      (controller.activeProfileId, true),
    ]);
    expect(engine.calls, isNot(contains('connect')));
    for (final profile in controller.profiles) {
      expect(controller.identityState(profile.id), ProfileIdentityState.ready);
    }
    expect(controller.keychainAccessPending, isFalse);
    expect(controller.lastError, isNull);
  });

  test('a denied dialog keeps the accounts locked for a retry', () async {
    final (controller, engine) = await _lockedController();
    addTearDown(controller.dispose);
    engine.deny = true;
    await controller.allowKeychainAccess();
    expect(controller.keychainAccessPending, isTrue);
    expect(controller.lastError, isNotNull);
    expect(controller.lastError, isNot(contains('was not granted')));
  });

  test('other platforms never show the Keychain request', () async {
    debugDefaultTargetPlatformOverride = TargetPlatform.windows;
    final (controller, engine) = await _lockedController();
    addTearDown(controller.dispose);
    expect(controller.keychainAccessPending, isFalse);
    expect(await controller.allowKeychainAccess(), isFalse);
    expect(engine.identityReads.where((read) => read.$2), isEmpty);
  });

  testWidgets('the accounts banner explains Always Allow and requests access', (
    tester,
  ) async {
    final (controller, engine) =
        await tester.runAsync(_lockedController)
            as (AppController, _KeychainEngine);
    addTearDown(controller.dispose);
    for (final locale in [
      LocalePreference.english,
      LocalePreference.simplifiedChinese,
    ]) {
      expect(
        AppStrings(locale).get('macos_keychain_unlock_body'),
        contains(locale == LocalePreference.english ? 'Always Allow' : '始终允许'),
      );
    }
    await tester.pumpWidget(
      MaterialApp(
        theme: UsqueTheme.light(),
        home: Scaffold(
          body: ListenableBuilder(
            listenable: controller,
            builder: (context, _) =>
                profilesOperationBanner(controller) ?? const SizedBox(),
          ),
        ),
      ),
    );
    expect(find.byKey(const ValueKey('macos-keychain-access')), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('macos-keychain-allow')));
    await tester.pumpAndSettle();
    expect(engine.unlocked, isTrue);
    expect(find.byKey(const ValueKey('macos-keychain-access')), findsNothing);
    debugDefaultTargetPlatformOverride = null;
  });
}
