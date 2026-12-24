//! Read-only local discovery shared by Smart's picker and each new round.
//! Logical IDs and account references stay in the engine. A candidate opens
//! credentials only when it gets a slot, through the usual managed provider.
use std::collections::{BTreeMap, BinaryHeap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use usque_core::Profile;
use usque_core::chain_exit::{
    ChainExitSettings, ChainProfileSummary, ChainSource, ImportError,
    store::{ChainProfileStore, ProfileCipher},
};
use usque_core::exit_region::MAX_NODES;
use usque_core::proton_vpn::{Node, Record, store::SessionStore};
use usque_core::vpngate::PreparedProfile;

#[derive(Clone)]
pub(crate) struct Accounts {
    pub root: PathBuf,
    pub cipher: Arc<dyn ProfileCipher>,
}

pub(crate) struct Candidate {
    country: String,
    server: String,
    choices: Vec<ChainExitSettings>,
}

impl Candidate {
    pub fn server(&self) -> &str {
        &self.server
    }

    /// A queued logical server may outlive one of its usable accounts. Check
    /// the record loaded for this attempt before committing to that account.
    pub(super) fn available_to(&self, record: &Record) -> bool {
        !record.rotation_pending
            && record
                .server_catalog
                .iter()
                .any(|node| node.id == self.server && node.country == self.country)
    }
}

type Ready<'a> = (&'a Record, &'a ChainProfileSummary);

fn ready<'a>(records: &'a [Record], library: &'a [ChainProfileSummary]) -> Vec<Ready<'a>> {
    // A migrated account can have multiple records for the same user.
    // Prefer its latest usable catalogue over a legacy duplicate.
    let mut eligible: Vec<_> = records
        .iter()
        .filter_map(|r| {
            if r.rotation_pending || r.server_catalog.is_empty() {
                return None;
            }
            let profile = library.iter().find(|p| {
                p.source == ChainSource::ProtonVpn
                    && p.id == r.id
                    && p.revision == r.revision
                    && p.endpoint == r.node.endpoint
            })?;
            Some((r, profile))
        })
        .collect();
    eligible.sort_by_key(|(r, _)| (r.version == 1, std::cmp::Reverse(r.expires_at), r.id));
    let mut users = HashSet::new();
    eligible.retain(|(record, _)| users.insert(record.session.user_id.as_str()));
    eligible
}

/// Both the picker and the scheduler walk the same immutable, deduplicated
/// view. Avoid cloning server metadata or credentials for the full catalog.
fn unique<'a>(accounts: &'a [Ready<'a>]) -> impl Iterator<Item = &'a Node> {
    let mut seen = HashSet::new();
    accounts
        .iter()
        .flat_map(|(record, _)| &record.server_catalog)
        .filter(move |node| seen.insert(node.id.as_str()))
}

pub(super) fn counts(
    records: &[Record],
    library: &[ChainProfileSummary],
) -> BTreeMap<String, usize> {
    let accounts = ready(records, library);
    let mut totals = BTreeMap::new();
    for node in unique(&accounts) {
        *totals.entry(node.country.as_str()).or_insert(0) += 1;
    }
    totals
        .into_iter()
        .map(|(country, count)| (country.to_owned(), count))
        .collect()
}

pub(super) fn catalogue(
    records: &[Record],
    library: &[ChainProfileSummary],
    country: &str,
    excluded: &HashSet<String>,
) -> Vec<Candidate> {
    let accounts = ready(records, library);
    // Only materialize account references for nodes that could get a slot.
    // Stable logical ID order breaks equal loads without extra network probes.
    let mut selected = BinaryHeap::with_capacity(MAX_NODES + 1);
    for node in
        unique(&accounts).filter(|node| node.country == country && !excluded.contains(&node.id))
    {
        selected.push((node.load, node.id.as_str()));
        if selected.len() > MAX_NODES {
            selected.pop();
        }
    }
    selected
        .into_sorted_vec()
        .into_iter()
        .map(|(_, id)| {
            let mut candidate = Candidate {
                country: country.to_owned(),
                server: id.to_owned(),
                choices: Vec::new(),
            };
            for (record, profile) in &accounts {
                if candidate.available_to(record) {
                    candidate.choices.push(profile.selection());
                }
            }
            candidate
        })
        .collect()
}

impl Accounts {
    pub fn candidates(
        &self,
        country: &str,
        excluded: &HashSet<String>,
    ) -> Result<Vec<Candidate>, ImportError> {
        let records = SessionStore::new(&self.root, &*self.cipher).records()?;
        let profiles = ChainProfileStore::new(&self.root, &*self.cipher).list()?;
        Ok(catalogue(&records, &profiles, country, excluded))
    }

    pub fn prepare(&self, candidate: Candidate) -> Option<PreparedProfile> {
        for choice in &candidate.choices {
            let mut reference = choice.clone();
            reference.proton_server_id = Some(candidate.server.clone());
            let profile = Profile {
                chain_exit: Some(reference),
                ..Profile::default()
            };
            let Ok(Some((_, mut prepared))) =
                usque_core::chain_exit::prepare_selection(&self.root, &profile, &*self.cipher)
            else {
                continue;
            };
            if super::manager::attach_checked(
                &self.root,
                self.cipher.clone(),
                &mut prepared,
                |record| candidate.available_to(record),
            )
            .is_ok()
            {
                return Some(prepared);
            }
        }
        None
    }
}
