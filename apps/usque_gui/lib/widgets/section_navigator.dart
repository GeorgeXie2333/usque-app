import 'dart:async';

import 'package:flutter/material.dart';
import 'package:flutter/scheduler.dart';

import 'desktop_shortcuts.dart';
import 'tv_input_scope.dart';
import 'unsaved_changes_guard.dart';

/// Keeps a shell section's subpages inside the shell, so desktop navigation
/// stays visible and survives rail breakpoints.
///
/// Subpages use the ordinary [Navigator.of] API from the root page. Leaving the
/// section goes through [SectionNavigatorState.closeSubpages], which asks every
/// mounted [UnsavedChangesGuard] before returning to the root page.
class SectionNavigator extends StatefulWidget {
  const SectionNavigator({
    required this.active,
    required this.rootName,
    required this.builder,
    this.onSubpageChanged,
    this.onInteractionChanged,
    super.key,
  });

  final bool active;
  final String rootName;
  final WidgetBuilder builder;
  final ValueChanged<bool>? onSubpageChanged;
  final VoidCallback? onInteractionChanged;

  static SectionNavigatorState? maybeOf(BuildContext context) =>
      context.findAncestorStateOfType<SectionNavigatorState>();

  @override
  State<SectionNavigator> createState() => SectionNavigatorState();
}

class SectionNavigatorState extends State<SectionNavigator> {
  final _navigator = GlobalKey<NavigatorState>();
  late final _observer = _PageObserver(_pagesChanged, interactionChanged);
  final _guards = <UnsavedChangesGuardState>[];
  bool _closing = false;
  bool _subpageOpen = false;
  Future<void>? _exit;

  NavigatorState? get navigator => _navigator.currentState;

  bool get closing => _closing;

  /// True while a dialog or popup menu sits on this section's navigator.
  bool get popupOpen => _observer.popups.isNotEmpty;

  bool get nativeNetworkActionsAllowed =>
      !_closing &&
      !popupOpen &&
      !_guards.any(
        (guard) => guard.mounted && guard.blocksNativeNetworkActions,
      );

  void registerGuard(UnsavedChangesGuardState guard) {
    if (!_guards.contains(guard)) {
      _guards.add(guard);
      interactionChanged();
    }
  }

  void unregisterGuard(UnsavedChangesGuardState guard) {
    if (_guards.remove(guard)) interactionChanged();
  }

  void interactionChanged() => widget.onInteractionChanged?.call();

  void _pagesChanged(Route<dynamic>? exiting) {
    final open = _observer.pages.length > 1;
    if (open) {
      _report(true);
      return;
    }
    // Keep the subpage state until its exit animation finishes, while the
    // section is still visible, so its TickerMode cannot delay disposal.
    final exit = exiting is TransitionRoute ? exiting.completed : null;
    if (exit == null) {
      _report(false);
      return;
    }
    final pending = exit.then<void>((_) {});
    _exit = pending;
    unawaited(
      pending.then((_) {
        if (_exit == pending) _exit = null;
        if (mounted && _observer.pages.length <= 1) _report(false);
      }),
    );
  }

  void _report(bool open) {
    if (open == _subpageOpen) return;
    void apply() {
      if (!mounted || open == _subpageOpen) return;
      _subpageOpen = open;
      widget.onSubpageChanged?.call(open);
    }

    if (SchedulerBinding.instance.schedulerPhase ==
        SchedulerPhase.persistentCallbacks) {
      SchedulerBinding.instance.addPostFrameCallback((_) => apply());
    } else {
      apply();
    }
  }

  /// Returns to the root page after every guarded subpage agrees to leave.
  Future<bool> closeSubpages() async {
    if (TvInputScope.maybeOf(context)?.consumeBack(context) ?? false) {
      return false;
    }
    final navigator = _navigator.currentState;
    if (navigator == null) return true;
    if (_closing) return false;
    _closing = true;
    interactionChanged();
    final confirmed = <UnsavedChangesGuardState>[];
    var departed = false;
    try {
      final pages = _observer.pages;
      if (pages.length <= 1) {
        await _exit;
        return mounted;
      }
      // Dismiss local popups such as dropdown menus before asking, without
      // closing any page until every guard agrees.
      navigator.popUntil((route) => route is PageRoute);
      final guards = _guards.reversed.where((guard) {
        if (!guard.mounted) return false;
        final route = ModalRoute.of(guard.context);
        return route != null && route.isActive && !route.isFirst;
      }).toList();
      if (usesDesktopShell && guards.any((guard) => guard.widget.saving)) {
        return false;
      }
      final multiple =
          usesDesktopShell &&
          guards.where((guard) => guard.widget.dirty).length > 1;
      final top = pages.last;
      for (final guard in guards) {
        if (!guard.mounted) continue;
        confirmed.add(guard);
        if (!await guard.confirmLeave(identifyPage: multiple)) return false;
        if (!mounted || !top.isCurrent) return false;
      }
      // An earlier page may have begun saving while a later confirmation was
      // open. All pages must still permit the same departure before any pop.
      if (confirmed.any((guard) => guard.mounted && !guard.canLeave)) {
        return false;
      }
      navigator.popUntil((route) => route.isFirst);
      departed = true;
      if (top is TransitionRoute) await top.completed;
      return mounted;
    } finally {
      if (!departed) {
        var revoked = false;
        for (final guard in confirmed) {
          revoked = guard.cancelLeave() || revoked;
        }
        // Do not complete a cancelled departure while PopScope still exposes
        // the earlier discard permission to the next back event.
        if (revoked) await WidgetsBinding.instance.endOfFrame;
      }
      _closing = false;
      interactionChanged();
    }
  }

  @override
  Widget build(BuildContext context) => NavigatorPopHandler<void>(
    enabled: widget.active,
    onPopWithResult: (_) {
      if (TvInputScope.maybeOf(context)?.consumeBack(context) ?? false) return;
      if (widget.active && !_closing) {
        unawaited(_navigator.currentState!.maybePop());
      }
    },
    child: Navigator(
      key: _navigator,
      observers: <NavigatorObserver>[_observer],
      onGenerateRoute: (_) => MaterialPageRoute<void>(
        settings: RouteSettings(name: widget.rootName),
        builder: widget.builder,
      ),
    ),
  );
}

/// Tracks page routes; dialogs and popup menus are only counted.
class _PageObserver extends NavigatorObserver {
  _PageObserver(this.onChanged, this.onInteractionChanged);

  final void Function(Route<dynamic>? exiting) onChanged;
  final VoidCallback onInteractionChanged;
  final pages = <Route<dynamic>>[];
  final popups = <Route<dynamic>>{};

  void _add(Route<dynamic>? route) {
    if (route is PageRoute) {
      pages.add(route);
      onChanged(null);
    } else if (route != null) {
      popups.add(route);
    }
    onInteractionChanged();
  }

  void _remove(Route<dynamic>? route) {
    if (route is PageRoute && pages.remove(route)) {
      onChanged(route);
    } else {
      popups.remove(route);
    }
    onInteractionChanged();
  }

  @override
  void didPush(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      _add(route);

  @override
  void didPop(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      _remove(route);

  @override
  void didRemove(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      _remove(route);

  @override
  void didReplace({Route<dynamic>? newRoute, Route<dynamic>? oldRoute}) {
    _remove(oldRoute);
    _add(newRoute);
  }
}
