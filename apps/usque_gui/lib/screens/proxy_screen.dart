import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/frontend_presentation.dart';
import '../models/app_models.dart';
import '../state/app_controller.dart';
import '../widgets/chain_proxy_entry.dart';
import '../widgets/common.dart';
import '../widgets/exit_region.dart';
import '../widgets/local_proxy_outputs.dart';
import '../widgets/save_changes_bar.dart';
import '../widgets/tv_text_input.dart';
import 'chain_proxy_screen.dart';
import 'exit_region_screen.dart';

({String key, bool username})? proxyAuthError(
  String username,
  String password,
) {
  if (username.isEmpty && password.isEmpty) return null;
  if (username.isEmpty) return (key: 'required', username: true);
  if (utf8.encode(username).length > 255) {
    return (key: 'input_too_long_bytes', username: true);
  }
  if (username.contains(':')) return (key: 'username_colon', username: true);
  if (username.contains('\u0000')) {
    return (key: 'username_null', username: true);
  }
  if (password.isEmpty) return (key: 'required', username: false);
  if (utf8.encode(password).length > 255) {
    return (key: 'input_too_long_bytes', username: false);
  }
  return null;
}

class ProxyScreen extends StatefulWidget {
  const ProxyScreen({
    required this.controller,
    this.onOpenChainProxy,
    super.key,
  });
  final AppController controller;
  final VoidCallback? onOpenChainProxy;
  @override
  State<ProxyScreen> createState() => _ProxyScreenState();
}

class _ProxyScreenState extends State<ProxyScreen> {
  final _formKey = GlobalKey<FormState>();
  final _fields = List.generate(6, (_) => TextEditingController());
  final _focus = List.generate(8, (_) => FocusNode());
  final _listeners = List.generate(2, (_) => TextEditingController());
  bool _customSocks = false, _customHttp = false;
  late List<Object> _baseline;
  late String _editingAccountId;
  bool _saving = false;
  bool _saved = false;
  bool _loading = false;
  bool _validationAttempted = false;
  String? _saveError;
  String? _validationError;

  List<Object> get _values => [
    for (final field in _fields) field.text.trim(),
    _listeners[0].text.trim(),
    _listeners[1].text.trim(),
  ];
  bool get _dirty => !listEquals(_values, _baseline);

  @override
  void initState() {
    super.initState();
    _load(widget.controller.activeProfile.proxy);
  }

  @override
  void didUpdateWidget(covariant ProxyScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    // Account switches and external changes may refresh clean fields. Never
    // overwrite a shared-network draft or an in-flight apply with a snapshot.
    if (!_dirty && !_saving) {
      final proxy = widget.controller.activeProfile.proxy;
      if (_editingAccountId != widget.controller.activeProfile.id ||
          !listEquals(_proxyValues(proxy), _baseline)) {
        _load(proxy);
      }
    }
  }

  List<Object> _proxyValues(ProxySettings proxy) => [
    proxy.socksIpv4,
    proxy.socksIpv6,
    '${proxy.socksPort}',
    proxy.httpIpv4,
    proxy.httpIpv6,
    '${proxy.httpPort}',
    proxy.socksListeners.join('\n'),
    proxy.httpListeners.join('\n'),
  ];

  void _load(ProxySettings proxy) {
    _editingAccountId = widget.controller.activeProfile.id;
    _loading = true;
    final values = _proxyValues(proxy);
    for (var i = 0; i < _fields.length; i++) {
      if (_fields[i].text != values[i]) _fields[i].text = values[i] as String;
    }
    _customSocks = proxy.hasCustomSocksListeners;
    _customHttp = proxy.hasCustomHttpListeners;
    _listeners[0].text = proxy.socksListeners.join('\n');
    _listeners[1].text = proxy.httpListeners.join('\n');
    _baseline = _values;
    _loading = false;
  }

  @override
  void dispose() {
    for (final field in _fields) {
      field.dispose();
    }
    for (final focus in _focus) {
      focus.dispose();
    }
    for (final field in _listeners) {
      field.dispose();
    }
    super.dispose();
  }

  void _edited() {
    if (_loading || _saving) return;
    setState(() {
      _saved = false;
      _validationError = null;
      _saveError = null;
    });
  }

  String? _validate(int index, String? value) {
    final strings = widget.controller.strings;
    final text = value?.trim() ?? '';
    if (index == 2 || index == 5) {
      final port = int.tryParse(text);
      return port == null || port < 1 || port > 65535
          ? strings.get('invalid_port')
          : _conflictMessage(index == 2 ? 0 : 1);
    }
    final ipv4 = index == 0 || index == 3;
    final expected = ipv4 ? InternetAddressType.IPv4 : InternetAddressType.IPv6;
    return InternetAddress.tryParse(text)?.type != expected
        ? strings.get(ipv4 ? 'invalid_ipv4' : 'invalid_ipv6')
        : null;
  }

  Future<void> _save() async {
    if (_saving) return;
    if (_invalidDnsMode) {
      setState(
        () => _validationError = widget.controller.strings.get(
          'l4_edge_requires_l4',
        ),
      );
      return;
    }
    setState(() => _validationAttempted = true);
    if (!(_formKey.currentState?.validate() ?? false)) {
      setState(
        () => _validationError = widget.controller.strings.get('form_errors'),
      );
      final values = _values;
      final visible = [
        if (_customSocks) 6 else ...[0, 1, 2],
        if (_customHttp) 7 else ...[3, 4, 5],
      ];
      // Both listeners can be invalid together. Prefer the edited control.
      for (final i in [
        ...visible.where((i) => values[i] != _baseline[i]),
        ...visible.where((i) => values[i] == _baseline[i]),
      ]) {
        final error = i < 6
            ? _validate(i, _fields[i].text)
            : _validateListeners(i - 6);
        if (error != null) {
          _focus[i].requestFocus();
          WidgetsBinding.instance.addPostFrameCallback((_) {
            if (!mounted) return;
            final fieldContext = _focus[i].context;
            if (fieldContext != null) {
              unawaited(Scrollable.ensureVisible(fieldContext, alignment: 0.4));
            }
          });
          break;
        }
      }
      return;
    }
    FocusScope.of(context).unfocus();
    setState(() {
      _saving = true;
      _saveError = null;
      _saved = false;
      _validationError = null;
    });
    // Merge only this form's fields into the latest shared settings so a
    // separate credential update cannot be overwritten by an older draft.
    final profile = widget.controller.activeProfile;
    const paths = [
      'proxy.socks5_listeners',
      'proxy.socks5_listeners',
      'proxy.socks5_listeners',
      'proxy.http_listeners',
      'proxy.http_listeners',
      'proxy.http_listeners',
      'proxy.socks5_listeners',
      'proxy.http_listeners',
    ];
    final changedFields = <String>{
      for (var i = 0; i < paths.length; i++)
        if (_values[i] != _baseline[i]) paths[i],
    }.toList();
    final applied = await widget.controller.saveNetwork(
      profile.copyWith(
        id: _editingAccountId,
        proxy: profile.proxy.copyWith(
          socksIpv4: _customSocks ? null : _fields[0].text.trim(),
          socksIpv6: _customSocks ? null : _fields[1].text.trim(),
          socksPort: _customSocks ? null : int.parse(_fields[2].text.trim()),
          httpIpv4: _customHttp ? null : _fields[3].text.trim(),
          httpIpv6: _customHttp ? null : _fields[4].text.trim(),
          httpPort: _customHttp ? null : int.parse(_fields[5].text.trim()),
          socksListeners: _customSocks ? _listenerValues(0) : null,
          httpListeners: _customHttp ? _listenerValues(1) : null,
        ),
      ),
      changedFields: changedFields,
    );
    if (!mounted) return;
    setState(() {
      _saving = false;
      _saved = applied;
      if (applied) _load(widget.controller.activeProfile.proxy);
      _saveError = applied
          ? null
          : widget.controller.strings.get('changes_failed');
    });
  }

  @override
  Widget build(BuildContext context) {
    final strings = widget.controller.strings;
    final profile = widget.controller.activeProfile;
    // Preview risk warnings for the draft as well as the active configuration.
    final draft = profile.proxy.copyWith(
      socksIpv4: _customSocks ? null : _fields[0].text.trim(),
      socksIpv6: _customSocks ? null : _fields[1].text.trim(),
      httpIpv4: _customHttp ? null : _fields[3].text.trim(),
      httpIpv6: _customHttp ? null : _fields[4].text.trim(),
      socksListeners: _customSocks ? _listenerValues(0) : null,
      httpListeners: _customHttp ? _listenerValues(1) : null,
    );
    final settings = widget.controller.networkSettings;
    final statusLabel =
        !_dirty || settings.unconfirmed || settings.saveError != null
        ? widget.controller.networkSettingsMessage
        : null;
    final onReconnect = widget.controller.networkSettingsCanReconnect
        ? widget.controller.retry
        : null;
    final showBar =
        _dirty ||
        _saving ||
        _saved ||
        _saveError != null ||
        _validationError != null ||
        statusLabel != null ||
        onReconnect != null;
    // A pinned, read-only status can leave less than one row for keyboard
    // focus. Keep actionable edits, retries and reconnects in reach.
    final inlineActions =
        !_dirty &&
        !_saving &&
        _saveError == null &&
        !settings.canRefresh &&
        onReconnect == null &&
        MediaQuery.sizeOf(context).height <
            320 + MediaQuery.textScalerOf(context).scale(64);
    final saveBar = RevealedSaveBar(
      visible: showBar,
      child: SaveChangesBar(
        key: const ValueKey('proxy-save-bar'),
        strings: strings,
        dirty: _dirty,
        saving: _saving,
        saved: _saved,
        statusLabel: statusLabel,
        onReconnect: onReconnect,
        onRefresh: settings.canRefresh
            ? () => settings.refresh(requireRuntime: true)
            : null,
        refreshing: settings.refreshing,
        error: _saveError,
        validationError: _validationError,
        contentWidth: 880,
        matchPageGutter: !inlineActions,
        onSave: _save,
      ),
    );
    return Column(
      children: [
        Expanded(
          child: PageFrame(
            title: strings.get('proxy'),
            contentWidth: 880,
            subtitle: strings.get('proxy_subtitle'),
            child: Form(
              key: _formKey,
              autovalidateMode: _validationAttempted
                  ? AutovalidateMode.onUserInteraction
                  : AutovalidateMode.disabled,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  BannerSlot(
                    child: draft.exposesLan || profile.proxy.exposesLan
                        ? WarningBanner(
                            title: strings.get('listener_exposure'),
                            message: strings.get(
                              profile.proxy.hasAuth
                                  ? 'lan_warning_body_authenticated'
                                  : 'lan_warning_body',
                            ),
                          )
                        : null,
                  ),
                  BannerSlot(
                    child:
                        const {
                          ProxyDnsMode.localConfigured,
                          ProxyDnsMode.system,
                        }.contains(profile.proxy.dnsMode)
                        ? WarningBanner(
                            title: strings.get('dns_leak_warning'),
                            message: strings.get('dns_leak_warning_body'),
                          )
                        : null,
                  ),
                  // The same groups, row insets and separators as Settings,
                  // so icons, text and switches keep one column across pages.
                  PanelStack(
                    spacing: 32,
                    children: [
                      ContentGroup(
                        title: strings.get('proxy_exit_group'),
                        children: [
                          if (widget
                                  .controller
                                  .engineCapabilities
                                  ?.exitRegion ==
                              true)
                            ExitRegionEntry(
                              strings: strings,
                              profile: profile,
                              onTap: _saving
                                  ? null
                                  : () => Navigator.of(context).push<void>(
                                      MaterialPageRoute(
                                        builder: (_) => ExitRegionScreen(
                                          controller: widget.controller,
                                        ),
                                      ),
                                    ),
                            ),
                          ChainProxyEntry(
                            controller: widget.controller,
                            onOpen:
                                widget.onOpenChainProxy ??
                                () => Navigator.of(context).push<void>(
                                  MaterialPageRoute(
                                    builder: (_) => ChainProxyScreen(
                                      controller: widget.controller,
                                    ),
                                  ),
                                ),
                          ),
                        ],
                      ),
                      LocalProxyOutputs(
                        controller: widget.controller,
                        enabled: !_saving,
                      ),
                      ContentGroup(
                        title: strings.get('proxy_listeners_group'),
                        children: [
                          _listenerPanel(profile, socks5: true),
                          _listenerPanel(profile, socks5: false),
                        ],
                      ),
                      _AuthPanel(
                        controller: widget.controller,
                        enabled: !_saving,
                      ),
                    ],
                  ),
                  if (inlineActions) saveBar,
                ],
              ),
            ),
          ),
        ),
        if (!inlineActions) saveBar,
      ],
    );
  }

  Widget _field(int index, String label, {Key? key}) {
    final port = index == 2 || index == 5;
    return tvTextFormField(
      key: key,
      controller: _fields[index],
      textDirection: TextDirection.ltr,
      focusNode: _focus[index],
      onChanged: (_) => _edited(),
      enabled: !_saving,
      keyboardType: port ? TextInputType.number : TextInputType.url,
      autocorrect: false,
      enableSuggestions: false,
      inputFormatters: port ? [FilteringTextInputFormatter.digitsOnly] : null,
      textInputAction: TextInputAction.next,
      decoration: InputDecoration(
        labelText: widget.controller.strings.get(label),
        errorMaxLines: 3,
      ),
      validator: (value) => _validate(index, value),
    );
  }

  Widget _responsiveFields(List<Widget> fields) => LayoutBuilder(
    builder: (context, constraints) {
      if (constraints.maxWidth < 640 ||
          MediaQuery.textScalerOf(context).scale(14) > 21) {
        return Column(
          children: [
            for (var i = 0; i < fields.length; i++) ...[
              if (i > 0) const SizedBox(height: 12),
              fields[i],
            ],
          ],
        );
      }
      return Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          for (var i = 0; i < fields.length; i++) ...[
            if (i > 0) const SizedBox(width: 12),
            Expanded(child: fields[i]),
          ],
        ],
      );
    },
  );

  Widget _listenerPanel(UsqueProfile profile, {required bool socks5}) {
    final strings = widget.controller.strings;
    final enabled = socks5 ? profile.frontends.socks5 : profile.frontends.http;
    final start = socks5 ? 0 : 3;
    final snapshot = widget.controller.snapshot;
    final kind = socks5 ? FrontendKind.socks5 : FrontendKind.http;
    final runtime = snapshot.frontendStatus(kind)?.phase;
    final bound = snapshot.boundListeners(kind);
    final configured = socks5
        ? profile.proxy.socksListeners
        : profile.proxy.httpListeners;
    final showBound =
        bound != null &&
        bound.isNotEmpty &&
        (_dirty || !enabled || !listEquals(bound, configured));
    final state = FrontendPresentation.of(
      configured: enabled,
      connection: snapshot.phase,
      runtime: runtime == FrontendPhase.active && bound != null && bound.isEmpty
          ? null
          : runtime,
    );
    final pill = InlineStatus(
      label: strings.get(state.labelKey),
      tone: state.tone,
      icon: state.icon,
    );
    final controller = widget.controller;
    return ContentSection(
      padding: RowInsets.tile.copyWith(bottom: 16),
      children: [
        // The listener's switch is its heading: it applies immediately, like
        // the device outputs above, while the addresses below stay a draft.
        RowTileTheme(
          child: SwitchListTile(
            key: ValueKey(socks5 ? 'proxy-socks5-switch' : 'proxy-http-switch'),
            contentPadding: EdgeInsets.zero,
            secondary: Icon(socks5 ? LucideIcons.network : LucideIcons.globe),
            title: Text(
              strings.get(socks5 ? 'socks_listener' : 'http_listener'),
            ),
            subtitle: Text(
              strings.get(socks5 ? 'socks_capabilities' : 'http_capabilities'),
            ),
            value: enabled,
            onChanged: _saving
                ? null
                : (value) => controller.updateNetwork(
                    profile.copyWith(
                      frontends: socks5
                          ? profile.frontends.copyWith(socks5: value)
                          : profile.frontends.copyWith(http: value),
                    ),
                    changedFields: [
                      socks5 ? 'frontends.socks5' : 'frontends.http',
                    ],
                  ),
          ),
        ),
        const SizedBox(height: 6),
        Padding(
          padding: const EdgeInsetsDirectional.only(
            start: RowInsets.textIndent,
          ),
          child: Align(
            alignment: AlignmentDirectional.centerStart,
            child: showBound
                ? Wrap(
                    spacing: 8,
                    runSpacing: 4,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      pill,
                      MonoValue(
                        key: ValueKey(
                          socks5
                              ? 'socks-bound-addresses'
                              : 'http-bound-addresses',
                        ),
                        value: bound.join(', '),
                      ),
                    ],
                  )
                : pill,
          ),
        ),
        const SizedBox(height: 16),
        if (socks5 ? _customSocks : _customHttp)
          tvTextFormField(
            key: ValueKey(
              socks5 ? 'socks-listener-addresses' : 'http-listener-addresses',
            ),
            controller: _listeners[socks5 ? 0 : 1],
            focusNode: _focus[socks5 ? 6 : 7],
            textDirection: TextDirection.ltr,
            enabled: !_saving,
            minLines: 2,
            maxLines: 8,
            autocorrect: false,
            enableSuggestions: false,
            keyboardType: TextInputType.multiline,
            onChanged: (_) => _edited(),
            decoration: InputDecoration(
              labelText: strings.get('listener_addresses'),
              errorMaxLines: 3,
              hintText: socks5
                  ? '127.0.0.1:1080\n[::1]:1081'
                  : '127.0.0.1:8080\n[::1]:8081',
            ),
            validator: (_) => _validateListeners(socks5 ? 0 : 1),
          )
        else
          _responsiveFields([
            _field(start, 'listen_ipv4'),
            _field(start + 1, 'listen_ipv6'),
            _field(start + 2, 'port'),
          ]),
      ],
    );
  }

  bool get _invalidDnsMode {
    final profile = widget.controller.activeProfile;
    return !profile.regionEnabled &&
        profile.proxy.dnsMode == ProxyDnsMode.edgeResolved &&
        profile.dataPlane != DataPlaneMode.l4Proxy &&
        !(profile.chainExit?.enabled == true && profile.chainSource.isProxy);
  }

  List<String> _listenerValues(int index) => _listeners[index].text
      .split(RegExp(r'\r?\n'))
      .map((line) => line.trim())
      .where((line) => line.isNotEmpty)
      .toList(growable: false);

  Iterable<({InternetAddress address, int port})> _draftListeners(
    int index,
  ) sync* {
    final start = index * 3;
    final port = _fields[start + 2].text.trim();
    final values = (index == 0 ? _customSocks : _customHttp)
        ? _listenerValues(index)
        : [
            '${_fields[start].text.trim()}:$port',
            '[${_fields[start + 1].text.trim()}]:$port',
          ];
    if (values.length > 16) return;
    for (final value in values) {
      final parsed = ProxySettings.parseListener(value);
      if (parsed != null) {
        yield (address: InternetAddress(parsed.host), port: parsed.port);
      }
    }
  }

  String? _conflictMessage(int index) {
    // The Engine validates both stored lists even for disabled outputs.
    final other = _draftListeners(1 - index).toSet();
    for (final listener in _draftListeners(index)) {
      if (other.contains(listener)) {
        return widget.controller.strings
            .get('listener_port_conflict')
            .replaceAll('{port}', listener.port.toString())
            .replaceAll('{protocol}', index == 0 ? 'HTTP' : 'SOCKS5');
      }
    }
    return null;
  }

  String? _validateListeners(int index) {
    final values = _listenerValues(index);
    if (values.length > 16 ||
        _draftListeners(index).toSet().length != values.length) {
      return widget.controller.strings.get('invalid_address');
    }
    return _conflictMessage(index);
  }
}

class _AuthPanel extends StatefulWidget {
  const _AuthPanel({required this.controller, required this.enabled});

  final bool enabled;

  final AppController controller;

  @override
  State<_AuthPanel> createState() => _AuthPanelState();
}

class _AuthPanelState extends State<_AuthPanel> {
  final _usernameFocus = FocusNode();
  final _passwordFocus = FocusNode();
  late final TextEditingController _username;
  late final TextEditingController _password;
  String? _authError;
  String? _resultMessage;
  bool _resultFailed = false;
  bool _saving = false;
  String? _loadedProfileId;

  @override
  void initState() {
    super.initState();
    _username = TextEditingController();
    _password = TextEditingController();
    _load(widget.controller.activeProfile);
  }

  @override
  void didUpdateWidget(covariant _AuthPanel oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (_loadedProfileId != widget.controller.activeProfile.id) {
      _load(widget.controller.activeProfile);
    }
  }

  void _load(UsqueProfile profile) {
    _loadedProfileId = profile.id;
    _username.text = profile.proxy.authUsername;
    _password.clear();
    _authError = null;
    _resultMessage = null;
  }

  @override
  void dispose() {
    _username.dispose();
    _password
      ..clear()
      ..dispose();
    _usernameFocus.dispose();
    _passwordFocus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final strings = widget.controller.strings;
    return FormGroup(
      title: strings.get('proxy_auth'),
      hint: strings.get('proxy_auth_help'),
      children: <Widget>[
        LayoutBuilder(
          builder: (context, constraints) {
            final username = tvTextField(
              key: const ValueKey<String>('proxy-auth-username'),
              controller: _username,
              focusNode: _usernameFocus,
              onChanged: (_) => _edited(),
              enabled: widget.enabled && !_saving,
              autocorrect: false,
              enableSuggestions: false,
              decoration: InputDecoration(
                labelText: strings.get('proxy_username'),
                errorText: _authError,
                errorMaxLines: 6,
              ),
            );
            final password = tvTextField(
              key: const ValueKey<String>('proxy-auth-password'),
              controller: _password,
              focusNode: _passwordFocus,
              onChanged: (_) => _edited(),
              enabled: widget.enabled && !_saving,
              obscureText: true,
              autocorrect: false,
              enableSuggestions: false,
              decoration: InputDecoration(
                labelText: strings.get('proxy_password'),
                helperText: strings.get('proxy_password_hint'),
                helperMaxLines: 6,
              ),
            );
            if (constraints.maxWidth < 640) {
              return Column(
                children: <Widget>[
                  username,
                  const SizedBox(height: 12),
                  password,
                ],
              );
            }
            return Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: <Widget>[
                Expanded(child: username),
                const SizedBox(width: 12),
                Expanded(child: password),
              ],
            );
          },
        ),
        const SizedBox(height: 14),
        if (_resultMessage != null) ...[
          Semantics(
            liveRegion: true,
            child: Text(
              _resultMessage!,
              style: TextStyle(
                color: _resultFailed
                    ? Theme.of(context).colorScheme.error
                    : null,
              ),
            ),
          ),
          const SizedBox(height: 12),
        ],
        Align(
          alignment: AlignmentDirectional.centerEnd,
          // Tonal, so it never competes with the page's Apply changes bar.
          child: FilledButton.tonal(
            key: const ValueKey<String>('proxy-auth-apply'),
            onPressed: !widget.enabled || _saving || widget.controller.busy
                ? null
                : _commit,
            child: Text(
              strings.get(_saving ? 'saving_changes' : 'proxy_auth_apply'),
            ),
          ),
        ),
      ],
    );
  }

  Future<void> _commit() async {
    if (_saving || !widget.enabled || widget.controller.busy) return;
    final profileId = widget.controller.activeProfileId;
    final username = _username.text;
    final password = _password.text;
    final issue = proxyAuthError(username, password);
    if (issue != null) {
      final strings = widget.controller.strings;
      final field = strings.get(
        issue.username ? 'proxy_username' : 'proxy_password',
      );
      final reason = strings.get(issue.key).replaceAll('{count}', '255');
      setState(() => _authError = '$field: $reason');
      (issue.username ? _usernameFocus : _passwordFocus).requestFocus();
      return;
    }
    if (_authError != null) {
      setState(() => _authError = null);
    }
    setState(() {
      _saving = true;
      _resultMessage = null;
    });
    final success = await widget.controller.updateProxyAuth(
      username: username,
      password: password,
    );
    if (!mounted) {
      return;
    }
    setState(() {
      _saving = false;
      // Do not show an earlier account's result in a newly selected account.
      if (widget.controller.activeProfileId != profileId) return;
      _password.clear();
      _resultFailed = !success;
      _resultMessage = widget.controller.strings.get(
        success
            ? (username.isEmpty ? 'proxy_auth_cleared' : 'proxy_auth_saved')
            : 'changes_failed',
      );
    });
  }

  void _edited() => setState(() {
    _authError = null;
    _resultMessage = null;
  });
}
