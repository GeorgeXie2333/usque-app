//! The Agent authenticates the Engine. Before disclosing a path, check the
//! other direction as well. Every application socket must use the same live
//! service process as the pipe that returned this operation's private ring.

use super::*;
use agent_v1::application_ingress_request::Action;
use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;

fn server_pid(pipe: &NamedPipeClient) -> Result<u32, WindowsVpnError> {
    let mut pid = 0;
    // SAFETY: pipe owns this live handle and pid is writable for the call.
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0 || pid == 0 {
        return Err(WindowsVpnError::ApplicationIngress);
    }
    Ok(pid)
}

#[derive(Clone, Copy)]
pub(super) struct Scope {
    pub(super) service: u32,
    pub(super) id: Uuid,
    pub(super) session: Uuid,
    pub(super) image_count: usize,
    pub(super) operation: Uuid,
    pub(super) agent_generation: u64,
}

impl Scope {
    pub(super) fn labels(&self) -> Result<SourceLabels, WindowsVpnError> {
        SourceLabels::new(self.id, self.image_count).ok_or(WindowsVpnError::ApplicationIngress)
    }

    pub(super) fn validate(
        &self,
        reply: &agent_v1::ApplicationIngress,
        published: bool,
    ) -> Result<(), WindowsVpnError> {
        if self.service == 0
            || self.agent_generation == 0
            || self.operation.is_nil()
            || self.session.is_nil()
            || self.labels().is_err()
            || usize::try_from(reply.image_count).ok() != Some(self.image_count)
            || self.id == self.operation
            || self.id == self.session
            || self.operation == self.session
            || reply.ingress_id != self.id.to_string()
            || reply.session_id != self.session.to_string()
            || reply.operation_id != self.operation.to_string()
            || reply.network_generation != self.agent_generation
            || reply.published != published
            || reply.packet_session.is_some() == published
        {
            return Err(WindowsVpnError::ApplicationIngress);
        }
        Ok(())
    }
}

pub(super) struct Lease {
    agent: WindowsAgentClient,
    pub(super) pipe: NamedPipeClient,
    pub(super) scope: Scope,
}

async fn exchange(
    agent: &WindowsAgentClient,
    pipe: &mut NamedPipeClient,
    action: Action,
) -> Result<agent_response::Payload, WindowsVpnError> {
    timeout(
        AGENT_RPC_TIMEOUT,
        agent.exchange(
            pipe,
            agent_request::Payload::ApplicationIngress(agent_v1::ApplicationIngressRequest {
                action: Some(action),
            }),
        ),
    )
    .await
    .map_err(|_| WindowsVpnError::RpcTimeout)?
}

impl Lease {
    pub(super) async fn prepare(
        protector: &WindowsVpnSocketProtector,
        profile: &Profile,
        grant: &agent_v1::DeviceLease,
        agent_generation: u64,
        images: ReviewedApps,
    ) -> Result<(Self, Arc<PacketSessionMapping>), WindowsVpnError> {
        let agent = &protector.agent;
        let operation = protector.operation_id;
        let state = agent.get_state().await?;
        if state.phase != agent_v1::AgentPhase::Active as i32
            || state.journal_generation == 0
            || agent_generation == 0
            || state.operation_id != operation.to_string()
            || state.profile_id != profile.id.to_string()
            || !state.kill_switch_active
            || state.system_proxy_active
            || !state.packet_session_active
            || !state
                .device
                .is_some_and(|d| d.lease_attached && d.device_generation != 0)
            || operation.is_nil()
            || grant.lease_generation == 0
            || grant.lease_id.is_empty()
        {
            return Err(WindowsVpnError::ApplicationIngress);
        }
        let mut pipe = agent.open_pipe().await?;
        let service = server_pid(&pipe)?;
        let scm = agent.service_controller.status().await?;
        if scm.state != SERVICE_RUNNING || scm.process_id != service {
            return Err(WindowsVpnError::ApplicationIngress);
        }
        let image_count = images.direct.len();
        let request = agent_v1::PrepareApplicationIngressRequest {
            operation_id: operation.to_string(),
            expected_journal_generation: state.journal_generation,
            device_lease_id: grant.lease_id.clone(),
            device_lease_generation: grant.lease_generation,
            expected_network_generation: agent_generation,
            image_paths: images.direct,
            protected_image_paths: images.protected,
        };
        let agent_response::Payload::ApplicationIngress(mut reply) =
            exchange(agent, &mut pipe, Action::Prepare(request)).await?
        else {
            return Err(WindowsVpnError::ApplicationIngress);
        };
        let parse = |s: &str| Uuid::parse_str(s).map_err(|_| WindowsVpnError::ApplicationIngress);
        let scope = Scope {
            service,
            id: parse(&reply.ingress_id)?,
            image_count,
            session: parse(&reply.session_id)?,
            operation,
            agent_generation,
        };
        scope.validate(&reply, false)?;
        let handles = reply
            .packet_session
            .take()
            .ok_or(WindowsVpnError::ApplicationIngress)?;
        let mapping = Arc::new(PacketSessionMapping::attach(handles)?);
        Ok((
            Self {
                agent: agent.clone(),
                pipe,
                scope,
            },
            mapping,
        ))
    }

    pub(super) async fn publish(&mut self) -> Result<(), WindowsVpnError> {
        let action = Action::Publish(self.scope.id.to_string());
        let agent_response::Payload::ApplicationIngress(reply) =
            exchange(&self.agent, &mut self.pipe, action).await?
        else {
            return Err(WindowsVpnError::ApplicationIngress);
        };
        self.scope.validate(&reply, true)
    }

    pub(super) async fn retire(mut self) -> Result<(), WindowsVpnError> {
        let action = Action::Release(self.scope.id.to_string());
        match exchange(&self.agent, &mut self.pipe, action).await? {
            agent_response::Payload::Empty(_) => Ok(()),
            _ => Err(WindowsVpnError::ApplicationIngress),
        }
    }
}

pub(super) struct Protector {
    pub(super) inner: Arc<WindowsVpnSocketProtector>,
    pub(super) scope: Scope,
    pub(super) lifetime: CancellationToken,
    pub(super) healthy: Health,
}

#[async_trait]
impl SocketProtector for Protector {
    fn protect(&self, _socket: SocketHandle) -> Result<(), String> {
        Err("an application socket requires an exact target lease".into())
    }

    fn subscribe_physical_network(&self) -> Option<watch::Receiver<PhysicalNetworkSnapshot>> {
        self.inner.subscribe_physical_network()
    }

    fn network_generation(&self) -> Option<u64> {
        self.inner.network_generation()
    }

    fn endpoint_family_available(&self, endpoint: SocketAddr) -> Option<bool> {
        self.inner.endpoint_family_available(endpoint)
    }

    fn tun_direct_available(&self) -> bool {
        !self.lifetime.is_cancelled() && self.inner.tun_direct_available() && (self.healthy)()
    }

    // The default Direct path calls protect_for_target and only tags the
    // lease afterwards. Require the exact original generation at issuance.
    async fn authorize_created_socket(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        purpose: usque_transport::PhysicalSocketPurpose,
        expected_generation: u64,
    ) -> Result<DirectEgressLease, String> {
        if !matches!(purpose, usque_transport::PhysicalSocketPurpose::Direct) {
            return Err("unsupported application socket purpose".to_owned());
        }
        let stale = || STALE_GENERATION_REASON.to_owned();
        let agent_generation = self.scope.agent_generation;
        if !usque_platform::app_ingress::eligible_target(remote) || !self.tun_direct_available() {
            return Err(stale());
        }
        self.inner
            .verify_generation(expected_generation, agent_generation)?;
        let request =
            agent_request::Payload::ApplicationEgress(agent_v1::ApplicationEgressRequest {
                ingress_id: self.scope.id.to_string(),
                target: Some(AcquireDirectEgressRequest {
                    operation_id: self.scope.operation.to_string(),
                    remote_endpoint: remote.to_string(),
                    protocol: u32::from(protocol.iana_number()),
                    expected_generation: agent_generation,
                    purpose: agent_v1::DirectEgressPurpose::Unspecified as i32,
                    tunnel_local_endpoint: String::new(),
                }),
            });
        let agent = &self.inner.agent;
        let mut pipe = agent.open_pipe().await.map_err(|_| stale())?;
        if server_pid(&pipe).ok() != Some(self.scope.service) || !self.tun_direct_available() {
            return Err(stale());
        }
        let response = timeout(AGENT_RPC_TIMEOUT, agent.exchange(&mut pipe, request))
            .await
            .map_err(|_| stale())?
            .map_err(|_| stale())?;
        let lease =
            WindowsAgentClient::validate_egress(response, remote, protocol, agent_generation)
                .map_err(|_| stale())?;
        self.inner
            .verify_generation(expected_generation, agent_generation)?;
        bind_socket_to_interface(socket, remote, lease.interface_index)?;
        let permit = self
            .inner
            .finish_direct_egress(
                pipe,
                DirectEgressReadback {
                    lease: &lease,
                    remote,
                    expected_generation,
                    agent_generation,
                    purpose: agent_v1::DirectEgressPurpose::Unspecified,
                },
            )
            .await?;
        if !self.tun_direct_available() {
            return Err(stale());
        }
        Ok(permit)
    }
}
