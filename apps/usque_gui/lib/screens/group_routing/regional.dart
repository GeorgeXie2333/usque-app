part of '../group_routing_screen.dart';

// The public release/mrs directory is keyed by lower-case ISO code. Display
// labels never enter the URL. Category names are separate from country codes.
const _geoServices = {
  'cloudflare': 'Cloudflare',
  'cloudfront': 'CloudFront',
  'facebook': 'Facebook',
  'fastly': 'Fastly',
  'google': 'Google',
  'netflix': 'Netflix',
  'telegram': 'Telegram',
  'twitter': 'X (Twitter)',
  'XK': 'XK',
};

String _geoName(AppStrings s, String id) =>
    _geoServices[id] ?? '${s.countryName(id)} · $id';

class _GeoIpCatalog extends StatefulWidget {
  const _GeoIpCatalog({required this.s});
  final AppStrings s;
  @override
  State<_GeoIpCatalog> createState() => _GeoIpCatalogState();
}

class _GeoIpCatalogState extends State<_GeoIpCatalog> {
  String _filter = '';
  int _limit = 24;
  AppStrings get s => widget.s;
  @override
  Widget build(BuildContext context) {
    final countries = kIsoCountries
        .where(
          (country) => [
            country.code,
            country.name,
            s.countryName(country.code),
          ].any((text) => text.toLowerCase().contains(_filter)),
        )
        .toList(growable: false);
    final services = _geoServices.entries
        .where((e) => e.key != 'XK')
        .where((entry) => entry.value.toLowerCase().contains(_filter))
        .toList(growable: false);
    final left = countries.length - _limit;
    return SubPage(
      contentWidth: 720,
      title: s.get('gr_region'),
      backLabel: s.get('back'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(s.get('gr_region_hint')),
          _gap,
          tvTextField(
            key: const ValueKey('geoip-search'),
            decoration: InputDecoration(
              labelText: s.get('routing_search'),
              prefixIcon: const Icon(LucideIcons.search),
            ),
            enableSuggestions: false,
            autocorrect: false,
            onChanged: (v) => setState(() {
              _filter = v.trim().toLowerCase();
              _limit = 24;
            }),
          ),
          _gap,
          if (services.isNotEmpty) ...[
            ContentGroup(
              title: 'GeoIP · ${s.get('gr_builtins')}',
              children: [
                for (final item in services)
                  LinkRow(
                    key: ValueKey('geoip-${item.key}'),
                    title: item.value,
                    icon: LucideIcons.layers3,
                    onTap: () => Navigator.pop(context, item.key),
                  ),
              ],
            ),
            _gap,
          ],
          if ('xk'.contains(_filter))
            LinkRow(
              key: const ValueKey('geoip-XK'),
              icon: LucideIcons.globe,
              title: 'GeoIP · XK',
              subtitle: 'Loyalsoldier · XK',
              onTap: () => Navigator.pop(context, 'XK'),
            ),
          if (countries.isNotEmpty)
            ContentGroup(
              title: "${s.get('bypass_countries')} · ${countries.length}",
              children: [
                for (final country in countries.take(_limit))
                  ListTile(
                    key: ValueKey('geoip-${country.code}'),
                    leading: CountryFlag(countryCode: country.code),
                    title: Text(s.countryName(country.code)),
                    subtitle: Text(
                      'GeoIP · ${country.code}',
                      textDirection: TextDirection.ltr,
                    ),
                    trailing: const Icon(LucideIcons.chevronRight),
                    onTap: () => Navigator.pop(context, country.code),
                  ),
                if (left > 0)
                  TextButton(
                    onPressed: () => setState(() => _limit += 24),
                    child: Text(
                      s.get('routing_show_more').replaceAll('{count}', '$left'),
                    ),
                  ),
              ],
            ),
          if (countries.isEmpty && services.isEmpty && !'xk'.contains(_filter))
            HintText(s.get('geo_search')),
        ],
      ),
    );
  }
}
