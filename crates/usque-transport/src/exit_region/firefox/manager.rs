//! Account-scoped Firefox IP Protection manager for Desktop IPC and Android JNI.
//!
//! Coordinates interactive sign-in jobs (direct email/password + 2FA/unblock,
//! or in-app WebChannel browser sign-in), encrypted `refresh_token` persistence,
//! automatic token refresh & Guardian activation, Remote Settings server list
//! fetching, and live Smart WARP pool binding.
use super::{
    CountryPool, Error, NOTICE_VERSION, Node, Session,
    fxa::{self, OAUTH_SCOPE},
    guardian::{Login, Provider, ProxyPass, Relay},
    mozilla::{ApiError, MozillaClient},
    oauth,
    store::{SessionStore, StoredSession},
};
use crate::{MasqueTlsIdentity, SocketProtector};
use http::{Method, Response, StatusCode};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use usque_core::chain_exit::store::ProfileCipher;
use uuid::Uuid;
use zeroize::Zeroizing;

pub const MAX_INPUT_BYTES: usize = 16 * 1024;
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const REFRESH_LEAD_SECS: i64 = 120;
const MAX_CODE_ATTEMPTS: usize = 5;
const BROWSER_POLL_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoolSnapshot {
    pub profile_id: String,
    pub version: u32,
    pub masked_account: String,
    pub remaining_bytes: Option<u64>,
    pub countries: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommandResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool: Option<PoolSnapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser_login_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CommandRequest {
    pub action: String,
    #[serde(default)]
    pub profile_id: Option<Uuid>,
    #[serde(default)]
    pub accepted_version: Option<u32>,
    #[serde(default)]
    pub job_id: Option<String>,
}

impl CommandRequest {
    pub fn parse(raw: &str) -> Result<Self, &'static str> {
        if raw.len() > 8 * 1024 {
            return Err("firefox_invalid_request");
        }
        serde_json::from_str(raw).map_err(|_| "firefox_invalid_request")
    }
}

#[derive(Deserialize)]
struct PasswordInput {
    email: String,
    password: String,
}

#[derive(Deserialize)]
struct BrowserInput {
    #[serde(default)]
    email: String,
    session_token: String,
}

#[derive(Deserialize)]
struct CodeInput {
    code: String,
}

struct LiveCredentials {
    stored: StoredSession,
}

/// Live Mozilla `Provider` attached to an active `CountryPool`.
/// Automatically refreshes expired OAuth access tokens with `refresh_token`,
/// activates Guardian on 403 once, and persists refreshed tokens via `SessionStore`.
struct LiveMozillaProvider {
    client: MozillaClient,
    store: Arc<SessionStore>,
    protector: Arc<Mutex<Option<Arc<dyn SocketProtector>>>>,
    creds: tokio::sync::Mutex<LiveCredentials>,
    remaining_bytes: Arc<Mutex<Option<u64>>>,
}

impl LiveMozillaProvider {
    fn now_unix() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    async fn current_access(
        &self,
        force_refresh: bool,
        protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<Zeroizing<String>, Error> {
        let mut guard = self.creds.lock().await;
        let now = Self::now_unix();
        if !force_refresh && guard.stored.expires_at_unix > now + REFRESH_LEAD_SECS {
            return Ok(Zeroizing::new(guard.stored.access_token.clone()));
        }
        let tokens = self
            .client
            .fxa_refresh_token_protected(&guard.stored.refresh_token, protector)
            .await
            .map_err(|e| e.to_firefox_error())?;
        guard.stored.access_token = tokens.access_token.as_str().to_owned();
        if let Some(refresh) = tokens.refresh_token {
            guard.stored.refresh_token = refresh.as_str().to_owned();
        }
        guard.stored.expires_at_unix = now.saturating_add(tokens.expires_in as i64);
        guard.stored.scope = tokens.scope;
        let _ = self.store.save(&guard.stored);
        Ok(Zeroizing::new(guard.stored.access_token.clone()))
    }

    fn resolve_protector(
        &self,
        explicit: Option<&Arc<dyn SocketProtector>>,
    ) -> Option<Arc<dyn SocketProtector>> {
        explicit
            .cloned()
            .or_else(|| self.protector.lock().ok().and_then(|g| g.clone()))
    }
}

#[async_trait::async_trait]
impl Provider for LiveMozillaProvider {
    fn registration(&self) -> oauth::Registration {
        oauth::Registration {
            client_id: fxa::FIREFOX_CLIENT_ID,
            authorization: fxa::FXA_AUTH_BASE,
            token: fxa::FXA_OAUTH_TOKEN_URL,
            redirect: fxa::BROWSER_LOGIN_URL,
            scope: OAUTH_SCOPE,
        }
    }

    async fn authorize(&self, _url: url::Url) -> Result<Zeroizing<String>, Error> {
        Err(Error::Account)
    }

    async fn token_channel(
        &self,
        _authority: &http::uri::Authority,
    ) -> Result<Box<dyn oauth::Channel>, Error> {
        Err(Error::Account)
    }

    async fn eligible_nodes(&self, _access: &str) -> Result<(String, Vec<Node>), Error> {
        let protector = self.resolve_protector(None);
        let nodes = self
            .client
            .fetch_server_list_protected(protector.as_ref())
            .await
            .map_err(|e| e.to_firefox_error())?;
        let label = self.creds.lock().await.stored.masked_account.clone();
        Ok((label, nodes))
    }

    async fn guardian_token(
        &self,
        _access: &str,
        method: Method,
        explicit_protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<Response<Option<ProxyPass>>, Error> {
        let protector = self.resolve_protector(explicit_protector);
        let mut access = self.current_access(false, protector.as_ref()).await?;
        let mut refreshed = false;
        let mut activated = false;
        loop {
            match method {
                Method::HEAD => match self
                    .client
                    .guardian_check_quota_protected(&access, !activated, protector.as_ref())
                    .await
                {
                    Ok(quota) => {
                        if let Ok(mut slot) = self.remaining_bytes.lock() {
                            *slot = quota.remaining_bytes;
                        }
                        let mut builder = Response::builder().status(StatusCode::OK);
                        if let Some(bytes) = quota.remaining_bytes {
                            builder = builder.header("X-Quota-Remaining", bytes);
                        }
                        return builder.body(None).map_err(|_| Error::Account);
                    }
                    Err(ApiError::TokenInvalid) if !refreshed => {
                        refreshed = true;
                        access = self.current_access(true, protector.as_ref()).await?;
                    }
                    Err(ApiError::NotEntitled) if !activated => {
                        activated = true;
                        self.client
                            .guardian_activate_protected(&access, protector.as_ref())
                            .await
                            .map_err(|e| e.to_firefox_error())?;
                    }
                    Err(ApiError::Network) => return Err(Error::Proxy),
                    Err(e) => return Err(e.to_firefox_error()),
                },
                Method::GET => match self
                    .client
                    .guardian_issue_pass_protected(&access, protector.as_ref())
                    .await
                {
                    Ok((pass, quota)) => {
                        if let Ok(mut slot) = self.remaining_bytes.lock() {
                            *slot = quota.remaining_bytes;
                        }
                        let mut builder = Response::builder().status(StatusCode::OK);
                        if let Some(bytes) = quota.remaining_bytes {
                            builder = builder.header("X-Quota-Remaining", bytes);
                        }
                        return builder.body(Some(pass)).map_err(|_| Error::Account);
                    }
                    Err(ApiError::TokenInvalid) if !refreshed => {
                        refreshed = true;
                        access = self.current_access(true, protector.as_ref()).await?;
                    }
                    Err(ApiError::NotEntitled) if !activated => {
                        activated = true;
                        self.client
                            .guardian_activate_protected(&access, protector.as_ref())
                            .await
                            .map_err(|e| e.to_firefox_error())?;
                    }
                    Err(ApiError::Network) => return Err(Error::Proxy),
                    Err(e) => return Err(e.to_firefox_error()),
                },
                _ => return Err(Error::Account),
            }
        }
    }

    async fn dial(
        &self,
        node: &Node,
        explicit_protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<Relay, Error> {
        let protector = self.resolve_protector(explicit_protector);
        self.client.dial_relay(node, protector.as_ref()).await
    }
}

struct ActivePool {
    pool: CountryPool,
    remaining_bytes: Arc<Mutex<Option<u64>>>,
}

impl ActivePool {
    fn snapshot(&self, profile_id: Uuid) -> Option<PoolSnapshot> {
        let countries = self.pool.counts(profile_id);
        if countries.is_empty() {
            return None;
        }
        let remaining_bytes = self
            .remaining_bytes
            .lock()
            .ok()
            .and_then(|g| *g)
            .or(self.pool.remaining_bytes);
        Some(PoolSnapshot {
            profile_id: profile_id.to_string(),
            version: NOTICE_VERSION,
            masked_account: self.pool.account_label.clone(),
            remaining_bytes,
            countries,
        })
    }
}

struct SignInJob {
    profile_id: Uuid,
    state: Mutex<JobState>,
    input_tx: mpsc::Sender<Zeroizing<String>>,
    cancel: CancellationToken,
}

#[derive(Clone)]
struct JobState {
    step: String,
    error: Option<String>,
    pool: Option<PoolSnapshot>,
}

pub struct FirefoxManager {
    client: MozillaClient,
    store: Arc<SessionStore>,
    protector: Arc<Mutex<Option<Arc<dyn SocketProtector>>>>,
    pools: Mutex<HashMap<Uuid, ActivePool>>,
    jobs: Mutex<HashMap<String, Arc<SignInJob>>>,
}

impl FirefoxManager {
    pub fn new(root: PathBuf, cipher: Arc<dyn ProfileCipher>) -> Self {
        Self {
            client: MozillaClient::new(),
            store: Arc::new(SessionStore::new(&root, cipher)),
            protector: Arc::new(Mutex::new(None)),
            pools: Mutex::new(HashMap::new()),
            jobs: Mutex::new(HashMap::new()),
        }
    }

    #[cfg(test)]
    pub(super) fn with_client(
        root: PathBuf,
        cipher: Arc<dyn ProfileCipher>,
        client: MozillaClient,
    ) -> Self {
        Self {
            client,
            store: Arc::new(SessionStore::new(&root, cipher)),
            protector: Arc::new(Mutex::new(None)),
            pools: Mutex::new(HashMap::new()),
            jobs: Mutex::new(HashMap::new()),
        }
    }

    pub fn set_socket_protector(&self, protector: Option<Arc<dyn SocketProtector>>) {
        if let Ok(mut guard) = self.protector.lock() {
            *guard = protector;
        }
    }

    /// Bind an enrolled Firefox pool for `profile_id` into `identity` for Smart WARP.
    pub fn bind_identity(&self, profile_id: Uuid, identity: &mut MasqueTlsIdentity) {
        if let Ok(pools) = self.pools.lock()
            && let Some(active) = pools.get(&profile_id)
        {
            identity.bind_smart_firefox(&active.pool);
        }
    }

    /// Ensure any persisted session for `profile_id` is hydrated into memory before connecting.
    pub async fn ensure_hydrated(&self, profile_id: Uuid) {
        if self.current_snapshot(profile_id).is_some() {
            return;
        }
        let _ = self.restore_persisted(profile_id).await;
    }

    pub fn revoke_profile(&self, profile_id: Uuid) {
        if let Ok(mut pools) = self.pools.lock()
            && let Some(active) = pools.remove(&profile_id)
        {
            active.pool.revoke();
        }
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.retain(|_, job| {
                if job.profile_id == profile_id {
                    job.cancel.cancel();
                    false
                } else {
                    true
                }
            });
        }
    }

    pub fn clear_all(&self) {
        if let Ok(mut pools) = self.pools.lock() {
            for (_, active) in pools.drain() {
                active.pool.revoke();
            }
        }
        if let Ok(mut jobs) = self.jobs.lock() {
            for (_, job) in jobs.drain() {
                job.cancel.cancel();
            }
        }
    }

    fn current_snapshot(&self, profile_id: Uuid) -> Option<PoolSnapshot> {
        let mut pools = self.pools.lock().ok()?;
        let active = pools.get(&profile_id)?;
        match active.snapshot(profile_id) {
            Some(snap) => Some(snap),
            None => {
                if let Some(expired) = pools.remove(&profile_id) {
                    expired.pool.revoke();
                }
                None
            }
        }
    }

    async fn restore_persisted(&self, profile_id: Uuid) -> Result<Option<PoolSnapshot>, ApiError> {
        let Ok(Some(mut stored)) = self.store.load(profile_id) else {
            return Ok(None);
        };
        let protector = self.protector.lock().ok().and_then(|g| g.clone());
        let now = LiveMozillaProvider::now_unix();
        if stored.expires_at_unix <= now + REFRESH_LEAD_SECS {
            match self
                .client
                .fxa_refresh_token_protected(&stored.refresh_token, protector.as_ref())
                .await
            {
                Ok(tokens) => {
                    stored.access_token = tokens.access_token.as_str().to_owned();
                    if let Some(refresh) = tokens.refresh_token {
                        stored.refresh_token = refresh.as_str().to_owned();
                    }
                    stored.expires_at_unix = now.saturating_add(tokens.expires_in as i64);
                    stored.scope = tokens.scope;
                    let _ = self.store.save(&stored);
                }
                Err(ApiError::Fxa(e)) if e.is_reauth_required() => {
                    let _ = self.store.delete(profile_id);
                    return Err(ApiError::TokenInvalid);
                }
                Err(err) => return Err(err),
            }
        }
        let snapshot = self.activate_stored_session(stored).await?;
        Ok(Some(snapshot))
    }

    async fn activate_stored_session(
        &self,
        mut stored: StoredSession,
    ) -> Result<PoolSnapshot, ApiError> {
        let profile_id = stored.profile_id;
        let protector = self.protector.lock().ok().and_then(|g| g.clone());
        self.client
            .refresh_firefox_version_protected(protector.as_ref())
            .await;
        let quota = match self
            .client
            .guardian_check_quota_protected(&stored.access_token, true, protector.as_ref())
            .await
        {
            Ok(q) => q,
            Err(ApiError::TokenInvalid) => {
                let tokens = self
                    .client
                    .fxa_refresh_token_protected(&stored.refresh_token, protector.as_ref())
                    .await?;
                let now = LiveMozillaProvider::now_unix();
                stored.access_token = tokens.access_token.as_str().to_owned();
                if let Some(refresh) = tokens.refresh_token {
                    stored.refresh_token = refresh.as_str().to_owned();
                }
                stored.expires_at_unix = now.saturating_add(tokens.expires_in as i64);
                stored.scope = tokens.scope;
                let _ = self.store.save(&stored);
                self.client
                    .guardian_check_quota_protected(&stored.access_token, true, protector.as_ref())
                    .await?
            }
            Err(e) => return Err(e),
        };
        let nodes = self
            .client
            .fetch_server_list_protected(protector.as_ref())
            .await?;
        super::validate_nodes(&nodes).map_err(|_| ApiError::Protocol)?;

        let remaining_slot = Arc::new(Mutex::new(quota.remaining_bytes));
        let label = stored.masked_account.clone();
        let access_copy = Zeroizing::new(stored.access_token.clone());
        let provider = LiveMozillaProvider {
            client: self.client.clone(),
            store: self.store.clone(),
            protector: self.protector.clone(),
            creds: tokio::sync::Mutex::new(LiveCredentials {
                stored: stored.clone(),
            }),
            remaining_bytes: remaining_slot.clone(),
        };
        // Persisted sessions auto-refresh via `LiveMozillaProvider`, so give the
        // in-memory `Session` a long monotonic horizon (30 days) while still
        // respecting immediate revocation on logout/removal/quota exhaustion.
        let expires = Instant::now() + Duration::from_secs(30 * 24 * 60 * 60);
        let session = Arc::new(Session {
            profile_id,
            provider: Box::new(provider),
            expires,
            login: Mutex::new(Some(Arc::new(Login {
                expires,
                access: access_copy,
            }))),
            nodes,
            revoked: CancellationToken::new(),
        });
        let pool = CountryPool {
            session,
            account_label: label,
            remaining_bytes: quota.remaining_bytes,
        };
        let active = ActivePool {
            pool,
            remaining_bytes: remaining_slot,
        };
        let snapshot = active.snapshot(profile_id).ok_or(ApiError::Protocol)?;
        if let Ok(mut pools) = self.pools.lock()
            && let Some(old) = pools.insert(profile_id, active)
        {
            old.pool.revoke();
        }
        Ok(snapshot)
    }

    pub async fn handle_command(
        self: &Arc<Self>,
        request: CommandRequest,
        sensitive_input: Zeroizing<Vec<u8>>,
    ) -> CommandResponse {
        match request.action.as_str() {
            "status" => {
                let Some(profile_id) = request.profile_id.filter(|id| !id.is_nil()) else {
                    return CommandResponse {
                        error: Some("firefox_selection_changed".into()),
                        ..Default::default()
                    };
                };
                if let Some(pool) = self.current_snapshot(profile_id) {
                    return CommandResponse {
                        pool: Some(pool),
                        browser_login_url: Some(fxa::BROWSER_LOGIN_URL.to_owned()),
                        user_agent: Some(self.client.user_agent()),
                        ..Default::default()
                    };
                }
                match self.restore_persisted(profile_id).await {
                    Ok(pool) => CommandResponse {
                        pool,
                        browser_login_url: Some(fxa::BROWSER_LOGIN_URL.to_owned()),
                        user_agent: Some(self.client.user_agent()),
                        ..Default::default()
                    },
                    Err(err) => CommandResponse {
                        error: Some(map_api_error(&err).into()),
                        browser_login_url: Some(fxa::BROWSER_LOGIN_URL.to_owned()),
                        user_agent: Some(self.client.user_agent()),
                        ..Default::default()
                    },
                }
            }
            "login_password" => {
                if request.accepted_version != Some(NOTICE_VERSION) {
                    return CommandResponse {
                        error: Some("firefox_consent_required".into()),
                        ..Default::default()
                    };
                }
                let Some(profile_id) = request.profile_id.filter(|id| !id.is_nil()) else {
                    return CommandResponse {
                        error: Some("firefox_selection_changed".into()),
                        ..Default::default()
                    };
                };
                let Ok(input) = serde_json::from_slice::<PasswordInput>(&sensitive_input) else {
                    return CommandResponse {
                        error: Some("firefox_account_unavailable".into()),
                        ..Default::default()
                    };
                };
                let email = fxa::normalize_email(&input.email);
                let password = Zeroizing::new(input.password);
                if email.is_empty() || password.is_empty() {
                    return CommandResponse {
                        error: Some("firefox_account_unavailable".into()),
                        ..Default::default()
                    };
                }
                let job_id = self.spawn_password_job(profile_id, email, password);
                CommandResponse {
                    job_id: Some(job_id),
                    step: Some("working".into()),
                    ..Default::default()
                }
            }
            "login_browser" => {
                if request.accepted_version != Some(NOTICE_VERSION) {
                    return CommandResponse {
                        error: Some("firefox_consent_required".into()),
                        ..Default::default()
                    };
                }
                let Some(profile_id) = request.profile_id.filter(|id| !id.is_nil()) else {
                    return CommandResponse {
                        error: Some("firefox_selection_changed".into()),
                        ..Default::default()
                    };
                };
                let Ok(input) = serde_json::from_slice::<BrowserInput>(&sensitive_input) else {
                    return CommandResponse {
                        error: Some("firefox_account_unavailable".into()),
                        ..Default::default()
                    };
                };
                let Some(session_token) = fxa::validate_session_token(&input.session_token) else {
                    return CommandResponse {
                        error: Some("firefox_account_unavailable".into()),
                        ..Default::default()
                    };
                };
                let email = fxa::normalize_email(&input.email);
                let job_id = self.spawn_browser_job(profile_id, email, session_token);
                CommandResponse {
                    job_id: Some(job_id),
                    step: Some("working".into()),
                    ..Default::default()
                }
            }
            "submit_code" => {
                let Some(job_id) = request.job_id else {
                    return CommandResponse {
                        error: Some("firefox_selection_changed".into()),
                        ..Default::default()
                    };
                };
                let Ok(input) = serde_json::from_slice::<CodeInput>(&sensitive_input) else {
                    return CommandResponse {
                        error: Some("firefox_account_unavailable".into()),
                        ..Default::default()
                    };
                };
                let job = self
                    .jobs
                    .lock()
                    .ok()
                    .and_then(|jobs| jobs.get(&job_id).cloned());
                let Some(job) = job else {
                    return CommandResponse {
                        error: Some("firefox_selection_changed".into()),
                        ..Default::default()
                    };
                };
                let _ = job.input_tx.try_send(Zeroizing::new(input.code));
                let snap = job.state.lock().map(|g| g.clone()).unwrap_or(JobState {
                    step: "working".into(),
                    error: None,
                    pool: None,
                });
                CommandResponse {
                    job_id: Some(job_id),
                    step: Some(snap.step),
                    error: snap.error,
                    pool: snap.pool,
                    ..Default::default()
                }
            }
            "poll" => {
                let Some(job_id) = request.job_id else {
                    return CommandResponse {
                        error: Some("firefox_selection_changed".into()),
                        ..Default::default()
                    };
                };
                let job = self
                    .jobs
                    .lock()
                    .ok()
                    .and_then(|jobs| jobs.get(&job_id).cloned());
                let Some(job) = job else {
                    return CommandResponse {
                        error: Some("firefox_selection_changed".into()),
                        ..Default::default()
                    };
                };
                let snap = job.state.lock().map(|g| g.clone()).unwrap_or(JobState {
                    step: "failed".into(),
                    error: Some("firefox_account_unavailable".into()),
                    pool: None,
                });
                if matches!(snap.step.as_str(), "done" | "failed" | "cancelled")
                    && let Ok(mut jobs) = self.jobs.lock()
                {
                    jobs.remove(&job_id);
                }
                CommandResponse {
                    job_id: Some(job_id),
                    step: Some(snap.step),
                    error: snap.error,
                    pool: snap.pool,
                    ..Default::default()
                }
            }
            "cancel" => {
                if let Some(job_id) = request.job_id
                    && let Ok(mut jobs) = self.jobs.lock()
                    && let Some(job) = jobs.remove(&job_id)
                {
                    job.cancel.cancel();
                }
                CommandResponse::default()
            }
            "remove" => {
                if let Some(profile_id) = request.profile_id.filter(|id| !id.is_nil()) {
                    self.revoke_profile(profile_id);
                    let _ = self.store.delete(profile_id);
                }
                CommandResponse::default()
            }
            _ => CommandResponse {
                error: Some("firefox_invalid_request".into()),
                ..Default::default()
            },
        }
    }

    fn create_job(
        &self,
        profile_id: Uuid,
    ) -> (String, Arc<SignInJob>, mpsc::Receiver<Zeroizing<String>>) {
        let (tx, rx) = mpsc::channel(4);
        let job_id = Uuid::new_v4().to_string();
        let job = Arc::new(SignInJob {
            profile_id,
            state: Mutex::new(JobState {
                step: "working".into(),
                error: None,
                pool: None,
            }),
            input_tx: tx,
            cancel: CancellationToken::new(),
        });
        if let Ok(mut jobs) = self.jobs.lock() {
            // Cancel any previous in-flight sign-in for the same profile.
            jobs.retain(|_, existing| {
                if existing.profile_id == profile_id {
                    existing.cancel.cancel();
                    false
                } else {
                    true
                }
            });
            jobs.insert(job_id.clone(), job.clone());
        }
        (job_id, job, rx)
    }

    fn set_job_state(job: &SignInJob, step: &str, error: Option<&str>, pool: Option<PoolSnapshot>) {
        if let Ok(mut state) = job.state.lock() {
            state.step = step.to_owned();
            state.error = error.map(str::to_owned);
            state.pool = pool;
        }
    }

    fn spawn_password_job(
        self: &Arc<Self>,
        profile_id: Uuid,
        email: String,
        password: Zeroizing<String>,
    ) -> String {
        let (job_id, job, mut rx) = self.create_job(profile_id);
        let manager = self.clone();
        tokio::spawn(async move {
            let result = tokio::select! {
                biased;
                _ = job.cancel.cancelled() => Err("firefox_cancelled".to_owned()),
                _ = tokio::time::sleep(SIGN_IN_TIMEOUT) => Err("firefox_timeout".to_owned()),
                res = manager.run_password_flow(profile_id, &job, &mut rx, email, password) => res,
            };
            match result {
                Ok(pool) => Self::set_job_state(&job, "done", None, Some(pool)),
                Err(code) if code == "firefox_cancelled" => {
                    Self::set_job_state(&job, "cancelled", Some(&code), None)
                }
                Err(code) => Self::set_job_state(&job, "failed", Some(&code), None),
            }
        });
        job_id
    }

    async fn run_password_flow(
        &self,
        profile_id: Uuid,
        job: &SignInJob,
        rx: &mut mpsc::Receiver<Zeroizing<String>>,
        email: String,
        password: Zeroizing<String>,
    ) -> Result<PoolSnapshot, String> {
        let mut login = match self.client.fxa_login(&email, &password, None).await {
            Ok(reply) => reply,
            Err(ApiError::Fxa(ref f)) if f.errno == Some(fxa::FXA_ERRNO_REQUEST_BLOCKED) => {
                self.client
                    .fxa_send_unblock_code(&email)
                    .await
                    .map_err(|e| map_api_error(&e).to_owned())?;
                let mut attempts = 0;
                loop {
                    Self::set_job_state(
                        job,
                        "need_unblock_code",
                        if attempts > 0 {
                            Some("firefox_wrong_code")
                        } else {
                            None
                        },
                        None,
                    );
                    let code = rx
                        .recv()
                        .await
                        .ok_or_else(|| "firefox_cancelled".to_owned())?;
                    Self::set_job_state(job, "working", None, None);
                    match self.client.fxa_login(&email, &password, Some(&code)).await {
                        Ok(reply) => break reply,
                        Err(ApiError::Fxa(_)) if attempts + 1 < MAX_CODE_ATTEMPTS => {
                            attempts += 1;
                        }
                        Err(e) => return Err(map_api_error(&e).to_owned()),
                    }
                }
            }
            Err(e) => return Err(map_api_error(&e).to_owned()),
        };

        let session_token = login.session_token.clone();
        let outcome = async {
            if !login.verified {
                match login.verification_method.as_str() {
                    "totp-2fa" => {
                        let mut attempts = 0;
                        loop {
                            Self::set_job_state(
                                job,
                                "need_totp",
                                if attempts > 0 {
                                    Some("firefox_wrong_code")
                                } else {
                                    None
                                },
                                None,
                            );
                            let code = rx
                                .recv()
                                .await
                                .ok_or_else(|| "firefox_cancelled".to_owned())?;
                            Self::set_job_state(job, "working", None, None);
                            match self.client.fxa_verify_totp(&session_token, &code).await {
                                Ok(true) => break,
                                Ok(false) | Err(ApiError::Fxa(_))
                                    if attempts + 1 < MAX_CODE_ATTEMPTS =>
                                {
                                    attempts += 1;
                                }
                                Ok(false) => return Err("firefox_wrong_code".to_owned()),
                                Err(e) => return Err(map_api_error(&e).to_owned()),
                            }
                        }
                    }
                    "email-2fa" => {
                        let mut attempts = 0;
                        loop {
                            Self::set_job_state(
                                job,
                                "need_email_code",
                                if attempts > 0 {
                                    Some("firefox_wrong_code")
                                } else {
                                    None
                                },
                                None,
                            );
                            let code = rx
                                .recv()
                                .await
                                .ok_or_else(|| "firefox_cancelled".to_owned())?;
                            Self::set_job_state(job, "working", None, None);
                            match self
                                .client
                                .fxa_verify_email_code(&session_token, &code)
                                .await
                            {
                                Ok(()) => break,
                                Err(ApiError::Fxa(_)) if attempts + 1 < MAX_CODE_ATTEMPTS => {
                                    attempts += 1;
                                }
                                Err(e) => return Err(map_api_error(&e).to_owned()),
                            }
                        }
                    }
                    _ => {
                        // Email link confirmation: poll recovery_email/status while also
                        // accepting a manual "continue" ping from the UI.
                        Self::set_job_state(job, "need_email_link", None, None);
                        loop {
                            match self.client.fxa_session_verified(&session_token).await {
                                Ok(true) => break,
                                Ok(false) => {}
                                Err(ApiError::Fxa(ref f)) if f.is_reauth_required() => {
                                    return Err("firefox_account_unavailable".to_owned());
                                }
                                Err(_) => {}
                            }
                            tokio::select! {
                                _ = tokio::time::sleep(BROWSER_POLL_INTERVAL) => {}
                                msg = rx.recv() => {
                                    if msg.is_none() {
                                        return Err("firefox_cancelled".to_owned());
                                    }
                                }
                            }
                        }
                        Self::set_job_state(job, "working", None, None);
                    }
                }
                login.verified = true;
            }
            self.finish_session_exchange(profile_id, &login.email, &session_token)
                .await
        }
        .await;
        // Always destroy the temporary FxA session token so it never lingers as "unknown".
        self.client.fxa_destroy_session(&session_token).await;
        outcome
    }

    fn spawn_browser_job(
        self: &Arc<Self>,
        profile_id: Uuid,
        email: String,
        session_token: Zeroizing<String>,
    ) -> String {
        let (job_id, job, _rx) = self.create_job(profile_id);
        let manager = self.clone();
        tokio::spawn(async move {
            let result = tokio::select! {
                biased;
                _ = job.cancel.cancelled() => Err("firefox_cancelled".to_owned()),
                _ = tokio::time::sleep(SIGN_IN_TIMEOUT) => Err("firefox_timeout".to_owned()),
                res = manager.run_browser_flow(profile_id, email, session_token) => res,
            };
            match result {
                Ok(pool) => Self::set_job_state(&job, "done", None, Some(pool)),
                Err(code) if code == "firefox_cancelled" => {
                    Self::set_job_state(&job, "cancelled", Some(&code), None)
                }
                Err(code) => Self::set_job_state(&job, "failed", Some(&code), None),
            }
        });
        job_id
    }

    async fn run_browser_flow(
        &self,
        profile_id: Uuid,
        email: String,
        session_token: Zeroizing<String>,
    ) -> Result<PoolSnapshot, String> {
        let outcome = async {
            loop {
                match self.client.fxa_session_verified(&session_token).await {
                    Ok(true) => break,
                    Ok(false) => tokio::time::sleep(BROWSER_POLL_INTERVAL).await,
                    Err(ApiError::Fxa(ref f)) if f.errno.is_some() => {
                        return Err(map_api_error(&ApiError::Fxa(f.clone())).to_owned());
                    }
                    Err(_) => tokio::time::sleep(BROWSER_POLL_INTERVAL).await,
                }
            }
            self.finish_session_exchange(profile_id, &email, &session_token)
                .await
        }
        .await;
        self.client.fxa_destroy_session(&session_token).await;
        outcome
    }

    async fn finish_session_exchange(
        &self,
        profile_id: Uuid,
        email: &str,
        session_token: &str,
    ) -> Result<PoolSnapshot, String> {
        let mut tokens = None;
        let mut last_err = ApiError::Protocol;
        for attempt in 0..6 {
            match self
                .client
                .fxa_exchange_session_for_oauth(session_token)
                .await
            {
                Ok(t) => {
                    tokens = Some(t);
                    break;
                }
                Err(ApiError::Fxa(e)) if e.is_unconfirmed_session() && attempt < 5 => {
                    last_err = ApiError::Fxa(e);
                    tokio::time::sleep(BROWSER_POLL_INTERVAL).await;
                }
                Err(e) => {
                    last_err = e;
                    break;
                }
            }
        }
        let tokens = tokens.ok_or_else(|| map_api_error(&last_err).to_owned())?;
        let refresh_token = tokens
            .refresh_token
            .ok_or_else(|| "firefox_account_unavailable".to_owned())?;
        let device_id = self
            .client
            .fxa_register_device(&refresh_token, None)
            .await
            .ok()
            .flatten();
        let now = LiveMozillaProvider::now_unix();
        let stored = StoredSession {
            version: 1,
            profile_id,
            accepted_version: NOTICE_VERSION,
            masked_account: fxa::mask_account(email),
            access_token: tokens.access_token.as_str().to_owned(),
            refresh_token: refresh_token.as_str().to_owned(),
            expires_at_unix: now.saturating_add(tokens.expires_in as i64),
            scope: tokens.scope,
            device_id,
        };
        let snapshot = self
            .activate_stored_session(stored.clone())
            .await
            .map_err(|e| map_api_error(&e).to_owned())?;
        self.store
            .save(&stored)
            .map_err(|_| "firefox_account_unavailable".to_owned())?;
        Ok(snapshot)
    }
}

fn map_api_error(error: &ApiError) -> &'static str {
    match error {
        ApiError::QuotaExhausted => "firefox_quota_exhausted",
        ApiError::RateLimited => "firefox_rate_limited",
        ApiError::RegionUnavailable => "firefox_region_unavailable",
        ApiError::Blocked406 => "firefox_blocked",
        ApiError::Fxa(fxa) => match fxa.errno {
            Some(fxa::FXA_ERRNO_UNKNOWN_ACCOUNT) => "firefox_no_account",
            Some(fxa::FXA_ERRNO_INCORRECT_PASSWORD) => "firefox_wrong_password",
            Some(fxa::FXA_ERRNO_NO_PASSWORD) => "firefox_no_password",
            _ => "firefox_account_unavailable",
        },
        ApiError::NotEntitled | ApiError::TokenInvalid | ApiError::Network | ApiError::Protocol => {
            "firefox_account_unavailable"
        }
    }
}
