import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/chain_scope_presentation.dart';
import '../core/chain_strings.dart';
import '../core/proton_strings.dart';
import '../core/user_facing_errors.dart';
import '../core/vpn_gate_presentation.dart';
import '../models/app_models.dart';
import '../state/app_controller.dart';
import 'chain_source_icon.dart';
import 'common.dart';
import 'controller_selector.dart';
import 'vpn_gate_summary.dart';

/// The chain string key and tone that mark the configuration the running
/// session uses, or null when no session holds one. A failed session never
/// reads as connected.
(String, StatusTone)? chainCurrentMarker(EngineSnapshot snapshot) {
  final chain = snapshot.chainExit;
  if (chain.currentProfile == null) return null;
  if (chain.stage == 'error' || snapshot.phase == ConnectionPhase.error) {
    return ('error', StatusTone.danger);
  }
  if (snapshot.phase == ConnectionPhase.disconnecting) {
    return ('disconnecting', StatusTone.neutral);
  }
  if (chain.stage == 'connected' && snapshot.isConnected) {
    return ('current', StatusTone.success);
  }
  if (snapshot.isTransitional) return ('connecting', StatusTone.brand);
  return null;
}

/// Runtime state of the chain, independent of the draft being edited.
class ChainCurrentConnection extends StatelessWidget {
  const ChainCurrentConnection({
    required this.controller,
    required this.configuredEnabled,
    super.key,
  });
  final AppController controller;
  final bool configuredEnabled;

  @override
  Widget build(BuildContext context) =>
      ControllerSelector<
        (
          ChainExitStatus,
          VpnGateStatus,
          ConnectionPhase,
          String?,
          String?,
          String,
          ChainScopePresentation,
        )
      >(
        controller: controller,
        selector: (app) => (
          app.snapshot.chainExit,
          app.snapshot.vpnGate,
          app.snapshot.phase,
          app.snapshot.warning,
          app.lastError,
          app.strings.catalogId,
          _scope(app),
        ),
        builder: (context, _) => _build(context),
      );

  ChainScopePresentation _scope(AppController app) => ChainScopePresentation.of(
    app.snapshot,
    app.networkSettings.state?.appliedProfile,
    isAndroid: defaultTargetPlatform == TargetPlatform.android,
  );

  Widget _build(BuildContext context) {
    final strings = controller.strings;
    final theme = Theme.of(context);
    final snapshot = controller.snapshot;
    final chain = snapshot.chainExit;
    final current = chain.currentProfile;
    final scope = _scope(controller);
    final gateView =
        current == null &&
            scope.source?.isProxy != true &&
            (snapshot.vpnGate.stage != 'disabled' ||
                controller.activeProfile.chainSource == ChainSource.vpnGate)
        ? VpnGatePresentation(snapshot, configuredEnabled: configuredEnabled)
        : null;
    final gateServer = gateView?.server;
    final hasSession =
        current != null || gateServer != null || snapshot.isTransitional;
    final stateKey =
        snapshot.phase == ConnectionPhase.disconnecting && hasSession
        ? 'disconnecting'
        : chain.stage == 'error' ||
              snapshot.phase == ConnectionPhase.error && configuredEnabled
        ? 'error'
        : !hasSession
        ? configuredEnabled
              ? 'disconnected'
              : 'disabled'
        : chain.stage == 'connected' && snapshot.isConnected
        ? 'connected'
        : snapshot.isTransitional
        ? 'connecting'
        : 'disconnected';
    final statusLabel = gateView != null
        ? switch (gateView.statusKey) {
            'gate_disabled' => strings.chain('disabled'),
            'gate_no_connection' => strings.chain('disconnected'),
            _ => strings.get(gateView.statusKey),
          }
        : strings.chain(stateKey);
    final tone = gateView != null
        ? gateView.failed
              ? StatusTone.danger
              : gateView.connected
              ? StatusTone.success
              : gateView.busy
              ? StatusTone.brand
              : StatusTone.neutral
        : switch (stateKey) {
            'connected' => StatusTone.success,
            'error' => StatusTone.danger,
            'connecting' || 'disconnecting' => StatusTone.brand,
            _ => StatusTone.neutral,
          };
    final failure = chain.failure;
    String reason(String value) {
      final proton = protonGateFailure(strings, value);
      if (proton != null) return proton;
      final key = 'failure_$value';
      final label = strings.chain(key);
      return label == strings.chain('invalid_configuration') ? value : label;
    }

    // Label/value pairs stay within reading distance on wide pages instead
    // of pushing the value to the far edge of the form column.
    Widget fact(String label, Widget value) => Align(
      alignment: AlignmentDirectional.centerStart,
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 520),
        child: ReadoutRow(label: label, stackWhenNarrow: true, value: value),
      ),
    );
    Widget plain(String value) => Text(
      value,
      textAlign: TextAlign.end,
      style: theme.textTheme.bodyMedium,
    );

    return ContentSection(
      key: const ValueKey('chain-current-connection'),
      title: strings.chain('current'),
      gap: 8,
      child: PanelStack(
        spacing: 6,
        children: [
          Semantics(
            liveRegion: true,
            child: InlineStatus(label: statusLabel, tone: tone),
          ),
          if (gateView?.warpKey case final warpKey?)
            Text(
              'WARP: ${strings.get(warpKey)}',
              style: theme.textTheme.bodyMedium?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          if (current != null)
            Row(
              children: [
                ChainSourceIcon(
                  source: current.source,
                  size: 18,
                  color: theme.colorScheme.onSurfaceVariant,
                ),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    '${strings.chainSourceLabel(current.source)} · ${current.name}',
                  ),
                ),
              ],
            )
          else if (gateServer != null) ...[
            Row(
              children: [
                Icon(
                  LucideIcons.globe,
                  size: 18,
                  color: theme.colorScheme.onSurfaceVariant,
                ),
                const SizedBox(width: 8),
                const Expanded(child: Text('VPN Gate')),
              ],
            ),
            VpnGateNodeIdentity(server: gateServer),
          ],
          if (current?.source.isProxy == true &&
              chain.stage == 'connected' &&
              snapshot.isConnected) ...[
            fact(
              strings.chain('tcp_forwarding'),
              plain(
                strings.chain(
                  chain.tcpConnectVerified ? 'verified' : 'not_verified',
                ),
              ),
            ),
            fact(
              'UDP',
              plain(
                strings.chain(switch (chain.proxyUdp) {
                  'available' => 'udp_association',
                  'unavailable' => 'unavailable',
                  _ => 'not_verified',
                }),
              ),
            ),
          ],
          if (!scope.isEmpty)
            Text(
              scope.message(strings),
              key: const ValueKey('chain-current-scope'),
              style: theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          if (chain.attemptingEndpoint case final endpoint?)
            fact(
              strings.chain('attempting'),
              MonoValue(
                value:
                    '${endpoint.label} (${chain.attemptCount}/${chain.candidateCount})',
              ),
            ),
          if (chain.activeEndpoint case final endpoint?)
            fact(strings.chain('actual_endpoint'), MonoValue(value: endpoint)),
          if (chain.attemptFailures.isNotEmpty)
            Text(
              '${strings.chain('attempt_failures')}: ${chain.attemptFailures.map(reason).join(', ')}',
              style: theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          if (failure != null)
            Padding(
              padding: const EdgeInsets.only(top: 4),
              child: WarningBanner(
                key: const ValueKey('chain-failure'),
                title: strings.chain('error'),
                message:
                    protonGateFailure(strings, failure) ??
                    gateDirectoryFailure(strings, failure) ??
                    switch (failure) {
                      'authentication' => strings.chain(
                        'authentication_failed',
                      ),
                      // Its retries are used up, so say what to do instead.
                      'unreachable' => strings.chain('node_error'),
                      _ =>
                        strings
                            .chain('failure_reason')
                            .replaceAll('{reason}', reason(failure)),
                    },
                danger: true,
              ),
            ),
          if (chain.dnsUnavailable)
            Padding(
              padding: const EdgeInsets.only(top: 4),
              child: WarningBanner(
                title: strings.chain('dns_unavailable_title'),
                message: strings.chain('dns_unavailable'),
              ),
            ),
          if (gateView?.failed == true)
            if ((snapshot.warning ??
                    controller.lastError ??
                    snapshot.vpnGate.failure)
                case final error?)
              Align(
                alignment: AlignmentDirectional.centerStart,
                child: TextButton.icon(
                  onPressed: () => showVpnGateError(context, strings, error),
                  icon: const Icon(LucideIcons.info, size: 18),
                  label: Text(strings.get('gate_error_details')),
                ),
              ),
        ],
      ),
    );
  }
}
