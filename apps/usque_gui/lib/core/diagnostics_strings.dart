import '../models/diagnostics_models.dart';
import 'app_strings.dart';
import 'diagnostics_contract_generated.dart';
import 'proton_strings.dart';

String diagnosticStatusLabel(AppStrings strings, DiagnosticCheckStatus status) {
  return strings.get(switch (status) {
    DiagnosticCheckStatus.pending => 'diag_status_pending',
    DiagnosticCheckStatus.running => 'diag_status_running',
    DiagnosticCheckStatus.passed => 'diag_status_passed',
    DiagnosticCheckStatus.warning => 'diag_status_warning',
    DiagnosticCheckStatus.failed => 'diag_status_failed',
    DiagnosticCheckStatus.skipped => 'diag_status_skipped',
    DiagnosticCheckStatus.cancelled => 'diag_status_cancelled',
  });
}

String diagnosticCategoryLabel(
  AppStrings strings,
  DiagnosticCategory category,
) {
  return strings.get(switch (category) {
    DiagnosticCategory.localComponent => 'diag_cat_local',
    DiagnosticCategory.physicalNetwork => 'diag_cat_physical',
    DiagnosticCategory.transport => 'diag_cat_transport',
    DiagnosticCategory.tunnel => 'diag_cat_tunnel',
    DiagnosticCategory.protection => 'diag_cat_protection',
    DiagnosticCategory.recovery => 'diag_cat_recovery',
  });
}

String diagnosticCheckLabel(AppStrings strings, String checkId) {
  if (!DiagnosticsContract.checkIds.contains(checkId)) {
    return strings.get('diagnostics');
  }
  return _catalogOrFallback(
    strings,
    'diag_check_${checkId.replaceAll('.', '_')}',
    strings.get('diagnostics'),
  );
}

String diagnosticFailureTitle(AppStrings strings, String code) {
  if (!DiagnosticsContract.failureCodes.contains(code)) {
    return strings.get('operation_failed');
  }
  final proton = protonConnectionFailure(strings, code);
  if (proton != null) return proton;
  return _catalogOrFallback(
    strings,
    'diag_fail_$code',
    strings.get('operation_failed'),
  );
}

String diagnosticRemediation(AppStrings strings, String key) {
  if (key == 'review_proton_account') {
    return strings.proton('connection_review');
  }
  if (key == 'retry_proton_connection') {
    return strings.proton('connection_retry');
  }
  if (key == 'none' || key.isEmpty) {
    return strings.get('diag_fix_none');
  }
  if (!DiagnosticsContract.remediationKeys.contains(key)) {
    return strings.get('diag_fix_default');
  }
  final catalogKey = 'diag_fix_$key';
  final value = strings.get(catalogKey);
  if (value == catalogKey) {
    return strings.get('diag_fix_default');
  }
  return value;
}

String diagnosticFindingSummary(AppStrings strings, DiagnosticFinding finding) {
  if (finding.checkId == 'physical.network_present' &&
      finding.status == DiagnosticCheckStatus.warning &&
      finding.summaryKey == 'diagnostic_physical_network_present' &&
      finding.failure == null &&
      (finding.remediationKey.isEmpty || finding.remediationKey == 'none') &&
      finding.publicEvidence.contains('runtime_path')) {
    return strings.get('diag_physical_inferred');
  }
  if (DiagnosticsContract.summaryKeys.contains(finding.summaryKey) &&
      finding.summaryKey.startsWith('nq_finding_')) {
    final localized = strings.get(finding.summaryKey);
    if (localized != finding.summaryKey) return localized;
  }
  return strings.get(switch (finding.status) {
    DiagnosticCheckStatus.passed => 'diag_finding_passed',
    DiagnosticCheckStatus.warning => 'diag_finding_attention',
    DiagnosticCheckStatus.failed => 'diag_finding_failed',
    DiagnosticCheckStatus.skipped => 'diag_finding_skipped',
    DiagnosticCheckStatus.cancelled => 'diag_finding_cancelled',
    DiagnosticCheckStatus.running => 'diag_finding_running',
    DiagnosticCheckStatus.pending => 'diag_finding_pending',
  });
}

String diagnosticObservationSourceLabel(
  AppStrings strings,
  DiagnosticObservationSource source,
) => strings.get(switch (source) {
  DiagnosticObservationSource.config => 'diag_source_config',
  DiagnosticObservationSource.runtime => 'diag_source_runtime',
  DiagnosticObservationSource.platform => 'diag_source_platform',
  DiagnosticObservationSource.activeProbe => 'diag_source_active_probe',
  DiagnosticObservationSource.frontend => 'diag_source_frontend',
  DiagnosticObservationSource.unknown => 'diag_unknown',
});

String diagnosticObservationAvailabilityLabel(
  AppStrings strings,
  DiagnosticObservationAvailability availability,
) => strings.get(switch (availability) {
  DiagnosticObservationAvailability.observed => 'diag_availability_observed',
  DiagnosticObservationAvailability.inferred => 'diag_availability_inferred',
  DiagnosticObservationAvailability.unavailable =>
    'diag_availability_unavailable',
  DiagnosticObservationAvailability.stale => 'diag_availability_stale',
  DiagnosticObservationAvailability.notApplicable =>
    'diag_availability_not_applicable',
  DiagnosticObservationAvailability.unknown => 'diag_unknown',
});

String diagnosticSkipReason(AppStrings strings, DiagnosticFinding finding) {
  // Proxy sessions can be online without an Agent observation of the
  // physical or tunnel routes. Connecting again cannot supply that evidence.
  if ((finding.dependencyReason == 'no_active_runtime' ||
          finding.dependencyReason == 'no_active_tunnel') &&
      const {
        'diagnostic_ipv4_route_unknown',
        'diagnostic_ipv6_route_unknown',
        'diagnostic_physical_dns_unknown',
        'diagnostic_tunnel_routes_unknown',
      }.contains(finding.summaryKey)) {
    return strings.get('diag_skip_unobserved');
  }
  final key = switch (finding.dependencyReason) {
    'no_active_runtime' ||
    'no_active_tunnel' ||
    'no_transport_handshake' => 'diag_skip_disconnected',
    'not_configured' => 'diag_skip_disabled',
    'platform_capability_unavailable' => 'diag_skip_unsupported',
    'no_application_traffic' => 'diag_skip_traffic',
    'run_deep_diagnostics' => 'diag_skip_deep',
    _ => 'diag_finding_skipped',
  };
  return strings.get(key);
}

String diagnosticSessionStateLabel(
  AppStrings strings,
  DiagnosticSessionState state,
) {
  return strings.get(switch (state) {
    DiagnosticSessionState.pending => 'diag_session_pending',
    DiagnosticSessionState.running => 'diag_session_running',
    DiagnosticSessionState.cancelling => 'diag_session_cancelling',
    DiagnosticSessionState.completed => 'diag_session_completed',
    DiagnosticSessionState.failed => 'diag_session_failed',
    DiagnosticSessionState.cancelled => 'diag_session_cancelled',
  });
}

String connectionEventLabel(
  AppStrings strings,
  ConnectionTimelineEventType type,
) {
  return strings.get(switch (type) {
    ConnectionTimelineEventType.attemptStarted => 'diag_event_attempt_started',
    ConnectionTimelineEventType.endpointResolved =>
      'diag_event_endpoint_resolved',
    ConnectionTimelineEventType.socketConnected =>
      'diag_event_socket_connected',
    ConnectionTimelineEventType.tlsReady => 'diag_event_tls_ready',
    ConnectionTimelineEventType.quicReady => 'diag_event_quic_ready',
    ConnectionTimelineEventType.masqueAccepted => 'diag_event_masque_accepted',
    ConnectionTimelineEventType.peerSettingsReceived =>
      'diag_event_peer_settings_received',
    ConnectionTimelineEventType.addressAssigned =>
      'diag_event_address_assigned',
    ConnectionTimelineEventType.tunnelReady => 'diag_event_tunnel_ready',
    ConnectionTimelineEventType.firstPacketSent =>
      'diag_event_first_packet_sent',
    ConnectionTimelineEventType.firstPacketReceived =>
      'diag_event_first_packet_received',
    ConnectionTimelineEventType.fallbackStarted =>
      'diag_event_fallback_started',
    ConnectionTimelineEventType.reconnectScheduled =>
      'diag_event_reconnect_scheduled',
    ConnectionTimelineEventType.networkChanged => 'diag_event_network_changed',
    ConnectionTimelineEventType.recoveryProbeStarted =>
      'diag_event_recovery_probe_started',
    ConnectionTimelineEventType.recoveryProbeSucceeded =>
      'diag_event_recovery_probe_succeeded',
    ConnectionTimelineEventType.recoveryProbeFailed =>
      'diag_event_recovery_probe_failed',
    ConnectionTimelineEventType.pathPromoted => 'diag_event_path_promoted',
    ConnectionTimelineEventType.queueSaturated => 'diag_event_queue_saturated',
    ConnectionTimelineEventType.queueBackpressured =>
      'diag_event_queue_backpressured',
    ConnectionTimelineEventType.disconnected => 'diag_event_disconnected',
    ConnectionTimelineEventType.failed => 'diag_event_failed',
    ConnectionTimelineEventType.migrationStarted =>
      'diag_event_migration_started',
    ConnectionTimelineEventType.migrationPathValidated =>
      'diag_event_migration_path_validated',
    ConnectionTimelineEventType.migrationPromoted =>
      'diag_event_migration_promoted',
    ConnectionTimelineEventType.migrationFailed =>
      'diag_event_migration_failed',
    ConnectionTimelineEventType.pmtuChanged => 'diag_event_pmtu_changed',
    ConnectionTimelineEventType.pmtuRevalidationStarted =>
      'diag_event_pmtu_revalidation_started',
    ConnectionTimelineEventType.pmtuRevalidationFailed =>
      'diag_event_pmtu_revalidation_failed',
    ConnectionTimelineEventType.directDnsDegraded =>
      'diag_event_direct_dns_degraded',
    ConnectionTimelineEventType.directDnsRecovered =>
      'diag_event_direct_dns_recovered',
    ConnectionTimelineEventType.candidateRejected =>
      'diag_event_candidate_rejected',
    ConnectionTimelineEventType.pinRefreshStarted =>
      'diag_event_pin_refresh_started',
    ConnectionTimelineEventType.pinRefreshSucceeded =>
      'diag_event_pin_refresh_succeeded',
    ConnectionTimelineEventType.pinRefreshFailed =>
      'diag_event_pin_refresh_failed',
    ConnectionTimelineEventType.pinRetryStarted =>
      'diag_event_pin_retry_started',
    ConnectionTimelineEventType.pinRetryFailed => 'diag_event_pin_retry_failed',
    ConnectionTimelineEventType.unknown => 'diag_event_unknown',
  });
}

String _catalogOrFallback(AppStrings strings, String key, String fallback) {
  final value = strings.get(key);
  if (value == key) {
    return fallback;
  }
  return value;
}
