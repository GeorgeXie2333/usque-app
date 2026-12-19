import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/chain_strings.dart';
import '../core/country_strings.dart';
import '../core/iso_countries.dart';
import '../core/proton_strings.dart';
import '../models/app_models.dart';
import '../state/app_controller.dart';
import '../state/scenario_gate_leases.dart';
import '../widgets/common.dart';
import '../widgets/country_flag.dart';
import '../widgets/exit_region.dart';
import '../widgets/proton_vpn_panel.dart' show loadCachedProtonServers;
import '../widgets/save_changes_bar.dart';
import '../widgets/tv_text_input.dart';
import '../widgets/unsaved_changes_guard.dart';
import 'chain_proxy_screen.dart';

/// A scene edit returns a draft and its VPN Gate preparation lease. Only
/// standalone edits commit a field-scoped network settings transaction.
class ExitRegionScreen extends StatefulWidget {
  const ExitRegionScreen({
    required this.controller,
    this.scene,
    this.lease,
    super.key,
  });
  final AppController controller;
  final UsqueProfile? scene;
  final ScenarioGateLease? lease;

  @override
  State<ExitRegionScreen> createState() => _ExitRegionScreenState();
}

typedef RegionChoice = ({UsqueProfile profile, ScenarioGateLease? lease});

class _ExitRegionScreenState extends State<ExitRegionScreen> {
  AppController get app => widget.controller;
  late final UsqueProfile _base = widget.scene ?? app.activeProfile;
  late final ExitRegionSettings? _saved = _base.exitRegion;
  late bool _enabled = _saved?.enabled ?? false;
  late bool _manual = _saved != null && !_saved.automatic;
  late String? _country = _saved?.country;
  late VpnGateSettings? _gate = _saved?.node;
  late ChainExitSettings? _custom = _saved?.custom;
  late bool _direct = _saved?.direct ?? false;
  bool _busy = false;
  bool _accepted = false;
  ScenarioGateLease? _owned;
  String? _error;
  String? _name;
  String? _protonServer;
  bool _local = false;
  ScenarioGateLease? get _lease => _owned ?? widget.lease;
  bool get _scene => widget.scene != null;

  @override
  void initState() {
    super.initState();
    unawaited(_loadName());
  }

  Future<void> _loadName() async {
    final custom = _custom;
    final gate = _gate;
    try {
      if (custom != null) {
        final list = await app.chainProfile({'action': 'list'});
        if (!mounted || _custom != custom) return;
        final selected = list.profiles
            .where(
              (p) =>
                  p.id == custom.profileId &&
                  p.revision == custom.revision &&
                  p.source == custom.source,
            )
            .firstOrNull;
        setState(() {
          _name = selected?.name;
          _local = selected?.host.toLowerCase() == 'localhost';
        });
        final server = custom.protonServerId;
        if (custom.source == ChainSource.protonVpn &&
            selected != null &&
            server != null &&
            server.isNotEmpty) {
          final nodes = await loadCachedProtonServers(
            app,
            selected.id,
            selectedIds: {server},
            isCurrent: () => mounted && _custom == custom,
          );
          if (mounted && _custom == custom) {
            final match = nodes.where((n) => n['id'] == server).firstOrNull;
            setState(() => _protonServer = match?['name'] as String?);
          }
        }
      } else if (gate != null && _name == null) {
        final list = await app.listVpnGate(countryCode: _country, limit: 100);
        if (!mounted || _gate != gate) return;
        final match = [
          list.savedServer,
          ...list.servers,
        ].nonNulls.where((s) => s.matches(gate)).firstOrNull;
        if (match != null) setState(() => _name = match.hostname);
      }
    } on Object {
      // Show the selected source even if the library is locked.
    }
  }

  @override
  void dispose() {
    unawaited(ScenarioGateLeases.of(app).release(_owned));
    super.dispose();
  }

  ExitRegionSettings? get _value {
    if (!_enabled) return _saved?.withEnabled(false);
    return ExitRegionSettings(
      country: _country ?? '',
      node: _manual ? _gate : null,
      custom: _manual ? _custom : null,
      direct:
          _manual &&
          _custom != null &&
          _custom!.source != ChainSource.protonVpn &&
          _direct,
    );
  }

  bool get _dirty =>
      !_accepted &&
      (_value != _saved ||
          _enabled && _manual && _gate == null && _custom == null);

  String? get _validation {
    if (!_enabled) return null;
    if (_country == null) return app.strings.get('region_choose');
    if (_manual && _local && !_direct) {
      return app.strings.get('region_direct');
    }
    if (_manual && _gate == null && _custom == null) {
      return app.strings.chain('select_required');
    }
    return null;
  }

  Future<void> _chooseCountry() async {
    final country = await Navigator.of(context).push<String>(
      MaterialPageRoute(
        builder: (_) => _CountryPicker(controller: app, selected: _country),
      ),
    );
    if (!mounted || country == null) return;
    setState(() {
      _country = country;
      _error = null;
    });
  }

  Future<void> _chooseHelper() async {
    final initial = _base.copyWith(
      dataPlane: DataPlaneMode.connectIp,
      transport: TransportPolicy.http3,
      clearExitRegion: true,
      vpnGate: _gate ?? VpnGateSettings(enabled: _custom == null),
      chainExit:
          _custom ??
          const ChainExitSettings(enabled: true, source: ChainSource.vpnGate),
    );
    ScenarioGateLease? transferred;
    VpnGateServer? server;
    final result = await Navigator.of(context).push<UsqueProfile>(
      MaterialPageRoute(
        builder: (context) => ChainProxyScreen(
          controller: app,
          draftProfile: initial,
          regionHelper: true,
          preparedGateDraft: _lease,
          onDraftGateLease: (value) => transferred = value,
          onRegionServer: (value) => server = value,
          onDraftSelected: (value) => Navigator.pop(context, value),
        ),
      ),
    );
    if (result == null || !mounted) {
      if (!identical(transferred, widget.lease) &&
          !identical(transferred, _owned)) {
        await ScenarioGateLeases.of(app).release(transferred);
      }
      return;
    }
    final gate = result.chainSource == ChainSource.vpnGate
        ? result.vpnGate
        : null;
    final custom = gate == null ? result.chainExit : null;
    final old = _owned;
    setState(() {
      _owned = identical(transferred, widget.lease) ? null : transferred;
      if (_custom != custom || custom == null) _direct = false;
      _custom = custom;
      _gate = gate;
      _name = null;
      _protonServer = null;
      _local = false;
      if (gate != null && server?.matches(gate) == true) {
        _country ??= server?.countryCode;
        _name = server?.hostname;
      }
      _error = null;
    });
    if (!identical(old, _owned)) {
      unawaited(ScenarioGateLeases.of(app).release(old));
    }
    unawaited(_loadName());
  }

  bool _current(Object? intent) =>
      mounted &&
      (_scene ||
          (app.activeProfile.id == _base.id &&
              app.connectionIntent == intent &&
              app.activeProfile.exitRegion == _saved &&
              app.activeProfile.chainExit == _base.chainExit &&
              app.activeProfile.vpnGate == _base.vpnGate &&
              app.activeProfile.dataPlane == _base.dataPlane &&
              app.activeProfile.transport == _base.transport &&
              app.activeProfile.masqueConnections == _base.masqueConnections &&
              app.activeProfile.proxy.dnsMode == _base.proxy.dnsMode));

  Future<void> _apply() async {
    if (_busy || _validation != null || !_dirty) return;
    final strings = app.strings;
    final intent = app.connectionIntent;
    final region = _value;
    final switchExit = _enabled && _base.chainEnabled;
    // Edge DNS on CONNECT-IP needs the retained proxy. Offer an explicit
    // return to that proxy instead of silently overwriting the DNS preference.
    final restoreProxy =
        !_enabled &&
        _base.dataPlane != DataPlaneMode.l4Proxy &&
        _base.proxy.dnsMode == ProxyDnsMode.edgeResolved &&
        _base.chainExit?.source.isProxy == true;
    final warnings = <String>[
      if (switchExit) replaceChainHint(strings),
      if (restoreProxy) strings.get('region_disable'),
      if (_enabled && !_scene) regionRuntimeHint(strings, _base),
      if (_enabled && region?.direct == true)
        strings.get('region_direct_warning'),
    ];
    if (warnings.isNotEmpty &&
        !await confirmExitChange(context, strings, warnings.join('\n\n'))) {
      return;
    }
    if (!mounted || _busy || _value != region || _validation != null) return;
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      if (!_current(intent)) {
        _error = strings.get('region_changed');
        return;
      }
      final next = _base.copyWith(
        exitRegion: region,
        chainExit: switchExit || restoreProxy
            ? _base.chainExit?.copyWith(enabled: restoreProxy)
            : null,
        vpnGate: switchExit ? _base.vpnGate.copyWith(enabled: false) : null,
      );
      if (_scene) {
        final lease = region?.node == null ? null : _lease;
        if (identical(lease, _owned)) _owned = null;
        setState(() => _accepted = true);
        await WidgetsBinding.instance.endOfFrame;
        if (mounted) {
          Navigator.pop<RegionChoice>(context, (profile: next, lease: lease));
        } else if (!identical(lease, widget.lease)) {
          await ScenarioGateLeases.of(app).release(lease);
        }
        return;
      }
      if (region?.node case final node? when _enabled) {
        final prepared = await ScenarioGateLeases.of(
          app,
        ).ensure(node, existing: _owned, isCurrent: () => _current(intent));
        if (prepared == null) {
          _error = strings.get('gate_prepare_error');
          return;
        }
        if (!_current(intent)) {
          await ScenarioGateLeases.of(app).release(prepared);
          _error = strings.get('region_changed');
          return;
        }
        final previous = _owned;
        _owned = prepared;
        if (!identical(previous, prepared)) {
          unawaited(ScenarioGateLeases.of(app).release(previous));
        }
      }
      final saved = await app.saveNetwork(
        next,
        changedFields: [
          'exit_region',
          if (switchExit || restoreProxy) ...['vpn_gate', 'chain_exit'],
        ],
      );
      if (!mounted) return;
      if (!saved) {
        _error = app.lastError ?? strings.get('gate_save_error');
        return;
      }
      setState(() => _accepted = true);
      await WidgetsBinding.instance.endOfFrame;
      if (mounted) Navigator.pop(context);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final s = app.strings;
    final source = _custom?.source;
    final helperLabel = source == null
        ? _gate == null
              ? s.get('gate_not_selected')
              : _name ?? 'VPN Gate'
        : [
            _name,
            s.chainSourceLabel(source),
            if (source == ChainSource.protonVpn &&
                _custom?.protonServerId != null)
              _custom!.protonServerId!.isEmpty
                  ? s.proton('automatic_server')
                  : _protonServer ?? s.get('not_available'),
          ].nonNulls.join(' · ');
    return UnsavedChangesGuard(
      strings: s,
      dirty: _dirty,
      saving: _busy && !_accepted,
      child: SubPage(
        contentWidth: 880,
        title: s.get('region_title'),
        backLabel: s.get('back'),
        subtitle: s.get('region_intro'),
        bottomBar: _dirty
            ? SaveChangesBar(
                strings: s,
                dirty: _dirty,
                saving: _busy,
                validationError: _validation,
                error: _error,
                saveButtonKey: const ValueKey('region-apply'),
                saveLabel: _scene
                    ? s.get('scenario_choose_exit')
                    : app.snapshot.isConnected
                    ? s.chain('apply_reconnect')
                    : null,
                onSave: _busy || _validation != null ? null : _apply,
              )
            : null,
        child: PanelStack(
          spacing: 28,
          children: [
            RowTileTheme(
              child: Padding(
                padding: RowInsets.tile,
                child: SwitchListTile.adaptive(
                  key: const ValueKey('region-toggle'),
                  contentPadding: EdgeInsets.zero,
                  secondary: const Icon(LucideIcons.mapPin),
                  title: Text(s.get('region_title')),
                  subtitle: Text(s.get('region_strict')),
                  value: _enabled,
                  onChanged: _busy
                      ? null
                      : (v) => setState(() {
                          _enabled = v;
                          _error = null;
                        }),
                ),
              ),
            ),
            if (_enabled) ...[
              ContentGroup(
                title: s.get('gate_country'),
                children: [
                  LinkRow(
                    key: const ValueKey('region-country'),
                    icon: LucideIcons.globe,
                    title: _country == null
                        ? s.get('region_choose')
                        : s.countryName(_country),
                    value: _country,
                    onTap: _busy ? null : _chooseCountry,
                  ),
                ],
              ),
              ContentGroup(
                title: s.get('region_helper'),
                children: [
                  Padding(
                    padding: RowInsets.row,
                    child: Wrap(
                      spacing: 8,
                      runSpacing: 8,
                      children: [
                        for (final manual in [false, true])
                          ChoiceChip(
                            key: ValueKey(
                              manual ? 'region-manual' : 'region-auto',
                            ),
                            label: Text(
                              s.get(manual ? 'region_manual' : 'automatic'),
                            ),
                            selected: _manual == manual,
                            onSelected: _busy
                                ? null
                                : (_) => setState(() {
                                    _manual = manual;
                                    _error = null;
                                  }),
                          ),
                      ],
                    ),
                  ),
                  if (!_manual)
                    Padding(
                      padding: RowInsets.row,
                      child: HintText(s.get('region_automatic')),
                    ),
                  if (_manual)
                    LinkRow(
                      key: const ValueKey('region-node'),
                      icon: LucideIcons.server,
                      title: s.get('region_helper'),
                      subtitle: helperLabel,
                      onTap: _busy ? null : _chooseHelper,
                    ),
                  if (_manual && source == ChainSource.socks5Proxy)
                    Padding(
                      padding: RowInsets.row,
                      child: HintText(s.get('region_socks')),
                    ),
                  if (_manual &&
                      source != null &&
                      source != ChainSource.protonVpn)
                    RowTileTheme(
                      child: Padding(
                        padding: RowInsets.tile,
                        child: SwitchListTile.adaptive(
                          key: const ValueKey('region-direct'),
                          contentPadding: EdgeInsets.zero,
                          title: Text(s.get('region_direct')),
                          subtitle: Text(s.get('region_direct_warning')),
                          value: _direct,
                          onChanged: _busy
                              ? null
                              : (v) => setState(() => _direct = v),
                        ),
                      ),
                    ),
                ],
              ),
              HintText(regionRuntimeHint(s, _base)),
            ],
          ],
        ),
      ),
    );
  }
}

class _CountryPicker extends StatefulWidget {
  const _CountryPicker({required this.controller, required this.selected});
  final AppController controller;
  final String? selected;
  @override
  State<_CountryPicker> createState() => _CountryPickerState();
}

class _CountryPickerState extends State<_CountryPicker> {
  final _search = TextEditingController();
  Map<String, int> _verified = const {};
  bool _loading = true;
  bool _failed = false;
  Timer? _poll;

  @override
  void initState() {
    super.initState();
    unawaited(_load());
  }

  void _show(VpnGateDirectory directory) {
    // The native summary covers every page. Never infer eligibility from
    // raw server counts, the current page, or a saved favorite.
    _verified = {
      for (final c in directory.countries)
        if (c.verifiedCount > 0 && c.verifiedCount <= c.count && c.code != null)
          c.code!: c.verifiedCount,
    };
  }

  Future<void> _load({bool refresh = false}) async {
    final app = widget.controller;
    if (refresh) {
      setState(() {
        _loading = true;
        _failed = false;
      });
    }
    try {
      final directory = await app.listVpnGate(limit: 1);
      if (!mounted) return;
      final fetched = directory.fetchedAt;
      final stale =
          fetched == null ||
          DateTime.now().difference(fetched) > const Duration(hours: 1);
      setState(() {
        _show(directory);
        _loading = directory.refreshing || refresh || stale;
      });
      if (!_loading) return;
      if (directory.refreshing) {
        await _progress(0);
        return;
      }
    } on Object {
      // An unreadable cache must not prevent a fresh directory download.
      if (!mounted) return;
    }
    try {
      await app.refreshVpnGate();
      if (!mounted) return;
      // Refresh runs on the engine. Poll only its small progress response
      // and reload the full country counts once when the job completes.
      await _progress(0);
    } on Object {
      _fail();
    }
  }

  Future<void> _progress(int attempt) async {
    if (!mounted) return;
    try {
      final app = widget.controller;
      final status = await app.listVpnGate(statusOnly: true, limit: 1);
      if (!mounted) return;
      if (status.refreshing) {
        if (attempt >= 120) {
          _fail();
          return;
        }
        _poll = Timer(const Duration(milliseconds: 500), () {
          unawaited(_progress(attempt + 1));
        });
        return;
      }
      final directory = await app.listVpnGate(limit: 1);
      if (!mounted) return;
      setState(() {
        _show(directory);
        _loading = false;
        _failed =
            directory.refreshStage == 'failed' ||
            status.refreshStage == 'failed';
      });
    } on Object {
      _fail();
    }
  }

  void _fail() {
    if (mounted) {
      setState(() {
        _failed = true;
        _loading = false;
      });
    }
  }

  @override
  void dispose() {
    _poll?.cancel();
    _search.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final s = widget.controller.strings;
    final query = _search.text.trim().toLowerCase();
    final countries = kIsoCountries
        .where((c) => _verified.containsKey(c.code))
        .where(
          (c) =>
              query.isEmpty ||
              c.code.toLowerCase().contains(query) ||
              c.name.toLowerCase().contains(query) ||
              s.countryName(c.code).toLowerCase().contains(query),
        )
        .toList();
    final priority = query.isEmpty ? widget.selected : query.toUpperCase();
    countries.sort((a, b) {
      if (a.code == b.code) return 0;
      if (a.code == priority) return -1;
      if (b.code == priority) return 1;
      return s.countryName(a.code).compareTo(s.countryName(b.code));
    });
    return SubPage(
      title: s.get('gate_country'),
      backLabel: s.get('back'),
      contentWidth: 720,
      slivers: [
        SliverToBoxAdapter(
          child: Padding(
            padding: RowInsets.row,
            child: tvTextField(
              key: const ValueKey('region-search'),
              controller: _search,
              onChanged: (_) => setState(() {}),
              decoration: InputDecoration(
                labelText: s.get('geo_search'),
                prefixIcon: const Icon(LucideIcons.search),
                suffixIcon: IconButton(
                  key: const ValueKey('region-refresh'),
                  tooltip: s.get('gate_refresh'),
                  icon: const Icon(LucideIcons.refreshCw),
                  onPressed: _loading ? null : () => _load(refresh: true),
                ),
              ),
            ),
          ),
        ),
        if (_loading)
          const SliverToBoxAdapter(child: LinearProgressIndicator()),
        if (_failed || !_loading && countries.isEmpty)
          SliverToBoxAdapter(
            child: Padding(
              padding: RowInsets.row,
              child: HintText(
                s.get(_failed ? 'gate_fetch_error' : 'gate_empty'),
              ),
            ),
          ),
        SliverList.builder(
          itemCount: countries.length,
          findChildIndexCallback: (key) {
            final index = countries.indexWhere(
              (c) => key == ValueKey('region-country-${c.code}'),
            );
            return index < 0 ? null : index;
          },
          itemBuilder: (context, i) {
            final code = countries[i].code;
            final selected = code == widget.selected;
            return ListTile(
              key: ValueKey('region-country-$code'),
              selected: selected,
              leading: CountryFlag(countryCode: code),
              title: Text(s.countryName(code)),
              subtitle: Text(
                "$code · ${s.get('gate_vpn_verified')} (${_verified[code]})",
              ),
              trailing: Icon(
                selected ? LucideIcons.circleDot : LucideIcons.circle,
                size: 18,
              ),
              onTap: () => Navigator.pop(context, code),
            );
          },
        ),
      ],
    );
  }
}
