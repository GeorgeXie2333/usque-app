part of '../group_routing_screen.dart';

class _UpdatesEntry {
  const _UpdatesEntry(
    this.id,
    this.name,
    this.source, {
    this.filter,
    this.address = false,
  });
  final String id, name;
  final RuleSource? source;
  final CompatibilityList? filter;
  final bool address;
}

Iterable<_UpdatesEntry> _sources(GroupRoutingPlan plan) sync* {
  for (final b in plan.bindings.where((b) => b.source.subscriptionId != null)) {
    yield _UpdatesEntry(b.id, b.name, b.source, address: plan.ips.contains(b));
  }
  for (final f in plan.extras.filters) {
    yield _UpdatesEntry(
      f.id,
      f.name,
      f.source,
      filter: f,
      address: f.kind.addressOnly,
    );
  }
}

GroupRoutingPlan _refreshSources(
  GroupRoutingPlan plan,
  String id,
  Map<String, Object?> reply,
) {
  if (reply['revision'] != null && reply['revision'] != plan.revision) {
    throw const EngineException('GROUP_ROUTING_CHANGED', 'Revision changed');
  }
  final bundle = plan.extras.bundle(id);
  final entries = _records(reply['members']);
  final sources = entries.isEmpty
      ? {id: RuleSource.fromMap(reply['source'] as Map)}
      : {
          for (final member in entries)
            member['id'] as String: RuleSource.fromMap(member['source'] as Map),
        };
  final expected = bundle?.members ?? [id];
  if (sources.length != expected.length ||
      !expected.every(sources.containsKey)) {
    throw const EngineException(
      'GROUP_ROUTING_CHANGED',
      'Subscription set changed',
    );
  }
  for (final entry in _sources(plan).where((e) => sources.containsKey(e.id))) {
    final source = sources[entry.id]!;
    if (source.subscriptionId != (entry.source?.subscriptionId ?? entry.id) ||
        source.geoip != entry.source?.geoip) {
      throw const EngineException('MRS_TYPE_CHANGED', 'Subscription changed');
    }
  }
  return plan.applySources(sources);
}

String _date(Object? seconds) {
  if (seconds is! int || seconds <= 0 || seconds > 253402300799) return '—';
  return DateTime.fromMillisecondsSinceEpoch(
    seconds * 1000,
  ).toLocal().toString().split('.').first;
}

extension _Subscriptions on _GroupRoutingScreenState {
  Future<void> _subscriptions([String? focus]) async {
    final next = await _page<GroupRoutingPlan>(
      context,
      _Updates(
        app: app,
        plan: plan,
        saved: _savedPlan,
        live: _live,
        focus: focus,
      ),
    );
    if (!mounted || next == null) return;
    final current = app.activeProfile.groupRouting;
    if (app.activeProfileId == _account &&
        current?.revision == next.revision &&
        current != null &&
        current.revision > _savedPlan.revision) {
      _savedPlan = current;
    }
    _change(next);
    unawaited(_reload());
  }
}

class _Updates extends StatefulWidget {
  const _Updates({
    required this.app,
    required this.plan,
    required this.saved,
    required this.live,
    this.focus,
  });
  final AppController app;
  final GroupRoutingPlan plan;
  final GroupRoutingPlan saved;
  final _Observation live;
  final String? focus;
  @override
  State<_Updates> createState() => _UpdatesState();
}

class _UpdatesState extends State<_Updates> {
  late GroupRoutingPlan plan = widget.plan;
  late GroupRoutingPlan base = widget.saved;
  late GroupRoutingPlan initial = widget.plan;
  Timer? poll;
  late _Observation live = widget.live;
  late final account = widget.app.activeProfileId;
  String? error;
  bool busy = false;
  AppStrings get s => widget.app.strings;
  List<_UpdatesEntry> get items => _sources(plan).toList();
  bool get stale =>
      widget.app.activeProfileId != account ||
      (widget.app.activeProfile.groupRouting?.revision ?? 0) != plan.revision ||
      (live.savedRevision != null && live.savedRevision != plan.revision);

  @override
  void initState() {
    super.initState();
    poll = Timer(Duration.zero, _observe);
  }

  @override
  void dispose() {
    poll?.cancel();
    super.dispose();
  }

  Future<void> _observe() async {
    if (!mounted || account != widget.app.activeProfileId) return;
    if (!busy &&
        widget.app.routingStatusVisible &&
        ModalRoute.of(context)?.isCurrent != false) {
      final status = await _readObservation(widget.app);
      if (!mounted || account != widget.app.activeProfileId) return;
      if (!busy &&
          ModalRoute.of(context)?.isCurrent != false &&
          status.version == 2) {
        final current = widget.app.activeProfile.groupRouting;
        setState(() {
          live = status;
          if (current != null && current.revision > base.revision) {
            final start = initial.rebaseDownloads(base: base, latest: current);
            final draft = plan.rebaseDownloads(base: base, latest: current);
            if (start != null && draft != null) {
              base = current;
              initial = start;
              plan = draft;
            }
          }
        });
      }
    }
    poll = Timer(const Duration(seconds: 4), _observe);
  }

  void _change(RoutingOptions options) => setState(() {
    plan = plan.copyWith(options: options);
    error = null;
  });
  Future<void> _fetch(_UpdatesEntry entry, String op) async {
    if (busy || stale) return;
    setState(() {
      busy = true;
      error = null;
    });
    try {
      final result = await widget.app.groupCommand({'op': op, 'id': entry.id});
      if (!mounted || stale) return;
      final before = plan;
      final updated = _refreshSources(plan, entry.id, result);
      final status = await _readObservation(widget.app);
      if (!mounted || stale) return;
      setState(() {
        plan = updated;
        live = status;
      });
      _tell(context, s.get(updated == before ? 'gr_current' : 'gr_planned'));
    } on Object catch (e) {
      if (mounted) setState(() => error = _failure(s, e));
    } finally {
      if (mounted) setState(() => busy = false);
    }
  }

  Future<void> _bundle() async {
    final available = items
        .where((e) => e.filter == null && plan.extras.bundle(e.id) == null)
        .toList();
    final selected = <String>{};
    final accepted = await showDialog<bool>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, change) => UsqueDialog(
          icon: LucideIcons.link,
          title: s.get('gr_pair'),
          width: 560,
          scrollTitle: true,
          content: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              HintText(s.get('gr_pair_hint')),
              for (final item in available)
                CheckboxListTile(
                  title: Text(item.name),
                  subtitle: Text(item.address ? 'IP' : s.get('gr_domains')),
                  value: selected.contains(item.id),
                  onChanged: (v) => change(() {
                    if (v == true) {
                      selected.add(item.id);
                    } else {
                      selected.remove(item.id);
                    }
                  }),
                ),
            ],
          ),
          actions: [
            _cancel(ctx, s),
            FilledButton(
              onPressed: selected.length >= 2 && selected.length <= 8
                  ? () => Navigator.pop(ctx, true)
                  : null,
              child: Text(s.get('continue')),
            ),
          ],
        ),
      ),
    );
    if (!mounted || accepted != true) return;
    final name = await _text(
      context,
      s,
      s.get('gr_pair'),
      value: available.firstWhere((e) => selected.contains(e.id)).name,
    );
    if (!mounted || name == null) return;
    _change(
      plan.extras.copyWith(
        bundles: [
          ...plan.extras.bundles,
          RoutingLink(
            id: newOperationUuid(),
            name: name,
            members: selected.toList(),
          ),
        ],
      ),
    );
  }

  // The queue describes the saved job. A linked check counts every member,
  // so its history must not follow a file into a different job in the draft.
  Map<Object?, Object?>? _check(_UpdatesEntry item) {
    final check = live.checks[item.id];
    final link = plan.extras.bundle(item.id);
    final saved = base.extras.bundle(item.id);
    if (check == null ||
        saved?.id != link?.id ||
        !listEquals(saved?.members, link?.members)) {
      return null;
    }
    final source = item.filter?.kind.url != null
        ? item.id
        : item.source?.subscriptionId;
    if (check['id'] != source ||
        (check['batch'] != null && check['batch'] != (link?.id ?? source))) {
      return null;
    }
    return check;
  }

  bool _paused(GroupRoutingPlan current, String id) =>
      (current.extras.bundle(id)?.members ?? [id]).any(
        current.extras.pausedUpdates.contains,
      );

  bool _waiting(String id, Map<Object?, Object?>? check) {
    // A fresh poll can still report the previous pause until Apply.
    return _paused(plan, id) ||
        (!_paused(base, id) && check?['active'] == false);
  }

  Future<void> _open(_UpdatesEntry entry) async {
    final source = entry.source;
    final filter = entry.filter;
    final bundle = plan.extras.bundle(entry.id);
    final groupIds = bundle?.members ?? [entry.id];
    final paused = _paused(plan, entry.id);
    final original = widget.app.activeProfile.groupRouting;
    final authorized =
        original != null &&
        _sources(original).any((v) => v.id == entry.id) &&
        listEquals(original.extras.bundle(entry.id)?.members, bundle?.members);
    final remote = filter?.online ?? true;
    final status = _check(entry);
    final checking = !_inactive(entry) && !_waiting(entry.id, status);
    final count = status?['count'] as int?;
    final previous = status?['previous_count'] as int?;
    final action = await showDialog<String>(
      context: context,
      builder: (ctx) => UsqueDialog(
        icon: LucideIcons.refreshCw,
        title: entry.name,
        width: 560,
        scrollTitle: true,
        subtitle: [
          if (bundle != null) bundle.name,
          if (entry.address) 'IP' else s.get('gr_domains'),
          if (filter != null) s.get(entry.address ? 'gr_special' : 'gr_compat'),
          if (remote && checking) s.get('gr_auto'),
        ].join(' · '),
        content: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (filter != null)
              HintText(
                s.get(entry.address ? 'gr_private_ip_hint' : 'gr_no_direct'),
              ),
            if (filter?.kind.url case final String url)
              Text(
                url,
                textDirection: TextDirection.ltr,
                style: Theme.of(ctx).textTheme.bodySmall,
              ),
            if (source?.geoip case final String key)
              Text('Loyalsoldier/geoip · $key'),
            if (source?.digest case final d?)
              SelectableText('SHA-256 · $d', textDirection: TextDirection.ltr),
            if (source?.previous != null)
              Text('${s.get('gr_previous')} · ${_digest(source?.previous)}'),
            if (status != null) ...[
              Text("${s.get('gr_last')} · ${_date(status['success'])}"),
              if (count != null && count > 0)
                Text(
                  [
                    bundle == null ? 'MRS' : s.get('gr_linked_total'),
                    previous != null && previous > 0 && previous != count
                        ? '$previous → $count'
                        : '$count',
                  ].join(' · '),
                ),
              if (checking &&
                  status['active'] != false &&
                  (status['next'] as int? ?? 0) > 0)
                Text("${s.get('gr_next')} · ${_date(status['next'])}"),
            ],
            if (bundle != null) ...[
              _small,
              Text(groupIds.map((id) => _reference(plan, id)).join(' + ')),
              HintText(s.get('gr_pair_hint')),
            ],
            if (remote)
              SwitchListTile(
                title: Text(s.get('gr_auto')),
                subtitle: Text(s.get('gr_pause_update')),
                value: !paused,
                onChanged: (_) => Navigator.pop(ctx, 'pause'),
              ),
            if (remote && authorized)
              _dialogLink(
                icon: LucideIcons.refreshCw,
                title: s.get('gr_refresh'),
                onTap: () => Navigator.pop(ctx, 'refresh'),
              ),
            if (authorized &&
                groupIds.every(
                  (id) =>
                      items
                          .where((i) => i.id == id)
                          .firstOrNull
                          ?.source
                          ?.previous !=
                      null,
                ))
              _dialogLink(
                icon: LucideIcons.history,
                title: s.get('gr_previous'),
                onTap: () => Navigator.pop(ctx, 'rollback'),
              ),
            if (groupIds.any(
              (id) =>
                  items.where((i) => i.id == id).firstOrNull?.source?.skipped !=
                  null,
            ))
              _dialogLink(
                icon: LucideIcons.rotateCcw,
                title: s.get('gr_unskip'),
                onTap: () => Navigator.pop(ctx, 'unskip'),
              ),
            if (bundle != null)
              _dialogLink(
                icon: LucideIcons.unlink,
                title: s.get('gr_detach'),
                onTap: () => Navigator.pop(ctx, 'unlink'),
              ),
            if (filter != null)
              _dialogLink(
                icon: LucideIcons.trash2,
                title: s.get('delete'),
                onTap: () => Navigator.pop(ctx, 'delete'),
              ),
          ],
        ),
        actions: [_cancel(ctx, s)],
      ),
    );
    if (!mounted || action == null) return;
    final opt = plan.extras;
    switch (action) {
      case 'refresh':
      case 'rollback':
        await _fetch(entry, action);
      case 'unskip':
        setState(
          () => plan = plan.applySources({
            for (final member in items)
              if (groupIds.contains(member.id) &&
                  member.source?.skipped != null)
                member.id: RuleSource.fromMap(
                  member.source!.toMap()..remove('skipped'),
                ),
          }),
        );
      case 'pause':
        _change(
          opt.copyWith(
            pausedUpdates: [
              for (final id in opt.pausedUpdates)
                if (!groupIds.contains(id)) id,
              if (!paused) ...groupIds,
            ],
          ),
        );
      case 'unlink':
        _change(
          opt.copyWith(bundles: opt.bundles.where((b) => b != bundle).toList()),
        );
      case 'delete':
        if (await _confirmRemove(context, s, entry.name) && mounted) {
          _change(
            opt.copyWith(
              filters: opt.filters.where((f) => f.id != entry.id).toList(),
            ),
          );
        }
    }
  }

  bool _inactive(_UpdatesEntry item) {
    if (!plan.enabled) return true;
    final filter = item.filter;
    if (filter != null) return !filter.enabled || plan.realIp && !item.address;
    final binding = plan.bindings.where((b) => b.id == item.id).firstOrNull;
    return binding == null ||
        !binding.enabled ||
        plan.group(binding.group)?.enabled != true ||
        plan.extras.pausedGroups.contains(binding.group);
  }

  String _state(_UpdatesEntry item) {
    final pauseChanged = _paused(base, item.id) != _paused(plan, item.id);
    final check = _check(item);
    final saved = live.savedRevision;
    final running = live.revision;
    final remote = item.filter?.online ?? true;
    final original = _sources(base).where((v) => v.id == item.id).firstOrNull;
    final changed =
        original == null ||
        !mapEquals(original.source?.toMap(), item.source?.toMap()) ||
        pauseChanged ||
        !listEquals(
          base.extras.bundle(item.id)?.members,
          plan.extras.bundle(item.id)?.members,
        );
    final inactive = _inactive(item);
    final waiting = remote && _waiting(item.id, check);
    final result = inactive || waiting ? null : check?['result'];
    return [
      if (plan.extras.bundle(item.id) case final link?) link.name,
      if (inactive)
        s.get('off')
      else if (waiting)
        "${s.get('gr_auto')} · ${s.get('gr_paused')}"
      else if (remote && pauseChanged)
        s.get('gr_auto')
      else if (!live.protected && remote)
        s.get('gr_protected'),
      if (!inactive && item.filter?.pending == true)
        s.get('gr_pending')
      else if (changed)
        s.get('gr_planned')
      else if (!inactive &&
          running != null &&
          running == saved &&
          live.admitted)
        s.get('gr_running')
      else if (saved != null)
        s.get('gr_saved'),
      if (result == 'downloaded')
        s.get('gr_staged')
      else if (result == 'skipped')
        s.get('gr_skipped')
      else if (result != null &&
          !const {'current', 'saved', 'queued'}.contains(result)) ...[
        _failureCode(s, result),
        if (item.source != null) s.get('gr_no_update'),
      ],
      if (item.source?.digest != null) _digest(item.source?.digest),
    ].join(' · ');
  }

  @override
  Widget build(BuildContext context) {
    final rows = items;
    final focused = rows.where((v) => v.id == widget.focus).firstOrNull;
    if (focused != null) {
      rows.remove(focused);
      rows.insert(0, focused);
    }
    final version = [
      if (live.savedRevision != null)
        "${s.get('gr_saved')} #${live.savedRevision}",
      if (live.admitted && live.revision != null)
        "${s.get('gr_running')} #${live.revision}"
      else if (widget.app.snapshot.phase == ConnectionPhase.disconnected)
        s.get('disconnected')
      else
        s.get('diag_status_pending'),
    ].join(' · ');
    return UnsavedChangesGuard(
      strings: s,
      dirty: plan != initial,
      saving: busy,
      child: SubPage(
        title: s.get('gr_updates'),
        contentWidth: 780,
        backLabel: s.get('back'),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (rows.any((e) => e.filter == null))
              HintText("${s.get('gr_rules')} · ${s.get('gr_trust')}"),
            if (rows.any((e) => e.filter != null && !e.address))
              HintText("${s.get('gr_compat')} · ${s.get('gr_no_direct')}"),
            if (rows.any((e) => e.filter != null && e.address))
              HintText(
                "${s.get('gr_special')} · ${s.get('gr_private_ip_hint')}",
              ),
            _gap,
            if (busy) const LinearProgressIndicator(),
            if (stale || error != null)
              WarningBanner(
                title: s.get('gr_updates'),
                message: stale ? s.get('gr_outdated') : error!,
              ),
            if (rows.isEmpty) HintText(s.get('gr_subscribe')),
            if (rows.isNotEmpty)
              ContentGroup(
                title: s.get('gr_updates'),
                hint: version,
                children: [
                  for (final item in rows)
                    LinkRow(
                      key: ValueKey('update-${item.id}'),
                      icon: item.address
                          ? LucideIcons.network
                          : LucideIcons.globe,
                      title: item.name,
                      subtitle: _state(item),
                      onTap: busy || stale ? null : () => _open(item),
                    ),
                ],
              ),
            if (rows
                    .where(
                      (e) =>
                          e.filter == null && plan.extras.bundle(e.id) == null,
                    )
                    .length >=
                2)
              LinkRow(
                key: const ValueKey('bundle-subscriptions'),
                icon: LucideIcons.link,
                title: s.get('gr_pair'),
                subtitle: s.get('gr_pair_hint'),
                onTap: busy || stale ? null : _bundle,
              ),
            _gap,
            FilledButton(
              onPressed: busy || stale
                  ? null
                  : () => Navigator.pop(context, plan),
              child: Text(s.get('continue')),
            ),
          ],
        ),
      ),
    );
  }
}

Future<bool> _confirmRemove(
  BuildContext context,
  AppStrings s,
  String name,
) async =>
    await showDialog<bool>(
      context: context,
      builder: (ctx) => UsqueDialog(
        icon: LucideIcons.trash2,
        danger: true,
        title: name,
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
    ) ??
    false;
