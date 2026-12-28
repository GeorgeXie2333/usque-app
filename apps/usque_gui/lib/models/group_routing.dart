import 'dart:convert';

import 'package:flutter/foundation.dart';

import '../core/operation_uuid.dart';
import 'chain_exit_models.dart';
import 'vpngate_models.dart';

part 'routing_options.dart';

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
    this.options,
  });
  final bool enabled, preconnect, realIp, blockUnidentified;
  final int revision;
  final List<String> realIpDomains;
  final List<RoutingGroup> groups;
  final List<RuleBinding> domains, ips;
  final RoutingOptions? options;
  RoutingOptions get extras => options ?? const RoutingOptions();
  Iterable<RuleBinding> get bindings => domains.followedBy(ips);

  factory GroupRoutingPlan.fromMap(Map<Object?, Object?> value) {
    if (!const [null, 'real', 'selective'].contains(value['dns'])) {
      throw const FormatException('Unknown group DNS mode');
    }
    return GroupRoutingPlan(
      options: value['options'] is Map
          ? RoutingOptions.fromMap(value['options'] as Map)
          : null,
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
    RoutingOptions? options,
  }) => GroupRoutingPlan(
    options: (options ?? this.options)?.clean(
      groups: groups ?? this.groups,
      domains: domains ?? this.domains,
      ips: ips ?? this.ips,
    ),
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
  GroupRoutingPlan replace(RoutingGroup g) {
    final old = group(g.id);
    final detach =
        old != null &&
        (old.primary != g.primary || !listEquals(old.backups, g.backups));
    return copyWith(
      options: detach ? options?.detach(g.id) : options,
      groups: [
        for (final entry in groups)
          if (entry.id == g.id) g else entry,
        if (group(g.id) == null) g,
      ],
    );
  }

  GroupRoutingPlan share(RoutingLink link, RoutingGroup source) {
    if (!source.primary.hasPath ||
        link.members.isEmpty ||
        link.members.any((id) => group(id) == null)) {
      throw ArgumentError('Invalid shared exit');
    }
    var settings = extras;
    for (final member in link.members) {
      settings = settings.detach(member);
    }
    return copyWith(
      groups: [
        for (final g in groups)
          if (link.members.contains(g.id))
            g.updated(primary: source.primary, backups: source.backups)
          else
            g,
      ],
      options: settings.copyWith(
        policies: [
          for (final p in settings.policies)
            if (p.id != link.id) p,
          link,
        ],
      ),
    );
  }

  GroupRoutingPlan moveGroup(String from, String to) {
    if (from == to || group(to) == null) {
      throw ArgumentError('Invalid replacement');
    }
    List<RuleBinding> move(List<RuleBinding> rows) => [
      for (final b in rows)
        if (b.group == from) b.updated(group: to) else b,
    ];
    return copyWith(
      groups: groups.where((g) => g.id != from).toList(),
      domains: move(domains),
      ips: move(ips),
      options: options?.copyWith(
        targets: [
          for (final t in extras.targets)
            if (t.group == from) t.updated(group: to) else t,
        ],
      ),
    );
  }

  GroupRoutingPlan applySources(Map<String, RuleSource> sources) {
    List<RuleBinding> update(List<RuleBinding> rows) => [
      for (final b in rows)
        if (sources[b.id] case final v?) b.updated(source: v) else b,
    ];
    final switching = extras.filters.any(
      (f) => f.kind.general && f.pending && sources.containsKey(f.id),
    );
    return copyWith(
      domains: update(domains),
      ips: update(ips),
      options: options?.copyWith(
        filters: [
          for (final f in extras.filters)
            if (sources[f.id] case final src?)
              f.updated(source: src)
            else if (!switching || !f.kind.general)
              f,
        ],
      ),
    );
  }

  /// Merge only verified source advances. A moved or renamed row keeps its
  /// draft position, but a rollback, replacement or policy edit needs review.
  GroupRoutingPlan? rebaseDownloads({
    required GroupRoutingPlan base,
    required GroupRoutingPlan latest,
  }) {
    if (revision != base.revision || latest.revision <= base.revision) {
      return null;
    }
    if (this == base) return latest;
    Map<String, RuleSource?> rows(GroupRoutingPlan value) => {
      for (final row in value.bindings) row.id: row.source,
      for (final row in value.extras.filters) row.id: row.source,
    };
    final old = rows(base);
    final draft = rows(this);
    final updates = <String, RuleSource>{};
    for (final entry in rows(latest).entries) {
      final id = entry.key;
      final next = entry.value;
      final prev = old[id];
      if (mapEquals(prev?.toMap(), next?.toMap())) continue;
      if (next == null ||
          next.kind != GroupSourceKind.https ||
          next.skipped != prev?.skipped ||
          !old.containsKey(id) ||
          !draft.containsKey(id) ||
          !mapEquals(prev?.toMap(), draft[id]?.toMap()) ||
          extras.pausedUpdates.contains(id) !=
              base.extras.pausedUpdates.contains(id)) {
        return null;
      }
      if (prev == null) {
        final filter = extras.filters.where((row) => row.id == id).firstOrNull;
        if (filter == null ||
            filter.kind.url == null ||
            filter.kind.general &&
                !listEquals(
                  extras.filters
                      .where((row) => row.kind.general)
                      .map((e) => e.id)
                      .toList(),
                  base.extras.filters
                      .where((row) => row.kind.general)
                      .map((e) => e.id)
                      .toList(),
                )) {
          return null;
        }
      } else if (prev.kind != next.kind ||
          prev.subscriptionId != next.subscriptionId ||
          prev.geoip != next.geoip) {
        return null;
      }
      updates[id] = next;
    }
    if (updates.isEmpty ||
        base.applySources(updates).copyWith(revision: latest.revision) !=
            latest) {
      return null;
    }
    return applySources(updates).copyWith(revision: latest.revision);
  }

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
    const parents = <String, Set<String>>{
      'line': {'naver'},
      'youtube': {'google'},
      'google-gemini': {'google'},
      'googlefcm': {'google'},
      'github-copilot': {'github', 'microsoft'},
      'github': {'microsoft'},
      'onedrive': {'microsoft'},
      'icloud': {'apple'},
      'apple-tvplus': {'apple'},
      'whatsapp': {'meta'},
      'instagram': {'meta'},
    };
    final before = ip && source.geoip != null && source.geoip!.length > 2
        ? list.indexWhere((r) => r.source.geoip?.length == 2)
        : list.indexWhere(
            (r) => parents[source.service]?.contains(r.source.service) == true,
          );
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
    if (options != null) 'options': options!.toMap(),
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
