use super::*;
use crate::{
    endpoint_subscriptions::SubscriptionFetchRoute, tunnel_host::network::tests::disconnected,
};
use serde_json::json;
use tokio::{io::duplex, net::TcpListener, sync::RwLock};
use uuid::Uuid;

#[tokio::test]
async fn frames_are_bounded_before_allocation_and_preserve_datagrams() {
    for length in [0u32, 4, 65542, u32::MAX] {
        let mut slice = &length.to_be_bytes()[..];
        assert!(Frame::read(&mut slice).await.is_err());
    }
    for n in [0, 1178, 1198, 1200, 1232, 1280, 1281, 65536] {
        let packet = vec![1; n];
        let mut data = Vec::new();
        Frame::new(DATA, 7, &packet).write(&mut data).await.unwrap();
        let Frame(DATA, 7, read) = Frame::read(&mut data.as_slice()).await.unwrap() else {
            panic!("bad header")
        };
        assert_eq!(read.as_slice(), packet);
    }
}

#[tokio::test]
async fn web_flow_requires_approved_hostname_and_live_config_and_forwards_only_to_fixed_loopback() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = listener.local_addr().unwrap();
    let d:Draft=serde_json::from_value(json!({"id":Uuid::new_v4(),"name":"service","origin":origin,"hostname":"site.example.org","egress":"physical","kind":"public","managed":false})).unwrap();
    d.validate().unwrap();
    let transport = Transport(SubscriptionFetchRoute::Physical {
        _permit: Arc::new(RwLock::new(())).read_owned().await,
        disconnected: CancellationToken::new(),
    });
    let (status, rx) = watch::channel(Status::new("starting"));
    let broker = Arc::new(Broker {
        network: disconnected(d.allowed(), CancellationToken::new()),
        transport,
        draft: d,
        verifier: None,
        status,
    });
    let (mut child, mut parent) = duplex(4096);
    let (tx, mut replies) = mpsc::channel(16);
    let task = tokio::spawn(async move { broker.serve(&mut parent, tx).await });
    let request = br#"{"kind":"web","target":"site.example.org"}"#;
    let exercise = async {
        Frame::new(OPEN, 1, request)
            .write(&mut child)
            .await
            .unwrap();
        assert!(matches!(replies.recv().await, Some(Frame(REJECT, 1, _))));
        for data in [
            r#"{"state":"connected","protocol":"http2"}"#,
            r#"{"state":"configured"}"#,
        ] {
            Frame::new(EVENT, 0, data.as_bytes())
                .write(&mut child)
                .await
                .unwrap();
        }
        Frame::new(OPEN, 2, br#"{"kind":"web","target":"other.example.org"}"#)
            .write(&mut child)
            .await
            .unwrap();
        assert!(matches!(replies.recv().await, Some(Frame(REJECT, 2, _))));
        assert!(matches!(replies.recv().await, Some(Frame(CLOSE, 2, _))));
        Frame::new(OPEN, 3, request)
            .write(&mut child)
            .await
            .unwrap();
        assert!(matches!(replies.recv().await, Some(Frame(OPENED, 3, _))));
        assert_eq!(rx.borrow().phase, "connected");
        assert!(rx.borrow().local);
        let (mut local, _) = listener.accept().await.unwrap();
        Frame::new(DATA, 3, b"GET / HTTP/1.0\r\n\r\n")
            .write(&mut child)
            .await
            .unwrap();
        Frame::new(FIN, 3, b"").write(&mut child).await.unwrap();
        let mut data = Vec::new();
        local.read_to_end(&mut data).await.unwrap();
        assert_eq!(data, b"GET / HTTP/1.0\r\n\r\n");
        local.write_all(b"HTTP/1.0 204 OK\r\n\r\n").await.unwrap();
        let Some(Frame(DATA, 3, body)) = replies.recv().await else {
            panic!("expected response")
        };
        assert_eq!(body.as_slice(), b"HTTP/1.0 204 OK\r\n\r\n");
        Frame::new(EVENT, 0, br#"{"state":"error"}"#)
            .write(&mut child)
            .await
            .unwrap();
        assert!(task.await.unwrap().is_err());
    };
    timeout(Duration::from_secs(5), exercise).await.unwrap();
}
