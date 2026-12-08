import 'package:flutter/material.dart';

import '../core/app_strings.dart';
import '../core/country_strings.dart';
import '../models/app_models.dart';
import 'common.dart';
import 'country_flag.dart';

class VpnGateFilters extends StatelessWidget {
  const VpnGateFilters({
    required this.strings,
    required this.favoritesOnly,
    required this.favoriteCount,
    required this.country,
    required this.countries,
    required this.onScopeChanged,
    required this.onCountryChanged,
    this.sort = VpnGateSort.status,
    this.onSortChanged,
    super.key,
  });

  final AppStrings strings;
  final bool favoritesOnly;
  final int favoriteCount;
  final String country;
  final List<VpnGateCountry> countries;
  final ValueChanged<bool> onScopeChanged;
  final ValueChanged<String>? onCountryChanged;
  final VpnGateSort sort;

  /// Favorites keep their saved order, so the sort field is omitted there.
  final ValueChanged<VpnGateSort>? onSortChanged;

  @override
  Widget build(BuildContext context) {
    final sortedCountries = [...countries]
      ..sort((a, b) {
        if (a.code == null) return b.code == null ? 0 : 1;
        if (b.code == null) return -1;
        final byName = strings
            .countryName(a.code, fallback: a.name)
            .toLowerCase()
            .compareTo(
              strings.countryName(b.code, fallback: b.name).toLowerCase(),
            );
        return byName != 0 ? byName : a.code!.compareTo(b.code!);
      });
    final scopes = Wrap(
      key: const ValueKey('vpn-gate-scopes'),
      spacing: 8,
      runSpacing: 8,
      children: [
        for (final favorites in [false, true])
          ChoiceChip(
            key: ValueKey(favorites ? 'vpn-gate-favorites' : 'vpn-gate-pool'),
            label: Text(
              favorites
                  ? '${strings.get('gate_favorites')} ($favoriteCount)'
                  : strings.get('gate_pool'),
            ),
            selected: favoritesOnly == favorites,
            onSelected: (_) => onScopeChanged(favorites),
          ),
      ],
    );
    Widget labelled(Key key, String label, Widget child) => Column(
      key: key,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        ExcludeSemantics(
          child: Text(
            label,
            style: Theme.of(context).textTheme.labelMedium?.copyWith(
              color: Theme.of(context).colorScheme.onSurfaceVariant,
            ),
          ),
        ),
        const SizedBox(height: 8),
        Semantics(label: label, child: child),
      ],
    );
    final sortField = favoritesOnly
        ? null
        : labelled(
            const ValueKey('vpn-gate-sort-field'),
            strings.get('gate_sort'),
            DropdownButtonFormField<VpnGateSort>(
              key: ValueKey('vpn-gate-sort-${sort.name}'),
              initialValue: sort,
              isExpanded: true,
              style: FieldDropdown.valueStyle(context),
              iconSize: FieldDropdown.iconSize,
              decoration: FieldDropdown.decoration(context),
              items: [
                for (final (value, key) in const [
                  (VpnGateSort.status, 'gate_sort_status'),
                  (VpnGateSort.latency, 'gate_sort_latency'),
                  (VpnGateSort.score, 'gate_score'),
                  (VpnGateSort.speed, 'gate_sort_speed'),
                ])
                  DropdownMenuItem(
                    value: value,
                    child: Text(
                      strings.get(key),
                      overflow: TextOverflow.ellipsis,
                    ),
                  ),
              ],
              onChanged: onSortChanged == null
                  ? null
                  : (value) {
                      if (value != null) onSortChanged!(value);
                    },
            ),
          );
    final field = labelled(
      const ValueKey('vpn-gate-country-field'),
      strings.get('gate_country'),
      DropdownButtonFormField<String>(
        key: ValueKey('vpn-gate-country-$country'),
        initialValue: country,
        isExpanded: true,
        style: FieldDropdown.valueStyle(context),
        iconSize: FieldDropdown.iconSize,
        decoration: FieldDropdown.decoration(context),
        items: [
          DropdownMenuItem(
            value: 'ALL',
            child: _countryLabel(null, strings.get('gate_all_countries')),
          ),
          for (final item in sortedCountries)
            DropdownMenuItem(
              value: item.code ?? 'UNKNOWN',
              child: _countryLabel(
                item.code,
                '${item.code == null ? strings.get('gate_unknown_country') : strings.countryName(item.code, fallback: item.name)} (${item.count})',
              ),
            ),
          if (country != 'ALL' &&
              !countries.any((item) => (item.code ?? 'UNKNOWN') == country))
            DropdownMenuItem(
              value: country,
              child: _countryLabel(country, strings.countryName(country)),
            ),
        ],
        onChanged: onCountryChanged == null
            ? null
            : (value) {
                if (value != null) onCountryChanged!(value);
              },
      ),
    );
    return Padding(
      padding: const EdgeInsets.only(bottom: 16),
      child: LayoutBuilder(
        builder: (context, constraints) {
          // These constraints exclude the shell's rail; window width alone can
          // leave the field squeezed when the extended navigation is visible.
          if (constraints.maxWidth < 640 ||
              MediaQuery.textScalerOf(context).scale(14) > 21) {
            return Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                scopes,
                const SizedBox(height: 16),
                field,
                if (sortField != null) ...[
                  const SizedBox(height: 16),
                  sortField,
                ],
              ],
            );
          }
          return Row(
            crossAxisAlignment: CrossAxisAlignment.end,
            children: [
              Expanded(
                child: ConstrainedBox(
                  constraints: const BoxConstraints(minHeight: 56),
                  child: Align(
                    alignment: AlignmentDirectional.centerStart,
                    child: scopes,
                  ),
                ),
              ),
              const SizedBox(width: 24),
              Expanded(child: field),
              if (sortField != null) ...[
                const SizedBox(width: 16),
                SizedBox(width: 184, child: sortField),
              ],
            ],
          );
        },
      ),
    );
  }

  Widget _countryLabel(String? code, String label) => Row(
    children: [
      CountryFlag(countryCode: code),
      const SizedBox(width: 8),
      Expanded(child: Text(label, overflow: TextOverflow.ellipsis)),
    ],
  );
}
