import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/usque_motion.dart';
import '../models/app_models.dart';
import '../services/engine_client.dart';
import '../state/app_controller.dart';
import 'common.dart';
import 'form_reveal.dart';
import 'identity_import_editor.dart';
import 'tv_text_input.dart';
import 'usque_dialog.dart';
import 'zero_trust_enrollment_editor.dart';

Future<bool> showProfileIdentityDialog(
  BuildContext context, {
  required AppController controller,
  UsqueProfile? profile,
}) async {
  return await showDialog<bool>(
        context: context,
        barrierDismissible: false,
        builder: (context) =>
            _ProfileIdentityDialog(controller: controller, profile: profile),
      ) ??
      false;
}

class _ProfileIdentityDialog extends StatefulWidget {
  const _ProfileIdentityDialog({required this.controller, this.profile});

  final AppController controller;
  final UsqueProfile? profile;

  @override
  State<_ProfileIdentityDialog> createState() => _ProfileIdentityDialogState();
}

class _ProfileIdentityDialogState extends State<_ProfileIdentityDialog> {
  late final TextEditingController _nameController;
  late final TextEditingController _licenseController;
  late final FocusNode _nameFocusNode;
  late final FocusNode _licenseFocusNode;
  final _zeroTrustKey = GlobalKey<ZeroTrustEnrollmentEditorState>();
  final _importKey = GlobalKey<IdentityImportEditorState>();
  late int _step;
  IdentityProvisioningMethod _method = IdentityProvisioningMethod.register;
  String? _nameError;
  String? _licenseError;
  String? _operationError;
  bool _useP384 = false;
  bool _showLicense = false;
  bool _submitting = false;

  AppStrings get _strings => widget.controller.strings;
  bool get _isRepair => widget.profile != null;
  ProfileIdentityStatus? get _existingStatus => widget.profile == null
      ? null
      : widget.controller.identityStatus(widget.profile!.id);
  bool get _isZeroTrustRepair =>
      _existingStatus?.provider == IdentityProvider.zeroTrust;
  bool get _zeroTrustRepairUnavailable =>
      _isZeroTrustRepair &&
      (_existingStatus?.organization.trim().isEmpty ?? true);

  /// Repairing a Zero Trust account needs the organization it is bound to,
  /// whichever way the identity comes: an imported file must belong to that
  /// organization too. Without the record the dialog offers neither and
  /// explains why it cannot continue.
  bool get _methodBlocked => _zeroTrustRepairUnavailable;
  bool get _importAvailable =>
      widget.controller.supportsConfigImport && !_zeroTrustRepairUnavailable;

  @override
  void initState() {
    super.initState();
    _step = _isRepair ? 1 : 0;
    if (_isZeroTrustRepair) {
      _method = IdentityProvisioningMethod.zeroTrust;
    }
    _nameController = TextEditingController(
      text: widget.profile == null ? '' : _strings.accountName(widget.profile!),
    );
    _licenseController = TextEditingController();
    _nameFocusNode = FocusNode();
    _licenseFocusNode = FocusNode();
  }

  @override
  void dispose() {
    final id = widget.profile?.id;
    if (id != null && _submitting) widget.controller.cancelIdentityFlow(id);
    _licenseController.clear();
    _licenseFocusNode.dispose();
    _nameFocusNode.dispose();
    _licenseController.dispose();
    _nameController.dispose();
    super.dispose();
  }

  void _continueFromName() {
    final name = _nameController.text.trim();
    if (name.isEmpty) {
      setState(() => _nameError = _strings.get('required'));
      return;
    }
    if (name.runes.length > 64) {
      setState(() => _nameError = _strings.get('profile_name_too_long'));
      return;
    }
    setState(() {
      _nameError = null;
      _step = 1;
    });
  }

  Future<void> _cancelDialog() async {
    _licenseController.clear();
    _importKey.currentState?.clearSensitive();
    final editor = _zeroTrustKey.currentState;
    if (editor != null) {
      await editor.clearSensitive();
    }
    if (mounted) Navigator.of(context).pop(false);
  }

  void _changeMethod(IdentityProvisioningMethod value) {
    if (_submitting || value == _method) return;
    _licenseController.clear();
    if (_method == IdentityProvisioningMethod.zeroTrust) {
      final editor = _zeroTrustKey.currentState;
      if (editor != null) {
        unawaited(editor.clearSensitive());
      }
    }
    if (_method == IdentityProvisioningMethod.importConfig) {
      _importKey.currentState?.clearSensitive();
    }
    setState(() {
      _method = value;
      _useP384 = false;
      _licenseError = null;
      _operationError = null;
    });
  }

  Future<void> _submit() async {
    if (_submitting || _methodBlocked) return;
    final name = _nameController.text.trim();
    if (!_isRepair && name.isEmpty) {
      setState(() {
        _step = 0;
        _nameError = _strings.get('required');
      });
      return;
    }

    String? licenseKey;
    String? teamName;
    String? callbackUri;
    IdentityConfigurationFile? configuration;
    if (_method == IdentityProvisioningMethod.importConfig) {
      final draft = _importKey.currentState?.validateAndRead();
      if (draft == null) return;
      configuration = draft.file;
      teamName = draft.teamName;
    }
    if (_method == IdentityProvisioningMethod.registerWithLicense) {
      licenseKey = _licenseController.text.trim();
      _licenseController.clear();
      if (licenseKey.isEmpty) {
        licenseKey = null;
        setState(() => _licenseError = _strings.get('required'));
        _licenseFocusNode.requestFocus();
        return;
      }
    }
    if (_method == IdentityProvisioningMethod.zeroTrust) {
      final enrollment = _zeroTrustKey.currentState?.validateAndRead();
      if (enrollment == null) return;
      teamName = enrollment.teamName;
      callbackUri = enrollment.callbackUri;
    }

    setState(() {
      _submitting = true;
      _licenseError = null;
      _operationError = null;
    });
    final success = _isRepair
        ? await widget.controller.provisionProfileIdentity(
            widget.profile!,
            method: _method,
            useP384: _useP384,
            licenseKey: licenseKey,
            teamName: teamName,
            callbackUri: callbackUri,
            configuration: configuration,
          )
        : await widget.controller.createProfileWithIdentity(
            name,
            method: _method,
            useP384: _useP384,
            licenseKey: licenseKey,
            teamName: teamName,
            callbackUri: callbackUri,
            configuration: configuration,
          );
    licenseKey = null;
    callbackUri = null;
    configuration = null;
    final editor = _zeroTrustKey.currentState;
    if (editor != null) {
      await editor.clearSensitive();
    }
    // A failed import keeps the chosen file so the user can fix the toggle or
    // the organization and try again; a success never needs it again.
    if (success) _importKey.currentState?.clearSensitive();
    if (!mounted) return;
    if (success) {
      Navigator.of(context).pop(true);
      return;
    }
    setState(() {
      _submitting = false;
      _operationError =
          widget.controller.lastError ?? _strings.get('identity_setup_failed');
    });
  }

  @override
  Widget build(BuildContext context) {
    final title = _isRepair
        ? _strings.get('configure_identity')
        : _strings.get('new_profile');
    final step = _step == 0
        ? _buildNameStep(key: const ValueKey<String>('name'))
        : _buildIdentityStep(key: const ValueKey<String>('identity'));
    return UsqueDialog(
      icon: _step == 0
          ? LucideIcons.layers3
          : _method == IdentityProvisioningMethod.zeroTrust
          ? LucideIcons.building2
          : _method == IdentityProvisioningMethod.importConfig
          ? LucideIcons.fileInput
          : LucideIcons.keyRound,
      title: title,
      subtitle: _strings.get(
        _step == 0 ? 'profile_name' : 'identity_and_license',
      ),
      content: UsqueMotion.reduced(context)
          ? step
          : AnimatedSize(
              duration: UsqueMotion.of(context, UsqueMotion.base),
              curve: UsqueMotion.emphasized,
              alignment: Alignment.topCenter,
              child: FadeThroughSwitcher(
                duration: UsqueMotion.base,
                child: step,
              ),
            ),
      actions: <Widget>[
        TextButton(
          onPressed: _submitting ? null : _cancelDialog,
          child: Text(_strings.get('cancel')),
        ),
        if (_step == 1 && !_isRepair)
          TextButton(
            onPressed: _submitting ? null : () => setState(() => _step = 0),
            child: Text(_strings.get('back')),
          ),
        FilledButton(
          onPressed: _submitting || (_step == 1 && _methodBlocked)
              ? null
              : _step == 0
              ? _continueFromName
              : _submit,
          child: _submitting
              ? const SizedBox.square(
                  dimension: 18,
                  child: CircularProgressIndicator(strokeWidth: 2),
                )
              : Text(
                  _strings.get(
                    _step == 0
                        ? 'continue'
                        : _isRepair
                        ? 'save'
                        : 'create',
                  ),
                ),
        ),
      ],
    );
  }

  Widget _buildNameStep({required Key key}) {
    return Column(
      key: key,
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        tvTextField(
          controller: _nameController,
          focusNode: _nameFocusNode,
          autofocus: true,
          maxLength: 64,
          textInputAction: TextInputAction.next,
          decoration: InputDecoration(
            labelText: _strings.get('profile_name'),
            errorText: _nameError,
          ),
          onChanged: (_) {
            if (_nameError != null) setState(() => _nameError = null);
          },
          onSubmitted: (_) => _continueFromName(),
        ),
      ],
    );
  }

  Widget _buildIdentityStep({required Key key}) {
    return Column(
      key: key,
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        if (_isZeroTrustRepair && !_importAvailable)
          ListTile(
            contentPadding: const EdgeInsets.symmetric(horizontal: 12),
            leading: const Icon(LucideIcons.building2),
            title: Text(_strings.get('zero_trust_title')),
            subtitle: Padding(
              padding: const EdgeInsets.only(top: 4),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(_strings.get('zero_trust_repair_same_team')),
                  const SizedBox(height: 6),
                  Text(_strings.get('zero_trust_reauth_endpoints')),
                  const SizedBox(height: 6),
                  ZeroTrustExperimentalBadge(strings: _strings),
                ],
              ),
            ),
          )
        else
          IdentityProvisioningMethodSelector(
            strings: _strings,
            value: _method,
            enabled: !_submitting,
            showZeroTrust: !_isRepair || _isZeroTrustRepair,
            showRegistration: !_isZeroTrustRepair,
            showImport: _importAvailable,
            zeroTrustRepair: _isZeroTrustRepair,
            onChanged: _changeMethod,
          ),
        if (!_methodBlocked &&
            widget.controller.supportsP384 &&
            _method != IdentityProvisioningMethod.importConfig)
          DeviceKeyChoice(
            strings: _strings,
            enabled: !_submitting,
            value: _useP384,
            onChanged: (v) => setState(() => _useP384 = v),
          ),
        if (_isZeroTrustRepair &&
            _method == IdentityProvisioningMethod.zeroTrust &&
            _importAvailable)
          Padding(
            padding: const EdgeInsets.fromLTRB(12, 0, 12, 4),
            child: Text(
              _strings.get('zero_trust_reauth_endpoints'),
              style: Theme.of(context).textTheme.bodySmall,
            ),
          ),
        if (_methodBlocked)
          Padding(
            padding: const EdgeInsets.fromLTRB(12, 4, 12, 8),
            child: Text(
              _strings.get('zero_trust_metadata_missing'),
              style: Theme.of(context).textTheme.bodySmall?.copyWith(
                color: Theme.of(context).colorScheme.error,
              ),
            ),
          ),
        if (_method ==
            IdentityProvisioningMethod.registerWithLicense) ...<Widget>[
          const SizedBox(height: 10),
          Padding(
            padding: const EdgeInsetsDirectional.only(
              end: 12,
              top: 6,
              bottom: 6,
            ),
            child: FormReveal(
              error: _licenseError,
              child: tvTextField(
                controller: _licenseController,
                focusNode: _licenseFocusNode,
                autofocus: true,
                obscureText: !_showLicense,
                enableSuggestions: false,
                autocorrect: false,
                textInputAction: TextInputAction.done,
                decoration: InputDecoration(
                  labelText: _strings.get('warp_license_key'),
                  errorText: _licenseError,
                  suffixIcon: IconButton(
                    tooltip: _strings.get(
                      _showLicense ? 'hide_license' : 'show_license',
                    ),
                    onPressed: () =>
                        setState(() => _showLicense = !_showLicense),
                    icon: Icon(
                      _showLicense ? LucideIcons.eyeOff : LucideIcons.eye,
                    ),
                  ),
                ),
                onChanged: (_) {
                  if (_licenseError != null) {
                    setState(() => _licenseError = null);
                  }
                },
                onSubmitted: (_) => _submit(),
              ),
            ),
          ),
        ],
        if (_method == IdentityProvisioningMethod.zeroTrust &&
            !_zeroTrustRepairUnavailable) ...<Widget>[
          const SizedBox(height: 12),
          ZeroTrustEnrollmentEditor(
            key: _zeroTrustKey,
            controller: widget.controller,
            enabled: !_submitting,
            initialTeam: _isZeroTrustRepair
                ? _existingStatus?.organization ?? ''
                : '',
            teamReadOnly: _isZeroTrustRepair,
            onSubmitted: _submit,
          ),
        ],
        if (_method == IdentityProvisioningMethod.importConfig)
          IdentityImportEditor(
            key: _importKey,
            controller: widget.controller,
            enabled: !_submitting,
            target: !_isRepair
                ? IdentityImportTarget.newAccount
                : _isZeroTrustRepair
                ? IdentityImportTarget.zeroTrust
                : IdentityImportTarget.consumer,
            boundTeam: _isZeroTrustRepair
                ? _existingStatus?.organization ?? ''
                : '',
          ),
        BannerSlot(
          spacing: 0,
          child: _operationError == null
              ? null
              : FormReveal(
                  error: _operationError,
                  child: Padding(
                    padding: const EdgeInsets.only(top: 12),
                    child: WarningBanner(
                      title: _strings.get('identity_setup_failed'),
                      message: _operationError!,
                      danger: true,
                    ),
                  ),
                ),
        ),
      ],
    );
  }
}
