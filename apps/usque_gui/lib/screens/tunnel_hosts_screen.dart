import 'dart:async';
import 'dart:io';

import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/user_facing_errors.dart';
import '../services/engine_client.dart';
import '../state/app_controller.dart';
import '../widgets/common.dart';
import '../widgets/tv_text_input.dart';
import '../widgets/unsaved_changes_guard.dart';
import '../widgets/usque_dialog.dart';

typedef _Record = Map<String, Object?>;

String _kind(_Record d) => switch (d['kind']) {
  'private' => 'Private',
  'access' => 'Access',
  'public' => 'Public',
  _ => throw const FormatException(),
};

String _rules(_Record d) => (d['rules'] as List? ?? [])
    .cast<_Record>()
    .map((r) {
      final range = r['first'] == r['last']
          ? '${r['first']}'
          : '${r['first']}-${r['last']}';
      return '${r['cidr']} ${(r['protocol'] as String).toUpperCase()} $range';
    })
    .join('\n');

List<Map<String, Object?>> parseTunnelRules(String input) {
  final rules = <_Record>[];
  for (final raw in input.trim().split('\n')) {
    final line = raw.trim();
    if (line.isEmpty) continue;
    final m = RegExp(
      r'^(\S+)\s+(tcp|udp)\s+([0-9]{1,5})(?:-([0-9]{1,5}))?$',
      caseSensitive: false,
    ).firstMatch(line);
    if (m == null) throw const FormatException();
    var cidr = m[1]!;
    if (!cidr.contains('/')) {
      final ip = InternetAddress.tryParse(cidr);
      if (ip == null) throw const FormatException();
      cidr += '/${ip.type == InternetAddressType.IPv4 ? 32 : 128}';
    }
    final first = int.parse(m[3]!);
    final last = int.parse(m[4] ?? m[3]!);
    if (first == 0 ||
        last < first ||
        last > 65535 ||
        (first == 1 && last == 65535)) {
      throw const FormatException();
    }
    rules.add({
      'cidr': cidr,
      'protocol': m[2]!.toLowerCase(),
      'first': first,
      'last': last,
    });
  }
  if (rules.isEmpty || rules.length > 32) throw const FormatException();
  return rules;
}

String _targets(_Record d) {
  if (d['kind'] == 'private') return _rules(d);
  return [
    '${d['hostname']} → ${d['https'] == true ? 'https' : 'http'}://${d['origin']}',
    if (d['kind'] == 'access') ...[
      '${d['team']}.cloudflareaccess.com',
      if (d['aud'] != '') 'AUD · ${d['aud']}',
      (d['emails'] as List).join(', '),
    ],
  ].join('\n');
}

class TunnelHostsScreen extends StatefulWidget {
  const TunnelHostsScreen({required this.controller, super.key});
  final AppController controller;
  @override
  State<TunnelHostsScreen> createState() => _TunnelHostsState();
}

class _TunnelHostsState extends State<TunnelHostsScreen> {
  List<_Record> _hosts = [];
  String? _error;
  bool _busy = false, _loading = true, _reading = false, _installed = false;
  String? _epoch;
  Timer? _timer;
  AppController get app => widget.controller;
  String t(String key) => app.strings.get('tunnel$key');

  @override
  void initState() {
    super.initState();
    unawaited(_refresh());
    _timer = Timer.periodic(const Duration(seconds: 3), (_) {
      if (!_busy && ModalRoute.of(context)?.isCurrent == true) {
        unawaited(_refresh());
      }
    });
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  Future<void> _refresh() async {
    if (_reading) return;
    _reading = true;
    try {
      final result = await app.tunnelHostCommand({'action': 'list'});
      if (!mounted) return;
      setState(() {
        _hosts = (result['hosts'] as List).cast<_Record>();
        _epoch = result['epoch'] as String?;
        _installed = result['installed'] == true;
        _loading = false;
      });
    } on Object catch (e) {
      if (mounted) {
        setState(() {
          _loading = false;
          _epoch = null;
          _error = _readFailure(e);
        });
      }
    } finally {
      _reading = false;
    }
  }

  /// Only an engine without this feature is unsupported. A timeout or a lost
  /// connection says so instead of blaming the version.
  String _readFailure(Object e) {
    if (e is! EngineException) return userFacingError(app.strings, e);
    if (e.code == 'TUNNEL_UNAVAILABLE') return t('Unknown');
    return e.code.startsWith('TUNNEL_')
        ? _failure(e, t)
        : userFacingError(app.strings, e);
  }

  Future<void> _perform(
    Future<void> Function() action, {
    bool stop = false,
  }) async {
    if (_busy && !stop) return;
    setState(() {
      if (!stop) _busy = true;
      _error = null;
    });
    try {
      await action();
    } on Object catch (e) {
      if (mounted) setState(() => _error = _failure(e, t));
    } finally {
      if (mounted) {
        setState(() {
          if (!stop) _busy = false;
        });
        await _refresh();
      }
    }
  }

  void _edit([_Record? draft]) async {
    final epoch = _epoch;
    await Navigator.of(context).push(
      MaterialPageRoute<void>(
        builder: (_) => _Editor(controller: app, draft: draft, epoch: epoch),
      ),
    );
    if (mounted) {
      setState(() => _error = null);
      await _refresh();
    }
  }

  Future<void> _import() async {
    final epoch = _epoch;
    var path = '';
    final result = await showDialog<String>(
      context: context,
      builder: (context) => UsqueDialog(
        icon: LucideIcons.fileCheck,
        title: t('Import'),
        content: tvTextField(
          autofocus: true,
          textDirection: TextDirection.ltr,
          decoration: InputDecoration(labelText: t('Path'), hintText: '… .utb'),
          onChanged: (v) => path = v.trim(),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(context),
            child: Text(app.strings.get('cancel')),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, path),
            child: Text(t('Import')),
          ),
        ],
      ),
    );
    if (result != null && result.isNotEmpty) {
      await app.tunnelHostCommand({
        'action': 'install',
        'path': result,
        'epoch': epoch,
      });
    }
  }

  Future<void> _action(String action, _Record draft) async {
    final base = {'id': draft['id'], 'revision': draft['revision']};
    if (action == 'stop') {
      await app.tunnelHostCommand({'action': action, ...base});
      return;
    }
    final remove = action == 'remove', delete = action == 'delete';
    final title = t(switch (action) {
      'apply' => 'Create',
      'remove' => 'Remove',
      'delete' => 'Delete',
      _ => 'Start',
    });
    final review = delete
        ? null
        : await app.tunnelHostCommand({
            'action': 'review',
            ...base,
            'purpose': action,
          });
    if (!mounted) return;
    final d = review?['draft'] as _Record? ?? draft;
    final needsApi = d['managed'] == true && !delete;
    var secret = '';
    final missing = remove ? (review?['missing'] as String?) : null;
    var verifiedAbsent = false;
    var acknowledged = remove || delete;
    final accepted = await showDialog<bool>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, rebuild) => UsqueDialog(
          icon: LucideIcons.shieldAlert,
          title: delete || remove ? title : t('Review'),
          subtitle: d['name'] as String,
          danger: delete || remove || d['kind'] == 'public',
          content: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            spacing: 14,
            children: [
              Text(
                t(
                  delete
                      ? 'DeleteWarn'
                      : remove
                      ? 'RemoveWarn'
                      : 'Warn${_kind(d)}',
                ),
                style: Theme.of(ctx).textTheme.titleSmall,
              ),
              if (!delete && !remove) Text(t('Confirm')),
              SelectableText(
                [
                  if (d['account'] != '') 'Account · ${d['account']}',
                  if (d['zone'] != '') 'Zone · ${d['zone']}',
                  if (d['tunnel_id'] != null) 'Tunnel · ${d['tunnel_id']}',
                  _targets(d),
                  ?missing,
                  if (!remove && !delete)
                    t(d['egress'] == 'warp' ? 'Warp' : 'Physical'),
                  if (review?['sha256'] case final String hash
                      when hash.isNotEmpty)
                    'SHA-256 · $hash',
                ].join('\n'),
                textDirection: TextDirection.ltr,
              ),
              if (missing != null)
                CheckboxListTile(
                  contentPadding: EdgeInsets.zero,
                  controlAffinity: ListTileControlAffinity.leading,
                  value: verifiedAbsent,
                  title: Text(t('VerifiedAbsent')),
                  onChanged: (v) => rebuild(() => verifiedAbsent = v == true),
                ),
              if (needsApi)
                tvTextField(
                  obscureText: true,
                  enableSuggestions: false,
                  autocorrect: false,
                  enableIMEPersonalizedLearning: false,
                  decoration: InputDecoration(
                    labelText: 'Cloudflare API Token',
                    helperText: t('Temporary'),
                    helperMaxLines: 4,
                  ),
                  onChanged: (v) => rebuild(() => secret = v.trim()),
                ),
              if (!remove && !delete)
                CheckboxListTile(
                  contentPadding: EdgeInsets.zero,
                  controlAffinity: ListTileControlAffinity.leading,
                  value: acknowledged,
                  title: Text(t('Acknowledge')),
                  onChanged: (v) => rebuild(() => acknowledged = v == true),
                ),
            ],
          ),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(ctx),
              child: Text(app.strings.get('cancel')),
            ),
            FilledButton(
              style: delete || remove || d['kind'] == 'public'
                  ? dangerButtonStyle(ctx)
                  : null,
              onPressed: !acknowledged || (needsApi && secret.isEmpty)
                  ? null
                  : () => Navigator.pop(ctx, true),
              child: Text(title),
            ),
          ],
        ),
      ),
    );
    if (accepted == true && mounted) {
      await app.tunnelHostCommand({
        'action': action,
        ...base,
        if (review != null) 'approval': review['approval'],
        if (verifiedAbsent && missing != null) 'verified_absent': missing,
      }, apiToken: secret);
    }
    secret = '';
  }

  Widget _row(_Record host) {
    final d = host['draft'] as _Record;
    final status = host['status'] as _Record;
    final phase = status['phase'];
    final running = const [
      'connected',
      'starting',
      'reconnecting',
    ].contains(phase);
    final journal = host['journal'] == true;
    final create = d['managed'] == true && d['tunnel_id'] == null;
    final label = switch (phase) {
      'connected' => 'Online',
      'stopped' => 'Stopped',
      'failed' || 'need_approval' => 'Failed',
      _ => 'Pending',
    };
    return ContentSection(
      title: d['name'] as String,
      icon: running ? LucideIcons.radio : LucideIcons.cloud,
      subtitle: [
        t(_kind(d)),
        t(label),
        if (status['protocol'] != '') status['protocol'],
        if (status['local'] == true) t('Local'),
        if (running) t('Unverified'),
      ].join(' · '),
      children: [
        SelectableText(_targets(d), textDirection: TextDirection.ltr),
        if (create && journal) Text(t('Recovery')),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            if (running)
              FilledButton(
                onPressed: () => _perform(() => _action('stop', d), stop: true),
                child: Text(t('Stop')),
              )
            else ...[
              if (!create || !journal)
                FilledButton(
                  onPressed:
                      _busy ||
                          !_installed ||
                          (!create && d['tunnel_id'] == null)
                      ? null
                      : () => _perform(
                          () => _action(create ? 'apply' : 'start', d),
                        ),
                  child: Text(t(create ? 'Create' : 'Start')),
                ),
              if (!journal)
                OutlinedButton(
                  onPressed: _busy ? null : () => _edit(d),
                  child: Text(app.strings.get('edit')),
                ),
              TextButton(
                onPressed: _busy
                    ? null
                    : () => _perform(
                        () => _action(journal ? 'remove' : 'delete', d),
                      ),
                child: Text(t(journal ? 'Remove' : 'Delete')),
              ),
            ],
          ],
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) => SubPage(
    title: 'Cloudflare Tunnel',
    subtitle: t('Intro'),
    backLabel: app.strings.get('back'),
    contentWidth: 820,
    child: PanelStack(
      spacing: 24,
      children: [
        if ((_loading || _busy) && ModalRoute.isCurrentOf(context) == true)
          const LinearProgressIndicator(),
        if (_error != null)
          WarningBanner(
            title: null,
            message: _error!,
            danger: true,
            onDismiss: () => setState(() => _error = null),
          ),
        ContentGroup(
          title: '${t('Running')} · ${app.activeTunnelHosts}',
          hint: t('Exit'),
          children: [
            Wrap(
              spacing: 10,
              runSpacing: 8,
              children: [
                FilledButton.icon(
                  onPressed: _busy || _epoch == null ? null : () => _edit(),
                  icon: const Icon(LucideIcons.plus),
                  label: Text(t('Host')),
                ),
                if (app.activeTunnelHosts > 0 || _busy)
                  OutlinedButton(
                    onPressed: () => _perform(() async {
                      await app.tunnelHostCommand({'action': 'stop_all'});
                    }, stop: true),
                    child: Text(t('StopAll')),
                  ),
              ],
            ),
            for (final host in _hosts) _row(host),
          ],
        ),
        ContentSection(
          title: _installed ? 'usque-tunnel-host' : t('Missing'),
          icon: LucideIcons.package,
          children: [
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: [
                OutlinedButton(
                  onPressed:
                      _busy || _epoch == null || app.activeTunnelHosts > 0
                      ? null
                      : () => _perform(() async {
                          await app.tunnelHostCommand({
                            'action': 'install',
                            'epoch': _epoch,
                          });
                        }),
                  child: Text(t('Install')),
                ),
                TextButton(
                  onPressed:
                      _busy || _epoch == null || app.activeTunnelHosts > 0
                      ? null
                      : () => _perform(_import),
                  child: Text(t('Import')),
                ),
              ],
            ),
          ],
        ),
      ],
    ),
  );
}

/// Codes the engine returns for values entered in the editor.
const _invalidInput = {
  'TUNNEL_INVALID_DRAFT',
  'TUNNEL_INVALID_TOKEN',
  'TUNNEL_TOKEN_REQUIRED',
  'TUNNEL_DNS_PAIR_REQUIRED',
};

String _failure(Object e, String Function(String) t) {
  if (e is FormatException) return t('Invalid');
  if (e is EngineException && RegExp(r'^TUNNEL_[A-Z_]+$').hasMatch(e.code)) {
    final key = _invalidInput.contains(e.code) ? 'Invalid' : 'Failed';
    return '${t(key)} (${e.code})';
  }
  return t('Failed');
}

class _Editor extends StatefulWidget {
  const _Editor({required this.controller, required this.epoch, this.draft});
  final String? epoch;
  final AppController controller;
  final _Record? draft;
  @override
  State<_Editor> createState() => _EditorState();
}

class _EditorState extends State<_Editor> {
  final _fields = <String, TextEditingController>{};
  late final _fieldChanges = Listenable.merge(_fields.values.toList());
  late final Map<String, String> _initialText;
  late final (String, String?, bool, bool) _initialOptions;
  late String _kindName;
  late bool _managed, _https;
  String? _egress, _error;
  bool _saving = false;
  String t(String key) => widget.controller.strings.get('tunnel$key');
  String value(String key) => _fields[key]?.text.trim() ?? '';
  (String, String?, bool, bool) get _options =>
      (_kindName, _egress, _managed, _https);
  @override
  void initState() {
    super.initState();
    final d = widget.draft ?? {};
    _managed = d['managed'] == true;
    _https = d['https'] == true;
    _kindName = d['kind'] as String? ?? 'private';
    _egress = d['egress'] as String?;
    for (final key in [
      'name',
      'account',
      'zone',
      'hostname',
      'team',
      'aud',
      'origin',
      'emails',
      'rules',
      'token',
    ]) {
      _fields[key] = TextEditingController(
        text: switch (key) {
          'emails' => (d['emails'] as List? ?? []).join(', '),
          'rules' => _rules(d),
          'origin' when _kindName == 'private' => '',
          _ => d[key] as String? ?? '',
        },
      );
    }
    _initialOptions = _options;
    _initialText = _fields.map((key, field) => MapEntry(key, field.text));
  }

  @override
  void dispose() {
    for (final f in _fields.values) {
      f.dispose();
    }
    super.dispose();
  }

  Future<void> _save() async {
    setState(() {
      _saving = true;
      _error = null;
    });
    try {
      if (_egress == null || value('name').isEmpty) {
        throw const FormatException();
      }
      final web = _kindName != 'private';
      final draft = <String, Object?>{
        if (widget.draft != null) ...{
          'id': widget.draft!['id'],
          'revision': widget.draft!['revision'],
        },
        'name': value('name'),
        'kind': _kindName,
        'egress': _egress,
        'managed': _managed,
        if (_managed) 'account': value('account'),
        if (!web) 'rules': parseTunnelRules(value('rules')),
        if (web) ...{
          if (_managed) 'zone': value('zone'),
          'hostname': value('hostname').toLowerCase(),
          'origin': value('origin'),
          'https': _https,
        },
        if (_kindName == 'access') ...{
          'team': value('team').toLowerCase(),
          if (!_managed) 'aud': value('aud'),
          'emails': value(
            'emails',
          ).toLowerCase().split(',').map((e) => e.trim()).toSet().toList(),
        },
      };
      await widget.controller.tunnelHostCommand({
        'action': 'save',
        'epoch': widget.epoch,
        'draft': draft,
      }, token: _managed ? '' : value('token'));
      if (mounted) Navigator.pop(context);
    } on Object catch (e) {
      if (mounted) {
        setState(() {
          _saving = false;
          _error = _failure(e, t);
        });
      }
    }
  }

  Widget field(
    String key,
    String label, {
    String? hint,
    String? helper,
    bool secret = false,
    int lines = 1,
  }) => tvTextField(
    controller: _fields[key],
    obscureText: secret,
    autocorrect: false,
    enableSuggestions: false,
    enableIMEPersonalizedLearning: !secret,
    enabled: !_saving,
    textDirection: key == 'name' ? null : TextDirection.ltr,
    minLines: lines,
    maxLines: lines == 1 ? 1 : 8,
    decoration: InputDecoration(
      labelText: label,
      hintText: hint,
      helperText: helper,
      helperMaxLines: 5,
    ),
  );
  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: _fieldChanges,
      builder: (context, child) => UnsavedChangesGuard(
        strings: widget.controller.strings,
        dirty:
            _options != _initialOptions ||
            _fields.entries.any(
              (entry) => entry.value.text != _initialText[entry.key],
            ),
        saving: _saving,
        child: child!,
      ),
      child: _editor(),
    );
  }

  Widget _editor() {
    final strings = widget.controller.strings;
    final web = _kindName != 'private';
    return SubPage(
      title: widget.draft == null ? t('Host') : strings.get('edit'),
      subtitle: 'Cloudflare Tunnel',
      backLabel: strings.get('back'),
      contentWidth: 740,
      child: PanelStack(
        spacing: 22,
        children: [
          field('name', t('Name')),
          DropdownButtonFormField<String>(
            initialValue: _kindName,
            isExpanded: true,
            items: [
              for (final k in ['private', 'access', 'public'])
                DropdownMenuItem(
                  value: k,
                  child: Text(
                    t(_kind({'kind': k})),
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
            ],
            onChanged: _saving ? null : (v) => setState(() => _kindName = v!),
          ),
          DropdownButtonFormField<String>(
            initialValue: _egress,
            isExpanded: true,
            decoration: InputDecoration(labelText: t('Egress')),
            items: [
              for (final k in ['warp', 'physical'])
                DropdownMenuItem(
                  value: k,
                  child: Text(
                    t(k == 'warp' ? 'Warp' : 'Physical'),
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
            ],
            onChanged: _saving ? null : (v) => setState(() => _egress = v),
          ),
          if (!web)
            field(
              'rules',
              'CIDR',
              helper: t('Rules'),
              hint: '192.168.1.12 TCP 443\n192.168.1.0/24 UDP 8000-8010',
              lines: 3,
            )
          else ...[
            field('hostname', t('Address'), hint: 'app.example.com'),
            field('origin', t('Origin'), hint: '127.0.0.1:8080'),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: const Text('HTTPS'),
              value: _https,
              onChanged: _saving ? null : (v) => setState(() => _https = v),
            ),
            if (_kindName == 'access') ...[
              field('team', t('Team'), hint: 'example'),
              field('emails', t('Emails'), hint: 'user@example.com'),
              if (!_managed) field('aud', 'Access AUD'),
            ],
          ],
          SwitchListTile(
            contentPadding: EdgeInsets.zero,
            title: Text(t('Managed')),
            // Off means an existing tunnel, so the line goes away when on.
            subtitle: _managed ? null : Text(t('Existing')),
            value: _managed,
            onChanged: _saving || widget.draft != null
                ? null
                : (v) => setState(() => _managed = v),
          ),
          if (_managed) ...[
            field('account', 'Account ID'),
            if (web) field('zone', 'Zone ID'),
          ] else
            field('token', 'Tunnel Token', secret: true, helper: t('Secret')),
          if (_error != null)
            WarningBanner(title: null, message: _error!, danger: true),
          Align(
            alignment: AlignmentDirectional.centerEnd,
            child: FilledButton(
              onPressed: _saving ? null : _save,
              child: Text(t('Offline')),
            ),
          ),
        ],
      ),
    );
  }
}
