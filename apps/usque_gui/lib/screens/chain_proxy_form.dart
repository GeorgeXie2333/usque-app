part of 'chain_proxy_screen.dart';

class _ProxyDialog extends StatefulWidget {
  const _ProxyDialog({
    required this.controller,
    required this.source,
    required this.regionHelper,
  });
  final bool regionHelper;
  final AppController controller;
  final ChainSource source;
  @override
  State<_ProxyDialog> createState() => _ProxyDialogState();
}

class _ProxyDialogState extends State<_ProxyDialog> {
  final _name = TextEditingController(),
      _host = TextEditingController(),
      _username = TextEditingController(),
      _password = TextEditingController(),
      _dns = TextEditingController();
  late final _port = TextEditingController(
    text: widget.source == ChainSource.httpProxy ? '8080' : '1080',
  );
  bool _auth = false, _showPassword = false, _busy = false;
  String? _error;
  bool get _canEncrypt =>
      widget.controller.engineCapabilities?.chainProxyEncryptedDns ?? false;
  late String _dnsTransport = _canEncrypt ? 'auto' : 'tcp';

  @override
  void dispose() {
    for (final field in [_name, _host, _port, _username, _password, _dns]) {
      field.clear();
      field.dispose();
    }
    super.dispose();
  }

  Future<void> _save({bool select = false}) async {
    if (_busy) return;
    final s = widget.controller.strings;
    final port = int.tryParse(_port.text.trim());
    if (port == null || port < 1 || port > 65535) {
      setState(() => _error = s.get('invalid_port'));
      return;
    }
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final result = await widget.controller.chainProfile({
        'action': 'import',
        'source': widget.source.wire,
        'name': _name.text.trim().isEmpty
            ? _host.text.trim()
            : _name.text.trim(),
        'proxy': {
          'host': _host.text.trim(),
          'port': port,
          'auth_mode': _auth ? 'username_password' : 'none',
          'dns_transport': _dnsTransport,
          'dns_servers': (_dnsTransport == 'doh' ? '' : _dns.text)
              .split(RegExp(r'[\s,]+'))
              .where((v) => v.isNotEmpty)
              .toList(),
        },
        'username': _auth ? _username.text : '',
        'password': _auth ? _password.text : '',
      });
      if (!mounted) return;
      if (result.error != null) {
        setState(() => _error = s.chainError(result.error!));
      } else {
        Navigator.pop<_ImportOutcome>(context, (
          saved: result.preview,
          select: select,
          switchTo: null,
          carried: null,
        ));
      }
    } catch (_) {
      if (mounted) setState(() => _error = s.chain('secure_storage_failed'));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final s = widget.controller.strings;
    return PopScope(
      canPop: !_busy,
      child: UsqueDialog(
        icon: widget.source == ChainSource.socks5Proxy
            ? LucideIcons.cable
            : LucideIcons.server,
        title: s.chain('add_proxy'),
        subtitle: s.chainSourceLabel(widget.source),
        content: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          spacing: 12,
          children: [
            Text(
              widget.regionHelper
                  ? s.get('region_socks')
                  : s.chain('proxy_hint'),
            ),
            tvTextField(
              key: const ValueKey('chain-proxy-name'),
              controller: _name,
              enabled: !_busy,
              maxLength: 64,
              decoration: InputDecoration(labelText: s.chain('name')),
            ),
            tvTextField(
              key: const ValueKey('chain-proxy-host'),
              controller: _host,
              textDirection: TextDirection.ltr,
              enabled: !_busy,
              autocorrect: false,
              enableSuggestions: false,
              decoration: InputDecoration(
                labelText: s.chain('endpoint'),
                hintText: widget.regionHelper ? 'localhost' : null,
              ),
            ),
            tvTextField(
              key: const ValueKey('chain-proxy-port'),
              controller: _port,
              textDirection: TextDirection.ltr,
              enabled: !_busy,
              keyboardType: TextInputType.number,
              decoration: InputDecoration(labelText: s.get('port')),
            ),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: Text('${s.chain('username')} / ${s.chain('password')}'),
              value: _auth,
              onChanged: _busy
                  ? null
                  : (value) => setState(() => _auth = value),
            ),
            if (_auth) ...[
              tvTextField(
                key: const ValueKey('chain-proxy-username'),
                controller: _username,
                enabled: !_busy,
                autocorrect: false,
                enableSuggestions: false,
                decoration: InputDecoration(labelText: s.chain('username')),
              ),
              tvTextField(
                key: const ValueKey('chain-proxy-password'),
                controller: _password,
                enabled: !_busy,
                obscureText: !_showPassword,
                autocorrect: false,
                enableSuggestions: false,
                decoration: InputDecoration(
                  labelText: s.chain('password'),
                  suffixIcon: IconButton(
                    tooltip: s.chain(
                      _showPassword ? 'hide_password' : 'show_password',
                    ),
                    onPressed: () =>
                        setState(() => _showPassword = !_showPassword),
                    icon: Icon(
                      _showPassword ? LucideIcons.eyeOff : LucideIcons.eye,
                    ),
                  ),
                ),
              ),
            ],
            ExpansionTile(
              title: Text(s.chain('dns')),
              tilePadding: EdgeInsets.zero,
              childrenPadding: const EdgeInsets.only(bottom: 8),
              expandedCrossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                DropdownButtonFormField<String>(
                  key: const ValueKey('chain-proxy-dns-transport'),
                  initialValue: _dnsTransport,
                  isExpanded: true,
                  style: FieldDropdown.valueStyle(context),
                  iconSize: FieldDropdown.iconSize,
                  decoration: FieldDropdown.decoration(context),
                  items: [
                    for (final mode in [
                      if (_canEncrypt) ...['auto', 'doh'],
                      'tcp',
                    ])
                      DropdownMenuItem(
                        value: mode,
                        child: Text(s.chain('dns_$mode')),
                      ),
                  ],
                  onChanged: _busy
                      ? null
                      : (value) => setState(() => _dnsTransport = value!),
                ),
                const SizedBox(height: 8),
                HintText(
                  s.chain(
                    _dnsTransport == 'tcp' ? 'dns_inherit' : 'dns_auto_hint',
                  ),
                ),
                if (_dnsTransport != 'doh') const SizedBox(height: 12),
                if (_dnsTransport != 'doh')
                  tvTextField(
                    key: const ValueKey('chain-proxy-dns'),
                    controller: _dns,
                    textDirection: TextDirection.ltr,
                    enabled: !_busy,
                    maxLines: 3,
                    autocorrect: false,
                    enableSuggestions: false,
                    decoration: const InputDecoration(
                      hintText: '1.1.1.1\n2606:4700:4700::1111',
                    ),
                  ),
              ],
            ),
            if (_error != null)
              WarningBanner(
                key: const ValueKey('chain-proxy-error'),
                title: s.get('error_generic'),
                message: _error!,
                danger: true,
              ),
            if (_busy) const LinearProgressIndicator(),
          ],
        ),
        actions: [
          TextButton(
            onPressed: _busy ? null : () => Navigator.pop(context),
            child: Text(s.chain('cancel')),
          ),
          OutlinedButton(
            key: const ValueKey('chain-proxy-save'),
            onPressed: _busy ? null : _save,
            child: Text(s.chain('save_import')),
          ),
          FilledButton(
            key: const ValueKey('chain-proxy-save-select'),
            onPressed: _busy ? null : () => _save(select: true),
            child: Text(s.chain('save_select')),
          ),
        ],
      ),
    );
  }
}
