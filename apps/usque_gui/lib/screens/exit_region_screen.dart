import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/chain_strings.dart';
import '../core/country_strings.dart';
import '../core/iso_countries.dart';
import '../core/proton_strings.dart';
import '../models/app_models.dart';
import '../state/app_controller.dart';
import '../state/exit_region_sources.dart';
import '../state/scenario_gate_leases.dart';
import '../widgets/common.dart';
import '../widgets/country_flag.dart';
import '../widgets/exit_region.dart';
import '../widgets/proton_vpn_panel.dart';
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
  late final _sources = ExitRegionSources(app, _base.id);
  late final ExitRegionSettings? _saved = _base.exitRegion;
  late bool _enabled = _saved?.enabled ?? false;
  late bool _manual = _saved != null && !_saved.automatic;
  late String? _country = _saved?.automatic == true ? _saved?.country : null;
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
    _sources.addListener(_sourcesChanged);
    unawaited(_sources.load());
    unawaited(_loadName());
  }

  void _sourcesChanged() => setState(() {});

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
        final list = await app.listVpnGate(limit: 100);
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
    _sources.dispose();
    unawaited(ScenarioGateLeases.of(app).release(_owned));
    super.dispose();
  }

  ExitRegionSettings? get _value {
    if (!_enabled) return _saved?.withEnabled(false);
    return ExitRegionSettings(
      country: _manual ? '' : _country ?? '',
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
    if (!_manual && _country == null) return app.strings.get('region_choose');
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
        builder: (_) => _CountryPicker(sources: _sources, selected: _country),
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
    // Users can fetch a directory or change accounts without selecting a
    // helper. Smart should see those changes as soon as they return.
    if (mounted) unawaited(_sources.load());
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
    var custom = gate == null ? result.chainExit : null;
    if (custom?.source == ChainSource.protonVpn &&
        custom?.protonServerId == null) {
      custom = custom!.copyWith(protonServerId: '');
    }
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
        _name = server?.hostname;
      }
      _error = null;
    });
    if (!identical(old, _owned)) {
      unawaited(ScenarioGateLeases.of(app).release(old));
    }
    unawaited(_loadName());
  }

  Future<void> _manageProton() async {
    final s = app.strings;
    await Navigator.of(context).push<void>(
      MaterialPageRoute(
        builder: (context) => SubPage(
          contentWidth: 720,
          title: 'Proton VPN',
          backLabel: s.get('back'),
          child: PanelStack(
            children: [
              ProtonVpnPanel(
                controller: app,
                accountsOnly: true,
                selectionEnabled: false,
                onChanged: () => unawaited(_sources.readProton()),
              ),
              ListenableBuilder(
                listenable: _sources,
                builder: (context, _) => _sources.protonTotal > 0
                    ? Align(
                        alignment: AlignmentDirectional.centerEnd,
                        child: FilledButton(
                          key: const ValueKey('region-proton-continue'),
                          onPressed: () => Navigator.pop(context),
                          child: Text(s.get('continue')),
                        ),
                      )
                    : const SizedBox.shrink(),
              ),
            ],
          ),
        ),
      ),
    );
    if (mounted) await _sources.readProton();
  }

  Widget _sourceGroup({required bool setup}) {
    final s = app.strings;
    String available(int count) => "${s.get('gate_servers')} · $count";
    return ContentGroup(
      title: s.get('region_sources'),
      hint: setup ? s.get('region_setup') : null,
      children: [
        if (app.engineCapabilities?.chainProtonVpn == true)
          LinkRow(
            key: const ValueKey('region-proton-setup'),
            title: 'Proton VPN',
            icon: LucideIcons.userRound,
            subtitle: _sources.protonFailed
                ? s.proton('failed')
                : _sources.protonTotal > 0
                ? available(_sources.protonTotal)
                : [
                    if (app.protonGuestLoginSupported) s.proton('guest'),
                    s.proton('login'),
                  ].join(' · '),
            onTap: _busy ? null : _manageProton,
          ),
        LinkRow(
          key: const ValueKey('region-gate-setup'),
          title: 'VPN Gate',
          icon: _sources.gateDownloaded
              ? LucideIcons.refreshCw
              : LucideIcons.download,
          subtitle: _sources.gateFailed
              ? s.get('gate_fetch_error')
              : _sources.gateDownloaded
              ? "${available(_sources.gateTotal)} · ${s.get('gate_refresh')}"
              : s.get('region_get_gate'),
          details: _sources.refreshing
              ? const Padding(
                  padding: EdgeInsets.only(top: 6),
                  child: LinearProgressIndicator(),
                )
              : null,
          onTap: _busy || _sources.refreshing
              ? null
              : () => _sources.readGate(refresh: true),
        ),
      ],
    );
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
    // A saved choice implies setup was completed. Always allow an existing
    // region or scene to be disabled even if both sources later disappear.
    if (_saved == null && !_sources.setupComplete) {
      return SubPage(
        title: s.get('region_title'),
        backLabel: s.get('back'),
        contentWidth: 720,
        child: _sources.loading
            ? const LinearProgressIndicator()
            : _sourceGroup(setup: true),
      );
    }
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
                  subtitle: Text(
                    s.get(_manual ? 'region_manual_hint' : 'region_strict'),
                  ),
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
                              manual ? s.get('region_manual') : 'Smart',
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
                  if (!_manual) ...[
                    LinkRow(
                      key: const ValueKey('region-country'),
                      icon: LucideIcons.globe,
                      title: _country == null
                          ? s.get('region_choose')
                          : s.countryName(_country),
                      value: _country,
                      onTap: _busy ? null : _chooseCountry,
                    ),
                    Padding(
                      padding: RowInsets.row,
                      child: HintText(s.get('region_automatic')),
                    ),
                  ],
                  if (_manual)
                    LinkRow(
                      key: const ValueKey('region-node'),
                      icon: LucideIcons.server,
                      title: s.get('region_helper'),
                      subtitle: helperLabel,
                      details:
                          !_scene &&
                              !_dirty &&
                              app.snapshot.isConnected &&
                              app.snapshot.regionHelperCountry != null
                          ? Text(
                              observedHelperLabel(
                                s,
                                app.snapshot.regionHelperCountry!,
                              ),
                            )
                          : null,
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
            _sourceGroup(setup: false),
          ],
        ),
      ),
    );
  }
}

class _CountryPicker extends StatefulWidget {
  const _CountryPicker({required this.sources, required this.selected});
  final ExitRegionSources sources;
  final String? selected;
  @override
  State<_CountryPicker> createState() => _CountryPickerState();
}

class _CountryPickerState extends State<_CountryPicker> {
  final _search = TextEditingController();
  ExitRegionSources get sources => widget.sources;

  @override
  void initState() {
    super.initState();
    sources.addListener(_sourcesChanged);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        unawaited(sources.readGate());
        unawaited(sources.readProton());
      }
    });
  }

  void _sourcesChanged() => setState(() {});

  @override
  void dispose() {
    sources.removeListener(_sourcesChanged);
    _search.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final s = sources.app.strings;
    final totals = sources.totals();
    final query = _search.text.trim().toLowerCase();
    final countries = kIsoCountries
        .where((c) => totals.containsKey(c.code))
        .where(
          (c) =>
              query.isEmpty ||
              c.code.toLowerCase().contains(query) ||
              c.name.toLowerCase().contains(query) ||
              s.countryName(c.code).toLowerCase().contains(query),
        )
        .toList();
    countries.sort((a, b) {
      if (a.code == b.code) return 0;
      final byCount = totals[b.code]!.compareTo(totals[a.code]!);
      if (byCount != 0) return byCount;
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
                  tooltip:
                      "VPN Gate · ${s.get(sources.gateDownloaded ? 'gate_refresh' : 'region_get_gate')}",
                  icon: const Icon(LucideIcons.refreshCw),
                  onPressed: sources.refreshing
                      ? null
                      : () => sources.readGate(refresh: true),
                ),
              ),
            ),
          ),
        ),
        if (sources.refreshing)
          const SliverToBoxAdapter(child: LinearProgressIndicator()),
        if (sources.gateFailed || !sources.refreshing && countries.isEmpty)
          SliverToBoxAdapter(
            child: Padding(
              padding: RowInsets.row,
              child: HintText(
                s.get(sources.gateFailed ? 'gate_fetch_error' : 'gate_empty'),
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
              title: Text('${s.countryName(code)} (${totals[code]})'),
              subtitle: Text("$code · ${sources.sourcesFor(code).join(' · ')}"),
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
