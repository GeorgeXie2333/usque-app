import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../../core/app_strings.dart';
import '../../core/chain_exit_presentation.dart';
import '../../core/chain_strings.dart';
import '../../core/country_strings.dart';
import '../../core/proton_strings.dart';
import '../../core/usque_theme.dart';
import '../../models/app_models.dart';
import '../../state/app_controller.dart';
import '../../state/exit_choice.dart';
import '../chain_exit_summary.dart';
import '../common.dart';
import '../controller_selector.dart';
import '../country_flag.dart';
import '../exit_picker.dart';
import '../exit_region.dart';

/// What Home says about the exit, and whether it opens the exit picker.
///
/// A connected session shows the country Cloudflare reported. A chain whose
/// exit was not measured shows where its node says it is, and says so. Without
/// a session it shows what the next connection asks for.
@immutable
class ExitLocationView {
  const ExitLocationView({
    required this.interactive,
    required this.connected,
    required this.label,
    this.saved = false,
    this.countryCode,
    this.showFlag = false,
    this.badge,
    this.detail,
    this.muted = false,
    this.mode = ExitMode.automatic,
  });

  /// The engine offers other exits, so the row opens the picker.
  final bool interactive;
  final bool connected;
  final String label;

  /// Nothing runs or is being built: [label] is the choice that is saved.
  final bool saved;
  final String? countryCode;
  final bool showFlag;

  /// Whose exit this is: the source of a chain node, or "WARP" while
  /// connected. "Manual" marks a WARP exit opened through a chosen server.
  final String? badge;

  /// A second, quieter line: round progress, the chain node, or that no helper
  /// carries the traffic of a WARP region.
  final String? detail;
  final bool muted;
  final ExitMode mode;

  /// An established session is described by what it applied. A connection
  /// being built, including the reconnect an exit change triggers, follows
  /// what is saved: the applied profile still names the previous exit until
  /// the new session is up.
  static UsqueProfile _profile(AppController app) => app.snapshot.isConnected
      ? app.networkSettings.state?.appliedProfile ?? app.activeProfile
      : app.activeProfile;

  /// A connected chain is one the engine reports, even while the applied
  /// settings are not known.
  static bool isChain(AppController app) =>
      exitMode(_profile(app)) == ExitMode.chain ||
      app.snapshot.isConnected &&
          (app.snapshot.chainExit.stage == 'connected' ||
              app.snapshot.vpnGate.connected);

  /// [chain] carries the resolved name of a saved chain node.
  static ExitLocationView of(
    AppController app, {
    ChainExitPresentation? chain,
    DateTime? now,
  }) {
    final s = app.strings;
    final snapshot = app.snapshot;
    final interactive = exitPickerAvailable(app.engineCapabilities);
    final profile = _profile(app);
    if (isChain(app)) {
      return _ofChain(
        app,
        chain ??
            ChainExitPresentation.of(
              profile: profile,
              snapshot: snapshot,
              planned: true,
            ),
        interactive: interactive,
      );
    }
    final mode = interactive ? exitMode(profile) : ExitMode.automatic;
    final region = snapshot.region;
    final target = mode == ExitMode.smart ? profile.exitRegion!.country : null;

    if (snapshot.isConnected) {
      if (target != null && region?.countryFor(profile.exitRegion) == null) {
        return ExitLocationView(
          interactive: interactive,
          connected: true,
          label: s.get(
            region?.stage == 'unconfirmed'
                ? 'exit_unconfirmed'
                : 'gr_verifying',
          ),
          detail: 'WARP · ${s.countryName(target)}',
          muted: true,
          mode: mode,
        );
      }
      final measured = measuredCountry(s, snapshot.exit);
      final regional = mode == ExitMode.smart || mode == ExitMode.manual;
      final reported = regional ? region?.countryFor(profile.exitRegion) : null;
      final code = reported ?? _code(snapshot.exit.countryCode);
      final label = reported != null
          ? s.countryName(reported)
          : measured ?? s.get('home_exit_unknown');
      return ExitLocationView(
        interactive: interactive,
        connected: true,
        label: label,
        countryCode: code,
        showFlag: true,
        mode: mode,
        badge: mode == ExitMode.manual
            ? s.get('region_badge_manual')
            : reported != null || measured != null
            ? 'WARP'
            : null,
        detail: !regional
            ? null
            : region?.dnsFailed == true
            ? s.get('region_dns_failed')
            : region?.systemDns == 'failed'
            ? "Android · ${s.get('region_dns_failed')}"
            : region?.viaH2Relay == true
            ? s.get('region_h2_warp')
            : s.get('region_direct_warp'),
      );
    }

    final searchingCountry = region != null && region.searching
        ? _code(region.targetCountry) ?? target
        : target;
    if (snapshot.isTransitional &&
        snapshot.phase != ConnectionPhase.disconnecting &&
        mode != ExitMode.automatic) {
      final progress =
          region != null &&
              (region.searching ||
                  region.retryAt != null && region.targetCountry == target)
          ? progressLabel(s, region, now: now)
          : null;
      if (mode == ExitMode.smart && searchingCountry != null) {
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
      ExitMode.smart => ExitLocationView(
        interactive: true,
        connected: false,
        saved: true,
        label: s.countryName(target),
        countryCode: target,
        showFlag: true,
        mode: mode,
      ),
      ExitMode.manual => ExitLocationView(
        interactive: true,
        connected: false,
        saved: true,
        label: regionLabel(s, profile.exitRegion),
        mode: mode,
      ),
      _ => ExitLocationView(
        interactive: true,
        connected: false,
        label: s.get('region_home_default'),
        muted: true,
      ),
    };
  }

  static ExitLocationView _ofChain(
    AppController app,
    ChainExitPresentation chain, {
    required bool interactive,
  }) {
    final s = app.strings;
    final snapshot = app.snapshot;
    final connected = snapshot.isConnected;
    final building =
        snapshot.isTransitional &&
        snapshot.phase != ConnectionPhase.disconnecting;
    final source = s.chainSourceLabel(chain.source);
    final server = chain.selection?.server;
    final name = _text(chain.selection?.name);
    final nodeCode = _code(server?.countryCode ?? chain.selection?.country);
    final exitName = connected ? measuredCountry(s, snapshot.exit) : null;
    final measured = exitName != null;
    final exitCode = measured ? _code(snapshot.exit.countryCode) : null;
    // A Proton account is known by its server's place, never by its own name.
    final proton = chain.source == ChainSource.protonVpn;
    final code = proton ? nodeCode ?? exitCode : exitCode ?? nodeCode;
    final label = proton
        ? _text(chain.selection?.city) ??
              (nodeCode == null ? exitName : s.countryName(nodeCode)) ??
              (chain.selection?.automatic == true
                  ? s.proton('automatic_server')
                  : source)
        : exitName ??
              (nodeCode != null
                  ? s.countryName(nodeCode)
                  : name ?? server?.ip ?? source);
    final status = snapshot.chainExit;
    // The headline already names the step. This adds which node of a country
    // is being tried, or which node was chosen.
    final detail = building && status.candidateCount > 1
        ? s
              .get('region_attempt')
              .replaceAll(
                '{n}',
                '${status.attemptCount.clamp(1, status.candidateCount)}',
              )
              .replaceAll('{max}', '${status.candidateCount}')
        : connected && !measured
        ? s.get('exit_unconfirmed')
        : connected
        ? [
            if (!proton) ?name,
            ?_text(snapshot.exit.ipv4) ??
                _text(snapshot.exit.ipv6) ??
                server?.ip,
          ].join(' · ')
        : app.activeProfile.vpnGate.hasSelection
        ? server?.ip
        : null;
    return ExitLocationView(
      interactive: interactive,
      connected: connected,
      saved: !connected && !building,
      label: label,
      countryCode: code,
      showFlag: code != null || measured,
      badge: label == source ? null : source,
      detail: detail == null || detail.isEmpty || detail == label
          ? null
          : detail,
      mode: ExitMode.chain,
    );
  }

  /// The measured country in the user's language, or null before it is known.
  static String? measuredCountry(AppStrings s, ExitInfo exit) {
    final code = _code(exit.countryCode);
    final name = _text(exit.country);
    return code == null ? name : s.countryName(code, fallback: name);
  }

  static String? _text(String? value) {
    final text = value?.trim();
    return text == null || text.isEmpty ? null : text;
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
    if (region.retryAt case final retry?) {
      final remaining = retry.difference(now ?? DateTime.now()).inMilliseconds;
      final seconds = ((remaining + 999) ~/ 1000).clamp(0, 60);
      return seconds == 0
          ? s.get('reconnecting')
          : s.get('region_recovery_wait').replaceAll('{n}', '$seconds');
    }
    if (region.searching && region.refreshing) {
      return s.get('region_recovery_refresh');
    }
    final phase = switch (region.stage) {
      'bootstrap' => 'WARP',
      'config' => s.chain('checking'),
      'helper' =>
        region.sources.contains('vpngate') ? 'OpenVPN' : s.get('region_helper'),
      'quic' => 'QUIC',
      'migration' => s.get('region_migration'),
      'verify' => s.get('gr_verifying'),
      _ => '',
    };
    final parts = <String>[
      if (phase.isNotEmpty) phase,
      // Before the catalogue is loaded the five-slot budget says nothing
      // about the number of servers actually available in this country.
      if (region.maxAttempts > 0 && region.attempts > 0)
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
      saved == other.saved &&
      countryCode == other.countryCode &&
      showFlag == other.showFlag &&
      badge == other.badge &&
      detail == other.detail &&
      muted == other.muted &&
      mode == other.mode;

  @override
  int get hashCode => Object.hash(
    interactive,
    connected,
    label,
    saved,
    countryCode,
    showFlag,
    badge,
    detail,
    muted,
    mode,
  );
}

/// The exit under the Home status, and the one place on Home that changes it:
/// desktop keeps a readout row, phones a centred chip beside the session clock.
class HomeExitLocation extends StatelessWidget {
  const HomeExitLocation({
    required this.controller,
    this.compact = false,
    this.onOpenChainProxy,
    this.trailing,
    super.key,
  });

  final AppController controller;
  final bool compact;

  /// Opens the chain editor from the exit picker.
  final VoidCallback? onOpenChainProxy;

  /// Phone only: the session clock after the chip.
  final Widget? trailing;

  void _open(BuildContext context) =>
      showExitPicker(context, controller, onOpenChainProxy: onOpenChainProxy);

  @override
  Widget build(BuildContext context) => ControllerSelector<bool>(
    controller: controller,
    active: (app) => app.section == AppSection.home,
    selector: ExitLocationView.isChain,
    // Only a chain looks up the name of its saved node.
    builder: (context, chain) => chain
        ? ChainExitSummaryBuilder(
            controller: controller,
            section: AppSection.home,
            planned: true,
            builder: (context, view) => _location(view),
          )
        : _location(null),
  );

  Widget _location(ChainExitPresentation? chain) =>
      ControllerSelector<(String, ExitLocationView)>(
        controller: controller,
        active: (app) => app.section == AppSection.home,
        selector: (app) =>
            (app.strings.catalogId, ExitLocationView.of(app, chain: chain)),
        builder: (context, state) => compact
            ? _CompactLocation(
                view: state.$2,
                strings: controller.strings,
                onOpen: () => _open(context),
                trailing: trailing,
              )
            : _DesktopLocation(
                view: state.$2,
                strings: controller.strings,
                onOpen: () => _open(context),
              ),
      );
}

class _DesktopLocation extends StatelessWidget {
  const _DesktopLocation({
    required this.view,
    required this.strings,
    required this.onOpen,
  });

  final ExitLocationView view;
  final AppStrings strings;
  final VoidCallback onOpen;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.colorScheme.onSurfaceVariant;
    final line = Row(
      children: [
        ExcludeSemantics(
          child: Icon(LucideIcons.mapPin, size: 16, color: muted),
        ),
        const SizedBox(width: UsqueSpace.xs),
        Flexible(
          child: _ExitText(view: view, muted: view.muted),
        ),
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
      message: strings.get('exit_change'),
      child: ActionRow(
        key: const ValueKey('home-exit-location'),
        onTap: onOpen,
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
    required this.strings,
    required this.onOpen,
    this.trailing,
  });

  final ExitLocationView view;
  final AppStrings strings;
  final VoidCallback onOpen;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.colorScheme.onSurfaceVariant;
    Widget chip = _ExitText(
      view: view,
      muted: view.muted || !view.connected && !view.saved,
      textAlign: TextAlign.center,
    );
    if (view.interactive) {
      chip = Material(
        color: theme.colorScheme.surfaceContainerHigh,
        shape: const StadiumBorder(),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: onOpen,
          child: ConstrainedBox(
            constraints: const BoxConstraints(minHeight: 40),
            child: Padding(
              padding: const EdgeInsetsDirectional.fromSTEB(12, 6, 10, 6),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  if (!view.showFlag) ...[
                    ExcludeSemantics(
                      child: Icon(LucideIcons.mapPin, size: 16, color: muted),
                    ),
                    const SizedBox(width: UsqueSpace.xs),
                  ],
                  Flexible(child: chip),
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

/// "🇯🇵 Japan [VPN Gate]" as one run of text, so the destination and its badge
/// share the line and wrap together instead of splitting the width.
class _ExitText extends StatelessWidget {
  const _ExitText({
    required this.view,
    required this.muted,
    this.textAlign = TextAlign.start,
  });

  final ExitLocationView view;
  final bool muted;
  final TextAlign textAlign;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final quiet = theme.textTheme.bodyMedium?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    return Text.rich(
      TextSpan(
        style: muted ? quiet : theme.textTheme.titleSmall,
        children: [
          if (view.showFlag)
            WidgetSpan(
              alignment: PlaceholderAlignment.middle,
              child: Padding(
                padding: const EdgeInsetsDirectional.only(end: UsqueSpace.xs),
                child: CountryFlag(countryCode: view.countryCode),
              ),
            ),
          TextSpan(text: view.label),
          if (view.badge case final badge?)
            WidgetSpan(
              alignment: PlaceholderAlignment.middle,
              child: Padding(
                padding: const EdgeInsetsDirectional.only(start: UsqueSpace.xs),
                child: _ExitBadge(label: badge),
              ),
            ),
        ],
      ),
      // Enlarged text needs the room for its badge.
      maxLines: MediaQuery.textScalerOf(context).scale(14) > 21 ? 4 : 2,
      overflow: TextOverflow.ellipsis,
      textAlign: textAlign,
    );
  }
}

/// A short, quiet qualifier such as "WARP" or "VPN Gate".
class _ExitBadge extends StatelessWidget {
  const _ExitBadge({required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return DecoratedBox(
      key: const ValueKey('home-exit-badge'),
      decoration: BoxDecoration(
        color: theme.colorScheme.surfaceContainerHighest,
        borderRadius: BorderRadius.circular(UsqueRadii.chip - 2),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
        child: Text(
          label,
          style: theme.textTheme.labelSmall?.copyWith(
            color: theme.colorScheme.onSurfaceVariant,
            fontWeight: FontWeight.w600,
          ),
        ),
      ),
    );
  }
}
