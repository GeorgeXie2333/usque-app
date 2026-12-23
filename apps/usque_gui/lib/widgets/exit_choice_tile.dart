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
        trailing: _RadioGlyph(selected: selected),
        onTap: onTap,
      ),
    );
  }
}

/// An exit that stands apart from the lists: a card with an icon tile and a
/// line that says how it differs from the choices below it.
class ExitChoiceCard extends StatelessWidget {
  const ExitChoiceCard({
    required this.icon,
    required this.title,
    required this.selected,
    required this.onTap,
    this.subtitle,
    super.key,
  });

  final IconData icon;
  final String title;
  final String? subtitle;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final tokens = UsqueTokens.of(context);
    final scheme = theme.colorScheme;
    final enabled = onTap != null || selected;
    return Semantics(
      inMutuallyExclusiveGroup: true,
      checked: selected,
      child: ListTile(
        selected: selected,
        enabled: enabled,
        minVerticalPadding: 12,
        // The border adds a pixel; the glyphs of all choices share one column.
        contentPadding: const EdgeInsetsDirectional.only(start: 12, end: 7),
        tileColor: scheme.surfaceContainer,
        selectedTileColor: scheme.primary.withValues(alpha: tokens.tint * 0.55),
        shape: RoundedRectangleBorder(
          side: BorderSide(
            color: selected ? scheme.primary : tokens.hairlineStrong,
          ),
          borderRadius: BorderRadius.circular(UsqueRadii.control),
        ),
        leading: Container(
          width: 36,
          height: 36,
          decoration: BoxDecoration(
            color: selected
                ? scheme.primary.withValues(alpha: tokens.tint)
                : scheme.surfaceContainerHighest,
            borderRadius: BorderRadius.circular(UsqueRadii.chip),
          ),
          child: Icon(icon, size: 18),
        ),
        title: Text(
          title,
          style: theme.textTheme.titleMedium?.copyWith(
            color: selected
                ? scheme.primary
                : enabled
                ? scheme.onSurface
                : theme.disabledColor,
          ),
        ),
        subtitle: subtitle == null
            ? null
            : Text(
                subtitle!,
                // The explanation stays readable beside a tinted title.
                style: enabled
                    ? TextStyle(color: scheme.onSurfaceVariant)
                    : null,
              ),
        trailing: _RadioGlyph(selected: selected),
        onTap: onTap,
      ),
    );
  }
}

class _RadioGlyph extends StatelessWidget {
  const _RadioGlyph({required this.selected});

  final bool selected;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Icon(
      selected ? LucideIcons.circleDot : LucideIcons.circle,
      size: 18,
      color: selected ? scheme.primary : scheme.onSurfaceVariant,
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
