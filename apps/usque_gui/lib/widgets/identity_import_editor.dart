import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/user_facing_errors.dart';
import '../services/engine_client.dart';
import '../services/zero_trust_callback.dart';
import '../state/app_controller.dart';
import 'common.dart';
import 'tv_text_input.dart';
import 'usque_dialog.dart';

/// Which account the imported file will fill.
enum IdentityImportTarget {
  /// A new account. Only the user can say whether the file is Zero Trust.
  newAccount,

  /// An existing Consumer account that needs an identity.
  consumer,

  /// An existing Zero Trust account that needs an identity.
  zeroTrust,
}

/// What the editor collected. The file is still owned by the editor; the
/// caller reads it for the request and the editor wipes it afterwards.
class IdentityImportDraft {
  const IdentityImportDraft({required this.file, this.teamName});

  final IdentityConfigurationFile file;

  /// The organization for a Zero Trust file; null for a Consumer file.
  final String? teamName;
}

/// Chooses one `config.json` and, for Zero Trust, the organization it belongs
/// to. Nothing here parses the file: the Engine validates and applies it.
class IdentityImportEditor extends StatefulWidget {
  const IdentityImportEditor({
    required this.controller,
    required this.enabled,
    this.target = IdentityImportTarget.newAccount,
    this.boundTeam = '',
    this.onValidityChanged,
    super.key,
  });

  final AppController controller;
  final bool enabled;
  final IdentityImportTarget target;

  /// The organization a Zero Trust account is already bound to. When known it
  /// cannot be changed, because a file never moves an account elsewhere.
  final String boundTeam;
  final ValueChanged<bool>? onValidityChanged;

  @override
  State<IdentityImportEditor> createState() => IdentityImportEditorState();
}

class IdentityImportEditorState extends State<IdentityImportEditor> {
  late final TextEditingController _teamController;
  late final FocusNode _teamFocusNode;
  IdentityConfigurationFile? _file;
  String? _fileError;
  String? _teamError;
  bool _picking = false;
  bool _zeroTrust = false;
  bool? _reportedValidity;
  int _generation = 0;

  AppStrings get _strings => widget.controller.strings;

  bool get _zeroTrustAccount => switch (widget.target) {
    IdentityImportTarget.newAccount => _zeroTrust,
    IdentityImportTarget.consumer => false,
    IdentityImportTarget.zeroTrust => true,
  };

  bool get _teamLocked =>
      widget.target == IdentityImportTarget.zeroTrust &&
      widget.boundTeam.trim().isNotEmpty;

  /// A usable file is chosen and, for Zero Trust, the organization is valid.
  bool get isReady {
    final file = _file;
    if (file == null || !file.isUsable) return false;
    return !_zeroTrustAccount || _normalizedTeam() != null;
  }

  String? _normalizedTeam() =>
      ZeroTrustCallbackSession.tryNormalizeTeam(_teamController.text);

  @override
  void initState() {
    super.initState();
    _teamController = TextEditingController(text: widget.boundTeam);
    _teamFocusNode = FocusNode();
    WidgetsBinding.instance.addPostFrameCallback((_) => _emitValidity());
  }

  @override
  void didUpdateWidget(covariant IdentityImportEditor oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.boundTeam != widget.boundTeam &&
        _teamController.text == oldWidget.boundTeam) {
      _teamController.text = widget.boundTeam;
    }
    if (oldWidget.target != widget.target) _emitValidity();
  }

  @override
  void dispose() {
    _generation++;
    _file?.wipe();
    _file = null;
    _teamFocusNode.dispose();
    _teamController.dispose();
    super.dispose();
  }

  void _emitValidity() {
    if (!mounted) return;
    final ready = isReady;
    if (_reportedValidity == ready) return;
    _reportedValidity = ready;
    widget.onValidityChanged?.call(ready);
  }

  Future<void> _pick() async {
    if (_picking || !widget.enabled) return;
    final generation = ++_generation;
    setState(() {
      _picking = true;
      _fileError = null;
    });
    IdentityConfigurationFile? picked;
    try {
      picked = await widget.controller.pickIdentityConfiguration();
    } on Object catch (error) {
      if (!mounted || generation != _generation) return;
      setState(() {
        _picking = false;
        _fileError = userFacingError(_strings, error);
      });
      return;
    }
    if (!mounted || generation != _generation) {
      // The editor went away while the dialog was open.
      picked?.wipe();
      return;
    }
    // A cancelled dialog keeps whatever was chosen before.
    if (picked == null) {
      setState(() => _picking = false);
      return;
    }
    final chosen = picked;
    _file?.wipe();
    setState(() {
      _file = chosen;
      _picking = false;
      _fileError = chosen.isUsable
          ? null
          : userFacingFailure(_strings, code: chosen.errorCode);
    });
    _emitValidity();
  }

  /// The file and organization to submit, or null after showing what is
  /// missing. The file stays in the editor so a failed attempt can be retried.
  IdentityImportDraft? validateAndRead() {
    final file = _file;
    if (file == null || !file.isUsable) {
      setState(() {
        _fileError = file == null
            ? _strings.get('cfg_err_file_required')
            : userFacingFailure(_strings, code: file.errorCode);
      });
      _emitValidity();
      return null;
    }
    String? team;
    if (_zeroTrustAccount) {
      team = _normalizedTeam();
      if (team == null) {
        setState(() => _teamError = _strings.get('zero_trust_team_invalid'));
        _teamFocusNode.requestFocus();
        _emitValidity();
        return null;
      }
      _teamController.text = team;
    }
    return IdentityImportDraft(file: file, teamName: team);
  }

  /// Overwrites the chosen file. Call after a successful import, a method
  /// change or a cancelled dialog.
  void clearSensitive() {
    _generation++;
    _file?.wipe();
    _file = null;
    if (!mounted) return;
    setState(() {
      _fileError = null;
      _picking = false;
    });
    _emitValidity();
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final file = _file;
    final chosen = file != null && file.isUsable;
    final selector = widget.target == IdentityImportTarget.newAccount;
    return DialogGroup(
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: <Widget>[
          Align(
            alignment: AlignmentDirectional.centerStart,
            child: FilledButton.tonalIcon(
              onPressed: _picking || !widget.enabled ? null : _pick,
              icon: _picking
                  ? const SizedBox.square(
                      dimension: 16,
                      child: CircularProgressIndicator(strokeWidth: 2),
                    )
                  : const Icon(LucideIcons.fileInput),
              label: Text(
                _strings.get(chosen ? 'cfg_change_file' : 'cfg_choose_file'),
              ),
            ),
          ),
          const SizedBox(height: 8),
          Semantics(
            liveRegion: true,
            child: Text(
              file == null
                  ? _strings.get('cfg_file_none')
                  : '${_strings.get('cfg_file_selected')} ${file.name}',
              style: theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          ),
          if (_fileError != null) ...<Widget>[
            const SizedBox(height: 6),
            Text(
              _fileError!,
              style: theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.error,
              ),
            ),
          ],
          if (selector)
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              value: _zeroTrust,
              onChanged: widget.enabled
                  ? (value) {
                      setState(() {
                        _zeroTrust = value;
                        _teamError = null;
                      });
                      _emitValidity();
                    }
                  : null,
              title: Text(_strings.get('cfg_zero_trust_switch')),
              subtitle: Text(_strings.get('cfg_zero_trust_switch_hint')),
            ),
          if (_zeroTrustAccount) ...<Widget>[
            const SizedBox(height: 10),
            tvTextField(
              controller: _teamController,
              focusNode: _teamFocusNode,
              enabled: widget.enabled,
              readOnly: _teamLocked,
              autocorrect: false,
              enableSuggestions: false,
              textInputAction: TextInputAction.done,
              decoration: InputDecoration(
                labelText: _strings.get('zero_trust_team'),
                hintText: 'example-team',
                errorText: _teamError,
                errorMaxLines: 6,
                prefixIcon: const Icon(LucideIcons.building2),
              ),
              onChanged: (_) {
                setState(() => _teamError = null);
                _emitValidity();
              },
            ),
          ],
          const SizedBox(height: 12),
          Text(
            _strings.get(
              _zeroTrustAccount ? 'cfg_note_zero_trust' : 'cfg_note_consumer',
            ),
            style: theme.textTheme.bodySmall?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
          // A Consumer file's pair needs a free place in the scene library.
          if (!_zeroTrustAccount)
            ListenableBuilder(
              listenable: widget.controller.scenarios,
              builder: (context, _) => widget.controller.importSceneLibraryFull
                  ? Padding(
                      padding: const EdgeInsets.only(top: 10),
                      child: WarningBanner(
                        title: null,
                        message: _strings.get('cfg_scene_library_full'),
                      ),
                    )
                  : const SizedBox.shrink(),
            ),
        ],
      ),
    );
  }
}
