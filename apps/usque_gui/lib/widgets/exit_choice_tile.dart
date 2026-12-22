import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/usque_theme.dart';

/// One mutually exclusive exit with a radio glyph that never relies on
/// colour alone. A short [value] shares the line with the title, so a long
/// list of countries stays easy to scan, and wraps below it without room.
class ExitChoiceTile extends StatelessWidget {
  const ExitChoiceTile({
    required this.title,
    required this.selected,
    required this.onTap,
    this.leading,
    this.subtitle,
    this.value,
    this.autofocus = false,
    super.key,
  });

  final Widget? leading;
  final String title;
  final String? subtitle;
  final String? value;
  final bool selected;
  final bool autofocus;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final enabled = onTap != null || selected;
    return Semantics(
      inMutuallyExclusiveGroup: true,
      checked: selected,
      child: ListTile(
        autofocus: autofocus,
        selected: selected,
        enabled: enabled,
        visualDensity: VisualDensity.compact,
        contentPadding: const EdgeInsetsDirectional.only(start: 8, end: 8),
        // An empty slot keeps nested choices aligned with their parent's title.
        leading: SizedBox(width: 24, child: Center(child: leading)),
        title: _title(title, value, enabled),
        subtitle: subtitle == null ? null : Text(subtitle!),
        trailing: Icon(
          selected ? LucideIcons.circleDot : LucideIcons.circle,
          size: 18,
          color: selected
              ? theme.colorScheme.primary
              : theme.colorScheme.onSurfaceVariant,
        ),
        onTap: onTap,
      ),
    );
  }
}

/// A row among the choices that opens or unfolds more of them.
class ExitLinkTile extends StatelessWidget {
  const ExitLinkTile({
    required this.title,
    required this.icon,
    required this.onTap,
    this.leading,
    this.value,
    super.key,
  });

  final Widget? leading;
  final String title;
  final String? value;

  /// Says where the row leads: a chevron towards another page or its fold.
  final IconData icon;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) => ListTile(
    enabled: onTap != null,
    visualDensity: VisualDensity.compact,
    contentPadding: const EdgeInsetsDirectional.only(start: 8, end: 8),
    leading: SizedBox(width: 24, child: Center(child: leading)),
    title: _title(title, value, onTap != null),
    trailing: Icon(
      icon,
      size: 18,
      color: onTap == null
          ? Theme.of(context).disabledColor
          : Theme.of(context).colorScheme.onSurfaceVariant,
    ),
    onTap: onTap,
  );
}

Widget _title(String title, String? value, bool enabled) => value == null
    ? Text(title)
    : _RowTitle(title: title, value: value, enabled: enabled);

/// A row title with a short value at the end of its line.
class _RowTitle extends StatelessWidget {
  const _RowTitle({
    required this.title,
    required this.value,
    required this.enabled,
  });

  final String title;
  final String value;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return SizedBox(
      width: double.infinity,
      child: Wrap(
        alignment: WrapAlignment.spaceBetween,
        crossAxisAlignment: WrapCrossAlignment.center,
        spacing: 12,
        children: [
          Text(title),
          Text(
            value,
            style: theme.textTheme.bodySmall?.copyWith(
              color: enabled
                  ? theme.colorScheme.onSurfaceVariant
                  : theme.disabledColor,
              fontFeatures: UsqueTheme.tabularFigures,
            ),
          ),
        ],
      ),
    );
  }
}
