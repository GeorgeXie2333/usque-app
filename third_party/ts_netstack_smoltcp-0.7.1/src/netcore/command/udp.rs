//! Commands for UDP sockets.

use core::{
    fmt::{Debug, Formatter},
    net::SocketAddr,
    num::NonZeroUsize,
};

use alloc::{collections::VecDeque, vec::Vec};
use bytes::Bytes;
use smoltcp::iface::SocketHandle;

use crate::netcore::command;

/// Bound for one synchronous UDP socket turn.
pub const READY_LIMIT: usize = 16;
/// Aggregate payload limit for a ready send.
pub const SEND_BYTES: usize = 64 * 1024;

/// Commands driving UDP sockets.
pub enum Command {
    /// Bind a new socket to the given endpoint.
    Bind {
        /// The endpoint to bind to.
        ///
        /// The port on this endpoint may not be unspecified.
        endpoint: SocketAddr,
    },

    /// Bind with bounded, caller-selected receive capacity. Transmit capacity
    /// continues to use the stack configuration. The core accepts at most
    /// 128 KiB and 512 packet metadata entries, and rejects zero capacity.
    BindWithReceiveBuffer {
        /// Local endpoint; the port must be nonzero.
        endpoint: SocketAddr,
        /// Receive payload bytes, in the inclusive range 1..=131072.
        receive_buffer_size: usize,
        /// Receive metadata entries, in the inclusive range 1..=512.
        receive_message_count: usize,
    },

    /// Send a message to the given endpoint.
    Send {
        /// The endpoint to send the message to.
        endpoint: SocketAddr,
        /// The message payload.
        buf: Bytes,
    },

    /// Receive a packet incoming on the socket.
    Recv {
        /// If `Some`, limit the length of the received packet to at most the contained
        /// value.
        ///
        /// If the actual received length of the packet was longer, this may lead to
        /// payload truncation, indicated by the presence of the
        /// [`Response::RecvFrom::truncated`] field.
        ///
        /// For use in emulating an API like `recv_from(&mut [u8])`, where the caller
        /// supplies the buffer.
        max_len: Option<NonZeroUsize>,
    },

    /// Send a ready prefix of at most 16 datagrams with one destination.
    SendReady {
        /// The UDP peer.
        endpoint: SocketAddr,
        /// Already available datagrams.
        packets: VecDeque<Bytes>,
    },
    /// Receive the next one to sixteen immediately available datagrams.
    RecvReady,

    /// Close the socket.
    Close,
}

impl Debug for Command {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Bind { endpoint } => f.debug_struct("Bind").field("endpoint", endpoint).finish(),
            Self::BindWithReceiveBuffer {
                endpoint,
                receive_buffer_size,
                receive_message_count,
            } => f
                .debug_struct("BindWithReceiveBuffer")
                .field("endpoint", endpoint)
                .field("receive_buffer_size", receive_buffer_size)
                .field("receive_message_count", receive_message_count)
                .finish(),
            Self::Send { endpoint, buf } => f
                .debug_struct("Send")
                .field("endpoint", endpoint)
                .field("buf_len", &buf.len())
                .finish(),
            Self::Recv { max_len } => f.debug_struct("Recv").field("max_len", max_len).finish(),
            Self::SendReady { packets, .. } => {
                f.debug_tuple("SendReady").field(&packets.len()).finish()
            }
            Self::RecvReady => f.write_str("RecvReady"),
            Self::Close => f.debug_struct("Close").finish(),
        }
    }
}

impl From<Command> for command::Command {
    fn from(value: Command) -> Self {
        command::Command::Udp(value)
    }
}

/// UDP response messages.
pub enum Response {
    /// Socket was bound successfully.
    Bound {
        /// The bound socket's handle.
        handle: SocketHandle,
        /// The local endpoint to which the socket was bound.
        local: SocketAddr,
    },
    /// At least one datagram was sent. Return only the unaccepted suffix.
    Unsent(VecDeque<Bytes>),
    /// One datagram inline and up to 15 more in socket order.
    Received((SocketAddr, Bytes), Vec<(SocketAddr, Bytes)>),
    /// A packet was received.
    RecvFrom {
        /// The remote address that sent the packet.
        remote: SocketAddr,

        /// The packet payload.
        buf: Bytes,

        /// If present, indicates that the packet held more data than is in the `buf` field,
        /// which was truncated because [`Command::Recv::max_len`] was set.
        ///
        /// The contained value is the original length of the packet before truncation.
        truncated: Option<usize>,
    },
}

impl From<Response> for command::Response {
    fn from(value: Response) -> Self {
        Self::Udp(value)
    }
}

impl Debug for Response {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Bound { handle, local } => f
                .debug_struct("Bound")
                .field("handle", handle)
                .field("local", local)
                .finish(),
            Self::Unsent(v) => f.debug_tuple("Unsent").field(&v.len()).finish(),
            Self::Received(_, v) => f.debug_tuple("Received").field(&(v.len() + 1)).finish(),
            Self::RecvFrom {
                remote,
                buf,
                truncated,
            } => f
                .debug_struct("RecvFrom")
                .field("remote", remote)
                .field("buf_len", &buf.len())
                .field("truncated", truncated)
                .finish(),
        }
    }
}
