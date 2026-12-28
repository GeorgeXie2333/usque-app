import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/user_facing_errors.dart';
import '../core/usque_theme.dart';
import '../models/app_models.dart';
import '../services/engine_client.dart'
    show EngineException, chooseWindowsApplicationPath;
import '../state/app_controller.dart';
import '../widgets/common.dart';
import '../widgets/tv_text_input.dart';
import '../widgets/unsaved_changes_guard.dart';
import '../widgets/usque_dialog.dart';
import 'desktop_per_app_session.dart';

class PerAppProxyScreen extends StatefulWidget {
  const PerAppProxyScreen({required this.controller, super.key});

  final AppController controller;

  @override
  State<PerAppProxyScreen> createState() => _PerAppProxyScreenState();
}

class _PerAppProxyScreenState extends State<PerAppProxyScreen> {
  final TextEditingController _search = TextEditingController();
  final TextEditingController _customPath = TextEditingController();
  // The Windows Include editor can change either list without changing mode.
  final Set<String> _included = <String>{};
  final Set<String> _bypassed = <String>{};
  _AppIconLoader? _icons;
  List<InstalledAppInfo> _apps = const <InstalledAppInfo>[];
  PerAppMode _mode = PerAppMode.off;
  bool _showSystem = false;
  bool _choosing = false;
  bool _editOtherApps = false;
  bool _loading = true;
  String? _loadError;
  bool _saving = false;
  String? _saveError;
  String? _revision;
  bool _reading = false;
  bool _unconfirmed = false;
  DesktopPerAppDraft? _saved;
  // Remember the editing lock across transient read failures. A stale
  // observation must never authorize a command or paint an active count.
  DesktopPerAppStatus? _session;
  bool _statusUnknown = false;
  DesktopPerAppStatus? get _observed => _statusUnknown ? null : _session;
  bool _sessionBusy = false;
  Object? _sessionRead;
  String? _sessionError;
  Timer? _sessionPoll;

  bool get _sessions =>
      !_isAndroid && widget.controller.supportsDesktopPerAppSessions;

  Future<void> _enterDesktop() async {
    if (_sessions) {
      await _refreshSession();
      if (!mounted) return;
      _sessionPoll = Timer.periodic(const Duration(seconds: 3), (_) {
        if (mounted && ModalRoute.of(context)?.isCurrent == true) {
          unawaited(_refreshSession());
        }
      });
    }
    if (mounted) await _readDraft();
  }

  Future<void> _refreshSession() async {
    if (!_sessions || _sessionBusy || _sessionRead != null || _saving) return;
    final request = Object();
    _sessionRead = request;
    bool current() => mounted && identical(_sessionRead, request) && _sessions;
    try {
      final next = await widget.controller.readDesktopPerAppStatus();
      if (!current()) return;
      if (_statusUnknown ||
          _session?.phase != next.phase ||
          _session?.token != next.token ||
          _session?.directCount != next.directCount ||
          _session?.directLimit != next.directLimit ||
          _session?.appliedRevision != next.appliedRevision) {
        final released = _session?.locksEditing == true && !next.locksEditing;
        setState(() {
          _statusUnknown = false;
          _session = next;
          if (released) _sessionError = null;
        });
        // A disconnect or a stop from another window also reopens the
        // editor. Its catalog may never have been requested.
        if (released) await _readDraft();
      }
    } on Object {
      if (current() && !_statusUnknown) {
        setState(() => _statusUnknown = true);
      }
    } finally {
      if (identical(_sessionRead, request)) _sessionRead = null;
    }
  }

  DesktopPerAppReview? get _review {
    final saved = _saved;
    if (saved == null ||
        _unconfirmed ||
        _reading ||
        _saving ||
        saved.settings.mode == PerAppMode.off ||
        !widget.controller.desktopPerAppRevisionConfirmed(saved.revision) ||
        !_selection.sameDesktopSelection(saved.settings)) {
      return null;
    }
    return DesktopPerAppReview(saved);
  }

  Future<void> _changeSession() async {
    final previous = _observed;
    if (!_sessions || _sessionBusy || previous == null || _saving || _reading) {
      return;
    }
    final review = previous.canStop ? null : _review;
    if (!previous.canStop &&
        (!previous.ready ||
            review == null ||
            !review.fits(previous.directLimit))) {
      return;
    }
    if (review != null) {
      final confirmed = await confirmDesktopAppSession(
        context,
        widget.controller.strings,
        review,
      );
      if (!mounted ||
          !confirmed ||
          !_sessions ||
          _sessionBusy ||
          _observed?.token != previous.token ||
          _review?.revision != review.revision) {
        return;
      }
    }
    setState(() {
      // A poll started before confirmation can finish after the receipt.
      // Neither its value nor its error may replace the newer session.
      _sessionRead = null;
      _sessionError = null;
      _sessionBusy = true;
    });
    try {
      final result = await widget.controller.changeDesktopPerAppSession(
        previous,
        review,
      );
      if (!mounted) return;
      setState(() {
        _statusUnknown = false;
        _session = result;
      });
      if (review == null) await _readDraft();
    } on Object catch (error) {
      if (!mounted) return;
      final code = error is EngineException ? error.code : '';
      setState(() {
        _statusUnknown = true;
        if (review != null && code == 'PER_APP_REVISION_CONFLICT') {
          // Refreshing the connection alone cannot renew an old selection.
          _unconfirmed = true;
          _sessionError = null;
          return;
        }
        _sessionError = switch (code) {
          'PER_APP_ROUTE_POLICIES' => 'app_session_policies',
          'PER_APP_IMAGE' => 'app_session_image',
          'PER_APP_RETIRE_UNCONFIRMED' => 'app_session_stop_failed',
          'PER_APP_PROFILE_INCOMPATIBLE' => 'app_session_requires',
          _ => 'app_session_failed',
        };
      });
    } finally {
      if (mounted) {
        setState(() => _sessionBusy = false);
        unawaited(_refreshSession());
      }
    }
  }

  Widget _sessionPanel() => DesktopPerAppSessionPanel(
    strings: widget.controller.strings,
    status: _observed,
    review: _review,
    busy: _sessionBusy || _reading || _saving,
    error: _sessionError,
    refresh: _refreshSession,
    change: _changeSession,
  );

  bool get _isAndroid => defaultTargetPlatform == TargetPlatform.android;

  @override
  void initState() {
    super.initState();
    if (_isAndroid) {
      _icons = _AppIconLoader(widget.controller.getAppIcon);
      _populate(widget.controller.perAppProxy);
      unawaited(_loadApps());
    } else if (widget.controller.supportsDesktopPerApp) {
      unawaited(_enterDesktop());
    }
  }

  void _populate(PerAppProxySettings current) {
    if (_mode != current.mode) {
      _editOtherApps = false;
      if (_sessions) _clearListInput();
    }
    _mode = current.mode;
    _included
      ..clear()
      ..addAll(current.packageNames);
    _bypassed
      ..clear()
      ..addAll(current.bypassPackageNames);
  }

  Future<void> _readDraft() async {
    if (_reading || _saving) return;
    setState(() => _reading = true);
    try {
      final draft = await widget.controller.readDesktopPerAppDraft();
      if (!mounted) return;
      // Refreshing an uncertain save must not silently throw away edits or
      // rebase them onto a newer selection made by another client.
      final changed = _revision != null && draft.revision != _revision;
      final previous = _saved;
      final edited =
          previous == null ||
          !_selection.sameDesktopSelection(previous.settings);
      if (changed &&
          edited &&
          !_selection.sameDesktopSelection(draft.settings)) {
        final strings = widget.controller.strings;
        final discard = await showDialog<bool>(
          context: context,
          builder: (context) => UsqueDialog(
            icon: LucideIcons.filePen,
            title: strings.get('discard_changes_title'),
            content: Text(strings.get('discard_changes_body')),
            actions: [
              TextButton(
                onPressed: () => Navigator.pop(context, true),
                child: Text(strings.get('discard_changes')),
              ),
              FilledButton(
                autofocus: true,
                onPressed: () => Navigator.pop(context, false),
                child: Text(strings.get('keep_editing')),
              ),
            ],
          ),
        );
        if (!mounted || discard != true) return;
      }
      setState(() {
        if (_revision == null || changed) _populate(draft.settings);
        _revision = draft.revision;
        _saved = draft;
        _unconfirmed = false;
        _saveError = null;
        _loadError = null;
        _loading = !_sessions || _session?.locksEditing != true;
      });
      if (_loading) unawaited(_loadApps());
    } on Object {
      if (mounted) setState(() => _unconfirmed = true);
    } finally {
      if (mounted) setState(() => _reading = false);
    }
  }

  @override
  void debugFillProperties(DiagnosticPropertiesBuilder properties) {
    super.debugFillProperties(properties);
    if (_icons case final icons?) {
      properties
        ..add(IntProperty('iconRequestsInFlight', icons._active))
        ..add(IntProperty('iconRequestsQueued', icons._waiting.length))
        ..add(IntProperty('iconCacheEntries', icons._recent.length))
        ..add(IntProperty('iconCacheBytes', icons._bytes));
    }
  }

  @override
  void dispose() {
    _sessionPoll?.cancel();
    _icons?.dispose();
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
    } on Object catch (error) {
      if (!mounted) return;
      setState(() {
        _loading = false;
        _loadError = userFacingError(widget.controller.strings, error);
      });
    }
  }

  List<InstalledAppInfo> get _visible {
    if (!_enabled) return const [];
    final query = _search.text.trim().toLowerCase();
    final known = {for (final app in _apps) app.packageName};
    final protected = _editingOthers ? _protectedKeys : const <String>{};
    // Keep missing Android selections removable and searchable by package.
    // A pending or failed app listing is not evidence of uninstallation.
    final customEntries = <InstalledAppInfo>[
      if (!_isAndroid || (!_loading && _loadError == null))
        for (final path in _selected)
          if (!known.contains(path))
            InstalledAppInfo(
              packageName: path,
              label: _isAndroid
                  ? widget.controller.strings.get('per_app_unavailable')
                  : _basenameOf(path),
              isSystem: false,
              hasInternet: true,
            ),
    ]..sort((a, b) => a.label.toLowerCase().compareTo(b.label.toLowerCase()));
    return customEntries
        .followedBy(_apps)
        .where((app) {
          if (!app.hasInternet) return false;
          if (protected.isNotEmpty &&
              protected.contains(
                DesktopPerAppReview.comparisonKey(app.packageName),
              )) {
            return false;
          }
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

  bool get _twoLists => _sessions && _mode == PerAppMode.include;
  bool get _editingOthers => _twoLists && _editOtherApps;
  bool get _editingDirect => _mode == PerAppMode.exclude || _editingOthers;

  Set<String> get _selected => _editingDirect ? _bypassed : _included;

  Set<String> get _protectedKeys =>
      _included.map(DesktopPerAppReview.comparisonKey).toSet();

  // An overlapping entry can still be stored for Direct mode. Never list
  // or count it as a direct exception when the protected list takes priority.
  int get _otherCount {
    final protected = _protectedKeys;
    return _bypassed
        .where((s) => !protected.contains(DesktopPerAppReview.comparisonKey(s)))
        .length;
  }

  PerAppProxySettings get _selection => PerAppProxySettings(
    mode: _mode,
    packageNames: _isAndroid
        ? PerAppProxySettings.sanitizePackages(_included)
        : List<String>.unmodifiable(_included),
    bypassPackageNames: _isAndroid
        ? PerAppProxySettings.sanitizePackages(_bypassed)
        : List<String>.unmodifiable(_bypassed),
  );

  String _modeHelp(PerAppMode mode) => widget.controller.strings.get(
    _sessions && mode == PerAppMode.include
        ? 'app_session_include'
        : !_isAndroid
        ? 'desktop_per_app_selection'
        : switch (mode) {
            PerAppMode.off => 'per_app_proxy_off',
            PerAppMode.include => 'per_app_proxy_help',
            PerAppMode.exclude => 'per_app_bypass_help',
          },
  );

  Future<void> _chooseApplication() async {
    if (_choosing || _saving || _sessionBusy || !_enabled) return;
    final mode = _mode;
    final direct = _editingDirect;
    final revision = _revision;
    setState(() => _choosing = true);
    try {
      final path = await chooseWindowsApplicationPath();
      if (!mounted ||
          path == null ||
          _mode != mode ||
          _editingDirect != direct ||
          _revision != revision ||
          !_sessions ||
          _session?.locksEditing == true ||
          _saving ||
          _sessionBusy) {
        return;
      }
      if (!PerAppProxySettings.isValidDesktopPath(path)) {
        throw const FormatException('Invalid local application');
      }
      _addPaths([PerAppProxySettings.desktopPathKey(path)]);
    } on Object {
      if (mounted) {
        setState(
          () => _saveError = widget.controller.strings.get(
            'desktop_per_app_invalid',
          ),
        );
      }
    } finally {
      if (mounted) setState(() => _choosing = false);
    }
  }

  void _addCustomDesktopPath() {
    if (_saving || !_enabled) return;
    final candidate = _customPath.text;
    if (!PerAppProxySettings.isValidDesktopPath(candidate)) {
      setState(() {
        _saveError = widget.controller.strings.get('desktop_per_app_invalid');
      });
      return;
    }
    if (_addPaths([PerAppProxySettings.desktopPathKey(candidate)])) {
      _customPath.clear();
    }
  }

  /// Validate the whole proposed change, including the inactive list, before
  /// mutating either selection. A rejected batch never selects a partial set.
  bool _addPaths(Iterable<String> paths) {
    if (_isAndroid) {
      setState(() => _selected.addAll(paths));
      return true;
    }
    if (_editingOthers) {
      final protected = _protectedKeys;
      if (paths.any(
        (path) => protected.contains(DesktopPerAppReview.comparisonKey(path)),
      )) {
        setState(() {
          _saveError = widget.controller.strings.get('app_session_include');
        });
        return false;
      }
    }
    final proposed = {..._selected, ...paths};
    final current = _selection;
    final candidate = _editingDirect
        ? current.copyWith(bypassPackageNames: proposed.toList())
        : current.copyWith(packageNames: proposed.toList());
    final error = candidate.validationError(desktopPaths: true);
    if (error != null) {
      setState(() {
        _saveError = widget.controller.strings.get(
          error == 'PER_APP_LIMIT'
              ? 'desktop_per_app_limit'
              : 'desktop_per_app_invalid',
        );
      });
      return false;
    }
    setState(() {
      _selected.addAll(proposed);
      _saveError = null;
    });
    return true;
  }

  Future<void> _save() async {
    if (_saving ||
        _reading ||
        _unconfirmed ||
        _sessionBusy ||
        _session?.locksEditing == true) {
      return;
    }
    final next = _selection;
    if (next.validationError(desktopPaths: !_isAndroid) != null) return;
    final revision = _revision;
    if (!_isAndroid &&
        (!widget.controller.supportsDesktopPerApp || revision == null)) {
      return;
    }
    setState(() {
      _sessionRead = null;
      _saving = true;
      _saveError = null;
    });
    if (_isAndroid) {
      final result = await widget.controller.setPerAppProxy(next);
      if (!mounted) return;
      setState(() {
        _saving = false;
        _saveError = result.error;
      });
      if (!result.saved) return;
    } else {
      try {
        final saved = await widget.controller.saveDesktopPerAppDraft(
          next,
          revision!,
        );
        if (!mounted) return;
        setState(() {
          _populate(saved.settings);
          _revision = saved.revision;
          _saved = saved;
          _sessionError = null;
          _saving = false;
        });
      } on Object {
        if (!mounted) return;
        setState(() {
          _saving = false;
          _unconfirmed = true;
        });
        return;
      }
    }
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(
        content: Text(
          widget.controller.strings.get(
            _isAndroid ? 'saved' : 'desktop_per_app_saved',
          ),
        ),
      ),
    );
    if (!_sessions && Navigator.of(context).canPop()) {
      Navigator.of(context).pop();
    }
  }

  @override
  Widget build(BuildContext context) {
    if (_isAndroid) return _editor(context);
    final saved = _saved;
    final changed =
        saved != null && !_selection.sameDesktopSelection(saved.settings);
    return ValueListenableBuilder<TextEditingValue>(
      valueListenable: _customPath,
      child: _desktop(context),
      builder: (context, path, child) => UnsavedChangesGuard(
        strings: widget.controller.strings,
        dirty: changed || path.text.trim().isNotEmpty,
        saving: _saving || _sessionBusy,
        child: child!,
      ),
    );
  }

  Widget _desktop(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.controller,
      builder: (context, _) {
        if (_sessions && _session?.locksEditing == true) {
          final strings = widget.controller.strings;
          return SubPage(
            contentWidth: 880,
            title: strings.get('per_app_proxy'),
            backLabel: strings.get('back'),
            child: _sessionPanel(),
          );
        }
        if (!_reading &&
            _revision != null &&
            widget.controller.supportsDesktopPerApp &&
            (_saving ||
                _unconfirmed ||
                widget.controller.desktopPerAppRevisionConfirmed(_revision!))) {
          return _editor(context);
        }
        final strings = widget.controller.strings;
        return SubPage(
          contentWidth: 880,
          title: strings.get('per_app_proxy'),
          subtitle: strings.get('desktop_per_app_selection'),
          backLabel: strings.get('back'),
          child: _reading
              ? const Center(child: CircularProgressIndicator())
              : Column(
                  children: [
                    if (_sessions) _sessionPanel(),
                    Text(strings.get('desktop_per_app_unconfirmed')),
                    if (widget.controller.supportsDesktopPerApp)
                      TextButton(
                        onPressed: _readDraft,
                        child: Text(strings.get('retry')),
                      ),
                  ],
                ),
        );
      },
    );
  }

  Widget _editor(BuildContext context) {
    final strings = widget.controller.strings;
    final visible = _visible;
    final validation = _selection.validationError(desktopPaths: !_isAndroid);
    return SubPage(
      contentWidth: 880,
      title: strings.get('per_app_proxy'),
      subtitle: _modeHelp(_mode),
      backLabel: strings.get('back'),
      actions: <Widget>[
        FilledButton.icon(
          onPressed:
              validation == null &&
                  !_saving &&
                  !_reading &&
                  !_unconfirmed &&
                  !_sessionBusy
              ? _save
              : null,
          icon: const Icon(LucideIcons.save),
          label: Text(strings.get('save')),
        ),
      ],
      slivers: [
        _controls(context, visible, validation),
        if (!_loading &&
            !(_isAndroid && _loadError != null) &&
            visible.length > _focusRows)
          SliverList.separated(
            itemCount: visible.length - _focusRows,
            itemBuilder: (context, index) =>
                _appRow(context, visible[index + _focusRows]),
            findItemIndexCallback: (key) {
              if (key is! ValueKey<String>) return null;
              final index = visible.indexWhere(
                (app) => app.packageName == key.value,
                _focusRows,
              );
              return index < 0 ? null : index - _focusRows;
            },
            separatorBuilder: (context, _) => _divider(context),
          ),
      ],
    );
  }

  // Keep a short, bounded run of rows reachable from the controls by D-pad,
  // even when the heading and warnings alone fill the viewport.
  static const _focusRows = 8;

  Widget _controls(
    BuildContext context,
    List<InstalledAppInfo> visible,
    String? validation,
  ) {
    final strings = widget.controller.strings;
    return SliverToBoxAdapter(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          if (_sessions && (!_unconfirmed || _observed?.ready != true)) ...[
            _sessionPanel(),
            const SizedBox(height: 16),
          ],
          if (_unconfirmed) ...[
            Text(strings.get('desktop_per_app_unconfirmed')),
            TextButton(
              onPressed: _reading ? null : _readDraft,
              child: Text(strings.get('settings_refresh')),
            ),
          ],
          if (!_isAndroid && _loadError != null)
            WarningBanner(
              title: strings.get('error_generic'),
              message: _loadError!,
            ),
          BannerSlot(
            child: _saveError == null
                ? null
                : WarningBanner(
                    title: strings.get('error_generic'),
                    message: _saveError!,
                    danger: true,
                  ),
          ),
          if (_isAndroid)
            BannerSlot(
              child: widget.controller.activeProfile.frontends.tunnel
                  ? null
                  : WarningBanner(
                      title: strings.get('per_app_proxy'),
                      message: strings.get('per_app_proxy_tunnel_hint'),
                    ),
            ),
          if (_isAndroid)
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
                        if (_twoLists) _listSelector(context),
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
                          _desktopPathInput(context),
                        ],
                        if (_isAndroid || _apps.any((app) => app.isSystem))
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
                                  .replaceAll(
                                    '{count}',
                                    '${_editingOthers ? _otherCount : _selected.length}',
                                  ),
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
                                      : () => _addPaths(
                                          visible.map((app) => app.packageName),
                                        ),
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
                                          if (!_isAndroid) _saveError = null;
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
                          child: validation != null
                              ? Padding(
                                  padding: const EdgeInsets.only(top: 12),
                                  child: WarningBanner(
                                    title: strings.get('per_app_proxy'),
                                    message: strings.get(
                                      !_isAndroid &&
                                              validation != 'PER_APP_EMPTY'
                                          ? 'desktop_per_app_invalid'
                                          : 'per_app_need_one',
                                    ),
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
                  child: _firstRows(context, visible),
                ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _desktopPathInput(BuildContext context) {
    final strings = widget.controller.strings;
    final input = tvTextField(
      key: const ValueKey('per-app-add-path-input'),
      controller: _customPath,
      enabled: !_saving,
      decoration: InputDecoration(
        hintText: defaultTargetPlatform == TargetPlatform.windows
            ? r'C:\Program Files\App\app.exe'
            : defaultTargetPlatform == TargetPlatform.macOS
            ? '/Applications/App.app'
            : '/usr/bin/app',
        prefixIcon: _sessions && defaultTargetPlatform == TargetPlatform.windows
            ? IconButton(
                key: const ValueKey('per-app-choose-file'),
                tooltip: strings.get('app_session_picker'),
                icon: const Icon(LucideIcons.folderOpen),
                onPressed: _saving || _choosing ? null : _chooseApplication,
              )
            : const Icon(LucideIcons.folderPlus),
      ),
      onSubmitted: (_) => _addCustomDesktopPath(),
    );
    final button = FilledButton.tonalIcon(
      key: const ValueKey('per-app-add-path-button'),
      onPressed: _saving ? null : _addCustomDesktopPath,
      icon: const Icon(LucideIcons.plus),
      label: Text(strings.get(_sessions ? 'app_session_add' : 'routing_add')),
    );
    return LayoutBuilder(
      builder: (context, box) {
        if (box.maxWidth < 600 ||
            MediaQuery.textScalerOf(context).scale(14) > 19) {
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [input, const SizedBox(height: 8), button],
          );
        }
        return Row(
          children: [
            Expanded(flex: 3, child: input),
            const SizedBox(width: 8),
            Flexible(flex: 2, child: button),
          ],
        );
      },
    );
  }

  Widget _listSelector(BuildContext context) {
    final strings = widget.controller.strings;
    Widget choice(bool direct, String label, int count) {
      return ChoiceChip(
        key: ValueKey(
          direct ? 'per-app-edit-direct' : 'per-app-edit-protected',
        ),
        label: Text('${strings.get(label)} · $count'),
        selected: _editOtherApps == direct,
        onSelected:
            _saving ||
                _sessionBusy ||
                _choosing ||
                (direct && _included.isEmpty)
            ? null
            : (selected) {
                if (!selected) return;
                setState(() {
                  _editOtherApps = direct;
                  _clearListInput();
                });
              },
      );
    }

    return Wrap(
      spacing: 8,
      runSpacing: 4,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        Text(
          strings.get('edit'),
          style: Theme.of(context).textTheme.titleSmall,
        ),
        choice(false, 'routing_action_proxy', _included.length),
        choice(true, 'routing_action_direct', _otherCount),
      ],
    );
  }

  void _clearListInput() {
    _search.clear();
    _customPath.clear();
    _saveError = null;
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
            label: Text(strings.get(_isAndroid ? 'per_app_proxy_off' : 'off')),
          ),
          ButtonSegment(
            value: PerAppMode.include,
            label: Text(
              strings.get(
                _isAndroid ? 'per_app_proxy_enable' : 'routing_action_proxy',
              ),
            ),
          ),
          ButtonSegment(
            value: PerAppMode.exclude,
            label: Text(
              strings.get(
                _isAndroid ? 'per_app_bypass_enable' : 'routing_action_direct',
              ),
            ),
          ),
        ],
        selected: <PerAppMode>{_mode},
        onSelectionChanged: _saving || _sessionBusy || _choosing
            ? null
            : (selection) => setState(() {
                if (selection.first == _mode) return;
                if (_sessions) _clearListInput();
                _mode = selection.first;
                if (!_enabled) _icons?.clear();
                _editOtherApps = false;
                _saveError = null;
              }),
        showSelectedIcon: false,
      ),
    );
  }

  Widget _firstRows(BuildContext context, List<InstalledAppInfo> visible) {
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
    if (_isAndroid && _loadError != null) {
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
    return Column(
      children: [
        for (var i = 0; i < visible.length && i < _focusRows; i++) ...[
          _appRow(context, visible[i]),
          if (i < visible.length - 1) _divider(context),
        ],
      ],
    );
  }

  Widget _divider(BuildContext context) =>
      Divider(height: 1, color: UsqueTokens.of(context).hairline);

  Widget _appRow(BuildContext context, InstalledAppInfo app) {
    return CheckboxListTile(
      key: ValueKey(app.packageName),
      contentPadding: const EdgeInsets.symmetric(
        horizontal: RowInsets.horizontal,
      ),
      shape: const RoundedRectangleBorder(),
      value: _selected.contains(app.packageName),
      onChanged: _saving
          ? null
          : (checked) {
              if (checked ?? false) {
                _addPaths([app.packageName]);
                return;
              }
              setState(() {
                _selected.remove(app.packageName);
                if (!_isAndroid) _saveError = null;
              });
            },
      secondary: _AppIcon(_icons, app.packageName),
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
  }
}

/// Only mounted rows subscribe. Search, filtering and scrolling remove rows
/// before the next batch reaches the platform's serial icon executor.
class _AppIconLoader {
  _AppIconLoader(this._read);

  static const _maxInFlight = 3;
  static const _maxEntries = 64;
  static const _maxBytes = 512 * 1024;
  Future<Uint8List?> Function(String)? _read;
  final _waiting = <_AppIconState>{};
  final _recent = <String, MemoryImage?>{};
  int _bytes = 0;
  int _active = 0;
  int _generation = 0;
  bool _scheduled = false;

  MemoryImage? attach(_AppIconState row) {
    final id = row.widget.packageName;
    if (_recent.containsKey(id)) {
      final image = _recent.remove(id);
      _recent[id] = image;
      return image;
    }
    _waiting.add(row);
    _schedule();
    return null;
  }

  void detach(_AppIconState row) {
    _waiting.remove(row);
    // A row can stay mounted longer than its LRU entry.
    if (row._image != _recent[row.widget.packageName]) _evict(row._image);
  }

  void _schedule() {
    if (_scheduled || _active >= _maxInFlight || _waiting.isEmpty) return;
    _scheduled = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _scheduled = false;
      while (_active < _maxInFlight && _waiting.isNotEmpty) {
        final row = _waiting.first;
        _waiting.remove(row);
        unawaited(_load(row));
      }
    });
    WidgetsBinding.instance.ensureVisualUpdate();
  }

  Future<void> _load(_AppIconState row) async {
    final generation = _generation;
    final id = row.widget.packageName;
    _active++;
    Uint8List? bytes;
    try {
      bytes = await _read!(id);
    } on Object {
      // Missing or uninstalled apps keep the placeholder.
    }
    _active--;
    // Platform calls already in flight cannot be cancelled.
    if (generation == _generation && row.mounted) {
      final image =
          bytes != null && bytes.isNotEmpty && bytes.length <= _maxBytes
          ? MemoryImage(bytes)
          : null;
      _recent[id] = image;
      _bytes += image?.bytes.length ?? 0;
      while (_recent.length > _maxEntries || _bytes > _maxBytes) {
        final removed = _recent.remove(_recent.keys.first);
        _bytes -= removed?.bytes.length ?? 0;
        _evict(removed);
      }
      if (image != null) row.show(image);
    }
    _schedule();
  }

  void _evict(MemoryImage? image) {
    if (image != null) {
      PaintingBinding.instance.imageCache.evict(image, includeLive: false);
    }
  }

  void clear() {
    _generation++;
    _waiting.clear();
    for (final image in _recent.values) {
      _evict(image);
    }
    _recent.clear();
    _bytes = 0;
  }

  void dispose() {
    clear();
    _read = null;
  }
}

class _AppIcon extends StatefulWidget {
  const _AppIcon(this.loader, this.packageName);

  final _AppIconLoader? loader;
  final String packageName;

  @override
  State<_AppIcon> createState() => _AppIconState();
}

class _AppIconState extends State<_AppIcon> {
  MemoryImage? _image;

  @override
  void initState() {
    super.initState();
    _image = widget.loader?.attach(this);
  }

  void show(MemoryImage image) => setState(() => _image = image);

  @override
  void dispose() {
    widget.loader?.detach(this);
    super.dispose();
  }

  Widget _fallback() => DecoratedBox(
    decoration: BoxDecoration(
      color: Theme.of(context).colorScheme.surfaceContainerHigh,
      borderRadius: BorderRadius.circular(UsqueRadii.chip),
    ),
    child: const Icon(LucideIcons.layers3, size: 18),
  );

  @override
  Widget build(BuildContext context) => SizedBox.square(
    dimension: 36,
    child: _image == null
        ? _fallback()
        : ClipRRect(
            borderRadius: BorderRadius.circular(UsqueRadii.chip),
            child: Image(
              image: _image!,
              errorBuilder: (_, _, _) => _fallback(),
            ),
          ),
  );
}
