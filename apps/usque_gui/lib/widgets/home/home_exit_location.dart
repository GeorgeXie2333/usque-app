import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../../core/app_strings.dart';
import '../../core/chain_strings.dart';
import '../../core/country_strings.dart';
import '../../core/usque_theme.dart';
import '../../models/app_models.dart';
import '../../state/app_controller.dart';
import '../common.dart';
import '../controller_selector.dart';
import '../country_flag.dart';
import '../exit_region.dart';
import '../exit_region_picker.dart';

/// What Home says about the exit, and whether it opens the region picker.
///
/// A connected session shows what was measured: the country Cloudflare
/// verified for a regional session, otherwise the GeoIP lookup. Without a
/// session it shows what the next connection asks for.
@immutable
class ExitLocationView {
  const ExitLocationView({
    required this.interactive,
    required this.connected,
    required this.label,
    this.prefix,
    this.countryCode,
    this.showFlag = false,
    this.badge,
    this.verified = false,
    this.detail,
    this.muted = false,
    this.mode = RegionExitMode.automatic,
  });

  /// The engine supports WARP exit regions, so the row opens the picker.
  final bool interactive;
  final bool connected;
  final String label;

  /// Muted words before the flag, such as "Next connection".
  final String? prefix;
  final String? countryCode;
  final bool showFlag;
  final String? badge;

  /// The badge confirms a verified Smart exit.
  final bool verified;

  /// A second, quieter line: round progress or a GeoIP disagreement.
  final String? detail;
  final bool muted;
  final RegionExitMode mode;

  static ExitLocationView of(AppController app, {DateTime? now}) {
    final s = app.strings;
    final snapshot = app.snapshot;
    final interactive = app.engineCapabilities?.exitRegion == true;
    final live = snapshot.isConnected || snapshot.isTransitional;
    // A running session is described by what it applied; the next one by
    // what is saved.
    final profile = live
        ? app.networkSettings.state?.appliedProfile ?? app.activeProfile
        : app.activeProfile;
    final mode = interactive
        ? regionExitMode(profile)
        : RegionExitMode.automatic;
    final region = snapshot.region;
    final target = mode == RegionExitMode.smart
        ? profile.exitRegion!.country
        : null;

    if (snapshot.isConnected) {
      final exitCode = _code(snapshot.exit.countryCode);
      final exitName = snapshot.exit.country?.trim();
      // Without the lookup's own name the exit is not yet detected, as
      // before regions existed.
      final geoName = exitName != null && exitName.isNotEmpty ? exitName : null;
      // Older engines report no verification; an admitted Smart session has
      // necessarily passed its target check. A session without a region
      // ignores any regional report that outlived its round.
      final regional =
          mode == RegionExitMode.smart || mode == RegionExitMode.manual;
      final reported = !regional || region == null || region.searching
          ? null
          : _code(region.verifiedCountry);
      final verifiedCode =
          reported ??
          (region == null && mode == RegionExitMode.smart ? target : null);
      final code = verifiedCode ?? exitCode;
      final label = verifiedCode != null
          ? s.countryName(verifiedCode)
          : geoName ?? s.get('home_exit_unknown');
      final disagrees =
          verifiedCode != null && exitCode != null && exitCode != verifiedCode;
      return ExitLocationView(
        interactive: interactive,
        connected: true,
        label: label,
        countryCode: code,
        showFlag: true,
        mode: mode,
        verified: mode == RegionExitMode.smart && verifiedCode != null,
        badge: switch (mode) {
          RegionExitMode.smart when verifiedCode != null => s.get(
            'region_verified',
          ),
          RegionExitMode.manual => s.get('region_badge_manual'),
          RegionExitMode.chain => s.get('region_badge_chain'),
          _ => null,
        },
        // The engine's GeoIP name may not follow the UI language.
        detail: disagrees
            ? s
                  .get('region_geoip')
                  .replaceAll(
                    '{country}',
                    s.countryName(exitCode, fallback: geoName),
                  )
            : null,
      );
    }

    final searchingCountry = region != null && region.searching
        ? _code(region.targetCountry) ?? target
        : target;
    if (snapshot.isTransitional &&
        snapshot.phase != ConnectionPhase.disconnecting &&
        interactive &&
        (mode == RegionExitMode.smart || mode == RegionExitMode.manual)) {
      final progress = region != null && region.searching
          ? progressLabel(s, region, now: now)
          : null;
      if (mode == RegionExitMode.smart && searchingCountry != null) {
        return ExitLocationView(
          interactive: interactive,
          connected: false,
          label: s
              .get('region_searching')
              .replaceAll('{country}', s.countryName(searchingCountry)),
          countryCode: searchingCountry,
          showFlag: true,
          mode: mode,
          detail: progress,
        );
      }
      return ExitLocationView(
        interactive: interactive,
        connected: false,
        label: regionLabel(s, profile.exitRegion),
        mode: mode,
        detail: progress,
      );
    }

    if (!interactive) {
      return ExitLocationView(
        interactive: false,
        connected: false,
        label: s.get('location_disconnected'),
        muted: true,
      );
    }
    return switch (mode) {
      RegionExitMode.smart => ExitLocationView(
        interactive: true,
        connected: false,
        prefix: s.get('region_next'),
        label: s.countryName(target),
        countryCode: target,
        showFlag: true,
        mode: mode,
      ),
      RegionExitMode.manual => ExitLocationView(
        interactive: true,
        connected: false,
        prefix: s.get('region_next'),
        label: regionLabel(s, profile.exitRegion),
        mode: mode,
      ),
      RegionExitMode.chain => ExitLocationView(
        interactive: true,
        connected: false,
        prefix: s.get('region_next'),
        label: s.chain('title'),
        mode: mode,
      ),
      RegionExitMode.automatic => ExitLocationView(
        interactive: true,
        connected: false,
        label: s.get('region_home_default'),
        muted: true,
      ),
    };
  }

  static String? _code(String? value) {
    final code = value?.trim().toUpperCase();
    return code == null || code.length != 2 ? null : code;
  }

  /// "Server 2 of 5 · 1:26 left" for a round in progress.
  static String progressLabel(
    AppStrings s,
    RegionStatus region, {
    DateTime? now,
  }) {
    final parts = <String>[
      if (region.maxAttempts > 0)
        s
            .get('region_attempt')
            .replaceAll(
              '{n}',
              '${region.attempts.clamp(1, region.maxAttempts)}',
            )
            .replaceAll('{max}', '${region.maxAttempts}'),
    ];
    if (region.deadline case final deadline?) {
      final left = deadline.difference(now ?? DateTime.now());
      final seconds = left.isNegative ? 0 : left.inSeconds;
      final clock =
          '${seconds ~/ 60}:${(seconds % 60).toString().padLeft(2, '0')}';
      parts.add(s.get('region_remaining').replaceAll('{time}', clock));
    }
    return parts.join(' · ');
  }

  @override
  bool operator ==(Object other) =>
      other is ExitLocationView &&
      interactive == other.interactive &&
      connected == other.connected &&
      label == other.label &&
      prefix == other.prefix &&
      countryCode == other.countryCode &&
      showFlag == other.showFlag &&
      badge == other.badge &&
      verified == other.verified &&
      detail == other.detail &&
      muted == other.muted &&
      mode == other.mode;

  @override
  int get hashCode => Object.hash(
    interactive,
    connected,
    label,
    prefix,
    countryCode,
    showFlag,
    badge,
    verified,
    detail,
    muted,
    mode,
  );
}

/// The exit location under the Home status. With WARP exit region support it
/// is also the quickest way to change the exit: desktop keeps a readout row,
/// phones a centred chip beside the session clock.
class HomeExitLocation extends StatelessWidget {
  const HomeExitLocation({
    required this.controller,
    this.compact = false,
    this.trailing,
    super.key,
  });

  final AppController controller;
  final bool compact;

  /// Phone only: the session clock after the chip.
  final Widget? trailing;

  @override
  Widget build(BuildContext context) =>
      ControllerSelector<(String, ExitLocationView)>(
        controller: controller,
        active: (app) => app.section == AppSection.home,
        selector: (app) => (app.strings.catalogId, ExitLocationView.of(app)),
        builder: (context, state) => compact
            ? _CompactLocation(
                view: state.$2,
                controller: controller,
                trailing: trailing,
              )
            : _DesktopLocation(view: state.$2, controller: controller),
      );
}

void _open(BuildContext context, AppController controller) =>
    showExitRegionPicker(context, controller);

class _DesktopLocation extends StatelessWidget {
  const _DesktopLocation({required this.view, required this.controller});

  final ExitLocationView view;
  final AppController controller;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.colorScheme.onSurfaceVariant;
    final strings = controller.strings;
    final line = Row(
      children: [
        ExcludeSemantics(
          child: Icon(LucideIcons.mapPin, size: 16, color: muted),
        ),
        const SizedBox(width: UsqueSpace.xs),
        if (view.prefix != null)
          Flexible(
            child: _PlannedExit(view: view, style: theme.textTheme.titleSmall),
          )
        else ...[
          if (view.showFlag) ...[
            CountryFlag(countryCode: view.countryCode),
            const SizedBox(width: UsqueSpace.xs),
          ],
          Flexible(
            child: Text(
              view.label,
              maxLines: 2,
              overflow: TextOverflow.ellipsis,
              style: view.muted
                  ? theme.textTheme.bodyMedium?.copyWith(color: muted)
                  : theme.textTheme.titleSmall,
            ),
          ),
        ],
        if (view.badge case final badge?) ...[
          const SizedBox(width: UsqueSpace.xs),
          _ExitBadge(label: badge, verified: view.verified),
        ],
        if (view.interactive) ...[
          const SizedBox(width: UsqueSpace.xxs),
          ExcludeSemantics(
            child: Icon(LucideIcons.chevronDown, size: 16, color: muted),
          ),
        ],
      ],
    );
    final content = view.detail == null
        ? line
        : Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              line,
              const SizedBox(height: 2),
              Padding(
                padding: const EdgeInsetsDirectional.only(
                  start: 16 + UsqueSpace.xs,
                ),
                child: Text(
                  view.detail!,
                  key: const ValueKey('home-exit-detail'),
                  style: theme.textTheme.bodySmall?.copyWith(color: muted),
                ),
              ),
            ],
          );
    if (!view.interactive) {
      return KeyedSubtree(
        key: const ValueKey('home-exit-location'),
        child: content,
      );
    }
    return Tooltip(
      message: strings.get('region_title'),
      child: ActionRow(
        key: const ValueKey('home-exit-location'),
        onTap: () => _open(context, controller),
        padding: const EdgeInsets.symmetric(vertical: 4),
        minHeight: 32,
        child: Align(
          alignment: AlignmentDirectional.centerStart,
          child: content,
        ),
      ),
    );
  }
}

class _CompactLocation extends StatelessWidget {
  const _CompactLocation({
    required this.view,
    required this.controller,
    this.trailing,
  });

  final ExitLocationView view;
  final AppController controller;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.colorScheme.onSurfaceVariant;
    final strings = controller.strings;
    final label = Text(
      view.label,
      maxLines: 2,
      overflow: TextOverflow.ellipsis,
      textAlign: TextAlign.center,
      style: view.muted || !view.connected && view.prefix == null
          ? theme.textTheme.bodyMedium?.copyWith(color: muted)
          : theme.textTheme.titleSmall,
    );
    Widget chip;
    if (!view.interactive) {
      chip = view.connected
          ? Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                CountryFlag(countryCode: view.countryCode),
                const SizedBox(width: UsqueSpace.xs),
                Flexible(child: label),
              ],
            )
          : label;
    } else {
      chip = Material(
        color: theme.colorScheme.surfaceContainerHigh,
        shape: const StadiumBorder(),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: () => _open(context, controller),
          child: ConstrainedBox(
            constraints: const BoxConstraints(minHeight: 40),
            child: Padding(
              padding: const EdgeInsetsDirectional.fromSTEB(12, 6, 10, 6),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  if (view.prefix != null)
                    Flexible(
                      child: _PlannedExit(
                        view: view,
                        style: theme.textTheme.titleSmall,
                        textAlign: TextAlign.center,
                      ),
                    )
                  else ...[
                    if (view.showFlag)
                      CountryFlag(countryCode: view.countryCode)
                    else
                      ExcludeSemantics(
                        child: Icon(LucideIcons.mapPin, size: 16, color: muted),
                      ),
                    const SizedBox(width: UsqueSpace.xs),
                    Flexible(child: label),
                  ],
                  if (view.badge case final badge?) ...[
                    const SizedBox(width: UsqueSpace.xs),
                    _ExitBadge(label: badge, verified: view.verified),
                  ],
                  const SizedBox(width: UsqueSpace.xxs),
                  ExcludeSemantics(
                    child: Icon(
                      LucideIcons.chevronDown,
                      size: 16,
                      color: muted,
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      );
    }
    final location = view.connected
        ? Tooltip(
            message: '${strings.get('home_exit_region')}: ${view.label}',
            child: chip,
          )
        : chip;
    return Column(
      key: const ValueKey('home-exit-location'),
      mainAxisSize: MainAxisSize.min,
      children: [
        Wrap(
          alignment: WrapAlignment.center,
          crossAxisAlignment: WrapCrossAlignment.center,
          spacing: UsqueSpace.xs,
          runSpacing: UsqueSpace.xxs,
          children: [location, ?trailing],
        ),
        if (view.detail case final detail?) ...[
          const SizedBox(height: UsqueSpace.xxs),
          Text(
            detail,
            key: const ValueKey('home-exit-detail'),
            textAlign: TextAlign.center,
            style: theme.textTheme.bodySmall?.copyWith(color: muted),
          ),
        ],
      ],
    );
  }
}

/// "Next connection 🇯🇵 Japan" as one run of text, so the quiet prefix and
/// the destination share the line and wrap together instead of splitting
/// the width between them.
class _PlannedExit extends StatelessWidget {
  const _PlannedExit({
    required this.view,
    required this.style,
    this.textAlign = TextAlign.start,
  });

  final ExitLocationView view;
  final TextStyle? style;
  final TextAlign textAlign;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Text.rich(
      TextSpan(
        children: [
          TextSpan(
            text: '${view.prefix} ',
            style: theme.textTheme.bodyMedium?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
          if (view.showFlag)
            WidgetSpan(
              alignment: PlaceholderAlignment.middle,
              child: Padding(
                padding: const EdgeInsetsDirectional.only(
                  start: 2,
                  end: UsqueSpace.xs,
                ),
                child: CountryFlag(countryCode: view.countryCode),
              ),
            ),
          TextSpan(text: view.label, style: style),
        ],
      ),
      maxLines: 2,
      overflow: TextOverflow.ellipsis,
      textAlign: textAlign,
    );
  }
}

/// A short qualifier such as "Verified" or "Manual". Verification adds a
/// check glyph so the state is never carried by colour alone.
class _ExitBadge extends StatelessWidget {
  const _ExitBadge({required this.label, required this.verified});

  final String label;
  final bool verified;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final color = verified
        ? statusToneColor(context, StatusTone.success)
        : theme.colorScheme.onSurfaceVariant;
    return DecoratedBox(
      key: const ValueKey('home-exit-badge'),
      decoration: BoxDecoration(
        color: verified
            ? color.withValues(alpha: 0.12)
            : theme.colorScheme.surfaceContainerHighest,
        borderRadius: BorderRadius.circular(UsqueRadii.chip - 2),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (verified) ...[
              ExcludeSemantics(
                child: Icon(LucideIcons.badgeCheck, size: 13, color: color),
              ),
              const SizedBox(width: 3),
            ],
            Text(
              label,
              style: theme.textTheme.labelSmall?.copyWith(
                color: color,
                fontWeight: FontWeight.w600,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
