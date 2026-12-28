//! Interactive setup follows the system network, including its active VPN.
//! Connection preparation and runtime authorization use the established WARP.
//! Sessions use platform-encrypted persistence and one-use human verification.
mod account_network;
mod api;
mod client;
mod crypto;
mod interaction;
pub(crate) mod local_agent;
mod manager;
mod nodes;
pub(crate) mod regions;
pub(crate) mod renew;
pub(crate) mod selection;
mod session;
mod system_http;
pub(crate) mod verification_proxy;
mod warp_http;
mod workflow;
pub use account_network::AccountWarpProvider;
pub use client::ClientConfig;
pub use manager::{AccountContext, Manager, Output, attach};
#[cfg(test)]
mod api_tests;
#[cfg(test)]
mod client_tests;
#[cfg(test)]
mod nodes_tests;
#[cfg(test)]
mod workflow_tests;

use async_trait::async_trait;
use std::fmt;
use tokio_util::sync::CancellationToken;
use usque_core::http_body::{AcceptEncoding, BodyError, BoundedBody};
use zeroize::Zeroizing;

/// Both system and WARP clients opt in only for the two fixed read-only
/// endpoints. In particular authentication and certificate traffic stays plain.
pub(crate) fn response_encoding(method: &http::Method, url: &str) -> AcceptEncoding {
    if *method == http::Method::GET
        && matches!(
            url.strip_prefix(usque_core::proton_vpn::API_ORIGIN),
            Some("/vpn/v2/clientconfig" | api::DIRECTORY_PATH)
        )
    {
        AcceptEncoding::Gzip
    } else {
        AcceptEncoding::Identity
    }
}

pub(crate) fn response_body(
    headers: &http::HeaderMap,
    encoding: AcceptEncoding,
    status: u16,
    limit: usize,
) -> Result<BoundedBody, BodyError> {
    let body = BoundedBody::new(headers, encoding, limit)?;
    if status == 304 {
        // Content-Encoding may describe the cached representation. No
        // member follows a 304. The API separately requires a matching GET.
        return BoundedBody::new(&http::HeaderMap::new(), AcceptEncoding::Identity, 0);
    }
    Ok(body)
}

#[derive(Clone)]
pub(super) struct Failure {
    pub reason: String,
    pub code: Option<u32>,
    pub status: Option<u16>,
}
impl Failure {
    fn new(reason: &str) -> Self {
        Self {
            reason: reason.into(),
            code: None,
            status: None,
        }
    }
    fn api(reason: &str, code: u32, status: u16) -> Self {
        Self {
            reason: reason.into(),
            code: Some(code),
            status: Some(status),
        }
    }
}
impl fmt::Debug for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProtonFailure")
            .field("reason", &self.reason)
            .field("code", &self.code)
            .field("status", &self.status)
            .finish()
    }
}
impl From<usque_core::chain_exit::ImportError> for Failure {
    fn from(value: usque_core::chain_exit::ImportError) -> Self {
        Self::new(&value.reason)
    }
}
impl From<crypto::CryptoError> for Failure {
    fn from(_: crypto::CryptoError) -> Self {
        Self::new("cryptographic_validation_failed")
    }
}

#[async_trait]
pub(super) trait Interaction: Send + Sync {
    async fn verify(
        &self,
        challenge: Zeroizing<String>,
        methods: Vec<String>,
        cancel: &CancellationToken,
    ) -> Result<(Zeroizing<String>, String), Failure>;
    async fn totp(&self, cancel: &CancellationToken) -> Result<Zeroizing<String>, Failure>;
    fn phase(&self, phase: &str);
}
