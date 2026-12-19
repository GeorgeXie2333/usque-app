import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/models/network_settings.dart';
import 'package:usque/state/app_controller.dart';
import 'package:usque/state/endpoint_subscriptions_controller.dart';

import 'endpoint_subscriptions_test.dart' show SubscriptionTestEngine;

const _supported = EngineCapabilities(endpointSubscriptions: true);

class _SlowCatalog extends SubscriptionTestEngine {
  final release = Completer<void>();
  bool blocked = false;

  @override
  Future<Map<String, Object?>> endpointSubscriptionCommand(
    Map<String, Object?> request,
  ) async {
    subCalls.add(request);
    if (blocked) await release.future;
    if (request['known_revision'] == 'stable') {
      return {
        'unchanged': true,
        'revision': 'stable',
        'active_account_id': storedActiveProfileId,
      };
    }
    return {...catalogPayload(), 'revision': 'stable'};
  }
}

void main() {
  testWidgets('60 observations during a slow list cause just one follow-up', (
    tester,
  ) async {
    SharedPreferences.setMockInitialValues({'onboarding_complete': true});
    final engine = _SlowCatalog();
    addTearDown(engine.closeEvents);
    final app = AppController(engine);
    await app.initialize();
    addTearDown(app.dispose);
    await tester.pump();
    final subscriptions = app.endpointSubscriptions.catalog!.subscriptions;
    final baseline = app.endpointSubscriptions.debugListStats;
    engine.subCalls.clear();
    engine.blocked = true;
    void observe(int sequence) => app.networkSettings.accept(
      NetworkSettingsState(sourceEpoch: 'session', sequence: sequence),
    );
    for (var i = 1; i <= 60; i++) {
      observe(i);
      await tester.pump();
    }
    expect(engine.subCalls, hasLength(1));
    engine.release.complete();
    await tester.pump();
    observe(60);
    await tester.pump(const Duration(seconds: 1));
    expect(app.networkSettings.state!.sequence, 60);
    expect(engine.subCalls, hasLength(2));
    expect(
      engine.subCalls,
      everyElement({'action': 'list', 'known_revision': 'stable'}),
    );
    expect(
      app.endpointSubscriptions.catalog!.subscriptions,
      same(subscriptions),
    );
    expect(app.endpointSubscriptions.debugListStats, (
      fullLists: baseline.fullLists,
      revisionHits: baseline.revisionHits + 2,
      followUps: baseline.followUps + 1,
    ));
  });

  test(
    'a queued explicit read covers prior invalidations even after failure',
    () async {
      final calls = <Map<String, Object?>>[];
      final blocked = Completer<Map<String, Object?>>();
      final entered = Completer<void>();
      final controller = EndpointSubscriptionsController((request) async {
        calls.add(request);
        if (calls.length == 2) {
          entered.complete();
          return blocked.future;
        }
        return {'revision': 'r${calls.length}', 'subscriptions': []};
      })..setCapabilities(_supported);
      addTearDown(controller.dispose);
      await controller.refresh();
      controller.observeSettings();
      await entered.future;
      controller.observeSettings();
      final forced = controller.refresh(force: true);
      controller.observeSettings();
      blocked.completeError(StateError('stale connection'));
      await forced;
      await Future<void>.delayed(Duration.zero);
      expect(calls, [
        {'action': 'list'},
        {'action': 'list', 'known_revision': 'r1'},
        {'action': 'list'},
      ]);
      expect(controller.catalog!.revision, 'r3');
      expect(controller.errorCode, isNull);
    },
  );

  test(
    'an invalid unchanged reply triggers a full read before applying metadata',
    () async {
      final calls = <Map<String, Object?>>[];
      final controller = EndpointSubscriptionsController((request) async {
        calls.add(request);
        if (request.containsKey('known_revision')) {
          return {
            'revision': 'other',
            'unchanged': true,
            'active_account_id': 'stale',
          };
        }
        return {
          'revision': 'r${calls.length}',
          'subscriptions': [],
          'active_account_id': 'current',
        };
      })..setCapabilities(_supported);
      addTearDown(controller.dispose);
      await controller.refresh();
      controller.observeSettings();
      await controller.refresh();
      expect(calls, hasLength(3));
      expect(calls.last, {'action': 'list'});
      expect(controller.catalog!.revision, 'r3');
      expect(controller.catalog!.activeAccountId, 'current');
    },
  );

  test(
    'a concurrent refresh supersedes both a late list and its retry',
    () async {
      final entered = [Completer<void>(), Completer<void>()];
      final blocked = [Completer<void>(), Completer<void>()];
      var lists = 0;
      final controller = EndpointSubscriptionsController((request) async {
        if (request['action'] == 'refresh') {
          return {'revision': request['id'], 'subscriptions': []};
        }
        final index = lists++;
        if (index == 0) return {'revision': 'initial', 'subscriptions': []};
        if (index == 3) return {'revision': 'new1', 'unchanged': true};
        entered[index - 1].complete();
        await blocked[index - 1].future;
        return {'revision': 'old', 'subscriptions': []};
      })..setCapabilities(_supported);
      addTearDown(controller.dispose);
      controller.addListener(
        () => expect(controller.catalog?.revision, isNot('old')),
      );
      await controller.refresh();
      controller.observeSettings();
      for (var i = 0; i < 2; i++) {
        await entered[i].future;
        await controller.refreshSubscription('new$i');
        blocked[i].complete();
      }
      await Future<void>.delayed(Duration.zero);
      expect(controller.catalog!.revision, 'new1');
      expect(controller.debugListStats, (
        fullLists: 1,
        revisionHits: 1,
        followUps: 1,
      ));
    },
  );

  test(
    'capability loss retires the old result and queued observation',
    () async {
      final entered = Completer<void>();
      final blocked = Completer<Map<String, Object?>>();
      var reads = 0;
      final controller = EndpointSubscriptionsController((request) async {
        if (++reads == 1) {
          entered.complete();
          return blocked.future;
        }
        return {'revision': 'new', 'subscriptions': []};
      })..setCapabilities(_supported);
      addTearDown(controller.dispose);
      controller.addListener(
        () => expect(controller.catalog?.revision, isNot('old')),
      );
      await entered.future;
      controller.observeSettings();
      controller.setCapabilities(null);
      controller.setCapabilities(_supported);
      blocked.complete({'revision': 'old', 'subscriptions': []});
      await controller.refresh();
      await Future<void>.delayed(Duration.zero);
      expect(controller.catalog!.revision, 'new');
      expect(reads, 2);
    },
  );
}
