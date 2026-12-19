//! A fresh, authenticated pipe owns one ingress. The first request carries
//! image paths and is handled outside the ordinary replay cache. Follow-ups
//! can only publish or retire that same ingress, never issue a socket permit.

use super::*;
use crate::{
    coordinator::{DeviceLeaseKey, application::Offer},
    journal::{ApplicationIngress, IngressState},
    windows::{
        application::Approval,
        auth::AuthenticatedProcess,
        wfp::connection_policy::{self, PreflightError},
    },
};
use agent_v1::application_ingress_request::Action;

#[cfg(test)]
mod tests;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(12);
const HEALTH_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Clone)]
pub(in crate::windows) struct Revoker(Arc<Mutex<DirectEgressRegistry>>);

impl Revoker {
    pub(in crate::windows) async fn close(&self, id: Uuid) {
        self.0
            .lock()
            .await
            .entries
            .retain(|key, _| key.purpose != EgressPurpose::Application(id));
    }
}

pub(super) fn egress_request(
    payload: agent_request::Payload,
) -> Result<(agent_v1::AcquireDirectEgressRequest, EgressPurpose), ServiceError> {
    match payload {
        agent_request::Payload::AcquireDirectEgress(target) => {
            let purpose = EgressPurpose::from_proto(target.purpose, &target.tunnel_local_endpoint)?;
            Ok((target, purpose))
        }
        agent_request::Payload::ApplicationEgress(request) => {
            let id = parse_operation_id(&request.ingress_id)?;
            let target = request.target.ok_or(ServiceError::DirectEgressTarget)?;
            if target.purpose != 0
                || !target.tunnel_local_endpoint.is_empty()
                || target.expected_generation == 0
                || id.is_nil()
            {
                return Err(ServiceError::DirectEgressTarget);
            }
            Ok((target, EgressPurpose::Application(id)))
        }
        _ => Err(ServiceError::DirectEgressTarget),
    }
}

pub(super) fn authorized(journal: &RecoveryJournal, id: Uuid, generation: u64) -> bool {
    journal.phase == RecoveryPhase::Active
        && !journal.replacement_pending()
        && journal.application_ingress.is_some_and(|record| {
            record.id == id
                && record.network_generation == generation
                && record.state == IngressState::Published
                && record.validate(journal).is_ok()
        })
}

fn action(request: AgentRequest) -> Result<(String, Action), ServiceError> {
    validate_request_envelope(&request)?;
    let Some(agent_request::Payload::ApplicationIngress(request_body)) = request.payload else {
        return Err(ServiceError::ApplicationUnavailable);
    };
    Ok((
        request.request_id,
        request_body.action.ok_or(ServiceError::MissingPayload)?,
    ))
}

fn response(
    request_id: String,
    record: ApplicationIngress,
    handles: Option<crate::coordinator::PacketSessionHandles>,
) -> AgentResponse {
    let packet_session = handles.map(|h| agent_v1::PacketSessionHandles {
        mapping_handle: h.mapping_handle,
        engine_to_agent_event_handle: h.engine_to_agent_event_handle,
        agent_to_engine_event_handle: h.agent_to_engine_event_handle,
        shutdown_event_handle: h.shutdown_event_handle,
        ring_capacity: h.ring_capacity,
        layout_version: h.layout_version,
    });
    AgentResponse {
        request_id,
        error: None,
        payload: Some(agent_response::Payload::ApplicationIngress(
            agent_v1::ApplicationIngress {
                ingress_id: record.id.to_string(),
                operation_id: record.operation_id.to_string(),
                session_id: record.session_id.to_string(),
                network_generation: record.network_generation,
                packet_session,
                published: record.state == IngressState::Published,
                image_count: u32::from(record.image_count),
            },
        )),
    }
}

async fn send(pipe: &mut NamedPipeServer, reply: AgentResponse) -> Result<(), ServerError> {
    let bytes = encode_frame(&reply)?;
    tokio::time::timeout(HANDSHAKE_TIMEOUT, pipe.write_all(&bytes))
        .await
        .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??;
    Ok(())
}

async fn read(pipe: &mut NamedPipeServer) -> Result<(String, Action), ServerError> {
    let len = pipe.read_u32().await? as usize;
    // No selection is ever accepted on subsequent frames.
    if len > 1024 {
        return Err(ServerError::FrameTooLarge(len));
    }
    let mut bytes = Vec::with_capacity(4 + len);
    bytes.extend_from_slice(&(len as u32).to_be_bytes());
    bytes.resize(4 + len, 0);
    pipe.read_exact(&mut bytes[4..]).await?;
    action(decode_frame(bytes.into())?).map_err(|_| ServerError::TruncatedFrame)
}

struct Lease {
    key: DeviceLeaseKey,
    record: ApplicationIngress,
    owner: Arc<AuthenticatedProcess>,
    retired: watch::Receiver<()>,
}

impl<B: PrivilegedBackend + 'static> AgentService<B> {
    async fn check_application_network(
        &self,
        operation: Uuid,
        generation: u64,
        owner: &AuthenticatedCaller,
    ) -> Result<(), CoordinatorError> {
        let info = self
            .physical_network_info(operation, owner)
            .await
            .map_err(|_| CoordinatorError::RecoveryConflict)?;
        if generation == 0 || info.generation != generation {
            return Err(CoordinatorError::RecoveryConflict);
        }
        Ok(())
    }

    // A failed app cleanup is never a request to disconnect the primary
    // VPN. Retry only the matching retiring ingress under the mutation gate.
    // An unresolved record blocks reuse and survives for explicit recovery.
    async fn application_failure(&self, operation: Uuid) -> Result<(), CoordinatorError> {
        if let Some(record) = self.state().await.application_ingress.filter(|record| {
            record.operation_id == operation && record.state == IngressState::Retiring
        }) {
            self.coordinator.retire_application(record).await?;
        }
        Ok(())
    }

    async fn prepare_application(
        &self,
        owner: Arc<AuthenticatedProcess>,
        request: AgentRequest,
    ) -> Result<(Lease, AgentResponse), ServiceError> {
        let (request_id, Action::Prepare(intent)) = action(request)? else {
            return Err(ServiceError::ApplicationUnavailable);
        };
        let operation = parse_operation_id(&intent.operation_id)?;
        let key = DeviceLeaseKey {
            id: parse_operation_id(&intent.device_lease_id)?,
            generation: intent.device_lease_generation,
        };
        let network = intent.expected_network_generation;
        let generation = intent.expected_journal_generation;
        let journal = self.state().await;
        if !self.capabilities.windows_application_ingress
            || self.stopping.load(Ordering::Acquire)
            || journal.owns_ingress()
            || journal.phase != RecoveryPhase::Active
            || journal.generation != generation
            || journal.operation_id != Some(operation)
            || !self.coordinator.restricted_owner_live(owner.caller(), key)
            || network == 0
        {
            return Err(ServiceError::ApplicationUnavailable);
        }
        let approval = Approval::open(
            Arc::clone(&owner),
            intent.image_paths,
            intent.protected_image_paths,
            Revoker(Arc::clone(&self.direct_egress)),
        )
        .await
        .map_err(|error| match error {
            PreflightError::RoutePolicies(_) => ServiceError::ApplicationRoutePolicies,
            PreflightError::Image => ServiceError::ApplicationImage,
            _ => ServiceError::ApplicationUnavailable,
        })?;
        let Offer {
            record,
            handles,
            retired,
        } = self
            .mutate(MutationPolicy::Forward, |coordinator| async move {
                self.check_application_network(operation, network, approval.caller())
                    .await?;
                let result = coordinator
                    .prepare_application(operation, generation, network, key, approval)
                    .await;
                if result.is_err() {
                    self.application_failure(operation).await?;
                }
                result
            })
            .await
            .map_err(|_| ServiceError::ApplicationUnavailable)?;
        Ok((
            Lease {
                key,
                record,
                owner,
                retired,
            },
            response(request_id, record, Some(handles)),
        ))
    }

    async fn publish_application(&self, lease: &Lease) -> Result<ApplicationIngress, ServiceError> {
        let record = lease.record;
        if !connection_policy::route_policies().await.both_enabled() {
            return Err(ServiceError::ApplicationRoutePolicies);
        }
        self.mutate(MutationPolicy::Forward, |coordinator| async move {
            self.check_application_network(
                record.operation_id,
                record.network_generation,
                lease.owner.caller(),
            )
            .await?;
            let result = coordinator
                .publish_application(record, lease.key, lease.owner.caller())
                .await;
            if result.is_err() {
                self.application_failure(record.operation_id).await?;
            }
            result
        })
        .await
        .map_err(|_| ServiceError::ApplicationUnavailable)
    }

    async fn retire_application(
        &self,
        record: ApplicationIngress,
    ) -> Result<(), AgentLifecycleError> {
        self.mutate(MutationPolicy::Cleanup, |coordinator| async move {
            let result = coordinator.retire_application(record).await;
            if result.is_err() {
                self.application_failure(record.operation_id).await?;
            }
            result
        })
        .await
    }

    async fn monitor_application(&self, lease: &Lease) {
        let mut retired = lease.retired.clone();
        let check = async {
            let mut last_system = tokio::time::Instant::now();
            loop {
                tokio::time::sleep(HEALTH_INTERVAL).await;
                if self.stopping.load(Ordering::Acquire) {
                    return;
                }
                if last_system.elapsed() >= Duration::from_secs(30) {
                    if !connection_policy::route_policies().await.both_enabled() {
                        return;
                    }
                    last_system = tokio::time::Instant::now();
                }
                let _gate = self.mutation_gate.lock().await;
                let record = lease.record;
                let owner = lease.owner.caller();
                if self
                    .check_application_network(
                        record.operation_id,
                        record.network_generation,
                        owner,
                    )
                    .await
                    .is_err()
                    || self
                        .coordinator
                        .verify_application(record, lease.key, owner)
                        .await
                        .is_err()
                {
                    return;
                }
            }
        };
        tokio::select! {
            _=retired.changed()=>{},
            _=check=>{},
        }
    }
}

enum Handshake {
    Release(String),
    Published(Published),
}

struct Published {
    prepare: String,
    publish: String,
    ingress: String,
}

impl Published {
    fn release(&self, item: (String, Action)) -> Option<String> {
        match item {
            (id, Action::Release(value))
                if value == self.ingress && id != self.prepare && id != self.publish =>
            {
                Some(id)
            }
            _ => None,
        }
    }
}

// The release can be partially read when a health check wins. Keep the
// original read alive on this authenticated pipe. Revoke immediately, then
// allow the Engine woken by queue shutdown to obtain its cleanup receipt.
// Waiting for the final frame never holds the service mutation gate.
async fn finish_published(
    published: Published,
    incoming: impl std::future::Future<Output = Result<(String, Action), ServerError>>,
    monitor: impl std::future::Future<Output = ()>,
    retire: impl std::future::Future<Output = Result<(), AgentLifecycleError>>,
) -> (
    Result<Option<String>, ServerError>,
    Result<(), AgentLifecycleError>,
) {
    tokio::pin!(incoming);
    let mut request = tokio::select! {
        biased;
        _ = monitor => None,
        message = &mut incoming => Some(message),
    };
    let retired = retire.await;
    if request.is_none() && retired.is_ok() {
        request = tokio::time::timeout(HANDSHAKE_TIMEOUT, incoming).await.ok();
    }
    let id = request
        .transpose()
        .map(|request| request.and_then(|r| published.release(r)));
    (id, retired)
}

async fn exchange<B: PrivilegedBackend + 'static>(
    pipe: &mut NamedPipeServer,
    service: &AgentService<B>,
    lease: &mut Lease,
    offer: AgentResponse,
) -> Result<Option<Handshake>, ServerError> {
    let first = offer.request_id.clone();
    send(pipe, offer).await?;
    let (request_id, action) = tokio::select! {
        biased;
        _=lease.retired.changed()=>return Ok(None),
        result=tokio::time::timeout(HANDSHAKE_TIMEOUT,read(pipe))=>{
            result.map_err(|_|io::Error::from(io::ErrorKind::TimedOut))??
        }
    };
    let id = lease.record.id.to_string();
    if request_id == first {
        return Ok(None);
    }
    match action {
        Action::Publish(value) if value == id => {}
        Action::Release(value) if value == id => return Ok(Some(Handshake::Release(request_id))),
        _ => return Ok(None),
    }
    match service.publish_application(lease).await {
        Ok(record) => lease.record = record,
        Err(error) => {
            send(pipe, error_response(request_id, error)).await?;
            return Ok(None);
        }
    }
    send(pipe, response(request_id.clone(), lease.record, None)).await?;
    Ok(Some(Handshake::Published(Published {
        prepare: first,
        publish: request_id,
        ingress: id,
    })))
}

pub(super) async fn serve<B: PrivilegedBackend + 'static>(
    mut pipe: NamedPipeServer,
    service: Arc<AgentService<B>>,
    owner: Arc<AuthenticatedProcess>,
    request: AgentRequest,
    _activity: ActivityGuard,
) -> Result<(), ServerError> {
    let request_id = request.request_id.clone();
    let (mut lease, offer) = match service.prepare_application(owner, request).await {
        Ok(offer) => offer,
        Err(error) => return send(&mut pipe, error_response(request_id, error)).await,
    };
    let command = exchange(&mut pipe, &service, &mut lease, offer).await;
    // EOF, a malformed frame and the handshake deadline also retire the
    // original offer. An acknowledgement always follows durable cleanup.
    let retirement = service.retire_application(lease.record);
    let (result, retired) = match command {
        Ok(Some(Handshake::Published(published))) => {
            finish_published(
                published,
                read(&mut pipe),
                service.monitor_application(&lease),
                retirement,
            )
            .await
        }
        Ok(Some(Handshake::Release(id))) => (Ok(Some(id)), retirement.await),
        Ok(None) => (Ok(None), retirement.await),
        Err(error) => (Err(error), retirement.await),
    };
    if retired.is_err() {
        warn!("application retirement remains unconfirmed");
    }
    match result {
        Ok(Some(id)) => {
            let reply = if retired.is_ok() {
                AgentResponse {
                    request_id: id,
                    error: None,
                    payload: Some(agent_response::Payload::Empty(agent_v1::Empty {})),
                }
            } else {
                error_response(id, ServiceError::ApplicationUnavailable)
            };
            send(&mut pipe, reply).await
        }
        Ok(None) => Ok(()),
        Err(ServerError::Io(error))
            if matches!(
                error.kind(),
                io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe
            ) =>
        {
            Ok(())
        }
        Err(error) => Err(error),
    }
}
