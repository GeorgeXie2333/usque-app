import 'dart:async';

import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:usque/services/engine_client.dart';
import 'package:usque/state/app_controller.dart';

import 'app_test.dart' show FakeEngineClient;

class AuditEngine extends FakeEngineClient implements TunnelHostClient {
  Completer<Map<String, Object?>>? delayed;
  @override
  Future<Map<String, Object?>> tunnelHostCommand(
    Map<String, Object?> command, {
    String token = '',
    String apiToken = '',
  }) async {
    final pending = delayed;
    if (pending != null) return pending.future;
    return {'active': 1};
  }
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUp(
    () => SharedPreferences.setMockInitialValues({
      'update_checks_enabled': false,
    }),
  );
  for (final late in [false, true]) {
    test(
      'state audit: reset discards tunnel count, late reply = $late',
      () async {
        final engine = AuditEngine();
        final app = AppController(engine);
        addTearDown(app.dispose);
        await app.initialize();
        await Future<void>.delayed(Duration.zero);
        if (late) engine.delayed = Completer<Map<String, Object?>>();
        final listing = app.tunnelHostCommand({'action': 'list'});
        if (!late) {
          await listing;
          expect(app.activeTunnelHosts, 1);
        }
        expect(await app.clearAllData(), true);
        if (late) {
          engine.delayed!.complete({'active': 1});
          await listing;
        }
        expect(app.activeTunnelHosts, 0);
      },
    );
  }
}
