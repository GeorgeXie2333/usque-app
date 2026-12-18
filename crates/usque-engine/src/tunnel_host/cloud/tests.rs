use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{collections::VecDeque, sync::Mutex};

const ACCOUNT: &str = "11111111111111111111111111111111";
const TID: &str = "11111111-1111-4111-8111-111111111111";
const VNET: &str = "22222222-2222-4222-8222-222222222222";
const RID: &str = "33333333-3333-4333-8333-333333333333";
const API_TOKEN: &str = "unit-test-only";

fn private() -> Draft {
    serde_json::from_value(json!({
        "id":Uuid::new_v4(),"name":"private","managed":true,"kind":"private","egress":"physical","account":ACCOUNT,
        "rules":[{"cidr":"192.168.1.0/24","protocol":"tcp","first":443,"last":443}]
    })).unwrap()
}

fn website() -> Draft {
    serde_json::from_value(json!({
        "id":Uuid::new_v4(),"name":"private","managed":true,"kind":"access","egress":"warp","account":ACCOUNT,
        "zone":"a".repeat(32),"hostname":"app.example.org","origin":"127.0.0.1:1234","team":"test","emails":["user@example.org"]
    })).unwrap()
}

type Call = (&'static str, &'static str, u16, Value);
#[derive(Default)]
struct Mock {
    calls: Mutex<VecDeque<Call>>,
    marker: Mutex<String>,
}

impl Mock {
    fn push(&self, method: &'static str, fragment: &'static str, status: u16, result: Value) {
        self.calls
            .lock()
            .unwrap()
            .push_back((method, fragment, status, result));
    }
    fn get(&self, fragment: &'static str, result: Value) {
        self.push("GET", fragment, 200, result);
    }
    fn done(&self) {
        assert!(self.calls.lock().unwrap().is_empty());
    }
}

#[async_trait::async_trait]
impl Http for Mock {
    async fn request(
        &self,
        method: &'static str,
        host: &str,
        path: &str,
        bearer: Option<&str>,
        body: &[u8],
    ) -> Result<(u16, Vec<u8>), String> {
        let (verb, fragment, status, result) = self
            .calls
            .lock()
            .unwrap()
            .pop_front()
            .expect("unexpected request");
        assert_eq!(verb, method);
        assert!(path.contains(fragment), "{fragment} absent from {path}");
        if host == "test.cloudflareaccess.com" {
            assert_eq!(path, "/cdn-cgi/access/certs");
            assert!(bearer.is_none() && body.is_empty());
            return Ok((status, serde_json::to_vec(&result).unwrap()));
        }
        assert_eq!(host, "api.cloudflare.com");
        assert!(path.starts_with("/client/v4/"));
        assert_eq!(bearer, Some(API_TOKEN));
        if method == "POST" && path.ends_with("/cfd_tunnel") {
            let value: Value = serde_json::from_slice(body).unwrap();
            assert_eq!(value["config_src"], "cloudflare");
            *self.marker.lock().unwrap() = value["name"].as_str().unwrap().to_string();
        }
        // Simulate a response lost after the remote side received the write.
        if status == 0 {
            return Err("private error".into());
        }
        Ok((
            status,
            json!({"result":result,"success":true,"errors":[]})
                .to_string()
                .replace("@marker", &self.marker.lock().unwrap())
                .into_bytes(),
        ))
    }
}

fn preflight(mock: &Mock, routes: Value) {
    mock.get(
        "/teamnet/virtual_networks?",
        json!([{"id":VNET,"is_default_network":true}]),
    );
    mock.get("/teamnet/routes?virtual_network_id", routes);
}

fn tunnel() -> Value {
    json!({"name":"@marker","id":TID,"account_tag":ACCOUNT,"config_src":"cloudflare"})
}

#[tokio::test]
async fn dedicated_private_tunnel_rechecks_readback_and_cleans_in_order() {
    let mock = Mock::default();
    let dir = tempfile::tempdir().unwrap();
    let cloud = Cloud::new(&mock, API_TOKEN, dir.path());
    let mut d = private();
    let cfg = json!({"version":7,"config":{"warp-routing":{"enabled":true},"ingress":[{"service":"http_status:404"}]}});
    let routes = json!([{"network":"192.168.1.0/24","tunnel_id":TID,"virtual_network_id":VNET,"id":RID,"comment":"@marker"}]);
    preflight(&mock, json!([]));
    mock.push("POST", "/cfd_tunnel", 200, tunnel());
    mock.get(TID, tunnel());
    mock.push("PUT", "/configurations", 200, cfg.clone());
    mock.get("/configurations", cfg.clone());
    mock.push("POST", "/teamnet/routes", 200, routes[0].clone());
    preflight(&mock, routes.clone());
    mock.get(TID, tunnel());
    mock.get("/configurations", cfg.clone());
    mock.get("/teamnet/routes?tunnel_id", routes.clone());
    mock.get("/routes/hostname", json!([]));
    let token =
        STANDARD.encode(json!({"a":ACCOUNT,"t":TID,"s":STANDARD.encode([3u8;32])}).to_string());
    mock.get("/token", json!(token));
    let p = cloud.apply(&d).await.unwrap();
    assert_eq!(*p.token, token);
    d.revision += 1;
    d.tunnel_id = Some(p.tunnel_id);
    let journal = std::fs::read_to_string(dir.path().join(format!("{}.json", d.id))).unwrap();
    assert!(!journal.contains(API_TOKEN) && !journal.contains(&token));
    assert!(cloud.apply(&d).await.is_err());
    preflight(&mock, routes.clone());
    mock.get(TID, tunnel());
    mock.get(
        "/configurations",
        json!({"version":8,"config":cfg["config"]}),
    );
    assert_eq!(cloud.check(&d).await.unwrap_err(), DRIFT);
    mock.get("/teamnet/routes?route_id=", routes);
    mock.push("DELETE", RID, 200, json!({}));
    mock.get("/cfd_tunnel?uuid", json!([tunnel()]));
    mock.get(TID, tunnel());
    mock.get("/configurations", cfg);
    mock.get("/teamnet/routes?tunnel_id", json!([]));
    mock.get("/routes/hostname", json!([]));
    mock.push("DELETE", TID, 200, json!({}));
    cloud.remove(&d).await.unwrap();
    // A failed local commit leaves the old draft on disk. A new owner
    // must be able to retry without issuing another remote delete.
    assert_eq!(cloud.finish_remove(&d).unwrap_err(), CLEANUP);
    assert!(has_journal(dir.path(), d.id));
    let reopened = Cloud::new(&mock, API_TOKEN, dir.path());
    reopened.remove(&d).await.unwrap();
    d.tunnel_id = None;
    d.revision += 1;
    reopened.finish_remove(&d).unwrap();
    assert!(!has_journal(dir.path(), d.id));
    mock.done();
}

#[tokio::test]
async fn overlapping_vnet_route_never_creates_resources() {
    let mock = Mock::default();
    let dir = tempfile::tempdir().unwrap();
    let d = private();
    preflight(&mock, json!([{"id":RID,"network":"192.168.0.0/16"}]));
    let result = Cloud::new(&mock, API_TOKEN, dir.path()).apply(&d).await;
    assert_eq!(result.err().unwrap(), CONFLICT);
    assert!(!has_journal(dir.path(), d.id));
    mock.done();
}

#[tokio::test]
async fn lost_post_response_requires_explicit_cleanup_and_matching_ownership() {
    let mock = Mock::default();
    let dir = tempfile::tempdir().unwrap();
    let d = private();
    preflight(&mock, json!([]));
    mock.push("POST", "/cfd_tunnel", 0, Value::Null);
    let cloud = Cloud::new(&mock, API_TOKEN, dir.path());
    assert_eq!(cloud.apply(&d).await.err().unwrap(), CLEANUP);
    assert_eq!(cloud.apply(&d).await.err().unwrap(), CLEANUP);
    mock.get("/cfd_tunnel?name=", json!([]));
    mock.get("/cfd_tunnel?name=", json!([tunnel()]));
    mock.get("/cfd_tunnel?uuid", json!([tunnel()]));
    mock.get(TID, json!({"id":TID,"name":"someone else"}));
    assert_eq!(cloud.remove(&d).await.unwrap_err(), DRIFT);
    assert!(has_journal(dir.path(), d.id));
    mock.done();
}

#[tokio::test]
async fn access_denied_before_dns_rolls_back_just_the_owned_tunnel() {
    let mock = Mock::default();
    let dir = tempfile::tempdir().unwrap();
    let d = website();
    mock.get(
        "/organizations",
        json!({"auth_domain":"test.cloudflareaccess.com"}),
    );
    mock.get(
        "/zones/",
        json!({"id":d.zone,"status":"active","account":{"id":ACCOUNT},"name":"example.org"}),
    );
    mock.get("/dns_records?", json!([]));
    mock.get("/access/apps", json!([]));
    mock.push("POST", "/cfd_tunnel", 200, tunnel());
    mock.get(TID, tunnel());
    mock.push("POST", "/access/apps", 403, json!({"sensitive":API_TOKEN}));
    mock.get("/cfd_tunnel?uuid", json!([tunnel()]));
    mock.get(TID, tunnel());
    mock.get("/teamnet/routes?tunnel_id", json!([]));
    mock.get("/routes/hostname", json!([]));
    mock.push("DELETE", TID, 200, json!({}));
    let result = Cloud::new(&mock, API_TOKEN, dir.path()).apply(&d).await;
    assert_eq!(result.err().unwrap(), AUTH);
    assert!(!has_journal(dir.path(), d.id));
    mock.done();
}

#[tokio::test]
async fn local_access_requires_signature_and_pinned_identity() {
    // Fixed, synthetic fixture. No private key or real credential is used.
    let n = "ypBKOFL0ze_2t-CD094dvz5aBD7bwFq-lPQ-aLu_HdeypMG3uSoGqME7PyStGMZy8-MiHqr4NV0ZbVZXEOK2l3JUPcuPHvRL938ZHtQpCFDRSwcacnMJdIUhQ9BSPzhnfSKnkwsK87-ipy2hyHyTnL59gr1ilE98Of1n-es4FjQXYnmKy_IZ0Y6Nlxlh6f02MGcALrcZZlczBpz2axmO1K7kdyzAxWzsKnnwf1DJ2CXIea11dKi7T37Av8Zv42Ozm4m0uxNrIwATXzAIuCB8MVYpst5M3V27ydRQxvham6ibxOUZ4YORULopUittFrZwaiY1LGj9ai-B0qF__v3qpQ";
    let signed = "eyJhbGciOiJSUzI1NiIsImtpZCI6InVuaXQiLCJ0eXAiOiJKV1QifQ.eyJpc3MiOiJodHRwczovL3Rlc3QuY2xvdWRmbGFyZWFjY2Vzcy5jb20iLCJhdWQiOlsiYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYWFhYSJdLCJlbWFpbCI6InVzZXJAZXhhbXBsZS5vcmciLCJzdWIiOiJ0ZXN0IiwidHlwZSI6ImFwcCIsImV4cCI6NDEwMjQ0NDgwMCwiaWF0IjoxNzAwMDAwMDAwLCJuYmYiOjE3MDAwMDAwMDB9";
    let signature = "sRti1CmUcNssmTFs8VO0ubMWOMZyCAygdb3T0jvncwugs9jcRYU41B9vNH3z1yQ4UABGWD88TgmruvmRo7YI63_9UV4s4Ln9m9HRhvGY4neFF9OPlSL6-8XeOCy9_gM4YwydNUB9TfYG4g3rL1EuC45Lk-47E4yvhnq_y-Al9vCueoorFPtwBhHjud3NSedXhDkhTeDAvFJDBiS317aitjVHptfYWnbFyHLwDXc27BIO_VwiUkCohCNXNrrP8kUb71Abj7FwQ6PUCSLODeglK6IEr1BN0r7VxOMNrTN6RfBjaE5XonrrTIFIr7acmm0zaWoZ10Fxirj-WjkLz0vBjQ";
    let token = format!("{signed}.{signature}");
    let mock = Mock::default();
    let keys =
        json!({"keys":[{"kty":"RSA","kid":"unit","alg":"RS256","n":n,"e":"AQAB","use":"sig"}]});
    mock.get("certs", keys.clone());
    let emails = vec!["user@example.org".into()];
    let verifier = AccessVerifier::new("test", &"a".repeat(64), &emails).unwrap();
    verifier.verify(&mock, &token).await.unwrap();
    // Known kid is cached. A modified signature must still fail.
    let changed = if signature.starts_with('a') { 'b' } else { 'a' };
    assert!(
        verifier
            .verify(&mock, &format!("{signed}.{changed}{}", &signature[1..]))
            .await
            .is_err()
    );
    mock.get("certs", keys.clone());
    let wrong = AccessVerifier::new("test", &"b".repeat(64), &emails).unwrap();
    assert!(wrong.verify(&mock, &token).await.is_err());
    mock.get("certs", keys);
    let wrong =
        AccessVerifier::new("test", &"a".repeat(64), &["other@example.org".into()]).unwrap();
    assert!(wrong.verify(&mock, &token).await.is_err());
    assert!(AccessVerifier::new("test.invalid", &"a".repeat(64), &emails).is_err());
    mock.done();
}

#[tokio::test]
async fn state_audit_unconfirmed_cloud_write_remains_pending_if_listing_is_ambiguous() {
    let mock = Mock::default();
    let dir = tempfile::tempdir().unwrap();
    let d = private();
    preflight(&mock, json!([]));
    mock.push("POST", "/cfd_tunnel", 0, Value::Null);
    let cloud = Cloud::new(&mock, API_TOKEN, dir.path());
    assert_eq!(cloud.apply(&d).await.err().unwrap(), CLEANUP);
    let journal = Journal::read(dir.path(), &d).unwrap();
    assert!(matches!(journal.pending, Some(Pending::Tunnel)));
    for _ in 0..3 {
        mock.get("/cfd_tunnel?name=", json!([]));
    }
    assert_eq!(cloud.remove(&d).await.unwrap_err(), CLEANUP);
    mock.done();
    assert!(matches!(
        Journal::read(dir.path(), &d).unwrap().pending,
        Some(Pending::Tunnel)
    ));
    let missing = Cloud::missing(dir.path(), &d).unwrap().unwrap();
    assert!(missing.contains(&journal.marker()));
    for _ in 0..3 {
        mock.get("/cfd_tunnel?name=", json!([]));
    }
    cloud.remove_verified(&d, Some(&missing)).await.unwrap();
    cloud.finish_remove(&d).unwrap();
    assert!(!has_journal(dir.path(), d.id));
    mock.done();
}

#[tokio::test]
async fn recheck_marker_found_uuid_temporarily_missing_must_retain_journal() {
    let mock = Mock::default();
    let dir = tempfile::tempdir().unwrap();
    let d = private();
    preflight(&mock, json!([]));
    mock.push("POST", "/cfd_tunnel", 0, Value::Null);
    let cloud = Cloud::new(&mock, API_TOKEN, dir.path());
    assert_eq!(cloud.apply(&d).await.err().unwrap(), CLEANUP);
    mock.get("/cfd_tunnel?name=", json!([tunnel()]));
    mock.get("/cfd_tunnel?uuid", json!([]));
    let remote = cloud.remove(&d).await;
    let result = remote.and_then(|_| cloud.finish_remove(&d));
    mock.done();
    eprintln!(
        "No DELETE requested. remove={result:?}, journal={}",
        has_journal(dir.path(), d.id)
    );
    assert!(result.is_err() && has_journal(dir.path(), d.id));
    let receipt = Cloud::missing(dir.path(), &d).unwrap().unwrap();
    assert!(receipt.contains(TID));
    mock.get("/cfd_tunnel?uuid", json!([]));
    assert_eq!(
        cloud.remove_verified(&d, Some("wrong")).await.unwrap_err(),
        CLEANUP
    );
    mock.get("/cfd_tunnel?uuid", json!([]));
    cloud.remove_verified(&d, Some(&receipt)).await.unwrap();
    cloud.finish_remove(&d).unwrap();
    mock.done();
}

#[tokio::test]
async fn audit3_pending_config_when_parent_gone_needs_reconciliation() {
    let mock = Mock::default();
    let dir = tempfile::tempdir().unwrap();
    let d = private();
    let mut j = Journal::new(&d, Some(Uuid::parse_str(VNET).unwrap())).unwrap();
    j.tunnel = Some(Uuid::parse_str(TID).unwrap());
    j.pending = Some(Pending::Config);
    j.save(dir.path(), d.id, true).unwrap();
    let cloud = Cloud::new(&mock, API_TOKEN, dir.path());
    mock.get("/configurations", json!({"version":0,"config":{}}));
    assert_eq!(cloud.remove(&d).await.unwrap_err(), DRIFT);
    for _ in 0..3 {
        mock.push("GET", "/configurations", 404, json!({}));
        let result = cloud.remove(&d).await;
        eprintln!("config absent: {result:?}");
        assert!(result.is_err());
    }
    mock.done();
    assert!(has_journal(dir.path(), d.id));
    assert!(
        Cloud::missing(dir.path(), &d).unwrap().is_some(),
        "no human reconciliation offered"
    );
    let reviewed = Cloud::missing(dir.path(), &d).unwrap().unwrap();
    mock.push("GET", "/configurations", 404, json!({}));
    mock.get("/cfd_tunnel?uuid", json!([tunnel()]));
    assert_eq!(
        cloud
            .remove_verified(&d, Some(&reviewed))
            .await
            .unwrap_err(),
        DRIFT
    );
    assert!(Journal::read(dir.path(), &d).unwrap().tunnel.is_some());
    mock.push("GET", "/configurations", 404, json!({}));
    mock.get("/cfd_tunnel?uuid", json!([]));
    mock.get("/cfd_tunnel?name", json!([]));
    cloud.remove_verified(&d, Some(&reviewed)).await.unwrap();
    cloud.finish_remove(&d).unwrap();
    mock.done();
}

#[tokio::test]
async fn audit3_dns_marker_drift_is_not_absence() {
    let mock = Mock::default();
    let dir = tempfile::tempdir().unwrap();
    let d = website();
    let mut j = Journal::new(&d, None).unwrap();
    let tid = Uuid::parse_str(TID).unwrap();
    j.tunnel = Some(tid);
    j.pending = Some(Pending::Dns);
    j.save(dir.path(), d.id, true).unwrap();
    let cloud = Cloud::new(&mock, API_TOKEN, dir.path());
    for _ in 0..3 {
        mock.get("/dns_records?", json!([]));
    }
    assert_eq!(cloud.remove(&d).await.unwrap_err(), CLEANUP);
    let reviewed = Cloud::missing(dir.path(), &d).unwrap().unwrap();
    let drift = json!([{"id":"a".repeat(32),"name":d.hostname,"comment":j.marker(),"type":"CNAME","content":target(tid),"proxied":false}]);
    mock.get("/dns_records?", drift);
    let result = cloud.remove_verified(&d, Some(&reviewed)).await;
    assert_eq!(result.unwrap_err(), DRIFT);
    mock.done();
    assert!(matches!(
        Journal::read(dir.path(), &d).unwrap().pending,
        Some(Pending::Dns)
    ));
}
