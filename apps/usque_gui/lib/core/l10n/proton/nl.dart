const kProtonNl = <String, String>{
  'guest_unavailable_macos':
      'Aanmelden als gast is niet beschikbaar op macOS. Meld u aan met een Proton-account.',
  'verification_unavailable_macos':
      'Proton vereist een menselijke verificatie die deze macOS-app niet ondersteunt. Gebruik een ander Proton-account of importeer een WireGuard-configuratie.',
  'empty_login': 'Meld u aan om een Proton-account toe te voegen.',
  'fallback_account':
      'Proton is niet bereikbaar. Selecteer een bestaand WARP-account en probeer het opnieuw.',
  'fallback_failed':
      'Verbinding via WARP mislukt. Controleer het geselecteerde WARP-account en het netwerk en probeer opnieuw.',
  'fallback_starting': 'Verbinden via WARP…',
  'fallback_active':
      'Deze accountbewerking verloopt via WARP, inclusief verificatie.',
  'connection_api':
      'Een Proton-API-aanvraag is mislukt. Probeer opnieuw of controleer het Proton-account bij Ketenproxy.',
  'connection_authentication':
      'Proton-autorisatie mislukt. Open Ketenproxy en meld je opnieuw aan bij Proton.',
  'connection_certificate':
      'Proton heeft het verbindingscertificaat geweigerd en het herstel is mislukt. Maak opnieuw verbinding of meld je opnieuw aan bij Proton.',
  'connection_restricted':
      'De Proton-server is tijdelijk beperkt. Probeer opnieuw of kies een andere server.',
  'connection_sessions':
      'De limiet voor gelijktijdige Proton-verbindingen is bereikt. Verbreek een andere Proton-sessie en probeer opnieuw.',
  'connection_key':
      'Proton heeft deze verbindingssleutel in meerdere sessies gevonden. Verbreek de andere sessie en probeer opnieuw.',
  'connection_policy':
      'Proton heeft deze verbinding beperkt op grond van het account- of gebruiksbeleid. Controleer het account of kies een andere server.',
  'connection_server':
      'De Proton-server kon de verbinding niet autoriseren. Probeer een andere server.',
  'connection_protocol':
      'Het verbindingsantwoord van Proton kon niet worden gevalideerd. Probeer opnieuw of kies een andere server.',
  'connection_transport':
      'Proton is niet bereikbaar. Controleer je netwerk of kies een andere server.',
  'connection_reconnect': 'Proton-autorisatie vernieuwd. Opnieuw verbinden…',
  'connection_review':
      'Open Ketenproxy om het Proton-account en de geselecteerde server te controleren.',
  'connection_retry':
      'Probeer de Proton-verbinding opnieuw of kies een andere server.',
  'title': 'Proton VPN',
  'guest': 'Doorgaan als gast',
  'guest_explanation':
      'Usque maakt een gastaccount voor Proton VPN aan. Je hebt geen e-mailadres of wachtwoord nodig.',
  'independent_client':
      'Proton AG levert Proton VPN. Usque is een externe client die niet aan Proton AG is verbonden.',
  'terms': 'Servicevoorwaarden van Proton',
  'privacy_policy': 'Privacybeleid van Proton',
  'vpn_privacy': 'Privacybeleid van Proton VPN',
  'consent':
      'Ik heb de servicevoorwaarden en het privacybeleid van Proton gelezen en ga ermee akkoord. Ik heb ook het privacybeleid van Proton VPN gelezen.',
  'agree_continue': 'Akkoord en doorgaan',
  'login': 'Aanmelden bij Proton',
  'username': 'Gebruikersnaam',
  'password': 'Wachtwoord',
  'totp': 'Code uit de authenticator-app',
  'submit': 'Doorgaan',
  'verify': 'Verificatie voltooien',
  'verification_hint': 'Los de puzzel op in het officiële verificatievenster.',
  'choose_node': 'Een gratis server kiezen',
  'working': 'Proton VPN voorbereiden…',
  'waiting_totp': 'Voer de code uit je authenticator-app in om door te gaan.',
  'waiting_verification': 'Verificatie vereist',
  'waiting_node': 'Kies een server om het instellen te voltooien.',
  'completed':
      'Account opgeslagen. Selecteer het en pas de wijzigingen toe om Proton VPN te gebruiken.',
  'cancelled': 'Instellen geannuleerd',
  'failed':
      'Instellen van Proton mislukt. Probeer het opnieuw wanneer je klaar bent.',
  'result_unconfirmed':
      'Het resultaat van het instellen van Proton is niet bevestigd. Vernieuw de status om door te gaan of annuleer het lopende instellen voordat je opnieuw begint.',
  'unavailable': 'Proton VPN is niet beschikbaar in deze versie van Usque.',
  'bad_credentials':
      'Controleer je Proton-gebruikersnaam, wachtwoord of authenticatiecode.',
  'rate_limited':
      'Proton heeft deze aanvraag beperkt. Wacht voordat je het opnieuw probeert.',
  'network':
      'Proton is niet bereikbaar. Controleer je netwerk of VPN en probeer opnieuw.',
  'verification_failed':
      'De verificatie kon niet worden voltooid. Begin opnieuw met instellen.',
  'verification_invalid':
      'Proton heeft het verificatieresultaat geweigerd. Begin opnieuw met instellen om een nieuwe verificatie te krijgen.',
  'accounts': 'Proton-accounts',
  'add_account': 'Account toevoegen',
  'account_actions': 'Accountacties',
  'resolve_on_connect':
      'De server en autorisatie worden bij het verbinden gecontroleerd.',
  'account': 'Proton-account',
  'signed_in': 'Aangemeld',
  'session_requires_login': 'Aanmelden vereist voor sessie',
  'selected_server': 'Server',
  'automatic_server': 'Automatisch',
  'automatic_hint': 'Kies bij het verbinden de server met de laagste latentie.',
  'available_servers': 'Beschikbare servers',
  'choose_server': 'Een server kiezen',
  'search_servers': 'Zoeken op naam, land of stad',
  'load_servers': 'Serverlijst laden',
  'change_server': 'Server wijzigen',
  'refresh_servers': 'Lijst vernieuwen',
  'remove_account': 'Account verwijderen',
  'remove_account_confirm':
      'Dit account en de opgeslagen serverkeuze verwijderen? Afmelden trekt ook de opgeslagen sessies van deze app in. Alleen lokaal verwijderen laat externe sessies ongewijzigd. De opgeslagen keuze voor de ketenproxy wordt gewist.',
  'forget_local': 'Alleen lokaal verwijderen',
  'sign_out_remove': 'Afmelden en verwijderen',
  'current_account': 'Verbonden account',
  'saved_account': 'Opgeslagen keuze',
  'next_connection': 'Serverkeuze opgeslagen voor de volgende verbinding.',
  'disconnect_to_change':
      'Verbreek de verbinding van dit account voordat je de server wijzigt of het account verwijdert.',
  'cleanup_pending':
      'Het intrekken van een eerdere sessie kon niet worden bevestigd. Meld je opnieuw af of kies uitdrukkelijk voor alleen lokaal verwijderen.',
  'selected_server_unavailable':
      'De geselecteerde server is niet beschikbaar. Kies een andere server of Automatisch.',
  'close': 'Sluiten',
  'verification_error': 'Verificatiefout',
  'refresh': 'Autorisatie vernieuwen of server wijzigen',
  'logout': 'Afmelden en verwijderen',
  'forget': 'Alleen van dit apparaat verwijderen',
  'forget_confirm':
      'Deze Proton-configuratie en opgeslagen sessie van dit apparaat verwijderen? De externe Proton-sessie wordt hierdoor niet ingetrokken.',
  'removed': 'Het Proton-account is van dit apparaat verwijderd.',
  'needs_login': 'Opnieuw aanmelden',
  'expires': 'Autorisatie verloopt',
  'unsupported_second_factor':
      'Dit account vereist een aanmeldmethode die hier niet wordt ondersteund.',
  'reauthentication_required':
      'Meld je opnieuw aan om deze Proton-sessie te vernieuwen.',
  'profile_in_use':
      'Verbreek de verbinding van dit account voordat je het wijzigt of verwijdert.',
  'session_busy':
      'Er loopt nog een andere Proton-bewerking. Wacht of annuleer deze eerst.',
  'api_rejected':
      'Proton heeft deze aanvraag geweigerd. De onderstaande codes geven het serverantwoord aan.',
  'session_not_allowed':
      'Proton staat deze client niet toe een sessie te maken.',
  'credentialless_disabled':
      'Proton-gasttoegang is momenteel niet beschikbaar.',
  'no_free_nodes':
      'Proton heeft geen beschikbare WireGuard-servers voor dit account teruggestuurd.',
  'invalid_directory':
      'Proton heeft een niet-ondersteunde serverlijst teruggestuurd.',
  'invalid_client_configuration':
      'Proton heeft geen bruikbare WireGuard-poorten teruggestuurd.',
  'stage': 'Mislukte stap',
  'stage_anonymous_session': 'Anonieme sessie maken',
  'stage_credentialless': 'Gastaccount maken',
  'stage_session_scopes': 'Gastautorisatie controleren',
  'stage_protected_user': 'Account controleren',
  'stage_vpn_permissions': 'VPN-toegang controleren',
  'stage_session_refresh': 'Sessie vernieuwen',
  'stage_srp_info': 'Aanmelden starten',
  'stage_srp_proof': 'Aanmelding verifiëren',
  'stage_totp': 'Authenticatiecode verifiëren',
  'stage_directory': 'Servers laden',
  'stage_certificate': 'VPN-autorisatie aanvragen',
  'stage_secure_storage': 'Configuratie opslaan',
  'stage_session_revoke': 'Sessie intrekken',
  'expired':
      'Het verificatie- of invoerverzoek is verlopen. Begin opnieuw met instellen.',
  'underlay_changed':
      'De netwerkomgeving is gewijzigd. Begin opnieuw met instellen.',
  'remote_unknown':
      'Het intrekken van de externe sessie kon niet worden bevestigd.',
  'cancelled_remote_unknown':
      'Geannuleerd op dit apparaat. Het intrekken van de externe sessie kon niet worden bevestigd.',
  'privacy':
      'Je wachtwoord wordt alleen voor het aanmelden gebruikt. Sessies en sleutels zijn op dit apparaat beveiligd.',
  'empty':
      'Meld je aan of ga door als gast om een Proton-account toe te voegen.',
};
