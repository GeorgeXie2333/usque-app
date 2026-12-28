part of 'vpngate_models.dart';

/// Combined result of the mirror's tunnel tests for one configuration.
enum VpnGateProbeStatus {
  verified,
  failed,
  unknown;

  static VpnGateProbeStatus parse(Object? value) => switch (value) {
    'verified' => verified,
    'failed' => failed,
    _ => unknown,
  };
}

/// Engine-side list order. Favorites keep their saved order.
enum VpnGateSort {
  status,
  latency,
  score,
  speed;

  /// The request value; an older Engine ignores the field.
  String get wireName => name;
}

/// One mirror tunnel test: the scheduled Render run or the batch sweep.
class VpnGateProbeResult {
  const VpnGateProbeResult({
    this.status = VpnGateProbeStatus.unknown,
    this.stage = '',
    this.checkedAt,
    this.lastSuccessAt,
    this.httpsMs,
    this.attempts,
    this.successes,
  });
  final VpnGateProbeStatus status;
  final String stage;
  final DateTime? checkedAt, lastSuccessAt;
  final int? httpsMs, attempts, successes;
  factory VpnGateProbeResult.fromMap(Map<Object?, Object?> map) =>
      VpnGateProbeResult(
        status: VpnGateProbeStatus.parse(map['status']),
        stage: map['stage'] as String? ?? '',
        checkedAt: DateTime.tryParse(map['checked_at'] as String? ?? ''),
        lastSuccessAt: DateTime.tryParse(
          map['last_success_at'] as String? ?? '',
        ),
        httpsMs: (map['https_ms'] as num?)?.toInt(),
        attempts: (map['attempts'] as num?)?.toInt(),
        successes: (map['successes'] as num?)?.toInt(),
      );
  @override
  bool operator ==(Object other) =>
      other is VpnGateProbeResult &&
      status == other.status &&
      stage == other.stage &&
      checkedAt == other.checkedAt &&
      lastSuccessAt == other.lastSuccessAt &&
      httpsMs == other.httpsMs &&
      attempts == other.attempts &&
      successes == other.successes;
  @override
  int get hashCode => Object.hash(
    status,
    stage,
    checkedAt,
    lastSuccessAt,
    httpsMs,
    attempts,
    successes,
  );
}

class VpnGatePoolMetadata {
  const VpnGatePoolMetadata({
    this.firstSeenAt,
    this.lastSeenAt,
    this.present = false,
    this.vpnStatus = VpnGateProbeStatus.unknown,
    this.checkedAt,
    this.lastSuccessAt,
    this.httpsMs,
    this.scheduled,
    this.sweep,
    this.inPool = true,
  });
  final DateTime? firstSeenAt, lastSeenAt;

  /// Time of the deciding tunnel test, or of the newest inconclusive one.
  final DateTime? checkedAt;
  final DateTime? lastSuccessAt;
  final bool present, inPool;
  final VpnGateProbeStatus vpnStatus;

  /// HTTPS time of the deciding verified test.
  final int? httpsMs;
  final VpnGateProbeResult? scheduled, sweep;
  factory VpnGatePoolMetadata.fromMap(Map<Object?, Object?> map) {
    VpnGateProbeResult? probe(Object? value) =>
        value is Map ? VpnGateProbeResult.fromMap(value) : null;
    return VpnGatePoolMetadata(
      firstSeenAt: DateTime.tryParse(map['first_seen_at'] as String? ?? ''),
      lastSeenAt: DateTime.tryParse(map['last_seen_at'] as String? ?? ''),
      present: map['present_in_latest_source'] == true,
      vpnStatus: VpnGateProbeStatus.parse(map['vpn_status']),
      checkedAt: DateTime.tryParse(map['vpn_checked_at'] as String? ?? ''),
      lastSuccessAt: DateTime.tryParse(
        map['vpn_last_success_at'] as String? ?? '',
      ),
      httpsMs: (map['vpn_https_ms'] as num?)?.toInt(),
      scheduled: probe(map['scheduled_probe']),
      sweep: probe(map['sweep_probe']),
      inPool: map['in_pool'] == true,
    );
  }
  @override
  bool operator ==(Object other) =>
      other is VpnGatePoolMetadata &&
      firstSeenAt == other.firstSeenAt &&
      lastSeenAt == other.lastSeenAt &&
      present == other.present &&
      vpnStatus == other.vpnStatus &&
      checkedAt == other.checkedAt &&
      lastSuccessAt == other.lastSuccessAt &&
      httpsMs == other.httpsMs &&
      scheduled == other.scheduled &&
      sweep == other.sweep &&
      inPool == other.inPool;
  @override
  int get hashCode => Object.hash(
    firstSeenAt,
    lastSeenAt,
    present,
    vpnStatus,
    checkedAt,
    lastSuccessAt,
    httpsMs,
    scheduled,
    sweep,
    inPool,
  );
}

class VpnGateFavoriteMetadata {
  const VpnGateFavoriteMetadata({
    required this.configSha256,
    required this.savedAt,
    this.latestConfigSha256,
  });
  final String configSha256;
  final DateTime savedAt;
  final String? latestConfigSha256;
  factory VpnGateFavoriteMetadata.fromMap(Map<Object?, Object?> map) =>
      VpnGateFavoriteMetadata(
        configSha256: map['config_sha256'] as String? ?? '',
        savedAt: DateTime.fromMillisecondsSinceEpoch(
          (map['saved_at_unix_ms'] as num?)?.toInt() ?? 0,
        ),
        latestConfigSha256: _text(map['latest_config_sha256']),
      );
  @override
  bool operator ==(Object other) =>
      other is VpnGateFavoriteMetadata &&
      configSha256 == other.configSha256 &&
      savedAt == other.savedAt &&
      latestConfigSha256 == other.latestConfigSha256;
  @override
  int get hashCode => Object.hash(configSha256, savedAt, latestConfigSha256);
}

class VpnGateNodeRequest {
  const VpnGateNodeRequest({
    required this.operationId,
    required this.action,
    this.serverId = '',
    this.configSha256 = '',
    this.expectedFavoriteHash = '',
    this.expectedSourceEpoch = '',
    this.countryCode = '',
    this.accountId = '',
  });
  final String operationId,
      action,
      serverId,
      configSha256,
      expectedFavoriteHash,
      expectedSourceEpoch,
      countryCode,
      accountId;
  Map<String, Object?> toMap() => {
    'operation_id': operationId,
    'action': action,
    'server_id': serverId,
    'config_sha256': configSha256,
    'expected_favorite_hash': expectedFavoriteHash,
    if (expectedSourceEpoch.isNotEmpty)
      'expected_source_epoch': expectedSourceEpoch,
    if (countryCode.isNotEmpty) 'country_code': countryCode,
    if (accountId.isNotEmpty) 'account_id': accountId,
  };
}

class VpnGateNodeProgress {
  const VpnGateNodeProgress({
    this.operationId = '',
    this.serverId = '',
    this.configSha256 = '',
    this.stage = '',
    this.error,
  });
  final String operationId, serverId, configSha256, stage;
  final String? error;
  bool get running => stage == 'preparing';
  factory VpnGateNodeProgress.fromMap(Map<Object?, Object?> map) =>
      VpnGateNodeProgress(
        operationId: map['operation_id'] as String? ?? '',
        serverId: map['server_id'] as String? ?? '',
        configSha256: map['config_sha256'] as String? ?? '',
        stage: map['stage'] as String? ?? '',
        error: _text(map['error']),
      );
}
