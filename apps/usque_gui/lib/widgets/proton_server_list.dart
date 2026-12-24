import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/country_strings.dart';
import '../core/proton_strings.dart';
import '../core/usque_motion.dart';
import '../models/proton_vpn_models.dart';
import 'common.dart';
import 'country_flag.dart';
import 'tv_text_input.dart';

/// The servers of the selected Proton account, one row per city. A row opens
/// a menu with the servers of its city below it.
class ProtonServerList extends StatefulWidget {
  const ProtonServerList({
    required this.strings,
    required this.servers,
    required this.selected,
    required this.onSelect,
    super.key,
  });

  final AppStrings strings;
  final List<ProtonServer> servers;

  /// The server the account is set to; empty for Automatic.
  final String selected;

  /// Null while the choice cannot change. An empty ID selects Automatic.
  final ValueChanged<String>? onSelect;

  @override
  State<ProtonServerList> createState() => _ProtonServerListState();
}

typedef _City = ({String country, String city, List<ProtonServer> servers});

class _ProtonServerListState extends State<ProtonServerList> {
  final _search = TextEditingController();
  final _searchFocus = FocusNode();
  late List<_City> _cities = _group(widget.servers);
  bool _opening = false;

  @override
  void didUpdateWidget(covariant ProtonServerList oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(oldWidget.servers, widget.servers)) {
      _cities = _group(widget.servers);
    }
  }

  @override
  void dispose() {
    _search.dispose();
    _searchFocus.dispose();
    super.dispose();
  }

  /// By country code, then city, so a place is found by reading down the list.
  static List<_City> _group(List<ProtonServer> servers) {
    final groups = <(String, String), List<ProtonServer>>{};
    for (final server in servers) {
      (groups[(server.country, server.city)] ??= []).add(server);
    }
    final keys = groups.keys.toList()
      ..sort((a, b) {
        final byCountry = a.$1.compareTo(b.$1);
        return byCountry != 0 ? byCountry : a.$2.compareTo(b.$2);
      });
    return [
      for (final key in keys)
        (
          country: key.$1,
          city: key.$2,
          servers: groups[key]!..sort((a, b) => _compareNames(a.name, b.name)),
        ),
    ];
  }

  /// CA#2 comes before CA#10.
  static int _compareNames(String a, String b) {
    final parts = RegExp(r'^(.*?)(\d*)$');
    final left = parts.firstMatch(a)!, right = parts.firstMatch(b)!;
    final byName = left[1]!.compareTo(right[1]!);
    if (byName != 0) return byName;
    return (int.tryParse(left[2]!) ?? 0).compareTo(
      int.tryParse(right[2]!) ?? 0,
    );
  }

  /// A place that matches keeps all of its servers. Otherwise a name can still
  /// lead to single ones.
  List<_City> _matches() {
    final query = _search.text.trim().toLowerCase();
    if (query.isEmpty) return _cities;
    bool has(String value) => value.toLowerCase().contains(query);
    return [
      for (final place in _cities)
        if (has(place.city) ||
            place.country.toLowerCase() == query ||
            has(widget.strings.countryName(place.country)))
          place
        else if ([
              for (final server in place.servers)
                if (has(server.name)) server,
            ]
            case final named when named.isNotEmpty)
          (country: place.country, city: place.city, servers: named),
    ];
  }

  Future<void> _open(BuildContext row, _City place) async {
    if (_opening) return;
    // Otherwise the keyboard returns with the focus when the menu closes.
    if (_searchFocus.hasFocus) _searchFocus.unfocus();
    final navigator = Navigator.of(row);
    final overlay = navigator.overlay!.context.findRenderObject()! as RenderBox;
    final themes = InheritedTheme.capture(from: row, to: navigator.context);
    final box = row.findRenderObject()! as RenderBox;
    var last = Rect.zero;
    Rect anchor() => box.attached
        ? last = box.localToGlobal(Offset.zero, ancestor: overlay) & box.size
        : last;
    _opening = true;
    await _scrollBy(
      Scrollable.maybeOf(row)?.position,
      _BelowRow.heightOf(row, place.servers.length) -
          (overlay.size.height -
              _BelowRow.safeArea(navigator.context).bottom -
              anchor().bottom),
      UsqueMotion.of(row, UsqueMotion.fast),
    );
    _opening = false;
    if (!row.mounted) return;
    final server = await navigator.push(
      _ServerMenu(
        anchor: anchor,
        servers: place.servers,
        selected: widget.selected,
        label: _placeName(place),
        barrierLabel: MaterialLocalizations.of(row).modalBarrierDismissLabel,
        themes: themes,
        duration: UsqueMotion.of(row, UsqueMotion.fast),
      ),
    );
    if (server != null && mounted) widget.onSelect?.call(server);
  }

  /// Moves the page up by what a menu lacks below its row.
  static Future<void> _scrollBy(
    ScrollPosition? page,
    double missing,
    Duration duration,
  ) async {
    if (page == null || missing <= 0) return;
    final target = math.min(page.pixels + missing, page.maxScrollExtent);
    if (target <= page.pixels) return;
    if (duration == Duration.zero) {
      page.jumpTo(target);
      return WidgetsBinding.instance.endOfFrame;
    }
    await page.animateTo(
      target,
      duration: duration,
      curve: UsqueMotion.standard,
    );
  }

  String _placeName(_City place) =>
      '${place.country} · ${place.city.isEmpty ? widget.strings.countryName(place.country) : place.city}';

  @override
  Widget build(BuildContext context) {
    final s = widget.strings;
    final places = _matches();
    final chosen = widget.servers
        .where((server) => server.id == widget.selected)
        .firstOrNull;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (widget.selected.isNotEmpty && chosen == null)
          Padding(
            padding: const EdgeInsets.only(bottom: 8),
            child: InlineStatus(
              label: s.proton('selected_server_unavailable'),
              tone: StatusTone.warning,
            ),
          ),
        if (_cities.length > 8)
          Padding(
            padding: const EdgeInsets.only(bottom: 8),
            child: tvTextField(
              key: const ValueKey('proton-server-search'),
              controller: _search,
              focusNode: _searchFocus,
              onChanged: (_) => setState(() {}),
              decoration: InputDecoration(
                isDense: true,
                prefixIcon: const Icon(LucideIcons.search, size: 18),
                hintText: s.proton('search_servers'),
              ),
            ),
          ),
        if (_search.text.trim().isEmpty)
          _Row(
            key: const ValueKey('proton-server-automatic'),
            title: s.proton('automatic_server'),
            subtitle: s.proton('automatic_hint'),
            selected: widget.selected.isEmpty,
            onTap: widget.onSelect == null ? null : () => widget.onSelect!(''),
          )
        else if (places.isEmpty)
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 16),
            child: Text(s.get('gate_empty')),
          ),
        for (final place in places)
          Builder(
            key: ValueKey('proton-city-${place.country}-${place.city}'),
            builder: (row) => _Row(
              flag: place.country,
              title: _placeName(place),
              selected: chosen != null && place.servers.contains(chosen),
              value: chosen != null && place.servers.contains(chosen)
                  ? chosen.name
                  : null,
              opensMenu: true,
              onTap: widget.onSelect == null ? null : () => _open(row, place),
            ),
          ),
        // Room to scroll the last cities up, so their menus open below them.
        if (places.isNotEmpty) const SizedBox(height: 120),
      ],
    );
  }
}

/// Looks like the account rows above, which are radio buttons.
class _Row extends StatelessWidget {
  const _Row({
    required this.title,
    required this.selected,
    required this.onTap,
    this.flag,
    this.subtitle,
    this.value,
    this.opensMenu = false,
    super.key,
  });

  final String? flag;
  final String title;
  final String? subtitle;

  /// The chosen server, on the row of its city only.
  final String? value;
  final bool selected;
  final bool opensMenu;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = onTap == null
        ? theme.disabledColor
        : theme.colorScheme.onSurfaceVariant;
    return Semantics(
      inMutuallyExclusiveGroup: true,
      checked: selected,
      child: ListTile(
        selected: selected,
        enabled: onTap != null,
        contentPadding: EdgeInsets.zero,
        selectedTileColor: theme.colorScheme.primary.withValues(alpha: .06),
        leading: IgnorePointer(
          child: ExcludeFocus(
            child: ExcludeSemantics(
              child: RadioGroup<bool>(
                groupValue: selected,
                onChanged: (_) {},
                child: Radio<bool>(value: true, enabled: onTap != null),
              ),
            ),
          ),
        ),
        title: Row(
          children: [
            if (flag != null) ...[
              CountryFlag(countryCode: flag!),
              const SizedBox(width: 10),
            ],
            Expanded(
              // With large text the server moves below the city.
              child: Wrap(
                alignment: WrapAlignment.spaceBetween,
                crossAxisAlignment: WrapCrossAlignment.center,
                spacing: 12,
                children: [
                  Text(title),
                  if (value != null)
                    Text(
                      value!,
                      style: theme.textTheme.bodySmall?.copyWith(color: muted),
                    ),
                ],
              ),
            ),
          ],
        ),
        subtitle: subtitle == null ? null : Text(subtitle!),
        trailing: opensMenu
            ? Padding(
                padding: const EdgeInsetsDirectional.only(end: 8),
                child: Icon(LucideIcons.chevronDown, size: 18, color: muted),
              )
            : null,
        onTap: onTap,
      ),
    );
  }
}

/// A city can have hundreds of servers, so the menu builds only visible ones.
class _ServerMenu extends PopupRoute<String> {
  _ServerMenu({
    required this.anchor,
    required this.servers,
    required this.selected,
    required this.label,
    required this.barrierLabel,
    required this.themes,
    required Duration duration,
  }) : transitionDuration = duration,
       super(traversalEdgeBehavior: TraversalEdgeBehavior.closedLoop);

  final Rect Function() anchor;
  final List<ProtonServer> servers;
  final String selected;
  final String label;
  final CapturedThemes themes;

  @override
  final String barrierLabel;
  @override
  final Duration transitionDuration;
  @override
  Color? get barrierColor => null;
  @override
  bool get barrierDismissible => true;

  @override
  Widget buildPage(
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
  ) => themes.wrap(
    _ServerMenuPage(
      anchor: anchor,
      servers: servers,
      selected: selected,
      label: label,
    ),
  );

  @override
  Widget buildTransitions(
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
    Widget child,
  ) => FadeTransition(
    opacity: CurvedAnimation(parent: animation, curve: UsqueMotion.standard),
    child: child,
  );
}

class _ServerMenuPage extends StatefulWidget {
  const _ServerMenuPage({
    required this.anchor,
    required this.servers,
    required this.selected,
    required this.label,
  });

  final Rect Function() anchor;
  final List<ProtonServer> servers;
  final String selected;
  final String label;

  @override
  State<_ServerMenuPage> createState() => _ServerMenuPageState();
}

class _ServerMenuPageState extends State<_ServerMenuPage> {
  ScrollController? _scroll;

  int get _selected =>
      widget.servers.indexWhere((server) => server.id == widget.selected);

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // Opens on the server in use, with the ones before it still in reach.
    _scroll ??= ScrollController(
      initialScrollOffset:
          math.max(0, _selected - 2) * _BelowRow.itemHeight(context),
    );
  }

  @override
  void dispose() {
    _scroll?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final height = _BelowRow.itemHeight(context);
    final selected = _selected;
    final safe = _BelowRow.safeArea(context);
    // A new window size or a closing keyboard rebuilds this menu, but the row
    // reaches its new place only when the page below has been laid out.
    MediaQuery.sizeOf(context);
    final anchor = widget.anchor();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && widget.anchor() != anchor) setState(() {});
    });
    return CustomSingleChildLayout(
      delegate: _BelowRow(
        anchor: anchor,
        height: _BelowRow.heightOf(context, widget.servers.length),
        safe: safe,
        direction: Directionality.of(context),
      ),
      child: Semantics(
        scopesRoute: true,
        namesRoute: true,
        explicitChildNodes: true,
        label: widget.label,
        child: Material(
          key: const ValueKey('proton-server-menu'),
          elevation: 4,
          color: theme.popupMenuTheme.color,
          surfaceTintColor: Colors.transparent,
          shape: theme.popupMenuTheme.shape,
          clipBehavior: Clip.antiAlias,
          child: Scrollbar(
            controller: _scroll,
            thumbVisibility: true,
            interactive: true,
            // Desktop would add a second scrollbar of its own.
            child: ScrollConfiguration(
              behavior: ScrollConfiguration.of(
                context,
              ).copyWith(scrollbars: false),
              child: ListView.builder(
                controller: _scroll,
                primary: false,
                padding: const EdgeInsets.symmetric(
                  vertical: _BelowRow.padding,
                ),
                itemExtent: height,
                itemCount: widget.servers.length,
                itemBuilder: (context, index) {
                  final server = widget.servers[index];
                  final current = index == selected;
                  return Semantics(
                    selected: current,
                    button: true,
                    child: InkWell(
                      key: ValueKey('proton-server-${server.id}'),
                      autofocus: index == math.max(0, selected),
                      onTap: () => Navigator.of(context).pop(server.id),
                      child: Padding(
                        padding: const EdgeInsets.symmetric(horizontal: 16),
                        child: Row(
                          children: [
                            CountryFlag(countryCode: server.country),
                            const SizedBox(width: 12),
                            Expanded(
                              child: Text(
                                server.name,
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: theme.textTheme.bodyMedium?.copyWith(
                                  color: current
                                      ? theme.colorScheme.primary
                                      : null,
                                  fontWeight: current ? FontWeight.w600 : null,
                                ),
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                  );
                },
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Below its row, aligned with the row's text. Without room for a useful part
/// of the list there, above it.
class _BelowRow extends SingleChildLayoutDelegate {
  const _BelowRow({
    required this.anchor,
    required this.height,
    required this.safe,
    required this.direction,
  });

  final Rect anchor;
  final double height;
  final EdgeInsets safe;
  final TextDirection direction;

  static const padding = 8.0;
  static const _width = 280.0;
  static const _maxHeight = 320.0;

  static double itemHeight(BuildContext context) =>
      math.max(44, MediaQuery.textScalerOf(context).scale(20) + 20);

  static double heightOf(BuildContext context, int servers) =>
      math.min(_maxHeight, servers * itemHeight(context) + 2 * padding);

  static EdgeInsets safeArea(BuildContext context) =>
      MediaQuery.paddingOf(context) +
      MediaQuery.viewInsetsOf(context) +
      const EdgeInsets.all(8);

  double _below(Size size) => size.height - safe.bottom - anchor.bottom;
  double get _above => anchor.top - safe.top;
  bool _opensBelow(Size size) =>
      _below(size) >= math.min(height, 200) || _below(size) >= _above;

  @override
  BoxConstraints getConstraintsForChild(BoxConstraints constraints) {
    final size = constraints.biggest;
    final room = _opensBelow(size) ? _below(size) : _above;
    return BoxConstraints.tightFor(
      width: math.min(_width, size.width - safe.horizontal),
      height: math.max(0, math.min(height, room)),
    );
  }

  @override
  Offset getPositionForChild(Size size, Size childSize) {
    const indent = 48.0;
    final start = direction == TextDirection.ltr
        ? anchor.left + indent
        : anchor.right - indent - childSize.width;
    return Offset(
      start.clamp(
        safe.left,
        math.max(safe.left, size.width - safe.right - childSize.width),
      ),
      _opensBelow(size) ? anchor.bottom : anchor.top - childSize.height,
    );
  }

  @override
  bool shouldRelayout(_BelowRow old) =>
      anchor != old.anchor ||
      height != old.height ||
      safe != old.safe ||
      direction != old.direction;
}
