import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/chain_strings.dart';
import '../core/country_strings.dart';
import '../models/app_models.dart';
import '../state/app_controller.dart';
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
  _ => kind,
};

/// Turning the region off returns to a retained proxy when the saved
/// CONNECT-IP DNS mode depends on it.
bool regionRestoresProxy(UsqueProfile base, ExitRegionSettings? next) =>
    next?.enabled != true &&
    base.exitRegion?.enabled == true &&
    base.dataPlane != DataPlaneMode.l4Proxy &&
    base.proxy.dnsMode == ProxyDnsMode.edgeResolved &&
    base.chainExit?.source.isProxy == true;

/// The fields a region or exit change was confirmed against. Profiles are
/// rebuilt on every read, so compare values rather than identity.
bool sameExitInputs(UsqueProfile a, UsqueProfile b) =>
    a.id == b.id &&
    a.exitRegion == b.exitRegion &&
    a.chainExit == b.chainExit &&
    a.vpnGate == b.vpnGate &&
    a.dataPlane == b.dataPlane &&
    a.transport == b.transport &&
    a.masqueConnections == b.masqueConnections &&
    a.proxy.dnsMode == b.proxy.dnsMode;

bool needsSmartRegionNotice(AppController app, ExitRegionSettings? next) =>
    next != null && next.enabled && next.automatic && !app.regionNoticeSeen;

/// What a region change must explain before it is saved. Changing only the
/// country keeps the temporary transport already in effect, so it needs no
/// confirmation of its own. The first Smart choice is explained separately by
/// [RegionExplainer] in the same confirmation.
List<String> regionChangeNotices(
  AppController app,
  UsqueProfile base,
  ExitRegionSettings? next, {
  bool scene = false,
}) {
  final s = app.strings;
  final enabled = next?.enabled == true;
  final enabling = enabled && base.exitRegion?.enabled != true;
  return [
    if (enabled && base.chainEnabled) replaceChainHint(s),
    if (regionRestoresProxy(base, next)) s.get('region_disable'),
    if (enabling && !scene && regionTransportChanges(s, base).isNotEmpty)
      regionRuntimeHint(s, base),
    if (enabled && next!.direct) s.get('region_direct_warning'),
  ];
}

/// The profile and changed fields that apply [next] to [base].
({UsqueProfile profile, List<String> fields}) regionChange(
  UsqueProfile base,
  ExitRegionSettings? next,
) {
  final switchExit = next?.enabled == true && base.chainEnabled;
  final restoreProxy = regionRestoresProxy(base, next);
  return (
    profile: base.copyWith(
      exitRegion: next,
      chainExit: switchExit || restoreProxy
          ? base.chainExit?.copyWith(enabled: restoreProxy)
          : null,
      vpnGate: switchExit ? base.vpnGate.copyWith(enabled: false) : null,
    ),
    fields: [
      'exit_region',
      if (switchExit || restoreProxy) ...['vpn_gate', 'chain_exit'],
    ],
  );
}

/// Saves a Smart country, or turns the region off with a null [country],
/// through the same confirmed transaction as the full editor. Manual helpers
/// stay on the editor. Returns whether a change was saved.
Future<bool> applyQuickRegion(
  BuildContext context,
  AppController app,
  String? country,
) async {
  final s = app.strings;
  void tell(String message) => ScaffoldMessenger.maybeOf(context)
    ?..hideCurrentSnackBar()
    ..showSnackBar(SnackBar(content: Text(message)));
  if (app.networkShortcutsLocked ||
      app.engineCapabilities?.exitRegion != true) {
    tell(s.get('region_locked'));
    return false;
  }
  final base = app.activeProfile;
  final intent = app.connectionIntent;
  final saved = base.exitRegion;
  final ExitRegionSettings next;
  if (country == null) {
    if (saved == null || !saved.enabled) return false;
    next = saved.withEnabled(false);
  } else {
    next = ExitRegionSettings(country: country);
    if (saved == next) return false;
  }
  final explainSmart = needsSmartRegionNotice(app, next);
  final notices = regionChangeNotices(app, base, next);
  if ((notices.isNotEmpty || explainSmart) &&
      !await confirmExitChange(
        context,
        s,
        notices.join('\n\n'),
        explainSmart: explainSmart,
      )) {
    return false;
  }
  if (!sameExitInputs(app.activeProfile, base) ||
      app.connectionIntent != intent ||
      app.networkShortcutsLocked) {
    if (context.mounted) tell(s.get('region_changed'));
    return false;
  }
  if (explainSmart) unawaited(app.acknowledgeRegionNotice());
  final change = regionChange(base, next);
  return app.saveNetwork(change.profile, changedFields: change.fields);
}

/// [explainSmart] adds the full explanation of how a region stays on WARP,
/// shown the first time Smart is chosen.
Future<bool> confirmExitChange(
  BuildContext context,
  AppStrings strings,
  String message, {
  bool explainSmart = false,
}) async {
  final result = await showDialog<bool>(
    context: context,
    builder: (context) => UsqueDialog(
      title: strings.get('region_title'),
      icon: LucideIcons.mapPin,
      width: explainSmart ? 560 : 480,
      content: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (explainSmart)
            RegionExplainer(strings: strings, collapsible: false),
          if (explainSmart && message.isNotEmpty) const SizedBox(height: 16),
          if (message.isNotEmpty) Text(message),
        ],
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(context, false),
          child: Text(strings.get('cancel')),
        ),
        FilledButton(
          key: const ValueKey('region-confirm'),
          onPressed: () => Navigator.pop(context, true),
          child: Text(strings.get('continue')),
        ),
      ],
    ),
  );
  return result == true;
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
