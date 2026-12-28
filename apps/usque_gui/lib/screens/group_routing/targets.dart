part of '../group_routing_screen.dart';

String _targetLabel(AppStrings s, TargetType kind) => s.get(switch (kind) {
  TargetType.exact => 'gr_exact',
  TargetType.suffix => 'gr_suffix',
  TargetType.cidr => 'gr_ip_range',
  TargetType.keyword => 'gr_keyword',
});

Future<RoutingGroup?> _pickGroup(
  BuildContext context,
  AppController app,
  GroupRoutingPlan plan,
  Map<String, String> profiles, {
  String? name,
  bool create = true,
}) async {
  final s = app.strings;
  if (plan.groups.isNotEmpty) {
    final id = await showDialog<String>(
      context: context,
      builder: (ctx) => UsqueDialog(
        icon: LucideIcons.route,
        title: name ?? s.get('gr_groups'),
        scrollTitle: true,
        content: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            for (final group in plan.groups)
              ListTile(
                key: ValueKey('bind-${group.id}'),
                leading: _exitIcon(group.primary),
                title: Text(group.name),
                subtitle: Text(
                  [
                    _exitName(s, group.primary, profiles),
                    if (!group.enabled) s.get('off'),
                    if (plan.extras.pausedGroups.contains(group.id))
                      s.get('gr_paused'),
                  ].join(' · '),
                ),
                onTap: () => Navigator.pop(ctx, group.id),
              ),
            if (create && plan.groups.length < 32)
              _dialogLink(
                icon: LucideIcons.plus,
                title: s.get('gr_new'),
                onTap: () => Navigator.pop(ctx, ''),
              ),
          ],
        ),
        actions: [_cancel(ctx, s)],
      ),
    );
    if (!context.mounted || id == null) return null;
    if (id.isNotEmpty) return plan.group(id);
  }
  if (!create || plan.groups.length >= 32) return null;
  return _page<RoutingGroup>(
    context,
    _GroupEditor(app: app, profiles: profiles, suggestedName: name),
  );
}

extension _Targets on _GroupRoutingScreenState {
  Future<void> _transferRule() async {
    final routing = app.activeProfile.routing;
    final moving = _moving.toSet();
    final selected = await _page<RoutingRule>(
      context,
      _TransferRules(
        s: s,
        rows: routing.rules
            .where((r) => !moving.contains(r))
            .toList(growable: false),
      ),
    );
    if (!mounted || selected == null || _stale || !plan.enabled) return;
    final group = await _pickGroup(
      context,
      app,
      plan,
      _profiles,
      name: selected.target,
    );
    if (!mounted || group == null || _stale) return;
    if (!group.enabled || plan.extras.pausedGroups.contains(group.id)) {
      _tell(context, s.get('gr_paused'));
      return;
    }
    final ok = await confirmExitChange(
      context,
      s,
      [
        s.get('gr_convert'),
        "${s.get('routing_action_${selected.action.name}')} → ${group.name} · ${_exitName(s, group.primary, _profiles)}",
        if (group.primary.kind == GroupExitKind.direct)
          s.get('gr_direct_warning'),
      ].join('\n'),
      title: selected.target,
      icon: LucideIcons.arrowRightLeft,
    );
    if (!mounted || !ok || _stale) return;
    await _run(() async {
      final result = await app.groupCommand({
        'op': 'transfer',
        'id': selected.id,
        'group': group.id,
      });
      if (!mounted || _stale) return;
      if (RoutingRule.fromMap(result['rule'] as Map) != selected) {
        throw const EngineException('GROUP_ROUTING_CHANGED', 'Rule changed');
      }
      final target = GroupTarget.fromMap(result['destination'] as Map);
      if (target.group != group.id ||
          target.value != selected.target ||
          target.kind !=
              (selected.kind == RoutingMatch.domain
                  ? TargetType.suffix
                  : TargetType.cidr)) {
        throw const EngineException('GROUP_ROUTING_CHANGED', 'Rule changed');
      }
      final next = plan.group(group.id) == null ? plan.replace(group) : plan;
      final targets = next.extras.targets;
      if (targets.any(
        (t) =>
            t.kind == target.kind &&
            t.value == target.value &&
            t.group != group.id,
      )) {
        _tell(context, s.get('routing_conflict'));
        return;
      }
      _transfers[target.id] = selected;
      final retained = Map<String, DnsAnswer>.of(next.extras.serviceDns);
      for (final row in targets) {
        if (row.kind == target.kind && row.value == target.value) {
          if (retained.remove(row.id) case final mode?) {
            retained[target.id] = mode;
          }
        }
      }
      _change(
        next.copyWith(
          options: next.extras.copyWith(
            serviceDns: retained,
            targets: [
              for (final existing in targets)
                if (existing.value != target.value ||
                    existing.kind != target.kind)
                  existing,
              target,
            ],
          ),
        ),
      );
    });
  }

  Future<void> _targets([RoutingGroup? group]) async {
    if (!plan.extras.targets.any((e) => group == null || e.group == group.id)) {
      await _addTargets(group);
      return;
    }
    final next = await _page<GroupRoutingPlan>(
      context,
      _TargetManager(app: app, plan: plan, profiles: _profiles, group: group),
    );
    if (mounted && next != null) _change(next);
  }

  Future<void> _addTargets([RoutingGroup? group]) async {
    final next = await _page<GroupRoutingPlan>(
      context,
      _TargetImport(app: app, plan: plan, profiles: _profiles, group: group),
    );
    if (mounted && next != null) _change(next);
  }
}

class _TransferRules extends StatefulWidget {
  const _TransferRules({required this.rows, required this.s});
  final List<RoutingRule> rows;
  final AppStrings s;
  @override
  State<_TransferRules> createState() => _TransferRulesState();
}

class _TransferRulesState extends State<_TransferRules> {
  String query = '';
  int limit = 50;
  @override
  Widget build(BuildContext context) {
    final s = widget.s;
    final rows = widget.rows
        .where((r) => r.target.toLowerCase().contains(query))
        .toList();
    return SubPage(
      title: s.get('routing_rules'),
      backLabel: s.get('back'),
      contentWidth: 740,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          HintText(s.get('gr_convert')),
          _gap,
          tvTextField(
            decoration: InputDecoration(labelText: s.get('routing_search')),
            enableSuggestions: false,
            autocorrect: false,
            onChanged: (v) => setState(() {
              query = v.trim().toLowerCase();
              limit = 50;
            }),
          ),
          _gap,
          for (final row in rows.take(limit))
            ListTile(
              key: ValueKey('transfer-${row.id}'),
              title: Text(row.target, textDirection: TextDirection.ltr),
              subtitle: Text(
                [
                  s.get('routing_action_${row.action.name}'),
                  s.get(
                    row.kind == RoutingMatch.cidr ? 'gr_ip_range' : 'gr_suffix',
                  ),
                ].join(' · '),
              ),
              trailing: Icon(
                row.action == RoutingAction.reject
                    ? LucideIcons.lock
                    : LucideIcons.chevronRight,
              ),
              enabled: row.action != RoutingAction.reject,
              onTap: row.action == RoutingAction.reject
                  ? null
                  : () => Navigator.pop(context, row),
            ),
          if (rows.length > limit)
            _more(s, rows.length - limit, () => setState(() => limit += 50)),
        ],
      ),
    );
  }
}

class _TargetImport extends StatefulWidget {
  const _TargetImport({
    required this.app,
    required this.plan,
    required this.profiles,
    this.group,
    this.file,
  });
  final AppController app;
  final GroupRoutingPlan plan;
  final Map<String, String> profiles;
  final RoutingGroup? group;
  final String? file;
  @override
  State<_TargetImport> createState() => _TargetImportState();
}

class _TargetImportState extends State<_TargetImport> {
  final input = TextEditingController();
  AppStrings get s => widget.app.strings;
  String mode = 'auto';
  String? fileText, error;
  Map<String, Object?>? report;
  bool busy = false;
  int limit = 18;
  @override
  void initState() {
    super.initState();
    fileText = widget.file;
  }

  @override
  void dispose() {
    input.dispose();
    fileText = null;
    super.dispose();
  }

  String get text => fileText ?? input.text;
  String label(String code) => switch (code) {
    'auto' => s.get('routing_target'),
    'classical' => 'classical',
    'template' => s.get('gr_template'),
    _ => _targetLabel(s, TargetType.values.byName(code)),
  };

  Future<void> _file() async {
    try {
      final file = await pickMrsRuleSet();
      if (file == null) return;
      try {
        if (!mounted) return;
        if (file.bytes.length > 96 * 1024) throw const FormatException();
        final content = utf8.decode(file.bytes);
        setState(() {
          input.clear();
          fileText = content;
          report = null;
          error = null;
        });
      } finally {
        file.bytes.fillRange(0, file.bytes.length, 0);
      }
    } on Object {
      if (mounted) setState(() => error = s.get('gr_invalid_line'));
    }
  }

  Future<void> _preview() async {
    final original = text;
    final selected = mode;
    setState(() {
      busy = true;
      error = null;
      report = null;
    });
    try {
      if (utf8.encode(original).length > 96 * 1024) {
        throw const FormatException();
      }
      final data = await widget.app.groupCommand({
        'op': 'convert',
        'mode': selected,
        'text': original,
      });
      if (!mounted || original != text || selected != mode) return;
      setState(() {
        report = data;
        limit = 18;
      });
    } on Object catch (e) {
      if (mounted) {
        setState(
          () =>
              error = e is FormatException ? s.get('gr_limit') : _failure(s, e),
        );
      }
    } finally {
      if (mounted) setState(() => busy = false);
    }
  }

  Future<void> _finish() async {
    final data = report;
    if (data == null || data['ready'] != true) return;
    final entries = _records(data['rows']);
    if (entries.isEmpty) return;
    final label = entries.first['destination'] as String?;
    final current = widget.plan;
    final group =
        widget.group ??
        await _pickGroup(
          context,
          widget.app,
          current,
          widget.profiles,
          name: label,
        );
    if (!mounted || group == null || data != report) return;
    final required = switch (label?.toUpperCase()) {
      'DIRECT' => GroupExitKind.direct,
      'REJECT' => GroupExitKind.reject,
      _ => null,
    };
    if (required != null && group.primary.kind != required) {
      setState(() => error = s.get('gr_order_error'));
      return;
    }
    final targets = [...current.extras.targets];
    final seen = {
      for (final t in targets.where((e) => e.enabled))
        (t.kind, t.value): t.group,
    };
    for (final e in entries) {
      final kind = TargetType.values.byName(e['kind'] as String);
      final value = e['value'] as String;
      final prior = seen[(kind, value)];
      if (prior != null) {
        if (prior == group.id) continue;
        setState(
          () => error = '#${e['line']} · $value · ${s.get('routing_conflict')}',
        );
        return;
      }
      seen[(kind, value)] = group.id;
      targets.add(
        GroupTarget(
          id: newOperationUuid(),
          group: group.id,
          kind: kind,
          value: value,
          noResolve: e['no_resolve'] == true,
        ),
      );
    }
    if (targets.length == current.extras.targets.length) {
      setState(() => error = s.get('routing_duplicate'));
      return;
    }
    final next = current
        .replace(group)
        .copyWith(options: current.extras.copyWith(targets: targets));
    if (targets.length > 640 ||
        utf8.encode(jsonEncode(next.extras.toMap())).length > 96 * 1024) {
      setState(() => error = s.get('gr_limit'));
      return;
    }
    Navigator.pop(context, next);
  }

  @override
  Widget build(BuildContext context) {
    final rows = _records(report?['rows']);
    final issues = _records(report?['issues']);
    return UnsavedChangesGuard(
      strings: s,
      dirty: text.trim().isNotEmpty,
      saving: busy,
      child: SubPage(
        contentWidth: 720,
        title: s.get('gr_targets'),
        backLabel: s.get('back'),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (widget.group case final group?)
              ContentHeading(title: group.name),
            HintText(s.get('gr_import_hint')),
            _small,
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                for (final item in const [
                  'auto',
                  'exact',
                  'suffix',
                  'cidr',
                  'keyword',
                  'classical',
                  'template',
                ])
                  ChoiceChip(
                    label: Text(label(item)),
                    key: ValueKey('import-mode-$item'),
                    selected: item == mode,
                    onSelected: busy
                        ? null
                        : (_) => setState(() {
                            mode = item;
                            report = null;
                            error = null;
                          }),
                  ),
              ],
            ),
            _gap,
            if (fileText == null)
              tvTextField(
                key: const ValueKey('routing-target-input'),
                controller: input,
                textDirection: TextDirection.ltr,
                enableSuggestions: false,
                autocorrect: false,
                enableIMEPersonalizedLearning: false,
                maxLines: 5,
                readOnly: busy,
                onChanged: (_) => setState(() {
                  report = null;
                  error = null;
                }),
                decoration: InputDecoration(
                  labelText: s.get('routing_batch'),
                  hintText: mode == 'template'
                      ? 'rules:\n  - DOMAIN,example.org,Work'
                      : mode == 'classical'
                      ? 'payload:\n  - DOMAIN-SUFFIX,example.org'
                      : 'example.org\n192.0.2.0/24',
                ),
              )
            else
              ListTile(
                leading: const Icon(LucideIcons.fileText),
                title: Text('TXT · YAML · ${fileText!.length}'),
                trailing: IconButton(
                  tooltip: s.get('close'),
                  icon: const Icon(LucideIcons.x),
                  onPressed: busy
                      ? null
                      : () => setState(() {
                          fileText = null;
                          report = null;
                        }),
                ),
              ),
            _small,
            Wrap(
              spacing: 10,
              runSpacing: 8,
              children: [
                OutlinedButton.icon(
                  onPressed: busy ? null : _file,
                  icon: const Icon(LucideIcons.fileUp),
                  label: const Text('TXT · YAML'),
                ),
                FilledButton.tonalIcon(
                  key: const ValueKey('check-targets'),
                  onPressed: busy || text.trim().isEmpty ? null : _preview,
                  icon: const Icon(LucideIcons.listChecks),
                  label: Text(s.get('gr_preview')),
                ),
              ],
            ),
            if (busy) const LinearProgressIndicator(),
            if (error != null) ...[
              _gap,
              WarningBanner(title: s.get('gr_targets'), message: error!),
            ],
            if (report != null) ...[
              _gap,
              if (issues.isNotEmpty)
                WarningBanner(
                  title: '${s.get('gr_invalid_line')} · ${report!['errors']}',
                  message: issues
                      .map(
                        (r) => "#${r['line']} · ${_importIssue(s, r['code'])}",
                      )
                      .join('\n'),
                ),
              if ((report!['duplicates'] as int? ?? 0) > 0)
                HintText(s.get('routing_duplicate')),
              if ((report!['ignored_sections'] as int? ?? 0) > 0)
                HintText(s.get('gr_template_hint')),
              if (rows.isNotEmpty)
                ContentGroup(
                  title: '${s.get('gr_targets')} · ${rows.length}',
                  children: [
                    for (final row in rows.take(limit))
                      ListTile(
                        title: Text(
                          row['value'] as String,
                          textDirection: TextDirection.ltr,
                        ),
                        subtitle: Text(
                          [
                            '#${row['line']}',
                            _targetLabel(
                              s,
                              TargetType.values.byName(row['kind'] as String),
                            ),
                            if (row['no_resolve'] == true) 'no-resolve',
                            if (row['destination'] != null)
                              '${row['destination']}',
                          ].join(' · '),
                        ),
                      ),
                    if (rows.length > limit)
                      _more(
                        s,
                        rows.length - limit,
                        () => setState(() => limit += 30),
                      ),
                  ],
                ),
              _gap,
              FilledButton(
                key: const ValueKey('finish-targets'),
                onPressed: report!['ready'] == true ? _finish : null,
                child: Text(s.get('continue')),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

String _importIssue(AppStrings s, Object? code) => switch (code) {
  'order' || 'destination' || 'catch_all' => s.get('gr_order_error'),
  'process' ||
  'external' ||
  'extra_condition' ||
  'unsupported' ||
  'port_protocol' => s.get('gr_unsupported'),
  'limit' => s.get('gr_limit'),
  _ => s.get('gr_invalid_line'),
};

Widget _more(AppStrings s, int count, VoidCallback action) => TextButton(
  onPressed: action,
  child: Text(s.get('routing_show_more').replaceAll('{count}', '$count')),
);

class _TargetManager extends StatefulWidget {
  const _TargetManager({
    required this.app,
    required this.plan,
    required this.profiles,
    this.group,
  });
  final AppController app;
  final GroupRoutingPlan plan;
  final RoutingGroup? group;
  final Map<String, String> profiles;
  @override
  State<_TargetManager> createState() => _TargetManagerState();
}

class _TargetManagerState extends State<_TargetManager> {
  late var plan = widget.plan;
  var query = '';
  int limit = 32;
  final selected = <String>{};
  AppStrings get s => widget.app.strings;

  Future<void> _add() async {
    final result = await _page<GroupRoutingPlan>(
      context,
      _TargetImport(
        app: widget.app,
        plan: plan,
        profiles: widget.profiles,
        group: widget.group,
      ),
    );
    if (mounted && result != null) setState(() => plan = result);
  }

  Future<void> _operate(String action) async {
    final items = plan.extras.targets
        .where((t) => selected.contains(t.id))
        .toList();
    RoutingGroup? to;
    if (action == 'move') {
      to = await _pickGroup(context, widget.app, plan, widget.profiles);
      if (!mounted || to == null) return;
    }
    if (action == 'delete') {
      final remove = await showDialog<bool>(
        context: context,
        builder: (ctx) => UsqueDialog(
          icon: LucideIcons.trash2,
          danger: true,
          scrollTitle: true,
          title: '${s.get('delete')} · ${items.length}',
          content: Text(s.get('gr_rule_effect')),
          actions: [
            _cancel(ctx, s),
            FilledButton(
              style: dangerButtonStyle(ctx),
              onPressed: () => Navigator.pop(ctx, true),
              child: Text(s.get('delete')),
            ),
          ],
        ),
      );
      if (!mounted || remove != true) return;
    }
    final update = to != null ? plan.replace(to) : plan;
    final targets = [
      for (final t in plan.extras.targets)
        if (!selected.contains(t.id))
          t
        else if (action != 'delete')
          t.updated(
            group: to?.id,
            enabled: action == 'toggle' ? items.any((i) => !i.enabled) : null,
          ),
    ];
    setState(() {
      plan = update.copyWith(options: plan.extras.copyWith(targets: targets));
      selected.clear();
    });
  }

  @override
  Widget build(BuildContext context) {
    final targets = plan.extras.targets
        .where(
          (t) =>
              (widget.group == null || widget.group!.id == t.group) &&
              t.value.contains(query),
        )
        .toList();
    final all =
        targets.isNotEmpty && targets.every((t) => selected.contains(t.id));
    return UnsavedChangesGuard(
      strings: s,
      dirty: plan != widget.plan,
      saving: false,
      child: SubPage(
        title: widget.group?.name ?? s.get('gr_targets'),
        contentWidth: 720,
        backLabel: s.get('back'),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            tvTextField(
              decoration: InputDecoration(
                labelText: s.get('routing_search'),
                prefixIcon: const Icon(LucideIcons.search),
              ),
              onChanged: (v) => setState(() {
                query = v.trim().toLowerCase();
                limit = 32;
                selected.clear();
              }),
            ),
            _small,
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                OutlinedButton.icon(
                  onPressed: _add,
                  icon: const Icon(LucideIcons.plus),
                  label: Text(s.get('routing_add')),
                ),
                TextButton(
                  onPressed: targets.isEmpty
                      ? null
                      : () => setState(() {
                          selected.clear();
                          if (!all) selected.addAll(targets.map((e) => e.id));
                        }),
                  child: Text(
                    '${s.get(all ? 'reset' : 'gr_all')} · ${targets.length}',
                  ),
                ),
                if (selected.isNotEmpty) ...[
                  TextButton(
                    onPressed: () => _operate('move'),
                    child: Text(s.get('gr_move')),
                  ),
                  TextButton(
                    onPressed: () => _operate('toggle'),
                    child: Text(
                      s.get(
                        targets.any(
                              (t) => selected.contains(t.id) && !t.enabled,
                            )
                            ? 'on'
                            : 'off',
                      ),
                    ),
                  ),
                  TextButton(
                    onPressed: () => _operate('delete'),
                    child: Text('${s.get('delete')} · ${selected.length}'),
                  ),
                ],
              ],
            ),
            for (final t in targets.take(limit))
              CheckboxListTile(
                key: ValueKey(t.id),
                value: selected.contains(t.id),
                controlAffinity: ListTileControlAffinity.leading,
                title: Text(t.value, textDirection: TextDirection.ltr),
                subtitle: Text(
                  [
                    _targetLabel(s, t.kind),
                    ?plan.group(t.group)?.name,
                    if (t.noResolve) 'no-resolve',
                    if (!t.enabled) s.get('off'),
                    if (plan.extras.serviceDns.containsKey(t.id))
                      _dnsLabel(s, plan.extras.serviceDns[t.id]),
                  ].join(' · '),
                ),
                secondary: t.kind == TargetType.cidr
                    ? null
                    : IconButton(
                        tooltip: s.get('gr_service_dns'),
                        icon: const Icon(LucideIcons.globe),
                        onPressed: () async {
                          final next = await _servicePreference(
                            context,
                            s,
                            plan.extras,
                            t.id,
                          );
                          if (mounted && next != null) {
                            setState(() => plan = plan.copyWith(options: next));
                          }
                        },
                      ),
                onChanged: (v) => setState(() {
                  if (v == true) {
                    selected.add(t.id);
                  } else {
                    selected.remove(t.id);
                  }
                }),
              ),
            if (targets.length > limit)
              _more(
                s,
                targets.length - limit,
                () => setState(() => limit += 32),
              ),
            _gap,
            FilledButton(
              onPressed: () => Navigator.pop(context, plan),
              child: Text(s.get('continue')),
            ),
          ],
        ),
      ),
    );
  }
}
