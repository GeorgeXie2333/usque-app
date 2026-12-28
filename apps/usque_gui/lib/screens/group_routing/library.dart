part of '../group_routing_screen.dart';

const _services = <String, String>{
  'openai': 'OpenAI',
  'anthropic': 'Anthropic',
  'github': 'GitHub',
  'telegram': 'Telegram',
  'whatsapp': 'WhatsApp',
  'signal': 'Signal',
  'discord': 'Discord',
  'line': 'LINE',
  'kakao': 'Kakao',
  'youtube': 'YouTube',
  'netflix': 'Netflix',
  'spotify': 'Spotify',
  'twitch': 'Twitch',
  'steam': 'Steam',
  'bbc': 'BBC',
  'bilibili': 'Bilibili',
  'aparat': 'Aparat',
  'naver': 'NAVER',
  'rakuten': 'Rakuten',
  'shopee': 'Shopee',
  'yandex': 'Yandex',
  'vk': 'VK',
  'google-gemini': 'Google Gemini',
  'github-copilot': 'GitHub Copilot',
  'onedrive': 'OneDrive',
  'icloud': 'iCloud',
  'googlefcm': 'Google FCM',
  'apple-tvplus': 'Apple TV+',
  'tiktok': 'TikTok',
  'x': 'X (Twitter)',
  'disney': 'Disney',
  'instagram': 'Instagram',
  'google': 'Google',
  'microsoft': 'Microsoft',
  'apple': 'Apple',
  'meta': 'Meta',
};
const _onlineServices = <String>[
  "youtube",
  "telegram",
  "google",
  "microsoft",
  "apple",
  "meta",
  "netflix",
  "github",
  "openai",
  "disney",
  "tiktok",
  "spotify",
];
const _aliases = <String, String>{
  'openai': 'chatgpt sora',
  'anthropic': 'claude',
  'github': 'copilot npm',
  'google-gemini': 'bard gemini ai',
  'googlefcm': 'push notification firebase',
  'apple-tvplus': 'tv plus apple tv+',
  'tiktok': 'tik tok 抖音',
  'x': 'twitter ツイッター',
  'meta': 'facebook instagram whatsapp',
  'microsoft': 'windows github office',
  'telegram': 'tg تلگرام телеграм',
  'youtube': 'yt 유튜브 ユーチューブ يوتيوب',
  'bilibili': '哔哩哔哩 嗶哩嗶哩 bilibili b站',
  'aparat': 'آپارات',
  'line': 'ライン',
  'kakao': '카카오톡 kakaotalk',
  'naver': '네이버',
  'rakuten': '楽天',
  'shopee': '蝦皮',
  'yandex': 'яндекс',
  'vk': 'вконтакте',
  'netflix': '넷플릭스 ネットフリックス 网飞 網飛',
};

class _Library extends StatefulWidget {
  const _Library({
    required this.app,
    required this.plan,
    required this.profiles,
    required this.extended,
  });
  final AppController app;
  final bool extended;
  final GroupRoutingPlan plan;
  final Map<String, String> profiles;
  @override
  State<_Library> createState() => _LibraryState();
}

class _LibraryState extends State<_Library> {
  String _search = '';
  bool busy = false;
  bool _transferring = false;
  double? _progress;
  String? failure;
  AppStrings get s => widget.app.strings;

  Future<void> _bind(RuleSource source, String name, bool ip) async {
    final group = await _pickGroup(
      context,
      widget.app,
      widget.plan,
      widget.profiles,
      name: name,
    );
    if (!mounted || group == null) return;
    Navigator.pop(
      context,
      widget.plan.replace(group).add(source, name, group.id, ip: ip),
    );
  }

  Future<void> _service(String key, {bool online = false}) async {
    final name = _services[key]!;
    if (!widget.extended) {
      await _bind(RuleSource.builtin(key), name, false);
      return;
    }
    final ipKey = key == 'x' ? 'twitter' : key;
    final supportsIp =
        _geoServices.containsKey(ipKey) && widget.plan.bindings.length < 127;
    final domainUrl =
        'https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/meta/geo/geosite/$key.mrs';
    final ipUrl =
        'https://raw.githubusercontent.com/Loyalsoldier/geoip/release/mrs/$ipKey.mrs';
    var includeIp = false;
    var real = false;
    final accepted = await showDialog<bool>(
      context: context,
      builder: (ctx) => StatefulBuilder(
        builder: (ctx, change) => UsqueDialog(
          title: name,
          icon: LucideIcons.layers3,
          width: 580,
          scrollTitle: true,
          subtitle: online
              ? 'MetaCubeX · GeoSite · MRS'
              : 'V2Fly · 2c22408b · MRS',
          content: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              ListTile(
                title: Text(s.get('gr_domains')),
                leading: const Icon(LucideIcons.check),
                subtitle: Text(online ? domainUrl : s.get('gr_literal')),
              ),
              if (supportsIp)
                CheckboxListTile(
                  key: const ValueKey('service-ip'),
                  value: includeIp,
                  title: const Text('Loyalsoldier · GeoIP'),
                  subtitle: Text(s.get('gr_shared_ip')),
                  onChanged: (v) => change(() => includeIp = v == true),
                ),
              if (includeIp)
                Text(
                  ipUrl,
                  textDirection: TextDirection.ltr,
                  style: Theme.of(ctx).textTheme.bodySmall,
                ),
              CheckboxListTile(
                key: const ValueKey('service-real'),
                value: real,
                title: Text(s.get('gr_answer_real')),
                subtitle: Text(s.get('gr_no_direct')),
                onChanged: (v) => change(() => real = v == true),
              ),
              if (online && includeIp) HintText(s.get('gr_pair_hint')),
              if (online || includeIp) HintText(s.get('gr_trust')),
            ],
          ),
          actions: [
            _cancel(ctx, s),
            FilledButton(
              onPressed: () => Navigator.pop(ctx, true),
              child: Text(
                s.get(online || includeIp ? 'gr_subscribe' : 'continue'),
              ),
            ),
          ],
        ),
      ),
    );
    if (!mounted || accepted != true) return;
    final group = await _pickGroup(
      context,
      widget.app,
      widget.plan,
      widget.profiles,
      name: name,
    );
    if (!mounted || group == null) return;
    setState(() {
      busy = true;
      _transferring = online || includeIp;
      failure = null;
    });
    try {
      final app = widget.app;
      var domain = RuleSource.builtin(key);
      if (online) {
        final result = await app.groupCommand({
          'op': 'subscribe',
          'url': domainUrl,
        });
        if (!mounted) return;
        if (result['kind'] != 'domain') {
          throw const EngineException('MRS_TYPE_CHANGED', 'Wrong type');
        }
        domain = RuleSource.fromMap(result['source'] as Map);
      }
      final initial = widget.plan;
      var next = initial.replace(group).add(domain, name, group.id);
      final domainId = next.domains
          .firstWhere((e) => !initial.domains.contains(e))
          .id;
      if (real) {
        next = next.copyWith(
          options: next.extras.preference(domainId, DnsAnswer.real),
        );
      }
      if (includeIp) {
        final result = await app.groupCommand({
          'op': 'subscribe',
          'geoip': ipKey,
        });
        if (!mounted) return;
        final source = RuleSource.fromMap(result['source'] as Map);
        if (result['kind'] != 'ipcidr' || source.geoip != ipKey) {
          throw const EngineException('MRS_TYPE_CHANGED', 'Wrong type');
        }
        next = next.add(source, '$name · IP', group.id, ip: true);
        if (online) {
          final ipId = next.ips.firstWhere((e) => !initial.ips.contains(e)).id;
          next = next.copyWith(
            options: next.extras.copyWith(
              bundles: [
                ...next.extras.bundles,
                RoutingLink(
                  id: newOperationUuid(),
                  name: name,
                  members: [domainId, ipId],
                ),
              ],
            ),
          );
        }
      }
      if (mounted) Navigator.pop(context, next);
    } on Object catch (e) {
      if (mounted) setState(() => failure = _failure(s, e));
    } finally {
      if (mounted) {
        setState(() {
          busy = false;
          _transferring = false;
        });
      }
    }
  }

  Future<void> _external(bool subscription, {String? geoip}) async {
    if (busy) return;
    setState(() {
      busy = true;
      failure = null;
      _progress = null;
    });
    try {
      final app = widget.app;
      Map<String, Object?>? result;
      String? suggested;
      if (geoip != null) {
        final title = _geoName(s, geoip);
        final accepted = await showDialog<bool>(
          context: context,
          builder: (ctx) => UsqueDialog(
            icon: LucideIcons.globe,
            title: title,
            subtitle: 'Loyalsoldier/geoip · MRS · ${s.get('gr_auto')}',
            content: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(s.get('gr_region_hint')),
                _small,
                Text(s.get('gr_trust')),
                _small,
                Text(
                  'raw.githubusercontent.com/Loyalsoldier/geoip/release/mrs/${geoip.toLowerCase()}.mrs',
                  textDirection: TextDirection.ltr,
                  style: Theme.of(ctx).textTheme.bodySmall,
                ),
              ],
            ),
            actions: [
              TextButton(
                onPressed: () => Navigator.pop(ctx, false),
                child: Text(s.get('cancel')),
              ),
              FilledButton(
                onPressed: () => Navigator.pop(ctx, true),
                child: Text(s.get('gr_subscribe')),
              ),
            ],
          ),
        );
        if (!mounted || accepted != true) return;
        setState(() => _transferring = true);
        result = await app.groupCommand({'op': 'subscribe', 'geoip': geoip});
      } else if (subscription) {
        final url = await _text(context, s, s.get('gr_subscribe'), url: true);
        if (!mounted || url == null || url.isEmpty) return;
        setState(() => _transferring = true);
        result = await app.groupCommand({'op': 'subscribe', 'url': url});
      } else {
        final picked = await pickMrsRuleSet();
        if (picked == null) return;
        suggested = picked.name;
        final file = picked.bytes;
        try {
          if (!mounted) return;
          if (widget.extended &&
              file.first != 0x28 &&
              file.length <= 96 * 1024) {
            final content = utf8.decode(file);
            final next = await _page<GroupRoutingPlan>(
              context,
              _TargetImport(
                app: app,
                plan: widget.plan,
                profiles: widget.profiles,
                file: content,
              ),
            );
            if (mounted && next != null) Navigator.pop(context, next);
            return;
          }
          setState(() => _transferring = true);
          await app.withControlOperation(() async {
            final ticket = newOperationUuid();
            const step = 72 * 1024;
            for (var i = 0; i < file.length; i += step) {
              if (!mounted) return;
              final end = (i + step).clamp(0, file.length);
              result = await app.groupCommand({
                'op': 'import',
                'ticket': ticket,
                'offset': i,
                'last': end == file.length,
                'chunk': base64Encode(Uint8List.sublistView(file, i, end)),
              });
              if (mounted) setState(() => _progress = end / file.length);
            }
          });
        } finally {
          file.fillRange(0, file.length, 0);
        }
      }
      final receipt = result;
      if (!mounted || receipt == null) return;
      setState(() => _transferring = false);
      final source = RuleSource.fromMap(receipt['source'] as Map);
      final ip = receipt['kind'] == 'ipcidr';
      if (geoip != null && (!ip || source.geoip != geoip)) {
        throw const EngineException('MRS_INVALID', 'Unexpected IP category.');
      }
      final name = await _text(
        context,
        s,
        '${ip ? 'IP' : s.get('gr_domains')} · ${receipt['count']}',
        value: geoip == null
            ? suggested ?? 'MRS · ${source.digest!.substring(0, 8)}'
            : 'GeoIP · ${_geoName(s, geoip)}',
      );
      if (!mounted || name == null || name.isEmpty) return;
      if (widget.extended && geoip == null) {
        final purpose = await _purpose(context, s, ip);
        if (!mounted || purpose == null) return;
        if (purpose) {
          if (widget.plan.extras.filters.length >= 16) {
            throw const EngineException('MRS_LIMIT', 'Filter capacity');
          }
          final f = CompatibilityList(
            id: newOperationUuid(),
            kind: ip ? FilterType.address : FilterType.domain,
            name: name,
            source: source,
          );
          Navigator.pop(
            context,
            widget.plan.copyWith(
              options: widget.plan.extras.copyWith(
                filters: [...widget.plan.extras.filters, f],
              ),
            ),
          );
          return;
        }
      }
      await _bind(source, name, ip);
    } on Object catch (e) {
      if (mounted) setState(() => failure = _failure(s, e));
    } finally {
      if (mounted) {
        setState(() {
          busy = false;
          _transferring = false;
        });
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final entries = _services.entries
        .take(widget.extended ? _services.length : 22)
        .where(
          (e) => '${e.key} ${e.value} ${_aliases[e.key] ?? ''}'
              .toLowerCase()
              .contains(_search),
        )
        .toList();
    return SubPage(
      title: s.get('gr_library'),
      backLabel: s.get('back'),
      contentWidth: 720,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          ContentList(
            children: [
              LinkRow(
                key: const ValueKey('geoip-library'),
                icon: LucideIcons.globe,
                title: s.get('gr_region'),
                subtitle: 'Loyalsoldier · GeoIP · MRS',
                onTap: busy
                    ? null
                    : () async {
                        final key = await _page<String>(
                          context,
                          _GeoIpCatalog(s: s),
                        );
                        if (mounted && key != null) {
                          await _external(true, geoip: key);
                        }
                      },
              ),
              LinkRow(
                icon: LucideIcons.fileUp,
                title: s.get('gr_local'),
                subtitle: widget.extended
                    ? 'MRS · 16 MiB / TXT · YAML · 96 KiB'
                    : 'MRS · 16 MiB',
                onTap: busy ? null : () => _external(false),
              ),
              LinkRow(
                icon: LucideIcons.link,
                title: s.get('gr_subscribe'),
                subtitle: s.get('gr_auto'),
                onTap: busy ? null : () => _external(true),
              ),
            ],
          ),
          _small,
          HintText(s.get('gr_literal')),
          if (_transferring) LinearProgressIndicator(value: _progress),
          if (failure != null) ...[
            _small,
            Text(
              failure!,
              style: TextStyle(color: Theme.of(context).colorScheme.error),
            ),
          ],
          _gap,
          tvTextField(
            key: const ValueKey('service-search'),
            onChanged: (text) =>
                setState(() => _search = text.trim().toLowerCase()),
            decoration: InputDecoration(
              labelText: s.get('routing_search'),
              prefixIcon: const Icon(LucideIcons.search),
            ),
          ),
          _gap,
          ContentGroup(
            title: s.get('gr_builtins'),
            hint: 'V2Fly · domain-list-community · 2c22408b · MIT',
            children: [
              for (final entry in entries)
                LinkRow(
                  key: ValueKey('service-${entry.key}'),
                  icon: LucideIcons.layers3,
                  title: entry.value,
                  subtitle: entry.key == 'openai'
                      ? 'ChatGPT · Sora'
                      : entry.key == 'anthropic'
                      ? 'Claude'
                      : null,
                  onTap: busy ? null : () => _service(entry.key),
                ),
            ],
          ),
          if (widget.extended &&
              entries.any((e) => _onlineServices.contains(e.key))) ...[
            _gap,
            ContentGroup(
              title: 'MetaCubeX · GeoSite',
              hint: s.get('gr_auto'),
              children: [
                for (final entry in entries.where(
                  (e) => _onlineServices.contains(e.key),
                ))
                  LinkRow(
                    key: ValueKey('online-${entry.key}'),
                    icon: LucideIcons.cloudDownload,
                    title: entry.value,
                    subtitle: s.get('gr_subscribe'),
                    onTap: busy
                        ? null
                        : () => _service(entry.key, online: true),
                  ),
              ],
            ),
          ],
          if (entries.isEmpty)
            ContentGroup(
              title: s.get('routing_search'),
              children: [
                Padding(
                  padding: const EdgeInsets.all(16),
                  child: Text(s.get('routing_search')),
                ),
              ],
            ),
        ],
      ),
    );
  }
}

Future<bool?> _purpose(BuildContext context, AppStrings s, bool ip) =>
    showDialog<bool>(
      context: context,
      builder: (ctx) => UsqueDialog(
        icon: LucideIcons.listFilter,
        title: s.get('gr_purpose'),
        scrollTitle: true,
        content: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            _dialogLink(
              icon: LucideIcons.route,
              title: s.get('gr_rules'),
              subtitle: s.get('gr_order'),
              onTap: () => Navigator.pop(ctx, false),
            ),
            _dialogLink(
              icon: LucideIcons.globe,
              title: s.get(ip ? 'gr_special' : 'gr_compat'),
              subtitle: s.get(ip ? 'gr_private_ip_hint' : 'gr_no_direct'),
              onTap: () => Navigator.pop(ctx, true),
            ),
          ],
        ),
        actions: [_cancel(ctx, s)],
      ),
    );

class _RuleList extends StatefulWidget {
  const _RuleList({
    required this.app,
    required this.plan,
    required this.onChange,
    required this.onAdd,
    required this.live,
  });
  final AppController app;
  final GroupRoutingPlan plan;
  final ValueChanged<GroupRoutingPlan> onChange;
  final VoidCallback? onAdd;
  final _Observation live;
  @override
  State<_RuleList> createState() => _RuleListState();
}

class _RuleListState extends State<_RuleList> {
  bool _ip = false;
  @override
  void didUpdateWidget(_RuleList old) {
    super.didUpdateWidget(old);
    if (widget.plan.ips.length > old.plan.ips.length) _ip = true;
    if (widget.plan.domains.length > old.plan.domains.length) _ip = false;
  }

  bool _working = false;
  AppStrings get s => widget.app.strings;
  List<RuleBinding> get entries => _ip ? widget.plan.ips : widget.plan.domains;
  void _update(List<RuleBinding> next) => widget.onChange(
    _ip ? widget.plan.copyWith(ips: next) : widget.plan.copyWith(domains: next),
  );

  Future<void> _open(RuleBinding row) async {
    final source = row.source;
    final online = source.kind == GroupSourceKind.https;
    final saved = widget.app.activeProfile.groupRouting;
    final known =
        saved != null &&
        [...saved.domains, ...saved.ips].any((b) => b.id == row.id);
    final edit = await showDialog<String>(
      context: context,
      builder: (ctx) => UsqueDialog(
        icon: LucideIcons.layers3,
        title: row.name,
        subtitle: [
          if (source.kind == GroupSourceKind.builtin)
            'V2Fly · ${source.service}',
          if (source.geoip case final key?)
            'Loyalsoldier · ${_geoName(s, key)}',
          if (source.digest case final hash?)
            'MRS · ${hash.substring(0, hash.length.clamp(0, 12))}',
          if (online) s.get('gr_auto'),
        ].join(' · '),
        content: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (widget.live.checked[source.subscriptionId]
                case final String status)
              HintText(status),
            SwitchListTile(
              title: Text(s.get(row.enabled ? 'on' : 'off')),
              value: row.enabled,
              onChanged: (_) => Navigator.pop(ctx, 'toggle'),
            ),
            LinkRow(
              key: const ValueKey('rule-rename'),
              icon: LucideIcons.pencil,
              title: s.chain('rename'),
              onTap: () => Navigator.pop(ctx, 'rename'),
            ),
            if (widget.live.version == 2 && !_ip)
              LinkRow(
                icon: LucideIcons.globe,
                title: s.get('gr_service_dns'),
                subtitle: _dnsLabel(s, widget.plan.extras.serviceDns[row.id]),
                onTap: () => Navigator.pop(ctx, 'dns'),
              ),
            if (widget.live.version == 2 &&
                source.geoip == null &&
                widget.plan.extras.bundle(row.id) == null &&
                widget.plan.extras.filters.length < 16)
              LinkRow(
                icon: LucideIcons.listFilter,
                title: s.get(_ip ? 'gr_special' : 'gr_compat'),
                subtitle: s.get('gr_convert'),
                onTap: () => Navigator.pop(ctx, 'convert'),
              ),
            if (online && known) ...[
              LinkRow(
                icon: LucideIcons.refreshCw,
                title: s.get('gr_refresh'),
                onTap: () => Navigator.pop(ctx, 'refresh'),
              ),
              if (source.previous != null)
                LinkRow(
                  icon: LucideIcons.history,
                  title: s.get('gr_previous'),
                  onTap: () => Navigator.pop(ctx, 'rollback'),
                ),
            ],
            _small,
            for (final group in widget.plan.groups)
              ListTile(
                leading: _exitIcon(group.primary),
                title: Text(group.name),
                selected: group.id == row.group,
                trailing: group.id == row.group
                    ? const Icon(LucideIcons.check)
                    : null,
                onTap: () => Navigator.pop(ctx, group.id),
              ),
          ],
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.pop(ctx),
            child: Text(s.get('cancel')),
          ),
        ],
      ),
    );
    if (!mounted || edit == null) return;
    if (edit == 'dns') {
      final opt = await _servicePreference(
        context,
        s,
        widget.plan.extras,
        row.id,
      );
      if (mounted && opt != null) {
        widget.onChange(widget.plan.copyWith(options: opt));
      }
      return;
    }
    if (edit == 'convert') {
      final ok = await confirmExitChange(
        context,
        s,
        s.get('gr_convert'),
        title: s.get('gr_purpose'),
        icon: LucideIcons.listFilter,
      );
      if (!mounted || !ok) return;
      final value = widget.plan;
      final filter = CompatibilityList(
        id: row.id,
        kind: _ip ? FilterType.address : FilterType.domain,
        name: row.name,
        enabled: row.enabled,
        source: row.source,
      );
      widget.onChange(
        value.copyWith(
          domains: value.domains.where((b) => b.id != row.id).toList(),
          ips: value.ips.where((b) => b.id != row.id).toList(),
          options: value.extras.copyWith(
            filters: [...value.extras.filters, filter],
          ),
        ),
      );
      return;
    }
    final index = entries.indexWhere((e) => e.id == row.id);
    if (index < 0) return;
    try {
      final RuleBinding changed;
      if (edit == 'refresh' || edit == 'rollback') {
        setState(() => _working = true);
        final result = await widget.app.groupCommand({
          'op': edit,
          'id': row.id,
        });
        if (!mounted) return;
        widget.onChange(_refreshSources(widget.plan, row.id, result));
        return;
      } else if (edit == 'rename') {
        final name = await _text(
          context,
          s,
          s.chain('rename'),
          value: row.name,
        );
        if (!mounted || name == null || name == row.name) return;
        changed = row.updated(name: name);
      } else if (edit == 'toggle') {
        changed = row.updated(enabled: !row.enabled);
      } else {
        changed = row.updated(group: edit);
      }
      if (mounted && index < entries.length && entries[index].id == row.id) {
        final next = [...entries];
        next[index] = changed;
        _update(next);
      }
    } on Object catch (e) {
      if (mounted) _tell(context, _failure(s, e));
    } finally {
      if (mounted && _working) setState(() => _working = false);
    }
  }

  @override
  Widget build(BuildContext context) => ContentGroup(
    title: s.get('gr_rules'),
    hint: [
      s.get('gr_order'),
      if (_observeSession(widget.app.snapshot)) s.get('gr_rule_effect'),
    ].join(' '),
    children: [
      Padding(
        padding: const EdgeInsets.all(12),
        child: SegmentedButton<bool>(
          showSelectedIcon: false,
          segments: [
            ButtonSegment(
              value: false,
              label: Text(
                '${s.get('gr_domains')} · ${widget.plan.domains.length}',
              ),
            ),
            ButtonSegment(
              value: true,
              label: Text('IP · ${widget.plan.ips.length}'),
            ),
          ],
          selected: {_ip},
          onSelectionChanged: _working
              ? null
              : (value) => setState(() => _ip = value.first),
        ),
      ),
      if (_working) const LinearProgressIndicator(),
      if (entries.isNotEmpty)
        ReorderableListView.builder(
          shrinkWrap: true,
          physics: const NeverScrollableScrollPhysics(),
          buildDefaultDragHandles: false,
          itemCount: entries.length,
          onReorderItem: (from, to) => _update(_move(entries, from, to)),
          itemBuilder: (context, i) {
            final item = entries[i];
            final group = widget.plan.group(item.group);
            return _OrderedLine(
              key: ValueKey(item.id),
              label: item.name,
              strings: s,
              summary: [
                if (group != null && group.name != item.name) group.name,
                if (group != null && group.name == item.name)
                  _exitName(s, group.primary, const {}),
                if (!item.enabled || group?.enabled != true) s.get('off'),
                if (item.source.kind == GroupSourceKind.https) s.get('gr_auto'),
                if (item.source.geoip != null) 'Loyalsoldier',
              ].join(' · '),
              leading: ReorderableDragStartListener(
                index: i,
                enabled: !_working,
                child: Padding(
                  padding: const EdgeInsets.symmetric(vertical: 10),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      const Icon(LucideIcons.gripVertical, size: 16),
                      Text('${i + 1}'),
                    ],
                  ),
                ),
              ),
              index: i,
              length: entries.length,
              onTap: _working ? null : () => _open(item),
              move: (to) => _update(_move(entries, i, to)),
              delete: () async {
                if (widget.live.version == 2 &&
                    !await _confirmRemove(context, s, item.name)) {
                  return;
                }
                if (mounted) {
                  _update(entries.where((v) => v.id != item.id).toList());
                }
              },
            );
          },
        ),
      LinkRow(
        key: const ValueKey('open-rule-library'),
        icon: LucideIcons.plus,
        title: s.get('gr_library'),
        subtitle: '${s.get('gr_builtins')} · MRS · HTTPS',
        onTap: _working ? null : widget.onAdd,
      ),
    ],
  );
}
