import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/chain_strings.dart';
import '../core/country_strings.dart';
import '../core/proton_strings.dart';
import '../core/usque_motion.dart';
import '../models/app_models.dart';
import '../screens/chain_proxy_screen.dart';
import '../screens/exit_region_screen.dart';
import '../state/app_controller.dart';
import '../state/exit_region_sources.dart';
import 'common.dart';
import 'country_flag.dart';
import 'exit_region.dart';
import 'exit_region_explainer.dart';
import 'tv_text_input.dart';
import 'usque_dialog.dart';

enum _PickKind { country, off, settings, chain }

typedef _Pick = ({_PickKind kind, String? country});

/// The exit the active settings ask for, in the picker's own terms.
enum RegionExitMode { automatic, smart, manual, chain }

RegionExitMode regionExitMode(UsqueProfile profile) {
  final region = profile.exitRegion;
  if (region != null && region.enabled) {
    return region.automatic ? RegionExitMode.smart : RegionExitMode.manual;
  }
  return profile.chainEnabled ? RegionExitMode.chain : RegionExitMode.automatic;
}

/// Opens the quick WARP exit region picker: a sheet on phones, a dialog
/// elsewhere. Smart countries and the default exit apply through
/// [applyQuickRegion]; manual helpers and sources stay on the full editor.
Future<void> showExitRegionPicker(
  BuildContext context,
  AppController app,
) async {
  if (app.engineCapabilities?.exitRegion != true) return;
  final strings = app.strings;
  final useSheet = MediaQuery.sizeOf(context).width < 600;
  final _Pick? pick;
  if (useSheet) {
    pick = await showModalBottomSheet<_Pick>(
      context: context,
      useSafeArea: true,
      isScrollControlled: true,
      showDragHandle: true,
      sheetAnimationStyle: UsqueMotion.reduced(context)
          ? AnimationStyle.noAnimation
          : null,
      builder: (_) => _RegionPicker(app: app, inSheet: true),
    );
  } else {
    pick = await showDialog<_Pick>(
      context: context,
      builder: (dialogContext) => UsqueDialog(
        icon: LucideIcons.mapPin,
        title: strings.get('region_title'),
        width: 540,
        scrollable: false,
        content: _RegionPicker(app: app, inSheet: false),
        actions: [
          TextButton(
            key: const ValueKey('region-picker-close'),
            onPressed: () => Navigator.of(dialogContext).pop(),
            child: Text(strings.get('close')),
          ),
        ],
      ),
    );
  }
  if (pick == null || !context.mounted) return;
  switch (pick.kind) {
    case _PickKind.country:
      await applyQuickRegion(context, app, pick.country);
    case _PickKind.off:
      await applyQuickRegion(context, app, null);
    case _PickKind.settings:
      await Navigator.of(context).push<void>(
        MaterialPageRoute(builder: (_) => ExitRegionScreen(controller: app)),
      );
    case _PickKind.chain:
      await Navigator.of(context).push<void>(
        MaterialPageRoute(builder: (_) => ChainProxyScreen(controller: app)),
      );
  }
}

class _RegionPicker extends StatefulWidget {
  const _RegionPicker({required this.app, required this.inSheet});

  final AppController app;
  final bool inSheet;

  @override
  State<_RegionPicker> createState() => _RegionPickerState();
}

class _RegionPickerState extends State<_RegionPicker> {
  AppController get app => widget.app;
  late final _sources = ExitRegionSources(app, app.activeProfile.id);
  final _search = TextEditingController();

  @override
  void initState() {
    super.initState();
    _sources.addListener(_changed);
    unawaited(_sources.load());
  }

  void _changed() => setState(() {});

  @override
  void dispose() {
    _sources.removeListener(_changed);
    _sources.dispose();
    _search.dispose();
    super.dispose();
  }

  void _pick(_PickKind kind, [String? country]) =>
      Navigator.of(context).pop<_Pick>((kind: kind, country: country));

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: app,
    builder: (context, _) => _build(context),
  );

  Widget _build(BuildContext context) {
    final s = app.strings;
    final theme = Theme.of(context);
    final muted = theme.colorScheme.onSurfaceVariant;
    final profile = app.activeProfile;
    final mode = regionExitMode(profile);
    final locked = app.networkShortcutsLocked;
    final target = mode == RegionExitMode.smart
        ? profile.exitRegion!.country
        : null;
    final counts = _sources.totals();
    final setup = profile.exitRegion == null && !_sources.setupComplete;

    // While a connection is starting the engine defers settings, so the
    // locked hint replaces any promise about when a choice applies.
    final notes = locked
        ? const <String>[]
        : [
            s.get(
              app.snapshot.isConnected
                  ? 'region_switch_connected'
                  : 'region_switch_idle',
            ),
            if (mode == RegionExitMode.chain) s.get('region_switch_chain'),
          ];

    Widget heading(String text, {Widget? trailing}) => Padding(
      padding: const EdgeInsetsDirectional.fromSTEB(8, 12, 0, 0),
      child: Row(
        children: [
          Expanded(
            child: Semantics(
              header: true,
              child: Text(
                text,
                style: theme.textTheme.titleSmall?.copyWith(color: muted),
              ),
            ),
          ),
          ?trailing,
        ],
      ),
    );

    Widget country(String code, {required String keyPrefix}) {
      final count = counts[code];
      final selected = code == target;
      final available = count != null && count > 0;
      return _CountryTile(
        key: ValueKey('$keyPrefix-$code'),
        code: code,
        name: s.countryName(code),
        subtitle: available
            ? _sources.describe(s, code, counts)
            : s.get('region_none_now'),
        selected: selected,
        onTap: locked || !available || selected
            ? null
            : () => _pick(_PickKind.country, code),
      );
    }

    final children = <Widget>[
      RegionExplainer(strings: s, dense: true),
      if (notes.isNotEmpty)
        Padding(
          padding: const EdgeInsets.fromLTRB(4, 10, 4, 0),
          child: Text(
            notes.join('\n'),
            key: const ValueKey('region-picker-note'),
            style: theme.textTheme.bodySmall?.copyWith(color: muted),
          ),
        ),
      const SizedBox(height: 8),
    ];
    if (locked) {
      children.add(
        Padding(
          padding: const EdgeInsets.only(bottom: 8),
          child: HintText(
            s.get('region_locked'),
            key: const ValueKey('region-picker-locked'),
          ),
        ),
      );
    }
    if (setup) {
      children.addAll([
        HintText(s.get('region_setup')),
        const SizedBox(height: 8),
        if (_sources.loading)
          const LinearProgressIndicator()
        else ...[
          LinkRow(
            key: const ValueKey('region-picker-gate'),
            icon: LucideIcons.download,
            title: 'VPN Gate',
            subtitle: _sources.gateFailed
                ? s.get('gate_fetch_error')
                : s.get('region_get_gate'),
            details: _sources.refreshing
                ? const Padding(
                    padding: EdgeInsets.only(top: 6),
                    child: LinearProgressIndicator(),
                  )
                : null,
            onTap: _sources.refreshing
                ? null
                : () => _sources.readGate(refresh: true),
          ),
          if (app.engineCapabilities?.chainProtonVpn == true)
            LinkRow(
              key: const ValueKey('region-picker-proton'),
              icon: LucideIcons.userRound,
              title: 'Proton VPN',
              subtitle: _sources.protonFailed
                  ? s.proton('failed')
                  : [
                      if (app.protonGuestLoginSupported) s.proton('guest'),
                      s.proton('login'),
                    ].join(' · '),
              onTap: () => _pick(_PickKind.settings),
            ),
        ],
      ]);
    } else {
      if (mode == RegionExitMode.manual || mode == RegionExitMode.chain) {
        final manual = mode == RegionExitMode.manual;
        children.add(
          ListTile(
            key: const ValueKey('region-picker-current'),
            selected: true,
            leading: Icon(
              manual ? LucideIcons.server : LucideIcons.link,
              size: 20,
            ),
            title: Text(
              manual ? regionLabel(s, profile.exitRegion) : s.chain('title'),
            ),
            subtitle: Text(
              manual
                  ? s.get('region_manual_hint')
                  : s.chainSourceLabel(profile.chainSource),
            ),
            trailing: const Icon(LucideIcons.chevronRightDir, size: 18),
            onTap: () => _pick(manual ? _PickKind.settings : _PickKind.chain),
          ),
        );
      }
      children.add(
        _ChoiceTile(
          key: const ValueKey('region-picker-default'),
          leading: Icon(LucideIcons.globe, size: 20, color: muted),
          title: s.get('region_default'),
          subtitle: s.get('region_default_hint'),
          selected: mode == RegionExitMode.automatic,
          // A chain proxy is switched off from its own editor.
          onTap:
              locked ||
                  mode == RegionExitMode.automatic ||
                  mode == RegionExitMode.chain
              ? null
              : () => _pick(_PickKind.off),
        ),
      );
      final query = _search.text;
      final ranked = _sources.rankedCountries(s);
      final recent = query.isEmpty
          ? app.recentRegions.where((code) => code != target).take(5).toList()
          : const <String>[];
      if (recent.isNotEmpty) {
        children.add(heading(s.get('region_recent')));
        children.addAll([
          for (final code in recent) country(code, keyPrefix: 'region-recent'),
        ]);
      }
      final listed = query.isEmpty
          ? ranked
          : _sources.rankedCountries(s, query: query);
      children.add(
        heading(
          s.get('region_all'),
          trailing: _sources.refreshing
              ? const Padding(
                  padding: EdgeInsets.all(12),
                  child: SizedBox.square(
                    dimension: 18,
                    child: CircularProgressIndicator(strokeWidth: 2),
                  ),
                )
              : IconButton(
                  key: const ValueKey('region-picker-refresh'),
                  tooltip:
                      "VPN Gate · ${s.get(_sources.gateDownloaded ? 'gate_refresh' : 'region_get_gate')}",
                  icon: const Icon(LucideIcons.refreshCw, size: 18),
                  onPressed: () => _sources.readGate(refresh: true),
                ),
        ),
      );
      if (ranked.length > 8) {
        children.add(
          Padding(
            padding: const EdgeInsets.only(bottom: 4),
            child: tvTextFormField(
              key: const ValueKey('region-picker-search'),
              controller: _search,
              onChanged: (_) => setState(() {}),
              decoration: InputDecoration(
                isDense: true,
                prefixIcon: const Icon(LucideIcons.search, size: 18),
                hintText: s.get('geo_search'),
              ),
            ),
          ),
        );
      }
      if (_sources.loading) {
        children.add(const LinearProgressIndicator());
      } else if (listed.isEmpty) {
        children.add(
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 8),
            child: HintText(
              s.get(
                _sources.gateFailed
                    ? 'gate_fetch_error'
                    : query.isEmpty
                    ? 'region_no_nodes'
                    : 'gate_empty',
              ),
            ),
          ),
        );
      }
      children.addAll([
        for (final code in listed) country(code, keyPrefix: 'region-pick'),
      ]);
    }

    final body = Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (widget.inSheet)
          Padding(
            padding: const EdgeInsets.only(bottom: 4),
            child: Text(
              s.get('region_title'),
              style: theme.textTheme.titleLarge,
            ),
          ),
        Flexible(
          child: ListView(
            shrinkWrap: true,
            padding: EdgeInsets.zero,
            children: children,
          ),
        ),
        const Divider(height: 1),
        LinkRow(
          key: const ValueKey('region-picker-more'),
          icon: LucideIcons.slidersHorizontal,
          title: s.get('region_more'),
          subtitle: s.get('region_more_hint'),
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 12),
          onTap: () => _pick(_PickKind.settings),
        ),
      ],
    );
    if (widget.inSheet) {
      return SafeArea(
        top: false,
        child: ConstrainedBox(
          constraints: BoxConstraints(
            maxHeight: MediaQuery.sizeOf(context).height * 0.8,
          ),
          child: Padding(
            padding: const EdgeInsets.fromLTRB(20, 0, 20, 8),
            child: body,
          ),
        ),
      );
    }
    return ConstrainedBox(
      constraints: BoxConstraints(
        maxHeight: (MediaQuery.sizeOf(context).height * 0.6).clamp(
          280.0,
          560.0,
        ),
      ),
      child: body,
    );
  }
}

/// One mutually exclusive choice with a radio glyph that never relies on
/// colour alone.
class _ChoiceTile extends StatelessWidget {
  const _ChoiceTile({
    required this.leading,
    required this.title,
    required this.selected,
    required this.onTap,
    this.subtitle,
    super.key,
  });

  final Widget leading;
  final String title;
  final String? subtitle;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Semantics(
      inMutuallyExclusiveGroup: true,
      checked: selected,
      child: ListTile(
        selected: selected,
        enabled: onTap != null || selected,
        visualDensity: VisualDensity.compact,
        contentPadding: const EdgeInsetsDirectional.only(start: 8, end: 8),
        leading: leading,
        title: Text(title),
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

class _CountryTile extends StatelessWidget {
  const _CountryTile({
    required this.code,
    required this.name,
    required this.subtitle,
    required this.selected,
    required this.onTap,
    super.key,
  });

  final String code;
  final String name;

  /// How many temporary servers can open WARP there, and their sources.
  final String subtitle;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) => _ChoiceTile(
    leading: CountryFlag(countryCode: code, enabled: onTap != null || selected),
    title: name,
    subtitle: subtitle,
    selected: selected,
    onTap: onTap,
  );
}
