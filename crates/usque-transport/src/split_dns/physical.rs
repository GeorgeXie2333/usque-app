//! Physical-system DNS only. A question owns a single absolute deadline,
//! including time spent in a platform's socket admission queue.
use super::{
    DNS_TIMEOUT, DirectDnsError, DirectDnsQueryContext, GeoDirectPolicy, MAX_UDP_MESSAGE,
    QueryTransport, SocketProtector, exchange_tcp, parse_query, response_is_truncated,
    validate_resolver_response, validate_response,
};
use crate::direct_diagnostics::LogLimit;
use crate::socket::{LeasedIo, PhysicalSocketPurpose, connected_peer_matches, send_udp_to};
use std::net::SocketAddr;
use std::sync::{LazyLock, Mutex};
use tokio::net::UdpSocket;
use tokio::time::{Instant, timeout_at};

#[derive(Clone, Copy, Debug)]
enum Stage {
    UdpSocket,
    UdpSend,
    UdpReceive,
    TcpSocket,
    TcpConnect,
    TcpExchange,
    Validate,
}

impl Stage {
    fn failure(self, error: DirectDnsError, index: usize, start: Instant) {
        // Bound repetition independently for each stage. A dead server must
        // not hide a subsequent failure during socket preparation.
        const STAGES: usize = Stage::Validate as usize + 1;
        static LIMITS: LazyLock<Mutex<[LogLimit; STAGES]>> =
            LazyLock::new(|| Mutex::new([LogLimit::default(); STAGES]));
        let admitted = LIMITS.lock().unwrap_or_else(|e| e.into_inner())[self as usize]
            .admit(std::time::Instant::now());
        if let Some(suppressed_count) = admitted {
            tracing::debug!(
                dns_stage = ?self, reason_code = %error, attempt = index + 1,
                elapsed_ms = start.elapsed().as_millis() as u64, suppressed_count,
                "Physical DNS attempt failed"
            );
        }
    }
}

pub(crate) async fn physical_wire_query(
    protector: &dyn SocketProtector,
    wire: &[u8],
    context: DirectDnsQueryContext,
) -> Result<Vec<u8>, DirectDnsError> {
    query(protector, wire, QueryTransport::Udp, context, None).await
}

pub(super) async fn query(
    protector: &dyn SocketProtector,
    wire: &[u8],
    transport: QueryTransport,
    context: DirectDnsQueryContext,
    policy: Option<&GeoDirectPolicy>,
) -> Result<Vec<u8>, DirectDnsError> {
    let parsed = parse_query(wire).map_err(|_| DirectDnsError::InvalidQuery)?;
    let servers = protector.physical_dns_servers();
    let mut last = DirectDnsError::QueryFailed;
    for (index, &server) in servers.iter().enumerate() {
        let now = Instant::now();
        let remaining = context.deadline.saturating_duration_since(now);
        // A silent first server cannot spend the response time of the rest.
        // Fast failures donate their unused time to the remaining servers.
        let deadline = now + remaining / (servers.len() - index) as u32;
        let attempt = Attempt {
            protector,
            policy,
            server,
            context: DirectDnsQueryContext {
                deadline,
                ..context
            },
        };
        attempt.check()?;
        let mut stage = Stage::Validate;
        let result = timeout_at(deadline, async {
            let response = match transport {
                QueryTransport::Udp => {
                    let udp = attempt.udp(wire, &mut stage).await?;
                    stage = Stage::Validate;
                    validate_response(&parsed, &udp)
                        .map_err(|_| DirectDnsError::InvalidResponse)?;
                    if response_is_truncated(&udp) {
                        attempt.check()?;
                        attempt.tcp(wire, &mut stage).await?
                    } else {
                        udp
                    }
                }
                QueryTransport::Tcp => attempt.tcp(wire, &mut stage).await?,
            };
            stage = Stage::Validate;
            validate_resolver_response(wire, &response)
                .map_err(|_| DirectDnsError::InvalidResponse)?;
            Ok(response)
        })
        .await
        .unwrap_or(Err(DirectDnsError::Timeout));
        let result = attempt.check_generation().and(result);
        last = match result {
            Ok(response) if Instant::now() < deadline => return Ok(response),
            Ok(_) => DirectDnsError::Timeout,
            Err(error) => error,
        };
        stage.failure(last, index, now);
        if matches!(
            last,
            DirectDnsError::NetworkChanged | DirectDnsError::Cancelled
        ) {
            return Err(last);
        }
    }
    Err(last)
}

struct Attempt<'a> {
    protector: &'a dyn SocketProtector,
    policy: Option<&'a GeoDirectPolicy>,
    server: SocketAddr,
    context: DirectDnsQueryContext,
}

impl Attempt<'_> {
    fn check_generation(&self) -> Result<(), DirectDnsError> {
        if self.protector.network_generation().unwrap_or_default()
            != self.context.network_generation
        {
            return Err(DirectDnsError::NetworkChanged);
        }
        if self
            .policy
            .is_some_and(|p| !p.routing_is_current(p.routing_revision()))
        {
            return Err(DirectDnsError::Cancelled);
        }
        Ok(())
    }

    fn check(&self) -> Result<(), DirectDnsError> {
        self.check_generation()?;
        if Instant::now() >= self.context.deadline {
            return Err(DirectDnsError::Timeout);
        }
        Ok(())
    }

    async fn udp(&self, wire: &[u8], stage: &mut Stage) -> Result<Vec<u8>, DirectDnsError> {
        *stage = Stage::UdpSocket;
        let (socket, _lease) = self
            .protector
            .prepare_udp(
                self.server,
                PhysicalSocketPurpose::Direct,
                self.context.network_generation,
            )
            .await
            .map_err(|_| DirectDnsError::SocketProtectFailed)?;
        let socket =
            UdpSocket::from_std(socket).map_err(|_| DirectDnsError::SocketProtectFailed)?;
        self.check()?;
        *stage = Stage::UdpSend;
        let sent = send_udp_to(&socket, wire, self.server)
            .await
            .map_err(|_| DirectDnsError::QueryFailed)?;
        if sent != wire.len() {
            return Err(DirectDnsError::QueryFailed);
        }
        *stage = Stage::UdpReceive;
        let mut response = vec![0; MAX_UDP_MESSAGE];
        let (n, peer) = socket
            .recv_from(&mut response)
            .await
            .map_err(|_| DirectDnsError::QueryFailed)?;
        if !connected_peer_matches(peer, self.server) {
            return Err(DirectDnsError::InvalidResponse);
        }
        response.truncate(n);
        Ok(response)
    }

    async fn tcp(&self, wire: &[u8], stage: &mut Stage) -> Result<Vec<u8>, DirectDnsError> {
        *stage = Stage::TcpSocket;
        let (socket, lease) = self
            .protector
            .prepare_tcp(
                self.server,
                PhysicalSocketPurpose::Direct,
                self.context.network_generation,
            )
            .await
            .map_err(|_| DirectDnsError::SocketProtectFailed)?;
        self.check()?;
        *stage = Stage::TcpConnect;
        let stream = socket
            .connect(self.server)
            .await
            .map_err(|_| DirectDnsError::ConnectFailed)?;
        self.check()?;
        *stage = Stage::TcpExchange;
        exchange_tcp(LeasedIo::new(stream, lease), wire)
            .await
            .map_err(|_| DirectDnsError::QueryFailed)
    }
}

/// An application-chosen UDP destination is a single exchange, not a resolver pool.
pub(crate) async fn direct_udp(
    protector: &dyn SocketProtector,
    server: SocketAddr,
    wire: &[u8],
) -> Result<Vec<u8>, String> {
    let context = DirectDnsQueryContext {
        network_generation: protector.network_generation().unwrap_or_default(),
        deadline: Instant::now() + DNS_TIMEOUT,
    };
    let attempt = Attempt {
        protector,
        policy: None,
        server,
        context,
    };
    timeout_at(context.deadline, attempt.udp(wire, &mut Stage::UdpSocket))
        .await
        .unwrap_or(Err(DirectDnsError::Timeout))
        .map_err(|error| error.to_string())
}
