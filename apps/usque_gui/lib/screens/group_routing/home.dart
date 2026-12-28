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
    this.version = 1,
    this.checks = const {},
    this.protected = false,
    this.savedRevision,
    this.byId = const {},
    this.checked = const {},
    this.admitted = false,
    this.revision,
  });
  final int version;
  final bool protected;
  final int? savedRevision;
  final Map<String, Map<Object?, Object?>> byId, checks;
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
    final revision = status['saved_revision'] as int?;
    if (revision != null &&
        revision > (app.activeProfile.groupRouting?.revision ?? 0)) {
      await app.networkSettings.refresh();
    }
    final groups = (status['groups'] as List? ?? const [])
        .whereType<Map<Object?, Object?>>();
    final checks = (status['checked'] as List? ?? const [])
        .whereType<Map<Object?, Object?>>();
    return _Observation(
      admitted: status['admitted'] == true,
      revision: status['revision'] as int?,
      savedRevision: status['saved_revision'] as int?,
      version: status['schema'] as int? ?? 1,
      protected: status['protected_updates'] == true,
      checks: {
        for (final item in checks)
          if (item['binding'] is String) item['binding'] as String: item,
      },
      byId: {for (final item in groups) item['id'] as String: item},
      checked: {
        for (final item in checks)
          item['id'] as String: [
            if (item['timestamp'] case final int seconds)
              DateTime.fromMillisecondsSinceEpoch(
                seconds * 1000,
              ).toLocal().toString().split('.').first,
            if (!const {
              'current',
              'downloaded',
              'saved',
              'skipped',
              'queued',
            }.contains(item['result'])) ...[
              _failureCode(app.strings, item['result']),
              app.strings.get('gr_no_update'),
            ],
          ].join(' · '),
      },
    );
  } on Object {
    return const _Observation(version: 0);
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
      (
        observe: _observeSession(app.snapshot),
        connected: app.snapshot.isConnected,
      ),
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
                key: ValueKey(state.$5),
                app: controller,
                plan: state.$2 ?? const GroupRoutingPlan(),
                visible: state.$4,
                session: state.$3,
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
    required this.session,
  });
  final AppController app;
  final GroupRoutingPlan plan;
  final bool visible;
  final ({bool observe, bool connected}) session;
  @override
  State<_QuickEntry> createState() => _QuickEntryState();
}

class _QuickEntryState extends State<_QuickEntry> {
  Timer? _timer;
  int _generation = 0;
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
    if (widget.session.observe != old.session.observe ||
        widget.plan != old.plan) {
      _status = const _Observation();
    }
    // Connecting and connected can both have usable groups. Read admission
    // again at the transition instead of waiting for the next idle poll.
    if (widget.visible != old.visible ||
        widget.session != old.session ||
        widget.plan != old.plan) {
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
    _generation++;
    if (!widget.visible ||
        !widget.plan.enabled ||
        (!widget.plan.preconnect && !widget.session.observe)) {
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
    final generation = _generation;
    final state = await _readObservation(app);
    if (!mounted || generation != _generation) return;
    setState(() => _status = state);
    _timer = Timer(const Duration(seconds: 4), _poll);
  }

  @override
  Widget build(BuildContext context) {
    final groups = widget.plan.groups.where(
      (g) =>
          g.enabled &&
          !widget.plan.extras.pausedGroups.contains(g.id) &&
          g.primary.kind != GroupExitKind.reject,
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
        : widget.session.observe && _status.admitted
        ? 'ready'
        : 'gr_prepared';
    final summary = !widget.plan.enabled
        ? s.get('off')
        : groups.isEmpty
        ? s.get(
            widget.plan.groups.any((g) => g.enabled) ? 'gr_block' : 'gr_new',
          )
        : !widget.session.observe && !widget.plan.preconnect
        ? s.get('disconnected')
        : !current
        ? s.get(widget.session.observe ? 'diag_status_pending' : 'disconnected')
        : '$ready/$count · ${s.get(stage)}';
    return LinkRow(
      key: const ValueKey('group-home'),
      icon: LucideIcons.route,
      title: s.get('gr_shortcut'),
      value: summary,
      onTap: () => _open(context),
    );
  }

  Future<void> _manage(BuildContext context) async {
    if (!DesktopHomeNavigation.open(context, HomeDestination.groups)) {
      await _page<void>(context, GroupRoutingScreen(controller: app));
    }
  }

  Future<void> _open(BuildContext context) async {
    final profile = app.activeProfile;
    if (!widget.plan.enabled || widget.plan.groups.isEmpty) {
      await _manage(context);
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
      await _manage(context);
      return;
    }
    final plan = controller.activeProfile.groupRouting;
    if (controller.activeProfileId != profile.id ||
        plan == null ||
        !plan.enabled ||
        plan.extras.pausedGroups.contains(id)) {
      return;
    }
    final group = plan.group(id);
    if (group == null || !group.enabled) return;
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
    if ((plan.extras.policy(group.id) != null ||
            group.backups.isNotEmpty && target != group.primary) &&
        !await confirmExitChange(
          context,
          s,
          [
            if (plan.extras.policy(group.id) != null) s.get('gr_only_group'),
            if (group.backups.isNotEmpty && target != group.primary)
              s.get('gr_backup_reset'),
          ].join('\n'),
          title: group.name,
          icon: LucideIcons.unlink,
        )) {
      return;
    }
    if (!mounted ||
        !context.mounted ||
        profile.id != app.activeProfileId ||
        plan != app.activeProfile.groupRouting ||
        app.networkShortcutsLocked) {
      return;
    }
    final next = plan.replace(
      group.updated(
        primary: target,
        backups: group.primary != target ? const [] : group.backups,
      ),
    );
    final ok = await app.saveGroups(next);
    if (context.mounted && !ok) _tell(context, s.get('changes_failed'));
  }
}

/// Keep this dialog current even when a connection state change replaces
/// the home shortcut that launched it.
class _GroupChoices extends StatefulWidget {
  const _GroupChoices({
    required this.app,
    required this.names,
    required this.initial,
    required this.account,
  });
  final AppController app;
  final Map<String, String> names;
  final _Observation initial;
  final String account;
  @override
  State<_GroupChoices> createState() => _GroupChoicesState();
}

class _GroupChoicesState extends State<_GroupChoices> {
  String _query = '';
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
        (app.activeProfile.groupRouting?.preconnect == true ||
            _observeSession(app.snapshot))) {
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
      final plan = widget.app.activeProfile.groupRouting;
      final names = widget.names;
      if (widget.account != widget.app.activeProfileId ||
          plan == null ||
          !plan.enabled) {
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
          if (active &&
              widget.app.engineCapabilities?.vpnGateCountry == true &&
              plan.groups.any(
                (g) =>
                    g.enabled &&
                    !plan.extras.pausedGroups.contains(g.id) &&
                    (g.primary.country != null ||
                        g.primary.gate?.country.isNotEmpty == true) &&
                    !_status.ready(g.id),
              ))
            _MissingGateDirectory(app: widget.app),
          if (plan.groups.length > 4)
            tvTextField(
              key: const ValueKey('group-home-search'),
              decoration: InputDecoration(
                labelText: s.get('routing_search'),
                prefixIcon: const Icon(LucideIcons.search),
              ),
              enableSuggestions: false,
              autocorrect: false,
              onChanged: (text) =>
                  setState(() => _query = text.trim().toLowerCase()),
            ),
          for (final group in [
            for (final pinned in [true, false])
              for (final g in plan.groups)
                if (plan.extras.pinned.contains(g.id) == pinned &&
                    '${g.name} ${_exitName(s, g.primary, names)} ${g.primary.country ?? ''}'
                        .toLowerCase()
                        .contains(_query))
                  g,
          ])
            ListTile(
              key: ValueKey('quick-${group.id}'),
              leading: _exitIcon(group.primary),
              title: Text(group.name),
              selected: plan.extras.pinned.contains(group.id),
              subtitle: Text(
                [
                  _exitName(s, group.primary, names),
                  if (!group.enabled)
                    s.get('off')
                  else if (plan.extras.pausedGroups.contains(group.id))
                    s.get('gr_paused')
                  else if (group.primary.kind != GroupExitKind.reject)
                    if (!active)
                      s.get('disconnected')
                    else if (_status.revision == plan.revision)
                      _status.describe(group, s, names)
                    else
                      s.get('diag_status_pending'),
                ].join('\n'),
              ),
              enabled:
                  group.enabled && !plan.extras.pausedGroups.contains(group.id),
              trailing: const Icon(LucideIcons.chevronRight),
              onTap:
                  group.enabled && !plan.extras.pausedGroups.contains(group.id)
                  ? () => Navigator.pop(ctx, group.id)
                  : null,
            ),
        ],
      );
    },
  );
}

/// A restored country selection can exist without its device-local catalogue.
/// Inspect the cache only. A first download is always a separate user action.
class _MissingGateDirectory extends StatefulWidget {
  const _MissingGateDirectory({required this.app});
  final AppController app;
  @override
  State<_MissingGateDirectory> createState() => _MissingGateDirectoryState();
}

class _MissingGateDirectoryState extends State<_MissingGateDirectory> {
  late final sources = ExitRegionSources(
    widget.app,
    widget.app.activeProfileId,
    includeFirefox: false,
  );
  bool missing = false;

  @override
  void initState() {
    super.initState();
    unawaited(_inspect());
  }

  Future<void> _inspect() async {
    try {
      final local = await widget.app.listVpnGate(limit: 1);
      if (mounted && local.fetchedAt == null && !local.refreshing) {
        setState(() => missing = true);
      }
    } on Object {
      if (mounted) setState(() => missing = true);
    }
  }

  @override
  void dispose() {
    sources.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final s = widget.app.strings;
    return ListenableBuilder(
      listenable: sources,
      builder: (ctx, _) =>
          !missing ||
              sources.gateDownloaded ||
              sources.profileId != widget.app.activeProfileId
          ? const SizedBox.shrink()
          : LinkRow(
              key: const ValueKey('routing-repair-directory'),
              title: s.get('region_get_gate'),
              subtitle: sources.gateFailed
                  ? sources.gateFailureLabel(s)
                  : 'VPN Gate',
              icon: LucideIcons.download,
              onTap: sources.refreshing
                  ? null
                  : () => sources.readGate(refresh: true),
              details: sources.refreshing
                  ? const LinearProgressIndicator()
                  : null,
            ),
    );
  }
}
