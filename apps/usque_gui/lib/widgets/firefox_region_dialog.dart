import 'dart:async';

import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../services/firefox_region_client.dart';
import '../state/app_controller.dart';
import 'external_link.dart';
import 'tv_text_input.dart';
import 'usque_dialog.dart';

/// Manage a source. Connections always start from the ordinary WARP country picker.
Future<void> showFirefoxRegionDialog(
  BuildContext context,
  AppController app,
  FirefoxRegionClient client,
) => showDialog<void>(
  context: context,
  barrierDismissible: false,
  builder: (_) => _FirefoxDialog(app: app, client: client),
);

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
        Text(description),
        const SizedBox(height: 12),
        Text(
          strings.get('firefox_risk'),
          key: const ValueKey('firefox-risk'),
          style: Theme.of(context).textTheme.titleSmall,
        ),
        ExpansionTile(
          key: const ValueKey('firefox-policies'),
          tilePadding: EdgeInsets.zero,
          expandedAlignment: AlignmentDirectional.centerStart,
          expandedCrossAxisAlignment: CrossAxisAlignment.start,
          title: Text('$terms · $privacy'),
          children: [
            for (final (name, url) in [
              (
                'Mozilla · $terms',
                'https://www.mozilla.org/about/legal/terms/services/',
              ),
              (
                strings.get('firefox_aup'),
                'https://www.mozilla.org/about/legal/acceptable-use/',
              ),
              (
                'Mozilla · $privacy',
                'https://www.mozilla.org/privacy/mozilla-accounts/',
              ),
              (
                'Firefox · $privacy',
                'https://www.mozilla.org/privacy/firefox/',
              ),
            ])
              TextButton.icon(
                onPressed: () => openExternalLink(context, strings, url),
                icon: const Icon(LucideIcons.externalLink, size: 16),
                label: Text(name),
              ),
          ],
        ),
      ],
    );
  }
}

String _quotaLabel(int bytes) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  var size = bytes.toDouble();
  var index = 0;
  while (size >= 1000 && index < units.length - 1) {
    size /= 1000;
    index++;
  }
  final amount = (size * 10).floor() / 10;
  return '${amount.toStringAsFixed(amount == amount.truncate() ? 0 : 1)} ${units[index]}';
}

enum _SignInStage { disclosure, credentials, browserWait, codeInput, emailLink }

class _FirefoxDialog extends StatefulWidget {
  const _FirefoxDialog({required this.app, required this.client});
  final AppController app;
  final FirefoxRegionClient client;

  @override
  State<_FirefoxDialog> createState() => _FirefoxDialogState();
}

class _FirefoxDialogState extends State<_FirefoxDialog> {
  late final String _profileId;
  late final FirefoxPool? _existing;
  FirefoxEnrollment? _pending;
  FirefoxRegionFailure? _failure;
  String? _inlineError;
  _SignInStage _stage = _SignInStage.disclosure;
  String _codeStep = 'need_email_code';
  String? _jobId;
  Timer? _pollTimer;
  bool _polling = false;
  bool _busy = false;
  bool _closed = false;
  bool _browserOpen = false;
  bool _obscurePassword = true;

  final _emailController = TextEditingController();
  final _passwordController = TextEditingController();
  final _codeController = TextEditingController();

  FirefoxRegionAuthClient? get _auth => widget.client is FirefoxRegionAuthClient
      ? widget.client as FirefoxRegionAuthClient
      : null;

  FirefoxPool? get _active {
    final pool = widget.client.firefoxPool(_profileId).value;
    return pool != null && pool.availableFor(_profileId) ? pool : null;
  }

  bool get _current =>
      mounted &&
      !_closed &&
      widget.app.activeProfile.id == _profileId &&
      identical(widget.app.firefoxRegionClient, widget.client);

  @override
  void initState() {
    super.initState();
    _profileId = widget.app.activeProfile.id;
    _existing = _active;
    widget.app.addListener(_validateBinding);
  }

  void _validateBinding() {
    if (!_current) _fail(FirefoxRegionFailure.changed);
  }

  void _stopInteractiveJob({required bool cancelRemote}) {
    _pollTimer?.cancel();
    _pollTimer = null;
    final jobId = _jobId;
    _jobId = null;
    if (cancelRemote && jobId != null) {
      unawaited(_auth?.cancelFirefoxJob(jobId));
    }
    if (_browserOpen) {
      _browserOpen = false;
      FirefoxBrowserBridge.detach();
      unawaited(_auth?.closeFirefoxBrowserSignIn());
    }
  }

  void _end() {
    _closed = true;
    final pending = _pending;
    _pending = null;
    pending?.cancel();
    _stopInteractiveJob(cancelRemote: true);
  }

  @override
  void dispose() {
    widget.app.removeListener(_validateBinding);
    _end();
    _emailController.dispose();
    _passwordController.dispose();
    _codeController.dispose();
    super.dispose();
  }

  void _fail(FirefoxRegionFailure failure) {
    if (_closed || !mounted) return;
    _end();
    setState(() {
      _busy = false;
      _failure = failure;
    });
  }

  FirefoxRegionFailure _mapFailureCode(String? code) => switch (code) {
    'firefox_quota_exhausted' => FirefoxRegionFailure.quota,
    'firefox_rate_limited' => FirefoxRegionFailure.rateLimited,
    'firefox_selection_changed' => FirefoxRegionFailure.changed,
    'firefox_timeout' => FirefoxRegionFailure.timeout,
    _ => FirefoxRegionFailure.account,
  };

  String _inlineErrorLabel(AppStrings s, String? code) => switch (code) {
    'firefox_no_account' =>
      "Mozilla · ${s.get('diag_fail_AUTHENTICATION_FAILED')} (account not found)",
    'firefox_wrong_password' =>
      "Mozilla · ${s.get('diag_fail_AUTHENTICATION_FAILED')} (incorrect password)",
    'firefox_no_password' =>
      "Mozilla · ${s.get('diag_fail_AUTHENTICATION_FAILED')} (Google/Apple account — use browser sign-in)",
    'firefox_wrong_code' =>
      "Mozilla · ${s.get('diag_fail_AUTHENTICATION_FAILED')} (invalid code)",
    'firefox_region_unavailable' =>
      "Mozilla · ${s.get('region_no_nodes')} (HTTP 451)",
    'firefox_blocked' => "Mozilla · ${s.get('firefox_rate')} (HTTP 406)",
    'firefox_quota_exhausted' =>
      s.get('firefox_quota').replaceAll('{n}', '0 B'),
    'firefox_rate_limited' => s.get('firefox_rate'),
    'firefox_timeout' => s.get('operation_timeout'),
    _ => "Mozilla · ${s.get('diag_fail_AUTHENTICATION_FAILED')}",
  };

  Future<void> _submit() async {
    if (_busy || _closed) return;
    if (!_current || !identical(_active, _existing)) {
      _fail(FirefoxRegionFailure.changed);
      return;
    }
    // Production engine clients use the interactive dual sign-in flow after consent.
    if (_existing == null && _auth != null) {
      setState(() {
        _stage = _SignInStage.credentials;
        _inlineError = null;
      });
      return;
    }
    setState(() => _busy = true);
    try {
      if (_existing != null) {
        await widget.client.removeFirefoxPool(_profileId);
      } else {
        final enrollment = widget.client.firefoxEnrollment(_profileId);
        _pending = enrollment;
        await enrollment
            .enroll(acceptedVersion: firefoxNoticeVersion)
            .timeout(const Duration(minutes: 5));
      }
      if (!mounted || !_current) return;
      final next = widget.client.firefoxPool(_profileId).value;
      if (_existing == null &&
              (next == null || !next.availableFor(_profileId)) ||
          _existing != null && next != null) {
        _fail(FirefoxRegionFailure.changed);
        return;
      }
      _pending = null;
      _closed = true;
      Navigator.of(context).pop();
    } on TimeoutException {
      _fail(FirefoxRegionFailure.timeout);
    } on FirefoxRegionFailure catch (reason) {
      _fail(reason);
    } on Object {
      _fail(FirefoxRegionFailure.account);
    }
  }

  Future<void> _startBrowserSignIn() async {
    final auth = _auth;
    if (auth == null || _busy || _closed) return;
    setState(() {
      _busy = true;
      _inlineError = null;
    });
    try {
      await auth.refreshFirefoxPool(_profileId);
      if (!mounted || !_current) return;
      FirefoxBrowserBridge.attach(
        onSession: _onBrowserSession,
        onClosed: _onBrowserClosed,
      );
      final opened = await auth.openFirefoxBrowserSignIn(
        url: auth.firefoxBrowserLoginUrl,
        userAgent: auth.firefoxUserAgent,
      );
      if (!mounted || !_current) {
        FirefoxBrowserBridge.detach();
        return;
      }
      if (!opened) {
        FirefoxBrowserBridge.detach();
        setState(() {
          _busy = false;
          _inlineError = widget.app.strings.get('firefox_browser');
        });
        return;
      }
      setState(() {
        _browserOpen = true;
        _stage = _SignInStage.browserWait;
      });
    } on Object {
      FirefoxBrowserBridge.detach();
      if (!mounted) return;
      setState(() {
        _busy = false;
        _inlineError = _inlineErrorLabel(widget.app.strings, null);
      });
    }
  }

  void _onBrowserSession(String email, String sessionToken) {
    final auth = _auth;
    if (auth == null || _closed || !mounted) return;
    if (_jobId != null) {
      final previous = _jobId!;
      _jobId = null;
      _pollTimer?.cancel();
      unawaited(auth.cancelFirefoxJob(previous));
    }
    unawaited(_beginBrowserExchange(auth, email, sessionToken));
  }

  Future<void> _beginBrowserExchange(
    FirefoxRegionAuthClient auth,
    String email,
    String sessionToken,
  ) async {
    try {
      final state = await auth.startFirefoxBrowserLogin(
        profileId: _profileId,
        acceptedVersion: firefoxNoticeVersion,
        email: email,
        sessionToken: sessionToken,
      );
      if (!mounted || !_current) return;
      if (state.jobId == null) {
        _stopInteractiveJob(cancelRemote: false);
        setState(() {
          _busy = false;
          _stage = _SignInStage.credentials;
          _inlineError = _inlineErrorLabel(widget.app.strings, state.error);
        });
        return;
      }
      _startPolling(state.jobId!);
    } on Object {
      if (!mounted) return;
      _stopInteractiveJob(cancelRemote: false);
      setState(() {
        _busy = false;
        _stage = _SignInStage.credentials;
        _inlineError = _inlineErrorLabel(widget.app.strings, null);
      });
    }
  }

  void _onBrowserClosed() {
    if (!mounted || _closed) return;
    _browserOpen = false;
    FirefoxBrowserBridge.detach();
    if (_stage == _SignInStage.browserWait) {
      _stopInteractiveJob(cancelRemote: true);
      setState(() {
        _busy = false;
        _stage = _SignInStage.credentials;
      });
    }
  }

  Future<void> _startPasswordSignIn() async {
    final auth = _auth;
    if (auth == null || _busy || _closed) return;
    final email = _emailController.text.trim();
    final password = _passwordController.text;
    if (email.isEmpty || password.isEmpty) {
      setState(() {
        _inlineError = _inlineErrorLabel(widget.app.strings, null);
      });
      return;
    }
    setState(() {
      _busy = true;
      _inlineError = null;
    });
    try {
      final state = await auth.startFirefoxPasswordLogin(
        profileId: _profileId,
        acceptedVersion: firefoxNoticeVersion,
        email: email,
        password: password,
      );
      _passwordController.clear();
      if (!mounted || !_current) return;
      if (state.jobId == null) {
        setState(() {
          _busy = false;
          _inlineError = _inlineErrorLabel(widget.app.strings, state.error);
        });
        return;
      }
      _startPolling(state.jobId!);
    } on Object {
      _passwordController.clear();
      if (!mounted) return;
      setState(() {
        _busy = false;
        _inlineError = _inlineErrorLabel(widget.app.strings, null);
      });
    }
  }

  Future<void> _submitVerificationCode() async {
    final auth = _auth;
    final jobId = _jobId;
    if (auth == null || jobId == null || _busy || _closed) return;
    final code = _codeController.text.trim();
    if (_stage == _SignInStage.codeInput && code.isEmpty) return;
    setState(() {
      _busy = true;
      _inlineError = null;
    });
    try {
      await auth.submitFirefoxCode(jobId: jobId, code: code);
      _codeController.clear();
      if (!mounted || !_current) return;
      _startPolling(jobId);
    } on Object {
      if (!mounted) return;
      setState(() {
        _busy = false;
        _inlineError = _inlineErrorLabel(widget.app.strings, null);
      });
    }
  }

  void _startPolling(String jobId) {
    _jobId = jobId;
    _pollTimer?.cancel();
    _pollTimer = Timer.periodic(
      const Duration(milliseconds: 500),
      (_) => unawaited(_pollOnce(jobId)),
    );
    unawaited(_pollOnce(jobId));
  }

  Future<void> _pollOnce(String jobId) async {
    final auth = _auth;
    if (auth == null || _polling || _closed || _jobId != jobId || !mounted) {
      return;
    }
    _polling = true;
    try {
      final state = await auth.pollFirefoxJob(jobId);
      if (!mounted || !_current || _jobId != jobId) return;
      switch (state.step) {
        case 'done':
          _stopInteractiveJob(cancelRemote: false);
          final next = widget.client.firefoxPool(_profileId).value;
          if (next == null || !next.availableFor(_profileId)) {
            _fail(FirefoxRegionFailure.changed);
            return;
          }
          _closed = true;
          Navigator.of(context).pop();
        case 'failed':
          _stopInteractiveJob(cancelRemote: false);
          if (state.error == 'firefox_quota_exhausted' ||
              state.error == 'firefox_rate_limited') {
            _fail(_mapFailureCode(state.error));
            return;
          }
          setState(() {
            _busy = false;
            _stage = _SignInStage.credentials;
            _inlineError = _inlineErrorLabel(widget.app.strings, state.error);
          });
        case 'cancelled':
          _stopInteractiveJob(cancelRemote: false);
          setState(() {
            _busy = false;
            _stage = _SignInStage.credentials;
          });
        case 'need_email_code' || 'need_totp' || 'need_unblock_code':
          _pollTimer?.cancel();
          _pollTimer = null;
          setState(() {
            _busy = false;
            _codeStep = state.step!;
            _stage = _SignInStage.codeInput;
            _inlineError = state.error != null
                ? _inlineErrorLabel(widget.app.strings, state.error)
                : null;
          });
        case 'need_email_link':
          setState(() {
            _busy = false;
            _stage = _SignInStage.emailLink;
            _inlineError = null;
          });
        default:
          // Still working.
          break;
      }
    } on Object {
      // Retry on next tick.
    } finally {
      _polling = false;
    }
  }

  Widget _buildCredentialsStage(AppStrings s) {
    final auth = _auth!;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (_inlineError != null) ...[
          Text(
            _inlineError!,
            key: const ValueKey('firefox-inline-error'),
            style: TextStyle(color: Theme.of(context).colorScheme.error),
          ),
          const SizedBox(height: 12),
        ],
        if (auth.supportsFirefoxBrowserSignIn) ...[
          FilledButton.icon(
            key: const ValueKey('firefox-browser-signin'),
            onPressed: _busy ? null : _startBrowserSignIn,
            icon: const Icon(LucideIcons.globe, size: 16),
            label: Text(s.get('firefox_signin')),
          ),
          const SizedBox(height: 16),
          const Divider(height: 1),
          const SizedBox(height: 16),
        ],
        tvTextField(
          key: const ValueKey('firefox-email'),
          controller: _emailController,
          enabled: !_busy,
          keyboardType: TextInputType.emailAddress,
          autofillHints: const [AutofillHints.email],
          decoration: const InputDecoration(
            labelText: 'Mozilla account email',
            border: OutlineInputBorder(),
          ),
        ),
        const SizedBox(height: 12),
        tvTextField(
          key: const ValueKey('firefox-password'),
          controller: _passwordController,
          enabled: !_busy,
          obscureText: _obscurePassword,
          autofillHints: const [AutofillHints.password],
          onSubmitted: (_) => _startPasswordSignIn(),
          decoration: InputDecoration(
            labelText: 'Password',
            border: const OutlineInputBorder(),
            suffixIcon: IconButton(
              onPressed: () =>
                  setState(() => _obscurePassword = !_obscurePassword),
              icon: Icon(
                _obscurePassword ? LucideIcons.eye : LucideIcons.eyeOff,
                size: 18,
              ),
            ),
          ),
        ),
      ],
    );
  }

  Widget _buildCodeStage() {
    final label = switch (_codeStep) {
      'need_totp' => 'Authenticator 6-digit code',
      'need_unblock_code' => 'Email unblock code',
      _ => 'Email verification code',
    };
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (_inlineError != null) ...[
          Text(
            _inlineError!,
            key: const ValueKey('firefox-inline-error'),
            style: TextStyle(color: Theme.of(context).colorScheme.error),
          ),
          const SizedBox(height: 12),
        ],
        tvTextField(
          key: const ValueKey('firefox-code'),
          controller: _codeController,
          enabled: !_busy,
          autofocus: true,
          onSubmitted: (_) => _submitVerificationCode(),
          decoration: InputDecoration(
            labelText: label,
            border: const OutlineInputBorder(),
          ),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final s = widget.app.strings;
    final existing = _existing;
    final failure = _failure;
    return PopScope<void>(
      onPopInvokedWithResult: (didPop, _) {
        if (didPop) _end();
      },
      child: UsqueDialog(
        icon: LucideIcons.globe,
        title: 'Firefox IP Protection',
        scrollTitle: true,
        content: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (failure != null)
              Text(switch (failure) {
                FirefoxRegionFailure.account =>
                  "Mozilla · ${s.get('diag_fail_AUTHENTICATION_FAILED')}",
                FirefoxRegionFailure.quota =>
                  s.get('firefox_quota').replaceAll('{n}', '0 B'),
                FirefoxRegionFailure.rateLimited => s.get('firefox_rate'),
                FirefoxRegionFailure.changed => s.get('region_changed'),
                FirefoxRegionFailure.timeout => s.get('operation_timeout'),
              }, key: const ValueKey('firefox-failed'))
            else if (_busy) ...[
              const LinearProgressIndicator(),
              if (existing == null) ...[
                const SizedBox(height: 12),
                Semantics(
                  liveRegion: true,
                  child: Text(s.get('firefox_browser')),
                ),
              ],
            ] else if (existing != null) ...[
              Text(
                existing.maskedAccount,
                style: Theme.of(context).textTheme.titleSmall,
              ),
              if (existing.remainingBytes case final bytes?)
                Text(
                  s.get('firefox_quota').replaceAll('{n}', _quotaLabel(bytes)),
                ),
            ] else if (_stage == _SignInStage.credentials)
              _buildCredentialsStage(s)
            else if (_stage == _SignInStage.codeInput)
              _buildCodeStage()
            else if (_stage == _SignInStage.emailLink) ...[
              const LinearProgressIndicator(),
              const SizedBox(height: 12),
              Text(s.get('firefox_browser')),
            ] else
              _Disclosure(strings: s, description: s.get('firefox_pool')),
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
              s.get(failure != null || existing != null ? 'close' : 'cancel'),
            ),
          ),
          if (!_busy && failure == null)
            if (existing != null)
              FilledButton(
                key: const ValueKey('firefox-remove'),
                onPressed: _submit,
                child: Text(s.get('firefox_remove')),
              )
            else if (_stage == _SignInStage.disclosure)
              FilledButton(
                key: const ValueKey('firefox-submit'),
                onPressed: _submit,
                child: Text(s.get('firefox_accept')),
              )
            else if (_stage == _SignInStage.credentials)
              FilledButton(
                key: const ValueKey('firefox-password-submit'),
                onPressed: _startPasswordSignIn,
                child: Text(s.get('firefox_signin')),
              )
            else if (_stage == _SignInStage.codeInput)
              FilledButton(
                key: const ValueKey('firefox-code-submit'),
                onPressed: _submitVerificationCode,
                child: Text(s.get('firefox_signin')),
              ),
        ],
      ),
    );
  }
}
