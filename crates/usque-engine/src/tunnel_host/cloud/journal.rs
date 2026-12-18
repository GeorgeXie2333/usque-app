//! Only remote identifiers and a binding to the original draft are persisted.
//! A lost response leaves an intent, never permission to repeat a create.
use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use uuid::Uuid;

use super::{DRIFT, Draft, JOURNAL};

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(super) enum Pending {
    Tunnel,
    Application,
    Route(IpNet),
    Dns,
    Config,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Journal {
    binding: [u8; 32],
    nonce: Uuid,
    pub pending: Option<Pending>,
    pub tunnel: Option<Uuid>,
    pub app: Option<Uuid>,
    pub aud: String,
    pub vnet: Option<Uuid>,
    pub routes: BTreeMap<IpNet, Uuid>,
    pub dns: Option<String>,
    pub version: Option<u64>,
    pub complete: bool,
    // Only an earlier unsuccessful reconciliation may offer manual review.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
}

fn path(dir: &Path, id: Uuid) -> PathBuf {
    dir.join(format!("{id}.json"))
}

pub(in crate::tunnel_host) fn has_journal(dir: &Path, id: Uuid) -> bool {
    path(dir, id).try_exists().unwrap_or(true)
}

fn binding(d: &Draft) -> Result<[u8; 32], String> {
    // Provisioning writes these three result fields back to the local profile.
    let mut source = d.clone();
    source.revision = 0;
    source.tunnel_id = None;
    source.aud.clear();
    Ok(Sha256::digest(serde_json::to_vec(&source).map_err(|_| JOURNAL)?).into())
}

impl Journal {
    pub fn new(d: &Draft, vnet: Option<Uuid>) -> Result<Self, String> {
        Ok(Self {
            binding: binding(d)?,
            nonce: Uuid::new_v4(),
            pending: None,
            tunnel: None,
            app: None,
            aud: String::new(),
            vnet,
            routes: BTreeMap::new(),
            dns: None,
            version: None,
            complete: false,
            missing: None,
        })
    }

    pub fn marker(&self) -> String {
        format!("usque-{}", self.nonce.simple())
    }

    pub fn read(dir: &Path, d: &Draft) -> Result<Self, String> {
        let mut data = Vec::new();
        fs::File::open(path(dir, d.id))
            .and_then(|f| f.take(65537).read_to_end(&mut data))
            .map_err(|_| JOURNAL)?;
        if data.len() > 65536 {
            return Err(JOURNAL.into());
        }
        let j: Self = serde_json::from_slice(&data).map_err(|_| JOURNAL)?;
        if j.binding != binding(d)?
            || j.nonce.is_nil()
            || j.routes.len() > 32
            || j.dns.as_deref().is_some_and(|id| !super::hex_id(id, 32))
            || (!j.aud.is_empty() && !super::hex_id(&j.aud, 64))
            || (j.complete
                && (d.tunnel_id.is_some() && d.tunnel_id != j.tunnel
                    || !d.aud.is_empty() && d.aud != j.aud))
        {
            return Err(DRIFT.into());
        }
        Ok(j)
    }

    pub fn save(&self, dir: &Path, id: Uuid, initial: bool) -> Result<(), String> {
        fs::create_dir_all(dir).map_err(|_| JOURNAL)?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| JOURNAL)?;
        serde_json::to_writer(&mut file, self).map_err(|_| JOURNAL)?;
        file.as_file().sync_all().map_err(|_| JOURNAL)?;
        let dest = path(dir, id);
        if initial {
            file.persist_noclobber(dest)
        } else {
            file.persist(dest)
        }
        .map_err(|_| JOURNAL)?;
        sync(dir)
    }

    pub fn clear(dir: &Path, id: Uuid) -> Result<(), String> {
        fs::remove_file(path(dir, id)).map_err(|_| JOURNAL)?;
        sync(dir)
    }
}

fn sync(_dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    fs::File::open(_dir)
        .and_then(|file| file.sync_all())
        .map_err(|_| JOURNAL)?;
    Ok(())
}
