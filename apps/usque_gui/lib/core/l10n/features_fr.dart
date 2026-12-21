/// Supplemental feature strings for French.
/// Not a full catalog: do not define app_version.
const Map<String, String> kUiWorkflowFr = <String, String>{
  'preview_banner': 'Aperçu de l’interface · données simulées · sans VPN',
  'preview_reset': 'Réinitialiser l’aperçu',
  'preview_restart_onboarding': 'Recommencer la configuration initiale',
  'home_local_proxies': 'Proxys locaux',
  'home_manage_proxies': 'Gérer les proxys',
  'home_exit_ip': 'IP de sortie :',
  'home_enabled_interfaces': 'Activés : {interfaces}',
  'home_system_proxy': 'Proxy système',
  'home_tun_hint': 'Capte le trafic des applications de cet appareil',
  'home_system_proxy_hint':
      'Les applications qui suivent le proxy système utilisent le proxy HTTP',
  'home_system_proxy_requires_http': 'Activez d’abord le proxy HTTP local.',
  'proxy_switches_hint': 'Les interrupteurs prennent effet immédiatement.',
  'cc_label': 'Contrôle de congestion HTTP/3',
  'cc_help': 'S’applique à votre prochaine connexion manuelle.',
  'cc_upgrade':
      'Mettez Usque à jour dans Paramètres pour utiliser cette option.',
  'cc_h2': 'Cette option ne concerne que les connexions HTTP/3.',
  'cc_saved': 'Enregistré',
  'cc_pending': 'En attente de la prochaine connexion manuelle.',
  'save_changes': 'Appliquer les modifications',
  'saving_changes': 'Application des modifications…',
  'unsaved_changes': 'Modifications non appliquées',
  'changes_applied': 'Modifications appliquées',
  'changes_apply_hint':
      'Les modifications prennent effet quand vous sélectionnez « Appliquer les modifications ».',
  'changes_failed':
      'Impossible d’appliquer les modifications. Vérifiez les valeurs '
      'enregistrées, puis réessayez.',
  'form_errors':
      'Vérifiez les champs mis en évidence avant d’appliquer les '
      'modifications.',
  'discard_changes_title': 'Abandonner les modifications non appliquées ?',
  'discard_changes_body': 'Les modifications non appliquées seront perdues.',
  'keep_editing': 'Continuer la modification',
  'discard_changes': 'Abandonner les modifications',
  'listener_port_conflict':
      '{protocol} utilise déjà le port {port} à cette adresse.',
  'invalid_port': 'Saisissez un port compris entre 1 et 65535.',
  'listener_exposure':
      'Les adresses des écouteurs autorisent l’accès depuis le réseau local',
  'invalid_ipv4': 'Saisissez une adresse IPv4 valide, par exemple 127.0.0.1.',
  'invalid_ipv6': 'Saisissez une adresse IPv6 valide, par exemple ::1.',
  'output_running': 'En cours',
  'output_waiting': 'Activé · non démarré',
  'output_disabled': 'Désactivé',
  'output_starting': 'Démarrage',
  'output_stopping': 'Arrêt',
  'output_reconnecting': 'Reconnexion',
  'output_degraded': 'Limité',
  'output_error': 'Erreur',
  'output_unknown': 'État indisponible',
  'shared_network_scope':
      'Les paramètres réseau sont partagés par tous les comptes.',
  'connection_details': 'Détails de la connexion',
  'home_overview': 'Aperçu de la connexion',
  'home_exit_region': 'Région de sortie',
  'home_kill_switch': 'Kill Switch',
  'home_traffic': 'Trafic',
  'home_traffic_window': '60 dernières secondes',
  'home_traffic_idle': 'Le trafic s’affiche après connexion',
  'home_traffic_waiting': 'En attente des données de trafic',
  'home_traffic_unavailable': 'Aucun historique de trafic',
  'home_traffic_stale': 'Mise à jour du trafic retardée',
  'home_outputs_retry': 'VPN et proxys de la prochaine connexion',
  'connection_protection_group': 'Connexion et protection',
  'proxy_routing_group': 'Proxy et routage',
  'application_group': 'L’application',
  'tools_group': 'Outils',
  'reset_draft_hint':
      'Les valeurs par défaut seront chargées dans ce formulaire. Appliquez '
      'les modifications pour qu’elles prennent effet.',
  'error_generic': 'Une erreur s’est produite',
};

const Map<String, String> kNetworkQualityFr = <String, String>{
  'nq_range': 'Plage',
  'nq_bytes': "Octets",
  'diag_check_quality_rtt': 'Temps d’aller-retour',
  'diag_check_quality_packet_loss': 'Perte de paquets',
  'diag_check_quality_queue_pressure': 'Pression des files',
  'diag_check_quality_pmtu': 'MTU du chemin',
  'diag_check_transport_migration_capability':
      'Migration dans la même version IP',
  'diag_check_dns_direct_encrypted_configuration':
      'Configuration du DNS direct',
  'diag_check_dns_direct_encrypted_runtime_state': 'Exécution du DNS direct',
  'diag_check_dns_direct_encrypted_reachability':
      'Accessibilité du DNS chiffré',
  'diag_check_transport_h3_path_validation_probe':
      'Poignée de main QUIC isolée',
  'nq_finding_unavailable':
      'Cette mesure n’est pas disponible dans l’état actuel.',
  'nq_finding_invalid_configuration':
      'La configuration DNS personnalisée n’est pas valide.',
  'nq_finding_dns_system':
      'Le DNS du réseau actuel est utilisé ; les contrôles du DNS chiffré ne s’appliquent pas.',
  'nq_finding_unsupported':
      'Mettez Usque à jour pour utiliser un DNS chiffré. Les requêtes ne passeront pas à un DNS non chiffré.',
  'nq_finding_dns_custom_valid':
      'La configuration DNS chiffré personnalisée est valide. Le repli en '
      'clair est désactivé.',
  'nq_finding_stale': 'La lecture est périmée ou le réseau physique a changé.',
  'nq_finding_rtt_high': 'Le temps d’aller-retour mesuré est élevé.',
  'nq_finding_healthy':
      'Les mesures de connexion disponibles sont dans les valeurs normales.',
  'nq_finding_loss_high': 'La perte de paquets de l’intervalle est élevée.',
  'nq_finding_queue_pressure':
      'Du trafic attend son envoi ou des données ont été abandonnées pendant cette connexion.',
  'nq_finding_pmtu_degraded':
      'Usque n’a pas pu confirmer une taille de paquet adaptée à cette connexion.',
  'nq_finding_migration_reconnect':
      'Cette connexion doit être rétablie lorsque vous changez de réseau.',
  'nq_finding_dns_changed':
      'Le mode DNS enregistré diffère de la connexion en cours.',
  'nq_finding_dns_runtime': 'Le DNS chiffré fonctionne.',
  'nq_finding_dns_degraded':
      'Le DNS chiffré rencontre des problèmes. Les requêtes en échec ne seront pas envoyées au DNS non chiffré du réseau.',
  'nq_finding_probe_unsafe':
      'Cette mesure n’est pas disponible dans l’état actuel.',
  'nq_finding_probe_success': 'Ce contrôle a réussi.',
  'nq_finding_probe_cancelled': 'Ce contrôle a été annulé.',
  'nq_finding_probe_timeout': 'Contrôle de diagnostic expiré',
  'nq_finding_probe_failed': 'Ce contrôle a échoué.',
  'diag_fix_nq_profile':
      'Examinez les champs DNS personnalisés et le nom du certificat. Ne '
      'désactivez pas la vérification TLS.',
  'diag_fix_nq_retry': 'Attendez un réseau stable, puis réessayez.',
  'diag_fix_nq_network':
      'Vérifiez la connectivité locale et comparez un nouvel échantillon avant '
      'de modifier les paramètres.',
  'diag_fix_nq_reconnect':
      'Reconnectez-vous pour appliquer la configuration enregistrée.',
  'nav_network_quality': 'Qualité',
  'network_quality': 'Qualité du réseau',
  'nq_subtitle': 'Latence, perte de paquets et débit.',
  'nq_local_only': 'Mesures locales uniquement. Rien n’est envoyé.',
  'nq_doctor': 'Lancer le diagnostic réseau',
  'nq_doctor_help':
      'Les contrôles standard n’envoient pas de trafic et ne modifient pas les paramètres.',
  'nq_live': 'En direct',
  'nq_stale': 'Lectures périmées',
  'nq_updated': 'Dernier échantillon',
  'nq_seconds': 'il y a {count} s',
  'nq_good': 'Bon',
  'nq_fair': 'Moyen',
  'nq_poor': 'Faible',
  'nq_limited': 'Données limitées',
  'nq_disconnected': 'Déconnecté',
  'nq_connecting': 'Connexion',
  'nq_connected': 'Connecté',
  'nq_unavailable': 'Non disponible',
  'nq_not_ready': 'Pas prêt',
  'nq_unsupported': 'Non pris en charge',
  'nq_capability_missing':
      'Cette version ne montre pas la qualité de connexion. Vous pouvez toujours vous connecter et vous déconnecter. Recherchez une mise à jour dans Paramètres.',
  'nq_empty': 'Connectez-vous pour voir les mesures.',
  'nq_stale_help':
      'Les mises à jour sont interrompues. Les dernières mesures sont affichées.',
  'nq_rtt': 'Temps d’aller-retour',
  'nq_latest': 'Plus récent',
  'nq_smoothed': 'Lissé',
  'nq_minimum': 'Valeur minimale',
  'nq_h2_ping': 'PING du protocole HTTP/2',
  'nq_h3_rtt': 'Mesure de chemin QUIC',
  'nq_throughput': 'Débit',
  'nq_download': 'Téléchargement',
  'nq_upload': 'Envoi',
  'nq_one_second': '1 seconde',
  'nq_five_seconds': 'Moyenne sur 5 secondes',
  'nq_loss': 'Perte de paquets',
  'nq_loss_h2': 'HTTP/2 n’expose pas de perte de paquets comparable.',
  'nq_loss_interval':
      'Mesuré sur le dernier intervalle ; pas une perte cumulée.',
  'nq_congestion': 'Encombrement',
  'nq_cwnd': 'Fenêtre de congestion',
  'nq_in_flight': 'Octets en transit',
  'nq_send_rate': 'Débit de livraison',
  'nq_h2_window': 'Fenêtres de réception HTTP/2',
  'nq_stream_window': "Fenêtre du flux",
  'nq_connection_window': 'Connexion',
  'nq_stalls': 'Blocages de capacité',
  'nq_pmtu': 'MTU du chemin',
  'nq_outer_pmtu': 'Limite de charge utile UDP externe',
  'nq_inner_payload': 'Limite de charge utile CONNECT-IP',
  'nq_pmtu_help':
      'Il s’agit de la taille des paquets que le chemin réseau peut transporter. Usque la vérifie automatiquement pour réduire les pertes. Ce contrôle n’augmente pas la MTU du VPN définie dans Paramètres réseau avancés.',
  'nq_migration': 'Migration réseau',
  'nq_migration_help':
      'Usque essaie de maintenir la connexion lors d’un changement de réseau, par exemple du Wi-Fi aux données mobiles. Les deux réseaux doivent utiliser la même version IP, IPv4 ou IPv6.',
  'nq_attempts': 'Tentatives',
  'nq_successes': 'Réussies',
  'nq_failures': 'Échouées',
  'nq_last_duration': 'Dernière durée',
  'nq_direct_dns': 'DNS direct',
  'nq_system_dns': 'DNS du réseau actuel',
  'nq_doh': 'DNS over HTTPS',
  'nq_dot': 'DNS over TLS',
  'nq_ready': 'Prêt',
  'nq_degraded': 'Dégradé',
  'nq_timeouts': 'Délais dépassés',
  'nq_last_rtt': 'Dernier RTT',
  'nq_dns_redacted':
      'Les domaines et adresses IP des serveurs DNS ne sont affichés que dans Paramètres.',
  'nq_queues': 'Pression des files',
  'nq_queue_details': 'Files de bas niveau',
  'nq_queue_empty': 'Pas encore de mesures de file.',
  'nq_current_capacity': 'Actuel / capacité',
  'nq_high_water': 'Niveau maximal',
  'nq_drops': 'Pertes',
  'nq_oldest': 'Élément le plus ancien',
  'nq_tunToTransport': 'Appareil → transport',
  'nq_proxyToTransport': 'Proxy → couche de transport',
  'nq_transportOutgoing': 'Sortie du transport',
  'nq_h3DatagramSend': 'Datagrammes QUIC',
  'nq_h3WireSend': 'Sortie UDP',
  'nq_transportToTun': 'Transport → appareil',
  'nq_transportToProxy': 'Couche de transport → proxy',
  'nq_directDns': 'Requêtes DNS directes',
  'nq_finalDns': 'Requêtes DNS via le proxy final',
  'nq_unknown_queue': 'Autre file',
  'nq_trends': '60 dernières secondes',
  'nq_samples': 'échantillons',
  'nq_pause': 'Mettre les graphiques en pause',
  'nq_resume': 'Reprendre les graphiques',
  'nq_paused': 'Graphiques en pause',
  'nq_gaps': 'Les échantillons manquants sont des trous.',
  'nq_phase_idle': 'Inactif',
  'nq_phase_preparing_socket': 'Préparation du chemin',
  'nq_phase_probing': 'Sondage',
  'nq_phase_validated': 'Validé',
  'nq_phase_promoting': 'Changement de chemin',
  'nq_phase_stable': 'Stabilisé',
  'nq_phase_aborted': 'Interrompu',
  'nq_phase_revalidating': 'Revalidation',
  'nq_phase_degraded': 'Dégradé',
  'nq_phase_unknown': 'Pas prêt',
  'nq_phase_unsupported': 'Non pris en charge',
  'nq_reason_family_unavailable':
      'Le nouveau réseau ne peut pas utiliser la même version IP. Une reconnexion est nécessaire.',
  'nq_reason_socket_protect_failed':
      'Usque n’a pas pu utiliser le nouveau réseau en sécurité. Si la connexion ne revient pas, reconnectez-vous manuellement.',
  'nq_reason_generation_changed_during_setup':
      'Le réseau a de nouveau changé pendant la préparation.',
  'nq_reason_peer_cid_unavailable':
      'Le serveur n’a pas pu maintenir la connexion sur le nouveau réseau. Si elle ne revient pas, reconnectez-vous manuellement.',
  'nq_reason_local_cid_unavailable':
      'Usque n’a pas pu maintenir la connexion sur le nouveau réseau. Si elle ne revient pas, reconnectez-vous manuellement.',
  'nq_reason_path_probe_rejected':
      'Le nouveau réseau n’a pas réussi le contrôle de connexion. Vérifiez son accès à Internet.',
  'nq_reason_path_validation_timeout':
      'Le nouveau réseau n’a pas répondu à temps. Vérifiez-le et reconnectez-vous si nécessaire.',
  'nq_reason_superseded':
      'Le réseau a encore changé avant la fin du basculement.',
  'nq_reason_promotion_failed':
      'Usque n’a pas pu terminer le changement de réseau en sécurité. Si la connexion ne revient pas, reconnectez-vous manuellement.',
  'nq_reason_connection_closed':
      'La connexion s’est fermée pendant le changement de réseau. Reconnectez-vous.',
  'nq_reason_unsupported': 'La migration est indisponible sur cette connexion.',
  'nq_reason_unknown': 'Aucune raison prise en charge n’est disponible.',
  'nq_dns_custom': 'Résolveur chiffré personnalisé',
  'nq_dns_server': 'Domaine du serveur DNS',
  'nq_dns_path': 'Chemin HTTPS',
  'nq_dns_port': 'Port (0 utilise la valeur par défaut)',
  'nq_dns_bootstrap': 'Adresses IP du serveur DNS',
  'nq_dns_bootstrap_help':
      'Saisissez 1 à 8 IP fournies par votre service DNS, une par ligne, par exemple 1.1.1.1. Usque s’y connecte directement sans rechercher d’abord le nom du serveur.',
  'nq_dns_no_fallback':
      'Si le DNS chiffré est indisponible, les requêtes échouent au lieu de passer au DNS non chiffré.',
  'nq_dns_system_privacy':
      'Le fournisseur DNS du réseau actuel peut voir les domaines demandés par le trafic direct.',
  'nq_dns_scope':
      'Utilisé pour les règles de contournement par pays et domaines personnalisés. Le DNS du trafic VPN reste inchangé.',
  'nq_dns_no_capability':
      'Mettez Usque à jour pour utiliser le DNS chiffré des connexions directes. Vos réglages sont conservés. Vous pouvez choisir DNS du réseau actuel si vous acceptez les conséquences pour la confidentialité.',
  'nq_dns_invalid_name':
      'Saisissez un domaine comme dns.example.com, sans https://, port ni espaces.',
  'nq_dns_invalid_path':
      'Saisissez un chemin comme /dns-query, de 256 caractères maximum. Retirez les espaces et les parties commençant par ? ou #.',
  'nq_dns_invalid_bootstrap': 'Saisissez entre 1 et 8 adresses IP du serveur.',
  'nq_dns_invalid_port':
      'Saisissez un port de 1 à 65535, ou 0 pour la valeur par défaut.',
  'nq_dns_invalid_mode': 'Choisissez un mode DNS pris en charge.',
  'nq_doctor_deep_title': 'Exécuter les contrôles réseau approfondis ?',
  'nq_doctor_deep_body':
      'Les vérifications peuvent envoyer du trafic de test. Elles durent au maximum 15 secondes et peuvent être annulées. Vos paramètres de connexion restent inchangés.',
  'nq_doctor_deep_run': 'Exécuter les contrôles approfondis',
  'nq_doctor_evidence':
      'Ces vérifications ne permettent pas de confirmer la présence de fuites DNS.',
};

const Map<String, String> kWindowsRecoveryFr = <String, String>{
  'WINDOWS_DEVICE_REUSE_UNSUPPORTED':
      'Les composants de connexion d’Usque doivent être mis à jour ensemble. Recherchez une mise à jour dans Paramètres. Aucune nouvelle connexion VPN n’a été lancée.',
  'WINDOWS_DEVICE_RECOVERY_REQUIRED':
      'Le nettoyage de la connexion VPN précédente n’est pas terminé. Quittez complètement Usque puis rouvrez-le. Si le problème persiste, ouvrez Diagnostics.',
  'WINDOWS_RECOVERY_FAILED':
      'L’état réseau VPN précédent n’a pas pu être entièrement restauré. '
      'Aucune nouvelle connexion VPN n’a été démarrée. Réessayez la connexion '
      'ou inspectez les diagnostics locaux.',
  'WINDOWS_RECOVERY_EXHAUSTED':
      'Windows n’a pas pu restaurer l’état réseau VPN précédent après trois '
      'tentatives automatiques. Réessayez lorsque vous serez prêt, ou '
      'inspectez les diagnostics locaux.',
  'WINDOWS_RECOVERY_BLOCKED':
      'Usque a arrêté la réparation automatique, car il n’a pas pu confirmer que les anciens paramètres VPN pouvaient être restaurés en toute sécurité. Recherchez une mise à jour dans Paramètres ; si le problème persiste, ouvrez Diagnostics et exportez une archive de diagnostic.',
  'WINDOWS_RECOVERY_TIMEOUT':
      'La récupération réseau Windows prend plus de temps que prévu. Aucune '
      'nouvelle connexion VPN n’a été démarrée. Attendez la fin de la '
      'récupération avant de réessayer.',
  'WINDOWS_RECOVERY_CONFLICT':
      'L’état du réseau a changé ou est encore utilisé par une autre session. '
      'La récupération automatique a été arrêtée pour protéger la connexion '
      'active.',
  'WINDOWS_RECOVERY_UNSUPPORTED':
      'Cette installation ne peut pas restaurer automatiquement les anciens paramètres VPN. Mettez Usque à jour dans Paramètres avant de réessayer.',
};

const String kWindowsAdapterCleanupFr =
    'L’adaptateur réseau virtuel de la connexion précédente n’a pas pu être supprimé, ou sa suppression n’a pas été confirmée. Aucune nouvelle connexion VPN n’a été lancée.';

const Map<String, String> kL4Fr = <String, String>{
  'l4_quic_not_ready': 'Préparation de la connexion L4',
  'l4_unsupported_packets': 'Paquets non pris en charge ou mal formés rejetés',
  'l4_budget_rejections': 'Connexions refusées faute de ressources',
  'l4_not_applicable': 'Sans objet (L4)',
  'l4_mode': 'L4 (expérimental)',
  'l4_transport_hint':
      'TCP uniquement. Les applications nécessitant UDP peuvent ne pas fonctionner. Le mode automatique exclut L4.',
  'l4_explanation':
      'L4 transporte le trafic TCP via HTTP/3 et fonctionne avec le VPN et les proxys SOCKS5 et HTTP. Les requêtes DNS du VPN sont converties en TCP. Les applications ayant besoin d’autres flux UDP, de Ping distant, de fragments IP ou d’en-têtes d’extension peuvent ne pas fonctionner.',
  'l4_unsupported':
      'L4 n’est pas disponible dans cette version d’Usque. Recherchez une mise à jour dans Paramètres.',
  'l4_sni_identity':
      'Défini automatiquement par le compte. Le nom de serveur des autres modes de connexion est conservé.',
  'l4_edge_requires_l4':
      'Cette connexion ne peut pas résoudre les noms sur le serveur proxy. Choisissez une autre option DNS.',
  'proxy_dns_edge_resolved': 'Résolution par le serveur proxy',
  'l4_verified': 'L4 a réussi à établir une connexion d’application',
  'l4_unverified':
      'Serveur connecté ; aucune connexion d’application encore confirmée',
  'l4_status_unknown': 'État de connexion des applications indisponible',
  'l4_sessions': 'Sessions / vidage',
  'l4_flows': 'Flux actifs / en attente',
  'l4_connect': 'CONNECT réussites / échecs / délais dépassés',
  'l4_buffers': 'Utilisation des tampons (octets)',
  'l4_backpressure': 'Contre-pression d’envoi / de réception',
  'l4_tun_flows': 'TUN TCP / semi-ouvert',
  'l4_udp': 'Paquets UDP rejetés',
  'l4_dns': 'Conversions DNS réussites / échecs / délais dépassés',
  'l4_migration': 'Flux conservés par migration / terminés par reconstruction',
  'l4_na':
      'Les indicateurs d’attribution d’adresses, de file de datagrammes, de MTU et de délai UDP ne s’appliquent pas en mode L4.',
};

const Map<String, String> kNetworkSettingsFr = <String, String>{
  'settings_applying': 'Enregistré, application en cours',
  'settings_applied': 'Enregistré et appliqué',
  'settings_deferred':
      'Enregistré, prend effet à la prochaine connexion manuelle',
  'settings_failed': 'Enregistré, échec de l’application',
  'settings_unknown':
      'Impossible de confirmer si les paramètres réseau ont pris effet.',
  'settings_refresh': 'Actualiser l’état',
  'settings_confirmation_unavailable':
      'Les paramètres réseau ne peuvent toujours pas être confirmés. Si l’actualisation ne suffit pas, quittez complètement Usque, rouvrez-le puis vérifiez les paramètres.',
  'settings_saved': 'Enregistré',
  'settings_unsupported':
      'Quittez complètement Usque, rouvrez-le puis enregistrez à nouveau. Si cela échoue, recherchez une mise à jour dans Paramètres.',
  'settings_save_failed':
      'Les paramètres n’ont pas pu être enregistrés. Vos modifications sont conservées.',
  'settings_reconnect': 'Reconnecter',
};

const Map<String, String> kChainFr = <String, String>{
  'invalid_endpoint':
      'Saisissez une adresse de serveur valide et un port entre 1 et 65535.',
  'missing_configuration': 'Saisissez l’adresse et le port du serveur proxy.',
  'source_mismatch':
      'Utilisez une configuration correspondant au type de sortie sélectionné.',
  'invalid_dns':
      'Vérifiez les adresses des serveurs DNS et le mode DNS sélectionné.',
  'unexpected_credentials':
      'Activez l’authentification par nom d’utilisateur et mot de passe ou effacez les identifiants.',
  'missing_credentials': 'Saisissez un nom d’utilisateur et un mot de passe.',
  'invalid_credential':
      'Vérifiez si les identifiants contiennent des caractères non valides ou sont trop longs.',
  "dns_auto": "Automatique (DoH par défaut)",
  "dns_doh": "DNS chiffré · Cloudflare",
  "dns_tcp": "DNS sur TCP",
  "dns_auto_hint":
      "Le mode automatique utilise DoH via cette sortie ; le DNS personnalisé utilise TCP. Un échec DoH ne contourne pas cette sortie.",

  "add_proxy": "Ajouter un proxy",
  "proxy_hint":
      "Connexion via WARP. HTTP transporte TCP ; SOCKS5 peut aussi transporter UDP avec H3/H2.",
  "dns_inherit":
      "Laisser vide pour utiliser le DNS réseau. Les requêtes passent par cette sortie.",
  "scope_proxy_only":
      "Usque ne relaie actuellement que les connexions que les applications lui envoient. Les autres connexions peuvent révéler votre adresse IP publique.",
  "scope_bypass":
      "Vos règles de connexion directe et par application restent applicables.",
  "scope_interrupted":
      "La connexion a été interrompue. Votre appareil peut reprendre sa connexion réseau habituelle.",
  "scope_android_settings":
      "Pour maintenir le blocage après l’arrêt du service, activez « VPN permanent » et « Bloquer les connexions sans VPN » dans les paramètres système.",

  "batch_title": "Importer des configurations",
  "batch_counts":
      "Prêtes : {ready} · Incomplètes : {pending} · Échecs : {failed} · Enregistrées : {saved}",
  "batch_ready": "Prête à importer",
  "batch_pending": "Complétez le nom ou les identifiants",
  "batch_saved": "Importée",
  "batch_close": "Fermer",
  "batch_import": "Importer les entrées valides ({count})",
  "batch_checking": "Vérification {done} sur {total}",
  "batch_saving": "Enregistrement des configurations…",
  "batch_uncertain":
      "Enregistrement interrompu. Fermez et vérifiez la bibliothèque avant de réimporter ; certaines entrées peuvent déjà être enregistrées.",
  "file_count_limit": "Sélectionnez au maximum 128 fichiers à la fois.",
  'duplicate_directive': 'Cette directive ne peut apparaître qu’une fois.',
  'mixed_protocols':
      'Tous les serveurs remote doivent utiliser le même transport TCP ou UDP.',
  'conflicting_protocol':
      'Le remote entre en conflit avec le transport global.',
  'too_many_endpoints': 'Utilisez au plus 16 serveurs remote.',
  'conflicting_authentication':
      'CLIENT_CERT entre en conflit avec le certificat intégré ou le mode d’authentification.',
  'serialized_size_limit':
      'La configuration est trop volumineuse pour être enregistrée.',
  'multi_endpoint_unavailable':
      'Cette configuration contient plusieurs serveurs. Mettez Usque à jour pour l’utiliser.',
  'candidates': 'Serveurs à essayer',
  'random_order':
      'Les serveurs sont essayés dans un nouvel ordre aléatoire à chaque connexion.',
  'file_order': 'Les serveurs sont essayés dans l’ordre du fichier.',
  'attempting': 'Serveur en cours d’essai',
  'actual_endpoint': 'Serveur connecté',
  'attempt_failures': 'Essais échoués',
  'failure_transport': 'transport fermé',
  'failure_authentication': 'authentification',
  'failure_certificate': 'certificat',
  'failure_configuration': 'paramétrage',
  'failure_address_changed': 'adresse modifiée',
  'failure_protocol': 'protocole',
  'failure_cleanup': 'nettoyage',
  'failure_reason': 'Échec : {reason}.',
  'dns_fallback': 'DNS du tunnel (OpenVPN peut négocier le DNS)',
  'dns_unavailable_title': 'Pas de DNS par cette sortie',
  'dns_unavailable':
      'Aucun serveur DNS n’est joignable par cette sortie. Utilisez des adresses IP ou choisissez une autre sortie avec un DNS joignable.',
  'authentication_failed':
      'Échec de l’authentification. Mettez à jour les identifiants avant de vous reconnecter.',
  'profile_limit':
      'La bibliothèque de configurations est pleine (128 configurations).',
  'metadata_limit':
      'La bibliothèque de configurations n’a plus de place pour de nouvelles entrées.',
  'title': 'Proxy en chaîne',
  'subtitle': 'Choisissez une sortie atteinte via WARP.',
  'source': 'Source de sortie',
  'enable': 'Activer le proxy en chaîne',
  'import_file': 'Importer un fichier',
  'paste': 'Coller la configuration',
  'profiles': 'Configurations enregistrées',
  'empty': 'Importez une configuration pour choisir une sortie.',
  'empty_hint_openvpn':
      'Importez un fichier .ovpn ou collez son texte. Les serveurs TCP et UDP, les certificats intégrés et l’identifiant avec mot de passe sont pris en charge.',
  'empty_hint_wireguard':
      'Importez un fichier .conf ou collez son texte. Une section [Interface] et une section [Peer] sont prises en charge.',
  'import_limits':
      'Les configurations doivent être du texte UTF-8 d’au plus 128 KiB. Sans sélecteur de fichiers, collez le texte.',
  'select_required':
      'Choisissez une configuration enregistrée avant de l’appliquer.',
  'pending_disable': 'En attente : désactiver le proxy en chaîne',
  'apply_reconnect': 'Appliquer et reconnecter',
  'requires_connect_ip': 'Indisponible avec L4',
  'menu': 'Actions de la configuration',
  'preview': 'Vérifier la configuration',
  'save_import': 'Enregistrer la configuration',
  'name': 'Nom',
  'configuration': 'Texte de la configuration',
  'file_loaded': 'Configuration chargée depuis le fichier ({lines} lignes).',
  'username': 'Nom d’utilisateur',
  'password': 'Mot de passe',
  'key_password': 'Mot de passe de la clé privée',
  'show_password': 'Afficher le mot de passe',
  'hide_password': 'Masquer le mot de passe',
  'credentials': 'Mettre à jour les identifiants',
  'rename': 'Renommer',
  'delete': 'Supprimer',
  'cancel': 'Annuler',
  'save': 'Enregistrer',
  'apply': 'Appliquer les modifications',
  'clear': 'Effacer la sélection',
  'current': 'Connexion actuelle',
  'saved': 'Sélection enregistrée',
  'draft': 'Sélection en attente',
  'disconnected': 'Non connecté',
  'disabled': 'Non activé',
  'enabled_idle': 'Activé · non connecté',
  'disconnecting': 'Déconnexion',
  'file_read_failed': 'Impossible de lire le fichier de configuration.',
  'file_encoding_invalid':
      'Le fichier de configuration doit être du texte UTF-8.',
  'file_busy': 'Un sélecteur de fichiers est déjà ouvert.',
  'connected': 'Connecté',
  'connecting': 'Connexion en cours',
  'connecting_warp': 'Connexion à WARP',
  'connecting_node': 'Connexion au nœud proxy',
  'configuring_network': 'Configuration du réseau',
  'reconnecting_warp': 'Reconnexion à WARP',
  'reconnecting_node': 'Reconnexion au nœud proxy',
  'warp_failed': 'Échec de la connexion à WARP',
  'node_failed': 'Échec de la connexion au nœud proxy',
  'node_progress': 'WARP connecté · Connexion au nœud proxy',
  'node_retry': 'WARP connecté · Reconnexion au nœud proxy',
  'node_failure_summary': 'Connexion à WARP réussie · Échec côté proxy',
  'node_error':
      'La connexion à WARP a réussi, mais celle au nœud proxy a échoué. Vérifiez les paramètres du nœud ou choisissez-en un autre.',
  'node_auth_error':
      'La connexion à WARP a réussi, mais l’authentification auprès du nœud proxy a échoué. Vérifiez les identifiants du nœud.',
  'node_certificate_error':
      'La connexion à WARP a réussi, mais le certificat du nœud proxy n’a pas pu être vérifié. Vérifiez les paramètres du nœud.',
  'node_protocol_error':
      'La connexion à WARP a réussi, mais la négociation avec le nœud proxy a échoué. Vérifiez le protocole et les paramètres du nœud.',
  'unknown_chain_error':
      'Impossible de déterminer quelle étape a échoué. Lancez le diagnostic.',
  'error': 'Échec de la connexion',
  'no_selection': 'Aucune configuration sélectionnée',
  'l4': 'Cette configuration nécessite UDP, que L4 ne prend pas en charge.',
  'switch_mode': 'Désactiver L4 et appliquer',
  'unsupported':
      'Cette version d’Usque ne peut pas utiliser cette source de sortie. Recherchez une mise à jour dans Paramètres.',
  'scope':
      'Vos règles de connexion directe restent applicables. Le reste du trafic utilise la sortie choisie.',
  'allowed': 'Destinations autorisées',
  'dns': 'DNS',
  'addresses': 'Adresses du tunnel',
  'address_family': 'Version IP',
  'transport': 'Acheminement',
  'endpoint': 'Serveur',
  'restricted':
      'Les destinations hors de AllowedIPs ne sont pas joignables par cette sortie.',
  'delete_confirm':
      'Supprimer cette configuration enregistrée ? Le fichier importé d’origine reste inchangé.',
  'profile_in_use':
      'Choisissez une autre configuration ou effacez la sélection enregistrée avant de supprimer celle-ci.',
  'stale_revision':
      'La configuration a changé. Actualisez la liste et réessayez.',
  'secure_storage_failed':
      'Les configurations enregistrées n’ont pas pu être lues ni écrites.',
  'invalid_syntax':
      'Vérifiez le nom de la section ou utilisez « clé = valeur ».',
  'invalid_configuration':
      'La configuration est invalide ou contient des options non prises en charge.',
  'looks_like_wireguard':
      'Cela ressemble à une configuration WireGuard. Passez la source de sortie à WireGuard.',
  'looks_like_openvpn':
      'Cela ressemble à une configuration OpenVPN. Passez la source de sortie à OpenVPN.',
  'error_location': '{message} ({field}, ligne {line})',
  'error_field': '{message} ({field})',
  'file_unavailable':
      'Aucun sélecteur de fichiers n’est disponible. Collez le texte de la configuration.',
  'invalid_size_or_encoding':
      'Utilisez une configuration UTF-8 d’au plus 128 KiB.',
  'unsupported_directive': 'Cette directive OpenVPN n’est pas prise en charge.',
  'unsupported_or_duplicate_field':
      'Ce champ n’est pas pris en charge ou est en double.',
  'unsupported_or_duplicate_section':
      'Utilisez une seule section Interface et une seule section Peer.',
  'missing_field': 'Un champ obligatoire est absent.',
  'invalid_name':
      'Utilisez un nom de 1 à 64 caractères sans caractères de contrôle.',
  'invalid_key': 'La clé doit être une clé Base64 valide de 32 octets.',
  'checking': 'Vérification de la configuration…',
  'changed': 'Modifications enregistrées',
  "source_group_custom": "Vos configurations",
  "source_group_service": "Services en ligne",
  "endpoint_ip": "IP du point de terminaison",
  "endpoint_select_first":
      "Sélectionnez une configuration pour modifier son point de terminaison.",
  "delete_blocked": "Sélectionnée ou utilisée",
  "save_select": "Enregistrer et sélectionner",
  "switch_source": "Passer à {source}",
  "empty_proxy": "Ajoutez un proxy pour choisir une sortie.",
  "tcp_forwarding": "Transfert TCP",
  "verified": "Vérifié",
  "not_verified": "Non vérifié",
  "unavailable": "Indisponible",
  "udp_association":
      "Relais UDP accepté ; transfert de bout en bout non vérifié",
};
