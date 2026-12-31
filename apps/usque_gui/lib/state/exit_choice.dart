import 'package:flutter/foundation.dart';

import '../models/app_models.dart';

/// Where the saved settings send traffic. Exactly one is in effect.
enum ExitMode { automatic, smart, manual, chain }

ExitMode exitMode(UsqueProfile profile) {
  final region = profile.exitRegion;
  if (region != null && region.enabled) {
    return region.automatic ? ExitMode.smart : ExitMode.manual;
  }
  return profile.chainEnabled ? ExitMode.chain : ExitMode.automatic;
}

/// One exit a user can pick. Every picker, editor and shortcut turns its
/// choice into settings through [exitChange], so choosing one exit always
/// switches off the others and keeps their retained settings.
@immutable
sealed class ExitChoice {
  const ExitChoice();
}

/// WARP assigns the exit. A retained region or chain is never restored.
class DefaultExit extends ExitChoice {
  const DefaultExit();
}

/// A WARP exit region: a country, or one temporary server.
class RegionExit extends ExitChoice {
  const RegionExit(this.region, {this.gateCount});
  final int? gateCount;
  final ExitRegionSettings region;
}

/// A node reached through WARP. A disabled [chain] only edits the retained
/// selection and leaves the default exit in effect.
class ChainExit extends ExitChoice {
  const ChainExit(this.chain, {this.gate, this.dataPlane});

  ChainExit.gate(VpnGateSettings gate)
    : this(
        ChainExitSettings(enabled: gate.enabled, source: ChainSource.vpnGate),
        gate: gate,
      );

  /// A saved configuration. Choosing it again keeps its endpoint override and
  /// Proton server, unless [protonServer] names another one.
  factory ChainExit.profile(
    UsqueProfile base,
    ChainProfileSummary profile, {
    ChainExitSettings? remembered,
    String? protonServer,
  }) {
    final chain =
        savedChain(base, profile, remembered) ??
        ChainExitSettings(source: profile.source, profileId: profile.id);
    return ChainExit(
      chain.copyWith(
        enabled: true,
        revision: profile.revision,
        protonServerId: protonServer,
      ),
    );
  }

  /// How [profile] was set last: in the settings while it is still the
  /// retained chain, else as [remembered] when another chain replaced it.
  static ChainExitSettings? savedChain(
    UsqueProfile base,
    ChainProfileSummary profile,
    ChainExitSettings? remembered,
  ) => [base.chainExit, remembered].nonNulls
      .where(
        (chain) =>
            chain.source == profile.source && chain.profileId == profile.id,
      )
      .firstOrNull;

  final ChainExitSettings chain;
  final VpnGateSettings? gate;

  /// Set when the node needs another data plane than the saved one.
  final DataPlaneMode? dataPlane;
}

typedef ExitChange = ({UsqueProfile profile, List<String> fields});

/// The settings and changed fields that put [next] into effect on [base].
/// Fields are empty when it already is.
ExitChange exitChange(UsqueProfile base, ExitChoice next) {
  final regionOff = base.exitRegion?.withEnabled(false);
  final gateOff = base.vpnGate.copyWith(enabled: false);
  final chainOff = base.chainExit?.copyWith(enabled: false);
  final (region, chain, gate) = switch (next) {
    DefaultExit() => (regionOff, chainOff, gateOff),
    RegionExit(:final region) => (region, chainOff, gateOff),
    ChainExit(:final chain, :final gate) => (
      chain.enabled ? regionOff : base.exitRegion,
      chain,
      gate ?? gateOff,
    ),
  };
  final target = base.copyWith(
    exitRegion: region,
    chainExit: chain,
    vpnGate: gate,
    dataPlane: next is ChainExit ? next.dataPlane : null,
  );
  final leavesEdgeDns =
      target.proxy.dnsMode == ProxyDnsMode.edgeResolved &&
      !supportsEdgeDns(target);
  final fields = [
    if (region != base.exitRegion) 'exit_region',
    if (chain != base.chainExit || gate != base.vpnGate) ...[
      'vpn_gate',
      'chain_exit',
    ],
    if (target.dataPlane != base.dataPlane) 'data_plane',
  ];
  return (
    profile: leavesEdgeDns
        ? target.copyWith(
            proxy: target.proxy.copyWith(dnsMode: ProxyDnsMode.remote),
          )
        : target,
    fields: [...fields, if (leavesEdgeDns) 'proxy.dns_mode'],
  );
}

/// Resolving at the proxy server needs a proxy that receives the names. A
/// region replaces the saved DNS mode only while it is active.
bool supportsEdgeDns(UsqueProfile profile) =>
    profile.regionEnabled ||
    profile.dataPlane == DataPlaneMode.l4Proxy ||
    profile.chainExit?.enabled == true && profile.chainSource.isProxy;

/// The fields an exit change was confirmed against. Profiles are rebuilt on
/// every read, so compare values rather than identity.
bool sameExitInputs(UsqueProfile a, UsqueProfile b) =>
    a.id == b.id &&
    a.exitRegion == b.exitRegion &&
    a.chainExit == b.chainExit &&
    a.vpnGate == b.vpnGate &&
    a.dataPlane == b.dataPlane &&
    a.transport == b.transport &&
    a.masqueConnections == b.masqueConnections &&
    a.proxy.dnsMode == b.proxy.dnsMode;
