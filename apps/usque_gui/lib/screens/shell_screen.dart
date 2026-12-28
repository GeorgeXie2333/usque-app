import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/usque_theme.dart';
import '../models/app_models.dart';
import '../state/app_controller.dart';
import '../widgets/animated_index_stack.dart';
import '../widgets/controller_selector.dart';
import '../widgets/desktop_shortcuts.dart';
import '../widgets/home_navigation.dart';
import '../widgets/section_navigator.dart';
import '../widgets/tv_input_scope.dart';
import '../widgets/tv_shell_navigation.dart';
import '../widgets/usque_logo.dart';
import 'diagnostics_screen.dart';
import 'exit_region_screen.dart';
import 'group_routing_screen.dart';
import 'home_screen.dart';
import 'profiles_screen.dart';
import 'proxy_section.dart';
import 'settings_screen.dart';

const double _railMinWidth = 78;
const double _iconRailWidth = 64;
const double _railMinExtendedWidth = 232;
const double _railLogoSize = 30;

/// The brand mark is centred in a compact-rail-wide column after the
/// destination inset.
const double _railLogoInset = 8 + (_railMinWidth - _railLogoSize) / 2;

/// Padding above the brand row in the extended rail.
const double _railBrandTop = 10;

/// NavigationRail's spacer above [NavigationRail.leading] plus the brand
/// row's own padding.
const double _railLogoTop = 8 + _railBrandTop;

/// Matches [NavigationRailDestination.padding] so the brand sits on the
/// same vertical axis as the destination icons.
const EdgeInsets _destinationPadding = EdgeInsets.symmetric(
  vertical: 3,
  horizontal: 8,
);

/// Keeps translated navigation names on one line in the fixed-size controls.
TextStyle? _fitNavigationLabels(
  BuildContext context,
  List<String> labels,
  TextStyle? style,
  double width,
) {
  if (style == null) return null;
  final scaler = MediaQuery.textScalerOf(context).clamp(maxScaleFactor: 1.3);
  var widest = 0.0;
  for (final label in labels) {
    final painter = TextPainter(
      text: TextSpan(text: label, style: style),
      textDirection: Directionality.of(context),
      textScaler: scaler,
      locale: Localizations.maybeLocaleOf(context),
      maxLines: 1,
    )..layout();
    if (painter.width > widest) widest = painter.width;
    painter.dispose();
  }
  return widest <= width
      ? style
      : style.copyWith(
          fontSize: (style.fontSize ?? 12) * width / widest * 0.98,
        );
}

class ShellScreen extends StatefulWidget {
  const ShellScreen({required this.controller, super.key});

  final AppController controller;

  /// Below this width desktop keeps icons and handhelds use a bottom bar.
  static const double railBreakpoint = 760;

  /// Width at which the rail can afford to show labels beside the icons.
  /// The extended rail takes 249 px with its divider, so this leaves Home its
  /// 860 px side-by-side width plus page gutters instead of stacking it.
  static const double extendedBreakpoint = 1180;

  /// Width of the side rail and its divider in a shell [width] wide, or zero
  /// when the shell uses a bottom bar.
  static double railExtent(double width) {
    if (width < railBreakpoint) {
      return usesDesktopShell ? _iconRailWidth + 1 : 0;
    }
    return (width >= extendedBreakpoint
            ? _railMinExtendedWidth + _destinationPadding.horizontal
            : _railMinWidth) +
        1;
  }

  /// The brand mark at the top of the extended rail, measured from the
  /// shell's top-start corner, so first-run setup can hand its own mark over.
  static const Rect railBrandLogo = Rect.fromLTWH(
    _railLogoInset,
    _railLogoTop,
    _railLogoSize,
    _railLogoSize,
  );

  @override
  State<ShellScreen> createState() => _ShellScreenState();
}

class _ShellScreenState extends State<ShellScreen> {
  AppController get controller => widget.controller;
  final _proxySection = GlobalKey<ProxySectionState>();
  final _sectionNavigators = <AppSection, GlobalKey<SectionNavigatorState>>{
    AppSection.profiles: GlobalKey<SectionNavigatorState>(),
    AppSection.proxy: GlobalKey<SectionNavigatorState>(),
    AppSection.settings: GlobalKey<SectionNavigatorState>(),
  };
  final _subpageOpen = <AppSection>{};
  bool _changingSection = false;
  bool _profilesNavigationScheduled = false;
  PageRoute<void>? _accountsRoute;
  late final bool Function() _nativeNetworkActionGuard =
      _canRunNativeNetworkAction;
  bool _nativeActionNotificationScheduled = false;

  void _nativeActionAvailabilityChanged() {
    if (_nativeActionNotificationScheduled) return;
    _nativeActionNotificationScheduled = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _nativeActionNotificationScheduled = false;
      if (mounted) controller.notifyNativeNetworkActionGuardChanged();
    });
    WidgetsBinding.instance.ensureVisualUpdate();
  }

  bool _canRunNativeNetworkAction() =>
      mounted &&
      !_changingSection &&
      routeChainIsCurrent(context) &&
      (_sectionNavigators[controller.section]
              ?.currentState
              ?.nativeNetworkActionsAllowed ??
          true);

  static const _sectionKeys = <LogicalKeyboardKey>[
    LogicalKeyboardKey.digit1,
    LogicalKeyboardKey.digit2,
    LogicalKeyboardKey.digit3,
    LogicalKeyboardKey.digit4,
  ];

  @override
  void initState() {
    super.initState();
    controller.nativeNetworkActionGuard = _nativeNetworkActionGuard;
    controller.settingsNavigationRequests.addListener(_openNativeSettings);
    controller.addListener(_profilesRequested);
    _profilesRequested();
    if (usesDesktopShell) {
      HardwareKeyboard.instance.addHandler(_handleShortcut);
    }
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // Most dialogs use the root navigator; section observers cover local
    // popups and edits, while this subscription tracks those outer dialogs.
    ModalRoute.of(context);
    _nativeActionAvailabilityChanged();
  }

  @override
  void didUpdateWidget(covariant ShellScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.controller != controller) {
      if (oldWidget.controller.nativeNetworkActionGuard ==
          _nativeNetworkActionGuard) {
        oldWidget.controller.nativeNetworkActionGuard = null;
      }
      controller.nativeNetworkActionGuard = _nativeNetworkActionGuard;
      oldWidget.controller.settingsNavigationRequests.removeListener(
        _openNativeSettings,
      );
      controller.settingsNavigationRequests.addListener(_openNativeSettings);
      oldWidget.controller.removeListener(_profilesRequested);
      controller.addListener(_profilesRequested);
      _profilesRequested();
    }
  }

  /// Startup requests can precede the first mounted section navigator. Consume
  /// each request once, after a frame, and use the same leave guard as the rail.
  void _profilesRequested() {
    if (controller.pendingProfilesDestination == null) return;
    // Hidden sections defer rebuilding and cannot mount a lazy navigator yet.
    if (!controller.uiVisible) return;
    if (_changingSection) {
      controller.takeProfilesDestination();
      return;
    }
    if (_profilesNavigationScheduled) return;
    _profilesNavigationScheduled = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _profilesNavigationScheduled = false;
      if (!mounted || !controller.uiVisible) return;
      final destination = controller.takeProfilesDestination();
      if (destination == null) return;
      unawaited(
        _selectSection(
          AppSection.profiles,
          openAccounts: destination == ProfilesDestination.accounts,
          openSubscriptions: destination == ProfilesDestination.subscriptions,
        ),
      );
    });
    WidgetsBinding.instance.ensureVisualUpdate();
  }

  @override
  void dispose() {
    if (controller.nativeNetworkActionGuard == _nativeNetworkActionGuard) {
      controller.nativeNetworkActionGuard = null;
    }
    controller.settingsNavigationRequests.removeListener(_openNativeSettings);
    controller.removeListener(_profilesRequested);
    if (usesDesktopShell) {
      HardwareKeyboard.instance.removeHandler(_handleShortcut);
    }
    super.dispose();
  }

  void _openNativeSettings() {
    if (mounted && routeChainIsCurrent(context)) {
      unawaited(_selectSection(AppSection.settings));
    }
  }

  /// Cmd/Ctrl+1–4 select a section; Escape and Alt+Left leave a subpage.
  bool _handleShortcut(KeyEvent event) {
    if (event is! KeyDownEvent || !mounted || !routeChainIsCurrent(context)) {
      return false;
    }
    final keyboard = HardwareKeyboard.instance;
    final key = event.logicalKey;
    final mac = Theme.of(context).platform == TargetPlatform.macOS;
    final primary = mac
        ? keyboard.isMetaPressed && !keyboard.isControlPressed
        : keyboard.isControlPressed && !keyboard.isMetaPressed;
    if (mac &&
        primary &&
        key == LogicalKeyboardKey.comma &&
        !keyboard.isAltPressed &&
        !keyboard.isShiftPressed) {
      _openNativeSettings();
      return true;
    }
    final index = _sectionKeys.indexOf(key);
    if (index >= 0 &&
        primary &&
        !keyboard.isAltPressed &&
        !keyboard.isShiftPressed) {
      final sections = controller.availableSections;
      if (index >= sections.length) return false;
      unawaited(_selectSection(sections[index]));
      return true;
    }
    final back =
        key == LogicalKeyboardKey.escape &&
            !keyboard.isControlPressed &&
            !keyboard.isAltPressed &&
            !textInputHasFocus ||
        key == LogicalKeyboardKey.arrowLeft &&
            keyboard.isAltPressed &&
            !keyboard.isControlPressed &&
            !keyboard.isShiftPressed;
    return back && _leaveSubpage();
  }

  /// Pops the current section's subpage through its unsaved-changes guard.
  bool _leaveSubpage() {
    if (_changingSection || !routeChainIsCurrent(context)) return false;
    final section = controller.section;
    if (!_subpageOpen.contains(section)) return false;
    final sectionNavigator = _sectionNavigators[section]?.currentState;
    final navigator = sectionNavigator?.navigator;
    // A popup on the section navigator handles Escape itself.
    if (navigator == null || sectionNavigator!.popupOpen) return false;
    unawaited(navigator.maybePop());
    return true;
  }

  ValueChanged<bool> _onSubpageChanged(AppSection section) => (open) {
    if (!mounted) return;
    setState(() {
      if (open) {
        _subpageOpen.add(section);
      } else {
        _subpageOpen.remove(section);
      }
    });
  };

  void _openFromHome(HomeDestination page) {
    if (!mounted ||
        controller.section != AppSection.home ||
        !routeChainIsCurrent(context)) {
      return;
    }
    final section = switch (page) {
      HomeDestination.groups ||
      HomeDestination.diagnostics => AppSection.settings,
      HomeDestination.region || HomeDestination.chain => AppSection.proxy,
    };
    unawaited(_selectSection(section, homePage: page));
  }

  /// Back takes the user to the owning list, just like opening its row.
  bool _pushHomePage(AppSection section, HomeDestination page) {
    final target = _sectionNavigators[section]?.currentState;
    final stack = target?.navigator;
    if (target == null ||
        stack == null ||
        target.closing ||
        target.popupOpen ||
        stack.canPop()) {
      return false;
    }
    final Widget child;
    switch (page) {
      case HomeDestination.chain:
        final proxy = _proxySection.currentState;
        if (proxy == null) return false;
        unawaited(proxy.openChainProxy());
        return true;
      case HomeDestination.diagnostics:
        startStandardDiagnostics(controller);
        child = DiagnosticsScreen(controller: controller);
      case HomeDestination.groups:
        child = GroupRoutingScreen(controller: controller);
      case HomeDestination.region:
        child = ExitRegionScreen(controller: controller);
    }
    unawaited(
      stack.push<void>(
        MaterialPageRoute<void>(
          settings: RouteSettings(name: '/${section.name}/${page.name}'),
          builder: (_) => child,
        ),
      ),
    );
    return true;
  }

  Future<bool> _selectSection(
    AppSection section, {
    bool openAccounts = false,
    bool openSubscriptions = false,
    HomeDestination? homePage,
  }) async {
    // An explicit rail/keyboard action supersedes an unhandled launch request.
    controller.takeProfilesDestination();
    if (_changingSection) return false;
    // A repeated shortcut or tap must not recreate the current account page.
    if (openAccounts &&
        controller.section == AppSection.profiles &&
        _accountsRoute?.isCurrent == true) {
      return true;
    }
    _changingSection = true;
    final selectedController = controller;
    try {
      final navigator = _sectionNavigators[controller.section]?.currentState;
      if (navigator != null && !await navigator.closeSubpages()) {
        return false;
      }
      if (!mounted || controller != selectedController) return false;
      if (openSubscriptions) {
        controller.setProfilesTab(ProfilesTab.subscriptions);
      }
      controller.selectSection(section);
      if (homePage != null) {
        // Keep the navigation lock through lazy mounting. Never cover a
        // newer dialog or an editor that appeared during the frame.
        await WidgetsBinding.instance.endOfFrame;
        if (!mounted ||
            controller != selectedController ||
            controller.section != section ||
            !routeChainIsCurrent(context)) {
          return false;
        }
        return _pushHomePage(section, homePage);
      }
      if (openAccounts) {
        await WidgetsBinding.instance.endOfFrame;
        if (!mounted ||
            controller != selectedController ||
            controller.section != AppSection.profiles) {
          return false;
        }
        // Unknown startup capabilities must not discard an account shortcut.
        // Account management itself needs no scene support. A confirmed older
        // engine already renders Accounts at the root.
        if (controller.engineCapabilities?.connectionScenarios == false) {
          // Accounts replace the scene list in its tab; leave the
          // subscription tab so the shortcut actually shows them.
          controller.setProfilesTab(ProfilesTab.scenes);
          return true;
        }
        final profiles = _sectionNavigators[AppSection.profiles]?.currentState;
        if (profiles == null || !await profiles.closeSubpages()) return false;
        if (!mounted ||
            controller != selectedController ||
            controller.section != AppSection.profiles) {
          return false;
        }
        final navigator = profiles.navigator;
        if (navigator == null) return false;
        final route = MaterialPageRoute<void>(
          settings: const RouteSettings(name: '/profiles/accounts'),
          builder: (_) => AccountsPage(controller: selectedController),
        );
        _accountsRoute = route;
        unawaited(
          navigator.push<void>(route).whenComplete(() {
            if (_accountsRoute == route) _accountsRoute = null;
          }),
        );
      }
      return true;
    } finally {
      _changingSection = false;
      _nativeActionAvailabilityChanged();
    }
  }

  final _destinationKeys = <AppSection, GlobalKey<TooltipState>>{
    for (final section in AppSection.values) section: GlobalKey<TooltipState>(),
  };

  static const _icons = <AppSection, IconData>{
    AppSection.home: LucideIcons.house,
    AppSection.profiles: LucideIcons.layers3,
    AppSection.proxy: LucideIcons.waypoints,
    AppSection.settings: LucideIcons.settings,
  };

  KeyEventResult _handleNavigationKey(
    KeyEvent event, {
    required bool vertical,
  }) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent) {
      return KeyEventResult.ignored;
    }
    final previousKey = vertical
        ? LogicalKeyboardKey.arrowUp
        : LogicalKeyboardKey.arrowLeft;
    final nextKey = vertical
        ? LogicalKeyboardKey.arrowDown
        : LogicalKeyboardKey.arrowRight;
    final delta = switch (event.logicalKey) {
      final key when key == previousKey => -1,
      final key when key == nextKey => 1,
      _ => 0,
    };
    if (delta == 0) {
      return KeyEventResult.ignored;
    }
    final sections = controller.availableSections;
    final next =
        (sections.indexOf(controller.section) + delta + sections.length) %
        sections.length;
    final selected = sections[next];
    final selectedController = controller;
    final navigationFocus = FocusManager.instance.primaryFocus;
    unawaited(
      _selectSection(selected).then((changed) {
        if (changed) {
          // A section's first visit creates its Navigator, which can request
          // focus. Keep arrow-key navigation in the bar or rail after mounting.
          WidgetsBinding.instance.addPostFrameCallback((_) {
            if (!mounted ||
                controller != selectedController ||
                controller.section != selected) {
              return;
            }
            if (!vertical) {
              if (navigationFocus?.context?.mounted ?? false) {
                navigationFocus!.requestFocus();
              }
              return;
            }
            final destinationContext =
                _destinationKeys[selected]?.currentContext;
            if (destinationContext == null) return;
            final destinationFocus = Focus.of(destinationContext);
            destinationFocus.requestFocus();
            // Selection alone does not reveal a scrollable rail destination.
            unawaited(
              Scrollable.ensureVisible(
                destinationFocus.context ?? destinationContext,
              ),
            );
          });
        }
      }),
    );
    return KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) {
    return ControllerSelector<AppSection>(
      controller: controller,
      selector: (controller) => controller.section,
      builder: (context, section) {
        final sections = controller.availableSections;
        final strings = controller.strings;
        final labels = <String>[
          strings.get('nav_home'),
          strings.get('nav_profiles'),
          strings.get('nav_proxy'),
          strings.get('nav_settings'),
        ];
        final fullLabels = <String>[
          strings.get('home'),
          strings.get('profiles'),
          strings.get('proxy'),
          strings.get('settings'),
        ];
        final desktop = usesDesktopShell;
        final home = HomeScreen(
          key: const ValueKey<String>('home-page'),
          controller: controller,
          onOpenChainProxy: () => _openFromHome(HomeDestination.chain),
          onOpenDiagnostics: () => _openFromHome(HomeDestination.diagnostics),
        );
        final pages = <Widget>[
          if (desktop)
            DesktopHomeNavigation(onOpen: _openFromHome, child: home)
          else
            home,
          SectionNavigator(
            key: _sectionNavigators[AppSection.profiles],
            active: section == AppSection.profiles,
            rootName: '/profiles',
            onSubpageChanged: _onSubpageChanged(AppSection.profiles),
            onInteractionChanged: _nativeActionAvailabilityChanged,
            builder: (context) => ProfilesScreen(
              controller: controller,
              gateObservation: true,
              onOpenAccounts: controller.openAccounts,
            ),
          ),
          ProxySection(
            key: _proxySection,
            navigatorKey: _sectionNavigators[AppSection.proxy]!,
            controller: controller,
            active: section == AppSection.proxy,
            onSubpageChanged: _onSubpageChanged(AppSection.proxy),
            onInteractionChanged: _nativeActionAvailabilityChanged,
          ),
          SectionNavigator(
            key: _sectionNavigators[AppSection.settings],
            active: section == AppSection.settings,
            rootName: '/settings',
            onSubpageChanged: _onSubpageChanged(AppSection.settings),
            onInteractionChanged: _nativeActionAvailabilityChanged,
            builder: (context) =>
                ControllerSelector<
                  ({
                    ThemePreference theme,
                    LocalePreference locale,
                    bool startOnBoot,
                    bool closeToTray,
                    bool trayAvailable,
                    bool hideFromRecents,
                    bool hideFromRecentsKnown,
                    bool hideFromRecentsBusy,
                    bool recentsSettingsError,
                    bool tunnelOutputSupported,
                    bool networkQualitySupported,
                    bool updateChecksEnabled,
                    UpdateCheckResult? updateResult,
                    UpdateOperationPhase updatePhase,
                    int updateDownloadedBytes,
                    int updateTotalBytes,
                    String? updateError,
                    String? downloadedUpdatePath,
                    bool busy,
                    String? error,
                    String? notice,
                    UsqueProfile profile,
                  })
                >(
                  key: const ValueKey<String>('settings-controller-selector'),
                  controller: controller,
                  active: (controller) =>
                      controller.section == AppSection.settings,
                  selector: (controller) => (
                    theme: controller.themePreference,
                    locale: controller.localePreference,
                    startOnBoot: controller.startOnBoot,
                    closeToTray: controller.closeToTray,
                    trayAvailable: controller.trayAvailable,
                    hideFromRecents: controller.hideFromRecents,
                    hideFromRecentsKnown: controller.hideFromRecentsKnown,
                    hideFromRecentsBusy: controller.hideFromRecentsBusy,
                    recentsSettingsError: controller.recentsSettingsError,
                    tunnelOutputSupported: controller.tunnelOutputSupported,
                    networkQualitySupported:
                        controller.engineCapabilities?.networkQuality ?? false,
                    updateChecksEnabled: controller.updateChecksEnabled,
                    updateResult: controller.updateResult,
                    updatePhase: controller.updatePhase,
                    updateDownloadedBytes: controller.updateDownloadedBytes,
                    updateTotalBytes: controller.updateTotalBytes,
                    updateError: controller.updateError,
                    downloadedUpdatePath: controller.downloadedUpdatePath,
                    busy: controller.busy,
                    error: controller.lastError,
                    notice: controller.lastNotice,
                    profile: controller.activeProfile,
                  ),
                  builder: (context, _) =>
                      SettingsScreen(controller: controller),
                ),
          ),
        ];
        final selected = sections
            .indexOf(section)
            .clamp(0, sections.length - 1);

        return LayoutBuilder(
          builder: (context, constraints) {
            final narrow = constraints.maxWidth < ShellScreen.railBreakpoint;
            final iconsOnly = desktop && narrow;
            final useRail = desktop || !narrow;
            final extended =
                constraints.maxWidth >= ShellScreen.extendedBreakpoint;
            final tv = TvInputScope.enabled(context);
            Widget destinationIcon(int index) {
              final icon = Icon(_icons[sections[index]]);
              return tv ? TvRailIcon(icon) : icon;
            }

            Widget rail(ValueChanged<int> onSelected) => NavigationRail(
              extended: extended,
              scrollable: true,
              minWidth: iconsOnly ? _iconRailWidth : _railMinWidth,
              minExtendedWidth: _railMinExtendedWidth,
              selectedIndex: selected,
              onDestinationSelected: onSelected,
              labelType: extended || iconsOnly
                  ? NavigationRailLabelType.none
                  : NavigationRailLabelType.all,
              leading: iconsOnly
                  ? const SizedBox(height: 12)
                  : _RailLeading(extended: extended),
              destinations: List<NavigationRailDestination>.generate(
                labels.length,
                (index) => NavigationRailDestination(
                  // Icon-only navigation hides the label in a non-focusable
                  // subtree. Restore arrow-key focus from the visible icon.
                  icon: Tooltip(
                    key: desktop ? _destinationKeys[sections[index]] : null,
                    message: fullLabels[index],
                    excludeFromSemantics: true,
                    child: destinationIcon(index),
                  ),
                  label: Tooltip(
                    key: desktop ? null : _destinationKeys[sections[index]],
                    message: fullLabels[index],
                    excludeFromSemantics: true,
                    child: Text(iconsOnly ? fullLabels[index] : labels[index]),
                  ),
                  padding: iconsOnly
                      ? const EdgeInsets.symmetric(vertical: 4)
                      : _destinationPadding,
                ),
              ),
            );

            if (tv) {
              return Scaffold(
                body: SafeArea(
                  bottom: false,
                  child: TvShellNavigation(
                    selected: selected,
                    count: sections.length,
                    destination: (index) => Focus.of(
                      _destinationKeys[sections[index]]!.currentContext!,
                      createDependency: false,
                    ),
                    railBuilder: rail,
                    onSelect: (index) => _selectSection(sections[index]),
                    atRoot: () =>
                        !_changingSection &&
                        !_subpageOpen.contains(section) &&
                        !(_sectionNavigators[section]
                                ?.currentState
                                ?.popupOpen ??
                            false),
                    child: AnimatedIndexStack(
                      index: selected,
                      duration: Duration.zero,
                      children: pages,
                    ),
                  ),
                ),
              );
            }
            final scaffold = Scaffold(
              body: SafeArea(
                bottom: false,
                child: Row(
                  children: <Widget>[
                    if (useRail) ...<Widget>[
                      Focus(
                        canRequestFocus: false,
                        onKeyEvent: (_, event) =>
                            _handleNavigationKey(event, vertical: true),
                        child: rail(
                          (index) => unawaited(_selectSection(sections[index])),
                        ),
                      ),
                      VerticalDivider(
                        width: 1,
                        thickness: 1,
                        color: UsqueTokens.of(context).hairline,
                      ),
                    ],
                    Expanded(
                      key: const ValueKey('shell-content'),
                      child: AnimatedIndexStack(
                        index: selected,
                        children: pages,
                      ),
                    ),
                  ],
                ),
              ),
              bottomNavigationBar: useRail || _subpageOpen.contains(section)
                  ? null
                  : DecoratedBox(
                      decoration: BoxDecoration(
                        border: Border(
                          top: BorderSide(
                            color: UsqueTokens.of(context).hairline,
                          ),
                        ),
                      ),
                      child: SafeArea(
                        top: false,
                        child: Focus(
                          canRequestFocus: false,
                          onKeyEvent: (_, event) =>
                              _handleNavigationKey(event, vertical: false),
                          child: NavigationBar(
                            labelTextStyle: WidgetStateProperty.resolveWith(
                              (states) => _fitNavigationLabels(
                                context,
                                labels,
                                Theme.of(context)
                                    .navigationBarTheme
                                    .labelTextStyle
                                    ?.resolve(states),
                                (constraints.maxWidth -
                                            MediaQuery.paddingOf(
                                              context,
                                            ).horizontal) /
                                        labels.length -
                                    2,
                              ),
                            ),
                            selectedIndex: selected,
                            onDestinationSelected: (index) =>
                                unawaited(_selectSection(sections[index])),
                            destinations: List<NavigationDestination>.generate(
                              labels.length,
                              (index) => NavigationDestination(
                                icon: Icon(_icons[sections[index]]),
                                selectedIcon: Icon(_icons[sections[index]]),
                                label: labels[index],
                                tooltip: fullLabels[index],
                              ),
                            ),
                          ),
                        ),
                      ),
                    ),
            );
            if (!desktop) return scaffold;
            return Listener(
              behavior: HitTestBehavior.translucent,
              onPointerDown: (event) {
                if (event.buttons & kBackMouseButton != 0) _leaveSubpage();
              },
              child: scaffold,
            );
          },
        );
      },
    );
  }
}

/// Top of the rail: the brand aligned with destination icons when the rail is
/// extended. Theme is chosen in Settings, so the compact rail only keeps the
/// spacing above its first destination.
class _RailLeading extends StatelessWidget {
  const _RailLeading({required this.extended});

  final bool extended;

  @override
  Widget build(BuildContext context) {
    if (!extended) {
      return const SizedBox(width: _railMinWidth, height: 28);
    }

    return Padding(
      padding: EdgeInsets.fromLTRB(
        _destinationPadding.left,
        _railBrandTop,
        _destinationPadding.right,
        18,
      ),
      child: SizedBox(
        width: _railMinExtendedWidth,
        child: Row(
          children: <Widget>[
            SizedBox(
              width: _railMinWidth,
              child: Center(child: const UsqueLogo(size: _railLogoSize)),
            ),
            Expanded(
              child: Text(
                'Usque',
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: Theme.of(context).textTheme.titleLarge,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
