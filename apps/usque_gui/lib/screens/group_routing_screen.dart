import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/chain_strings.dart';
import '../core/country_strings.dart';
import '../core/iso_countries.dart';
import '../core/operation_uuid.dart';
import '../core/usque_theme.dart';
import '../models/app_models.dart';
import '../services/engine_client.dart';
import '../state/app_controller.dart';
import '../widgets/common.dart';
import '../widgets/controller_selector.dart';
import '../widgets/country_flag.dart';
import '../widgets/exit_picker.dart';
import '../widgets/exit_region.dart';
import '../widgets/save_changes_bar.dart';
import '../widgets/tv_text_input.dart';
import '../widgets/unsaved_changes_guard.dart';
import '../widgets/usque_dialog.dart';

part 'group_routing/edit.dart';
part 'group_routing/home.dart';
part 'group_routing/library.dart';
part 'group_routing/regional.dart';

const _gap = SizedBox(height: UsqueSpace.m);
const _small = SizedBox(height: UsqueSpace.s);

String _exitName(AppStrings s, GroupExit exit, Map<String, String> profiles) {
  return switch (exit.kind) {
    GroupExitKind.home => s.get('region_home_default'),
    GroupExitKind.country => 'WARP · ${s.countryName(exit.country)}',
    GroupExitKind.chain => [
      s.chainSourceLabel(exit.chain!.source),
      ?profiles[exit.chain!.profileId],
    ].join(' · '),
    GroupExitKind.gate => [
      'VPN Gate',
      if (exit.gate!.country.isNotEmpty) s.countryName(exit.gate!.country),
    ].join(' · '),
    GroupExitKind.direct => s.get('gr_direct'),
    GroupExitKind.reject => s.get('gr_block'),
  };
}

int _primaryCount(UsqueProfile profile, GroupRoutingPlan plan) {
  final region = profile.exitRegion;
  final home = switch (region) {
    final selected? when selected.enabled && selected.automatic =>
      GroupExit.country(selected.country),
    _ when profile.chainEnabled && profile.chainSource == ChainSource.vpnGate =>
      GroupExit.gate(profile.vpnGate),
    _ when profile.chainEnabled && profile.chainExit != null => GroupExit.chain(
      profile.chainExit!,
    ),
    _ => const GroupExit.home(),
  };
  return {
    home,
    for (final g in plan.groups)
      if (g.enabled && g.primary.hasPath) g.primary,
  }.length;
}

String _failure(AppStrings s, Object error) {
  final code = error is EngineException ? error.code : '';
  return _failureCode(s, code);
}

String _failureCode(AppStrings s, Object? code) {
  return s.get(switch (code) {
    'MRS_WAITING_FOR_WARP' => 'gr_protected',
    'MRS_INVALID_URL' => 'gr_invalid_url',
    'MRS_DOWNLOAD_FAILED' => 'gr_download_failed',
    'MRS_TYPE_CHANGED' => 'gr_type_changed',
    'MRS_LIMIT' || 'MRS_INVALID' || 'MRS_UNSUPPORTED' => 'gr_invalid',
    'GROUP_ROUTING_CHANGED' => 'gr_outdated',
    _ => 'operation_failed',
  });
}

void _tell(BuildContext context, String message) {
  ScaffoldMessenger.maybeOf(context)
    ?..hideCurrentSnackBar()
    ..showSnackBar(SnackBar(content: Text(message)));
}

Future<Map<String, String>> _profileNames(AppController app) async {
  try {
    final result = await app.chainProfile({'action': 'list'});
    return {for (final profile in result.profiles) profile.id: profile.name};
  } on Object {
    return const {};
  }
}

Future<T?> _page<T>(BuildContext context, Widget child) =>
    Navigator.of(context).push<T>(MaterialPageRoute<T>(builder: (_) => child));

class GroupRoutingScreen extends StatefulWidget {
  const GroupRoutingScreen({required this.controller, super.key});
  final AppController controller;
  @override
  State<GroupRoutingScreen> createState() => _GroupRoutingScreenState();
}

class _GroupRoutingScreenState extends State<GroupRoutingScreen> {
  AppController get app => widget.controller;
  AppStrings get s => app.strings;
  late final _account = app.activeProfileId;
  late GroupRoutingPlan _savedPlan;
  late GroupRoutingPlan plan;
  final _host = TextEditingController();
  final _ip = TextEditingController();
  Map<String, String> _profiles = const {};
  _Observation _live = const _Observation();
  Timer? _nextPoll;
  String? _error;
  bool _busy = false;
  bool _saved = false;
  int _version = 0;
  String? _preview;
  bool get _dirty => plan != _savedPlan;
  bool get _stale =>
      app.activeProfileId != _account ||
      (app.activeProfile.groupRouting?.revision ?? 0) != _savedPlan.revision;

  @override
  void initState() {
    super.initState();
    _savedPlan = plan =
        app.activeProfile.groupRouting ?? const GroupRoutingPlan();
    unawaited(_reload());
  }

  @override
  void dispose() {
    _nextPoll?.cancel();
    _ip.dispose();
    _host.dispose();
    super.dispose();
  }

  Future<void> _reload({bool statusOnly = false}) async {
    _nextPoll?.cancel();
    if (!mounted) return;
    if (statusOnly &&
        (!app.routingStatusVisible ||
            ModalRoute.of(context)?.isCurrent == false ||
            !_savedPlan.enabled ||
            !(_savedPlan.preconnect || _observeSession(app.snapshot)))) {
      _scheduleStatus();
      return;
    }
    final version = ++_version;
    final status = await _readObservation(app);
    if (!mounted || version != _version) return;
    final profiles = statusOnly ? _profiles : await _profileNames(app);
    if (!mounted || version != _version) return;
    setState(() {
      _profiles = profiles;
      _live = status;
    });
    _scheduleStatus();
  }

  void _scheduleStatus() {
    _nextPoll?.cancel();
    if (!mounted || !_savedPlan.enabled) return;
    _nextPoll = Timer(
      const Duration(seconds: 4),
      () => unawaited(_reload(statusOnly: true)),
    );
  }

  void _change(GroupRoutingPlan next) {
    setState(() {
      plan = next;
      _saved = false;
      _error = null;
      _preview = null;
    });
  }

  Future<void> _run(Future<void> Function() action) async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _error = null;
      _saved = false;
    });
    try {
      await action();
    } on Object catch (e) {
      if (mounted) setState(() => _error = _failure(s, e));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _save() async {
    if (_busy || !_dirty) return;
    if (_stale) {
      setState(() => _error = s.get('gr_outdated'));
      return;
    }
    final modeChanged = plan.enabled != _savedPlan.enabled;
    final changedExits =
        _savedPlan.enabled &&
        _savedPlan.groups.any((group) {
          if (!group.enabled) return false;
          final updated = plan.group(group.id);
          return updated == null ||
              !updated.enabled ||
              group.primary != updated.primary ||
              group.requireUdp != updated.requireUdp ||
              !listEquals(group.backups, updated.backups);
        });
    if (_observeSession(app.snapshot) &&
        (modeChanged || changedExits) &&
        !await confirmExitChange(
          context,
          s,
          s.get(modeChanged ? 'gr_reconnect' : 'gr_rule_effect'),
          title: s.get('gr_title'),
          icon: LucideIcons.route,
        )) {
      return;
    }
    if (!mounted || _stale || !_dirty) return;
    await _run(_apply);
  }

  Future<void> _apply() async {
    if (!await app.saveGroups(plan)) {
      if (mounted) {
        setState(
          () => _error = _stale
              ? s.get('gr_outdated')
              : app.lastError ?? s.get('changes_failed'),
        );
      }
      return;
    }
    if (!mounted) return;
    setState(() {
      _savedPlan = plan = plan.copyWith(revision: plan.revision + 1);
      _saved = true;
    });
    await _reload();
  }

  Future<void> _edit([RoutingGroup? group]) async {
    final result = await _page<RoutingGroup>(
      context,
      _GroupEditor(app: app, initial: group, profiles: _profiles),
    );
    if (!mounted || result == null) return;
    _change(plan.replace(result));
    unawaited(_reload());
  }

  Future<void> _remove(RoutingGroup group) async {
    final accepted = await showDialog<bool>(
      context: context,
      builder: (ctx) => UsqueDialog(
        title: group.name,
        icon: LucideIcons.trash2,
        danger: true,
        content: Text(s.get('gr_delete')),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(ctx),
            child: Text(s.get('cancel')),
          ),
          FilledButton(
            style: dangerButtonStyle(ctx),
            onPressed: () => Navigator.pop(ctx, true),
            child: Text(s.get('delete')),
          ),
        ],
      ),
    );
    if (mounted && accepted == true) _change(plan.removeGroup(group.id));
  }

  Future<void> _add() async {
    final next = await _page<GroupRoutingPlan>(
      context,
      _Library(app: app, plan: plan, profiles: _profiles),
    );
    if (!mounted || next == null) return;
    _change(next);
    unawaited(_reload());
  }

  Future<void> _test() => _run(() async {
    final host = _host.text.trim();
    final ip = _ip.text.trim();
    final numeric = InternetAddress.tryParse(host) != null;
    final query = <String, Object?>{
      'op': 'preview',
      if (host.isNotEmpty && !numeric) 'host': host,
      if (ip.isNotEmpty || numeric) 'ip': numeric ? host : ip,
    };
    final result = await app.groupCommand({
      ...query,
      'plan': plan.copyWith(enabled: true).toMap(),
    });
    final before = _savedPlan.enabled && _dirty
        ? await app.groupCommand({...query, 'plan': _savedPlan.toMap()})
        : null;
    if (!mounted) return;
    String explain(Map<String, Object?> reply, GroupRoutingPlan current) {
      final decision = reply['decision'] as Map;
      final choice = decision['choice'] as Map;
      final matched = choice['matched'] as Map?;
      final group = current.group(matched?['group'] as String? ?? '');
      final sets = [...current.domains, ...current.ips];
      final name = sets
          .where((b) => b.id == matched?['binding'])
          .firstOrNull
          ?.name;
      final action = switch (choice['action']) {
        'direct' => s.get('gr_direct'),
        'reject' => s.get('gr_block'),
        'group' when group != null => _exitName(s, group.primary, _profiles),
        _ => s.get('region_home_default'),
      };
      final matches = [
        ...(decision['domain_matches'] as List),
        ...(decision['ip_matches'] as List),
      ].whereType<Map<Object?, Object?>>();
      String describeMatch(Map<Object?, Object?> match) {
        final item = sets.where((b) => b.id == match['binding']).firstOrNull;
        if (item == null) return '';
        final kind = switch (match['method']) {
          'exact' => s.get('gr_exact'),
          'suffix' => s.get('gr_suffix'),
          'wildcard' => s.get('gr_wildcard'),
          'keyword' => s.get('gr_keyword'),
          'regex' => s.get('gr_regex'),
          'ip_range' => s.get('gr_ip_range'),
          _ => match['origin'] == 'ip' ? 'IP' : s.get('gr_domain'),
        };
        final list = match['origin'] == 'ip' ? current.ips : current.domains;
        final n = list.indexWhere((b) => b.id == item.id);
        final selected = matched?['binding'] == item.id;
        final label = {item.name, ?current.group(item.group)?.name}.join(' → ');
        return [
          if (selected) '✓',
          kind,
          if (n >= 0) '#${n + 1}',
          if (matches.length > 1 || !selected) label,
        ].join(' · ');
      }

      final reason = switch (choice['reason']) {
        'manual_domain' ||
        'manual_address' ||
        'address_rejected' => 'routing_rules',
        'manual_address_conflict' => 'routing_conflict',
        'protected_address' => 'zt_private_title',
        'name_rejected' => 'routing_ads',
        'region_domain' || 'local_or_region' => 'geo_direct',
        'unidentified_ip' => 'gr_unknown',
        _ => null,
      };
      return [
        {?name, ?group?.name, action}.join(' → '),
        if (reason != null) s.get(reason),
        for (final match in matches) describeMatch(match),
        if (matches.length > 1) s.get('gr_order'),
        if (decision['address_checked'] != true) s.get('gr_reason'),
        if (group != null &&
            _live.revision == current.revision &&
            _live.byId.containsKey(group.id) &&
            !_stale &&
            _savedPlan.group(group.id) == group &&
            group.primary.kind != GroupExitKind.reject)
          _live.describe(group, s, _profiles),
      ].join('\n');
    }

    setState(
      () => _preview = [
        if (before != null)
          '${s.get('routing_current')}\n${explain(before, _savedPlan)}',
        if (before != null) s.get('gr_planned'),
        explain(result, plan),
      ].join('\n\n'),
    );
  });

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: app,
    builder: (context, _) {
      final supported = app.engineCapabilities?.groupRuntime == true;
      final stale = _stale;
      final message = !_dirty && (_saved || app.networkSettingsCanReconnect)
          ? app.networkSettingsMessage
          : null;
      return UnsavedChangesGuard(
        strings: s,
        dirty: _dirty,
        saving: _busy,
        child: SubPage(
          contentWidth: 880,
          title: s.get('gr_title'),
          backLabel: s.get('back'),
          bottomBar: RevealedSaveBar(
            visible:
                _dirty ||
                _busy ||
                _saved ||
                _error != null ||
                message != null ||
                stale,
            child: SaveChangesBar(
              strings: s,
              dirty: _dirty,
              saving: _busy,
              saved: _saved,
              error: stale ? s.get('gr_outdated') : _error,
              statusLabel: message,
              onReconnect: !_dirty && app.networkSettingsCanReconnect
                  ? app.retry
                  : null,
              onSave: stale || _busy || !supported ? null : _save,
              contentWidth: 880,
              matchPageGutter: true,
              saveButtonKey: const ValueKey('group-apply'),
            ),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (stale) ...[
                WarningBanner(
                  title: s.get('gr_title'),
                  message: s.get('gr_outdated'),
                ),
                if (app.activeProfileId == _account)
                  TextButton.icon(
                    icon: const Icon(LucideIcons.refreshCw),
                    onPressed: () => _change(
                      _savedPlan =
                          app.activeProfile.groupRouting ??
                          const GroupRoutingPlan(),
                    ),
                    label: Text(s.get('gr_refresh')),
                  ),
                _gap,
              ],
              if (!supported) HintText(s.get('cc_upgrade')),
              IgnorePointer(
                ignoring: _busy || stale || !supported,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    ContentList(
                      children: [
                        SwitchListTile(
                          key: const ValueKey('groups-enable'),
                          title: Text(s.get('gr_enabled')),
                          subtitle: Text(s.get('gr_intro')),
                          value: plan.enabled,
                          onChanged: supported
                              ? (v) => _change(plan.copyWith(enabled: v))
                              : null,
                        ),
                        SwitchListTile(
                          key: const ValueKey('groups-preconnect'),
                          title: Text(s.get('gr_warm')),
                          subtitle: Text(s.get('gr_cost')),
                          value: plan.enabled && plan.preconnect,
                          onChanged:
                              plan.enabled &&
                                  app.engineCapabilities?.groupPreconnect ==
                                      true
                              ? (v) => _change(plan.copyWith(preconnect: v))
                              : null,
                        ),
                      ],
                    ),
                    _gap,
                    ContentGroup(
                      title: s.get('gr_groups'),
                      hint: plan.enabled
                          ? s
                                .get('gr_preparing_count')
                                .replaceAll(
                                  '{count}',
                                  _primaryCount(
                                    app.activeProfile,
                                    plan,
                                  ).toString(),
                                )
                          : null,
                      children: [
                        for (final (i, group) in plan.groups.indexed)
                          _OrderedLine(
                            key: ValueKey(group.id),
                            label: group.name,
                            summary: [
                              _exitName(s, group.primary, _profiles),
                              if (!group.enabled)
                                s.get('off')
                              else if (!stale &&
                                  _live.revision == _savedPlan.revision &&
                                  _live.byId.containsKey(group.id) &&
                                  group.primary.kind != GroupExitKind.reject &&
                                  !_dirty)
                                _live.describe(group, s, _profiles)
                              else if (group.requireUdp)
                                s.get('gr_udp'),
                            ].join(' · '),
                            leading: _exitIcon(group.primary),
                            index: i,
                            length: plan.groups.length,
                            strings: s,
                            onTap: () => _edit(group),
                            move: (to) => _change(
                              plan.copyWith(groups: _move(plan.groups, i, to)),
                            ),
                            delete: () => _remove(group),
                          ),
                        LinkRow(
                          key: const ValueKey('new-routing-group'),
                          icon: LucideIcons.plus,
                          title: s.get('gr_new'),
                          onTap: plan.groups.length < 32 ? () => _edit() : null,
                        ),
                      ],
                    ),
                    _gap,
                    _RuleList(
                      app: app,
                      plan: plan,
                      onChange: _change,
                      live: _live,
                      onAdd: plan.domains.length + plan.ips.length < 128
                          ? _add
                          : null,
                    ),
                    _gap,
                    FormGroup(
                      title: s.get('gr_preview'),
                      children: [
                        tvTextField(
                          key: const ValueKey('group-test-domain'),
                          controller: _host,
                          decoration: InputDecoration(
                            labelText: s.get('gr_domain'),
                            hintText: 'example.com',
                          ),
                          textDirection: TextDirection.ltr,
                          autocorrect: false,
                          enableSuggestions: false,
                          onChanged: (_) => setState(() => _preview = null),
                        ),
                        _small,
                        tvTextField(
                          key: const ValueKey('group-test-ip'),
                          controller: _ip,
                          decoration: const InputDecoration(
                            labelText: 'IP',
                            hintText: '203.0.113.8',
                          ),
                          textDirection: TextDirection.ltr,
                          autocorrect: false,
                          enableSuggestions: false,
                          onChanged: (_) => setState(() => _preview = null),
                        ),
                        _small,
                        OutlinedButton.icon(
                          onPressed:
                              _host.text.trim().isEmpty &&
                                  _ip.text.trim().isEmpty
                              ? null
                              : _test,
                          icon: const Icon(LucideIcons.search),
                          label: Text(s.get('gr_preview')),
                        ),
                        if (_preview case final message?) ...[
                          _small,
                          Semantics(liveRegion: true, child: Text(message)),
                        ],
                      ],
                    ),
                    _gap,
                    ContentGroup(
                      title: 'DNS',
                      hint: s.get('gr_dns_hint'),
                      children: [
                        RadioGroup<bool>(
                          groupValue: plan.realIp,
                          onChanged: (useRealIp) {
                            if (useRealIp != null) {
                              _change(plan.copyWith(realIp: useRealIp));
                            }
                          },
                          child: Column(
                            children: [
                              RadioListTile<bool>(
                                key: const ValueKey('group-fake-ip'),
                                value: false,
                                title: Text(s.get('gr_fake')),
                              ),
                              RadioListTile<bool>(
                                key: const ValueKey('group-real-ip'),
                                value: true,
                                title: Text(s.get('gr_real')),
                              ),
                            ],
                          ),
                        ),
                        if (!plan.realIp)
                          LinkRow(
                            icon: LucideIcons.listFilter,
                            title: s.get('gr_real_exceptions'),
                            subtitle:
                                '${s.get('gr_domains')} · ${plan.realIpDomains.length}',
                            onTap: () async {
                              final input = await _text(
                                context,
                                s,
                                s.get('gr_real_exceptions'),
                                value: plan.realIpDomains.join('\n'),
                                multiline: true,
                              );
                              if (mounted && input != null) {
                                _change(
                                  plan.copyWith(
                                    realIpDomains: input
                                        .split(RegExp(r'[\s,]+'))
                                        .map((v) => v.toLowerCase())
                                        .where((v) => v.isNotEmpty)
                                        .toSet()
                                        .toList(),
                                  ),
                                );
                              }
                            },
                          ),
                        SwitchListTile(
                          key: const ValueKey('group-strict-ip'),
                          title: Text(s.get('gr_unknown')),
                          value: plan.blockUnidentified,
                          onChanged: (v) =>
                              _change(plan.copyWith(blockUnidentified: v)),
                        ),
                      ],
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      );
    },
  );
}
