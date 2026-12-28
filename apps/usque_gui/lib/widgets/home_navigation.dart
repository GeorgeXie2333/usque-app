import 'package:flutter/widgets.dart';

/// Full editors reachable from Home. Only Home inherits this dispatcher, so
/// the same pickers inside an editor stay on that editor's own route stack.
enum HomeDestination { groups, region, chain, diagnostics }

class DesktopHomeNavigation extends InheritedWidget {
  const DesktopHomeNavigation({
    required this.onOpen,
    required super.child,
    super.key,
  });

  final ValueChanged<HomeDestination> onOpen;

  /// Standalone screens, phones and TV keep their existing push/pop behavior.
  static bool open(BuildContext context, HomeDestination page) {
    final scope = context
        .getInheritedWidgetOfExactType<DesktopHomeNavigation>();
    if (scope == null) return false;
    scope.onOpen(page);
    return true;
  }

  @override
  bool updateShouldNotify(DesktopHomeNavigation oldWidget) =>
      oldWidget.onOpen != onOpen;
}
