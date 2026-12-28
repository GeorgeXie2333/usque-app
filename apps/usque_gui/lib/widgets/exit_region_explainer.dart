import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/usque_motion.dart';
import '../core/usque_theme.dart';

/// How a WARP exit region differs from a chain proxy: the session stays on
/// Cloudflare WARP and temporary servers only help open it.
///
/// The summary is always visible. The steps and the comparison fold under
/// **How it works** unless [collapsible] is false, as in the first
/// confirmation of a country exit. That one always shows everything, and
/// without a card of its own, because a dialog already frames it.
class RegionExplainer extends StatefulWidget {
  const RegionExplainer({
    required this.strings,
    this.firefox = false,
    this.initiallyExpanded = false,
    this.collapsible = true,
    this.dense = false,
    super.key,
  });

  final AppStrings strings;
  final bool firefox;
  final bool initiallyExpanded;
  final bool collapsible;

  /// The unframed text under the country heading of the exit picker. It
  /// unfolds on a tap, so the choices stay in view.
  final bool dense;

  @override
  State<RegionExplainer> createState() => _RegionExplainerState();
}

class _RegionExplainerState extends State<RegionExplainer> {
  late bool _expanded = widget.initiallyExpanded;

  @override
  Widget build(BuildContext context) {
    final s = widget.strings;
    final theme = Theme.of(context);
    final tokens = UsqueTokens.of(context);
    final muted = theme.colorScheme.onSurfaceVariant;
    final primary = theme.colorScheme.primary;
    final details = Padding(
      padding: EdgeInsets.only(top: widget.dense ? 0 : UsqueSpace.s),
      child: Column(
        key: const ValueKey('region-explainer-details'),
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          for (final (index, key) in const [
            'region_step_setup',
            'region_step_migrate',
            'region_step_release',
          ].indexed) ...[
            if (index > 0) const SizedBox(height: UsqueSpace.xs),
            _Line(
              leading: _StepNumber(index + 1),
              text: s.get(
                widget.firefox && key == 'region_step_setup'
                    ? 'firefox_smart'
                    : key,
              ),
            ),
          ],
          const SizedBox(height: UsqueSpace.m),
          Semantics(
            header: true,
            child: Text(
              s.get('region_vs_chain'),
              style: theme.textTheme.labelLarge?.copyWith(
                fontWeight: FontWeight.w600,
              ),
            ),
          ),
          const SizedBox(height: UsqueSpace.xs),
          for (final (index, (icon, key)) in const [
            (LucideIcons.gauge, 'region_vs_speed'),
            (LucideIcons.eyeOff, 'region_vs_privacy'),
            (LucideIcons.shieldCheck, 'region_vs_security'),
          ].indexed) ...[
            if (index > 0) const SizedBox(height: UsqueSpace.xs),
            _Line(
              leading: Icon(icon, size: 16, color: primary),
              text: s.get(
                widget.firefox && key == 'region_vs_privacy'
                    ? 'firefox_path'
                    : key,
              ),
            ),
          ],
          const SizedBox(height: UsqueSpace.s),
          Text(
            s.get('region_privacy'),
            style: theme.textTheme.bodySmall?.copyWith(color: muted),
          ),
        ],
      ),
    );
    if (!widget.collapsible) {
      return Column(
        key: const ValueKey('region-explainer'),
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            s.get('region_explain_title'),
            style: theme.textTheme.titleMedium,
          ),
          const SizedBox(height: 4),
          Text(
            s.get('region_explain_summary'),
            style: theme.textTheme.bodyMedium?.copyWith(color: muted),
          ),
          const SizedBox(height: UsqueSpace.xs),
          details,
        ],
      );
    }
    final folded = _expanded ? details : const SizedBox(width: double.infinity);
    final body = UsqueMotion.reduced(context)
        ? folded
        : AnimatedSize(
            duration: UsqueMotion.of(context, UsqueMotion.base),
            curve: UsqueMotion.standard,
            alignment: Alignment.topCenter,
            child: folded,
          );
    final summary = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          s.get('region_explain_title'),
          style: widget.dense
              ? theme.textTheme.bodySmall?.copyWith(color: muted)
              : theme.textTheme.titleSmall,
        ),
        const SizedBox(height: 2),
        Text(
          s.get('region_explain_summary'),
          style: theme.textTheme.bodySmall?.copyWith(color: muted),
        ),
      ],
    );
    final Widget header;
    final double indent;
    if (widget.dense) {
      indent = 0;
      header = Semantics(
        button: true,
        expanded: _expanded,
        hint: s.get('region_explain_more'),
        child: InkWell(
          key: const ValueKey('region-explainer-toggle'),
          borderRadius: BorderRadius.circular(UsqueRadii.chip),
          onTap: _toggle,
          child: Padding(
            padding: const EdgeInsets.fromLTRB(8, 0, 8, 8),
            child: Row(
              children: [
                Expanded(child: summary),
                const SizedBox(width: UsqueSpace.s),
                ExcludeSemantics(
                  child: Icon(
                    _expanded ? LucideIcons.chevronUp : LucideIcons.chevronDown,
                    size: 18,
                    color: muted,
                  ),
                ),
              ],
            ),
          ),
        ),
      );
    } else {
      indent = 44;
      header = Padding(
        padding: const EdgeInsets.fromLTRB(14, 12, 14, 0),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            ExcludeSemantics(
              child: Container(
                width: 32,
                height: 32,
                decoration: BoxDecoration(
                  color: primary.withValues(alpha: tokens.tint),
                  borderRadius: BorderRadius.circular(UsqueRadii.chip),
                ),
                child: Icon(LucideIcons.cloudCheck, size: 18, color: primary),
              ),
            ),
            const SizedBox(width: 12),
            Expanded(child: summary),
          ],
        ),
      );
    }
    return Material(
      key: const ValueKey('region-explainer'),
      type: MaterialType.transparency,
      shape: RoundedRectangleBorder(
        side: widget.dense
            ? BorderSide.none
            : BorderSide(color: tokens.hairline),
        borderRadius: BorderRadius.circular(UsqueRadii.control),
      ),
      clipBehavior: Clip.antiAlias,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          header,
          Padding(
            padding: EdgeInsetsDirectional.fromSTEB(
              (widget.dense ? 8 : 14) + indent,
              0,
              14,
              widget.dense && !_expanded ? 0 : 12,
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                if (!widget.dense)
                  Align(
                    alignment: AlignmentDirectional.centerStart,
                    child: TextButton.icon(
                      key: const ValueKey('region-explainer-toggle'),
                      style: TextButton.styleFrom(
                        padding: const EdgeInsets.symmetric(horizontal: 4),
                        visualDensity: VisualDensity.compact,
                      ),
                      onPressed: _toggle,
                      icon: Icon(
                        _expanded
                            ? LucideIcons.chevronUp
                            : LucideIcons.chevronDown,
                        size: 16,
                      ),
                      label: Text(s.get('region_explain_more')),
                    ),
                  ),
                body,
              ],
            ),
          ),
        ],
      ),
    );
  }

  void _toggle() => setState(() => _expanded = !_expanded);
}

class _Line extends StatelessWidget {
  const _Line({required this.leading, required this.text});

  final Widget leading;
  final String text;

  @override
  Widget build(BuildContext context) => Row(
    crossAxisAlignment: CrossAxisAlignment.start,
    children: [
      Padding(
        padding: const EdgeInsets.only(top: 1),
        child: ExcludeSemantics(
          child: SizedBox(width: 18, child: Center(child: leading)),
        ),
      ),
      const SizedBox(width: UsqueSpace.xs),
      Expanded(child: Text(text, style: Theme.of(context).textTheme.bodySmall)),
    ],
  );
}

class _StepNumber extends StatelessWidget {
  const _StepNumber(this.number);

  final int number;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Container(
      width: 16,
      height: 16,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        border: Border.all(color: theme.colorScheme.primary),
      ),
      child: Text(
        '$number',
        style: theme.textTheme.labelSmall?.copyWith(
          color: theme.colorScheme.primary,
          fontSize: 10,
          height: 1,
        ),
      ),
    );
  }
}
