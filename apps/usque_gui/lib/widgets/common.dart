import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/usque_motion.dart';
import '../core/usque_theme.dart';

/// Scrolling frame shared by every section: an eyebrow-free title row, an
/// optional header slot, and a width-limited content column.
class PageFrame extends StatelessWidget {
  const PageFrame({
    required this.title,
    this.child,
    this.slivers,
    this.subtitle,
    this.header,
    this.titleWidget,
    this.showHeading = true,
    this.fillViewport = false,
    this.contentWidth = maxContentWidth,
    this.actions = const <Widget>[],
    super.key,
  }) : assert((child == null) != (slivers == null)),
       assert(!fillViewport || child != null);

  final String title;
  final Widget? child;

  /// Use slivers for long content that must be built and laid out on demand.
  final List<Widget>? slivers;
  final String? subtitle;
  final Widget? header;
  final Widget? titleWidget;

  /// Hide the visual header while retaining the page's scroll-storage identity.
  final bool showHeading;

  /// Give [child] at least the viewport height left below the heading and
  /// above the bottom margin. Taller content still scrolls.
  final bool fillViewport;
  final double contentWidth;
  final List<Widget> actions;

  static const double maxContentWidth = 1120;
  static const double _bottomMargin = 34;

  @override
  Widget build(BuildContext context) {
    final ThemeData theme = Theme.of(context);
    final double gutter = MediaQuery.sizeOf(context).width < 600 ? 16 : 32;
    Widget content(double minHeight) => SliverToBoxAdapter(
      child: Align(
        alignment: Alignment.topCenter,
        child: ConstrainedBox(
          constraints: BoxConstraints(
            maxWidth: contentWidth,
            minHeight: minHeight,
          ),
          child: child,
        ),
      ),
    );
    return Material(
      color: UsqueTokens.of(context).canvas,
      child: CustomScrollView(
        key: PageStorageKey<String>(title),
        slivers: <Widget>[
          if (showHeading)
            SliverPadding(
              padding: EdgeInsets.fromLTRB(gutter, gutter, gutter, 18),
              sliver: SliverToBoxAdapter(
                child: Align(
                  alignment: Alignment.topCenter,
                  child: ConstrainedBox(
                    constraints: BoxConstraints(maxWidth: contentWidth),
                    child: LayoutBuilder(
                      builder: (context, constraints) {
                        // A bare Column would shrink-wrap and the Align above
                        // would centre the whole heading, so every branch below
                        // has to claim the full row.
                        final Widget heading = Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: <Widget>[
                            if (header != null) ...<Widget>[
                              header!,
                              const SizedBox(height: 18),
                            ],
                            titleWidget ??
                                Text(
                                  title,
                                  style: theme.textTheme.headlineMedium,
                                ),
                            if (subtitle != null) ...<Widget>[
                              const SizedBox(height: 6),
                              Text(
                                subtitle!,
                                style: theme.textTheme.bodyMedium?.copyWith(
                                  color: theme.colorScheme.onSurfaceVariant,
                                ),
                              ),
                            ],
                          ],
                        );
                        if (actions.isEmpty) {
                          return SizedBox(
                            width: double.infinity,
                            child: heading,
                          );
                        }
                        // Below this width the title and its actions stop being a
                        // row: the buttons drop under the heading instead of
                        // squeezing it.
                        if (constraints.maxWidth < 560 ||
                            MediaQuery.textScalerOf(context).scale(14) > 21) {
                          return Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: <Widget>[
                              heading,
                              const SizedBox(height: 16),
                              Wrap(
                                spacing: 8,
                                runSpacing: 8,
                                children: actions,
                              ),
                            ],
                          );
                        }
                        return Row(
                          crossAxisAlignment: CrossAxisAlignment.end,
                          children: <Widget>[
                            Expanded(child: heading),
                            const SizedBox(width: 16),
                            Wrap(spacing: 8, runSpacing: 8, children: actions),
                          ],
                        );
                      },
                    ),
                  ),
                ),
              ),
            ),
          SliverPadding(
            padding: EdgeInsets.fromLTRB(
              gutter,
              showHeading ? 0 : gutter,
              gutter,
              _bottomMargin,
            ),
            sliver: slivers != null
                ? SliverLayoutBuilder(
                    builder: (context, constraints) => SliverPadding(
                      padding: EdgeInsets.symmetric(
                        horizontal:
                            (constraints.crossAxisExtent - contentWidth).clamp(
                              0,
                              double.infinity,
                            ) /
                            2,
                      ),
                      sliver: SliverMainAxisGroup(slivers: slivers!),
                    ),
                  )
                : fillViewport
                ? SliverLayoutBuilder(
                    builder: (context, constraints) => content(
                      math.max(
                        0,
                        constraints.viewportMainAxisExtent -
                            constraints.precedingScrollExtent -
                            _bottomMargin,
                      ),
                    ),
                  )
                : content(0),
          ),
        ],
      ),
    );
  }
}

/// A full-screen route pushed over the shell.
///
/// Repeats the shell's page grammar — back link, large title, optional
/// subtitle, trailing actions — instead of a Material app bar, so a pushed
/// screen reads as the same instrument rather than a different app.
class SubPage extends StatelessWidget {
  const SubPage({
    required this.title,
    required this.backLabel,
    this.child,
    this.slivers,
    this.subtitle,
    this.actions = const <Widget>[],
    this.bottomBar,
    this.contentWidth = PageFrame.maxContentWidth,
    super.key,
  }) : assert((child == null) != (slivers == null));

  final String title;
  final String backLabel;
  final Widget? child;
  final List<Widget>? slivers;
  final String? subtitle;
  final List<Widget> actions;
  final Widget? bottomBar;
  final double contentWidth;

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      bottomNavigationBar: bottomBar,
      body: SafeArea(
        child: PageFrame(
          contentWidth: contentWidth,
          title: title,
          subtitle: subtitle,
          actions: actions,
          header: Align(
            alignment: AlignmentDirectional.centerStart,
            child: TextButton.icon(
              onPressed: () => Navigator.of(context).maybePop(),
              icon: const Icon(LucideIcons.arrowLeftDir, size: 17),
              label: Text(backLabel),
              style: TextButton.styleFrom(
                alignment: AlignmentDirectional.centerStart,
                padding: const EdgeInsetsDirectional.fromSTEB(2, 8, 12, 8),
                foregroundColor: Theme.of(context).colorScheme.onSurfaceVariant,
              ),
            ),
          ),
          slivers: slivers,
          child: child,
        ),
      ),
    );
  }
}

/// A vertical run of panels under one gap value.
///
/// Screens list their sections and never hand-space them, which is the only
/// reliable way to keep a long settings page evenly ruled.
class PanelStack extends StatelessWidget {
  const PanelStack({required this.children, this.spacing = 16, super.key});

  final List<Widget> children;
  final double spacing;

  @override
  Widget build(BuildContext context) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        for (int index = 0; index < children.length; index++) ...<Widget>[
          if (index != 0) SizedBox(height: spacing),
          children[index],
        ],
      ],
    );
  }
}

/// A stretched column whose last child is offered the height its siblings
/// leave under the column's minimum, up to [maxLastExtent].
///
/// The offer is a minimum, so the last child keeps its natural height when
/// space is short and the column grows instead. A [Column] cannot do this:
/// flexible children need a bounded height, which a scroll view never gives.
class FillColumn extends MultiChildRenderObjectWidget {
  const FillColumn({
    required super.children,
    this.maxLastExtent = double.infinity,
    super.key,
  });

  final double maxLastExtent;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderFillColumn(maxLastExtent);

  @override
  void updateRenderObject(BuildContext context, RenderObject renderObject) {
    (renderObject as _RenderFillColumn).maxLastExtent = maxLastExtent;
  }
}

class _FillColumnParentData extends ContainerBoxParentData<RenderBox> {}

class _RenderFillColumn extends RenderBox
    with
        ContainerRenderObjectMixin<RenderBox, _FillColumnParentData>,
        RenderBoxContainerDefaultsMixin<RenderBox, _FillColumnParentData> {
  _RenderFillColumn(this._maxLastExtent);

  double _maxLastExtent;
  set maxLastExtent(double value) {
    if (value == _maxLastExtent) return;
    _maxLastExtent = value;
    markNeedsLayout();
  }

  @override
  void setupParentData(RenderBox child) {
    if (child.parentData is! _FillColumnParentData) {
      child.parentData = _FillColumnParentData();
    }
  }

  @override
  void performLayout() {
    final width = constraints.maxWidth;
    var offset = 0.0;
    var child = firstChild;
    while (child != null) {
      final data = child.parentData! as _FillColumnParentData;
      final minHeight = child == lastChild
          ? (constraints.minHeight - offset).clamp(0.0, _maxLastExtent)
          : 0.0;
      child.layout(
        BoxConstraints(minWidth: width, maxWidth: width, minHeight: minHeight),
        parentUsesSize: true,
      );
      data.offset = Offset(0, offset);
      offset += child.size.height;
      child = data.nextSibling;
    }
    size = constraints.constrain(Size(width, offset));
  }

  @override
  double? computeDistanceToActualBaseline(TextBaseline baseline) =>
      defaultComputeDistanceToFirstActualBaseline(baseline);

  @override
  void paint(PaintingContext context, Offset offset) =>
      defaultPaint(context, offset);

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) =>
      defaultHitTestChildren(result, position: position);
}

/// An open content region. Grouping comes from its heading and spacing, never
/// from a background, outline or elevation. Alerts and dialogs still use their
/// own explicit surfaces; this does not change [Panel]'s behavior.
class ContentSection extends StatelessWidget {
  const ContentSection({
    this.title,
    this.icon,
    this.subtitle,
    this.trailing,
    this.children = const <Widget>[],
    this.child,
    this.gap = 16,
    this.padding = EdgeInsets.zero,
    super.key,
  }) : assert(child == null || children.length == 0);

  final String? title;
  final IconData? icon;
  final String? subtitle;
  final Widget? trailing;
  final List<Widget> children;
  final Widget? child;
  final double gap;
  final EdgeInsetsGeometry padding;

  @override
  Widget build(BuildContext context) => Padding(
    padding: padding,
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (title != null) ...[
          ContentHeading(
            title: title!,
            icon: icon,
            subtitle: subtitle,
            trailing: trailing,
          ),
          if (child != null || children.isNotEmpty) SizedBox(height: gap),
        ],
        if (child != null) child! else ...children,
      ],
    ),
  );
}

/// Quiet, unboxed section heading. At large text sizes the trailing status
/// moves below the title instead of squeezing either piece of information.
class ContentHeading extends StatelessWidget {
  const ContentHeading({
    required this.title,
    this.icon,
    this.subtitle,
    this.trailing,
    super.key,
  });

  final String title;
  final IconData? icon;
  final String? subtitle;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final heading = Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (icon != null) ...[
          Padding(
            padding: const EdgeInsets.only(top: 2),
            child: Icon(
              icon,
              size: 20,
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
          const SizedBox(width: 12),
        ],
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Semantics(
                header: true,
                child: Text(title, style: theme.textTheme.titleMedium),
              ),
              if (subtitle != null) ...[
                const SizedBox(height: 4),
                Text(
                  subtitle!,
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
              ],
            ],
          ),
        ),
      ],
    );
    if (trailing == null) return heading;
    return LayoutBuilder(
      builder: (context, constraints) {
        if (trailing is! Icon &&
            (constraints.maxWidth < 360 ||
                MediaQuery.textScalerOf(context).scale(14) > 21)) {
          return Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [heading, const SizedBox(height: 8), trailing!],
          );
        }
        // The trailing piece keeps its natural width so the heading takes the
        // rest of the row; a flexible trailing slot would split it in half.
        return Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Expanded(child: heading),
            const SizedBox(width: 16),
            if (trailing is Icon)
              trailing!
            else
              ConstrainedBox(
                constraints: BoxConstraints(
                  maxWidth: constraints.maxWidth * 0.45,
                ),
                child: trailing!,
              ),
          ],
        );
      },
    );
  }
}

/// A continuous list, with separators only between neighboring entries.
class ContentList extends StatelessWidget {
  const ContentList({required this.children, super.key});
  final List<Widget> children;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      for (var index = 0; index < children.length; index++) ...[
        if (index > 0)
          Divider(height: 1, color: UsqueTokens.of(context).hairline),
        children[index],
      ],
    ],
  );
}

/// Insets shared by every list row, so icons, text and trailing controls keep
/// one column on Settings, Proxy and their subpages. The horizontal inset also
/// keeps row content clear of the ink and focus outline.
abstract final class RowInsets {
  static const double horizontal = 8;

  /// A row's text column relative to its inset: a 20 px icon plus the 12 px
  /// title gap. Content under a row's title (status, actions) starts here.
  static const double textIndent = 32;

  /// Rows whose own height supplies the touch target, such as Material list
  /// tiles.
  static const EdgeInsets tile = EdgeInsets.symmetric(
    horizontal: horizontal,
    vertical: 4,
  );

  /// Rows sized by their content, such as [LinkRow] and picker rows.
  static const EdgeInsets row = EdgeInsets.symmetric(
    horizontal: horizontal,
    vertical: 12,
  );
}

/// A group of rows under a quiet label, so groups never compete with the page
/// title. An optional hint applies to every row in the group.
class ContentGroup extends StatelessWidget {
  const ContentGroup({
    required this.title,
    required this.children,
    this.hint,
    super.key,
  });

  final String title;
  final String? hint;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: RowInsets.horizontal),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Semantics(
                header: true,
                child: Text(
                  title,
                  style: theme.textTheme.titleSmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
              ),
              if (hint != null) ...[const SizedBox(height: 2), HintText(hint!)],
            ],
          ),
        ),
        const SizedBox(height: 4),
        ContentList(children: children),
      ],
    );
  }
}

/// A [ContentGroup] holding one form entry, whose fields sit inside the row
/// inset so their edges line up with neighbouring rows' controls.
class FormGroup extends StatelessWidget {
  const FormGroup({
    required this.title,
    required this.children,
    this.hint,
    super.key,
  });

  final String title;
  final String? hint;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) => ContentGroup(
    title: title,
    hint: hint,
    children: [ContentSection(padding: RowInsets.row, children: children)],
  );
}

/// A navigation/action row, not an information card. Material activation
/// handles touch, Enter/Space and D-pad; focus never changes layout bounds.
class ActionRow extends StatefulWidget {
  const ActionRow({
    required this.child,
    required this.onTap,
    this.padding = const EdgeInsets.symmetric(horizontal: 8, vertical: 16),
    this.minHeight = 56,
    super.key,
  });
  final Widget child;
  final VoidCallback? onTap;
  final EdgeInsetsGeometry padding;
  final double minHeight;

  @override
  State<ActionRow> createState() => _ActionRowState();
}

class _ActionRowState extends State<ActionRow> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) => Semantics(
    button: true,
    enabled: widget.onTap != null,
    child: Material(
      color: Colors.transparent,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(UsqueRadii.chip),
        side: BorderSide(
          width: 2,
          color: _focused
              ? Theme.of(context).colorScheme.primary
              : Colors.transparent,
        ),
      ),
      child: InkWell(
        onTap: widget.onTap,
        onFocusChange: (focused) => setState(() => _focused = focused),
        borderRadius: BorderRadius.circular(UsqueRadii.chip),
        child: ConstrainedBox(
          constraints: BoxConstraints(minHeight: widget.minHeight),
          child: Padding(padding: widget.padding, child: widget.child),
        ),
      ),
    ),
  );
}

/// A settings row that opens another page or system screen. The chevron (or,
/// for [external] rows, the external-link glyph) always stays at the trailing
/// edge; on narrow layouts or at large text the value or status moves under
/// the summary instead of squeezing the title.
class LinkRow extends StatelessWidget {
  const LinkRow({
    required this.icon,
    required this.title,
    required this.onTap,
    this.subtitle,
    this.details,
    this.value,
    this.valueKey,
    this.status,
    this.padding = RowInsets.row,
    this.external = false,
    super.key,
  }) : assert(value == null || status == null);

  final IconData icon;
  final String title;
  final String? subtitle;

  /// Rich summary text under the subtitle, in the subtitle's style.
  final Widget? details;
  final String? value;
  final Key? valueKey;

  /// A state such as [InlineStatus], placed where a [value] would be.
  final Widget? status;
  final VoidCallback? onTap;
  final EdgeInsetsGeometry padding;

  /// Opens a page in the system browser, so the trailing glyph leaves the app
  /// instead of pointing deeper into it.
  final bool external;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.colorScheme.onSurfaceVariant;
    final summaryStyle = theme.textTheme.bodySmall?.copyWith(color: muted);
    Widget valueText() =>
        status ??
        Text(
          value!,
          key: valueKey,
          style: theme.textTheme.labelLarge?.copyWith(color: muted),
        );
    final hasValue = value != null || status != null;
    return ActionRow(
      padding: padding,
      onTap: onTap,
      child: LayoutBuilder(
        builder: (context, constraints) {
          final stacked =
              hasValue &&
              (constraints.maxWidth < 480 ||
                  MediaQuery.textScalerOf(context).scale(14) > 21);
          return Row(
            children: [
              ExcludeSemantics(child: Icon(icon, size: 20, color: muted)),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(title, style: theme.textTheme.titleMedium),
                    if (subtitle != null) ...[
                      const SizedBox(height: 4),
                      Text(subtitle!, style: summaryStyle),
                    ],
                    if (details != null) ...[
                      const SizedBox(height: 4),
                      DefaultTextStyle.merge(
                        style: summaryStyle,
                        child: details!,
                      ),
                    ],
                    if (stacked) ...[const SizedBox(height: 6), valueText()],
                  ],
                ),
              ),
              if (hasValue && !stacked) ...[
                const SizedBox(width: 16),
                ConstrainedBox(
                  constraints: BoxConstraints(
                    maxWidth: constraints.maxWidth * 0.4,
                  ),
                  child: valueText(),
                ),
              ],
              const SizedBox(width: 8),
              ExcludeSemantics(
                child: Icon(
                  external
                      ? LucideIcons.externalLink
                      : LucideIcons.chevronRightDir,
                  size: 20,
                  color: muted,
                ),
              ),
            ],
          );
        },
      ),
    );
  }
}

/// Explanatory copy under a control, styled like a field's helper text so it
/// never reads as a value.
class HintText extends StatelessWidget {
  const HintText(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Text(
      text,
      style: theme.textTheme.bodySmall?.copyWith(
        color: theme.colorScheme.onSurfaceVariant,
      ),
    );
  }
}

/// Dropdown fields that sit among text fields show their value in the typed
/// input's face and line height, with an arrow no taller than that line, so
/// a picker and a text field side by side keep one height at any text scale.
abstract final class FieldDropdown {
  static const double iconSize = 20;

  /// Flutter keeps at least this much content height in a dense dropdown.
  static const double _denseMinimum = 24;

  static TextStyle? valueStyle(BuildContext context) {
    final theme = Theme.of(context);
    return theme.textTheme.bodyLarge?.copyWith(
      color: theme.colorScheme.onSurface,
    );
  }

  /// The dense minimum exceeds one line of input text at small scales, so
  /// that difference comes back out of the vertical padding.
  static InputDecoration decoration(BuildContext context, {String? labelText}) {
    final style = valueStyle(context);
    final line =
        MediaQuery.textScalerOf(context).scale(style?.fontSize ?? 14) *
        (style?.height ?? 1);
    final excess = math.max(0.0, _denseMinimum - line) / 2;
    final padding =
        Theme.of(context).inputDecorationTheme.contentPadding?.resolve(
          Directionality.of(context),
        ) ??
        const EdgeInsets.all(14);
    return InputDecoration(
      labelText: labelText,
      contentPadding: padding.copyWith(
        top: padding.top - excess,
        bottom: padding.bottom - excess,
      ),
    );
  }
}

/// Material list tiles drawn with the [LinkRow] and [ContentHeading] metrics:
/// 20 px icons, a 12 px title gap and the row title style, so switch rows and
/// navigation rows share one text column.
class RowTileTheme extends StatelessWidget {
  const RowTileTheme({required this.child, super.key});

  final Widget child;

  @override
  Widget build(BuildContext context) => ListTileTheme.merge(
    titleTextStyle: Theme.of(context).textTheme.titleMedium,
    minLeadingWidth: 20,
    horizontalTitleGap: 12,
    child: IconTheme.merge(data: const IconThemeData(size: 20), child: child),
  );
}

/// Status without a badge surface. The explicit label carries its meaning;
/// color and the optional icon are supplementary, not the only indication.
class InlineStatus extends StatelessWidget {
  const InlineStatus({
    required this.label,
    required this.tone,
    this.icon,
    this.showIndicator = true,
    super.key,
  });
  final String label;
  final StatusTone tone;
  final IconData? icon;
  final bool showIndicator;

  @override
  Widget build(BuildContext context) => Row(
    mainAxisSize: MainAxisSize.min,
    children: [
      if (showIndicator) ...[
        ExcludeSemantics(
          child: Icon(
            icon ??
                switch (tone) {
                  StatusTone.success => LucideIcons.circleCheck,
                  StatusTone.warning => LucideIcons.triangleAlert,
                  StatusTone.danger => LucideIcons.circleX,
                  // Brand marks a choice or a step in progress, not a notice.
                  StatusTone.brand => LucideIcons.circleDot,
                  StatusTone.neutral => LucideIcons.circleDot,
                },
            size: 16,
            color: statusToneColor(context, tone),
          ),
        ),
        const SizedBox(width: 8),
      ],
      Flexible(
        child: Text(
          label,
          style: Theme.of(context).textTheme.labelMedium?.copyWith(
            color: Theme.of(context).colorScheme.onSurface,
            fontWeight: FontWeight.w600,
          ),
        ),
      ),
    ],
  );
}

/// A hairline instrument plate. The border warms slightly under the pointer so
/// panels feel physical without adding shadows to the page.
class Panel extends StatefulWidget {
  const Panel({
    required this.child,
    this.padding = const EdgeInsets.all(20),
    this.color,
    this.onTap,
    this.accent,
    super.key,
  });

  final Widget child;
  final EdgeInsetsGeometry padding;
  final Color? color;
  final VoidCallback? onTap;

  /// Draws a 3px marker down the leading edge; used to flag the active profile.
  final Color? accent;

  @override
  State<Panel> createState() => _PanelState();
}

class _PanelState extends State<Panel> {
  bool _hovered = false;
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final ThemeData theme = Theme.of(context);
    final UsqueTokens tokens = UsqueTokens.of(context);
    final bool interactive = widget.onTap != null;
    final bool focused = interactive && _focused;
    final bool lifted = interactive && (_hovered || focused);
    final BorderSide border = focused
        ? BorderSide(color: theme.colorScheme.primary, width: 2)
        : BorderSide(color: lifted ? tokens.hairlineStrong : tokens.hairline);

    Widget panelChild = Padding(padding: widget.padding, child: widget.child);
    if (interactive) {
      panelChild = InkWell(
        onTap: widget.onTap,
        onHover: (value) => setState(() => _hovered = value),
        onFocusChange: (value) => setState(() => _focused = value),
        borderRadius: BorderRadius.circular(UsqueRadii.card),
        child: panelChild,
      );
    }

    // The fill lives on a Material so ListTile ink still lands on a surface;
    // the container only carries the lift shadow. Interactive panels use an
    // InkWell so touch, pointer, keyboard, and D-pad input share one state
    // layer and focus model.
    Widget content = AnimatedContainer(
      duration: UsqueMotion.of(context, UsqueMotion.fast),
      curve: UsqueMotion.standard,
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(UsqueRadii.card),
        boxShadow: lifted
            ? <BoxShadow>[
                BoxShadow(
                  color: theme.colorScheme.shadow.withValues(alpha: 0.06),
                  blurRadius: 18,
                  offset: const Offset(0, 6),
                ),
              ]
            : const <BoxShadow>[],
      ),
      child: Material(
        color: widget.color ?? theme.colorScheme.surface,
        animationDuration: UsqueMotion.of(context, UsqueMotion.fast),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(UsqueRadii.card),
          side: border,
        ),
        clipBehavior: Clip.antiAlias,
        child: panelChild,
      ),
    );

    if (widget.accent != null) {
      content = Stack(
        children: <Widget>[
          content,
          PositionedDirectional(
            top: 18,
            bottom: 18,
            start: 0,
            child: IgnorePointer(
              child: Container(
                width: 3,
                decoration: BoxDecoration(
                  color: widget.accent,
                  borderRadius: const BorderRadius.horizontal(
                    right: Radius.circular(3),
                  ),
                ),
              ),
            ),
          ),
        ],
      );
    }

    if (!interactive) {
      return content;
    }
    return Semantics(button: true, child: content);
  }
}

/// Icon tile plus title and optional supporting line. Opens every panel.
class SectionTitle extends StatelessWidget {
  const SectionTitle({
    required this.icon,
    required this.title,
    this.subtitle,
    this.trailing,
    super.key,
  });

  final IconData icon;
  final String title;
  final String? subtitle;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    final ThemeData theme = Theme.of(context);
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Container(
          width: 34,
          height: 34,
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: theme.colorScheme.primary.withValues(
              alpha: UsqueTokens.of(context).tint,
            ),
            borderRadius: BorderRadius.circular(UsqueRadii.chip),
          ),
          child: Icon(icon, size: 17, color: theme.colorScheme.primary),
        ),
        const SizedBox(width: 12),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Padding(
                padding: const EdgeInsets.only(top: 2),
                child: Text(title, style: theme.textTheme.titleMedium),
              ),
              if (subtitle != null) ...<Widget>[
                const SizedBox(height: 4),
                Text(
                  subtitle!,
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
                ),
              ],
            ],
          ),
        ),
        if (trailing != null) ...<Widget>[const SizedBox(width: 12), trailing!],
      ],
    );
  }
}

enum StatusTone { success, warning, danger, brand, neutral }

/// Foreground colour for a tone, resolved against the current theme.
Color statusToneColor(BuildContext context, StatusTone tone) {
  final ThemeData theme = Theme.of(context);
  final UsqueTokens tokens = UsqueTokens.of(context);
  return switch (tone) {
    StatusTone.success => tokens.success,
    StatusTone.warning => tokens.caution,
    StatusTone.danger => tokens.danger,
    StatusTone.brand => tokens.brand,
    StatusTone.neutral => theme.colorScheme.onSurfaceVariant,
  };
}

/// Compact state marker. Reads as a lamp on an instrument: a lit dot, a short
/// label, and a wash of the same colour behind it.
class StatusPill extends StatelessWidget {
  const StatusPill({
    required this.label,
    required this.tone,
    this.icon,
    this.dim = false,
    this.showIndicator = true,
    super.key,
  });

  final String label;
  final StatusTone tone;

  /// Optional glyph. Without one the pill shows a status dot.
  final IconData? icon;

  /// Renders the pill without a fill, for dense rows of many pills.
  final bool dim;

  /// Drops the dot or glyph when a dense row does not need a status marker.
  final bool showIndicator;

  @override
  Widget build(BuildContext context) {
    final ThemeData theme = Theme.of(context);
    final UsqueTokens tokens = UsqueTokens.of(context);
    final Color foreground = statusToneColor(context, tone);
    final Color background = tone == StatusTone.neutral
        ? theme.colorScheme.surfaceContainerHigh
        : foreground.withValues(alpha: tokens.tint);
    // Status hue belongs to the lamp/icon and wash. Small labels use a
    // semantic foreground that remains AA-readable over every tinted surface.
    final Color labelColor = tone == StatusTone.neutral
        ? theme.colorScheme.onSurfaceVariant
        : theme.colorScheme.onSurface;
    final Widget text = Text(
      label,
      style: theme.textTheme.labelMedium?.copyWith(
        color: labelColor,
        fontWeight: FontWeight.w700,
      ),
    );

    return AnimatedContainer(
      duration: UsqueMotion.of(context, UsqueMotion.base),
      curve: UsqueMotion.standard,
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
      decoration: BoxDecoration(
        color: dim ? Colors.transparent : background,
        borderRadius: BorderRadius.circular(UsqueRadii.pill),
        border: dim ? Border.all(color: tokens.hairline) : null,
      ),
      child: !showIndicator
          ? text
          : Row(
              mainAxisSize: MainAxisSize.min,
              children: <Widget>[
                if (icon != null)
                  Icon(icon, size: 14, color: foreground)
                else
                  _StatusDot(color: foreground),
                const SizedBox(width: 7),
                Flexible(child: text),
              ],
            ),
    );
  }
}

class _StatusDot extends StatelessWidget {
  const _StatusDot({required this.color});

  final Color color;

  @override
  Widget build(BuildContext context) {
    return AnimatedContainer(
      duration: UsqueMotion.of(context, UsqueMotion.base),
      width: 7,
      height: 7,
      decoration: BoxDecoration(color: color, shape: BoxShape.circle),
    );
  }
}

/// Inline advisory. Warnings explain the exposure; errors explain the failure.
class WarningBanner extends StatelessWidget {
  const WarningBanner({
    required this.title,
    required this.message,
    this.onDismiss,
    this.danger = false,
    this.action,
    super.key,
  });

  /// Omitted when an adjacent heading already names the failure.
  final String? title;
  final String message;
  final VoidCallback? onDismiss;
  final bool danger;

  /// A next step for the reported problem, placed under the message.
  final Widget? action;

  @override
  Widget build(BuildContext context) {
    final ThemeData theme = Theme.of(context);
    final UsqueTokens tokens = UsqueTokens.of(context);
    final Color foreground = danger ? tokens.danger : tokens.caution;
    return Semantics(
      liveRegion: true,
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: foreground.withValues(alpha: danger ? 0.09 : 0.10),
          border: Border.all(color: foreground.withValues(alpha: 0.30)),
          borderRadius: BorderRadius.circular(UsqueRadii.control),
        ),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(14, 13, 10, 13),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: <Widget>[
              Padding(
                padding: const EdgeInsets.only(top: 1),
                child: Icon(
                  danger ? LucideIcons.circleX : LucideIcons.triangleAlert,
                  color: foreground,
                  size: 18,
                ),
              ),
              const SizedBox(width: 11),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: <Widget>[
                    if (title case final title?) ...<Widget>[
                      Text(
                        title,
                        style: theme.textTheme.titleSmall?.copyWith(
                          color: foreground,
                          fontWeight: FontWeight.w700,
                        ),
                      ),
                      const SizedBox(height: 3),
                    ],
                    Text(message, style: theme.textTheme.bodyMedium),
                    if (action case final action?) ...<Widget>[
                      const SizedBox(height: 6),
                      Align(
                        alignment: AlignmentDirectional.centerStart,
                        child: action,
                      ),
                    ],
                  ],
                ),
              ),
              if (onDismiss != null) ...<Widget>[
                const SizedBox(width: 4),
                IconButton(
                  tooltip: MaterialLocalizations.of(context).closeButtonTooltip,
                  onPressed: onDismiss,
                  iconSize: 17,
                  visualDensity: VisualDensity.compact,
                  color: foreground,
                  icon: const Icon(LucideIcons.x),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

/// Reserves no space until [child] arrives, then grows and fades it in.
///
/// Keeps banner appearance from snapping the page layout.
class BannerSlot extends StatelessWidget {
  const BannerSlot({required this.child, this.spacing = 16, super.key});

  final Widget? child;
  final double spacing;

  @override
  Widget build(BuildContext context) {
    final content = child == null
        ? const SizedBox(width: double.infinity, height: 0)
        : Padding(
            key: const ValueKey<String>('banner'),
            padding: EdgeInsets.only(bottom: spacing),
            child: child,
          );
    // A zero-duration AnimatedSize can synchronously re-dirty itself when
    // large text changes the banner's measured height. Reduced motion should
    // bypass layout animation altogether, not animate with a zero duration.
    if (UsqueMotion.reduced(context)) return content;
    return AnimatedSize(
      duration: UsqueMotion.of(context, UsqueMotion.gentle),
      curve: UsqueMotion.emphasized,
      alignment: Alignment.topCenter,
      child: FadeThroughSwitcher(child: content),
    );
  }
}

/// Label on the left, value on the right. The workhorse of every readout.
class ReadoutRow extends StatelessWidget {
  const ReadoutRow({
    required this.label,
    required this.value,
    this.icon,
    this.leading,
    this.valueColor,
    this.stackWhenNarrow = false,
    super.key,
  });

  final String label;
  final Widget value;
  final IconData? icon;
  final Widget? leading;
  final Color? valueColor;
  final bool stackWhenNarrow;

  /// Builds a row whose value is plain text.
  static Widget text(
    BuildContext context, {
    required String label,
    required String value,
    IconData? icon,
    Widget? leading,
  }) {
    return ReadoutRow(
      label: label,
      icon: icon,
      leading: leading,
      value: Text(
        value,
        textAlign: TextAlign.end,
        style: Theme.of(context).textTheme.titleSmall,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final ThemeData theme = Theme.of(context);
    final leadingWidgets = <Widget>[
      if (leading != null)
        SizedBox(width: 22, child: Center(child: leading))
      else if (icon != null)
        SizedBox(
          width: 22,
          child: Icon(
            icon,
            size: 17,
            color: theme.colorScheme.onSurfaceVariant,
          ),
        ),
      if (leading != null || icon != null) const SizedBox(width: 11),
    ];
    final labelText = Text(
      label,
      style: theme.textTheme.bodyMedium?.copyWith(
        color: theme.colorScheme.onSurfaceVariant,
      ),
    );
    return LayoutBuilder(
      builder: (context, constraints) {
        if (stackWhenNarrow &&
            (constraints.maxWidth < 320 ||
                MediaQuery.textScalerOf(context).scale(14) > 21)) {
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  ...leadingWidgets,
                  Expanded(child: labelText),
                ],
              ),
              const SizedBox(height: 6),
              Align(alignment: AlignmentDirectional.centerEnd, child: value),
            ],
          );
        }
        return Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            ...leadingWidgets,
            Expanded(child: labelText),
            const SizedBox(width: 14),
            Flexible(
              child: Align(
                alignment: AlignmentDirectional.centerEnd,
                child: value,
              ),
            ),
          ],
        );
      },
    );
  }
}

/// Selectable machine value in the mono face.
class MonoValue extends StatefulWidget {
  const MonoValue({
    required this.value,
    this.muted = false,
    this.size,
    super.key,
  });

  final String value;
  final bool muted;
  final double? size;

  @override
  State<MonoValue> createState() => _MonoValueState();
}

class _MonoValueState extends State<MonoValue> {
  // SelectableText has an internal scrollable. Without a storage boundary it
  // inherits the page/ExpansionTile key, reads a bool as a scroll offset, and
  // can overwrite its parent's state. Machine values need no persisted offset.
  final _textStorage = PageStorageBucket();

  @override
  Widget build(BuildContext context) {
    return PageStorage(
      bucket: _textStorage,
      child: SelectableText(
        widget.value,
        textDirection: TextDirection.ltr,
        textAlign: Directionality.of(context) == TextDirection.rtl
            ? TextAlign.left
            : TextAlign.right,
        style: UsqueTheme.address(
          context,
          size: widget.size,
          weight: FontWeight.w500,
          color: widget.muted
              ? Theme.of(context).colorScheme.onSurfaceVariant
              : Theme.of(context).colorScheme.onSurface,
        ),
      ),
    );
  }
}

class EmptyValue extends StatelessWidget {
  const EmptyValue({required this.label, super.key});

  final String label;

  @override
  Widget build(BuildContext context) {
    return Text(
      label,
      style: TextStyle(color: Theme.of(context).colorScheme.onSurfaceVariant),
    );
  }
}

String formatRate(int bytesPerSecond) {
  if (bytesPerSecond < 1000) {
    return '$bytesPerSecond B/s';
  }
  if (bytesPerSecond < 1000 * 1000) {
    return '${(bytesPerSecond / 1000).toStringAsFixed(1)} KB/s';
  }
  if (bytesPerSecond < 1000 * 1000 * 1000) {
    return '${(bytesPerSecond / (1000 * 1000)).toStringAsFixed(1)} MB/s';
  }
  return '${(bytesPerSecond / (1000 * 1000 * 1000)).toStringAsFixed(1)} GB/s';
}

String formatDuration(Duration duration) {
  final hours = duration.inHours.toString().padLeft(2, '0');
  final minutes = (duration.inMinutes % 60).toString().padLeft(2, '0');
  final seconds = (duration.inSeconds % 60).toString().padLeft(2, '0');
  return '$hours:$minutes:$seconds';
}
