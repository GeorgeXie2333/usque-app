//! Only the client-facing listeners bind real sockets, on loopback with
//! ephemeral ports. The mock exit has no route to the target addresses.
use super::*;
use crate::http_proxy::HttpProxyFrontend;
use crate::proxy_udp::{UdpAssociation, UdpFactory};
use crate::socks5::Socks5Frontend;
use bytes::Bytes;
use std::net::SocketAddr;
use tokio::net::{TcpListener, TcpStream, UdpSocket};

async fn hello(addr: SocketAddr) -> TcpStream {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(&[5, 1, 0]).await.unwrap();
    let mut ack = [0; 2];
    stream.read_exact(&mut ack).await.unwrap();
    assert_eq!(ack, [5, 0]);
    stream
}

async fn headers(stream: &mut (impl tokio::io::AsyncRead + Unpin)) -> String {
    let mut data = Vec::new();
    while !data.ends_with(b"\r\n\r\n") {
        assert!(data.len() < 8192);
        data.push(stream.read_u8().await.unwrap());
    }
    String::from_utf8(data).unwrap()
}

struct Echo;
#[async_trait::async_trait]
impl UdpFactory for Echo {
    async fn open(
        &self,
        _: &CancellationToken,
        _: Instant,
    ) -> Result<Arc<dyn UdpAssociation>, DialError> {
        let (tx, rx) = mpsc::channel(1);
        Ok(Arc::new(Channel {
            tx,
            rx: tokio::sync::Mutex::new(rx),
        }))
    }
}
struct Channel {
    tx: mpsc::Sender<(TcpTarget, Bytes)>,
    rx: tokio::sync::Mutex<mpsc::Receiver<(TcpTarget, Bytes)>>,
}

#[async_trait::async_trait]
impl UdpAssociation for Channel {
    async fn send(&self, target: &TcpTarget, body: &[u8]) -> Result<(), DialError> {
        self.tx
            .send((target.clone(), Bytes::copy_from_slice(body)))
            .await
            .map_err(|_| DialError::Closed)
    }
    async fn recv(&self) -> Result<(TcpTarget, Bytes), DialError> {
        self.rx.lock().await.recv().await.ok_or(DialError::Closed)
    }
}

fn fixture(
    runtime: &crate::DataPlaneRuntime,
    profile: &Profile,
) -> (
    Arc<GeoDirectPolicy>,
    ProxyServices,
    mpsc::UnboundedReceiver<DuplexStream>,
) {
    let p = Arc::new(policy(profile));
    let mut services = runtime.path_services(profile);
    services.geo_policy = p.clone();
    let mut slot = setup(runtime, country("JP"), "JP");
    let (tx, rx) = mpsc::unbounded_channel();
    let path = Arc::get_mut(slot.path.as_mut().unwrap()).unwrap();
    path.services.dialer = Arc::new(MemoryDialer(tx));
    path.services.udp = Some(Arc::new(Echo));
    let mut state = p.group_router.as_ref().unwrap().lock();
    state.paths.insert(Uuid::new_v4(), slot);
    state.admitted = true;
    state.reconcile(&p);
    for address in [
        target("chatgpt.com", "8.8.8.8"),
        target("youtube.com", "8.8.4.4"),
    ] {
        assert!(state.mappings.remember(
            address.host.as_ref().unwrap(),
            address.ip.unwrap(),
            p.group_choice(&address)
        ));
    }
    drop(state);
    (p, services, rx)
}

async fn listener() -> Vec<TcpListener> {
    vec![TcpListener::bind("127.0.0.1:0").await.unwrap()]
}

#[tokio::test]
async fn http_connect_and_socks_tcp_share_one_exit_but_switch_independently() {
    tokio::time::timeout(Duration::from_secs(5), async {
        let (mut runtime, _packets) = memory_warp().await;
        let mut profile = grouped();
        let (p, services, mut exits) = fixture(&runtime, &profile);
        let mut http =
            HttpProxyFrontend::activate_services(&profile, services.clone(), listener().await)
                .unwrap();
        let mut socks =
            Socks5Frontend::activate_services(&profile, services, listener().await).unwrap();
        let mut chat = TcpStream::connect(http.listeners()[0]).await.unwrap();
        let connect = b"CONNECT 8.8.8.8:443 HTTP/1.1\r\nHost: 8.8.8.8:443\r\n\r\n";
        chat.write_all(connect).await.unwrap();
        assert!(headers(&mut chat).await.starts_with("HTTP/1.1 200"));
        let mut chat_peer = exits.recv().await.unwrap();
        let mut video = hello(socks.listeners()[0]).await;
        video
            .write_all(&[5, 1, 0, 1, 8, 8, 4, 4, 1, 187])
            .await
            .unwrap();
        let mut reply = [0; 10];
        video.read_exact(&mut reply).await.unwrap();
        assert_eq!(reply[1], 0);
        let mut video_peer = exits.recv().await.unwrap();
        chat.write_u8(1).await.unwrap();
        assert_eq!(chat_peer.read_u8().await.unwrap(), 1);
        video.write_u8(2).await.unwrap();
        assert_eq!(video_peer.read_u8().await.unwrap(), 2);
        profile.group_routing.as_mut().unwrap().groups[0].primary = Exit::Reject;
        update(&p, &profile);
        assert!(chat.read_u8().await.is_err());
        assert!(chat_peer.read_u8().await.is_err());
        let mut refused = TcpStream::connect(http.listeners()[0]).await.unwrap();
        refused.write_all(connect).await.unwrap();
        assert!(headers(&mut refused).await.starts_with("HTTP/1.1 403"));
        video_peer.write_u8(3).await.unwrap();
        assert_eq!(video.read_u8().await.unwrap(), 3);
        assert!(exits.try_recv().is_err());
        drop((chat, video, refused));
        http.shutdown().await;
        socks.shutdown().await;
        runtime.shutdown().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn platform_lease_loss_revokes_only_the_original_grouped_session() {
    tokio::time::timeout(Duration::from_secs(5), async {
        let (mut runtime, _packets) = memory_warp().await;
        let profile = grouped();
        let (p, services, mut exits) = fixture(&runtime, &profile);
        let router = p.group_router.as_ref().unwrap();
        let revoke = GroupRevocation::for_policy(&p);
        let late = GroupRevocation::for_policy(&p);
        let addr = target("chatgpt.com", "8.8.8.8");
        let udp = router.lease(&p, addr.clone(), false, true).unwrap();
        let dns = router.lease(&p, addr.clone(), true, false).unwrap();
        let mut http =
            HttpProxyFrontend::activate_services(&profile, services, listener().await).unwrap();
        let mut chat = TcpStream::connect(http.listeners()[0]).await.unwrap();
        // Use the fixture's remembered address. The in-memory exit has no
        // external DNS server and cannot resolve a fresh hostname.
        let connect = b"CONNECT 8.8.8.8:443 HTTP/1.1\r\nHost: 8.8.8.8:443\r\n\r\n";
        chat.write_all(connect).await.unwrap();
        assert!(headers(&mut chat).await.starts_with("HTTP/1.1 200"));
        let mut peer = exits.recv().await.unwrap();
        assert!(udp.current() && dns.current());
        revoke.revoke();
        assert!(!udp.current() && !dns.current());
        assert!(udp.cancel.is_cancelled() && dns.cancel.is_cancelled());
        assert!(router.lease(&p, addr.clone(), false, false).is_err());
        assert!(chat.read_u8().await.is_err());
        assert!(peer.read_u8().await.is_err());
        let mut refused = TcpStream::connect(http.listeners()[0]).await.unwrap();
        refused.write_all(connect).await.unwrap();
        assert!(headers(&mut refused).await.starts_with("HTTP/1.1 403"));
        assert!(exits.try_recv().is_err());
        let (next, _, _next_exits) = fixture(&runtime, &profile);
        late.revoke();
        let successor = next.group_router.as_ref().unwrap();
        assert!(successor.lease(&next, addr, false, false).is_ok());
        drop((chat, refused));
        http.shutdown().await;
        runtime.shutdown().await;
    })
    .await
    .unwrap();
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn linux_recovery_cancels_existing_leases_and_admits_only_fresh_flows_on_resume() {
    let (mut runtime, _packets) = memory_warp().await;
    let profile = grouped();
    let (p, _services, _exits) = fixture(&runtime, &profile);
    let router = p.group_router.as_ref().unwrap();
    let monitor = GroupRevocation::for_policy(&p);
    let addr = target("chatgpt.com", "8.8.8.8");
    let leases = [(false, false), (false, true), (true, false)]
        .map(|(dns, udp)| router.lease(&p, addr.clone(), dns, udp).unwrap());
    assert!(leases.iter().all(Lease::current));
    monitor.linux_recovery(true);
    assert!(
        leases
            .iter()
            .all(|lease| !lease.current() && lease.cancel.is_cancelled())
    );
    assert!(router.statuses().is_empty());
    assert!(router.lease(&p, addr.clone(), false, false).is_err());
    monitor.linux_recovery(false);
    assert!(router.lease(&p, addr.clone(), false, false).is_ok());
    assert!(leases.iter().all(|lease| !lease.current()));
    monitor.linux_recovery(true);
    GroupRevocation::for_policy(&p).revoke();
    monitor.linux_recovery(false);
    assert!(router.lease(&p, addr, false, false).is_err());
    runtime.shutdown().await;
}

#[tokio::test]
async fn http_forward_releases_the_group_lease_after_the_response_body() {
    tokio::time::timeout(Duration::from_secs(5), async {
        let (mut runtime, _packets) = memory_warp().await;
        let profile = grouped();
        let (p, services, mut exits) = fixture(&runtime, &profile);
        let mut http =
            HttpProxyFrontend::activate_services(&profile, services, listener().await).unwrap();
        let mut client = TcpStream::connect(http.listeners()[0]).await.unwrap();
        for _ in 0..2 {
            client
                .write_all(b"GET http://8.8.8.8/example HTTP/1.1\r\nHost: 8.8.8.8\r\n\r\n")
                .await
                .unwrap();
            let mut peer = exits.recv().await.unwrap();
            assert!(
                headers(&mut peer)
                    .await
                    .starts_with("GET /example HTTP/1.1")
            );
            peer.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\nX")
                .await
                .unwrap();
            assert!(headers(&mut client).await.starts_with("HTTP/1.1 200"));
            assert_eq!(client.read_u8().await.unwrap(), b'X');
            assert!(peer.read_u8().await.is_err());
            tokio::task::yield_now().await;
            assert!(p.group_router.as_ref().unwrap().lock().flows.is_empty());
        }
        drop(client);
        http.shutdown().await;
        runtime.shutdown().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn socks_udp_association_keeps_unaffected_targets_when_one_rule_is_revoked() {
    tokio::time::timeout(Duration::from_secs(5), async {
        let (mut runtime, _packets) = memory_warp().await;
        let mut profile = grouped();
        let (p, services, _exits) = fixture(&runtime, &profile);
        let mut socks =
            Socks5Frontend::activate_services(&profile, services, listener().await).unwrap();
        let mut control = hello(socks.listeners()[0]).await;
        control
            .write_all(&[5, 3, 0, 1, 0, 0, 0, 0, 0, 0])
            .await
            .unwrap();
        let mut reply = [0; 10];
        control.read_exact(&mut reply).await.unwrap();
        assert_eq!(&reply[..4], &[5, 0, 0, 1]);
        let remote = SocketAddr::from(([127, 0, 0, 1], u16::from_be_bytes([reply[8], reply[9]])));
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        socket.connect(remote).await.unwrap();
        let chat = [0, 0, 0, 1, 8, 8, 8, 8, 0x27, 0x0f, 1, 2];
        let video = [0, 0, 0, 1, 8, 8, 4, 4, 0x27, 0x0f, 3, 4];
        let mut buf = [0; 128];
        for request in [chat, video] {
            socket.send(&request).await.unwrap();
            let n = socket.recv(&mut buf).await.unwrap();
            assert_eq!(&buf[..n], &request);
        }
        profile.group_routing.as_mut().unwrap().groups[0].primary = Exit::Reject;
        update(&p, &profile);
        socket.send(&chat).await.unwrap();
        socket.send(&video).await.unwrap();
        let n = socket.recv(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], &video);
        assert!(
            tokio::time::timeout(Duration::from_millis(90), socket.recv(&mut buf))
                .await
                .is_err()
        );
        drop(control);
        socks.shutdown().await;
        runtime.shutdown().await;
    })
    .await
    .unwrap();
}
