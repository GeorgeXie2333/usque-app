import 'package:flutter/foundation.dart';

import 'app_models.dart';

enum NetworkSettingsApplyStatus {
  notRequired,
  applying,
  applied,
  deferred,
  failed,
  unknown;

  static NetworkSettingsApplyStatus parse(Object? value) => switch (value) {
    'not_required' => notRequired,
    'applying' => applying,
    'applied' => applied,
    'deferred' => deferred,
    'failed' => failed,
    _ => unknown,
  };
}

class NetworkSettingsState {
  const NetworkSettingsState({
    required this.sourceEpoch,
    required this.sequence,
    this.runtimeObserved = true,
    this.operationId,
    this.sessionId,
    this.storedProfile,
    this.sharedNetwork,
    this.appliedProfile,
    this.status = NetworkSettingsApplyStatus.unknown,
    this.deferredFields = const [],
    this.errorCode,
    this.persisted,
    this.persistedOperationIds = const [],
  });

  static const maxDeferredFields = 64;
  static const maxPersistedOperations = 64;

  factory NetworkSettingsState.fromMap(Map<Object?, Object?> map) {
    if (map['runtime_observed'] == false) {
      // An offline configuration read has no native owner or application receipt.
      // Keep its absent identity empty so it cannot certify an owner-bound lease.
      return NetworkSettingsState(
        sourceEpoch: '',
        sequence: 0,
        runtimeObserved: false,
        storedProfile: map['stored_profile'] is Map
            ? UsqueProfile.fromMap(
                Map<String, Object?>.from(map['stored_profile'] as Map),
              )
            : null,
        sharedNetwork: map['shared_network_profile'] is Map
            ? UsqueProfile.fromMap(
                Map<String, Object?>.from(map['shared_network_profile'] as Map),
              )
            : null,
      );
    }
    final epoch = map['source_epoch'];
    final sequence = map['sequence'];
    if (epoch is! String || epoch.isEmpty || sequence is! int || sequence < 0) {
      throw const FormatException('Invalid network settings state identity');
    }
    final operations = map['persisted_operation_ids'] ?? const <Object>[];
    if (operations is! List ||
        operations.length > maxPersistedOperations ||
        operations.any((id) => id is! String || id.isEmpty || id.length > 36)) {
      throw const FormatException('Invalid settings persistence receipts');
    }
    UsqueProfile? profile(String key) => map[key] is Map
        ? UsqueProfile.fromMap(Map<String, Object?>.from(map[key] as Map))
        : null;
    return NetworkSettingsState(
      sourceEpoch: epoch,
      sequence: sequence,
      operationId: map['operation_id'] as String?,
      sessionId: map['session_id'] as String?,
      storedProfile: profile('stored_profile'),
      sharedNetwork: profile('shared_network_profile'),
      appliedProfile: profile('applied_profile'),
      status: NetworkSettingsApplyStatus.parse(map['apply_status']),
      deferredFields:
          (map['deferred_fields'] as List?)?.cast<String>() ?? const [],
      errorCode: map['error_code'] as String?,
      persisted: map['persisted'] as bool?,
      persistedOperationIds: List<String>.unmodifiable(
        operations.cast<String>(),
      ),
    );
  }

  final String sourceEpoch;
  final int sequence;
  final bool runtimeObserved;
  final String? operationId;
  final String? sessionId;
  final UsqueProfile? storedProfile;
  final UsqueProfile? sharedNetwork;
  final UsqueProfile? appliedProfile;
  final NetworkSettingsApplyStatus status;
  final List<String> deferredFields;
  final String? errorCode;
  final bool? persisted;
  final List<String> persistedOperationIds;
}

/// Computes an edit mask only. Runtime policy belongs to Rust.
List<String> networkSettingsChangedFields(
  UsqueProfile before,
  UsqueProfile after,
) {
  final a = _fields(before);
  final b = _fields(after);
  return a.keys
      .where((key) {
        final left = a[key];
        final right = b[key];
        return left is List && right is List
            ? !listEquals(left, right)
            : left != right;
      })
      .toList(growable: false);
}

Map<String, Object?> _fields(UsqueProfile p) => {
  'frontends.tunnel': p.frontends.tunnel,
  'frontends.socks5': p.frontends.socks5,
  'frontends.http': p.frontends.http,
  'transport': p.transport,
  'data_plane': p.dataPlane,
  'vpn_gate': p.vpnGate,
  'chain_exit': p.chainExit,
  'exit_region': p.exitRegion,
  'congestion_control': p.congestionControl,
  'private_network': p.privateNetwork,
  'mesh_inbound': p.meshInbound,
  'masque_connections': p.masqueConnections,
  'tls_fingerprint': p.tlsFingerprint,
  'endpoint.selection': p.endpointSelection,
  'endpoint.preset_region': p.endpointPresetRegion,
  'endpoint.subscription_id': p.endpointSubscriptionId,
  'endpoint.ipv4': p.endpointIpv4,
  'endpoint.ipv6': p.endpointIpv6,
  'endpoint.port': p.endpointPort,
  'endpoint.sni': p.sni,
  'ip_policy': p.ipPolicy,
  'mtu': p.mtu,
  'dns_mode': p.dnsMode,
  'dns_servers': [p.dnsIpv4, p.dnsIpv6],
  'allow_lan': p.allowLan,
  'disable_quic': p.disableQuic,
  'split_exclusions': p.bypassCidrs,
  'kill_switch': p.killSwitch,
  'auto_connect': p.autoConnect,
  'geo_direct_countries': p.geoDirectCountries,
  'bypass_domains': p.bypassDomains,
  'routing': p.routing,
  'group_routing': p.groupRouting,
  'direct_dns': p.directDns,
  'warp_dns': p.warpDns,
  'warp_ipv4_only': p.warpIpv4Only,
  'proxy.socks5_listeners': p.proxy.socksListeners,
  'proxy.http_listeners': p.proxy.httpListeners,
  'proxy.system_proxy': p.proxy.systemProxy,
  'proxy.dns_mode': p.proxy.dnsMode,
  'proxy.dns_servers': [p.proxy.dnsIpv4, p.proxy.dnsIpv6],
};
