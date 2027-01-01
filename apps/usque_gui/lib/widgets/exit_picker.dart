import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/chain_strings.dart';
import '../core/country_strings.dart';
import '../core/proton_strings.dart';
import '../core/usque_motion.dart';
import '../models/app_models.dart';
import '../screens/chain_proxy_screen.dart';
import '../screens/exit_region_screen.dart';
import '../state/app_controller.dart';
import '../state/exit_choice.dart';
import '../state/exit_region_sources.dart';
import 'chain_source_icon.dart';
import 'chain_source_picker.dart';
import 'common.dart';
import 'country_flag.dart';
import 'exit_choice_tile.dart';
import 'exit_proton_servers.dart';
import 'exit_region.dart';
import 'exit_region_explainer.dart';
import 'home_navigation.dart';
import 'proton_vpn_panel.dart' show loadCachedProtonServers;
import 'tv_text_input.dart';
import 'usque_dialog.dart';

/// Pages behind the picker, for what one tap cannot decide.
enum _Page { region, chain }

/// Traffic leaves through WARP itself, or through a node reached by WARP.
enum _Side { warp, chain }

/// Whether the connected engine offers any exit besides the default one.
bool exitPickerAvailable(EngineCapabilities? capabilities) =>
    capabilities != null &&
    (capabilities.exitRegion ||
        ChainSource.values.any(
          (source) => ChainSourcePicker.available(capabilities, source),
        ));

/// Opens the exit picker: a sheet on phones, a dialog elsewhere. One tap
/// applies a choice through [applyExitChoice]; adding configurations,
/// pinning servers and managing sources stay on the full editors.
/// [onOpenChainProxy] lets the shell open the chain editor in its own section.
Future<void> showExitPicker(
  BuildContext context,
  AppController app, {
  VoidCallback? onOpenChainProxy,
}) async {
  if (!exitPickerAvailable(app.engineCapabilities)) return;
  final pick = await _chooseExit(context, app);
  if (!context.mounted) return;
  switch (pick) {
    case final ExitChoice choice:
      await applyExitChoice(context, app, choice);
    case _Page.region:
      if (DesktopHomeNavigation.open(context, HomeDestination.region)) return;
      await Navigator.of(context).push<void>(
        MaterialPageRoute(builder: (_) => ExitRegionScreen(controller: app)),
      );
    case _Page.chain when onOpenChainProxy != null:
      onOpenChainProxy();
    case _Page.chain:
      await Navigator.of(context).push<void>(
        MaterialPageRoute(builder: (_) => ChainProxyScreen(controller: app)),
      );
  }
}

/// A group picker returns a reference without modifying the default exit.
Future<GroupExit?> pickGroupExit(
  BuildContext context,
  AppController app, {
  GroupExit? current,
  bool backup = false,
  bool chainOnly = false,
  bool immediate = false,
}) async {
  final selected = await _chooseExit(
    context,
    app,
    group: true,
    current: current,
    backup: backup,
    chainOnly: chainOnly,
    immediate: immediate,
  );
  if (!context.mounted) return null;
  if (selected == _Page.region || selected == _Page.chain) {
    final destination = selected == _Page.region
        ? HomeDestination.region
        : HomeDestination.chain;
    if (DesktopHomeNavigation.open(context, destination)) return null;
    await Navigator.of(context).push<void>(
      MaterialPageRoute(
        builder: (_) => selected == _Page.chain
            ? ChainProxyScreen(controller: app)
            : ExitRegionScreen(controller: app),
      ),
    );
    return null;
  }
  final exit = switch (selected) {
    final GroupExit target => target,
    RegionExit(:final region) when region.automatic => GroupExit.country(
      region.country,
    ),
    ChainExit(:final gate?) => GroupExit.gate(gate),
    ChainExit(:final chain) => GroupExit.chain(chain),
    _ => null,
  };
  if (exit == null || exit == current) return null;
  final smart = exit.country != null && !app.regionNoticeSeen;
  final chain =
      (exit.chain != null || exit.gate != null) && !app.chainNoticeSeen;
  final messages = [
    if (exit.kind == GroupExitKind.direct) app.strings.get('gr_direct_warning'),
    if (current?.country != null &&
        exit.country == null &&
        exit.kind != GroupExitKind.reject)
      app.strings
          .get('gr_release_country')
          .replaceAll('{country}', app.strings.countryName(current!.country)),
    if (chain) app.strings.get('exit_chain_notice'),
    if (smart) app.strings.get('gr_strict'),
    if (immediate && app.snapshot.isConnected) app.strings.get('gr_stop'),
  ];
  if (messages.isNotEmpty &&
      !await confirmExitChange(
        context,
        app.strings,
        messages.join('\n\n'),
        explainSmart: smart,
        title: app.strings.get('gr_shortcut'),
        icon: LucideIcons.route,
      )) {
    return null;
  }
  if (smart) await app.acknowledgeRegionNotice();
  if (chain) await app.acknowledgeChainNotice();
  return exit;
}

Future<Object?> _chooseExit(
  BuildContext context,
  AppController app, {
  bool group = false,
  GroupExit? current,
  bool backup = false,
  bool chainOnly = false,
  bool immediate = false,
}) async {
  Widget picker(bool sheet) => _ExitPicker(
    app: app,
    inSheet: sheet,
    group: group,
    current: current,
    backup: backup,
    chainOnly: chainOnly,
    immediate: immediate,
  );
  final strings = app.strings;
  final useSheet = MediaQuery.sizeOf(context).width < 600;
  final Object? pick;
  if (useSheet) {
    pick = await showModalBottomSheet<Object>(
      context: context,
      useSafeArea: true,
      isScrollControlled: true,
      showDragHandle: true,
      sheetAnimationStyle: UsqueMotion.reduced(context)
          ? AnimationStyle.noAnimation
          : null,
      builder: (_) => picker(true),
    );
  } else {
    pick = await showDialog<Object>(
      context: context,
      builder: (dialogContext) => UsqueDialog(
        icon: LucideIcons.mapPin,
        title: strings.get(group ? 'gr_shortcut' : 'region_mode'),
        width: 540,
        scrollable: false,
        content: picker(false),
        actions: [
          TextButton(
            key: const ValueKey('exit-picker-close'),
            onPressed: () => Navigator.of(dialogContext).pop(),
            child: Text(strings.get('close')),
          ),
        ],
      ),
    );
  }
  return pick;
}

class _ExitPicker extends StatefulWidget {
  const _ExitPicker({
    required this.app,
    required this.inSheet,
    required this.group,
    required this.current,
    required this.backup,
    required this.chainOnly,
    required this.immediate,
  });
  final GroupExit? current;
  final bool group, backup, chainOnly, immediate;

  final AppController app;
  final bool inSheet;

  @override
  State<_ExitPicker> createState() => _ExitPickerState();
}

class _ExitPickerState extends State<_ExitPicker> {
  AppController get app => widget.app;
  late final _sources = ExitRegionSources(
    app,
    app.activeProfile.id,
    includeFirefox: !widget.group && !widget.chainOnly,
  );
  final _search = TextEditingController();
  final _firstResult = GlobalKey();
  final _searchRow = GlobalKey();
  double _inset = 0;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final next = MediaQuery.viewInsetsOf(context).bottom;
    if (widget.inSheet && next > 0 && _inset != next) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted) return;
        final field = _searchRow.currentContext;
        if (field != null) unawaited(Scrollable.ensureVisible(field));
      });
    }
    _inset = next;
  }

  UsqueProfile get _profile {
    final base = app.activeProfile;
    if (!widget.group) return base;
    final target = widget.current;
    return base.copyWith(
      chainExit: target?.chain,
      clearChainExit: target?.chain == null,
      vpnGate: target?.gate ?? base.vpnGate.copyWith(enabled: false),
      exitRegion: target?.country == null
          ? null
          : ExitRegionSettings(country: target!.country!),
      clearExitRegion: target?.country == null,
    );
  }

  late _Side _side = widget.chainOnly || _profile.chainEnabled
      ? _Side.chain
      : _Side.warp;

  /// Saved configurations. Null while the library is being read.
  List<ChainProfileSummary>? _library;
  bool _libraryFailed = false;

  /// The Proton account whose servers are open instead of the exits.
  ChainProfileSummary? _proton;

  /// Saved server lists by account. Null marks one that cannot be read.
  final _servers = <String, List<ProtonServer>?>{};
  final _serverLoads = <String>{};

  bool get _regionSupported => app.engineCapabilities?.exitRegion == true;
  bool _available(ChainSource source) =>
      ChainSourcePicker.available(app.engineCapabilities, source);

  @override
  void initState() {
    super.initState();
    _sources.addListener(_sourcesChanged);
    unawaited(_sources.load());
    unawaited(_loadLibrary());
  }

  Future<void> _loadLibrary() async {
    if (app.engineCapabilities?.chainProfileImport != true) {
      _library = const [];
      return;
    }
    List<ChainProfileSummary>? profiles;
    try {
      final result = await app.chainProfile({'action': 'list'});
      if (result.error == null) profiles = result.profiles;
    } on Object {
      // A locked library still leaves every other exit available.
    }
    if (!mounted) return;
    setState(() {
      _library = profiles ?? const [];
      _libraryFailed = profiles == null;
    });
    _nameServers();
  }

  void _sourcesChanged() {
    setState(() {});
    _nameServers();
  }

  /// The account names only the server of its last connection. Another choice
  /// needs the saved list before its row can say which one it is.
  void _nameServers() {
    for (final item in _library ?? const <ChainProfileSummary>[]) {
      final account = _sources.protonAccounts[item.id];
      final choice = _protonChoice(item);
      if (account != null &&
          account.servers > 0 &&
          choice.isNotEmpty &&
          choice != account.serverId) {
        unawaited(_loadServers(item.id));
      }
    }
  }

  Future<void> _loadServers(String id) async {
    if (_servers[id] != null || !_serverLoads.add(id)) return;
    List<ProtonServer>? servers;
    try {
      final nodes = await loadCachedProtonServers(
        app,
        id,
        isCurrent: () => mounted,
      );
      servers = [for (final node in nodes) protonServer(node)];
    } on Object {
      // The list stays unavailable; every other exit still works.
    }
    _serverLoads.remove(id);
    if (mounted) setState(() => _servers[id] = servers);
  }

  /// The server ID an account connects to; empty for Automatic.
  String _protonChoice(ChainProfileSummary item) =>
      ChainExit.savedChain(
        _profile,
        item,
        app.rememberedChain(item.id),
      )?.protonServerId ??
      _sources.protonAccounts[item.id]?.serverId ??
      '';

  String _protonServerName(AppStrings s, ChainProfileSummary item) {
    final choice = _protonChoice(item);
    if (choice.isEmpty) return s.proton('automatic_server');
    final account = _sources.protonAccounts[item.id];
    final name = choice == account?.serverId
        ? account!.serverName
        : _servers[item.id]
              ?.where((server) => server.id == choice)
              .firstOrNull
              ?.name;
    return name == null || name.isEmpty ? s.get('gate_saved_server') : name;
  }

  @override
  void dispose() {
    _sources.removeListener(_sourcesChanged);
    _sources.dispose();
    _search.dispose();
    super.dispose();
  }

  void _pick(Object choice) {
    if (!widget.group &&
        choice is RegionExit &&
        choice.region.automatic &&
        (choice.gateCount == null ||
            defaultTargetPlatform != TargetPlatform.android)) {
      unawaited(_sources.prefetch(choice.region.country));
    }
    Navigator.of(context).pop<Object>(choice);
  }

  @override
  Widget build(BuildContext context) => PopScope<Object>(
    // Back leaves the server list first.
    canPop: _proton == null,
    onPopInvokedWithResult: (didPop, _) {
      if (!didPop) setState(() => _proton = null);
    },
    child: ListenableBuilder(
      listenable: app,
      builder: (context, _) => _sized(switch (_proton) {
        final account? => _protonServers(account),
        null => _exits(context),
      }),
    ),
  );

  Widget _protonServers(ChainProfileSummary item) => ExitProtonServers(
    strings: app.strings,
    account: item.name,
    servers: _servers[item.id],
    failed: _servers.containsKey(item.id) && _servers[item.id] == null,
    choice: _protonChoice(item),
    inUse: _inUse(item),
    onBack: () => setState(() => _proton = null),
    onChoose: app.networkShortcutsLocked || _blocked(item) != null
        ? null
        : (server) => _pick(
            ChainExit.profile(
              _profile,
              item,
              remembered: app.rememberedChain(item.id),
              protonServer: server,
            ),
          ),
  );

  Widget _exits(BuildContext context) {
    final s = app.strings;
    final theme = Theme.of(context);
    final locked = app.networkShortcutsLocked;
    final warp = _side == _Side.warp;
    final largeText = MediaQuery.textScalerOf(context).scale(1) > 1.3;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (widget.inSheet)
          Padding(
            padding: const EdgeInsets.only(bottom: 12),
            child: Semantics(
              header: true,
              child: Text(
                s.get('region_mode'),
                style: theme.textTheme.titleLarge,
              ),
            ),
          ),
        if (!widget.chainOnly)
          SegmentedButton<_Side>(
            key: const ValueKey('exit-picker-side'),
            showSelectedIcon: false,
            segments: [
              ButtonSegment(
                value: _Side.warp,
                icon: largeText
                    ? null
                    : const Icon(LucideIcons.cloud, size: 18),
                label: const Text('WARP', key: ValueKey('exit-side-warp')),
              ),
              ButtonSegment(
                value: _Side.chain,
                icon: largeText ? null : const Icon(LucideIcons.link, size: 18),
                label: Text(
                  s.chain('title'),
                  key: const ValueKey('exit-side-chain'),
                ),
              ),
            ],
            selected: {_side},
            onSelectionChanged: (selection) => setState(() {
              _side = selection.first;
              _search.clear();
            }),
          ),
        Expanded(
          child: ListView(
            // Each side keeps its own scroll position.
            key: PageStorageKey<_Side>(_side),
            padding: const EdgeInsets.only(top: 12, bottom: 8),
            children: [
              if (locked)
                Padding(
                  padding: const EdgeInsets.fromLTRB(8, 0, 8, 4),
                  child: HintText(
                    s.get('region_locked'),
                    key: const ValueKey('exit-picker-locked'),
                  ),
                )
              else
                // While a connection is starting the engine defers settings,
                // so the hint above replaces any promise about timing.
                Padding(
                  padding: const EdgeInsets.fromLTRB(8, 0, 8, 4),
                  child: Text(
                    s.get(
                      widget.group
                          ? (!widget.immediate
                                ? 'changes_apply_hint'
                                : app.snapshot.isConnected
                                ? 'gr_stop'
                                : 'region_switch_idle')
                          : !app.snapshot.isConnected
                          ? 'region_switch_idle'
                          : warp && _regionSupported
                          ? 'region_switch_connected'
                          : 'exit_switch_connected',
                    ),
                    key: const ValueKey('exit-picker-note'),
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                ),
              if (widget.group && !widget.backup)
                Padding(
                  padding: const EdgeInsets.all(8),
                  child: Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      for (final entry in const [
                        (GroupExit.home(), 'region_home_default'),
                        (GroupExit.direct(), 'gr_direct'),
                        (GroupExit.reject(), 'gr_block'),
                      ])
                        ChoiceChip(
                          label: Text(s.get(entry.$2)),
                          selected: widget.current == entry.$1,
                          onSelected: locked ? null : (_) => _pick(entry.$1),
                        ),
                    ],
                  ),
                ),
              ...warp ? _warpRows(s, locked) : _chainRows(s, locked),
            ],
          ),
        ),
        const Divider(height: 1),
        if (warp && !_regionSupported)
          const SizedBox.shrink()
        else
          LinkRow(
            key: ValueKey(warp ? 'exit-warp-more' : 'exit-chain-manage'),
            icon: LucideIcons.slidersHorizontal,
            title: s.get(warp ? 'region_more' : 'exit_manage_chain'),
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 12),
            onTap: () => _pick(warp ? _Page.region : _Page.chain),
          ),
      ],
    );
  }

  /// A fixed height keeps both sides in place under the finger.
  Widget _sized(Widget body) {
    final height = MediaQuery.sizeOf(context).height;
    if (widget.inSheet) {
      return Padding(
        padding: EdgeInsets.only(bottom: _inset),
        child: SafeArea(
          top: false,
          child: SizedBox(
            height: height * 0.78,
            child: Padding(
              padding: const EdgeInsets.fromLTRB(20, 0, 20, 8),
              child: body,
            ),
          ),
        ),
      );
    }
    return SizedBox(
      height: (height * 0.64).clamp(280.0, 600.0),
      width: double.maxFinite,
      child: body,
    );
  }

  /// The name of a list, or of a whole [section] with lists of its own.
  Widget _heading(String text, {Widget? trailing, bool section = false}) =>
      Padding(
        padding: EdgeInsetsDirectional.fromSTEB(8, section ? 16 : 12, 0, 0),
        child: ConstrainedBox(
          constraints: const BoxConstraints(minHeight: 32),
          child: Row(
            children: [
              Expanded(
                child: Semantics(
                  header: true,
                  child: Text(
                    text,
                    style: section
                        ? Theme.of(context).textTheme.titleMedium
                        : Theme.of(context).textTheme.titleSmall?.copyWith(
                            color: Theme.of(
                              context,
                            ).colorScheme.onSurfaceVariant,
                          ),
                  ),
                ),
              ),
              ?trailing,
            ],
          ),
        ),
      );

  /// Refreshes the VPN Gate list, which both sides read.
  Widget _refresh(AppStrings s) => _sources.refreshing
      ? const Padding(
          padding: EdgeInsets.all(12),
          child: SizedBox.square(
            dimension: 18,
            child: CircularProgressIndicator(strokeWidth: 2),
          ),
        )
      : IconButton(
          key: const ValueKey('exit-gate-refresh'),
          tooltip: "VPN Gate · ${s.get('gate_refresh')}",
          icon: const Icon(LucideIcons.refreshCw, size: 18),
          onPressed: () => _sources.readGate(refresh: true),
        );

  Widget _download(AppStrings s) => LinkRow(
    key: const ValueKey('exit-gate-download'),
    icon: LucideIcons.download,
    title: s.get('region_get_gate'),
    subtitle: _sources.gateFailed ? _sources.gateFailureLabel(s) : 'VPN Gate',
    details: _sources.refreshing
        ? const Padding(
            padding: EdgeInsets.only(top: 6),
            child: LinearProgressIndicator(),
          )
        : null,
    padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 12),
    onTap: _sources.refreshing ? null : () => _sources.readGate(refresh: true),
  );

  void _filterCountries(String query) {
    setState(() {});
    if (query.trim().isEmpty) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || _search.text != query) return;
      final result = _firstResult.currentContext;
      if (result == null) return;
      // The field itself can fit just above the fixed actions while the
      // matching country is completely hidden. Keep keyboard focus in place.
      unawaited(
        Scrollable.ensureVisible(
          result,
          alignmentPolicy: ScrollPositionAlignmentPolicy.keepVisibleAtEnd,
        ),
      );
    });
  }

  List<Widget> _searchResults(List<Widget> rows) {
    if (rows.isNotEmpty && _search.text.trim().isNotEmpty) {
      rows[0] = KeyedSubtree(key: _firstResult, child: rows.first);
    }
    return rows;
  }

  Widget _searchField(AppStrings s) => Padding(
    key: _searchRow,
    padding: const EdgeInsets.symmetric(vertical: 4),
    child: tvTextFormField(
      key: const ValueKey('exit-picker-search'),
      controller: _search,
      onChanged: _filterCountries,
      onFieldSubmitted: (text) {
        final code = text.trim().toUpperCase();
        if (_side != _Side.warp ||
            app.networkShortcutsLocked ||
            code.length != 2 ||
            _sources.totals()[code] == null ||
            _profile.exitRegion?.enabled == true &&
                _profile.exitRegion?.country == code) {
          return;
        }
        _chooseCountry(code);
      },
      decoration: InputDecoration(
        isDense: true,
        prefixIcon: const Icon(LucideIcons.search, size: 18),
        hintText: s.get('geo_search'),
      ),
    ),
  );

  Widget _nothing(String text) =>
      Padding(padding: const EdgeInsets.all(8), child: HintText(text));

  /// Most tested servers first, with the exit in use on top so it never has
  /// to be searched for.
  List<String> _listed(AppStrings s, Map<String, int> counts, String? inUse) {
    final ranked = ExitRegionSources.rankCountries(
      s,
      counts,
      query: _search.text,
    );
    if (inUse == null || _search.text.trim().isNotEmpty) return ranked;
    return [inUse, ...ranked.where((code) => code != inUse)];
  }

  void _chooseCountry(String code) {
    final retained = !widget.group ? _profile.exitRegion : null;
    _pick(
      RegionExit(
        ExitRegionSettings(
          country: code,
          strict: retained?.strict == true,
          carrier: retained?.carrier ?? RegionCarrierMode.directUdp,
          nearEdgePin: retained?.nearEdgePin ?? true,
          greaseProbes: retained?.greaseProbes ?? 0,
          coverId: retained?.coverId,
        ),
        gateCount: _sources.gateOnly(code)
            ? _sources.gateCountries[code]
            : null,
      ),
    );
  }

  List<Widget> _warpRows(AppStrings s, bool locked) {
    final profile = _profile;
    final mode = exitMode(profile);
    final target = mode == ExitMode.smart ? profile.exitRegion!.country : null;
    final counts = _sources.totals();

    Widget country(String code, {required String keyPrefix}) {
      final available = (counts[code] ?? 0) > 0;
      return ExitChoiceTile(
        key: ValueKey('$keyPrefix-$code'),
        leading: CountryFlag(
          countryCode: code,
          enabled: !locked && available || code == target,
        ),
        title: s.countryName(code),
        value: available
            ? counts[code] == 1
                  ? s.get('region_single')
                  : s
                        .get('region_servers_count')
                        .replaceAll('{n}', '${counts[code]}')
            : s.get('region_none_now'),
        selected: code == target,
        onTap: locked || !available || code == target
            ? null
            : () => _chooseCountry(code),
      );
    }

    final setUp =
        profile.exitRegion != null ||
        _sources.setupComplete ||
        widget.group && counts.isNotEmpty;
    final rows = <Widget>[
      const SizedBox(height: 8),
      if (!widget.group)
        ExitChoiceCard(
          key: const ValueKey('exit-default'),
          icon: LucideIcons.globe,
          title: s.get('region_mode_off'),
          subtitle: s.get('region_default_hint'),
          selected: mode == ExitMode.automatic,
          onTap: locked || mode == ExitMode.automatic
              ? null
              : () => _pick(const DefaultExit()),
        ),
    ];
    if (!_regionSupported) return rows;
    if (mode == ExitMode.manual) {
      rows
        ..add(const SizedBox(height: 8))
        ..add(
          ExitChoiceCard(
            key: const ValueKey('exit-region-manual'),
            icon: LucideIcons.server,
            title: regionLabel(s, profile.exitRegion),
            selected: true,
            onTap: null,
          ),
        );
    }
    // The countries are a section of their own, explained in the same place
    // as the default exit so the two can be compared.
    rows
      ..add(
        _heading(
          s.get('region_choose'),
          trailing: setUp ? _refresh(s) : null,
          section: true,
        ),
      )
      ..add(
        RegionExplainer(
          strings: s,
          dense: true,
          firefox: _sources.firefox != null,
        ),
      );
    if (!setUp) {
      return rows
        ..add(
          _nothing(
            s.get(
              !widget.group && app.firefoxRegionClient != null
                  ? 'region_sources'
                  : 'region_setup',
            ),
          ),
        )
        ..addAll([
          if (_sources.loading)
            const LinearProgressIndicator()
          else ...[
            _download(s),
            if (!widget.group && app.firefoxRegionClient != null)
              LinkRow(
                key: const ValueKey('exit-region-firefox'),
                icon: LucideIcons.globe,
                title: 'Firefox IP Protection',
                subtitle: s.get('firefox_signin'),
                onTap: () => _pick(_Page.region),
              ),
            if (app.engineCapabilities?.chainProtonVpn == true)
              LinkRow(
                key: const ValueKey('exit-region-proton'),
                icon: LucideIcons.userRound,
                title: 'Proton VPN',
                subtitle: _sources.protonFailed
                    ? s.proton('failed')
                    : [
                        if (app.protonGuestLoginSupported) s.proton('guest'),
                        s.proton('login'),
                      ].join(' · '),
                padding: const EdgeInsets.symmetric(
                  horizontal: 8,
                  vertical: 12,
                ),
                onTap: () => _pick(_Page.region),
              ),
          ],
        ]);
    }
    final recent = _search.text.isEmpty
        ? app.recentRegions.where((code) => code != target).take(5).toList()
        : const <String>[];
    // Keep the field before the recent and filtered rows as they change.
    if (counts.length > 8) rows.add(_searchField(s));
    if (recent.isNotEmpty) {
      rows
        ..add(_heading(s.get('region_recent')))
        ..addAll([
          for (final code in recent) country(code, keyPrefix: 'exit-recent'),
        ])
        ..add(_heading(s.get('region_all')));
    }
    final listed = _listed(
      s,
      counts,
      target,
    ).where((code) => !recent.contains(code)).toList();
    return rows..addAll(
      _searchResults([
        if (_sources.loading)
          const LinearProgressIndicator()
        else if (listed.isEmpty && recent.isEmpty)
          _nothing(
            _sources.gateFailed
                ? _sources.gateFailureLabel(s)
                : s.get(
                    _search.text.isEmpty ? 'region_no_nodes' : 'gate_empty',
                  ),
          ),
        for (final code in listed) country(code, keyPrefix: 'exit-region'),
      ]),
    );
  }

  List<Widget> _chainRows(AppStrings s, bool locked) {
    final profile = _profile;
    final chained = exitMode(profile) == ExitMode.chain;
    final library = _library;
    final saved = [
      for (final item in library ?? const <ChainProfileSummary>[])
        if (_available(item.source)) item,
    ];
    return [
      if (app.engineCapabilities?.chainProfileImport == true) ...[
        _heading(s.chain('profiles')),
        if (library == null)
          const LinearProgressIndicator()
        else if (_libraryFailed)
          _nothing(s.chain('secure_storage_failed'))
        else ...[
          for (final item in saved) ...[
            _savedTile(s, item, locked),
            if (_sources.protonAccounts[item.id] case final account?
                when app.engineCapabilities?.protonServerSwitching == true)
              _protonServerRow(s, item, account, locked),
          ],
          if (saved.isEmpty)
            LinkRow(
              key: const ValueKey('exit-chain-add'),
              icon: LucideIcons.plus,
              title: s.get('exit_add_profile'),
              padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 12),
              onTap: () => _pick(_Page.chain),
            ),
        ],
      ],
      if (_available(ChainSource.vpnGate)) ..._gateRows(s, chained, locked),
    ];
  }

  bool _inUse(ChainProfileSummary item) {
    final profile = _profile;
    final exit = profile.chainExit;
    return exitMode(profile) == ExitMode.chain &&
        exit?.source == item.source &&
        exit?.profileId == item.id;
  }

  /// The same limits as the full editor, named where they apply.
  String? _blocked(ChainProfileSummary item) =>
      _sources.protonNeedsLogin.contains(item.id)
      ? app.strings.proton('needs_login')
      : item.requiresUdp && _profile.dataPlane == DataPlaneMode.l4Proxy
      ? app.strings.chain('requires_connect_ip')
      : item.candidates.length > 1 &&
            app.engineCapabilities?.chainOpenvpnMultiEndpoint != true
      ? app.strings.chain('multi_endpoint_unavailable')
      : null;

  Widget _savedTile(AppStrings s, ChainProfileSummary item, bool locked) {
    final profile = _profile;
    final selected = _inUse(item);
    final blocked = _blocked(item);
    final enabled = !locked && blocked == null;
    return ExitChoiceTile(
      key: ValueKey('exit-chain-${item.id}'),
      leading: ChainSourceIcon(
        source: item.source,
        size: 20,
        color: enabled || selected
            ? Theme.of(context).colorScheme.onSurfaceVariant
            : Theme.of(context).disabledColor,
      ),
      title: item.name,
      subtitle: [s.chainSourceLabel(item.source), ?blocked].join(' · '),
      selected: selected,
      // An edited configuration can be applied again.
      onTap:
          !enabled || selected && profile.chainExit?.revision == item.revision
          ? null
          : () => _pick(
              ChainExit.profile(
                profile,
                item,
                remembered: app.rememberedChain(item.id),
              ),
            ),
    );
  }

  /// The server of a Proton account, with the way to another one. Without a
  /// saved list the full editor has to load it first.
  Widget _protonServerRow(
    AppStrings s,
    ChainProfileSummary item,
    ProtonAccount account,
    bool locked,
  ) => ExitLinkTile(
    key: ValueKey('exit-proton-servers-${item.id}'),
    title: s.proton(account.servers == 0 ? 'load_servers' : 'selected_server'),
    value: account.servers == 0 ? null : _protonServerName(s, item),
    icon: LucideIcons.chevronRightDir,
    onTap: locked || _blocked(item) != null
        ? null
        : account.servers == 0
        ? () => _pick(_Page.chain)
        : () {
            setState(() => _proton = item);
            unawaited(_loadServers(item.id));
          },
  );

  List<Widget> _gateRows(AppStrings s, bool chained, bool locked) {
    final profile = _profile;
    final gate = profile.vpnGate;
    final active = chained && profile.chainSource == ChainSource.vpnGate;
    final countries = app.engineCapabilities?.vpnGateCountry == true;
    final counts = countries ? _sources.gateCountries : const <String, int>{};
    final inUse = active && gate.country.isNotEmpty ? gate.country : null;
    final listed = _listed(s, counts, inUse);
    final node = _sources.savedServer?.matches(gate) == true
        ? _sources.savedServer
        : null;
    final downloaded = _sources.gateDownloaded;
    final blocked =
        node?.requiresUdp == true && profile.dataPlane == DataPlaneMode.l4Proxy;
    return [
      _heading('VPN Gate', trailing: downloaded ? _refresh(s) : null),
      if (gate.hasSelection)
        ExitChoiceTile(
          key: const ValueKey('exit-gate-node'),
          leading: CountryFlag(
            countryCode: node?.countryCode,
            enabled: !locked && !blocked || active,
          ),
          title: node == null
              ? s.get('gate_saved_server')
              : '${node.countryCode ?? '—'} · ${node.ip}',
          subtitle: [
            s.get('region_mode_manual'),
            if (blocked) s.chain('requires_connect_ip'),
          ].join(' · '),
          selected: active,
          onTap: locked || blocked || active
              ? null
              : () => _pick(ChainExit.gate(gate.copyWith(enabled: true))),
        ),
      if (_sources.loading)
        const LinearProgressIndicator()
      else if (!downloaded)
        _download(s)
      else ...[
        if (_sources.gateFailed) _nothing(_sources.gateFailureLabel(s)),
        if (counts.length > 8) _searchField(s),
        ..._searchResults([
          if (listed.isEmpty && _search.text.trim().isNotEmpty)
            _nothing(s.get('gate_empty')),
          for (final code in listed)
            ExitChoiceTile(
              key: ValueKey('exit-gate-$code'),
              leading: CountryFlag(
                countryCode: code,
                enabled: !locked || code == inUse,
              ),
              title: s.countryName(code),
              value: counts[code] == null
                  ? s.get('region_none_now')
                  : s
                        .get('exit_nodes_count')
                        .replaceAll('{n}', '${counts[code]}'),
              selected: code == inUse,
              onTap: locked || code == inUse
                  ? null
                  : () => _pick(
                      ChainExit.gate(
                        VpnGateSettings(enabled: true, country: code),
                      ),
                    ),
            ),
        ]),
      ],
    ];
  }
}
