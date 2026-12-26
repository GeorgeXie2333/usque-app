import 'dart:async';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';
import '../core/app_strings.dart';
import '../core/chain_strings.dart';
import '../core/country_strings.dart';
import '../core/user_facing_errors.dart';
import '../models/app_models.dart';
import '../state/app_controller.dart';
import '../state/exit_choice.dart';
import '../state/exit_region_sources.dart';
import '../state/scenario_gate_leases.dart';
import '../widgets/chain_editor_layout.dart';
import '../widgets/common.dart';
import '../widgets/controller_selector.dart';
import '../widgets/country_flag.dart';
import '../widgets/desktop_shortcuts.dart';
import '../widgets/exit_region.dart';
import '../widgets/tv_text_input.dart';
import '../widgets/unsaved_changes_guard.dart';
import '../widgets/vpn_gate_filters.dart';
import '../widgets/vpn_gate_server_row.dart';
import '../widgets/vpn_gate_summary.dart';

typedef _GateView = ({
  String catalogId,
  ConnectionPhase phase,
  VpnGateStatus gate,
  ChainExitStatus chain,
  bool tcpSupported,
  bool favoritesSupported,
  bool countrySupported,
  String? networkMessage,
  bool refreshingNetworkSettings,
});

/// VPN Gate source editor hosted by the shared chain proxy page.
class VpnGateChainEditor extends StatefulWidget {
  const VpnGateChainEditor({
    required this.controller,
    required this.chainPageBuilder,
    this.active = true,
    this.leaveGuardKey,
    this.now = DateTime.now,
    this.initialDraft,
    this.initialServer,
    this.initialEnabled,
    this.onDraftChanged,
    this.downloadOnFirstVisit = true,
    this.allowCountry = true,
    this.otherPending = false,
    this.draftProfile,
    this.onDraftSelected,
    this.preparedGateDraft,
    this.onDraftGateLease,
    this.retainedGateDraft,
    this.onRetainPreparedGate,
    super.key,
  });
  final AppController controller;
  final bool active;

  /// The exit-region picker requires an explicit first download. Its parent
  /// can already have been set up using only a Proton account.
  final bool downloadOnFirstVisit;

  /// Offers any working node of a country beside one pinned node.
  final bool allowCountry;
  final GlobalKey<UnsavedChangesGuardState>? leaveGuardKey;
  final DateTime Function() now;

  /// The chain page owns the heading, enable switch and current connection.
  final ChainPageBuilder chainPageBuilder;

  /// A draft retained by the chain page from an earlier visit to this source.
  final VpnGateSettings? initialDraft;
  final VpnGateServer? initialServer;

  /// The chain page switch as the user last left it under another source.
  final bool? initialEnabled;

  /// Lets the chain page retain the draft across source switches.
  final void Function(VpnGateSettings draft, VpnGateServer? server)?
  onDraftChanged;

  /// Whether another source on the chain page holds an unapplied draft, so
  /// leaving the page still asks before discarding it.
  final bool otherPending;
  final UsqueProfile? draftProfile;
  final ValueChanged<UsqueProfile>? onDraftSelected;
  final ScenarioGateLease? preparedGateDraft;
  final ValueChanged<ScenarioGateLease?>? onDraftGateLease;
  final ScenarioGateLease? retainedGateDraft;
  final ValueChanged<ScenarioGateLease>? onRetainPreparedGate;

  /// Whether [draft] would change what is stored, seen from the chain page.
  static bool chainPending(UsqueProfile profile, VpnGateSettings draft) =>
      draft != chainBaseline(profile);

  /// The stored settings as the chain page sees them: the page switch belongs
  /// to the chain as a whole, and a server counts as selected only while
  /// VPN Gate is the stored source. Looking at this source while another one
  /// is stored is therefore not an edit; picking a server is.
  static VpnGateSettings chainBaseline(UsqueProfile profile) =>
      profile.chainSource == ChainSource.vpnGate
      ? profile.vpnGate.copyWith(enabled: profile.chainEnabled)
      : VpnGateSettings(enabled: profile.chainEnabled);

  @override
  State<VpnGateChainEditor> createState() => _VpnGateChainEditorState();
}

class _VpnGateChainEditorState extends State<VpnGateChainEditor>
    with WidgetsBindingObserver {
  late VpnGateSettings _draft, _baseline;
  VpnGateServer? _draftServer;
  VpnGateSettings? _preparedDraft;
  ScenarioGateLease? _scenePreparedDraft;
  VpnGateDirectory _directory = const VpnGateDirectory();
  // Directory text needs no persisted scroll offset. A storage boundary with
  // no descendant PageStorageKeys keeps its internal scrollables from sharing
  // the page's double offset or the failure tile's bool expansion state.
  final _directoryTextStorage = PageStorageBucket();
  Timer? _hourly, _poll, _ageTick;
  String _country = 'ALL';
  bool _favoritesOnly = false;
  VpnGateSort _sort = VpnGateSort.status;
  final _search = TextEditingController();

  /// The view the user opened. Null follows the draft, and offers countries
  /// before anything is chosen.
  bool? _countryView;
  bool get _countrySupported =>
      widget.allowCountry &&
      _controller.engineCapabilities?.vpnGateCountry == true;
  bool get _byCountry =>
      _countrySupported && (_countryView ?? !_draft.hasSelection);
  String? _nodeOperation, _nodeError;
  String _nodeEpoch = '';
  int _offset = 0, _query = 0;
  int _refreshGeneration = 0;
  Future<void>? _refreshRequest;
  bool _cancellingRefresh = false;
  bool _loading = false,
      _pollingRefresh = false,
      _saving = false,
      _ownsRefresh = false,
      _appResumed = true;
  bool get _foreground => _appResumed && widget.active;
  bool _accepted = false;
  bool get _sceneDraft => widget.draftProfile != null;
  UsqueProfile get _profile => widget.draftProfile ?? _controller.activeProfile;
  ScenarioGateLease? _borrowedReference(VpnGateSettings selection) {
    if (!_sceneDraft || !selection.hasSelection) return null;
    final references = [
      widget.preparedGateDraft,
      widget.retainedGateDraft,
    ].whereType<ScenarioGateLease>().where((value) => value.matches(selection));
    return references
            .where(
              (value) =>
                  value.sourceEpoch ==
                  _controller.networkSettings.state?.sourceEpoch,
            )
            .firstOrNull ??
        references.firstOrNull;
  }

  bool _borrowed(VpnGateSettings selection) =>
      _borrowedReference(selection) != null;
  String? _fetchError, _saveError;
  VpnGateSettings get _stored => VpnGateChainEditor.chainBaseline(_profile);

  /// L4 mode has no UDP chain transport, so UDP nodes cannot be used there.
  bool _l4Blocked(VpnGateServer server) =>
      server.requiresUdp && _profile.dataPlane == DataPlaneMode.l4Proxy;

  /// The enabled draft names a UDP node while L4 mode is active.
  bool get _modeConflict =>
      _draft.enabled &&
      (_draftServer?.matches(_draft) ?? false) &&
      _l4Blocked(_draftServer!);
  // A new settings snapshot can refresh a clean draft; it is not an edit.
  bool get _dirty => _draft != _baseline;
  AppController get _controller => widget.controller;

  /// Replaces the draft and reports it to the chain page.
  void _updateDraft(VpnGateSettings draft, VpnGateServer? server) {
    _draft = draft;
    _draftServer = server;
    widget.onDraftChanged?.call(draft, server);
  }

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _baseline = _stored;
    _draft =
        widget.initialDraft ??
        _baseline.copyWith(enabled: widget.initialEnabled);
    _draftServer = widget.initialServer;
    _controller.addListener(_settingsChanged);
    unawaited(_load(refreshIfOld: true));
    _hourly = Timer.periodic(const Duration(hours: 1), (_) {
      if (_foreground &&
          (widget.downloadOnFirstVisit || _directory.fetchedAt != null)) {
        unawaited(_refresh());
      }
    });
    _ageTick = Timer.periodic(const Duration(minutes: 1), (_) {
      if (_foreground) setState(() {});
    });
    _poll = Timer.periodic(const Duration(seconds: 1), (_) {
      if (_foreground &&
          !_loading &&
          !_pollingRefresh &&
          _refreshRequest == null &&
          !_cancellingRefresh &&
          _nodeOperation == null &&
          (_ownsRefresh || _directory.refreshing)) {
        unawaited(_pollRefresh());
      }
    });
  }

  void _settingsChanged() {
    final settings = _stored;
    if (!mounted || _saving || settings == _baseline) return;
    setState(() {
      if (!_dirty) {
        _updateDraft(
          settings,
          _directory.savedServer?.matches(settings) == true
              ? _directory.savedServer
              : null,
        );
      }
      _baseline = settings;
    });
  }

  @override
  void didUpdateWidget(covariant VpnGateChainEditor oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.active != widget.active) _visibilityChanged();
    if (oldWidget.controller == _controller) return;
    _abandonRefresh(oldWidget.controller);
    oldWidget.controller.removeListener(_settingsChanged);
    _controller.addListener(_settingsChanged);
    _baseline = _stored;
    _updateDraft(_baseline, null);
    unawaited(_load(refreshIfOld: true));
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    _appResumed = state == AppLifecycleState.resumed;
    _visibilityChanged();
  }

  void _visibilityChanged() {
    _query++;
    _loading = false;
    if (_foreground) {
      unawaited(_load(refreshIfOld: true));
    } else if (_ownsRefresh) {
      unawaited(_cancelRefresh());
    }
    if (!_foreground && _nodeOperation != null) unawaited(_cancelNode());
  }

  @override
  void dispose() {
    _query++;
    WidgetsBinding.instance.removeObserver(this);
    _controller.removeListener(_settingsChanged);
    _hourly?.cancel();
    _poll?.cancel();
    _ageTick?.cancel();
    _search.dispose();
    if (_nodeOperation != null) unawaited(_cancelNode(rebuild: false));
    if (_scenePreparedDraft case final prepared?
        when widget.onRetainPreparedGate != null) {
      // The chain page retains this source's draft while another source is
      // shown. Its temporary configuration reference must survive with it.
      widget.onRetainPreparedGate!(prepared);
      _scenePreparedDraft = null;
    }
    unawaited(_releaseDraft());
    _abandonRefresh(_controller);
    super.dispose();
  }

  Future<void> _load({bool refreshIfOld = false}) async {
    if (!mounted || !_foreground) return;
    final query = ++_query;
    final refreshGeneration = _refreshGeneration;
    final startedDuringRefreshRequest = _refreshRequest != null;
    setState(() => _loading = true);
    try {
      final value = await _controller.listVpnGate(
        favoritesOnly: _favoritesOnly,
        countryCode: _country == 'ALL' || _country == 'UNKNOWN'
            ? null
            : _country,
        unknownCountry: _country == 'UNKNOWN',
        offset: _offset,
        sort: _sort,
      );
      if (!mounted ||
          !_foreground ||
          query != _query ||
          refreshGeneration != _refreshGeneration) {
        return;
      }
      if (_offset > 0 && _offset >= value.total) {
        _offset = 0;
        await _load(refreshIfOld: refreshIfOld);
        return;
      }
      setState(() {
        _directory = value;
        _fetchError = null;
        if (!startedDuringRefreshRequest &&
            _refreshRequest == null &&
            value.refreshFinished) {
          _ownsRefresh = false;
        }
        if (_draftServer == null &&
            value.savedServer?.matches(_draft) == true) {
          _draftServer = value.savedServer;
        }
      });
      if (refreshIfOld &&
          (value.fetchedAt == null
              ? widget.downloadOnFirstVisit
              : widget.now().difference(value.fetchedAt!) >
                    const Duration(hours: 1))) {
        await _refresh();
      }
    } on Object {
      if (mounted && query == _query) {
        setState(
          () => _fetchError = _controller.strings.get('gate_fetch_error'),
        );
      }
      if (refreshIfOld &&
          widget.downloadOnFirstVisit &&
          mounted &&
          query == _query) {
        await _refresh();
      }
    } finally {
      if (mounted && query == _query) setState(() => _loading = false);
    }
  }

  Future<void> _pollRefresh() async {
    final query = _query;
    _pollingRefresh = true;
    try {
      // A directory query validates and sorts the entire pool before paging.
      // Status-only queries bypass that work and keep the visible rows intact.
      final value = await _controller.listVpnGate(statusOnly: true, limit: 1);
      if (!mounted ||
          !_foreground ||
          query != _query ||
          _nodeOperation != null) {
        return;
      }
      if (!value.refreshing) await _load();
    } on Object {
      if (mounted && _foreground && query == _query && _fetchError == null) {
        setState(
          () => _fetchError = _controller.strings.get('gate_fetch_error'),
        );
      }
    } finally {
      _pollingRefresh = false;
    }
  }

  Future<void> _refresh() async {
    if (!mounted ||
        _ownsRefresh ||
        _cancellingRefresh ||
        !_foreground ||
        _nodeOperation != null ||
        _saving) {
      return;
    }
    final generation = ++_refreshGeneration;
    _query++;
    final controller = _controller;
    setState(() {
      _loading = false;
      _ownsRefresh = true;
      _fetchError = null;
    });
    final request = controller.refreshVpnGate();
    _refreshRequest = request;
    try {
      await request;
    } on Object catch (error) {
      if (mounted && generation == _refreshGeneration) {
        setState(() {
          _ownsRefresh = false;
          _fetchError = userFacingError(controller.strings, error);
        });
      }
    } finally {
      if (identical(_refreshRequest, request)) _refreshRequest = null;
    }
  }

  Future<void> _cancelRefresh() async {
    if (_cancellingRefresh) return;
    final generation = ++_refreshGeneration;
    _query++;
    final controller = _controller;
    final pending = _refreshRequest;
    setState(() {
      _cancellingRefresh = true;
      _loading = false;
    });
    try {
      await _stopRefresh(controller, pending);
    } on Object {
      if (mounted && generation == _refreshGeneration) {
        setState(
          () => _fetchError = _controller.strings.get('gate_fetch_error'),
        );
      }
    }
    if (mounted && generation == _refreshGeneration) {
      setState(() {
        _ownsRefresh = false;
        _cancellingRefresh = false;
      });
      await _load();
    }
  }

  Future<void> _stopRefresh(
    AppController controller,
    Future<void>? pending,
  ) async {
    try {
      await pending;
    } on Object {
      // A failed acknowledgement may still have started the native refresh.
    }
    await controller.refreshVpnGate(cancel: true);
  }

  void _abandonRefresh(AppController controller) {
    _refreshGeneration++;
    if (_ownsRefresh && !_cancellingRefresh) {
      unawaited(
        _stopRefresh(controller, _refreshRequest).catchError((Object _) {}),
      );
    }
    _ownsRefresh = false;
    _cancellingRefresh = false;
    _refreshRequest = null;
  }

  Future<void> _save() async {
    if (_saving || _accepted) return;
    setState(() {
      _saving = true;
      _saveError = null;
    });
    final target = _draft;
    final account = _controller.activeProfile.id;
    final intent = _controller.connectionIntent;
    // A country has no fixed configuration to prepare.
    if (target.hasSelection &&
        (target.enabled || _sceneDraft) &&
        !await (_sceneDraft
            ? _prepareSceneSelection(target)
            : _runNode('prepare', target.serverId, target.configSha256))) {
      if (mounted) setState(() => _saving = false);
      return;
    }
    if (!mounted ||
        account != _controller.activeProfile.id ||
        intent != _controller.connectionIntent ||
        target != _draft) {
      if (mounted) setState(() => _saving = false);
      return;
    }
    final base = _profile;
    final choice = ChainExit.gate(
      target.configured
          ? target
          : base.vpnGate.copyWith(enabled: target.enabled),
    );
    if (_sceneDraft) {
      setState(() {
        _saving = false;
        _accepted = true;
      });
      await WidgetsBinding.instance.endOfFrame;
      if (!mounted) return;
      // The parent scene now owns this prepared reference until it is saved or
      // discarded. Releasing it while popping this subpage could collect the
      // chosen configuration before the scene transaction retains it.
      final lease = target.hasSelection
          ? _scenePreparedDraft ?? _borrowedReference(target)
          : null;
      widget.onDraftGateLease?.call(lease);
      _scenePreparedDraft = null;
      widget.onDraftSelected!(
        base.copyWith(vpnGate: choice.gate, chainExit: choice.chain),
      );
      return;
    }
    if (!await confirmExitChoice(context, _controller, base, choice) ||
        !mounted ||
        intent != _controller.connectionIntent ||
        !sameExitInputs(_controller.activeProfile, base)) {
      if (mounted) setState(() => _saving = false);
      return;
    }
    acknowledgeExitChoice(_controller, base, choice);
    final change = exitChange(base, choice);
    final saved = await _controller.saveNetwork(
      change.profile,
      changedFields: change.fields,
    );
    if (!mounted) return;
    setState(() {
      _saving = false;
      if (saved) {
        _baseline = _stored;
        if (_draft != _baseline) {
          _updateDraft(
            _baseline,
            _directory.savedServer?.matches(_baseline) == true
                ? _directory.savedServer
                : _draftServer,
          );
        }
      } else {
        _saveError =
            _controller.networkSettings.saveError == 'VPN_GATE_SELECTION_STALE'
            ? 'gate_select_again'
            : 'gate_save_error';
      }
    });
    if (saved) {
      unawaited(_releaseDraft());
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(
          content: Text(
            _controller.networkSettingsMessage ??
                _controller.strings.get('settings_unknown'),
          ),
        ),
      );
    }
  }

  Future<void> _releaseDraft() async {
    final sceneLease = _scenePreparedDraft;
    _scenePreparedDraft = null;
    if (sceneLease != null) {
      await ScenarioGateLeases.of(_controller).release(sceneLease);
    }
    final selection = _preparedDraft;
    _preparedDraft = null;
    if (selection == null || _borrowed(selection)) return;
    try {
      await _controller.vpnGateNode(
        VpnGateNodeRequest(
          operationId: _controller.newVpnGateOperationId(),
          action: 'release',
          serverId: selection.serverId,
          configSha256: selection.configSha256,
        ),
      );
    } on Object {
      // Service startup also sweeps abandoned temporary references.
    }
  }

  Future<bool> _prepareSceneSelection(VpnGateSettings selection) async {
    final previous = _scenePreparedDraft;
    final borrowed = _borrowedReference(selection);
    final lease = await ScenarioGateLeases.of(_controller).ensure(
      selection,
      existing: previous?.matches(selection) == true ? previous : borrowed,
      isCurrent: () =>
          mounted &&
          _foreground &&
          selection.serverId == _draft.serverId &&
          selection.configSha256 == _draft.configSha256,
      prepare: (epoch) => _runNode(
        'prepare',
        selection.serverId,
        selection.configSha256,
        expectedSourceEpoch: epoch,
      ),
    );
    if (!mounted) {
      if (lease != null &&
          !identical(lease, borrowed) &&
          !identical(lease, previous)) {
        unawaited(ScenarioGateLeases.of(_controller).release(lease));
      }
      return false;
    }
    if (lease == null) {
      setState(() => _saveError = 'gate_prepare_error');
      return false;
    }
    _scenePreparedDraft = identical(lease, borrowed) ? null : lease;
    if (previous != null && !identical(previous, lease)) {
      unawaited(ScenarioGateLeases.of(_controller).release(previous));
    }
    return true;
  }

  Future<void> _cancelNode({bool rebuild = true}) async {
    final operation = _nodeOperation;
    final epoch = _nodeEpoch;
    _nodeOperation = null;
    _nodeEpoch = '';
    if (operation == null) return;
    if (mounted && rebuild) setState(() {});
    try {
      await _controller.vpnGateNode(
        VpnGateNodeRequest(
          operationId: operation,
          action: 'cancel',
          expectedSourceEpoch: epoch,
        ),
      );
    } on Object {
      /* A disconnected service cannot complete a UI apply. */
    }
  }

  Future<bool> _runNode(
    String action,
    String id,
    String hash, {
    String expectedHash = '',
    String expectedSourceEpoch = '',
  }) async {
    if (_nodeOperation != null) return false;
    final operation = _controller.newVpnGateOperationId();
    final account = _controller.activeProfile.id;
    final intent = _controller.connectionIntent;
    setState(() {
      _nodeOperation = operation;
      _nodeEpoch = expectedSourceEpoch;
      _nodeError = null;
      _saveError = null;
    });
    try {
      await _controller.vpnGateNode(
        VpnGateNodeRequest(
          operationId: operation,
          action: action,
          serverId: id,
          configSha256: hash,
          expectedFavoriteHash: expectedHash,
          expectedSourceEpoch: expectedSourceEpoch,
        ),
      );
      while (mounted && _nodeOperation == operation && _foreground) {
        if (account != _controller.activeProfile.id ||
            intent != _controller.connectionIntent) {
          await _cancelNode();
          return false;
        }
        final progress = (await _controller.listVpnGate(
          limit: 1,
          statusOnly: true,
        )).nodeProgress;
        if (!mounted || _nodeOperation != operation) return false;
        if (progress.operationId != operation) {
          throw StateError('The node operation was replaced.');
        }
        if (progress.stage == 'complete') {
          if (action == 'prepare' && !_sceneDraft) {
            _preparedDraft = VpnGateSettings(serverId: id, configSha256: hash);
          }
          return true;
        }
        if (progress.stage == 'cancelled') return false;
        if (progress.stage == 'failed') {
          throw StateError(progress.error ?? 'Node preparation failed.');
        }
        await Future<void>.delayed(const Duration(milliseconds: 400));
      }
      return false;
    } on Object catch (error) {
      if (mounted && _nodeOperation == operation) {
        setState(() {
          _saveError = 'gate_prepare_error';
          _nodeError = userFacingError(_controller.strings, error);
        });
      }
      await _cancelNode();
      return false;
    } finally {
      if (mounted && _nodeOperation == operation) {
        setState(() {
          _nodeOperation = null;
          _nodeEpoch = '';
        });
      }
      if (mounted) unawaited(_load());
    }
  }

  Future<void> _favorite(VpnGateServer server, {bool update = false}) async {
    final favorite = server.favorite;
    final selected = _draft.copyWith(enabled: false);
    if (favorite != null &&
        selected.serverId == server.id &&
        selected.configSha256 == favorite.configSha256 &&
        (_sceneDraft || !_borrowed(selected) && _preparedDraft != selected) &&
        _nodeOperation == null) {
      // Retain the user's exact local draft before its favorite is changed.
      if (!await (_sceneDraft
          ? _prepareSceneSelection(selected)
          : _runNode('prepare', server.id, favorite.configSha256))) {
        return;
      }
    }
    if (favorite != null && !update) {
      try {
        await _controller.vpnGateNode(
          VpnGateNodeRequest(
            operationId: _controller.newVpnGateOperationId(),
            action: 'remove_favorite',
            serverId: server.id,
            configSha256: favorite.configSha256,
            expectedFavoriteHash: favorite.configSha256,
          ),
        );
        if (mounted) await _load();
      } on Object {
        if (mounted) setState(() => _saveError = 'gate_prepare_error');
      }
      return;
    }
    await _runNode(
      update ? 'update_favorite' : 'favorite',
      server.id,
      update ? favorite!.latestConfigSha256! : server.configSha256,
      expectedHash: favorite?.configSha256 ?? '',
    );
  }

  @override
  Widget build(BuildContext context) => ControllerSelector<_GateView>(
    controller: _controller,
    active: (_) => _foreground,
    // Throughput and network-quality samples do not change this page.
    selector: (controller) => (
      catalogId: controller.strings.catalogId,
      phase: controller.snapshot.phase,
      gate: controller.snapshot.vpnGate,
      chain: controller.snapshot.chainExit,
      tcpSupported: controller.engineCapabilities?.vpnGateTcp ?? false,
      favoritesSupported:
          controller.engineCapabilities?.vpnGatePoolFavorites ?? false,
      countrySupported: _countrySupported,
      networkMessage: controller.networkSettingsMessage,
      refreshingNetworkSettings: controller.networkSettings.refreshing,
    ),
    builder: (context, _) {
      final strings = _controller.strings;
      final snapshot = _controller.snapshot;
      final refreshing = _ownsRefresh || _directory.refreshing;
      final downloadFailed = !refreshing && _directory.refreshFailed;
      final unavailable =
          _fetchError != null ||
          (downloadFailed && _directory.fetchedAt == null);
      final supported =
          (_controller.engineCapabilities?.vpnGateTcp ?? false) &&
          (_controller.engineCapabilities?.vpnGatePoolFavorites ?? false);
      final onEnabledChanged = _saving || !supported
          ? null
          : (bool enabled) => setState(
              () =>
                  _updateDraft(_draft.copyWith(enabled: enabled), _draftServer),
            );
      final statusLabel = _sceneDraft
          ? null
          : !_dirty ||
                _controller.networkSettings.unconfirmed ||
                _controller.networkSettings.saveError != null
          ? _controller.networkSettingsMessage
          : null;
      // With nothing to apply or report, the bar would only hold a disabled
      // button, so it appears with the first edit, save or status instead.
      final showBar =
          _sceneDraft ||
          _dirty ||
          _saving ||
          _nodeOperation != null ||
          _nodeError != null ||
          _saveError != null ||
          statusLabel != null ||
          _controller.networkSettings.canRefresh;
      final bottomBar = VpnGateSelectionBar(
        strings: strings,
        onRefresh: !_sceneDraft && _controller.networkSettings.canRefresh
            ? () => _controller.networkSettings.refresh(requireRuntime: true)
            : null,
        refreshing: _controller.networkSettings.refreshing,
        statusLabel: statusLabel,
        draft: _draft,
        savedEnabled: _baseline.enabled,
        dirty: _sceneDraft || _dirty,
        connected: snapshot.isConnected,
        saving: _saving,
        preparing: _nodeOperation != null,
        server: _draftServer,
        saveError: _saveError,
        nodeError: _nodeError,
        saveLabel: _sceneDraft ? strings.get('scenario_choose_exit') : null,
        blockedReason: _modeConflict ? strings.chain('l4') : null,
        byCountry: _byCountry,
        onCancel: _cancelNode,
        onApply:
            _saving ||
                _nodeOperation != null ||
                !_sceneDraft && !_dirty ||
                !_sceneDraft && snapshot.isTransitional ||
                _draft.enabled && (!_draft.configured || !supported) ||
                _modeConflict
            ? null
            : _save,
      );
      final onRefresh = _nodeOperation != null || _cancellingRefresh
          ? null
          : refreshing
          ? _cancelRefresh
          : _refresh;
      final now = widget.now();
      final fetchedAt = _directory.sourceFetchedAt;
      final age = fetchedAt == null ? null : now.difference(fetchedAt);
      final theme = Theme.of(context);
      final byCountry = _byCountry;
      final slivers = <Widget>[
        if (_countrySupported) SliverToBoxAdapter(child: _modeSwitch(strings)),
        SliverToBoxAdapter(
          child: FocusTraversalGroup(
            child: ContentSection(
              key: const ValueKey('chain-gate-directory'),
              title: strings.get('gate_servers'),
              gap: 12,
              subtitle: byCountry
                  ? strings.get('exit_gate_country_hint')
                  : '${strings.get('gate_source_metrics')} ${strings.get('gate_tcp_scope')}',
              // Refresh belongs to the list it updates, beside its heading.
              trailing: TextButton.icon(
                key: const ValueKey('vpn-gate-refresh'),
                onPressed: onRefresh,
                icon: Icon(
                  refreshing ? LucideIcons.x : LucideIcons.refreshCw,
                  size: 18,
                ),
                label: Text(
                  strings.get(refreshing ? 'cancel' : 'gate_refresh'),
                ),
              ),
              children: [
                Text(
                  key: const ValueKey('vpn-gate-list-age'),
                  '${strings.get('gate_source_fetched')}: ${vpnGateObservationAge(fetchedAt, now, strings)}',
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
                if (age != null && age > const Duration(hours: 3))
                  Padding(
                    padding: const EdgeInsets.only(top: 4),
                    child: InlineStatus(
                      label: strings.get(
                        age > const Duration(hours: 24)
                            ? 'gate_source_very_old'
                            : 'gate_source_old',
                      ),
                      tone: StatusTone.warning,
                    ),
                  ),
                const SizedBox(height: 16),
                if (_fetchError != null || downloadFailed)
                  Padding(
                    padding: const EdgeInsets.only(bottom: 16),
                    child: WarningBanner(
                      title: _fetchError != null
                          ? strings.get('error_generic')
                          : [
                              strings.get('gate_fetch_error'),
                              ?_directory.failedSource,
                            ].join(' · '),
                      message:
                          _fetchError ??
                          [
                            if (_directory.fetchedAt case final received?) ...[
                              strings.get('gate_cached'),
                              '${strings.get('gate_received')} · ${_time(received)}',
                            ] else
                              strings.get('gate_no_cache'),
                            if (!snapshot.isConnected)
                              strings.get('gate_download_help'),
                          ].join('\n'),
                      danger: unavailable,
                    ),
                  ),
                if (byCountry)
                  ..._countryHeader(strings)
                else
                  VpnGateFilters(
                    strings: strings,
                    favoritesOnly: _favoritesOnly,
                    favoriteCount: _directory.favoriteCount,
                    country: _country,
                    countries: _directory.countries,
                    onScopeChanged: (favorites) {
                      setState(() {
                        _favoritesOnly = favorites;
                        _country = 'ALL';
                        _offset = 0;
                      });
                      unawaited(_load());
                    },
                    onCountryChanged: _saving
                        ? null
                        : (country) {
                            setState(() {
                              _country = country;
                              _offset = 0;
                            });
                            unawaited(_load());
                          },
                    sort: _sort,
                    onSortChanged: _saving
                        ? null
                        : (sort) {
                            setState(() {
                              _sort = sort;
                              _offset = 0;
                            });
                            unawaited(_load());
                          },
                  ),
                if (_loading || refreshing)
                  const LinearProgressIndicator(minHeight: 2),
                if (!byCountry &&
                    _directory.servers.isEmpty &&
                    !_loading &&
                    !refreshing &&
                    !unavailable)
                  Padding(
                    padding: const EdgeInsets.symmetric(vertical: 24),
                    child: Text(
                      strings.get(
                        _favoritesOnly ? 'gate_favorites_empty' : 'gate_empty',
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ),
        if (byCountry)
          SliverList.list(
            children: _countryRows(strings, unavailable: unavailable),
          )
        else
          SliverList.builder(
            itemCount: _directory.servers.length,
            findChildIndexCallback: (key) {
              if (key is! ValueKey<(String, String)>) return null;
              final index = _directory.servers.indexWhere(
                (server) => (server.id, server.configSha256) == key.value,
              );
              return index < 0 ? null : index;
            },
            itemBuilder: (context, index) =>
                _serverRow(_directory.servers[index], strings),
          ),
        SliverToBoxAdapter(
          child: PanelStack(
            spacing: 28,
            children: [
              if (!byCountry)
                Wrap(
                  alignment: WrapAlignment.spaceBetween,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Text(
                      strings
                          .get('gate_paging')
                          .replaceAll(
                            '{current}',
                            '${_directory.total == 0 ? 0 : _offset + 1}–${_offset + _directory.servers.length}',
                          )
                          .replaceAll('{total}', '${_directory.total}'),
                    ),
                    Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        IconButton(
                          tooltip: strings.get('gate_previous'),
                          onPressed: _offset == 0 || _loading
                              ? null
                              : () {
                                  setState(
                                    () => _offset = (_offset - 50).clamp(
                                      0,
                                      _directory.total,
                                    ),
                                  );
                                  unawaited(_load());
                                },
                          icon: const Icon(LucideIcons.chevronLeft),
                        ),
                        IconButton(
                          tooltip: strings.get('gate_next'),
                          onPressed:
                              _offset + _directory.servers.length >=
                                      _directory.total ||
                                  _loading
                              ? null
                              : () {
                                  setState(() => _offset += 50);
                                  unawaited(_load());
                                },
                          icon: const Icon(LucideIcons.chevronRight),
                        ),
                      ],
                    ),
                  ],
                ),
              // Provenance and licensing stay one tap away instead of
              // trailing the list as a second section.
              ContentSection(
                children: [
                  ExpansionTile(
                    key: const PageStorageKey<String>(
                      'vpn-gate-source-details',
                    ),
                    tilePadding: EdgeInsets.zero,
                    title: Text(strings.get('gate_directory')),
                    expandedCrossAxisAlignment: CrossAxisAlignment.stretch,
                    childrenPadding: const EdgeInsets.only(bottom: 12),
                    children: [
                      Text(
                        '${strings.get('gate_source_fetched')}: ${_time(_directory.sourceFetchedAt)}',
                      ),
                      Text(
                        '${strings.get('gate_received')}: ${_directory.fetchedAt?.toLocal().toString().split('.').first ?? '—'}',
                      ),
                      PageStorage(
                        bucket: _directoryTextStorage,
                        child: SelectableText(
                          '${strings.get('gate_source')}: ${_directory.sourceUrl ?? '—'}',
                        ),
                      ),
                      Text(
                        strings.get(
                          _directory.fetchedAt == null
                              ? 'gate_no_cache'
                              : _directory.cached
                              ? 'gate_cached'
                              : 'gate_verified',
                        ),
                      ),
                      Text(strings.get('gate_freshness')),
                      Align(
                        alignment: AlignmentDirectional.centerStart,
                        child: TextButton(
                          onPressed: () => showLicensePage(
                            context: context,
                            applicationName: 'Usque',
                          ),
                          child: Text(
                            MaterialLocalizations.of(context).licensesPageTitle,
                          ),
                        ),
                      ),
                    ],
                  ),
                  if (_directory.failures.isNotEmpty)
                    ExpansionTile(
                      key: const PageStorageKey<String>(
                        'vpn-gate-directory-failures',
                      ),
                      title: Text(strings.get('gate_fetch_error')),
                      children: [
                        for (final failure in _directory.failures)
                          Padding(
                            padding: const EdgeInsets.all(8),
                            child: PageStorage(
                              bucket: _directoryTextStorage,
                              child: SelectableText(failure),
                            ),
                          ),
                      ],
                    ),
                ],
              ),
            ],
          ),
        ),
      ];
      final page = widget.chainPageBuilder(
        enabled: _draft.enabled,
        onEnabledChanged: onEnabledChanged,
        bottomBar: showBar ? bottomBar : null,
        warning: !supported
            ? WarningBanner(
                title: strings.get('error_generic'),
                message: strings.vpnGateUnsupported,
              )
            : null,
        slivers: slivers,
      );
      final refreshable = PageShortcut(
        activator: const SingleActivator(LogicalKeyboardKey.f5),
        onInvoke: _nodeOperation != null || _cancellingRefresh || refreshing
            ? null
            : () => unawaited(_refresh()),
        child: page,
      );
      return UnsavedChangesGuard(
        key: widget.leaveGuardKey,
        strings: strings,
        dirty: !_accepted && (_dirty || widget.otherPending),
        saving: _saving,
        child: RadioGroup<(String, String)>(
          groupValue: _draft.country.isNotEmpty
              ? (_countryRow, _draft.country)
              : (_draft.serverId, _draft.configSha256),
          onChanged: (value) {
            if (value == null || _saving || _nodeOperation != null) {
              return;
            }
            if (value.$1 == _countryRow) {
              _selectCountry(value.$2);
              return;
            }
            final server = _directory.servers
                .where((server) => (server.id, server.configSha256) == value)
                .firstOrNull;
            if (server != null && !_l4Blocked(server)) _selectServer(server);
          },
          child: refreshable,
        ),
      );
    },
  );

  /// Country rows share the page's radio group with the server rows.
  static const _countryRow = 'country';

  Widget _modeSwitch(AppStrings strings) => Padding(
    padding: const EdgeInsets.only(bottom: 20),
    child: LayoutBuilder(
      builder: (context, constraints) => SegmentedButton<bool>(
        key: const ValueKey('vpn-gate-mode'),
        direction:
            constraints.maxWidth < 320 ||
                MediaQuery.textScalerOf(context).scale(1) > 1.3
            ? Axis.vertical
            : Axis.horizontal,
        showSelectedIcon: false,
        segments: [
          ButtonSegment(
            value: true,
            icon: const Icon(LucideIcons.mapPin, size: 18),
            label: Text(strings.get('region_mode_smart')),
          ),
          ButtonSegment(
            value: false,
            icon: const Icon(LucideIcons.server, size: 18),
            label: Text(strings.get('region_mode_manual')),
          ),
        ],
        selected: {_byCountry},
        onSelectionChanged: _saving
            ? null
            : (selection) => _showCountries(selection.first),
      ),
    ),
  );

  void _showCountries(bool countries) {
    // Favorites carry no current test results to count.
    final reload = countries && _favoritesOnly;
    setState(() {
      _countryView = countries;
      if (reload) {
        _favoritesOnly = false;
        _offset = 0;
      }
    });
    if (reload) unawaited(_load());
  }

  Map<String, int> get _countryCounts =>
      ExitRegionSources.verifiedGateCountries(_directory);

  List<Widget> _countryHeader(AppStrings strings) => [
    if (_profile.dataPlane == DataPlaneMode.l4Proxy)
      HintText(strings.get('gate_udp_l4')),
    if (_countryCounts.length > 8)
      Padding(
        padding: const EdgeInsets.only(bottom: 8),
        child: tvTextField(
          key: const ValueKey('vpn-gate-country-search'),
          controller: _search,
          onChanged: (_) => setState(() {}),
          decoration: InputDecoration(
            isDense: true,
            prefixIcon: const Icon(LucideIcons.search, size: 18),
            hintText: strings.get('geo_search'),
          ),
        ),
      ),
  ];

  List<Widget> _countryRows(AppStrings strings, {required bool unavailable}) {
    final counts = _countryCounts;
    final chosen = _draft.country;
    final listed = ExitRegionSources.rankCountries(
      strings,
      counts,
      query: _search.text,
    );
    if (listed.isEmpty && chosen.isEmpty) {
      return [
        if (!unavailable &&
            !_loading &&
            !_ownsRefresh &&
            !_directory.refreshing)
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 24),
            child: Text(strings.get('gate_empty')),
          ),
      ];
    }
    return [
      // A saved country stays visible after its nodes drop off the list.
      if (chosen.isNotEmpty && !counts.containsKey(chosen))
        _countryTile(strings, chosen, null),
      for (final code in listed) _countryTile(strings, code, counts[code]),
    ];
  }

  Widget _countryTile(AppStrings strings, String code, int? count) =>
      RadioListTile<(String, String)>(
        key: ValueKey('vpn-gate-country-$code'),
        contentPadding: EdgeInsets.zero,
        value: (_countryRow, code),
        enabled: !_saving && _nodeOperation == null,
        title: Row(
          children: [
            CountryFlag(countryCode: code),
            const SizedBox(width: 10),
            Expanded(child: Text(strings.countryName(code))),
          ],
        ),
        subtitle: Text(
          count == null
              ? strings.get('region_none_now')
              : strings.get('exit_nodes_count').replaceAll('{n}', '$count'),
        ),
      );

  void _selectCountry(String code) {
    if (_draft.country != code) unawaited(_releaseDraft());
    setState(() {
      _updateDraft(_draft.copyWith(enabled: true, country: code), null);
      _saveError = null;
    });
  }

  Widget _serverRow(VpnGateServer server, AppStrings strings) {
    final selected = server.matches(_draft);
    final enabled = !_saving && _nodeOperation == null;
    final supported =
        _controller.engineCapabilities?.vpnGatePoolFavorites ?? false;
    final favorite = server.favorite;
    return VpnGateServerRow(
      key: ValueKey((server.id, server.configSha256)),
      server: server,
      strings: strings,
      now: widget.now(),
      selected: selected,
      chainLayout: true,
      l4Blocked: _l4Blocked(server),
      saved:
          _profile.chainSource == ChainSource.vpnGate &&
          _baseline.enabled &&
          server.matches(_baseline),
      current:
          _controller.snapshot.isConnected &&
          _controller.snapshot.chainExit.currentProfile == null &&
          _controller.snapshot.vpnGate.connected &&
          _controller.snapshot.vpnGate.server?.id == server.id &&
          _controller.snapshot.vpnGate.server?.configSha256 ==
              server.configSha256,
      onSelect: !enabled ? null : () => _selectServer(server),
      onFavorite:
          !supported ||
              (favorite == null && (_saving || _nodeOperation != null))
          ? null
          : () => _favorite(server),
      onUpdateFavorite: !supported || _saving || _nodeOperation != null
          ? null
          : () => _favorite(server, update: true),
    );
  }

  /// Choosing a node also turns the chain on in the draft; nothing changes
  /// until the draft is applied.
  void _selectServer(VpnGateServer server) {
    if (!server.matches(_draft)) unawaited(_releaseDraft());
    setState(() {
      _updateDraft(_draft.copyWith(enabled: true, server: server), server);
      _saveError = null;
    });
  }

  String _time(DateTime? value) =>
      value?.toLocal().toString().split('.').first ?? '—';
}
