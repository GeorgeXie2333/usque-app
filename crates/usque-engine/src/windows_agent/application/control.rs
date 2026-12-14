//! A fresh token prevents a delayed request from changing another grant.
//! Initializing a Windows VPN creates no grant and reads no user selection.

use super::*;
use crate::ControlServiceError;
use usque_ipc::v1::{PerAppRuntimePhase as Phase, PerAppRuntimeStatus as Status};
use usque_platform::app_ingress::{MAX_IMAGES, WakeGuard};

struct Offer {
    connection: Connection,
    awake: WakeGuard,
}

struct Grant {
    runtime: Runtime,
    revision: String,
    count: u32,
}

pub(in crate::windows_agent) struct Slot {
    supported: bool,
    offer: Option<Offer>,
    token: Uuid,
    operation: String,
    grant: Option<Grant>,
    unconfirmed: bool,
}

impl Default for Slot {
    fn default() -> Self {
        Self {
            supported: false,
            offer: None,
            token: Uuid::new_v4(),
            operation: String::new(),
            grant: None,
            unconfirmed: false,
        }
    }
}

impl Slot {
    pub(in crate::windows_agent) fn negotiated(caps: &AgentCapabilities) -> Self {
        Self {
            supported: caps.windows_application_ingress,
            ..Self::default()
        }
    }

    fn refresh_offer(&mut self, connection: Option<Connection>) -> bool {
        if self.grant.is_some() || self.unconfirmed {
            return false;
        }
        if let Some(offer) = &self.offer {
            if Some(offer.connection) == connection && offer.awake.current() {
                return true;
            }
            self.invalidate();
        }
        // The initial token of an incompatible session has never offered
        // an action. Create a fresh token on becoming eligible as well.
        let Some(connection) = connection else {
            return false;
        };
        let Some(awake) = WakeGuard::capture() else {
            return false;
        };
        self.token = Uuid::new_v4();
        self.offer = Some(Offer { connection, awake });
        true
    }

    fn consume_offer(&mut self, current: Connection) -> Option<Offer> {
        let offer = self.offer.take();
        self.invalidate();
        offer.filter(|o| o.connection == current && o.awake.current())
    }

    pub(in crate::windows_agent) fn invalidate(&mut self) {
        self.offer = None;
        self.token = Uuid::new_v4();
        self.operation.clear();
        if let Some(grant) = &self.grant {
            grant.runtime.cancel.cancel();
        }
    }

    pub(in crate::windows_agent) async fn stop(&mut self) -> Result<(), WindowsVpnError> {
        self.invalidate();
        if let Some(grant) = &mut self.grant {
            // Borrow across the await. If the Control caller goes away, a
            // later explicit stop can still join the exact same supervisor.
            let result = grant.runtime.stop().await;
            self.grant.take();
            self.unconfirmed = result.is_err();
            return result;
        }
        if self.unconfirmed {
            return Err(WindowsVpnError::ApplicationIngress);
        }
        Ok(())
    }
}

fn activation_error(error: WindowsVpnError) -> ControlServiceError {
    ControlServiceError::PerAppSession(match error {
        WindowsVpnError::Remote { ref code, .. } if code == "AGENT_APPLICATION_ROUTE_POLICIES" => {
            "PER_APP_ROUTE_POLICIES"
        }
        WindowsVpnError::Remote { ref code, .. } if code == "AGENT_APPLICATION_IMAGE" => {
            "PER_APP_IMAGE"
        }
        _ => "PER_APP_ACTIVATION_FAILED",
    })
}

impl WindowsVpnRuntime {
    pub(crate) fn application_owned(&self) -> bool {
        self.applications.grant.is_some() || self.applications.unconfirmed
    }

    fn application_policy(&self, profile: &Profile) -> Option<Arc<GeoDirectPolicy>> {
        if !self.applications.supported
            || !self.transaction_open
            || !self.protection_committed
            || !self.target_committed
            || self.held_failure
            || self.handoff_intent
            || self.system_proxy.is_some()
            || self.cancellation.is_cancelled()
            || self.lifetime.is_cancelled()
            || self.monitor.agent_disconnected()
            || !matches!(self.monitor.health(), RuntimeHealth::Connected { .. })
            || self
                .socket_protector
                .as_ref()
                .is_none_or(|p| p.operation_id != self.operation_id || !p.tun_direct_available())
        {
            return None;
        }
        self.tunnel.as_ref()?.application_policy(profile)
    }

    fn connection(&self, policy: &GeoDirectPolicy) -> Option<Connection> {
        let protector = self.socket_protector.as_ref()?;
        let network = protector.network_generation()?;
        let agent_network = protector.egress_generation(network).ok()??;
        let routing = policy.routing_revision();
        let RuntimeHealth::Connected {
            reconnect_count, ..
        } = self.monitor.health()
        else {
            return None;
        };
        if network == 0 || agent_network == 0 || routing == 0 {
            return None;
        }
        Some(Connection {
            network,
            agent_network,
            routing,
            reconnects: reconnect_count,
        })
    }

    pub(crate) fn application_status(&mut self, profile: &Profile) -> Status {
        if !self.applications.supported {
            return Status {
                phase: Phase::Unavailable as i32,
                ..Default::default()
            };
        }
        let connection = self
            .application_policy(profile)
            .and_then(|policy| self.connection(&policy));
        let slot = &mut self.applications;
        let eligible = slot.refresh_offer(connection);
        let phase = match &slot.grant {
            Some(grant) if connection.is_some() && grant.runtime.live() => Phase::Active,
            Some(grant) => {
                grant.runtime.cancel.cancel();
                Phase::Interrupted
            }
            None if slot.unconfirmed => Phase::Interrupted,
            None if eligible => Phase::Ready,
            None => Phase::Incompatible,
        };
        Status {
            phase: phase as i32,
            token: slot.token.to_string(),
            applied_revision: slot
                .grant
                .as_ref()
                .map(|g| g.revision.clone())
                .unwrap_or_default(),
            operation_id: slot.operation.clone(),
            direct_app_count: if phase == Phase::Active {
                slot.grant.as_ref().map_or(0, |g| g.count)
            } else {
                0
            },
            direct_app_limit: MAX_IMAGES as u32,
        }
    }

    pub(crate) async fn apply_application_session(
        &mut self,
        profile: &Profile,
        owner: &WindowsDeviceOwner,
        request: usque_ipc::v1::SetPerAppRuntimeRequest,
        images: Option<ReviewedApps>,
    ) -> Result<Status, ControlServiceError> {
        let stale = || ControlServiceError::PerAppSession("PER_APP_SESSION_STALE");
        if self.applications.token.to_string() != request.expected_token
            || self.applications.operation == request.operation_id
            || request.enabled != images.is_some()
        {
            return Err(stale());
        }
        if let Some(images) = images {
            if self.application_owned() {
                return Err(stale());
            }
            let incompatible =
                || ControlServiceError::PerAppSession("PER_APP_PROFILE_INCOMPATIBLE");
            let policy = self.application_policy(profile).ok_or_else(incompatible)?;
            let connection = self.connection(&policy).ok_or_else(incompatible)?;
            let Offer { awake, .. } = self
                .applications
                .consume_offer(connection)
                .ok_or_else(stale)?;
            let protector = self.socket_protector.clone().ok_or_else(incompatible)?;
            let device = owner.current(&self.agent).await.ok_or_else(incompatible)?;
            let monitor = self.monitor.clone();
            let reconnect_count = connection.reconnects;
            let awake = Arc::new(awake);
            let check_awake = Arc::clone(&awake);
            let healthy = Arc::new(move || {
                check_awake.current()
                    && !monitor.agent_disconnected()
                    && matches!(monitor.health(),RuntimeHealth::Connected{reconnect_count:current,..} if current==reconnect_count)
            });
            let count = images.direct.len() as u32;
            let start = Start {
                reviewed: connection,
                awake,
                protector,
                device,
                profile: profile.clone(),
                policy,
                images,
                healthy,
                connection: self.cancellation.clone(),
            };
            let runtime = Runtime::start(start).await.map_err(activation_error)?;
            self.applications.grant = Some(Grant {
                runtime,
                revision: request.expected_revision,
                count,
            });
        } else {
            if !self.application_owned() {
                return Err(stale());
            }
            self.applications
                .stop()
                .await
                .map_err(|_| ControlServiceError::PerAppSession("PER_APP_RETIRE_UNCONFIRMED"))?;
        }
        self.applications.operation = request.operation_id;
        Ok(self.application_status(profile))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consent_cannot_cross_a_network_routing_or_reconnection_boundary() {
        let initial = Connection {
            network: 2,
            agent_network: 3,
            routing: 4,
            reconnects: 0,
        };
        let mut slot = Slot::negotiated(&AgentCapabilities {
            windows_application_ingress: true,
            ..Default::default()
        });
        let inactive = slot.token;
        assert!(slot.refresh_offer(Some(initial)));
        let reviewed = slot.token;
        assert_ne!(inactive, reviewed);
        assert!(slot.refresh_offer(Some(initial)));
        assert_eq!(slot.token, reviewed);
        for next in [
            Connection {
                network: 3,
                ..initial
            },
            Connection {
                agent_network: 4,
                ..initial
            },
            Connection {
                routing: 5,
                ..initial
            },
            Connection {
                reconnects: 1,
                ..initial
            },
        ] {
            assert!(slot.refresh_offer(Some(initial)));
            let old = slot.token;
            assert!(slot.consume_offer(next).is_none());
            assert_ne!(slot.token, old);
            assert!(slot.consume_offer(initial).is_none());
        }
        assert!(slot.refresh_offer(Some(initial)));
        let old = slot.token;
        assert!(!slot.refresh_offer(None));
        assert!(slot.refresh_offer(Some(initial)));
        assert_ne!(slot.token, old);
        assert!(slot.consume_offer(initial).is_some());
        assert!(slot.consume_offer(initial).is_none());
    }
}
