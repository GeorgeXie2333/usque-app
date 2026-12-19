import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:usque/models/app_models.dart';
import 'package:usque/models/network_settings.dart';
import 'package:usque/services/control_codec.dart';

import 'endpoint_selection_test.dart'
    show EndpointEngine, screen, apply, decodeProfile;

class _PrivateEngine extends EndpointEngine {
  @override
  Future<EngineCapabilities?> getCapabilities() async => EngineCapabilities(
    tlsFingerprints: TlsFingerprint.values,
    networkSettingsApplication: true,
    automaticEndpoints: true,
    zeroTrustPrivateNetwork: true,
    meshInbound: true,
  );
}

const _rules = '10.20.0.0/16\nhome.arpa 10.20.0.53';
const _key = ValueKey('zt-private-network');

void main() {
  test('private network survives desktop and Android profile round trips', () {
    final plain = UsqueProfile.defaultProfile();
    final private = plain.copyWith(privateNetwork: _rules);
    expect(networkSettingsChangedFields(plain, private), ['private_network']);
    expect(
      decodeProfile(const ControlCodec().encodeProfile(private)).privateNetwork,
      _rules,
    );
    expect(UsqueProfile.fromMap(private.toMap()).privateNetwork, _rules);
    expect(UsqueProfile.fromMap(plain.toMap()).privateNetwork, isEmpty);
    expect(EngineCapabilities.fromMap({}).zeroTrustPrivateNetwork, isFalse);
    expect(EngineCapabilities.fromMap({}).meshInbound, isFalse);
    expect(plain.meshInbound, isFalse);
    final inbound = plain.copyWith(meshInbound: true);
    expect(networkSettingsChangedFields(plain, inbound), ['mesh_inbound']);
    expect(UsqueProfile.fromMap(inbound.toMap()).meshInbound, isTrue);
    expect(
      decodeProfile(const ControlCodec().encodeProfile(inbound)).meshInbound,
      isTrue,
    );
    expect(
      decodeProfile(const ControlCodec().encodeProfile(plain)).meshInbound,
      isFalse,
    );
    expect(inbound.resetAdvancedDefaults().meshInbound, isFalse);
  });

  testWidgets('consumer accounts never display private network settings', (
    tester,
  ) async {
    await screen(tester, _PrivateEngine());
    expect(find.byKey(_key), findsNothing);
    expect(find.byKey(const ValueKey("zt-mesh-inbound")), findsNothing);
  });

  testWidgets(
    'private settings save independently and stay out of shared settings',
    (tester) async {
      final engine = _PrivateEngine();
      final profile = UsqueProfile.defaultProfile().copyWith(
        endpointSelection: EndpointSelection.custom,
        endpointIpv4: '162.159.197.2',
        endpointIpv6: '2606:4700:102::2',
      );
      engine.storedProfiles = [profile];
      engine.storedIdentityStatuses = {
        profile.id: const ProfileIdentityStatus(
          state: ProfileIdentityState.ready,
          provider: IdentityProvider.zeroTrust,
          licenseState: LicenseState.notApplicable,
          registeredEndpointIpv4: '162.159.197.2',
          registeredEndpointIpv6: '2606:4700:102::2',
        ),
      };
      final app = await screen(
        tester,
        engine,
        locale: LocalePreference.simplifiedChinese,
      );
      final field = find.byKey(_key);
      await tester.ensureVisible(field);
      await tester.enterText(field, _rules);
      await apply(tester, app);
      expect(engine.fields, ['private_network']);
      expect(engine.submitted?.privateNetwork, _rules);
      expect(app.activeProfile.privateNetwork, _rules);
      expect(app.sharedNetwork.privateNetwork, isEmpty);
      final toggle = find.byKey(const ValueKey('zt-mesh-inbound'));
      bool enabled() => tester.widget<SwitchListTile>(toggle).value;
      expect(enabled(), isFalse);
      Future<void> tapSwitch() async {
        await tester.ensureVisible(toggle);
        await tester.pumpAndSettle();
        await tester.tap(toggle);
        await tester.pumpAndSettle();
      }

      await tapSwitch();
      expect(find.text(app.strings.get('zt_mesh_warning')), findsOneWidget);
      await tester.tap(find.text(app.strings.get('cancel')).last);
      await tester.pumpAndSettle();
      expect(enabled(), isFalse);
      await tapSwitch();
      await tester.tap(find.byKey(const ValueKey('zt-mesh-confirm')));
      await tester.pumpAndSettle();
      expect(enabled(), isTrue);
      expect(app.activeProfile.meshInbound, isFalse);
      await apply(tester, app);
      expect(engine.fields, ['mesh_inbound']);
      expect(app.activeProfile.meshInbound, isTrue);
      expect(app.sharedNetwork.meshInbound, isFalse);
      await tapSwitch();
      expect(enabled(), isFalse);
      await apply(tester, app);
      expect(app.activeProfile.meshInbound, isFalse);
      expect(app.activeProfile.privateNetwork, _rules);
      expect(tester.takeException(), isNull);
    },
  );
}
