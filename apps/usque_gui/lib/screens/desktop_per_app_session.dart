import 'package:flutter/material.dart';
import 'package:lucide_icons_flutter/lucide_icons.dart';

import '../core/app_strings.dart';
import '../models/app_models.dart';
import '../widgets/common.dart';
import '../widgets/usque_dialog.dart';

/// Display only the immutable selection the Engine acknowledged. A different
/// stored revision must never be presented as the active list.
class DesktopPerAppSessionPanel extends StatelessWidget {
  const DesktopPerAppSessionPanel({
    required this.strings,
    required this.status,
    required this.review,
    required this.busy,
    required this.error,
    required this.refresh,
    required this.change,
    super.key,
  });

  final AppStrings strings;
  final DesktopPerAppStatus? status;
  final DesktopPerAppReview? review;
  final bool busy;
  final String? error;
  final VoidCallback refresh;
  final VoidCallback change;

  @override
  Widget build(BuildContext context) {
    final observed = status;
    final selection = review;
    final stopping = observed?.canStop ?? false;
    final disconnect = observed?.needsDisconnect ?? false;
    final warning = disconnect ? 'app_session_stop_failed' : error;
    final active = observed?.active ?? false;
    final available = observed?.ready ?? false;
    final confirmed =
        active &&
        selection != null &&
        observed?.appliedRevision == selection.revision &&
        observed?.directCount == selection.direct.length;
    final title = switch (observed?.phase) {
      DesktopPerAppPhase.active =>
        strings
            .get('app_session_active')
            .replaceAll('{count}', '${observed!.directCount}'),
      DesktopPerAppPhase.interrupted when !disconnect => strings.get(
        'app_session_interrupted',
      ),
      null => strings.get('app_session_unknown'),
      _ => strings.get('app_session_title'),
    };
    final detail = switch (observed?.phase) {
      DesktopPerAppPhase.unavailable => strings.get('app_session_unsupported'),
      DesktopPerAppPhase.noTunnel => strings.get('app_session_connect'),
      DesktopPerAppPhase.incompatible => strings.get('app_session_requires'),
      DesktopPerAppPhase.ready when selection == null => strings.get(
        'app_session_save',
      ),
      DesktopPerAppPhase.ready when selection!.hasUnsupportedPaths =>
        strings.get('app_session_paths'),
      DesktopPerAppPhase.ready when selection!.direct.isEmpty => strings.get(
        'app_session_empty',
      ),
      DesktopPerAppPhase.ready when !selection!.fits(observed!.directLimit) =>
        strings
            .get('app_session_limit')
            .replaceAll('{count}', '${observed.directLimit}'),
      DesktopPerAppPhase.ready =>
        strings
            .get('app_session_review')
            .replaceAll('{count}', '${selection!.direct.length}'),
      DesktopPerAppPhase.active => strings.get('app_session_lifetime'),
      _ => null,
    };
    final canChange =
        stopping ||
        (available &&
            selection != null &&
            selection.fits(observed!.directLimit));
    return Panel(
      key: const ValueKey('per-app-session'),
      accent: active ? Theme.of(context).colorScheme.primary : null,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        mainAxisSize: MainAxisSize.min,
        children: [
          Semantics(
            liveRegion: true,
            child: ContentHeading(
              icon: active ? LucideIcons.route : LucideIcons.layers3,
              title: title,
              subtitle: detail,
            ),
          ),
          if (warning case final code?) ...[
            const SizedBox(height: 12),
            WarningBanner(
              title: strings.get('error_generic'),
              message: strings.get(code),
              danger: true,
            ),
            if (code == 'app_session_policies' && !stopping) ...[
              const SizedBox(height: 12),
              Text(strings.get('app_session_policy_check')),
              const SizedBox(height: 8),
              SelectableText(
                'netsh interface ipv4 show global store=active\n'
                'netsh interface ipv6 show global store=active',
                textDirection: TextDirection.ltr,
                style: Theme.of(
                  context,
                ).textTheme.bodySmall?.copyWith(fontFamily: 'monospace'),
              ),
            ],
          ],
          if (busy) ...[
            const SizedBox(height: 12),
            const LinearProgressIndicator(),
          ],
          if (available || stopping || observed == null || warning != null)
            Padding(
              padding: const EdgeInsets.only(top: 12),
              child: Wrap(
                spacing: 8,
                runSpacing: 8,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  if (stopping || available)
                    FilledButton(
                      key: ValueKey(
                        stopping ? 'per-app-stop' : 'per-app-review',
                      ),
                      onPressed: busy || !canChange ? null : change,
                      child: Text(
                        strings.get(
                          stopping ? 'app_session_stop' : 'app_session_start',
                        ),
                      ),
                    ),
                  if (observed == null || warning != null)
                    TextButton(
                      onPressed: busy ? null : refresh,
                      child: Text(strings.get('settings_refresh')),
                    ),
                ],
              ),
            ),
          if (confirmed) ...[
            const SizedBox(height: 16),
            _ReviewList(strings: strings, selection: selection),
          ],
        ],
      ),
    );
  }
}

Future<bool> confirmDesktopAppSession(
  BuildContext context,
  AppStrings strings,
  DesktopPerAppReview review,
) async =>
    await showDialog<bool>(
      context: context,
      builder: (context) => UsqueDialog(
        width: 600,
        icon: LucideIcons.route,
        title: strings.get('app_session_confirm'),
        content: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(strings.get('app_session_warning')),
            const SizedBox(height: 12),
            Text(strings.get('app_session_lifetime')),
            const SizedBox(height: 20),
            _ReviewList(strings: strings, selection: review),
          ],
        ),
        actions: [
          TextButton(
            autofocus: true,
            onPressed: () => Navigator.pop(context, false),
            child: Text(strings.get('cancel')),
          ),
          FilledButton(
            key: const ValueKey('per-app-confirm'),
            onPressed: () => Navigator.pop(context, true),
            child: Text(strings.get('app_session_start')),
          ),
        ],
      ),
    ) ==
    true;

class _ReviewList extends StatelessWidget {
  const _ReviewList({required this.strings, required this.selection});
  final AppStrings strings;
  final DesktopPerAppReview selection;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        for (final (label, apps) in [
          ('routing_action_direct', selection.direct),
          ('routing_action_proxy', selection.protected),
        ])
          if (apps.isNotEmpty) ...[
            Text(strings.get(label), style: theme.textTheme.titleSmall),
            for (final path in apps)
              Padding(
                padding: const EdgeInsets.only(top: 6, bottom: 10),
                child: Text(
                  path,
                  textDirection: TextDirection.ltr,
                  style: theme.textTheme.bodyMedium,
                ),
              ),
          ],
      ],
    );
  }
}
