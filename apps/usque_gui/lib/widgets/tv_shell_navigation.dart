import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../core/usque_theme.dart';
import 'desktop_shortcuts.dart';
import 'tv_input_scope.dart';

/// The rail is a focus target independently of which page is open. Keep the
/// normal directional traversal inside each page until it reaches the rail edge.
class TvShellNavigation extends StatefulWidget {
  const TvShellNavigation({
    required this.selected,
    required this.count,
    required this.destination,
    required this.railBuilder,
    required this.onSelect,
    required this.atRoot,
    required this.child,
    super.key,
  });

  final int selected;
  final int count;
  final FocusNode Function(int index) destination;
  final Widget Function(ValueChanged<int> select) railBuilder;
  final Future<bool> Function(int index) onSelect;
  final bool Function() atRoot;
  final Widget child;

  @override
  State<TvShellNavigation> createState() => _TvShellNavigationState();
}

class _TvShellNavigationState extends State<TvShellNavigation> {
  final _content = FocusScopeNode(debugLabel: 'TV content');
  final _previous = <int, FocusNode>{};

  @override
  void dispose() {
    _content.dispose();
    super.dispose();
  }

  bool get _rtl => Directionality.of(context) == TextDirection.rtl;

  void _focus(FocusNode target) {
    target.requestFocus();
    // Keep a visible control still. Only scroll when the target is clipped.
    final targetContext = target.context!;
    final scrollable = Scrollable.maybeOf(targetContext);
    if (scrollable == null) return;
    final viewport = scrollable.context.findRenderObject()! as RenderBox;
    final above = target.rect.top < viewport.localToGlobal(Offset.zero).dy;
    unawaited(
      Scrollable.ensureVisible(
        targetContext,
        alignmentPolicy: above
            ? ScrollPositionAlignmentPolicy.keepVisibleAtStart
            : ScrollPositionAlignmentPolicy.keepVisibleAtEnd,
      ),
    );
  }

  void _returnToRail() {
    final current = FocusManager.instance.primaryFocus;
    if (_content.hasFocus && current != null && current is! FocusScopeNode) {
      _previous[widget.selected] = current;
    }
    _focus(widget.destination(widget.selected));
  }

  void _enterContent() {
    final last = _previous[widget.selected];
    final targets = _content.traversalDescendants.where(
      (node) => node is! FocusScopeNode,
    );
    final target = last != null && targets.contains(last)
        ? last
        : targets.firstOrNull;
    if (target != null) _focus(target);
  }

  Future<void> _activate(int index) async {
    if (index != widget.selected || !widget.atRoot()) {
      if (!await widget.onSelect(index)) return;
      // A first visit mounts a nested Navigator which requests its own focus.
      await WidgetsBinding.instance.endOfFrame;
      if (!mounted ||
          widget.selected != index ||
          !routeChainIsCurrent(context) ||
          !widget.atRoot()) {
        return;
      }
    }
    _focus(widget.destination(index));
  }

  KeyEventResult _railKey(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent) {
      return KeyEventResult.ignored;
    }
    final key = event.logicalKey;
    if (key == LogicalKeyboardKey.arrowUp ||
        key == LogicalKeyboardKey.arrowDown) {
      final index = Iterable<int>.generate(widget.count).firstWhere(
        (i) => widget.destination(i).hasFocus,
        orElse: () => widget.selected,
      );
      final delta = key == LogicalKeyboardKey.arrowUp ? -1 : 1;
      _focus(widget.destination((index + delta) % widget.count));
      return KeyEventResult.handled;
    }
    if (key ==
        (_rtl ? LogicalKeyboardKey.arrowLeft : LogicalKeyboardKey.arrowRight)) {
      // Return to the visible page. Only an explicit activation changes it.
      _enterContent();
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  KeyEventResult _contentKey(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent ||
        event.logicalKey !=
            (_rtl
                ? LogicalKeyboardKey.arrowRight
                : LogicalKeyboardKey.arrowLeft) ||
        !widget.atRoot() ||
        textInputHasFocus) {
      return KeyEventResult.ignored;
    }
    final direction = _rtl ? TraversalDirection.right : TraversalDirection.left;
    if (!(FocusManager.instance.primaryFocus?.focusInDirection(direction) ??
        false)) {
      _returnToRail();
    }
    return KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return ListenableBuilder(
      listenable: _content,
      builder: (context, child) => PopScope<Object?>(
        canPop: !_content.hasFocus && widget.selected == 0,
        onPopInvokedWithResult: (didPop, _) {
          if (didPop ||
              !widget.atRoot() ||
              (TvInputScope.maybeOf(context)?.consumeBack(context) ?? false)) {
            return;
          }
          if (_content.hasFocus) {
            _returnToRail();
          } else if (widget.selected != 0) {
            unawaited(_activate(0));
          }
        },
        child: child!,
      ),
      child: Theme(
        data: theme.copyWith(
          focusColor: theme.colorScheme.primary.withValues(alpha: 0.32),
        ),
        child: Row(
          children: [
            Focus(
              canRequestFocus: false,
              onKeyEvent: _railKey,
              child: widget.railBuilder((index) => unawaited(_activate(index))),
            ),
            VerticalDivider(
              width: 1,
              thickness: 1,
              color: UsqueTokens.of(context).hairline,
            ),
            Expanded(
              key: const ValueKey('shell-content'),
              child: FocusScope(
                node: _content,
                onKeyEvent: _contentKey,
                child: widget.child,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// Outline the focused icon even when a different destination is selected.
/// Paint outside the icon without changing the rail's layout.
class TvRailIcon extends StatelessWidget {
  const TvRailIcon(this.icon, {super.key});

  final Widget icon;

  @override
  Widget build(BuildContext context) {
    return Stack(
      clipBehavior: Clip.none,
      children: [
        icon,
        if (Focus.of(context).hasPrimaryFocus)
          Positioned.fill(
            left: -14,
            right: -14,
            top: -5,
            bottom: -5,
            child: DecoratedBox(
              key: const ValueKey('tv-rail-focus'),
              decoration: BoxDecoration(
                borderRadius: BorderRadius.circular(UsqueRadii.control),
                border: Border.all(
                  color: Theme.of(context).colorScheme.onSurface,
                  width: 3,
                ),
              ),
            ),
          ),
      ],
    );
  }
}
