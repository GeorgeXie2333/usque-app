import 'package:flutter/foundation.dart';

import 'chain_exit_models.dart';
import 'vpngate_models.dart';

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
  });

  final bool enabled;

  /// Smart's target. Manual profiles have no stored or inferred country.
  final String country;
  final VpnGateSettings? node;
  final ChainExitSettings? custom;
  final bool direct;

  bool get automatic => node == null && custom == null;

  ExitRegionSettings withEnabled(bool enabled) => ExitRegionSettings(
    enabled: enabled,
    country: country,
    node: node,
    custom: custom,
    direct: direct,
  );

  factory ExitRegionSettings.fromMap(Map<Object?, Object?> map) {
    final country = map.containsKey('country') ? map['country'] : '';
    final node = map['node'];
    final custom = map['custom'];
    if ((map.containsKey('enabled') && map['enabled'] is! bool) ||
        (map.containsKey('direct') && map['direct'] is! bool) ||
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
  };

  @override
  bool operator ==(Object other) =>
      other is ExitRegionSettings &&
      enabled == other.enabled &&
      country == other.country &&
      node == other.node &&
      custom == other.custom &&
      direct == other.direct;

  @override
  int get hashCode => Object.hash(enabled, country, node, custom, direct);
}
