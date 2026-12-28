part of '../group_routing_screen.dart';

// AlertDialog measures the intrinsic height when the title scrolls. A
// ListTile can supply it without the page LinkRow's LayoutBuilder.
Widget _dialogLink({
  required IconData icon,
  required String title,
  String? subtitle,
  String? value,
  required VoidCallback? onTap,
}) => ListTile(
  leading: Icon(icon),
  title: Text(title),
  trailing: const Icon(LucideIcons.chevronRight),
  subtitle: subtitle == null && value == null
      ? null
      : Text([?subtitle, ?value].join(' · ')),
  onTap: onTap,
);

List<String> _toggleId(List<String> current, String id) => current.contains(id)
    ? current.where((item) => item != id).toList()
    : [...current, id];

List<Map<Object?, Object?>> _records(Object? input) =>
    (input as List? ?? const []).cast<Map<Object?, Object?>>();

TextButton _cancel(BuildContext context, AppStrings s) => TextButton(
  onPressed: () => Navigator.pop(context),
  child: Text(s.get('cancel')),
);

Future<String?> _chooseRemoval(
  BuildContext context,
  AppStrings s,
  GroupRoutingPlan plan,
  RoutingGroup group,
) => showDialog<String>(
  context: context,
  builder: (ctx) => UsqueDialog(
    icon: LucideIcons.trash2,
    danger: true,
    title: group.name,
    scrollTitle: true,
    content: Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        HintText(s.get('gr_move')),
        for (final candidate in plan.groups)
          if (candidate.id != group.id && candidate.enabled)
            ListTile(
              leading: _exitIcon(candidate.primary),
              title: Text(candidate.name),
              subtitle: Text(_exitName(s, candidate.primary, const {})),
              onTap: () => Navigator.pop(ctx, candidate.id),
            ),
        _dialogLink(
          icon: LucideIcons.ban,
          title: s.get('gr_keep_block'),
          onTap: () => Navigator.pop(ctx, 'block'),
        ),
        _dialogLink(
          icon: LucideIcons.trash2,
          title: s.get('gr_delete'),
          onTap: () => Navigator.pop(ctx, 'delete'),
        ),
      ],
    ),
    actions: [_cancel(ctx, s)],
  ),
);

extension _Management on _GroupRoutingScreenState {
  void _options(RoutingOptions value) => _change(plan.copyWith(options: value));

  Widget _routeActions() => ContentList(
    children: [
      LinkRow(
        key: const ValueKey('choose-service'),
        icon: LucideIcons.layers3,
        title: s.get('gr_library'),
        subtitle: s.get('gr_intro'),
        onTap: _canAdd ? _add : null,
      ),
      LinkRow(
        key: const ValueKey('group-targets'),
        icon: LucideIcons.listPlus,
        title: s.get('gr_targets'),
        subtitle: s.get('routing_target'),
        value: '${plan.extras.targets.length}',
        onTap: () => _targets(),
      ),
      if (plan.enabled && app.activeProfile.routing.rules.isNotEmpty)
        LinkRow(
          key: const ValueKey('move-custom-rules'),
          icon: LucideIcons.arrowRightLeft,
          title: s.get('routing_rules'),
          subtitle: s.get('gr_move'),
          onTap: _transferRule,
        ),
      LinkRow(
        key: const ValueKey('compatibility-settings'),
        icon: LucideIcons.globe,
        title: s.get('gr_compat'),
        subtitle: _dnsSummary(plan, s),
        onTap: _configureDns,
      ),
      _checkRow(),
    ],
  );

  Widget _checkRow() => LinkRow(
    key: const ValueKey('review-policy'),
    icon: LucideIcons.listChecks,
    title: s.get('gr_review'),
    subtitle: s.get('gr_order'),
    onTap: () => _run(() async {
      await _reviewPlan(
        context,
        app,
        _savedPlan,
        plan,
        _profiles,
        save: false,
        transfers: _moving,
      );
    }),
  );

  Widget _libraryActions() => ContentList(
    children: [
      LinkRow(
        key: const ValueKey('routing-import-text'),
        icon: LucideIcons.clipboardList,
        title: s.get('routing_batch'),
        subtitle: 'TXT · YAML · classical',
        onTap: () => _addTargets(),
      ),
      LinkRow(
        key: const ValueKey('group-subscriptions'),
        icon: LucideIcons.refreshCw,
        title: s.get('gr_updates'),
        subtitle: _live.protected ? s.get('gr_auto') : s.get('gr_protected'),
        onTap: _subscriptions,
      ),
      _checkRow(),
      if (_live.admitted)
        LinkRow(
          icon: LucideIcons.activity,
          title: s.get('gr_trace'),
          onTap: () => _page<void>(context, _RouteTrace(app: app)),
        ),
      if (_hasRecovery)
        LinkRow(
          key: const ValueKey('routing-compat-copy'),
          icon: LucideIcons.history,
          title: s.get('gr_recover'),
          subtitle: _dirty ? s.get('gr_planned') : null,
          onTap: _dirty ? null : () => _run(_prepareCompatibilityCopy),
        ),
    ],
  );

  Future<void> _prepareCompatibilityCopy() async {
    final preview = await app.groupCommand({'op': 'recovery'});
    if (!mounted || _stale || _dirty) return;
    final receipt = preview['receipt'];
    if (preview['schema'] != 32 || receipt is! String || receipt.isEmpty) {
      throw const EngineException(
        'MRS_RECOVERY_UNAVAILABLE',
        'No valid snapshot',
      );
    }
    final saved = preview['plan'] is Map
        ? GroupRoutingPlan.fromMap(preview['plan'] as Map)
        : const GroupRoutingPlan();
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => UsqueDialog(
        icon: LucideIcons.history,
        title: s.get('gr_recover'),
        scrollTitle: true,
        width: 600,
        content: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(s.get('gr_recover_effect')),
            _gap,
            Text(
              "${s.get('gr_groups')} · ${plan.groups.length} → ${saved.groups.length}",
            ),
            Text(
              "${s.get('gr_rules')} · ${plan.bindings.length} → ${saved.bindings.length}",
            ),
            Text("${s.get('gr_targets')} · ${plan.extras.targets.length} → 0"),
            Text("${s.get('gr_compat')} · ${plan.extras.filters.length} → 0"),
            Text(saved.enabled ? s.get('gr_enabled') : s.get('off')),
            for (final group in saved.groups)
              ListTile(
                title: Text(group.name),
                subtitle: Text(
                  group.enabled
                      ? _exitName(s, group.primary, _profiles)
                      : s.get('off'),
                ),
              ),
          ],
        ),
        actions: [
          _cancel(ctx, s),
          FilledButton(
            key: const ValueKey('prepare-compat-copy'),
            onPressed: () => Navigator.pop(ctx, true),
            child: Text(s.get('continue')),
          ),
        ],
      ),
    );
    if (ok != true || !mounted || _stale || _dirty) return;
    final result = await app.groupCommand({
      'op': 'recovery',
      'approve': receipt,
    });
    if (!mounted || _account != app.activeProfileId) return;
    if (result['prepared'] != true) {
      throw const EngineException(
        'MRS_RECOVERY_UNAVAILABLE',
        'No verified pair',
      );
    }
    await showDialog<void>(
      context: context,
      builder: (ctx) => UsqueDialog(
        icon: LucideIcons.history,
        title: s.get('gr_recover'),
        scrollTitle: true,
        width: 560,
        content: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(s.get('gr_recover_ready')),
            _gap,
            const SelectableText(
              '*.json.routing-current-33.bak\n*.json.routing-compatible-32.bak\n*.json.routing-recovery.manifest',
              textDirection: TextDirection.ltr,
            ),
          ],
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(ctx),
            child: Text(s.get('close')),
          ),
        ],
      ),
    );
  }

  Future<void> _groupDetails(RoutingGroup group) async {
    final opt = plan.extras;
    final paused = opt.pausedGroups.contains(group.id);
    final count = plan.extras.targets.where((t) => t.group == group.id).length;
    final selected = await showDialog<String>(
      context: context,
      builder: (ctx) => UsqueDialog(
        scrollTitle: true,
        title: group.name,
        icon: LucideIcons.route,
        subtitle: _exitName(s, group.primary, _profiles),
        content: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            _dialogLink(
              icon: LucideIcons.pencil,
              title: s.get('edit'),
              subtitle: opt.policy(group.id)?.name,
              onTap: () => Navigator.pop(ctx, 'edit'),
            ),
            _dialogLink(
              icon: LucideIcons.listPlus,
              title: s.get('gr_targets'),
              value: '$count',
              onTap: () => Navigator.pop(ctx, 'targets'),
            ),
            SwitchListTile(
              title: Text(s.get('gr_pinned')),
              value: opt.pinned.contains(group.id),
              onChanged: (_) => Navigator.pop(ctx, 'pin'),
            ),
            SwitchListTile(
              title: Text(s.get('gr_pause')),
              value: paused,
              subtitle: Text(s.get('gr_pause_hint')),
              onChanged: group.enabled
                  ? (_) => Navigator.pop(ctx, 'pause')
                  : null,
            ),
            SwitchListTile(
              title: Text(s.get('gr_quic')),
              value: opt.blockQuic.contains(group.id),
              subtitle: Text('UDP/443 · ${group.name}'),
              onChanged: (_) => Navigator.pop(ctx, 'quic'),
            ),
            for (final binding in plan.bindings.where(
              (b) => b.group == group.id,
            ))
              if (plan.domains.contains(binding))
                _dialogLink(
                  icon: LucideIcons.globe,
                  title: binding.name,
                  subtitle: _dnsLabel(s, opt.serviceDns[binding.id]),
                  onTap: () => Navigator.pop(ctx, binding.id),
                )
              else
                ListTile(
                  leading: const Icon(LucideIcons.network),
                  title: Text(binding.name),
                  subtitle: const Text('IP'),
                ),
          ],
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(ctx),
            child: Text(s.get('close')),
          ),
        ],
      ),
    );
    if (!mounted || selected == null) return;
    switch (selected) {
      case 'edit':
        await _edit(group);
      case 'targets':
        await _targets(group);
      case 'pin':
        _options(opt.copyWith(pinned: _toggleId(opt.pinned, group.id)));
      case 'pause':
        _options(
          opt.copyWith(pausedGroups: _toggleId(opt.pausedGroups, group.id)),
        );
      case 'quic':
        _options(opt.copyWith(blockQuic: _toggleId(opt.blockQuic, group.id)));
      default:
        final next = await _servicePreference(context, s, opt, selected);
        if (mounted && next != null) _options(next);
    }
  }

  Widget _policies() => ContentGroup(
    title: s.get('gr_policies'),
    hint: s.get('gr_shared_hint'),
    children: [
      for (final link in plan.extras.policies)
        LinkRow(
          icon: LucideIcons.link,
          title: link.name,
          subtitle: [
            if (plan.group(link.members.first) case final group?)
              _exitName(s, group.primary, _profiles),
            for (final id in link.members) ?plan.group(id)?.name,
          ].join(' · '),
          onTap: () => _openPolicy(link),
        ),
      LinkRow(
        key: const ValueKey('create-shared-exit'),
        icon: LucideIcons.plus,
        title: s.get('gr_share'),
        onTap: plan.groups.any((g) => g.primary.hasPath)
            ? () => _share(null)
            : null,
      ),
      if (!plan.groups.any((g) => g.primary.hasPath))
        LinkRow(
          icon: LucideIcons.route,
          title: s.get('gr_new'),
          subtitle: s.get('gr_scope'),
          onTap: plan.groups.length < 32 ? () => _edit() : null,
        ),
      for (final g in plan.groups)
        if (plan.extras.policy(g.id) == null)
          LinkRow(
            icon: LucideIcons.route,
            title: g.name,
            subtitle: _exitName(s, g.primary, _profiles),
            onTap: () => _edit(g),
          ),
    ],
  );

  Future<void> _openPolicy(RoutingLink link) async {
    final action = await showDialog<String>(
      context: context,
      builder: (ctx) => UsqueDialog(
        scrollTitle: true,
        icon: LucideIcons.link,
        title: link.name,
        content: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            _dialogLink(
              icon: LucideIcons.pencil,
              title: s.get('gr_change_all'),
              subtitle: s.get('gr_stop'),
              onTap: () => Navigator.pop(ctx, 'all'),
            ),
            _dialogLink(
              icon: LucideIcons.listChecks,
              title: s.get('gr_groups'),
              onTap: () => Navigator.pop(ctx, 'select'),
            ),
            for (final id in link.members)
              if (plan.group(id) case final group?)
                _dialogLink(
                  icon: LucideIcons.unlink,
                  title: group.name,
                  subtitle: s.get('gr_detach'),
                  onTap: () => Navigator.pop(ctx, id),
                ),
          ],
        ),
        actions: [_cancel(ctx, s)],
      ),
    );
    if (!mounted || action == null) return;
    if (action == 'select') {
      await _share(link);
      return;
    }
    if (action != 'all') {
      _options(plan.extras.detach(action));
      return;
    }
    final base = plan.group(link.members.first);
    if (base == null) return;
    final source = await _page<RoutingGroup>(
      context,
      _GroupEditor(
        app: app,
        initial: base,
        profiles: _profiles,
        policyOnly: true,
      ),
    );
    if (!mounted || source == null || !source.primary.hasPath) return;
    await _applyShared(link, source);
  }

  Future<void> _share(RoutingLink? existing) async {
    final choices = plan.groups.where((g) => g.primary.hasPath);
    var base = existing == null
        ? choices.first
        : plan.group(existing.members.first)!;
    var name = existing?.name ?? base.name;
    final members = <String>{...?existing?.members};
    if (existing == null) members.add(base.id);
    final accepted = await showDialog<bool>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, change) => UsqueDialog(
          width: 580,
          scrollTitle: true,
          icon: LucideIcons.link,
          title: s.get('gr_share'),
          content: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              HintText(s.get('gr_shared_hint')),
              _gap,
              tvTextFormField(
                initialValue: name,
                maxLength: 128,
                decoration: InputDecoration(labelText: s.get('gr_name')),
                onChanged: (v) => change(() => name = v.trim()),
              ),
              _small,
              Text(s.get('gr_primary')),
              RadioGroup<String>(
                groupValue: base.id,
                onChanged: (id) {
                  if (id != null) {
                    change(() {
                      base = plan.group(id)!;
                      members.add(id);
                    });
                  }
                },
                child: Column(
                  children: [
                    for (final candidate in choices)
                      RadioListTile(
                        value: candidate.id,
                        title: Text(candidate.name),
                        subtitle: Text(
                          _exitName(s, candidate.primary, _profiles),
                        ),
                      ),
                  ],
                ),
              ),
              Text(s.get('gr_groups')),
              for (final g in plan.groups)
                CheckboxListTile(
                  value: members.contains(g.id),
                  title: Text(g.name),
                  subtitle: Text(
                    [
                      _exitName(s, g.primary, _profiles),
                      ?plan.extras.policy(g.id)?.name,
                      if (!g.enabled) s.get('off'),
                    ].join(' · '),
                  ),
                  onChanged: (checked) => change(() {
                    if (checked == true) {
                      members.add(g.id);
                    } else {
                      members.remove(g.id);
                    }
                  }),
                ),
            ],
          ),
          actions: [
            _cancel(ctx, s),
            FilledButton(
              onPressed: _validName(name) && members.isNotEmpty
                  ? () => Navigator.pop(ctx, true)
                  : null,
              child: Text(s.get('continue')),
            ),
          ],
        ),
      ),
    );
    if (accepted != true || !mounted) return;
    await _applyShared(
      RoutingLink(
        id: existing?.id ?? newOperationUuid(),
        name: name,
        members: members.toList(),
      ),
      base,
    );
  }

  Future<void> _applyShared(RoutingLink link, RoutingGroup source) async {
    final description = [
      _exitName(s, source.primary, _profiles),
      for (final b in source.backups)
        '${s.get('gr_backups')} · ${_exitName(s, b, _profiles)}',
      s.get('gr_rule_effect'),
      for (final key in link.members)
        if (plan.group(key) case final group?)
          '${group.name} · ${_exitName(s, group.primary, _profiles)} → ${_exitName(s, source.primary, _profiles)}',
    ].join('\n');
    final accepted = await confirmExitChange(
      context,
      s,
      description,
      title: s.get('gr_change_all'),
      icon: LucideIcons.link,
    );
    if (mounted && accepted) _change(plan.share(link, source));
  }
}
