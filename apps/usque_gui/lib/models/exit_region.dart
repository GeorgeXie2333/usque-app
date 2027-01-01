import 'package:flutter/foundation.dart';

import 'chain_exit_models.dart';
import 'vpngate_models.dart';

/// Carrier path for an admitted WARP exit-region session.
enum RegionCarrierMode {
  directUdp('direct_udp', 1),
  autoH2Fallback('auto_h2_fallback', 2),
  h2Relay('h2_relay', 3);

  const RegionCarrierMode(this.wireValue, this.protoValue);

  final String wireValue;
  final int protoValue;

  static RegionCarrierMode fromWire(Object? raw) => switch (raw) {
    null || '' || 'direct_udp' => RegionCarrierMode.directUdp,
    'auto_h2_fallback' => RegionCarrierMode.autoH2Fallback,
    'h2_relay' => RegionCarrierMode.h2Relay,
    _ => throw const FormatException('Invalid region carrier mode'),
  };

  static RegionCarrierMode fromProto(int value) => switch (value) {
    0 || 1 => RegionCarrierMode.directUdp,
    2 => RegionCarrierMode.autoH2Fallback,
    3 => RegionCarrierMode.h2Relay,
    _ => throw const FormatException('Invalid region carrier mode'),
  };
}

/// Non-sensitive metadata for an app-scoped cover packet sequence.
@immutable
class RegionCoverMetadata {
  const RegionCoverMetadata({
    required this.id,
    required this.displayName,
    required this.packetCount,
    required this.totalBytes,
    required this.durationMs,
    this.repeat = 1,
    this.quicProbes = 0,
  });

  final String id;
  final String displayName;
  final int packetCount;
  final int totalBytes;
  final int durationMs;
  final int repeat;
  final int quicProbes;

  factory RegionCoverMetadata.fromMap(Map<Object?, Object?> map) {
    final id = map['id'];
    final displayName = map['display_name'];
    final packetCount = map['packet_count'];
    final totalBytes = map['total_bytes'];
    final durationMs = map['duration_ms'];
    final repeat = map['repeat'] ?? 1;
    final quicProbes = map['quic_probes'] ?? 0;
    if (id is! String ||
        id.isEmpty ||
        displayName is! String ||
        packetCount is! int ||
        totalBytes is! int ||
        durationMs is! int ||
        repeat is! int ||
        quicProbes is! int) {
      throw const FormatException('Invalid region cover metadata');
    }
    return RegionCoverMetadata(
      id: id,
      displayName: displayName,
      packetCount: packetCount,
      totalBytes: totalBytes,
      durationMs: durationMs,
      repeat: repeat,
      quicProbes: quicProbes,
    );
  }

  @override
  bool operator ==(Object other) =>
      other is RegionCoverMetadata &&
      id == other.id &&
      displayName == other.displayName &&
      packetCount == other.packetCount &&
      totalBytes == other.totalBytes &&
      durationMs == other.durationMs &&
      repeat == other.repeat &&
      quicProbes == other.quicProbes;

  @override
  int get hashCode => Object.hash(
    id,
    displayName,
    packetCount,
    totalBytes,
    durationMs,
    repeat,
    quicProbes,
  );
}

/// Only settings and references travel over IPC. An automatic country choice
/// never captures a transient volunteer or copies its credentials.
@immutable
class ExitRegionSettings {
  const ExitRegionSettings({
    this.country = '',
    this.enabled = true,
    this.node,
    this.custom,
    this.direct = false,
    this.strict = false,
    this.carrier = RegionCarrierMode.directUdp,
    this.nearEdgePin = true,
    this.greaseProbes = 0,
    this.coverId,
  });

  static const int maxGreaseProbes = 16;

  final bool enabled;

  /// Smart's target. Manual profiles have no stored or inferred country.
  final String country;
  final VpnGateSettings? node;
  final ChainExitSettings? custom;
  final bool direct;
  final bool strict;
  final RegionCarrierMode carrier;
  final bool nearEdgePin;
  final int greaseProbes;
  final String? coverId;

  bool get automatic => node == null && custom == null;

  bool get hasRestrictedNetworkCustomizations =>
      carrier != RegionCarrierMode.directUdp ||
      !nearEdgePin ||
      greaseProbes > 0 ||
      coverId != null;

  ExitRegionSettings withEnabled(bool enabled) => copyWith(enabled: enabled);

  ExitRegionSettings copyWith({
    bool? enabled,
    String? country,
    VpnGateSettings? node,
    bool clearNode = false,
    ChainExitSettings? custom,
    bool clearCustom = false,
    bool? direct,
    bool? strict,
    RegionCarrierMode? carrier,
    bool? nearEdgePin,
    int? greaseProbes,
    String? coverId,
    bool clearCoverId = false,
  }) => ExitRegionSettings(
    enabled: enabled ?? this.enabled,
    country: country ?? this.country,
    node: clearNode ? null : (node ?? this.node),
    custom: clearCustom ? null : (custom ?? this.custom),
    direct: direct ?? this.direct,
    strict: strict ?? this.strict,
    carrier: carrier ?? this.carrier,
    nearEdgePin: nearEdgePin ?? this.nearEdgePin,
    greaseProbes: greaseProbes ?? this.greaseProbes,
    coverId: clearCoverId ? null : (coverId ?? this.coverId),
  );

  static final _uuidPattern = RegExp(
    r'^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$',
  );

  factory ExitRegionSettings.fromMap(Map<Object?, Object?> map) {
    final country = map.containsKey('country') ? map['country'] : '';
    final node = map['node'];
    final custom = map['custom'];
    final nearEdgePin = map.containsKey('near_edge_pin')
        ? map['near_edge_pin']
        : true;
    final greaseProbes = map.containsKey('grease_probes')
        ? map['grease_probes']
        : 0;
    final rawCoverId = map['cover_id'];
    if ((map.containsKey('strict') && map['strict'] is! bool) ||
        map['strict'] == true && (node != null || custom != null) ||
        (map.containsKey('enabled') && map['enabled'] is! bool) ||
        (map.containsKey('direct') && map['direct'] is! bool) ||
        nearEdgePin is! bool ||
        greaseProbes is! int ||
        greaseProbes < 0 ||
        greaseProbes > maxGreaseProbes ||
        (rawCoverId != null && rawCoverId is! String) ||
        country is! String ||
        (node == null && custom == null
            ? !RegExp(r'^[A-Z]{2}$').hasMatch(country)
            : country.isNotEmpty) ||
        (node != null && node is! Map) ||
        (custom != null && custom is! Map) ||
        node != null && custom != null ||
        map['direct'] == true && custom == null) {
      throw const FormatException('Invalid WARP exit region');
    }
    final carrier = RegionCarrierMode.fromWire(map['carrier']);
    final coverId = rawCoverId is String && rawCoverId.isNotEmpty
        ? rawCoverId
        : null;
    if (coverId != null &&
        (!_uuidPattern.hasMatch(coverId) ||
            coverId == '00000000-0000-0000-0000-000000000000')) {
      throw const FormatException('Invalid cover identifier');
    }
    final selection = node is Map
        ? VpnGateSettings.fromMap(node).copyWith(enabled: true)
        : null;
    final profile = custom is Map ? ChainExitSettings.fromMap(custom) : null;
    if (selection != null && !selection.hasSelection ||
        profile != null &&
            (!profile.enabled ||
                profile.profileId == null ||
                profile.revision == null ||
                profile.source == ChainSource.protonVpn &&
                    map['direct'] == true ||
                profile.source != ChainSource.protonVpn &&
                    profile.protonServerId != null ||
                !sources.contains(profile.source))) {
      throw const FormatException('Invalid region helper');
    }
    return ExitRegionSettings(
      country: country,
      enabled: map['enabled'] == true,
      node: selection,
      custom: profile,
      direct: map['direct'] == true,
      strict: map['strict'] == true,
      carrier: carrier,
      nearEdgePin: nearEdgePin,
      greaseProbes: greaseProbes,
      coverId: coverId,
    );
  }

  static const sources = {
    ChainSource.openvpnCustom,
    ChainSource.wireguardCustom,
    ChainSource.socks5Proxy,
    ChainSource.protonVpn,
  };

  Map<String, Object?> toMap() => {
    'enabled': enabled,
    if (country.isNotEmpty) 'country': country,
    if (node case final server?)
      'node': {
        'server_id': server.serverId,
        'config_sha256': server.configSha256,
      },
    if (custom != null) 'custom': custom!.toMap(),
    'direct': direct,
    if (strict) 'strict': true,
    if (carrier != RegionCarrierMode.directUdp) 'carrier': carrier.wireValue,
    if (!nearEdgePin) 'near_edge_pin': false,
    if (greaseProbes > 0) 'grease_probes': greaseProbes,
    if (coverId != null) 'cover_id': coverId,
  };

  @override
  bool operator ==(Object other) =>
      other is ExitRegionSettings &&
      enabled == other.enabled &&
      country == other.country &&
      node == other.node &&
      custom == other.custom &&
      direct == other.direct &&
      strict == other.strict &&
      carrier == other.carrier &&
      nearEdgePin == other.nearEdgePin &&
      greaseProbes == other.greaseProbes &&
      coverId == other.coverId;

  @override
  int get hashCode => Object.hash(
    enabled,
    country,
    node,
    custom,
    direct,
    strict,
    carrier,
    nearEdgePin,
    greaseProbes,
    coverId,
  );
}

/// WARP exit region progress reported by the engine for one connection.
///
/// Source kinds only: never a server address, name, identifier, credential
/// or account. A searching round has no verified country yet.
@immutable
class RegionStatus {
  const RegionStatus({
    this.searching = false,
    this.stage = '',
    this.dnsFailed = false,
    this.systemDns = '',
    this.round = 0,
    this.retryAt,
    this.refreshing = false,
    this.targetCountry = '',
    this.attempts = 0,
    this.maxAttempts = 0,
    this.deadline,
    this.sources = const <String>[],
    this.verifiedCountry = '',
    this.source = '',
    this.viaH2Relay = false,
  });

  /// A round is choosing and verifying a helper.
  final bool searching;
  final String stage;
  final bool dnsFailed;
  final String systemDns;
  final int round;
  final DateTime? retryAt;
  final bool refreshing;

  /// Smart target. Empty for a manual helper.
  final String targetCountry;
  final int attempts;
  final int maxAttempts;

  /// Wall-clock end of the current round.
  final DateTime? deadline;

  /// Kinds taking part in the round, from [kinds].
  final List<String> sources;

  /// The WARP exit country from the latest successful path check, if any.
  final String verifiedCountry;

  /// The kind of source whose helper was admitted.
  final String source;

  /// True when the admitted regional carrier runs over an owned HTTP/2 underlay.
  final bool viaH2Relay;

  /// Only an observation from the applied mode and target describes this exit.
  /// A manual helper never pins a country. A Smart request is not a result.
  String? countryFor(ExitRegionSettings? settings) {
    if (searching ||
        settings == null ||
        !settings.enabled ||
        !_country.hasMatch(verifiedCountry) ||
        verifiedCountry == 'XX') {
      return null;
    }
    if (!settings.automatic) {
      return targetCountry.isEmpty ? verifiedCountry : null;
    }
    return targetCountry == settings.country && verifiedCountry == targetCountry
        ? verifiedCountry
        : null;
  }

  static const kinds = {
    'ipv6',
    'proton',
    'vpngate',
    'openvpn',
    'wireguard',
    'socks5',
    'firefox',
  };
  static final _country = RegExp(r'^[A-Z]{2}$');

  /// Null for anything outside the contract rather than a partial status.
  static RegionStatus? fromMap(Object? value) {
    if (value is! Map) return null;
    bool code(Object? c) =>
        c == null || c == '' || c is String && _country.hasMatch(c);
    final searching = value['searching'];
    final round = value['round'] ?? 0;
    final retry = value['retry_at_unix_ms'] ?? 0;
    final refreshing = value['refreshing'] ?? false;
    final target = value['target_country'];
    final verified = value['verified_country'];
    final attempts = value['attempts'] ?? 0;
    final max = value['max_attempts'];
    final deadline = value['deadline_unix_ms'] ?? 0;
    final source = value['source'] ?? '';
    final sources = value['sources'] ?? const <Object?>[];
    final stage = value['stage'] ?? '';
    final dnsFailed = value['dns_failed'] ?? false;
    final systemDns = value['system_dns'] ?? '';
    final viaH2Relay = value['via_h2_relay'] ?? false;
    if (stage is! String ||
        !const {
          '',
          'bootstrap',
          'config',
          'helper',
          'quic',
          'migration',
          'verify',
          'unconfirmed',
          'verified',
        }.contains(stage) ||
        dnsFailed is! bool ||
        viaH2Relay is! bool ||
        systemDns is! String ||
        !const {'', 'ok', 'failed'}.contains(systemDns) ||
        searching is! bool ||
        round is! int ||
        round < 0 ||
        round > 4294967295 ||
        retry is! int ||
        retry < 0 ||
        retry > 253402300799999 ||
        refreshing is! bool ||
        !code(target) ||
        !code(verified) ||
        attempts is! int ||
        max is! int ||
        max < 1 ||
        max > 16 ||
        attempts < 0 ||
        attempts > max ||
        deadline is! int ||
        deadline < 0 ||
        deadline > 253402300799999 ||
        source is! String ||
        source.isNotEmpty && !kinds.contains(source) ||
        sources is! List ||
        sources.length > kinds.length ||
        sources.any((kind) => kind is! String || !kinds.contains(kind)) ||
        sources.toSet().length != sources.length) {
      return null;
    }
    if (source == 'firefox' || sources.contains('firefox')) {
      const smart = {'ipv6', 'proton', 'vpngate', 'firefox'};
      if (target == null ||
          target == '' ||
          !sources.contains('firefox') ||
          sources.any((kind) => !smart.contains(kind)) ||
          source.isNotEmpty && !sources.contains(source)) {
        return null;
      }
    }
    return RegionStatus(
      searching: searching,
      stage: stage,
      dnsFailed: dnsFailed,
      systemDns: systemDns,
      round: round,
      retryAt: retry == 0
          ? null
          : DateTime.fromMillisecondsSinceEpoch(retry, isUtc: true),
      refreshing: refreshing,
      targetCountry: target as String? ?? '',
      attempts: attempts,
      maxAttempts: max,
      deadline: deadline == 0
          ? null
          : DateTime.fromMillisecondsSinceEpoch(deadline, isUtc: true),
      sources: List.unmodifiable(sources.cast<String>()),
      verifiedCountry: verified as String? ?? '',
      source: source,
      viaH2Relay: viaH2Relay,
    );
  }

  Map<String, Object?> toMap() => {
    'searching': searching,
    if (stage.isNotEmpty) 'stage': stage,
    if (dnsFailed) 'dns_failed': true,
    if (systemDns.isNotEmpty) 'system_dns': systemDns,
    if (round > 0) 'round': round,
    if (retryAt != null) 'retry_at_unix_ms': retryAt!.millisecondsSinceEpoch,
    if (refreshing) 'refreshing': true,
    'target_country': targetCountry,
    'attempts': attempts,
    'max_attempts': maxAttempts,
    'deadline_unix_ms': deadline?.millisecondsSinceEpoch ?? 0,
    'sources': sources,
    'verified_country': verifiedCountry,
    'source': source,
    if (viaH2Relay) 'via_h2_relay': true,
  };

  @override
  bool operator ==(Object other) =>
      other is RegionStatus &&
      searching == other.searching &&
      stage == other.stage &&
      dnsFailed == other.dnsFailed &&
      systemDns == other.systemDns &&
      round == other.round &&
      retryAt == other.retryAt &&
      refreshing == other.refreshing &&
      targetCountry == other.targetCountry &&
      attempts == other.attempts &&
      maxAttempts == other.maxAttempts &&
      deadline == other.deadline &&
      listEquals(sources, other.sources) &&
      verifiedCountry == other.verifiedCountry &&
      source == other.source &&
      viaH2Relay == other.viaH2Relay;

  @override
  int get hashCode => Object.hash(
    searching,
    stage,
    dnsFailed,
    systemDns,
    round,
    retryAt,
    refreshing,
    targetCountry,
    attempts,
    maxAttempts,
    deadline,
    Object.hashAll(sources),
    verifiedCountry,
    source,
    viaH2Relay,
  );
}
