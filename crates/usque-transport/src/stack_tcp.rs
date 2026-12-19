//! Single-owner adapter over the pinned stack's typed command API. Unlike the
//! upstream socket wrapper, shutdown really queues FIN and abort is explicit.
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, atomic::Ordering};
use std::task::{Context, Poll};

use bytes::{Buf, Bytes};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use ts_netstack_smoltcp::netcore::{
    Channel, HasChannel, Response, TcpListenerHandle, smoltcp::iface::SocketHandle, tcp,
};

const COMMAND_CHUNK_SIZE: usize = 32 * 1024;

type CommandFuture =
    Pin<Box<dyn Future<Output = Result<Response, ts_netstack_smoltcp::netcore::Error>> + Send>>;

pub(crate) struct OnceListener {
    channel: Channel,
    handle: TcpListenerHandle,
    local: SocketAddr,
    transferred: bool,
}

impl OnceListener {
    /// Reserves a one-shot listening socket. A stack whose TCP buffer budget
    /// has no room for another socket fails with [`io::ErrorKind::OutOfMemory`]
    /// so callers can tell a capacity limit from any other setup failure.
    pub(crate) async fn bind(channel: Channel, local: SocketAddr) -> io::Result<Self> {
        let result = channel
            .request(
                None,
                tcp::listen::Command::ListenOnce {
                    local_endpoint: local,
                },
            )
            .await
            .map_err(io::Error::other)?;
        match result {
            Response::TcpListen(tcp::listen::Response::Listening { handle }) => Ok(Self {
                channel,
                handle,
                local,
                transferred: false,
            }),
            Response::Error(error) if error.is_tcp_buffer_budget_exhausted() => {
                Err(io::Error::new(
                    io::ErrorKind::OutOfMemory,
                    "TUN TCP buffer budget exhausted",
                ))
            }
            _ => Err(io::Error::other("TUN listener unavailable")),
        }
    }

    pub(crate) async fn accept(mut self, expected: SocketAddr) -> io::Result<StackTcpStream> {
        let result = self
            .channel
            .request(
                None,
                tcp::listen::Command::Accept {
                    handle: self.handle,
                },
            )
            .await
            .map_err(io::Error::other)?;
        match result {
            Response::TcpListen(tcp::listen::Response::Accepted { handle, remote }) => {
                self.transferred = true;
                let stream = StackTcpStream {
                    listener: Some(self.handle),
                    channel: self.channel.clone(),
                    handle,
                    local: self.local,
                    read: None,
                    write: None,
                    shutdown: None,
                    buffer: Bytes::new(),
                    write_closed: false,
                    performance: None,
                    write_size: 0,
                };
                if remote != expected {
                    return Err(io::Error::other("TUN flow peer mismatch"));
                }
                Ok(stream)
            }
            _ => Err(io::Error::other("TUN accept failed")),
        }
    }
}

impl Drop for OnceListener {
    fn drop(&mut self) {
        if self.transferred {
            return;
        }
        let handle = self.handle;
        cleanup(&self.channel, None, move || {
            tcp::listen::Command::Close { handle }.into()
        });
    }
}

pub(crate) fn cleanup(
    channel: &Channel,
    handle: Option<SocketHandle>,
    command: impl Fn() -> ts_netstack_smoltcp::netcore::Command + Send + 'static,
) {
    if matches!(
        ts_netstack_smoltcp::netcore::try_request_nonblocking(channel, handle, command()),
        Err(ts_netstack_smoltcp::netcore::TryRequestError::Full)
    ) && let Ok(runtime) = tokio::runtime::Handle::try_current()
    {
        // A bounded command queue can be full during a cancellation burst.
        // The legacy request_nonblocking helper reports Full as success.
        // Cleanup must wait for capacity instead of orphaning a live socket.
        // These tasks are bounded by the stack's allocated socket budget; a
        // stopped stack closes the receiver and releases all remaining work.
        let channel = channel.clone();
        runtime.spawn(async move {
            let _ = channel.request(handle, command()).await;
        });
    }
}

pub(crate) struct StackTcpStream {
    listener: Option<TcpListenerHandle>,
    channel: Channel,
    handle: SocketHandle,
    local: SocketAddr,
    read: Option<CommandFuture>,
    write: Option<CommandFuture>,
    shutdown: Option<CommandFuture>,
    buffer: Bytes,
    write_closed: bool,
    performance: Option<Arc<crate::l4::performance::Performance>>,
    write_size: usize,
}

impl StackTcpStream {
    pub(crate) async fn connect(
        channel: Channel,
        local: SocketAddr,
        remote: SocketAddr,
    ) -> Result<Self, ts_netstack_smoltcp::netcore::Error> {
        Self::connect_for_class(channel, local, remote, crate::tcp::FlowClass::Business).await
    }

    pub(crate) async fn connect_for_class(
        channel: Channel,
        local: SocketAddr,
        remote: SocketAddr,
        class: crate::tcp::FlowClass,
    ) -> Result<Self, ts_netstack_smoltcp::netcore::Error> {
        use crate::tcp::FlowClass;
        use tcp::stream::Command;
        let command = match class {
            FlowClass::UdpControl => Command::ConnectControl {
                local_endpoint: local,
                remote_endpoint: remote,
            },
            FlowClass::TunnelCarrier => Command::ConnectCarrier {
                local_endpoint: local,
                remote_endpoint: remote,
            },
            FlowClass::Business | FlowClass::Dns => Command::Connect {
                local_endpoint: local,
                remote_endpoint: remote,
            },
        };
        match channel.request(None, command).await? {
            Response::TcpStream(tcp::stream::Response::Connected { handle }) => Ok(Self {
                listener: None,
                channel,
                handle,
                local,
                read: None,
                write: None,
                shutdown: None,
                buffer: Bytes::new(),
                write_closed: false,
                performance: None,
                write_size: 0,
            }),
            Response::Error(error) => Err(error),
            _ => Err(ts_netstack_smoltcp::netcore::Error::wrong_type()),
        }
    }

    pub(crate) fn observe(&mut self, performance: Arc<crate::l4::performance::Performance>) {
        self.performance = Some(performance);
    }
    fn start_write(&mut self, bytes: Bytes) {
        self.write_size = bytes.len();
        let channel = self.channel.clone();
        let handle = self.handle;
        let performance = self.performance.clone();
        let started = performance.as_ref().and_then(|p| p.command_wait.begin());
        if let Some(p) = &performance {
            p.tcp_write_calls.fetch_add(1, Ordering::Relaxed);
        }
        self.write = Some(Box::pin(async move {
            let result = channel
                .request(Some(handle), tcp::stream::Command::Send { buf: bytes })
                .await;
            if let Some(p) = performance {
                p.command_wait.finish(started);
            }
            result
        }));
    }
    fn poll_sent(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<usize>> {
        let result = std::task::ready!(
            self.write
                .as_mut()
                .expect("write request")
                .as_mut()
                .poll(cx)
        );
        self.write = None;
        match result {
            Ok(Response::TcpStream(tcp::stream::Response::Sent { n })) if n <= self.write_size => {
                if let Some(p) = &self.performance {
                    p.tcp_accepted_bytes.fetch_add(n as u64, Ordering::Relaxed);
                    if n < self.write_size {
                        p.tcp_partial_writes.fetch_add(1, Ordering::Relaxed);
                    }
                }
                Poll::Ready(Ok(n))
            }
            _ => Poll::Ready(Err(io::ErrorKind::ConnectionReset.into())),
        }
    }
}

impl crate::tcp::OwnedTcpWrite for StackTcpStream {
    fn poll_write_owned(&mut self, cx: &mut Context<'_>, bytes: &Bytes) -> Poll<io::Result<usize>> {
        if self.write_closed {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        if bytes.is_empty() {
            return Poll::Ready(Ok(0));
        }
        if self.write.is_none() {
            // Clones only the reference-counted handle, never the payload.
            self.start_write(bytes.slice(..bytes.len().min(COMMAND_CHUNK_SIZE)));
        }
        self.poll_sent(cx)
    }
}

impl crate::tcp::TcpIo for StackTcpStream {
    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.local)
    }
}

impl AsyncRead for StackTcpStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if out.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        if self.buffer.is_empty() {
            if self.read.is_none() {
                let channel = self.channel.clone();
                let handle = self.handle;
                let size = out.remaining().min(COMMAND_CHUNK_SIZE);
                self.read = Some(Box::pin(async move {
                    channel
                        .request(
                            Some(handle),
                            tcp::stream::Command::Recv {
                                max_len: Some(size),
                            },
                        )
                        .await
                }));
            }
            let result =
                std::task::ready!(self.read.as_mut().expect("read request").as_mut().poll(cx));
            self.read = None;
            match result {
                Ok(Response::TcpStream(tcp::stream::Response::Recv { buf })) => self.buffer = buf,
                Ok(Response::TcpStream(tcp::stream::Response::Finished)) => {
                    return Poll::Ready(Ok(()));
                }
                _ => return Poll::Ready(Err(io::ErrorKind::ConnectionReset.into())),
            }
        }
        let n = out.remaining().min(self.buffer.len());
        out.put_slice(&self.buffer[..n]);
        self.buffer.advance(n);
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for StackTcpStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.write_closed {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        if bytes.is_empty() {
            return Poll::Ready(Ok(0));
        }
        if self.write.is_none() {
            let bytes = Bytes::copy_from_slice(&bytes[..bytes.len().min(COMMAND_CHUNK_SIZE)]);
            if let Some(p) = &self.performance {
                p.adapter_copied_bytes
                    .fetch_add(bytes.len() as u64, Ordering::Relaxed);
            }
            self.start_write(bytes);
        }
        self.poll_sent(cx)
    }
    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if self.write_closed {
            return Poll::Ready(Ok(()));
        }
        if self.shutdown.is_none() {
            let channel = self.channel.clone();
            let handle = self.handle;
            self.shutdown = Some(Box::pin(async move {
                channel
                    .request(Some(handle), tcp::stream::Command::ShutdownWrite)
                    .await
            }));
        }
        let result = std::task::ready!(
            self.shutdown
                .as_mut()
                .expect("shutdown request")
                .as_mut()
                .poll(cx)
        );
        self.shutdown = None;
        match result {
            Ok(Response::Ok) => {
                self.write_closed = true;
                Poll::Ready(Ok(()))
            }
            _ => Poll::Ready(Err(io::ErrorKind::ConnectionReset.into())),
        }
    }
}

impl Drop for StackTcpStream {
    fn drop(&mut self) {
        self.read.take();
        self.write.take();
        self.shutdown.take();
        if let Some(handle) = self.listener {
            cleanup(&self.channel, None, move || {
                tcp::listen::Command::Close { handle }.into()
            });
        } else if self.write_closed {
            // FIN was queued. Give up the reader's handle without discarding
            // the pending transmit tail.
            cleanup(&self.channel, Some(self.handle), || {
                tcp::stream::Command::Close.into()
            });
        } else {
            cleanup(&self.channel, Some(self.handle), || {
                tcp::stream::Command::Abort.into()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tcp::OwnedTcpWrite;
    use ts_netstack_smoltcp::netcore::{
        Config, Netstack, NetstackControl, Request, TcpBufferMetrics, TcpBufferPolicy,
        TcpBufferTier, flume, stack_control, try_request_nonblocking,
    };

    #[tokio::test]
    async fn active_close_returns_capacity_without_unrelated_packets() {
        use std::time::Duration;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::time::{sleep, timeout};
        let (config, metrics) =
            crate::netstack::proxy_netstack_config(&usque_core::Profile::default());
        let (client, mut client_pipe) = crate::netstack::bounded_piped(config);
        let (server, mut server_pipe) = crate::netstack::bounded_piped(Config::default());
        let client_control = client.command_channel();
        let server_control = server.command_channel();
        let _client_task = tokio_util::task::AbortOnDropHandle::new(client.spawn_tokio());
        let _server_task = tokio_util::task::AbortOnDropHandle::new(server.spawn_tokio());
        client_control
            .set_ips(["10.0.0.1".parse().unwrap()])
            .await
            .unwrap();
        server_control
            .set_ips(["10.0.0.2".parse().unwrap()])
            .await
            .unwrap();
        let _pump = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            loop {
                tokio::select! {
                   Some(p) = client_pipe.rx.recv_async() => server_pipe.tx.send_owned_async(p).await,
                   Some(p) = server_pipe.rx.recv_async() => client_pipe.tx.send_owned_async(p).await,
                   else => break,
                }
            }
        }));

        // Keep the command channel and server-side listener alive through the FIN exchange.
        let wait = Duration::from_secs(5);
        let local: SocketAddr = "10.0.0.1:49120".parse().unwrap();
        let remote: SocketAddr = "10.0.0.2:41120".parse().unwrap();
        let listener = OnceListener::bind(server_control.clone(), remote)
            .await
            .unwrap();
        let endpoints = timeout(wait, async {
            let (outbound, inbound) = tokio::join!(
                StackTcpStream::connect(client_control.clone(), local, remote),
                listener.accept(local)
            );
            let (mut from, mut to) = (outbound.unwrap(), inbound.unwrap());
            from.write_all(b"request").await.unwrap();
            from.shutdown().await.unwrap();
            let mut request = Vec::new();
            to.read_to_end(&mut request).await.unwrap();
            assert_eq!(request, b"request");
            // The local write half has finished, but the reverse path still works.
            to.write_all(b"response").await.unwrap();
            to.shutdown().await.unwrap();
            let mut response = Vec::new();
            from.read_to_end(&mut response).await.unwrap();
            assert_eq!(response, b"response");
            (from, to)
        })
        .await
        .unwrap();
        // Let both FINs be acknowledged. Closing the listener too early
        // can reset the peer, bypassing the TIME_WAIT timer under test.
        sleep(Duration::from_millis(150)).await;
        assert!(metrics.snapshot().total_bytes > 0);
        assert_eq!(
            metrics.snapshot().pending_closes,
            0,
            "reader still owns the socket"
        );
        drop(endpoints);
        sleep(Duration::from_secs(1)).await;
        assert!(
            metrics.snapshot().total_bytes > 0,
            "the socket must enter TIME_WAIT"
        );
        assert_eq!(metrics.snapshot().pending_closes, 1);
        // Only read the counters. A command or an extra packet can mask the bug.
        timeout(Duration::from_secs(16), async {
            while metrics.snapshot().total_bytes != 0 || metrics.snapshot().pending_closes != 0 {
                sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("TIME_WAIT expired without releasing TCP buffers");
    }

    #[tokio::test]
    async fn connected_tcp_loser_releases_buffers_after_a_full_command_queue() {
        use std::time::Duration;
        let (mut config, metrics) =
            crate::netstack::direct_netstack_config(&usque_core::Profile::default());
        config.command_channel_capacity = Some(1);
        let (client, mut client_pipe) = crate::netstack::bounded_piped(config);
        let (server, mut server_pipe) = crate::netstack::bounded_piped(Config::default());
        let client_channel = client.command_channel();
        let server_channel = server.command_channel();
        let _client = tokio_util::task::AbortOnDropHandle::new(client.spawn_tokio());
        let _server = tokio_util::task::AbortOnDropHandle::new(server.spawn_tokio());
        client_channel
            .set_ips(["10.0.0.1".parse().unwrap()])
            .await
            .unwrap();
        server_channel
            .set_ips(["10.0.0.2".parse().unwrap()])
            .await
            .unwrap();
        let stop_forwarding = tokio_util::sync::CancellationToken::new();
        let paused = stop_forwarding.clone();
        let _pump = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = paused.cancelled() => std::future::pending::<()>().await,
                    Some(packet) = client_pipe.rx.recv_async() => { server_pipe.tx.send_owned_async(packet).await; },
                    Some(packet) = server_pipe.rx.recv_async() => { client_pipe.tx.send_owned_async(packet).await; },
                    else => break,
                }
            }
        }));
        let local: SocketAddr = "10.0.0.1:40001".parse().unwrap();
        let remote: SocketAddr = "10.0.0.2:53".parse().unwrap();
        let listener = OnceListener::bind(server_channel, remote).await.unwrap();
        let (stream, accepted) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(
                StackTcpStream::connect(client_channel.clone(), local, remote),
                listener.accept(local)
            )
        })
        .await
        .unwrap();
        let stream = stream.unwrap();
        let _accepted = accepted.unwrap();
        assert!(metrics.snapshot().total_bytes > 0);
        stop_forwarding.cancel(); // Keep device owners alive, but stop all TCP I/O.
        try_request_nonblocking(
            &client_channel,
            None,
            stack_control::Command::SetIps {
                new_ips: vec![local.ip()],
            },
        )
        .unwrap();
        // This current-thread test has not yielded: the command queue is full
        // at precisely the point a cancelled DNS candidate drops its owner.
        drop(stream);
        tokio::time::timeout(Duration::from_secs(1), async {
            while metrics.snapshot().total_bytes != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("cancelled TCP candidate must release its allocation");
    }

    #[tokio::test]
    async fn graceful_tcp_drop_preserves_buffered_tail_and_fin() {
        use std::time::Duration;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut config, metrics) =
            crate::netstack::direct_netstack_config(&usque_core::Profile::default());
        config.command_channel_capacity = Some(1);
        let (client, mut client_pipe) = crate::netstack::bounded_piped(config);
        let (server, mut server_pipe) = crate::netstack::bounded_piped(Config::default());
        let client_channel = client.command_channel();
        let server_channel = server.command_channel();
        let _client = tokio_util::task::AbortOnDropHandle::new(client.spawn_tokio());
        let _server = tokio_util::task::AbortOnDropHandle::new(server.spawn_tokio());
        client_channel
            .set_ips(["10.0.0.1".parse().unwrap()])
            .await
            .unwrap();
        server_channel
            .set_ips(["10.0.0.2".parse().unwrap()])
            .await
            .unwrap();
        let paused = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let resume = Arc::new(tokio::sync::Notify::new());
        let pump_paused = paused.clone();
        let pump_resume = resume.clone();
        let _pump = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            loop {
                while pump_paused.load(Ordering::SeqCst) {
                    pump_resume.notified().await;
                }
                tokio::select! {
                    Some(packet) = client_pipe.rx.recv_async() => { server_pipe.tx.send_owned_async(packet).await; },
                    Some(packet) = server_pipe.rx.recv_async() => { client_pipe.tx.send_owned_async(packet).await; },
                    else => break,
                }
            }
        }));
        let local: SocketAddr = "10.0.0.1:40001".parse().unwrap();
        let remote: SocketAddr = "10.0.0.2:53".parse().unwrap();
        let listener = OnceListener::bind(server_channel, remote).await.unwrap();
        let (stream, accepted) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(
                StackTcpStream::connect(client_channel.clone(), local, remote),
                listener.accept(local)
            )
        })
        .await
        .unwrap();
        let mut stream = stream.unwrap();
        let mut accepted = accepted.unwrap();
        paused.store(true, Ordering::SeqCst);
        let expected = vec![0x5a; 32 * 1024];
        stream.write_all(&expected).await.unwrap();
        stream.shutdown().await.unwrap();
        drop(stream);
        // Let queued cleanup run while transmission is paused: an Abort here
        // discards the buffered tail before the peer is allowed to receive it.
        tokio::task::yield_now().await;
        paused.store(false, Ordering::SeqCst);
        resume.notify_one();
        let mut received = Vec::new();
        tokio::time::timeout(Duration::from_secs(3), accepted.read_to_end(&mut received))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(received, expected);
        accepted.shutdown().await.unwrap();
        assert!(metrics.snapshot().total_bytes > 0);
    }

    #[tokio::test]
    async fn mismatched_accepted_peer_reclaims_the_one_shot_socket() {
        use std::time::Duration;
        use ts_netstack_smoltcp::CreateSocket;
        let (config, metrics) =
            crate::netstack::direct_netstack_config(&usque_core::Profile::default());
        let (server, mut server_pipe) = crate::netstack::bounded_piped(config);
        let (client, mut client_pipe) = crate::netstack::bounded_piped(Config::default());
        let server_channel = server.command_channel();
        let client_channel = client.command_channel();
        let _server = tokio_util::task::AbortOnDropHandle::new(server.spawn_tokio());
        let _client = tokio_util::task::AbortOnDropHandle::new(client.spawn_tokio());
        server_channel
            .set_ips(["10.0.0.2".parse().unwrap()])
            .await
            .unwrap();
        client_channel
            .set_ips(["10.0.0.1".parse().unwrap()])
            .await
            .unwrap();
        let _pump = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            loop {
                tokio::select! {
                    packet = server_pipe.rx.recv_async() => {
                        let Some(packet) = packet else { break; };
                        client_pipe.tx.send_async(&packet).await;
                    }
                    packet = client_pipe.rx.recv_async() => {
                        let Some(packet) = packet else { break; };
                        server_pipe.tx.send_async(&packet).await;
                    }
                }
            }
        }));
        let local: SocketAddr = "10.0.0.2:443".parse().unwrap();
        let listener = OnceListener::bind(server_channel, local).await.unwrap();
        let (_, accepted) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(
                client_channel.tcp_connect("10.0.0.1:50000".parse().unwrap(), local),
                listener.accept("10.0.0.1:50001".parse().unwrap()),
            )
        })
        .await
        .unwrap();
        assert!(accepted.is_err());
        tokio::time::timeout(Duration::from_secs(1), async {
            while metrics.snapshot().total_bytes != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("mismatched accepted owner must be released");
    }

    #[tokio::test]
    async fn owned_partial_commands_retain_allocation_and_remove_repeated_adapter_copies() {
        for owned in [false, true] {
            let metrics = Arc::new(crate::l4::performance::Performance::default());
            let mut stack = Netstack::new(
                Config::default(),
                ts_netstack_smoltcp::netcore::smoltcp::time::Instant::from_millis(0),
            );
            let local: SocketAddr = "127.0.0.1:40001".parse().unwrap();
            let (resp, reply) = flume::bounded(1);
            stack.process_one_cmd(Request {
                handle: None,
                command: tcp::listen::Command::ListenOnce {
                    local_endpoint: local,
                }
                .into(),
                resp,
                complete_if_channel_dropped: false,
            });
            let Response::TcpListen(tcp::listen::Response::Listening { handle: listener }) =
                reply.recv().unwrap()
            else {
                panic!("listener");
            };
            let mut sockets = ts_netstack_smoltcp::netcore::smoltcp::iface::SocketSet::new(vec![]);
            let handle =
                sockets.add(
                    ts_netstack_smoltcp::netcore::smoltcp::socket::tcp::Socket::new(
                        ts_netstack_smoltcp::netcore::smoltcp::socket::tcp::SocketBuffer::new(
                            vec![0u8; 1],
                        ),
                        ts_netstack_smoltcp::netcore::smoltcp::socket::tcp::SocketBuffer::new(
                            vec![0u8; 1],
                        ),
                    ),
                );
            let (tx, rx) = flume::bounded::<Request>(1);
            let mut stream = StackTcpStream {
                listener: Some(listener),
                handle,
                local,
                channel: tx.downgrade(),
                read: None,
                write: None,
                shutdown: None,
                buffer: Bytes::new(),
                write_closed: false,
                performance: Some(metrics.clone()),
                write_size: 0,
            };
            let original = Bytes::from((0..32768).map(|i| i as u8).collect::<Vec<_>>());
            let pointer = original.as_ptr() as usize;
            let server = tokio::spawn(async move {
                let mut output = Vec::new();
                while output.len() < 32768 {
                    let request = rx.recv_async().await.unwrap();
                    let ts_netstack_smoltcp::netcore::Command::TcpStream(
                        tcp::stream::Command::Send { buf },
                    ) = request.command
                    else {
                        panic!("send command");
                    };
                    if owned {
                        assert_eq!(buf.as_ptr() as usize, pointer + output.len());
                    }
                    let n = buf.len().min(1024);
                    output.extend_from_slice(&buf[..n]);
                    request
                        .resp
                        .send(Response::TcpStream(tcp::stream::Response::Sent { n }))
                        .unwrap();
                }
                output
            });
            let mut remaining = original.clone();
            while !remaining.is_empty() {
                let n = std::future::poll_fn(|cx| {
                    if owned {
                        stream.poll_write_owned(cx, &remaining)
                    } else {
                        Pin::new(&mut stream).poll_write(cx, &remaining)
                    }
                })
                .await
                .unwrap();
                remaining.advance(n);
            }
            assert_eq!(server.await.unwrap(), original);
            let p = metrics.sample();
            assert_eq!(p.tcp_accepted_bytes, 32768);
            assert_eq!((p.tcp_write_calls, p.tcp_partial_writes), (32, 31));
            assert_eq!(
                p.adapter_copied_bytes,
                if owned {
                    0
                } else {
                    1024 * (1..=32).sum::<u64>()
                }
            );
        }
    }

    #[tokio::test]
    async fn full_command_queue_cleanup_releases_listener_without_network_progress() {
        let metrics = TcpBufferMetrics::default();
        let config = Config {
            command_channel_capacity: Some(1),
            tcp_buffer_metrics: Some(metrics.clone()),
            tcp_buffer_policy: Some(TcpBufferPolicy {
                preferred: TcpBufferTier {
                    receive: 16384,
                    transmit: 16384,
                },
                fallback: TcpBufferTier {
                    receive: 16384,
                    transmit: 16384,
                },
                preferred_budget: 32768,
                total_budget: 32768,
            }),
            ..Config::default()
        };
        let mut stack = Netstack::new(
            config,
            ts_netstack_smoltcp::netcore::smoltcp::time::Instant::from_millis(0),
        );
        let channel = stack.command_channel();
        for port in [40001, 40002] {
            let local = SocketAddr::from(([127, 0, 0, 1], port));
            let (resp, result) = flume::bounded(1);
            stack.process_one_cmd(Request {
                handle: None,
                command: tcp::listen::Command::ListenOnce {
                    local_endpoint: local,
                }
                .into(),
                resp,
                complete_if_channel_dropped: false,
            });
            let Response::TcpListen(tcp::listen::Response::Listening { handle }) =
                result.try_recv().unwrap()
            else {
                panic!("listener must fit after previous cleanup");
            };
            assert_eq!(metrics.snapshot().total_bytes, 32768);
            try_request_nonblocking(
                &channel,
                None,
                stack_control::Command::SetIps { new_ips: vec![] },
            )
            .unwrap();
            drop(OnceListener {
                channel: channel.clone(),
                handle,
                local,
                transferred: false,
            });
            tokio::task::yield_now().await;
            assert_eq!(metrics.snapshot().total_bytes, 32768);
            tokio::time::timeout(std::time::Duration::from_secs(1), async {
                while metrics.snapshot().total_bytes != 0 {
                    stack.process_cmds();
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("cleanup must retry a full command queue and reclaim without I/O");
        }
    }

    #[tokio::test]
    async fn bind_reports_an_exhausted_tcp_buffer_budget_as_out_of_memory() {
        use std::time::Duration;
        let metrics = TcpBufferMetrics::default();
        let tier = TcpBufferTier {
            receive: 16384,
            transmit: 16384,
        };
        let config = Config {
            tcp_buffer_metrics: Some(metrics.clone()),
            tcp_buffer_policy: Some(TcpBufferPolicy {
                preferred: tier,
                fallback: tier,
                preferred_budget: 32768,
                total_budget: 32768,
            }),
            ..Config::default()
        };
        let (stack, _pipe) = crate::netstack::bounded_piped(config);
        let channel = stack.command_channel();
        let _stack = tokio_util::task::AbortOnDropHandle::new(stack.spawn_tokio());
        let first: SocketAddr = "127.0.0.1:40001".parse().unwrap();
        let second: SocketAddr = "127.0.0.1:40002".parse().unwrap();

        let held = OnceListener::bind(channel.clone(), first).await.unwrap();
        let error = OnceListener::bind(channel.clone(), second)
            .await
            .err()
            .expect("a second socket cannot fit in the budget");
        assert_eq!(error.kind(), io::ErrorKind::OutOfMemory);
        // The refusal neither disturbs the admitted listener nor leaks bytes.
        assert_eq!(metrics.snapshot().total_bytes, 32768);
        assert_eq!(metrics.snapshot().rejected_sockets, 1);

        drop(held);
        let reclaimed = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                match OnceListener::bind(channel.clone(), second).await {
                    Ok(listener) => break listener,
                    Err(error) => {
                        assert_eq!(error.kind(), io::ErrorKind::OutOfMemory);
                        tokio::task::yield_now().await;
                    }
                }
            }
        })
        .await
        .expect("closing the held listener must return its buffers");
        drop(reclaimed);
    }
}
