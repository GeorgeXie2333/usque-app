//! The real TLS reader, staging and scheduling logic against an in-memory
//! peer. No system resolver, local listener or external network involved.
use super::*;
use crate::internal_network::FIXTURE_HTTPS_TLS;
use crate::tcp::{DialError, FlowClass, TcpDialer, TcpStream, TcpTarget};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct Dialer(Mutex<Option<tokio::io::DuplexStream>>);

#[async_trait::async_trait]
impl TcpDialer for Dialer {
    async fn connect(
        &self,
        address: TcpTarget,
        _: Instant,
        _: &CancellationToken,
        _: FlowClass,
    ) -> Result<TcpStream, DialError> {
        assert_eq!(
            address,
            TcpTarget::new("raw.githubusercontent.com", 443).unwrap()
        );
        Ok(Box::new(
            self.0
                .lock()
                .unwrap()
                .take()
                .expect("no redirects or retries"),
        ))
    }
}

async fn refresh(
    service: &Library,
    profile: &Profile,
    root: &Path,
    payload: &[u8],
    redirect: bool,
) -> Option<Box<Plan>> {
    let (tls, client_tls) = crate::encrypted_dns::tests::test_certificates(
        usque_core::DirectDnsMode::PhysicalSystem,
        "raw.githubusercontent.com",
        false,
    );
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(tls));
    let (_sender, health) = tokio::sync::watch::channel(crate::RuntimeHealth::Connected {
        path: crate::netstack::RuntimePath {
            transport: usque_core::Transport::Http3,
            endpoint_family: usque_core::AddressFamily::Ipv4,
            ipv4_available: true,
            ipv6_available: false,
        },
        reconnect_count: 0,
    });
    let (client, server) = tokio::io::duplex(8192);
    let network = InternalNetwork::for_streams(
        Arc::new(Dialer(Mutex::new(Some(client)))),
        health,
        CancellationToken::new(),
    );
    let peer = async {
        let mut stream = acceptor.accept(server).await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            assert!(head.len() < 4096);
            head.push(stream.read_u8().await.unwrap());
        }
        assert!(
            head.starts_with(b"GET /example/channels/main/services.mrs?token=fixture HTTP/1.1\r\n")
        );
        let status = if redirect {
            "302 Found\r\nLocation: https://else.example/replaced.mrs"
        } else {
            "200 OK"
        };
        stream
            .write_all(
                format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n",
                    payload.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        stream.write_all(payload).await.unwrap();
        let _ = stream.shutdown().await;
    };
    let request = service.due(profile, root, &TestCipher, &network);
    let (candidate, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(FIXTURE_HTTPS_TLS.scope(client_tls, request), peer)
    })
    .await
    .expect("automatic update must reach the fixture");
    // Even failures get a bounded backoff, no busy fetch on the next tick.
    assert!(
        service
            .due(profile, root, &TestCipher, &network)
            .await
            .is_none()
    );
    candidate
}

#[tokio::test]
async fn automatic_updates_preserve_priority_and_binding_and_skip_a_rolled_back_digest() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let files = RuleStore::new(root);
    let subscription_id = files
        .store_source(
            "https://raw.githubusercontent.com/example/channels/main/services.mrs?token=fixture",
            &TestCipher,
        )
        .unwrap();
    let (digest, _, _) = files.stage(A, None).unwrap();
    let mut profile = crate::group_routing::tests::grouped();
    let original = profile.group_routing.as_mut().unwrap();
    original.revision = 11;
    original.domains[0].source = Source::Https {
        subscription_id,
        digest: digest.clone(),
        previous: None,
        skipped: None,
        geoip: None,
    };
    let original = original.clone();
    for (reply, redirect) in [(b"malformed".as_slice(), false), (B, true), (A, false)] {
        let service = Library::default();
        assert!(
            refresh(&service, &profile, root, reply, redirect)
                .await
                .is_none()
        );
        assert_eq!(profile.group_routing.as_ref(), Some(&original));
        assert!(
            !service
                .status(&profile, true)
                .to_string()
                .contains("fixture")
        );
        assert!(files.verify(&digest, Kind::Domain).is_ok());
    }
    let service = Library::default();
    let mut candidate = refresh(&service, &profile, root, B, false).await.unwrap();
    assert_eq!(candidate.revision, 12);
    assert_eq!(candidate.groups, original.groups);
    assert_eq!(&candidate.domains[1..], &original.domains[1..]);
    assert_eq!(candidate.domains[0].id, original.domains[0].id);
    assert_eq!(candidate.domains[0].group, original.domains[0].group);
    let other = usque_geo::catalog::fingerprint(B);
    let Source::Https {
        digest: current,
        previous,
        ..
    } = &candidate.domains[0].source
    else {
        panic!("not a subscription")
    };
    assert_eq!(current, &other);
    assert_eq!(previous.as_ref(), Some(&digest));
    assert_eq!(profile.group_routing.as_ref(), Some(&original));
    candidate.domains[0].source.rollback().unwrap();
    profile.group_routing = Some(candidate);
    assert!(
        refresh(&Library::default(), &profile, root, B, false)
            .await
            .is_none()
    );
    let compiled =
        usque_core::group_routing::CompiledRules::load(profile.active_groups().unwrap(), root)
            .unwrap();
    assert_eq!(
        compiled.select(Some("chatgpt.com"), None).unwrap().binding,
        original.domains[0].id
    );
}
