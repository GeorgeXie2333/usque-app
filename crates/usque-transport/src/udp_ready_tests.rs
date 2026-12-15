//! Drive two private stacks synchronously so no real socket or scheduler can
//! drain the send ring between admission, cancellation and the next turn.
use crate::dns::QuerySocket;
use bytes::Bytes;
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::task::{Context, Poll, Waker};
use ts_netstack_smoltcp::netcore::{
    Config, HasChannel, Netstack, Pipe, PipeDev, Response,
    smoltcp::{iface::SocketHandle, phy::Medium, time::Instant},
    udp,
};

const MTU: usize = 1280;

fn turn<T>(stack: &mut Netstack, request: impl Future<Output = T>) -> T {
    let mut request = std::pin::pin!(request);
    let mut cx = Context::from_waker(Waker::noop());
    assert!(request.as_mut().poll(&mut cx).is_pending());
    stack.process_cmds();
    let Poll::Ready(response) = request.poll(&mut cx) else {
        panic!("a ready command must complete without waiting for more packets");
    };
    response
}

struct Peer {
    addr: SocketAddr,
    stack: Netstack,
    dev: PipeDev,
}
impl Peer {
    fn new(addr: &str, messages: usize, pipe: Pipe) -> Self {
        let addr: SocketAddr = addr.parse().unwrap();
        let config = Config {
            mtu: MTU,
            command_channel_capacity: Some(1),
            udp_buffer_size: 64 * 1024,
            udp_message_count: messages,
            ..Config::default()
        };
        let mut stack = Netstack::new(config, Instant::ZERO);
        assert!(stack.direct_set_ips([addr.ip()]));
        Self {
            addr,
            stack,
            dev: PipeDev {
                pipe,
                medium: Medium::Ip,
                mtu: MTU,
            },
        }
    }

    fn pair(ipv6: bool, messages: usize) -> (Self, Self) {
        let (left, right) = Pipe::unbounded();
        let (a, b) = if ipv6 {
            ("[2001:db8::1]:40001", "[2001:db8::2]:51820")
        } else {
            ("192.0.2.1:40001", "192.0.2.2:51820")
        };
        (Self::new(a, messages, left), Self::new(b, 128, right))
    }

    fn bind(&mut self) -> SocketHandle {
        let ch = self.stack.command_channel();
        let response = turn(
            &mut self.stack,
            ch.request(
                None,
                udp::Command::Bind {
                    endpoint: self.addr,
                },
            ),
        )
        .unwrap();
        let Response::Udp(udp::Response::Bound { handle, .. }) = response else {
            panic!("bind failed")
        };
        handle
    }

    fn bind_protocol(&mut self) -> QuerySocket {
        let ch = self.stack.command_channel();
        turn(&mut self.stack, QuerySocket::bind_protocol(ch, self.addr)).unwrap()
    }

    fn send(
        &mut self,
        h: SocketHandle,
        endpoint: SocketAddr,
        packets: VecDeque<Bytes>,
    ) -> Response {
        let ch = self.stack.command_channel();
        turn(
            &mut self.stack,
            ch.request(Some(h), udp::Command::SendReady { endpoint, packets }),
        )
        .unwrap()
    }

    fn poll(&mut self) {
        self.stack.poll_device_io(Instant::ZERO, &mut self.dev);
    }

    fn receive(&mut self, socket: &QuerySocket, sender: SocketAddr, expected: &VecDeque<Bytes>) {
        let received = turn(&mut self.stack, socket.recv_ready())
            .unwrap()
            .collect::<Vec<_>>();
        assert_eq!(received.len(), expected.len());
        for ((addr, payload), want) in received.iter().zip(expected) {
            assert_eq!(*addr, sender);
            assert_eq!(payload, want);
        }
    }
}

fn packets(first: usize, count: usize, size: usize) -> VecDeque<Bytes> {
    (first..first + count)
        .map(|n| {
            let mut packet = vec![(n * 37) as u8; size];
            packet[..4].copy_from_slice(&(n as u32).to_be_bytes());
            Bytes::from(packet)
        })
        .collect()
}

#[test]
fn concurrent_udp_sockets_keep_fragment_sequences_and_small_packets_intact() {
    let (mut tx, mut rx) = Peer::pair(false, 128);
    let receiver = rx.bind_protocol();
    let mut sources = Vec::new();
    for (i, size) in [9032, 1312, 80, 16336].into_iter().enumerate() {
        tx.addr.set_port(40001 + i as u16);
        let sender = tx.bind_protocol();
        let expected = packets(i * 4, 4, size);
        turn(
            &mut tx.stack,
            sender.send_ready(rx.addr, &mut expected.clone()),
        )
        .unwrap();
        sources.push((tx.addr, sender, expected));
    }
    tx.poll();
    rx.poll();
    let received = turn(&mut rx.stack, receiver.recv_ready())
        .unwrap()
        .collect::<Vec<_>>();
    assert_eq!(received.len(), 16);
    assert!(received.iter().position(|(_, b)| b.len() == 80).unwrap() < 4);
    for (addr, _sender, expected) in sources {
        let from = received
            .iter()
            .filter(|(src, _)| *src == addr)
            .map(|(_, b)| b);
        assert!(from.eq(expected.iter()));
    }
}

#[test]
fn small_datagrams_never_pass_a_fragmented_one_on_the_same_socket() {
    let (mut tx, mut rx) = Peer::pair(false, 128);
    let sender = tx.bind_protocol();
    let receiver = rx.bind_protocol();
    let expected: VecDeque<_> = [9032, 80, 1312, 128, 16336, 40]
        .into_iter()
        .enumerate()
        .map(|(i, size)| Bytes::from(vec![i as u8; size]))
        .collect();
    turn(
        &mut tx.stack,
        sender.send_ready(rx.addr, &mut expected.clone()),
    )
    .unwrap();
    tx.poll();
    rx.poll();
    rx.receive(&receiver, tx.addr, &expected);
}

#[test]
fn ipv4_reused_id_accepts_only_the_checksum_valid_tail() {
    use ts_netstack_smoltcp::netcore::smoltcp::wire::Ipv4Packet;
    for size in [1312, 1400, 9032] {
        let (mut tx, mut rx) = Peer::pair(false, 128);
        let h = tx.bind();
        let receiver = rx.bind_protocol();
        let mut previous_tail = None;
        for sequence in 1..=3 {
            let expected = packets(sequence, 1, if sequence == 1 { 1312 } else { size });
            assert!(
                matches!(tx.send(h, rx.addr, expected.clone()), Response::Udp(udp::Response::Unsent(rest)) if rest.is_empty())
            );
            tx.poll();
            let mut frames = rx
                .dev
                .pipe
                .rx
                .try_iter()
                .map(|bytes| {
                    let mut frame = bytes.to_vec();
                    let mut ip = Ipv4Packet::new_unchecked(frame.as_mut_slice());
                    ip.set_ident(if sequence < 3 { 77 } else { 78 });
                    ip.fill_checksum();
                    Bytes::from(frame)
                })
                .collect::<Vec<_>>();
            let tail = frames.pop().unwrap();
            assert_ne!(
                &frames[0][26..28],
                &[0, 0],
                "the UDP checksum protects the new prefix"
            );
            if sequence == 1 {
                previous_tail = Some(tail.clone());
            }
            for frame in frames {
                tx.dev.pipe.tx.send(frame).unwrap();
            }
            if sequence == 2 {
                tx.dev.pipe.tx.send(previous_tail.take().unwrap()).unwrap();
                rx.poll();
            }
            tx.dev.pipe.tx.send(tail).unwrap();
            rx.poll();
            rx.receive(&receiver, tx.addr, &expected);
        }
    }
}

#[test]
fn duplicate_ipv4_fragments_after_delivery_cannot_block_new_ids() {
    for size in [1312, 9032] {
        let (mut tx, mut rx) = Peer::pair(false, 128);
        let h = tx.bind();
        let receiver = rx.bind_protocol();
        for seq in 0..20 {
            let expected = packets(seq, 1, size);
            assert!(
                matches!(tx.send(h, rx.addr, expected.clone()), Response::Udp(udp::Response::Unsent(rest)) if rest.is_empty())
            );
            tx.poll();
            let fragments = rx.dev.pipe.rx.try_iter().collect::<Vec<_>>();
            assert_eq!(fragments.len(), if size == 1312 { 2 } else { 8 });
            // Replay the tail of a two-fragment group or an interior fragment.
            for fragment in fragments.iter().chain([&fragments[1]]) {
                tx.dev.pipe.tx.send(fragment.clone()).unwrap();
            }
            rx.poll();
            rx.receive(&receiver, tx.addr, &expected);
        }
    }
}

#[test]
fn one_tx_slot_keeps_both_small_packets_and_fragment_continuations_moving() {
    use ts_netstack_smoltcp::netcore::smoltcp::{
        iface::{Config as IfaceConfig, Interface, SocketSet},
        phy::{Device, DeviceCapabilities, Loopback, RxToken},
        socket::udp as socket,
        wire::{HardwareAddress, IpAddress, Ipv4Packet},
    };
    struct Limited {
        wire: Loopback,
        ready: bool,
    }
    impl Device for Limited {
        type TxToken<'a> = <Loopback as Device>::TxToken<'a>;
        type RxToken<'a> = <Loopback as Device>::RxToken<'a>;
        fn receive(&mut self, _: Instant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
            None
        }
        fn transmit(&mut self, t: Instant) -> Option<Self::TxToken<'_>> {
            std::mem::take(&mut self.ready).then(|| self.wire.transmit(t).unwrap())
        }
        fn capabilities(&self) -> DeviceCapabilities {
            let mut caps = self.wire.capabilities();
            caps.max_transmission_unit = MTU;
            caps
        }
    }
    for big_first in [true, false] {
        let mut dev = Limited {
            wire: Loopback::new(Medium::Ip),
            ready: false,
        };
        let mut iface = Interface::new(
            IfaceConfig::new(HardwareAddress::Ip),
            &mut dev,
            Instant::ZERO,
        );
        iface.update_ip_addrs(|ips| ips.push("192.0.2.1/24".parse().unwrap()).unwrap());
        let mut sockets = SocketSet::new(Vec::new());
        let ring =
            || socket::PacketBuffer::new(vec![socket::PacketMetadata::EMPTY; 64], vec![0; 16384]);
        for i in 0..2 {
            let mut sock = socket::Socket::new(ring(), ring());
            sock.bind(40000 + i).unwrap();
            let destination = (IpAddress::v4(192, 0, 2, 2), 51820);
            if (i == 0) == big_first {
                sock.send_slice(&[55; 9032], destination).unwrap();
            } else {
                for _ in 0..48 {
                    sock.send_slice(&[33; 80], destination).unwrap();
                }
            }
            sockets.add(sock);
        }
        let mut fragments = 0;
        let mut small = 0;
        for tick in 0..24 {
            dev.ready = tick % 4 != 0;
            let now = Instant::from_millis(tick);
            let _ = iface.poll_egress(now, &mut dev, &mut sockets);
            if let Some((frame, _)) = dev.wire.receive(now) {
                frame.consume(|p| {
                    let ip = Ipv4Packet::new_checked(p).unwrap();
                    if ip.more_frags() || ip.frag_offset() != 0 {
                        fragments += 1;
                    } else {
                        small += 1;
                    }
                });
            }
            if tick == 2 {
                assert_eq!((small, fragments), (1, 1));
            }
        }
        assert_eq!(fragments, 8);
        assert_eq!(small, 10);
    }
}

#[test]
fn ready_send_returns_only_the_unaccepted_suffix_with_its_original_storage() {
    let (mut tx, mut rx) = Peer::pair(false, 3);
    let h = tx.bind();
    let receiver = rx.bind_protocol();
    let original = packets(0, 8, 80);
    let mut pending = original.clone();
    for remaining in [5, 2, 0] {
        let Response::Udp(udp::Response::Unsent(rest)) = tx.send(h, rx.addr, pending) else {
            panic!("no prefix accepted")
        };
        assert_eq!(rest.len(), remaining);
        for (packet, want) in rest
            .iter()
            .zip(original.iter().skip(original.len() - remaining))
        {
            assert_eq!(packet.as_ptr(), want.as_ptr());
        }
        pending = rest;
        tx.poll();
    }
    assert_eq!(rx.dev.pipe.rx.len(), original.len());
    rx.poll();
    rx.receive(&receiver, tx.addr, &original);
}

#[test]
fn cancelling_a_full_ring_send_drops_the_suffix_and_a_pending_receive_consumes_nothing() {
    for cancel in [true, false] {
        let (mut tx, mut rx) = Peer::pair(false, 1);
        let sender = tx.bind_protocol();
        let receiver = rx.bind_protocol();
        let mut cx = Context::from_waker(Waker::noop());
        let mut receive = Box::pin(receiver.recv_ready());
        assert!(receive.as_mut().poll(&mut cx).is_pending());
        rx.stack.process_cmds();
        assert!(receive.as_mut().poll(&mut cx).is_pending());
        drop(receive);

        let mut batch = packets(0, 3, 80);
        let mut send = Box::pin(sender.send_ready(rx.addr, &mut batch));
        // One packet fits. The wrapper resubmits the tail, which is blocked
        // until the device drains the first packet from the one-slot ring.
        for _ in 0..2 {
            assert!(send.as_mut().poll(&mut cx).is_pending());
            tx.stack.process_cmds();
        }
        assert!(send.as_mut().poll(&mut cx).is_pending());
        if !cancel {
            tx.poll();
            assert!(send.as_mut().poll(&mut cx).is_pending());
            tx.stack.process_cmds();
            assert!(matches!(send.as_mut().poll(&mut cx), Poll::Ready(Ok(()))));
        }
        drop(send);
        assert!(
            batch.is_empty(),
            "the caller must never replay a submitted prefix"
        );
        tx.poll();
        let expected = packets(0, if cancel { 1 } else { 3 }, 80);
        assert_eq!(rx.dev.pipe.rx.len(), expected.len());
        rx.poll();
        rx.receive(&receiver, tx.addr, &expected);
        // Both handles remain usable. No abandoned receive or send is replayed.
        let mut last = packets(9, 1, 80);
        turn(&mut tx.stack, sender.send_ready(rx.addr, &mut last)).unwrap();
        tx.poll();
        rx.poll();
        rx.receive(&receiver, tx.addr, &packets(9, 1, 80));
    }
}

#[test]
fn abandoning_a_send_before_command_admission_never_replays_its_packets() {
    let (mut tx, mut rx) = Peer::pair(false, 128);
    let sender = tx.bind_protocol();
    let receiver = rx.bind_protocol();
    let mut first = packets(0, 1, 80);
    let mut blocked = packets(1, 16, 80);
    let mut cx = Context::from_waker(Waker::noop());
    let mut admitted = Box::pin(sender.send_ready(rx.addr, &mut first));
    let mut pending = Box::pin(sender.send_ready(rx.addr, &mut blocked));
    assert!(admitted.as_mut().poll(&mut cx).is_pending());
    assert!(pending.as_mut().poll(&mut cx).is_pending());
    drop(pending);
    tx.stack.process_cmds();
    assert!(matches!(
        admitted.as_mut().poll(&mut cx),
        Poll::Ready(Ok(()))
    ));
    tx.poll();
    assert_eq!(rx.dev.pipe.rx.len(), 1);
    rx.poll();
    rx.receive(&receiver, tx.addr, &packets(0, 1, 80));
}

#[test]
fn protocol_sockets_preserve_order_and_limit_each_receive_to_sixteen() {
    assert_eq!(udp::READY_LIMIT, 16);
    for ipv6 in [false, true] {
        let (mut tx, mut rx) = Peer::pair(ipv6, 128);
        let sender = tx.bind_protocol();
        let receiver = rx.bind_protocol();
        for (first, count) in [(0, 16), (16, 16), (32, 1)] {
            let mut batch = packets(first, count, 1200);
            turn(&mut tx.stack, sender.send_ready(rx.addr, &mut batch)).unwrap();
            assert!(batch.is_empty());
        }
        tx.poll();
        assert_eq!(rx.dev.pipe.rx.len(), 33);
        rx.poll();
        for (first, count) in [(0, 16), (16, 16), (32, 1)] {
            rx.receive(&receiver, tx.addr, &packets(first, count, 1200));
        }
    }
}

#[test]
fn ready_ipv4_batches_reassemble_large_protocol_datagrams_at_the_private_mtu() {
    for (count, size) in [(16, 1312), (7, 9032), (4, crate::chain_udp::MAX_PAYLOAD)] {
        let (mut tx, mut rx) = Peer::pair(false, 128);
        let sender = tx.bind_protocol();
        let receiver = rx.bind_protocol();
        let expected = packets(0, count, size);
        let mut batch = expected.clone();
        turn(&mut tx.stack, sender.send_ready(rx.addr, &mut batch)).unwrap();
        assert!(batch.is_empty());
        for _ in 0..16 {
            tx.poll();
        }
        assert!(rx.dev.pipe.rx.len() > count);
        rx.poll();
        rx.receive(&receiver, tx.addr, &expected);
    }
}

#[test]
fn invalid_ready_commands_are_rejected_before_any_valid_prefix_is_sent() {
    let (mut tx, mut rx) = Peer::pair(false, 128);
    let handle = tx.bind();
    let receiver = rx.bind_protocol();
    let mut too_many_bytes = packets(0, 16, 4096);
    too_many_bytes[15] = Bytes::from(vec![1; 4097]);
    for invalid in [VecDeque::new(), packets(0, 17, 80), too_many_bytes] {
        assert!(matches!(
            tx.send(handle, rx.addr, invalid),
            Response::Error(_)
        ));
    }
    let wrong_family = "[2001:db8::2]:51820".parse().unwrap();
    assert!(matches!(
        tx.send(handle, wrong_family, packets(0, 1, 80)),
        Response::Error(_)
    ));
    tx.poll();
    assert!(rx.dev.pipe.rx.is_empty());
    let limit = packets(0, 16, 4096);
    let response = tx.send(handle, rx.addr, limit.clone());
    assert!(matches!(response, Response::Udp(udp::Response::Unsent(rest)) if rest.is_empty()));
    for _ in 0..16 {
        tx.poll();
    }
    rx.poll();
    rx.receive(&receiver, tx.addr, &limit);
}
