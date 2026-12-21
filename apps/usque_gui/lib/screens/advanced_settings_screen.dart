import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../models/app_models.dart';
import '../models/endpoint_subscriptions.dart';
import '../state/app_controller.dart';
import '../widgets/common.dart';
import '../widgets/context_help_button.dart';
import '../widgets/controller_selector.dart';
import '../widgets/direct_dns_editor.dart';
import '../widgets/endpoint_fields.dart';
import '../widgets/exit_region.dart';
import '../widgets/save_changes_bar.dart';
import '../widgets/tv_text_input.dart';
import '../widgets/unsaved_changes_guard.dart';
import '../widgets/usque_dialog.dart';
import '../widgets/warp_dns_editor.dart';
import '../widgets/zero_trust_endpoint_warning.dart';

class AdvancedSettingsScreen extends StatefulWidget {
  const AdvancedSettingsScreen({required this.controller, super.key});

  final AppController controller;

  @override
  State<AdvancedSettingsScreen> createState() => _AdvancedSettingsScreenState();
}

class _AdvancedSettingsScreenState extends State<AdvancedSettingsScreen> {
  final GlobalKey<FormState> _formKey = GlobalKey<FormState>();
  late final TextEditingController _endpointV4;
  late final TextEditingController _endpointV6;
  late final TextEditingController _port;
  late final TextEditingController _sni;
  late final TextEditingController _mtu;
  final _privateNetwork = TextEditingController();
  bool _meshInbound = false;
  late final TextEditingController _masqueConnections;
  late final TextEditingController _dnsV4;
  late final TextEditingController _dnsV6;
  late TransportPolicy _transport;
  late DataPlaneMode _dataPlane;
  late CongestionControlAlgorithm _congestionControl;
  late TlsFingerprint _tlsFingerprint;
  late IpPolicy _ipPolicy;
  late EndpointSelection _endpointSelection;
  late bool _presetMode;
  late EndpointPresetRegion _presetRegion;
  late bool _subscriptionMode;
  String? _endpointSubscriptionId;
  late bool _allowLan;
  late bool _disableQuic;
  late bool _warpIpv4Only;
  late DirectDnsSettings _directDns;
  late WarpDnsSettings _warpDns;
  late DnsMode _dnsMode;
  late ProxySettings _proxy;
  final _directDnsKey = GlobalKey<DirectDnsEditorState>();
  final _warpDnsKey = GlobalKey<WarpDnsEditorState>();
  int _dnsResetRevision = 0;
  bool _saving = false;
  String? _endpointAcknowledgedAccount;

  /// `account|subscription` confirmed in the Zero Trust warning for the
  /// pending save. Any other subscription, or a later save, asks again.
  String? _subscriptionAcknowledged;
  bool _endpointWarningOpen = false;
  int _endpointEditGeneration = 0;
  String? _saveError;
  String? _validationError;
  bool _loading = false;
  bool _saved = false;
  bool _validationAttempted = false;
  List<Object> _baseline = [];
  late String _editingAccountId;
  final _fieldKeys = List.generate(
    8,
    (_) => GlobalKey<FormFieldState<String>>(),
  );
  final _focus = List.generate(10, (_) => FocusNode());

  List<Object> get _values => [
    _usingPreset ||
            _usingSubscription ||
            (!_zeroTrustEndpointIpsManaged &&
                _endpointSelection == EndpointSelection.automatic)
        ? widget.controller.activeProfile.endpointIpv4
        : _endpointV4.text,
    _usingPreset ||
            _usingSubscription ||
            (!_zeroTrustEndpointIpsManaged &&
                _endpointSelection == EndpointSelection.automatic)
        ? widget.controller.activeProfile.endpointIpv6
        : _endpointV6.text,
    // Subscription entries carry their own port; entries without one fall
    // back to the saved account port, which the disabled field shows.
    _usingSubscription
        ? '${widget.controller.activeProfile.endpointPort}'
        : _port.text,
    _sni.text,
    _warpDns.mode == WarpDnsMode.plain
        ? _dnsV4.text
        : widget.controller.activeProfile.dnsIpv4,
    _warpDns.mode == WarpDnsMode.plain
        ? _dnsV6.text
        : widget.controller.activeProfile.dnsIpv6,
    _mtu.text,
    _transport,
    _dataPlane,
    _congestionControl,
    _tlsFingerprint,
    _ipPolicy,
    _allowLan,
    _disableQuic,
    _directDns,
    _dnsMode,
    _proxy.socksListeners.join('\n'),
    _proxy.httpListeners.join('\n'),
    _proxy.dnsMode,
    _proxy.dnsIpv4,
    _proxy.dnsIpv6,
    _proxy.systemProxy,
    _endpointSelection,
    _warpDns,
    _usingPreset ? _presetRegion.name : '',
    _masqueConnections.text,
    _usingSubscription ? (_endpointSubscriptionId ?? '') : '',
    _privateNetwork.text.trim(),
    _meshInbound,
    _warpIpv4Only,
  ];
  bool get _dirty => !listEquals(_values, _baseline);

  /// Positions in [_values] that a scene owns: endpoint addresses, port, SNI,
  /// transport, IP version, endpoint selection, preset, and subscription.
  static const _sceneManagedValues = {0, 1, 2, 3, 7, 11, 22, 24, 26};

  /// The selected scene, while the draft changes a setting it owns; applying
  /// that edit leaves the scene modified.
  String? get _driftingScene {
    final scene = widget.controller.scenarios.catalog?.selected;
    final values = _values;
    if (scene == null || values.length != _baseline.length) return null;
    return _sceneManagedValues.any((i) => values[i] != _baseline[i])
        ? scene.name
        : null;
  }

  int get _maxMasqueConnections =>
      (widget.controller.engineCapabilities?.maxMasqueConnections ?? 0)
          .clamp(0, UsqueProfile.maxMasqueConnections)
          .toInt();
  bool get _masqueConnectionsSupported =>
      _maxMasqueConnections >= UsqueProfile.defaultMasqueConnections &&
      (_dataPlane != DataPlaneMode.l4Proxy ||
          (widget.controller.engineCapabilities?.l4MasqueConnections ?? false));
  void _edited() {
    if (_loading || _saving) return;
    setState(() {
      _saved = false;
      _validationError = null;
      _saveError = null;
    });
  }

  bool get _zeroTrustEndpointIpsManaged =>
      widget.controller
          .identityStatus(widget.controller.activeProfile.id)
          .provider ==
      IdentityProvider.zeroTrust;

  bool get _subscriptionSupported =>
      widget.controller.endpointSubscriptions.supported;

  List<EndpointSubscription> get _compatibleSubscriptions {
    final tier = widget.controller.activeAccountSubscriptionTier;
    final catalog = widget.controller.endpointSubscriptions.catalog;
    if (tier == null || catalog == null) return const [];
    return catalog.subscriptions
        .where((s) => s.accountTier == tier)
        .toList(growable: false);
  }

  bool get _usingSubscription =>
      _subscriptionSupported &&
      _subscriptionMode &&
      (_zeroTrustEndpointIpsManaged ||
          _endpointSelection == EndpointSelection.custom);

  bool get _usingPreset =>
      !_usingSubscription &&
      _presetMode &&
      (_zeroTrustEndpointIpsManaged ||
          _endpointSelection == EndpointSelection.custom);

  bool get _presetSupported =>
      widget.controller.engineCapabilities?.endpointPresets ?? false;

  String? get _presetHostname => _presetRegion.hostname(
    widget.controller.identityStatus(widget.controller.activeProfile.id),
  );

  bool get _ipv6PresetPolicy =>
      _ipPolicy == IpPolicy.ipv6Only || _ipPolicy == IpPolicy.preferIpv6;

  Future<IpPolicy?> _choosePresetPolicy() =>
      chooseEndpointPresetPolicy(context, widget.controller.strings);

  Future<void> _setPresetMode(bool preset) =>
      _setCustomSource(preset: preset, subscription: false);

  Future<void> _customSourceChanged(EndpointCustomSource source) =>
      switch (source) {
        EndpointCustomSource.manual => _setCustomSource(
          preset: false,
          subscription: false,
        ),
        EndpointCustomSource.preset => _setCustomSource(
          preset: true,
          subscription: false,
        ),
        EndpointCustomSource.subscription => _setCustomSource(
          preset: false,
          subscription: true,
        ),
      };

  Future<void> _setCustomSource({
    required bool preset,
    required bool subscription,
  }) async {
    if (_saving) return;
    if (preset == _presetMode && subscription == _subscriptionMode) return;
    if (preset && (!_presetSupported || _presetHostname == null)) return;
    final account = _editingAccountId;
    final policy = preset && !_ipv6PresetPolicy
        ? await _choosePresetPolicy()
        : _ipPolicy;
    if (!mounted ||
        policy == null ||
        account != widget.controller.activeProfile.id) {
      return;
    }
    setState(() {
      _subscriptionMode = subscription;
      _presetMode = preset;
      _ipPolicy = policy;
      if (subscription &&
          (_endpointSubscriptionId == null ||
              !_compatibleSubscriptions.any(
                (s) => s.id == _endpointSubscriptionId,
              ))) {
        _endpointSubscriptionId = _compatibleSubscriptions.firstOrNull?.id;
      }
    });
    _edited();
  }

  bool get _ztEndpointEditingSupported =>
      widget.controller.engineCapabilities?.zeroTrustEndpointEditing ?? false;

  bool get _ztRegisteredEndpointsAvailable {
    final status = widget.controller.identityStatus(
      widget.controller.activeProfile.id,
    );
    return InternetAddress.tryParse(status.registeredEndpointIpv4)?.type ==
            InternetAddressType.IPv4 &&
        InternetAddress.tryParse(status.registeredEndpointIpv6)?.type ==
            InternetAddressType.IPv6;
  }

  bool get _ztEndpointsUnlocked =>
      _ztEndpointEditingSupported &&
      _ztRegisteredEndpointsAvailable &&
      _endpointAcknowledgedAccount == widget.controller.activeProfile.id;

  void _accountChanged() {
    if (widget.controller.activeProfile.id != _editingAccountId) {
      _endpointAcknowledgedAccount = null;
      _subscriptionAcknowledged = null;
      _endpointEditGeneration++;
    }
  }

  Future<void> _unlockZtEndpoints() async {
    if (_saving ||
        _endpointWarningOpen ||
        !_ztEndpointEditingSupported ||
        !_ztRegisteredEndpointsAvailable) {
      return;
    }
    final account = widget.controller.activeProfile.id;
    final generation = _endpointEditGeneration;
    if (account != _editingAccountId) return;
    _endpointWarningOpen = true;
    final confirmed = await showDialog<bool>(
      context: context,
      barrierDismissible: false,
      builder: (_) =>
          ZeroTrustEndpointWarning(strings: widget.controller.strings),
    );
    _endpointWarningOpen = false;
    if (!mounted ||
        confirmed != true ||
        generation != _endpointEditGeneration ||
        account != widget.controller.activeProfile.id ||
        !_zeroTrustEndpointIpsManaged ||
        !_ztEndpointEditingSupported ||
        !_ztRegisteredEndpointsAvailable) {
      return;
    }
    setState(() => _endpointAcknowledgedAccount = account);
    _focus[0].requestFocus();
  }

  @override
  void initState() {
    super.initState();
    _endpointV4 = TextEditingController();
    _endpointV6 = TextEditingController();
    _port = TextEditingController();
    _sni = TextEditingController();
    _mtu = TextEditingController();
    _masqueConnections = TextEditingController();
    _dnsV4 = TextEditingController();
    _dnsV6 = TextEditingController();
    _load(widget.controller.activeProfile);
    widget.controller.addListener(_accountChanged);
  }

  void _load(UsqueProfile profile, {bool baseline = true}) {
    _loading = true;
    _endpointV4.text = profile.endpointIpv4;
    _endpointV6.text = profile.endpointIpv6;
    _port.text = profile.endpointPort.toString();
    _sni.text = profile.sni;
    _mtu.text = profile.mtu.toString();
    _masqueConnections.text = profile.masqueConnections.toString();
    _privateNetwork.text = profile.privateNetwork;
    _meshInbound = profile.meshInbound;
    _dnsV4.text = profile.dnsIpv4;
    _dnsV6.text = profile.dnsIpv6;
    _transport = profile.transport;
    _dataPlane = profile.dataPlane;
    _congestionControl = profile.congestionControl;
    _tlsFingerprint = profile.tlsFingerprint;
    _ipPolicy = profile.ipPolicy;
    _endpointSelection = profile.endpointSelection;
    _subscriptionMode =
        _subscriptionSupported && profile.endpointSubscriptionId != null;
    _endpointSubscriptionId =
        profile.endpointSubscriptionId ??
        _compatibleSubscriptions.firstOrNull?.id;
    _presetMode = !_subscriptionMode && profile.endpointPresetRegion != null;
    _presetRegion = profile.endpointPresetRegion ?? EndpointPresetRegion.us;
    _allowLan = profile.allowLan;
    _disableQuic = profile.disableQuic;
    _warpIpv4Only = profile.warpIpv4Only;
    _directDns = profile.directDns;
    _warpDns = profile.warpDns;
    _dnsMode = profile.dnsMode;
    _proxy = profile.proxy;
    if (baseline) {
      _baseline = _values;
      _editingAccountId = profile.id;
    }
    _loading = false;
  }

  @override
  void dispose() {
    widget.controller.removeListener(_accountChanged);
    for (final controller in <TextEditingController>[
      _endpointV4,
      _endpointV6,
      _port,
      _sni,
      _mtu,
      _masqueConnections,
      _privateNetwork,
      _dnsV4,
      _dnsV6,
    ]) {
      controller.dispose();
    }
    for (final focus in _focus) {
      focus.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) =>
      ControllerSelector<
        ({
          EngineCapabilities? capabilities,
          bool managedQuic,
          String accountId,
          ProfileIdentityStatus identity,
          EndpointSubscriptionCatalog? subscriptions,
        })
      >(
        controller: widget.controller,
        selector: (controller) {
          final profile = controller.activeProfile;
          return (
            capabilities: controller.engineCapabilities,
            accountId: profile.id,
            identity: controller.identityStatus(profile.id),
            managedQuic: profile.chainEnabled && profile.chainSource.isProxy,
            subscriptions: controller.endpointSubscriptions.catalog,
          );
        },
        builder: (context, view) =>
            _buildSettings(context, managedQuic: view.managedQuic),
      );

  Widget _buildSettings(BuildContext context, {required bool managedQuic}) {
    final strings = widget.controller.strings;
    final l4Available =
        widget.controller.engineCapabilities?.l4Available ?? false;
    return UnsavedChangesGuard(
      strings: strings,
      dirty: _dirty,
      saving: _saving,
      child: SubPage(
        title: strings.get('advanced'),
        contentWidth: 880,
        subtitle: strings.get('shared_network_scope'),
        backLabel: strings.get('back'),
        actions: <Widget>[
          OutlinedButton.icon(
            onPressed: _saving ? null : _reset,
            icon: const Icon(LucideIcons.rotateCcw),
            label: Text(strings.get('reset_defaults')),
          ),
        ],
        bottomBar: AnimatedBuilder(
          animation: widget.controller,
          builder: (context, _) {
            final settings = widget.controller.networkSettings;
            final statusLabel =
                !_dirty || settings.unconfirmed || settings.saveError != null
                ? widget.controller.networkSettingsMessage
                : null;
            final onReconnect = widget.controller.networkSettingsCanReconnect
                ? widget.controller.retry
                : null;
            final onRefresh = settings.canRefresh
                ? () => settings.refresh(requireRuntime: true)
                : null;
            return RevealedSaveBar(
              visible: RevealedSaveBar.hasContent(
                dirty: _dirty,
                saving: _saving,
                saved: _saved,
                error: _saveError,
                validationError: _validationError,
                statusLabel: statusLabel,
                onReconnect: onReconnect,
                onRefresh: onRefresh,
              ),
              child: SaveChangesBar(
                strings: strings,
                dirty: _dirty,
                saving: _saving,
                saved: _saved,
                statusLabel: statusLabel,
                summary: switch (_driftingScene) {
                  final scene? when !_saving => Text(
                    strings
                        .get('scenario_marks_modified')
                        .replaceAll('{name}', scene),
                    key: const ValueKey('scene-drift-hint'),
                    style: Theme.of(context).textTheme.bodySmall?.copyWith(
                      color: Theme.of(context).colorScheme.onSurfaceVariant,
                    ),
                  ),
                  _ => null,
                },
                onReconnect: onReconnect,
                onRefresh: onRefresh,
                refreshing: settings.refreshing,
                error: _saveError,
                validationError: _validationError,
                contentWidth: 880,
                matchPageGutter: true,
                onSave: _save,
              ),
            );
          },
        ),
        child: Form(
          key: _formKey,
          autovalidateMode: _validationAttempted
              ? AutovalidateMode.onUserInteraction
              : AutovalidateMode.disabled,
          // Everyday protection comes first; the caution introduces the
          // settings that can stop the tunnel from connecting.
          child: PanelStack(
            spacing: 32,
            children: <Widget>[
              _protectionSection(managedQuic: managedQuic),
              WarningBanner(
                title: null,
                message: strings.get('advanced_warning'),
              ),
              if (widget.controller.engineCapabilities?.warpIpv4Only == true)
                _warpExitSection(),
              _warpDnsSection(),
              if (_zeroTrustEndpointIpsManaged &&
                  widget
                          .controller
                          .engineCapabilities
                          ?.zeroTrustPrivateNetwork ==
                      true)
                _privateNetworkSection(),
              DirectDnsEditor(
                key: _directDnsKey,
                grouped: true,
                value: _directDns,
                resetRevision: _dnsResetRevision,
                enabled: !_saving,
                encryptedAvailable:
                    widget.controller.engineCapabilities?.encryptedDirectDns ??
                    false,
                strings: strings,
                onChanged: (value) => setState(() {
                  _directDns = value;
                  _saved = false;
                  _validationError = null;
                }),
              ),
              _endpointSection(),
              _transportSection(l4Available: l4Available),
            ],
          ),
        ),
      ),
    );
  }

  Widget _protectionSection({required bool managedQuic}) {
    final strings = widget.controller.strings;
    final quicBlocking =
        widget.controller.engineCapabilities?.applicationQuicBlocking == true;
    return RowTileTheme(
      child: ContentGroup(
        title: strings.get('routing_protection'),
        children: <Widget>[
          ContentSection(
            padding: RowInsets.tile,
            child: SwitchListTile(
              contentPadding: EdgeInsets.zero,
              secondary: const Icon(LucideIcons.house),
              title: Text(strings.get('allow_lan')),
              value: _allowLan,
              onChanged: _saving
                  ? null
                  : (value) => setState(() => _allowLan = value),
            ),
          ),
          ContentSection(
            padding: RowInsets.tile,
            child: SwitchListTile(
              key: const ValueKey('disable-quic-switch'),
              focusNode: _focus[8],
              contentPadding: EdgeInsets.zero,
              secondary: const Icon(LucideIcons.ban),
              title: Text(strings.get('disable_quic')),
              subtitle: Text(
                managedQuic
                    ? strings.get('disable_quic_managed')
                    : quicBlocking
                    ? strings.get('disable_quic_help')
                    : strings.get('disable_quic_unsupported'),
              ),
              // The exit policy is effective without changing the
              // user's saved preference or this page's manual draft.
              value: managedQuic || _disableQuic,
              onChanged: _saving || managedQuic || !quicBlocking
                  ? null
                  : (value) => setState(() {
                      _disableQuic = value;
                      _saved = false;
                      _validationError = null;
                      _saveError = null;
                    }),
            ),
          ),
        ],
      ),
    );
  }

  Future<void> _setMeshInbound(bool value) async {
    if (_saving || _editingAccountId != widget.controller.activeProfile.id) {
      return;
    }
    if (value) {
      final strings = widget.controller.strings;
      final generation = _endpointEditGeneration;
      final confirmed = await showDialog<bool>(
        context: context,
        builder: (context) => UsqueDialog(
          icon: LucideIcons.network,
          title: strings.get('zt_mesh_inbound'),
          width: 440,
          content: Text(strings.get('zt_mesh_warning')),
          actions: [
            TextButton(
              onPressed: () => Navigator.pop(context, false),
              child: Text(strings.get('cancel')),
            ),
            FilledButton(
              key: const ValueKey('zt-mesh-confirm'),
              onPressed: () => Navigator.pop(context, true),
              child: Text(strings.get('continue')),
            ),
          ],
        ),
      );
      if (!mounted ||
          confirmed != true ||
          generation != _endpointEditGeneration ||
          !_zeroTrustEndpointIpsManaged ||
          widget.controller.engineCapabilities?.meshInbound != true) {
        return;
      }
    }
    _meshInbound = value;
    _edited();
  }

  Widget _privateNetworkSection() {
    final strings = widget.controller.strings;
    final profile = widget.controller.activeProfile;
    return FormGroup(
      title: strings.get('zt_private_title'),
      children: [
        if (widget.controller.engineCapabilities?.meshInbound == true) ...[
          SwitchListTile(
            key: const ValueKey('zt-mesh-inbound'),
            contentPadding: EdgeInsets.zero,
            title: Text(strings.get('zt_mesh_inbound')),
            subtitle: Text(strings.get('zt_mesh_hint')),
            value: _meshInbound,
            onChanged: _saving ? null : _setMeshInbound,
          ),
          const SizedBox(height: 12),
        ],
        HintText(strings.get('zt_private_help')),
        const SizedBox(height: 12),
        tvTextFormField(
          key: const ValueKey('zt-private-network'),
          enabled: !_saving,
          controller: _privateNetwork,
          textDirection: TextDirection.ltr,
          minLines: 3,
          maxLines: 8,
          maxLength: 4096,
          autocorrect: false,
          enableSuggestions: false,
          keyboardType: TextInputType.multiline,
          onChanged: (_) => _edited(),
          decoration: InputDecoration(
            labelText: 'CIDR / Split DNS',
            hintText: '10.20.0.0/16\nhome.arpa 10.20.0.53',
            hintTextDirection: TextDirection.ltr,
            errorMaxLines: 8,
          ),
          validator: (value) {
            if (!_meshInbound && (value == null || value.trim().isEmpty)) {
              return null;
            }
            if (!profile.frontends.tunnel ||
                !profile.killSwitch ||
                profile.chainEnabled ||
                _dataPlane != DataPlaneMode.connectIp ||
                _dnsMode != DnsMode.tunnel ||
                _proxy.dnsMode != ProxyDnsMode.remote) {
              return strings.get('zt_private_requires');
            }
            return null;
          },
        ),
        const SizedBox(height: 8),
        HintText(strings.get('zt_private_requires')),
      ],
    );
  }

  Widget _warpExitSection() {
    final strings = widget.controller.strings;
    return FormGroup(
      title: strings.get('warp_exit_ip'),
      children: [
        LayoutBuilder(
          builder: (context, constraints) => SegmentedButton<bool>(
            key: const ValueKey('warp-exit-ip'),
            direction:
                constraints.maxWidth < 480 ||
                    MediaQuery.textScalerOf(context).scale(1) > 1.3
                ? Axis.vertical
                : Axis.horizontal,
            segments: [
              ButtonSegment(
                value: false,
                label: Text(strings.get('dual_stack')),
              ),
              ButtonSegment(value: true, label: Text(strings.get('ipv4_only'))),
            ],
            selected: {_warpIpv4Only},
            onSelectionChanged: _saving
                ? null
                : (selection) {
                    _warpIpv4Only = selection.single;
                    _edited();
                  },
          ),
        ),
        const SizedBox(height: 8),
        HintText(strings.get('warp_exit_ip_hint')),
      ],
    );
  }

  Widget _warpDnsSection() {
    final strings = widget.controller.strings;
    return FormGroup(
      title: strings.get('warp_dns_type'),
      children: <Widget>[
        WarpDnsEditor(
          key: _warpDnsKey,
          value: _warpDns,
          ipv4Only:
              _warpIpv4Only && !widget.controller.activeProfile.chainEnabled,
          resetRevision: _dnsResetRevision,
          enabled: !_saving,
          encryptedAvailable:
              widget.controller.engineCapabilities?.encryptedWarpDns ?? false,
          strings: strings,
          onChanged: (value) => setState(() {
            _warpDns = value;
            _saved = false;
            _validationError = null;
            _saveError = null;
          }),
        ),
        if (_warpDns.mode == WarpDnsMode.plain) ...<Widget>[
          const SizedBox(height: 12),
          ResponsiveEndpointFields(
            children: <Widget>[
              tvTextFormField(
                key: _fieldKeys[4],
                focusNode: _focus[4],
                enabled: !_saving,
                controller: _dnsV4,
                textDirection: TextDirection.ltr,
                onChanged: (_) => _edited(),
                decoration: InputDecoration(labelText: strings.get('dns_ipv4')),
                validator: (value) =>
                    _validateIp(value, InternetAddressType.IPv4),
              ),
              tvTextFormField(
                key: _fieldKeys[5],
                focusNode: _focus[5],
                enabled: !_saving,
                controller: _dnsV6,
                textDirection: TextDirection.ltr,
                onChanged: (_) => _edited(),
                decoration: InputDecoration(labelText: strings.get('dns_ipv6')),
                validator: (value) =>
                    _validateIp(value, InternetAddressType.IPv6),
              ),
            ],
          ),
        ],
      ],
    );
  }

  Widget _endpointSection() {
    final strings = widget.controller.strings;
    final managed = _zeroTrustEndpointIpsManaged;
    final addresses =
        (managed || _endpointSelection == EndpointSelection.custom) &&
        !_usingPreset &&
        !_usingSubscription;
    final compatible = _compatibleSubscriptions;
    final activeSubId = _endpointSubscriptionId;
    String? subscriptionMissingMessage;
    if (_usingSubscription && activeSubId != null) {
      final existingSub = widget.controller.endpointSubscriptions.catalog?.byId(
        activeSubId,
      );
      if (existingSub == null) {
        subscriptionMissingMessage = strings.get('scenario_reference_missing');
      } else if (!compatible.any((s) => s.id == existingSub.id) &&
          widget.controller.activeAccountSubscriptionTier != null) {
        subscriptionMissingMessage = strings
            .get('sub_tier_mismatch')
            .replaceAll(
              '{tier}',
              strings.subscriptionTierLabel(existingSub.accountTier),
            );
      }
    }
    return EndpointFields(
      strings: strings,
      selection: _endpointSelection,
      presetMode: _presetMode,
      presetRegion: _presetRegion,
      saving: _saving,
      automaticAvailable:
          widget.controller.engineCapabilities?.automaticEndpoints ?? false,
      managed: managed,
      presetSupported: _presetSupported,
      presetVerified: _presetHostname != null,
      ztEditingSupported: _ztEndpointEditingSupported,
      ztRegistered: _ztRegisteredEndpointsAvailable,
      ztUnlocked: _ztEndpointsUnlocked,
      subscriptionSupported: _subscriptionSupported,
      subscriptionMode: _subscriptionMode,
      subscriptionId: activeSubId,
      availableSubscriptions: compatible,
      accountTierVerified:
          widget.controller.activeAccountSubscriptionTier != null,
      subscriptionMissingMessage: subscriptionMissingMessage,
      onSelection: (value) {
        setState(() => _endpointSelection = value);
        _edited();
      },
      onPresetMode: _setPresetMode,
      onCustomSourceChanged: _customSourceChanged,
      onSubscriptionIdChanged: (value) {
        setState(() => _endpointSubscriptionId = value);
        _edited();
      },
      onManageSubscriptions: widget.controller.openEndpointSubscriptions,
      onRegion: (value) {
        setState(() => _presetRegion = value);
        _edited();
      },
      onUnlock: _unlockZtEndpoints,
      fields: ResponsiveEndpointFields(
        children: <Widget>[
          if (_usingPreset)
            tvTextFormField(
              key: ValueKey(
                'endpoint-preset-fallback-${widget.controller.activeProfile.endpointIpv4}',
              ),
              initialValue: widget.controller.activeProfile.endpointIpv4,
              readOnly: true,
              decoration: InputDecoration(
                labelText: strings.get('endpoint_preset_fallback'),
              ),
            ),
          if (addresses)
            tvTextFormField(
              key: _fieldKeys[0],
              focusNode: _focus[0],
              enabled: !_saving,
              controller: _endpointV4,
              textDirection: TextDirection.ltr,
              onChanged: (_) => _edited(),
              readOnly: managed && !_ztEndpointsUnlocked,
              decoration: InputDecoration(
                labelText: strings.get('endpoint_ipv4'),
              ),
              validator: (value) =>
                  _validateIp(value, InternetAddressType.IPv4),
            ),
          if (addresses)
            tvTextFormField(
              key: _fieldKeys[1],
              focusNode: _focus[1],
              enabled: !_saving,
              controller: _endpointV6,
              textDirection: TextDirection.ltr,
              onChanged: (_) => _edited(),
              readOnly: managed && !_ztEndpointsUnlocked,
              decoration: InputDecoration(
                labelText: strings.get('endpoint_ipv6'),
              ),
              validator: (value) =>
                  _validateIp(value, InternetAddressType.IPv6),
            ),
          if (_usingSubscription)
            tvTextFormField(
              key: ValueKey(
                'endpoint-port-subscription-${widget.controller.activeProfile.endpointPort}',
              ),
              initialValue: '${widget.controller.activeProfile.endpointPort}',
              enabled: false,
              decoration: InputDecoration(labelText: strings.get('port')),
            )
          else
            tvTextFormField(
              key: _fieldKeys[2],
              focusNode: _focus[2],
              enabled: !_saving,
              controller: _port,
              textDirection: TextDirection.ltr,
              onChanged: (_) => _edited(),
              keyboardType: TextInputType.number,
              inputFormatters: <TextInputFormatter>[
                FilteringTextInputFormatter.digitsOnly,
              ],
              decoration: InputDecoration(labelText: strings.get('port')),
              validator: _validatePort,
            ),
          if (_dataPlane == DataPlaneMode.l4Proxy)
            tvTextFormField(
              key: ValueKey(managed),
              initialValue: managed
                  ? 'zt-masque-proxy.cloudflareclient.com'
                  : 'consumer-masque-proxy.cloudflareclient.com',
              readOnly: true,
              decoration: InputDecoration(
                labelText: strings.get('sni'),
                helperText: strings.get('l4_sni_identity'),
                helperMaxLines: 6,
              ),
            )
          else
            tvTextFormField(
              key: _fieldKeys[3],
              focusNode: _focus[3],
              enabled: !_saving,
              controller: _sni,
              textDirection: TextDirection.ltr,
              onChanged: (_) => _edited(),
              keyboardType: TextInputType.url,
              decoration: InputDecoration(labelText: strings.get('sni')),
              validator: _validateSni,
            ),
        ],
      ),
      ipPolicyField: DropdownButtonFormField<IpPolicy>(
        style: FieldDropdown.valueStyle(context),
        iconSize: FieldDropdown.iconSize,
        key: ValueKey(_ipPolicy),
        initialValue: _ipPolicy,
        isExpanded: true,
        decoration: FieldDropdown.decoration(
          context,
          labelText: strings.get('ip_policy'),
        ),
        items: IpPolicy.values
            .map(
              (value) => DropdownMenuItem<IpPolicy>(
                value: value,
                child: Text(_ipPolicyLabel(value)),
              ),
            )
            .toList(growable: false),
        onChanged: _saving
            ? null
            : (value) {
                if (value != null) {
                  setState(() => _ipPolicy = value);
                }
              },
      ),
    );
  }

  Widget _transportSection({required bool l4Available}) {
    final strings = widget.controller.strings;
    return FormGroup(
      title: strings.get('transport'),
      children: <Widget>[
        if (widget.controller.activeProfile.regionEnabled) ...[
          HintText(regionRuntimeHint(strings, widget.controller.activeProfile)),
          const SizedBox(height: 12),
        ],
        LayoutBuilder(
          builder: (context, constraints) => SegmentedButton<String>(
            direction:
                constraints.maxWidth < 560 ||
                    MediaQuery.textScalerOf(context).scale(1) > 1.3
                ? Axis.vertical
                : Axis.horizontal,
            segments: <ButtonSegment<String>>[
              ButtonSegment(
                value: 'automatic',
                label: Text(strings.get('automatic')),
              ),
              ButtonSegment(value: 'http3', label: Text(strings.get('http3'))),
              ButtonSegment(value: 'http2', label: Text(strings.get('http2'))),
              ButtonSegment(
                value: 'l4',
                label: Text(strings.get('l4_mode')),
                enabled: l4Available,
                tooltip: l4Available ? null : strings.get('l4_unsupported'),
              ),
            ],
            selected: <String>{
              _dataPlane == DataPlaneMode.l4Proxy ? 'l4' : _transport.name,
            },
            onSelectionChanged: _saving
                ? null
                : (selection) {
                    setState(() {
                      if (selection.first == 'l4') {
                        _dataPlane = DataPlaneMode.l4Proxy;
                      } else {
                        _dataPlane = DataPlaneMode.connectIp;
                        _transport = TransportPolicy.values.byName(
                          selection.first,
                        );
                      }
                      _saved = false;
                      _validationError = null;
                      _saveError = null;
                    });
                  },
            showSelectedIcon: false,
          ),
        ),
        if (_dataPlane == DataPlaneMode.l4Proxy) ...<Widget>[
          const SizedBox(height: 4),
          // The help button follows its sentence instead of the row's end.
          Row(
            children: <Widget>[
              Flexible(
                child: Semantics(
                  key: const ValueKey('l4-transport-hint'),
                  liveRegion: true,
                  child: HintText(strings.get('l4_transport_hint')),
                ),
              ),
              ContextHelpButton(
                title: strings.get('l4_mode'),
                message: strings.get('l4_explanation'),
                strings: strings,
              ),
            ],
          ),
          if (!l4Available) HintText(strings.get('l4_unsupported')),
        ],
        const SizedBox(height: 16),
        _transportTuning(),
        const SizedBox(height: 20),
        _tlsFingerprintPicker(),
      ],
    );
  }

  String _ipPolicyLabel(IpPolicy value) {
    final strings = widget.controller.strings;
    return strings.get(switch (value) {
      IpPolicy.automatic => 'automatic',
      IpPolicy.preferIpv4 => 'prefer_ipv4',
      IpPolicy.preferIpv6 => 'prefer_ipv6',
      IpPolicy.ipv4Only => 'ipv4_only',
      IpPolicy.ipv6Only => 'ipv6_only',
    });
  }

  Widget _tlsFingerprintPicker() {
    final strings = widget.controller.strings;
    final supported =
        widget.controller.engineCapabilities?.tlsFingerprints ??
        const <TlsFingerprint>[];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        DropdownButtonFormField<TlsFingerprint>(
          key: ValueKey('tls-fingerprint-$_tlsFingerprint'),
          style: FieldDropdown.valueStyle(context),
          iconSize: FieldDropdown.iconSize,
          initialValue: _tlsFingerprint.withPq(false),
          isExpanded: true,
          decoration: FieldDropdown.decoration(
            context,
            labelText: strings.get('tls_fingerprint'),
          ),
          items: TlsFingerprint.values
              .where((value) => !value.requirePq)
              .map(
                (value) => DropdownMenuItem(
                  value: value,
                  enabled: supported.contains(
                    value.withPq(_tlsFingerprint.requirePq),
                  ),
                  child: Text(
                    value == TlsFingerprint.defaultProfile
                        ? 'unsafe'
                        : 'Chrome 155',
                  ),
                ),
              )
              .toList(),
          onChanged: _saving || supported.isEmpty
              ? null
              : (value) {
                  if (value == null) return;
                  setState(
                    () => _tlsFingerprint = value.withPq(
                      _tlsFingerprint.requirePq,
                    ),
                  );
                  _edited();
                },
        ),
        const SizedBox(height: 8),
        HintText(
          strings.get(
            supported.isEmpty
                ? 'tls_fingerprint_unsupported'
                : 'tls_fingerprint_help',
          ),
        ),
        SwitchListTile(
          key: const ValueKey('require-pq-switch'),
          contentPadding: EdgeInsets.zero,
          title: Text(strings.get('tls_require_pq')),
          subtitle: Text(
            supported.contains(_tlsFingerprint.withPq(true))
                ? strings.get('tls_require_pq_help')
                : strings.get('tls_fingerprint_unsupported'),
          ),
          value: _tlsFingerprint.requirePq,
          onChanged:
              _saving ||
                  !supported.contains(
                    _tlsFingerprint.withPq(!_tlsFingerprint.requirePq),
                  )
              ? null
              : (value) {
                  setState(
                    () => _tlsFingerprint = _tlsFingerprint.withPq(value),
                  );
                  _edited();
                },
        ),
      ],
    );
  }

  String? _validateIp(String? value, InternetAddressType expected) {
    final address = InternetAddress.tryParse(value?.trim() ?? '');
    return address == null || address.type != expected
        ? widget.controller.strings.get('invalid_address')
        : null;
  }

  String? _validatePort(String? value) {
    final port = int.tryParse(value ?? '');
    return port == null || port < 1 || port > 65535 ? '1–65535' : null;
  }

  String? _validateMtu(String? value) {
    final mtu = int.tryParse(value ?? '');
    return mtu == null || mtu < 1280 || mtu > 9000 ? '1280–9000' : null;
  }

  /// Congestion control and MTU share a row; the congestion-control status
  /// follows the live session, so this part rebuilds with the controller.
  Widget _transportTuning() => AnimatedBuilder(
    animation: widget.controller,
    builder: (context, _) {
      final controller = widget.controller;
      final strings = controller.strings;
      final algorithms =
          controller.engineCapabilities?.h3CongestionControlAlgorithms ??
          const <CongestionControlAlgorithm>[];
      final session = controller.snapshot.sessionCongestionControl;
      final pending =
          session != null &&
          session != controller.sharedNetwork.congestionControl;
      final h2 =
          (!controller.activeProfile.regionEnabled &&
              _dataPlane == DataPlaneMode.connectIp &&
              _transport == TransportPolicy.http2) ||
          const [
            'h2',
            'http2',
            'http/2',
          ].contains(controller.snapshot.transport?.toLowerCase());
      final hint = algorithms.isEmpty
          ? strings.get('cc_upgrade')
          : h2
          ? strings.get('cc_h2')
          : pending
          ? strings.get('cc_pending')
          : strings.get('cc_help');
      final ccPicker = DropdownButtonFormField<CongestionControlAlgorithm>(
        style: FieldDropdown.valueStyle(context),
        iconSize: FieldDropdown.iconSize,
        key: const ValueKey('congestion-control'),
        initialValue: _congestionControl,
        isExpanded: true,
        decoration: FieldDropdown.decoration(
          context,
          labelText: strings.get('cc_label'),
        ),
        items:
            const [
                  CongestionControlAlgorithm.cubic,
                  CongestionControlAlgorithm.bbr,
                  CongestionControlAlgorithm.bbr3,
                  CongestionControlAlgorithm.reno,
                ]
                .map(
                  (algorithm) => DropdownMenuItem(
                    value: algorithm,
                    enabled: algorithms.contains(algorithm),
                    child: Text(algorithm.label),
                  ),
                )
                .toList(),
        onChanged:
            _saving ||
                (!controller.activeProfile.regionEnabled &&
                    _dataPlane == DataPlaneMode.connectIp &&
                    _transport == TransportPolicy.http2) ||
                algorithms.isEmpty
            ? null
            : (value) {
                if (value == null) return;
                setState(() => _congestionControl = value);
                _edited();
              },
      );
      final mtu = tvTextFormField(
        key: _fieldKeys[6],
        focusNode: _focus[6],
        enabled: !_saving,
        controller: _mtu,
        onChanged: (_) => _edited(),
        keyboardType: TextInputType.number,
        inputFormatters: <TextInputFormatter>[
          FilteringTextInputFormatter.digitsOnly,
        ],
        decoration: InputDecoration(labelText: strings.get('mtu')),
        validator: _validateMtu,
      );
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          ResponsiveEndpointFields(children: [ccPicker, mtu]),
          const SizedBox(height: 8),
          Semantics(
            liveRegion: true,
            child: HintText(
              hint,
              key: pending && !h2 && algorithms.isNotEmpty
                  ? const ValueKey('congestion-control-pending')
                  : null,
            ),
          ),
          const SizedBox(height: 16),
          KeyedSubtree(
            key: const ValueKey('masque-connections'),
            child: tvTextFormField(
              key: _fieldKeys[7],
              focusNode: _focus[9],
              enabled: !_saving && _masqueConnectionsSupported,
              controller: _masqueConnections,
              onChanged: (_) => _edited(),
              keyboardType: TextInputType.number,
              inputFormatters: [FilteringTextInputFormatter.digitsOnly],
              decoration: InputDecoration(
                labelText: strings.get('masque_connections'),
              ),
              validator: (value) {
                if (!_masqueConnectionsSupported) return null;
                final count = int.tryParse(value?.trim() ?? '');
                return count == null ||
                        count < 1 ||
                        count > _maxMasqueConnections
                    ? '1–$_maxMasqueConnections'
                    : null;
              },
            ),
          ),
          const SizedBox(height: 8),
          HintText(
            strings
                .get(
                  _masqueConnectionsSupported
                      ? 'masque_connections_help'
                      : 'masque_connections_unsupported',
                )
                .replaceAll('{max}', _maxMasqueConnections.toString()),
          ),
        ],
      );
    },
  );

  String? _validateSni(String? value) =>
      validateEndpointSni(widget.controller.strings, value);

  Future<void> _save() async {
    // A save started while the warning is open must not skip the warning.
    if (_saving || _endpointWarningOpen) return;
    if (_usingSubscription) {
      if (widget.controller.activeAccountSubscriptionTier == null) {
        setState(
          () => _validationError = widget.controller.strings.get(
            'sub_verify_account',
          ),
        );
        return;
      }
      final compatible = _compatibleSubscriptions;
      final selectedSubId = _endpointSubscriptionId;
      if (selectedSubId == null ||
          !compatible.any((s) => s.id == selectedSubId)) {
        setState(
          () => _validationError = widget.controller.strings.get(
            compatible.isEmpty ? 'sub_no_matching_tier' : 'sub_choose',
          ),
        );
        return;
      }
      final account = widget.controller.activeProfile;
      final acknowledgement = '${account.id}|$selectedSubId';
      if (_zeroTrustEndpointIpsManaged &&
          selectedSubId != account.endpointSubscriptionId &&
          _subscriptionAcknowledged != acknowledgement) {
        _endpointWarningOpen = true;
        final confirmed = await showDialog<bool>(
          context: context,
          barrierDismissible: false,
          builder: (_) =>
              ZeroTrustEndpointWarning(strings: widget.controller.strings),
        );
        _endpointWarningOpen = false;
        if (!mounted ||
            confirmed != true ||
            account.id != widget.controller.activeProfile.id) {
          return;
        }
        _subscriptionAcknowledged = acknowledgement;
      }
    }
    if (_usingPreset) {
      if (!_presetSupported || _presetHostname == null) {
        setState(
          () => _validationError = widget.controller.strings.get(
            !_presetSupported
                ? 'endpoint_preset_unsupported'
                : 'endpoint_preset_verify',
          ),
        );
        return;
      }
      if (!_ipv6PresetPolicy) {
        final policy = await _choosePresetPolicy();
        if (!mounted || policy == null) return;
        setState(() => _ipPolicy = policy);
      }
    }
    if (!_usingPreset &&
        !_usingSubscription &&
        _zeroTrustEndpointIpsManaged &&
        _ztEndpointEditingSupported &&
        _ztRegisteredEndpointsAvailable &&
        !_ztEndpointsUnlocked &&
        (_values[0] != _baseline[0] || _values[1] != _baseline[1])) {
      final status = widget.controller.identityStatus(
        widget.controller.activeProfile.id,
      );
      final restoringRegistered =
          _endpointV4.text.trim() == status.registeredEndpointIpv4 &&
          _endpointV6.text.trim() == status.registeredEndpointIpv6;
      if (!restoringRegistered) {
        await _unlockZtEndpoints();
        if (!mounted || !_ztEndpointsUnlocked) return;
      }
    }
    if (_dataPlane == DataPlaneMode.l4Proxy &&
        !(widget.controller.engineCapabilities?.l4Available ?? false)) {
      setState(
        () =>
            _validationError = widget.controller.strings.get('l4_unsupported'),
      );
      return;
    }
    if (_warpDns.mode != WarpDnsMode.plain &&
        !(widget.controller.engineCapabilities?.encryptedWarpDns ?? false)) {
      setState(
        () => _validationError = widget.controller.strings.get(
          'warp_dns_unsupported',
        ),
      );
      return;
    }
    setState(() => _validationAttempted = true);
    if (!(_formKey.currentState?.validate() ?? false)) {
      setState(
        () => _validationError = widget.controller.strings.get('form_errors'),
      );
      bool focusField(int index) {
        if (!(_fieldKeys[index].currentState?.hasError ?? false)) return false;
        _focus[index == 7 ? 9 : index].requestFocus();
        unawaited(Scrollable.ensureVisible(_fieldKeys[index].currentContext!));
        return true;
      }

      // Page order: WARP DNS, Direct DNS, endpoint, then MTU under Transport.
      if (focusField(4) || focusField(5)) return;
      if (_warpDnsKey.currentState?.focusFirstError() ?? false) return;
      if (_directDnsKey.currentState?.focusFirstError() ?? false) return;
      for (final index in const [0, 1, 2, 3, 6, 7]) {
        if (focusField(index)) return;
      }
      return;
    }
    FocusScope.of(context).unfocus();
    setState(() {
      _saved = false;
      _validationError = null;
      _saving = true;
      _saveError = null;
    });
    final profile = widget.controller.activeProfile;
    final endpointIpsManaged = _zeroTrustEndpointIpsManaged;
    final preserveEndpointIps =
        _usingPreset ||
        _usingSubscription ||
        (endpointIpsManaged
            ? !_ztEndpointEditingSupported || !_ztRegisteredEndpointsAvailable
            : _endpointSelection == EndpointSelection.automatic);
    const paths = [
      'endpoint.ipv4',
      'endpoint.ipv6',
      'endpoint.port',
      'endpoint.sni',
      'dns_servers',
      'dns_servers',
      'mtu',
      'transport',
      'data_plane',
      'congestion_control',
      'tls_fingerprint',
      'ip_policy',
      'allow_lan',
      'disable_quic',
      'direct_dns',
      'dns_mode',
      'proxy.socks5_listeners',
      'proxy.http_listeners',
      'proxy.dns_mode',
      'proxy.dns_servers',
      'proxy.dns_servers',
      'proxy.system_proxy',
      'endpoint.selection',
      'warp_dns',
      'endpoint.preset_region',
      'masque_connections',
      'endpoint.subscription_id',
      'private_network',
      'mesh_inbound',
      'warp_ipv4_only',
    ];
    final selectedManual =
        _baseline[26] != '' &&
        !_usingSubscription &&
        !_usingPreset &&
        _endpointSelection == EndpointSelection.custom;
    final changedFields = <String>{
      for (var i = 0; i < paths.length; i++)
        if (_values[i] != _baseline[i] &&
            !(i < 2 && preserveEndpointIps) &&
            !(endpointIpsManaged && paths[i] == 'endpoint.selection') &&
            !(_warpDns.mode != WarpDnsMode.plain && paths[i] == 'dns_servers'))
          paths[i],
      // An explicit Manual choice clears the dormant preset as well as the
      // subscription. Both sources may already show the same mode and IPs.
      if (selectedManual) 'endpoint.preset_region',
    }.toList();
    final target = profile.copyWith(
      id: _editingAccountId,
      transport: _transport,
      dataPlane: _dataPlane,
      congestionControl: _congestionControl,
      privateNetwork: _privateNetwork.text.trim(),
      meshInbound: _meshInbound,
      masqueConnections: int.parse(_masqueConnections.text),
      tlsFingerprint: _tlsFingerprint,
      ipPolicy: _ipPolicy,
      endpointSelection: endpointIpsManaged
          ? EndpointSelection.custom
          : _endpointSelection,
      endpointPresetRegion: _usingPreset ? _presetRegion : null,
      clearEndpointPresetRegion: !_usingPreset,
      endpointSubscriptionId: _usingSubscription
          ? _endpointSubscriptionId
          : null,
      clearEndpointSubscriptionId: !_usingSubscription,
      endpointIpv4: preserveEndpointIps
          ? profile.endpointIpv4
          : _endpointV4.text.trim(),
      endpointIpv6: preserveEndpointIps
          ? profile.endpointIpv6
          : _endpointV6.text.trim(),
      endpointPort: _usingSubscription
          ? profile.endpointPort
          : int.parse(_port.text),
      sni: _sni.text.trim(),
      mtu: int.parse(_mtu.text),
      dnsIpv4: _warpDns.mode == WarpDnsMode.plain
          ? _dnsV4.text.trim()
          : profile.dnsIpv4,
      dnsIpv6: _warpDns.mode == WarpDnsMode.plain
          ? _dnsV6.text.trim()
          : profile.dnsIpv6,
      allowLan: _allowLan,
      disableQuic: _disableQuic,
      warpIpv4Only: _warpIpv4Only,
      directDns: _directDns,
      warpDns: _warpDns,
      dnsMode: _dnsMode,
      proxy: _proxy.copyWith(authUsername: profile.proxy.authUsername),
    );
    if (target.regionEnabled &&
        changedFields.any(
          const {
            'transport',
            'data_plane',
            'masque_connections',
            'proxy.dns_mode',
          }.contains,
        )) {
      if (!mounted ||
          !await confirmExitChange(
            context,
            widget.controller.strings,
            regionRuntimeHint(widget.controller.strings, target),
          ) ||
          !mounted ||
          widget.controller.activeProfile.id != target.id ||
          widget.controller.activeProfile.exitRegion != target.exitRegion) {
        if (mounted) setState(() => _saving = false);
        return;
      }
    }
    final saved = await widget.controller.saveNetwork(
      target,
      changedFields: changedFields,
    );
    if (!mounted) return;
    setState(() {
      _saving = false;
      _saveError = saved
          ? null
          : widget.controller.strings.get('changes_failed');
      _saved = saved;
      if (saved) {
        // A confirmation covers only the binding it was given for.
        _subscriptionAcknowledged = null;
        // A mode change can select a compatible DNS method in the same save.
        // Keep that confirmed dependency in later, unrelated form submissions.
        _proxy = _proxy.copyWith(
          dnsMode: widget.controller.activeProfile.proxy.dnsMode,
        );
        _baseline = _values;
      }
    });
    if (!saved) return;
    ScaffoldMessenger.of(context).showSnackBar(
      SnackBar(content: Text(widget.controller.strings.get('saved'))),
    );
  }

  Future<void> _reset() async {
    final strings = widget.controller.strings;
    final confirmed = await showDialog<bool>(
      context: context,
      builder: (context) => UsqueDialog(
        icon: LucideIcons.rotateCcw,
        title: strings.get('reset_defaults'),
        width: 420,
        content: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(strings.get('reset_defaults_body')),
            const SizedBox(height: 12),
            Text(strings.get('reset_draft_hint')),
          ],
        ),
        actions: <Widget>[
          TextButton(
            onPressed: () => Navigator.pop(context, false),
            child: Text(strings.get('cancel')),
          ),
          FilledButton(
            onPressed: () => Navigator.pop(context, true),
            child: Text(strings.get('reset')),
          ),
        ],
      ),
    );
    if (!mounted || !(confirmed ?? false)) {
      return;
    }
    final current = widget.controller.activeProfile;
    var reset = current.resetAdvancedDefaults();
    if (_zeroTrustEndpointIpsManaged) {
      final status = widget.controller.identityStatus(current.id);
      final restoreRegistered =
          _ztEndpointEditingSupported && _ztRegisteredEndpointsAvailable;
      reset = reset.copyWith(
        endpointSelection: EndpointSelection.custom,
        endpointIpv4: restoreRegistered
            ? status.registeredEndpointIpv4
            : current.endpointIpv4,
        endpointIpv6: restoreRegistered
            ? status.registeredEndpointIpv6
            : current.endpointIpv6,
      );
    }
    setState(() {
      _load(reset, baseline: false);
      _dnsResetRevision++;
      _saved = false;
      _validationError = null;
      _saveError = null;
    });
  }
}
