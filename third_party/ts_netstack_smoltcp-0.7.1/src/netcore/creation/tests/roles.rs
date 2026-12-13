//! Exercise the public connect commands and actual smoltcp socket capacities.
use super::*;
use smoltcp::socket::tcp::Socket;

const KIB: usize = 1024;
const MIB: usize = 1024 * KIB;
const ORDINARY: (usize, usize) = (4 * MIB, MIB);
const CARRIER: (usize, usize) = (4 * MIB, 4 * MIB);
const CONTROL: (usize, usize) = (64 * KIB, 64 * KIB);
const FALLBACK: (usize, usize) = (MIB, 256 * KIB);

#[derive(Clone, Copy)]
enum Role {
    Control,
    Carrier,
    Ordinary,
}

fn configured(preferred_budget: usize, total_budget: usize) -> (Netstack, TcpBufferMetrics) {
    let (mut stack, metrics) = stack();
    stack.config.tcp_buffer_policy = Some(TcpBufferPolicy {
        preferred: TcpBufferTier {
            receive: ORDINARY.0,
            transmit: ORDINARY.1,
        },
        fallback: TcpBufferTier {
            receive: FALLBACK.0,
            transmit: FALLBACK.1,
        },
        preferred_budget,
        total_budget,
    });
    (stack, metrics)
}

fn request(stack: &mut Netstack, role: Role, port: u16) -> Response {
    let local_endpoint = core::net::SocketAddr::from(([172, 16, 0, 2], port));
    let remote_endpoint = "172.16.0.3:443".parse().unwrap();
    let cmd = match role {
        Role::Control => tcp::stream::Command::ConnectControl {
            local_endpoint,
            remote_endpoint,
        },
        Role::Carrier => tcp::stream::Command::ConnectCarrier {
            local_endpoint,
            remote_endpoint,
        },
        Role::Ordinary => tcp::stream::Command::Connect {
            local_endpoint,
            remote_endpoint,
        },
    };
    stack.process_tcp_stream(cmd, None)
}

fn open(stack: &mut Netstack, role: Role, port: u16, expected: (usize, usize)) -> CreatedSocket {
    let Response::WouldBlock {
        handle: Some(handle),
        ..
    } = request(stack, role, port)
    else {
        panic!("expected a pending handshake");
    };
    let socket = stack.socket_set.get::<Socket>(handle);
    assert_eq!((socket.recv_capacity(), socket.send_capacity()), expected);
    CreatedSocket::Tcp(handle)
}

#[test]
fn control_and_carrier_share_the_total_cap_and_release_exactly_their_allocations() {
    let preferred = 13 * MIB;
    let limit = preferred + CONTROL.0 + CONTROL.1 + FALLBACK.0 + FALLBACK.1;
    let (mut stack, metrics) = configured(preferred, limit);
    let control = open(&mut stack, Role::Control, 40000, CONTROL);
    assert_eq!(metrics.snapshot().preferred_bytes, 0);
    assert_eq!(metrics.snapshot().total_bytes, 128 * KIB);
    let carrier = open(&mut stack, Role::Carrier, 40001, CARRIER);
    let ordinary = open(&mut stack, Role::Ordinary, 40002, ORDINARY);
    let fallback = open(&mut stack, Role::Carrier, 40003, FALLBACK);
    let snapshot = metrics.snapshot();
    assert_eq!(snapshot.preferred_bytes, preferred);
    assert_eq!(snapshot.total_bytes, limit);
    assert_eq!(snapshot.preferred_sockets, 2);
    assert_eq!(snapshot.fallback_sockets, 2);
    for role in [Role::Control, Role::Carrier, Role::Ordinary] {
        assert!(
            matches!(request(&mut stack, role, 40004), Response::Error(e) if e.is_tcp_buffer_budget_exhausted())
        );
        assert_eq!(metrics.snapshot().total_bytes, limit);
        assert_eq!(stack.socket_set.iter().count(), 4);
    }
    stack.reclaim_creation(carrier);
    assert_eq!(metrics.snapshot().total_bytes, limit - 8 * MIB);
    let replacement = open(&mut stack, Role::Carrier, 40005, CARRIER);
    for socket in [control, fallback, replacement, ordinary] {
        stack.reclaim_creation(socket);
    }
    let snapshot = metrics.snapshot();
    assert_eq!(snapshot.rejected_sockets, 3);
    assert_eq!(snapshot.total_bytes, 0);
    assert_eq!(snapshot.preferred_bytes, 0);
    assert_eq!(snapshot.preferred_sockets + snapshot.fallback_sockets, 0);
    assert!(stack.tcp_buffer_allocations.is_empty());
    assert_eq!(stack.socket_set.iter().count(), 0);
}

#[test]
fn carrier_retries_the_ordinary_tier_when_either_budget_disallows_the_larger_window() {
    for (preferred, total) in [(5 * MIB, 10 * MIB), (8 * MIB, 8 * MIB)] {
        let (mut stack, metrics) = configured(preferred, total);
        let control = open(&mut stack, Role::Control, 41000, CONTROL);
        let carrier = open(&mut stack, Role::Carrier, 41001, ORDINARY);
        assert_eq!(metrics.snapshot().preferred_bytes, 5 * MIB);
        stack.reclaim_creation(control);
        stack.reclaim_creation(carrier);
        assert_eq!(metrics.snapshot().total_bytes, 0);
    }
}

#[test]
fn failed_socket_connect_releases_control_and_carrier_allocations() {
    let (mut stack, metrics) = configured(8 * MIB, 8 * MIB);
    for role in [Role::Control, Role::Carrier] {
        assert!(
            matches!(request(&mut stack, role, 0), Response::Error(e) if !e.is_tcp_buffer_budget_exhausted())
        );
        assert_eq!(metrics.snapshot().total_bytes, 0);
        assert_eq!(metrics.snapshot().preferred_bytes, 0);
        assert!(stack.tcp_buffer_allocations.is_empty());
        assert_eq!(stack.socket_set.iter().count(), 0);
    }
}
