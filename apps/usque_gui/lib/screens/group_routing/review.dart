part of '../group_routing_screen.dart';

String _digest(String? value) =>
    value == null ? '—' : value.substring(0, value.length.clamp(0, 12));

String _reference(GroupRoutingPlan plan, Object? id) =>
    plan.bindings.where((b) => b.id == id).firstOrNull?.name ??
    plan.extras.targets.where((t) => t.id == id).firstOrNull?.value ??
    plan.extras.filters.where((f) => f.id == id).firstOrNull?.name ??
    'IP';

/// Present native evidence, including uncertainty. Never infer an empty
/// overlap set when the comparison was interrupted or a source is missing.
Future<bool> _reviewPlan(
  BuildContext context,
  AppController app,
  GroupRoutingPlan saved,
  GroupRoutingPlan next,
  Map<String, String> profiles, {
  required bool save,
  List<RoutingRule> transfers = const [],
}) async {
  final s = app.strings;
  final account = app.activeProfileId;
  final data = next.enabled || !save
      ? await app.groupCommand({'op': 'review', 'plan': next.toMap()})
      : <String, Object?>{'revision': saved.revision};
  if (!context.mounted || account != app.activeProfileId) return false;
  if (data['stale'] == true || data['revision'] != saved.revision) {
    throw const EngineException('GROUP_ROUTING_CHANGED', 'Revision changed');
  }
  final report = data['conflicts'] as Map? ?? const {};
  final pools = report['pools'] as Map? ?? const {};
  final pairs = _records(report['overlaps']);
  final conflicts = pairs.where((row) => row['level'] != 'unknown').toList();
  final uncertain =
      (report['uncertain_pairs'] as int? ?? 0) +
      (pairs.length - conflicts.length);
  final manual = _records(data['legacy']);
  final blocked = data['blocked'] == true;
  final newLists = next.extras.filters
      .where(
        (f) =>
            f.kind.url != null &&
            !saved.extras.filters.any((b) => b.id == f.id && b.kind == f.kind),
      )
      .toList();
  final active = _observeSession(app.snapshot);
  final modeChanged = saved.enabled != next.enabled;
  final groups = next.groups.where((g) {
    final old = saved.group(g.id);
    return old == null ||
        old.name != g.name ||
        g.primary != old.primary ||
        old.enabled != g.enabled ||
        old.requireUdp != g.requireUdp ||
        !listEquals(old.backups, g.backups) ||
        next.extras.pinned.contains(g.id) !=
            saved.extras.pinned.contains(g.id) ||
        next.extras.pausedGroups.contains(g.id) !=
            saved.extras.pausedGroups.contains(g.id) ||
        next.extras.blockQuic.contains(g.id) !=
            saved.extras.blockQuic.contains(g.id);
  });
  final direct = next.groups.where(
    (g) =>
        g.enabled &&
        g.primary.kind == GroupExitKind.direct &&
        !next.extras.pausedGroups.contains(g.id),
  );
  String filters(GroupRoutingPlan plan, {required bool address}) => jsonEncode([
    for (final f in plan.extras.filters)
      if (f.kind.addressOnly == address) f.toMap(),
  ]);
  final specialChanged =
      filters(next, address: true) != filters(saved, address: true);
  final dnsChanged =
      next.realIp != saved.realIp ||
      !listEquals(saved.realIpDomains, next.realIpDomains) ||
      filters(next, address: false) != filters(saved, address: false) ||
      !mapEquals(next.extras.serviceDns, saved.extras.serviceDns) ||
      jsonEncode(next.extras.dnsRules.map((r) => r.toMap()).toList()) !=
          jsonEncode(saved.extras.dnsRules.map((r) => r.toMap()).toList());
  final compatibilityOnly =
      (dnsChanged || specialChanged) &&
      transfers.isEmpty &&
      next ==
          saved.copyWith(
            realIp: next.realIp,
            realIpDomains: next.realIpDomains,
            options: next.options == null && saved.options == null
                ? null
                : saved.extras.copyWith(
                    filters: next.extras.filters,
                    serviceDns: next.extras.serviceDns,
                    dnsRules: next.extras.dnsRules,
                  ),
          );
  String via(GroupRoutingPlan plan, RoutingGroup group) {
    if (!group.enabled) return s.get('off');
    if (plan.extras.pausedGroups.contains(group.id)) return s.get('gr_paused');
    return _exitName(s, group.primary, profiles);
  }

  Iterable<String> orderRows(
    String label,
    List<RuleBinding> before,
    List<RuleBinding> after,
  ) sync* {
    final positions = {for (final (i, b) in before.indexed) b.id: i};
    for (final (index, b) in after.indexed) {
      final from = positions[b.id];
      final old = from == null ? null : before[from];
      if (from == index &&
          old != null &&
          old.name == b.name &&
          old.group == b.group &&
          old.enabled == b.enabled &&
          old.source.digest == b.source.digest) {
        continue;
      }
      final group = next.group(b.group);
      final destination = !b.enabled
          ? s.get('off')
          : group == null
          ? s.get('gr_missing')
          : [
              if (group.name != b.name) group.name,
              via(next, group),
            ].join(' · ');
      final position = from == null || from == index
          ? '#${index + 1}'
          : '#${from + 1} → #${index + 1}';
      yield [
        '$label · $position · ${b.name} → $destination',
        if (b.source.digest != null) _digest(b.source.digest),
      ].join(' · ');
    }
    for (final b in before) {
      if (!after.any((n) => n.id == b.id)) {
        yield '${s.get('delete')} · $label · ${b.name}';
      }
    }
  }

  // Membership can change even if every exit and every rule digest stays
  // the same. Resolve removed members against the saved plan.
  Iterable<String> linkRows({required bool updates}) sync* {
    List<RoutingLink> links(GroupRoutingPlan p) =>
        updates ? p.extras.bundles : p.extras.policies;
    String members(GroupRoutingPlan p, RoutingLink link) => link.members
        .map(
          (id) => updates
              ? _reference(p, id)
              : p.group(id)?.name ?? s.get('gr_missing'),
        )
        .join(' + ');
    final before = {for (final link in links(saved)) link.id: link};
    final after = {for (final link in links(next)) link.id: link};
    final label = s.get(updates ? 'gr_pair' : 'gr_share');
    for (final id in {...before.keys, ...after.keys}) {
      final old = before[id];
      final now = after[id];
      if (old != null &&
          now != null &&
          old.name == now.name &&
          listEquals(old.members, now.members)) {
        continue;
      }
      final name = old != null && now != null && old.name != now.name
          ? '${old.name} → ${now.name}'
          : (now ?? old!).name;
      final previous = old == null ? s.get('off') : members(saved, old);
      final current = now == null ? s.get('off') : members(next, now);
      yield '$label · $name · $previous → $current';
    }
  }

  String toggle(String key, bool enabled) =>
      "${s.get(key)} · ${s.get(enabled ? 'on' : 'off')}";

  String describeChange(RoutingGroup group) {
    final old = saved.group(group.id);
    final nowVia = via(next, group);
    final previous = old == null ? null : via(saved, old);
    final backups = group.backups.map((b) => _exitName(s, b, profiles));
    final quic = next.extras.blockQuic.contains(group.id);
    final pinned = next.extras.pinned.contains(group.id);
    return [
      [
        if (old != null && old.name != group.name) old.name,
        group.name,
        if (previous != null && previous != nowVia) previous,
        nowVia,
      ].join(' → '),
      if (backups.isNotEmpty || old?.backups.isNotEmpty == true)
        "${s.get('gr_backups')} · ${backups.isEmpty ? s.get('off') : backups.join(' → ')}",
      if (group.requireUdp)
        s.get('gr_udp')
      else if (old?.requireUdp == true)
        "${s.get('gr_udp')} · ${s.get('off')}",
      if (quic)
        s.get('gr_quic')
      else if (saved.extras.blockQuic.contains(group.id))
        "${s.get('gr_quic')} · ${s.get('off')}",
      if (pinned != saved.extras.pinned.contains(group.id))
        toggle('gr_pinned', pinned),
    ].join(' · ');
  }

  final summary = [
    if (active && modeChanged)
      s.get('gr_reconnect')
    else if (active && next.enabled && compatibilityOnly) ...[
      if (dnsChanged) s.get('gr_dns_effect'),
      if (specialChanged && !newLists.any((f) => f.kind.addressOnly))
        s.get('gr_private_ip_hint'),
    ] else if (active && next.enabled) ...[
      s.get('gr_rule_effect'),
      '${s.get('gr_affected')} · ${data['affected'] ?? '—'}',
    ] else if (newLists.isEmpty)
      s.get('changes_apply_hint'),
    if (!next.enabled) s.get('off'),
    if (next.enabled &&
        next.preconnect &&
        (!saved.preconnect || !saved.enabled))
      s.get('gr_cost'),
  ];
  final rows = [
    if (modeChanged) toggle('gr_enabled', next.enabled),
    if (next.preconnect != saved.preconnect) toggle('gr_warm', next.preconnect),
    if (next.blockUnidentified != saved.blockUnidentified)
      toggle('gr_unknown', next.blockUnidentified),
    ...linkRows(updates: true),
    ...linkRows(updates: false),
    for (final r in transfers)
      '${s.get('gr_move')} · ${r.target} · ${s.get('routing_action_${r.action.name}')}',
    if (dnsChanged) 'DNS · ${_dnsSummary(next, s)}',
    if (specialChanged)
      [
        s.get('gr_special'),
        ...next.extras.filters
            .where((f) => f.kind.addressOnly)
            .map((f) => f.name),
        if (!next.extras.filters.any((f) => f.kind.addressOnly)) s.get('off'),
      ].join(' · '),
    for (final g in groups) describeChange(g),
    for (final g in saved.groups)
      if (next.group(g.id) == null) '${s.get('delete')} · ${g.name}',
    ...orderRows(s.get('gr_domains'), saved.domains, next.domains),
    ...orderRows('IP', saved.ips, next.ips),
    for (final entry in next.extras.targets)
      if (!saved.extras.targets.any(
        (t) => t.id == entry.id && mapEquals(t.toMap(), entry.toMap()),
      ))
        '${entry.value} → ${entry.enabled ? next.group(entry.group)?.name ?? s.get('gr_missing') : s.get('off')}',
    for (final entry in saved.extras.targets)
      if (!next.extras.targets.any((t) => t.id == entry.id))
        '${s.get('delete')} · ${entry.value}',
    if (!listEquals(next.extras.pausedUpdates, saved.extras.pausedUpdates))
      for (final id in {
        ...next.extras.pausedUpdates,
        ...saved.extras.pausedUpdates,
      })
        if (next.extras.pausedUpdates.contains(id) !=
            saved.extras.pausedUpdates.contains(id))
          '${_reference(next, id)} · ${next.extras.pausedUpdates.contains(id) ? s.get('gr_paused') : s.get('gr_auto')}',
  ];
  var limit = 10;
  final consent = await showDialog<bool>(
    context: context,
    builder: (ctx) => StatefulBuilder(
      builder: (ctx, change) => UsqueDialog(
        width: 680,
        scrollTitle: true,
        icon: LucideIcons.listChecks,
        title: s.get('gr_review'),
        content: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            if ((save || next != saved) && summary.isNotEmpty)
              Text(summary.join('\n')),
            if (transfers.isNotEmpty)
              WarningBanner(
                title: s.get('routing_rules'),
                message: s.get('gr_convert'),
              ),
            if (blocked) ...[
              _small,
              WarningBanner(title: 'Fake-IP', message: s.get('gr_pool')),
            ],
            if (direct.isNotEmpty && next.enabled) ...[
              _small,
              WarningBanner(
                title: direct.map((g) => g.name).join(' · '),
                message: s.get('gr_direct_warning'),
              ),
            ],
            if (newLists.isNotEmpty) ...[
              _gap,
              Text(
                s.get('gr_authorize'),
                style: Theme.of(ctx).textTheme.titleSmall,
              ),
              if (newLists.any((f) => !f.kind.addressOnly))
                Text(s.get('gr_no_direct')),
              if (newLists.any((f) => f.kind.addressOnly))
                Text(s.get('gr_private_ip_hint')),
              _small,
              for (final f in newLists) ...[
                Text(f.name),
                Text(
                  f.kind.url!,
                  style: Theme.of(ctx).textTheme.bodySmall,
                  textDirection: TextDirection.ltr,
                ),
                _small,
              ],
              HintText(s.get('gr_auto')),
            ],
            if (rows.isNotEmpty) ...[
              _gap,
              Text(
                s.get('gr_planned'),
                style: Theme.of(ctx).textTheme.titleSmall,
              ),
              for (final row in rows.take(limit))
                Padding(
                  padding: const EdgeInsets.only(top: 6),
                  child: Text(row),
                ),
            ],
            if (pools['contributors'] case final List<Object?> refs
                when refs.isNotEmpty) ...[
              _gap,
              Text(
                'Fake-IP · IPv4 ${pools['excluded_v4']}/${pools['capacity']} · IPv6 ${pools['excluded_v6']}/${pools['capacity']}',
              ),
              HintText(
                refs.take(8).map((id) => _reference(next, id)).join(' · '),
              ),
            ],
            if (!save ||
                conflicts.isNotEmpty ||
                uncertain > 0 ||
                manual.isNotEmpty ||
                report['truncated'] == true) ...[
              _gap,
              Text(
                s.get('gr_conflicts'),
                style: Theme.of(ctx).textTheme.titleSmall,
              ),
              if (uncertain > 0 || report['truncated'] == true)
                HintText(
                  [
                    s.get('gr_uncertain'),
                    if (uncertain > 0)
                      '$uncertain${report['truncated'] == true ? '+' : ''}',
                  ].join(' · '),
                ),
              if (conflicts.isEmpty &&
                  uncertain == 0 &&
                  manual.isEmpty &&
                  report['truncated'] != true)
                HintText(s.get('gr_clear')),
              for (final v in manual.take(limit))
                ListTile(
                  leading: const Icon(LucideIcons.triangleAlert),
                  title: Text(_reference(next, v['id'])),
                  subtitle: Text(s.get('gr_legacy')),
                ),
              for (final v in conflicts.take(limit))
                ListTile(
                  leading: Icon(
                    v['same_group'] == true
                        ? LucideIcons.copy
                        : LucideIcons.layers3,
                  ),
                  title: Text(
                    '${_reference(next, v['earlier'])} → ${_reference(next, v['later'])}',
                  ),
                  subtitle: Text(
                    [
                      s.get(switch (v['level']) {
                        'full' => 'gr_full_overlap',
                        'partial' => 'gr_partial',
                        _ => 'gr_uncertain',
                      }),
                      if (v['level'] != 'unknown')
                        "${v['covered']}/${v['total']}",
                      if (v['uncertain'] == true) s.get('gr_uncertain'),
                      if (v['same_group'] == true) s.get('gr_same_group'),
                      if (v['level'] == 'full' && v['same_group'] != true)
                        s.get('gr_move_up'),
                    ].join(' · '),
                  ),
                ),
            ],
            if ([
              rows.length,
              conflicts.length,
              manual.length,
            ].any((n) => n > limit))
              _more(
                s,
                [
                      rows.length,
                      conflicts.length,
                      manual.length,
                    ].reduce((a, b) => a > b ? a : b) -
                    limit,
                () => change(() => limit += 20),
              ),
          ],
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(ctx, false),
            child: Text(s.get(save ? 'cancel' : 'close')),
          ),
          if (save)
            FilledButton(
              key: const ValueKey('confirm-routing-plan'),
              onPressed: blocked ? null : () => Navigator.pop(ctx, true),
              child: Text(
                s.get(newLists.isNotEmpty ? 'gr_confirm' : 'save_changes'),
              ),
            ),
        ],
      ),
    ),
  );
  return consent == true && context.mounted && account == app.activeProfileId;
}

class _RouteTrace extends StatefulWidget {
  const _RouteTrace({required this.app});
  final AppController app;
  @override
  State<_RouteTrace> createState() => _RouteTraceState();
}

class _RouteTraceState extends State<_RouteTrace> {
  late final owner = widget.app;
  late final account = owner.activeProfileId;
  Map<String, Object?> data = const {};
  Timer? timer;
  bool busy = false;
  String? error;
  AppStrings get s => widget.app.strings;
  @override
  void initState() {
    super.initState();
    unawaited(_read());
  }

  Future<void> _read([bool? active]) async {
    timer?.cancel();
    if (busy || !mounted) return;
    if (widget.app.activeProfileId != account) {
      setState(() {
        data = const {};
        error = s.get('gr_outdated');
      });
      return;
    }
    if (active == null && !widget.app.routingStatusVisible) {
      timer = Timer(const Duration(seconds: 3), _read);
      return;
    }
    busy = true;
    try {
      final value = await widget.app.groupCommand({
        'op': 'diagnostics',
        'enabled': ?active,
      });
      if (!mounted || owner.activeProfileId != account) {
        if (active == true) unawaited(_stop());
        return;
      }
      setState(() {
        data = value;
        error = null;
      });
      if ((value['remaining'] as int? ?? 0) > 0) {
        timer = Timer(const Duration(seconds: 2), _read);
      }
    } on Object catch (e) {
      if (mounted) {
        setState(() {
          data = const {};
          error = _failure(s, e);
        });
      }
    } finally {
      busy = false;
    }
  }

  Future<void> _stop() async {
    try {
      if (owner.activeProfileId == account) {
        await owner.groupCommand({'op': 'diagnostics', 'enabled': false});
      }
    } on Object {
      /* The native timeout clears an unreachable session. */
    }
  }

  @override
  void dispose() {
    timer?.cancel();
    if ((data['remaining'] as int? ?? 0) > 0) unawaited(_stop());
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final remaining = data['remaining'] as int? ?? 0;
    final plan =
        widget.app.activeProfile.groupRouting ?? const GroupRoutingPlan();
    return SubPage(
      contentWidth: 720,
      title: s.get('gr_trace'),
      backLabel: s.get('back'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          SwitchListTile(
            title: Text(s.get('gr_trace')),
            subtitle: Text(s.get('gr_trace_hint')),
            value: remaining > 0,
            onChanged: _read,
          ),
          if (error != null) HintText(error!),
          Text(
            "${data['total'] ?? 0} · ${s.get('gr_block')} ${data['refused'] ?? 0} · ${remaining}s",
          ),
          _gap,
          for (final e in _records(data['events']).reversed)
            ListTile(
              leading: Icon(
                e['refused'] != null ? LucideIcons.ban : LucideIcons.route,
              ),
              title: Text(
                [
                  (e['protocol'] as String).toUpperCase(),
                  if (e['family'] != null) "IPv${e['family']}",
                  if (e['evidence'] == 'ip') 'IP' else s.get('gr_domain'),
                  // A refused lookup can still have a DNS preference. It did
                  // not deliver either kind of address to the application.
                  if (e['refused'] != null)
                    s.get('gr_block')
                  else if (e['preference'] != null)
                    s.get(
                      e['preference'] == 'fake'
                          ? 'gr_answer_fake'
                          : 'gr_answer_real',
                    ),
                ].join(' · '),
              ),
              subtitle: Text(_traceLine(s, plan, e)),
            ),
        ],
      ),
    );
  }
}

String _traceLine(
  AppStrings s,
  GroupRoutingPlan plan,
  Map<Object?, Object?> event,
) {
  final choice = event['choice'] as Map;
  final matched = choice['matched'] as Map?;
  final target = plan.extras.targets
      .where((t) => t.id == matched?['binding'])
      .firstOrNull;
  // Use the decision at the time of the request, even if the user has
  // since resumed the group or changed its exit.
  final detail = switch (event['refused']) {
    'blocked' when choice['reason'] == 'group_paused' => 'gr_paused',
    'connecting' => 'connecting',
    'verifying' => 'gr_verifying',
    'mismatch' => 'gr_mismatch',
    'unverified' => 'exit_unconfirmed',
    'unavailable' => 'gr_missing',
    'udp_required' => 'gr_udp_no',
    'disabled' => 'off',
    null when choice['action'] == 'home' => 'region_home_default',
    null when choice['action'] == 'direct' => 'gr_direct',
    _ => null,
  };
  return [
    if (target != null)
      _targetLabel(s, target.kind)
    else if (matched != null)
      _reference(plan, matched['binding']),
    if (matched != null) ?plan.group(matched['group'] as String)?.name,
    if (event['special'] == true) s.get('gr_special'),
    if (detail != null) s.get(detail),
    "#${event['revision']}",
  ].join(' · ');
}
