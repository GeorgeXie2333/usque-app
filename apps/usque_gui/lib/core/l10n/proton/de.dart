const kProtonDe = <String, String>{
  'guest_unavailable_macos':
      'Die Gastanmeldung ist unter macOS nicht verfügbar. Melde dich mit einem Proton-Konto an.',
  'verification_unavailable_macos':
      'Proton verlangt eine menschliche Verifizierung, die diese macOS-App nicht unterstützt. Verwende ein anderes Proton-Konto oder importiere eine WireGuard-Konfiguration.',
  'empty_login': 'Melde dich an, um ein Proton-Konto hinzuzufügen.',
  'fallback_account':
      'Proton ist nicht erreichbar. Wähle ein vorhandenes WARP-Konto und versuche es erneut.',
  'fallback_failed':
      'Verbindung über WARP fehlgeschlagen. Prüfe das gewählte WARP-Konto und das Netzwerk und versuche es erneut.',
  'fallback_starting': 'Verbindung über WARP wird hergestellt…',
  'fallback_active':
      'Dieser Kontovorgang läuft einschließlich Verifizierung über WARP.',
  'connection_api':
      'Eine Proton-API-Anfrage ist fehlgeschlagen. Versuche es erneut oder prüfe das Proton-Konto unter Kettenproxy.',
  'connection_authentication':
      'Proton-Autorisierung fehlgeschlagen. Öffne Kettenproxy und melde dich erneut bei Proton an.',
  'connection_certificate':
      'Proton hat das Verbindungszertifikat abgelehnt und die Wiederherstellung ist fehlgeschlagen. Verbinde dich neu oder melde dich erneut bei Proton an.',
  'connection_restricted':
      'Der Proton-Server ist vorübergehend eingeschränkt. Versuche es erneut oder wähle einen anderen Server.',
  'connection_sessions':
      'Protons Limit gleichzeitiger Verbindungen wurde erreicht. Trenne eine andere Proton-Sitzung und versuche es erneut.',
  'connection_key':
      'Proton hat diesen Verbindungsschlüssel in mehreren Sitzungen erkannt. Trenne die andere Sitzung und versuche es erneut.',
  'connection_policy':
      'Proton hat diese Verbindung aufgrund seiner Konto- oder Nutzungsrichtlinien eingeschränkt. Prüfe das Konto oder wähle einen anderen Server.',
  'connection_server':
      'Der Proton-Server konnte die Verbindung nicht autorisieren. Versuche einen anderen Server.',
  'connection_protocol':
      'Die Proton-Verbindungsantwort konnte nicht geprüft werden. Versuche es erneut oder wähle einen anderen Server.',
  'connection_transport':
      'Proton ist nicht erreichbar. Prüfe das Netzwerk oder wähle einen anderen Server.',
  'connection_reconnect':
      'Proton-Autorisierung erneuert. Verbindung wird wiederhergestellt…',
  'connection_review':
      'Öffne Kettenproxy, um das Proton-Konto und den gewählten Server zu prüfen.',
  'connection_retry':
      'Versuche die Proton-Verbindung erneut oder wähle einen anderen Server.',
  'title': 'Proton VPN',
  'guest': 'Als Gast fortfahren',
  'guest_explanation':
      'Usque erstellt für dich ein Gastkonto bei Proton VPN. Du brauchst weder eine E-Mail-Adresse noch ein Passwort.',
  'independent_client':
      'Proton AG bietet Proton VPN an. Usque ist ein unabhängiger Drittanbieter-Client und nicht mit Proton AG verbunden.',
  'terms': 'Nutzungsbedingungen von Proton',
  'privacy_policy': 'Datenschutzerklärung von Proton',
  'vpn_privacy': 'Datenschutzerklärung von Proton VPN',
  'consent':
      'Ich habe die Nutzungsbedingungen und die Datenschutzerklärung von Proton gelesen und stimme ihnen zu. Die Datenschutzerklärung von Proton VPN habe ich ebenfalls gelesen.',
  'agree_continue': 'Zustimmen und fortfahren',
  'login': 'Bei Proton anmelden',
  'username': 'Benutzername',
  'password': 'Passwort',
  'totp': 'Code der Authentifizierungs-App',
  'submit': 'Weiter',
  'verify': 'Verifizierung abschließen',
  'verification_hint': 'Löse das Rätsel im offiziellen Verifizierungsfenster.',
  'choose_node': 'Kostenlosen Server wählen',
  'working': 'Proton VPN wird vorbereitet…',
  'waiting_totp':
      'Gib den Code deiner Authentifizierungs-App ein, um fortzufahren.',
  'waiting_verification': 'Verifizierung erforderlich',
  'waiting_node': 'Wähle einen Server, um die Einrichtung abzuschließen.',
  'completed':
      'Konto gespeichert. Wähle es aus und wende die Änderungen an, um Proton VPN zu nutzen.',
  'cancelled': 'Einrichtung abgebrochen',
  'failed':
      'Proton-Einrichtung fehlgeschlagen. Versuche es erneut, wenn du bereit bist.',
  'result_unconfirmed':
      'Das Ergebnis der Proton-Einrichtung ist unbestätigt. Aktualisiere den Status, um fortzufahren, oder brich die laufende Einrichtung vor einem Neustart ab.',
  'unavailable': 'Proton VPN ist in dieser Version von Usque nicht verfügbar.',
  'bad_credentials':
      'Prüfe deinen Proton-Benutzernamen, dein Passwort oder den Code der Authentifizierungs-App.',
  'rate_limited':
      'Proton hat diese Anfrage begrenzt. Warte vor einem erneuten Versuch.',
  'network':
      'Proton ist nicht erreichbar. Prüfe Netzwerk oder VPN und versuche es erneut.',
  'verification_failed':
      'Die Verifizierung konnte nicht abgeschlossen werden. Starte die Einrichtung erneut.',
  'verification_invalid':
      'Proton hat das Verifizierungsergebnis abgelehnt. Starte die Einrichtung erneut, um eine neue Verifizierung zu erhalten.',
  'accounts': 'Proton-Konten',
  'add_account': 'Konto hinzufügen',
  'account_actions': 'Kontoaktionen',
  'resolve_on_connect':
      'Server und Autorisierung werden beim Verbinden geprüft.',
  'account': 'Proton-Konto',
  'signed_in': 'Angemeldet',
  'session_requires_login': 'Sitzung erfordert Anmeldung',
  'selected_server': 'Server',
  'automatic_server': 'Automatisch',
  'automatic_hint':
      'Beim Verbinden den Server mit der geringsten Latenz wählen.',
  'available_servers': 'Verfügbare Server',
  'choose_server': 'Server wählen',
  'search_servers': 'Nach Name, Land oder Stadt suchen',
  'load_servers': 'Serverliste laden',
  'change_server': 'Server wechseln',
  'refresh_servers': 'Liste aktualisieren',
  'remove_account': 'Konto entfernen',
  'remove_account_confirm':
      'Dieses Konto und seine gespeicherte Serverauswahl entfernen? Beim Abmelden werden auch die gespeicherten Sitzungen dieser App widerrufen. Nur lokal entfernen lässt entfernte Sitzungen unverändert. Eine gespeicherte Auswahl der Kettenproxy wird gelöscht.',
  'forget_local': 'Nur lokal entfernen',
  'sign_out_remove': 'Abmelden und entfernen',
  'current_account': 'Verbundenes Konto',
  'saved_account': 'Gespeicherte Auswahl',
  'next_connection': 'Serverauswahl für die nächste Verbindung gespeichert.',
  'disconnect_to_change':
      'Trenne dieses Konto, bevor du den Server wechselst oder das Konto entfernst.',
  'cleanup_pending':
      'Der Widerruf einer früheren Sitzung konnte nicht bestätigt werden. Melde dich erneut ab oder wähle ausdrücklich das lokale Entfernen.',
  'selected_server_unavailable':
      'Der gewählte Server ist nicht verfügbar. Wähle einen anderen Server oder Automatisch.',
  'close': 'Schließen',
  'verification_error': 'Verifizierungsfehler',
  'refresh': 'Autorisierung erneuern oder Server wechseln',
  'logout': 'Abmelden und löschen',
  'forget': 'Nur auf diesem Gerät entfernen',
  'forget_confirm':
      'Diese Proton-Konfiguration und ihre gespeicherte Sitzung von diesem Gerät entfernen? Die entfernte Proton-Sitzung wird dadurch nicht widerrufen.',
  'removed': 'Das Proton-Konto wurde von diesem Gerät entfernt.',
  'needs_login': 'Erneut anmelden',
  'expires': 'Autorisierung läuft ab',
  'unsupported_second_factor':
      'Dieses Konto erfordert eine hier nicht unterstützte Anmeldemethode.',
  'reauthentication_required':
      'Melde dich erneut an, um diese Proton-Sitzung zu erneuern.',
  'profile_in_use': 'Trenne dieses Konto, bevor du es änderst oder entfernst.',
  'session_busy':
      'Ein anderer Proton-Vorgang läuft noch. Warte oder brich ihn zuerst ab.',
  'api_rejected':
      'Proton hat diese Anfrage abgelehnt. Die folgenden Codes kennzeichnen die Serverantwort.',
  'session_not_allowed':
      'Proton erlaubt diesem Client nicht, eine Sitzung zu erstellen.',
  'credentialless_disabled':
      'Der Proton-Gastzugang ist derzeit nicht verfügbar.',
  'no_free_nodes':
      'Proton hat keine verfügbaren WireGuard-Server für dieses Konto zurückgegeben.',
  'invalid_directory':
      'Proton hat eine nicht unterstützte Serverliste zurückgegeben.',
  'invalid_client_configuration':
      'Proton hat keine nutzbaren WireGuard-Ports zurückgegeben.',
  'stage': 'Fehlgeschlagener Schritt',
  'stage_anonymous_session': 'Anonyme Sitzung erstellen',
  'stage_credentialless': 'Gastkonto erstellen',
  'stage_session_scopes': 'Gastautorisierung prüfen',
  'stage_protected_user': 'Konto prüfen',
  'stage_vpn_permissions': 'VPN-Zugriff prüfen',
  'stage_session_refresh': 'Sitzung erneuern',
  'stage_srp_info': 'Anmeldung starten',
  'stage_srp_proof': 'Anmeldung prüfen',
  'stage_totp': 'Code der Authentifizierungs-App prüfen',
  'stage_directory': 'Server laden',
  'stage_certificate': 'VPN-Autorisierung anfordern',
  'stage_secure_storage': 'Konfiguration speichern',
  'stage_session_revoke': 'Sitzung widerrufen',
  'expired':
      'Die Verifizierungs- oder Eingabeanforderung ist abgelaufen. Starte die Einrichtung erneut.',
  'underlay_changed':
      'Die Netzwerkumgebung hat sich geändert. Starte die Einrichtung erneut.',
  'remote_unknown':
      'Der Widerruf der entfernten Sitzung konnte nicht bestätigt werden.',
  'cancelled_remote_unknown':
      'Auf diesem Gerät abgebrochen. Der Widerruf der entfernten Sitzung konnte nicht bestätigt werden.',
  'privacy':
      'Dein Passwort wird nur zur Anmeldung verwendet. Sitzungen und Schlüssel sind auf diesem Gerät geschützt.',
  'empty':
      'Melde dich an oder fahre als Gast fort, um ein Proton-Konto hinzuzufügen.',
};
