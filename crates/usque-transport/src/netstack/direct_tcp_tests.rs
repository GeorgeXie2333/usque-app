//! DIRECT TCP buffer policy: tier sizes, how the platform budget is divided,
//! and how many simultaneous sockets each platform budget admits.

use super::*;
use ts_netstack_smoltcp::netcore::Netstack as CoreNetstack;
use ts_netstack_smoltcp::netcore::smoltcp::time::Instant as StackInstant;
use ts_netstack_smoltcp::netcore::{Request, Response, flume, tcp};

const KIB: usize = 1024;
const MIB: usize = 1024 * KIB;

/// Platform name, total TCP budget from `tcp_buffer_budgets`, and the number of
/// one-shot sockets that budget admits. The previous symmetric 1 MiB buffers
/// admitted 24, 64 and 128 respectively.
const PLATFORMS: [(&str, usize, usize); 3] = [
    ("android32", 48 * MIB, 88),
    ("android64", 128 * MIB, 236),
    ("desktop", 256 * MIB, 473),
];

struct Admission {
    admitted: usize,
    preferred: usize,
    fallback: usize,
    /// Preferred sockets already open when the first fallback socket appeared.
    preferred_before_first_fallback: Option<usize>,
    total_bytes: usize,
    rejected: usize,
}

/// Builds the policy exactly as production does, but for an arbitrary total.
/// The starting values differ from the final ones so the test proves that
/// `apply_direct_tiers` owns every field it is documented to set.
fn direct_policy(total_budget: usize) -> TcpBufferPolicy {
    let mut policy = TcpBufferPolicy {
        preferred: TcpBufferTier {
            receive: 1,
            transmit: 1,
        },
        fallback: TcpBufferTier {
            receive: 1,
            transmit: 1,
        },
        preferred_budget: total_budget * 3 / 4,
        total_budget,
    };
    apply_direct_tiers(&mut policy);
    policy
}

/// Opens one-shot listeners, as the gateway does for every new flow, until the
/// allocator refuses one.
fn admit_until_rejected(policy: TcpBufferPolicy) -> Admission {
    let metrics = TcpBufferMetrics::default();
    let config = Config {
        tcp_buffer_policy: Some(policy),
        tcp_buffer_metrics: Some(metrics.clone()),
        tcp_listener_budgeted: true,
        ..Config::default()
    };
    let mut stack = CoreNetstack::new(config, StackInstant::from_millis(0));
    let mut admitted = 0_usize;
    let mut preferred_before_first_fallback = None;
    loop {
        let (resp, reply) = flume::bounded(1);
        stack.process_one_cmd(Request {
            handle: None,
            command: tcp::listen::Command::ListenOnce {
                local_endpoint: ([127, 0, 0, 1], 10_000 + u16::try_from(admitted).unwrap()).into(),
            }
            .into(),
            resp,
            complete_if_channel_dropped: false,
        });
        match reply.try_recv().unwrap() {
            Response::TcpListen(tcp::listen::Response::Listening { .. }) => admitted += 1,
            Response::Error(error) if error.is_tcp_buffer_budget_exhausted() => break,
            _ => panic!("unexpected one-shot listener response"),
        }
        let snapshot = metrics.snapshot();
        if snapshot.fallback_sockets > 0 && preferred_before_first_fallback.is_none() {
            preferred_before_first_fallback = Some(snapshot.preferred_sockets);
        }
        assert!(admitted < 10_000, "the TCP buffer budget never filled");
    }
    let snapshot = metrics.snapshot();
    Admission {
        admitted,
        preferred: snapshot.preferred_sockets,
        fallback: snapshot.fallback_sockets,
        preferred_before_first_fallback,
        total_bytes: snapshot.total_bytes,
        rejected: snapshot.rejected_sockets,
    }
}

#[test]
fn direct_config_keeps_the_preferred_size_and_the_platform_total() {
    let (config, _metrics) = direct_netstack_config(&Profile::default());
    assert!(config.tcp_listener_budgeted);
    let policy = config.tcp_buffer_policy.unwrap();
    assert_eq!(
        policy.preferred,
        TcpBufferTier {
            receive: MIB,
            transmit: MIB
        }
    );
    assert_eq!(
        policy.fallback,
        TcpBufferTier {
            receive: 64 * KIB,
            transmit: 256 * KIB
        }
    );
    // The worst-case allocation is unchanged; only its division between the
    // two tiers moved.
    assert_eq!(policy.total_budget, tcp_buffer_budgets().1);
    assert_eq!(policy.preferred_budget * 2, policy.total_budget);
    let (proxy, _metrics) = proxy_netstack_config(&Profile::default());
    assert_eq!(
        policy.total_budget,
        proxy.tcp_buffer_policy.unwrap().total_budget
    );
}

#[test]
fn every_platform_budget_admits_more_than_three_times_the_symmetric_capacity() {
    for (platform, total, expected) in PLATFORMS {
        let policy = direct_policy(total);
        let preferred_size = policy.preferred.total().unwrap();
        let fallback_size = policy.fallback.total().unwrap();
        let preferred = policy.preferred_budget / preferred_size;
        let fallback = (total - preferred * preferred_size) / fallback_size;
        let symmetric = total / (2 * MIB);

        let admission = admit_until_rejected(policy);

        assert_eq!(admission.admitted, expected, "{platform} capacity");
        assert_eq!(admission.preferred, preferred, "{platform} preferred");
        assert_eq!(admission.fallback, fallback, "{platform} fallback");
        assert_eq!(
            admission.preferred_before_first_fallback,
            Some(preferred),
            "{platform} must exhaust the preferred budget before downshifting"
        );
        assert_eq!(
            admission.total_bytes,
            preferred * preferred_size + fallback * fallback_size,
            "{platform} bytes"
        );
        assert!(admission.total_bytes <= total, "{platform} stays bounded");
        assert_eq!(admission.rejected, 1, "{platform} rejects only the last");
        assert!(
            admission.admitted >= 3 * symmetric,
            "{platform} admitted {} against {symmetric} before",
            admission.admitted
        );
    }
}
