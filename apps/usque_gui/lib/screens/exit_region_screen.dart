import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/chain_strings.dart';
import '../core/country_strings.dart';
import '../core/proton_strings.dart';
import '../models/app_models.dart';
import '../services/engine_client.dart';
import '../state/app_controller.dart';
import '../state/exit_choice.dart';
import '../state/exit_region_sources.dart';
import '../state/scenario_gate_leases.dart';
import '../widgets/common.dart';
import '../widgets/country_flag.dart';
import '../widgets/exit_region.dart';
import '../widgets/exit_region_explainer.dart';
import '../widgets/firefox_region_dialog.dart';
import '../widgets/home/home_exit_location.dart';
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

enum _Mode { off, smart, manual }

class _ExitRegionScreenState extends State<ExitRegionScreen> {
  AppController get app => widget.controller;
  late final UsqueProfile _base = widget.scene ?? app.activeProfile;
  late final _sources = ExitRegionSources(
    app,
    _base.id,
    includeFirefox: !_scene,
  );
  late final ExitRegionSettings? _saved = _base.exitRegion;
  late bool _enabled = _saved?.enabled ?? false;
  late bool _manual = _saved != null && !_saved.automatic;
  late String? _country = _saved?.automatic == true ? _saved?.country : null;
  late VpnGateSettings? _gate = _saved?.node;
  late ChainExitSettings? _custom = _saved?.custom;
  late bool _strict = _saved?.strict ?? false;
  late bool _direct = _saved?.direct ?? false;
  late RegionCarrierMode _carrier =
      _saved?.carrier ?? RegionCarrierMode.directUdp;
  late bool _nearEdgePin = _saved?.nearEdgePin ?? true;
  late int _greaseProbes = _saved?.greaseProbes ?? 0;
  late String? _coverId = _saved?.coverId;
  RegionCoverMetadata? _coverMeta;
  bool _coverBusy = false;
  String? _coverError;
  late bool _networkExpanded =
      _saved?.hasRestrictedNetworkCustomizations == true;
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
    unawaited(_loadCoverMetadata());
  }

  Future<void> _loadCoverMetadata() async {
    final coverId = _coverId;
    final client = app.regionCoverClient;
    if (coverId == null || client == null) return;
    try {
      final list = await client.listRegionCovers();
      if (!mounted || _coverId != coverId) return;
      final match = list.where((item) => item.id == coverId).firstOrNull;
      setState(() => _coverMeta = match);
    } on Object {
      // Keep the saved identifier intact if metadata cannot be queried yet.
    }
  }

  Future<void> _importCover() async {
    final client = app.regionCoverClient;
    if (client == null || _busy || _coverBusy) return;
    setState(() {
      _coverBusy = true;
      _coverError = null;
    });
    RegionCoverFile? picked;
    try {
      picked = await client.pickRegionCoverFile();
      if (!mounted || picked == null) return;
      if (!picked.isUsable) {
        setState(() => _coverError = app.strings.get('region_cover_error'));
        return;
      }
      final imported = await client.importRegionCover(picked);
      if (!mounted) return;
      final previousDraft = _coverId;
      setState(() {
        _coverId = imported.id;
        _coverMeta = imported;
        _coverError = null;
        _error = null;
      });
      if (previousDraft != null &&
          previousDraft != _saved?.coverId &&
          previousDraft != imported.id) {
        unawaited(
          client.deleteRegionCover(previousDraft).catchError((_) => false),
        );
      }
    } on Object {
      if (mounted) {
        setState(() => _coverError = app.strings.get('region_cover_error'));
      }
    } finally {
      picked?.wipe();
      if (mounted) setState(() => _coverBusy = false);
    }
  }

  void _removeCover() {
    final previous = _coverId;
    setState(() {
      _coverId = null;
      _coverMeta = null;
      _coverError = null;
      _error = null;
    });
    if (previous != null && previous != _saved?.coverId) {
      final client = app.regionCoverClient;
      if (client != null) {
        unawaited(client.deleteRegionCover(previous).catchError((_) => false));
      }
    }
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
      strict: !_manual && _strict,
      node: _manual ? _gate : null,
      custom: _manual ? _custom : null,
      direct:
          _manual &&
          _custom != null &&
          _custom!.source != ChainSource.protonVpn &&
          _direct,
      carrier: _carrier,
      nearEdgePin: _nearEdgePin,
      greaseProbes: _greaseProbes,
      coverId: _coverId,
    );
  }

  _Mode get _mode => !_enabled
      ? _Mode.off
      : _manual
      ? _Mode.manual
      : _Mode.smart;

  /// The exit of the current connection, shown only for the saved region.
  Widget? _status(AppStrings s) {
    final snapshot = app.snapshot;
    if (_scene || !snapshot.isConnected || _saved?.enabled != true) {
      return null;
    }
    final view = ExitLocationView.of(app);
    final source = snapshot.region?.source ?? '';
    final details = [
      if (source.isNotEmpty)
        s.get('region_via').replaceAll('{source}', regionSourceLabel(source)),
      if (snapshot.region?.viaH2Relay == true) s.get('region_h2_warp'),
      if (snapshot.region?.dnsFailed == true)
        "WARP · ${s.get('region_dns_failed')}",
      if (snapshot.region?.systemDns == 'failed')
        "Android · ${s.get('region_dns_failed')}"
      else if (snapshot.region?.systemDns == 'ok')
        'Android DNS · OK',
    ];
    return ContentGroup(
      title: s.get('region_current'),
      children: [
        Padding(
          key: const ValueKey('region-current-exit'),
          padding: RowInsets.row,
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              CountryFlag(countryCode: view.countryCode),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      [
                        view.label,
                        // The page is about WARP, so that tag adds nothing.
                        if (view.mode == ExitMode.manual) ?view.badge,
                      ].join(' · '),
                      style: Theme.of(context).textTheme.titleMedium,
                    ),
                    for (final line in details) ...[
                      const SizedBox(height: 4),
                      Text(
                        line,
                        style: Theme.of(context).textTheme.bodySmall?.copyWith(
                          color: Theme.of(context).colorScheme.onSurfaceVariant,
                        ),
                      ),
                    ],
                  ],
                ),
              ),
            ],
          ),
        ),
      ],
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
    if (!_scene) unawaited(_sources.prefetch(country));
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
    final firefox = app.firefoxRegionClient;
    String available(int count) => "${s.get('gate_servers')} · $count";
    return ContentGroup(
      title: s.get('region_sources'),
      hint: setup && firefox == null ? s.get('region_setup') : null,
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
              ? _sources.gateFailureLabel(s)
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
        if (!_scene && firefox != null)
          LinkRow(
            key: const ValueKey('region-firefox'),
            title: 'Firefox IP Protection',
            subtitle: _sources.firefox == null
                ? s.get('firefox_signin')
                : available(_sources.firefoxTotal),
            icon: LucideIcons.globe,
            onTap: _busy
                ? null
                : () => showFirefoxRegionDialog(context, app, firefox),
          ),
      ],
    );
  }

  bool _current(Object? intent) =>
      mounted &&
      (_scene ||
          app.connectionIntent == intent &&
              sameExitInputs(app.activeProfile, _base));

  Future<void> _apply() async {
    if (_busy || _validation != null || !_dirty) return;
    final strings = app.strings;
    final intent = app.connectionIntent;
    final region = _value;
    final choice = region != null && region.enabled
        ? RegionExit(
            region,
            gateCount: region.automatic && _sources.gateOnly(region.country)
                ? _sources.gateCountries[region.country]
                : null,
          )
        : const DefaultExit();
    if (!await confirmExitChoice(context, app, _base, choice, scene: _scene)) {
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
      final change = exitChange(_base, choice);
      final next = change.profile;
      if (_scene) {
        final lease = region?.node == null ? null : _lease;
        if (identical(lease, _owned)) _owned = null;
        setState(() => _accepted = true);
        await WidgetsBinding.instance.endOfFrame;
        if (mounted) {
          // A scene never stores the shared DNS choice; its editor names the
          // conflict instead.
          Navigator.pop<RegionChoice>(context, (
            profile: next.copyWith(proxy: _base.proxy),
            lease: lease,
          ));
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
      acknowledgeExitChoice(app, _base, choice);
      final saved = await app.saveNetwork(next, changedFields: change.fields);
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
        subtitle: s.get('region_entry_hint'),
        backLabel: s.get('back'),
        contentWidth: 720,
        child: _sources.loading
            ? const LinearProgressIndicator()
            : PanelStack(
                spacing: 28,
                children: [
                  // Sources come first, so say what they are for before any
                  // is downloaded or signed in.
                  RegionExplainer(strings: s, initiallyExpanded: true),
                  _sourceGroup(setup: true),
                ],
              ),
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
        subtitle: s.get('region_entry_hint'),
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
            ?_status(s),
            RegionExplainer(
              strings: s,
              firefox: _sources.firefox != null,
              // Explain before the first region; stay out of the way after.
              initiallyExpanded: _saved?.enabled != true,
            ),
            ContentGroup(
              title: s.get('region_mode'),
              children: [
                Padding(
                  padding: RowInsets.row,
                  child: LayoutBuilder(
                    builder: (context, constraints) => SegmentedButton<_Mode>(
                      key: const ValueKey('region-mode'),
                      direction:
                          constraints.maxWidth < 420 ||
                              MediaQuery.textScalerOf(context).scale(1) > 1.3
                          ? Axis.vertical
                          : Axis.horizontal,
                      showSelectedIcon: false,
                      segments: [
                        for (final (mode, key, icon, label) in const [
                          (
                            _Mode.off,
                            'region-off',
                            LucideIcons.globe,
                            'region_mode_off',
                          ),
                          (
                            _Mode.smart,
                            'region-auto',
                            LucideIcons.mapPin,
                            'region_mode_smart',
                          ),
                          (
                            _Mode.manual,
                            'region-manual',
                            LucideIcons.server,
                            'region_mode_manual',
                          ),
                        ])
                          ButtonSegment<_Mode>(
                            value: mode,
                            icon: Icon(icon, size: 18),
                            label: Text(s.get(label), key: ValueKey(key)),
                          ),
                      ],
                      selected: {_mode},
                      onSelectionChanged: _busy
                          ? null
                          : (selection) => setState(() {
                              final mode = selection.first;
                              _enabled = mode != _Mode.off;
                              if (_enabled) _manual = mode == _Mode.manual;
                              _error = null;
                            }),
                    ),
                  ),
                ),
                Padding(
                  padding: RowInsets.row,
                  child: HintText(
                    s.get(switch (_mode) {
                      _Mode.off => 'region_default_hint',
                      _Mode.smart => 'region_mode_smart_hint',
                      _Mode.manual => 'region_mode_manual_hint',
                    }),
                    key: const ValueKey('region-mode-hint'),
                  ),
                ),
                if (_mode == _Mode.smart) ...[
                  RowTileTheme(
                    child: Padding(
                      padding: RowInsets.tile,
                      child: SwitchListTile.adaptive(
                        key: const ValueKey('region-strict'),
                        contentPadding: EdgeInsets.zero,
                        title: Text(s.get('region_strict')),
                        value: _strict,
                        onChanged: _busy
                            ? null
                            : (v) => setState(() => _strict = v),
                      ),
                    ),
                  ),
                  LinkRow(
                    key: const ValueKey('region-country'),
                    icon: LucideIcons.flag,
                    title: _country == null
                        ? s.get('region_choose')
                        : s.countryName(_country),
                    value: _country,
                    onTap: _busy ? null : _chooseCountry,
                  ),
                  Padding(
                    padding: RowInsets.row,
                    child: HintText(
                      s.get(
                        _sources.firefox == null
                            ? 'region_automatic'
                            : 'firefox_smart',
                      ),
                    ),
                  ),
                ],
                if (_mode == _Mode.manual) ...[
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
                  if (source == ChainSource.socks5Proxy)
                    Padding(
                      padding: RowInsets.row,
                      child: HintText(s.get('region_socks')),
                    ),
                  if (source != null && source != ChainSource.protonVpn)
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
              ],
            ),
            if (_enabled &&
                app.engineCapabilities?.exitRegionRestrictedNetwork == true)
              _restrictedNetworkGroup(s),
            // Only differences from the saved transport need explaining.
            if (_enabled && regionTransportChanges(s, _base).isNotEmpty) ...[
              HintText(
                regionRuntimeHint(s, _base),
                key: const ValueKey('region-transport-hint'),
              ),
            ],
            _sourceGroup(setup: false),
          ],
        ),
      ),
    );
  }

  Widget _restrictedNetworkGroup(AppStrings s) {
    final h2Only = _carrier == RegionCarrierMode.h2Relay;
    final coverClient = app.regionCoverClient;
    final coverSubtitle = _coverMeta != null
        ? '${_coverMeta!.displayName} · ${s.get('region_cover_summary').replaceAll('{packets}', '${_coverMeta!.packetCount}').replaceAll('{ms}', '${_coverMeta!.durationMs}')}'
        : _coverId != null
        ? _coverId!
        : s.get('region_cover_none');
    return ContentGroup(
      title: s.get('region_network_section'),
      children: [
        Theme(
          data: Theme.of(context).copyWith(dividerColor: Colors.transparent),
          child: ExpansionTile(
            key: const PageStorageKey<String>('region-restricted-section'),
            initiallyExpanded: _networkExpanded,
            onExpansionChanged: (open) =>
                setState(() => _networkExpanded = open),
            leading: const Icon(LucideIcons.shieldAlert, size: 18),
            title: Text(s.get('region_network_section')),
            subtitle: Text(s.get('region_network_hint')),
            childrenPadding: EdgeInsets.zero,
            children: [
              Padding(
                padding: RowInsets.row,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Text(
                      s.get('region_carrier_title'),
                      style: Theme.of(context).textTheme.titleSmall,
                    ),
                    const SizedBox(height: 8),
                    LayoutBuilder(
                      builder: (context, constraints) =>
                          SegmentedButton<RegionCarrierMode>(
                            key: const ValueKey('region-carrier'),
                            direction:
                                constraints.maxWidth < 460 ||
                                    MediaQuery.textScalerOf(context).scale(1) >
                                        1.3
                                ? Axis.vertical
                                : Axis.horizontal,
                            showSelectedIcon: false,
                            segments: [
                              ButtonSegment<RegionCarrierMode>(
                                value: RegionCarrierMode.directUdp,
                                icon: const Icon(LucideIcons.zap, size: 16),
                                label: Text(
                                  s.get('region_carrier_direct'),
                                  key: const ValueKey('region-carrier-direct'),
                                ),
                              ),
                              ButtonSegment<RegionCarrierMode>(
                                value: RegionCarrierMode.autoH2Fallback,
                                icon: const Icon(LucideIcons.shield, size: 16),
                                label: Text(
                                  s.get('region_carrier_auto_h2'),
                                  key: const ValueKey('region-carrier-auto-h2'),
                                ),
                              ),
                              ButtonSegment<RegionCarrierMode>(
                                value: RegionCarrierMode.h2Relay,
                                icon: const Icon(LucideIcons.layers, size: 16),
                                label: Text(
                                  s.get('region_carrier_h2_relay'),
                                  key: const ValueKey(
                                    'region-carrier-h2-relay',
                                  ),
                                ),
                              ),
                            ],
                            selected: {_carrier},
                            onSelectionChanged: _busy
                                ? null
                                : (selection) => setState(() {
                                    _carrier = selection.first;
                                    _error = null;
                                  }),
                          ),
                    ),
                    const SizedBox(height: 8),
                    HintText(
                      s.get(switch (_carrier) {
                        RegionCarrierMode.directUdp =>
                          'region_carrier_direct_hint',
                        RegionCarrierMode.autoH2Fallback =>
                          'region_carrier_auto_h2_hint',
                        RegionCarrierMode.h2Relay =>
                          'region_carrier_h2_relay_hint',
                      }),
                      key: const ValueKey('region-carrier-hint'),
                    ),
                  ],
                ),
              ),
              RowTileTheme(
                child: Padding(
                  padding: RowInsets.tile,
                  child: SwitchListTile.adaptive(
                    key: const ValueKey('region-near-edge-pin'),
                    contentPadding: EdgeInsets.zero,
                    title: Text(s.get('region_near_edge_pin')),
                    subtitle: Text(
                      s.get(
                        h2Only
                            ? 'region_near_edge_h2_note'
                            : 'region_near_edge_pin_hint',
                      ),
                    ),
                    value: h2Only ? true : _nearEdgePin,
                    onChanged: _busy || h2Only
                        ? null
                        : (v) => setState(() {
                            _nearEdgePin = v;
                            _error = null;
                          }),
                  ),
                ),
              ),
              if (!h2Only) ...[
                Padding(
                  padding: RowInsets.row,
                  child: Row(
                    key: const ValueKey('region-grease-probes'),
                    crossAxisAlignment: CrossAxisAlignment.center,
                    children: [
                      const Icon(LucideIcons.radio, size: 18),
                      const SizedBox(width: 12),
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              s.get('region_grease_probes'),
                              style: Theme.of(context).textTheme.bodyLarge,
                            ),
                            const SizedBox(height: 2),
                            HintText(s.get('region_grease_probes_hint')),
                          ],
                        ),
                      ),
                      const SizedBox(width: 8),
                      IconButton(
                        key: const ValueKey('region-grease-dec'),
                        icon: const Icon(LucideIcons.minus, size: 16),
                        onPressed: _busy || _greaseProbes <= 0
                            ? null
                            : () => setState(() {
                                _greaseProbes--;
                                _error = null;
                              }),
                      ),
                      SizedBox(
                        width: 28,
                        child: Text(
                          '$_greaseProbes',
                          key: const ValueKey('region-grease-value'),
                          textAlign: TextAlign.center,
                          style: Theme.of(context).textTheme.titleSmall,
                        ),
                      ),
                      IconButton(
                        key: const ValueKey('region-grease-inc'),
                        icon: const Icon(LucideIcons.plus, size: 16),
                        onPressed:
                            _busy ||
                                _greaseProbes >=
                                    ExitRegionSettings.maxGreaseProbes
                            ? null
                            : () => setState(() {
                                _greaseProbes++;
                                _error = null;
                              }),
                      ),
                    ],
                  ),
                ),
                if (coverClient != null)
                  Padding(
                    padding: RowInsets.row,
                    child: Column(
                      key: const ValueKey('region-cover-row'),
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Row(
                          children: [
                            const Icon(LucideIcons.fileCode, size: 18),
                            const SizedBox(width: 12),
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(
                                    s.get('region_cover_title'),
                                    style: Theme.of(
                                      context,
                                    ).textTheme.bodyLarge,
                                  ),
                                  const SizedBox(height: 2),
                                  HintText(
                                    coverSubtitle,
                                    key: const ValueKey('region-cover-summary'),
                                  ),
                                ],
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(height: 8),
                        Wrap(
                          spacing: 8,
                          runSpacing: 8,
                          children: [
                            OutlinedButton.icon(
                              key: const ValueKey('region-cover-import'),
                              onPressed: _busy || _coverBusy
                                  ? null
                                  : _importCover,
                              icon: const Icon(LucideIcons.upload, size: 16),
                              label: Text(s.get('region_cover_import')),
                            ),
                            if (_coverId != null)
                              TextButton.icon(
                                key: const ValueKey('region-cover-remove'),
                                onPressed: _busy || _coverBusy
                                    ? null
                                    : _removeCover,
                                icon: const Icon(LucideIcons.trash2, size: 16),
                                label: Text(s.get('region_cover_remove')),
                              ),
                          ],
                        ),
                        if (_coverError != null) ...[
                          const SizedBox(height: 6),
                          Text(
                            _coverError!,
                            key: const ValueKey('region-cover-error'),
                            style: Theme.of(context).textTheme.bodySmall
                                ?.copyWith(
                                  color: Theme.of(context).colorScheme.error,
                                ),
                          ),
                        ],
                      ],
                    ),
                  ),
              ],
            ],
          ),
        ),
      ],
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
    final theme = Theme.of(context);
    final muted = theme.colorScheme.onSurfaceVariant;
    final totals = sources.totals();
    final countries = sources.rankedCountries(s, query: _search.text);
    // Verified Smart exits, while they still have eligible servers.
    final recent = _search.text.trim().isEmpty
        ? sources.app.recentRegions.where(totals.containsKey).toList()
        : const <String>[];
    Widget heading(String text) => Padding(
      padding: const EdgeInsetsDirectional.fromSTEB(16, 16, 16, 4),
      child: Semantics(
        header: true,
        child: Text(
          text,
          style: theme.textTheme.titleSmall?.copyWith(color: muted),
        ),
      ),
    );
    Widget row(String code, {required String keyPrefix}) {
      final selected = code == widget.selected;
      return ListTile(
        key: ValueKey('$keyPrefix-$code'),
        selected: selected,
        leading: CountryFlag(countryCode: code),
        title: Text(s.countryName(code)),
        subtitle: Text(sources.describe(s, code, totals)),
        trailing: Icon(
          selected ? LucideIcons.circleDot : LucideIcons.circle,
          size: 18,
        ),
        onTap: () => Navigator.pop(context, code),
      );
    }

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
              onSubmitted: (value) {
                final code = value.trim().toUpperCase();
                if (code.length == 2 && totals.containsKey(code)) {
                  Navigator.pop(context, code);
                }
              },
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
                sources.gateFailed
                    ? sources.gateFailureLabel(s)
                    : s.get('gate_empty'),
              ),
            ),
          ),
        if (recent.isNotEmpty) ...[
          SliverToBoxAdapter(child: heading(s.get('region_recent'))),
          SliverList.list(
            children: [
              for (final code in recent) row(code, keyPrefix: 'region-recent'),
            ],
          ),
          SliverToBoxAdapter(child: heading(s.get('region_all'))),
        ],
        SliverList.builder(
          itemCount: countries.length,
          findChildIndexCallback: (key) {
            final index = countries.indexWhere(
              (code) => key == ValueKey('region-country-$code'),
            );
            return index < 0 ? null : index;
          },
          itemBuilder: (context, i) =>
              row(countries[i], keyPrefix: 'region-country'),
        ),
      ],
    );
  }
}
