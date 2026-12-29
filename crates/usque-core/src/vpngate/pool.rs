//! Version-pinned cumulative pool envelopes. Configuration bytes are fetched lazily.
use super::probe::{self, WireVpnProbe};
use super::*;

pub const MAX_INDEX_BYTES: usize = 64 * 1024;
pub const MAX_CONFIG_JSON_BYTES: usize = 256 * 1024;
pub(super) const SERVERS_PATH: &str = "pool/servers.json";
pub(super) const COUNTRIES_PATH: &str = "pool/countries.json";
const SOURCE: &str = "https://www.vpngate.net/api/iphone/";

/// Pool observations attached to a node summary. Stored with favorites and
/// selections, so every field added after the first release has a default.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PoolMetadata {
    pub first_seen_at: String,
    pub last_seen_at: String,
    pub present_in_latest_source: bool,
    /// Combined result of the scheduled and sweep tunnel tests.
    #[serde(default)]
    pub vpn_status: VpnProbeStatus,
    /// Time of the deciding result, or of the newest inconclusive check.
    #[serde(default)]
    pub vpn_checked_at: Option<String>,
    #[serde(default)]
    pub vpn_last_success_at: Option<String>,
    #[serde(default)]
    pub vpn_https_ms: Option<u64>,
    // Boxed so summaries embedded in larger values stay small.
    #[serde(default)]
    pub scheduled_probe: Option<Box<VpnProbeResult>>,
    #[serde(default)]
    pub sweep_probe: Option<Box<VpnProbeResult>>,
    pub in_pool: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct FileDescriptor {
    pub bytes: usize,
    pub sha256: String,
}
impl FileDescriptor {
    pub fn validate(&self, limit: usize) -> Result<(), DirectoryError> {
        if self.bytes == 0 || self.bytes > limit {
            return Err(DirectoryError::SizeLimit);
        }
        if !valid_hash(&self.sha256) {
            return Err(DirectoryError::InvalidDirectory);
        }
        Ok(())
    }
    pub fn verify(&self, bytes: &[u8], limit: usize) -> Result<(), DirectoryError> {
        self.validate(limit)?;
        if bytes.len() != self.bytes || hash(bytes) != self.sha256 {
            return Err(DirectoryError::InvalidDirectory);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoolIndex {
    kind: String,
    schema_version: u32,
    pub data_commit: String,
    pub source_fetched_at: String,
    generated_at: String,
    pub index_generated_at: String,
    source_url: String,
    server_count: usize,
    pub(super) files: BTreeMap<String, FileDescriptor>,
}
pub(super) fn timestamp(value: &str) -> Result<i64, DirectoryError> {
    if value.len() != 24 {
        return Err(DirectoryError::InvalidDirectory);
    }
    let time = crate::UtcTimestamp::parse_rfc3339(value).ok_or(DirectoryError::InvalidDirectory)?;
    if time.to_rfc3339_millis() != value {
        return Err(DirectoryError::InvalidDirectory);
    }
    Ok(time.timestamp_millis())
}
pub(super) fn valid_commit(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
impl PoolIndex {
    pub fn parse(bytes: &[u8]) -> Result<Self, DirectoryError> {
        if bytes.len() > MAX_INDEX_BYTES {
            return Err(DirectoryError::SizeLimit);
        }
        let index: Self =
            serde_json::from_slice(bytes).map_err(|_| DirectoryError::InvalidDirectory)?;
        index.validate()?;
        Ok(index)
    }
    fn validate(&self) -> Result<(), DirectoryError> {
        if self.schema_version != 1 {
            return Err(DirectoryError::UnsupportedVersion);
        }
        if self.kind != "vpngate-pool"
            || self.source_url != SOURCE
            || !valid_commit(&self.data_commit)
            || self.server_count > MAX_SERVERS
        {
            return Err(DirectoryError::InvalidDirectory);
        }
        let source = timestamp(&self.source_fetched_at)?;
        let generated = timestamp(&self.generated_at)?;
        if generated < source || timestamp(&self.index_generated_at)? < generated {
            return Err(DirectoryError::InvalidDirectory);
        }
        for path in [SERVERS_PATH, COUNTRIES_PATH] {
            self.files
                .get(path)
                .ok_or(DirectoryError::InvalidDirectory)?
                .validate(MAX_DIRECTORY_BYTES)?;
        }
        Ok(())
    }
    pub fn not_older_than(&self, previous: &Self) -> Result<(), DirectoryError> {
        if timestamp(&self.source_fetched_at)? < timestamp(&previous.source_fetched_at)?
            || timestamp(&self.index_generated_at)? < timestamp(&previous.index_generated_at)?
        {
            return Err(DirectoryError::InvalidDirectory);
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct PoolServer {
    #[serde(flatten)]
    pub wire: WireServer,
    config: ConfigDescriptor,
    first_seen_at: String,
    last_seen_at: String,
    present_in_latest_source: bool,
    probe_reason: String,
    probe_targets: Vec<Endpoint>,
    // The historical `tcp_probe` is ignored; these tunnel tests replace it.
    #[serde(default, deserialize_with = "probe::lenient_probe")]
    vpn_probe: Option<WireVpnProbe>,
    #[serde(default, deserialize_with = "probe::lenient_probe")]
    local_vpn_probe: Option<WireVpnProbe>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Endpoint {
    ip: String,
    port: u16,
}
#[derive(Clone, Serialize, Deserialize)]
struct ConfigDescriptor {
    path: String,
    #[serde(flatten)]
    file: FileDescriptor,
}
impl PoolServer {
    pub fn config_path(&self) -> &str {
        &self.config.path
    }
    pub fn summary(&self) -> Result<ServerSummary, DirectoryError> {
        let ip = validate_server_metadata(&self.wire)?;
        if !self.wire.openvpn_config_base64.is_empty()
            || self.config.path != format!("pool/configs/{}.json", self.wire.openvpn_config_sha256)
            || timestamp(&self.first_seen_at)? > timestamp(&self.last_seen_at)?
            || self.probe_targets.len() > 8
            || self
                .probe_targets
                .iter()
                .any(|e| e.ip != self.wire.ip || e.port == 0)
            || !matches!(
                self.probe_reason.as_str(),
                "tcp"
                    | "udp"
                    | "non_public_ip"
                    | "complex_configuration"
                    | "ambiguous_endpoint"
                    | "ambiguous_protocol"
            )
        {
            return Err(DirectoryError::InvalidDirectory);
        }
        self.config.file.validate(MAX_CONFIG_JSON_BYTES)?;
        // UDP nodes publish no probe targets; their endpoint is validated
        // against the node address once the configuration is fetched.
        let (protocol, unsupported) = match self.probe_reason.as_str() {
            "tcp" if !self.probe_targets.is_empty() => (Some(NodeProtocol::Tcp), None),
            "udp" => (Some(NodeProtocol::Udp), None),
            _ => (None, Some(UnsupportedReason::InvalidEndpoint)),
        };
        let observation = |probe: &Option<WireVpnProbe>, source| {
            probe.as_ref().and_then(|p| {
                p.result(source, &self.wire.openvpn_config_sha256, &self.probe_reason)
            })
        };
        let scheduled_probe = observation(&self.vpn_probe, probe::SCHEDULED_SOURCE);
        let sweep_probe = observation(&self.local_vpn_probe, probe::SWEEP_SOURCE);
        let verdict = probe::verdict(&[scheduled_probe.as_ref(), sweep_probe.as_ref()]);
        let mut summary = server_summary(&self.wire, ip, unsupported);
        summary.protocol = protocol;
        summary.pool = Some(PoolMetadata {
            first_seen_at: self.first_seen_at.clone(),
            last_seen_at: self.last_seen_at.clone(),
            present_in_latest_source: self.present_in_latest_source,
            vpn_status: verdict.status,
            vpn_checked_at: verdict.checked_at,
            vpn_last_success_at: verdict.last_success_at,
            vpn_https_ms: verdict.https_ms,
            scheduled_probe: scheduled_probe.map(Box::new),
            sweep_probe: sweep_probe.map(Box::new),
            in_pool: true,
        });
        Ok(summary)
    }
    pub fn configuration(
        &self,
        bytes: &[u8],
    ) -> Result<(ServerSummary, WireServer), DirectoryError> {
        self.config.file.verify(bytes, MAX_CONFIG_JSON_BYTES)?;
        let config: ConfigDocument =
            serde_json::from_slice(bytes).map_err(|_| DirectoryError::InvalidDirectory)?;
        if config.schema_version != 1 {
            return Err(DirectoryError::UnsupportedVersion);
        }
        if config.kind != "vpngate-pool-config"
            || config.openvpn_config_sha256 != self.wire.openvpn_config_sha256
            || config.openvpn_config_bytes != self.wire.openvpn_config_bytes
        {
            return Err(DirectoryError::InvalidDirectory);
        }
        let mut wire = self.wire.clone();
        wire.openvpn_config_base64 = config.openvpn_config_base64;
        let (validated, _) = validate_server(&wire)?;
        if validated.unsupported_reason.is_some() {
            return Err(DirectoryError::UnsupportedProfile);
        }
        let mut summary = self.summary()?;
        summary.unsupported_reason = None;
        // The fetched configuration, not the pool classification, decides the transport.
        summary.protocol = validated.protocol;
        Ok((summary, wire))
    }
}
#[derive(Serialize, Deserialize)]
struct ConfigDocument {
    kind: String,
    schema_version: u32,
    openvpn_config_base64: String,
    openvpn_config_sha256: String,
    openvpn_config_bytes: usize,
}
#[derive(Deserialize)]
struct ServersDocument {
    kind: String,
    schema_version: u32,
    source_fetched_at: String,
    server_count: usize,
    servers: Vec<PoolServer>,
}
#[derive(Deserialize)]
struct CountriesDocument {
    kind: String,
    schema_version: u32,
    source_fetched_at: String,
    server_count: usize,
    countries: Vec<PoolCountry>,
}
#[derive(Deserialize)]
struct PoolCountry {
    #[serde(deserialize_with = "required_nullable")]
    code: Option<String>,
    names: Vec<String>,
    server_count: usize,
}

#[derive(Clone)]
pub struct PoolCatalogue {
    pub index: PoolIndex,
    pub(super) nodes: Vec<PoolServer>,
    servers_json: String,
    countries_json: String,
}
impl PoolCatalogue {
    pub fn parse(
        index: PoolIndex,
        servers: &[u8],
        countries: &[u8],
    ) -> Result<Self, DirectoryError> {
        index.validate()?;
        index.files[SERVERS_PATH].verify(servers, MAX_DIRECTORY_BYTES)?;
        index.files[COUNTRIES_PATH].verify(countries, MAX_DIRECTORY_BYTES)?;
        let nodes: ServersDocument =
            serde_json::from_slice(servers).map_err(|_| DirectoryError::InvalidDirectory)?;
        let regions: CountriesDocument =
            serde_json::from_slice(countries).map_err(|_| DirectoryError::InvalidDirectory)?;
        if nodes.schema_version != 1 || regions.schema_version != 1 {
            return Err(DirectoryError::UnsupportedVersion);
        }
        if nodes.kind != "vpngate-pool"
            || regions.kind != "vpngate-pool"
            || nodes.source_fetched_at != index.source_fetched_at
            || regions.source_fetched_at != index.source_fetched_at
            || nodes.server_count != index.server_count
            || regions.server_count != index.server_count
            || nodes.servers.len() != index.server_count
            || regions.countries.len() > MAX_SERVERS
        {
            return Err(DirectoryError::InvalidDirectory);
        }
        let mut ids = HashSet::new();
        let mut counts =
            BTreeMap::<Option<String>, (usize, std::collections::BTreeSet<String>)>::new();
        for node in &nodes.servers {
            let summary = node.summary()?;
            if !ids.insert(&node.wire.id)
                || timestamp(&node.last_seen_at)? > timestamp(&index.source_fetched_at)?
            {
                return Err(DirectoryError::InvalidDirectory);
            }
            let entry = counts.entry(summary.country_code).or_default();
            entry.0 += 1;
            if let Some(name) = summary.country_name {
                entry.1.insert(name);
            }
        }
        for region in &regions.countries {
            let names = region
                .names
                .iter()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>();
            if names.len() != region.names.len()
                || counts.remove(&region.code) != Some((region.server_count, names))
            {
                return Err(DirectoryError::InvalidDirectory);
            }
        }
        if !counts.is_empty() {
            return Err(DirectoryError::InvalidDirectory);
        }
        Ok(Self {
            index,
            nodes: nodes.servers,
            servers_json: String::from_utf8(servers.to_vec())
                .map_err(|_| DirectoryError::InvalidDirectory)?,
            countries_json: String::from_utf8(countries.to_vec())
                .map_err(|_| DirectoryError::InvalidDirectory)?,
        })
    }
    /// A refresh often finds the same pool files behind the index. An equal
    /// descriptor names exactly the bytes that are already saved.
    pub(super) fn file(&self, path: &str, wanted: &FileDescriptor) -> Option<&[u8]> {
        let bytes = match path {
            SERVERS_PATH => self.servers_json.as_bytes(),
            COUNTRIES_PATH => self.countries_json.as_bytes(),
            _ => return None,
        };
        (self.index.files.get(path) == Some(wanted)).then_some(bytes)
    }
    pub(super) fn selected(&self, selection: &Selection) -> Result<&PoolServer, DirectoryError> {
        self.nodes
            .iter()
            .find(|s| {
                s.wire.id == selection.server_id
                    && s.wire.openvpn_config_sha256 == selection.config_sha256
            })
            .ok_or(DirectoryError::StaleSelection)
    }
}
#[derive(Serialize, Deserialize)]
struct PoolCache {
    version: u32,
    index: PoolIndex,
    servers_json: String,
    countries_json: String,
    source_url: String,
    fetched_at_unix_ms: u64,
    skip_raw: bool,
}
impl ServerSummary {
    pub(super) fn verified_for_region(&self, country: &str, now_ms: i64) -> bool {
        const DAY_MS: i64 = 86_400_000;
        self.country_code.as_deref() == Some(country)
            && self.unsupported_reason.is_none()
            && self.pool.as_ref().is_some_and(|m| {
                // The upstream CSV is a partial snapshot. Membership in the
                // public pool and the verdict for this configuration are
                // authoritative, even when a later CSV omits the server.
                m.in_pool
                    && m.vpn_status == VpnProbeStatus::Verified
                    && m.vpn_checked_at
                        .as_deref()
                        .and_then(|s| timestamp(s).ok())
                        .is_some_and(|checked| {
                            (0..=DAY_MS).contains(&now_ms.saturating_sub(checked))
                        })
            })
    }
}

struct Observation {
    directory: std::path::PathBuf,
    id: String,
    good: bool,
    expires: std::time::Instant,
}
static RECENT: std::sync::Mutex<std::collections::VecDeque<Observation>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

impl CatalogueStore {
    /// Applies only after normal public membership, configuration and
    /// 24-hour validation. No endpoint or test result is written to disk.
    pub fn observe_region_node(&self, id: &str, good: bool) {
        let now = std::time::Instant::now();
        let mut recent = RECENT.lock().unwrap_or_else(|e| e.into_inner());
        recent.retain(|o| o.expires > now && !(o.directory == self.directory && o.id == id));
        if recent.len() >= 256 {
            recent.pop_front();
        }
        recent.push_back(Observation {
            directory: self.directory.clone(),
            id: id.into(),
            good,
            expires: now + std::time::Duration::from_secs(if good { 900 } else { 180 }),
        });
    }

    pub(super) fn clear_observations(&self) {
        RECENT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|o| o.directory != self.directory);
    }

    pub(super) fn ranked_nodes(
        &self,
        entries: impl IntoIterator<Item = Result<ServerSummary, DirectoryError>>,
        country: &str,
        excluded: &HashSet<String>,
        now_ms: i64,
    ) -> Result<Vec<ServerSummary>, DirectoryError> {
        let now = std::time::Instant::now();
        let recent = RECENT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|o| o.directory == self.directory && o.expires > now)
            .map(|o| (o.id.clone(), o.good))
            .collect::<std::collections::HashMap<_, _>>();
        select_ranked(entries, country, excluded, now_ms, &recent)
    }
}

#[cfg(test)]
pub(super) fn select_region_nodes(
    entries: impl IntoIterator<Item = Result<ServerSummary, DirectoryError>>,
    country: &str,
    excluded: &HashSet<String>,
    now_ms: i64,
) -> Result<Vec<ServerSummary>, DirectoryError> {
    select_ranked(entries, country, excluded, now_ms, &Default::default())
}

fn select_ranked(
    entries: impl IntoIterator<Item = Result<ServerSummary, DirectoryError>>,
    country: &str,
    excluded: &HashSet<String>,
    now_ms: i64,
    recent: &std::collections::HashMap<String, bool>,
) -> Result<Vec<ServerSummary>, DirectoryError> {
    let mut servers = Vec::new();
    for entry in entries {
        let summary = entry?;
        if summary.verified_for_region(country, now_ms) && !excluded.contains(&summary.id) {
            servers.push(summary);
        }
    }
    // Prefer currently advertised nodes, then fill remaining slots from
    // the same verified pool. Never use favorite or legacy-only entries.
    let advertised =
        |s: &ServerSummary| s.pool.as_ref().is_some_and(|m| m.present_in_latest_source);
    let rank = |s: &ServerSummary| match recent.get(&s.id) {
        Some(true) => 0,
        None => 1,
        Some(false) => 2,
    };
    // Use coarse age buckets to avoid letting tiny latency differences
    // permanently favor an old probe. Cooling never removes the last option.
    let age = |s: &ServerSummary| {
        s.pool
            .as_ref()
            .and_then(|p| p.vpn_checked_at.as_deref())
            .and_then(|time| timestamp(time).ok())
            .map_or(i64::MAX, |checked| {
                now_ms.saturating_sub(checked) / 7_200_000
            })
    };
    servers.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then_with(|| advertised(b).cmp(&advertised(a)))
            .then_with(|| age(a).cmp(&age(b)))
            .then_with(|| ListSort::Latency.compare(a, b))
    });
    let mut seen = HashSet::new();
    servers.retain(|s| seen.insert(s.ip.to_canonical()));
    servers.truncate(crate::exit_region::MAX_NODES);
    Ok(servers)
}

impl CatalogueStore {
    /// Read the public snapshot directly. A favorite can be eligible only by
    /// virtue of its public entry and is never promoted by its favorite flag.
    /// `excluded` holds server IDs that must not take a slot.
    pub fn region_candidates(
        &self,
        country: &str,
        excluded: &HashSet<String>,
    ) -> Result<Vec<ServerSummary>, DirectoryError> {
        Ok(self
            .cached_region_candidates(country, excluded)?
            .unwrap_or_default())
    }

    /// No local pool means the user has not downloaded the public list yet.
    /// Only an existing pool can trigger a subsequent automatic refresh.
    pub fn cached_region_candidates(
        &self,
        country: &str,
        excluded: &HashSet<String>,
    ) -> Result<Option<Vec<ServerSummary>>, DirectoryError> {
        Ok(self
            .regional_snapshot(country, excluded)?
            .map(|(servers, _)| servers))
    }

    /// Return candidates and age from the same validated local snapshot.
    pub fn regional_snapshot(
        &self,
        country: &str,
        excluded: &HashSet<String>,
    ) -> Result<Option<(Vec<ServerSummary>, u64)>, DirectoryError> {
        let Some((pool, fetched, ..)) = self.load_pool()? else {
            return Ok(None);
        };
        let now = crate::UtcTimestamp::now().timestamp_millis();
        let age = (now.max(0) as u64).saturating_sub(fetched) / 1000;
        self.ranked_nodes(
            pool.nodes.into_iter().map(|node| node.summary()),
            country,
            excluded,
            now,
        )
        .map(|servers| Some((servers, age)))
    }

    pub(super) fn load_pool(
        &self,
    ) -> Result<Option<(PoolCatalogue, u64, String, bool)>, DirectoryError> {
        let path = self.directory.join("pool-cache.json");
        let bytes = match bounded_read(&path, MAX_DIRECTORY_BYTES * 4 + MAX_INDEX_BYTES * 2) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(DirectoryError::CacheIo),
        };
        let cache: PoolCache =
            serde_json::from_slice(&bytes).map_err(|_| DirectoryError::InvalidDirectory)?;
        if cache.version != 2 || !approved_url(&cache.source_url) {
            return Err(DirectoryError::InvalidDirectory);
        }
        Ok(Some((
            PoolCatalogue::parse(
                cache.index,
                cache.servers_json.as_bytes(),
                cache.countries_json.as_bytes(),
            )?,
            cache.fetched_at_unix_ms,
            cache.source_url,
            cache.skip_raw,
        )))
    }
    pub(super) fn save_pool(
        &self,
        pool: &PoolCatalogue,
        time: u64,
        source: &str,
        skip_raw: bool,
    ) -> Result<(), DirectoryError> {
        if !approved_url(source) {
            return Err(DirectoryError::InvalidDirectory);
        }
        if let Ok(Some((previous, ..))) = self.load_pool() {
            pool.index.not_older_than(&previous.index)?;
        }
        atomic_json(
            &self.directory.join("pool-cache.json"),
            &PoolCache {
                version: 2,
                index: pool.index.clone(),
                servers_json: pool.servers_json.clone(),
                countries_json: pool.countries_json.clone(),
                source_url: source.into(),
                fetched_at_unix_ms: time,
                skip_raw,
            },
        )
    }
}
