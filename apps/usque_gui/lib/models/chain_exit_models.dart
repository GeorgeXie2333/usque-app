import 'package:flutter/foundation.dart';

enum ChainSource {
  openvpnCustom('openvpn_custom', 'OpenVPN'),
  wireguardCustom('wireguard_custom', 'WireGuard'),
  warpWireguard('warp_wireguard', 'WARP via WireGuard'),
  vpnGate('vpn_gate', 'VPN Gate'),
  httpProxy('http_proxy', 'HTTP'),
  socks5Proxy('socks5_proxy', 'SOCKS5'),
  protonVpn('proton_vpn', 'Proton VPN');

  const ChainSource(this.wire, this.label);
  final String wire;
  final String label;
  bool get isProxy => this == httpProxy || this == socks5Proxy;
  bool get isWireguard =>
      this == wireguardCustom || this == warpWireguard || this == protonVpn;
  static ChainSource parse(Object? value) => ChainSource.values.firstWhere(
    (source) => source.wire == value,
    orElse: () => throw const FormatException('Unknown chain source'),
  );
}

@immutable
class ChainExitSettings {
  const ChainExitSettings({
    this.enabled = false,
    this.source = ChainSource.openvpnCustom,
    this.profileId,
    this.revision,
    this.endpointOverride,
    this.protonServerId,
  });
  final bool enabled;
  final ChainSource source;
  final String? profileId;
  final String? revision;
  final ChainEndpoint? endpointOverride;

  /// Null inherits the account preference; empty explicitly selects Automatic.
  final String? protonServerId;
  factory ChainExitSettings.fromMap(Map<Object?, Object?> map) =>
      ChainExitSettings(
        enabled: map['enabled'] == true,
        source: ChainSource.parse(map['source'] ?? 'openvpn_custom'),
        profileId: _reference(map['profile_id']),
        revision: _reference(map['revision']),
        protonServerId: map['proton_server_id'] as String?,
        endpointOverride: map['endpoint_override'] is Map
            ? ChainEndpoint.fromMap(map['endpoint_override'] as Map)
            : map['endpoint_override_ip'] is String
            ? ChainEndpoint(
                map['endpoint_override_ip'] as String,
                map['endpoint_override_port'] as int,
              )
            : null,
      );
  static String? _reference(Object? value) =>
      value is String && value.isNotEmpty ? value : null;
  Map<String, Object?> toMap() => {
    'enabled': enabled,
    'source': source.wire,
    'profile_id': profileId,
    'revision': revision,
    if (protonServerId != null) 'proton_server_id': protonServerId,
    'endpoint_override': endpointOverride == null
        ? null
        : {'host': endpointOverride!.host, 'port': endpointOverride!.port},
  };
  ChainExitSettings copyWith({
    bool? enabled,
    String? profileId,
    String? revision,
    bool clearSelection = false,
    ChainEndpoint? endpointOverride,
    bool clearEndpoint = false,
    String? protonServerId,
    bool clearProtonServer = false,
  }) => ChainExitSettings(
    enabled: enabled ?? this.enabled,
    source: source,
    profileId: clearSelection ? null : profileId ?? this.profileId,
    revision: clearSelection ? null : revision ?? this.revision,
    protonServerId: clearSelection || clearProtonServer
        ? null
        : protonServerId ??
              (profileId != null && profileId != this.profileId
                  ? null
                  : this.protonServerId),
    endpointOverride: clearSelection || clearEndpoint
        ? null
        : endpointOverride ?? this.endpointOverride,
  );
  @override
  bool operator ==(Object other) =>
      other is ChainExitSettings &&
      enabled == other.enabled &&
      source == other.source &&
      profileId == other.profileId &&
      revision == other.revision &&
      protonServerId == other.protonServerId &&
      endpointOverride == other.endpointOverride;
  @override
  int get hashCode => Object.hash(
    enabled,
    source,
    profileId,
    revision,
    endpointOverride,
    protonServerId,
  );
}

@immutable
class ChainEndpoint {
  const ChainEndpoint(this.host, this.port, {this.ipv6});
  final String host;
  final int port;
  final bool? ipv6;
  String get label => '${host.contains(':') ? '[$host]' : host}:$port';
  factory ChainEndpoint.fromMap(Map<Object?, Object?> map) =>
      ChainEndpoint(map['host'] as String, map['port'] as int);
  @override
  bool operator ==(Object other) =>
      other is ChainEndpoint &&
      host == other.host &&
      port == other.port &&
      ipv6 == other.ipv6;
  @override
  int get hashCode => Object.hash(host, port, ipv6);
}

@immutable
class ChainProfileSummary {
  const ChainProfileSummary({
    required this.id,
    required this.revision,
    required this.editRevision,
    required this.name,
    required this.protocol,
    required this.host,
    required this.port,
    this.addresses = const [],
    this.dns = const [],
    this.dnsTransport = 'auto',
    this.allowedIps = const [],
    this.mtu,
    this.requiresAuth = false,
    this.requiresKeyPassword = false,
    this.addressFamily = 'IPv4/IPv6',
    this.candidates = const [],
    this.remoteRandom = false,
    ChainSource? source,
  }) : _source =
           source ??
           (protocol == 'wireguard'
               ? ChainSource.wireguardCustom
               : ChainSource.openvpnCustom);
  final String id, revision, editRevision, name, protocol, host;
  final String addressFamily;
  final String dnsTransport;
  final int port;
  final List<String> addresses, dns, allowedIps;
  final int? mtu;
  final bool requiresAuth, requiresKeyPassword;
  final List<ChainEndpoint> candidates;
  final bool remoteRandom;
  final ChainSource? _source;
  ChainSource get source =>
      _source ??
      (protocol == 'wireguard'
          ? ChainSource.wireguardCustom
          : ChainSource.openvpnCustom);
  bool get requiresUdp => protocol == 'openvpn_udp' || protocol == 'wireguard';
  String get transportLabel => protocol == 'socks5'
      ? 'TCP / UDP'
      : requiresUdp
      ? 'UDP'
      : 'TCP';
  factory ChainProfileSummary.fromMap(Map<Object?, Object?> map) {
    final endpoint = map['endpoint'] as Map? ?? const {};
    return ChainProfileSummary(
      id: map['id'] as String,
      revision: map['revision'] as String,
      editRevision:
          map['edit_revision'] as String? ?? map['revision'] as String,
      name: map['name'] as String,
      protocol: map['protocol'] as String,
      source: map['source'] == null ? null : ChainSource.parse(map['source']),
      host: endpoint['host'] as String,
      port: endpoint['port'] as int,
      addresses: (map['addresses'] as List? ?? const []).cast<String>(),
      dns: (map['dns_servers'] as List? ?? const []).cast<String>(),
      dnsTransport: map['dns_transport'] as String? ?? 'auto',
      allowedIps: (map['allowed_ips'] as List? ?? const []).cast<String>(),
      mtu: map['mtu'] as int?,
      candidates: (map['candidates'] as List? ?? const [])
          .whereType<Map<Object?, Object?>>()
          .map((candidate) {
            final endpoint = candidate['endpoint'] as Map;
            return ChainEndpoint(
              endpoint['host'] as String,
              endpoint['port'] as int,
              ipv6: candidate['ipv6'] as bool?,
            );
          })
          .toList(growable: false),
      remoteRandom: map['remote_random'] == true,
      requiresAuth: map['requires_auth'] == true,
      requiresKeyPassword: map['requires_key_password'] == true,
      addressFamily: map['address_family'] as String? ?? 'IPv4/IPv6',
    );
  }
  @override
  bool operator ==(Object other) =>
      other is ChainProfileSummary &&
      id == other.id &&
      revision == other.revision &&
      editRevision == other.editRevision &&
      name == other.name;
  @override
  int get hashCode => Object.hash(id, revision, editRevision, name);
}

class ChainProfileResult {
  const ChainProfileResult({
    this.profiles = const [],
    this.preview,
    this.error,
  });
  final List<ChainProfileSummary> profiles;
  final ChainProfileSummary? preview;
  final Map<String, Object?>? error;
  factory ChainProfileResult.fromMap(Map<Object?, Object?> map) =>
      ChainProfileResult(
        profiles: (map['profiles'] as List? ?? const [])
            .whereType<Map<Object?, Object?>>()
            .map(ChainProfileSummary.fromMap)
            .toList(),
        preview: map['preview'] is Map
            ? ChainProfileSummary.fromMap(map['preview'] as Map)
            : null,
        error: map['error'] is Map
            ? Map<String, Object?>.from(map['error'] as Map)
            : null,
      );
}

/// Where the node of a managed service is, by country code and city.
typedef ChainNodeLocation = ({String country, String city});

/// Null unless [value] names a country the way Usque does. Proton uses the
/// reserved code UK for the United Kingdom.
ChainNodeLocation? chainNodeLocation(Object? value) {
  if (value is! Map) return null;
  final code = value['country'], city = value['city'];
  if (code is! String || !RegExp(r'^[A-Za-z]{2}$').hasMatch(code)) return null;
  final country = code.toUpperCase();
  return (
    country: country == 'UK' ? 'GB' : country,
    city: city is String ? city.trim() : '',
  );
}

@immutable
class ChainExitStatus {
  const ChainExitStatus({
    this.tcpConnectVerified = false,
    this.proxyUdp,
    this.finalDnsTransport,
    this.warpStage,
    this.stage = 'disabled',
    this.generation = 0,
    this.currentProfile,
    this.currentNode,
    this.failure,
    this.failureSource,
    this.dnsUnavailable = false,
    this.attemptingEndpoint,
    this.activeEndpoint,
    this.attemptCount = 0,
    this.candidateCount = 0,
    this.attemptFailures = const [],
  });
  final bool tcpConnectVerified;
  final String? proxyUdp, finalDnsTransport, warpStage;
  final String stage;
  final int generation;
  final ChainProfileSummary? currentProfile;

  /// The Proton server in use, which Automatic only knows once it connects.
  final ChainNodeLocation? currentNode;
  final String? failure;

  /// The failed step of this attempt, independent of WARP's live state.
  final String? failureSource;
  final bool dnsUnavailable;
  final ChainEndpoint? attemptingEndpoint;
  final String? activeEndpoint;
  final int attemptCount, candidateCount;
  final List<String> attemptFailures;
  factory ChainExitStatus.fromMap(Map<Object?, Object?> map) => ChainExitStatus(
    tcpConnectVerified: map['tcp_connect_verified'] == true,
    proxyUdp: map['proxy_udp'] as String?,
    finalDnsTransport: map['final_dns_transport'] as String?,
    warpStage: map['warp_stage'] as String?,
    stage: map['stage'] as String? ?? 'disabled',
    generation: map['generation'] as int? ?? 0,
    currentProfile: map['current_profile'] is Map
        ? ChainProfileSummary.fromMap(map['current_profile'] as Map)
        : null,
    currentNode: chainNodeLocation(map['current_node']),
    failure: _gateFailure(map['failure']),
    failureSource: switch (map['failure_source']) {
      'warp' => 'warp',
      'proxy_node' => 'proxy_node',
      'local' => 'local',
      _ => null,
    },
    dnsUnavailable: map['dns_unavailable'] == true,
    attemptingEndpoint: map['attempting_endpoint'] is Map
        ? ChainEndpoint.fromMap(map['attempting_endpoint'] as Map)
        : null,
    activeEndpoint: map['active_endpoint'] as String?,
    attemptCount: map['attempt_count'] as int? ?? 0,
    candidateCount: map['candidate_count'] as int? ?? 0,
    attemptFailures: (map['attempt_failures'] as List? ?? const [])
        .map(_gateFailure)
        .whereType<String>()
        .toList(),
  );
  @override
  bool operator ==(Object other) =>
      other is ChainExitStatus &&
      tcpConnectVerified == other.tcpConnectVerified &&
      proxyUdp == other.proxyUdp &&
      finalDnsTransport == other.finalDnsTransport &&
      warpStage == other.warpStage &&
      stage == other.stage &&
      generation == other.generation &&
      currentProfile == other.currentProfile &&
      currentNode == other.currentNode &&
      failure == other.failure &&
      failureSource == other.failureSource &&
      dnsUnavailable == other.dnsUnavailable &&
      attemptingEndpoint == other.attemptingEndpoint &&
      activeEndpoint == other.activeEndpoint &&
      attemptCount == other.attemptCount &&
      candidateCount == other.candidateCount &&
      listEquals(attemptFailures, other.attemptFailures);
  @override
  int get hashCode => Object.hash(
    tcpConnectVerified,
    proxyUdp,
    finalDnsTransport,
    warpStage,
    stage,
    generation,
    currentProfile,
    currentNode,
    failure,
    failureSource,
    dnsUnavailable,
    attemptingEndpoint,
    activeEndpoint,
    attemptCount,
    candidateCount,
    Object.hashAll(attemptFailures),
  );
}

String? _gateFailure(Object? value) {
  if (value is String) return value;
  if (value is Map && value['proton'] is Map) {
    final kind = (value['proton'] as Map)['kind'];
    if (kind is String &&
        const {
          'authentication',
          'certificate',
          'restricted',
          'max_sessions',
          'key_reused',
          'policy',
          'server',
          'rate_limited',
          'api',
          'protocol',
          'transport',
          'reconnect',
        }.contains(kind)) {
      return 'proton_$kind';
    }
  }
  return null;
}
