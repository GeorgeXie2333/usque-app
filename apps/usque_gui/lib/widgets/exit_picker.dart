import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/chain_strings.dart';
import '../core/country_strings.dart';
import '../core/proton_strings.dart';
import '../core/usque_motion.dart';
import '../core/usque_theme.dart';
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
import 'exit_region.dart';
import 'exit_region_explainer.dart';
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
      builder: (_) => _ExitPicker(app: app, inSheet: true),
    );
  } else {
    pick = await showDialog<Object>(
      context: context,
      builder: (dialogContext) => UsqueDialog(
        icon: LucideIcons.mapPin,
        title: strings.get('region_mode'),
        width: 540,
        scrollable: false,
        content: _ExitPicker(app: app, inSheet: false),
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
  if (!context.mounted) return;
  switch (pick) {
    case final ExitChoice choice:
      await applyExitChoice(context, app, choice);
    case _Page.region:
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

class _ExitPicker extends StatefulWidget {
  const _ExitPicker({required this.app, required this.inSheet});

  final AppController app;
  final bool inSheet;

  @override
  State<_ExitPicker> createState() => _ExitPickerState();
}

class _ExitPickerState extends State<_ExitPicker> {
  AppController get app => widget.app;
  late final _sources = ExitRegionSources(app, app.activeProfile.id);
  final _search = TextEditingController();
  late _Side _side = app.activeProfile.chainEnabled ? _Side.chain : _Side.warp;

  /// Saved configurations. Null while the library is being read.
  List<ChainProfileSummary>? _library;
  bool _libraryFailed = false;

  bool get _regionSupported => app.engineCapabilities?.exitRegion == true;
  bool _available(ChainSource source) =>
      ChainSourcePicker.available(app.engineCapabilities, source);

  @override
  void initState() {
    super.initState();
    _sources.addListener(_changed);
    unawaited(_sources.load());
    unawaited(_loadLibrary());
  }

  void _changed() => setState(() {});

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
  }

  @override
  void dispose() {
    _sources.removeListener(_changed);
    _sources.dispose();
    _search.dispose();
    super.dispose();
  }

  void _pick(Object choice) => Navigator.of(context).pop<Object>(choice);

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: app,
    builder: (context, _) => _build(context),
  );

  Widget _build(BuildContext context) {
    final s = app.strings;
    final theme = Theme.of(context);
    final locked = app.networkShortcutsLocked;
    final warp = _side == _Side.warp;
    final largeText = MediaQuery.textScalerOf(context).scale(1) > 1.3;
    final body = Column(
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
        SegmentedButton<_Side>(
          key: const ValueKey('exit-picker-side'),
          showSelectedIcon: false,
          segments: [
            ButtonSegment(
              value: _Side.warp,
              icon: largeText ? null : const Icon(LucideIcons.cloud, size: 18),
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
                  padding: const EdgeInsets.only(bottom: 8),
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
                      !app.snapshot.isConnected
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
    // A fixed height keeps both sides in place under the finger.
    final height = MediaQuery.sizeOf(context).height;
    if (widget.inSheet) {
      return SafeArea(
        top: false,
        child: SizedBox(
          height: height * 0.78,
          child: Padding(
            padding: const EdgeInsets.fromLTRB(20, 0, 20, 8),
            child: body,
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

  Widget _heading(String text, {Widget? trailing}) => Padding(
    padding: const EdgeInsetsDirectional.fromSTEB(8, 12, 0, 0),
    child: ConstrainedBox(
      constraints: const BoxConstraints(minHeight: 32),
      child: Row(
        children: [
          Expanded(
            child: Semantics(
              header: true,
              child: Text(
                text,
                style: Theme.of(context).textTheme.titleSmall?.copyWith(
                  color: Theme.of(context).colorScheme.onSurfaceVariant,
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
    subtitle: _sources.gateFailed ? s.get('gate_fetch_error') : 'VPN Gate',
    details: _sources.refreshing
        ? const Padding(
            padding: EdgeInsets.only(top: 6),
            child: LinearProgressIndicator(),
          )
        : null,
    padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 12),
    onTap: _sources.refreshing ? null : () => _sources.readGate(refresh: true),
  );

  Widget _searchField(AppStrings s) => Padding(
    padding: const EdgeInsets.symmetric(vertical: 4),
    child: tvTextFormField(
      key: const ValueKey('exit-picker-search'),
      controller: _search,
      onChanged: (_) => setState(() {}),
      decoration: InputDecoration(
        isDense: true,
        prefixIcon: const Icon(LucideIcons.search, size: 18),
        hintText: s.get('geo_search'),
      ),
    ),
  );

  Widget _nothing(String text) => Padding(
    padding: const EdgeInsets.symmetric(vertical: 8),
    child: HintText(text),
  );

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

  List<Widget> _warpRows(AppStrings s, bool locked) {
    final profile = app.activeProfile;
    final mode = exitMode(profile);
    final target = mode == ExitMode.smart ? profile.exitRegion!.country : null;
    final counts = _sources.totals();

    Widget country(String code, {required String keyPrefix}) {
      final available = (counts[code] ?? 0) > 0;
      return _ChoiceTile(
        key: ValueKey('$keyPrefix-$code'),
        leading: CountryFlag(
          countryCode: code,
          enabled: !locked && available || code == target,
        ),
        title: s.countryName(code),
        value: available
            ? s.get('region_servers_count').replaceAll('{n}', '${counts[code]}')
            : s.get('region_none_now'),
        selected: code == target,
        onTap: locked || !available || code == target
            ? null
            : () => _pick(RegionExit(ExitRegionSettings(country: code))),
      );
    }

    final rows = <Widget>[
      _ChoiceTile(
        key: const ValueKey('exit-default'),
        leading: const Icon(LucideIcons.globe, size: 20),
        title: s.get('region_mode_off'),
        selected: mode == ExitMode.automatic,
        onTap: locked || mode == ExitMode.automatic
            ? null
            : () => _pick(const DefaultExit()),
      ),
    ];
    if (!_regionSupported) return rows;
    if (mode == ExitMode.manual) {
      rows.add(
        _ChoiceTile(
          key: const ValueKey('exit-region-manual'),
          leading: const Icon(LucideIcons.server, size: 20),
          title: regionLabel(s, profile.exitRegion),
          selected: true,
          onTap: null,
        ),
      );
    }
    rows
      ..add(const SizedBox(height: 4))
      ..add(RegionExplainer(strings: s, dense: true));
    if (profile.exitRegion == null && !_sources.setupComplete) {
      return rows
        ..add(_nothing(s.get('region_setup')))
        ..addAll([
          if (_sources.loading)
            const LinearProgressIndicator()
          else ...[
            _download(s),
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
    if (recent.isNotEmpty) {
      rows
        ..add(_heading(s.get('region_recent')))
        ..addAll([
          for (final code in recent) country(code, keyPrefix: 'exit-recent'),
        ]);
    }
    final listed = _listed(
      s,
      counts,
      target,
    ).where((code) => !recent.contains(code)).toList();
    rows.add(_heading(s.get('region_all'), trailing: _refresh(s)));
    if (counts.length > 8) rows.add(_searchField(s));
    if (_sources.loading) {
      rows.add(const LinearProgressIndicator());
    } else if (listed.isEmpty && recent.isEmpty) {
      rows.add(
        _nothing(
          s.get(
            _sources.gateFailed
                ? 'gate_fetch_error'
                : _search.text.isEmpty
                ? 'region_no_nodes'
                : 'gate_empty',
          ),
        ),
      );
    }
    return rows..addAll([
      for (final code in listed) country(code, keyPrefix: 'exit-region'),
    ]);
  }

  List<Widget> _chainRows(AppStrings s, bool locked) {
    final profile = app.activeProfile;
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
          for (final item in saved) _savedTile(s, item, chained, locked),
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

  Widget _savedTile(
    AppStrings s,
    ChainProfileSummary item,
    bool chained,
    bool locked,
  ) {
    final profile = app.activeProfile;
    final exit = profile.chainExit;
    final selected =
        chained && exit?.source == item.source && exit?.profileId == item.id;
    // The same limits as the full editor, named where they apply.
    final blocked = _sources.protonNeedsLogin.contains(item.id)
        ? s.proton('needs_login')
        : item.requiresUdp && profile.dataPlane == DataPlaneMode.l4Proxy
        ? s.chain('requires_connect_ip')
        : item.candidates.length > 1 &&
              app.engineCapabilities?.chainOpenvpnMultiEndpoint != true
        ? s.chain('multi_endpoint_unavailable')
        : null;
    final enabled = !locked && blocked == null;
    return _ChoiceTile(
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
      onTap: !enabled || selected && exit?.revision == item.revision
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

  List<Widget> _gateRows(AppStrings s, bool chained, bool locked) {
    final profile = app.activeProfile;
    final gate = profile.vpnGate;
    final active = chained && profile.chainSource == ChainSource.vpnGate;
    final countries = app.engineCapabilities?.vpnGateCountry == true;
    final counts = countries ? _sources.gateCountries : const <String, int>{};
    final inUse = active && gate.country.isNotEmpty ? gate.country : null;
    final node = _sources.savedServer?.matches(gate) == true
        ? _sources.savedServer
        : null;
    final downloaded = _sources.gateDownloaded;
    final blocked =
        node?.requiresUdp == true && profile.dataPlane == DataPlaneMode.l4Proxy;
    return [
      _heading('VPN Gate', trailing: downloaded ? _refresh(s) : null),
      if (gate.hasSelection)
        _ChoiceTile(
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
        if (_sources.gateFailed) _nothing(s.get('gate_fetch_error')),
        if (counts.length > 8) _searchField(s),
        for (final code in _listed(s, counts, inUse))
          _ChoiceTile(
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
      ],
    ];
  }
}

/// One mutually exclusive choice with a radio glyph that never relies on
/// colour alone. A short [value] shares the line with the title, so a long
/// list of countries stays easy to scan, and wraps below it without room.
class _ChoiceTile extends StatelessWidget {
  const _ChoiceTile({
    required this.leading,
    required this.title,
    required this.selected,
    required this.onTap,
    this.subtitle,
    this.value,
    super.key,
  });

  final Widget leading;
  final String title;
  final String? subtitle;
  final String? value;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final enabled = onTap != null || selected;
    return Semantics(
      inMutuallyExclusiveGroup: true,
      checked: selected,
      child: ListTile(
        selected: selected,
        enabled: enabled,
        visualDensity: VisualDensity.compact,
        contentPadding: const EdgeInsetsDirectional.only(start: 8, end: 8),
        leading: SizedBox(width: 24, child: Center(child: leading)),
        title: value == null
            ? Text(title)
            : SizedBox(
                width: double.infinity,
                child: Wrap(
                  alignment: WrapAlignment.spaceBetween,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  spacing: 12,
                  children: [
                    Text(title),
                    Text(
                      value!,
                      style: theme.textTheme.bodySmall?.copyWith(
                        color: enabled
                            ? theme.colorScheme.onSurfaceVariant
                            : theme.disabledColor,
                        fontFeatures: UsqueTheme.tabularFigures,
                      ),
                    ),
                  ],
                ),
              ),
        subtitle: subtitle == null ? null : Text(subtitle!),
        trailing: Icon(
          selected ? LucideIcons.circleDot : LucideIcons.circle,
          size: 18,
          color: selected
              ? theme.colorScheme.primary
              : theme.colorScheme.onSurfaceVariant,
        ),
        onTap: onTap,
      ),
    );
  }
}
