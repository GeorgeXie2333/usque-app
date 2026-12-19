//! Create a dedicated, remotely managed tunnel. Never adopt or rewrite a
//! pre-existing tunnel. All control traffic uses the selected egress.
mod access;
mod journal;
mod resources;
#[cfg(test)]
mod tests;

use std::{collections::BTreeSet, path::Path, time::Duration};

use ipnet::IpNet;
use serde_json::{Value, json};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::policy::{Draft, Kind, hex as hex_id, label as valid_team, token_id};
pub(super) use access::AccessVerifier;
pub(super) use journal::has_journal;
use journal::{Journal, Pending};

const API: &str = "TUNNEL_API_FAILED";
const CONFIG_MISSING: &str = "TUNNEL_CONFIG_NOT_FOUND";
const RESPONSE: &str = "TUNNEL_API_RESPONSE";
const AUTH: &str = "TUNNEL_API_AUTH";
const LIMIT: &str = "TUNNEL_API_RATE_LIMIT";
const CONFLICT: &str = "TUNNEL_CLOUD_CONFLICT";
const DRIFT: &str = "TUNNEL_CLOUD_DRIFT";
const JOURNAL: &str = "TUNNEL_CLOUD_JOURNAL";
const CLEANUP: &str = "TUNNEL_CLOUD_CLEANUP_REQUIRED";

#[async_trait::async_trait]
pub(super) trait Http: Send + Sync {
    async fn request(
        &self,
        method: &'static str,
        host: &str,
        path: &str,
        bearer: Option<&str>,
        body: &[u8],
    ) -> Result<(u16, Vec<u8>), String>;
}

pub(super) struct Cloud<'a> {
    http: &'a dyn Http,
    api_token: &'a str,
    dir: &'a Path,
}

pub(super) struct Provisioned {
    pub token: Zeroizing<String>,
    pub aud: String,
    pub tunnel_id: Uuid,
}

fn valid_emails(emails: &[String]) -> bool {
    (1..=32).contains(&emails.len())
        && emails.iter().all(|e| {
            e.is_ascii()
                && e.len() <= 254
                && e.split_once('@').is_some_and(|(user, domain)| {
                    !user.is_empty() && !domain.is_empty() && !domain.contains('@')
                })
        })
}

fn uuid(row: &Value, field: &str) -> Result<Uuid, String> {
    row[field]
        .as_str()
        .and_then(|s| s.parse::<Uuid>().ok())
        .filter(|id| !id.is_nil())
        .ok_or_else(|| RESPONSE.into())
}

fn networks(d: &Draft) -> BTreeSet<IpNet> {
    d.rules.iter().map(|rule| rule.cidr).collect()
}

fn account(d: &Draft) -> String {
    format!("/accounts/{}", d.account)
}
fn records(d: &Draft) -> String {
    format!("/zones/{}/dns_records", d.zone)
}

impl<'a> Cloud<'a> {
    pub(super) fn new(http: &'a dyn Http, api_token: &'a str, journal_dir: &'a Path) -> Self {
        Self {
            http,
            api_token,
            dir: journal_dir,
        }
    }

    fn validate(&self, d: &Draft) -> Result<(), String> {
        d.validate()?;
        if !d.managed
            || self.api_token.is_empty()
            || self.api_token.len() > 4096
            || !self.api_token.bytes().all(|c| c.is_ascii_graphic())
        {
            return Err(AUTH.into());
        }
        Ok(())
    }

    async fn call(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, String> {
        let payload = body
            .map(serde_json::to_vec)
            .transpose()
            .map_err(|_| API)?
            .unwrap_or_default();
        let (status, raw) = tokio::time::timeout(
            Duration::from_secs(20),
            self.http.request(
                method,
                "api.cloudflare.com",
                &format!("/client/v4{path}"),
                Some(self.api_token),
                &payload,
            ),
        )
        .await
        .map_err(|_| API)?
        .map_err(|_| API)?;
        let raw = Zeroizing::new(raw);
        match status {
            404 if method == "GET" && path.ends_with("/configurations") => {
                return Err(CONFIG_MISSING.into());
            }
            401 | 403 => return Err(AUTH.into()),
            429 => return Err(LIMIT.into()),
            400 | 409 | 422 => return Err(CONFLICT.into()),
            200..=299 => {}
            _ => return Err(API.into()),
        }
        if raw.len() > 2 * 1024 * 1024 {
            return Err(RESPONSE.into());
        }
        let mut envelope: Value = serde_json::from_slice(&raw).map_err(|_| RESPONSE)?;
        if envelope["success"] != true
            || envelope.get("result").is_none()
            || envelope
                .get("errors")
                .is_some_and(|v| !v.as_array().is_some_and(Vec::is_empty))
        {
            return Err(RESPONSE.into());
        }
        // Some create responses also include credentials. Only the token
        // endpoint is allowed to return the credential to the caller.
        if let Some(result) = envelope["result"].as_object_mut() {
            for key in ["token", "tunnel_secret"] {
                if let Some(Value::String(secret)) = result.remove(key) {
                    drop(Zeroizing::new(secret));
                }
            }
        }
        Ok(envelope)
    }

    async fn get(&self, path: &str) -> Result<Value, String> {
        Ok(self.call("GET", path, None).await?["result"].take())
    }

    async fn list(&self, path: &str) -> Result<Vec<Value>, String> {
        let mut rows = vec![];
        let sep = if path.contains('?') { '&' } else { '?' };
        for page in 1..=40u64 {
            let mut envelope = self
                .call("GET", &format!("{path}{sep}page={page}&per_page=50"), None)
                .await?;
            let Value::Array(mut batch) = envelope["result"].take() else {
                return Err(RESPONSE.into());
            };
            let info = &envelope["result_info"];
            let count = batch.len() as u64;
            if count > 50
                || info["page"].as_u64().is_some_and(|p| p != page)
                || info["count"].as_u64().is_some_and(|n| n != count)
            {
                return Err(RESPONSE.into());
            }
            rows.append(&mut batch);
            let more = if let Some(total) = info["total_count"].as_u64() {
                if (rows.len() as u64) > total {
                    return Err(RESPONSE.into());
                }
                (rows.len() as u64) < total
            } else if let Some(pages) = info["total_pages"].as_u64() {
                page < pages
            } else {
                count >= info["per_page"].as_u64().unwrap_or(50)
            };
            if !more {
                return Ok(rows);
            }
            if count == 0 {
                break;
            }
        }
        Err(RESPONSE.into())
    }

    // Persist the intent first. A timeout, an unparseable response or process
    // cancellation must not allow a second POST for the same resource.
    async fn write(
        &self,
        d: &Draft,
        j: &mut Journal,
        op: Pending,
        path: &str,
        body: Value,
    ) -> Result<(), String> {
        j.pending = Some(op);
        j.save(self.dir, d.id, false)?;
        let method = if matches!(op, Pending::Config) {
            "PUT"
        } else {
            "POST"
        };
        let mut response = match self.call(method, path, Some(&body)).await {
            Ok(value) => value,
            Err(e) => {
                if matches!(e.as_str(), AUTH | CONFLICT | LIMIT) {
                    j.pending = None;
                    j.save(self.dir, d.id, false)?;
                }
                return Err(e);
            }
        };
        j.record(op, &response["result"].take())?;
        j.save(self.dir, d.id, false)
    }

    pub(super) async fn apply(&self, d: &Draft) -> Result<Provisioned, String> {
        self.validate(d)?;
        if d.tunnel_id.is_some() || !d.aud.is_empty() || has_journal(self.dir, d.id) {
            return Err(CLEANUP.into());
        }
        let vnet = self.preflight(d, None).await?;
        let mut j = Journal::new(d, vnet)?;
        j.save(self.dir, d.id, true)?;
        match self.provision(d, &mut j).await {
            Ok(provisioned) => Ok(provisioned),
            Err(e) => {
                // Reopen the durable journal, including a possibly unresolved
                // write. Never roll back based solely on transient local state.
                if j.pending.is_some()
                    || self.remove(d).await.is_err()
                    || self.finish_remove(d).is_err()
                {
                    return Err(CLEANUP.into());
                }
                Err(e)
            }
        }
    }

    async fn provision(&self, d: &Draft, j: &mut Journal) -> Result<Provisioned, String> {
        let root = account(d);
        self.write(
            d,
            j,
            Pending::Tunnel,
            &format!("{root}/cfd_tunnel"),
            json!({"name":j.marker(),"config_src":"cloudflare"}),
        )
        .await?;
        let tunnel_id = j.tunnel.ok_or(RESPONSE)?;
        let tunnel = format!("{root}/cfd_tunnel/{tunnel_id}");
        self.verify_tunnel(d, j).await?;
        if d.kind == Kind::Access {
            self.write(
                d,
                j,
                Pending::Application,
                &format!("{root}/access/apps"),
                application(d, j),
            )
            .await?;
            self.verify_app(d, j).await?;
        }
        self.write(
            d,
            j,
            Pending::Config,
            &format!("{tunnel}/configurations"),
            json!({"config":config(d,j)}),
        )
        .await?;
        self.verify_config(d, j).await?;
        if d.kind == Kind::Private {
            for network in networks(d) {
                self.write(d,j,Pending::Route(network),&format!("{root}/teamnet/routes"),json!({
                    "network":network,"tunnel_id":tunnel_id,"virtual_network_id":j.vnet,"comment":j.marker()
                })).await?;
            }
        } else {
            // The application, its single allow policy and the Access ingress
            // rule have all been read back before the first public DNS change.
            self.write(d,j,Pending::Dns,&records(d),json!({
                "name":d.hostname,"type":"CNAME","content":target(tunnel_id),"proxied":true,"comment":j.marker()
            })).await?;
        }
        self.verify(d, j).await?;
        let Value::String(value) = self.get(&format!("{tunnel}/token")).await? else {
            return Err(RESPONSE.into());
        };
        let token = Zeroizing::new(value);
        if token_id(token.as_bytes(), &d.account)? != tunnel_id {
            return Err(DRIFT.into());
        }
        j.complete = true;
        j.save(self.dir, d.id, false)?;
        Ok(Provisioned {
            token,
            aud: j.aud.clone(),
            tunnel_id,
        })
    }

    pub(super) async fn check(&self, d: &Draft) -> Result<(), String> {
        self.validate(d)?;
        let j = Journal::read(self.dir, d)?;
        if !j.complete
            || j.pending.is_some()
            || j.tunnel.is_none()
            || j.tunnel != d.tunnel_id
            || j.aud != d.aud
        {
            return Err(CLEANUP.into());
        }
        self.verify(d, &j).await
    }

    pub(super) fn missing(dir: &Path, d: &Draft) -> Result<Option<String>, String> {
        Ok(Journal::read(dir, d)?.missing)
    }

    fn absence(
        &self,
        d: &Draft,
        j: &mut Journal,
        resource: String,
        verified: Option<&str>,
    ) -> Result<(), String> {
        let target = format!("{} / {resource}", j.marker());
        if verified == Some(target.as_str()) && j.missing.as_ref() == Some(&target) {
            return Ok(());
        }
        j.missing = Some(target);
        j.save(self.dir, d.id, false)?;
        Err(CLEANUP.into())
    }

    pub(super) async fn remove(&self, d: &Draft) -> Result<(), String> {
        self.remove_verified(d, None).await
    }

    pub(super) async fn remove_verified(
        &self,
        d: &Draft,
        verified: Option<&str>,
    ) -> Result<(), String> {
        self.validate(d)?;
        let mut j = Journal::read(self.dir, d)?;
        if let Some(op) = j.pending {
            // A lost create may become visible after the first listing.
            // Never turn repeated absence into proof that it did not commit.
            for attempt in 0..3 {
                match self.resolve(d, &mut j, op).await {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(code) if code == CONFIG_MISSING && matches!(op, Pending::Config) => {
                        // A missing configuration alone says nothing about the
                        // parent. Only an explicit review plus two fresh empty
                        // lookups can retire a manually removed tunnel.
                        let tid = j.tunnel.ok_or(DRIFT)?;
                        self.absence(d, &mut j, format!("Tunnel {tid}"), verified)?;
                        let path = format!("{}/cfd_tunnel", account(d));
                        for filter in [format!("uuid={tid}"), format!("name={}", j.marker())] {
                            if !self
                                .list(&format!("{path}?{filter}&is_deleted=false"))
                                .await?
                                .is_empty()
                            {
                                return Err(DRIFT.into());
                            }
                        }
                        j.pending = None;
                        j.tunnel = None;
                        break;
                    }
                    Err(code) => return Err(code),
                }
                if attempt == 2 {
                    let target = serde_json::to_string(&op).map_err(|_| JOURNAL)?;
                    self.absence(d, &mut j, target, verified)?;
                    j.pending = None;
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            j.missing = None;
            j.save(self.dir, d.id, false)?;
        }
        j.complete = false;
        j.save(self.dir, d.id, false)?;
        // Empty remote receipts are the durable checkpoint for local retry.
        self.cleanup(d, &mut j, verified).await
    }

    pub(super) fn finish_remove(&self, d: &Draft) -> Result<(), String> {
        let j = Journal::read(self.dir, d)?;
        if d.tunnel_id.is_some()
            || !d.aud.is_empty()
            || j.complete
            || j.missing.is_some()
            || j.pending.is_some()
            || j.tunnel.is_some()
            || j.app.is_some()
            || j.dns.is_some()
            || !j.routes.is_empty()
        {
            return Err(CLEANUP.into());
        }
        Journal::clear(self.dir, d.id)
    }
}

impl Journal {
    fn record(&mut self, op: Pending, row: &Value) -> Result<(), String> {
        match op {
            Pending::Tunnel => self.tunnel = Some(uuid(row, "id")?),
            Pending::Application => {
                let aud = row["aud"]
                    .as_str()
                    .filter(|s| hex_id(s, 64))
                    .ok_or(RESPONSE)?;
                self.app = Some(uuid(row, "id")?);
                self.aud = aud.to_owned();
            }
            Pending::Config => self.version = Some(row["version"].as_u64().ok_or(RESPONSE)?),
            Pending::Route(net) => {
                self.routes.insert(net, uuid(row, "id")?);
            }
            Pending::Dns => {
                self.dns = Some(
                    row["id"]
                        .as_str()
                        .filter(|s| hex_id(s, 32))
                        .ok_or(RESPONSE)?
                        .to_owned(),
                )
            }
        }
        self.pending = None;
        Ok(())
    }
}

fn target(tid: Uuid) -> String {
    format!("{tid}.cfargotunnel.com")
}

fn application(d: &Draft, j: &Journal) -> Value {
    let include: Vec<_> = d
        .emails
        .iter()
        .map(|e| json!({"email":{"email":e}}))
        .collect();
    json!({"type":"self_hosted","name":j.marker(),"domain":d.hostname,"session_duration":"1h",
        "policies":[{"name":j.marker(),"decision":"allow","precedence":1,
        "include":include,"exclude":[],"require":[]}]})
}

fn config(d: &Draft, j: &Journal) -> Value {
    let mut rules = Vec::new();
    if d.kind != Kind::Private {
        let mut rule = json!({"hostname":d.hostname,"service":d.service()});
        if d.kind == Kind::Access {
            rule["originRequest"] =
                json!({"access":{"required":true,"teamName":d.team,"audTag":[j.aud]}});
        }
        rules.push(rule);
    }
    rules.push(json!({"service":"http_status:404"}));
    json!({"warp-routing":{"enabled":d.kind==Kind::Private},"ingress":rules})
}
