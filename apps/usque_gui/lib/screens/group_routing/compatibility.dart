part of '../group_routing_screen.dart';

String _filterName(AppStrings s, FilterType type) => switch (type) {
  FilterType.lite => 'DustinWin · Lite',
  FilterType.full => 'DustinWin · ${s.get('gr_full')}',
  FilterType.private => 'MetaCubeX · GeoSite private',
  FilterType.special => 'MetaCubeX · GeoIP private',
  FilterType.domain => s.get('gr_compat'),
  FilterType.address => s.get('gr_special'),
};

String _dnsSummary(GroupRoutingPlan plan, AppStrings s) {
  if (plan.realIp) return s.get('gr_real');
  final filters = plan.extras.filters.where((f) => f.enabled && f.kind.general);
  if (filters.isEmpty) return s.get('gr_fake');
  return filters
      .map(
        (f) => [
          _filterName(s, f.kind),
          if (f.pending) s.get('gr_pending'),
        ].join(' · '),
      )
      .join(' → ');
}

String _dnsLabel(AppStrings s, DnsAnswer? mode) => switch (mode) {
  DnsAnswer.real => s.get('gr_answer_real'),
  DnsAnswer.fake => s.get('gr_answer_fake'),
  _ => s.get('gr_inherit'),
};

String _describeDns(
  AppStrings s,
  Map<dynamic, dynamic> result,
  GroupRoutingPlan current,
  Map<dynamic, dynamic>? path,
  Map<String, String> profiles,
) {
  final matched = path?['matched'] as Map?;
  final group = matched == null
      ? null
      : current.group(matched['group'] as String);
  final via = switch (path?['action']) {
    'group' when group != null =>
      '${group.name} · ${_exitName(s, group.primary, profiles)}',
    'home' => s.get('region_home_default'),
    'direct' => s.get('gr_direct'),
    'reject' => s.get('gr_block'),
    _ => null,
  };
  if (result['reason'] == 'blocked') {
    return [
      'DNS',
      ?via,
      if (path?['action'] != 'reject') s.get('gr_block'),
    ].join(' · ');
  }
  final reason = switch (result['reason']) {
    'private_dns' => 'zt_private_title',
    'direct' when via == null => 'gr_direct',
    'manual' => 'gr_hand_dns',
    'service' => 'gr_service_dns',
    'unmatched' when via == null => 'region_home_default',
    _ => null,
  };
  return [
    if (via != null) 'DNS → $via',
    'DNS · ${s.get(result['answer'] == 'fake' ? 'gr_answer_fake' : 'gr_answer_real')}',
    if (reason != null) s.get(reason),
    for (final list in current.extras.filters)
      if ((result['filters'] as List?)?.contains(list.id) == true) list.name,
  ].join(' · ');
}

Future<RoutingOptions?> _servicePreference(
  BuildContext context,
  AppStrings s,
  RoutingOptions options,
  String id,
) => showDialog<RoutingOptions>(
  context: context,
  builder: (ctx) => UsqueDialog(
    icon: LucideIcons.globe,
    title: s.get('gr_service_dns'),
    scrollTitle: true,
    content: Column(
      mainAxisSize: MainAxisSize.min,
      children: [
        HintText(s.get('gr_no_direct')),
        for (final mode in <DnsAnswer?>[null, DnsAnswer.real, DnsAnswer.fake])
          ListTile(
            title: Text(_dnsLabel(s, mode)),
            selected: mode == options.serviceDns[id],
            leading: Icon(
              mode == options.serviceDns[id]
                  ? LucideIcons.circleCheck
                  : LucideIcons.circle,
            ),
            onTap: () => Navigator.pop(ctx, options.preference(id, mode)),
          ),
      ],
    ),
    actions: [_cancel(ctx, s)],
  ),
);

RoutingOptions _chooseGeneral(
  RoutingOptions options,
  FilterType? next,
  AppStrings s,
) {
  // Removing an in-progress switch restores the last verified version.
  final selected = options.filters.where((f) => f.kind == next).firstOrNull;
  final running = options.filters
      .where((f) => f.kind.general && !f.pending)
      .firstOrNull;
  return options.copyWith(
    filters: [
      for (final f in options.filters)
        if (!f.kind.general) f,
      if (next != null) ...[
        if (running != null && running.kind != next) running,
        (selected ??
                CompatibilityList(
                  id: newOperationUuid(),
                  kind: next,
                  name: _filterName(s, next),
                ))
            .updated(enabled: true),
      ],
    ],
  );
}

Future<RoutingOptions?> _filterDialog(
  BuildContext context,
  AppStrings s,
  RoutingOptions options, {
  bool first = false,
}) {
  final preset = options.filters.where((f) => f.kind.general && f.enabled);
  var selected = first
      ? FilterType.full
      : preset.where((e) => e.pending).firstOrNull?.kind ??
            preset.firstOrNull?.kind;
  var chosen = options;
  return showDialog<RoutingOptions>(
    context: context,
    builder: (ctx) => StatefulBuilder(
      builder: (ctx, change) {
        void toggle(FilterType kind, bool enabled) {
          final old = chosen.filters.where((f) => f.kind == kind).firstOrNull;
          change(
            () => chosen = chosen.copyWith(
              filters: [
                for (final list in chosen.filters)
                  if (list.kind != kind) list,
                if (enabled)
                  old?.updated(enabled: true) ??
                      CompatibilityList(
                        id: newOperationUuid(),
                        kind: kind,
                        name: _filterName(s, kind),
                      ),
              ],
            ),
          );
        }

        return UsqueDialog(
          icon: LucideIcons.globe,
          title: s.get('gr_compat'),
          width: 580,
          scrollTitle: true,
          content: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(s.get('gr_no_direct')),
              _small,
              if (first) HintText(s.get('gr_opt_in')),
              for (final kind in <FilterType?>[
                FilterType.full,
                FilterType.lite,
                null,
              ])
                ListTile(
                  key: ValueKey('dns-preset-${kind?.name ?? 'off'}'),
                  selected: selected == kind,
                  leading: Icon(
                    selected == kind
                        ? LucideIcons.circleCheck
                        : LucideIcons.circle,
                  ),
                  title: Text(
                    kind == null ? s.get('off') : _filterName(s, kind),
                  ),
                  subtitle: kind == null
                      ? null
                      : Text(
                          s.get(
                            kind == FilterType.full
                                ? 'gr_full_hint'
                                : 'gr_lite_hint',
                          ),
                        ),
                  onTap: () => change(() => selected = kind),
                ),
              if (selected != null) ...[
                Text(
                  selected!.url!,
                  textDirection: TextDirection.ltr,
                  style: Theme.of(ctx).textTheme.bodySmall,
                ),
                _small,
                HintText(s.get('gr_auto')),
              ],
              if (!first) ...[
                _gap,
                for (final kind in [FilterType.private, FilterType.special])
                  SwitchListTile(
                    key: ValueKey('dns-${kind.name}'),
                    title: Text(_filterName(s, kind)),
                    subtitle: Text(
                      s.get(
                        kind == FilterType.private
                            ? 'gr_private'
                            : 'gr_special',
                      ),
                    ),
                    value: chosen.filters.any(
                      (f) => f.kind == kind && f.enabled,
                    ),
                    onChanged: (v) => toggle(kind, v),
                  ),
              ],
            ],
          ),
          actions: [
            _cancel(ctx, s),
            if (first)
              TextButton(
                key: const ValueKey('dns-skip'),
                onPressed: () => Navigator.pop(ctx, options),
                child: Text(s.get('gr_skip')),
              ),
            FilledButton(
              key: const ValueKey('dns-preset-continue'),
              onPressed: () =>
                  Navigator.pop(ctx, _chooseGeneral(chosen, selected, s)),
              child: Text(s.get('continue')),
            ),
          ],
        );
      },
    ),
  );
}

extension _Compatibility on _GroupRoutingScreenState {
  Future<void> _toggleRouting(bool enabled) async {
    var next = plan.copyWith(enabled: enabled);
    if (_v2 &&
        enabled &&
        !_setupChosen &&
        !_savedPlan.enabled &&
        !plan.realIp &&
        !plan.extras.filters.any((f) => f.kind.general)) {
      try {
        final result = await app.groupCommand({'op': 'setup'});
        if (!mounted || _stale || plan.enabled) return;
        if (result['version'] != 2) {
          _tell(context, s.get('cc_upgrade'));
          return;
        }
        if (result['recommend_full'] == true) {
          final selected = await _filterDialog(
            context,
            s,
            plan.extras,
            first: true,
          );
          if (!mounted || selected == null || _stale) return;
          next = next.copyWith(options: selected);
          _setupChosen = true;
        }
      } on Object catch (e) {
        if (mounted) _tell(context, _failure(s, e));
        return;
      }
    }
    _change(next);
  }

  Future<void> _configureDns() async {
    final result = await _filterDialog(context, s, plan.extras);
    if (!mounted || result == null) return;
    _setupChosen = true;
    _options(result);
  }

  Future<void> _manualDns() async {
    final result = await _page<List<DnsException>>(
      context,
      _ManualDns(app: app, plan: plan),
    );
    if (mounted && result != null) {
      _options(plan.extras.copyWith(dnsRules: result));
    }
  }

  List<Widget> _dnsRows() => [
    LinkRow(
      icon: LucideIcons.listFilter,
      title: s.get('gr_compat'),
      subtitle: _dnsSummary(plan, s),
      onTap: _configureDns,
    ),
    LinkRow(
      icon: LucideIcons.pencil,
      title: s.get('gr_hand_dns'),
      value: '${plan.extras.dnsRules.length}',
      onTap: _manualDns,
    ),
    for (final f in plan.extras.filters)
      LinkRow(
        icon: f.kind.addressOnly ? LucideIcons.network : LucideIcons.globe,
        title: f.name,
        subtitle: [
          if (!f.enabled || plan.realIp && !f.kind.addressOnly)
            s.get('off')
          else if (f.pending)
            s.get('gr_pending')
          else
            'MRS · ${_digest(f.source?.digest)}',
          if (f.kind.addressOnly) s.get('gr_special'),
          ?_live.checked[f.source?.subscriptionId ?? f.id],
        ].join(' · '),
        onTap: () => _subscriptions(f.id),
      ),
  ];
}

class _ManualDns extends StatefulWidget {
  const _ManualDns({required this.app, required this.plan});
  final AppController app;
  final GroupRoutingPlan plan;
  @override
  State<_ManualDns> createState() => _ManualDnsState();
}

class _ManualDnsState extends State<_ManualDns> {
  final _field = TextEditingController();
  late var rules = [...widget.plan.extras.dnsRules];
  var kind = TargetType.exact;
  var answer = DnsAnswer.real;
  bool busy = false;
  String? error;
  AppStrings get s => widget.app.strings;
  @override
  void dispose() {
    _field.dispose();
    super.dispose();
  }

  Future<void> _add() async {
    if (busy) return;
    setState(() {
      busy = true;
      error = null;
    });
    try {
      final data = await widget.app.groupCommand({
        'op': 'convert',
        'mode': kind.name,
        'text': _field.text,
      });
      if (!mounted) return;
      final rows = _records(data['rows']);
      if (data['ready'] != true || rows.length != 1) {
        setState(() => error = s.get('gr_invalid_line'));
        return;
      }
      final value = rows.single['value'] as String;
      if (rules.any((r) => r.value == value && r.kind == kind) ||
          kind == TargetType.suffix &&
              widget.plan.realIpDomains.contains(value)) {
        setState(() => error = s.get('routing_conflict'));
        return;
      }
      setState(() {
        rules.add(DnsException(kind, value, answer));
        _field.clear();
      });
    } on Object catch (e) {
      if (mounted) setState(() => error = _failure(s, e));
    } finally {
      if (mounted) setState(() => busy = false);
    }
  }

  @override
  Widget build(BuildContext context) => UnsavedChangesGuard(
    strings: s,
    saving: busy,
    dirty:
        !listEquals(rules, widget.plan.extras.dnsRules) ||
        _field.text.isNotEmpty,
    child: SubPage(
      contentWidth: 720,
      title: s.get('gr_hand_dns'),
      backLabel: s.get('back'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          HintText(s.get('gr_no_direct')),
          _gap,
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final t in [TargetType.exact, TargetType.suffix])
                ChoiceChip(
                  label: Text(_targetLabel(s, t)),
                  selected: kind == t,
                  onSelected: busy ? null : (_) => setState(() => kind = t),
                ),
            ],
          ),
          _small,
          tvTextField(
            controller: _field,
            textDirection: TextDirection.ltr,
            enableSuggestions: false,
            autocorrect: false,
            decoration: InputDecoration(
              labelText: s.get('gr_domain'),
              errorText: error,
              errorMaxLines: 6,
            ),
            onChanged: (_) => setState(() => error = null),
          ),
          _small,
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final t in DnsAnswer.values)
                ChoiceChip(
                  label: Text(_dnsLabel(s, t)),
                  selected: answer == t,
                  onSelected: busy ? null : (_) => setState(() => answer = t),
                ),
            ],
          ),
          _small,
          OutlinedButton.icon(
            onPressed: busy || _field.text.trim().isEmpty || rules.length >= 128
                ? null
                : _add,
            icon: const Icon(LucideIcons.plus),
            label: Text(s.get('routing_add')),
          ),
          for (final r in rules)
            ListTile(
              title: Text(r.value, textDirection: TextDirection.ltr),
              subtitle: Text(
                '${_targetLabel(s, r.kind)} · ${_dnsLabel(s, r.answer)}',
              ),
              trailing: IconButton(
                icon: const Icon(LucideIcons.trash2),
                tooltip: s.get('delete'),
                onPressed: () => setState(() => rules.remove(r)),
              ),
            ),
          _gap,
          FilledButton(
            onPressed: busy || _field.text.trim().isNotEmpty
                ? null
                : () => Navigator.pop(context, rules),
            child: Text(s.get('continue')),
          ),
        ],
      ),
    ),
  );
}
