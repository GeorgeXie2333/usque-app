//! Read-only, bounded native timeline. No endpoint, raw failure detail or key
//! material is serialized, and the full timeline never rides the 1 Hz event bus.

use std::sync::{Arc, Mutex, OnceLock};
#[cfg(any(test, target_os = "android"))]
use std::time::SystemTime;
use std::time::{Duration, UNIX_EPOCH};

use serde_json::{Value, json};
use usque_core::{AddressFamily, Transport};
use usque_transport::{ConnectionEventType, ConnectionTimelineSnapshot};

const MAX_EVENTS: usize = 256;
const MAX_JSON_BYTES: usize = 192 * 1024;

#[derive(Clone, Copy)]
pub(super) struct TunMetrics {
    pub(super) effective_mtu: u16,
    pub(super) read_buffer_size: usize,
    pub(super) drops: Option<usque_transport::TunPacketDrops>,
}

impl TunMetrics {
    fn append_to(self, metrics: &mut Value) {
        metrics["tun_effective_mtu"] = json!(self.effective_mtu);
        if self.read_buffer_size != 0 {
            metrics["tun_read_buffer_size"] = json!(self.read_buffer_size);
        }
        let Some(drops) = self.drops else { return };
        metrics["malformed_packet_drop_count"] = json!(drops.count.min(i64::MAX as u64));
        if let Some(last) = drops.last {
            metrics["packet_direction"] = json!("tun_outbound");
            metrics["packet_rejection_reason"] = json!(last.reason.as_str());
            metrics["packet_actual_length"] = json!(last.actual_length);
            if let Some(version) = last.ip_version {
                metrics["packet_ip_version"] = json!(version);
            }
            if let Some(length) = last.declared_length {
                metrics["packet_declared_length"] = json!(length);
            }
        }
    }
}

#[derive(Default)]
struct PublishedTimeline {
    snapshot: Arc<ConnectionTimelineSnapshot>,
    tun: Option<TunMetrics>,
    generation: u64,
    connection_id: Option<uuid::Uuid>,
    retained: bool,
    captured_at_milliseconds: u64,
}

static LATEST: OnceLock<Mutex<PublishedTimeline>> = OnceLock::new();

#[cfg(any(test, target_os = "android"))]
pub(super) fn begin() -> u64 {
    let slot = LATEST.get_or_init(Mutex::default);
    let Ok(mut current) = slot.lock() else {
        return 0;
    };
    let generation = current.generation.checked_add(1).unwrap_or(0);
    *current = PublishedTimeline {
        generation,
        ..Default::default()
    };
    generation
}

#[cfg(any(test, target_os = "android"))]
pub(super) fn publish_for(
    generation: u64,
    snapshot: ConnectionTimelineSnapshot,
    connection_id: Option<uuid::Uuid>,
    retained: bool,
    tun: Option<TunMetrics>,
) {
    let slot = LATEST.get_or_init(Mutex::default);
    if let Ok(mut current) = slot.lock() {
        current.update(generation, snapshot, connection_id, retained, tun);
    }
}

impl PublishedTimeline {
    #[cfg(any(test, target_os = "android"))]
    fn update(
        &mut self,
        generation: u64,
        snapshot: ConnectionTimelineSnapshot,
        connection_id: Option<uuid::Uuid>,
        retained: bool,
        tun: Option<TunMetrics>,
    ) {
        if generation == 0 || generation != self.generation {
            return;
        }
        self.snapshot = Arc::new(snapshot);
        self.tun = tun;
        self.connection_id = connection_id;
        self.retained = retained;
        self.captured_at_milliseconds = millis(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default(),
        );
    }
}

#[cfg(test)]
pub(super) fn publish(snapshot: ConnectionTimelineSnapshot) {
    publish_for(begin(), snapshot, None, false, None);
}

pub(super) fn json_snapshot() -> String {
    let (snapshot, connection_id, retained, generation, captured_at, tun) = LATEST
        .get()
        .and_then(|slot| slot.lock().ok())
        .map(|slot| {
            (
                Arc::clone(&slot.snapshot),
                slot.connection_id,
                slot.retained,
                slot.generation,
                slot.captured_at_milliseconds,
                slot.tun,
            )
        })
        .unwrap_or_default();
    let mut value = to_value(&snapshot);
    if let Some(tun) = tun {
        tun.append_to(&mut value["metrics"]);
    }
    value["connection_instance_id"] = json!(connection_id);
    value["retained"] = json!(retained);
    value["session_generation"] = json!(generation);
    value["captured_at_unix_milliseconds"] = json!(captured_at);
    value["source"] = json!("runtime");
    value["availability"] = json!("observed");
    let result = value.to_string();
    if snapshot.events.is_empty() {
        return "{}".to_owned();
    }
    // Hard Binder byte budget. Never truncate UTF-8 or return partial JSON.
    if result.len() <= MAX_JSON_BYTES {
        result
    } else {
        "{}".to_owned()
    }
}

fn millis(value: Duration) -> u64 {
    value.as_millis().min(i64::MAX as u128) as u64
}

fn to_value(snapshot: &ConnectionTimelineSnapshot) -> Value {
    let skipped = snapshot.events.len().saturating_sub(MAX_EVENTS);
    let events: Vec<_> = snapshot.events.iter().skip(skipped).map(|event| {
        let failure = event.failure.as_ref().map(failure_value);
        json!({
            "sequence": event.sequence.min(i64::MAX as u64),
            "timestamp_unix_milliseconds": millis(event.timestamp.duration_since(UNIX_EPOCH).unwrap_or_default()),
            "elapsed_from_attempt_start_milliseconds": millis(event.elapsed_from_attempt_start),
            "event_type": event_type(event.event_type),
            "candidate_id": event.candidate_id, "enrollment_round": event.enrollment_round,
            "repetitions": event.repetitions,
            "queue_kind": event.queue_kind.map(usque_transport::QueueKind::as_str),
            "stage": event.stage.map(|stage| stage.as_str()),
            "transport": event.transport.map(|transport| match transport { Transport::Http2 => "http2", Transport::Http3 => "http3" }),
            "address_family": event.address_family.map(|family| match family { AddressFamily::Ipv4 => "ipv4", AddressFamily::Ipv6 => "ipv6" }),
            "duration_milliseconds": event.duration.map(millis), "failure": failure,
        })
    }).collect();
    let metrics = &snapshot.metrics;
    json!({
        "schema_version": 1, "events": events,
        "dropped_event_count": snapshot.dropped_event_count.saturating_add(skipped as u64).min(i64::MAX as u64),
        "metrics": {
            "last_connect_duration_milliseconds": metrics.last_connect_duration.map(millis),
            "last_key_exchange": metrics.last_key_exchange,
            "last_h3_handshake_duration_milliseconds": metrics.last_h3_handshake_duration.map(millis),
            "last_h2_handshake_duration_milliseconds": metrics.last_h2_handshake_duration.map(millis),
            "current_smoothed_rtt_milliseconds": metrics.current_smoothed_rtt.map(millis),
            "current_smoothed_rtt_known": metrics.current_smoothed_rtt.is_some(),
            "reconnect_count": metrics.reconnect_count, "fallback_count": metrics.fallback_count,
            "network_change_count": metrics.network_change_count,
            "send_queue_high_watermark": metrics.send_queue_high_watermark.min(i64::MAX as u64),
            "send_queue_drop_count": metrics.send_queue_drop_count.min(i64::MAX as u64),
            "last_failure_code": metrics.last_failure_code.map(|code| code.as_str()),
            "last_reconnect_code": metrics.last_reconnect_code.map(|code| code.as_str()),
            "waiting_requests": metrics.waiting_requests,
            "peak_waiting_requests": metrics.peak_waiting_requests,
        }
    })
}

fn failure_value(failure: &usque_core::TransportFailure) -> Value {
    use usque_core::{TransportFailureCode as Code, TransportStage as Stage};
    let mut value = json!({
        "code": failure.code.as_str(), "stage": failure.stage.as_str(),
        "cause_code": failure.cause_code.map(|code| code.as_str()),
        "cause_stage": failure.cause_stage.map(|stage| stage.as_str()),
        "retryable": failure.retryable, "fallback_allowed": failure.fallback_allowed,
        "severity": failure.severity,
    });
    // Never copy a free-form detail into the native timeline.
    if let Some(detail) = failure.sanitized_detail.as_deref()
        && (usque_core::failure::socket_setup::classification(detail)
            == Some((failure.code, failure.stage))
            || matches!(
                (failure.code, failure.stage, detail),
                (
                    Code::PacketReceiveStalled,
                    Stage::PacketReceive,
                    "h2_ping_timeout" | "h3_ack_stalled" | "driver_shutdown_timeout"
                )
            ))
    {
        value["sanitized_detail"] = json!(detail);
    }
    let rejection = match (
        failure.code,
        failure.stage,
        failure.sanitized_detail.as_deref(),
    ) {
        (Code::PacketReceiveFailed, Stage::PacketReceive, Some("peer_malformed_ip")) => {
            Some(("peer_inbound", "malformed_ip"))
        }
        (Code::PacketSendFailed, Stage::PacketSend, Some("outbound_malformed_ip")) => {
            Some(("transport_outbound", "malformed_ip"))
        }
        (Code::PacketSendFailed, Stage::PacketSend, Some("h3_datagram_too_large")) => {
            Some(("transport_outbound", "h3_datagram_too_large"))
        }
        _ => None,
    };
    if let Some((direction, reason)) = rejection {
        value["packet_direction"] = json!(direction);
        value["packet_rejection_reason"] = json!(reason);
    }
    value
}

fn event_type(event: ConnectionEventType) -> &'static str {
    match event {
        ConnectionEventType::AttemptStarted => "attempt_started",
        ConnectionEventType::EndpointResolved => "endpoint_resolved",
        ConnectionEventType::SocketConnected => "socket_connected",
        ConnectionEventType::TlsReady => "tls_ready",
        ConnectionEventType::QuicReady => "quic_ready",
        ConnectionEventType::MasqueAccepted => "masque_accepted",
        ConnectionEventType::PeerSettingsReceived => "peer_settings_received",
        ConnectionEventType::AddressAssigned => "address_assigned",
        ConnectionEventType::TunnelReady => "tunnel_ready",
        ConnectionEventType::FirstPacketSent => "first_packet_sent",
        ConnectionEventType::FirstPacketReceived => "first_packet_received",
        ConnectionEventType::FallbackStarted => "fallback_started",
        ConnectionEventType::ReconnectScheduled => "reconnect_scheduled",
        ConnectionEventType::NetworkChanged => "network_changed",
        ConnectionEventType::RecoveryProbeStarted => "recovery_probe_started",
        ConnectionEventType::RecoveryProbeSucceeded => "recovery_probe_succeeded",
        ConnectionEventType::RecoveryProbeFailed => "recovery_probe_failed",
        ConnectionEventType::PathPromoted => "path_promoted",
        ConnectionEventType::MigrationStarted => "migration_started",
        ConnectionEventType::MigrationPathValidated => "migration_path_validated",
        ConnectionEventType::MigrationPromoted => "migration_promoted",
        ConnectionEventType::MigrationFailed => "migration_failed",
        ConnectionEventType::QueueSaturated => "queue_saturated",
        ConnectionEventType::QueueBackpressured => "queue_backpressured",
        ConnectionEventType::PmtuChanged => "pmtu_changed",
        ConnectionEventType::PmtuRevalidationStarted => "pmtu_revalidation_started",
        ConnectionEventType::PmtuRevalidationFailed => "pmtu_revalidation_failed",
        ConnectionEventType::Disconnected => "disconnected",
        ConnectionEventType::Failed => "failed",
        ConnectionEventType::CandidateRejected => "candidate_rejected",
        ConnectionEventType::PinRefreshStarted => "pin_refresh_started",
        ConnectionEventType::PinRefreshSucceeded => "pin_refresh_succeeded",
        ConnectionEventType::PinRefreshFailed => "pin_refresh_failed",
        ConnectionEventType::PinRetryStarted => "pin_retry_started",
        ConnectionEventType::PinRetryFailed => "pin_retry_failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use usque_core::{TransportFailure, TransportFailureCode, TransportStage};
    use usque_transport::{ConnectionEvent, ConnectionMetrics};

    #[test]
    fn retired_publisher_cannot_replace_a_new_connection_or_its_identity() {
        let id = uuid::Uuid::new_v4();
        let mut published = PublishedTimeline {
            generation: 2,
            ..Default::default()
        };
        let tun = TunMetrics {
            effective_mtu: 1420,
            read_buffer_size: 1420,
            drops: Some(Default::default()),
        };
        published.update(2, Default::default(), Some(id), false, Some(tun));
        published.update(
            1,
            Default::default(),
            Some(uuid::Uuid::new_v4()),
            true,
            None,
        );
        assert_eq!(published.connection_id, Some(id));
        assert_eq!(published.tun.unwrap().effective_mtu, 1420);
        assert!(!published.retained);
        published.update(2, Default::default(), Some(id), true, None);
        assert!(published.tun.is_none());
        assert!(published.retained);
        assert!(published.captured_at_milliseconds != 0);
    }

    #[test]
    fn tun_snapshot_distinguishes_unavailable_zero_and_the_last_rejected_packet() {
        let mut metrics = json!({});
        let mut tun = TunMetrics {
            effective_mtu: 1420,
            read_buffer_size: 1280,
            drops: None,
        };
        tun.append_to(&mut metrics);
        assert_eq!(
            metrics,
            json!({"tun_effective_mtu":1420, "tun_read_buffer_size":1280})
        );
        tun.drops = Some(Default::default());
        tun.append_to(&mut metrics);
        assert_eq!(metrics["malformed_packet_drop_count"], 0);
        assert!(metrics.get("packet_direction").is_none());
        tun.drops = Some(usque_transport::TunPacketDrops {
            count: u64::MAX,
            last: Some(usque_transport::IpPacketRejection {
                reason: usque_transport::IpPacketRejectionReason::LengthMismatch,
                ip_version: Some(6),
                actual_length: 1280,
                declared_length: Some(1400),
            }),
        });
        let mut retained = PublishedTimeline {
            generation: 2,
            ..Default::default()
        };
        retained.update(2, Default::default(), None, true, Some(tun));
        retained.tun.unwrap().append_to(&mut metrics);
        assert_eq!(
            metrics,
            json!({
                "tun_effective_mtu":1420, "tun_read_buffer_size":1280,
                "malformed_packet_drop_count":i64::MAX, "packet_direction":"tun_outbound",
                "packet_rejection_reason":"length_mismatch", "packet_ip_version":6,
                "packet_actual_length":1280, "packet_declared_length":1400
            })
        );
    }

    #[test]
    fn setup_and_liveness_reasons_require_matching_typed_evidence() {
        use usque_core::failure::socket_setup as setup;
        use usque_transport::TransportError;
        for (error, detail) in [
            (TransportError::H2LivenessTimeout, "h2_ping_timeout"),
            (TransportError::H3LivenessTimeout, "h3_ack_stalled"),
            (
                TransportError::SocketProtection(setup::BIND_EXHAUSTED.into()),
                setup::BIND_EXHAUSTED,
            ),
            (
                TransportError::SocketProtection(setup::PROTECT.into()),
                setup::PROTECT,
            ),
            (
                TransportError::SocketProtection(setup::CREATE.into()),
                setup::CREATE,
            ),
            (
                TransportError::SocketProtection(setup::LOCAL_BIND.into()),
                setup::LOCAL_BIND,
            ),
        ] {
            let mut failure = error.failure(None, None);
            assert_eq!(failure_value(&failure)["sanitized_detail"], detail);
            failure.stage = TransportStage::PacketSend;
            assert!(failure_value(&failure).get("sanitized_detail").is_none());
            failure.sanitized_detail = Some("private.example:443 token".into());
            assert!(!failure_value(&failure).to_string().contains("private"));
        }
    }

    #[test]
    fn packet_failure_directions_require_matching_native_code_stage_and_reason() {
        use usque_transport::TransportError;
        for (error, direction, reason) in [
            (
                TransportError::MalformedPeerIpPacket,
                "peer_inbound",
                "malformed_ip",
            ),
            (
                TransportError::MalformedIpPacket,
                "transport_outbound",
                "malformed_ip",
            ),
            (
                TransportError::Http3DatagramTooLarge {
                    maximum_packet_size: 1280,
                },
                "transport_outbound",
                "h3_datagram_too_large",
            ),
        ] {
            let mut failure = error.failure(Some(Transport::Http3), Some(AddressFamily::Ipv6));
            let safe = failure_value(&failure);
            assert_eq!(safe["packet_direction"], direction);
            assert_eq!(safe["packet_rejection_reason"], reason);
            assert!(safe.get("sanitized_detail").is_none());
            failure.stage = TransportStage::SocketConnect;
            assert!(failure_value(&failure).get("packet_direction").is_none());
            failure.sanitized_detail = Some("private.example 192.0.2.1".into());
            assert!(!failure_value(&failure).to_string().contains("private"));
        }
    }

    #[test]
    fn native_timeline_is_numeric_allowlisted_and_bounded() {
        let mut failure = TransportFailure::new(
            TransportFailureCode::PmtuRevalidationExhausted,
            TransportStage::PacketSend,
        );
        failure.sanitized_detail = Some("private.example 192.0.2.1 SSID=private".to_owned());
        let event = ConnectionEvent {
            repetitions: 1,
            candidate_id: None,
            enrollment_round: None,
            queue_kind: None,
            sequence: 1,
            timestamp: UNIX_EPOCH + Duration::from_secs(1),
            elapsed_from_attempt_start: Duration::from_millis(8),
            event_type: ConnectionEventType::PmtuRevalidationFailed,
            stage: Some(TransportStage::PacketSend),
            transport: Some(Transport::Http3),
            address_family: Some(AddressFamily::Ipv4),
            duration: None,
            failure: Some(failure),
        };
        let snapshot = ConnectionTimelineSnapshot {
            events: vec![event; 512],
            dropped_event_count: 2,
            metrics: ConnectionMetrics {
                fallback_count: 3,
                current_smoothed_rtt: Some(Duration::from_millis(42)),
                ..Default::default()
            },
        };
        let value = to_value(&snapshot);
        assert_eq!(value["events"].as_array().unwrap().len(), MAX_EVENTS);
        assert_eq!(value["dropped_event_count"], 258);
        assert_eq!(value["metrics"]["fallback_count"], 3);
        assert_eq!(value["metrics"]["current_smoothed_rtt_known"], true);
        assert_eq!(value["events"][0]["event_type"], "pmtu_revalidation_failed");
        assert!(value.to_string().len() < MAX_JSON_BYTES);
        for forbidden in ["private", "192.0.2.1", "SSID", "sanitized_detail"] {
            assert!(!value.to_string().contains(forbidden));
        }
        publish(snapshot);
        assert!(serde_json::from_str::<Value>(&json_snapshot()).is_ok());
    }
    #[test]
    fn failed_startup_is_retained_and_cannot_overwrite_the_next_generation() {
        let telemetry = usque_transport::ConnectionTelemetry::new(16);
        telemetry.record_startup_failure(
            &usque_transport::TransportError::EndpointPinRefreshCause(Box::new(
                TransportFailure::new(
                    TransportFailureCode::H2TcpConnectFailed,
                    TransportStage::SocketConnect,
                ),
            )),
        );
        let mut published = PublishedTimeline {
            generation: 7,
            ..Default::default()
        };
        published.update(7, telemetry.snapshot(), None, true, None);
        let value = to_value(&published.snapshot);
        assert!(published.retained);
        assert!(published.connection_id.is_none());
        assert_eq!(
            value["events"][0]["failure"]["code"],
            "ENDPOINT_PIN_REFRESH_FAILED"
        );
        assert_eq!(
            value["events"][0]["failure"]["cause_code"],
            "H2_TCP_CONNECT_FAILED"
        );
        published.generation = 8;
        published.update(7, Default::default(), None, false, None);
        assert!(!published.snapshot.events.is_empty());
    }
}
