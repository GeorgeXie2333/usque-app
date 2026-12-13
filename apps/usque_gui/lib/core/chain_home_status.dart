import '../models/app_models.dart';
import '../widgets/common.dart';
import 'app_strings.dart';
import 'chain_strings.dart';
import 'connection_presentation.dart';

/// Home headline, ring, and mobile chain row for an enabled chain.
///
/// Desktop publishes `connectingH3` before the handshake and Android stays on
/// `preparing` until that handshake returns. The chain stage is the status
/// both platforms already share, so the home surface reads it instead of the
/// platform connection phase.
class ChainHomeStatus {
  const ChainHomeStatus({
    required this.drivesHome,
    required this.showChainRow,
    required this.overallKey,
    this.stepKey,
    required this.chainCatalog,
    required this.mode,
    required this.tone,
  });

  /// The headline and ring follow [labelKey]. Chain-off keeps the connection
  /// phase, as does an idle enabled chain or a connected or failed session
  /// whose chain payload is gone.
  final bool drivesHome;

  /// The mobile chain row is omitted when the chain is off and idle, and when
  /// a live session has no chain payload (so it cannot say "disconnected").
  final bool showChainRow;

  /// The Proxy page keeps the overall state. Home names the observed step.
  final String overallKey;
  final String? stepKey;
  String get labelKey => stepKey ?? overallKey;

  /// Chain-catalog keys collide with the main catalog, so they are not read
  /// through `AppStrings.get`.
  final bool chainCatalog;
  final RingMode mode;
  final StatusTone tone;

  String label(AppStrings strings) =>
      chainCatalog ? strings.chain(labelKey) : strings.get(labelKey);

  static const off = ChainHomeStatus(
    drivesHome: false,
    showChainRow: false,
    overallKey: 'disconnected',
    chainCatalog: false,
    mode: RingMode.idle,
    tone: StatusTone.neutral,
  );

  /// OpenVPN, WireGuard, and VPN Gate share one stage. Desktop clears the
  /// legacy gate stage while a profile is current, so a live chain stage wins.
  /// The gate stage fills in only while the chain stage is still `disabled`.
  static String stage({
    required String chainStage,
    required String gateStage,
  }) => chainStage != 'disabled' ? chainStage : gateStage;

  /// Sparse status refreshes can omit the separate WARP observation. Later
  /// chain setup stages require WARP to be up; failure alone says nothing
  /// about which hop failed. Unknown observations remain unknown.
  static String? warpLabelKey({
    required ConnectionPhase phase,
    required String chainStage,
    required String gateStage,
    String? reportedStage,
  }) {
    if (phase == ConnectionPhase.disconnected) return 'disconnected';
    if (phase == ConnectionPhase.disconnecting) return 'disconnecting';
    final observed = switch (reportedStage) {
      'connected' ||
      'connecting' ||
      'reconnecting' ||
      'disconnected' ||
      'error' => reportedStage,
      _ => null,
    };
    if (observed != null) return observed;
    final resolved = stage(chainStage: chainStage, gateStage: gateStage);
    if (phase == ConnectionPhase.error || resolved == 'error') return null;
    if (resolved == 'reconnecting') return null;
    if (const {
      'connecting_server',
      'negotiating',
      'configuring_network',
      'connected',
    }.contains(resolved)) {
      return 'connected';
    }
    return switch (phase) {
      ConnectionPhase.connected || ConnectionPhase.degraded => 'connected',
      ConnectionPhase.preparing ||
      ConnectionPhase.connectingH3 ||
      ConnectionPhase.connectingH2 => 'connecting',
      ConnectionPhase.reconnecting => 'reconnecting',
      _ => null,
    };
  }

  static ChainHomeStatus of({
    required ConnectionPhase phase,
    required bool chainEnabled,
    required String chainStage,
    required String gateStage,
    required bool hasCurrentProfile,
    required bool hasGateServer,
    String? warpStage,
    String? failureSource,
  }) {
    final resolved = stage(chainStage: chainStage, gateStage: gateStage);
    final hasSession =
        hasCurrentProfile || hasGateServer || resolved != 'disabled';
    // A dropped chain payload must not turn an up or failed tunnel into
    // "disconnected". The headline keeps the connection phase.
    final payloadMissing =
        chainEnabled &&
        resolved == 'disabled' &&
        (phase == ConnectionPhase.connected ||
            phase == ConnectionPhase.degraded ||
            (phase == ConnectionPhase.error && failureSource == null));
    if ((!chainEnabled && resolved == 'disabled') || payloadMissing) {
      return off;
    }
    final status = _status(
      phase: phase,
      chainEnabled: chainEnabled,
      stage: resolved,
      hasSession: hasSession,
      warpStage: warpStage,
      failureSource: failureSource,
    );
    return ChainHomeStatus(
      drivesHome:
          chainEnabled &&
          !(phase == ConnectionPhase.disconnected && resolved == 'disabled'),
      showChainRow: true,
      overallKey: status.labelKey,
      stepKey: status.stepKey,
      chainCatalog: status.chainCatalog,
      mode: status.mode,
      tone: status.tone,
    );
  }

  ConnectionPresentation presentation(ConnectionPresentation connection) =>
      ConnectionPresentation(
        mode: mode,
        tone: tone,
        labelKey: labelKey,
        actionKey: connection.actionKey,
        recoverable: connection.recoverable,
      );
}

class _ChainVisual {
  const _ChainVisual(
    this.labelKey,
    this.mode,
    this.tone, {
    this.chainCatalog = false,
    this.stepKey,
  });
  final String labelKey;
  final String? stepKey;
  final RingMode mode;
  final StatusTone tone;
  final bool chainCatalog;
}

_ChainVisual _status({
  required ConnectionPhase phase,
  required bool chainEnabled,
  required String stage,
  required bool hasSession,
  required String? warpStage,
  required String? failureSource,
}) {
  if (phase == ConnectionPhase.disconnecting && (hasSession || chainEnabled)) {
    return const _ChainVisual(
      'disconnecting',
      RingMode.scan,
      StatusTone.neutral,
      chainCatalog: true,
    );
  }
  if (stage == 'error' || (phase == ConnectionPhase.error && chainEnabled)) {
    // Cleanup can disconnect WARP after either hop fails. Only the engine's
    // attribution for this attempt can distinguish the two failures.
    return _ChainVisual(
      'error',
      RingMode.fault,
      StatusTone.danger,
      chainCatalog: true,
      stepKey: switch (failureSource) {
        'warp' => 'warp_failed',
        'proxy_node' => 'node_failed',
        _ => null,
      },
    );
  }
  // The WARP observation can change before the node driver publishes its
  // own recovery stage. Do not leave a green headline during that gap.
  if (stage == 'connected' && warpStage == 'reconnecting') {
    return const _ChainVisual(
      'connecting',
      RingMode.scan,
      StatusTone.brand,
      chainCatalog: true,
      stepKey: 'reconnecting_warp',
    );
  }
  if (stage == 'connected') {
    // A degraded tunnel keeps that wording. Any other phase, including one
    // still reporting "preparing", follows the chain's connected stage.
    if (phase == ConnectionPhase.degraded) {
      return const _ChainVisual(
        'degraded',
        RingMode.steady,
        StatusTone.warning,
      );
    }
    return const _ChainVisual(
      'connected',
      RingMode.steady,
      StatusTone.success,
      chainCatalog: true,
    );
  }
  final preparing =
      chainEnabled &&
      stage == 'disabled' &&
      (phase == ConnectionPhase.preparing ||
          phase == ConnectionPhase.connectingH3 ||
          phase == ConnectionPhase.connectingH2 ||
          phase == ConnectionPhase.reconnecting);
  if (preparing ||
      const {
        'connecting_warp',
        'connecting_server',
        'negotiating',
        'configuring_network',
        'reconnecting',
      }.contains(stage)) {
    final retry =
        stage == 'reconnecting' || phase == ConnectionPhase.reconnecting;
    final step = switch (warpStage) {
      'connecting' when !retry => 'connecting_warp',
      'connecting' || 'reconnecting' => 'reconnecting_warp',
      'connected' when stage == 'reconnecting' => 'reconnecting_node',
      _ when stage == 'configuring_network' => 'configuring_network',
      _ when stage == 'connecting_warp' =>
        retry ? 'reconnecting_warp' : 'connecting_warp',
      null || 'connected'
          when stage == 'connecting_server' || stage == 'negotiating' =>
        retry ? 'reconnecting_node' : 'connecting_node',
      _ => null,
    };
    if (retry && step == null) {
      return const _ChainVisual(
        'reconnecting',
        RingMode.scan,
        StatusTone.brand,
      );
    }
    return _ChainVisual(
      'connecting',
      RingMode.scan,
      StatusTone.brand,
      chainCatalog: true,
      stepKey: step,
    );
  }
  if (chainEnabled && stage == 'disabled') {
    return const _ChainVisual(
      'enabled_idle',
      RingMode.idle,
      StatusTone.neutral,
      chainCatalog: true,
    );
  }
  return const _ChainVisual('disconnected', RingMode.idle, StatusTone.neutral);
}
