import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/chain_strings.dart';
import '../core/country_strings.dart';
import '../core/proton_strings.dart';
import '../core/usque_theme.dart';
import '../models/app_models.dart';
import '../models/scenarios.dart';
import '../state/app_controller.dart';
import '../widgets/chain_source_icon.dart';
import '../widgets/common.dart';
import '../widgets/desktop_shortcuts.dart';
import '../widgets/endpoint_subscription_dialog.dart';
import '../widgets/endpoint_subscriptions_view.dart';
import '../widgets/exit_region.dart';
import '../widgets/exit_region_explainer.dart';
import '../widgets/profiles_status.dart';
import '../widgets/proton_vpn_panel.dart' show loadCachedProtonServers;
import '../widgets/usque_dialog.dart';
import '../widgets/zero_trust_endpoint_warning.dart';
import 'profiles_screen.dart'
    show AccountsPage, AccountsScreen, AddAccountButton;
import 'scenario_editor_screen.dart';

class ProfilesScreen extends StatefulWidget {
  const ProfilesScreen({
    required this.controller,
    this.gateObservation = false,
    this.onOpenAccounts,
    super.key,
  });
  final bool gateObservation;
  final AppController controller;
  final VoidCallback? onOpenAccounts;
  @override
  State<ProfilesScreen> createState() => _ProfilesScreenState();
}

class _ProfilesScreenState extends State<ProfilesScreen> {
  AppController get app => widget.controller;
  Map<String, String> _exitNames = {};
  String? _labelsKey;
  int _labelGeneration = 0;

  void _refreshExitNames() {
    final scenes =
        app.scenarios.catalog?.scenarios ?? const <ConnectionScenario>[];
    final refs =
        scenes
            .map((scene) => jsonEncode(scene.settings.values['chain_exit']))
            .toList()
          ..sort();
    final key = '${app.chainLibraryRevision}:${refs.join('|')}';
    if (_labelsKey == key || scenes.isEmpty) return;
    _labelsKey = key;
    final generation = ++_labelGeneration;
    unawaited(() async {
      final names = await scenarioExitNames(
        app,
        settings: scenes.map((scene) => scene.settings.values),
      );
      if (mounted && generation == _labelGeneration) {
        setState(() => _exitNames = names);
      }
    }());
  }

  @override
  void initState() {
    super.initState();
    app.addListener(_changed);
    if (app.scenarios.supported) {
      unawaited(app.scenarios.refresh());
      _refreshExitNames();
    }
    if (app.endpointSubscriptions.supported) {
      unawaited(app.endpointSubscriptions.refresh());
    }
  }

  void _changed() {
    if (!mounted ||
        widget.gateObservation &&
            (app.section != AppSection.profiles || !app.uiVisible)) {
      return;
    }
    setState(() {});
    _refreshExitNames();
  }

  @override
  void dispose() {
    app.removeListener(_changed);
    super.dispose();
  }

  Future<void> _edit({
    ConnectionScenario? scene,
    bool duplicate = false,
  }) async {
    await Navigator.of(context).push<void>(
      MaterialPageRoute(
        builder: (_) => ScenarioEditorScreen(
          controller: app,
          scene: scene,
          duplicate: duplicate,
        ),
      ),
    );
  }

  /// Repair a binding whose account was deleted, keeping the saved settings.
  Future<void> _unbind(ConnectionScenario scene) async {
    await app.scenarios.save(
      previous: scene,
      name: scene.name,
      boundAccountId: null,
      settings: scene.settings,
    );
  }

  Future<void> _remove(ConnectionScenario scene) async {
    final strings = app.strings;
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => UsqueDialog(
        icon: LucideIcons.trash2,
        title: strings.get('scenario_delete_title'),
        subtitle: scene.name,
        danger: true,
        content: Text(strings.get('scenario_delete_body')),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: Text(strings.get('cancel')),
          ),
          FilledButton(
            style: dangerButtonStyle(context),
            onPressed: () => Navigator.pop(context, true),
            child: Text(strings.get('delete')),
          ),
        ],
      ),
    );
    if (confirmed == true) await app.scenarios.delete(scene);
  }

  Future<void> _update(ConnectionScenario scene) async {
    final catalog = app.scenarios.catalog;
    final current = catalog?.currentSettings;
    if (current == null || catalog?.currentAccountId == null) return;
    final binding = scene.boundAccountId == null
        ? null
        : catalog!.currentAccountId;
    final strings = app.strings;
    String account(String? id) =>
        app.profiles
            .where((p) => p.id == id)
            .map(strings.accountName)
            .firstOrNull ??
        strings.get('not_available');
    final fields = current.values.keys
        .where(
          (key) =>
              jsonEncode(current.values[key]) !=
              jsonEncode(scene.settings.values[key]),
        )
        .expand((key) {
          if (key != 'endpoint') return [key];
          final before = scenarioMap(scene.settings.values[key]);
          final after = scenarioMap(current.values[key]);
          return {...before.keys, ...after.keys}
              .where((field) => before[field] != after[field])
              .map((field) => 'endpoint.$field');
        })
        .toList();
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => UsqueDialog(
        icon: LucideIcons.save,
        title: strings.get('scenario_update_current'),
        subtitle: scene.name,
        content: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (binding == null)
                Text(strings.get('scenario_follow_account'))
              else
                _SceneChange(
                  label: strings.get('scenario_bound_account'),
                  from: account(scene.boundAccountId),
                  to: account(binding),
                ),
              if (fields.isNotEmpty) ...[
                const SizedBox(height: 8),
                ContentList(
                  children: [
                    for (final field in fields)
                      _SceneChange(
                        label: scenarioFieldLabel(strings, field),
                        from: scenarioValueLabel(
                          strings,
                          scene.settings.values,
                          field,
                          exitNames: _exitNames,
                          subscriptionNames: _subscriptionNames(),
                        ),
                        to: scenarioValueLabel(
                          strings,
                          current.values,
                          field,
                          exitNames: _exitNames,
                          subscriptionNames: _subscriptionNames(),
                        ),
                      ),
                  ],
                ),
              ],
            ],
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: Text(strings.get('cancel')),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: Text(strings.get('scenario_save')),
          ),
        ],
      ),
    );
    if (confirmed != true) return;
    await app.scenarios.save(
      previous: scene,
      name: scene.name,
      boundAccountId: binding,
      settings: current,
    );
  }

  /// The selected scene's bound account no longer matches the current one.
  bool _bindingDiffers(ConnectionScenario scene) {
    final account = scene.boundAccountId;
    return account != null &&
        app.profiles.any((a) => a.id == account) &&
        account != app.scenarios.catalog?.currentAccountId;
  }

  /// Using the selected scene again only matters when its saved template and
  /// the current or applied state have drifted apart, or the last result is
  /// not a success.
  bool _selectionNeedsUse(ConnectionScenario scene) =>
      app.scenarios.catalog?.templateUpdated == true ||
      _bindingDiffers(scene) ||
      const {
        'scenario_modified',
        'scenario_failed',
        'scenario_unknown',
      }.contains(scenarioStateKey(app));

  /// What sets one scene apart: the exit, the endpoint, any non-default
  /// transport or IP version, and a bound account. Defaults stay unstated.
  List<Widget> _facts(
    ConnectionScenario scene,
    UsqueProfile profile,
    UsqueProfile? account,
  ) {
    final strings = app.strings;
    return [
      _SceneFact(
        icon: profile.chainEnabled ? LucideIcons.route : LucideIcons.globe,
        label: profile.regionEnabled
            ? regionLabel(strings, profile.exitRegion)
            : profile.chainEnabled
            ? scenarioValueLabel(
                strings,
                scene.settings.values,
                profile.chainSource == ChainSource.vpnGate
                    ? 'vpn_gate'
                    : 'chain_exit',
                exitNames: _exitNames,
              )
            : 'WARP',
      ),
      _SceneFact(
        icon: LucideIcons.mapPin,
        label: scenarioFact(
          strings,
          strings.get('endpoint_section'),
          scenarioEndpointLabel(
            strings,
            profile,
            subscriptionNames: _subscriptionNames(),
          ),
        ),
      ),
      if (profile.transport != TransportPolicy.automatic)
        _SceneFact(
          icon: LucideIcons.arrowDownUp,
          label: scenarioFact(
            strings,
            strings.get('transport'),
            strings.get(profile.transport.name),
          ),
        ),
      if (profile.ipPolicy != IpPolicy.automatic)
        _SceneFact(
          icon: LucideIcons.network,
          label: scenarioValueLabel(
            strings,
            scene.settings.values,
            'ip_policy',
          ),
        ),
      if (scene.boundAccountId != null)
        _SceneFact(
          icon: LucideIcons.user,
          label: scenarioFact(
            strings,
            strings.get('scenario_bound_account'),
            account == null
                ? strings.get('not_available')
                : strings.accountName(account),
          ),
        ),
    ];
  }

  Widget _menuItem(IconData icon, String label, {bool danger = false}) {
    final color = danger ? statusToneColor(context, StatusTone.danger) : null;
    return Row(
      children: [
        Icon(icon, size: 18, color: color),
        const SizedBox(width: 12),
        Flexible(
          child: Text(
            label,
            style: color == null ? null : TextStyle(color: color),
          ),
        ),
      ],
    );
  }

  Widget _scene(ConnectionScenario scene) {
    final strings = app.strings;
    final theme = Theme.of(context);
    final state = app.scenarios.catalog;
    final busy = app.scenarios.busy;
    final selected = state?.selectedId == scene.id;
    final account = app.profiles
        .where((a) => a.id == scene.boundAccountId)
        .firstOrNull;
    final invalid = state?.invalidIds.contains(scene.id) == true;
    final bindingMissing = scene.boundAccountId != null && account == null;
    final profile = scene.settings.toProfile(app.activeProfile);
    final subCatalog = app.endpointSubscriptions.catalog;
    final subId = profile.endpointSubscriptionId;
    final sub = subId == null || subCatalog == null
        ? null
        : subCatalog.byId(subId);
    final subMissing =
        app.endpointSubscriptions.supported &&
        subId != null &&
        subCatalog != null &&
        sub == null;
    final targetAccount =
        account ??
        app.profiles
            .where((a) => a.id == state?.currentAccountId)
            .firstOrNull ??
        app.activeProfile;
    final targetTier = app.accountSubscriptionTierFor(targetAccount.id);
    final subTierMismatch =
        app.endpointSubscriptions.supported &&
        sub != null &&
        (targetTier == null || sub.accountTier != targetTier);
    final usable =
        !busy && !invalid && !bindingMissing && !subMissing && !subTierMismatch;
    final details = Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        // The exit's own glyph tells rows apart before their names are read.
        // Selection is not application, so no check mark here.
        IconTheme.merge(
          data: IconThemeData(
            color: selected
                ? theme.colorScheme.primary
                : theme.colorScheme.onSurfaceVariant,
          ),
          child: ExcludeSemantics(
            child: profile.regionEnabled
                ? const Icon(LucideIcons.mapPin, size: 24)
                : profile.chainEnabled
                ? ChainSourceIcon(source: profile.chainSource)
                : const Icon(LucideIcons.cloud, size: 24),
          ),
        ),
        const SizedBox(width: 13),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Wrap(
                spacing: 12,
                runSpacing: 6,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  Text(
                    state?.displayName(scene) ?? scene.name,
                    key: selected
                        ? const ValueKey('profiles-selected-scene')
                        : null,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.titleLarge,
                  ),
                  if (selected) ..._selectionTags(scene),
                ],
              ),
              const SizedBox(height: 8),
              Wrap(
                spacing: 16,
                runSpacing: 6,
                children: _facts(scene, profile, account),
              ),
            ],
          ),
        ),
      ],
    );
    final menu = PopupMenuButton<String>(
      key: ValueKey('scenario-menu-${scene.id}'),
      enabled: !busy,
      onSelected: (value) {
        switch (value) {
          case 'edit':
            unawaited(_edit(scene: scene));
          case 'duplicate':
            unawaited(_edit(scene: scene, duplicate: true));
          case 'delete':
            unawaited(_remove(scene));
        }
      },
      itemBuilder: (_) => [
        PopupMenuItem(
          key: ValueKey('scenario-edit-${scene.id}'),
          value: 'edit',
          child: _menuItem(LucideIcons.pencil, strings.get('edit')),
        ),
        PopupMenuItem(
          value: 'duplicate',
          child: _menuItem(LucideIcons.copy, strings.get('scenario_duplicate')),
        ),
        const PopupMenuDivider(),
        PopupMenuItem(
          value: 'delete',
          child: _menuItem(
            LucideIcons.trash2,
            strings.get('delete'),
            danger: true,
          ),
        ),
      ],
    );
    // Everything that needs attention sits under the row it concerns: why a
    // scene cannot be used, and how a drifted selection is resolved.
    final extras = <Widget>[
      if (bindingMissing) ...[
        _SceneNotice(message: strings.get('scenario_reference_missing')),
        Align(
          alignment: AlignmentDirectional.centerStart,
          child: TextButton.icon(
            key: ValueKey('scenario-rebind-${scene.id}'),
            onPressed: busy ? null : () => _unbind(scene),
            icon: const Icon(LucideIcons.user, size: 18),
            label: Text(strings.get('scenario_follow_account')),
          ),
        ),
      ],
      if (subMissing && !bindingMissing)
        _SceneNotice(message: strings.get('scenario_reference_missing')),
      if (subTierMismatch)
        _SceneNotice(
          message: targetTier == null
              ? strings.get('sub_verify_account')
              : strings
                    .get('sub_tier_mismatch')
                    .replaceAll(
                      '{tier}',
                      strings.subscriptionTierLabel(sub.accountTier),
                    ),
        ),
      if (invalid)
        _SceneNotice(message: strings.get('scenario_settings_invalid')),
      if (selected) ..._selectionExtras(scene, usable: usable),
    ];
    // Using a scene is the row itself. The selected row is not a target:
    // its drift, when there is any, is resolved by the actions under it.
    final content = Padding(
      padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 16),
      child: details,
    );
    return _row(
      selected: selected,
      main: selected
          ? content
          : ActionRow(
              key: ValueKey('scenario-use-${scene.id}'),
              padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 16),
              onTap: usable ? () => _use(scene) : null,
              child: details,
            ),
      menu: menu,
      extras: extras,
    );
  }

  /// The selection marks shared with Accounts (wash and start marker), the
  /// row's main block beside its menu, and anything it must explain below.
  Widget _row({
    required bool selected,
    required Widget main,
    required List<Widget> extras,
    Widget? menu,
  }) {
    final theme = Theme.of(context);
    final tokens = UsqueTokens.of(context);
    return Semantics(
      selected: selected,
      container: true,
      child: Container(
        key: selected ? const ValueKey('profiles-scene-status') : null,
        padding: const EdgeInsetsDirectional.only(start: 2, end: 4),
        decoration: BoxDecoration(
          color: selected
              ? theme.colorScheme.primary.withValues(alpha: tokens.tint * 0.55)
              : null,
          border: BorderDirectional(
            start: BorderSide(
              width: 3,
              color: selected ? theme.colorScheme.primary : Colors.transparent,
            ),
          ),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                Expanded(child: main),
                ?menu,
              ],
            ),
            if (extras.isNotEmpty)
              Padding(
                // Starts on the name's edge, under the leading glyph's gap.
                padding: const EdgeInsetsDirectional.fromSTEB(51, 0, 12, 14),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    for (var i = 0; i < extras.length; i++) ...[
                      if (i > 0) const SizedBox(height: 8),
                      extras[i],
                    ],
                  ],
                ),
              ),
          ],
        ),
      ),
    );
  }

  /// Uses [scene]. With nothing running and nothing to review, the switch is
  /// applied at once and offers its own undo; otherwise the preview asks.
  Future<void> _use(ConnectionScenario scene) =>
      previewAndUseScenario(context, app, scene, direct: true);

  /// The Engine's view of the selection: its state and any drift. A plain
  /// selection adds nothing to the row's own mark.
  List<Widget> _selectionTags(ConnectionScenario? scene) {
    final strings = app.strings, scenes = app.scenarios;
    final state = scenes.catalog;
    final status = scenarioStatus(app);
    return [
      InlineStatus(
        label: strings.get('scenario_selected'),
        tone: StatusTone.brand,
        icon: LucideIcons.circleDot,
      ),
      if (status.key != 'scenario_selected')
        InlineStatus(
          key: const ValueKey('profiles-scene-state'),
          label: strings.get(status.key),
          tone: status.tone,
          icon: status.icon,
        ),
      if (scene != null && state?.templateUpdated == true)
        InlineStatus(
          label: strings.get('scenario_template_updated'),
          tone: StatusTone.warning,
          icon: LucideIcons.refreshCcw,
        ),
      if (scene != null && _bindingDiffers(scene))
        InlineStatus(
          label: strings.get('scenario_binding_modified'),
          tone: StatusTone.warning,
        ),
      // An uncertain, failed or pending result is resolved by refreshing
      // before anything else; a settled one needs no refresh control.
      if (const {
        'scenario_unknown',
        'scenario_failed',
        'scenario_pending',
      }.contains(status.key))
        IconButton(
          key: const ValueKey('profiles-refresh'),
          tooltip: strings.get('settings_refresh'),
          visualDensity: VisualDensity.compact,
          onPressed: scenes.busy ? null : scenes.refresh,
          icon: const Icon(LucideIcons.refreshCw, size: 18),
        ),
    ];
  }

  /// The account and connection behind the selection, then the actions that
  /// resolve a drifted one.
  List<Widget> _selectionExtras(
    ConnectionScenario? scene, {
    required bool usable,
  }) {
    final strings = app.strings, scenes = app.scenarios;
    final state = scenes.catalog;
    final theme = Theme.of(context);
    final muted = theme.colorScheme.onSurfaceVariant;
    final busy = scenes.busy;
    final account = profilesSelectedAccountLabel(app);
    final running = profilesRunningLabel(app);
    Widget readout(
      IconData icon,
      String label,
      String value, {
      required Key key,
    }) => Wrap(
      // Long labels or large text put the value on the next line instead
      // of pushing it past the row's edge.
      spacing: 8,
      runSpacing: 2,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            ExcludeSemantics(child: Icon(icon, size: 16, color: muted)),
            const SizedBox(width: 6),
            Flexible(
              child: Text(
                label,
                style: theme.textTheme.bodySmall?.copyWith(color: muted),
              ),
            ),
          ],
        ),
        Text(value, key: key, style: theme.textTheme.titleSmall),
      ],
    );
    // A connection that already runs the selection is stated by the state
    // tag; only one that differs, or is unconfirmed, needs its own line.
    final matches =
        running ==
        '$account · ${scene?.name ?? strings.get('scenario_custom')}';
    return [
      Wrap(
        spacing: 28,
        runSpacing: 8,
        children: [
          readout(
            LucideIcons.user,
            strings.get('scenario_current_account'),
            account,
            key: const ValueKey('profiles-selected-account'),
          ),
          if (running != null && !matches)
            readout(
              LucideIcons.activity,
              strings.chain('current'),
              running,
              key: const ValueKey('profiles-running'),
            ),
        ],
      ),
      if (scene != null &&
          (state?.modified == true || _selectionNeedsUse(scene)))
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            // Live settings left the template: keep them in it, or go back.
            if (state?.modified == true)
              // Outlined: a tonal fill would vanish into the selection wash.
              OutlinedButton.icon(
                key: ValueKey('scenario-update-${scene.id}'),
                onPressed: busy ? null : () => _update(scene),
                icon: const Icon(LucideIcons.save, size: 18),
                label: Text(strings.get('scenario_update_current')),
              ),
            // A switch action, not a completed state: no check mark. Going
            // back discards live edits, so it always shows its preview.
            TextButton.icon(
              key: ValueKey('scenario-use-${scene.id}'),
              onPressed: usable
                  ? () => previewAndUseScenario(context, app, scene)
                  : null,
              icon: Icon(
                state?.modified == true
                    ? LucideIcons.undo2
                    : LucideIcons.arrowLeftRight,
                size: 18,
              ),
              label: Text(
                strings.get(
                  state?.modified == true ? 'scenario_revert' : 'scenario_use',
                ),
              ),
            ),
          ],
        ),
    ];
  }

  /// Leaving the selection is the list's last choice. Without a selection the
  /// same row states that no scene is in use and carries the Engine's state.
  Widget _customRow(ScenarioCatalog state) {
    final strings = app.strings;
    final theme = Theme.of(context);
    final selected = state.selectedId == null;
    final busy = app.scenarios.busy;
    final details = Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        ExcludeSemantics(
          child: Icon(
            selected ? LucideIcons.slidersHorizontal : LucideIcons.rotateCcw,
            size: 24,
            color: selected
                ? theme.colorScheme.primary
                : theme.colorScheme.onSurfaceVariant,
          ),
        ),
        const SizedBox(width: 13),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Wrap(
                spacing: 12,
                runSpacing: 6,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  Text(
                    strings.get(
                      selected ? 'scenario_custom' : 'scenario_use_custom',
                    ),
                    key: selected
                        ? const ValueKey('profiles-selected-scene')
                        : null,
                    style: theme.textTheme.titleMedium,
                  ),
                  if (selected) ..._selectionTags(null),
                ],
              ),
              if (!selected) ...[
                const SizedBox(height: 4),
                HintText(strings.get('scenario_custom_hint')),
              ],
            ],
          ),
        ),
      ],
    );
    const padding = EdgeInsets.symmetric(horizontal: 14, vertical: 16);
    return _row(
      selected: selected,
      main: selected
          ? Padding(padding: padding, child: details)
          : ActionRow(
              key: const ValueKey('scenario-use-custom'),
              padding: padding,
              onTap: busy || state.currentAccountId == null
                  ? null
                  : () => previewAndUseCustom(context, app),
              child: details,
            ),
      extras: selected ? _selectionExtras(null, usable: false) : const [],
    );
  }

  void _openAccounts() {
    if (widget.onOpenAccounts case final open?) {
      open();
      return;
    }
    Navigator.of(context).push<void>(
      MaterialPageRoute<void>(
        settings: const RouteSettings(name: '/profiles/accounts'),
        builder: (_) => AccountsPage(controller: app),
      ),
    );
  }

  Widget _createButton() {
    final scenes = app.scenarios;
    return FilledButton.icon(
      key: const ValueKey('scenario-create'),
      onPressed: scenes.busy || scenes.catalog?.currentSettings == null
          ? null
          : () => _edit(),
      icon: const Icon(LucideIcons.plus),
      label: Text(app.strings.get('scenario_create')),
    );
  }

  /// The list's label and size; creating a scene is a page action. Undoing
  /// the latest switch stays here for as long as the Engine can restore it.
  Widget _listHeading(ScenarioCatalog? state) {
    final theme = Theme.of(context);
    final strings = app.strings;
    final count = state?.scenarios.length ?? 0;
    return Wrap(
      alignment: WrapAlignment.spaceBetween,
      crossAxisAlignment: WrapCrossAlignment.center,
      spacing: 12,
      children: [
        Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              strings.get('scenario_scenes'),
              style: theme.textTheme.titleSmall,
            ),
            if (count > 0) ...[
              const SizedBox(width: 8),
              Text(
                '$count',
                style: theme.textTheme.titleSmall?.copyWith(
                  color: theme.colorScheme.onSurfaceVariant,
                ),
              ),
            ],
          ],
        ),
        if (state?.canRestore == true)
          TextButton.icon(
            key: const ValueKey('scenario-restore'),
            onPressed: app.scenarios.busy
                ? null
                : () => previewAndUseScenario(context, app, null),
            icon: const Icon(LucideIcons.history, size: 18),
            label: Text(strings.get('scenario_restore')),
          ),
      ],
    );
  }

  Widget _scenes() {
    final strings = app.strings, scenes = app.scenarios, state = scenes.catalog;
    final theme = Theme.of(context);
    if (state == null) {
      if (scenes.queryUnconfirmed) {
        return Center(
          child: TextButton.icon(
            key: const ValueKey('scenario-retry'),
            onPressed: scenes.refresh,
            icon: const Icon(LucideIcons.refreshCw),
            label: Text(strings.get('retry')),
          ),
        );
      }
      return const Padding(
        padding: EdgeInsets.symmetric(vertical: 32),
        child: Center(child: CircularProgressIndicator()),
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        // A fixed slot, so a running operation never shifts the list.
        SizedBox(
          height: 4,
          child: scenes.busy ? const LinearProgressIndicator() : null,
        ),
        const SizedBox(height: 12),
        if (state.scenarios.isEmpty)
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 40, horizontal: 16),
            child: Column(
              children: [
                Icon(
                  LucideIcons.layers3,
                  size: 40,
                  color: theme.colorScheme.onSurfaceVariant,
                ),
                const SizedBox(height: 16),
                Text(
                  strings.get('scenario_empty'),
                  textAlign: TextAlign.center,
                  style: theme.textTheme.titleLarge,
                ),
                const SizedBox(height: 8),
                Text(
                  strings.get('scenario_empty_hint'),
                  textAlign: TextAlign.center,
                  style: theme.textTheme.bodyMedium?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
                const SizedBox(height: 4),
                // What a scene leaves to the device, before the first one.
                Text(
                  strings.get('scenario_global_hint'),
                  textAlign: TextAlign.center,
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
                const SizedBox(height: 24),
                _createButton(),
              ],
            ),
          )
        else
          ContentList(
            children: [...state.scenarios.map(_scene), _customRow(state)],
          ),
      ],
    );
  }

  Map<String, String> _subscriptionNames() => _catalogSubscriptionNames(app);

  Future<void> _addSubscription() async {
    await showEndpointSubscriptionDialog(context, controller: app);
  }

  @override
  Widget build(BuildContext context) {
    final strings = app.strings, scenes = app.scenarios;
    final available = scenes.supported;
    final state = scenes.catalog;
    final subs = app.endpointSubscriptions;
    final subsSupported = subs.supported;
    final subsCatalog = subs.catalog;
    final subsTab =
        subsSupported && app.profilesTab == ProfilesTab.subscriptions;
    return PageShortcut(
      activator: const SingleActivator(LogicalKeyboardKey.f5),
      onInvoke: subsTab
          ? (!subs.busy ? subs.refresh : null)
          : (available && !scenes.busy ? scenes.refresh : null),
      child: PageFrame(
        title: strings.get('profiles'),
        subtitle: strings.get('profiles_subtitle'),
        contentWidth: 880,
        actions: [
          if (available || subsSupported)
            TextButton.icon(
              key: const ValueKey('profiles-manage-accounts'),
              onPressed: _openAccounts,
              icon: const Icon(LucideIcons.users, size: 18),
              label: Text(strings.get('profiles_manage_accounts')),
            ),
          if (subsTab) ...[
            if (subsCatalog == null || subsCatalog.subscriptions.isNotEmpty)
              FilledButton.icon(
                key: const ValueKey('subscription-add'),
                onPressed: subs.busy ? null : _addSubscription,
                icon: const Icon(LucideIcons.plus),
                label: Text(strings.get('sub_add')),
              ),
          ] else if (available) ...[
            // An empty library carries its only create action in the list.
            if (state == null || state.scenarios.isNotEmpty) _createButton(),
          ],
        ],
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (subsSupported) ...[
              LayoutBuilder(
                builder: (context, constraints) => Semantics(
                  container: true,
                  label: strings.get('profiles'),
                  child: SegmentedButton<ProfilesTab>(
                    key: const ValueKey('profiles-tab-switcher'),
                    direction:
                        constraints.maxWidth < 360 ||
                            MediaQuery.textScalerOf(context).scale(1) > 1.3
                        ? Axis.vertical
                        : Axis.horizontal,
                    showSelectedIcon: false,
                    segments: [
                      ButtonSegment<ProfilesTab>(
                        value: ProfilesTab.scenes,
                        icon: const Icon(LucideIcons.layers3, size: 18),
                        label: Text(strings.get('scenario_scenes')),
                      ),
                      ButtonSegment<ProfilesTab>(
                        value: ProfilesTab.subscriptions,
                        icon: const Icon(LucideIcons.listChecks, size: 18),
                        label: Text(strings.get('sub_tab_label')),
                      ),
                    ],
                    selected: {app.profilesTab},
                    onSelectionChanged: (values) =>
                        app.setProfilesTab(values.first),
                  ),
                ),
              ),
              const SizedBox(height: 16),
            ],
            // The page has no standing refresh control, so a failed or
            // uncertain result offers the refresh that resolves it.
            BannerSlot(
              child: profilesOperationBanner(
                app,
                refreshable: available && !subsTab,
              ),
            ),
            if (subsTab)
              EndpointSubscriptionsView(
                controller: app,
                onAddSubscription: _addSubscription,
              )
            else ...[
              if (available)
                _listHeading(state)
              else ...[
                // Without scenes there is nothing to switch to, only Accounts.
                HintText(strings.get('scenario_unsupported')),
                const SizedBox(height: 16),
                Align(
                  alignment: AlignmentDirectional.centerEnd,
                  child: AddAccountButton(controller: app),
                ),
              ],
              SizedBox(height: available ? 8 : 16),
              if (!available) AccountsScreen(controller: app) else _scenes(),
            ],
          ],
        ),
      ),
    );
  }
}

/// Why a scene cannot be used, as a sentence under the row rather than a tag.
class _SceneNotice extends StatelessWidget {
  const _SceneNotice({required this.message});
  final String message;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Padding(
          padding: const EdgeInsets.only(top: 2),
          child: ExcludeSemantics(
            child: Icon(
              LucideIcons.triangleAlert,
              size: 16,
              color: statusToneColor(context, StatusTone.warning),
            ),
          ),
        ),
        const SizedBox(width: 8),
        Expanded(child: Text(message, style: theme.textTheme.bodySmall)),
      ],
    );
  }
}

/// One plain fact about a scene, quieter than its status tags.
class _SceneFact extends StatelessWidget {
  const _SceneFact({required this.icon, required this.label});
  final IconData icon;
  final String label;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final color = theme.colorScheme.onSurfaceVariant;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        ExcludeSemantics(child: Icon(icon, size: 16, color: color)),
        const SizedBox(width: 6),
        Flexible(
          child: Text(
            label,
            style: theme.textTheme.bodyMedium?.copyWith(color: color),
          ),
        ),
      ],
    );
  }
}

/// A settings difference: the field, then its old value leading to the new.
class _SceneChange extends StatelessWidget {
  const _SceneChange({
    required this.label,
    required this.from,
    required this.to,
  });
  final String label, from, to;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.colorScheme.onSurfaceVariant;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(label, style: theme.textTheme.titleSmall),
          const SizedBox(height: 4),
          Text.rich(
            TextSpan(
              children: [
                TextSpan(
                  text: from,
                  style: TextStyle(color: muted),
                ),
                TextSpan(
                  text: '  →  ',
                  style: TextStyle(color: muted),
                ),
                TextSpan(
                  text: to,
                  style: TextStyle(
                    color: theme.colorScheme.onSurface,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ],
            ),
            style: theme.textTheme.bodyMedium,
          ),
        ],
      ),
    );
  }
}

/// A short statement of what applying the preview will do.
class _SceneNote extends StatelessWidget {
  const _SceneNote({
    required this.icon,
    required this.message,
    required this.tone,
  });
  final IconData icon;
  final String message;
  final StatusTone tone;

  @override
  Widget build(BuildContext context) => Row(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      Padding(
        padding: const EdgeInsets.only(top: 2),
        child: ExcludeSemantics(
          child: Icon(icon, size: 18, color: statusToneColor(context, tone)),
        ),
      ),
      const SizedBox(width: 10),
      Expanded(
        child: Text(message, style: Theme.of(context).textTheme.bodyMedium),
      ),
    ],
  );
}

typedef SceneStatus = ({String key, StatusTone tone, IconData icon});

/// The selected scene's state with a tone and glyph that match its meaning:
/// selection alone is neither success nor a notice.
SceneStatus scenarioStatus(AppController app) {
  final key = scenarioStateKey(app);
  return switch (key) {
    'scenario_applied' => (
      key: key,
      tone: StatusTone.success,
      icon: LucideIcons.circleCheck,
    ),
    'scenario_failed' => (
      key: key,
      tone: StatusTone.danger,
      icon: LucideIcons.circleX,
    ),
    'scenario_modified' => (
      key: key,
      tone: StatusTone.warning,
      icon: LucideIcons.pencilLine,
    ),
    'scenario_unknown' => (
      key: key,
      tone: StatusTone.warning,
      icon: LucideIcons.circleQuestionMark,
    ),
    'scenario_pending' => (
      key: key,
      tone: StatusTone.neutral,
      icon: LucideIcons.clock,
    ),
    _ => (key: key, tone: StatusTone.brand, icon: LucideIcons.circleDot),
  };
}

String scenarioStateKey(AppController app) {
  final scenes = app.scenarios, state = scenes.catalog;
  if (scenes.unconfirmed) return 'scenario_unknown';
  // Without a session there is no application result to await: a saved
  // selection waits for the next connection. A failed read, an unresolved
  // switch or an outcome the owner reports as unknown or failed still shows.
  final idle =
      state != null &&
      state.sessionId == null &&
      !app.snapshot.isConnected &&
      !app.snapshot.isTransitional;
  if (state != null && !scenes.runtimeConfirmed) {
    // A saved-configuration read is authoritative for the selection and its
    // drift, never for a running connection.
    if (idle && !state.runtimeObserved && !scenes.queryUnconfirmed) {
      return state.modified ? 'scenario_modified' : 'scenario_selected';
    }
    return 'scenario_unknown';
  }
  if (state?.modified == true) return 'scenario_modified';
  if (state?.applyStatus == 'failed') return 'scenario_failed';
  if (state?.applyStatus == 'unknown') return 'scenario_unknown';
  if (state?.appliedMatches == true) return 'scenario_applied';
  if (state?.applyStatus == 'applying') return 'scenario_pending';
  if (state?.applyStatus == 'deferred') {
    return idle ? 'scenario_selected' : 'scenario_pending';
  }
  if ((state?.applyStatus == 'unknown' || app.scenarios.queryUnconfirmed) &&
      app.snapshot.isConnected) {
    return 'scenario_unknown';
  }
  return 'scenario_selected';
}

final _scenePreviewLocks = Expando<bool>();

/// Previews and applies [scene], or restores the previous settings when null.
///
/// With [direct], a switch that leaves the connection disconnected, keeps the
/// account and carries no warning is applied without the confirmation; using
/// a scene that way reports itself and offers to undo. Anything that touches
/// a running connection, changes the account or needs a warning still asks.
Future<bool> previewAndUseScenario(
  BuildContext context,
  AppController app,
  ConnectionScenario? scene, {
  bool direct = false,
}) => _previewAndUse(
  context,
  app,
  scene,
  () => scene == null
      ? app.scenarios.previewRestore()
      : app.scenarios.preview(scene),
  direct: direct,
);

/// Previews and applies Custom: no selected scene, with Usque's default
/// scene settings for the current account.
Future<bool> previewAndUseCustom(BuildContext context, AppController app) =>
    _previewAndUse(context, app, null, app.scenarios.previewReset);

Future<bool> _previewAndUse(
  BuildContext context,
  AppController app,
  ConnectionScenario? scene,
  Future<ScenarioPreview?> Function() load, {
  bool direct = false,
}) async {
  if (_scenePreviewLocks[app] == true) return false;
  _scenePreviewLocks[app] = true;
  Future<void> Function()? releaseControl;
  try {
    try {
      releaseControl = await app.acquireControlOperation();
    } on Object {
      app.scenarios.previewUnavailable();
      return false;
    }
    if (!context.mounted) return false;
    return await _previewAndUseScenario(context, app, scene, load, direct);
  } finally {
    await app.releaseControlOperation(releaseControl);
    _scenePreviewLocks[app] = false;
  }
}

Future<bool> _previewAndUseScenario(
  BuildContext context,
  AppController app,
  ConnectionScenario? scene,
  Future<ScenarioPreview?> Function() load,
  bool direct,
) async {
  final route = ModalRoute.of(context);
  // The page that asked must still be in front when the reply arrives.
  final section = app.section;
  bool canPresent() => app.section == section && (route?.isCurrent ?? true);
  final preview = await load();
  if (preview == null || !context.mounted || !canPresent()) return false;
  final region = scenarioMap(preview.targetSettings['exit_region']);
  final enablingRegion = region['enabled'] == true;
  final appliedRegion = scenarioMap(preview.appliedSettings?['exit_region']);
  final previousRegion = appliedRegion['enabled'] == true
      ? ExitRegionSettings.fromMap(appliedRegion)
      : app.activeProfile.exitRegion;
  final leavingRegion = !enablingRegion && previousRegion?.enabled == true;
  if (enablingRegion && app.engineCapabilities?.exitRegion != true) {
    app.scenarios.previewUnavailable();
    return false;
  }
  // Editing a scene does not activate it. Explain the sources when the
  // user reviews the actual selection, including restore and quick use.
  final explainSmart =
      enablingRegion &&
      needsSmartRegionNotice(app, ExitRegionSettings.fromMap(region));
  final targetSettings = preview.targetSettings;
  final targetChain = switch (targetSettings['chain_exit']) {
    final Map<Object?, Object?> chain => ChainExitSettings.fromMap(chain),
    _ => ChainExitSettings(
      enabled: scenarioMap(targetSettings['vpn_gate'])['enabled'] == true,
      source: ChainSource.vpnGate,
    ),
  };
  final explainChain = needsChainNotice(app, app.activeProfile, targetChain);
  if (direct &&
      !enablingRegion &&
      !explainChain &&
      !leavingRegion &&
      preview.applyKind == 'select' &&
      !preview.accountChanged &&
      !preview.killSwitchOutputRemoved &&
      preview.values['zero_trust_endpoint_warning'] != true) {
    final applied = await app.scenarios.activate(preview);
    if (applied && scene != null && context.mounted && canPresent()) {
      final strings = app.strings;
      final messenger = ScaffoldMessenger.maybeOf(context);
      if (messenger == null) return applied;
      messenger.removeCurrentSnackBar();
      final notice = messenger.showSnackBar(
        SnackBar(
          key: const ValueKey('scenario-switched'),
          showCloseIcon: true,
          persist: MediaQuery.accessibleNavigationOf(context),
          duration: const Duration(seconds: 8),
          content: Text(
            strings.get('scenario_switched').replaceAll('{name}', scene.name),
          ),
          action: app.scenarios.catalog?.canRestore == true
              ? SnackBarAction(
                  label: strings.get('undo'),
                  onPressed: () {
                    if (!context.mounted || !canPresent()) return;
                    unawaited(
                      previewAndUseScenario(context, app, null, direct: true),
                    );
                  },
                )
              : null,
        ),
      );
      void dismissOnLeave() {
        if (app.section == section && route?.isCurrent != false) return;
        app.removeListener(dismissOnLeave);
        if (messenger.mounted) notice.close();
      }

      app.addListener(dismissOnLeave);
      unawaited(
        notice.closed.whenComplete(() => app.removeListener(dismissOnLeave)),
      );
    }
    return applied;
  }
  if (preview.values['zero_trust_endpoint_warning'] == true) {
    final acknowledged = await showDialog<bool>(
      context: context,
      barrierDismissible: false,
      builder: (_) => ZeroTrustEndpointWarning(strings: app.strings),
    );
    if (acknowledged != true || !context.mounted || !canPresent()) return false;
  }
  final strings = app.strings;
  final subNames = _catalogSubscriptionNames(app);
  final exitNames = await scenarioExitNames(
    app,
    settings: [
      preview.appliedSettings ?? preview.beforeSettings,
      preview.targetSettings,
    ],
  );
  if (!context.mounted || !canPresent()) return false;
  final managedFields = {
    ...preview.changedFields,
    ...preview.actualChangedFields.where(_managedScenarioFields.contains),
  };
  final globalFields = preview.actualChangedFields
      .where((field) => !_managedScenarioFields.contains(field))
      .toSet();
  String account(String? id) =>
      app.profiles
          .where((a) => a.id == id)
          .map(strings.accountName)
          .firstOrNull ??
      strings.get('not_available');
  final impact = switch (preview.applyKind == 'select'
      ? 'scenario_disconnected_hint'
      : preview.needsReconnect == null
      ? 'scenario_unknown'
      : preview.needsReconnect == true
      ? 'scenario_will_reconnect'
      : 'scenario_new_flows') {
    'scenario_will_reconnect' => (
      key: 'scenario_will_reconnect',
      tone: StatusTone.warning,
      icon: LucideIcons.refreshCw,
    ),
    'scenario_unknown' => (
      key: 'scenario_unknown',
      tone: StatusTone.warning,
      icon: LucideIcons.circleQuestionMark,
    ),
    final key => (key: key, tone: StatusTone.neutral, icon: LucideIcons.info),
  };
  final confirmed = await showDialog<bool>(
    context: context,
    builder: (context) => UsqueDialog(
      icon: LucideIcons.layers3,
      title: strings.get(
        preview.reset
            ? 'scenario_use_custom'
            : preview.restore
            ? 'scenario_restore'
            : 'scenario_preview',
      ),
      subtitle: scene?.name,
      content: SingleChildScrollView(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            // What applying does comes first; the field details follow.
            _SceneNote(
              icon: impact.icon,
              tone: impact.tone,
              message: strings.get(impact.key),
            ),
            if (enablingRegion || leavingRegion) ...[
              const SizedBox(height: 12),
              WarningBanner(
                title: strings.get('region_title'),
                message: leavingRegion
                    ? '${regionLabel(strings, previousRegion)} → ${strings.get('off')}'
                    : [
                        if (app.activeProfile.chainEnabled)
                          replaceChainHint(strings),
                        regionRuntimeHint(
                          strings,
                          app.activeProfile.copyWith(
                            transport:
                                switch (preview.targetSettings['transport']) {
                                  'http2' => TransportPolicy.http2,
                                  'http3' => TransportPolicy.http3,
                                  _ => TransportPolicy.automatic,
                                },
                          ),
                        ),
                        if (region['direct'] == true)
                          strings.get('region_direct_warning'),
                      ].join('\n'),
              ),
            ],
            // The first country exit explains, as everywhere else, that the
            // session stays on WARP and what the temporary servers do.
            if (explainSmart) ...[
              const SizedBox(height: 12),
              RegionExplainer(strings: strings, collapsible: false),
            ],
            if (explainChain) ...[
              const SizedBox(height: 12),
              HintText(
                strings.get('exit_chain_notice'),
                key: const ValueKey('scenario-chain-notice'),
              ),
            ],
            if (preview.killSwitchOutputRemoved) ...[
              const SizedBox(height: 12),
              WarningBanner(
                key: const ValueKey('scenario-kill-switch-warning'),
                title: null,
                message: strings.get('scenario_kill_switch_output'),
              ),
            ],
            if (preview.reset) ...[
              const SizedBox(height: 16),
              Text(
                strings.get('scenario_custom_hint'),
                key: const ValueKey('scenario-custom-hint'),
              ),
            ],
            const SizedBox(height: 16),
            if (preview.accountChanged)
              _SceneChange(
                label: strings.get('scenario_account_change'),
                from: account(preview.previousAccountId),
                to: account(preview.accountId),
              )
            else
              Text(strings.get('scenario_keep_account')),
            if (managedFields.isEmpty && globalFields.isEmpty) ...[
              const SizedBox(height: 12),
              Text(strings.get('scenario_no_changes')),
            ],
            if (managedFields.isNotEmpty) ...[
              const SizedBox(height: 8),
              ContentList(
                children: [
                  for (final field in managedFields)
                    _SceneChange(
                      label: scenarioFieldLabel(strings, field),
                      from: scenarioValueLabel(
                        strings,
                        preview.appliedSettings ?? preview.beforeSettings,
                        field,
                        exitNames: exitNames,
                        subscriptionNames: subNames,
                      ),
                      to: scenarioValueLabel(
                        strings,
                        preview.targetSettings,
                        field,
                        exitNames: exitNames,
                        subscriptionNames: subNames,
                      ),
                    ),
                ],
              ),
            ],
            if (scenarioMap(preview.targetSettings['chain_exit'])['source'] ==
                    'proton_vpn' &&
                scenarioMap(
                      (preview.appliedSettings ??
                          preview.beforeSettings)['chain_exit'],
                    )['proton_server_id'] !=
                    scenarioMap(
                      preview.targetSettings['chain_exit'],
                    )['proton_server_id'])
              Padding(
                padding: const EdgeInsets.only(top: 8),
                child: Text(
                  '${strings.proton('selected_server')} · ${strings.get('scenario_modified')}',
                ),
              ),
            if (globalFields.isNotEmpty) ...[
              const SizedBox(height: 20),
              ContentHeading(title: strings.get('scenario_inherited_changes')),
              const SizedBox(height: 4),
              for (final field in globalFields)
                Padding(
                  padding: const EdgeInsets.symmetric(vertical: 6),
                  child: Text(scenarioFieldLabel(strings, field)),
                ),
            ],
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context, false),
          child: Text(strings.get('cancel')),
        ),
        FilledButton(
          key: const ValueKey('scenario-confirm-use'),
          onPressed: () => Navigator.pop(context, true),
          child: Text(
            strings.get(
              preview.reset ? 'scenario_use_custom' : 'scenario_confirm_use',
            ),
          ),
        ),
      ],
    ),
  );
  if (confirmed != true) return false;
  if (explainSmart) unawaited(app.acknowledgeRegionNotice());
  if (explainChain) unawaited(app.acknowledgeChainNotice());
  return app.scenarios.activate(preview);
}

String scenarioFieldLabel(AppStrings strings, String field) =>
    strings.get(switch (field) {
      'account_id' || 'active_profile_id' => 'scenario_account_change',
      'frontends' => 'scenario_output',
      'frontends.tunnel' => 'tunnel_output',
      'frontends.socks5' => 'socks_listener',
      'frontends.http' => 'http_listener',
      'transport' => 'transport',
      'data_plane' => 'mode',
      'tls_fingerprint' => 'tls_fingerprint',
      'congestion_control' => 'nq_congestion',
      'endpoint.ipv4' => 'endpoint_ipv4',
      'endpoint.ipv6' => 'endpoint_ipv6',
      'endpoint.port' => 'port',
      'endpoint.sni' => 'sni',
      'endpoint.selection' => 'endpoint_selection',
      'endpoint.preset_region' => 'endpoint_preset_country',
      'endpoint.subscription_id' => 'endpoint_subscription_field',
      'ip_policy' => 'ip_policy',
      'mtu' => 'mtu',
      'allow_lan' => 'allow_lan',
      'disable_quic' => 'disable_quic',
      'kill_switch' => 'kill_switch',
      'auto_connect' => 'auto_connect',
      'split_exclusions' || 'bypass_domains' => 'routing_protection',
      'proxy.socks5_listeners' => 'socks_listener',
      'proxy.http_listeners' => 'http_listener',
      'proxy.udp_idle_timeout_seconds' => 'scenario_connection',
      'routing' => 'routing_protection',
      'geo_direct_countries' => 'bypass_countries',
      'direct_dns' => 'nq_direct_dns',
      'warp_dns' => 'warp_dns_type',
      'warp_ipv4_only' => 'warp_exit_ip',
      'dns_mode' ||
      'dns_servers' ||
      'proxy.dns_mode' ||
      'proxy.dns_servers' => 'dns',
      'proxy.system_proxy' => 'home_system_proxy',
      'vpn_gate' || 'chain_exit' => 'scenario_exit',
      'exit_region' => 'region_title',
      _ => 'scenario_connection',
    });

const _managedScenarioFields = {
  'endpoint.selection',
  'endpoint.preset_region',
  'endpoint.subscription_id',
  'endpoint.ipv4',
  'endpoint.ipv6',
  'endpoint.port',
  'endpoint.sni',
  'transport',
  'ip_policy',
  'vpn_gate',
  'chain_exit',
  'exit_region',
};

final _protonNameCaches = Expando<_ScenarioProtonNames>();

class _ScenarioProtonNames {
  final _profiles = <String, _ProfileServerNames>{};

  Future<Map<String, String>> get(
    AppController app,
    String profileId,
    String revision,
    Set<String> ids,
  ) {
    final library = app.chainLibraryRevision;
    final existing = _profiles.remove(profileId);
    final entry =
        existing != null &&
            existing.revision == revision &&
            existing.library == library
        ? existing
        : _ProfileServerNames(revision, library);
    _profiles[profileId] = entry;
    if (_profiles.length > 32) _profiles.remove(_profiles.keys.first);
    return entry.lookup(
      app,
      profileId,
      ids,
      () =>
          app.uiVisible &&
          app.chainLibraryRevision == library &&
          identical(_profiles[profileId], entry),
    );
  }
}

/// Share one paginated read per profile revision. Collect new misses for the
/// next pass without changing the filter halfway through the current pass.
class _ProfileServerNames {
  _ProfileServerNames(this.revision, this.library);

  static const _limit = 64;
  final String revision;
  final int library;
  final _recent = <String, String>{};
  final _waiting = <String>{};
  Future<Set<String>>? _reading;

  Future<Map<String, String>> lookup(
    AppController app,
    String profileId,
    Set<String> ids,
    bool Function() isCurrent,
  ) async {
    final names = <String, String>{};
    final missing = ids.toSet();
    void collect(Iterable<String> checked) {
      for (final id in checked) {
        if (!ids.contains(id)) continue;
        missing.remove(id);
        final key = 'proton:$profileId:$id';
        final name = _recent.remove(id);
        if (name == null) {
          names.remove(key);
        } else {
          _recent[id] = name;
          names[key] = name;
        }
      }
    }

    collect(ids.where(_recent.containsKey));
    while (missing.isNotEmpty) {
      if (!isCurrent()) return {};
      for (final id in missing) {
        if (_waiting.length >= _limit) break;
        _waiting.add(id);
      }
      final checked = await (_reading ??= _read(app, profileId, isCurrent));
      if (!isCurrent()) return {};
      collect(checked);
    }
    return names;
  }

  Future<Set<String>> _read(
    AppController app,
    String profileId,
    bool Function() isCurrent,
  ) async {
    // Revalidate retained names in the same snapshot as the new ones.
    final ids = {..._recent.keys, ..._waiting};
    _waiting.clear();
    while (ids.length > _limit) {
      ids.remove(ids.first);
    }
    try {
      final nodes = await loadCachedProtonServers(
        app,
        profileId,
        isCurrent: isCurrent,
        selectedIds: ids,
      );
      if (!isCurrent()) {
        _waiting.clear();
      } else {
        final found = <String, String>{
          for (final node in nodes)
            if (node['id'] is String && node['name'] is String)
              node['id'] as String: node['name'] as String,
        };
        _recent.clear();
        for (final id in ids) {
          if (found[id] case final name?) _recent[id] = name;
        }
      }
      return ids;
    } on Object {
      _waiting.clear();
      rethrow;
    } finally {
      _waiting.removeAll(ids);
      _reading = null;
    }
  }
}

Future<Map<String, String>> scenarioExitNames(
  AppController app, {
  Iterable<Map<String, Object?>> settings = const [],
}) async {
  final names = <String, String>{};
  try {
    final result = await app.chainProfile({'action': 'list'});
    if (result.error == null) {
      names.addEntries(
        result.profiles.map((entry) => MapEntry(entry.id, entry.name)),
      );
    }
  } on Object {
    // An unavailable local library does not change the selected exit or routes.
  }
  final cache = _protonNameCaches[app] ??= _ScenarioProtonNames();
  final profiles = <String, String>{};
  final serverIds = <String, Set<String>>{};
  for (final value in settings) {
    for (final exit in [
      scenarioMap(value['chain_exit']),
      scenarioMap(scenarioMap(value['exit_region'])['custom']),
    ]) {
      if (exit['source'] == 'proton_vpn' &&
          exit['profile_id'] is String &&
          exit['revision'] is String &&
          exit['proton_server_id'] is String &&
          (exit['proton_server_id'] as String).isNotEmpty) {
        final id = exit['profile_id'] as String;
        profiles[id] = exit['revision'] as String;
        (serverIds[id] ??= <String>{}).add(exit['proton_server_id'] as String);
      }
    }
  }
  for (final profile in profiles.entries) {
    try {
      names.addAll(
        await cache.get(
          app,
          profile.key,
          profile.value,
          serverIds[profile.key]!,
        ),
      );
    } on Object {
      /* Keep a visible unavailable label; never show a raw server ID. */
    }
  }
  return names;
}

/// One labelled fact with the locale's own colon and spacing, such as a
/// full-width colon in Chinese and Japanese or a spaced one in French.
String scenarioFact(AppStrings strings, String label, String value) => strings
    .get('scenario_fact')
    .replaceAllMapped(
      RegExp(r'\{(label|value)\}'),
      (match) => match[1] == 'label' ? label : value,
    );

Map<String, String> _catalogSubscriptionNames(AppController app) {
  final catalog = app.endpointSubscriptions.catalog;
  if (catalog == null) return const {};
  return {for (final sub in catalog.subscriptions) sub.id: sub.name};
}

/// A scene's endpoint in one short value: the selection mode, a preset's
/// country, a bound subscription, or the first manual address.
String scenarioEndpointLabel(
  AppStrings strings,
  UsqueProfile profile, {
  Map<String, String> subscriptionNames = const {},
}) {
  if (profile.endpointSelection == EndpointSelection.automatic) {
    return strings.get('endpoint_automatic');
  }
  if (profile.endpointSubscriptionId case final subId?) {
    return subscriptionNames[subId] ?? strings.get('not_available');
  }
  if (profile.endpointPresetRegion case final region?) {
    return strings.get('endpoint_preset_${region.name}');
  }
  final address = [
    profile.endpointIpv4,
    profile.endpointIpv6,
  ].map((value) => value.trim()).where((value) => value.isNotEmpty);
  return address.firstOrNull ?? strings.get('endpoint_custom');
}

String scenarioValueLabel(
  AppStrings strings,
  Map<String, Object?> settings,
  String field, {
  Map<String, String> exitNames = const {},
  Map<String, String> subscriptionNames = const {},
}) {
  // Bounded previews can omit the prior settings; absence is not Custom mode.
  if (field.startsWith('endpoint.') && settings['endpoint'] is! Map) {
    return strings.get('not_available');
  }
  Object? value;
  if (field.startsWith('endpoint.')) {
    value = scenarioMap(
      settings[field.split('.').first],
    )[field.split('.').last];
  } else {
    value = settings[field];
  }
  if (field == 'exit_region') {
    if (value is! Map || value['enabled'] != true) return strings.get('off');
    final region = ExitRegionSettings.fromMap(value);
    final name = exitNames[region.custom?.profileId];
    return [
      regionLabel(strings, region),
      ?name,
      if (region.custom?.protonServerId case final String id)
        id.isEmpty
            ? strings.proton('automatic_server')
            : exitNames['proton:${region.custom!.profileId}:$id'] ??
                  strings.get('not_available'),
      if (region.direct) strings.get('region_direct'),
    ].join(' · ');
  }
  if (field == 'endpoint.subscription_id') {
    if (value == null) return strings.get('off');
    return subscriptionNames[value] ?? strings.get('not_available');
  }
  if (field == 'endpoint.preset_region') {
    return value == null
        ? strings.get('endpoint_manual')
        : strings.get('endpoint_preset_$value');
  }
  if (field == 'endpoint.selection') {
    return strings.get(
      value == 'automatic' ? 'endpoint_automatic' : 'endpoint_custom',
    );
  }
  if (value == null) return strings.get('not_available');
  if (value is bool) return strings.get(value ? 'on' : 'off');
  if (value is List) return value.isEmpty ? '—' : value.join(', ');
  if (value is Map) {
    if (field == 'chain_exit' || field == 'vpn_gate') {
      if (value['enabled'] != true) return strings.get('off');
      if (field == 'vpn_gate') {
        final country = VpnGateSettings.fromMap(value).country;
        return country.isEmpty
            ? 'VPN Gate'
            : 'VPN Gate · ${strings.countryName(country)}';
      }
      final source = value['source'] as String?;
      final label =
          ChainSource.values
              .where((item) => item.wire == source)
              .map(strings.chainSourceLabel)
              .firstOrNull ??
          strings.get('not_available');
      final name = exitNames[value['profile_id']];
      final base = name == null ? label : '$label · $name';
      final serverId = value['proton_server_id'];
      if (source == 'proton_vpn' && serverId is String) {
        final serverName = serverId.isEmpty
            ? strings.proton('automatic_server')
            : exitNames['proton:${value['profile_id']}:$serverId'] ??
                  strings.get('not_available');
        return '$base · $serverName';
      }
      return base;
    }
    return strings.get('not_available');
  }
  return switch (value) {
    'auto' => strings.get('automatic'),
    'prefer_ipv4' => strings.get('prefer_ipv4'),
    'prefer_ipv6' => strings.get('prefer_ipv6'),
    'ipv4_only' => strings.get('ipv4_only'),
    'ipv6_only' => strings.get('ipv6_only'),
    'http3' => strings.get('http3'),
    'http2' => strings.get('http2'),
    _ => value.toString(),
  };
}
