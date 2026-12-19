import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/chain_strings.dart';
import '../core/country_strings.dart';
import '../models/app_models.dart';
import 'common.dart';
import 'usque_dialog.dart';

String regionLabel(AppStrings strings, ExitRegionSettings? region) {
  if (region == null || !region.enabled) return strings.get('off');
  if (region.automatic) return '${strings.countryName(region.country)} · Smart';
  final helper = region.custom?.source.label ?? 'VPN Gate';
  return "${strings.get('region_manual')} · $helper";
}

String observedHelperLabel(AppStrings strings, String code) {
  final country = code.isEmpty
      ? strings.get('region_unknown')
      : strings.countryName(code);
  return "${strings.get('region_observed')} · $country";
}

String regionRuntimeHint(AppStrings s, UsqueProfile profile) => [
  s.get('region_transport'),
  if (profile.transport != TransportPolicy.http3)
    '${s.get('transport')} · ${s.get(profile.transport.name)} → HTTP/3',
  if (profile.dataPlane != DataPlaneMode.connectIp) 'L4 → CONNECT-IP',
  if (profile.masqueConnections != 1)
    'MASQUE · ${profile.masqueConnections} → 1',
  if (profile.proxy.dnsMode == ProxyDnsMode.edgeResolved)
    'DNS · ${s.get('region_dns')}',
].join('\n');

Future<bool> confirmExitChange(
  BuildContext context,
  AppStrings strings,
  String message,
) async {
  final result = await showDialog<bool>(
    context: context,
    builder: (context) => UsqueDialog(
      title: strings.get('region_title'),
      icon: LucideIcons.mapPin,
      content: Text(message),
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
    subtitle: profile.regionEnabled ? strings.get('region_transport') : null,
    value: regionLabel(strings, profile.exitRegion),
    onTap: onTap,
  );
}

String replaceChainHint(AppStrings s) =>
    '${s.chain('title')} → ${s.get('off')}';
