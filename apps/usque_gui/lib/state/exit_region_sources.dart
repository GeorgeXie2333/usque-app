import 'dart:async';

import 'package:flutter/foundation.dart';

import '../core/app_strings.dart';
import '../core/country_strings.dart';
import '../core/iso_countries.dart';
import '../models/app_models.dart';
import '../services/firefox_region_client.dart';
import 'app_controller.dart';

/// The server a Proton account is set to, by the ID of its library entry.
typedef ProtonAccount = ({String? serverId, String serverName, int servers});

/// One inventory per editor, shared with its country picker. No individual
/// server, credential, or previous connection result is needed for the list.
class ExitRegionSources extends ChangeNotifier {
  ExitRegionSources(this.app, this.profileId, {this.includeFirefox = true}) {
    app.addListener(_onAppChanged);
    _syncFirefox(refresh: false);
  }

  final bool includeFirefox;
  FirefoxRegionClient? _client;
  ValueListenable<FirefoxPool?>? _pool;

  void _onAppChanged() => _syncFirefox(refresh: true);

  void _syncFirefox({required bool refresh}) {
    if (_closed) return;
    final nextClient = includeFirefox && profileId == app.activeProfile.id
        ? app.firefoxRegionClient
        : null;
    final nextPool = nextClient?.firefoxPool(profileId);
    if (identical(nextClient, _client) && identical(nextPool, _pool)) return;
    _pool?.removeListener(_publish);
    _client = nextClient;
    _pool = nextPool;
    _pool?.addListener(_publish);
    if (refresh) {
      if (nextClient case final FirefoxRegionAuthClient auth) {
        unawaited(auth.refreshFirefoxPool(profileId));
      }
      _publish();
    }
  }

  FirefoxPool? get firefox {
    final pool = _pool?.value;
    if (pool == null ||
        !identical(_client, app.firefoxRegionClient) ||
        app.activeProfile.id != profileId ||
        !pool.availableFor(profileId)) {
      return null;
    }
    return pool;
  }

  int get firefoxTotal =>
      firefox?.countries.values.fold<int>(0, (sum, n) => sum + n) ?? 0;

  final AppController app;
  final String profileId;
  static final _countries = kIsoCountries.map((c) => c.code).toSet();
  Map<String, int> _gate = const {};
  Map<String, int> _proton = const {};
  bool _ipv6 = false;
  bool _closed = false;
  int _protonRequest = 0;
  Timer? _poll;
  bool loading = true;
  bool refreshing = false;
  bool gateFailed = false;
  String? _failedGateSource;

  String gateFailureLabel(AppStrings strings) =>
      [strings.get('gate_fetch_error'), ?_failedGateSource].join(' · ');
  bool protonFailed = false;
  bool gateDownloaded = false;
  bool _admitted = false;

  /// The pinned VPN Gate node of the active settings, when the list has it.
  VpnGateServer? savedServer;

  /// Library entries of Proton accounts that must sign in again.
  Set<String> protonNeedsLogin = const {};

  /// Proton accounts, also under the IDs of their legacy duplicates.
  Map<String, ProtonAccount> protonAccounts = const {};

  /// Recently tested VPN Gate nodes per country.
  Map<String, int> get gateCountries => _gate;

  /// A choice, never a page load or a hover, may warm one public config.
  /// Saving and connecting do not depend on the hint being accepted.
  Future<void> prefetch(String country) async {
    final epoch = app.networkSettings.state?.sourceEpoch;
    if (_closed ||
        !_gate.containsKey(country) ||
        !app.regionNoticeSeen ||
        !app.snapshot.isConnected ||
        app.activeProfile.id != profileId ||
        app.engineCapabilities?.vpnGateEpochRequests != true ||
        epoch == null ||
        epoch.isEmpty) {
      return;
    }
    try {
      await app.vpnGateNode(
        VpnGateNodeRequest(
          operationId: app.newVpnGateOperationId(),
          action: 'prefetch_region',
          expectedSourceEpoch: epoch,
          countryCode: country,
          accountId: profileId,
        ),
      );
    } on Object {
      // Older engines can still prepare the selected node on demand.
    }
  }

  bool get ready => _gate.isNotEmpty || _proton.isNotEmpty || firefox != null;
  bool get setupComplete =>
      _admitted || app.regionSetupComplete || firefox != null;
  int get gateTotal => _gate.values.fold(0, (a, b) => a + b);
  int get protonTotal => _proton.values.fold(0, (a, b) => a + b);

  Map<String, int> totals() {
    final result = Map.of(_gate);
    for (final entry in [..._proton.entries, ...?firefox?.countries.entries]) {
      result.update(
        entry.key,
        (count) => count + entry.value,
        ifAbsent: () => entry.value,
      );
    }
    if (_ipv6 && app.engineCapabilities?.endpointPresets == true) {
      final identity = app.identityStatus(profileId);
      for (final region in EndpointPresetRegion.values) {
        if (region.hostname(identity) != null) {
          result.update(
            region.name.toUpperCase(),
            (count) => count + 1,
            ifAbsent: () => 1,
          );
        }
      }
    }
    return result;
  }

  /// Countries with at least one eligible server, most servers first, then
  /// by local name. [query] matches the local or English name or the code.
  List<String> rankedCountries(AppStrings strings, {String query = ''}) =>
      rankCountries(strings, totals(), query: query);

  static List<String> rankCountries(
    AppStrings strings,
    Map<String, int> counts, {
    String query = '',
  }) {
    final q = query.trim().toLowerCase();
    final codes = kIsoCountries
        .where((c) => counts.containsKey(c.code))
        .where(
          (c) =>
              q.isEmpty ||
              c.code.toLowerCase().contains(q) ||
              c.name.toLowerCase().contains(q) ||
              strings.countryName(c.code).toLowerCase().contains(q),
        )
        .map((c) => c.code)
        .toList();
    codes.sort((a, b) {
      if (q.length == 2) {
        final exactA = a.toLowerCase() == q;
        final exactB = b.toLowerCase() == q;
        if (exactA != exactB) return exactA ? -1 : 1;
      }
      final byCount = counts[b]!.compareTo(counts[a]!);
      if (byCount != 0) return byCount;
      return strings.countryName(a).compareTo(strings.countryName(b));
    });
    return codes;
  }

  /// "Temporary servers: 23 · Built-in IPv6 · VPN Gate". The servers only
  /// help open WARP, so the count is named as such rather than as exits.
  String describe(AppStrings strings, String code, Map<String, int> counts) => [
    strings
        .get('region_servers_count')
        .replaceAll('{n}', '${counts[code] ?? 0}'),
    for (final source in sourcesFor(code))
      source == 'IPv6' ? strings.get('region_ipv6') : source,
  ].join(' · ');

  bool gateOnly(String code) =>
      listEquals(sourcesFor(code).toList(), const ['VPN Gate']);

  Iterable<String> sourcesFor(String code) sync* {
    if (_ipv6 &&
        app.engineCapabilities?.endpointPresets == true &&
        EndpointPresetRegion.values.any(
          (p) =>
              p.name.toUpperCase() == code &&
              p.hostname(app.identityStatus(profileId)) != null,
        )) {
      yield 'IPv6';
    }
    if (_proton.containsKey(code)) yield 'Proton VPN';
    if (_gate.containsKey(code)) yield 'VPN Gate';
    if (firefox?.countries.containsKey(code) == true) {
      yield 'Firefox IP Protection';
    }
  }

  void _publish() {
    if (_closed) return;
    // A short-lived Firefox account must not permanently unlock an empty picker.
    if ((_gate.isNotEmpty || _proton.isNotEmpty) && !_admitted) {
      _admitted = true;
      unawaited(app.rememberRegionSetup());
    }
    notifyListeners();
  }

  Future<void> load() async {
    await Future.wait([
      readProton(),
      readGate(),
      if (_client case final FirefoxRegionAuthClient auth)
        auth.refreshFirefoxPool(profileId),
    ]);
    loading = false;
    _publish();
  }

  Future<void> readProton() async {
    if (_closed || app.engineCapabilities?.chainProtonVpn != true) return;
    final request = ++_protonRequest;
    try {
      final result = await app.protonVpn({'action': 'list'});
      try {
        if (_closed || request != _protonRequest) return;
        final metadata = result.metadata;
        final counts = metadata['region_counts'];
        protonFailed = metadata['error'] != null;
        final accounts = metadata['profiles'];
        protonNeedsLogin = {
          if (accounts is List)
            for (final account in accounts.whereType<Map<Object?, Object?>>())
              if (account['needs_login'] == true && account['id'] is String)
                account['id'] as String,
        };
        protonAccounts = {
          if (accounts is List)
            for (final account in accounts.whereType<Map<Object?, Object?>>())
              for (final id in {
                account['id'],
                if (account['related_ids'] case final List<Object?> related)
                  ...related,
              }.whereType<String>())
                id: (
                  serverId: account['server_id'] as String?,
                  serverName: account['node_name'] as String? ?? '',
                  servers: account['server_count'] as int? ?? 0,
                ),
        };
        // The chain summary intentionally prefers a selected account that
        // needs login. Another record for the same user may still be ready.
        // The engine filters and deduplicates the underlying records first.
        _proton = {
          if (!protonFailed && counts is Map)
            for (final entry in counts.entries)
              if (_countries.contains(entry.key) &&
                  entry.value is int &&
                  (entry.value as int) > 0)
                entry.key as String: entry.value as int,
        };
      } finally {
        result.clearHandoff();
      }
    } on Object {
      if (_closed || request != _protonRequest) return;
      _proton = const {};
      protonFailed = true;
    }
    _publish();
  }

  void _show(VpnGateDirectory directory) {
    _ipv6 = directory.regionIpv6Available;
    gateDownloaded = directory.fetchedAt != null;
    _failedGateSource = directory.failedSource;
    savedServer = directory.savedServer;
    _gate = verifiedGateCountries(directory);
  }

  /// VPN Gate nodes per country that passed a recent test.
  static Map<String, int> verifiedGateCountries(VpnGateDirectory directory) => {
    for (final c in directory.countries)
      if (_countries.contains(c.code) &&
          c.verifiedCount > 0 &&
          c.verifiedCount <= c.count)
        c.code!: c.verifiedCount,
  };

  Future<void> readGate({bool refresh = false}) async {
    if (refreshing || _closed) return;
    refreshing = true;
    gateFailed = false;
    _failedGateSource = null;
    _publish();
    VpnGateDirectory? previous;
    try {
      final directory = await app.listVpnGate(limit: 1);
      if (_closed) return;
      _show(directory);
      final fetched = directory.fetchedAt;
      final stale =
          fetched != null &&
          DateTime.now().difference(fetched) > const Duration(hours: 1);
      if (directory.refreshing) {
        _publish();
        await _progress(0);
        return;
      }
      if (!refresh && !stale) {
        gateFailed = directory.refreshFailed;
        refreshing = false;
        _publish();
        return;
      }
      previous = directory;
    } on Object {
      if (_closed) return;
      _gate = const {};
      if (!refresh) {
        // Cache corruption must not initiate a first download or hide a
        // working IPv6 underlay. The status-only read skips the cache.
        try {
          _ipv6 = (await app.listVpnGate(
            statusOnly: true,
            limit: 1,
          )).regionIpv6Available;
        } on Object {
          _ipv6 = false;
        }
        _fail();
        return;
      }
    }
    _publish();
    try {
      await app.refreshVpnGate();
      if (!_closed) await _progress(0, previous: previous);
    } on Object {
      _fail();
    }
  }

  Future<void> _progress(int attempt, {VpnGateDirectory? previous}) async {
    try {
      final status = await app.listVpnGate(statusOnly: true, limit: 1);
      if (_closed) return;
      // Dispatch does not wait for the worker to leave idle. Only reload the
      // catalogue after a terminal status, and recheck it in case a new job
      // started between the two reads.
      final directory = status.refreshFinished
          ? await app.listVpnGate(limit: 1)
          : null;
      if (_closed) return;
      // A retry can still see the previous job's result on the first poll.
      // Recheck once since a fast refresh can also return the same result.
      if (directory == null ||
          !directory.refreshFinished ||
          (previous != null &&
              directory.refreshStage == previous.refreshStage &&
              directory.fetchedAt == previous.fetchedAt)) {
        if (attempt >= 120) {
          _fail();
          return;
        }
        _poll = Timer(
          const Duration(milliseconds: 500),
          () => unawaited(_progress(attempt + 1)),
        );
        return;
      }
      _show(directory);
      refreshing = false;
      gateFailed =
          status.refreshStage != 'complete' ||
          directory.refreshStage != 'complete' ||
          directory.fetchedAt == null;
      _publish();
    } on Object {
      _fail();
    }
  }

  void _fail() {
    gateFailed = true;
    refreshing = false;
    _publish();
  }

  @override
  void dispose() {
    _closed = true;
    app.removeListener(_onAppChanged);
    _pool?.removeListener(_publish);
    _poll?.cancel();
    super.dispose();
  }
}
