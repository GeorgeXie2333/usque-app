part of '../group_routing_screen.dart';

const _homeId = '00000000-0000-0000-0000-000000000000';

// The connection phase describes Home. An admitted group can already be
// serving traffic while Home is still locating a helper or reconnecting.
bool _observeSession(EngineSnapshot snapshot) =>
    snapshot.isConnected ||
    snapshot.phase == ConnectionPhase.connectingH2 ||
    snapshot.phase == ConnectionPhase.connectingH3 ||
    snapshot.phase == ConnectionPhase.reconnecting;

class _Observation {
  const _Observation({
    this.byId = const {},
    this.checked = const {},
    this.admitted = false,
    this.revision,
  });
  final Map<String, Map<Object?, Object?>> byId;
  final Map<String, String> checked;
  final bool admitted;
  final int? revision;

  bool ready(String id) => const {
    'ready',
    'using_backup',
    'waiting_for_idle',
  }.contains(byId[id]?['stage']);

  String describe(RoutingGroup g, AppStrings s, Map<String, String> names) {
    final state = byId[g.id];
    if (!g.enabled) return s.get('off');
    if (state == null) return s.get('diag_status_pending');
    final backup = state['backup'] as int?;
    final observed = <String, List<String>>{};
    for (final family in [4, 6]) {
      final code = state['ipv${family}_country'];
      if (code is String && code != g.primary.country) {
        (observed[code] ??= []).add('IPv$family');
      }
    }
    final stage = switch (state['stage']) {
      'ready' => admitted ? 'ready' : 'gr_prepared',
      'connecting' => 'connecting',
      'verifying' => 'gr_verifying',
      'using_backup' => 'gr_failover',
      'waiting_for_idle' => 'gr_idle',
      'mismatch' => 'gr_mismatch',
      'unverified' => 'exit_unconfirmed',
      'udp_required' => 'gr_paused',
      'unavailable' => 'gr_missing',
      'disabled' => 'off',
      'blocked' when g.primary.kind == GroupExitKind.reject => 'gr_block',
      _ => 'gr_paused',
    };
    return [
      s.get(stage).replaceAll('{country}', s.countryName(g.primary.country)),
      if (backup != null && backup > 0 && backup <= g.backups.length)
        '#$backup · ${_exitName(s, g.backups[backup - 1], names)}',
      for (final family in [4, 6])
        if (state['ipv${family}_verified'] == true &&
            !observed.containsKey(state['ipv${family}_country']))
          'IPv$family',
      if (observed.isNotEmpty)
        for (final item in observed.entries)
          [
            s.get('gr_measured'),
            item.value.join('/'),
            s.countryName(item.key),
            if (g.primary.country != null) s.get('gr_paused'),
          ].join(' · ')
      else if (ready(g.id) &&
          (g.primary.chain != null || g.primary.gate != null) &&
          state['ipv4_verified'] != true &&
          state['ipv6_verified'] != true)
        s.get('exit_unconfirmed'),
      if (g.requireUdp || state['udp_state'] == 'unsupported')
        switch (state['udp_state']) {
          'verified' => s.get('gr_udp_ok'),
          'unsupported' => s.get('gr_udp_no'),
          'accepted' => s.get('gr_udp_accepted'),
          _ => 'UDP · ${s.get('diag_status_pending')}',
        },
    ].join(' · ');
  }
}

Future<_Observation> _readObservation(AppController app) async {
  try {
    final status = await app.groupCommand({'op': 'status'});
    final groups = (status['groups'] as List? ?? const [])
        .whereType<Map<Object?, Object?>>();
    final checks = (status['checked'] as List? ?? const [])
        .whereType<Map<Object?, Object?>>();
    return _Observation(
      admitted: status['admitted'] == true,
      revision: status['revision'] as int?,
      byId: {for (final item in groups) item['id'] as String: item},
      checked: {
        for (final item in checks)
          item['id'] as String: [
            if (item['timestamp'] case final int seconds)
              DateTime.fromMillisecondsSinceEpoch(
                seconds * 1000,
              ).toLocal().toString().split('.').first,
            if (!const {'current', 'downloaded'}.contains(item['result'])) ...[
              _failureCode(app.strings, item['result']),
              app.strings.get('gr_no_update'),
            ],
          ].join(' · '),
      },
    );
  } on Object {
    return const _Observation();
  }
}

class GroupRoutingShortcut extends StatelessWidget {
  const GroupRoutingShortcut({required this.controller, super.key});
  final AppController controller;
  @override
  Widget build(BuildContext context) => ControllerSelector(
    controller: controller,
    selector: (app) => (
      app.supportsGroups,
      app.activeProfile.groupRouting,
      _observeSession(app.snapshot),
      app.section == AppSection.home && app.routingStatusVisible,
      app.activeProfileId,
      app.correctedRegions,
    ),
    builder: (context, state) {
      if (!state.$1) return const SizedBox.shrink();
      return Padding(
        padding: const EdgeInsets.only(top: UsqueSpace.s),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (state.$6.isNotEmpty) ...[
              WarningBanner(
                key: const ValueKey('group-migration-notice'),
                title: controller.strings.get('geo_direct'),
                message: controller.strings
                    .get('gr_migrated')
                    .replaceAll(
                      '{regions}',
                      state.$6.map(controller.strings.countryName).join(' · '),
                    ),
                onDismiss: controller.dismissRegionCorrection,
              ),
              _small,
            ],
            Panel(
              padding: EdgeInsets.zero,
              child: _QuickEntry(
                key: ValueKey((state.$5, state.$2?.revision)),
                app: controller,
                plan: state.$2 ?? const GroupRoutingPlan(),
                visible: state.$4,
                connected: state.$3,
              ),
            ),
          ],
        ),
      );
    },
  );
}

class _QuickEntry extends StatefulWidget {
  const _QuickEntry({
    super.key,
    required this.app,
    required this.plan,
    required this.visible,
    required this.connected,
  });
  final AppController app;
  final GroupRoutingPlan plan;
  final bool visible, connected;
  @override
  State<_QuickEntry> createState() => _QuickEntryState();
}

class _QuickEntryState extends State<_QuickEntry> {
  Timer? _timer;
  _Observation _status = const _Observation();
  AppController get app => widget.app;
  AppStrings get s => app.strings;

  @override
  void initState() {
    super.initState();
    _schedule();
  }

  @override
  void didUpdateWidget(_QuickEntry old) {
    super.didUpdateWidget(old);
    if (widget.connected != old.connected) _status = const _Observation();
    if (widget.visible != old.visible || widget.connected != old.connected) {
      _schedule();
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  void _schedule() {
    _timer?.cancel();
    if (!widget.visible ||
        !widget.plan.enabled ||
        (!widget.plan.preconnect && !widget.connected)) {
      return;
    }
    _timer = Timer(Duration.zero, _poll);
  }

  Future<void> _poll() async {
    if (!mounted || !widget.visible) return;
    final route = ModalRoute.of(context);
    if (!app.routingStatusVisible || route?.isCurrent == false) {
      _timer = Timer(const Duration(seconds: 4), _poll);
      return;
    }
    final connected = widget.connected;
    final state = await _readObservation(app);
    if (!mounted || !widget.visible || connected != widget.connected) return;
    setState(() => _status = state);
    _timer = Timer(const Duration(seconds: 4), _poll);
  }

  @override
  Widget build(BuildContext context) {
    final groups = widget.plan.groups.where(
      (g) => g.enabled && g.primary.kind != GroupExitKind.reject,
    );
    final current = _status.revision == widget.plan.revision;
    final ready = current ? groups.where((g) => _status.ready(g.id)).length : 0;
    final count = groups.length;
    final waiting = groups.any(
      (group) => const {
        'connecting',
        'verifying',
      }.contains(_status.byId[group.id]?['stage']),
    );
    final stage = ready == 0
        ? (waiting ? 'gr_verifying' : 'gr_missing')
        : widget.connected && _status.admitted
        ? 'ready'
        : 'gr_prepared';
    final summary = !widget.plan.enabled
        ? s.get('off')
        : groups.isEmpty
        ? s.get(
            widget.plan.groups.any((g) => g.enabled) ? 'gr_block' : 'gr_new',
          )
        : !widget.connected && !widget.plan.preconnect
        ? s.get('disconnected')
        : !current
        ? s.get(widget.connected ? 'diag_status_pending' : 'disconnected')
        : '$ready/$count · ${s.get(stage)}';
    return LinkRow(
      key: const ValueKey('group-home'),
      icon: LucideIcons.route,
      title: s.get('gr_shortcut'),
      value: summary,
      onTap: () => _open(context),
    );
  }

  Future<void> _open(BuildContext context) async {
    final profile = app.activeProfile;
    final plan = widget.plan;
    if (!plan.enabled || plan.groups.isEmpty) {
      await _page<void>(context, GroupRoutingScreen(controller: app));
      return;
    }
    final names = await _profileNames(app);
    if (!mounted || !context.mounted) return;
    final controller = app;
    final strings = s;
    final id = await showDialog<String>(
      context: context,
      builder: (ctx) => UsqueDialog(
        icon: LucideIcons.route,
        title: strings.get('gr_shortcut'),
        width: 560,
        content: _GroupChoices(
          app: controller,
          plan: plan,
          names: names,
          initial: _status,
          account: profile.id,
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(ctx),
            child: Text(strings.get('close')),
          ),
          FilledButton.tonal(
            onPressed: () => Navigator.pop(ctx, ''),
            child: Text(strings.get('gr_title')),
          ),
        ],
      ),
    );
    if (id == null || !mounted || !context.mounted) return;
    if (id.isEmpty) {
      await _page<void>(context, GroupRoutingScreen(controller: app));
      return;
    }
    final group = plan.group(id);
    if (group == null) return;
    final target = await pickGroupExit(
      context,
      app,
      current: group.primary,
      immediate: true,
    );
    if (target == null || !mounted || !context.mounted) return;
    if (profile.id != app.activeProfileId ||
        plan != app.activeProfile.groupRouting ||
        app.networkShortcutsLocked) {
      _tell(context, s.get('gr_outdated'));
      return;
    }
    final next = plan.replace(group.updated(primary: target));
    final ok = await app.saveGroups(next);
    if (context.mounted && !ok) _tell(context, s.get('changes_failed'));
  }
}

/// Keep this dialog current even when a connection state change replaces
/// the home shortcut that launched it.
class _GroupChoices extends StatefulWidget {
  const _GroupChoices({
    required this.app,
    required this.plan,
    required this.names,
    required this.initial,
    required this.account,
  });
  final AppController app;
  final GroupRoutingPlan plan;
  final Map<String, String> names;
  final _Observation initial;
  final String account;
  @override
  State<_GroupChoices> createState() => _GroupChoicesState();
}

class _GroupChoicesState extends State<_GroupChoices> {
  Timer? _timer;
  late _Observation _status = widget.initial;

  @override
  void initState() {
    super.initState();
    _timer = Timer(Duration.zero, _poll);
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  Future<void> _poll() async {
    if (!mounted) return;
    final app = widget.app;
    if (app.routingStatusVisible &&
        ModalRoute.of(context)?.isCurrent != false &&
        (widget.plan.preconnect || _observeSession(app.snapshot))) {
      final status = await _readObservation(app);
      if (!mounted) return;
      setState(() => _status = status);
    }
    _timer = Timer(const Duration(seconds: 3), _poll);
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: widget.app,
    builder: (ctx, _) {
      final s = widget.app.strings;
      final plan = widget.plan;
      final names = widget.names;
      if (widget.account != widget.app.activeProfileId ||
          plan.revision != widget.app.activeProfile.groupRouting?.revision) {
        return Text(s.get('gr_outdated'));
      }
      final active = _observeSession(widget.app.snapshot) || plan.preconnect;
      final home = RoutingGroup(
        id: _homeId,
        name: s.get('region_home_default'),
        primary: const GroupExit.home(),
      );
      return Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (active &&
              _status.revision == plan.revision &&
              _status.byId.containsKey(_homeId))
            ListTile(
              key: const ValueKey('group-home-status'),
              leading: const Icon(LucideIcons.house),
              title: Text(home.name),
              subtitle: Text(_status.describe(home, s, names)),
            ),
          for (final group in plan.groups)
            ListTile(
              key: ValueKey('quick-${group.id}'),
              leading: _exitIcon(group.primary),
              title: Text(group.name),
              subtitle: Text(
                [
                  _exitName(s, group.primary, names),
                  if (!group.enabled)
                    s.get('off')
                  else if (group.primary.kind != GroupExitKind.reject)
                    if (!active)
                      s.get('disconnected')
                    else if (_status.revision == plan.revision)
                      _status.describe(group, s, names)
                    else
                      s.get('diag_status_pending'),
                ].join('\n'),
              ),
              enabled: group.enabled,
              trailing: const Icon(LucideIcons.chevronRight),
              onTap: group.enabled ? () => Navigator.pop(ctx, group.id) : null,
            ),
        ],
      );
    },
  );
}
