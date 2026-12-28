part of 'group_routing.dart';

enum TargetType { exact, suffix, cidr, keyword }

enum DnsAnswer { real, fake }

enum FilterType {
  lite,
  full,
  private,
  special,
  domain,
  address;

  bool get general => this == lite || this == full;
  bool get addressOnly => this == special || this == address;
  String? get url => switch (this) {
    lite || full =>
      'https://testingcf.jsdelivr.net/gh/DustinWin/ruleset_geodata@mihomo-ruleset/fakeip-filter${this == lite ? '-lite' : ''}.mrs',
    private || special =>
      'https://testingcf.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/${this == private ? 'geosite' : 'geoip'}/private.mrs',
    _ => null,
  };
}

@immutable
class GroupTarget {
  const GroupTarget({
    required this.id,
    required this.group,
    required this.kind,
    required this.value,
    this.enabled = true,
    this.noResolve = false,
  });
  final String id, group, value;
  final TargetType kind;
  final bool enabled, noResolve;
  factory GroupTarget.fromMap(Map<Object?, Object?> data) => GroupTarget(
    id: data['id'] as String,
    group: data['group'] as String,
    kind: TargetType.values.byName(data['kind'] as String),
    value: data['value'] as String,
    enabled: data['enabled'] as bool,
    noResolve: data['no_resolve'] == true,
  );
  GroupTarget updated({String? group, bool? enabled}) => GroupTarget(
    id: id,
    group: group ?? this.group,
    kind: kind,
    value: value,
    enabled: enabled ?? this.enabled,
    noResolve: noResolve,
  );
  Map<String, Object?> toMap() => {
    'id': id,
    'group': group,
    'kind': kind.name,
    'value': value,
    'enabled': enabled,
    if (noResolve) 'no_resolve': true,
  };
}

@immutable
class DnsException {
  const DnsException(this.kind, this.value, this.answer);
  final TargetType kind;
  final String value;
  final DnsAnswer answer;
  factory DnsException.fromMap(Map<Object?, Object?> data) => DnsException(
    TargetType.values.byName(data['kind'] as String),
    data['value'] as String,
    DnsAnswer.values.byName(data['answer'] as String),
  );
  Map<String, Object?> toMap() => {
    'kind': kind.name,
    'value': value,
    'answer': answer.name,
  };
}

@immutable
class CompatibilityList {
  const CompatibilityList({
    required this.id,
    required this.kind,
    required this.name,
    this.source,
    this.enabled = true,
  });
  final String id, name;
  final FilterType kind;
  final RuleSource? source;
  final bool enabled;
  bool get pending => source == null;
  bool get online => kind.url != null || source?.kind == GroupSourceKind.https;
  factory CompatibilityList.fromMap(Map<Object?, Object?> value) =>
      CompatibilityList(
        id: value['id'] as String,
        kind: FilterType.values.byName(value['kind'] as String),
        name: value['name'] as String,
        enabled: value['enabled'] as bool,
        source: value['source'] is Map
            ? RuleSource.fromMap(value['source'] as Map)
            : null,
      );
  Map<String, Object?> toMap() => {
    'id': id,
    'kind': kind.name,
    'name': name,
    'enabled': enabled,
    if (source != null) 'source': source!.toMap(),
  };
  CompatibilityList updated({RuleSource? source, bool? enabled}) =>
      CompatibilityList(
        id: id,
        kind: kind,
        name: name,
        source: source ?? this.source,
        enabled: enabled ?? this.enabled,
      );
}

@immutable
class RoutingLink {
  const RoutingLink({
    required this.id,
    required this.name,
    required this.members,
  });
  final String id, name;
  final List<String> members;
  factory RoutingLink.fromMap(Map<Object?, Object?> data) => RoutingLink(
    id: data['id'] as String,
    name: data['name'] as String,
    members: List.unmodifiable((data['members'] as List).cast<String>()),
  );
  Map<String, Object?> toMap() => {'id': id, 'name': name, 'members': members};
  RoutingLink without(String member) => RoutingLink(
    id: id,
    name: name,
    members: List.unmodifiable(members.where((m) => m != member)),
  );
}

@immutable
class RoutingOptions {
  const RoutingOptions({
    this.targets = const [],
    this.filters = const [],
    this.dnsRules = const [],
    this.serviceDns = const {},
    this.policies = const [],
    this.bundles = const [],
    this.pausedGroups = const [],
    this.pausedUpdates = const [],
    this.blockQuic = const [],
    this.pinned = const [],
  });
  final List<GroupTarget> targets;
  final List<CompatibilityList> filters;
  final List<DnsException> dnsRules;
  final Map<String, DnsAnswer> serviceDns;
  final List<RoutingLink> policies, bundles;
  final List<String> pausedGroups, pausedUpdates, blockQuic, pinned;

  factory RoutingOptions.fromMap(Map<Object?, Object?> value) {
    if (value['version'] != 2) {
      throw const FormatException('Unknown group policy version');
    }
    List<String> ids(String key) =>
        List.unmodifiable((value[key] as List? ?? const []).cast<String>());
    List<T> rows<T>(String key, T Function(Map<Object?, Object?>) decode) =>
        List.unmodifiable(
          (value[key] as List? ?? const []).cast<Map<Object?, Object?>>().map(
            decode,
          ),
        );
    return RoutingOptions(
      targets: rows('targets', GroupTarget.fromMap),
      filters: rows('filters', CompatibilityList.fromMap),
      dnsRules: rows('dns_rules', DnsException.fromMap),
      serviceDns: Map.unmodifiable({
        for (final e in (value['service_dns'] as Map? ?? const {}).entries)
          e.key as String: DnsAnswer.values.byName(e.value as String),
      }),
      policies: rows('policies', RoutingLink.fromMap),
      bundles: rows('bundles', RoutingLink.fromMap),
      pausedGroups: ids('paused_groups'),
      pausedUpdates: ids('paused_updates'),
      blockQuic: ids('block_quic'),
      pinned: ids('pinned'),
    );
  }

  RoutingOptions copyWith({
    List<GroupTarget>? targets,
    List<CompatibilityList>? filters,
    List<DnsException>? dnsRules,
    Map<String, DnsAnswer>? serviceDns,
    List<RoutingLink>? policies,
    List<RoutingLink>? bundles,
    List<String>? pausedGroups,
    List<String>? pausedUpdates,
    List<String>? blockQuic,
    List<String>? pinned,
  }) => RoutingOptions(
    targets: List.unmodifiable(targets ?? this.targets),
    filters: List.unmodifiable(filters ?? this.filters),
    dnsRules: List.unmodifiable(dnsRules ?? this.dnsRules),
    serviceDns: Map.unmodifiable(serviceDns ?? this.serviceDns),
    policies: List.unmodifiable(policies ?? this.policies),
    bundles: List.unmodifiable(bundles ?? this.bundles),
    pausedGroups: List.unmodifiable(pausedGroups ?? this.pausedGroups),
    pausedUpdates: List.unmodifiable(pausedUpdates ?? this.pausedUpdates),
    blockQuic: List.unmodifiable(blockQuic ?? this.blockQuic),
    pinned: List.unmodifiable(pinned ?? this.pinned),
  );

  Map<String, Object?> toMap() => {
    'version': 2,
    if (targets.isNotEmpty) 'targets': [for (final t in targets) t.toMap()],
    if (filters.isNotEmpty) 'filters': [for (final f in filters) f.toMap()],
    if (dnsRules.isNotEmpty) 'dns_rules': [for (final d in dnsRules) d.toMap()],
    if (serviceDns.isNotEmpty)
      'service_dns': {
        for (final key in serviceDns.keys.toList()..sort())
          key: serviceDns[key]!.name,
      },
    if (policies.isNotEmpty) 'policies': [for (final p in policies) p.toMap()],
    if (bundles.isNotEmpty) 'bundles': [for (final b in bundles) b.toMap()],
    if (pausedGroups.isNotEmpty) 'paused_groups': pausedGroups,
    if (pausedUpdates.isNotEmpty) 'paused_updates': pausedUpdates,
    if (blockQuic.isNotEmpty) 'block_quic': blockQuic,
    if (pinned.isNotEmpty) 'pinned': pinned,
  };

  RoutingLink? policy(String id) =>
      policies.where((p) => p.members.contains(id)).firstOrNull;
  RoutingLink? bundle(String id) =>
      bundles.where((p) => p.members.contains(id)).firstOrNull;

  RoutingOptions detach(String group) => copyWith(
    policies: [
      for (final p in policies)
        if (!p.members.contains(group))
          p
        else if (p.members.length > 1)
          p.without(group),
    ],
  );

  RoutingOptions preference(String binding, DnsAnswer? mode) => copyWith(
    serviceDns: {...serviceDns}
      ..removeWhere((k, _) => k == binding)
      ..addAll({binding: ?mode}),
  );

  RoutingOptions clean({
    required List<RoutingGroup> groups,
    required List<RuleBinding> domains,
    required List<RuleBinding> ips,
  }) {
    final ids = groups.map((g) => g.id).toSet();
    final kept = targets.where((t) => ids.contains(t.group)).toList();
    final domainIds = {
      ...domains.map((r) => r.id),
      for (final t in kept)
        if (t.kind != TargetType.cidr) t.id,
    };
    final remote = {
      for (final b in [...domains, ...ips])
        if (b.source.subscriptionId != null) b.id,
      for (final f in filters)
        if (f.online) f.id,
    };
    return copyWith(
      targets: kept,
      policies: [
        for (final p in policies)
          if (p.members.any(ids.contains))
            RoutingLink(
              id: p.id,
              name: p.name,
              members: List.unmodifiable(p.members.where(ids.contains)),
            ),
      ],
      bundles: [
        for (final b in bundles)
          if (b.members.every(remote.contains)) b,
      ],
      pausedGroups: pausedGroups.where(ids.contains).toList(),
      pinned: pinned.where(ids.contains).toList(),
      blockQuic: blockQuic.where(ids.contains).toList(),
      pausedUpdates: pausedUpdates.where(remote.contains).toList(),
      serviceDns: {
        for (final e in serviceDns.entries)
          if (domainIds.contains(e.key)) e.key: e.value,
      },
    );
  }
}
