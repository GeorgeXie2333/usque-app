import '../models/chain_exit_models.dart';

import 'app_strings.dart';
import 'l10n/chain.dart';

extension ChainStrings on AppStrings {
  String chainSourceLabel(ChainSource source) =>
      source == ChainSource.warpWireguard
      ? get('warp_via_wireguard')
      : source.label;

  String chain(String key) {
    final table = kChainCatalogs[catalogId] ?? kChainEn;
    return table[key] ?? kChainEn[key] ?? table['invalid_configuration']!;
  }

  /// Human-readable location for a validation error reported by the engine.
  ///
  /// Field and line come from the validator; configuration values are never
  /// reproduced. Missing parts are omitted rather than shown as blanks.
  String chainError(Map<String, Object?> error) {
    final reason = error['reason'] as String? ?? 'invalid_configuration';
    // OpenVPN directives and WireGuard assignments use different grammars.
    final directive = error['field'] == 'directive';
    final message = chain(
      reason == 'invalid_syntax' && directive
          ? 'invalid_configuration'
          : reason,
    );
    final field = switch (error['field']) {
      'field' when reason == 'invalid_syntax' => 'WireGuard',
      'directive' when reason == 'invalid_syntax' => 'OpenVPN',
      final String value when value.trim().isNotEmpty => value.trim(),
      _ => null,
    };
    final line = switch (error['line']) {
      final int value when value > 0 => value,
      _ => null,
    };
    if (field == null) return message;
    return chain(line == null ? 'error_field' : 'error_location')
        .replaceAll('{message}', message)
        .replaceAll('{field}', field)
        .replaceAll('{line}', '${line ?? ''}');
  }
}
