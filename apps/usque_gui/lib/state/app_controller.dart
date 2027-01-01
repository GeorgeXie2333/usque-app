import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:ui' show Locale;

import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../core/app_strings.dart';
import '../core/operation_uuid.dart';
import '../core/user_facing_errors.dart';
import '../models/app_models.dart';
import '../models/endpoint_subscriptions.dart';
import '../models/scenarios.dart';
import '../services/engine_client.dart';
import '../services/firefox_region_client.dart';
import '../services/gui_startup_observation.dart';
import '../services/linux_preferences_store.dart';
import '../services/update_downloader.dart';
import 'diagnostics_controller.dart';
import 'endpoint_subscriptions_controller.dart';
import 'network_quality_controller.dart';
import 'network_settings_controller.dart';
import 'scenarios_controller.dart';

class _AdsRulesWork {
  _AdsRulesWork({required this.manual, required this.prepare});

  final bool manual;
  final bool prepare;
  bool downloadStarted = false;
  late final Future<bool> future;
}

/// A one-shot navigation request, consumed by the shell's leave protection.
enum ProfilesDestination { root, accounts, subscriptions }

enum ProfilesTab { scenes, subscriptions }

class AppController extends ChangeNotifier {
  FirefoxRegionClient? get firefoxRegionClient {
    final engine = _engine;
    if (_clearing || _disposed || engine is! FirefoxRegionClient) return null;
    if (engine is FirefoxRegionAuthClient &&
        engineCapabilities?.firefoxIpProtection != true) {
      return null;
    }
    return engine as FirefoxRegionClient;
  }

  RegionCoverClient? get regionCoverClient {
    final engine = _engine;
    if (_clearing || _disposed || engine is! RegionCoverClient) return null;
    if (engineCapabilities?.exitRegionRestrictedNetwork != true) {
      return null;
    }
    return engine as RegionCoverClient;
  }

  final settingsNavigationRequests = ValueNotifier<int>(0);

  void requestSettingsNavigation() {
    if (!_disposed) settingsNavigationRequests.value++;
  }

  /// The mounted desktop shell checks its current dialogs and unsaved drafts
  /// before native menu commands mutate connection settings.
  bool Function()? nativeNetworkActionGuard;
  bool get nativeNetworkActionsAllowed =>
      _exitCleanup == null && (nativeNetworkActionGuard?.call() ?? true);

  void notifyNativeNetworkActionGuardChanged() {
    if (!_disposed) _notifyListeners();
  }

  String? _lastProtonCompletedJob;
  bool get protonGuestLoginSupported =>
      defaultTargetPlatform != TargetPlatform.macOS;
  bool get protonHumanVerificationSupported =>
      defaultTargetPlatform != TargetPlatform.macOS;

  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async {
    if (!protonGuestLoginSupported && command['action'] == 'guest') {
      throw const EngineException(
        'PROTON_GUEST_UNAVAILABLE',
        'Proton guest sign-in is unavailable on macOS.',
      );
    }
    if (!protonHumanVerificationSupported &&
        const {
          'handoff',
          'verify',
          'verification_failed',
        }.contains(command['action'])) {
      throw const EngineException(
        'PROTON_VERIFICATION_UNAVAILABLE',
        'Proton human verification is unavailable on macOS.',
      );
    }
    final engine = _engine;
    if (engine is ProtonVpnClient) {
      final generation = _dataGeneration;
      final result = await (engine as ProtonVpnClient).protonVpn(
        command,
        sensitiveInput: sensitiveInput,
      );
      final job = result.metadata['job'] as Map<Object?, Object?>?;
      if (!_disposed &&
          generation == _dataGeneration &&
          job?['state'] == 'completed' &&
          job?['id'] is String &&
          job!['id'] != _lastProtonCompletedJob) {
        _lastProtonCompletedJob = job['id'] as String;
        _chainLibraryRevision++;
        _notifyListeners();
      }
      return result;
    }
    throw const EngineException(
      'PROTON_UNAVAILABLE',
      'Proton VPN is unavailable.',
    );
  }

  Future<Uint8List?> completeProtonHumanVerification(Uint8List handoff) {
    if (!protonHumanVerificationSupported) {
      throw const EngineException(
        'PROTON_VERIFICATION_UNAVAILABLE',
        'Proton human verification is unavailable on macOS.',
      );
    }
    final engine = _engine;
    if (engine is ProtonHumanVerificationClient) {
      return (engine as ProtonHumanVerificationClient)
          .completeProtonHumanVerification(handoff);
    }
    throw const EngineException(
      'PROTON_VERIFICATION_UNAVAILABLE',
      'Verification is unavailable.',
    );
  }

  Future<void> cancelProtonHumanVerification() async {
    if (!protonHumanVerificationSupported) return;
    final engine = _engine;
    if (engine is ProtonHumanVerificationClient) {
      await (engine as ProtonHumanVerificationClient)
          .cancelProtonHumanVerification();
    }
  }

  Future<Map<Object?, Object?>> warpWireguard(Map<String, Object?> request) {
    final engine = _engine;
    if (engine is WarpWireguardClient) {
      return (engine as WarpWireguardClient).warpWireguard(request);
    }
    throw const EngineException(
      'WARP_GENERATION_UNAVAILABLE',
      'WARP configuration generation unavailable.',
    );
  }

  int _chainLibraryRevision = 0;
  int get chainLibraryRevision => _chainLibraryRevision;

  bool get supportsGroups =>
      _engine is GroupRoutingClient && engineCapabilities?.groupRouting == true;

  // A bound-service lease keeps Android's dormant runtime alive independently
  // of UI navigation. No connection intent or connected status is minted here.
  AsyncCallback? _standbyOwner;
  Timer? _standbyRefresh;
  Timer? _standbyExpiry;
  bool _standbyOpen = false;
  bool _standbyRunning = false;
  bool _standbyDirty = false;

  bool get _standbyAllowed =>
      !_disposed &&
      !_clearing &&
      _exitCleanup == null &&
      _profilesLoaded &&
      _initialStatusLoaded &&
      onboardingComplete &&
      supportsGroups &&
      engineCapabilities?.groupPreconnect == true &&
      activeProfile.groupRouting?.enabled == true &&
      activeProfile.groupRouting?.preconnect == true &&
      identityState(activeProfileId) == ProfileIdentityState.ready &&
      !_userDisconnectedThisSession &&
      snapshot.phase == ConnectionPhase.disconnected &&
      !needsDisconnectCleanup &&
      !hasPendingConnectionStart &&
      _observationVisible;

  Future<void> _stopStandby({required bool release}) async {
    _standbyRefresh?.cancel();
    _standbyExpiry?.cancel();
    final owner = _standbyOwner;
    final hadTicket = _standbyOpen;
    _standbyOwner = null;
    _standbyOpen = false;
    if (release && hadTicket && !_disposed && !_clearing) {
      try {
        await groupCommand(const {'op': 'release'});
      } on Object {
        // The service also expires abandoned tickets on its own.
      }
    }
    await releaseControlOperation(owner);
  }

  Future<void> _maintainStandby() async {
    if (_standbyRunning) {
      _standbyDirty = true;
      return;
    }
    _standbyRunning = true;
    _standbyRefresh?.cancel();
    try {
      if (!_standbyAllowed) {
        // A pending start needs the same owner until native promotion.
        if (!hasPendingConnectionStart && !snapshot.isTransitional) {
          await _stopStandby(release: !snapshot.isConnected);
        }
        return;
      }
      _standbyOwner ??= await acquireControlOperation();
      if (!_standbyAllowed) {
        _standbyDirty = true;
        return;
      }
      _standbyOpen = true;
      final answer = await groupCommand({
        'op': 'prepare',
        'account': activeProfileId,
        'revision': activeProfile.groupRouting!.revision,
      });
      if (answer['prepared'] != true && !hasPendingConnectionStart) {
        await _stopStandby(release: true);
      }
    } on Object {
      await _stopStandby(release: !hasPendingConnectionStart);
    } finally {
      _standbyRunning = false;
      if (_standbyDirty) {
        _standbyDirty = false;
        if (!_disposed) unawaited(_maintainStandby());
      } else if (_standbyAllowed) {
        _standbyRefresh = Timer(
          const Duration(seconds: 25),
          () => unawaited(_maintainStandby()),
        );
      }
    }
  }

  Future<Map<String, Object?>> groupCommand(
    Map<String, Object?> request,
  ) async {
    final engine = _engine;
    if (!supportsGroups || _clearing || _disposed) {
      throw const EngineException('MRS_UNAVAILABLE', 'Rules unavailable.');
    }
    final generation = _dataGeneration;
    final result = await (engine as GroupRoutingClient).groupRoutingCommand(
      request,
    );
    if (_clearing || _disposed || generation != _dataGeneration) {
      throw const EngineException('MRS_UNAVAILABLE', 'Rules unavailable.');
    }
    if (result['error'] case final String code) {
      throw EngineException(code, 'Rule operation failed.');
    }
    return result;
  }

  Future<bool> saveGroups(
    GroupRoutingPlan next, {
    List<RoutingRule> transfers = const [],
  }) async {
    if (!supportsGroups ||
        next.enabled && engineCapabilities?.groupRuntime != true ||
        next.preconnect && engineCapabilities?.groupPreconnect != true ||
        (activeProfile.groupRouting?.revision ?? 0) != next.revision) {
      return false;
    }
    final before = activeProfile.routing;
    final retired = transfers.toSet();
    if (retired.isNotEmpty &&
        (retired.any((row) => row.action == RoutingAction.reject) ||
            !before.rules.toSet().containsAll(retired))) {
      return false;
    }
    return saveNetwork(
      activeProfile.copyWith(
        groupRouting: next.copyWith(revision: next.revision + 1),
        routing: retired.isEmpty
            ? before
            : RoutingSettings(
                adsEnabled: before.adsEnabled,
                rules: before.rules
                    .where((r) => !retired.contains(r))
                    .toList(growable: false),
              ),
      ),
      changedFields: ['group_routing', if (retired.isNotEmpty) 'routing'],
    );
  }

  Future<ChainProfileResult> chainProfile(Map<String, Object?> request) async {
    final engine = _engine;
    if (engine is ChainProfileClient) {
      final generation = _dataGeneration;
      final mutatesLibrary = const {
        'import',
        'rename',
        'remove',
        'credentials',
      }.contains(request['action']);
      final result = await (engine as ChainProfileClient).chainProfile(request);
      if (mutatesLibrary &&
          result.error == null &&
          !_disposed &&
          generation == _dataGeneration) {
        _chainLibraryRevision++;
        _notifyListeners();
      }
      return result;
    }
    throw const EngineException(
      'CHAIN_PROFILE_UNAVAILABLE',
      'Chain profiles are unavailable.',
    );
  }

  Future<List<ChainConfigurationFile>> pickChainConfigurations() {
    final engine = _engine;
    if (engine is ChainProfileClient) {
      return (engine as ChainProfileClient).pickChainConfigurations();
    }
    throw const EngineException(
      'CHAIN_PROFILE_UNAVAILABLE',
      'File import is unavailable.',
    );
  }

  bool get supportsP384 => engineCapabilities?.p384DeviceKeys == true;

  bool _canEnroll(bool useP384) {
    if (!useP384 || supportsP384) return true;
    lastError = strings.get('device_p384_unsupported');
    _notifyListeners();
    return false;
  }

  /// Whether both the client and engine accept upstream configuration files.
  bool get supportsConfigImport =>
      _engine is IdentityConfigurationClient &&
      (engineCapabilities?.warpConfigImport ?? false);

  /// Lets the user choose one `config.json`. Null when the dialog was
  /// cancelled. The caller owns the returned file and must [wipe] it.
  Future<IdentityConfigurationFile?> pickIdentityConfiguration() {
    final engine = _engine;
    if (engine is IdentityConfigurationClient) {
      return (engine as IdentityConfigurationClient)
          .pickIdentityConfiguration();
    }
    throw const EngineException(
      'IMPORT_UNAVAILABLE',
      'Configuration import is unavailable.',
    );
  }

  /// The import client for [file], or the failure the user should see. A file
  /// the picker could not read never reaches the Engine.
  IdentityConfigurationClient _configurationClient(
    IdentityConfigurationFile? file,
  ) {
    final engine = _engine;
    if (engine is! IdentityConfigurationClient ||
        !(engineCapabilities?.warpConfigImport ?? false)) {
      throw const EngineException(
        'IMPORT_UNAVAILABLE',
        'Configuration import is unavailable.',
      );
    }
    if (file == null) {
      throw const EngineException(
        'IMPORT_FILE_REQUIRED',
        'Choose a configuration file first.',
      );
    }
    if (!file.isUsable) {
      throw EngineException(
        file.errorCode ?? 'IMPORT_CONFIG_INVALID',
        'The configuration file cannot be used.',
      );
    }
    return engine as IdentityConfigurationClient;
  }

  AppController(
    EngineClient engine, {
    UpdateDownloader? updateDownloader,
    NetworkQualityController? qualityController,
    @visibleForTesting this.onboardingCompletionWriter,
    DateTime Function()? adsClock,
  }) : _adsClock = adsClock ?? DateTime.now,
       _engine = engine,
       _updateDownloader = updateDownloader ?? UpdateDownloader(engine),
       diagnostics = DiagnosticsController(engine),
       quality = qualityController ?? NetworkQualityController(engine),
       networkSettings = NetworkSettingsController(engine) {
    scenarios = ScenariosController((command) {
      if (!profileWritesAllowed &&
          !const {
            'list',
            'preview',
            'preview_restore',
            'preview_reset',
          }.contains(command['action'])) {
        throw const EngineException(
          'SCENARIO_CANCELLED',
          'The scene operation was retired.',
        );
      }
      final generation = _dataGeneration;
      return networkSettings.enqueue(() {
        if (_disposed || _clearing || generation != _dataGeneration) {
          throw const EngineException(
            'SCENARIO_CANCELLED',
            'The scene operation was retired.',
          );
        }
        return engine.scenarioCommand(command);
      });
    });
    scenarios.addListener(_notifyListeners);
    scenarios.afterActivation = () async {
      await _refreshProfileCatalog();
      await networkSettings.refresh();
      await endpointSubscriptions.refresh(force: true);
      if (!_disposed) _notifyListeners();
    };
    endpointSubscriptions = EndpointSubscriptionsController((command) {
      final engine = _engine;
      if (engine is! EndpointSubscriptionClient) {
        return Future.error(
          const EngineException(
            'SUBSCRIPTION_UNAVAILABLE',
            'Endpoint subscriptions are unavailable.',
          ),
        );
      }
      if (_disposed || _clearing) {
        return Future.error(
          const EngineException(
            'SUBSCRIPTION_CANCELLED',
            'The endpoint subscription operation was retired.',
          ),
        );
      }
      final generation = _dataGeneration;
      final action = command['action'];
      if (action == 'select_endpoint' || action == 'deactivate') {
        return networkSettings.enqueue(() {
          if (_disposed || _clearing || generation != _dataGeneration) {
            throw const EngineException(
              'SUBSCRIPTION_CANCELLED',
              'The endpoint subscription operation was retired.',
            );
          }
          return (engine as EndpointSubscriptionClient)
              .endpointSubscriptionCommand(command);
        });
      }
      return (engine as EndpointSubscriptionClient).endpointSubscriptionCommand(
        command,
      );
    });
    endpointSubscriptions.onMutationApplied = () async {
      await _refreshProfileCatalog();
      await networkSettings.refresh();
      await scenarios.refresh();
      if (!_disposed) _notifyListeners();
    };
    endpointSubscriptions.onCatalogChanged = () async {
      await scenarios.refresh();
      if (!_disposed) _notifyListeners();
    };
    endpointSubscriptions.addListener(_notifyListeners);
    diagnostics.resolveStrings = () => strings;
    networkSettings.addListener(_acceptNetworkSettings);
  }

  static const int _profileSchemaVersion = 1;
  static const int _maximumProfilePayloadBytes = 1024 * 1024;
  static const String _profilesKey = 'profiles_v1';
  static const String _corruptProfilesBackupKey = 'profiles_v1_corrupt_backup';
  static const List<Duration> _snapshotReconnectDelays = <Duration>[
    Duration(seconds: 1),
    Duration(seconds: 2),
    Duration(seconds: 4),
    Duration(seconds: 8),
    Duration(seconds: 15),
    Duration(seconds: 30),
  ];

  final EngineClient _engine;
  final Set<AsyncCallback> _controlOperationReleases = {};

  /// Returns a release callback only on platforms with a bound-service owner.
  Future<AsyncCallback?> acquireControlOperation() async {
    final engine = _engine;
    if (engine is! ControlOperationClient) return null;
    final control = engine as ControlOperationClient;
    if (_disposed) {
      throw const EngineException('ENGINE_IPC_CLOSED', 'The UI is closed.');
    }
    final token = await control.beginControlOperation();
    if (_disposed) {
      await control.endControlOperation(token);
      throw const EngineException('ENGINE_IPC_CLOSED', 'The UI is closed.');
    }
    var released = false;
    Future<void>? releasing;
    late final AsyncCallback release;
    release = () {
      if (released) return Future.value();
      return releasing ??= () async {
        try {
          await control.endControlOperation(token);
          released = true;
          _controlOperationReleases.remove(release);
        } finally {
          releasing = null;
        }
      }();
    };
    _controlOperationReleases.add(release);
    return release;
  }

  Future<T> withControlOperation<T>(Future<T> Function() work) async {
    final release = await acquireControlOperation();
    try {
      return await work();
    } finally {
      await releaseControlOperation(release);
    }
  }

  Future<void> releaseControlOperation(AsyncCallback? release) async {
    try {
      await release?.call();
    } on Object {
      // acquireControlOperation retains this callback for disposal. Local
      // cleanup failure must not replace an accepted operation result.
    }
  }

  late final ScenariosController scenarios;
  late final EndpointSubscriptionsController endpointSubscriptions;
  ProfilesDestination? _profilesDestination;
  ProfilesTab _profilesTab = ProfilesTab.scenes;

  ProfilesTab get profilesTab => _profilesTab;

  void setProfilesTab(ProfilesTab tab) {
    if (_profilesTab == tab || _disposed) return;
    _profilesTab = tab;
    if (tab == ProfilesTab.subscriptions && endpointSubscriptions.supported) {
      unawaited(endpointSubscriptions.refresh());
    }
    _notifyListeners();
  }

  void openEndpointSubscriptions() =>
      _requestProfiles(ProfilesDestination.subscriptions);

  ProfilesDestination? get pendingProfilesDestination => _profilesDestination;

  /// Scene state is polled only while Home or Profiles is observed.
  void _syncScenarioVisibility() => scenarios.setVisible(
    _uiVisible &&
        _observationVisible &&
        (section == AppSection.profiles || section == AppSection.home),
  );

  void _requestProfiles(ProfilesDestination destination) {
    if (_disposed || _clearing) return;
    _profilesDestination = destination;
    _notifyListeners();
  }

  void openProfiles() => _requestProfiles(ProfilesDestination.root);

  void openAccounts() => _requestProfiles(ProfilesDestination.accounts);

  /// Consume before asking to leave, so cancelling cannot replay the request.
  ProfilesDestination? takeProfilesDestination() {
    final destination = _profilesDestination;
    _profilesDestination = null;
    return destination;
  }

  @visibleForTesting
  final Future<bool> Function()? onboardingCompletionWriter;
  String newVpnGateOperationId() => newOperationUuid();
  int get connectionIntent => _connectionIntent;
  Future<VpnGateDirectory> listVpnGate({
    String? countryCode,
    bool unknownCountry = false,
    int offset = 0,
    int limit = 50,
    bool favoritesOnly = false,
    bool statusOnly = false,
    VpnGateSort sort = VpnGateSort.status,
  }) {
    final engine = _engine;
    if (engine is VpnGateClient) {
      return (engine as VpnGateClient).listVpnGate(
        countryCode: countryCode,
        unknownCountry: unknownCountry,
        offset: offset,
        limit: limit,
        favoritesOnly: favoritesOnly,
        statusOnly: statusOnly,
        sort: sort,
      );
    }
    return Future.error(
      const EngineException(
        'VPN_GATE_UNAVAILABLE',
        'The catalogue service is unavailable.',
      ),
    );
  }

  Future<void> refreshVpnGate({bool cancel = false}) {
    final engine = _engine;
    if (engine is VpnGateClient) {
      return (engine as VpnGateClient).refreshVpnGate(cancel: cancel);
    }
    return Future.error(
      const EngineException(
        'VPN_GATE_UNAVAILABLE',
        'The catalogue service is unavailable.',
      ),
    );
  }

  Future<bool> checkGateRegion(String country) async {
    final engine = _engine;
    final epoch = networkSettings.state?.sourceEpoch;
    if (engine is! MethodChannelEngineClient ||
        epoch == null ||
        epoch.isEmpty ||
        engineCapabilities?.vpnGateEpochRequests != true) {
      return true;
    }
    try {
      return await engine
          .checkGateRegion(
            VpnGateNodeRequest(
              operationId: newVpnGateOperationId(),
              action: 'prefetch_region',
              countryCode: country,
              accountId: activeProfile.id,
              expectedSourceEpoch: epoch,
            ),
          )
          .timeout(const Duration(seconds: 4), onTimeout: () => false);
    } on Object {
      return false;
    }
  }

  Future<void> vpnGateNode(VpnGateNodeRequest request) {
    final engine = _engine;
    if (engine is VpnGateClient &&
        (engineCapabilities?.vpnGatePoolFavorites ?? false)) {
      return (engine as VpnGateClient).vpnGateNode(request);
    }
    return Future.error(
      const EngineException(
        'VPN_GATE_UNAVAILABLE',
        'The node preparation service is unavailable.',
      ),
    );
  }

  final UpdateDownloader _updateDownloader;
  final DiagnosticsController diagnostics;
  final NetworkQualityController quality;
  final NetworkSettingsController networkSettings;
  String? get networkSettingsMessage {
    if (networkSettings.saveError == 'NETWORK_SETTINGS_UNSUPPORTED') {
      return strings.get('settings_unsupported');
    }
    if (networkSettings.confirmationRetriesExhausted) {
      return strings.get('settings_confirmation_unavailable');
    }
    if (networkSettings.unconfirmed) return strings.get('settings_unknown');
    if (networkSettings.saveError != null) {
      return strings.get(switch (networkSettings.saveError) {
        'NETWORK_SETTINGS_UNSUPPORTED' => 'settings_unsupported',
        'ENDPOINT_PRESETS_UNSUPPORTED' => 'endpoint_preset_unsupported',
        'WARP_DNS_IPV4_REQUIRED' => 'warp_dns_ipv4_required',
        'VPN_PERMISSION_DENIED' ||
        'VPN_PERMISSION_REQUIRED' => 'onboarding_vpn_required',
        'VPN_PERMISSION_LAUNCH_FAILED' => 'vpn_permission_request_failed',
        'VPN_PERMISSION_IN_PROGRESS' => 'vpn_permission_request_busy',
        _ => 'settings_save_failed',
      });
    }
    final state = networkSettings.state;
    if (state == null || state.operationId == null) return null;
    return strings.get(switch (state.status) {
      NetworkSettingsApplyStatus.notRequired =>
        state.deferredFields.isEmpty ? 'settings_saved' : 'settings_deferred',
      NetworkSettingsApplyStatus.applying => 'settings_applying',
      NetworkSettingsApplyStatus.applied => 'settings_applied',
      NetworkSettingsApplyStatus.deferred => 'settings_deferred',
      NetworkSettingsApplyStatus.failed => 'settings_failed',
      NetworkSettingsApplyStatus.unknown => 'settings_unknown',
    });
  }

  bool get networkSettingsCanReconnect =>
      networkSettings.state?.persisted == true &&
      networkSettings.state?.status == NetworkSettingsApplyStatus.failed;

  /// Shared by the Home control and native menu-bar connection action. An
  /// in-flight connection remains cancellable while unrelated writes are busy.
  bool get connectionActionEnabled =>
      _exitCleanup == null &&
      (!busy ||
          snapshot.isTransitional ||
          _pendingConnection?.intent == _connectionIntent) &&
      snapshot.phase != ConnectionPhase.disconnecting &&
      snapshot.errorCode != 'WINDOWS_RECOVERY_BLOCKED';

  /// True while the Home and tray output shortcuts must not start a save.
  bool get networkShortcutsLocked =>
      !initialized ||
      _exitCleanup != null ||
      busy ||
      snapshot.isTransitional ||
      snapshot.errorCode == 'WINDOWS_RECOVERY_BLOCKED' ||
      !networkSettings.supported ||
      networkSettings.unconfirmed ||
      networkSettings.state?.status == NetworkSettingsApplyStatus.applying ||
      networkSettings.state?.operationId != null &&
          networkSettings.state?.status == NetworkSettingsApplyStatus.unknown;
  SharedPreferences? _preferences;
  bool get regionSetupComplete =>
      _preferences?.getBool('exit_region_setup_complete') ?? false;

  static const _recentRegionsKey = 'exit_region_recent';
  // Older builds also set exit_region_notice_seen after a manual selection.
  // That flag cannot confirm that the Smart disclosure was presented.
  static const _regionNoticeKey = 'exit_region_smart_notice_seen';
  static const _correctedKey = 'geo_direct_correction_v32_seen';
  List<String> _correctedRegions = const [];
  List<String> get correctedRegions => _correctedRegions;

  Future<void> _checkRegionMigration() async {
    const affected = {'PT', 'HM', 'SB', 'ST'};
    if (!supportsGroups ||
        _correctedRegions.isNotEmpty ||
        _preferences?.getBool(_correctedKey) == true ||
        !activeProfile.geoDirectCountries.any(affected.contains)) {
      return;
    }
    try {
      final result = await groupCommand(const {'op': 'migration'});
      final regions = (result['regions'] as List? ?? const [])
          .whereType<String>()
          .where(affected.contains)
          .where(activeProfile.geoDirectCountries.contains)
          .toSet();
      if (regions.isNotEmpty && !_disposed && !_clearing) {
        _correctedRegions = List.unmodifiable(regions);
        _notifyListeners();
      }
    } on Object {
      // This read never changes policy or blocks unattended connection.
    }
  }

  Future<void> dismissRegionCorrection() async {
    _correctedRegions = const [];
    _notifyListeners();
    try {
      await _writePreference(
        (preferences) => preferences.setBool(_correctedKey, true),
      );
    } on Object {
      // The notice can be displayed again after a preference write failure.
    }
  }

  /// Smart countries whose WARP exit was verified, newest first. Local UI
  /// history only: cleared with app data and never exported.
  List<String> get recentRegions =>
      _preferences?.getStringList(_recentRegionsKey) ?? const <String>[];

  /// The one-time explanation that Smart may contact several helper sources.
  bool get regionNoticeSeen => _preferences?.getBool(_regionNoticeKey) ?? false;

  Future<void> acknowledgeRegionNotice() async {
    if (regionNoticeSeen) return;
    try {
      await _writePreference(
        (preferences) => preferences.setBool(_regionNoticeKey, true),
      );
    } on Object {
      // Explaining again next time is harmless.
    }
  }

  static const _chainNoticeKey = 'exit_chain_notice_seen';

  /// The one-time explanation of what a chain node's operator can see.
  bool get chainNoticeSeen => _preferences?.getBool(_chainNoticeKey) ?? false;

  Future<void> acknowledgeChainNotice() async {
    if (chainNoticeSeen) return;
    try {
      await _writePreference(
        (preferences) => preferences.setBool(_chainNoticeKey, true),
      );
    } on Object {
      // Explaining again next time is harmless.
    }
  }

  static const _chainChoicesKey = 'exit_chain_choices';

  /// The endpoint and Proton server a configuration had when another chain
  /// replaced it. The engine stores one chain, so they would be lost. Kept on
  /// this device and cleared with app data.
  ChainExitSettings? rememberedChain(String profileId) =>
      _chainChoices()[profileId];

  Map<String, ChainExitSettings> _chainChoices() {
    try {
      final stored = _preferences?.getString(_chainChoicesKey);
      if (stored == null) return {};
      return {
        for (final MapEntry(:key, :value)
            in (jsonDecode(stored) as Map<String, Object?>).entries)
          key: ChainExitSettings.fromMap(value! as Map<String, Object?>),
      };
    } on Object {
      return {};
    }
  }

  Future<void> _rememberChain(
    ChainExitSettings? before,
    ChainExitSettings? after,
  ) async {
    final previous = before?.profileId;
    final current = after?.profileId;
    if (previous == current) return;
    final choices = _chainChoices();
    // The settings hold the current one again.
    var changed = choices.remove(current) != null;
    if (previous != null &&
        (before!.endpointOverride != null || before.protonServerId != null)) {
      choices.remove(previous);
      choices[previous] = before.copyWith(enabled: false);
      if (choices.length > 16) choices.remove(choices.keys.first);
      changed = true;
    }
    if (!changed) return;
    final encoded = jsonEncode({
      for (final MapEntry(:key, :value) in choices.entries) key: value.toMap(),
    });
    try {
      await _writePreference(
        (preferences) => preferences.setString(_chainChoicesKey, encoded),
      );
    } on Object {
      // The chain itself is saved; only this convenience is lost.
    }
  }

  Future<void> _rememberRegion(String code) async {
    final recent = recentRegions;
    if (recent.isNotEmpty && recent.first == code) return;
    final next = [code, ...recent.where((c) => c != code)].take(5).toList();
    try {
      await _writePreference(
        (preferences) => preferences.setStringList(_recentRegionsKey, next),
      );
    } on Object {
      // History is a convenience; the selection itself is already saved.
    }
  }

  /// The profile and the observation can arrive from different streams.
  void _observeRegion(EngineSnapshot value) {
    if (!value.isConnected || !initialized) return;
    final applied = networkSettings.state?.appliedProfile ?? activeProfile;
    final settings = applied.exitRegion;
    if (settings == null || !settings.automatic) return;
    final code = value.region?.countryFor(settings);
    if (code != null) unawaited(_rememberRegion(code));
  }

  Future<void> rememberRegionSetup() async {
    if (regionSetupComplete) return;
    try {
      await _writePreference(
        (preferences) =>
            preferences.setBool('exit_region_setup_complete', true),
      );
    } on Object {
      // The active editor still has the verified local source inventory.
      // Recheck that inventory next time if the preference store is locked.
    }
  }

  Timer? _snapshotTimer;
  Future<void>? _snapshotRefresh;
  int _snapshotRevision = 0;
  Timer? _snapshotReconnectTimer;
  StreamSubscription<EngineSnapshotEvent>? _snapshotSubscription;
  Future<void>? _snapshotCancellation;
  bool _observationVisible = true;
  bool _uiVisible = true;
  int _uiObservationGeneration = 0;
  bool get uiVisible => _uiVisible;
  bool get routingStatusVisible => _uiVisible && _observationVisible;
  int _observationGeneration = 0;
  int _snapshotReconnectAttempt = 0;
  int _snapshotSubscriptionGeneration = 0;
  bool _snapshotStreamEstablished = false;
  bool _startupUpdateCheckStarted = false;
  bool _disposed = false;
  int _connectionIntent = 0;
  int? _lostObservationIntent;
  bool _unexpectedDisconnect = false;
  bool get unexpectedDisconnect => _unexpectedDisconnect;

  void _noteObservationGap() {
    if (snapshot.isConnected &&
        !_clearing &&
        _exitCleanup == null &&
        _pendingConnection?.stopping != true &&
        !_macosServiceBusy) {
      _lostObservationIntent = _connectionIntent;
    }
  }

  _ConnectionCommand? _pendingConnection;
  bool _verifyConnectionErrorsAfterCancel = false;
  int? _proxyCleanupIntent;
  bool get hasPendingConnectionStart {
    final command = _pendingConnection;
    return command != null &&
        command.intent == _connectionIntent &&
        !command.stopping &&
        (snapshot.isTransitional ||
            (!command.sawChange && !command.acknowledged));
  }

  Future<void>? _exitCleanup;
  final Set<Completer<void>> _pendingOperations = {};

  /// Keep writes closed while Quit or an idle service repair drains work.
  bool get profileWritesAllowed =>
      !_disposed &&
      !_clearing &&
      _exitCleanup == null &&
      !_verifyingMacosReplacement;
  int _updateOperationGeneration = 0;
  UpdateDownloadCancellation? _updateCancellation;

  bool initialized = false;
  bool onboardingComplete = false;
  bool onboardingTermsAccepted = false;
  int onboardingStep = 0;
  OnboardingPhase onboardingPhase = OnboardingPhase.idle;
  InitialIdentityState? initialIdentityState;
  OnboardingPermissionState? onboardingPermissions;
  bool onboardingPermissionsBusy = false;
  String? _onboardingProfileId;
  String? _onboardingOperationId;
  Timer? _onboardingPollTimer;
  Future<bool>? _initialIdentityRefresh;
  bool _onboardingSubmitting = false;
  Object? _onboardingSubmissionToken;
  Future<void> _preferenceWrites = Future<void>.value();

  bool get requiresOnboardingPermissions =>
      defaultTargetPlatform == TargetPlatform.android;
  bool get onboardingOperationPending =>
      _onboardingSubmitting ||
      onboardingPhase == OnboardingPhase.submitting ||
      onboardingPhase == OnboardingPhase.reconciling;
  bool _busy = false;
  bool get busy =>
      _busy ||
      profileIdentitiesLoading ||
      _exitCleanup != null ||
      macosServiceBusy;
  set busy(bool value) => _busy = value;
  bool profileIdentitiesLoading = false;
  int _activeOperations = 0;
  bool updateChecksEnabled = true;
  bool startOnBoot = false;
  bool closeToTray = true;
  bool trayAvailable = true;
  int activeTunnelHosts = 0;
  int _tunnelObservation = 0;
  bool get supportsTunnelHosting => _engine is TunnelHostClient;
  Future<Map<String, Object?>> tunnelHostCommand(
    Map<String, Object?> command, {
    String token = '',
    String apiToken = '',
  }) async {
    if (!supportsTunnelHosting || _disposed || _clearing) {
      throw const EngineException('TUNNEL_UNAVAILABLE', 'Cloudflare Tunnel');
    }
    if (_verifyingMacosReplacement &&
        !const {'list', 'stop', 'stop_all'}.contains(command['action'])) {
      throw const EngineException('MACOS_AGENT_BUSY', 'Service maintenance.');
    }
    final generation = _dataGeneration;
    final observation = ++_tunnelObservation;
    final response = await (_engine as TunnelHostClient).tunnelHostCommand(
      command,
      token: token,
      apiToken: apiToken,
    );
    if (response['error'] case final String code) {
      throw EngineException(code, 'Cloudflare Tunnel');
    }
    if (_disposed || generation != _dataGeneration || _clearing) {
      if (command['action'] == 'list') {
        return const {'hosts': <Map<String, Object?>>[]};
      }
      throw const EngineException(
        'TUNNEL_REVIEW_REQUIRED',
        'Cloudflare Tunnel',
      );
    }
    if (observation == _tunnelObservation) {
      if (response['active'] case final int count) _onTunnelCount(count);
    }
    return response;
  }

  void _onTunnelCount(int count) {
    if (!_disposed && !_clearing && activeTunnelHosts != count) {
      activeTunnelHosts = count;
      _notifyListeners();
    }
  }

  bool hideFromRecents = false;
  bool hideFromRecentsKnown = false;
  bool hideFromRecentsBusy = false;
  bool recentsSettingsError = false;
  Future<void>? _recentsWork;
  bool get canRefreshRecents =>
      defaultTargetPlatform == TargetPlatform.android &&
      !_clearing &&
      !_disposed &&
      !hideFromRecentsBusy;
  bool get canSetHideFromRecents => canRefreshRecents && hideFromRecentsKnown;
  bool get supportsMacosServiceMaintenance =>
      defaultTargetPlatform == TargetPlatform.macOS &&
      _engine is MacosServiceClient;
  bool _macosServiceBusy = false;
  bool get macosServiceBusy => _macosServiceBusy;
  bool _macosServiceRestartNeeded = false;
  bool get macosServiceRestartNeeded => _macosServiceRestartNeeded;

  Future<MacosServiceState> getMacosServiceState() async {
    final observed = snapshot.connectionErrorKey;
    final state = await (_engine as MacosServiceClient).getMacosServiceState();
    if (state.cleanupConfirmed &&
        !state.protectionRetained &&
        !state.recoveryPending) {
      if (state.tunAvailable) _recheckIdleTunnelSupport();
      if (observed == snapshot.connectionErrorKey &&
          lastError == strings.get('macos_agent_quit_failed')) {
        clearError();
      }
    }
    return state;
  }

  bool get _canReplaceIdleEngine =>
      !_disposed &&
      !_clearing &&
      _exitCleanup == null &&
      _pendingConnection == null &&
      activeTunnelHosts == 0 &&
      !snapshot.pendingCleanup &&
      (snapshot.phase == ConnectionPhase.disconnected || verifyingMacosCleanup);

  Future<void> _adoptMacosRepair(MacosServiceClient service) async {
    // Repair atomically replaces even an identical executable. The previous
    // child can no longer authenticate to its successor's service.
    if (!_verifyingMacosReplacement || !_canReplaceIdleEngine) return;
    final current = await service.getMacosServiceState();
    if (!current.installed ||
        !current.compatible ||
        !current.cleanupConfirmed ||
        current.protectionRetained ||
        current.recoveryPending) {
      return;
    }
    if (supportsTunnelHosting &&
        (await tunnelHostCommand({'action': 'list'}))['active'] != 0) {
      return;
    }
    if (!_canReplaceIdleEngine) return;
    // A final frame from the retired event socket must not overwrite the
    // new child's snapshot or advertise a spurious background interruption.
    _snapshotSubscriptionGeneration++;
    _snapshotReconnectTimer?.cancel();
    _snapshotReconnectTimer = null;
    _stopPolling();
    try {
      await _cancelSnapshotSubscription();
      _snapshotRevision++;
      if (!_canReplaceIdleEngine) return;
      await disconnectForExit();
      if (!_canReplaceIdleEngine ||
          snapshot.phase != ConnectionPhase.disconnected) {
        return;
      }
      await service.restartMacosEngineAfterCleanup();
      _macosServiceRestartNeeded = false;
    } finally {
      await _subscribeToSnapshotEvents();
    }
  }

  Future<void> maintainMacosService(MacosServiceAction action) async {
    if (_macosServiceBusy ||
        _exitCleanup != null ||
        snapshot.isConnected ||
        snapshot.isTransitional) {
      throw const EngineException(
        'MACOS_AGENT_BUSY',
        'Disconnect before service maintenance.',
      );
    }
    final service = _engine as MacosServiceClient;
    _verifyingMacosReplacement =
        action == MacosServiceAction.repair &&
        snapshot.phase == ConnectionPhase.disconnected &&
        !snapshot.pendingCleanup;
    _macosServiceBusy = true;
    _notifyListeners();
    try {
      if (action == MacosServiceAction.recover) {
        // A disconnect or another client can finish cleanup while the old
        // button is still on screen. Only an authenticated clean read suffices.
        final current = await getMacosServiceState();
        if (current.cleanupConfirmed &&
            !current.recoveryPending &&
            !current.protectionRetained) {
          return;
        }
        if (!current.canMaintain ||
            !current.installed ||
            snapshot.isConnected ||
            snapshot.isTransitional ||
            _exitCleanup != null) {
          throw const EngineException(
            'MACOS_AGENT_BUSY',
            'Cannot restore now.',
          );
        }
      }
      await service.maintainMacosService(action);
      if (action == MacosServiceAction.install) {
        // Installation has already been verified by the native bridge. A
        // relaunch error must not ask the user to authorize installation again.
        try {
          await disconnectForExit();
          await service.relaunchMacosAppAfterCleanup();
        } on Object {
          throw const EngineException(
            'MACOS_SERVICE_RELAUNCH_FAILED',
            'The service is installed. Reopen Usque.',
          );
        }
      } else {
        if (action == MacosServiceAction.repair) {
          _macosServiceRestartNeeded = true;
          try {
            await _adoptMacosRepair(service);
          } on Object {
            // The replacement succeeded. Keep the manual restart advice
            // and let the final readback report any actual cleanup fault.
          }
        } else if (action == MacosServiceAction.uninstall) {
          _macosServiceRestartNeeded = true;
        }
        await _refreshCapabilities();
      }
    } finally {
      // The old service can disappear during an authorized replacement.
      // Keep the underlying error intact until the final observation arrives.
      if (_verifyingMacosReplacement && !_disposed) {
        await refreshSnapshot(silent: true).catchError((Object _) {});
      }
      _verifyingMacosReplacement = false;
      _macosServiceBusy = false;
      _notifyListeners();
    }
  }

  bool get supportsLinuxServiceMaintenance =>
      defaultTargetPlatform == TargetPlatform.linux &&
      _engine is LinuxServiceClient;

  Future<LinuxServiceState> getLinuxServiceState() =>
      (_engine as LinuxServiceClient).getLinuxServiceState();

  Future<void> maintainLinuxService({required bool install}) async {
    await (_engine as LinuxServiceClient).maintainLinuxService(
      install: install,
    );
    await _refreshCapabilities();
  }

  bool get tunnelOutputSupported => switch (defaultTargetPlatform) {
    TargetPlatform.linux ||
    TargetPlatform.macOS => engineCapabilities?.vpn == true,
    _ => true,
  };
  bool get systemProxyOutputSupported => switch (defaultTargetPlatform) {
    TargetPlatform.linux ||
    TargetPlatform.macOS => engineCapabilities?.systemProxy == true,
    _ => true,
  };
  PerAppProxySettings perAppProxy = const PerAppProxySettings();
  int zeroTrustCallbackTicket = 0;
  Object? _zeroTrustCurrentOwner;
  Object? _zeroTrustNativeOwner;
  Future<void> _zeroTrustWork = Future<void>.value();
  bool _zeroTrustCleanupFailed = false;
  ThemePreference themePreference = ThemePreference.system;
  LocalePreference localePreference = LocalePreference.system;
  AppSection section = AppSection.home;
  EngineSnapshot _snapshot = const EngineSnapshot();
  EngineSnapshot get snapshot => _snapshot;
  set snapshot(EngineSnapshot value) {
    _setSnapshot(value);
  }

  void _setSnapshot(EngineSnapshot value, {bool observeQuality = true}) {
    _snapshotRevision++;
    final becameConnected = !_snapshot.isConnected && value.isConnected;
    // Probe results describe one network path. Every snapshot source (event
    // stream or polling) retires them when the session settles elsewhere.
    if (value.phase != _snapshot.phase &&
        (value.phase == ConnectionPhase.disconnected ||
            value.phase == ConnectionPhase.connected ||
            value.phase == ConnectionPhase.error)) {
      endpointSubscriptions.invalidateProbeResults();
    }
    final banner = _connectionBanner(value);
    final previous = _snapshot;
    // A broken event stream alone is not a dropped session. Wait for an
    // authoritative readback, even if a heartbeat arrived before it.
    if (value.phase != ConnectionPhase.disconnected) {
      _unexpectedDisconnect = false;
    } else if (_lostObservationIntent == _connectionIntent &&
        previous.isConnected &&
        !_clearing &&
        _exitCleanup == null &&
        _pendingConnection == null &&
        !value.pendingCleanup) {
      _unexpectedDisconnect = true;
    }
    _lostObservationIntent = null;
    _snapshot = value;
    if (_standbyOpen &&
        (value.isConnected || value.phase == ConnectionPhase.error)) {
      unawaited(_stopStandby(release: !value.isConnected));
    }
    if (previous.phase != ConnectionPhase.disconnected ||
        previous.pendingCleanup) {
      _recheckIdleTunnelSupport();
    }
    if (!previous.isConnected || previous.region != value.region) {
      _observeRegion(value);
    }
    if (value.isConnected || value.phase == ConnectionPhase.disconnected) {
      _proxyCleanupIntent = null;
      if (_lastErrorFromConnection) lastError = null;
    } else if (_lastErrorFromConnection &&
        value.isTransitional &&
        const {
          'connecting_warp',
          'connecting_server',
          'negotiating',
          'configuring_network',
          'reconnecting',
        }.contains(value.chainExit.stage)) {
      // Recovery may start in the engine without a local Retry command.
      lastError = null;
    }
    if (becameConnected && initialized) {
      unawaited(maintainAdsRules());
      if (identityState(activeProfileId) == ProfileIdentityState.locked) {
        unawaited(
          _refreshProfileCatalog()
              .then((_) => _notifyListeners())
              .catchError((Object _) {}),
        );
      }
    }
    final errorKey = value.connectionErrorKey;
    if (errorKey != _dismissedConnectionErrorKey) {
      _dismissedConnectionErrorKey = null;
    }
    if (banner != null) _setConnectionError(banner);
    quality.updateConnection(value, observeQuality: observeQuality);
  }

  NetworkQualitySnapshot? get networkQuality => quality.latest;
  set networkQuality(NetworkQualitySnapshot? value) {
    if (value != null) quality.accept(value);
  }

  EngineCapabilities? _engineCapabilities;
  EngineCapabilities? get engineCapabilities => _engineCapabilities;
  set engineCapabilities(EngineCapabilities? value) {
    _engineCapabilities = value;
    if (value?.supportsDesktopPerApp != true) _desktopPerAppRevision = null;
    scenarios.setSupported(value?.connectionScenarios ?? false);
    endpointSubscriptions.setCapabilities(value);
    _syncScenarioVisibility();
    quality.setEnabled(value?.networkQuality ?? false);
    final newlySupported =
        !networkSettings.supported &&
        (value?.networkSettingsApplication ?? false);
    networkSettings.supported = value?.networkSettingsApplication ?? false;
    if (newlySupported) unawaited(networkSettings.refresh());
  }

  List<AppSection> get availableSections => const <AppSection>[
    AppSection.home,
    AppSection.profiles,
    AppSection.proxy,
    AppSection.settings,
  ];
  String? _lastError;
  bool _lastErrorFromConnection = false;
  String? _dismissedConnectionErrorKey;
  bool _verifyingMacosReplacement = false;
  bool get verifyingMacosCleanup =>
      _verifyingMacosReplacement &&
      snapshot.errorCode == 'MACOS_AGENT_RECOVERY_UNCONFIRMED';
  String? get lastError {
    if (verifyingMacosCleanup && _lastErrorFromConnection) return null;
    return _lastError ??
        (_unexpectedDisconnect ? strings.get('notice_session_ended') : null);
  }

  set lastError(String? value) {
    _lastError = value;
    _lastErrorFromConnection = false;
  }

  void _setConnectionError(String message) {
    lastError = message;
    _lastErrorFromConnection = true;
  }

  String? _connectionBanner(EngineSnapshot next) {
    final key = next.connectionErrorKey;
    if (key == null || key == _dismissedConnectionErrorKey) return null;
    // An unchanged runtime failure must not replace a separate operation's
    // message, including during the status read following permission preflight.
    if (!_lastErrorFromConnection && key == snapshot.connectionErrorKey) {
      return null;
    }
    return userFacingConnectionFailure(strings, next);
  }

  String? lastNotice;
  bool snapshotStreamDegraded = false;
  bool _userDisconnectedThisSession = false;
  UpdateCheckResult? updateResult;
  bool _manualCheckCompleted = false;
  bool get showCurrentVersion =>
      _manualCheckCompleted &&
      updateResult?.available == false &&
      updatePhase == UpdateOperationPhase.idle &&
      updateError == null;
  UpdateOperationPhase updatePhase = UpdateOperationPhase.idle;
  int updateDownloadedBytes = 0;
  int updateTotalBytes = 0;
  String? updateError;
  String? downloadedUpdatePath;
  GeoRulesList geoRules = const GeoRulesList();
  GeoRulesProgress? geoProgress;
  bool _geoOperationActive = false;
  bool get geoOperationActive => _geoOperationActive;
  Completer<void>? _geoIdle;
  final DateTime Function() _adsClock;
  _AdsRulesWork? _adsWork;
  Timer? _adsTimer;
  bool adsRulesBusy = false;
  bool adsRulesFailed = false;
  DateTime? get adsLastChecked {
    final value = _preferences?.getInt('ads_last_checked');
    return value == null ? null : DateTime.fromMillisecondsSinceEpoch(value);
  }

  bool get supportsLiveAds =>
      _engine is AdsRulesClient && (engineCapabilities?.liveAdsRules ?? false);
  List<UsqueProfile> profiles = <UsqueProfile>[UsqueProfile.defaultProfile()];
  String activeProfileId = UsqueProfile.defaultProfileId;
  Map<String, ProfileIdentityState> profileIdentityStates =
      <String, ProfileIdentityState>{};
  Map<String, ProfileIdentityStatus> profileIdentityStatuses =
      <String, ProfileIdentityStatus>{};

  Locale? _systemLocale;
  AppStrings get strings =>
      AppStrings(localePreference, systemLocale: _systemLocale);

  /// Keep system language changes in memory. The user's language preference
  /// stays "system", and desktop integrations receive the same catalog as UI.
  void noteSystemLocale(Locale locale) {
    if (_disposed || _systemLocale == locale) return;
    final previousCatalog = strings.catalogId;
    _systemLocale = locale;
    if (strings.catalogId != previousCatalog) _notifyListeners();
  }

  double? get updateProgress => updateTotalBytes <= 0
      ? null
      : (updateDownloadedBytes / updateTotalBytes).clamp(0.0, 1.0).toDouble();

  bool get updateOperationActive => switch (updatePhase) {
    UpdateOperationPhase.checking ||
    UpdateOperationPhase.downloading ||
    UpdateOperationPhase.verifying ||
    UpdateOperationPhase.installing => true,
    _ => false,
  };

  UsqueProfile _sharedNetwork = UsqueProfile.defaultProfile();
  UsqueProfile get sharedNetwork => _sharedNetwork;
  set sharedNetwork(UsqueProfile value) {
    // Legacy catalogs can use a full account profile as their shared copy.
    _sharedNetwork = value.privateNetwork.isEmpty && !value.meshInbound
        ? value
        : value.copyWith(privateNetwork: '', meshInbound: false);
  }

  NetworkSettingsState? _acceptedSettings;
  bool _profilesLoaded = false;
  Future<void>? _profileLoadWork;
  String? _profileLoadError;
  bool _initialStatusLoaded = false;
  bool _startupAutoConnectChecked = false;
  Timer? _bootstrapRetryTimer;
  Future<void>? _bootstrapWork;
  int _bootstrapGeneration = 0;
  int _dataGeneration = 0;
  bool _clearing = false;
  final Map<String, int> _identityReconnectIntents = {};
  final Set<String> _managedAccountIds = {};
  final List<void Function()> _pendingAccountViews = [];

  UsqueProfile get activeProfile {
    final account = profiles.firstWhere(
      (profile) => profile.id == activeProfileId,
      orElse: UsqueProfile.defaultProfile,
    );
    return _hydrateAccount(account);
  }

  /// Account confirmed by the running session. Its settings can arrive
  /// before the scene catalogue catches up to a new session.
  String? get runningAccountId {
    if (!snapshot.isConnected) return null;
    final settings = networkSettings.state;
    if (settings != null &&
        settings.runtimeObserved &&
        settings.sessionId != null &&
        settings.appliedProfile != null) {
      return settings.appliedProfile!.id;
    }
    return scenarios.runtimeConfirmed
        ? scenarios.catalog?.appliedAccountId
        : null;
  }

  String get homeAccountName {
    if (!snapshot.isConnected) return strings.accountName(activeProfile);
    final running = runningAccountId;
    if (running != null) {
      for (final account in profiles) {
        if (account.id == running) return strings.accountName(account);
      }
      return strings.get('scenario_unknown');
    }
    final settings = networkSettings.state;
    if (settings != null &&
        (!settings.runtimeObserved || settings.sessionId != null)) {
      return strings.get('scenario_unknown');
    }
    return strings.accountName(activeProfile);
  }

  EndpointSubscriptionTier? get activeAccountSubscriptionTier =>
      accountSubscriptionTierFor(activeProfile.id);

  EndpointSubscriptionTier? accountSubscriptionTierFor(String accountId) {
    final identity = identityStatus(accountId);
    if (identity.provider == IdentityProvider.zeroTrust) {
      return EndpointSubscriptionTier.zeroTrust;
    }
    return switch (identity.licenseState) {
      LicenseState.free => EndpointSubscriptionTier.free,
      LicenseState.warpPlus => EndpointSubscriptionTier.plus,
      _ => null,
    };
  }

  UsqueProfile _hydrateAccount(UsqueProfile account) {
    final zeroTrust =
        identityStatus(account.id).provider == IdentityProvider.zeroTrust;
    final subCatalog = endpointSubscriptions.catalog;
    // The catalogue reports the Engine's latest binding for its active
    // account. It supersedes a cached account copy that may predate a
    // deactivate, delete or tier change performed outside a settings save.
    final catalogOwnsAccount =
        subCatalog != null && subCatalog.activeAccountId == account.id;
    final String? subId;
    if (zeroTrust) {
      subId = catalogOwnsAccount
          ? subCatalog.activeSubscriptionId
          : account.endpointSubscriptionId;
    } else if (accountSubscriptionTierFor(account.id) == null) {
      subId = null;
    } else if (catalogOwnsAccount) {
      subId = subCatalog.activeSubscriptionId;
    } else {
      subId = sharedNetwork.endpointSubscriptionId;
    }
    return sharedNetwork.copyWith(
      privateNetwork: zeroTrust ? account.privateNetwork : '',
      meshInbound: zeroTrust && account.meshInbound,
      id: account.id,
      name: account.name,
      // The Engine keeps the underlying Automatic/Preset/Manual fallback in
      // shared storage and forces Custom only while a subscription is bound.
      endpointSelection: zeroTrust || subId != null
          ? EndpointSelection.custom
          : sharedNetwork.endpointSelection,
      endpointSubscriptionId: subId,
      clearEndpointSubscriptionId: subId == null,
      clearEndpointPresetRegion: subId != null,
      endpointIpv4: zeroTrust
          ? account.endpointIpv4
          : sharedNetwork.endpointIpv4,
      endpointIpv6: zeroTrust
          ? account.endpointIpv6
          : sharedNetwork.endpointIpv6,
    );
  }

  /// Warn for a saved override or a still-running custom session. A draft
  /// or a saved reset cannot describe what the active session is using.
  bool get hasCustomZeroTrustEndpointRisk {
    bool custom(UsqueProfile profile, {bool fallback = false}) {
      final identity = identityStatus(profile.id);
      if (identity.provider != IdentityProvider.zeroTrust) return false;
      if (profile.endpointSubscriptionId != null) return true;
      if (profile.endpointPresetRegion != null && !fallback) return false;
      final registeredV4 = InternetAddress.tryParse(
        identity.registeredEndpointIpv4,
      );
      final registeredV6 = InternetAddress.tryParse(
        identity.registeredEndpointIpv6,
      );
      if (registeredV4?.type != InternetAddressType.IPv4 ||
          registeredV6?.type != InternetAddressType.IPv6) {
        return false;
      }
      final v4 = InternetAddress.tryParse(profile.endpointIpv4);
      final v6 = InternetAddress.tryParse(profile.endpointIpv6);
      return v4 != null &&
          v6 != null &&
          (!listEquals(v4.rawAddress, registeredV4!.rawAddress) ||
              (!fallback &&
                  !listEquals(v6.rawAddress, registeredV6!.rawAddress)));
    }

    if (custom(activeProfile)) return true;
    final applied = networkSettings.state?.appliedProfile;
    return (snapshot.isConnected || snapshot.isTransitional) &&
        applied != null &&
        custom(
          applied,
          fallback: snapshot.endpointSource == 'manual_ipv4_fallback',
        );
  }

  void _captureSharedNetwork() {
    if (profiles.isEmpty) {
      sharedNetwork = UsqueProfile.defaultProfile();
      return;
    }
    final source = profiles.firstWhere(
      (profile) =>
          identityStatus(profile.id).provider != IdentityProvider.zeroTrust,
      orElse: () => profiles.first,
    );
    final zeroTrust =
        identityStatus(source.id).provider == IdentityProvider.zeroTrust;
    sharedNetwork = zeroTrust
        ? source.copyWith(
            endpointIpv4: UsqueProfile.defaultEndpointIpv4,
            endpointIpv6: UsqueProfile.defaultEndpointIpv6,
            // Zero Trust bindings are account-owned, never shared settings.
            clearEndpointSubscriptionId: true,
          )
        : source;
  }

  void _acceptNetworkSettings() {
    final state = networkSettings.state;
    if (identical(state, _acceptedSettings)) {
      _notifyListeners();
      return;
    }
    if (_acceptedSettings?.runtimeObserved == true &&
        state?.runtimeObserved == true &&
        _acceptedSettings!.sourceEpoch.isNotEmpty &&
        state!.sourceEpoch.isNotEmpty &&
        _acceptedSettings!.sourceEpoch != state.sourceEpoch) {
      _noteObservationGap();
    }
    final appliedRegionChanged =
        _acceptedSettings?.appliedProfile?.exitRegion !=
        state?.appliedProfile?.exitRegion;
    _acceptedSettings = state;
    if (appliedRegionChanged && state?.appliedProfile != null) {
      _observeRegion(snapshot);
    }
    scenarios.observeRuntime(state);
    scenarios.invalidate();
    final accountProfile = state?.storedProfile;
    if (accountProfile != null &&
        state?.persisted == true &&
        identityStatus(accountProfile.id).provider ==
            IdentityProvider.zeroTrust) {
      profiles = [
        for (final account in profiles)
          if (account.id == accountProfile.id)
            account.copyWith(
              privateNetwork: accountProfile.privateNetwork,
              meshInbound: accountProfile.meshInbound,
              endpointIpv4: accountProfile.endpointIpv4,
              endpointIpv6: accountProfile.endpointIpv6,
              endpointSubscriptionId: accountProfile.endpointSubscriptionId,
              clearEndpointSubscriptionId:
                  accountProfile.endpointSubscriptionId == null,
            )
          else
            account,
      ];
    }
    endpointSubscriptions.observeSettings();
    final stored = state?.sharedNetwork ?? state?.storedProfile;
    if (stored != null) {
      final managed =
          state?.sharedNetwork == null &&
          (_managedAccountIds.contains(stored.id) ||
              identityStatus(stored.id).provider == IdentityProvider.zeroTrust);
      sharedNetwork = managed
          ? stored.copyWith(
              endpointIpv4: sharedNetwork.endpointIpv4,
              endpointIpv6: sharedNetwork.endpointIpv6,
              endpointSubscriptionId: sharedNetwork.endpointSubscriptionId,
              clearEndpointSubscriptionId:
                  sharedNetwork.endpointSubscriptionId == null,
            )
          : stored;
    }
    _notifyListeners();
  }

  Future<void>? _initializationWork;
  String? startupError;

  Future<void> initialize() {
    // Widget rebuilds or a second caller must join the original startup. In
    // particular, metadata must not clear a catalog that already validated.
    if (defaultTargetPlatform == TargetPlatform.linux &&
        _engine is StartupProfileClient) {
      return _initializationWork ??= _initializeOnce().catchError((
        Object error,
      ) {
        if (_disposed) return;
        startupError = userFacingError(strings, error);
        GuiStartupObservation.instance.mark(3, failed: true);
        _initializationWork = null;
        _notifyListeners();
      });
    }
    return _initializeOnce();
  }

  Future<void> _initializeOnce() async {
    final dataGeneration = _dataGeneration;
    startupError = null;
    _notifyListeners();
    _bootstrapGeneration++;
    _preferences = await SharedPreferences.getInstance();
    GuiStartupObservation.instance.mark(3);
    if (_disposed || dataGeneration != _dataGeneration) return;
    adsRulesFailed = _preferences?.getBool('ads_check_failed') ?? false;
    onboardingComplete = _preferences?.getBool('onboarding_complete') ?? false;
    onboardingTermsAccepted =
        _preferences?.getBool('onboarding_terms_accepted') ?? false;
    onboardingStep = (_preferences?.getInt('onboarding_step') ?? 0).clamp(0, 3);
    _onboardingProfileId = _preferences?.getString('onboarding_profile_id');
    updateChecksEnabled =
        _preferences?.getBool('update_checks_enabled') ?? true;
    themePreference = _enumByName(
      ThemePreference.values,
      _preferences?.getString('theme'),
      ThemePreference.system,
    );
    localePreference = _enumByName(
      LocalePreference.values,
      _preferences?.getString('locale'),
      LocalePreference.system,
    );
    final startupEngine = _engine;
    final progressiveStartup =
        defaultTargetPlatform == TargetPlatform.linux &&
        startupEngine is StartupProfileClient;
    if (progressiveStartup) {
      profileIdentitiesLoading = true;
      try {
        final catalog = await (startupEngine as StartupProfileClient)
            .readStartupProfiles();
        GuiStartupObservation.instance.mark(5);
        if (_disposed || dataGeneration != _dataGeneration) return;
        profiles = catalog.profiles;
        activeProfileId = catalog.activeProfileId;
        // A metadata response is never evidence that credentials are usable.
        profileIdentityStates = {};
        profileIdentityStatuses = {};
        sharedNetwork = catalog.sharedNetwork ?? sharedNetwork;
      } on Object {
        // Keep the existing retry/error path when a sidecar cannot start.
        GuiStartupObservation.instance.mark(5, failed: true);
      }
    } else {
      await _loadProfiles();
    }
    if (_disposed || dataGeneration != _dataGeneration) {
      return;
    }
    if (!onboardingComplete && !progressiveStartup) {
      await refreshOnboardingPermissions();
      await refreshInitialIdentityState();
      if (_disposed || dataGeneration != _dataGeneration) return;
    }
    try {
      final launchTarget = await _engine.consumeLaunchTarget();
      if (_disposed || dataGeneration != _dataGeneration) return;
      if (launchTarget == 'profiles') {
        openAccounts();
      }
    } on Object {
      // A launcher shortcut is optional and must not block initialization.
    }
    try {
      final platformPreferences = await _engine.platformPreferences();
      if (_disposed || dataGeneration != _dataGeneration) return;
      startOnBoot = platformPreferences.startOnBoot;
      closeToTray = platformPreferences.closeToTray;
      trayAvailable = platformPreferences.trayAvailable;
      hideFromRecents = platformPreferences.hideFromRecents;
      hideFromRecentsKnown = true;
    } on Object {
      if (_disposed || dataGeneration != _dataGeneration) return;
      if (defaultTargetPlatform == TargetPlatform.android) {
        recentsSettingsError = true;
        lastError = strings.get('hide_recents_failed');
      }
    }
    if (defaultTargetPlatform == TargetPlatform.android) {
      try {
        final perApp = await _engine.perAppProxy();
        if (_disposed || dataGeneration != _dataGeneration) return;
        perAppProxy = perApp;
      } on Object {
        perAppProxy = const PerAppProxySettings();
      }
    }
    if (_engine.supportsSnapshotEvents) {
      unawaited(_subscribeToSnapshotEvents());
    }
    if (_disposed || dataGeneration != _dataGeneration) return;
    initialized = true;
    GuiStartupObservation.instance.mark(7);
    _notifyListeners();
    // Queue required startup reads before optional work on the serialized
    // desktop transport; an update host must not delay keyring validation.
    final bootstrap = _finishBootstrap();
    unawaited(diagnostics.restore(silent: true));
    unawaited(_updateDownloader.cleanupStale());
    if (updateChecksEnabled && !_startupUpdateCheckStarted) {
      _startupUpdateCheckStarted = true;
      unawaited(_checkForUpdates(manual: false, silent: true));
    }
    // Rendering can proceed after the deadline; a late bootstrap still checks
    // the user's current intent before it may auto-connect.
    await bootstrap.timeout(const Duration(seconds: 12), onTimeout: () {});
  }

  Future<void> _finishBootstrap() {
    final pending = _bootstrapWork;
    if (pending != null) return pending;
    final observation = _observationGeneration;
    late final Future<void> work;
    work = _bootstrapOnce().whenComplete(() {
      if (identical(_bootstrapWork, work)) {
        _bootstrapWork = null;
        if (!_disposed &&
            _observationVisible &&
            observation != _observationGeneration) {
          unawaited(_finishBootstrap());
        }
      }
    });
    _bootstrapWork = work;
    return work;
  }

  Future<void> _bootstrapOnce() async {
    final generation = _bootstrapGeneration;
    final intent = _connectionIntent;
    try {
      if (!_profilesLoaded) await _loadProfiles();
      if (!onboardingComplete &&
          defaultTargetPlatform == TargetPlatform.linux &&
          _engine is StartupProfileClient) {
        await refreshInitialIdentityState();
      }
      await Future.wait<void>([
        _refreshCapabilities(),
        refreshSnapshot(silent: true),
      ]);
      if (_disposed ||
          !_observationVisible ||
          generation != _bootstrapGeneration) {
        return;
      }
      final needsCapabilities =
          activeProfile.groupRouting?.enabled == true ||
          activeProfile.dataPlane == DataPlaneMode.l4Proxy ||
          activeProfile.tlsFingerprint != TlsFingerprint.defaultProfile ||
          activeProfile.vpnGate.enabled ||
          activeProfile.endpointPresetRegion != null ||
          (activeProfile.endpointSelection == EndpointSelection.automatic &&
              identityStatus(activeProfile.id).provider !=
                  IdentityProvider.zeroTrust);
      if (!_profilesLoaded ||
          !_initialStatusLoaded ||
          (needsCapabilities && engineCapabilities == null)) {
        _scheduleBootstrapRetry();
        return;
      }
      _bootstrapRetryTimer?.cancel();
      _bootstrapRetryTimer = null;
      unawaited(maintainAdsRules());
      if (!_startupAutoConnectChecked) {
        _startupAutoConnectChecked = true;
        if (intent == _connectionIntent && _shouldAutoConnectOnStart()) {
          await connectOrDisconnect(background: true);
        }
      }
      unawaited(_maintainStandby());
      unawaited(_checkRegionMigration());
    } on Object {
      if (!_disposed && generation == _bootstrapGeneration) {
        _scheduleBootstrapRetry();
      }
    }
  }

  void _scheduleBootstrapRetry() {
    _bootstrapRetryTimer?.cancel();
    if (_disposed || !_observationVisible) return;
    _bootstrapRetryTimer = Timer(const Duration(seconds: 2), () {
      _bootstrapRetryTimer = null;
      if (!_disposed && _observationVisible) unawaited(_finishBootstrap());
    });
  }

  Future<void> _ensureConnectionInputs() async {
    if (!_profilesLoaded) await _loadProfiles();
    if (!_profilesLoaded) {
      throw const EngineException(
        'ENGINE_UNAVAILABLE',
        'The saved accounts are not available.',
      );
    }
    if (engineCapabilities == null) await _refreshCapabilities();
  }

  bool _shouldAutoConnectOnStart() {
    return onboardingComplete &&
        !_userDisconnectedThisSession &&
        activeProfile.autoConnect &&
        identityState(activeProfile.id) == ProfileIdentityState.ready &&
        !snapshot.isConnected &&
        !snapshot.isTransitional;
  }

  Future<void> _loadProfiles() {
    final pending = _profileLoadWork;
    if (pending != null) return pending;
    if (defaultTargetPlatform == TargetPlatform.linux &&
        _engine is StartupProfileClient) {
      profileIdentitiesLoading = true;
      _notifyListeners();
    }
    final generation = _dataGeneration;
    late final Future<void> work;
    work = _loadProfilesOnce().whenComplete(() {
      if (identical(_profileLoadWork, work)) _profileLoadWork = null;
      if (!_disposed && generation == _dataGeneration) {
        profileIdentitiesLoading = false;
        _notifyListeners();
      }
    });
    _profileLoadWork = work;
    return work;
  }

  Future<void> _loadProfilesOnce() async {
    final generation = _bootstrapGeneration;
    final preferences = _preferences;
    final raw = preferences?.getString(_profilesKey);
    var legacyProfiles = <UsqueProfile>[UsqueProfile.defaultProfile()];
    var legacyActiveProfileId = legacyProfiles.first.id;
    if (preferences != null && raw != null) {
      try {
        if (utf8.encode(raw).length > _maximumProfilePayloadBytes) {
          throw const FormatException('Profile data exceeds the safety limit');
        }
        final decoded = jsonDecode(raw);
        if (decoded is! Map<String, dynamic> ||
            decoded['schema_version'] != _profileSchemaVersion ||
            decoded['profiles'] is! List) {
          throw const FormatException('Unsupported profile schema');
        }
        final decodedProfiles = (decoded['profiles'] as List<dynamic>)
            .map((value) {
              if (value is! Map) {
                throw const FormatException('Invalid profile entry');
              }
              return UsqueProfile.fromMap(Map<String, Object?>.from(value));
            })
            .toList(growable: false);
        if (decodedProfiles.isEmpty || decodedProfiles.length > 128) {
          throw const FormatException('Invalid profile count');
        }
        final ids = decodedProfiles.map((profile) => profile.id).toSet();
        if (ids.length != decodedProfiles.length) {
          throw const FormatException('Duplicate profile ID');
        }
        final active = decoded['active_profile_id'];
        if (active is! String || !ids.contains(active)) {
          throw const FormatException('Active profile is missing');
        }
        legacyProfiles = decodedProfiles;
        legacyActiveProfileId = active;
      } on Object {
        await preferences.setString(_corruptProfilesBackupKey, raw);
        await preferences.remove(_profilesKey);
        lastError = strings.get('accounts_reset');
      }
    }

    if (!profileIdentitiesLoading) {
      profiles = legacyProfiles;
      activeProfileId = legacyActiveProfileId;
    }
    try {
      final catalog = await _engine.importLegacyProfiles(
        legacyProfiles,
        legacyActiveProfileId,
      );
      if (_disposed || generation != _bootstrapGeneration) return;
      _profilesLoaded = true;
      if (lastError == _profileLoadError) lastError = null;
      _profileLoadError = null;
      profiles = catalog.profiles;
      activeProfileId = catalog.activeProfileId;
      profileIdentityStates = catalog.identityStates;
      profileIdentityStatuses = catalog.identityStatuses;
      _captureSharedNetwork();
      sharedNetwork = catalog.sharedNetwork ?? sharedNetwork;
      _rememberManagedAccounts();
      if (preferences?.containsKey(_profilesKey) ?? false) {
        await preferences?.remove(_profilesKey);
      }
      GuiStartupObservation.instance.mark(6);
    } on Object catch (error) {
      GuiStartupObservation.instance.mark(6, failed: true);
      if (!_disposed &&
          generation == _bootstrapGeneration &&
          lastError == null) {
        lastError = _profileLoadError = userFacingError(strings, error);
      }
    }
  }

  T _enumByName<T extends Enum>(List<T> values, String? name, T fallback) {
    for (final value in values) {
      if (value.name == name) {
        return value;
      }
    }
    return fallback;
  }

  void selectSection(AppSection value) {
    if (!availableSections.contains(value)) return;
    section = value;
    _syncScenarioVisibility();
    _notifyListeners();
  }

  // An event stream reopened during recovery starts with VPN unavailable.
  // It does not publish a second capability set when cleanup finishes.
  bool _checkingIdleTunnel = false;
  bool get _idleForTunnelCheck =>
      !_disposed &&
      !_clearing &&
      !_macosServiceBusy &&
      _exitCleanup == null &&
      snapshot.phase == ConnectionPhase.disconnected &&
      !snapshot.pendingCleanup;

  void _recheckIdleTunnelSupport() {
    if (_checkingIdleTunnel ||
        !_idleForTunnelCheck ||
        engineCapabilities?.vpn != false ||
        (defaultTargetPlatform != TargetPlatform.macOS &&
            defaultTargetPlatform != TargetPlatform.linux)) {
      return;
    }
    _checkingIdleTunnel = true;
    unawaited(
      _refreshCapabilities(idleOnly: true).whenComplete(() {
        _checkingIdleTunnel = false;
      }),
    );
  }

  Future<void> _refreshCapabilities({bool idleOnly = false}) async {
    final generation = _dataGeneration;
    final observed = engineCapabilities;
    EngineCapabilities? value;
    try {
      value = await _engine.getCapabilities();
    } on Object {
      // Older engines have no optional quality surface.
    }
    if (_disposed || generation != _dataGeneration || _clearing) return;
    if (idleOnly &&
        (!_idleForTunnelCheck || !identical(observed, engineCapabilities))) {
      return;
    }
    if (value != null) {
      engineCapabilities = value;
      _notifyListeners();
    } else if (_desktopPerAppRevision != null) {
      // Keep the editor reachable for retry, but retire its write authority.
      _desktopPerAppRevision = null;
      _notifyListeners();
    }
  }

  Future<bool> finishOnboarding({
    IdentityProvisioningMethod method = IdentityProvisioningMethod.register,
    bool useP384 = false,
    String? licenseKey,
    String? teamName,
    String? callbackUri,
    IdentityConfigurationFile? configuration,
  }) async {
    if (!_canEnroll(useP384)) return false;
    if (_disposed || _clearing || _onboardingSubmitting) return false;
    if (!onboardingTermsAccepted) {
      lastError = strings.get('terms_accept');
      _notifyListeners();
      return false;
    }
    final generation = _dataGeneration;
    final engine = _engine;
    if (engine is! InitialIdentityClient) {
      onboardingPhase = OnboardingPhase.unavailable;
      lastError = strings.get('onboarding_unavailable');
      _notifyListeners();
      return false;
    }
    _onboardingSubmitting = true;
    final submissionToken = Object();
    _onboardingSubmissionToken = submissionToken;
    try {
      return await _run(() async {
            if (_disposed || generation != _dataGeneration || _clearing) return;
            if (!await _checkInitialIdentityForUserAction()) return;
            if (initialIdentityState?.phase == InitialIdentityPhase.pending) {
              return;
            }
            if ((onboardingPhase == OnboardingPhase.interrupted ||
                    onboardingPhase == OnboardingPhase.failed) &&
                initialIdentityState?.operationId.isNotEmpty == true) {
              final previous = initialIdentityState!;
              final profile = profiles.firstWhere(
                (profile) => profile.id == previous.profileId,
              );
              final resumed = await (engine as InitialIdentityClient)
                  .initializeIdentity(
                    profile,
                    operationId: previous.operationId,
                    method: IdentityProvisioningMethod.register,
                    resumeOnly: true,
                  );
              if (_disposed || generation != _dataGeneration || _clearing) {
                return;
              }
              _acceptInitialIdentityState(resumed, profile.id);
              if (resumed.phase == InitialIdentityPhase.failed &&
                  const {
                    'INITIAL_IDENTITY_REPAIR_REQUIRED',
                    'INITIAL_IDENTITY_CLEANUP_REQUIRED',
                  }.contains(resumed.errorCode)) {
                return;
              }
            }
            if (onboardingPhase != OnboardingPhase.ready) {
              if (onboardingPhase == OnboardingPhase.reconciling ||
                  onboardingPhase == OnboardingPhase.unavailable) {
                return;
              }
              // An unusable file fails here, before any setup state changes.
              if (method == IdentityProvisioningMethod.importConfig) {
                _configurationClient(configuration);
              }
              final profileId = _onboardingProfileId ?? activeProfileId;
              final profile = profiles.firstWhere(
                (profile) => profile.id == profileId,
              );
              final savedProfile = await _writePreference(
                (preferences) =>
                    preferences.setString('onboarding_profile_id', profileId),
              );
              if (_disposed || generation != _dataGeneration || _clearing) {
                return;
              }
              if (!savedProfile) {
                throw const EngineException(
                  'LOCAL_PREFERENCES_FAILED',
                  'Setup could not be saved.',
                );
              }
              _onboardingProfileId = profileId;
              _onboardingOperationId = newOperationUuid();
              onboardingPhase = OnboardingPhase.submitting;
              _notifyListeners();
              try {
                final operationId = _onboardingOperationId!;
                final state = method == IdentityProvisioningMethod.importConfig
                    ? await _configurationClient(
                        configuration,
                      ).initializeIdentityFromConfiguration(
                        profile,
                        operationId: operationId,
                        file: configuration!,
                        teamName: teamName,
                      )
                    : await (engine as InitialIdentityClient)
                          .initializeIdentity(
                            profile,
                            operationId: operationId,
                            useP384: useP384,
                            method: method,
                            licenseKey: licenseKey,
                            teamName: teamName,
                            callbackUri: callbackUri,
                          );
                if (_disposed || generation != _dataGeneration || _clearing) {
                  return;
                }
                _acceptInitialIdentityState(state, profileId);
              } on Object {
                if (_disposed || generation != _dataGeneration || _clearing) {
                  return;
                }
                // A failed IPC response cannot establish that a mutating request failed.
                onboardingPhase = OnboardingPhase.reconciling;
                if (!await refreshInitialIdentityState()) {
                  _scheduleOnboardingPoll();
                  return;
                }
                if (initialIdentityState?.phase ==
                    InitialIdentityPhase.pending) {
                  return;
                }
                if (onboardingPhase != OnboardingPhase.ready) rethrow;
              }
              if (onboardingPhase != OnboardingPhase.ready) return;
            }
            if (initialIdentityState?.reused == true &&
                initialIdentityState!.operationId.isNotEmpty) {
              final profileId = initialIdentityState!.profileId;
              final profile = profiles.firstWhere(
                (profile) => profile.id == profileId,
              );
              final confirmed = await (engine as InitialIdentityClient)
                  .initializeIdentity(
                    profile,
                    operationId: initialIdentityState!.operationId,
                    method: IdentityProvisioningMethod.register,
                    resumeOnly: true,
                  );
              if (_disposed || generation != _dataGeneration || _clearing) {
                return;
              }
              _acceptInitialIdentityState(confirmed, profileId);
              if (onboardingPhase != OnboardingPhase.ready) return;
            }
            await _refreshProfileCatalog();
            if (_disposed || generation != _dataGeneration || _clearing) return;
            final saved = await _writePreference(
              (preferences) =>
                  onboardingCompletionWriter?.call() ??
                  preferences.setBool('onboarding_complete', true),
            );
            if (_disposed || generation != _dataGeneration || _clearing) return;
            if (!saved) {
              throw const EngineException(
                'LOCAL_PREFERENCES_FAILED',
                'Setup could not be saved.',
              );
            }
            onboardingComplete = true;
            _onboardingPollTimer?.cancel();
          }, affectsConnection: false) &&
          onboardingComplete;
    } finally {
      if (generation == _dataGeneration &&
          identical(_onboardingSubmissionToken, submissionToken)) {
        _onboardingSubmitting = false;
        _onboardingSubmissionToken = null;
      }
      _notifyListeners();
    }
  }

  Future<bool> _writePreference(
    Future<bool> Function(SharedPreferences preferences) write,
  ) {
    final generation = _dataGeneration;
    final work = _preferenceWrites.then((_) async {
      if (_disposed || generation != _dataGeneration || _clearing) return false;
      final preferences = _preferences ??=
          await SharedPreferences.getInstance();
      if (_disposed || generation != _dataGeneration || _clearing) return false;
      // SharedPreferences mutates its cache before the platform confirms the
      // write. Restore it before another queued operation can read a refusal.
      var saved = false;
      try {
        saved = await write(preferences);
        return saved;
      } finally {
        if (!saved) await preferences.reload();
      }
    });
    _preferenceWrites = work.then<void>(
      (_) {},
      onError: (Object _, StackTrace _) {},
    );
    return work;
  }

  Future<bool> setOnboardingTermsAccepted(bool accepted) async {
    if (_disposed || _clearing) return false;
    final generation = _dataGeneration;
    try {
      final saved = await _writePreference(
        (preferences) =>
            preferences.setBool('onboarding_terms_accepted', accepted),
      );
      if (_disposed || generation != _dataGeneration || _clearing) return false;
      if (saved) {
        onboardingTermsAccepted = accepted;
      } else {
        lastError = strings.get('operation_failed');
      }
      _notifyListeners();
      return saved;
    } on Object catch (error) {
      if (_disposed || generation != _dataGeneration || _clearing) return false;
      lastError = userFacingError(strings, error);
      _notifyListeners();
      return false;
    }
  }

  Future<void> setOnboardingStep(int step) async {
    if (_disposed || _clearing) return;
    final generation = _dataGeneration;
    onboardingStep = step.clamp(0, 3);
    final savedStep = onboardingStep;
    try {
      final saved = await _writePreference(
        (preferences) => preferences.setInt('onboarding_step', savedStep),
      );
      if (_disposed || generation != _dataGeneration || _clearing) return;
      if (!saved) {
        lastError = strings.get('operation_failed');
      }
    } on Object catch (error) {
      if (!_disposed && generation == _dataGeneration && !_clearing) {
        lastError = userFacingError(strings, error);
      }
    }
    if (!_disposed && generation == _dataGeneration && !_clearing) {
      _notifyListeners();
    }
  }

  Future<void> refreshOnboardingPermissions() async {
    if (!requiresOnboardingPermissions || _disposed || _clearing) return;
    final generation = _dataGeneration;
    final engine = _engine;
    if (engine is! OnboardingPermissionsClient) return;
    try {
      final value = await (engine as OnboardingPermissionsClient)
          .getOnboardingPermissions();
      if (_disposed || generation != _dataGeneration || _clearing) return;
      onboardingPermissions = value;
      _notifyListeners();
    } on Object catch (error) {
      if (_disposed || generation != _dataGeneration || _clearing) return;
      onboardingPermissions = null;
      lastError = userFacingError(strings, error);
      _notifyListeners();
    }
  }

  Future<bool> prepareOnboardingPermissions() async {
    if (_disposed || _clearing || onboardingPermissionsBusy) return false;
    final engine = _engine;
    if (!requiresOnboardingPermissions) return true;
    if (engine is! OnboardingPermissionsClient) return false;
    final generation = _dataGeneration;
    onboardingPermissionsBusy = true;
    lastError = null;
    _notifyListeners();
    try {
      final state = await (engine as OnboardingPermissionsClient)
          .prepareOnboardingPermissions();
      if (_disposed || generation != _dataGeneration || _clearing) return false;
      onboardingPermissions = state;
      return true;
    } on Object catch (error) {
      if (_disposed || generation != _dataGeneration || _clearing) return false;
      lastError = userFacingError(strings, error);
      return false;
    } finally {
      if (generation == _dataGeneration) onboardingPermissionsBusy = false;
      _notifyListeners();
    }
  }

  Future<bool> refreshInitialIdentityState() {
    final pending = _initialIdentityRefresh;
    if (pending != null) return pending;
    late final Future<bool> work;
    work = _readInitialIdentityState().whenComplete(() {
      if (identical(work, _initialIdentityRefresh)) {
        _initialIdentityRefresh = null;
      }
    });
    _initialIdentityRefresh = work;
    return work;
  }

  Future<bool> _checkInitialIdentityForUserAction() async {
    if (defaultTargetPlatform == TargetPlatform.macOS &&
        _engine is MacosKeychainClient) {
      await _initialIdentityRefresh;
      return _readInitialIdentityState(allowKeychainInteraction: true);
    }
    return refreshInitialIdentityState();
  }

  Future<bool> resumeInitialIdentityState() async {
    if (_disposed || _clearing || busy || _onboardingSubmitting) return false;
    if (!await _checkInitialIdentityForUserAction()) return false;
    final state = initialIdentityState;
    final engine = _engine;
    if (state == null ||
        state.operationId.isEmpty ||
        state.phase == InitialIdentityPhase.pending ||
        engine is! InitialIdentityClient ||
        !onboardingTermsAccepted) {
      return true;
    }
    final generation = _dataGeneration;
    return _run(() async {
      final profile = profiles.firstWhere(
        (profile) => profile.id == state.profileId,
      );
      final resumed = await (engine as InitialIdentityClient)
          .initializeIdentity(
            profile,
            operationId: state.operationId,
            method: IdentityProvisioningMethod.register,
            resumeOnly: true,
          );
      if (_disposed || generation != _dataGeneration || _clearing) return;
      _acceptInitialIdentityState(resumed, profile.id);
      if (resumed.phase == InitialIdentityPhase.completed) {
        await _refreshProfileCatalog();
      }
    }, affectsConnection: false);
  }

  Future<bool> _readInitialIdentityState({
    bool allowKeychainInteraction = false,
  }) async {
    final engine = _engine;
    if (_disposed || _clearing || onboardingComplete) return false;
    if (engine is! InitialIdentityClient) {
      onboardingPhase = OnboardingPhase.unavailable;
      _notifyListeners();
      return false;
    }
    final generation = _dataGeneration;
    final profileId = _onboardingProfileId ?? activeProfileId;
    try {
      final state = allowKeychainInteraction && engine is MacosKeychainClient
          ? await (engine as MacosKeychainClient).getInitialIdentityState(
              profileId,
              allowKeychainInteraction: true,
            )
          : await (engine as InitialIdentityClient).getInitialIdentityState(
              profileId,
            );
      if (_disposed || generation != _dataGeneration || _clearing) return false;
      _acceptInitialIdentityState(state, profileId);
      if (state.phase == InitialIdentityPhase.completed) {
        await _refreshProfileCatalog();
        if (_disposed || generation != _dataGeneration || _clearing) {
          return false;
        }
      }
      _notifyListeners();
      return true;
    } on Object catch (error) {
      if (_disposed || generation != _dataGeneration || _clearing) return false;
      if (error is EngineException &&
          const {
            'PROFILE_NOT_FOUND',
            'INITIAL_IDENTITY_STATE_FAILED',
          }.contains(error.code)) {
        try {
          await _refreshProfileCatalog().timeout(const Duration(seconds: 5));
          if (_disposed || generation != _dataGeneration || _clearing) {
            return false;
          }
          if (!profiles.any((profile) => profile.id == profileId)) {
            final removed = await _writePreference((preferences) async {
              return await preferences.remove('onboarding_profile_id') &&
                  await preferences.setInt('onboarding_step', 0);
            });
            if (_disposed || generation != _dataGeneration || _clearing) {
              return false;
            }
            if (!removed) {
              throw const EngineException(
                'LOCAL_PREFERENCES_FAILED',
                'Setup could not be saved.',
              );
            }
            _onboardingProfileId = null;
            _onboardingOperationId = null;
            initialIdentityState = null;
            onboardingStep = 0;
            _onboardingPollTimer?.cancel();
            await _readInitialIdentityState();
            if (_disposed || generation != _dataGeneration || _clearing) {
              return false;
            }
            lastError = strings.get('onboarding_interrupted');
            _notifyListeners();
            // A Finish action for a removed account cannot target its replacement.
            return false;
          }
        } on Object {
          // An unavailable catalog never establishes that an account was deleted.
        }
      }
      final unsupported =
          error is EngineException &&
          const {
            'INITIAL_IDENTITY_UNSUPPORTED',
            'ENGINE_UNAVAILABLE',
            'INVALID_REQUEST',
          }.contains(error.code);
      onboardingPhase = unsupported
          ? OnboardingPhase.unavailable
          : OnboardingPhase.reconciling;
      lastError = unsupported
          ? strings.get('onboarding_unavailable')
          : userFacingError(strings, error);
      if (error is EngineException &&
          error.code == 'MACOS_KEYCHAIN_ACCESS_REQUIRED') {
        _onboardingPollTimer?.cancel();
      } else if (!unsupported) {
        _scheduleOnboardingPoll();
      }
      _notifyListeners();
      return false;
    }
  }

  void _acceptInitialIdentityState(
    InitialIdentityState state,
    String profileId,
  ) {
    if (state.profileId != profileId) {
      throw const FormatException('Setup account mismatch');
    }
    initialIdentityState = state;
    _onboardingProfileId = profileId;
    _onboardingOperationId = state.operationId.isEmpty
        ? null
        : state.operationId;
    onboardingPhase = switch (state.phase) {
      InitialIdentityPhase.idle => OnboardingPhase.idle,
      InitialIdentityPhase.pending => OnboardingPhase.reconciling,
      InitialIdentityPhase.interrupted => OnboardingPhase.interrupted,
      InitialIdentityPhase.completed => OnboardingPhase.ready,
      InitialIdentityPhase.failed => OnboardingPhase.failed,
    };
    if (state.phase == InitialIdentityPhase.failed &&
        state.errorCode.isNotEmpty) {
      lastError = userFacingFailure(strings, code: state.errorCode);
    }
    if (state.phase == InitialIdentityPhase.pending) {
      _scheduleOnboardingPoll();
    } else {
      _onboardingPollTimer?.cancel();
    }
    _notifyListeners();
  }

  void _scheduleOnboardingPoll() {
    _onboardingPollTimer?.cancel();
    _onboardingPollTimer = Timer(const Duration(seconds: 2), () {
      if (!_disposed && !_clearing && !onboardingComplete) {
        unawaited(refreshInitialIdentityState());
      }
    });
  }

  void _requireDataPlaneCapability(UsqueProfile profile) {
    if (profile.tlsFingerprint != TlsFingerprint.defaultProfile &&
        !(engineCapabilities?.tlsFingerprints.contains(
              profile.tlsFingerprint,
            ) ??
            false)) {
      throw EngineException(
        'TLS_FINGERPRINT_UNSUPPORTED',
        strings.get('tls_fingerprint_unsupported'),
      );
    }
    if (profile.endpointPresetRegion != null &&
        !(engineCapabilities?.endpointPresets ?? false)) {
      throw EngineException(
        'ENDPOINT_PRESETS_UNSUPPORTED',
        strings.get('endpoint_preset_unsupported'),
      );
    }
    if (profile.endpointSelection == EndpointSelection.automatic &&
        identityStatus(profile.id).provider != IdentityProvider.zeroTrust &&
        !(engineCapabilities?.automaticEndpoints ?? false)) {
      throw EngineException(
        'AUTOMATIC_ENDPOINTS_UNSUPPORTED',
        strings.get('endpoint_unsupported'),
      );
    }
    if (profile.vpnGate.enabled && !(engineCapabilities?.vpnGateTcp ?? false)) {
      throw EngineException('VPN_GATE_UNSUPPORTED', strings.vpnGateUnsupported);
    }
    if (profile.dataPlane == DataPlaneMode.l4Proxy &&
        !(engineCapabilities?.l4Available ?? false)) {
      throw EngineException('L4_UNSUPPORTED', strings.get('l4_unsupported'));
    }
  }

  bool get needsDisconnectCleanup => _needsDisconnectCleanup(snapshot);

  bool _needsDisconnectCleanup(EngineSnapshot value) =>
      value.needsDisconnectCleanup ||
      (_proxyCleanupIntent == _connectionIntent &&
          value.phase == ConnectionPhase.error &&
          value.errorCode != 'WINDOWS_RECOVERY_BLOCKED');

  bool _connectionErrorNeedsReadback(EngineSnapshot value) {
    final code = value.errorCode ?? '';
    return _verifyConnectionErrorsAfterCancel &&
        value.phase == ConnectionPhase.error &&
        (snapshot.phase != ConnectionPhase.error ||
            value.connectionErrorKey != snapshot.connectionErrorKey) &&
        !_needsDisconnectCleanup(value) &&
        !code.startsWith('WINDOWS_RECOVERY_') &&
        !code.startsWith('SYSTEM_PROXY_') &&
        code != 'MACOS_PROXY_AGENT_REQUIRED';
  }

  bool get canDisconnectProtectedError =>
      snapshot.phase == ConnectionPhase.error &&
      snapshot.errorCode != 'WINDOWS_RECOVERY_BLOCKED' &&
      (snapshot.killSwitchState == 'active' ||
          snapshot.killSwitchState == 'error' ||
          snapshot.tunnelInterfacePresent ||
          needsDisconnectCleanup);

  bool get connectionActionDisconnects =>
      snapshot.isConnected ||
      snapshot.isTransitional ||
      hasPendingConnectionStart ||
      canDisconnectProtectedError;

  Future<void> disconnect() async {
    if (_exitCleanup != null ||
        snapshot.phase == ConnectionPhase.disconnecting) {
      return;
    }
    if (!snapshot.isConnected &&
        !snapshot.isTransitional &&
        !hasPendingConnectionStart &&
        !canDisconnectProtectedError) {
      return;
    }
    _verifyConnectionErrorsAfterCancel =
        snapshot.isTransitional || hasPendingConnectionStart;
    final retryingProxyCleanup = _proxyCleanupIntent == _connectionIntent;
    final stop = _ConnectionCommand(
      ++_connectionIntent,
      _pendingConnection?.latest ?? snapshot,
      stopping: true,
    );
    if (retryingProxyCleanup) _proxyCleanupIntent = stop.intent;
    _pendingConnection = stop;
    _dismissedConnectionErrorKey = null;
    snapshot = EngineSnapshot(
      phase: ConnectionPhase.disconnecting,
      vpnGate: snapshot.vpnGate,
      chainExit: snapshot.chainExit,
      killSwitchState: snapshot.killSwitchState,
      tunnelInterfacePresent: snapshot.tunnelInterfacePresent,
      platformLockdown: snapshot.platformLockdown,
      alwaysOn: snapshot.alwaysOn,
    );
    await _run(
      () async {
        _userDisconnectedThisSession = true;
        unawaited(_stopStandby(release: false));
        stop.dispatch();
        await _acceptConnectionReply(stop, await _engine.disconnect());
        if (stop.intent != _connectionIntent) return;
        if (snapshot.phase == ConnectionPhase.disconnected &&
            !snapshotStreamDegraded) {
          _stopPolling();
        } else if (!_engine.supportsSnapshotEvents || snapshotStreamDegraded) {
          _startPolling(force: snapshotStreamDegraded);
        }
      },
      connectionIntent: stop.intent,
      connectionCommand: stop,
    );
  }

  Future<void> connectOrDisconnect({bool background = false}) async {
    if (!connectionActionEnabled) return;
    if (snapshot.isConnected ||
        snapshot.isTransitional ||
        hasPendingConnectionStart ||
        needsDisconnectCleanup) {
      await disconnect();
      return;
    }
    await _startConnection(retry: false, background: background);
  }

  Future<void> retry() =>
      needsDisconnectCleanup ? disconnect() : _startConnection(retry: true);

  Future<void> _startConnection({
    required bool retry,
    bool background = false,
  }) async {
    if (_disposed || _clearing || _exitCleanup != null) return;
    final start = _ConnectionCommand(
      ++_connectionIntent,
      _pendingConnection?.latest ?? snapshot,
    );
    _pendingConnection = start;
    _dismissedConnectionErrorKey = null;
    final previousFailure = snapshot.phase == ConnectionPhase.error;
    snapshot = EngineSnapshot(
      phase: retry && snapshot.phase == ConnectionPhase.degraded
          ? ConnectionPhase.reconnecting
          : ConnectionPhase.preparing,
      sessionCongestionControl: retry
          ? snapshot.sessionCongestionControl
          : null,
      dataPlane: retry ? snapshot.dataPlane : null,
      l4: retry ? snapshot.l4 : null,
      vpnGate: previousFailure ? const VpnGateStatus() : snapshot.vpnGate,
      chainExit: previousFailure ? const ChainExitStatus() : snapshot.chainExit,
      killSwitchState: snapshot.killSwitchState,
      tunnelInterfacePresent: snapshot.tunnelInterfacePresent,
      platformLockdown: snapshot.platformLockdown,
      alwaysOn: snapshot.alwaysOn,
    );
    final success = await _run(
      () => withControlOperation(() async {
        await _ensureConnectionInputs();
        if (start.intent != _connectionIntent) return;
        await flushProfileWrites();
        if (!await scenarios.synchronizeActivation()) {
          throw EngineException(
            'SCENARIO_RESULT_UNKNOWN',
            strings.get('scenario_confirm_before_connect'),
          );
        }
        if (start.intent != _connectionIntent) return;
        if (!retry && !identityState(activeProfile.id).canConnect) {
          throw const EngineException(
            'IDENTITY_SETUP_REQUIRED',
            'This profile needs a valid Consumer WARP identity before it can connect.',
          );
        }
        _requireDataPlaneCapability(activeProfile);
        start.dispatch();
        final EngineSnapshot reply;
        final engine = _engine;
        if (retry) {
          reply = await engine.retry();
        } else if (background &&
            defaultTargetPlatform == TargetPlatform.macOS &&
            engine is MacosKeychainClient) {
          reply = await (engine as MacosKeychainClient).connect(
            activeProfile,
            background: true,
          );
        } else {
          reply = await engine.connect(activeProfile);
        }
        await _acceptConnectionReply(start, reply);
      }),
      connectionIntent: start.intent,
      connectionCommand: start,
    );
    if (success &&
        start.intent == _connectionIntent &&
        (snapshot.isConnected || snapshot.isTransitional) &&
        (!_engine.supportsSnapshotEvents || snapshotStreamDegraded)) {
      _startPolling(force: snapshotStreamDegraded);
    }
  }

  Future<void> _acceptConnectionReply(
    _ConnectionCommand command,
    EngineSnapshot reply,
  ) async {
    if (command.intent != _connectionIntent) return;
    command.acknowledged = true;
    final observed = command.afterDispatch;
    // Retire polls initiated before this acknowledgement. Both control reads
    // and stream events can carry a newer state than the command's reply.
    _snapshotRevision++;
    if (observed == null || observed == reply) {
      command.latest = observed ?? reply;
      snapshot = command.latest;
      return;
    }
    if (!command.sawChange) {
      command.latest = command.stopping && _needsDisconnectCleanup(observed)
          ? observed
          : reply;
      snapshot = command.latest;
    }

    // These channels share no sequence number. Read after the reply instead
    // of inferring chronology from Connected, Disconnected or Error.
    _notifyListeners();
    final observations = command.acceptedObservations;
    try {
      final confirmed = await _engine.snapshot();
      if (command.intent == _connectionIntent &&
          command.acceptedObservations == observations) {
        command.latest = confirmed;
        snapshot = confirmed;
      }
    } on Exception {
      // Keep the accepted reply or the latest independent observation.
    }
  }

  Future<void> disconnectForExit() {
    final pending = _exitCleanup;
    if (pending != null) return pending;
    late final Future<void> cleanup;
    cleanup = _disconnectForExit().whenComplete(() {
      if (identical(_exitCleanup, cleanup)) _exitCleanup = null;
      _notifyListeners();
    });
    _exitCleanup = cleanup;
    _notifyListeners();
    return cleanup;
  }

  Future<void> _disconnectForExit() async {
    _connectionIntent++;
    await _preferenceWrites;
    await LinuxPreferencesStore.flushPending();
    // Some accepted account writes (for example identity changes) run outside
    // the settings queue. New operations are fenced while these settle.
    await Future.wait(_pendingOperations.map((operation) => operation.future));
    // Account and network edits share a queue above the Engine's RPC queue.
    // Drain already queued edits before the final stop can overtake them.
    await flushProfileWrites();
    final requiresCleanupConfirmation =
        defaultTargetPlatform == TargetPlatform.macOS;
    // A disconnected snapshot can still have a startup rollback or proxy
    // restoration pending. macOS Disconnect acknowledges completed cleanup,
    // so always ask the Engine rather than trusting the cached phase.
    if (requiresCleanupConfirmation ||
        snapshot.phase != ConnectionPhase.disconnected) {
      try {
        snapshot = await _engine.disconnect();
        _notifyListeners();
        if (requiresCleanupConfirmation &&
            (snapshot.phase != ConnectionPhase.disconnected ||
                snapshot.errorCode != null)) {
          throw const EngineException(
            'DISCONNECT_CLEANUP_FAILED',
            'Disconnection cleanup has not completed. Retry Disconnect before quitting.',
          );
        }
      } on Object {
        if (requiresCleanupConfirmation) rethrow;
        // The native disconnect path is fail-fast; exit must not leave the UI
        // alive indefinitely if the cleanup acknowledgement is unavailable.
      }
    }
  }

  Future<void> refreshSnapshot({bool silent = false}) {
    if (_disposed || _clearing || !_observationVisible) {
      return Future<void>.value();
    }
    final pending = _snapshotRefresh;
    if (pending != null) return pending;
    final observation = _observationGeneration;
    late final Future<void> work;
    work = _refreshSnapshotOnce(silent: silent).whenComplete(() {
      if (identical(_snapshotRefresh, work)) {
        _snapshotRefresh = null;
        if (!_disposed &&
            !_clearing &&
            _observationVisible &&
            observation != _observationGeneration) {
          unawaited(refreshSnapshot(silent: true));
        }
      }
    });
    _snapshotRefresh = work;
    return work;
  }

  Future<void> _refreshSnapshotOnce({required bool silent}) async {
    final revision = _snapshotRevision;
    final observation = _observationGeneration;
    final uiObservation = _uiObservationGeneration;
    try {
      final next = await _engine.snapshot();
      if (_disposed ||
          !_observationVisible ||
          observation != _observationGeneration ||
          revision != _snapshotRevision) {
        return;
      }
      _initialStatusLoaded = true;
      final command = _pendingConnection;
      if (command != null &&
          !command.observe(
            next,
            defer:
                command.awaitingStopReply &&
                _connectionErrorNeedsReadback(next),
          )) {
        return;
      }
      _setSnapshot(
        next,
        observeQuality: uiObservation == _uiObservationGeneration,
      );
      if (!snapshot.isConnected && !snapshotStreamDegraded) {
        _stopPolling();
      }
      // Ordinary bootstrap keeps its existing polling policy. A visibility
      // resume must also recover engines whose authority changed while hidden.
      if (_observationGeneration != 0 &&
          (snapshot.isConnected ||
              snapshot.isTransitional ||
              snapshotStreamDegraded)) {
        _startPolling(force: snapshotStreamDegraded);
      }
      _notifyListeners();
    } on EngineException catch (error) {
      if (!silent &&
          !_disposed &&
          _observationVisible &&
          observation == _observationGeneration &&
          revision == _snapshotRevision) {
        lastError = userFacingError(strings, error);
        _notifyListeners();
      }
    }
  }

  Future<void> exportDiagnostics() async {
    String? destination;
    final success = await _run(() async {
      destination = await _engine.exportDiagnostics();
    }, affectsConnection: false);
    if (success && destination != null) {
      lastNotice = '${strings.get('diagnostics_saved')} $destination';
      _notifyListeners();
    }
  }

  Future<void> copyLicenseKey(String profileId) async {
    final success = await _run(
      () => _engine.copyLicenseKey(profileId),
      affectsConnection: false,
    );
    if (success) {
      lastNotice = strings.get('license_copied');
      _notifyListeners();
    }
  }

  Future<bool> updateProxyAuth({
    required String username,
    required String password,
  }) async {
    if (!profileWritesAllowed) return false;
    final success = await _run(
      () => networkSettings.enqueue(() async {
        try {
          await _engine.updateProxyAuth(
            activeProfileId,
            username: username,
            password: password,
            confirmed: true,
          );
        } finally {
          // Read back even when persistence succeeded but runtime application failed.
          try {
            await _refreshProfileCatalog();
          } on Object {
            // Keep the original credential result if catalogue readback fails.
          }
          await networkSettings.refresh();
          await refreshSnapshot();
        }
      }),
      affectsConnection: false,
    );
    if (success) {
      lastNotice = username.isEmpty
          ? strings.get('proxy_auth_cleared')
          : strings.get('proxy_auth_saved');
      _notifyListeners();
    }
    return success;
  }

  Future<bool> updateLicenseKey(String profileId, String licenseKey) => _run(
    () => _mutateIdentity(
      profileId,
      () => _engine.updateLicenseKey(profileId, licenseKey),
    ),
    affectsConnection: false,
    connectionIntent: _connectionIntent,
  );

  Future<bool> unbindLicenseKey(String profileId) => _run(
    () => _mutateIdentity(profileId, () => _engine.unbindLicenseKey(profileId)),
    affectsConnection: false,
    connectionIntent: _connectionIntent,
  );

  Future<void> _mutateIdentity(
    String profileId,
    Future<void> Function() mutation,
  ) async {
    final intent = _connectionIntent;
    final reconnect = profileId == activeProfileId && snapshot.isConnected;
    var committed = false;
    var refreshed = false;
    if (reconnect) _identityReconnectIntents[profileId] = intent;
    try {
      if (reconnect) {
        final next = await _engine.disconnect();
        if (intent == _connectionIntent) snapshot = next;
        _notifyListeners();
      }
      try {
        await mutation();
        committed = true;
        await _refreshProfileCatalog();
        refreshed = true;
      } finally {
        if (reconnect &&
            (!committed || refreshed) &&
            !_disposed &&
            intent == _connectionIntent &&
            profileId == activeProfileId) {
          _requireDataPlaneCapability(activeProfile);
          final next = await _engine.connect(activeProfile);
          if (intent == _connectionIntent && profileId == activeProfileId) {
            snapshot = next;
          }
          _notifyListeners();
        }
      }
    } finally {
      if (_identityReconnectIntents[profileId] == intent) {
        _identityReconnectIntents.remove(profileId);
      }
    }
  }

  void cancelIdentityFlow(String profileId) {
    final intent = _identityReconnectIntents.remove(profileId);
    if (intent == null || intent != _connectionIntent) return;
    final cancelled = ++_connectionIntent;
    _userDisconnectedThisSession = true;
    unawaited(
      _engine
          .disconnect()
          .then((next) {
            if (!_disposed && cancelled == _connectionIntent) {
              snapshot = next;
              _notifyListeners();
            }
          })
          .catchError((Object _) {
            /* Snapshot recovery reports any unconfirmed stop. */
          }),
    );
  }

  Future<void> exportWarpSecret(String profileId) async {
    String? destination;
    final success = await _run(() async {
      destination = await _engine.exportWarpSecret(profileId);
    }, affectsConnection: false);
    if (success && destination != null) {
      lastNotice = '${strings.get('warp_secret_saved')} $destination';
      _notifyListeners();
    }
  }

  /// Re-reads the catalog. An import never changes the shared network: the
  /// endpoint pair of a Consumer `config.json` is saved as a scene.
  Future<void> _refreshProfileCatalog() async {
    if (_clearing) return;
    final generation = _dataGeneration;
    final catalog = await _engine.importLegacyProfiles(
      const <UsqueProfile>[],
      '',
    );
    if (_disposed || generation != _dataGeneration || _clearing) return;
    _profilesLoaded = true;
    profiles = catalog.profiles;
    activeProfileId = catalog.activeProfileId;
    profileIdentityStates = catalog.identityStates;
    profileIdentityStatuses = catalog.identityStatuses;
    _rememberManagedAccounts();
    for (final apply in _pendingAccountViews) {
      apply();
    }
    scenarios.invalidate();
    if (endpointSubscriptions.supported) {
      unawaited(endpointSubscriptions.refresh(force: true));
    }
  }

  void _rememberManagedAccounts() {
    _managedAccountIds.addAll(
      profileIdentityStatuses.entries
          .where((entry) => entry.value.provider == IdentityProvider.zeroTrust)
          .map((entry) => entry.key),
    );
  }

  /// Whether the scene library has no room for the scene a Consumer
  /// `config.json` import would save. The import still succeeds without it.
  bool get importSceneLibraryFull =>
      scenarios.supported &&
      (scenarios.catalog?.scenarios.length ?? 0) >= kMaxScenarios;

  /// A config.json import refuses a file of the other account type with the
  /// general provider-change code. Name it as the import's own failure.
  Future<T> _importing<T>(Future<T> Function() import) async {
    try {
      return await import();
    } on EngineException catch (error) {
      if (error.code != 'IDENTITY_PROVIDER_CHANGE_UNSUPPORTED') rethrow;
      throw EngineException(
        'IMPORT_PROVIDER_MISMATCH',
        error.message,
        retryable: error.retryable,
      );
    }
  }

  /// The scenes already bound to [accountId], read before an import so a new
  /// one can be told apart afterwards. Null when scenes cannot be read.
  Future<Set<String>?> _scenesBoundTo(String accountId) async {
    if (!scenarios.supported) return null;
    await scenarios.refresh();
    final catalog = scenarios.catalog;
    if (catalog == null || scenarios.queryUnconfirmed) return null;
    return {
      for (final scene in catalog.scenarios)
        if (scene.boundAccountId == accountId) scene.id,
    };
  }

  /// Names the scene a Consumer import saved for [accountId], if it saved one.
  /// [before] are the scenes bound to it before the import.
  Future<void> _announceImportedScene(
    String accountId,
    Set<String>? before,
  ) async {
    if (before == null || !scenarios.supported || _disposed) return;
    await scenarios.refreshAfterChange();
    if (_disposed) return;
    final added = scenarios.catalog?.scenarios
        .where(
          (scene) =>
              scene.boundAccountId == accountId && !before.contains(scene.id),
        )
        .firstOrNull;
    if (added == null) return;
    lastNotice = strings
        .get('cfg_scene_saved')
        .replaceAll('{scene}', added.name);
    _notifyListeners();
  }

  Future<void> checkForUpdates() async {
    if (updateOperationActive) return;
    await _checkForUpdates(manual: true, silent: false);
  }

  Future<void> downloadUpdate() async {
    final result = updateResult;
    final package = result?.package;
    final version = result?.version;
    if (result == null ||
        !result.available ||
        package == null ||
        version == null ||
        updateOperationActive ||
        _clearing) {
      return;
    }
    final generation = ++_updateOperationGeneration;
    final cancellation = UpdateDownloadCancellation();
    _updateCancellation = cancellation;
    updatePhase = UpdateOperationPhase.downloading;
    updateDownloadedBytes = 0;
    updateTotalBytes = package.size;
    updateError = null;
    lastError = null;
    _notifyListeners();
    downloadedUpdatePath = null;
    await _updateDownloader.runExclusive(() async {
      if (_disposed || generation != _updateOperationGeneration) {
        if (identical(_updateCancellation, cancellation)) {
          _updateCancellation = null;
        }
        return;
      }
      String? path;
      try {
        path = await _updateDownloader.download(
          package,
          cancellation: cancellation,
          onProgress: (downloaded, total) {
            if (_disposed || generation != _updateOperationGeneration) return;
            updateDownloadedBytes = downloaded;
            updateTotalBytes = total;
            _notifyListeners();
          },
        );
        if (_disposed || generation != _updateOperationGeneration) {
          await _updateDownloader.discard(path);
          return;
        }
        updatePhase = UpdateOperationPhase.verifying;
        _notifyListeners();
        await _engine.verifyUpdatePackage(
          path: path,
          version: version,
          package: package,
        );
        if (_disposed || generation != _updateOperationGeneration) {
          await _updateDownloader.discard(path);
          return;
        }
        path = await _updateDownloader.publish(path, package);
        if (_disposed || generation != _updateOperationGeneration) {
          await _updateDownloader.discard(path);
          return;
        }
        downloadedUpdatePath = path;
        updatePhase = UpdateOperationPhase.ready;
        updateDownloadedBytes = package.size;
        updateTotalBytes = package.size;
        _notifyListeners();
      } on UpdateDownloadCancelled {
        if (!_disposed && generation == _updateOperationGeneration) {
          updatePhase = UpdateOperationPhase.available;
          updateDownloadedBytes = 0;
          updateTotalBytes = package.size;
          _notifyListeners();
        }
      } on Object catch (error) {
        try {
          await _updateDownloader.discard(path);
        } on Object {
          // Keep the primary failure; cleanup cannot leave the UI busy.
        }
        if (!_disposed && generation == _updateOperationGeneration) {
          updateError = userFacingError(strings, error);
          updatePhase = UpdateOperationPhase.failed;
          _notifyListeners();
        }
      } finally {
        if (identical(_updateCancellation, cancellation)) {
          _updateCancellation = null;
        }
      }
    });
  }

  void cancelUpdateDownload() {
    if (updatePhase != UpdateOperationPhase.downloading) return;
    _updateCancellation?.cancel();
  }

  Future<void> installDownloadedUpdate() async {
    final result = updateResult;
    final package = result?.package;
    final version = result?.version;
    final path = downloadedUpdatePath;
    if (result == null ||
        !result.available ||
        package == null ||
        version == null ||
        path == null ||
        updatePhase != UpdateOperationPhase.ready) {
      return;
    }
    final generation = _updateOperationGeneration;
    final intent = _connectionIntent;
    var handedOff = false;
    updatePhase = UpdateOperationPhase.installing;
    updateError = null;
    _notifyListeners();
    final success = await _run(() async {
      // Check before disconnecting. The privileged helper independently
      // rejects dnf on an OSTree deployment.
      if (package.platform == 'linux' &&
          package.installFormat == 'rpm' &&
          supportsLinuxServiceMaintenance &&
          (await getLinuxServiceState()).ostree) {
        throw const EngineException(
          'LINUX_OSTREE_MANAGED',
          'The system deployment owns RPM updates.',
        );
      }
      if (_disposed || generation != _updateOperationGeneration) return;
      await flushProfileWrites();
      if (_disposed || generation != _updateOperationGeneration) return;
      const unsafe = EngineException(
        'UPDATE_DISCONNECT_FAILED',
        'Usque could not disconnect safely before installing the update.',
      );
      if (intent != _connectionIntent) throw unsafe;
      bool stopped(EngineSnapshot value) =>
          value.phase == ConnectionPhase.disconnected && !value.pendingCleanup;
      bool pending(EngineSnapshot value) =>
          value.phase == ConnectionPhase.disconnecting ||
          (value.phase == ConnectionPhase.disconnected && value.pendingCleanup);
      if (!stopped(snapshot) && !pending(snapshot)) {
        final revision = _snapshotRevision;
        final reply = await _engine.disconnect();
        if (_disposed || generation != _updateOperationGeneration) return;
        if (intent != _connectionIntent) throw unsafe;
        if (!pending(reply) && !stopped(reply)) throw unsafe;
        if (_snapshotRevision == revision || !stopped(snapshot)) {
          snapshot = reply;
          _notifyListeners();
        }
      }
      final wait = Stopwatch()..start();
      const limit = Duration(seconds: 5);
      while (pending(snapshot)) {
        if (wait.elapsed >= limit || intent != _connectionIntent) throw unsafe;
        await Future<void>.delayed(const Duration(milliseconds: 100));
        if (_disposed || generation != _updateOperationGeneration) return;
        if (_snapshotSubscription == null || snapshotStreamDegraded) {
          await refreshSnapshot(silent: true).timeout(limit - wait.elapsed);
        }
      }
      if (!stopped(snapshot) ||
          wait.elapsed >= limit ||
          intent != _connectionIntent) {
        throw unsafe;
      }
      // Always confirm with the owner, even for an apparently idle retry.
      final revision = _snapshotRevision;
      final live = await _engine.snapshot().timeout(limit - wait.elapsed);
      if (_disposed || generation != _updateOperationGeneration) return;
      if (intent != _connectionIntent) throw unsafe;
      if (_snapshotRevision == revision) {
        snapshot = live;
        _notifyListeners();
      }
      if (_disposed || generation != _updateOperationGeneration) return;
      if (!stopped(live) || !stopped(snapshot) || intent != _connectionIntent) {
        throw unsafe;
      }
      handedOff = true;
      await _engine.installUpdatePackage(
        path: path,
        version: version,
        package: package,
      );
    }, affectsConnection: false);
    if (!success && !_disposed && generation == _updateOperationGeneration) {
      updateError = lastError;
      if (!handedOff || package.platform == 'linux') {
        // An inconclusive disconnect leaves the verified download retryable.
        // Linux authorization cancellation, a busy package manager or a
        // read-only AppImage location can be retried with the verified file.
        // The maintenance helper independently verifies it again each time.
        updatePhase = UpdateOperationPhase.ready;
        _notifyListeners();
        return;
      }
      try {
        await _updateDownloader.discard(path);
      } on Object {
        // The install failure remains visible even if deleting the file fails.
      }
      downloadedUpdatePath = null;
      updateDownloadedBytes = 0;
      updatePhase = UpdateOperationPhase.available;
      _notifyListeners();
    }
  }

  void noteUpdateInstallFinished({required bool success, String? message}) {
    if (success) return;
    downloadedUpdatePath = null;
    updateDownloadedBytes = 0;
    updatePhase = updateResult?.available == true
        ? UpdateOperationPhase.available
        : UpdateOperationPhase.idle;
    updateError = strings.get('operation_failed');
    _notifyListeners();
  }

  /// Automatic maintenance runs only for the confirmed saved preference.
  /// A timer covers long-running sessions; persisted deadlines cover restarts.
  Future<void> maintainAdsRules() async {
    if (_disposed ||
        _clearing ||
        !initialized ||
        !activeProfile.routing.adsEnabled ||
        !supportsLiveAds) {
      _adsTimer?.cancel();
      return;
    }
    await updateAdsRules();
  }

  void _scheduleAdsCheck(Duration delay) {
    _adsTimer?.cancel();
    if (_disposed || _clearing || !activeProfile.routing.adsEnabled) return;
    _adsTimer = Timer(delay, () => unawaited(maintainAdsRules()));
  }

  Future<bool> updateAdsRules({bool manual = false, bool prepare = false}) {
    if (_disposed || _clearing || !supportsLiveAds) return Future.value(false);
    final pending = _adsWork;
    if (pending != null) {
      final generation = _dataGeneration;
      return pending.future.then((success) {
        if (_disposed || _clearing || generation != _dataGeneration) {
          return false;
        }
        // An actual download satisfies joined requests. A throttled check does
        // not satisfy Update now, or preparation that still has no valid rules.
        if (!pending.downloadStarted &&
            ((manual && !pending.manual) ||
                (prepare && !success && !pending.prepare))) {
          return updateAdsRules(manual: manual, prepare: prepare);
        }
        return success;
      });
    }
    final work = _AdsRulesWork(manual: manual, prepare: prepare);
    work.future = _updateAdsRules(work).whenComplete(() {
      if (identical(_adsWork, work)) _adsWork = null;
    });
    _adsWork = work;
    return work.future;
  }

  Future<bool> _updateAdsRules(_AdsRulesWork work) async {
    final manual = work.manual;
    final prepare = work.prepare;
    final generation = _dataGeneration;
    bool current() => !_disposed && !_clearing && generation == _dataGeneration;
    final engine = _engine as AdsRulesClient;
    try {
      // Country downloads and Ads share an artifact; never issue competing writes.
      await _geoIdle?.future;
      if (!current()) return false;
      if (!manual && !prepare && !activeProfile.routing.adsEnabled) {
        return false;
      }
      GeoRulesList? next;
      try {
        next = await _engine.listGeoRules();
      } on EngineException {
        // A corrupt catalog can prevent listing. Allow the verified updater
        // to repair it; only the post-update listing can establish success.
      }
      if (!current()) return false;
      if (next != null) geoRules = next;
      final now = _adsClock();
      final deadline = _preferences?.getInt('ads_next_check');
      final due = deadline == null
          ? null
          : DateTime.fromMillisecondsSinceEpoch(deadline);
      if (!manual && prepare && next?.hasAds == true) return true;
      final retrying = _preferences?.getBool('ads_check_failed') ?? false;
      final interval = retrying
          ? const Duration(hours: 1)
          : const Duration(days: 7);
      if (!manual &&
          !prepare &&
          due != null &&
          due.isAfter(now) &&
          due.difference(now) <= interval &&
          (next?.hasAds == true || retrying)) {
        _scheduleAdsCheck(due.difference(now));
        return next?.hasAds == true;
      }
      adsRulesBusy = true;
      adsRulesFailed = false;
      _geoOperationActive = true;
      _geoIdle = Completer<void>();
      _notifyListeners();
      // Persist a retry deadline before I/O, including process interruption.
      await _preferences?.setBool('ads_check_failed', true);
      if (!current()) return false;
      await _preferences?.setInt(
        'ads_next_check',
        now.add(const Duration(hours: 1)).millisecondsSinceEpoch,
      );
      if (!current()) return false;
      work.downloadStarted = true;
      final results = await engine.updateAdsRules();
      if (!current()) return false;
      final refreshed = await _engine.listGeoRules();
      if (!current()) return false;
      geoRules = refreshed;
      final success =
          refreshed.hasAds &&
          results.isNotEmpty &&
          results.every((r) => r.status != GeoRulesUpdateStatus.failed);
      adsRulesFailed = !success;
      if (success) {
        await _preferences?.setBool('ads_check_failed', false);
        if (!current()) return false;
        final checked = _adsClock();
        await _preferences?.setInt(
          'ads_last_checked',
          checked.millisecondsSinceEpoch,
        );
        if (!current()) return false;
        await _preferences?.setInt(
          'ads_next_check',
          checked.add(const Duration(days: 7)).millisecondsSinceEpoch,
        );
      }
      return success;
    } on Object {
      if (current()) adsRulesFailed = true;
      return false;
    } finally {
      if (current()) {
        if (adsRulesBusy) {
          _geoOperationActive = false;
          _geoIdle?.complete();
          _geoIdle = null;
          adsRulesBusy = false;
        }
        final now = _adsClock();
        final next = _preferences?.getInt('ads_next_check');
        final delay = next == null
            ? const Duration(hours: 1)
            : DateTime.fromMillisecondsSinceEpoch(next).difference(now);
        _scheduleAdsCheck(
          delay.isNegative || delay == Duration.zero
              ? const Duration(hours: 1)
              : delay,
        );
        _notifyListeners();
      }
    }
  }

  Future<void> refreshGeoRules() async {
    final generation = _dataGeneration;
    try {
      final next = await _engine.listGeoRules();
      if (_disposed || generation != _dataGeneration) return;
      geoRules = next;
      _notifyListeners();
    } on EngineException catch (error) {
      if (_disposed || generation != _dataGeneration) return;
      lastError = userFacingError(strings, error);
      _notifyListeners();
    }
  }

  Future<void> downloadGeoRules(String countryCode) async {
    if (_geoOperationActive || _adsWork != null) return;
    final generation = _dataGeneration;
    await _run(() async {
      lastNotice = null;
      _geoOperationActive = true;
      _geoIdle = Completer<void>();
      geoProgress = GeoRulesProgress(currentFile: countryCode, total: 1);
      _notifyListeners();
      try {
        final results = await _engine.downloadGeoRules(countryCode);
        if (_disposed || generation != _dataGeneration) return;
        _recordGeoUpdateResults(results);
        final next = await _engine.listGeoRules();
        if (_disposed || generation != _dataGeneration) return;
        geoRules = next;
      } finally {
        if (generation == _dataGeneration) {
          _geoOperationActive = false;
          _geoIdle?.complete();
          _geoIdle = null;
          geoProgress = null;
        }
      }
    }, affectsConnection: false);
  }

  Future<void> updateAllGeoRules() async {
    if (_geoOperationActive || _adsWork != null) return;
    final generation = _dataGeneration;
    await _run(() async {
      lastNotice = null;
      _geoOperationActive = true;
      _geoIdle = Completer<void>();
      geoProgress = const GeoRulesProgress(total: 1);
      _notifyListeners();
      try {
        final results = await _engine.updateAllGeoRules();
        if (_disposed || generation != _dataGeneration) return;
        _recordGeoUpdateResults(results);
        final next = await _engine.listGeoRules();
        if (_disposed || generation != _dataGeneration) return;
        geoRules = next;
      } finally {
        if (generation == _dataGeneration) {
          _geoOperationActive = false;
          _geoIdle?.complete();
          _geoIdle = null;
          geoProgress = null;
        }
      }
    }, affectsConnection: false);
  }

  void _recordGeoUpdateResults(List<GeoRulesUpdateResult> results) {
    final updated = results
        .where((result) => result.status == GeoRulesUpdateStatus.updated)
        .length;
    final current = results
        .where((result) => result.status == GeoRulesUpdateStatus.upToDate)
        .length;
    final failures = results
        .where((result) => result.status == GeoRulesUpdateStatus.failed)
        .length;
    if (updated > 0 || current > 0) {
      lastNotice = strings
          .get('geo_update_complete')
          .replaceAll('{updated}', '$updated')
          .replaceAll('{current}', '$current');
    }
    if (failures > 0) {
      lastError = strings
          .get('geo_update_failed')
          .replaceAll('{current}', '$failures');
    }
  }

  Future<bool> clearAllData() async {
    if (_clearing || _disposed) return false;
    _clearing = true;
    unawaited(_stopStandby(release: false));
    _unexpectedDisconnect = false;
    _lostObservationIntent = null;
    _pendingConnection = null;
    _verifyConnectionErrorsAfterCancel = false;
    _adsTimer?.cancel();
    _adsWork = null;
    adsRulesBusy = false;
    _geoOperationActive = false;
    _geoIdle?.complete();
    _geoIdle = null;
    busy = true;
    _dataGeneration++;
    _zeroTrustCurrentOwner = null;
    _onboardingPollTimer?.cancel();
    _connectionIntent++;
    _perAppSaveToken = null;
    _desktopPerAppRevision = null;
    _identityReconnectIntents.clear();
    _activeOperations = 0;
    _bootstrapGeneration++;
    _bootstrapWork = null;
    _bootstrapRetryTimer?.cancel();
    _bootstrapRetryTimer = null;
    _snapshotRevision++;
    _snapshotRefresh = null;
    _snapshotSubscriptionGeneration++;
    _snapshotReconnectTimer?.cancel();
    _snapshotReconnectTimer = null;
    _stopPolling();
    final subscription = _snapshotSubscription;
    _snapshotSubscription = null;
    diagnostics.suspendForReset();
    networkSettings.suspendForReset();
    scenarios.reset();
    endpointSubscriptions.reset();
    _profilesTab = ProfilesTab.scenes;
    _profilesDestination = null;
    _updateOperationGeneration++;
    _updateCancellation?.cancel();
    String? cleanupWarning;
    var success = false;
    try {
      try {
        await subscription?.cancel();
      } on Object catch (error) {
        cleanupWarning = userFacingError(strings, error);
      }
      await flushProfileWrites();
      success = await _run(
        () async {
          await _preferenceWrites;
          await _recentsWork;
          await _engine.clearAllData(confirmed: true);
          activeTunnelHosts = 0;
          final preferences =
              _preferences ?? await SharedPreferences.getInstance();
          if (!await preferences.clear()) {
            throw const EngineException(
              'CLEAR_ALL_FAILED',
              'Local preferences could not be cleared.',
            );
          }
          onboardingComplete = false;
          onboardingTermsAccepted = false;
          onboardingStep = 0;
          onboardingPhase = OnboardingPhase.idle;
          initialIdentityState = null;
          onboardingPermissions = null;
          onboardingPermissionsBusy = false;
          _onboardingProfileId = null;
          _onboardingOperationId = null;
          _initialIdentityRefresh = null;
          _onboardingSubmitting = false;
          _onboardingSubmissionToken = null;
          _onboardingPollTimer?.cancel();
          updateChecksEnabled = true;
          hideFromRecents = false;
          hideFromRecentsKnown = true;
          recentsSettingsError = false;
          themePreference = ThemePreference.system;
          localePreference = LocalePreference.system;
          section = AppSection.home;
          snapshot = const EngineSnapshot();
          sharedNetwork = UsqueProfile.defaultProfile();
          _acceptedSettings = null;
          _managedAccountIds.clear();
          _pendingAccountViews.clear();
          profiles = <UsqueProfile>[UsqueProfile.defaultProfile()];
          activeProfileId = UsqueProfile.defaultProfileId;
          profileIdentityStates = <String, ProfileIdentityState>{};
          profileIdentityStatuses = <String, ProfileIdentityStatus>{};
          networkSettings.reset();
          scenarios.reset();
          diagnostics.reset();
          quality.reset();
          geoRules = const GeoRulesList();
          geoProgress = null;
          _geoOperationActive = false;
          _geoIdle?.complete();
          _geoIdle = null;
          _adsWork = null;
          adsRulesBusy = false;
          adsRulesFailed = false;
          _correctedRegions = const [];
          _profilesLoaded = false;
          _profileLoadWork = null;
          profileIdentitiesLoading = false;
          _profileLoadError = null;
          _initialStatusLoaded = false;
          _startupAutoConnectChecked = false;
          _startupUpdateCheckStarted = false;
          try {
            await _updateDownloader.discard(downloadedUpdatePath);
          } on Object catch (error) {
            cleanupWarning = userFacingError(strings, error);
          }
          updateResult = null;
          updatePhase = UpdateOperationPhase.idle;
          updateDownloadedBytes = 0;
          updateTotalBytes = 0;
          updateError = null;
          downloadedUpdatePath = null;
          _updateCancellation = null;
          perAppProxy = const PerAppProxySettings();
        },
        affectsConnection: false,
        allowDuringClear: true,
      );
    } finally {
      if (!success && updateOperationActive) {
        // The cancelled generation's completion must not edit a later retry.
        _updateCancellation = null;
        if (downloadedUpdatePath != null) {
          updatePhase = UpdateOperationPhase.ready;
        } else {
          updateDownloadedBytes = 0;
          updatePhase = updateResult?.available == true
              ? UpdateOperationPhase.available
              : UpdateOperationPhase.idle;
        }
      }
      _clearing = false;
      busy = _activeOperations > 0;
      diagnostics.resumeAfterReset();
      networkSettings.resumeAfterReset();
      if (!_disposed) {
        if (_engine.supportsSnapshotEvents) await _subscribeToSnapshotEvents();
        if (!success) {
          if (supportsTunnelHosting) {
            // Broadcast events emitted while suspended are not replayed.
            try {
              await tunnelHostCommand({
                'action': 'list',
              }).timeout(const Duration(seconds: 2));
            } on Object {
              // Preserve the original reset failure. The stream is also live again.
            }
          }
          try {
            await _refreshProfileCatalog();
          } on Object {
            /* Keep the clear failure. */
          }
          await networkSettings.refresh();
          await diagnostics.restore(silent: true);
          await refreshSnapshot(silent: true);
          // A failed clear can still have changed native UI preferences. Do not
          // leave a value confirmed before the pending write/reset completed.
          if (defaultTargetPlatform == TargetPlatform.android) {
            final clearError = lastError;
            await refreshHideFromRecents();
            if (clearError != null) lastError = clearError;
          }
        }
      }
    }
    if (success) {
      lastNotice = strings.get('clear_all_data_complete');
      lastError = cleanupWarning;
      _notifyListeners();
    }
    return success;
  }

  Future<void> _checkForUpdates({
    required bool manual,
    required bool silent,
  }) async {
    if (updateOperationActive || _clearing) return;
    final generation = ++_updateOperationGeneration;
    updatePhase = UpdateOperationPhase.checking;
    _manualCheckCompleted = false;
    updateError = null;
    _notifyListeners();
    if (silent) {
      try {
        final result = await _engine.checkForUpdates(manual: manual);
        if (_disposed || generation != _updateOperationGeneration) {
          return;
        }
        await _applyUpdateResult(result, generation);
        if (_disposed || generation != _updateOperationGeneration) return;
        if (result.available) {
          lastNotice =
              '${strings.get('update_available')} ${result.version ?? ''}'
                  .trim();
        }
        _notifyListeners();
      } on Object {
        // Automatic checks are optional and must not affect tunnel state.
        if (!_disposed &&
            generation == _updateOperationGeneration &&
            updatePhase == UpdateOperationPhase.checking) {
          updatePhase = updateResult?.available == true
              ? UpdateOperationPhase.available
              : UpdateOperationPhase.idle;
          _notifyListeners();
        }
      }
      return;
    }

    UpdateCheckResult? checked;
    final success = await _run(() async {
      try {
        checked = await _engine.checkForUpdates(manual: manual);
      } on Object catch (error) {
        if (!_disposed && generation == _updateOperationGeneration) {
          updateError = userFacingError(strings, error);
        }
      }
    }, affectsConnection: false);
    if (success &&
        checked != null &&
        generation == _updateOperationGeneration) {
      await _applyUpdateResult(checked!, generation);
      if (_disposed || generation != _updateOperationGeneration) return;
      _manualCheckCompleted = true;
      _notifyListeners();
    } else if (!_disposed &&
        generation == _updateOperationGeneration &&
        updatePhase == UpdateOperationPhase.checking) {
      updatePhase = updateResult?.available == true
          ? UpdateOperationPhase.available
          : UpdateOperationPhase.idle;
      _notifyListeners();
    }
  }

  Future<void> _applyUpdateResult(
    UpdateCheckResult result,
    int generation,
  ) async {
    String? cleanupError;
    final previousName = updateResult?.package?.name;
    final nextName = result.package?.name;
    final packageChanged = previousName != nextName;
    if (packageChanged && downloadedUpdatePath != null) {
      _updateCancellation?.cancel();
      try {
        await _updateDownloader.discard(downloadedUpdatePath);
      } on Object catch (error) {
        cleanupError = userFacingError(strings, error);
      }
      if (_disposed || generation != _updateOperationGeneration) return;
      downloadedUpdatePath = null;
      updateDownloadedBytes = 0;
      updateTotalBytes = 0;
    }
    updateResult = result;
    if (!result.available) {
      updatePhase = UpdateOperationPhase.idle;
    } else if (downloadedUpdatePath != null && !packageChanged) {
      updatePhase = UpdateOperationPhase.ready;
    } else {
      updatePhase = UpdateOperationPhase.available;
      updateTotalBytes = result.package?.size ?? 0;
    }
    updateError = cleanupError;
  }

  Future<bool> _run(
    Future<void> Function() operation, {
    bool affectsConnection = true,
    int? connectionIntent,
    bool allowDuringClear = false,
    _ConnectionCommand? connectionCommand,
  }) async {
    if (_exitCleanup != null || (_clearing && !allowDuringClear)) return false;
    final completion = Completer<void>();
    _pendingOperations.add(completion);
    final generation = _dataGeneration;
    _activeOperations += 1;
    busy = true;
    lastError = null;
    _notifyListeners();
    try {
      await operation();
      return !_disposed && generation == _dataGeneration;
    } catch (error) {
      if (_disposed || generation != _dataGeneration) return false;
      if (connectionIntent != null && connectionIntent != _connectionIntent) {
        return false;
      }
      final connectionStart = connectionCommand?.stopping == false
          ? connectionCommand
          : null;
      final proxyRestoreFailed =
          connectionCommand?.stopping == true &&
          error is EngineException &&
          (error.code.startsWith('SYSTEM_PROXY_') ||
              error.code == 'MACOS_PROXY_AGENT_REQUIRED');
      if (proxyRestoreFailed) _proxyCleanupIntent = connectionIntent;
      final cleanupRejected =
          proxyRestoreFailed ||
          connectionCommand?.stopping == true &&
              error is EngineException &&
              EngineSnapshot.isDisconnectCleanupError(error.code);
      final observed = connectionCommand?.latest;
      if (connectionCommand?.stopping == true &&
          observed != null &&
          _needsDisconnectCleanup(observed) &&
          _ConnectionCommand.replyUnavailable(error)) {
        // Losing the reply cannot discharge cleanup known before or during Stop.
        snapshot = observed;
        return false;
      }
      if (connectionStart != null &&
          error is EngineException &&
          (error.code == 'VPN_PERMISSION_CANCELLED' ||
              error.code == 'VPN_PERMISSION_DENIED')) {
        snapshot = connectionStart.latest;
        if (snapshot.phase != ConnectionPhase.disconnected) {
          unawaited(refreshSnapshot(silent: true));
        }
        if (snapshot.phase != ConnectionPhase.error) lastError = null;
        return false;
      }
      final serviceStartTimeout =
          connectionStart != null &&
          !connectionStart.dispatched &&
          error is EngineException &&
          error.code == 'ENGINE_IPC_TIMEOUT';
      final message = serviceStartTimeout
          ? strings.get('engine_unavailable')
          : userFacingError(strings, error);
      const preDispatchPreservingCodes = <String>{
        'PROFILE_STORE_FAILED',
        'VPN_PERMISSION_LAUNCH_FAILED',
        'VPN_PERMISSION_IN_PROGRESS',
      };
      final preservesActiveSession =
          connectionStart != null &&
          (connectionStart.sawChange ||
              (connectionStart.latest.phase != ConnectionPhase.disconnected ||
                      connectionStart.initial.phase !=
                          ConnectionPhase.disconnected) &&
                  (!connectionStart.dispatched ||
                      error is EngineException &&
                          preDispatchPreservingCodes.contains(error.code)));
      if (preservesActiveSession) {
        snapshot = connectionStart.latest;
        unawaited(refreshSnapshot(silent: true));
        // An observed chain failure is more specific than the Connect RPC's
        // generic error. Keep that banner until the new read supersedes it.
        if (connectionStart.sawChange &&
            snapshot.phase == ConnectionPhase.error &&
            snapshot.chainExit.stage == 'error' &&
            _lastErrorFromConnection) {
          return false;
        }
        // The observed session can settle a fresh Connect whose reply was lost.
        if (connectionStart.dispatched &&
            (connectionStart.initial.phase == ConnectionPhase.disconnected ||
                connectionStart.initial.phase == ConnectionPhase.error) &&
            _ConnectionCommand.replyUnavailable(error)) {
          if (snapshot.isConnected) return true;
          _setConnectionError(message);
        } else {
          lastError = message;
        }
        return false;
      }
      if (affectsConnection &&
          (snapshot.phase != ConnectionPhase.disconnected || cleanupRejected)) {
        snapshot = EngineSnapshot(
          phase: ConnectionPhase.error,
          sessionCongestionControl: snapshot.sessionCongestionControl,
          dataPlane: snapshot.dataPlane,
          l4: snapshot.l4,
          vpnGate: snapshot.vpnGate,
          chainExit: snapshot.chainExit,
          killSwitchState: snapshot.killSwitchState,
          tunnelInterfacePresent: snapshot.tunnelInterfacePresent,
          platformLockdown: snapshot.platformLockdown,
          alwaysOn: snapshot.alwaysOn,
          warning: message,
          errorCode: error is EngineException ? error.code : null,
          errorRetryable: error is EngineException ? error.retryable : null,
        );
      }
      // Preserve exception-specific context after the snapshot setter maps its
      // structured code, including timeouts and localized adapter cleanup.
      if (affectsConnection && connectionIntent != null) {
        _setConnectionError(message);
      } else {
        lastError = message;
      }
      return false;
    } finally {
      if (connectionCommand != null &&
          identical(_pendingConnection, connectionCommand)) {
        _pendingConnection = null;
      }
      _pendingOperations.remove(completion);
      completion.complete();
      if (generation == _dataGeneration) _activeOperations -= 1;
      busy = _activeOperations > 0;
      _notifyListeners();
    }
  }

  void clearError() {
    _unexpectedDisconnect = false;
    if (_lastErrorFromConnection) {
      _dismissedConnectionErrorKey = snapshot.connectionErrorKey;
    }
    lastError = null;
    _notifyListeners();
  }

  void clearNotice() {
    lastNotice = null;
    _notifyListeners();
  }

  Future<bool> _saveAppPreference(
    Future<bool> Function(SharedPreferences preferences) write,
    VoidCallback apply,
  ) async {
    if (_disposed || _clearing || _exitCleanup != null) return false;
    final generation = _dataGeneration;
    try {
      if (!await _writePreference(write)) return false;
    } on Object {
      return false;
    }
    if (_disposed || generation != _dataGeneration || _clearing) return false;
    apply();
    _notifyListeners();
    return true;
  }

  Future<bool> setTheme(ThemePreference value) => _saveAppPreference(
    (preferences) => preferences.setString('theme', value.name),
    () => themePreference = value,
  );

  Future<bool> setLocale(LocalePreference value) => _saveAppPreference(
    (preferences) => preferences.setString('locale', value.name),
    () => localePreference = value,
  );

  Future<bool> setUpdateChecks(bool value) => _saveAppPreference(
    (preferences) => preferences.setBool('update_checks_enabled', value),
    () => updateChecksEnabled = value,
  );

  Object? _perAppSaveToken;
  String? _desktopPerAppRevision;

  bool desktopPerAppRevisionConfirmed(String revision) =>
      supportsDesktopPerApp && _desktopPerAppRevision == revision;

  bool get supportsDesktopPerApp =>
      !_disposed &&
      !_clearing &&
      _engine is DesktopPerAppClient &&
      engineCapabilities?.supportsDesktopPerApp == true &&
      const {
        TargetPlatform.windows,
        TargetPlatform.macOS,
        TargetPlatform.linux,
      }.contains(defaultTargetPlatform);

  bool get supportsDesktopPerAppSessions =>
      supportsDesktopPerApp &&
      _engine is DesktopPerAppSessionClient &&
      engineCapabilities?.desktopPerAppSessions == true;

  Future<DesktopPerAppStatus> readDesktopPerAppStatus() async {
    if (!supportsDesktopPerAppSessions || _perAppSaveToken != null) {
      throw const EngineException('PER_APP_UNAVAILABLE', 'Unavailable');
    }
    final generation = _dataGeneration;
    final status = await (_engine as DesktopPerAppSessionClient)
        .readDesktopPerAppStatus();
    if (!supportsDesktopPerAppSessions ||
        generation != _dataGeneration ||
        !status.valid) {
      throw const EngineException(
        'ENGINE_IPC_INVALID_RESPONSE',
        'Invalid session',
      );
    }
    return status;
  }

  Future<DesktopPerAppStatus> changeDesktopPerAppSession(
    DesktopPerAppStatus previous,
    DesktopPerAppReview? review,
  ) async {
    if (!supportsDesktopPerAppSessions ||
        _perAppSaveToken != null ||
        !previous.valid ||
        (review == null
            ? !previous.canStop
            : (!previous.ready ||
                  review.revision != _desktopPerAppRevision ||
                  !review.fits(previous.directLimit)))) {
      throw const EngineException('PER_APP_UNAVAILABLE', 'Unavailable');
    }
    final generation = _dataGeneration;
    final operationId = newOperationUuid();
    final token = Object();
    _perAppSaveToken = token;
    try {
      final result = await (_engine as DesktopPerAppSessionClient)
          .changeDesktopPerAppSession(
            token: previous.token,
            operationId: operationId,
            review: review,
          );
      if (!supportsDesktopPerAppSessions ||
          generation != _dataGeneration ||
          !result.confirms(
            previousToken: previous.token,
            operation: operationId,
            revision: review?.revision ?? '',
            count: review?.direct.length ?? 0,
          )) {
        throw const EngineException(
          'ENGINE_IPC_INVALID_RESPONSE',
          'Invalid session',
        );
      }
      return result;
    } on EngineException catch (error) {
      if (review != null &&
          error.code == 'PER_APP_REVISION_CONFLICT' &&
          _desktopPerAppRevision == review.revision) {
        _desktopPerAppRevision = null;
      }
      rethrow;
    } finally {
      if (identical(_perAppSaveToken, token)) _perAppSaveToken = null;
    }
  }

  /// Application paths are read only while editing, never at startup.
  Future<DesktopPerAppDraft> readDesktopPerAppDraft() async {
    if (!supportsDesktopPerApp || _perAppSaveToken != null) {
      throw const EngineException('PER_APP_UNAVAILABLE', 'Unavailable');
    }
    final generation = _dataGeneration;
    _desktopPerAppRevision = null;
    final draft = await (_engine as DesktopPerAppClient)
        .readDesktopPerAppDraft();
    if (!supportsDesktopPerApp ||
        generation != _dataGeneration ||
        draft.revision.trim().isEmpty ||
        draft.settings.validationError(desktopPaths: true) != null) {
      throw const EngineException(
        'ENGINE_IPC_INVALID_RESPONSE',
        'Invalid selection',
      );
    }
    _desktopPerAppRevision = draft.revision;
    return draft;
  }

  Future<DesktopPerAppDraft> saveDesktopPerAppDraft(
    PerAppProxySettings value,
    String expectedRevision,
  ) async {
    if (!supportsDesktopPerApp ||
        _perAppSaveToken != null ||
        _desktopPerAppRevision != expectedRevision ||
        value.validationError(desktopPaths: true) != null) {
      throw const EngineException('PER_APP_UNAVAILABLE', 'Unavailable');
    }
    final generation = _dataGeneration;
    final operationId = newOperationUuid();
    final token = Object();
    _perAppSaveToken = token;
    _desktopPerAppRevision = null;
    try {
      final result = await (_engine as DesktopPerAppClient)
          .saveDesktopPerAppDraft(
            value,
            expectedRevision: expectedRevision,
            operationId: operationId,
          );
      if (!supportsDesktopPerApp ||
          generation != _dataGeneration ||
          result.settings.validationError(desktopPaths: true) != null ||
          !result.confirms(value, expectedRevision, operationId)) {
        throw const EngineException(
          'ENGINE_IPC_INVALID_RESPONSE',
          'Invalid save receipt',
        );
      }
      _desktopPerAppRevision = result.revision;
      return result;
    } finally {
      if (identical(_perAppSaveToken, token)) _perAppSaveToken = null;
    }
  }

  /// Android only. The result confirms persistence, not runtime application.
  Future<({bool saved, String? error})> setPerAppProxy(
    PerAppProxySettings value,
  ) async {
    if (defaultTargetPlatform != TargetPlatform.android ||
        _clearing ||
        _disposed ||
        _perAppSaveToken != null) {
      return (saved: false, error: strings.get('operation_failed'));
    }
    final generation = _dataGeneration;
    final token = Object();
    _perAppSaveToken = token;
    try {
      final saved = await _engine.setPerAppProxy(value);
      if (_disposed || generation != _dataGeneration) {
        return (saved: false, error: strings.get('operation_failed'));
      }
      perAppProxy = saved;
      _notifyListeners();
      return (saved: true, error: null);
    } on Object catch (error) {
      return (saved: false, error: userFacingError(strings, error));
    } finally {
      if (identical(_perAppSaveToken, token)) _perAppSaveToken = null;
    }
  }

  Future<List<InstalledAppInfo>> listInstalledApps() =>
      _engine.listInstalledApps();

  Future<Uint8List?> getAppIcon(String packageName) =>
      _engine.getAppIcon(packageName);

  Future<void> setStartOnBoot(bool value) async {
    final previous = startOnBoot;
    startOnBoot = value;
    _notifyListeners();
    try {
      await _engine.setStartOnBoot(value);
    } on Object catch (error) {
      startOnBoot = previous;
      lastError = userFacingError(strings, error);
      _notifyListeners();
    }
  }

  Future<void> refreshHideFromRecents() {
    if (!canRefreshRecents) return Future<void>.value();
    return _recentsWork = _changeRecentsVisibility(null);
  }

  Future<void> setHideFromRecents(bool value) {
    if (!canSetHideFromRecents) return Future<void>.value();
    return _recentsWork = _changeRecentsVisibility(value);
  }

  Future<void> _changeRecentsVisibility(bool? value) async {
    final generation = _dataGeneration;
    hideFromRecentsBusy = true;
    recentsSettingsError = false;
    _notifyListeners();
    try {
      if (value == null) {
        final preferences = await _engine.platformPreferences();
        if (_disposed || generation != _dataGeneration) return;
        hideFromRecents = preferences.hideFromRecents;
      } else {
        await _engine.setHideFromRecents(value);
        if (_disposed || generation != _dataGeneration) return;
        hideFromRecents = value;
      }
      hideFromRecentsKnown = true;
      if (lastError == strings.get('hide_recents_failed')) lastError = null;
    } on Object {
      if (_disposed || generation != _dataGeneration) return;
      hideFromRecentsKnown = false;
      // Restore/read back after a failed or uncertain write. A failed recovery
      // leaves the switch disabled until the user explicitly retries.
      if (value != null) {
        try {
          final preferences = await _engine.platformPreferences();
          if (_disposed || generation != _dataGeneration) return;
          hideFromRecents = preferences.hideFromRecents;
          hideFromRecentsKnown = true;
        } on Object {
          if (_disposed || generation != _dataGeneration) return;
        }
      }
      recentsSettingsError = true;
      lastError = strings.get('hide_recents_failed');
    } finally {
      hideFromRecentsBusy = false;
      if (!_disposed) _notifyListeners();
    }
  }

  /// Applies a tray host change. A lost host suspends close-to-tray without
  /// changing the saved preference; [closeToTray] restores the effective value
  /// reported by the native shell when a host returns.
  void noteTrayAvailability(bool available, {bool? closeToTray}) {
    trayAvailable = available;
    if (!available) {
      this.closeToTray = false;
    } else if (closeToTray != null) {
      this.closeToTray = closeToTray;
    }
    _notifyListeners();
  }

  Future<void> setCloseToTray(bool value) async {
    final previous = closeToTray;
    closeToTray = value;
    _notifyListeners();
    try {
      await _engine.setCloseToTray(value);
    } on Object catch (error) {
      closeToTray = previous;
      lastError = userFacingError(strings, error);
      _notifyListeners();
    }
  }

  void noteZeroTrustCallbackArrived() {
    zeroTrustCallbackTicket += 1;
    _notifyListeners();
  }

  Future<void> requestAddQuickSettingsTile() =>
      _run(_engine.requestAddQuickSettingsTile, affectsConnection: false);

  Future<void> openAlwaysOnVpnSettings() =>
      _run(_engine.openAlwaysOnVpnSettings, affectsConnection: false);

  void addProfile(String name) {
    if (!profileWritesAllowed) return;
    final normalized = name.trim();
    if (normalized.isEmpty || normalized.runes.length > 64) {
      return;
    }
    final id = newOperationUuid();
    final added = sharedNetwork.copyWith(id: id, name: normalized);
    profiles = <UsqueProfile>[...profiles, added];
    profileIdentityStates = <String, ProfileIdentityState>{
      ...profileIdentityStates,
      added.id: ProfileIdentityState.missing,
    };
    profileIdentityStatuses = <String, ProfileIdentityStatus>{
      ...profileIdentityStatuses,
      added.id: const ProfileIdentityStatus(
        state: ProfileIdentityState.missing,
      ),
    };
    _notifyListeners();
    _queueProfileMutation(
      () => _engine.upsertProfile(added),
      optimistic: () {
        if (!profiles.any((p) => p.id == added.id)) {
          profiles = [...profiles, added];
        }
      },
    );
  }

  ProfileIdentityState identityState(String profileId) =>
      profileIdentityStates[profileId] ?? ProfileIdentityState.missing;

  /// macOS asks once per Usque build before the Engine may open saved
  /// accounts. One approval opens every account, so the request can come from
  /// an explained action instead of from the middle of a connection attempt.
  bool get keychainAccessPending =>
      defaultTargetPlatform == TargetPlatform.macOS &&
      _engine is MacosKeychainClient &&
      !profileIdentitiesLoading &&
      profiles.any(
        (profile) => identityState(profile.id) == ProfileIdentityState.locked,
      );

  /// A read-only identity check that may show the single Keychain dialog.
  Future<bool> allowKeychainAccess() async {
    final engine = _engine;
    if (busy || !keychainAccessPending || engine is! MacosKeychainClient) {
      return false;
    }
    final target = identityState(activeProfileId) == ProfileIdentityState.locked
        ? activeProfileId
        : profiles
              .firstWhere(
                (profile) =>
                    identityState(profile.id) == ProfileIdentityState.locked,
              )
              .id;
    return _run(() async {
      await (engine as MacosKeychainClient).getInitialIdentityState(
        target,
        allowKeychainInteraction: true,
      );
      await _refreshProfileCatalog();
    }, affectsConnection: false);
  }

  ProfileIdentityStatus identityStatus(String profileId) =>
      profileIdentityStatuses[profileId] ??
      ProfileIdentityStatus(state: identityState(profileId));

  Future<bool> createProfileWithIdentity(
    String name, {
    required IdentityProvisioningMethod method,
    bool useP384 = false,
    String? licenseKey,
    String? teamName,
    String? callbackUri,
    IdentityConfigurationFile? configuration,
  }) async {
    if (!_canEnroll(useP384)) return false;
    final normalized = name.trim();
    if (normalized.isEmpty || normalized.runes.length > 64) return false;
    final profile = sharedNetwork.copyWith(
      id: newOperationUuid(),
      name: normalized,
    );
    final generation = _dataGeneration;
    final imported = method == IdentityProvisioningMethod.importConfig;
    ProfileCatalog? catalog;
    final success = await _run(() async {
      try {
        catalog = imported
            ? await _importing(
                () => _configurationClient(configuration)
                    .createProfileFromConfiguration(
                      profile,
                      file: configuration!,
                      teamName: teamName,
                    ),
              )
            : await _engine.createProfileWithIdentity(
                profile,
                useP384: useP384,
                method: method,
                licenseKey: licenseKey,
                teamName: teamName,
                callbackUri: callbackUri,
              );
      } on Object {
        // The account can be saved even though its reply was lost; Android
        // never rolls back a committed account. Show it if it is there.
        if (!_disposed && generation == _dataGeneration && !_clearing) {
          try {
            await _refreshProfileCatalog();
          } on Object {
            // Report the original failure.
          }
        }
        rethrow;
      }
      if (_disposed || generation != _dataGeneration || _clearing) return;
      _profilesLoaded = true;
      profiles = catalog!.profiles;
      activeProfileId = catalog!.activeProfileId;
      profileIdentityStates = catalog!.identityStates;
      profileIdentityStatuses = catalog!.identityStatuses;
      _rememberManagedAccounts();
      for (final apply in _pendingAccountViews) {
        apply();
      }
    }, affectsConnection: false);
    // A new account has no scenes yet, so any scene bound to it is new.
    if (success && imported) {
      await _announceImportedScene(profile.id, const <String>{});
    }
    return success;
  }

  Future<bool> provisionProfileIdentity(
    UsqueProfile profile, {
    required IdentityProvisioningMethod method,
    bool useP384 = false,
    String? licenseKey,
    String? teamName,
    String? callbackUri,
    IdentityConfigurationFile? configuration,
  }) async {
    if (!_canEnroll(useP384)) return false;
    final imported = method == IdentityProvisioningMethod.importConfig;
    // A repaired account can already have scenes of its own.
    final before = imported ? await _scenesBoundTo(profile.id) : null;
    final success = await _run(
      () => _mutateIdentity(
        profile.id,
        () => imported
            ? _importing(
                () => _configurationClient(configuration)
                    .provisionIdentityFromConfiguration(
                      profile,
                      file: configuration!,
                      teamName: teamName,
                    ),
              )
            : _engine.provisionIdentity(
                profile,
                useP384: useP384,
                method: method,
                licenseKey: licenseKey,
                teamName: teamName,
                callbackUri: callbackUri,
              ),
      ),
      affectsConnection: false,
      connectionIntent: _connectionIntent,
    );
    if (success && imported) await _announceImportedScene(profile.id, before);
    return success;
  }

  Object createZeroTrustLoginOwner() {
    final owner = Object();
    _zeroTrustCurrentOwner = owner;
    return owner;
  }

  void releaseZeroTrustLoginOwner(Object owner) {
    if (identical(_zeroTrustCurrentOwner, owner)) {
      _zeroTrustCurrentOwner = null;
      _zeroTrustNativeOwner ??= owner;
    }
    unawaited(cancelZeroTrustLogin(owner: owner));
  }

  Future<T> _serializeZeroTrust<T>(Future<T> Function() operation) {
    final work = _zeroTrustWork.then((_) => operation());
    _zeroTrustWork = work.then<void>(
      (_) {},
      onError: (Object _, StackTrace _) {},
    );
    return work;
  }

  Future<void> _prepareZeroTrustOwner(Object? owner) async {
    if (owner != null && !identical(_zeroTrustCurrentOwner, owner)) {
      throw const EngineException(
        'ZERO_TRUST_LOGIN_CANCELLED',
        'Login was cancelled.',
      );
    }
    if (_zeroTrustCleanupFailed ||
        (_zeroTrustNativeOwner != null &&
            !identical(_zeroTrustNativeOwner, owner))) {
      await _engine.cancelZeroTrustLogin();
      _zeroTrustNativeOwner = null;
      _zeroTrustCleanupFailed = false;
    }
    if (owner != null && !identical(_zeroTrustCurrentOwner, owner)) {
      throw const EngineException(
        'ZERO_TRUST_LOGIN_CANCELLED',
        'Login was cancelled.',
      );
    }
    _zeroTrustNativeOwner = owner;
  }

  Future<String> beginZeroTrustLogin(String teamName, {Object? owner}) =>
      _serializeZeroTrust(() async {
        await _prepareZeroTrustOwner(owner);
        final team = teamName.trim().toLowerCase();
        final nativeUrl = await _engine.beginZeroTrustLogin(team);
        if (owner != null && !identical(_zeroTrustCurrentOwner, owner)) {
          try {
            await _engine.cancelZeroTrustLogin();
            _zeroTrustNativeOwner = null;
          } catch (_) {
            _zeroTrustCleanupFailed = true;
            rethrow;
          }
          throw const EngineException(
            'ZERO_TRUST_LOGIN_CANCELLED',
            'Login was cancelled.',
          );
        }
        return nativeUrl ?? 'https://$team.cloudflareaccess.com/warp';
      });

  Future<String?> consumeZeroTrustCallback({Object? owner}) =>
      _serializeZeroTrust(() async {
        await _prepareZeroTrustOwner(owner);
        final callback = await _engine.consumeZeroTrustCallback();
        if (owner != null && !identical(_zeroTrustCurrentOwner, owner)) {
          return null;
        }
        return callback;
      });

  Future<void> cancelZeroTrustLogin({Object? owner}) =>
      _serializeZeroTrust(() async {
        if (owner != null &&
            !identical(_zeroTrustNativeOwner, owner) &&
            !identical(_zeroTrustCurrentOwner, owner)) {
          return;
        }
        try {
          await _engine.cancelZeroTrustLogin();
          _zeroTrustNativeOwner = null;
          _zeroTrustCleanupFailed = false;
        } on Object catch (error) {
          _zeroTrustCleanupFailed = true;
          lastError = userFacingError(strings, error);
          _notifyListeners();
        }
      });

  void updateProfile(UsqueProfile updated) {
    updateNetwork(updated);
  }

  void renameProfile(String id, String name) {
    if (!profileWritesAllowed) return;
    if (!profiles.any((profile) => profile.id == id)) {
      return;
    }
    profiles = profiles
        .map(
          (profile) =>
              profile.id == id ? profile.copyWith(name: name) : profile,
        )
        .toList(growable: false);
    _notifyListeners();
    _queueProfileMutation(
      () => _engine.renameProfile(id, name),
      optimistic: () {
        profiles = profiles
            .map(
              (profile) =>
                  profile.id == id ? profile.copyWith(name: name) : profile,
            )
            .toList(growable: false);
      },
    );
  }

  void updateNetwork(UsqueProfile updated, {List<String>? changedFields}) {
    unawaited(saveNetwork(updated, changedFields: changedFields));
  }

  Future<bool> saveNetwork(
    UsqueProfile updated, {
    List<String>? changedFields,
  }) async {
    if (!profileWritesAllowed || updated.id != activeProfileId) return false;
    if (identityStatus(updated.id).provider == IdentityProvider.zeroTrust &&
        (changedFields ?? networkSettingsChangedFields(activeProfile, updated))
            .any(
              (field) => field == 'endpoint.ipv4' || field == 'endpoint.ipv6',
            ) &&
        !(engineCapabilities?.zeroTrustEndpointEditing ?? false)) {
      lastError = strings.get('zero_trust_endpoint_unsupported');
      _notifyListeners();
      return false;
    }
    if (updated.endpointPresetRegion != null) {
      if (engineCapabilities == null) await _refreshCapabilities();
      if (!(engineCapabilities?.endpointPresets ?? false)) {
        lastError = strings.get('endpoint_preset_unsupported');
        _notifyListeners();
        return false;
      }
      if (updated.endpointPresetRegion!.hostname(identityStatus(updated.id)) ==
          null) {
        lastError = strings.get('endpoint_preset_verify');
        _notifyListeners();
        return false;
      }
    }
    if (updated.endpointSubscriptionId != null) {
      if (engineCapabilities == null) await _refreshCapabilities();
      if (!(engineCapabilities?.endpointSubscriptions ?? false)) {
        lastError = strings.get('sub_err_unavailable');
        _notifyListeners();
        return false;
      }
      if (accountSubscriptionTierFor(updated.id) == null) {
        lastError = strings.get('sub_verify_account');
        _notifyListeners();
        return false;
      }
    }
    if (updated.endpointSelection == EndpointSelection.automatic &&
        identityStatus(updated.id).provider != IdentityProvider.zeroTrust) {
      if (engineCapabilities == null) await _refreshCapabilities();
      if (!(engineCapabilities?.automaticEndpoints ?? false)) {
        lastError = strings.get('endpoint_unsupported');
        _notifyListeners();
        return false;
      }
    }
    if (updated.vpnGate.enabled &&
        (!(engineCapabilities?.vpnGateTcp ?? false) ||
            updated.vpnGate.country.isNotEmpty &&
                engineCapabilities?.vpnGateCountry != true)) {
      lastError = strings.vpnGateUnsupported;
      _notifyListeners();
      return Future.value(false);
    }
    if (updated.tlsFingerprint != TlsFingerprint.defaultProfile &&
        !(engineCapabilities?.tlsFingerprints.contains(
              updated.tlsFingerprint,
            ) ??
            false)) {
      lastError = strings.get('tls_fingerprint_unsupported');
      _notifyListeners();
      return false;
    }
    if (updated.dataPlane == DataPlaneMode.l4Proxy &&
        !(engineCapabilities?.l4Available ?? false)) {
      lastError = strings.get('l4_unsupported');
      _notifyListeners();
      return Future.value(false);
    }
    final fields =
        changedFields ?? networkSettingsChangedFields(activeProfile, updated);
    if (fields.contains('exit_region') &&
        (engineCapabilities?.exitRegion != true ||
            updated.regionEnabled && updated.chainEnabled)) {
      lastError = strings.get('region_changed');
      _notifyListeners();
      return false;
    }
    final generation = _dataGeneration;
    if (fields.contains('routing') &&
        updated.routing.adsEnabled &&
        supportsLiveAds) {
      await updateAdsRules(prepare: true);
      if (_disposed ||
          _clearing ||
          generation != _dataGeneration ||
          updated.id != activeProfileId) {
        return false;
      }
    }
    // Capability checks and rule preparation may have awaited while Quit
    // closed admission. No prepared save may enter the queue after its drain.
    if (!profileWritesAllowed) return false;
    final replacedChain = activeProfile.chainExit;
    final wasPreparing =
        activeProfile.groupRouting?.preconnect == true &&
        activeProfile.groupRouting?.enabled == true;
    final saved = await networkSettings.save(updated, fields);
    if (saved && !_disposed && generation == _dataGeneration) {
      if (!wasPreparing &&
          fields.contains('group_routing') &&
          updated.groupRouting?.enabled == true &&
          updated.groupRouting?.preconnect == true) {
        _userDisconnectedThisSession = false;
      }
      unawaited(_maintainStandby());
      if (fields.contains('chain_exit')) {
        unawaited(_rememberChain(replacedChain, updated.chainExit));
      }
      if (activeProfile.routing.adsEnabled) {
        unawaited(maintainAdsRules());
      } else {
        _adsTimer?.cancel();
      }
      if (endpointSubscriptions.supported) {
        unawaited(endpointSubscriptions.refresh(force: true));
      }
    }
    return saved;
  }

  void setActiveProfile(String id) {
    if (!profileWritesAllowed) return;
    if (profiles.any((profile) => profile.id == id)) {
      _connectionIntent++;
      activeProfileId = id;
      scenarios.invalidate();
      endpointSubscriptions.invalidateProbeResults();
      _notifyListeners();
      // Read the catalogue only after the Engine switched accounts; an
      // earlier read would describe the previous account's binding.
      unawaited(
        _queueProfileMutation(
          () => _engine.setActiveProfile(id),
          optimistic: () {
            if (profiles.any((p) => p.id == id)) activeProfileId = id;
          },
        ).then(_refreshSubscriptionsAfterMutation),
      );
    }
  }

  bool canDeleteProfile(String id) {
    if (!profileWritesAllowed || profiles.length <= 1) return false;
    if (snapshot.isTransitional) return false;
    if (!snapshot.isConnected) return true;
    final running = scenarios.catalog?.appliedAccountId;
    return scenarios.runtimeConfirmed && running != null && running != id;
  }

  bool deleteProfile(String id) {
    if (!canDeleteProfile(id)) return false;
    profiles = profiles.where((profile) => profile.id != id).toList();
    profileIdentityStates = Map<String, ProfileIdentityState>.from(
      profileIdentityStates,
    )..remove(id);
    profileIdentityStatuses = Map<String, ProfileIdentityStatus>.from(
      profileIdentityStatuses,
    )..remove(id);
    if (activeProfileId == id) {
      activeProfileId = profiles.first.id;
    }
    endpointSubscriptions.invalidateProbeResults();
    _notifyListeners();
    final mutation = _queueProfileMutation(
      () => _engine.deleteProfile(id),
      optimistic: () {
        profiles = profiles.where((p) => p.id != id).toList();
        profileIdentityStates = {...profileIdentityStates}..remove(id);
        profileIdentityStatuses = {...profileIdentityStatuses}..remove(id);
        if (activeProfileId == id && profiles.isNotEmpty) {
          activeProfileId = profiles.first.id;
        }
      },
    );
    unawaited(mutation.then(_refreshSubscriptionsAfterMutation));
    return true;
  }

  void _refreshSubscriptionsAfterMutation(bool committed) {
    if (committed && !_disposed) unawaited(_maintainStandby());
    if (committed && !_disposed && endpointSubscriptions.supported) {
      unawaited(endpointSubscriptions.refresh(force: true));
    }
  }

  Future<bool> _queueProfileMutation(
    Future<void> Function() mutation, {
    required void Function() optimistic,
  }) {
    if (!profileWritesAllowed) return Future.value(false);
    final generation = _dataGeneration;
    _pendingAccountViews.add(optimistic);
    return networkSettings.enqueue(() async {
      if (_clearing || generation != _dataGeneration) {
        _pendingAccountViews.remove(optimistic);
        return false;
      }
      var succeeded = false;
      try {
        await mutation();
        succeeded = true;
      } on Object catch (error) {
        lastError = userFacingError(strings, error);
      }
      _pendingAccountViews.remove(optimistic);
      try {
        await _refreshProfileCatalog();
      } on Object {
        // Keep the current view if authoritative readback is unavailable.
        // Subsequent mutations retain their original immutable arguments.
      }
      _notifyListeners();
      return succeeded;
    });
  }

  /// Waits for already queued non-secret profile writes. Installers and tests
  /// can use this before terminating the UI process.
  Future<void> flushProfileWrites() => networkSettings.flushed;

  void _notifyListeners() {
    if (!_disposed) {
      notifyListeners();
    }
  }

  /// Suspend presentation work while retaining desktop control/tray observation.
  void setUiVisible(bool visible) {
    if (_disposed || visible == _uiVisible) return;
    _uiVisible = visible;
    _syncScenarioVisibility();
    _uiObservationGeneration++;
    quality.setObservationVisible(visible && _observationVisible);
    diagnostics.setObservationVisible(visible && _observationVisible);
    if (visible && initialized) {
      // Retire a pre-hide status reply. The request owner retries after that
      // reply settles, so visibility never adds concurrent control requests.
      _observationGeneration++;
      _snapshotRevision++;
      unawaited(refreshSnapshot(silent: true));
    }
    _notifyListeners();
  }

  /// Suspend Android control observations without cancelling user operations or VPN work.
  void setObservationVisible(bool visible) {
    if (_disposed || visible == _observationVisible) return;
    _observationVisible = visible;
    _standbyExpiry?.cancel();
    if (!visible && defaultTargetPlatform == TargetPlatform.android) {
      _standbyRefresh?.cancel();
      if (_standbyOpen || _standbyRunning) {
        _standbyExpiry = Timer(const Duration(seconds: 30), () {
          if (!_observationVisible && !hasPendingConnectionStart) {
            unawaited(_stopStandby(release: true));
          }
        });
      }
    }
    _syncScenarioVisibility();
    _observationGeneration++;
    _snapshotRevision++;
    quality.setObservationVisible(visible && _uiVisible);
    diagnostics.setObservationVisible(visible && _uiVisible);
    networkSettings.setObservationVisible(visible);
    if (!visible) {
      _stopPolling();
      _snapshotReconnectTimer?.cancel();
      _snapshotReconnectTimer = null;
      _bootstrapRetryTimer?.cancel();
      _bootstrapRetryTimer = null;
      _snapshotSubscriptionGeneration++;
      unawaited(_cancelSnapshotSubscription());
    } else if (initialized) {
      unawaited(refreshHideFromRecents());
      if (_engine.supportsSnapshotEvents) {
        unawaited(_subscribeToSnapshotEvents());
      }
      if (snapshot.isConnected ||
          snapshot.isTransitional ||
          snapshotStreamDegraded) {
        _startPolling(force: snapshotStreamDegraded);
      }
      unawaited(_finishBootstrap());
    }
  }

  void _startPolling({bool force = false}) {
    if (_disposed || !_observationVisible) return;
    if (_engine.supportsSnapshotEvents && !force) {
      return;
    }
    if (_snapshotTimer != null) {
      return;
    }
    _snapshotTimer = Timer.periodic(
      const Duration(seconds: 1),
      (_) => unawaited(refreshSnapshot(silent: true)),
    );
  }

  void _stopPolling() {
    _snapshotTimer?.cancel();
    _snapshotTimer = null;
  }

  Future<void> _subscribeToSnapshotEvents() async {
    if (_disposed || !_observationVisible || !_engine.supportsSnapshotEvents) {
      return;
    }
    _snapshotReconnectTimer?.cancel();
    _snapshotReconnectTimer = null;
    final generation = ++_snapshotSubscriptionGeneration;
    await _cancelSnapshotSubscription();
    if (_disposed ||
        _clearing ||
        !_observationVisible ||
        generation != _snapshotSubscriptionGeneration) {
      return;
    }
    _snapshotSubscription = _engine.snapshotEvents.listen(
      (EngineSnapshotEvent event) => _handleSnapshotEvent(event, generation),
      onError: (Object error, StackTrace stackTrace) =>
          _handleSnapshotEventError(error, stackTrace, generation),
      onDone: () => _handleSnapshotEventDone(generation),
      cancelOnError: false,
    );
    unawaited(networkSettings.refresh());
  }

  Future<void> _cancelSnapshotSubscription() {
    final previous = _snapshotSubscription;
    _snapshotSubscription = null;
    if (previous == null) return _snapshotCancellation ?? Future<void>.value();
    final cancellation = previous.cancel();
    late final Future<void> barrier;
    barrier = cancellation.whenComplete(() {
      if (identical(_snapshotCancellation, barrier)) {
        _snapshotCancellation = null;
      }
    });
    _snapshotCancellation = barrier;
    return barrier;
  }

  void _handleSnapshotEvent(EngineSnapshotEvent event, int generation) {
    if (_disposed ||
        _clearing ||
        !_observationVisible ||
        generation != _snapshotSubscriptionGeneration) {
      return;
    }
    final next = event.snapshot;
    final deferError = next != null && _connectionErrorNeedsReadback(next);
    // Repeated unconfirmed snapshots must not invalidate their status read.
    if ((next != null && !deferError) || event.networkQuality != null) {
      _snapshotRevision++;
    }
    _snapshotStreamEstablished = true;
    final wasDegraded = snapshotStreamDegraded;
    _snapshotReconnectAttempt = 0;
    _snapshotReconnectTimer?.cancel();
    _snapshotReconnectTimer = null;
    snapshotStreamDegraded = false;
    quality.markStreamUnavailable(false);
    _stopPolling();
    diagnostics.handleEngineEvent(event);
    if (wasDegraded) {
      unawaited(diagnostics.restore(silent: true));
    }
    final handledGeoProgress = event.geoProgress != null && _geoOperationActive;
    if (handledGeoProgress) {
      final progress = event.geoProgress!;
      geoProgress = progress.total > 0 && progress.completed >= progress.total
          ? null
          : progress;
      _notifyListeners();
    }
    final nextQuality = event.networkQuality ?? event.snapshot?.networkQuality;
    final handledNetworkQuality =
        _uiVisible &&
        nextQuality != null &&
        (nextQuality != networkQuality ||
            nextQuality.sampledAt != networkQuality?.sampledAt);
    if (_uiVisible && nextQuality != null && event.snapshot == null) {
      networkQuality = nextQuality;
    }
    final handledCapabilities =
        event.capabilities != null && event.capabilities != engineCapabilities;
    if (handledCapabilities) {
      engineCapabilities = event.capabilities;
    }
    if (event.networkSettings != null) {
      networkSettings.accept(event.networkSettings!);
    }
    if (event.activeTunnelHosts case final count?) {
      _tunnelObservation++;
      _onTunnelCount(count);
    }
    if (event.endpointSubscriptionProbeProgress case final progress?) {
      endpointSubscriptions.acceptProbeProgress(progress);
    }
    final command = _pendingConnection;
    // An error may have been sampled before Stop and delivered after its reply.
    // While Stop is pending, its reply reconciles deferred observations.
    if (deferError && command?.awaitingStopReply != true) {
      unawaited(refreshSnapshot(silent: true));
    }
    if (next != null && !deferError) _initialStatusLoaded = true;
    if (next == null ||
        !(command?.observe(next, defer: deferError) ?? !deferError)) {
      if ((wasDegraded || handledNetworkQuality || handledCapabilities) &&
          !handledGeoProgress) {
        _notifyListeners();
      }
      return;
    }
    final nextError = _connectionBanner(next);
    final errorChanged = nextError != null && nextError != lastError;
    // Presentation equality intentionally ignores quality timestamps. The
    // observation stream must still ingest an unchanged, newly sampled frame,
    // even when its quality-only companion arrived before this full snapshot.
    final snapshotChanged =
        next != snapshot ||
        next.networkQuality?.sampledAt != snapshot.networkQuality?.sampledAt;
    if (!snapshotChanged &&
        !errorChanged &&
        !wasDegraded &&
        !handledNetworkQuality &&
        !handledCapabilities) {
      return;
    }
    snapshot = next;
    _notifyListeners();
  }

  void _handleSnapshotEventError(
    Object error,
    StackTrace stackTrace,
    int generation,
  ) {
    _markSnapshotStreamUnavailable(generation);
  }

  void _handleSnapshotEventDone(int generation) {
    _markSnapshotStreamUnavailable(generation);
  }

  void _markSnapshotStreamUnavailable(int generation) {
    if (_disposed ||
        _clearing ||
        !_observationVisible ||
        generation != _snapshotSubscriptionGeneration) {
      return;
    }
    final established = _snapshotStreamEstablished;
    _noteObservationGap();
    if (established) {
      snapshotStreamDegraded = true;
      quality.markStreamUnavailable(true);
      diagnostics.markEventStreamUnavailable();
    }
    _startPolling(force: true);
    if (_snapshotReconnectTimer == null) {
      final delay =
          _snapshotReconnectDelays[_snapshotReconnectAttempt.clamp(
            0,
            _snapshotReconnectDelays.length - 1,
          )];
      if (_snapshotReconnectAttempt < _snapshotReconnectDelays.length - 1) {
        _snapshotReconnectAttempt += 1;
      }
      _snapshotReconnectTimer = Timer(delay, () {
        _snapshotReconnectTimer = null;
        unawaited(_subscribeToSnapshotEvents());
      });
    }
    if (established) {
      _notifyListeners();
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _standbyRefresh?.cancel();
    _standbyExpiry?.cancel();
    _pendingConnection = null;
    settingsNavigationRequests.dispose();
    _adsTimer?.cancel();
    _zeroTrustCurrentOwner = null;
    _onboardingPollTimer?.cancel();
    _bootstrapGeneration++;
    _bootstrapRetryTimer?.cancel();
    _connectionIntent++;
    _updateOperationGeneration += 1;
    _updateCancellation?.cancel();
    _updateCancellation = null;
    _stopPolling();
    _snapshotReconnectTimer?.cancel();
    _snapshotReconnectTimer = null;
    _snapshotSubscriptionGeneration += 1;
    unawaited(_cancelSnapshotSubscription());
    diagnostics.dispose();
    quality.dispose();
    scenarios.dispose();
    endpointSubscriptions.dispose();
    networkSettings.dispose();
    final controlReleases = _controlOperationReleases.toList().map(
      (release) => release().catchError((Object _) {
        // Activity destruction independently releases every native owner. A
        // disappearing MethodChannel cannot acknowledge additional cleanup.
      }),
    );
    unawaited(
      Future.wait<void>([
        networkSettings.flushed,
        ...controlReleases,
      ]).whenComplete(_engine.dispose),
    );
    super.dispose();
  }
}

/// Engine observations during one local connection command, independent of
/// the optimistic Preparing or Disconnecting state shown before its receipt.
class _ConnectionCommand {
  _ConnectionCommand(this.intent, this.initial, {this.stopping = false})
    : latest = initial;

  final int intent;
  final EngineSnapshot initial;
  final bool stopping;
  bool acknowledged = false;
  EngineSnapshot latest;
  EngineSnapshot? _atDispatch;
  EngineSnapshot? afterDispatch;
  int acceptedObservations = 0;
  bool get sawChange => acceptedObservations != 0;
  bool get dispatched => _atDispatch != null;
  bool get awaitingStopReply => stopping && !acknowledged;

  static bool replyUnavailable(Object error) =>
      error is TimeoutException ||
      error is EngineException &&
          (error.code.startsWith('ENGINE_IPC_') ||
              const {
                'ENGINE_REQUEST_TIMEOUT',
                'ENGINE_START_TIMEOUT',
                'ENGINE_CLOSED',
                'ENGINE_UNAVAILABLE',
              }.contains(error.code));

  void dispatch() => _atDispatch = latest;

  bool observe(EngineSnapshot next, {bool defer = false}) {
    final baseline = _atDispatch ?? initial;
    if (dispatched) afterDispatch = next;
    if (defer) return false;
    latest = next;
    if (!acknowledged &&
        !sawChange &&
        (sameState(baseline, next) ||
            !stopping &&
                baseline.phase == ConnectionPhase.error &&
                next.phase == ConnectionPhase.disconnected)) {
      return false;
    }
    // A newly bound service can report different listener or platform
    // settings while still idle. Publish the settings, but don't turn Cancel
    // back into Connect until the command progresses or is acknowledged.
    final idleRefresh =
        !stopping &&
        !acknowledged &&
        !sawChange &&
        baseline.phase == ConnectionPhase.disconnected &&
        next.phase == ConnectionPhase.disconnected &&
        !next.tunnelInterfacePresent &&
        !next.pendingCleanup;
    if (dispatched && !idleRefresh) acceptedObservations++;
    return true;
  }

  static bool sameState(EngineSnapshot a, EngineSnapshot b) =>
      a.phase == b.phase &&
      a.transport == b.transport &&
      a.addressFamily == b.addressFamily &&
      a.dataPlane == b.dataPlane &&
      listEquals(a.activeListeners, b.activeListeners) &&
      listEquals(a.frontends, b.frontends) &&
      a.connectionErrorKey == b.connectionErrorKey &&
      a.killSwitchState == b.killSwitchState &&
      a.tunnelInterfacePresent == b.tunnelInterfacePresent &&
      a.platformLockdown == b.platformLockdown &&
      a.alwaysOn == b.alwaysOn;
}
