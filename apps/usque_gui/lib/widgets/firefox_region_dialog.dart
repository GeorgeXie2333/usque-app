import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../core/country_strings.dart';
import '../models/app_models.dart';
import '../services/firefox_region_client.dart';
import '../state/app_controller.dart';
import '../state/exit_choice.dart';
import 'exit_region.dart';
import 'external_link.dart';
import 'usque_dialog.dart';

/// Only opened from the manual WARP picker. It never calls the chain editor
/// or saves an exit, a scene, an account or a "notice seen" preference.
Future<void> showFirefoxRegionDialog(
  BuildContext context,
  AppController app,
  FirefoxRegionClient? client,
) async {
  await showDialog<void>(
    context: context,
    barrierDismissible: client == null,
    builder: (context) {
      if (client != null) return _FirefoxDialog(app: app, client: client);
      // Reading the notice never creates a login attempt or captures consent.
      final s = app.strings;
      return UsqueDialog(
        icon: LucideIcons.globe,
        title: 'Firefox IP Protection',
        subtitle: s.get('firefox_unavailable'),
        scrollTitle: true,
        content: _Disclosure(strings: s, description: s.get('firefox_info')),
        actions: [
          FilledButton(
            key: const ValueKey('firefox-close'),
            onPressed: () => Navigator.of(context).pop(),
            child: Text(s.get('close')),
          ),
        ],
      );
    },
  );
}

class _Disclosure extends StatelessWidget {
  const _Disclosure({required this.strings, required this.description});
  final AppStrings strings;
  final String description;

  @override
  Widget build(BuildContext context) {
    final terms = strings.get('firefox_terms');
    final privacy = strings.get('firefox_privacy');
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          strings.get('firefox_risk'),
          key: const ValueKey('firefox-risk'),
          style: Theme.of(context).textTheme.titleSmall,
        ),
        const SizedBox(height: 8),
        Text(description),
        const SizedBox(height: 8),
        for (final (name, url) in [
          (
            'Mozilla · $terms',
            'https://www.mozilla.org/about/legal/terms/services/',
          ),
          (
            'Mozilla · $terms (AUP)',
            'https://www.mozilla.org/about/legal/acceptable-use/',
          ),
          (
            'Mozilla · $privacy',
            'https://www.mozilla.org/privacy/mozilla-accounts/',
          ),
          ('Firefox · $privacy', 'https://www.mozilla.org/privacy/firefox/'),
        ])
          TextButton.icon(
            onPressed: () => openExternalLink(context, strings, url),
            icon: const Icon(LucideIcons.externalLink, size: 16),
            label: Text(name),
          ),
      ],
    );
  }
}

class _FirefoxDialog extends StatefulWidget {
  const _FirefoxDialog({required this.app, required this.client});
  final AppController app;
  final FirefoxRegionClient client;

  @override
  State<_FirefoxDialog> createState() => _FirefoxDialogState();
}

class _FirefoxDialogState extends State<_FirefoxDialog> {
  late final UsqueProfile _profile;
  FirefoxRegionAttempt? _operation;
  FirefoxReview? _review;
  FirefoxNode? _selected;
  Timer? _expiry;
  Timer? _countdown;
  int _remaining = 0;
  bool _checked = false;
  bool _busy = false;
  FirefoxRegionFailure? _failure;
  bool get _failed => _failure != null;
  bool _closed = false;

  bool get _current {
    if (!mounted ||
        _closed ||
        !identical(widget.client, widget.app.firefoxRegionClient)) {
      return false;
    }
    final next = widget.app.activeProfile;
    return sameExitInputs(next, _profile) &&
        next.ipPolicy == _profile.ipPolicy &&
        next.endpointSelection == _profile.endpointSelection &&
        next.endpointPresetRegion == _profile.endpointPresetRegion &&
        next.endpointSubscriptionId == _profile.endpointSubscriptionId &&
        next.endpointIpv4 == _profile.endpointIpv4 &&
        next.endpointIpv6 == _profile.endpointIpv6 &&
        next.endpointPort == _profile.endpointPort &&
        next.sni == _profile.sni;
  }

  @override
  void initState() {
    super.initState();
    // Capture the account on opening, before the first checkbox is selected.
    _profile = widget.app.activeProfile;
    widget.app.addListener(_validateBinding);
  }

  void _validateBinding() {
    if (!_current) _fail();
  }

  void _end() {
    _closed = true;
    _expiry?.cancel();
    _countdown?.cancel();
    final old = _operation;
    _operation = null;
    old?.cancel();
  }

  void _fail([FirefoxRegionFailure reason = FirefoxRegionFailure.changed]) {
    if (!mounted || _closed) return;
    _end();
    setState(() {
      _busy = false;
      _failure = reason;
      _review = null;
      _selected = null;
    });
  }

  @override
  void dispose() {
    widget.app.removeListener(_validateBinding);
    _end();
    super.dispose();
  }

  Future<void> _submit() async {
    if (_busy || !_checked || _closed) return;
    if (!_current ||
        widget.app.snapshot.phase != ConnectionPhase.disconnected) {
      _fail();
      return;
    }
    setState(() {
      _busy = true;
      _checked = false;
    });
    try {
      if (_review == null) {
        final operation = widget.client.firefoxRegionAttempt(_profile.id);
        _operation = operation;
        _expiry = Timer(
          const Duration(minutes: 5),
          () => _fail(FirefoxRegionFailure.timeout),
        );
        final review = await operation.review(
          acceptedVersion: firefoxNoticeVersion,
        );
        if ((review.remainingBytes ?? 1) <= 0) {
          _fail(FirefoxRegionFailure.quota);
          return;
        }
        if (!_current ||
            review.nodes.isEmpty ||
            review.nodes.length > 512 ||
            review.nodes.map((n) => n.id).toSet().length !=
                review.nodes.length ||
            review.maskedAccount.isEmpty ||
            review.validFor <= Duration.zero ||
            review.validFor > const Duration(minutes: 5) ||
            review.nodes.any(
              (n) =>
                  n.operation.isEmpty ||
                  n.operation != review.nodes.first.operation ||
                  n.id.isEmpty ||
                  !RegExp(r'^[A-Z]{2}$').hasMatch(n.country) ||
                  n.peer != review.nodes.first.peer ||
                  n.peer.isEmpty,
            )) {
          _fail();
          return;
        }
        _expiry?.cancel();
        _expiry = Timer(
          review.validFor,
          () => _fail(FirefoxRegionFailure.timeout),
        );
        final seconds = (review.validFor.inMilliseconds / 1000).ceil();
        _remaining = seconds;
        _countdown = Timer.periodic(const Duration(seconds: 1), (timer) {
          if (mounted && !_closed) {
            setState(() => _remaining = seconds - timer.tick);
          }
        });
        setState(() {
          _review = review;
          _selected = review.nodes.first;
          _busy = false;
        });
      } else {
        _countdown?.cancel();
        await _operation!.connect(
          _selected!,
          acceptedVersion: firefoxNoticeVersion,
        );
        if (!_current) {
          _fail();
          return;
        }
        _expiry?.cancel();
        _operation = null;
        _closed = true;
        if (mounted) Navigator.of(context).pop();
      }
    } on FirefoxRegionFailure catch (reason) {
      _fail(reason);
    } on Object {
      // Neither native error text nor account/endpoint details belong in logs.
      _fail(
        _review == null
            ? FirefoxRegionFailure.account
            : FirefoxRegionFailure.proxy,
      );
    }
  }

  @override
  Widget build(BuildContext context) {
    final s = widget.app.strings;
    final review = _review;
    return PopScope<void>(
      onPopInvokedWithResult: (didPop, _) {
        if (didPop) _end();
      },
      child: UsqueDialog(
        icon: LucideIcons.globe,
        title: 'Firefox IP Protection',
        subtitle: s.get('firefox_once'),
        scrollTitle: true,
        content: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (_failed)
              Text(switch (_failure!) {
                FirefoxRegionFailure.account =>
                  "Mozilla · ${s.get('diag_fail_AUTHENTICATION_FAILED')}",
                FirefoxRegionFailure.quota =>
                  s.get('firefox_quota').replaceAll('{n}', '0 B'),
                FirefoxRegionFailure.rateLimited => s.get('firefox_rate'),
                FirefoxRegionFailure.changed => s.get('region_changed'),
                FirefoxRegionFailure.timeout => s.get('operation_timeout'),
                FirefoxRegionFailure.proxy =>
                  "Fastly · ${s.get('region_failed')}",
                FirefoxRegionFailure.warp =>
                  "WARP HTTP/3 · ${s.get('region_failed')}",
              }, key: const ValueKey('firefox-failed'))
            else if (_busy) ...[
              const LinearProgressIndicator(),
              const SizedBox(height: 12),
              Text(s.get('connecting')),
            ] else ...[
              if (review == null)
                _Disclosure(strings: s, description: s.get('firefox_notice'))
              else ...[
                Text(review.maskedAccount),
                Text(
                  s
                      .get('firefox_quota')
                      .replaceAll(
                        '{n}',
                        review.remainingBytes == null
                            ? s.get('diag_unknown')
                            : '${review.remainingBytes} B',
                      ),
                ),
                Text(
                  s
                      .get('region_remaining')
                      .replaceAll('{time}', '$_remaining s'),
                ),
                const SizedBox(height: 12),
                DropdownButton<FirefoxNode>(
                  key: const ValueKey('firefox-node'),
                  isExpanded: true,
                  itemHeight: null,
                  value: _selected,
                  items: [
                    for (final (index, node) in review.nodes.indexed)
                      DropdownMenuItem(
                        value: node,
                        child: Text(
                          'Fastly · ${s.countryName(node.country)} · ${index + 1}',
                        ),
                      ),
                  ],
                  onChanged: (node) => setState(() {
                    _checked = false;
                    _selected = node;
                  }),
                ),
                Text(
                  'WARP · ${_selected!.peer}',
                  textDirection: TextDirection.ltr,
                ),
                const SizedBox(height: 12),
                Text(regionRuntimeHint(s, _profile)),
                const SizedBox(height: 8),
                Text(s.get('firefox_review')),
              ],
              const SizedBox(height: 8),
              CheckboxListTile(
                key: ValueKey(
                  review == null
                      ? 'firefox-account-consent'
                      : 'firefox-handshake-consent',
                ),
                value: _checked,
                contentPadding: EdgeInsets.zero,
                controlAffinity: ListTileControlAffinity.leading,
                title: Text(
                  s.get(review == null ? 'firefox_check' : 'firefox_allow'),
                ),
                onChanged: (v) => setState(() => _checked = v ?? false),
              ),
            ],
          ],
        ),
        actions: [
          TextButton(
            key: const ValueKey('firefox-cancel'),
            onPressed: () {
              _end();
              Navigator.of(context).pop();
            },
            child: Text(
              s.get(
                _busy || review != null
                    ? 'firefox_stop'
                    : _failed
                    ? 'close'
                    : 'cancel',
              ),
            ),
          ),
          if (!_failed)
            FilledButton(
              key: const ValueKey('firefox-submit'),
              onPressed: _checked && !_busy ? _submit : null,
              child: Text(
                review == null
                    ? "${s.get('continue')} · Mozilla"
                    : s.get('connect'),
              ),
            ),
        ],
      ),
    );
  }
}
