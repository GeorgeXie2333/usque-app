//! Platform-independent grouping for UDP segmentation offload sends.
use std::io;

use super::SendDatagram;

/// Most segments in one UDP segmentation-offload send (`UDP_MAX_SEGMENTS`
/// since Linux 4.18).
pub(super) const SEGMENT_MAX_COUNT: usize = 64;
/// Keep one offloaded send below the 64 KiB IP datagram limit for both families.
pub(super) const SEGMENT_MAX_BYTES: usize = 65_000;

/// Length of the run at the start of `batch` that may share one offloaded
/// send: consecutive datagrams to one destination with exactly the same size.
/// Requiring equal sizes keeps a PMTU probe, whose size is unique, in its own
/// ordinary send so its EMSGSIZE still identifies exactly that datagram.
pub(super) fn segment_run(batch: &[SendDatagram<'_>]) -> usize {
    let Some(first) = batch.first() else {
        return 0;
    };
    let size = first.payload.len();
    if size == 0 {
        return 1;
    }
    let maximum = SEGMENT_MAX_COUNT.min(SEGMENT_MAX_BYTES / size).max(1);
    batch
        .iter()
        .take(maximum)
        .take_while(|datagram| {
            datagram.payload.len() == size && datagram.destination == first.destination
        })
        .count()
}

#[derive(Debug)]
pub(super) enum SegmentedSend {
    /// Datagrams accepted by the kernel; fewer than requested on WouldBlock.
    Sent(usize),
    /// The offloaded send at `sent` was refused before transmission. Resend the
    /// tail without offload; `disable` marks a socket/path that cannot use it.
    Unsupported {
        sent: usize,
        disable: bool,
    },
    Failed {
        sent: usize,
        error: io::Error,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;

    fn datagrams<'a>(
        payloads: &'a [Vec<u8>],
        destinations: &[SocketAddr],
    ) -> Vec<SendDatagram<'a>> {
        let source: SocketAddr = "127.0.0.1:10000".parse().unwrap();
        let now = std::time::Instant::now();
        payloads
            .iter()
            .zip(destinations.iter().cycle())
            .map(|(payload, destination)| SendDatagram {
                payload,
                source,
                destination: *destination,
                due_at: now,
            })
            .collect()
    }

    fn runs(batch: &[SendDatagram<'_>]) -> Vec<usize> {
        let mut runs = Vec::new();
        let mut offset = 0;
        while offset < batch.len() {
            let run = segment_run(&batch[offset..]);
            runs.push(run);
            offset += run;
        }
        runs
    }

    #[test]
    fn segment_runs_require_equal_sizes_one_destination_and_bounded_totals() {
        let peer: SocketAddr = "127.0.0.1:20000".parse().unwrap();
        let other: SocketAddr = "127.0.0.1:30000".parse().unwrap();
        assert!(runs(&[]).is_empty());

        let mut sizes = vec![1_200; 70];
        sizes.push(1_472); // A probe-sized datagram is never coalesced.
        sizes.extend([1_200, 1_200, 40]);
        let payloads: Vec<Vec<u8>> = sizes.iter().map(|size| vec![0; *size]).collect();
        assert_eq!(
            runs(&datagrams(&payloads, &[peer])),
            [54, 16, 1, 2, 1],
            "65,000 / 1,200 bounds the first run"
        );

        let small: Vec<Vec<u8>> = vec![vec![0; 100]; 70];
        assert_eq!(runs(&datagrams(&small, &[peer])), [64, 6]);

        let alternating = datagrams(&small[..4], &[peer, other]);
        assert_eq!(runs(&alternating), [1, 1, 1, 1]);

        let empty: Vec<Vec<u8>> = vec![Vec::new(); 3];
        assert_eq!(runs(&datagrams(&empty, &[peer])), [1, 1, 1]);
    }
}
