//! Separate the per-operation account grant from the short-lived relay pass.
//! Only the loopback test provider exists. No public client ID or login URL.
use super::{Error, Node};
use http::{Method, Response, StatusCode};
use tokio::time::Instant;
use uuid::Uuid;
use zeroize::Zeroizing;

/// A confirmed, operation-bound login. Never a browser session, a password,
/// an offline grant or a refresh token. Only a masked label may leave here.
pub(super) struct Login {
    pub operation: Uuid,
    pub label: String,
    pub expires: Instant,
    pub access: Zeroizing<String>,
}

impl Login {
    pub fn validate(&self, operation: Uuid) -> Result<(), Error> {
        if self.operation != operation {
            return Err(Error::Stale);
        }
        if self.expires <= Instant::now()
            || !valid_token(&self.access)
            || self.label.trim().is_empty()
            || self.label.len() > 128
            || self.label.chars().any(char::is_control)
        {
            return Err(Error::Account);
        }
        Ok(())
    }
}

pub(super) struct ProxyPass {
    pub token: Zeroizing<String>,
    pub expires: Instant,
}

pub(super) struct Relay {
    pub authority: http::uri::Authority,
    pub stream: tokio_rustls::client::TlsStream<tokio::net::TcpStream>,
}

/// The provider owns account verification, eligibility checks and authenticated
/// TLS dials. A refused entitlement must never change subscription state.
/// Pass expiry is an absolute monotonic deadline established on receipt.
#[async_trait::async_trait]
pub(super) trait Provider: Send + Sync {
    async fn login(&self, operation: Uuid) -> Result<Login, Error>;
    async fn eligible_nodes(&self, access: &str) -> Result<Vec<Node>, Error>;
    async fn guardian_token(
        &self,
        access: &str,
        method: Method,
    ) -> Result<Response<Option<ProxyPass>>, Error>;
    async fn dial(&self, node: &Node) -> Result<Relay, Error>;
}

fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.len() <= 8192 && token.bytes().all(|byte| byte.is_ascii_graphic())
}

// No refresh, activation, alternate account, relay or GET retry. Missing quota
// can be displayed as unknown. Invalid or contradictory headers are an error.
fn remaining(response: &Response<Option<ProxyPass>>) -> Result<Option<u64>, Error> {
    if !matches!(
        response.status(),
        StatusCode::OK | StatusCode::TOO_MANY_REQUESTS
    ) {
        return Err(Error::Account);
    }
    let mut values = response.headers().get_all("x-quota-remaining").iter();
    let bytes = values
        .next()
        .map(|header| {
            let raw = header.to_str().map_err(|_| Error::Account)?;
            if values.next().is_some() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(Error::Account);
            }
            raw.parse::<u64>().map_err(|_| Error::Account)
        })
        .transpose()?;
    if bytes == Some(0) {
        return Err(Error::Quota);
    }
    if response.status() == StatusCode::TOO_MANY_REQUESTS {
        return Err(Error::RateLimited);
    }
    Ok(bytes)
}

pub(super) async fn check_quota(
    provider: &dyn Provider,
    login: &Login,
) -> Result<Option<u64>, Error> {
    let response = provider.guardian_token(&login.access, Method::HEAD).await?;
    let bytes = remaining(&response)?;
    if response.body().is_some() {
        return Err(Error::Account);
    }
    Ok(bytes)
}

pub(super) async fn issue_pass(provider: &dyn Provider, login: &Login) -> Result<ProxyPass, Error> {
    let response = provider.guardian_token(&login.access, Method::GET).await?;
    remaining(&response)?;
    let pass = response.into_body().ok_or(Error::Account)?;
    if pass.expires <= Instant::now() || !valid_token(&pass.token) || pass.token == login.access {
        return Err(Error::Account);
    }
    Ok(pass)
}

#[cfg(test)]
#[test]
fn reject_malformed_or_ambiguous_quota() {
    for values in [
        vec!["-1"],
        vec!["not-a-number"],
        vec!["1", "0"],
        vec!["18446744073709551616"],
    ] {
        let mut reply = Response::builder();
        for value in values {
            reply = reply.header("X-Quota-Remaining", value);
        }
        assert_eq!(remaining(&reply.body(None).unwrap()), Err(Error::Account));
    }
}
