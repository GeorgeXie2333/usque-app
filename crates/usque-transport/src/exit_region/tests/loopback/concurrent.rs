//! Exercise the real admission boundary and target socket lifetimes with
//! three independent loopback paths. No provider or public endpoint is used.
use super::*;
use crate::socket::{DirectEgressLease, DirectProtocol, SocketHandle};
use tokio::sync::{Barrier, Notify, oneshot};
use tokio_util::task::AbortOnDropHandle;

#[derive(Default)]
struct Leases(Arc<()>);

impl Leases {
    fn live(&self) -> usize {
        Arc::strong_count(&self.0) - 1
    }
}

#[async_trait::async_trait]
impl SocketProtector for Leases {
    fn protect(&self, _: SocketHandle) -> Result<(), String> {
        Err("expected an exact MASQUE socket".into())
    }

    async fn protect_masque_endpoint_generation(
        &self,
        _: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        generation: u64,
    ) -> Result<DirectEgressLease, String> {
        assert!(remote.ip().is_loopback());
        assert_eq!(protocol, DirectProtocol::Udp);
        Ok(DirectEgressLease::hold_for_generation(
            self.0.clone(),
            generation,
        ))
    }
}

struct Lane {
    profile: Profile,
    via: PathKind,
}

enum PathKind {
    V6(SocketAddr),
    Helper(Box<PreparedProfile>),
}

#[tokio::test]
async fn same_identity_three_migrations_keep_only_the_first_verified_socket() {
    let (tls, client_tls) = crate::encrypted_dns::tests::test_certificates(
        usque_core::DirectDnsMode::PhysicalSystem,
        "1.1.1.1",
        false,
    );
    let client_key = usque_core::MasqueKeyPair::generate();
    let server_key = usque_core::MasqueKeyPair::generate();
    let identity = fixture_identity(&client_key, &server_key);
    let remote = fixture_identity(&server_key, &client_key);
    let leases = Arc::<Leases>::default();
    let mut telemetry = ConnectionTelemetry::default();
    telemetry.region_race = true;
    let arrived = Arc::new(Barrier::new(3));
    let matched = Arc::<Notify>::default();
    let mut responders = Vec::new();
    let mut probes = Vec::new();
    let mut lanes = Vec::new();
    for index in 0..3 {
        let server = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let relay = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let target = server.local_addr().unwrap();
        let forwarded = relay.local_addr().unwrap();
        let (served, complete) = oneshot::channel();
        probes.push(complete);
        let trace = Trace {
            tls: tls.clone(),
            country: if index == 0 { "CA" } else { "US" },
            ipv6: false,
            served,
            gate: Some(TraceGate {
                arrived: arrived.clone(),
                // Return a wrong location first, then a match on the second
                // path. The last path must be cancelled mid-HTTPS request.
                release: match index {
                    0 => None,
                    1 => Some(matched.clone()),
                    _ => Some(Arc::default()),
                },
            }),
        };
        let via = if index == 0 {
            let outer = UdpSocket::bind((std::net::Ipv6Addr::LOCALHOST, 0))
                .await
                .unwrap();
            let first = outer.local_addr().unwrap();
            responders.push(AbortOnDropHandle::new(tokio::spawn(single_peer(
                outer,
                remote.clone(),
                Service::Tunnel(relay, target),
            ))));
            responders.push(AbortOnDropHandle::new(tokio::spawn(single_peer(
                server,
                remote.clone(),
                Service::Trace(forwarded, Box::new(trace)),
            ))));
            PathKind::V6(first)
        } else {
            let (prepared, service) = if index == 1 {
                (wireguard::profile(), Service::WireGuard(relay))
            } else {
                (helper_at("192.0.2.42", 1080), Service::Socks(relay))
            };
            responders.push(AbortOnDropHandle::new(tokio::spawn(peer(
                server,
                forwarded,
                remote.clone(),
                trace,
                Some(service),
            ))));
            PathKind::Helper(Box::new(prepared))
        };
        let mut profile = Profile {
            exit_region: Some(Box::new(ExitRegionSettings {
                country: "US".into(),
                enabled: true,
                direct: false,
                node: None,
                custom: None,
            })),
            ip_policy: usque_core::IpPolicy::Ipv4Only,
            ..Default::default()
        };
        profile.endpoint.selection = usque_core::EndpointSelection::Custom;
        profile.endpoint.ipv4 = Ipv4Addr::LOCALHOST;
        profile.endpoint.port = target.port();
        profile.apply_region_transport();
        lanes.push(Lane { profile, via });
    }
    let test = async {
        let winner = race::run(
            lanes,
            Round::new(true),
            |lane, cancel, deadline| {
                let protector = leases.clone();
                let identity = &identity;
                let telemetry = &telemetry;
                let matched = matched.clone();
                Box::pin(async move {
                    let attempt = Attempt {
                        profile: &lane.profile,
                        identity,
                        protector: protector.clone(),
                        telemetry,
                        generation: None,
                        cancel,
                        deadline,
                        source: "vpngate",
                    };
                    let result = match lane.via {
                        PathKind::V6(first) => {
                            let mut private = attempt.private_profile();
                            private.ip_policy = usque_core::IpPolicy::Ipv6Only;
                            private.endpoint.ipv6 = std::net::Ipv6Addr::LOCALHOST;
                            private.endpoint.port = first.port();
                            let target = Box::pin(attempt.dial_via_preset(&private, protector))
                                .await
                                .unwrap();
                            let result = Box::pin(attempt.admit(target, Some("US"))).await;
                            assert!(matches!(
                                &result,
                                Err(TransportError::ExitRegion(RegionError::WrongCountry))
                            ));
                            matched.notify_one();
                            result
                        }
                        PathKind::Helper(prepared) => {
                            let store = CatalogueStore::new(Path::new("unused"));
                            let mut selection = Selection {
                                settings: lane.profile.active_region().unwrap(),
                                store: &store,
                                manual: Some(&prepared),
                                candidates: None,
                            };
                            Box::pin(attempt.run(&mut selection)).await
                        }
                    };
                    (None, result)
                })
            },
            std::future::pending(),
        )
        .await
        .unwrap();
        assert!(winner.is_alive());
        assert!(telemetry.helper_country().is_none());
        assert_eq!(
            leases.live(),
            1,
            "a losing or temporary path still owns a socket"
        );
        assert!(probes[0].try_recv().is_ok());
        assert!(probes[1].try_recv().is_ok());
        assert!(probes[2].try_recv().is_err());
        winner.shutdown().await;
        assert_eq!(leases.live(), 0);
    };
    tokio::time::timeout(
        Duration::from_secs(15),
        crate::internal_network::FIXTURE_HTTPS_TLS.scope(client_tls, Box::pin(test)),
    )
    .await
    .unwrap();
}
