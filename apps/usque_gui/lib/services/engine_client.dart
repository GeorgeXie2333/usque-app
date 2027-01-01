import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../models/app_models.dart';
import '../models/diagnostics_models.dart';
import '../models/network_settings.dart';
import '../models/onboarding_models.dart';
import 'firefox_region_client.dart';

export '../models/network_settings.dart';
export '../models/onboarding_models.dart';

/// Four native registration steps may each try two hosts for 20 seconds each.
/// Allow another 20 seconds for credential persistence and result delivery.
const identityRegistrationTimeout = Duration(seconds: 180);

abstract interface class InitialIdentityClient {
  Future<InitialIdentityState> initializeIdentity(
    UsqueProfile profile, {
    required String operationId,
    required IdentityProvisioningMethod method,
    bool useP384 = false,
    bool resumeOnly = false,
    String? licenseKey,
    String? teamName,
    String? callbackUri,
  });

  Future<InitialIdentityState> getInitialIdentityState(String profileId);
}

/// The largest `config.json` any layer accepts. A real file is about 1.5 KiB.
const identityConfigurationMaxBytes = 32 * 1024;

/// The largest exit-region cover file (`.hex` or `.bin`) any layer accepts.
const regionCoverMaxBytes = 64 * 1024;

/// A single cover file read through the platform picker. Never carries a path.
class RegionCoverFile {
  RegionCoverFile({required this.name, required Uint8List bytes})
    : errorCode = null {
    _bytes = bytes;
  }

  RegionCoverFile.failed({required this.name, required String this.errorCode});

  final String name;
  final String? errorCode;
  Uint8List? _bytes;

  bool get isUsable => errorCode == null && _bytes != null;

  Uint8List get bytes =>
      _bytes ?? (throw StateError('The cover file was discarded.'));

  void wipe() {
    final bytes = _bytes;
    if (bytes != null) bytes.fillRange(0, bytes.length, 0);
    _bytes = null;
  }
}

/// Optional capability for managing app-scoped exit-region cover sequences.
abstract interface class RegionCoverClient {
  Future<RegionCoverFile?> pickRegionCoverFile();
  Future<List<RegionCoverMetadata>> listRegionCovers();
  Future<RegionCoverMetadata> importRegionCover(RegionCoverFile file);
  Future<bool> deleteRegionCover(String coverId);
}

Future<RegionCoverFile?> pickRegionCoverFileFromPlatform() async {
  const channel = MethodChannel('io.github.georgexie2333.usque/engine');
  Map<Object?, Object?>? picked;
  try {
    picked = await channel.invokeMapMethod<Object?, Object?>(
      'readRegionCoverFile',
    );
  } on MissingPluginException {
    throw const EngineException(
      'IMPORT_FILE_UNAVAILABLE',
      'File picker unavailable.',
    );
  } on PlatformException catch (error) {
    final code = switch (error.code) {
      'IMPORT_FILE_UNAVAILABLE' || 'IMPORT_FILE_BUSY' => error.code,
      _ => 'IMPORT_FILE_READ_FAILED',
    };
    throw EngineException(code, 'The cover file could not be read.');
  }
  if (picked == null) return null;
  final name = _displayName(picked['name']);
  final error = picked['error'];
  if (error is String) {
    return RegionCoverFile.failed(
      name: name,
      errorCode: switch (error) {
        'REGION_COVER_TOO_LARGE' => error,
        _ => 'IMPORT_FILE_READ_FAILED',
      },
    );
  }
  final bytes = picked['bytes'];
  if (bytes is! Uint8List || bytes.isEmpty) {
    return RegionCoverFile.failed(name: name, errorCode: 'REGION_COVER_EMPTY');
  }
  if (bytes.length > regionCoverMaxBytes) {
    _wipeIfMutable(bytes);
    return RegionCoverFile.failed(
      name: name,
      errorCode: 'REGION_COVER_TOO_LARGE',
    );
  }
  final owned = Uint8List.fromList(bytes);
  _wipeIfMutable(bytes);
  return RegionCoverFile(name: name, bytes: owned);
}

/// A `config.json` the platform picker read once. It carries the account's
/// secrets, so it lives in memory only until it is submitted or discarded; it
/// never holds a path or URI. The Engine does all parsing: this side only
/// forwards the bytes.
class IdentityConfigurationFile {
  IdentityConfigurationFile({required this.name, required Uint8List bytes})
    : errorCode = null {
    _bytes = bytes;
  }

  /// A picked file that could not be used. It carries no bytes.
  IdentityConfigurationFile.failed({
    required this.name,
    required String this.errorCode,
  });

  /// Display name only; never a directory.
  final String name;
  final String? errorCode;
  Uint8List? _bytes;

  bool get isUsable => errorCode == null && _bytes != null;

  Uint8List get bytes =>
      _bytes ?? (throw StateError('The configuration file was discarded.'));

  /// Overwrites and drops the secrets. Safe to call more than once.
  void wipe() {
    final bytes = _bytes;
    if (bytes != null) bytes.fillRange(0, bytes.length, 0);
    _bytes = null;
  }
}

/// Optional capability: importing an upstream usque `config.json` as an
/// account's identity. Kept apart from [EngineClient] so an engine without it
/// needs no placeholder methods.
abstract interface class IdentityConfigurationClient {
  /// Lets the user choose one file. Null when the dialog was cancelled.
  Future<IdentityConfigurationFile?> pickIdentityConfiguration();

  /// First-run setup from a file. Fills the same journal as the other methods.
  Future<InitialIdentityState> initializeIdentityFromConfiguration(
    UsqueProfile profile, {
    required String operationId,
    required IdentityConfigurationFile file,
    String? teamName,
  });

  Future<ProfileCatalog> createProfileFromConfiguration(
    UsqueProfile profile, {
    required IdentityConfigurationFile file,
    String? teamName,
  });

  /// Repairs a profile whose identity is missing or invalid; never replaces a
  /// working one.
  Future<void> provisionIdentityFromConfiguration(
    UsqueProfile profile, {
    required IdentityConfigurationFile file,
    String? teamName,
  });
}

/// Reads one `config.json` through the platform picker, shared by every
/// platform's native bridge.
Future<IdentityConfigurationFile?> pickIdentityConfigurationFile() async {
  const channel = MethodChannel('io.github.georgexie2333.usque/engine');
  Map<Object?, Object?>? picked;
  try {
    picked = await channel.invokeMapMethod<Object?, Object?>(
      'readWarpConfiguration',
    );
  } on MissingPluginException {
    throw const EngineException(
      'IMPORT_FILE_UNAVAILABLE',
      'File picker unavailable.',
    );
  } on PlatformException catch (error) {
    final code = switch (error.code) {
      'IMPORT_FILE_UNAVAILABLE' || 'IMPORT_FILE_BUSY' => error.code,
      _ => 'IMPORT_FILE_READ_FAILED',
    };
    throw EngineException(code, 'The configuration file could not be read.');
  }
  if (picked == null) return null;
  final name = _displayName(picked['name']);
  final error = picked['error'];
  if (error is String) {
    return IdentityConfigurationFile.failed(
      name: name,
      errorCode: switch (error) {
        'IMPORT_CONFIG_TOO_LARGE' => error,
        _ => 'IMPORT_FILE_READ_FAILED',
      },
    );
  }
  final bytes = picked['bytes'];
  if (bytes is! Uint8List || bytes.isEmpty) {
    return IdentityConfigurationFile.failed(
      name: name,
      errorCode: 'IMPORT_FILE_READ_FAILED',
    );
  }
  if (bytes.length > identityConfigurationMaxBytes) {
    _wipeIfMutable(bytes);
    return IdentityConfigurationFile.failed(
      name: name,
      errorCode: 'IMPORT_CONFIG_TOO_LARGE',
    );
  }
  // Platform replies may be immutable. Keep and wipe only our own copy.
  final owned = Uint8List.fromList(bytes);
  _wipeIfMutable(bytes);
  return IdentityConfigurationFile(name: name, bytes: owned);
}

void _wipeIfMutable(Uint8List bytes) {
  try {
    bytes.fillRange(0, bytes.length, 0);
  } on UnsupportedError {
    // An unmodifiable platform buffer cannot be wiped from here.
  }
}

/// A file name for display: no control characters and a bounded length.
String _displayName(Object? raw) {
  final name = raw is String
      ? raw.replaceAll(RegExp(r'[\u0000-\u001f\u007f]'), ' ').trim()
      : '';
  return name.runes.length <= 96
      ? name
      : '${String.fromCharCodes(name.runes.take(95))}…';
}

abstract interface class MacosKeychainClient {
  Future<EngineSnapshot> connect(
    UsqueProfile profile, {
    bool background = false,
  });
  Future<InitialIdentityState> getInitialIdentityState(
    String profileId, {
    bool allowKeychainInteraction = false,
  });
}

abstract interface class OnboardingPermissionsClient {
  Future<OnboardingPermissionState> getOnboardingPermissions();
  Future<OnboardingPermissionState> prepareOnboardingPermissions();
}

class LinuxServiceState {
  const LinuxServiceState({
    this.ostree = false,
    this.runtimeMissing = false,
    this.socketMissing = false,
    this.installed = false,
    this.compatible = false,
    this.canInstall = false,
    this.canRepair = false,
  });

  factory LinuxServiceState.fromMap(Map<Object?, Object?> map) =>
      LinuxServiceState(
        ostree: map['ostree'] == true,
        runtimeMissing: map['runtime_missing'] == true,
        socketMissing: map['socket_missing'] == true,
        installed: map['installed'] == true,
        compatible: map['compatible'] == true,
        canInstall: map['ostree'] != true && map['can_install'] == true,
        canRepair: map['can_repair'] == true,
      );

  final bool ostree;
  final bool runtimeMissing;
  final bool socketMissing;
  final bool installed;
  final bool compatible;
  final bool canInstall;
  final bool canRepair;
}

abstract interface class LinuxServiceClient {
  Future<LinuxServiceState> getLinuxServiceState();
  Future<void> maintainLinuxService({required bool install});
}

enum MacosServiceAction { install, repair, recover, uninstall }

class MacosServiceState {
  const MacosServiceState({
    this.installed = false,
    this.compatible = false,
    this.canMaintain = false,
    this.recoveryPending = false,
    this.protectionRetained = false,
    this.cleanupConfirmed = false,
    this.tunAvailable = false,
    this.releaseApproved = false,
    this.testTunBuild = false,
    this.preflightPassed = false,
    this.version = '',
  });
  factory MacosServiceState.fromMap(Map<Object?, Object?> map) =>
      MacosServiceState(
        installed: map['installed'] == true,
        compatible: map['compatible'] == true,
        canMaintain: map['canMaintain'] == true,
        recoveryPending: map['recoveryPending'] == true,
        protectionRetained: map['protectionRetained'] == true,
        cleanupConfirmed: map['cleanupConfirmed'] == true,
        tunAvailable: map['tunAvailable'] == true,
        releaseApproved: map['releaseApproved'] == true,
        testTunBuild: map['testTunBuild'] == true,
        preflightPassed: map['preflightPassed'] == true,
        version: map['version'] is String ? map['version']! as String : '',
      );
  final bool installed,
      compatible,
      canMaintain,
      recoveryPending,
      protectionRetained,
      cleanupConfirmed;
  final bool tunAvailable, releaseApproved, testTunBuild, preflightPassed;
  final String version;
}

abstract interface class MacosServiceClient {
  Future<MacosServiceState> getMacosServiceState();
  Future<void> maintainMacosService(MacosServiceAction action);
  Future<void> restartMacosEngineAfterCleanup();
  Future<void> relaunchMacosAppAfterCleanup();
}

class EngineException implements Exception {
  const EngineException(this.code, this.message, {this.retryable = false});

  final String code;
  final String message;
  final bool retryable;

  @override
  String toString() => message;
}

/// A live engine event. [snapshot] is null for heartbeat-only frames such as
/// CapabilitiesChanged.
class EngineSnapshotEvent {
  const EngineSnapshotEvent({
    this.snapshot,
    this.networkQuality,
    this.capabilities,
    this.geoProgress,
    this.diagnosticSession,
    this.diagnosticsChanged = false,
    this.networkSettings,
    this.endpointSubscriptionProbeProgress,
    this.activeTunnelHosts,
  });

  final EngineSnapshot? snapshot;
  final NetworkQualitySnapshot? networkQuality;
  final EngineCapabilities? capabilities;
  final GeoRulesProgress? geoProgress;
  final DiagnosticSession? diagnosticSession;
  final bool diagnosticsChanged;
  final NetworkSettingsState? networkSettings;
  final Map<String, Object?>? endpointSubscriptionProbeProgress;
  final int? activeTunnelHosts;
}

/// Non-secret desktop startup data; identities still need full validation.
abstract interface class StartupProfileClient {
  Future<ProfileCatalog> readStartupProfiles();
}

/// Keeps an Android control owner alive for an explicit multi-step operation.
/// Passive observation never acquires this capability.
abstract interface class ControlOperationClient {
  Future<String> beginControlOperation();
  Future<void> endControlOperation(String ownerToken);
}

abstract interface class EngineClient {
  Future<NetworkSettingsState> saveNetworkSettings(
    String operationId,
    String accountId,
    UsqueProfile values,
    List<String> changedFields,
  );

  Future<NetworkSettingsState> getNetworkSettingsState();

  Future<Map<String, Object?>> scenarioCommand(Map<String, Object?> request);
  bool get supportsSnapshotEvents;

  Stream<EngineSnapshotEvent> get snapshotEvents;

  Future<ProfileCatalog> importLegacyProfiles(
    List<UsqueProfile> profiles,
    String activeProfileId,
  );

  Future<void> upsertProfile(UsqueProfile profile);

  Future<void> renameProfile(String profileId, String name);

  Future<void> deleteProfile(String profileId);

  Future<void> setActiveProfile(String profileId);

  Future<void> provisionIdentity(
    UsqueProfile profile, {
    required IdentityProvisioningMethod method,
    bool useP384 = false,
    String? licenseKey,
    String? teamName,
    String? callbackUri,
  });

  Future<ProfileCatalog> createProfileWithIdentity(
    UsqueProfile profile, {
    required IdentityProvisioningMethod method,
    bool useP384 = false,
    String? licenseKey,
    String? teamName,
    String? callbackUri,
  });

  Future<void> reconfigureActiveProfile(UsqueProfile profile);

  Future<void> updateProxyAuth(
    String profileId, {
    required String username,
    required String password,
    bool confirmed = true,
  });

  Future<void> copyLicenseKey(String profileId);

  Future<void> updateLicenseKey(String profileId, String licenseKey);

  Future<void> unbindLicenseKey(String profileId);

  Future<String?> exportWarpSecret(String profileId);

  Future<String?> consumeLaunchTarget();

  Future<String?> beginZeroTrustLogin(String teamName);

  Future<String?> consumeZeroTrustCallback();

  Future<void> cancelZeroTrustLogin();

  Future<PlatformPreferences> platformPreferences();

  Future<void> setStartOnBoot(bool enabled);

  Future<void> setCloseToTray(bool enabled);

  Future<void> setHideFromRecents(bool enabled);

  Future<void> requestAddQuickSettingsTile();

  Future<PerAppProxySettings> perAppProxy();

  Future<PerAppProxySettings> setPerAppProxy(PerAppProxySettings settings);

  Future<List<InstalledAppInfo>> listInstalledApps();

  Future<Uint8List?> getAppIcon(String packageName);

  Future<EngineSnapshot> connect(UsqueProfile profile);

  Future<EngineSnapshot> disconnect();

  Future<EngineSnapshot> retry();

  Future<EngineSnapshot> snapshot();

  Future<NetworkQualitySnapshot?> getNetworkQuality() async =>
      (await snapshot()).networkQuality;

  Future<EngineCapabilities?> getCapabilities() async => null;

  Future<void> openAlwaysOnVpnSettings();

  Future<DiagnosticSession> startDiagnostics(DiagnosticMode mode);

  Future<DiagnosticSession> cancelDiagnostics(String sessionId);

  Future<DiagnosticSession?> getDiagnostics();

  Future<ConnectionTimeline> getConnectionTimeline();

  Future<String?> exportDiagnostics({String? diagnosticSessionId});

  Future<UpdateCheckResult> checkForUpdates({bool manual = true});

  Future<String> getUpdateCacheDirectory();

  Future<void> verifyUpdatePackage({
    required String path,
    required String version,
    required UpdatePackage package,
  });

  Future<void> installUpdatePackage({
    required String path,
    required String version,
    required UpdatePackage package,
  });

  Future<GeoRulesList> listGeoRules();

  Future<List<GeoRulesUpdateResult>> downloadGeoRules(String countryCode);

  Future<List<GeoRulesUpdateResult>> updateAllGeoRules();

  Future<void> clearAllData({required bool confirmed});

  void dispose();
}

/// The Windows dialog returns a candidate path only. The Agent opens and
/// verifies the selected executable independently on every activation.
Future<String?> chooseWindowsApplicationPath() async {
  const channel = MethodChannel('io.github.georgexie2333.usque/engine');
  return channel.invokeMethod<String>('chooseApplicationPath');
}

abstract interface class DesktopPerAppSessionClient {
  Future<DesktopPerAppStatus> readDesktopPerAppStatus();

  Future<DesktopPerAppStatus> changeDesktopPerAppSession({
    required String token,
    required String operationId,
    required DesktopPerAppReview? review,
  });
}

/// Versioned, device-local selections. Android's package APIs remain separate.
abstract interface class DesktopPerAppClient {
  Future<DesktopPerAppDraft> readDesktopPerAppDraft();

  Future<DesktopPerAppDraft> saveDesktopPerAppDraft(
    PerAppProxySettings settings, {
    required String expectedRevision,
    required String operationId,
  });
}

abstract interface class AdsRulesClient {
  Future<List<GeoRulesUpdateResult>> updateAdsRules();
}

abstract interface class VpnGateClient {
  Future<VpnGateDirectory> listVpnGate({
    String? countryCode,
    bool unknownCountry = false,
    int offset = 0,
    int limit = 50,
    bool favoritesOnly = false,
    bool statusOnly = false,
    VpnGateSort sort = VpnGateSort.status,
  });
  Future<void> refreshVpnGate({bool cancel = false});
  Future<void> vpnGateNode(VpnGateNodeRequest request);
}

abstract interface class WarpWireguardClient {
  Future<Map<Object?, Object?>> warpWireguard(Map<String, Object?> request);
}

/// Authentication inputs and one-use human-verification handoffs use bytes,
/// separate from the metadata accepted by ordinary status requests.
abstract interface class ProtonVpnClient {
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  });
}

abstract interface class ProtonHumanVerificationClient {
  Future<Uint8List?> completeProtonHumanVerification(Uint8List handoff);
  Future<void> cancelProtonHumanVerification();
}

abstract interface class TunnelHostClient {
  Future<Map<String, Object?>> tunnelHostCommand(
    Map<String, Object?> command, {
    String token = '',
    String apiToken = '',
  });
}

abstract interface class GroupRoutingClient {
  Future<Map<String, Object?>> groupRoutingCommand(
    Map<String, Object?> request,
  );
}

Future<({Uint8List bytes, String? name})?> pickMrsRuleSet() async {
  const channel = MethodChannel('io.github.georgexie2333.usque/engine');
  Map<Object?, Object?>? file;
  try {
    file = await channel.invokeMapMethod<Object?, Object?>('readMrsRuleSet');
  } on MissingPluginException {
    throw const EngineException(
      'IMPORT_FILE_UNAVAILABLE',
      'File picker unavailable.',
    );
  } on PlatformException {
    throw const EngineException(
      'IMPORT_FILE_READ_FAILED',
      'Could not read file.',
    );
  }
  if (file == null) return null;
  final bytes = file['bytes'] as Uint8List?;
  if (bytes == null) {
    throw EngineException(
      file['error'] as String? ?? 'MRS_INVALID',
      'Could not read file.',
    );
  }
  if (bytes.isEmpty || bytes.length > 16 * 1024 * 1024) {
    _wipeIfMutable(bytes);
    throw const EngineException('MRS_LIMIT', 'Invalid rule file size.');
  }
  // Platform channels can provide read-only views. The chunk uploader
  // owns a mutable copy and clears it on completion or cancellation.
  final owned = Uint8List.fromList(bytes);
  _wipeIfMutable(bytes);
  final name = file['name'];
  final base = name is String && name.toLowerCase().endsWith('.mrs')
      ? name.substring(0, name.length - 4).trim()
      : null;
  // Only suggest plain display names. Never retain paths, URLs, bidi
  // overrides, or token-like text supplied by a document provider.
  final safe =
      base != null &&
      RegExp(
        r'^[\p{L}\p{M}\p{N}][\p{L}\p{M}\p{N}. _()-]{0,47}$',
        unicode: true,
      ).hasMatch(base) &&
      !RegExp(r'[a-zA-Z0-9_-]{24}').hasMatch(base) &&
      utf8.encode(base).length <= 128;
  return (bytes: owned, name: safe ? base : null);
}

abstract interface class EndpointSubscriptionClient {
  Future<Map<String, Object?>> endpointSubscriptionCommand(
    Map<String, Object?> request,
  );
}

/// A document read once by the platform picker. Never contains a path or URI.
class ChainConfigurationFile {
  const ChainConfigurationFile({
    required this.name,
    this.configuration,
    this.errorCode,
  });
  final String name;
  final String? configuration;
  final String? errorCode;
}

abstract interface class ChainProfileClient {
  Future<ChainProfileResult> chainProfile(Map<String, Object?> request);
  Future<List<ChainConfigurationFile>> pickChainConfigurations();
}

Future<List<ChainConfigurationFile>> pickChainConfigurationFiles() async {
  const channel = MethodChannel('io.github.georgexie2333.usque/engine');
  List<Object?>? files;
  try {
    files = await channel.invokeListMethod<Object?>('readChainConfigurations');
  } on MissingPluginException {
    throw const EngineException(
      'CHAIN_FILE_UNAVAILABLE',
      'File picker unavailable.',
    );
  } on PlatformException catch (error) {
    final code = switch (error.code) {
      'CHAIN_FILE_UNAVAILABLE' ||
      'CHAIN_FILE_BUSY' ||
      'CHAIN_FILE_COUNT_LIMIT' => error.code,
      _ => 'CHAIN_FILE_READ_FAILED',
    };
    throw EngineException(code, 'Configuration files could not be read.');
  }
  if (files == null) return const [];
  if (files.length > 128) {
    throw const EngineException(
      'CHAIN_FILE_COUNT_LIMIT',
      'Select at most 128 files.',
    );
  }
  return files
      .map((entry) {
        final file = entry as Map<Object?, Object?>;
        final name = file['name'] as String? ?? '';
        final error = file['error'] as String?;
        if (error != null) {
          return ChainConfigurationFile(name: name, errorCode: error);
        }
        final bytes = file['bytes'] as Uint8List?;
        if (bytes == null || bytes.isEmpty) {
          return ChainConfigurationFile(
            name: name,
            errorCode: 'CHAIN_FILE_READ_FAILED',
          );
        }
        if (bytes.length > 128 * 1024) {
          return ChainConfigurationFile(
            name: name,
            errorCode: 'CHAIN_FILE_TOO_LARGE',
          );
        }
        // Platform replies may be immutable. Wipe only our own mutable copy.
        final owned = Uint8List.fromList(bytes);
        try {
          return ChainConfigurationFile(
            name: name,
            configuration: utf8.decode(owned),
          );
        } on FormatException {
          return ChainConfigurationFile(
            name: name,
            errorCode: 'CHAIN_FILE_ENCODING_INVALID',
          );
        } finally {
          owned.fillRange(0, owned.length, 0);
        }
      })
      .toList(growable: false);
}

class MethodChannelEngineClient
    implements
        EngineClient,
        VpnGateClient,
        ChainProfileClient,
        WarpWireguardClient,
        ProtonVpnClient,
        ProtonHumanVerificationClient,
        EndpointSubscriptionClient,
        GroupRoutingClient,
        InitialIdentityClient,
        IdentityConfigurationClient,
        OnboardingPermissionsClient,
        ControlOperationClient,
        AdsRulesClient,
        FirefoxRegionAuthClient,
        RegionCoverClient {
  late final FirefoxRegionController _firefox = FirefoxRegionController(
    sendCommand: (command, sensitiveInput) async {
      final raw = await _invoke<String>('firefoxRegion', {
        'command_json': jsonEncode(command),
        'sensitive_input': sensitiveInput,
      });
      if (raw == null || raw.isEmpty) {
        return const <String, Object?>{'error': 'firefox_account_unavailable'};
      }
      final decoded = jsonDecode(raw);
      return decoded is Map
          ? Map<String, Object?>.from(decoded)
          : const <String, Object?>{'error': 'firefox_account_unavailable'};
    },
    openBrowser: (url, userAgent) async =>
        await _invoke<bool>('openFirefoxBrowserSignIn', {
          'url': url,
          'user_agent': userAgent,
        }) ??
        false,
    closeBrowser: () => _invoke<void>('closeFirefoxBrowserSignIn'),
  );

  @override
  bool get supportsFirefoxBrowserSignIn => _firefox.supportsBrowserSignIn;

  @override
  String get firefoxBrowserLoginUrl => _firefox.browserLoginUrl;

  @override
  String get firefoxUserAgent => _firefox.userAgent;

  @override
  ValueListenable<FirefoxPool?> firefoxPool(String profileId) =>
      _firefox.poolFor(profileId);

  @override
  FirefoxEnrollment firefoxEnrollment(String profileId) =>
      _firefox.enrollmentFor(profileId);

  @override
  Future<void> removeFirefoxPool(String profileId) =>
      _firefox.removePool(profileId);

  Future<Map<String, Object?>> _regionCoverCommand(
    Map<String, Object?> command, {
    Uint8List? fileBytes,
  }) async {
    final raw = await _invoke<String>('regionCover', {
      'command_json': jsonEncode(command),
      'file_bytes': fileBytes ?? Uint8List(0),
    });
    if (raw == null || raw.isEmpty) {
      throw const EngineException(
        'REGION_COVER_STORAGE_FAILED',
        'Cover storage unavailable.',
      );
    }
    final decoded = jsonDecode(raw);
    if (decoded is! Map) {
      throw const EngineException(
        'REGION_COVER_STORAGE_FAILED',
        'Invalid cover response.',
      );
    }
    final map = Map<String, Object?>.from(decoded);
    final error = map['error'];
    if (error is String && error.isNotEmpty) {
      throw EngineException(error, 'Cover command failed.');
    }
    return map;
  }

  @override
  Future<RegionCoverFile?> pickRegionCoverFile() =>
      pickRegionCoverFileFromPlatform();

  @override
  Future<List<RegionCoverMetadata>> listRegionCovers() async {
    final map = await _regionCoverCommand({'action': 'list'});
    final raw = map['covers'];
    if (raw is! List) return const <RegionCoverMetadata>[];
    return [
      for (final item in raw)
        if (item is Map) RegionCoverMetadata.fromMap(item),
    ];
  }

  @override
  Future<RegionCoverMetadata> importRegionCover(RegionCoverFile file) async {
    if (!file.isUsable) {
      throw EngineException(
        file.errorCode ?? 'IMPORT_FILE_READ_FAILED',
        'The cover file could not be imported.',
      );
    }
    final map = await _regionCoverCommand({
      'action': 'import',
      'name': file.name,
    }, fileBytes: file.bytes);
    final cover = map['cover'];
    if (cover is! Map) {
      throw const EngineException(
        'REGION_COVER_STORAGE_FAILED',
        'Missing imported cover metadata.',
      );
    }
    return RegionCoverMetadata.fromMap(cover);
  }

  @override
  Future<bool> deleteRegionCover(String coverId) async {
    final map = await _regionCoverCommand({'action': 'delete', 'id': coverId});
    return map['deleted'] == true;
  }

  @override
  Future<void> refreshFirefoxPool(String profileId) =>
      _firefox.refreshPool(profileId);

  @override
  Future<FirefoxJobState> startFirefoxBrowserLogin({
    required String profileId,
    required int acceptedVersion,
    required String email,
    required String sessionToken,
  }) => _firefox.startBrowserLogin(
    profileId: profileId,
    acceptedVersion: acceptedVersion,
    email: email,
    sessionToken: sessionToken,
  );

  @override
  Future<FirefoxJobState> pollFirefoxJob(String jobId) =>
      _firefox.pollJob(jobId);

  @override
  Future<void> cancelFirefoxJob(String jobId) => _firefox.cancelJob(jobId);

  @override
  Future<bool> openFirefoxBrowserSignIn({
    required String url,
    required String userAgent,
  }) => _firefox.openBrowser(url, userAgent);

  @override
  Future<void> closeFirefoxBrowserSignIn() => _firefox.closeBrowser();
  bool _continuousConnection = false;

  @override
  Future<String> beginControlOperation() async {
    final value = await _invoke<Map<Object?, Object?>>('beginControlOperation');
    final token = value?['owner_token'];
    if (token is! String ||
        !RegExp(
          r'^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$',
        ).hasMatch(token)) {
      throw const EngineException(
        'ENGINE_IPC_UNAVAILABLE',
        'The Android control owner was not confirmed.',
      );
    }
    return token;
  }

  @override
  Future<void> endControlOperation(String ownerToken) =>
      _invoke<void>('endControlOperation', {'owner_token': ownerToken});

  @override
  Future<InitialIdentityState> initializeIdentity(
    UsqueProfile profile, {
    required String operationId,
    required IdentityProvisioningMethod method,
    bool useP384 = false,
    bool resumeOnly = false,
    String? licenseKey,
    String? teamName,
    String? callbackUri,
  }) async {
    final value = await _invoke<Map<Object?, Object?>>('initializeIdentity', {
      'operation_id': operationId,
      'profile_id': profile.id,
      'method': method.name,
      if (useP384) 'use_p384': true,
      'resume_only': resumeOnly,
      'license_key': licenseKey,
      'team_name': teamName,
      'callback_uri': callbackUri,
      'terms_accepted': true,
      'locale': PlatformDispatcher.instance.locale.toLanguageTag(),
    }).timeout(identityRegistrationTimeout);
    if (value == null) {
      throw const EngineException(
        'INITIAL_IDENTITY_UNSUPPORTED',
        'Initial setup unavailable.',
      );
    }
    return InitialIdentityState.fromMap(value);
  }

  @override
  Future<InitialIdentityState> getInitialIdentityState(String profileId) async {
    final value = await _invoke<Map<Object?, Object?>>(
      'getInitialIdentityState',
      {'profile_id': profileId},
    ).timeout(const Duration(seconds: 5));
    if (value == null) {
      throw const EngineException(
        'INITIAL_IDENTITY_UNSUPPORTED',
        'Initial setup unavailable.',
      );
    }
    return InitialIdentityState.fromMap(value);
  }

  @override
  Future<IdentityConfigurationFile?> pickIdentityConfiguration() =>
      pickIdentityConfigurationFile();

  @override
  Future<InitialIdentityState> initializeIdentityFromConfiguration(
    UsqueProfile profile, {
    required String operationId,
    required IdentityConfigurationFile file,
    String? teamName,
  }) async {
    final value = await _invoke<Map<Object?, Object?>>('initializeIdentity', {
      'operation_id': operationId,
      'profile_id': profile.id,
      'method': IdentityProvisioningMethod.importConfig.name,
      'resume_only': false,
      'configuration': file.bytes,
      'team_name': teamName,
      'terms_accepted': true,
      'locale': PlatformDispatcher.instance.locale.toLanguageTag(),
    }).timeout(identityRegistrationTimeout);
    if (value == null) {
      throw const EngineException(
        'INITIAL_IDENTITY_UNSUPPORTED',
        'Initial setup unavailable.',
      );
    }
    return InitialIdentityState.fromMap(value);
  }

  @override
  Future<ProfileCatalog> createProfileFromConfiguration(
    UsqueProfile profile, {
    required IdentityConfigurationFile file,
    String? teamName,
  }) async => _profileCatalogFromMap(
    await _invoke<Map<Object?, Object?>>(
      'createProfileWithIdentity',
      <String, Object?>{
        'profile': profile.toMap(),
        'method': IdentityProvisioningMethod.importConfig.name,
        'configuration': file.bytes,
        'team_name': teamName,
        'terms_accepted': true,
        'locale': PlatformDispatcher.instance.locale.toLanguageTag(),
      },
    ),
  );

  @override
  Future<void> provisionIdentityFromConfiguration(
    UsqueProfile profile, {
    required IdentityConfigurationFile file,
    String? teamName,
  }) async {
    await _invoke<void>('provisionIdentity', <String, Object?>{
      'profile_id': profile.id,
      'method': IdentityProvisioningMethod.importConfig.name,
      'configuration': file.bytes,
      'team_name': teamName,
      'terms_accepted': true,
      'locale': PlatformDispatcher.instance.locale.toLanguageTag(),
    });
  }

  @override
  Future<OnboardingPermissionState> getOnboardingPermissions() async =>
      OnboardingPermissionState.fromMap(
        await _invoke<Map<Object?, Object?>>(
              'getOnboardingPermissions',
            ).timeout(const Duration(seconds: 5)) ??
            const {},
      );

  @override
  Future<OnboardingPermissionState> prepareOnboardingPermissions() async =>
      OnboardingPermissionState.fromMap(
        await _invoke<Map<Object?, Object?>>('prepareOnboardingPermissions') ??
            const {},
      );

  @override
  Future<Map<Object?, Object?>> warpWireguard(
    Map<String, Object?> request,
  ) async =>
      await _invoke<Map<Object?, Object?>>('warpWireguard', request) ??
      const {};

  @override
  Future<Map<String, Object?>> scenarioCommand(
    Map<String, Object?> request,
  ) async {
    final value = await _invoke<Map<Object?, Object?>>(
      'scenarioCommand',
      request,
    );
    if (value == null) {
      throw const EngineException(
        'SCENARIO_RESULT_UNKNOWN',
        'The scenario result could not be confirmed.',
      );
    }
    return Map<String, Object?>.from(value);
  }

  @override
  Future<Map<String, Object?>> groupRoutingCommand(
    Map<String, Object?> request,
  ) async {
    final value = await _invoke<Map<Object?, Object?>>(
      'groupRoutingCommand',
      request,
    );
    if (value == null) {
      throw const EngineException('MRS_UNAVAILABLE', 'Rules unavailable.');
    }
    return Map<String, Object?>.from(value);
  }

  @override
  Future<Map<String, Object?>> endpointSubscriptionCommand(
    Map<String, Object?> request,
  ) async {
    final value = await _invoke<Map<Object?, Object?>>(
      'endpointSubscriptionCommand',
      request,
    );
    if (value == null) {
      throw const EngineException(
        'SUBSCRIPTION_RESULT_UNKNOWN',
        'The endpoint subscription operation could not be confirmed.',
      );
    }
    return Map<String, Object?>.from(value);
  }

  @override
  Future<ProtonVpnResult> protonVpn(
    Map<String, Object?> command, {
    Uint8List? sensitiveInput,
  }) async {
    if (sensitiveInput != null && sensitiveInput.length > 40 * 1024) {
      throw const EngineException(
        'PROTON_INPUT_TOO_LARGE',
        'Invalid authentication input.',
      );
    }
    final value = await _invoke<Map<Object?, Object?>>('protonVpn', {
      'command_json': encodeProtonVpnCommand(command),
      'sensitive_input': sensitiveInput ?? Uint8List(0),
    });
    if (value == null || value['metadata'] is! Map) {
      throw const EngineException(
        'PROTON_UNAVAILABLE',
        'Proton VPN is unavailable.',
      );
    }
    final handoff = value['sensitive_handoff'];
    if (handoff != null &&
        (handoff is! Uint8List || handoff.length > 64 * 1024)) {
      throw const EngineException(
        'PROTON_INVALID_RESPONSE',
        'Invalid Proton response.',
      );
    }
    return ProtonVpnResult(
      metadata: Map<Object?, Object?>.from(value['metadata'] as Map),
      sensitiveHandoff: handoff as Uint8List?,
    );
  }

  @override
  Future<Uint8List?> completeProtonHumanVerification(Uint8List handoff) =>
      _invoke<Uint8List>('completeProtonHumanVerification', {
        'handoff': handoff,
      });

  @override
  Future<void> cancelProtonHumanVerification() =>
      _invoke<void>('cancelProtonHumanVerification');
  @override
  Future<ChainProfileResult> chainProfile(Map<String, Object?> request) async =>
      ChainProfileResult.fromMap(
        await _invoke<Map<Object?, Object?>>('chainProfile', request) ??
            const {},
      );
  @override
  Future<List<ChainConfigurationFile>> pickChainConfigurations() =>
      pickChainConfigurationFiles();
  @override
  Future<VpnGateDirectory> listVpnGate({
    String? countryCode,
    bool unknownCountry = false,
    int offset = 0,
    int limit = 50,
    bool favoritesOnly = false,
    bool statusOnly = false,
    VpnGateSort sort = VpnGateSort.status,
  }) async {
    final result = await _invoke<Map<Object?, Object?>>('listVpnGate', {
      'country_code': countryCode,
      'unknown_country': unknownCountry,
      'offset': offset,
      'limit': limit,
      'favorites_only': favoritesOnly,
      'status_only': statusOnly,
      'sort': sort.wireName,
    });
    if (result == null) {
      throw const EngineException(
        'VPN_GATE_UNAVAILABLE',
        'The catalogue service is unavailable.',
      );
    }
    return VpnGateDirectory.fromMap(result);
  }

  @override
  Future<void> refreshVpnGate({bool cancel = false}) async {
    await _invoke<Object?>('refreshVpnGate', {'cancel': cancel});
  }

  @override
  Future<void> vpnGateNode(VpnGateNodeRequest request) async {
    await _invoke<Object?>('vpnGateNode', request.toMap());
  }

  Future<bool> checkGateRegion(VpnGateNodeRequest request) async =>
      await _invoke<bool>('vpnGateNode', {
        ...request.toMap(),
        'preflight': true,
      }) ==
      true;

  @override
  Future<NetworkSettingsState> saveNetworkSettings(
    String operationId,
    String accountId,
    UsqueProfile values,
    List<String> changedFields,
  ) async {
    final result = await _invoke<Map<Object?, Object?>>('saveNetworkSettings', {
      'operation_id': operationId,
      'account_id': accountId,
      'values': values.toMap(),
      'changed_fields': changedFields,
    });
    return NetworkSettingsState.fromMap(result ?? const {});
  }

  @override
  Future<NetworkSettingsState> getNetworkSettingsState() async =>
      NetworkSettingsState.fromMap(
        await _invoke<Map<Object?, Object?>>('getNetworkSettingsState') ??
            const {},
      );
  static const MethodChannel _channel = MethodChannel(
    'io.github.georgexie2333.usque/engine',
  );
  static const EventChannel _events = EventChannel(
    'io.github.georgexie2333.usque/engine_events',
  );

  static EngineSnapshot _snapshotFromMap(Map<Object?, Object?>? value) {
    final map = value ?? const <Object?, Object?>{};
    // Android sends typed listener kinds and separate platform TUN evidence,
    // not the desktop protocol's structured frontend records. Normalize both
    // method replies and pushed events here without consulting profile intent.
    // Preserve explicit records if a future Android producer supplies them.
    if (map.containsKey('frontends') ||
        map['platform_state_observed'] != true ||
        map['vpn_service_state'] != 'running' ||
        map['vpn_process_state'] != 'reachable' ||
        map['native_runtime_state'] != 'running' ||
        map['pending_cleanup'] == true) {
      return EngineSnapshot.fromMap(map);
    }
    final phase = switch (map['phase']) {
      'connected' => FrontendPhase.active,
      'degraded' => FrontendPhase.degraded,
      'reconnecting' => FrontendPhase.reconnecting,
      'preparing' ||
      'connectingH3' ||
      'connectingH2' => FrontendPhase.preparing,
      'disconnected' || 'disconnecting' => FrontendPhase.disabled,
      'error' => FrontendPhase.error,
      _ => null,
    };
    if (phase == null) {
      return EngineSnapshot.fromMap(map);
    }
    final frontends = <Map<String, Object>>[];
    void add(FrontendKind kind, bool active) {
      // Only the runtime can associate a bound address with its protocol.
      // Configured ports may have changed or failed to bind.
      final bound = map['active_${kind.name}_listeners'];
      frontends.add({
        'kind': kind.name,
        'phase': (active ? phase : FrontendPhase.disabled).name,
        if (active &&
            kind != FrontendKind.tunnel &&
            bound is List &&
            bound.every((address) => address is String && address.isNotEmpty))
          'listeners': bound,
      });
    }

    final tunFdValid = map['tun_fd_valid'];
    // Missing or contradictory observations remain unknown. Tunnel address
    // availability describes the upstream transport, not a local VPN interface.
    if (tunFdValid is bool && map['tun_interface_present'] == tunFdValid) {
      add(FrontendKind.tunnel, tunFdValid);
    }
    final activeFrontends = map['active_frontends'];
    if (activeFrontends is List &&
        activeFrontends.every((kind) => kind is String)) {
      add(FrontendKind.socks5, activeFrontends.contains('socks5'));
      add(FrontendKind.http, activeFrontends.contains('http'));
    }
    return EngineSnapshot.fromMap({...map, 'frontends': frontends});
  }

  @override
  bool get supportsSnapshotEvents => true;

  @override
  Stream<EngineSnapshotEvent> get snapshotEvents {
    return _events.receiveBroadcastStream().map((Object? value) {
      if (value is! Map) {
        throw const EngineException(
          'ENGINE_EVENT_INVALID',
          'The Android VPN process sent an invalid status event.',
        );
      }
      final map = Map<Object?, Object?>.from(value);
      final progress = map['geo_progress'];
      return EngineSnapshotEvent(
        networkSettings: map['network_settings'] is Map
            ? NetworkSettingsState.fromMap(
                Map<Object?, Object?>.from(map['network_settings'] as Map),
              )
            : null,
        snapshot: map.containsKey('phase') ? _snapshotFromMap(map) : null,
        geoProgress: progress is Map
            ? geoRulesProgressFromMap(Map<Object?, Object?>.from(progress))
            : null,
        diagnosticSession: map['diagnostic_session'] is Map
            ? DiagnosticSession.fromMap(
                Map<Object?, Object?>.from(map['diagnostic_session'] as Map),
              )
            : null,
        diagnosticsChanged: map.containsKey('diagnostic_session'),
        endpointSubscriptionProbeProgress:
            map['endpoint_subscription_probe_progress'] is Map
            ? Map<String, Object?>.from(
                map['endpoint_subscription_probe_progress'] as Map,
              )
            : null,
      );
    });
  }

  @override
  Future<NetworkQualitySnapshot?> getNetworkQuality() async =>
      (await snapshot()).networkQuality;

  @override
  Future<EngineCapabilities?> getCapabilities() async {
    final value = await _invoke<Map<Object?, Object?>>('getCapabilities');
    final capabilities = value == null
        ? null
        : EngineCapabilities.fromMap(value);
    _continuousConnection = capabilities?.continuousConnection ?? false;
    return capabilities;
  }

  @override
  Future<ProfileCatalog> importLegacyProfiles(
    List<UsqueProfile> profiles,
    String activeProfileId,
  ) async {
    final result = await _invoke<Map<Object?, Object?>>(
      'importLegacyProfiles',
      <String, Object>{
        'profiles': profiles.map((profile) => profile.toMap()).toList(),
        'active_profile_id': activeProfileId,
      },
    );
    final map = result ?? const <Object?, Object?>{};
    final decodedProfiles =
        (map['profiles'] as List?)
            ?.whereType<Map<Object?, Object?>>()
            .map(
              (profile) =>
                  UsqueProfile.fromMap(Map<String, Object?>.from(profile)),
            )
            .toList(growable: false) ??
        const <UsqueProfile>[];
    final active = map['active_profile_id'] as String?;
    if (decodedProfiles.isEmpty || active == null) {
      throw const EngineException(
        'CONFIGURATION_INVALID',
        'The Rust profile store returned an invalid catalog.',
      );
    }
    return ProfileCatalog(
      sharedNetwork: map['shared_network_profile'] is Map
          ? UsqueProfile.fromMap(
              Map<String, Object?>.from(map['shared_network_profile'] as Map),
            )
          : null,
      profiles: decodedProfiles,
      activeProfileId: active,
      identityStates: _identityStatesFromMap(map),
      identityStatuses: _identityStatusesFromMap(map),
    );
  }

  @override
  Future<String?> consumeLaunchTarget() =>
      _invoke<String>('consumeLaunchTarget');

  @override
  Future<String?> beginZeroTrustLogin(String teamName) => _invoke<String>(
    'beginZeroTrustLogin',
    <String, Object>{'team_name': teamName},
  );

  @override
  Future<String?> consumeZeroTrustCallback() =>
      _invoke<String>('consumeZeroTrustCallback');

  @override
  Future<void> cancelZeroTrustLogin() => _invoke<void>('cancelZeroTrustLogin');

  @override
  Future<PlatformPreferences> platformPreferences() async {
    final value = await _invoke<Map<Object?, Object?>>('platformPreferences');
    return PlatformPreferences.fromMap(value ?? const <Object?, Object?>{});
  }

  @override
  Future<void> setStartOnBoot(bool enabled) =>
      _invoke<void>('setStartOnBoot', <String, Object>{'enabled': enabled});

  @override
  Future<void> setCloseToTray(bool enabled) async {}

  @override
  Future<void> setHideFromRecents(bool enabled) =>
      _invoke<void>('setHideFromRecents', <String, Object>{'enabled': enabled});

  @override
  Future<void> requestAddQuickSettingsTile() =>
      _invoke<void>('requestAddQuickSettingsTile');

  @override
  Future<PerAppProxySettings> perAppProxy() async {
    final value = await _invoke<Map<Object?, Object?>>('perAppProxy');
    return PerAppProxySettings.fromMap(value ?? const <Object?, Object?>{});
  }

  @override
  Future<PerAppProxySettings> setPerAppProxy(
    PerAppProxySettings settings,
  ) async {
    final value = await _invoke<Map<Object?, Object?>>(
      'setPerAppProxy',
      settings.toMap(),
    );
    return PerAppProxySettings.fromMap(value ?? settings.toMap());
  }

  @override
  Future<List<InstalledAppInfo>> listInstalledApps() async {
    final value = await _invoke<List<Object?>>('listInstalledApps');
    return (value ?? const <Object?>[])
        .whereType<Map<Object?, Object?>>()
        .map(InstalledAppInfo.fromMap)
        .where((app) => app.packageName.isNotEmpty)
        .toList(growable: false);
  }

  @override
  Future<Uint8List?> getAppIcon(String packageName) => _invoke<Uint8List>(
    'getAppIcon',
    <String, Object>{'package_name': packageName},
  );

  @override
  Future<void> openAlwaysOnVpnSettings() =>
      _invoke<void>('openAlwaysOnVpnSettings');

  @override
  Future<void> upsertProfile(UsqueProfile profile) =>
      _invoke<void>('upsertProfile', profile.toMap());

  @override
  Future<void> renameProfile(String profileId, String name) =>
      _invoke<void>('renameProfile', {'profile_id': profileId, 'name': name});

  @override
  Future<void> deleteProfile(String profileId) =>
      _invoke<void>('deleteProfile', <String, Object>{'profile_id': profileId});

  @override
  Future<void> setActiveProfile(String profileId) => _invoke<void>(
    'setActiveProfile',
    <String, Object>{'profile_id': profileId},
  );

  @override
  Future<void> provisionIdentity(
    UsqueProfile profile, {
    required IdentityProvisioningMethod method,
    bool useP384 = false,
    String? licenseKey,
    String? teamName,
    String? callbackUri,
  }) async {
    await _invoke<void>('provisionIdentity', <String, Object?>{
      'profile_id': profile.id,
      'method': method.name,
      if (useP384) 'use_p384': true,
      'license_key': licenseKey,
      'team_name': teamName,
      'callback_uri': callbackUri,
      'terms_accepted': true,
      'locale': PlatformDispatcher.instance.locale.toLanguageTag(),
    });
  }

  @override
  Future<ProfileCatalog> createProfileWithIdentity(
    UsqueProfile profile, {
    required IdentityProvisioningMethod method,
    bool useP384 = false,
    String? licenseKey,
    String? teamName,
    String? callbackUri,
  }) async {
    return _profileCatalogFromMap(
      await _invoke<Map<Object?, Object?>>(
        'createProfileWithIdentity',
        <String, Object?>{
          'profile': profile.toMap(),
          'method': method.name,
          if (useP384) 'use_p384': true,
          'license_key': licenseKey,
          'team_name': teamName,
          'callback_uri': callbackUri,
          'terms_accepted': true,
          'locale': PlatformDispatcher.instance.locale.toLanguageTag(),
        },
      ),
    );
  }

  ProfileCatalog _profileCatalogFromMap(Map<Object?, Object?>? result) {
    final map = result ?? const <Object?, Object?>{};
    final profiles =
        (map['profiles'] as List?)
            ?.whereType<Map<Object?, Object?>>()
            .map(
              (value) => UsqueProfile.fromMap(Map<String, Object?>.from(value)),
            )
            .toList(growable: false) ??
        const <UsqueProfile>[];
    final active = map['active_profile_id'] as String?;
    if (profiles.isEmpty || active == null) {
      throw const EngineException(
        'CONFIGURATION_INVALID',
        'The native profile store returned an invalid catalog.',
      );
    }
    return ProfileCatalog(
      profiles: profiles,
      activeProfileId: active,
      identityStates: _identityStatesFromMap(map),
      identityStatuses: _identityStatusesFromMap(map),
      sharedNetwork: map['shared_network_profile'] is Map
          ? UsqueProfile.fromMap(
              Map<String, Object?>.from(map['shared_network_profile'] as Map),
            )
          : null,
    );
  }

  @override
  Future<void> reconfigureActiveProfile(UsqueProfile profile) {
    return _invoke<void>('reconfigureActiveProfile', profile.toMap());
  }

  @override
  Future<void> updateProxyAuth(
    String profileId, {
    required String username,
    required String password,
    bool confirmed = true,
  }) async {
    if ((await getCapabilities())?.sharedProxyAuthApplication != true) {
      throw const EngineException(
        'PROXY_AUTH_UNSUPPORTED',
        'Update the Engine before saving shared credentials.',
      );
    }
    return _invoke<void>('updateProxyAuth', <String, Object>{
      'profile_id': profileId,
      'username': username,
      'password': password,
      'confirmed': confirmed,
    });
  }

  @override
  Future<void> copyLicenseKey(String profileId) => _invoke<void>(
    'copyLicenseKey',
    <String, Object>{'profile_id': profileId},
  );

  @override
  Future<void> updateLicenseKey(String profileId, String licenseKey) =>
      _invoke<void>('updateLicenseKey', <String, Object>{
        'profile_id': profileId,
        'license_key': licenseKey,
      });

  @override
  Future<void> unbindLicenseKey(String profileId) => _invoke<void>(
    'unbindLicenseKey',
    <String, Object>{'profile_id': profileId},
  );

  @override
  Future<String?> exportWarpSecret(String profileId) => _invoke<String>(
    'exportWarpSecret',
    <String, Object>{'profile_id': profileId},
  );

  @override
  Future<EngineSnapshot> connect(UsqueProfile profile) async {
    final result = await _invoke<Map<Object?, Object?>>('connect', {
      ...profile.toMap(),
      if (_continuousConnection) 'continuous': true,
    });
    return _snapshotFromMap(result);
  }

  @override
  Future<EngineSnapshot> disconnect() async {
    final result = await _invoke<Map<Object?, Object?>>('disconnect');
    return _snapshotFromMap(result);
  }

  @override
  Future<EngineSnapshot> retry() async {
    final result = await _invoke<Map<Object?, Object?>>('retry', {
      if (_continuousConnection) 'continuous': true,
    });
    return _snapshotFromMap(result);
  }

  @override
  Future<EngineSnapshot> snapshot() async {
    final result = await _invoke<Map<Object?, Object?>>('snapshot');
    return _snapshotFromMap(result);
  }

  @override
  Future<DiagnosticSession> startDiagnostics(DiagnosticMode mode) async {
    final result = await _invoke<Map<Object?, Object?>>(
      'startDiagnostics',
      <String, Object>{'mode': mode.name},
    );
    return DiagnosticSession.fromMap(result ?? const <Object?, Object?>{});
  }

  @override
  Future<DiagnosticSession> cancelDiagnostics(String sessionId) async {
    final result = await _invoke<Map<Object?, Object?>>(
      'cancelDiagnostics',
      <String, Object>{'session_id': sessionId},
    );
    return DiagnosticSession.fromMap(result ?? const <Object?, Object?>{});
  }

  @override
  Future<DiagnosticSession?> getDiagnostics() async {
    final result = await _invoke<Map<Object?, Object?>>('getDiagnostics');
    if (result == null || (result['session_id'] as String? ?? '').isEmpty) {
      return null;
    }
    return DiagnosticSession.fromMap(result);
  }

  @override
  Future<ConnectionTimeline> getConnectionTimeline() async {
    // Android exposes its live platform/runtime history through the same map
    // contract. Older native builds return an empty map, which is a valid
    // unknown timeline rather than fabricated measurements.
    final result = await _invoke<Map<Object?, Object?>>(
      'getConnectionTimeline',
    );
    return connectionTimelineFromMap(result ?? const <Object?, Object?>{});
  }

  @override
  Future<String?> exportDiagnostics({String? diagnosticSessionId}) =>
      _invoke<String>('exportDiagnostics', <String, Object?>{
        'diagnostic_session_id': ?diagnosticSessionId,
      });

  @override
  Future<UpdateCheckResult> checkForUpdates({bool manual = true}) async {
    final result = await _invoke<Map<Object?, Object?>>(
      'checkForUpdates',
      <String, Object>{'manual': manual},
    );
    return UpdateCheckResult.fromMap(result ?? const <Object?, Object?>{});
  }

  @override
  Future<String> getUpdateCacheDirectory() async {
    final result = await _invoke<String>('getUpdateCacheDirectory');
    if (result == null || result.isEmpty) {
      throw const EngineException(
        'UPDATE_STORAGE_UNAVAILABLE',
        'The platform did not provide an update cache directory.',
      );
    }
    return result;
  }

  @override
  Future<void> verifyUpdatePackage({
    required String path,
    required String version,
    required UpdatePackage package,
  }) => _invoke<void>('verifyUpdatePackage', <String, Object>{
    'path': path,
    'version': version,
    'package': package.toMap(),
  });

  @override
  Future<void> installUpdatePackage({
    required String path,
    required String version,
    required UpdatePackage package,
  }) => _invoke<void>('installUpdatePackage', <String, Object>{
    'path': path,
    'version': version,
    'package': package.toMap(),
  });

  @override
  Future<GeoRulesList> listGeoRules() async {
    final result = await _invoke<Map<Object?, Object?>>('listGeoRules');
    return _geoRulesListFromMap(result ?? const <Object?, Object?>{});
  }

  @override
  Future<List<GeoRulesUpdateResult>> downloadGeoRules(
    String countryCode,
  ) async {
    final result = await _invoke<Map<Object?, Object?>>(
      'downloadGeoRules',
      <String, Object>{'country_code': countryCode},
    );
    return _geoRulesUpdateFromMap(result ?? const <Object?, Object?>{});
  }

  @override
  Future<List<GeoRulesUpdateResult>> updateAdsRules() async {
    final result = await _invoke<Map<Object?, Object?>>('updateAdsRules');
    return _geoRulesUpdateFromMap(result ?? const <Object?, Object?>{});
  }

  @override
  Future<List<GeoRulesUpdateResult>> updateAllGeoRules() async {
    final result = await _invoke<Map<Object?, Object?>>('updateAllGeoRules');
    return _geoRulesUpdateFromMap(result ?? const <Object?, Object?>{});
  }

  @override
  Future<void> clearAllData({required bool confirmed}) async {
    _firefox.clearAll();
    await _invoke<void>('clearAllData', <String, Object>{
      'confirmed': confirmed,
    });
  }

  @override
  void dispose() {}

  Future<T?> _invoke<T>(String method, [Object? arguments]) async {
    try {
      return await _channel.invokeMethod<T>(method, arguments);
    } on MissingPluginException {
      throw const EngineException(
        'ENGINE_UNAVAILABLE',
        'The native Usque Engine is not available in this build yet.',
      );
    } on PlatformException catch (error) {
      throw EngineException(
        error.code,
        error.message ?? 'The native engine rejected this operation.',
      );
    }
  }
}

GeoRulesList _geoRulesListFromMap(Map<Object?, Object?> map) {
  final entries = (map['entries'] as List?)
      ?.whereType<Map<Object?, Object?>>()
      .map(
        (entry) => GeoRulesEntry(
          countryCode: entry['country_code'] as String? ?? '',
          hasGeoip: entry['has_geoip'] as bool? ?? false,
          hasGeosite: entry['has_geosite'] as bool? ?? false,
          lastUpdatedUnixMilliseconds:
              (entry['last_updated_unix_milliseconds'] as num?)?.toInt() ?? 0,
        ),
      )
      .where((entry) => entry.countryCode.isNotEmpty)
      .toList(growable: false);
  return GeoRulesList(
    entries: entries ?? const <GeoRulesEntry>[],
    lastSuccessfulUpdateUnixMilliseconds:
        (map['last_successful_update_unix_milliseconds'] as num?)?.toInt() ?? 0,
    hasGlobalGeosite: map['has_global_geosite'] as bool? ?? false,
    hasAds: map['has_ads'] == true,
    adsRevision: map['ads_revision'] as String? ?? '',
    globalGeositeUpdatedUnixMilliseconds:
        (map['global_geosite_updated_unix_milliseconds'] as num?)?.toInt() ?? 0,
  );
}

List<GeoRulesUpdateResult> _geoRulesUpdateFromMap(Map<Object?, Object?> map) {
  return (map['results'] as List?)
          ?.whereType<Map<Object?, Object?>>()
          .map(
            (result) => GeoRulesUpdateResult(
              countryCode: result['country_code'] as String? ?? '',
              status: switch (result['status'] as String? ?? '') {
                'up_to_date' => GeoRulesUpdateStatus.upToDate,
                'failed' => GeoRulesUpdateStatus.failed,
                _ => GeoRulesUpdateStatus.updated,
              },
              reason: result['reason'] as String? ?? '',
              artifactKind: result['artifact_kind'] as String? ?? '',
              artifactScope: result['artifact_scope'] as String? ?? '',
            ),
          )
          .toList(growable: false) ??
      const <GeoRulesUpdateResult>[];
}

GeoRulesProgress geoRulesProgressFromMap(Map<Object?, Object?> map) {
  return GeoRulesProgress(
    currentFile: map['current_file'] as String? ?? '',
    completed: (map['completed'] as num?)?.toInt() ?? 0,
    total: (map['total'] as num?)?.toInt() ?? 0,
  );
}

Map<String, ProfileIdentityState> _identityStatesFromMap(
  Map<Object?, Object?> map,
) {
  final states = <String, ProfileIdentityState>{};
  for (final value in (map['identity_statuses'] as List?) ?? const <Object>[]) {
    if (value is! Map) continue;
    final id = value['profile_id'];
    final raw = value['state'];
    if (id is! String || raw is! String) continue;
    states[id] = ProfileIdentityState.values.firstWhere(
      (state) => state.name == raw,
      orElse: () => ProfileIdentityState.invalid,
    );
  }
  return Map<String, ProfileIdentityState>.unmodifiable(states);
}

Map<String, ProfileIdentityStatus> _identityStatusesFromMap(
  Map<Object?, Object?> map,
) {
  final statuses = <String, ProfileIdentityStatus>{};
  for (final value in (map['identity_statuses'] as List?) ?? const <Object>[]) {
    if (value is! Map) continue;
    final id = value['profile_id'];
    final rawState = value['state'];
    if (id is! String || rawState is! String) continue;
    final state = ProfileIdentityState.values.firstWhere(
      (item) => item.name == rawState,
      orElse: () => ProfileIdentityState.invalid,
    );
    final rawLicense = value['license_state'];
    final licenseState = LicenseState.values.firstWhere(
      (item) => item.name == rawLicense,
      orElse: () => LicenseState.unknown,
    );
    statuses[id] = ProfileIdentityStatus(
      state: state,
      licenseState: licenseState,
      accountType: value['account_type'] as String? ?? '',
      cleanupPending: value['cleanup_pending'] as bool? ?? false,
      provider: IdentityProvider.values.firstWhere(
        (item) => item.name == value['provider'],
        orElse: () => IdentityProvider.consumer,
      ),
      organization: value['organization'] as String? ?? '',
      assignedIpv4: value['assigned_ipv4'] as String? ?? '',
      assignedIpv6: value['assigned_ipv6'] as String? ?? '',
      registeredEndpointIpv4:
          value['registered_endpoint_ipv4'] as String? ?? '',
      registeredEndpointIpv6:
          value['registered_endpoint_ipv6'] as String? ?? '',
    );
  }
  return Map<String, ProfileIdentityStatus>.unmodifiable(statuses);
}
