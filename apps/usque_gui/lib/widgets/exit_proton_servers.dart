import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/country_strings.dart';
import '../core/proton_strings.dart';
import '../state/exit_region_sources.dart';
import 'common.dart';
import 'country_flag.dart';
import 'exit_choice_tile.dart';
import 'tv_text_input.dart';

typedef ProtonServer = ({String id, String name, String country, String city});

/// The servers of one Proton account inside the exit picker. Countries unfold
/// one at a time, and a search lists the matching servers directly.
class ExitProtonServers extends StatefulWidget {
  const ExitProtonServers({
    required this.strings,
    required this.account,
    required this.servers,
    required this.failed,
    required this.choice,
    required this.inUse,
    required this.onBack,
    required this.onChoose,
    super.key,
  });

  final AppStrings strings;
  final String account;

  /// Null while the saved list is being read.
  final List<ProtonServer>? servers;
  final bool failed;

  /// The server the account is set to; empty for Automatic.
  final String choice;

  /// Whether that choice is the exit in effect.
  final bool inUse;
  final VoidCallback onBack;

  /// Null while exits cannot be changed. An empty ID selects Automatic.
  final ValueChanged<String>? onChoose;

  @override
  State<ExitProtonServers> createState() => _ExitProtonServersState();
}

class _ExitProtonServersState extends State<ExitProtonServers> {
  final _search = TextEditingController();
  String? _open;
  bool _opened = false;

  @override
  void dispose() {
    _search.dispose();
    super.dispose();
  }

  /// Starts with the country of the server in use, or with the only one.
  String? _initial(Map<String, List<ProtonServer>> countries) =>
      countries.length == 1
      ? countries.keys.first
      : widget.servers
            ?.where((server) => server.id == widget.choice)
            .firstOrNull
            ?.country;

  Widget _server(ProtonServer server, {required bool flag}) {
    final selected = server.id == widget.choice;
    return ExitChoiceTile(
      key: ValueKey('exit-proton-server-${server.id}'),
      leading: flag ? CountryFlag(countryCode: server.country) : null,
      title: server.name,
      value: server.city.isEmpty ? null : server.city,
      selected: selected,
      onTap: widget.onChoose == null || selected && widget.inUse
          ? null
          : () => widget.onChoose!(server.id),
    );
  }

  List<Widget Function()> _rows(
    List<ProtonServer> servers,
    Map<String, List<ProtonServer>> countries,
  ) {
    final s = widget.strings;
    final query = _search.text.trim().toLowerCase();
    if (query.isNotEmpty) {
      return [
        for (final server in servers)
          if ([
            server.name,
            server.city,
            server.country,
            s.countryName(server.country),
          ].any((value) => value.toLowerCase().contains(query)))
            () => _server(server, flag: true),
      ];
    }
    return [
      () => ExitChoiceTile(
        key: const ValueKey('exit-proton-automatic'),
        autofocus: true,
        leading: const Icon(LucideIcons.zap, size: 20),
        title: s.proton('automatic_server'),
        subtitle: s.proton('automatic_hint'),
        selected: widget.choice.isEmpty,
        onTap: widget.onChoose == null || widget.choice.isEmpty && widget.inUse
            ? null
            : () => widget.onChoose!(''),
      ),
      for (final MapEntry(key: code, value: listed) in countries.entries) ...[
        () => Semantics(
          expanded: _open == code,
          child: ExitLinkTile(
            key: ValueKey('exit-proton-country-$code'),
            leading: CountryFlag(countryCode: code),
            title: s.countryName(code),
            value: s
                .get('exit_nodes_count')
                .replaceAll('{n}', '${listed.length}'),
            icon: _open == code
                ? LucideIcons.chevronUp
                : LucideIcons.chevronDown,
            onTap: () => setState(() => _open = _open == code ? null : code),
          ),
        ),
        if (_open == code)
          for (final server in listed) () => _server(server, flag: false),
      ],
    ];
  }

  @override
  Widget build(BuildContext context) {
    final s = widget.strings;
    final theme = Theme.of(context);
    final servers = widget.servers;
    final grouped = <String, List<ProtonServer>>{};
    for (final server in servers ?? const <ProtonServer>[]) {
      (grouped[server.country] ??= []).add(server);
    }
    final ranked = ExitRegionSources.rankCountries(s, {
      for (final MapEntry(:key, :value) in grouped.entries) key: value.length,
    });
    final countries = {
      for (final code in ranked) code: grouped[code]!,
      // A location outside the ISO list still has usable servers.
      for (final code in grouped.keys)
        if (!ranked.contains(code)) code: grouped[code]!,
    };
    if (servers != null && !_opened) {
      _opened = true;
      _open = _initial(countries);
    }
    final rows = _rows(servers ?? const [], countries);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            IconButton(
              key: const ValueKey('exit-proton-back'),
              tooltip: MaterialLocalizations.of(context).backButtonTooltip,
              icon: const Icon(LucideIcons.arrowLeftDir, size: 20),
              onPressed: widget.onBack,
            ),
            const SizedBox(width: 4),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Semantics(
                    header: true,
                    child: Text(
                      s.proton('choose_server'),
                      style: theme.textTheme.titleMedium,
                    ),
                  ),
                  Text(
                    'Proton VPN · ${widget.account}',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
        const SizedBox(height: 8),
        tvTextFormField(
          key: const ValueKey('exit-proton-search'),
          controller: _search,
          onChanged: (_) => setState(() {}),
          decoration: InputDecoration(
            isDense: true,
            prefixIcon: const Icon(LucideIcons.search, size: 18),
            hintText: s.proton('search_servers'),
          ),
        ),
        if (servers == null && !widget.failed)
          const Padding(
            padding: EdgeInsets.only(top: 8),
            child: LinearProgressIndicator(),
          ),
        if (widget.failed)
          Padding(
            padding: const EdgeInsets.only(top: 8),
            child: HintText(s.proton('invalid_directory')),
          ),
        Expanded(
          child: rows.isEmpty
              ? Padding(
                  padding: const EdgeInsets.only(top: 12),
                  child: HintText(s.get('gate_empty')),
                )
              : ListView.builder(
                  padding: const EdgeInsets.symmetric(vertical: 8),
                  itemCount: rows.length,
                  itemBuilder: (context, index) => rows[index](),
                ),
        ),
      ],
    );
  }
}
