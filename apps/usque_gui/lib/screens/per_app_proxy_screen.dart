import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/user_facing_errors.dart';
import '../core/usque_theme.dart';
import '../models/app_models.dart';
import '../state/app_controller.dart';
import '../widgets/common.dart';
import '../widgets/tv_text_input.dart';

class PerAppProxyScreen extends StatefulWidget {
  const PerAppProxyScreen({required this.controller, super.key});

  final AppController controller;

  @override
  State<PerAppProxyScreen> createState() => _PerAppProxyScreenState();
}

class _PerAppProxyScreenState extends State<PerAppProxyScreen> {
  final TextEditingController _search = TextEditingController();
  final TextEditingController _customPath = TextEditingController();
  // Each mode edits its own draft; switching modes never moves a selection.
  final Set<String> _included = <String>{};
  final Set<String> _bypassed = <String>{};
  final Map<String, Uint8List?> _icons = <String, Uint8List?>{};
  List<InstalledAppInfo> _apps = const <InstalledAppInfo>[];
  PerAppMode _mode = PerAppMode.off;
  bool _showSystem = false;
  bool _loading = true;
  String? _loadError;
  bool _saving = false;
  String? _saveError;

  bool get _isAndroid => defaultTargetPlatform == TargetPlatform.android;

  @override
  void initState() {
    super.initState();
    final current = widget.controller.perAppProxy;
    _mode = current.mode;
    _included.addAll(current.packageNames);
    _bypassed.addAll(current.bypassPackageNames);
    _loadApps();
  }

  @override
  void dispose() {
    _search.dispose();
    _customPath.dispose();
    super.dispose();
  }

  Future<void> _loadApps() async {
    try {
      final apps = await widget.controller.listInstalledApps();
      if (!mounted) return;
      setState(() {
        _apps = apps;
        _loading = false;
      });
      if (_isAndroid) {
        for (final app in apps) {
          unawaited(_loadIcon(app.packageName));
        }
      }
    } on Object catch (error) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _loadError = userFacingError(widget.controller.strings, error);
      });
    }
  }

  Future<void> _loadIcon(String packageName) async {
    final bytes = await widget.controller.getAppIcon(packageName);
    if (!mounted || bytes == null) return;
    setState(() => _icons[packageName] = bytes);
  }

  List<InstalledAppInfo> get _visible {
    final query = _search.text.trim().toLowerCase();
    final known = <String>{for (final app in _apps) app.packageName};
    final customEntries = <InstalledAppInfo>[
      if (!_isAndroid)
        for (final path in _selected)
          if (!known.contains(path))
            InstalledAppInfo(
              packageName: path,
              label: _basenameOf(path),
              isSystem: false,
              hasInternet: true,
            ),
    ]..sort((a, b) => a.label.toLowerCase().compareTo(b.label.toLowerCase()));
    return <InstalledAppInfo>[...customEntries, ..._apps]
        .where((app) {
          if (!app.hasInternet) return false;
          if (!_showSystem && app.isSystem) return false;
          if (query.isEmpty) return true;
          return app.label.toLowerCase().contains(query) ||
              app.packageName.toLowerCase().contains(query);
        })
        .toList(growable: false);
  }

  static String _basenameOf(String path) {
    final parts = path
        .split(RegExp(r'[/\\]'))
        .where((part) => part.isNotEmpty)
        .toList();
    return parts.isEmpty ? path : parts.last;
  }

  bool get _enabled => _mode != PerAppMode.off;

  /// The draft the selected mode edits; OFF edits no list.
  Set<String> get _selected =>
      _mode == PerAppMode.exclude ? _bypassed : _included;

  bool get _canSave {
    if (!_enabled) return true;
    return PerAppProxySettings.sanitizePackages(
      _selected,
      desktopPaths: !_isAndroid,
    ).isNotEmpty;
  }

  String _modeHelp(PerAppMode mode) =>
      widget.controller.strings.get(switch (mode) {
        PerAppMode.off => 'per_app_proxy_off',
        PerAppMode.include => 'per_app_proxy_help',
        PerAppMode.exclude => 'per_app_bypass_help',
      });

  void _addCustomDesktopPath() {
    final candidate = _customPath.text.trim();
    if (!PerAppProxySettings.isValidDesktopPath(candidate)) {
      setState(() {
        _saveError = widget.controller.strings.get('error_generic');
      });
      return;
    }
    setState(() {
      _selected.add(candidate);
      _customPath.clear();
      _saveError = null;
    });
  }

  Future<void> _save() async {
    if (_saving) return;
    final desktopPaths = !_isAndroid;
    final next = PerAppProxySettings(
      mode: _mode,
      packageNames: PerAppProxySettings.sanitizePackages(
        _included,
        desktopPaths: desktopPaths,
      ),
      bypassPackageNames: PerAppProxySettings.sanitizePackages(
        _bypassed,
        desktopPaths: desktopPaths,
      ),
    );
    if (next.validationError(desktopPaths: desktopPaths) != null) {
      return;
    }
    setState(() {
      _saving = true;
      _saveError = null;
    });
    final result = await widget.controller.setPerAppProxy(next);
    if (!mounted) return;
    setState(() {
      _saving = false;
      _saveError = result.error;
    });
    if (result.saved) {
      ScaffoldMessenger.of(context).showSnackBar(
        SnackBar(content: Text(widget.controller.strings.get('saved'))),
      );
    }
    if (result.saved && Navigator.of(context).canPop()) {
      Navigator.of(context).pop();
    }
  }

  @override
  Widget build(BuildContext context) {
    final strings = widget.controller.strings;
    final visible = _visible;
    return SubPage(
      contentWidth: 880,
      title: strings.get('per_app_proxy'),
      subtitle: _modeHelp(_mode),
      backLabel: strings.get('back'),
      actions: <Widget>[
        FilledButton.icon(
          onPressed: _canSave && !_saving ? _save : null,
          icon: const Icon(LucideIcons.save),
          label: Text(strings.get('save')),
        ),
      ],
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          BannerSlot(
            child: _saveError == null
                ? null
                : WarningBanner(
                    title: strings.get('error_generic'),
                    message: _saveError!,
                    danger: true,
                  ),
          ),
          BannerSlot(
            child: widget.controller.activeProfile.frontends.tunnel
                ? null
                : WarningBanner(
                    title: strings.get('per_app_proxy'),
                    message: strings.get('per_app_proxy_tunnel_hint'),
                  ),
          ),
          BannerSlot(
            child: _mode == PerAppMode.exclude
                ? WarningBanner(
                    title: strings.get('per_app_bypass_enable'),
                    message: strings.get('per_app_bypass_scope'),
                  )
                : null,
          ),
          if (_isAndroid)
            BannerSlot(
              child: _enabled
                  ? WarningBanner(
                      title: strings.get('lockdown'),
                      message: strings.get(
                        _mode == PerAppMode.exclude
                            ? 'per_app_bypass_lockdown_help'
                            : 'per_app_proxy_lockdown_help',
                      ),
                    )
                  : null,
            ),
          PanelStack(
            children: <Widget>[
              // Rows and fields use the shared row inset, so they line up
              // with Settings, which opens this page.
              ContentSection(
                padding: RowInsets.tile,
                child: RowTileTheme(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: <Widget>[
                      Padding(
                        padding: const EdgeInsets.symmetric(vertical: 8),
                        child: _modeSelector(context),
                      ),
                      if (_enabled) ...<Widget>[
                        const SizedBox(height: 8),
                        tvTextField(
                          controller: _search,
                          decoration: InputDecoration(
                            labelText: strings.get('per_app_search'),
                            prefixIcon: const Icon(LucideIcons.search),
                          ),
                          onChanged: (_) => setState(() {}),
                        ),
                        if (!_isAndroid) ...<Widget>[
                          const SizedBox(height: 8),
                          Row(
                            children: <Widget>[
                              Expanded(
                                child: tvTextField(
                                  key: const ValueKey('per-app-add-path-input'),
                                  controller: _customPath,
                                  enabled: !_saving,
                                  decoration: InputDecoration(
                                    hintText:
                                        defaultTargetPlatform ==
                                            TargetPlatform.windows
                                        ? r'C:\Program Files\App\app.exe'
                                        : defaultTargetPlatform ==
                                              TargetPlatform.macOS
                                        ? '/Applications/App.app'
                                        : '/usr/bin/app',
                                    prefixIcon: const Icon(
                                      LucideIcons.folderPlus,
                                    ),
                                  ),
                                  onSubmitted: (_) => _addCustomDesktopPath(),
                                ),
                              ),
                              const SizedBox(width: 8),
                              FilledButton.tonalIcon(
                                key: const ValueKey('per-app-add-path-button'),
                                onPressed: _saving
                                    ? null
                                    : _addCustomDesktopPath,
                                icon: const Icon(LucideIcons.plus),
                                label: Text(strings.get('routing_add')),
                              ),
                            ],
                          ),
                        ],
                        SwitchListTile(
                          contentPadding: EdgeInsets.zero,
                          title: Text(strings.get('per_app_show_system')),
                          value: _showSystem,
                          onChanged: (value) =>
                              setState(() => _showSystem = value),
                        ),
                        const SizedBox(height: 4),
                        Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: <Widget>[
                            Text(
                              strings
                                  .get('per_app_selected_count')
                                  .replaceAll('{count}', '${_selected.length}'),
                              style: Theme.of(context).textTheme.bodyMedium
                                  ?.copyWith(
                                    color: Theme.of(
                                      context,
                                    ).colorScheme.onSurfaceVariant,
                                  ),
                            ),
                            const SizedBox(height: 8),
                            Wrap(
                              spacing: 8,
                              children: <Widget>[
                                TextButton(
                                  onPressed: visible.isEmpty || _saving
                                      ? null
                                      : () => setState(() {
                                          _selected.addAll(
                                            visible.map(
                                              (app) => app.packageName,
                                            ),
                                          );
                                        }),
                                  child: Text(
                                    strings.get('per_app_select_visible'),
                                  ),
                                ),
                                TextButton(
                                  onPressed: visible.isEmpty || _saving
                                      ? null
                                      : () => setState(() {
                                          _selected.removeAll(
                                            visible.map(
                                              (app) => app.packageName,
                                            ),
                                          );
                                        }),
                                  child: Text(
                                    strings.get('per_app_clear_visible'),
                                  ),
                                ),
                              ],
                            ),
                          ],
                        ),
                        BannerSlot(
                          spacing: 0,
                          child: !_canSave
                              ? Padding(
                                  padding: const EdgeInsets.only(top: 12),
                                  child: WarningBanner(
                                    title: strings.get('per_app_proxy'),
                                    message: strings.get('per_app_need_one'),
                                    danger: true,
                                  ),
                                )
                              : null,
                        ),
                      ],
                    ],
                  ),
                ),
              ),
              if (_enabled)
                ContentSection(
                  padding: EdgeInsets.zero,
                  child: _buildAppList(context, visible),
                ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _modeSelector(BuildContext context) {
    final strings = widget.controller.strings;
    return LayoutBuilder(
      builder: (context, constraints) => SegmentedButton<PerAppMode>(
        key: const ValueKey('per-app-mode'),
        direction:
            constraints.maxWidth < 560 ||
                MediaQuery.textScalerOf(context).scale(1) > 1.3
            ? Axis.vertical
            : Axis.horizontal,
        segments: <ButtonSegment<PerAppMode>>[
          ButtonSegment(
            value: PerAppMode.off,
            label: Text(strings.get('per_app_proxy_off')),
          ),
          ButtonSegment(
            value: PerAppMode.include,
            label: Text(strings.get('per_app_proxy_enable')),
          ),
          ButtonSegment(
            value: PerAppMode.exclude,
            label: Text(strings.get('per_app_bypass_enable')),
          ),
        ],
        selected: <PerAppMode>{_mode},
        onSelectionChanged: _saving
            ? null
            : (selection) => setState(() {
                _mode = selection.first;
                _saveError = null;
              }),
        showSelectedIcon: false,
      ),
    );
  }

  Widget _buildAppList(BuildContext context, List<InstalledAppInfo> visible) {
    final strings = widget.controller.strings;
    if (_loading) {
      return Padding(
        padding: const EdgeInsets.all(24),
        child: Row(
          children: <Widget>[
            const SizedBox(
              width: 18,
              height: 18,
              child: CircularProgressIndicator(strokeWidth: 2),
            ),
            const SizedBox(width: 12),
            Expanded(child: Text(strings.get('per_app_loading'))),
          ],
        ),
      );
    }
    if (_loadError != null) {
      return Padding(
        padding: const EdgeInsets.all(24),
        child: Text(_loadError!),
      );
    }
    if (visible.isEmpty) {
      return Padding(
        padding: const EdgeInsets.all(24),
        child: Text(strings.get('per_app_empty')),
      );
    }
    return ListView.separated(
      shrinkWrap: true,
      physics: const NeverScrollableScrollPhysics(),
      itemCount: visible.length,
      separatorBuilder: (_, _) =>
          Divider(height: 1, color: UsqueTokens.of(context).hairline),
      itemBuilder: (context, index) {
        final app = visible[index];
        final icon = _icons[app.packageName];
        return CheckboxListTile(
          contentPadding: const EdgeInsets.symmetric(
            horizontal: RowInsets.horizontal,
          ),
          shape: const RoundedRectangleBorder(),
          value: _selected.contains(app.packageName),
          onChanged: _saving
              ? null
              : (checked) {
                  setState(() {
                    if (checked ?? false) {
                      _selected.add(app.packageName);
                    } else {
                      _selected.remove(app.packageName);
                    }
                  });
                },
          secondary: SizedBox(
            width: 36,
            height: 36,
            child: icon == null
                ? DecoratedBox(
                    decoration: BoxDecoration(
                      color: Theme.of(context).colorScheme.surfaceContainerHigh,
                      borderRadius: BorderRadius.circular(UsqueRadii.chip),
                    ),
                    child: const Icon(LucideIcons.layers3, size: 18),
                  )
                : ClipRRect(
                    borderRadius: BorderRadius.circular(UsqueRadii.chip),
                    child: Image.memory(icon, gaplessPlayback: true),
                  ),
          ),
          title: Text(app.label),
          subtitle: Text(
            app.packageName,
            style: UsqueTheme.mono(
              context,
              size: 11.5,
              color: Theme.of(context).colorScheme.onSurfaceVariant,
            ),
          ),
        );
      },
    );
  }
}
