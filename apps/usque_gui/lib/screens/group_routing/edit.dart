part of '../group_routing_screen.dart';

List<T> _move<T>(List<T> values, int from, int to) {
  final next = [...values];
  next.insert(to, next.removeAt(from));
  return next;
}

Widget _exitIcon(GroupExit exit) => switch (exit.kind) {
  GroupExitKind.country => CountryFlag(countryCode: exit.country),
  GroupExitKind.home => const Icon(LucideIcons.house),
  GroupExitKind.direct => const Icon(LucideIcons.arrowUpRight),
  GroupExitKind.reject => const Icon(LucideIcons.ban),
  _ => const Icon(LucideIcons.link),
};

/// Keep explicit move controls for the keyboard, screen readers and TV.
class _OrderedLine extends StatelessWidget {
  const _OrderedLine({
    super.key,
    required this.label,
    required this.summary,
    required this.strings,
    required this.index,
    required this.length,
    required this.onTap,
    required this.move,
    required this.delete,
    this.leading,
  });
  final String label, summary;
  final AppStrings strings;
  final int index, length;
  final Widget? leading;
  final VoidCallback? onTap;
  final ValueChanged<int> move;
  final VoidCallback delete;

  @override
  Widget build(BuildContext context) {
    Widget primary({Widget? trailing}) => ListTile(
      contentPadding: const EdgeInsetsDirectional.only(start: 16, end: 4),
      leading: leading,
      title: Text(label),
      subtitle: Text(summary),
      trailing: trailing,
      onTap: onTap,
    );
    final actions = Wrap(
      children: [
        if (index > 0)
          IconButton(
            tooltip: '${strings.get('gr_up')} · $label',
            onPressed: () => move(index - 1),
            icon: const Icon(LucideIcons.arrowUp, size: 18),
          ),
        if (index < length - 1)
          IconButton(
            tooltip: '${strings.get('gr_down')} · $label',
            onPressed: () => move(index + 1),
            icon: const Icon(LucideIcons.arrowDown, size: 18),
          ),
        IconButton(
          tooltip: '${strings.get('delete')} · $label',
          onPressed: delete,
          icon: const Icon(LucideIcons.trash2, size: 18),
        ),
      ],
    );
    return LayoutBuilder(
      builder: (context, box) {
        final compact =
            box.maxWidth < 510 ||
            MediaQuery.textScalerOf(context).scale(14) > 21;
        if (compact) {
          return primary(
            trailing: PopupMenuButton<int>(
              tooltip:
                  '${MaterialLocalizations.of(context).moreButtonTooltip} · $label',
              onSelected: (value) => value < 0 ? delete() : move(value),
              itemBuilder: (_) => [
                if (index > 0)
                  PopupMenuItem(
                    value: index - 1,
                    child: Text(strings.get('gr_up')),
                  ),
                if (index < length - 1)
                  PopupMenuItem(
                    value: index + 1,
                    child: Text(strings.get('gr_down')),
                  ),
                if (length > 1) const PopupMenuDivider(),
                PopupMenuItem(value: -1, child: Text(strings.get('delete'))),
              ],
            ),
          );
        }
        return Padding(
          padding: const EdgeInsetsDirectional.only(end: 8),
          child: Row(
            children: [
              Expanded(child: primary()),
              actions,
            ],
          ),
        );
      },
    );
  }
}

bool _validName(String text) =>
    text.isNotEmpty &&
    text.length <= 128 &&
    utf8.encode(text).length <= 128 &&
    !text.runes.any((r) => r < 32 || (r >= 127 && r <= 159));

class _GroupEditor extends StatefulWidget {
  const _GroupEditor({
    required this.app,
    this.initial,
    this.suggestedName,
    this.policyOnly = false,
    required this.profiles,
  });
  final AppController app;
  final RoutingGroup? initial;
  final String? suggestedName;
  final bool policyOnly;
  final Map<String, String> profiles;
  @override
  State<_GroupEditor> createState() => _GroupEditorState();
}

class _GroupEditorState extends State<_GroupEditor> {
  late RoutingGroup group =
      widget.initial ??
      RoutingGroup(
        id: newOperationUuid(),
        name: widget.suggestedName ?? '',
        primary: const GroupExit.home(),
      );
  late final _name = TextEditingController(text: group.name);
  AppStrings get s => widget.app.strings;
  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  Future<void> _choose({bool backup = false}) async {
    FocusScope.of(context).unfocus();
    final target = await pickGroupExit(
      context,
      widget.app,
      current: backup ? null : group.primary,
      backup: backup,
      chainOnly: backup && group.primary.country != null,
    );
    if (!mounted || target == null) return;
    if (backup && (target == group.primary || group.backups.contains(target))) {
      _tell(context, s.get('routing_duplicate'));
      return;
    }
    setState(() {
      group = backup
          ? group.updated(backups: [...group.backups, target])
          : group.updated(
              primary: target,
              backups: group.primary == target ? group.backups : const [],
            );
    });
  }

  @override
  Widget build(BuildContext context) {
    final valid =
        _validName(_name.text.trim()) &&
        (!widget.policyOnly || group.primary.hasPath);
    final strict = group.primary.country != null;
    final existing = widget.initial;
    final dirty = existing == null
        ? _name.text.isNotEmpty ||
              group.primary.kind != GroupExitKind.home ||
              (usesDesktopShell && !group.enabled)
        : _name.text.trim() != existing.name ||
              jsonEncode(existing.toMap()) != jsonEncode(group.toMap());
    return UnsavedChangesGuard(
      strings: s,
      dirty: dirty,
      saving: false,
      child: SubPage(
        title: existing == null ? s.get('gr_new') : existing.name,
        backLabel: s.get('back'),
        contentWidth: 680,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (!widget.policyOnly)
              FormGroup(
                title: s.get('gr_groups'),
                children: [
                  tvTextField(
                    key: const ValueKey('group-name'),
                    controller: _name,
                    maxLength: 128,
                    decoration: InputDecoration(
                      labelText: s.get('gr_name'),
                      errorText: !valid && _name.text.isNotEmpty
                          ? s.get('gr_name_error')
                          : null,
                      errorMaxLines: 6,
                    ),
                    onChanged: (_) => setState(() {}),
                  ),
                  SwitchListTile.adaptive(
                    contentPadding: EdgeInsets.zero,
                    title: Text(s.get(group.enabled ? 'on' : 'off')),
                    value: group.enabled,
                    onChanged: (v) =>
                        setState(() => group = group.updated(enabled: v)),
                  ),
                ],
              ),
            _gap,
            ContentGroup(
              title: s.get('gr_primary'),
              hint: strict
                  ? s.get('gr_strict')
                  : group.primary.hasPath
                  ? s.get('gr_scope')
                  : null,
              children: [
                ListTile(
                  key: const ValueKey('group-primary'),
                  leading: _exitIcon(group.primary),
                  title: Text(_exitName(s, group.primary, widget.profiles)),
                  trailing: const Icon(LucideIcons.chevronRight),
                  onTap: _choose,
                ),
                if (group.primary.hasPath && !widget.policyOnly)
                  SwitchListTile(
                    key: const ValueKey('group-require-udp'),
                    title: Text(s.get('gr_udp')),
                    subtitle: Text(s.get('gr_udp_hint')),
                    value: group.requireUdp,
                    onChanged: (value) => setState(
                      () => group = group.updated(requireUdp: value),
                    ),
                  ),
              ],
            ),
            if (group.primary.hasPath) ...[
              _gap,
              ContentGroup(
                title: s.get('gr_backups'),
                children: [
                  for (final (i, backup) in group.backups.indexed)
                    _OrderedLine(
                      key: ValueKey(backup),
                      label: _exitName(s, backup, widget.profiles),
                      summary: '${s.get('gr_backups')} · ${i + 1}',
                      strings: s,
                      index: i,
                      length: group.backups.length,
                      leading: _exitIcon(backup),
                      onTap: null,
                      move: (to) => setState(
                        () => group = group.updated(
                          backups: _move(group.backups, i, to),
                        ),
                      ),
                      delete: () => setState(
                        () => group = group.updated(
                          backups: [...group.backups]..removeAt(i),
                        ),
                      ),
                    ),
                  LinkRow(
                    key: const ValueKey('group-add-backup'),
                    icon: LucideIcons.plus,
                    title: s.get('gr_backups'),
                    onTap: group.backups.length >= 8
                        ? null
                        : () => _choose(backup: true),
                  ),
                ],
              ),
            ],
            _gap,
            if (widget.app.snapshot.isConnected &&
                existing != null &&
                existing.primary != group.primary)
              HintText(s.get('gr_stop')),
            if (existing != null &&
                existing.backups.isNotEmpty &&
                existing.primary != group.primary)
              HintText(s.get('gr_backup_reset')),
            if (widget.policyOnly && !group.primary.hasPath)
              HintText(s.get('gr_shared_hint')),
            HintText(s.get('changes_apply_hint')),
            _gap,
            FilledButton.icon(
              key: const ValueKey('group-finish'),
              icon: const Icon(LucideIcons.check),
              label: Text(s.get('continue')),
              onPressed: valid
                  ? () => Navigator.pop(
                      context,
                      group.updated(name: _name.text.trim()),
                    )
                  : null,
            ),
          ],
        ),
      ),
    );
  }
}

Future<String?> _text(
  BuildContext context,
  AppStrings s,
  String title, {
  String value = '',
  bool multiline = false,
  bool url = false,
}) async {
  var entered = value;
  final form = GlobalKey<FormState>();
  return showDialog<String>(
    context: context,
    builder: (ctx) => UsqueDialog(
      icon: url ? LucideIcons.link : LucideIcons.pencil,
      title: title,
      scrollTitle: true,
      content: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (url) ...[Text(s.get('gr_trust')), _gap],
          Form(
            key: form,
            child: tvTextFormField(
              key: const ValueKey('group-text'),
              maxLength: url || multiline ? null : 128,
              validator: url || multiline
                  ? null
                  : (text) => _validName((text ?? '').trim())
                        ? null
                        : s.get('gr_name_error'),
              initialValue: value,
              onChanged: (text) => entered = text,
              maxLines: multiline ? 5 : 1,
              autocorrect: false,
              enableSuggestions: false,
              enableIMEPersonalizedLearning: false,
              textDirection: url || multiline ? TextDirection.ltr : null,
              keyboardType: url ? TextInputType.url : null,
              decoration: InputDecoration(
                errorMaxLines: 6,
                hintText: url
                    ? 'https://example.com/service.mrs'
                    : multiline
                    ? 'example.com'
                    : s.get('gr_name'),
              ),
            ),
          ),
        ],
      ),
      actions: [
        TextButton(
          onPressed: () => Navigator.pop(ctx),
          child: Text(s.get('cancel')),
        ),
        FilledButton(
          onPressed: () {
            if (form.currentState?.validate() == true) {
              Navigator.pop(ctx, entered.trim());
            }
          },
          child: Text(s.get('continue')),
        ),
      ],
    ),
  );
}
