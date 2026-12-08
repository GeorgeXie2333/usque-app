import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/chain_strings.dart';
import '../core/usque_theme.dart';
import '../models/app_models.dart';
import 'chain_editor_layout.dart';
import 'common.dart';
import 'country_flag.dart';

/// A source observation's age, never a measurement of local connectivity.
String vpnGateObservationAge(
  DateTime? value,
  DateTime now,
  AppStrings strings,
) {
  if (value == null) return '—';
  final age = now.difference(value);
  // Clock skew must not turn an observation into a negative age or fresh data.
  if (age.isNegative) return '—';
  if (age.inMinutes == 0) return strings.get('gate_just_now');
  final (key, count) = age.inDays > 0
      ? ('gate_days_ago', age.inDays)
      : age.inHours > 0
      ? ('gate_hours_ago', age.inHours)
      : ('gate_minutes_ago', age.inMinutes);
  return strings.get(key).replaceAll('{count}', '$count');
}

class VpnGateServerRow extends StatefulWidget {
  const VpnGateServerRow({
    required this.server,
    required this.strings,
    required this.now,
    required this.selected,
    this.onSelect,
    this.onFavorite,
    this.onUpdateFavorite,
    this.chainLayout = false,
    this.saved = false,
    this.current = false,
    this.l4Blocked = false,
    super.key,
  });

  final VpnGateServer server;
  final AppStrings strings;
  final DateTime now;
  final bool selected;
  final bool chainLayout, saved, current;

  /// A UDP node while L4 mode is active: shown, explained and not selectable.
  final bool l4Blocked;
  final VoidCallback? onSelect, onFavorite, onUpdateFavorite;

  @override
  State<VpnGateServerRow> createState() => _VpnGateServerRowState();
}

class _VpnGateServerRowState extends State<VpnGateServerRow> {
  bool _expanded = false;

  Object get _expansionKey => (
    'vpn-gate-node-details',
    widget.key,
    widget.server.id,
    widget.server.configSha256,
  );

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // Offscreen rows can be discarded by the sliver. Store only the user's
    // expansion choice, with an identity separate from the page scroll offset.
    final stored = PageStorage.maybeOf(
      context,
    )?.readState(context, identifier: _expansionKey);
    if (stored is bool) _expanded = stored;
  }

  void _toggleDetails() {
    setState(() => _expanded = !_expanded);
    PageStorage.maybeOf(
      context,
    )?.writeState(context, _expanded, identifier: _expansionKey);
  }

  String _time(DateTime? value) =>
      value?.toLocal().toString().split('.').first ?? '—';

  String _age(DateTime? value) =>
      vpnGateObservationAge(value, widget.now, widget.strings);

  @override
  Widget build(BuildContext context) {
    final server = widget.server;
    final strings = widget.strings;
    final metadata = server.pool;
    final favorite = server.favorite;
    final enabled = widget.onSelect != null && !widget.l4Blocked;
    final onSelect = enabled ? widget.onSelect : null;
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final secondary = enabled ? scheme.onSurfaceVariant : theme.disabledColor;
    final style = theme.textTheme.bodySmall!.copyWith(color: secondary);
    // The mirror retests each configuration every 12 hours; a day-old result
    // has missed at least one round.
    final expired =
        metadata?.checkedAt != null &&
        widget.now.difference(metadata!.checkedAt!) > const Duration(hours: 24);
    String statusText(VpnGateProbeStatus status) =>
        strings.get(switch (status) {
          VpnGateProbeStatus.verified => 'gate_vpn_verified',
          VpnGateProbeStatus.failed => 'gate_vpn_failed',
          VpnGateProbeStatus.unknown => 'gate_vpn_unknown',
        });
    final vpnStatus = statusText(
      metadata?.vpnStatus ?? VpnGateProbeStatus.unknown,
    );
    final tone = switch (metadata?.vpnStatus) {
      VpnGateProbeStatus.verified => StatusTone.success,
      VpnGateProbeStatus.failed => StatusTone.danger,
      _ => StatusTone.neutral,
    };
    String probeLine(String label, VpnGateProbeResult probe) {
      final stage = switch (probe.stage) {
        'openvpn' => 'OpenVPN',
        'https' => 'HTTPS',
        _ => null,
      };
      final (attempts, successes) = (probe.attempts, probe.successes);
      return [
        '${strings.get(label)}: ${statusText(probe.status)}'
            '${probe.status == VpnGateProbeStatus.failed && stage != null ? ' ($stage)' : ''}',
        _time(probe.checkedAt),
        if (attempts != null && successes != null)
          strings
              .get('gate_vpn_successes')
              .replaceAll('{successes}', '$successes')
              .replaceAll('{attempts}', '$attempts'),
        if (probe.httpsMs != null) 'HTTPS ${probe.httpsMs} ms',
      ].join(' · ');
    }

    Widget label(String text, {Key? key}) => Container(
      key: key,
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
      decoration: BoxDecoration(
        color: scheme.onSurfaceVariant.withValues(alpha: 0.06),
        borderRadius: BorderRadius.circular(6),
        border: Border.all(color: UsqueTokens.of(context).hairline),
      ),
      child: Text(text, style: style),
    );
    Widget tag(String key) => label(strings.get(key));

    // Country, address and the OpenVPN transport identify the node.
    final identity = Row(
      children: [
        CountryFlag(countryCode: server.countryCode, enabled: enabled),
        const SizedBox(width: 8),
        Flexible(
          child: Text(
            '${server.countryCode ?? '—'} · ${server.ip}',
            style: const TextStyle(fontFeatures: UsqueTheme.tabularFigures),
          ),
        ),
        if (server.protocol case final protocol?) ...[
          const SizedBox(width: 8),
          label(
            protocol.toUpperCase(),
            key: ValueKey('vpn-gate-protocol-${server.id}'),
          ),
        ],
      ],
    );
    final facts =
        '${server.hostname}\n${strings.get('gate_score')}: ${server.score ?? '—'} · ${server.pingMs == null ? '—' : '${server.pingMs} ms'} · ${server.speedBps == null ? '—' : '${(server.speedBps! / 1000000).toStringAsFixed(1)} Mbps'}';
    final blockedReason = widget.l4Blocked
        ? Padding(
            padding: const EdgeInsets.only(top: 4),
            child: Text(
              strings.get('gate_udp_l4'),
              key: ValueKey('vpn-gate-l4-${server.id}'),
              style: style,
            ),
          )
        : null;

    Widget observedTime(String label, DateTime? time) => Tooltip(
      message: '${strings.get('gate_local_time')}: ${_time(time)}',
      excludeFromSemantics: true,
      child: Text('$label: ${_age(time)}', style: style),
    );

    final detailsButton = Semantics(
      expanded: _expanded,
      child: TextButton.icon(
        key: ValueKey('vpn-gate-details-${server.id}'),
        style: TextButton.styleFrom(foregroundColor: scheme.onSurfaceVariant),
        onPressed: _toggleDetails,
        iconAlignment: IconAlignment.end,
        icon: Icon(
          _expanded ? LucideIcons.chevronUp : LucideIcons.chevronDown,
          size: 16,
        ),
        label: Text(strings.get('gate_node_details')),
      ),
    );

    final sourceSummary = <Widget>[
      if (metadata != null) ...[
        if (!metadata.inPool) tag('gate_pool_absent_short'),
        observedTime(strings.get('gate_last_seen_short'), metadata.lastSeenAt),
      ],
    ];
    final probeSummary = <Widget>[
      if (metadata != null)
        Tooltip(
          message:
              '${strings.get('gate_local_time')}: ${_time(metadata.checkedAt)}',
          excludeFromSemantics: true,
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              // The text carries the status; the mark only reinforces it.
              ExcludeSemantics(
                child: Icon(
                  switch (tone) {
                    StatusTone.success => LucideIcons.circleCheck,
                    StatusTone.danger => LucideIcons.circleX,
                    _ => LucideIcons.circleDashed,
                  },
                  key: ValueKey('vpn-gate-probe-${server.id}-${tone.name}'),
                  size: 14,
                  color: enabled ? statusToneColor(context, tone) : secondary,
                ),
              ),
              const SizedBox(width: 6),
              Flexible(
                child: Text(
                  '${strings.get('gate_vpn_probe')}: $vpnStatus · ${_age(metadata.checkedAt)}',
                  style: style,
                ),
              ),
            ],
          ),
        ),
      if (expired) tag('gate_probe_expired'),
    ];

    Widget summary(List<Widget> children) => Wrap(
      spacing: 12,
      runSpacing: 6,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: children,
    );

    return FocusTraversalGroup(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (widget.chainLayout)
            ChainExitTile<(String, String)>(
              tileKey: ValueKey('vpn-gate-node-${server.id}'),
              value: (server.id, server.configSha256),
              enabled: enabled,
              selected: widget.selected,
              title: identity,
              subtitle: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(facts),
                  ?blockedReason,
                  if (widget.saved || widget.current)
                    Padding(
                      padding: const EdgeInsets.only(top: 4),
                      child: Wrap(
                        spacing: 12,
                        runSpacing: 4,
                        children: [
                          if (widget.current)
                            InlineStatus(
                              label: strings.chain('current'),
                              tone: StatusTone.success,
                            ),
                          if (widget.saved)
                            InlineStatus(
                              label: strings.chain('saved'),
                              tone: StatusTone.brand,
                            ),
                        ],
                      ),
                    ),
                ],
              ),
              trailing: IconButton(
                key: ValueKey('vpn-gate-favorite-${server.id}'),
                tooltip: strings.get(
                  favorite == null
                      ? 'gate_favorite_add'
                      : 'gate_favorite_remove',
                ),
                isSelected: favorite != null,
                onPressed: widget.onFavorite,
                icon: Icon(
                  favorite == null ? LucideIcons.star : LucideIcons.starOff,
                ),
              ),
            )
          else
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Expanded(
                  child: ListTile(
                    key: ValueKey('vpn-gate-node-${server.id}'),
                    contentPadding: const EdgeInsetsDirectional.only(
                      start: 16,
                      end: 8,
                    ),
                    minLeadingWidth: 24,
                    horizontalTitleGap: 16,
                    minTileHeight: 72,
                    minVerticalPadding: 8,
                    titleAlignment: ListTileTitleAlignment.top,
                    enabled: enabled,
                    selected: widget.selected,
                    // A pick, not a confirmed connection: a dot, no check.
                    leading: Icon(
                      widget.selected
                          ? LucideIcons.circleDot
                          : LucideIcons.circle,
                      size: 24,
                    ),
                    title: identity,
                    subtitle: blockedReason == null
                        ? Text(facts)
                        : Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: [Text(facts), blockedReason],
                          ),
                    isThreeLine: true,
                    onTap: onSelect,
                  ),
                ),
                Padding(
                  padding: const EdgeInsetsDirectional.only(end: 8),
                  child: IconButton(
                    key: ValueKey('vpn-gate-favorite-${server.id}'),
                    tooltip: strings.get(
                      favorite == null
                          ? 'gate_favorite_add'
                          : 'gate_favorite_remove',
                    ),
                    isSelected: favorite != null,
                    onPressed: widget.onFavorite,
                    icon: Icon(
                      favorite == null ? LucideIcons.star : LucideIcons.starOff,
                    ),
                  ),
                ),
              ],
            ),
          if (metadata != null || favorite?.latestConfigSha256 != null)
            Padding(
              // Matches ListTile's 16px inset + 24px leading + 16px title gap.
              padding: const EdgeInsetsDirectional.only(
                start: 56,
                end: 16,
                bottom: 12,
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  if (metadata != null) ...[
                    LayoutBuilder(
                      builder: (context, constraints) {
                        final scale =
                            MediaQuery.textScalerOf(context).scale(13) / 13;
                        if (constraints.maxWidth / scale >= 640) {
                          return Row(
                            children: [
                              Expanded(
                                child: summary([
                                  ...sourceSummary,
                                  ...probeSummary,
                                ]),
                              ),
                              const SizedBox(width: 8),
                              detailsButton,
                            ],
                          );
                        }
                        return Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            summary(sourceSummary),
                            const SizedBox(height: 6),
                            if (constraints.maxWidth / scale >= 240)
                              Row(
                                children: [
                                  Expanded(child: summary(probeSummary)),
                                  const SizedBox(width: 8),
                                  // A long localized label wraps instead of
                                  // squeezing the summary into a sliver.
                                  ConstrainedBox(
                                    constraints: BoxConstraints(
                                      maxWidth: constraints.maxWidth / 2,
                                    ),
                                    child: detailsButton,
                                  ),
                                ],
                              )
                            else ...[
                              summary(probeSummary),
                              Align(
                                alignment: AlignmentDirectional.centerEnd,
                                child: detailsButton,
                              ),
                            ],
                          ],
                        );
                      },
                    ),
                    if (_expanded)
                      Container(
                        key: ValueKey('vpn-gate-observations-${server.id}'),
                        margin: const EdgeInsets.only(top: 8),
                        padding: const EdgeInsets.all(12),
                        decoration: BoxDecoration(
                          border: Border.all(
                            color: UsqueTokens.of(context).hairline,
                          ),
                          borderRadius: BorderRadius.circular(8),
                        ),
                        child: DefaultTextStyle(
                          style: style,
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            spacing: 6,
                            children: [
                              Text(strings.get('gate_local_time')),
                              Text(
                                '${strings.get('gate_first_seen')}: ${_time(metadata.firstSeenAt)}',
                              ),
                              Text(
                                '${strings.get('gate_last_seen')}: ${_time(metadata.lastSeenAt)}',
                              ),
                              Text(
                                '${strings.get('gate_vpn_probe')}: $vpnStatus · ${_time(metadata.checkedAt)}',
                              ),
                              if (metadata.lastSuccessAt != null)
                                Text(
                                  '${strings.get('gate_vpn_last_success')}: ${_time(metadata.lastSuccessAt)}',
                                ),
                              if (metadata.scheduled case final probe?)
                                Text(probeLine('gate_vpn_scheduled', probe)),
                              if (metadata.sweep case final probe?)
                                Text(probeLine('gate_vpn_sweep', probe)),
                              if (expired) Text(strings.get('gate_probe_old')),
                            ],
                          ),
                        ),
                      ),
                  ],
                  if (favorite?.latestConfigSha256 != null)
                    Padding(
                      padding: const EdgeInsets.only(top: 4),
                      child: Wrap(
                        spacing: 8,
                        runSpacing: 4,
                        crossAxisAlignment: WrapCrossAlignment.center,
                        children: [
                          Text(
                            strings.get(
                              favorite!.configSha256 == server.configSha256
                                  ? 'gate_favorite_new'
                                  : 'gate_favorite_old',
                            ),
                            style: theme.textTheme.bodySmall?.copyWith(
                              color: scheme.onSurfaceVariant,
                            ),
                          ),
                          TextButton.icon(
                            key: ValueKey('vpn-gate-update-${server.id}'),
                            onPressed: widget.onUpdateFavorite,
                            icon: const Icon(LucideIcons.refreshCw),
                            label: Text(strings.get('gate_favorite_update')),
                          ),
                        ],
                      ),
                    ),
                ],
              ),
            ),
          Divider(
            height: 1,
            indent: widget.chainLayout ? 0 : 16,
            endIndent: widget.chainLayout ? 0 : 16,
            color: UsqueTokens.of(context).hairline,
          ),
        ],
      ),
    );
  }
}
