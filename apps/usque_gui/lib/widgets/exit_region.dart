import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/chain_strings.dart';
import '../core/country_strings.dart';
import '../core/usque_motion.dart';
import '../models/app_models.dart';
import '../state/app_controller.dart';
import '../state/exit_choice.dart';
import 'common.dart';
import 'exit_region_explainer.dart';
import 'usque_dialog.dart';

String regionLabel(AppStrings strings, ExitRegionSettings? region) {
  if (region == null || !region.enabled) return strings.get('off');
  if (region.automatic) return strings.countryName(region.country);
  final helper = region.custom?.source.label ?? 'VPN Gate';
  return "${strings.get('region_manual')} · $helper";
}

String observedHelperLabel(AppStrings strings, String code) {
  final country = code.isEmpty
      ? strings.get('region_unknown')
      : strings.countryName(code);
  return "${strings.get('region_observed')} · $country";
}

/// The saved transport preferences a region session temporarily replaces.
List<String> regionTransportChanges(AppStrings s, UsqueProfile profile) => [
  if (profile.transport != TransportPolicy.http3)
    '${s.get('transport')} · ${s.get(profile.transport.name)} → HTTP/3',
  if (profile.dataPlane != DataPlaneMode.connectIp) 'L4 → CONNECT-IP',
  if (profile.masqueConnections != 1)
    'MASQUE · ${profile.masqueConnections} → 1',
  if (profile.proxy.dnsMode == ProxyDnsMode.edgeResolved)
    'DNS · ${s.get('region_dns')}',
];

String regionRuntimeHint(AppStrings s, UsqueProfile profile) => [
  s.get('region_transport'),
  ...regionTransportChanges(s, profile),
].join('\n');

/// Source kinds reported by the engine, named for display.
String regionSourceLabel(String kind) => switch (kind) {
  'ipv6' => 'IPv6',
  'proton' => 'Proton VPN',
  'vpngate' => 'VPN Gate',
  'openvpn' => 'OpenVPN',
  'wireguard' => 'WireGuard',
  'socks5' => 'SOCKS5',
  'firefox' => 'Firefox IP Protection',
  _ => kind,
};

bool needsSmartRegionNotice(AppController app, ExitRegionSettings? next) =>
    next != null && next.enabled && next.automatic && !app.regionNoticeSeen;

/// The first chain exit explains who relays the traffic. WARP via WireGuard
/// stays with Cloudflare, and a chain already in use needs no introduction.
bool needsChainNotice(
  AppController app,
  UsqueProfile base,
  ChainExitSettings? next,
) =>
    next != null &&
    next.enabled &&
    next.source != ChainSource.warpWireguard &&
    !base.chainEnabled &&
    !app.chainNoticeSeen;

ExitRegionSettings? _regionOf(ExitChoice next) =>
    next is RegionExit ? next.region : null;

ChainExitSettings? _chainOf(ExitChoice next) =>
    next is ChainExit ? next.chain : null;

/// What an exit change must explain before it is saved. Picking one exit
/// plainly replaces the previous one, and changing only the country keeps the
/// temporary transport already in effect, so neither needs a confirmation.
/// The first Smart choice is explained separately by [RegionExplainer] in the
/// same confirmation.
List<String> exitChangeNotices(
  AppController app,
  UsqueProfile base,
  ExitChoice next, {
  bool scene = false,
}) {
  final s = app.strings;
  final region = _regionOf(next);
  final enabling = region != null && base.exitRegion?.enabled != true;
  return [
    if (enabling && !scene && regionTransportChanges(s, base).isNotEmpty)
      regionRuntimeHint(s, base),
    if (region?.direct == true) s.get('region_direct_warning'),
    if (region?.carrier == RegionCarrierMode.h2Relay &&
        base.exitRegion?.carrier != RegionCarrierMode.h2Relay)
      s.get('region_h2_notice'),
    if (!scene && needsChainNotice(app, base, _chainOf(next)))
      s.get('exit_chain_notice'),
    // A chain brings its own DNS settings page. The default exit has none, so
    // say that resolving at the proxy server ends with the proxy.
    if (!scene &&
        next is DefaultExit &&
        exitChange(base, next).fields.contains('proxy.dns_mode'))
      "DNS · ${s.get('proxy_dns_edge_resolved')} → "
          "${s.get('proxy_dns_remote')}",
  ];
}

/// Asks only when [next] needs explaining. The caller still revalidates its
/// inputs afterwards and calls [acknowledgeExitChoice] once it proceeds.
Future<bool> confirmExitChoice(
  BuildContext context,
  AppController app,
  UsqueProfile base,
  ExitChoice next, {
  bool scene = false,
}) async {
  final s = app.strings;
  final explainSmart = !scene && needsSmartRegionNotice(app, _regionOf(next));
  final notices = exitChangeNotices(app, base, next, scene: scene);
  if ((notices.isNotEmpty || explainSmart) &&
      !await confirmExitChange(
        context,
        s,
        notices.join('\n\n'),
        explainSmart: explainSmart,
        firefox:
            explainSmart &&
            app.firefoxRegionClient
                    ?.firefoxPool(base.id)
                    .value
                    ?.availableFor(base.id) ==
                true,
        title: switch (next) {
          DefaultExit() => s.get('region_home_default'),
          RegionExit() => null,
          ChainExit() => s.chain('title'),
        },
        icon: switch (next) {
          DefaultExit() => LucideIcons.globe,
          RegionExit() => LucideIcons.mapPin,
          ChainExit() => LucideIcons.link,
        },
      )) {
    return false;
  }
  if (!scene &&
      next is RegionExit &&
      next.gateCount != null &&
      app.snapshot.isConnected &&
      !base.chainEnabled &&
      sameExitInputs(app.activeProfile, base)) {
    if (!context.mounted) return false;
    final messenger = ScaffoldMessenger.maybeOf(context);
    final notice = messenger?.showSnackBar(
      SnackBar(content: Text('VPN Gate · ${s.chain('checking')}')),
    );
    final ready = await app.checkGateRegion(next.region.country);
    notice?.close();
    if (!context.mounted) return false;
    if (!ready && next.gateCount == 1) {
      return confirmExitChange(
        context,
        s,
        s.get('region_preflight_failed'),
        title: s.countryName(next.region.country),
      );
    }
  }
  return true;
}

/// Records the one-time explanations shown for [next].
void acknowledgeExitChoice(
  AppController app,
  UsqueProfile base,
  ExitChoice next,
) {
  if (needsSmartRegionNotice(app, _regionOf(next))) {
    unawaited(app.acknowledgeRegionNotice());
  }
  if (needsChainNotice(app, base, _chainOf(next))) {
    unawaited(app.acknowledgeChainNotice());
  }
}

/// Applies one tap in the exit picker through the same confirmed transaction
/// as the full editors. Returns whether a change was saved.
Future<bool> applyExitChoice(
  BuildContext context,
  AppController app,
  ExitChoice next,
) async {
  final s = app.strings;
  void tell(String message) => ScaffoldMessenger.maybeOf(context)
    ?..hideCurrentSnackBar()
    ..showSnackBar(SnackBar(content: Text(message)));
  if (app.networkShortcutsLocked ||
      next is RegionExit && app.engineCapabilities?.exitRegion != true) {
    tell(s.get('region_locked'));
    return false;
  }
  final base = app.activeProfile;
  final intent = app.connectionIntent;
  final change = exitChange(base, next);
  if (change.fields.isEmpty) return false;
  if (!await confirmExitChoice(context, app, base, next)) return false;
  if (!sameExitInputs(app.activeProfile, base) ||
      app.connectionIntent != intent ||
      app.networkShortcutsLocked) {
    if (context.mounted) tell(s.get('region_changed'));
    return false;
  }
  acknowledgeExitChoice(app, base, next);
  final previousError = app.lastError;
  final saved = await app.saveNetwork(
    change.profile,
    changedFields: change.fields,
  );
  // Home shows a new general error itself. A rejected save has no other
  // place on phones, where the old exit would just stay selected.
  if (!saved &&
      context.mounted &&
      (app.lastError == null || app.lastError == previousError)) {
    tell(app.networkSettingsMessage ?? s.get('settings_save_failed'));
  }
  return saved;
}

/// [explainSmart] adds the full explanation of how a region stays on WARP,
/// shown the first time Smart is chosen.
Future<bool> confirmExitChange(
  BuildContext context,
  AppStrings strings,
  String message, {
  bool explainSmart = false,
  bool firefox = false,
  String? title,
  IconData icon = LucideIcons.mapPin,
}) async {
  title ??= strings.get('region_title');
  final content = Column(
    mainAxisSize: MainAxisSize.min,
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      if (explainSmart)
        RegionExplainer(strings: strings, collapsible: false, firefox: firefox),
      if (explainSmart && message.isNotEmpty) const SizedBox(height: 16),
      if (message.isNotEmpty) Text(message),
    ],
  );
  Widget cancel(BuildContext context) => TextButton(
    onPressed: () => Navigator.pop(context, false),
    child: Text(strings.get('cancel')),
  );
  Widget proceed(BuildContext context) => FilledButton(
    key: const ValueKey('region-confirm'),
    onPressed: () => Navigator.pop(context, true),
    child: Text(strings.get('continue')),
  );
  // The full explanation needs the whole width of a phone. It follows the
  // picker, which is a sheet there as well.
  final result = explainSmart && MediaQuery.sizeOf(context).width < 600
      ? await showModalBottomSheet<bool>(
          context: context,
          useSafeArea: true,
          isScrollControlled: true,
          showDragHandle: true,
          sheetAnimationStyle: UsqueMotion.reduced(context)
              ? AnimationStyle.noAnimation
              : null,
          builder: (context) => _ConfirmSheet(
            title: title!,
            content: content,
            cancel: cancel(context),
            proceed: proceed(context),
          ),
        )
      : await showDialog<bool>(
          context: context,
          builder: (context) => UsqueDialog(
            title: title!,
            icon: icon,
            width: explainSmart ? 560 : 480,
            content: content,
            actions: [cancel(context), proceed(context)],
          ),
        );
  return result == true;
}

/// A long confirmation on a phone. The text scrolls when it has to, and the
/// two answers always stay in reach below it.
class _ConfirmSheet extends StatelessWidget {
  const _ConfirmSheet({
    required this.title,
    required this.content,
    required this.cancel,
    required this.proceed,
  });

  final String title;
  final Widget content;
  final Widget cancel;
  final Widget proceed;

  @override
  Widget build(BuildContext context) => SafeArea(
    top: false,
    child: Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(24, 0, 24, 12),
          child: Semantics(
            header: true,
            child: Text(title, style: Theme.of(context).textTheme.titleLarge),
          ),
        ),
        Flexible(
          child: SingleChildScrollView(
            padding: const EdgeInsets.symmetric(horizontal: 24),
            child: content,
          ),
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(24, 16, 24, 12),
          child: Row(
            children: [
              Expanded(child: cancel),
              const SizedBox(width: 12),
              Expanded(child: proceed),
            ],
          ),
        ),
      ],
    ),
  );
}

class ExitRegionEntry extends StatelessWidget {
  const ExitRegionEntry({
    required this.profile,
    required this.strings,
    required this.onTap,
    super.key,
  });
  final UsqueProfile profile;
  final AppStrings strings;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) => LinkRow(
    key: const ValueKey('exit-region-entry'),
    icon: LucideIcons.mapPin,
    title: strings.get('region_title'),
    subtitle: strings.get('region_entry_hint'),
    value: regionLabel(strings, profile.exitRegion),
    onTap: onTap,
  );
}

String replaceChainHint(AppStrings s) =>
    '${s.chain('title')} → ${s.get('off')}';
