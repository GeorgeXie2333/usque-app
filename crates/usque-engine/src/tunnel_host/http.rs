//! Use exactly the Engine's protected control route, including the disconnected
//! activity lease that drains before a WARP session takes ownership of networking.
use super::{cloud, policy};
use crate::endpoint_subscriptions::SubscriptionFetchRoute as Route;
use reqwest::{Client, Method, Url};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

pub(super) struct Transport(pub Route);
const DENIED: &str = "TUNNEL_NETWORK_UNAVAILABLE";
const DEADLINE: Duration = Duration::from_secs(25);

impl Transport {
    pub async fn retired(&self) {
        match &self.0 {
            Route::Physical { disconnected, .. } => disconnected.cancelled().await,
            Route::Protected(_) => std::future::pending().await,
        }
    }
    pub async fn bootstrap(&self) -> std::io::Result<Box<dyn super::bridge::Stream>> {
        Ok(match &self.0 {
            Route::Physical { .. } => {
                Box::new(tokio::net::TcpStream::connect(("api.cftunnel.com", 443)).await?)
            }
            Route::Protected(warp) => Box::new(warp.tunnel_bootstrap().await?),
        })
    }
    pub async fn package(&self, filename: &str) -> Result<Vec<u8>, String> {
        let version = env!("CARGO_PKG_VERSION");
        let mut url = format!(
            "https://github.com/GeorgeXie2333/usque-app/releases/download/v{version}/{filename}"
        );
        for step in 0..=1 {
            let reply = async {
                match &self.0 {
                    Route::Physical { .. } => {
                        direct("GET", &url, None, &[], super::component::LIMIT).await
                    }
                    Route::Protected(warp) => warp
                        .tunnel_component(&url, &CancellationToken::new())
                        .await
                        .map_err(|_| DENIED.to_string()),
                }
            };
            let (status, location, data) = tokio::select! {
                biased;
                _=self.retired()=>return Err(DENIED.into()),
                r=reply=>r?,
            };
            if status == 200 {
                return Ok(data);
            }
            if step != 0 || !matches!(status, 301 | 302 | 303 | 307 | 308) {
                return Err("TUNNEL_DOWNLOAD_FAILED".into());
            }
            url = location.ok_or(DENIED)?;
            let parsed = Url::parse(&url).map_err(|_| DENIED)?;
            if parsed.scheme() != "https"
                || parsed.host_str() != Some("release-assets.githubusercontent.com")
                || parsed.port().is_some()
                || !parsed.username().is_empty()
                || parsed.password().is_some()
                || parsed.fragment().is_some()
            {
                return Err(DENIED.into());
            }
        }
        Err(DENIED.into())
    }
}

#[async_trait::async_trait]
impl cloud::Http for Transport {
    async fn request(
        &self,
        method: &'static str,
        host: &str,
        path: &str,
        bearer: Option<&str>,
        body: &[u8],
    ) -> Result<(u16, Vec<u8>), String> {
        let api = host == "api.cloudflare.com"
            && path.starts_with("/client/v4/")
            && bearer.is_some_and(|b| !b.is_empty());
        let jwks = host
            .strip_suffix(".cloudflareaccess.com")
            .is_some_and(policy::label)
            && path == "/cdn-cgi/access/certs"
            && method == "GET"
            && bearer.is_none();
        if !(api || jwks)
            || path.contains(['#', '\\', '\r', '\n'])
            || body.len() > 2 * 1024 * 1024
            || !matches!(method, "GET" | "POST" | "PUT" | "DELETE" | "PATCH")
        {
            return Err(DENIED.into());
        }
        let url = format!("https://{host}{path}");
        let send = async {
            match &self.0 {
                Route::Protected(warp) => {
                    let cancel = CancellationToken::new();
                    if let Some(token) = bearer {
                        let (status, bytes) = warp
                            .tunnel_api(method, &url, token, body, &cancel)
                            .await
                            .map_err(|_| DENIED)?;
                        Ok((status, bytes.to_vec()))
                    } else {
                        let data = warp
                            .get_https_bounded(&url, 128 * 1024, 0, DEADLINE, &cancel)
                            .await
                            .map_err(|_| DENIED)?;
                        Ok((200, data))
                    }
                }
                Route::Physical { .. } => {
                    let (code, _, data) =
                        direct(method, &url, bearer, body, 2 * 1024 * 1024).await?;
                    Ok((code, data))
                }
            }
        };
        tokio::select! {
            biased;
            _=self.retired()=>Err(DENIED.into()),
            r=send=>r,
        }
    }
}

async fn direct(
    method: &str,
    url: &str,
    bearer: Option<&str>,
    body: &[u8],
    max: usize,
) -> Result<(u16, Option<String>, Vec<u8>), String> {
    let client = Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(if max > 2 * 1024 * 1024 {
            Duration::from_secs(120)
        } else {
            DEADLINE
        })
        .user_agent(concat!("Usque/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| DENIED)?;
    let mut req = client.request(
        Method::from_bytes(method.as_bytes()).map_err(|_| DENIED)?,
        url,
    );
    if let Some(token) = bearer {
        req = req.bearer_auth(token)
    }
    if !body.is_empty() {
        req = req
            .header("Content-Type", "application/json")
            .body(body.to_vec())
    }
    let mut res = req.send().await.map_err(|_| DENIED)?;
    let status = res.status().as_u16();
    let location = res
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    if res.content_length().is_some_and(|n| n > max as u64) {
        return Err(DENIED.into());
    }
    let mut bytes = Zeroizing::new(Vec::new());
    while let Some(chunk) = res.chunk().await.map_err(|_| DENIED)? {
        if chunk.len() > max.saturating_sub(bytes.len()) {
            return Err(DENIED.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok((status, location, std::mem::take(&mut *bytes)))
}
