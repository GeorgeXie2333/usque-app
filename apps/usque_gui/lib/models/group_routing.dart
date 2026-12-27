import 'dart:convert';

import 'package:flutter/foundation.dart';

import '../core/operation_uuid.dart';
import 'chain_exit_models.dart';
import 'vpngate_models.dart';

enum GroupExitKind { home, country, chain, gate, direct, reject }

enum GroupSourceKind { builtin, local, https }

@immutable
class GroupExit {
  const GroupExit.home() : this._(GroupExitKind.home);
  const GroupExit.country(String code)
    : this._(GroupExitKind.country, country: code);
  const GroupExit.chain(ChainExitSettings selection)
    : this._(GroupExitKind.chain, chain: selection);
  const GroupExit.gate(VpnGateSettings selection)
    : this._(GroupExitKind.gate, gate: selection);
  const GroupExit.direct() : this._(GroupExitKind.direct);
  const GroupExit.reject() : this._(GroupExitKind.reject);
  const GroupExit._(this.kind, {this.country, this.chain, this.gate});

  final GroupExitKind kind;
  final String? country;
  final ChainExitSettings? chain;
  final VpnGateSettings? gate;
  bool get hasPath => country != null || chain != null || gate != null;

  factory GroupExit.fromMap(Map<Object?, Object?> value) =>
      switch (GroupExitKind.values.byName(value['kind'] as String)) {
        GroupExitKind.home => const GroupExit.home(),
        GroupExitKind.country => GroupExit.country(value['country'] as String),
        GroupExitKind.chain => GroupExit.chain(
          ChainExitSettings.fromMap(value['chain'] as Map),
        ),
        GroupExitKind.gate => GroupExit.gate(
          VpnGateSettings.fromMap(value['gate'] as Map),
        ),
        GroupExitKind.direct => const GroupExit.direct(),
        GroupExitKind.reject => const GroupExit.reject(),
      };

  Map<String, Object?> toMap() => {
    'kind': kind.name,
    if (country != null) 'country': country,
    if (chain != null) 'chain': chain!.toMap(),
    if (gate != null) 'gate': gate!.toMap(),
  };

  @override
  bool operator ==(Object other) =>
      other is GroupExit &&
      other.kind == kind &&
      other.country == country &&
      other.chain == chain &&
      other.gate == gate;
  @override
  int get hashCode => Object.hash(kind, country, chain, gate);
}

@immutable
class RoutingGroup {
  const RoutingGroup({
    required this.id,
    required this.name,
    required this.primary,
    this.enabled = true,
    this.requireUdp = false,
    this.backups = const [],
  });
  final String id, name;
  final bool enabled, requireUdp;
  final GroupExit primary;
  final List<GroupExit> backups;

  factory RoutingGroup.fromMap(Map<Object?, Object?> value) => RoutingGroup(
    id: value['id'] as String,
    name: value['name'] as String,
    enabled: value['enabled'] as bool,
    requireUdp: value['require_udp'] == true,
    primary: GroupExit.fromMap(value['primary'] as Map),
    backups: List.unmodifiable(
      (value['backups'] as List? ?? const []).cast<Map<Object?, Object?>>().map(
        GroupExit.fromMap,
      ),
    ),
  );

  RoutingGroup updated({
    String? name,
    GroupExit? primary,
    List<GroupExit>? backups,
    bool? enabled,
    bool? requireUdp,
  }) {
    final exit = primary ?? this.primary;
    // Country constraints never carry over as inferred proxy constraints.
    final candidates = exit.hasPath
        ? (backups ?? this.backups).where(
            (item) =>
                item != exit && (exit.country == null || item.country == null),
          )
        : const <GroupExit>[];
    return RoutingGroup(
      id: id,
      name: name ?? this.name,
      enabled: enabled ?? this.enabled,
      primary: exit,
      backups: List.unmodifiable(candidates),
      requireUdp: exit.hasPath && (requireUdp ?? this.requireUdp),
    );
  }

  Map<String, Object?> toMap() => {
    'id': id,
    'name': name,
    'enabled': enabled,
    'primary': primary.toMap(),
    'require_udp': requireUdp,
    'backups': [for (final item in backups) item.toMap()],
  };
}

@immutable
class RuleSource {
  const RuleSource.builtin(String name)
    : this._(GroupSourceKind.builtin, service: name);
  const RuleSource._(
    this.kind, {
    this.service,
    this.digest,
    this.subscriptionId,
    this.geoip,
    this.previous,
    this.skipped,
  });

  final GroupSourceKind kind;
  final String? service, digest, subscriptionId, previous, skipped, geoip;

  factory RuleSource.fromMap(Map<Object?, Object?> value) => RuleSource._(
    GroupSourceKind.values.byName(value['kind'] as String),
    service: value['service'] as String?,
    digest: value['digest'] as String?,
    subscriptionId: value['subscription_id'] as String?,
    geoip: value['geoip'] as String?,
    previous: value['previous'] as String?,
    skipped: value['skipped'] as String?,
  );

  Map<String, Object?> toMap() => {
    'kind': kind.name,
    if (service != null) 'service': service,
    if (digest != null) 'digest': digest,
    if (subscriptionId != null) 'subscription_id': subscriptionId,
    if (geoip != null) 'geoip': geoip,
    if (previous != null) 'previous': previous,
    if (skipped != null) 'skipped': skipped,
  };
}

@immutable
class RuleBinding {
  const RuleBinding({
    required this.id,
    required this.group,
    required this.source,
    required this.name,
    this.enabled = true,
  });
  final String id, group, name;
  final RuleSource source;
  final bool enabled;
  factory RuleBinding.fromMap(Map<Object?, Object?> value) => RuleBinding(
    id: value['id'] as String,
    name: value['name'] as String,
    group: value['group'] as String,
    enabled: value['enabled'] as bool,
    source: RuleSource.fromMap(value['source'] as Map),
  );

  RuleBinding updated({
    String? name,
    String? group,
    RuleSource? source,
    bool? enabled,
  }) => RuleBinding(
    id: id,
    name: name ?? this.name,
    group: group ?? this.group,
    source: source ?? this.source,
    enabled: enabled ?? this.enabled,
  );
  Map<String, Object?> toMap() => {
    'id': id,
    'name': name,
    'group': group,
    'enabled': enabled,
    'source': source.toMap(),
  };
}

@immutable
class GroupRoutingPlan {
  const GroupRoutingPlan({
    this.enabled = false,
    this.preconnect = false,
    this.revision = 0,
    this.realIp = false,
    this.blockUnidentified = false,
    this.realIpDomains = const [],
    this.groups = const [],
    this.domains = const [],
    this.ips = const [],
  });
  final bool enabled, preconnect, realIp, blockUnidentified;
  final int revision;
  final List<String> realIpDomains;
  final List<RoutingGroup> groups;
  final List<RuleBinding> domains, ips;

  factory GroupRoutingPlan.fromMap(Map<Object?, Object?> value) {
    if (!const [null, 'real', 'selective'].contains(value['dns'])) {
      throw const FormatException('Unknown group DNS mode');
    }
    return GroupRoutingPlan(
      enabled: value['enabled'] as bool,
      preconnect: value['preconnect'] == true,
      revision: value['revision'] as int? ?? 0,
      realIp: value['dns'] == 'real',
      blockUnidentified: value['block_unidentified'] == true,
      realIpDomains: List<String>.unmodifiable(
        (value['real_ip_domains'] as List? ?? const []).cast<String>(),
      ),
      groups: List.unmodifiable(
        (value['groups'] as List).cast<Map<Object?, Object?>>().map(
          RoutingGroup.fromMap,
        ),
      ),
      domains: List.unmodifiable(
        (value['domains'] as List).cast<Map<Object?, Object?>>().map(
          RuleBinding.fromMap,
        ),
      ),
      ips: List.unmodifiable(
        (value['ips'] as List).cast<Map<Object?, Object?>>().map(
          RuleBinding.fromMap,
        ),
      ),
    );
  }

  GroupRoutingPlan copyWith({
    bool? enabled,
    bool? preconnect,
    bool? realIp,
    bool? blockUnidentified,
    List<String>? realIpDomains,
    List<RoutingGroup>? groups,
    List<RuleBinding>? domains,
    List<RuleBinding>? ips,
    int? revision,
  }) => GroupRoutingPlan(
    enabled: enabled ?? this.enabled,
    revision: revision ?? this.revision,
    preconnect: preconnect ?? this.preconnect,
    realIp: realIp ?? this.realIp,
    blockUnidentified: blockUnidentified ?? this.blockUnidentified,
    realIpDomains: List.unmodifiable(realIpDomains ?? this.realIpDomains),
    groups: List.unmodifiable(groups ?? this.groups),
    domains: List.unmodifiable(domains ?? this.domains),
    ips: List.unmodifiable(ips ?? this.ips),
  );

  RoutingGroup? group(String id) => groups.where((g) => g.id == id).firstOrNull;
  bool usesChain(String id) => groups.any(
    (group) =>
        group.primary.chain?.profileId == id ||
        group.backups.any((exit) => exit.chain?.profileId == id),
  );
  GroupRoutingPlan replace(RoutingGroup g) => copyWith(
    groups: [
      for (final entry in groups)
        if (entry.id == g.id) g else entry,
      if (group(g.id) == null) g,
    ],
  );

  GroupRoutingPlan removeGroup(String id) => copyWith(
    groups: groups.where((g) => g.id != id).toList(),
    domains: domains.where((b) => b.group != id).toList(),
    ips: ips.where((b) => b.group != id).toList(),
  );

  /// Only insert before a known broader category. Imported data is opaque.
  GroupRoutingPlan add(
    RuleSource source,
    String name,
    String group, {
    bool ip = false,
  }) {
    final binding = RuleBinding(
      id: newOperationUuid(),
      group: group,
      name: name,
      source: source,
    );
    final list = [...ip ? ips : domains];
    final before = source.service == 'line'
        ? list.indexWhere((r) => r.source.service == 'naver')
        : ip && source.geoip != null && source.geoip!.length > 2
        ? list.indexWhere((r) => r.source.geoip?.length == 2)
        : -1;
    list.insert(before < 0 ? list.length : before, binding);
    return ip ? copyWith(ips: list) : copyWith(domains: list);
  }

  Map<String, Object?> toMap() => {
    'revision': revision,
    'enabled': enabled,
    'preconnect': preconnect,
    'dns': realIp ? 'real' : 'selective',
    'block_unidentified': blockUnidentified,
    'real_ip_domains': realIpDomains,
    'groups': [for (final g in groups) g.toMap()],
    'domains': [for (final b in domains) b.toMap()],
    'ips': [for (final b in ips) b.toMap()],
  };

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is GroupRoutingPlan &&
          revision == other.revision &&
          jsonEncode(toMap()) == jsonEncode(other.toMap());
  @override
  int get hashCode => Object.hash(revision, jsonEncode(toMap()));
}
