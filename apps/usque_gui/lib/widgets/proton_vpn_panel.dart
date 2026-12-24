import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/proton_strings.dart';
import '../models/proton_vpn_models.dart';
import '../services/engine_client.dart' show EngineException;
import '../state/app_controller.dart';
import 'chain_editor_layout.dart';
import 'common.dart';
import 'external_link.dart';
import 'proton_server_list.dart';
import 'tv_text_input.dart';
import 'usque_dialog.dart';

/// Native controls around a native-owned, cancellable authentication job.
class ProtonVpnPanel extends StatefulWidget {
  const ProtonVpnPanel({
    required this.controller,
    required this.onChanged,
    this.selectedProfileId,
    this.savedProfileId,
    this.currentProfileId,
    this.currentStatus,
    this.onSelectProfile,
    this.beforeRemove,
    this.selectionEnabled = true,
    this.accountsOnly = false,
    this.externalLinkLauncher,
    this.selectedServerId,
    this.onSelectServer,
    super.key,
  });
  final AppController controller;
  final VoidCallback onChanged;
  final String? selectedProfileId, savedProfileId, currentProfileId;

  /// The running session's label and tone for the current account, so a
  /// failed connection never reads as connected.
  final (String, StatusTone)? currentStatus;
  final ValueChanged<String>? onSelectProfile;
  final Future<bool> Function(List<String>)? beforeRemove;
  final bool selectionEnabled;

  /// Region setup shares the authentication flow without editing the
  /// long-lived chain or its saved server preference.
  final bool accountsOnly;
  final Future<bool> Function(Uri)? externalLinkLauncher;
  final String? selectedServerId;
  final void Function(String profileId, String serverId)? onSelectServer;

  @override
  State<ProtonVpnPanel> createState() => ProtonVpnPanelState();
}

class ProtonVpnPanelState extends State<ProtonVpnPanel> {
  Future<void> logout(String profileId) =>
      _command({'action': 'logout', 'profile_id': profileId});
  Map<Object?, Object?> _job = const {};
  List<Map<Object?, Object?>> _profiles = const [];
  Timer? _timer;
  bool _busy = false;
  bool _launchUnconfirmed = false;
  bool _verifying = false;
  bool _handoffLoading = false;
  String? _serverChanged;

  /// Saved server lists by account. Null marks one that cannot be read.
  final _servers = <String, List<ProtonServer>?>{};
  final _currentLists = <String>{};
  final _serverLoads = <String, Object>{};

  /// Every job but a server choice can change the saved lists.
  bool _jobChangesLists = true;
  int _verificationEpoch = 0;
  Object? _verificationJob, _verificationChallenge;
  Completer<void>? _commandDone;
  String? _error;
  (Object, String, String?)? _verificationFailure;
  final _completedJobs = <String>{};
  final _cancelledJobs = <String>{};
  final _automaticVerifications = <(String, String)>{};
  final _unsupportedVerificationJobs = <String>{};
  final _totp = TextEditingController();
  AppController get _app => widget.controller;
  bool get _serverDrafts =>
      widget.onSelectServer != null &&
      _app.engineCapabilities?.protonServerSwitching == true;
  String p(String key) => _app.strings.proton(key);
  String get _state => _job['state'] as String? ?? '';
  String? get _verificationError {
    final failure = _verificationFailure;
    return failure != null && failure.$1 == _job['id']
        ? _failure(failure.$2)
        : null;
  }

  String get _displayState =>
      _state == 'cancelled' &&
          _verificationError != null &&
          _verificationFailure?.$2 != 'verification_unavailable'
      ? 'failed'
      : _state;
  static const _verificationCodes = {
    'PROTON_VERIFICATION_EXPIRED',
    'PROTON_VERIFICATION_NAVIGATION',
    'PROTON_VERIFICATION_TLS',
    'PROTON_VERIFICATION_BRIDGE',
    'PROTON_VERIFICATION_LOAD',
    'PROTON_VERIFICATION_DOWNLOAD',
    'PROTON_VERIFICATION_HOST_STOPPED',
    'PROTON_VERIFICATION_BUSY',
    'PROTON_VERIFICATION_INVALID',
  };
  static const _runningStates = {
    'running',
    'waiting_totp',
    'waiting_verification',
    'waiting_node',
  };
  bool get _running => _runningStates.contains(_state);
  bool get _blocked => _busy || _launchUnconfirmed || _running || _verifying;
  bool get _remoteUnknown => const {
    'cleanup_failed_remote_state_unknown',
    'worker_failed_remote_state_unknown',
    'revocation_failed_remote_state_unknown',
  }.contains(_job['failure']);

  @override
  void initState() {
    super.initState();
    unawaited(_command({'action': 'get'}));
  }

  void _updatePolling() {
    if ((!_running && !_verifying) || _launchUnconfirmed) {
      _timer?.cancel();
      _timer = null;
      return;
    }
    _timer ??= Timer.periodic(const Duration(seconds: 2), (_) {
      if ((_running || _verifying) &&
          !_launchUnconfirmed &&
          !_busy &&
          !_handoffLoading) {
        unawaited(_command({'action': 'get', 'job_id': _job['id']}));
      }
    });
  }

  @override
  void didUpdateWidget(covariant ProtonVpnPanel oldWidget) {
    super.didUpdateWidget(oldWidget);
    _loadServers();
  }

  @override
  void dispose() {
    _verificationEpoch++;
    _timer?.cancel();
    _totp.clear();
    _totp.dispose();
    unawaited(_app.cancelProtonHumanVerification().catchError((Object _) {}));
    if (_running) unawaited(_cancelJob(_app, _job['id']));
    super.dispose();
  }

  Future<void> _cancelJob(AppController app, Object? jobId) async {
    if (jobId is! String || !_cancelledJobs.add(jobId)) return;
    try {
      final result = await app.protonVpn({'action': 'cancel', 'job_id': jobId});
      result.clearHandoff();
    } on Object {
      // The panel is gone; native expiry still bounds an unconfirmed cancel.
    }
  }

  String _failure(Object? code) => p(switch (code) {
    'wrong_password' ||
    'invalid_totp' ||
    'authentication_failed' ||
    'invalid_credentials' => 'bad_credentials',
    'unsupported_second_factor' => 'unsupported_second_factor',
    'reauthentication_required' => 'reauthentication_required',
    'profile_in_use' => 'profile_in_use',
    'session_busy' => 'session_busy',
    'api_rejected' => 'api_rejected',
    'session_not_allowed' => 'session_not_allowed',
    'credentialless_disabled' => 'credentialless_disabled',
    'guest_unavailable' => 'guest_unavailable_macos',
    'human_verification_invalid' => 'verification_invalid',
    'selected_server_unavailable' => 'selected_server_unavailable',
    'no_free_wireguard_nodes' => 'no_free_nodes',
    'invalid_server_directory' => 'invalid_directory',
    'invalid_client_configuration' => 'invalid_client_configuration',
    'verification_expired' || 'interaction_expired' => 'expired',
    'underlay_changed' => 'underlay_changed',
    'cleanup_failed_remote_state_unknown' ||
    'worker_failed_remote_state_unknown' ||
    'revocation_failed_remote_state_unknown' => 'remote_unknown',
    'rate_limited' => 'rate_limited',
    'api_timeout' || 'api_transport_failed' || 'api_tls_failed' => 'network',
    'verification_unavailable' when !_app.protonHumanVerificationSupported =>
      'verification_unavailable_macos',
    'human_verification_expired' ||
    'human_verification_failed' ||
    'verification_unavailable' => 'verification_failed',
    'warp_identity_required' || 'identity_required' => 'fallback_account',
    'underlay_unavailable' ||
    'underlay_start_failed' ||
    'warp_fallback_timeout' ||
    'warp_fallback_unavailable' ||
    'account_network_unavailable' ||
    'account_network_budget_exhausted' => 'fallback_failed',
    'verification_network_failed' ||
    'verification_proxy_unavailable' => 'verification_failed',
    'unavailable' => 'unavailable',
    _ => 'failed',
  });

  Future<void> _command(
    Map<String, Object?> command, {
    Uint8List? input,
  }) async {
    if (!mounted || _busy || _launchUnconfirmed && command['action'] != 'get') {
      input?.fillRange(0, input.length, 0);
      return;
    }
    final app = _app;
    if (app.engineCapabilities?.protonAccountWarpFallback == true &&
        const {
          'guest',
          'login',
          'refresh',
          'logout',
        }.contains(command['action'])) {
      command = {...command, 'network_policy_version': 1};
    }
    if (command['action'] != 'get') {
      _jobChangesLists = command['action'] != 'choose_server';
    }
    final recoveringLaunch = _launchUnconfirmed && command['action'] == 'get';
    var recoverLaunch = false;
    setState(() {
      _busy = true;
      _error = null;
    });
    final done = Completer<void>();
    _commandDone = done;
    try {
      final result = await app.protonVpn(command, sensitiveInput: input);
      try {
        final metadata = result.metadata;
        final job = metadata['job'];
        if (!mounted) {
          // A launch can finish after dispose, before its job ID was known.
          // A late poll may describe a job already cancelled by dispose.
          // A global recovery read does not establish ownership after leaving:
          // a new panel may already have started a different native job.
          if (!recoveringLaunch &&
              job is Map<Object?, Object?> &&
              _runningStates.contains(job['state'])) {
            unawaited(_cancelJob(app, job['id']));
          }
          return;
        }
        final profiles = metadata['profiles'];
        final error = metadata['error'];
        setState(() {
          if (recoveringLaunch) {
            final knownJob =
                job is Map<Object?, Object?> &&
                job['id'] is String &&
                (job['id'] as String).isNotEmpty &&
                const {
                  ..._runningStates,
                  'completed',
                  'cancelled',
                  'failed',
                }.contains(job['state']);
            // A valid job is still authoritative when its catalogue read failed.
            // An absent job needs a successful, complete status response.
            final noJob =
                metadata.containsKey('job') &&
                job == null &&
                profiles is List &&
                error == null;
            if (knownJob || noJob) _launchUnconfirmed = false;
          }
          if (job is Map<Object?, Object?> && !_launchUnconfirmed) {
            _job = Map<Object?, Object?>.from(job);
          } else if (!_launchUnconfirmed &&
              (error == null || error == 'job_not_found')) {
            _job = const {};
          }
          // Command errors carry empty defaults, not a fresh job/catalogue.
          // Keep the live job visible and polling until a status reply arrives.
          if (profiles is List && error == null) {
            _profiles = profiles
                .whereType<Map<Object?, Object?>>()
                .map((v) => Map<Object?, Object?>.from(v))
                .toList();
          }
          _error = error == null ? null : _failure(error);
        });
        final finished = _job['id'];
        if (_state == 'completed' &&
            finished is String &&
            !_completedJobs.contains(finished) &&
            _jobChangesLists) {
          // The old list stays on screen until the new one has been read.
          _currentLists.clear();
          _serverLoads.clear();
        }
        _loadServers();
        if (_verifying &&
            (_job['id'] != _verificationJob ||
                _job['challenge_id'] != _verificationChallenge ||
                _state != 'waiting_verification')) {
          await _dismissVerification();
        }
        final completedJob = _job['id'];
        if (_state == 'completed' &&
            completedJob is String &&
            _completedJobs.add(completedJob)) {
          widget.onChanged();
        }
      } finally {
        result.clearHandoff();
      }
    } on Object catch (error) {
      if (mounted) {
        // A failed launch reply can leave a live job waiting for input. Read
        // its status once, without resending the credentials or guest request.
        recoverLaunch =
            const {'guest', 'login'}.contains(command['action']) &&
            !(error is EngineException &&
                const {
                  'PROTON_INPUT_TOO_LARGE',
                  'PROTON_INVALID_REQUEST',
                  'PROTON_GUEST_UNAVAILABLE',
                  'PROTON_VERIFICATION_UNAVAILABLE',
                }.contains(error.code));
        setState(() {
          if (recoverLaunch) _launchUnconfirmed = true;
          _error = _launchUnconfirmed
              ? null
              : switch (error is EngineException ? error.code : null) {
                  'PROTON_GUEST_UNAVAILABLE' => _failure('guest_unavailable'),
                  'PROTON_VERIFICATION_UNAVAILABLE' => _failure(
                    'verification_unavailable',
                  ),
                  _ => p('failed'),
                };
        });
      }
    } finally {
      input?.fillRange(0, input.length, 0);
      done.complete();
      if (identical(_commandDone, done)) _commandDone = null;
      if (mounted) {
        setState(() => _busy = false);
        _updateVerification();
        _updatePolling();
      }
    }
    if (recoverLaunch && mounted) await _command({'action': 'get'});
  }

  void _updateVerification() {
    if (!_app.protonHumanVerificationSupported) {
      final job = _job['id'];
      if (_state == 'waiting_verification' &&
          !_busy &&
          !_launchUnconfirmed &&
          job is String &&
          _unsupportedVerificationJobs.add(job)) {
        unawaited(_cancel(verificationFailure: 'verification_unavailable'));
      }
      return;
    }
    if ((defaultTargetPlatform != TargetPlatform.android &&
            _resumeVerificationJob != _job['id']) ||
        _state != 'waiting_verification' ||
        _busy ||
        _launchUnconfirmed ||
        _verifying ||
        _error != null) {
      return;
    }
    final job = _job['id'], challenge = _job['challenge_id'];
    if (job is String &&
        challenge is String &&
        _automaticVerifications.add((job, challenge))) {
      unawaited(_verify());
    }
  }

  void _submitTotp() {
    if (!RegExp(r'^[0-9]{6}$').hasMatch(_totp.text)) {
      setState(() => _error = _failure('invalid_totp'));
      return;
    }
    final input = Uint8List.fromList(utf8.encode(_totp.text));
    _totp.clear();
    unawaited(_command({'action': 'totp', 'job_id': _job['id']}, input: input));
  }

  Future<void> _authenticate({bool guest = false, String? profileId}) async {
    final result = await showDialog<({Uint8List? input})>(
      context: context,
      builder: (_) => _ProtonAuthDialog(
        controller: _app,
        guest: guest,
        externalLinkLauncher: widget.externalLinkLauncher,
      ),
    );
    // Dismissal is distinct from an accepted guest setup with no credentials.
    if (result == null) return;
    final input = result.input;
    if (!mounted || _blocked) {
      input?.fillRange(0, input.length, 0);
      return;
    }
    await _command({
      'action': guest ? 'guest' : 'login',
      'profile_id': ?profileId,
    }, input: input);
  }

  List<String> _related(Map<Object?, Object?> profile) {
    final ids =
        (profile['related_ids'] as List?)?.whereType<String>().toList() ?? [];
    final id = profile['id'];
    if (id is String && !ids.contains(id)) ids.add(id);
    return ids;
  }

  Future<void> _removeAccount(Map<Object?, Object?> profile) async {
    final id = profile['id'];
    if (id is! String || _blocked) return;
    final action = await showDialog<String>(
      context: context,
      builder: (context) => UsqueDialog(
        icon: LucideIcons.trash2,
        danger: true,
        title: p('remove_account'),
        subtitle: profile['name'] as String?,
        content: Text(p('remove_account_confirm')),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context),
            child: Text(_app.strings.get('cancel')),
          ),
          TextButton(
            onPressed: () => Navigator.pop(context, 'forget'),
            child: Text(p('forget_local')),
          ),
          FilledButton(
            style: dangerButtonStyle(context),
            onPressed: () => Navigator.pop(context, 'logout'),
            child: Text(p('sign_out_remove')),
          ),
        ],
      ),
    );
    if (action == null || !mounted || _blocked) return;
    if (!(await widget.beforeRemove?.call(_related(profile)) ?? true) ||
        !mounted) {
      return;
    }
    await _command({'action': action, 'profile_id': id});
  }

  String? _selectedServer(Map<Object?, Object?> profile) =>
      _serverDrafts && _related(profile).contains(widget.selectedProfileId)
      ? widget.selectedServerId ?? profile['server_id'] as String?
      : profile['server_id'] as String?;

  /// The account whose servers are listed.
  Map<Object?, Object?>? get _selectedAccount => widget.accountsOnly
      ? null
      : _profiles
            .where((p) => _related(p).contains(widget.selectedProfileId))
            .firstOrNull;

  /// Reads the saved list of the selected account once. This never refreshes
  /// it, starts sign-in or touches the network.
  void _loadServers() {
    final account = _selectedAccount;
    final id = account?['id'];
    if (id is! String ||
        (account!['server_count'] as int? ?? 0) == 0 ||
        _currentLists.contains(id) ||
        _serverLoads.containsKey(id)) {
      return;
    }
    final load = _serverLoads[id] = Object();
    bool isCurrent() => mounted && identical(_serverLoads[id], load);
    unawaited(() async {
      List<ProtonServer>? servers;
      try {
        final nodes = await loadCachedProtonServers(
          _app,
          id,
          isCurrent: isCurrent,
        );
        servers = [for (final node in nodes) protonServer(node)];
      } on Object {
        // The list says that it is unavailable. The choice stays as it is.
      }
      if (!isCurrent()) return;
      _serverLoads.remove(id);
      _currentLists.add(id);
      setState(() => _servers[id] = servers);
    }());
  }

  Future<void> _selectServer(
    Map<Object?, Object?> profile,
    String choice,
  ) async {
    final id = profile['id'] as String;
    if (_blocked || !widget.selectionEnabled) return;
    if (_serverDrafts) {
      widget.onSelectServer!(id, choice);
      return;
    }
    await _command({
      'action': 'choose_server',
      'profile_id': id,
      'node_id': choice.isEmpty ? null : choice,
    });
    if (mounted && _error == null) setState(() => _serverChanged = id);
  }

  Widget _serverSection(Map<Object?, Object?> profile) {
    final id = profile['id'] as String;
    final current = _related(profile).contains(widget.currentProfileId);
    final known = (profile['server_count'] as int? ?? 0) > 0;
    final servers = _servers[id];
    final hint = Theme.of(context).textTheme.bodySmall?.copyWith(
      color: Theme.of(context).colorScheme.onSurfaceVariant,
    );
    final refresh = _blocked || current
        ? null
        : () => unawaited(_command({'action': 'refresh', 'profile_id': id}));
    return Padding(
      key: ValueKey('proton-servers-$id'),
      padding: const EdgeInsets.only(top: 12),
      child: ContentSection(
        title: p('choose_server'),
        gap: 8,
        trailing: TextButton.icon(
          key: const ValueKey('proton-servers-refresh'),
          onPressed: refresh,
          icon: const Icon(LucideIcons.refreshCw, size: 18),
          label: Text(p(known ? 'refresh_servers' : 'load_servers')),
        ),
        children: [
          if (_serverChanged == id) Text(p('next_connection'), style: hint),
          if (current && !_serverDrafts)
            Text(p('disconnect_to_change'), style: hint),
          if (servers != null)
            ProtonServerList(
              // A search belongs to the list it was typed for.
              key: ValueKey('proton-server-list-$id'),
              strings: _app.strings,
              servers: servers,
              selected: _selectedServer(profile) ?? '',
              onSelect:
                  _blocked ||
                      !widget.selectionEnabled ||
                      current && !_serverDrafts
                  ? null
                  : (choice) => unawaited(_selectServer(profile, choice)),
            )
          else if (_servers.containsKey(id))
            HintText(p('invalid_directory'))
          else if (known)
            const LinearProgressIndicator(minHeight: 2),
        ],
      ),
    );
  }

  Widget _account(Map<Object?, Object?> profile) {
    final id = profile['id'] as String;
    final related = _related(profile);
    final current = related.contains(widget.currentProfileId);
    final count = profile['server_count'] as int? ?? 0;
    final waiting = _blocked;
    if (widget.accountsOnly) {
      final needsLogin = profile['needs_login'] == true;
      return ListTile(
        key: ValueKey('proton-setup-account-$id'),
        contentPadding: EdgeInsets.zero,
        leading: const Icon(LucideIcons.userRound),
        title: Text(profile['name'] as String? ?? p('account')),
        subtitle: Text(
          needsLogin
              ? p('session_requires_login')
              : "${p('available_servers')} · $count",
        ),
        trailing: IconButton(
          tooltip: p(needsLogin ? 'needs_login' : 'refresh_servers'),
          icon: Icon(needsLogin ? LucideIcons.logIn : LucideIcons.refreshCw),
          onPressed: waiting || current
              ? null
              : () => unawaited(
                  needsLogin
                      ? _authenticate(profileId: id)
                      : _command({'action': 'refresh', 'profile_id': id}),
                ),
        ),
      );
    }
    final status = widget.currentStatus;
    // A connected or connecting session already shows that it uses the saved
    // choice; a failed one keeps both facts visible.
    final live =
        current &&
        status != null &&
        (status.$2 == StatusTone.success || status.$2 == StatusTone.brand);
    final tags = <(String, StatusTone)>[
      if (current && status != null) status,
      if (related.contains(widget.savedProfileId) && !live)
        (p('saved_account'), StatusTone.brand),
    ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ChainExitTile<String>(
          value: id,
          tileKey: ValueKey('proton-account-$id'),
          selected: related.contains(widget.selectedProfileId),
          enabled: widget.selectionEnabled && !waiting,
          title: Text(profile['name'] as String? ?? p('account')),
          subtitle: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                profile['needs_login'] == true
                    ? p('session_requires_login')
                    : p('signed_in'),
              ),
              if (tags.isNotEmpty)
                Padding(
                  padding: const EdgeInsets.only(top: 4),
                  child: Wrap(
                    spacing: 12,
                    runSpacing: 4,
                    children: [
                      for (final (label, tone) in tags)
                        InlineStatus(label: label, tone: tone),
                    ],
                  ),
                ),
            ],
          ),
          trailing: PopupMenuButton<String>(
            key: ValueKey('proton-account-menu-$id'),
            tooltip: p('account_actions'),
            enabled: !waiting,
            onSelected: (action) => unawaited(switch (action) {
              'refresh' => _command({'action': 'refresh', 'profile_id': id}),
              'login' => _authenticate(profileId: id),
              _ => _removeAccount(profile),
            }),
            itemBuilder: (_) => [
              PopupMenuItem(
                value: 'refresh',
                enabled: !current,
                child: Text(p('refresh_servers')),
              ),
              if (profile['needs_login'] == true)
                PopupMenuItem(
                  value: 'login',
                  enabled: !current,
                  child: Text(p('needs_login')),
                ),
              PopupMenuItem(
                value: 'remove',
                enabled: !current,
                child: Text(p('remove_account')),
              ),
            ],
          ),
        ),
        if (profile['cleanup_pending'] == true)
          Padding(
            padding: const EdgeInsetsDirectional.only(start: 56),
            child: InlineStatus(
              label: p('cleanup_pending'),
              tone: StatusTone.warning,
            ),
          ),
      ],
    );
  }

  Future<void> _dismissVerification() async {
    _verificationEpoch++;
    _verificationJob = null;
    _verificationChallenge = null;
    try {
      await _app.cancelProtonHumanVerification();
    } on Object {
      // Late results remain invalid even when the native close acknowledgement fails.
    }
    if (mounted) {
      setState(() {
        _verifying = false;
        _handoffLoading = false;
      });
    }
  }

  Future<void> _cancel({
    String? verificationFailure,
    String? verificationCode,
  }) async {
    final jobId = _job['id'];
    setState(() {
      _verificationFailure = jobId != null && verificationFailure != null
          ? (jobId, verificationFailure, verificationCode)
          : null;
    });
    await _dismissVerification();
    await _commandDone?.future;
    if (mounted && _job['id'] == jobId && _running) {
      await _command({'action': 'cancel', 'job_id': jobId});
    }
  }

  bool _currentVerification(int epoch, Object jobId, Object challengeId) =>
      mounted &&
      epoch == _verificationEpoch &&
      _verifying &&
      _state == 'waiting_verification' &&
      _job['id'] == jobId &&
      _job['challenge_id'] == challengeId;

  Object? _resumeVerificationJob;

  Future<void> _verify() async {
    if (!_app.protonHumanVerificationSupported ||
        _busy ||
        _launchUnconfirmed ||
        _verifying) {
      return;
    }
    final jobId = _job['id'], challengeId = _job['challenge_id'];
    if (jobId == null || challengeId == null) return;
    // Manual openings consume the handoff too. A command reply may still
    // contain this challenge until the worker publishes its next snapshot.
    if (jobId is String && challengeId is String) {
      _automaticVerifications.add((jobId, challengeId));
    }
    final epoch = ++_verificationEpoch;
    _verificationJob = jobId;
    _verificationChallenge = challengeId;
    setState(() {
      _verifying = true;
      _handoffLoading = true;
      _error = null;
    });
    Uint8List? answer;
    try {
      final response = await _app.protonVpn({
        'action': 'handoff',
        'job_id': jobId,
        'challenge_id': challengeId,
      });
      try {
        if (!_currentVerification(epoch, jobId, challengeId)) return;
        if (response.sensitiveHandoff.isEmpty) {
          throw StateError('Unavailable handoff');
        }
        setState(() => _handoffLoading = false);
        final nativeAnswer = await _app.completeProtonHumanVerification(
          response.sensitiveHandoff,
        );
        if (nativeAnswer != null) {
          answer = takeProtonSensitiveBytes(nativeAnswer);
        }
      } finally {
        response.clearHandoff();
      }
      await _commandDone?.future;
      if (!_currentVerification(epoch, jobId, challengeId)) return;
      if (answer == null) {
        await _cancel();
      } else {
        if (jsonDecode(utf8.decode(answer))['type'] ==
            'USQUE_VERIFICATION_NETWORK_FAILED') {
          _resumeVerificationJob = jobId;
        }
        await _command({
          'action':
              jsonDecode(utf8.decode(answer))['type'] ==
                  'USQUE_VERIFICATION_NETWORK_FAILED'
              ? 'verification_failed'
              : 'verify',
          'job_id': jobId,
          'challenge_id': challengeId,
        }, input: answer);
      }
    } on Object catch (error) {
      if (_currentVerification(epoch, jobId, challengeId)) {
        final code =
            error is EngineException && _verificationCodes.contains(error.code)
            ? error.code
            : null;
        await _cancel(
          verificationFailure: code == 'PROTON_VERIFICATION_EXPIRED'
              ? 'verification_expired'
              : 'human_verification_failed',
          verificationCode: code?.substring('PROTON_VERIFICATION_'.length),
        );
      }
    } finally {
      answer?.fillRange(0, answer.length, 0);
      if (mounted && epoch == _verificationEpoch) {
        setState(() {
          _verifying = false;
          _handoffLoading = false;
        });
        _updateVerification();
        _updatePolling();
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final strings = _app.strings;
    final nodes = (_job['nodes'] as List? ?? const [])
        .whereType<Map<Object?, Object?>>();
    final canAdd = !_blocked;
    void guest() => unawaited(_authenticate(guest: true));
    void login() => unawaited(_authenticate());
    return ContentSection(
      title: p('accounts'),
      gap: 12,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        spacing: 12,
        children: [
          HintText(p('privacy')),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              // Setup leads while there is no account; afterwards adding
              // another account is a secondary action under one button.
              if (_profiles.isEmpty) ...[
                if (_app.protonGuestLoginSupported)
                  FilledButton.tonal(
                    onPressed: canAdd ? guest : null,
                    child: Text(p('guest')),
                  ),
                OutlinedButton(
                  onPressed: canAdd ? login : null,
                  child: Text(p('login')),
                ),
              ] else
                MenuAnchor(
                  crossAxisUnconstrained: false,
                  menuChildren: [
                    if (_app.protonGuestLoginSupported)
                      MenuItemButton(onPressed: guest, child: Text(p('guest'))),
                    MenuItemButton(onPressed: login, child: Text(p('login'))),
                  ],
                  builder: (context, menu, _) => OutlinedButton.icon(
                    key: const ValueKey('proton-add-account'),
                    onPressed: canAdd
                        ? () => menu.isOpen ? menu.close() : menu.open()
                        : null,
                    icon: const Icon(LucideIcons.userPlus),
                    label: Text(p('add_account')),
                  ),
                ),
              if (_launchUnconfirmed)
                TextButton(
                  onPressed: _busy
                      ? null
                      : () => unawaited(_command({'action': 'get'})),
                  child: Text(strings.get('settings_refresh')),
                ),
              if (_running && !_launchUnconfirmed)
                TextButton(
                  onPressed: _busy || _handoffLoading
                      ? null
                      : () => unawaited(_cancel()),
                  child: Text(strings.get('cancel')),
                ),
            ],
          ),
          if (_busy || _state == 'running' || _verifying)
            const LinearProgressIndicator(minHeight: 2),
          if (_launchUnconfirmed) Text(p('result_unconfirmed')),
          if (_state.isNotEmpty &&
              !_launchUnconfirmed &&
              !(_state == 'failed' &&
                  _job['failure'] == 'verification_unavailable' &&
                  !_app.protonHumanVerificationSupported))
            Semantics(
              liveRegion: true,
              child: Text(
                p(
                  _state == 'running'
                      ? 'working'
                      : _state == 'completed' && _job['profile_id'] == null
                      ? 'removed'
                      : _displayState,
                ),
              ),
            ),
          if (_state == 'waiting_totp' && !_launchUnconfirmed)
            Row(
              children: [
                Expanded(
                  child: tvTextField(
                    controller: _totp,
                    obscureText: true,
                    maxLength: 6,
                    keyboardType: TextInputType.number,
                    inputFormatters: [FilteringTextInputFormatter.digitsOnly],
                    autocorrect: false,
                    enableSuggestions: false,
                    decoration: InputDecoration(labelText: p('totp')),
                  ),
                ),
                const SizedBox(width: 8),
                TextButton(
                  onPressed: _busy ? null : _submitTotp,
                  child: Text(p('submit')),
                ),
              ],
            ),
          if (_state == 'waiting_verification' && !_launchUnconfirmed) ...[
            Text(
              p(
                _app.protonHumanVerificationSupported
                    ? 'verification_hint'
                    : 'verification_unavailable_macos',
              ),
            ),
            if (_app.protonHumanVerificationSupported)
              Align(
                alignment: AlignmentDirectional.centerStart,
                child: FilledButton(
                  onPressed: _busy || _verifying
                      ? null
                      : () => unawaited(_verify()),
                  child: Text(p('verify')),
                ),
              ),
          ],
          if (_state == 'waiting_node' && !_launchUnconfirmed) ...[
            Text(p('choose_node')),
            for (final node in nodes)
              ListTile(
                title: Text(node['name'] as String? ?? ''),
                subtitle: Text(
                  [
                    node['country'],
                    node['city'],
                  ].whereType<String>().where((v) => v.isNotEmpty).join(' · '),
                ),
                onTap: _busy
                    ? null
                    : () => unawaited(
                        _command({
                          'action': 'select_node',
                          'job_id': _job['id'],
                          'node_id': node['id'],
                        }),
                      ),
              ),
          ],
          if (_profiles.isEmpty && !_running && !_launchUnconfirmed)
            Text(p(_app.protonGuestLoginSupported ? 'empty' : 'empty_login')),
          if (_profiles.isNotEmpty) ...[
            RadioGroup<String>(
              groupValue:
                  _profiles
                          .where(
                            (profile) => _related(
                              profile,
                            ).contains(widget.selectedProfileId),
                          )
                          .firstOrNull?['id']
                      as String?,
              onChanged: (id) {
                if (id != null) widget.onSelectProfile?.call(id);
              },
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                spacing: 16,
                children: _profiles.map(_account).toList(),
              ),
            ),
            if (_selectedAccount case final account?) _serverSection(account),
          ],
          if (_error != null ||
              _verificationError != null ||
              _state == 'failed')
            WarningBanner(
              key: const ValueKey('proton-error'),
              title: null,
              message:
                  _error ?? _verificationError ?? _failure(_job['failure']),
              danger: true,
            ),
          if (_state == 'cancelled' && _remoteUnknown)
            WarningBanner(title: null, message: p('cancelled_remote_unknown')),
          if (_verificationFailure?.$3 case final String code
              when _verificationError != null)
            Text('${p('verification_error')}: $code'),
          if (_running && _job['account_network'] == 'warp')
            HintText(
              p(
                _job['network_phase'] == 'starting'
                    ? 'fallback_starting'
                    : 'fallback_active',
              ),
            ),
          if (_job['phase'] case final String phase
              when _state == 'failed' &&
                  const {
                    'anonymous_session',
                    'credentialless',
                    'session_scopes',
                    'protected_user',
                    'vpn_permissions',
                    'session_refresh',
                    'srp_info',
                    'srp_proof',
                    'totp',
                    'directory',
                    'certificate',
                    'secure_storage',
                    'session_revoke',
                  }.contains(phase))
            Text('${p('stage')}: ${p('stage_$phase')}'),
          if (_state == 'failed' &&
              (_job['api_code'] is int || _job['http_status'] is int))
            Text(
              [
                if (_job['api_code'] case final int code
                    when code >= 0 && code <= 999999)
                  'API $code',
                if (_job['http_status'] case final int status
                    when status >= 100 && status <= 599)
                  'HTTP $status',
              ].join(' · '),
            ),
        ],
      ),
    );
  }
}

/// The server an account uses when a chain names none; empty for Automatic.
Future<String?> savedProtonServer(AppController controller, String id) async {
  final response = await controller.protonVpn({'action': 'list'});
  try {
    final accounts = response.metadata['profiles'];
    if (accounts is! List) return null;
    for (final account in accounts.whereType<Map<Object?, Object?>>()) {
      final related = account['related_ids'];
      if (account['id'] == id || related is List && related.contains(id)) {
        return account['server_id'] as String? ?? '';
      }
    }
    return null;
  } finally {
    response.clearHandoff();
  }
}

/// The saved servers of an account, or only [serverId], which the engine picks
/// out of a long list. [selectedIds] keeps several of them.
Future<List<Map<Object?, Object?>>> loadCachedProtonServers(
  AppController controller,
  String id, {
  bool Function()? isCurrent,
  String? serverId,
  Set<String>? selectedIds,
}) async {
  final nodes = <Map<Object?, Object?>>[];
  final seen = <Object?>{};
  var offset = 0, total = 0;
  String? revision;
  do {
    final response = await controller.protonVpn({
      'action': 'servers',
      'profile_id': id,
      'offset': offset,
      'node_id': ?serverId,
    });
    try {
      if (isCurrent != null && !isCurrent()) return [];
      final metadata = response.metadata;
      final page = (metadata['servers'] as List?)
          ?.whereType<Map<Object?, Object?>>()
          .toList();
      final nextTotal = metadata['server_total'];
      final nextRevision = metadata['server_revision'];
      if (metadata['error'] != null ||
          page == null ||
          page.length > 128 ||
          nextTotal is! int ||
          nextTotal < 0 ||
          nextTotal > 20000 ||
          nextRevision is! String ||
          metadata['server_offset'] != offset ||
          offset > nextTotal ||
          offset != 0 && (total != nextTotal || revision != nextRevision) ||
          page.isEmpty && offset < nextTotal) {
        throw const FormatException('Invalid server page');
      }
      total = nextTotal;
      revision = nextRevision;
      offset += page.length;
      if (offset > total) {
        throw const FormatException('Invalid server catalogue');
      }
      for (final node in page) {
        if (!seen.add(node['id'])) {
          throw const FormatException('Invalid server catalogue');
        }
        if (selectedIds == null || selectedIds.contains(node['id'])) {
          nodes.add(node);
        }
      }
    } finally {
      response.clearHandoff();
    }
  } while (offset < total);
  return nodes;
}

class _ProtonAuthDialog extends StatefulWidget {
  const _ProtonAuthDialog({
    required this.controller,
    required this.guest,
    required this.externalLinkLauncher,
  });
  final AppController controller;
  final bool guest;
  final Future<bool> Function(Uri)? externalLinkLauncher;
  @override
  State<_ProtonAuthDialog> createState() => _ProtonAuthDialogState();
}

class _ProtonAuthDialogState extends State<_ProtonAuthDialog> {
  final _username = TextEditingController();
  final _password = TextEditingController();
  bool _accepted = false;
  String? _unopenedUrl;

  Future<void> _open(String url) async {
    final opened = await openExternalLink(
      context,
      widget.controller.strings,
      url,
      launcher: widget.externalLinkLauncher,
    );
    if (mounted) setState(() => _unopenedUrl = opened ? null : url);
  }

  @override
  void dispose() {
    _username.clear();
    _password.clear();
    _username.dispose();
    _password.dispose();
    super.dispose();
  }

  void _submit() {
    if (!_accepted) return;
    if (widget.guest) {
      Navigator.pop(context, (input: null));
      return;
    }
    if (_username.text.isEmpty || _password.text.isEmpty) return;
    final input = Uint8List.fromList(
      utf8.encode(
        jsonEncode({'username': _username.text, 'password': _password.text}),
      ),
    );
    _username.clear();
    _password.clear();
    FocusScope.of(context).unfocus();
    Navigator.pop(context, (input: input));
  }

  @override
  Widget build(BuildContext context) {
    final strings = widget.controller.strings;
    final p = strings.proton;
    return UsqueDialog(
      icon: LucideIcons.user,
      title: p(widget.guest ? 'guest' : 'login'),
      scrollTitle: true,
      content: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          if (widget.guest)
            Text(p('guest_explanation'))
          else ...[
            tvTextField(
              controller: _username,
              autofocus: true,
              autofillHints: const [],
              autocorrect: false,
              enableSuggestions: false,
              decoration: InputDecoration(
                labelText: strings.proton('username'),
              ),
            ),
            const SizedBox(height: 12),
            tvTextField(
              controller: _password,
              obscureText: true,
              autofillHints: const [],
              autocorrect: false,
              enableSuggestions: false,
              decoration: InputDecoration(
                labelText: strings.proton('password'),
              ),
              onSubmitted: (_) => _submit(),
            ),
          ],
          const SizedBox(height: 12),
          HintText(p('independent_client')),
          const SizedBox(height: 8),
          for (final (key, url) in const [
            ('terms', 'https://proton.me/legal/terms'),
            ('privacy_policy', 'https://proton.me/legal/privacy'),
            ('vpn_privacy', 'https://protonvpn.com/privacy-policy'),
          ]) ...[
            ActionRow(
              onTap: () => _open(url),
              child: Row(
                children: [
                  Expanded(
                    child: Text(
                      p(key),
                      style: Theme.of(context).textTheme.titleMedium,
                    ),
                  ),
                  const SizedBox(width: 8),
                  const Icon(LucideIcons.externalLink, size: 20),
                ],
              ),
            ),
            if (_unopenedUrl == url)
              SelectableText(url, textDirection: TextDirection.ltr),
          ],
          CheckboxListTile(
            key: const ValueKey('proton-consent'),
            contentPadding: EdgeInsets.zero,
            controlAffinity: ListTileControlAffinity.leading,
            value: _accepted,
            onChanged: (value) => setState(() => _accepted = value ?? false),
            title: Text(p('consent')),
          ),
        ],
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context),
          child: Text(strings.get('cancel')),
        ),
        FilledButton(
          key: const ValueKey('proton-auth-submit'),
          onPressed: _accepted ? _submit : null,
          child: Text(p(widget.guest ? 'agree_continue' : 'submit')),
        ),
      ],
    );
  }
}
