use super::*;
use tcp::stream::Command::{Close, ShutdownWrite};

#[test]
fn quiet_sync_egress_reclaims_only_relinquished_tcp_handles() {
    for keep_reader in [false, true] {
        let (mut client, metrics) = stack();
        let (mut server, _) = stack();
        assert!(server.direct_set_ips(["172.16.0.3".parse().unwrap()]));
        let (a, b) = Pipe::unbounded();
        let device = |pipe| PipeDev {
            pipe,
            medium: Medium::Ip,
            mtu: 1280,
        };
        let (mut a, mut b) = (device(a), device(b));
        let Response::TcpListen(tcp::listen::Response::Listening { handle: listener }) = server
            .process_tcp_listen(
                tcp::listen::Command::ListenOnce {
                    local_endpoint: "172.16.0.3:443".parse().unwrap(),
                },
                None,
            )
        else {
            panic!("listen");
        };
        let channel = client.command_channel();
        let mut request = Box::pin(channel.request(None, command(0)));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(request.as_mut().poll(&mut cx).is_pending());
        client.process_cmds();
        for n in 0..8 {
            client.poll_device_io(Instant::from_millis(n), &mut a);
            server.poll_device_io(Instant::from_millis(n), &mut b);
        }
        let Poll::Ready(Ok(Response::TcpStream(tcp::stream::Response::Connected { handle }))) =
            request.as_mut().poll(&mut cx)
        else {
            panic!("connect");
        };
        drop(request);
        let Response::TcpListen(tcp::listen::Response::Accepted { handle: peer, .. }) =
            server.process_tcp_listen(tcp::listen::Command::Accept { handle: listener }, None)
        else {
            panic!("accept");
        };
        drop(client.process_tcp_stream(ShutdownWrite, Some(handle)));
        if !keep_reader {
            drop(client.process_tcp_stream(Close, Some(handle)));
        }
        for n in 8..24 {
            client.poll_device_io(Instant::from_millis(n), &mut a);
            server.poll_device_io(Instant::from_millis(n), &mut b);
            if n == 12 {
                drop(server.process_tcp_stream(ShutdownWrite, Some(peer)));
            }
        }
        assert_eq!(metrics.snapshot().total_bytes, 32768);
        assert_eq!(metrics.snapshot().pending_closes, usize::from(!keep_reader));
        // The only event left is the TIME_WAIT timer. Cleanup is not I/O.
        assert!(!client.poll_device_io(Instant::from_millis(60_000), &mut a));
        if keep_reader {
            assert_eq!(metrics.snapshot().total_bytes, 32768);
            assert_eq!(client.socket_set.iter().count(), 1);
            drop(client.process_tcp_stream(Close, Some(handle)));
            assert!(!client.poll_device_io(Instant::from_millis(60_001), &mut a));
        }
        assert_eq!(metrics.snapshot().total_bytes, 0);
        assert_eq!(metrics.snapshot().pending_closes, 0);
        assert_eq!(client.socket_set.iter().count(), 0);
    }
}
