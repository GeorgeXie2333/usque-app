import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/chain_strings.dart';
import '../core/usque_motion.dart';
import '../core/usque_theme.dart';
import '../models/app_models.dart';
import '../models/network_settings.dart';
import '../state/app_controller.dart';
import 'chain_exit_summary.dart';
import 'chain_source_picker.dart';
import 'common.dart';
import 'controller_selector.dart';
import 'exit_region.dart';

/// Desktop shortcuts to the confirmed network configuration.
///
/// These switches express the saved preference, never an inferred runtime
/// state. Each save starts from the latest confirmed profile and patches only
/// its own field, so drafts held by another settings page remain untouched.
class HomeDesktopControls extends StatefulWidget {
  const HomeDesktopControls({
    required this.controller,
    required this.onOpenChainProxy,
    super.key,
  });

  final AppController controller;
  final VoidCallback onOpenChainProxy;

  @override
  State<HomeDesktopControls> createState() => _HomeDesktopControlsState();
}

typedef _ControlsView = ({
  String catalogId,
  bool locked,
  bool tunnel,
  bool tunnelSupported,
  bool systemProxySupported,
  bool http,
  bool systemProxy,
  bool chainEnabled,
  bool regionEnabled,
  String? failure,
  bool unconfirmed,
  bool reconnect,
});

class _HomeDesktopControlsState extends State<HomeDesktopControls> {
  bool _saving = false;
  String? _saveFailure;
  NetworkSettingsState? _fallbackSettingsState;

  @override
  void initState() {
    super.initState();
    widget.controller.addListener(_clearConfirmedFallback);
  }

  @override
  void didUpdateWidget(covariant HomeDesktopControls oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.controller != widget.controller) {
      oldWidget.controller.removeListener(_clearConfirmedFallback);
      widget.controller.addListener(_clearConfirmedFallback);
      _saveFailure = null;
      _fallbackSettingsState = null;
    }
  }

  @override
  void dispose() {
    widget.controller.removeListener(_clearConfirmedFallback);
    super.dispose();
  }

  void _clearConfirmedFallback() {
    if (_saveFailure == null || !mounted) return;
    final settings = widget.controller.networkSettings.state;
    final newOperation =
        settings?.operationId != _fallbackSettingsState?.operationId ||
        settings?.sourceEpoch != _fallbackSettingsState?.sourceEpoch;
    if (settings?.persisted == true &&
        settings?.operationId != null &&
        newOperation) {
      setState(() {
        _saveFailure = null;
        _fallbackSettingsState = null;
      });
    }
  }

  bool _locked(AppController app) => app.networkShortcutsLocked;

  _ControlsView _view(AppController app) {
    final profile = app.activeProfile;
    final settings = app.networkSettings;
    final state = settings.state;
    final failed = settings.state?.status == NetworkSettingsApplyStatus.failed;
    final unknown =
        settings.unconfirmed ||
        settings.state?.operationId != null &&
            settings.state?.status == NetworkSettingsApplyStatus.unknown;
    final deferredFailure =
        app.snapshot.isConnected &&
        state?.operationId != null &&
        state?.persisted == true &&
        state?.status == NetworkSettingsApplyStatus.deferred &&
        state?.errorCode != null;
    return (
      catalogId: app.strings.catalogId,
      locked: _locked(app),
      tunnel: profile.frontends.tunnel,
      tunnelSupported: app.tunnelOutputSupported,
      systemProxySupported: app.systemProxyOutputSupported,
      http: profile.frontends.http,
      systemProxy: profile.proxy.systemProxy,
      chainEnabled: profile.chainEnabled,
      regionEnabled: profile.regionEnabled,
      failure:
          failed || unknown || deferredFailure || settings.saveError != null
          ? app.networkSettingsMessage
          : null,
      unconfirmed: settings.canRefresh,
      reconnect: app.networkSettingsCanReconnect,
    );
  }

  Future<void> _save(UsqueProfile profile, List<String> fields) async {
    final app = widget.controller;
    if (_saving || _locked(app)) return;
    final previousError = app.lastError;
    setState(() {
      _saving = true;
      _saveFailure = null;
      _fallbackSettingsState = null;
    });
    try {
      final confirmed = await app.saveNetwork(profile, changedFields: fields);
      if (!mounted) return;
      if (!confirmed) {
        setState(() {
          // Authoritative failures already rebuild through the selector. Do
          // not retain a duplicate that could outlive a later settings save.
          _saveFailure = _view(app).failure != null
              ? null
              : (app.lastError != previousError ? app.lastError : null) ??
                    app.strings.get('settings_save_failed');
          _fallbackSettingsState = app.networkSettings.state;
        });
      }
    } on Object {
      if (mounted) {
        setState(() {
          _saveFailure = _view(app).failure != null
              ? null
              : app.strings.get('settings_unknown');
          _fallbackSettingsState = app.networkSettings.state;
        });
      }
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  void _tunnel(bool enabled) {
    final profile = widget.controller.activeProfile;
    if (profile.frontends.tunnel == enabled) return;
    unawaited(
      _save(
        profile.copyWith(
          frontends: profile.frontends.copyWith(tunnel: enabled),
        ),
        const ['frontends.tunnel'],
      ),
    );
  }

  void _systemProxy(bool enabled) {
    final profile = widget.controller.activeProfile;
    if (profile.proxy.systemProxy == enabled ||
        enabled && !profile.frontends.http) {
      return;
    }
    unawaited(
      _save(
        profile.copyWith(proxy: profile.proxy.copyWith(systemProxy: enabled)),
        const ['proxy.system_proxy'],
      ),
    );
  }

  void _chain(bool enabled) {
    final app = widget.controller;
    if (_saving || _locked(app)) return;
    final profile = app.activeProfile;
    if (profile.chainEnabled == enabled) return;
    final source = profile.chainSource;
    final exit = profile.chainExit;
    final selected = source == ChainSource.vpnGate
        ? profile.vpnGate.hasSelection
        : exit?.profileId?.isNotEmpty == true &&
              exit?.revision?.isNotEmpty == true;
    if (enabled &&
        (!selected ||
            !ChainSourcePicker.available(app.engineCapabilities, source))) {
      widget.onOpenChainProxy();
      return;
    }
    if (enabled && profile.regionEnabled) {
      // The engine rejects a chain beside an active WARP exit region. Offer
      // the same explicit switch as the chain editor; the region is kept.
      unawaited(_chainReplacingRegion(profile));
      return;
    }
    if (source == ChainSource.vpnGate) {
      // Keep both the legacy selection and a modern VPN Gate chain in sync.
      // No new node is selected or prepared by this shortcut.
      unawaited(
        _save(
          profile.copyWith(
            vpnGate: profile.vpnGate.copyWith(enabled: enabled),
            chainExit: exit?.copyWith(enabled: enabled),
          ),
          ['vpn_gate', if (exit != null) 'chain_exit'],
        ),
      );
    } else if (exit != null) {
      unawaited(
        _save(
          profile.copyWith(chainExit: exit.copyWith(enabled: enabled)),
          const ['chain_exit'],
        ),
      );
    }
  }

  Future<void> _chainReplacingRegion(UsqueProfile profile) async {
    final app = widget.controller;
    final intent = app.connectionIntent;
    if (!await confirmExitChange(
          context,
          app.strings,
          app.strings.get('region_disable'),
        ) ||
        !mounted ||
        !sameExitInputs(app.activeProfile, profile) ||
        app.connectionIntent != intent ||
        _locked(app)) {
      return;
    }
    final region = profile.exitRegion!.withEnabled(false);
    final exit = profile.chainExit;
    if (profile.chainSource == ChainSource.vpnGate) {
      await _save(
        profile.copyWith(
          exitRegion: region,
          vpnGate: profile.vpnGate.copyWith(enabled: true),
          chainExit: exit?.copyWith(enabled: true),
        ),
        ['exit_region', 'vpn_gate', if (exit != null) 'chain_exit'],
      );
    } else if (exit != null) {
      await _save(
        profile.copyWith(
          exitRegion: region,
          chainExit: exit.copyWith(enabled: true),
        ),
        const ['exit_region', 'chain_exit'],
      );
    }
  }

  Future<void> _refresh() async {
    if (_saving) return;
    setState(() {
      _saving = true;
      _saveFailure = null;
    });
    try {
      await widget.controller.networkSettings.refresh(requireRuntime: true);
    } finally {
      if (mounted) setState(() => _saving = false);
    }
  }

  @override
  Widget build(BuildContext context) => ControllerSelector<_ControlsView>(
    controller: widget.controller,
    selector: _view,
    builder: (context, view) {
      final strings = widget.controller.strings;
      final enabled = !_saving && !view.locked;
      final failure = view.failure ?? _saveFailure;
      final desktop =
          defaultTargetPlatform == TargetPlatform.windows ||
          defaultTargetPlatform == TargetPlatform.linux ||
          defaultTargetPlatform == TargetPlatform.macOS;
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          ContentList(
            children: [
              _OutputControl(
                title: strings.tunnelOutputLabel(Theme.of(context).platform),
                icon: LucideIcons.ethernetPort,
                details: Text(
                  strings.get(
                    view.tunnelSupported
                        ? 'home_tun_hint'
                        : defaultTargetPlatform == TargetPlatform.macOS
                        ? 'macos_output_unavailable'
                        : 'linux_output_unavailable',
                  ),
                ),
                switchKey: const ValueKey('home-tun-switch'),
                value: view.tunnel,
                onChanged: enabled && (view.tunnelSupported || view.tunnel)
                    ? _tunnel
                    : null,
              ),
              if (desktop)
                _OutputControl(
                  title: strings.get('home_system_proxy'),
                  icon: LucideIcons.monitorCog,
                  details: Text(
                    strings.get(
                      !view.systemProxySupported
                          ? defaultTargetPlatform == TargetPlatform.macOS
                                ? 'macos_proxy_unavailable'
                                : 'linux_proxy_unavailable'
                          : !view.http && !view.systemProxy
                          ? 'home_system_proxy_requires_http'
                          : 'home_system_proxy_hint',
                    ),
                  ),
                  switchKey: const ValueKey('home-system-proxy-switch'),
                  value: view.systemProxy,
                  onChanged:
                      enabled &&
                          (view.systemProxySupported || view.systemProxy) &&
                          (view.http || view.systemProxy)
                      ? _systemProxy
                      : null,
                ),
              _OutputControl(
                title: strings.chain('title'),
                icon: LucideIcons.link,
                openKey: const ValueKey('home-chain-proxy-settings'),
                onOpen: _saving ? null : widget.onOpenChainProxy,
                details: view.regionEnabled && !view.chainEnabled
                    ? Text(
                        strings.get('region_chain_hint'),
                        key: const ValueKey('home-chain-region-hint'),
                      )
                    : _ChainDetails(controller: widget.controller),
                switchKey: const ValueKey('home-chain-proxy-switch'),
                value: view.chainEnabled,
                onChanged: enabled ? _chain : null,
              ),
            ],
          ),
          if (failure != null)
            Padding(
              padding: const EdgeInsetsDirectional.only(
                start: _OutputControl.textIndent,
                top: UsqueSpace.xs,
                bottom: UsqueSpace.xs,
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Semantics(
                    liveRegion: true,
                    child: Text(
                      failure,
                      key: const ValueKey('home-controls-error'),
                      style: Theme.of(context).textTheme.bodyMedium?.copyWith(
                        color: Theme.of(context).colorScheme.error,
                      ),
                    ),
                  ),
                  if (view.unconfirmed)
                    TextButton(
                      key: const ValueKey('home-controls-refresh'),
                      onPressed: _saving ? null : () => unawaited(_refresh()),
                      style: TextButton.styleFrom(padding: EdgeInsets.zero),
                      child: Text(strings.get('settings_refresh')),
                    )
                  else if (view.reconnect)
                    TextButton(
                      key: const ValueKey('home-controls-reconnect'),
                      onPressed: enabled ? widget.controller.retry : null,
                      style: TextButton.styleFrom(padding: EdgeInsets.zero),
                      child: Text(strings.get('settings_reconnect')),
                    ),
                ],
              ),
            ),
        ],
      );
    },
  );
}

/// The chain proxy's source and choice under its title, with its status when
/// a session can report one. A switched-off chain lets the switch speak.
class _ChainDetails extends StatelessWidget {
  const _ChainDetails({required this.controller});
  final AppController controller;

  @override
  Widget build(BuildContext context) => ChainExitSummaryBuilder(
    controller: controller,
    section: AppSection.home,
    builder: (context, view) {
      final strings = controller.strings;
      final theme = Theme.of(context);
      if (!view.enabled && !view.live && view.selection == null) {
        return Text(strings.chain('subtitle'));
      }
      final label = view.enabled || view.live
          ? view.homeStatusLabel(strings)
          : null;
      return Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          ChainSelectionText(
            view,
            strings: strings,
            key: const ValueKey('home-chain-selection'),
          ),
          if (label != null) ...[
            const SizedBox(height: 2),
            Semantics(
              liveRegion: true,
              child: Text(
                label,
                key: const ValueKey('home-chain-status'),
                style: theme.textTheme.bodySmall?.copyWith(
                  color: statusToneColor(context, view.tone),
                ),
              ),
            ),
          ],
        ],
      );
    },
  );
}

/// One output row: an icon tile that lights with the switch, the title and a
/// muted line in one text column, and the switch centred on the whole row.
class _OutputControl extends StatelessWidget {
  const _OutputControl({
    required this.title,
    required this.icon,
    required this.details,
    required this.switchKey,
    required this.value,
    required this.onChanged,
    this.onOpen,
    this.openKey,
  });

  /// Icon tile (36) plus its gap (14): where titles and their details start.
  static const double textIndent = 50;

  final String title;
  final IconData icon;
  final Widget details;
  final Key switchKey;
  final bool value;
  final ValueChanged<bool>? onChanged;
  final VoidCallback? onOpen;
  final Key? openKey;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final tokens = UsqueTokens.of(context);
    final muted = theme.colorScheme.onSurfaceVariant;
    final lit = value;
    final label = Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        ExcludeSemantics(
          child: AnimatedContainer(
            duration: UsqueMotion.of(context, UsqueMotion.base),
            curve: UsqueMotion.standard,
            width: 36,
            height: 36,
            decoration: BoxDecoration(
              color: lit
                  ? theme.colorScheme.primary.withValues(alpha: tokens.tint)
                  : theme.colorScheme.surfaceContainerHigh,
              borderRadius: BorderRadius.circular(UsqueRadii.chip),
            ),
            child: Icon(
              icon,
              size: 18,
              color: lit ? theme.colorScheme.primary : muted,
            ),
          ),
        ),
        const SizedBox(width: 14),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              Row(
                children: [
                  Flexible(
                    child: Text(
                      title,
                      style: theme.textTheme.titleSmall?.copyWith(
                        color: theme.colorScheme.onSurface,
                      ),
                    ),
                  ),
                  if (onOpen != null) ...[
                    const SizedBox(width: 2),
                    Icon(
                      LucideIcons.chevronRightDir,
                      size: 16,
                      color: theme.colorScheme.onSurface,
                    ),
                  ],
                ],
              ),
              const SizedBox(height: 2),
              DefaultTextStyle.merge(
                style: theme.textTheme.bodySmall?.copyWith(color: muted),
                child: details,
              ),
            ],
          ),
        ),
      ],
    );
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 10),
      child: Row(
        children: [
          Expanded(
            child: onOpen == null
                ? label
                : TextButton(
                    key: openKey,
                    onPressed: onOpen,
                    style: TextButton.styleFrom(
                      padding: EdgeInsets.zero,
                      alignment: AlignmentDirectional.centerStart,
                      foregroundColor: theme.colorScheme.onSurface,
                      shape: RoundedRectangleBorder(
                        borderRadius: BorderRadius.circular(UsqueRadii.chip),
                      ),
                    ),
                    child: label,
                  ),
          ),
          const SizedBox(width: UsqueSpace.s),
          Semantics(
            label: title,
            child: Switch(key: switchKey, value: value, onChanged: onChanged),
          ),
        ],
      ),
    );
  }
}
