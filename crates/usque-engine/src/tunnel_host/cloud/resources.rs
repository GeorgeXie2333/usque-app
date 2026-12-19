//! Read-backs and rollback. A matching hostname, CIDR or tunnel name alone
//! never grants authority to delete a Cloudflare object.
use super::*;

fn absent_or_empty(value: &Value) -> bool {
    value.is_null() || value.as_array().is_some_and(Vec::is_empty)
}

fn matches_app(domain: &str, host: &str) -> bool {
    let domain = domain
        .split('/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if let Some((prefix, suffix)) = domain.split_once('*') {
        host.starts_with(prefix) && host.ends_with(suffix)
    } else {
        host == domain
    }
}

fn covers(app: &Value, host: &str) -> bool {
    app["domain"].as_str().is_some_and(|s| matches_app(s, host))
        || ["destinations", "self_hosted_domains"].iter().any(|field| {
            app[*field].as_array().is_some_and(|rows| {
                rows.iter().any(|row| {
                    row.as_str()
                        .or_else(|| row["uri"].as_str())
                        .is_some_and(|s| matches_app(s, host))
                })
            })
        })
}

fn net(row: &Value) -> Result<IpNet, String> {
    row["network"]
        .as_str()
        .and_then(|s| s.parse::<IpNet>().ok())
        .ok_or_else(|| RESPONSE.into())
}

fn only_policy(d: &Draft, j: &Journal, policy: &Value) -> bool {
    let Some(include) = policy["include"].as_array() else {
        return false;
    };
    policy["name"] == j.marker()
        && policy["decision"] == "allow"
        && policy["reusable"] != true
        && absent_or_empty(&policy["exclude"])
        && absent_or_empty(&policy["require"])
        && include.len() == d.emails.len()
        && d.emails
            .iter()
            .all(|email| include.contains(&json!({"email":{"email":email}})))
}

fn is_route(row: &Value, j: &Journal, network: IpNet) -> bool {
    row["deleted_at"].is_null()
        && row["comment"] == j.marker()
        && net(row) == Ok(network)
        && uuid(row, "tunnel_id").is_ok_and(|id| Some(id) == j.tunnel)
        && uuid(row, "virtual_network_id").is_ok_and(|id| Some(id) == j.vnet)
}

fn is_dns(row: &Value, d: &Draft, j: &Journal) -> bool {
    row["name"] == d.hostname
        && row["comment"] == j.marker()
        && row["type"] == "CNAME"
        && row["proxied"] == true
        && j.tunnel.is_some_and(|id| row["content"] == target(id))
}

fn same_config(mut actual: Value, expected: Value) -> bool {
    if !actual.is_object() {
        return false;
    }
    // The API can serialize empty default objects on round-trip.
    fn strip_empty(obj: &mut Value, key: &str) {
        if obj[key].as_object().is_some_and(serde_json::Map::is_empty)
            && let Some(m) = obj.as_object_mut()
        {
            m.remove(key);
        }
    }
    strip_empty(&mut actual, "originRequest");
    if let Some(rules) = actual["ingress"].as_array_mut() {
        for rule in rules {
            strip_empty(rule, "originRequest");
        }
    }
    if expected["warp-routing"]["enabled"] == false
        && (actual.get("warp-routing").is_none() || actual["warp-routing"] == json!({}))
    {
        actual["warp-routing"] = json!({"enabled":false});
    }
    actual == expected
}

impl Cloud<'_> {
    pub(super) async fn preflight(
        &self,
        d: &Draft,
        owned: Option<&Journal>,
    ) -> Result<Option<Uuid>, String> {
        let root = account(d);
        if !d.team.is_empty() {
            let org = self.get(&format!("{root}/access/organizations")).await?;
            if org["auth_domain"] != format!("{}.cloudflareaccess.com", d.team) {
                return Err(DRIFT.into());
            }
        }
        if d.kind == Kind::Private {
            let rows = self
                .list(&format!(
                    "{root}/teamnet/virtual_networks?is_default_network=true&is_deleted=false"
                ))
                .await?;
            let [default] = rows.as_slice() else {
                return Err(CONFLICT.into());
            };
            if default["is_default_network"] != true {
                return Err(DRIFT.into());
            }
            let id = uuid(default, "id")?;
            let required = networks(d);
            let rows = self
                .list(&format!(
                    "{root}/teamnet/routes?virtual_network_id={id}&is_deleted=false"
                ))
                .await?;
            for row in rows {
                let network = net(&row)?;
                if required
                    .iter()
                    .any(|n| n.contains(&network) || network.contains(n))
                {
                    let rid = uuid(&row, "id")?;
                    if !owned.is_some_and(|j| {
                        j.routes.get(&network) == Some(&rid) && is_route(&row, j, network)
                    }) {
                        return Err(CONFLICT.into());
                    }
                }
            }
            return Ok(Some(id));
        }

        let zone = self.get(&format!("/zones/{}", d.zone)).await?;
        let suffix = zone["name"].as_str().ok_or(RESPONSE)?;
        if zone["id"] != d.zone
            || zone["status"] != "active"
            || zone["account"]["id"] != d.account
            || !d.hostname.ends_with(&format!(".{suffix}"))
        {
            return Err(DRIFT.into());
        }
        let dns = self
            .list(&format!("{}?name={}", records(d), d.hostname))
            .await?;
        match (owned, dns.as_slice()) {
            (None, []) => {}
            (Some(j), [row])
                if j.dns.is_some()
                    && row["id"].as_str() == j.dns.as_deref()
                    && is_dns(row, d, j) => {}
            (None, _) => return Err(CONFLICT.into()),
            _ => return Err(DRIFT.into()),
        }
        if d.kind == Kind::Access {
            for app in self.list(&format!("{root}/access/apps")).await? {
                if covers(&app, &d.hostname) && Some(uuid(&app, "id")?) != owned.and_then(|j| j.app)
                {
                    return Err(CONFLICT.into());
                }
            }
        }
        Ok(None)
    }

    pub(super) async fn verify_tunnel(&self, d: &Draft, j: &Journal) -> Result<(), String> {
        let tid = j.tunnel.ok_or(DRIFT)?;
        let tunnel = self
            .get(&format!("{}/cfd_tunnel/{tid}", account(d)))
            .await?;
        if uuid(&tunnel, "id")? != tid
            || tunnel["name"] != j.marker()
            || !tunnel["deleted_at"].is_null()
            || tunnel["account_tag"] != d.account
            || tunnel["config_src"] != "cloudflare"
            || tunnel.get("remote_config").is_some_and(|v| v != true)
        {
            return Err(DRIFT.into());
        }
        Ok(())
    }

    pub(super) async fn verify_config(&self, d: &Draft, j: &Journal) -> Result<(), String> {
        let tid = j.tunnel.ok_or(DRIFT)?;
        let mut row = self
            .get(&format!("{}/cfd_tunnel/{tid}/configurations", account(d)))
            .await?;
        if j.version.is_none()
            || row["version"].as_u64() != j.version
            || row.get("account_id").is_some_and(|v| v != &d.account)
            || (row.get("tunnel_id").is_some() && uuid(&row, "tunnel_id")? != tid)
            || row["source"]
                .as_str()
                .is_some_and(|src| src != "cloudflare")
            || !same_config(row["config"].take(), config(d, j))
        {
            return Err(DRIFT.into());
        }
        Ok(())
    }

    pub(super) async fn verify_app(&self, d: &Draft, j: &Journal) -> Result<(), String> {
        let id = j.app.ok_or(DRIFT)?;
        let path = format!("{}/access/apps/{id}", account(d));
        let app = self.get(&path).await?;
        if uuid(&app, "id")? != id
            || app["type"] != "self_hosted"
            || app["name"] != j.marker()
            || app["domain"] != d.hostname
            || app["aud"] != j.aud
            || app["session_duration"] != "1h"
            || app["options_preflight_bypass"] == true
            || !absent_or_empty(&app["destinations"])
                && app["destinations"] != json!([{"type":"public","uri":d.hostname}])
            || !absent_or_empty(&app["self_hosted_domains"])
                && app["self_hosted_domains"] != json!([d.hostname])
        {
            return Err(DRIFT.into());
        }
        let policies = self.list(&format!("{path}/policies")).await?;
        if !matches!(policies.as_slice(),[policy] if only_policy(d,j,policy)) {
            return Err(DRIFT.into());
        }
        Ok(())
    }

    async fn verify_routes(&self, d: &Draft, j: &Journal) -> Result<(), String> {
        let tid = j.tunnel.ok_or(DRIFT)?;
        let root = account(d);
        let routes = self
            .list(&format!(
                "{root}/teamnet/routes?tunnel_id={tid}&is_deleted=false"
            ))
            .await?;
        if routes.len() != j.routes.len() {
            return Err(DRIFT.into());
        }
        let mut seen = BTreeSet::new();
        for route in &routes {
            let network = net(route)?;
            if !seen.insert(network)
                || j.routes.get(&network) != Some(&uuid(route, "id")?)
                || !is_route(route, j, network)
            {
                return Err(DRIFT.into());
            }
        }
        if !self
            .list(&format!(
                "{root}/zerotrust/routes/hostname?tunnel_id={tid}&is_deleted=false"
            ))
            .await?
            .is_empty()
        {
            return Err(DRIFT.into());
        }
        Ok(())
    }

    pub(super) async fn verify(&self, d: &Draft, j: &Journal) -> Result<(), String> {
        if j.vnet != self.preflight(d, Some(j)).await?
            || networks(d) != j.routes.keys().copied().collect()
            || (d.kind == Kind::Access) != j.app.is_some()
            || (d.kind != Kind::Private) != j.dns.is_some()
        {
            return Err(DRIFT.into());
        }
        self.verify_tunnel(d, j).await?;
        self.verify_config(d, j).await?;
        if d.kind == Kind::Access {
            self.verify_app(d, j).await?;
        }
        self.verify_routes(d, j).await
    }

    // Recovery is explicit. Never identify a resource by user-supplied names.
    pub(super) async fn resolve(
        &self,
        d: &Draft,
        j: &mut Journal,
        op: Pending,
    ) -> Result<bool, String> {
        let root = account(d);
        let marker = j.marker();
        let matches: Vec<Value> = match op {
            Pending::Tunnel => self
                .list(&format!("{root}/cfd_tunnel?name={marker}&is_deleted=false"))
                .await?
                .into_iter()
                .filter(|r| r["name"] == marker)
                .collect(),
            Pending::Application => self
                .list(&format!("{root}/access/apps"))
                .await?
                .into_iter()
                .filter(|r| r["name"] == marker)
                .collect(),
            Pending::Dns => self
                .list(&format!("{}?name={}", records(d), d.hostname))
                .await?
                .into_iter()
                .filter(|r| r["comment"] == marker)
                .collect(),
            Pending::Route(_) => {
                let tid = j.tunnel.ok_or(DRIFT)?;
                self.list(&format!(
                    "{root}/teamnet/routes?tunnel_id={tid}&is_deleted=false"
                ))
                .await?
                .into_iter()
                .filter(|r| {
                    r["comment"] == marker && !j.routes.values().any(|id| uuid(r, "id") == Ok(*id))
                })
                .collect()
            }
            Pending::Config => {
                let tid = j.tunnel.ok_or(DRIFT)?;
                let row = self
                    .get(&format!("{root}/cfd_tunnel/{tid}/configurations"))
                    .await?;
                if !same_config(row["config"].clone(), config(d, j)) {
                    return Err(DRIFT.into());
                }
                vec![row]
            }
        };
        match matches.as_slice() {
            [row] => {
                // Match the stable marker before checking mutable properties.
                // Changed content is never evidence of absence.
                let drift = match op {
                    Pending::Dns => !is_dns(row, d, j),
                    Pending::Application => row["domain"] != d.hostname,
                    Pending::Route(network) => !is_route(row, j, network),
                    _ => false,
                };
                if drift {
                    return Err(DRIFT.into());
                }
                j.record(op, row).map(|()| true)
            }
            [] => Ok(false),
            _ => Err(CLEANUP.into()),
        }
    }

    pub(super) async fn cleanup(
        &self,
        d: &Draft,
        j: &mut Journal,
        verified: Option<&str>,
    ) -> Result<(), String> {
        let root = account(d);
        if let Some(id) = &j.dns {
            let path = format!("{}/{}", records(d), id);
            let rows = self
                .list(&format!("{}?name={}", records(d), d.hostname))
                .await?;
            if let Some(row) = rows.iter().find(|r| r["id"] == *id) {
                if !is_dns(row, d, j) {
                    return Err(DRIFT.into());
                }
                self.call("DELETE", &path, None).await?;
            } else {
                if rows.iter().any(|r| r["comment"] == j.marker()) {
                    return Err(DRIFT.into());
                }
                self.absence(d, j, format!("DNS {id}"), verified)?;
            }
            j.missing = None;
            j.dns = None;
            j.save(self.dir, d.id, false)?;
        }
        while let Some((&network, &id)) = j.routes.first_key_value() {
            let path = format!("{root}/teamnet/routes");
            let rows = self
                .list(&format!("{path}?route_id={id}&is_deleted=false"))
                .await?;
            if let Some(row) = rows.iter().find(|r| uuid(r, "id") == Ok(id)) {
                if !is_route(row, j, network) {
                    return Err(DRIFT.into());
                }
                self.call("DELETE", &format!("{path}/{id}"), None).await?;
            } else {
                if !rows.is_empty() {
                    return Err(DRIFT.into());
                }
                self.absence(d, j, format!("Route {network} / {id}"), verified)?;
            }
            j.missing = None;
            j.routes.remove(&network);
            j.save(self.dir, d.id, false)?;
        }
        if let Some(tid) = j.tunnel {
            let path = format!("{root}/cfd_tunnel");
            let rows = self
                .list(&format!("{path}?uuid={tid}&is_deleted=false"))
                .await?;
            if rows.iter().any(|r| uuid(r, "id") == Ok(tid)) {
                self.verify_tunnel(d, j).await?;
                if j.version.is_some() {
                    self.verify_config(d, j).await?;
                }
                self.verify_routes(d, j).await?;
                self.call("DELETE", &format!("{path}/{tid}"), None).await?;
            } else {
                if !rows.is_empty() {
                    return Err(DRIFT.into());
                }
                self.absence(d, j, format!("Tunnel {tid}"), verified)?;
            }
            j.missing = None;
            j.tunnel = None;
            j.save(self.dir, d.id, false)?;
        }
        // Keep the Access policy in place until its DNS and tunnel are gone.
        if let Some(id) = j.app {
            let path = format!("{root}/access/apps");
            let rows = self.list(&path).await?;
            if rows.iter().any(|r| uuid(r, "id") == Ok(id)) {
                self.verify_app(d, j).await?;
                self.call("DELETE", &format!("{path}/{id}"), None).await?;
            } else {
                if rows.iter().any(|r| r["name"] == j.marker()) {
                    return Err(DRIFT.into());
                }
                self.absence(d, j, format!("Access {id}"), verified)?;
            }
            j.missing = None;
            j.app = None;
            j.save(self.dir, d.id, false)?;
        }
        Ok(())
    }
}
