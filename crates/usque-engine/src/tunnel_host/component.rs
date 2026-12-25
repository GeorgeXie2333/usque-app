//! Optional, version-locked package. The signed header commits to the exact
//! executable, architecture, upstream source, build version and wire protocol.
//! No paths or commands are taken from the manifest.
use super::{bridge, sandbox};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};
use tempfile::TempPath;

pub const LIMIT: usize = 96 * 1024 * 1024;
pub(super) fn sha256(input: &[u8]) -> String {
    Sha256::digest(input)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
pub const INVALID: &str = "TUNNEL_UNTRUSTED_COMPONENT";
const KEY: &str = include_str!("../../../../packaging/linux/release-public-key.hex");
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const SOURCE: &str = "95a2e917c062e198555acd6c3f541636cbf0010a";
pub fn name() -> String {
    format!(
        "usque-tunnel-host-v{VERSION}-{}-{}.utb",
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    kind: String,
    version: String,
    protocol: u32,
    source: String,
    os: String,
    arch: String,
    size: usize,
    sha256: String,
}
pub struct Package {
    data: Vec<u8>,
    offset: usize,
    pub hash: String,
}
pub struct Image {
    #[cfg(windows)]
    _lock: fs::File,
    // Unlock before TempPath unlinks the executable on Windows.
    pub path: TempPath,
}
impl Package {
    pub fn installed(root: &Path) -> Result<Self, String> {
        Self::read(&root.join(name()))
    }
    pub fn read(path: &Path) -> Result<Self, String> {
        let f = fs::File::open(path).map_err(|_| "TUNNEL_COMPONENT_MISSING")?;
        let meta = f.metadata().map_err(|_| INVALID)?;
        if !meta.is_file() || meta.len() > LIMIT as u64 {
            return Err(INVALID.into());
        }
        let mut data = Vec::new();
        f.take(LIMIT as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| INVALID)?;
        Self::parse(data)
    }
    pub fn parse(data: Vec<u8>) -> Result<Self, String> {
        let key = KEY.trim();
        if key.len() != 64 || !key.is_ascii() {
            return Err(INVALID.into());
        }
        let mut bytes = [0u8; 32];
        for (n, b) in bytes.iter_mut().enumerate() {
            *b = u8::from_str_radix(&key[n * 2..n * 2 + 2], 16).map_err(|_| INVALID)?
        }
        Self::verify(data, &bytes)
    }
    fn verify(data: Vec<u8>, key: &[u8]) -> Result<Self, String> {
        if data.len() < 70 || data.len() > LIMIT {
            return Err(INVALID.into());
        }
        let n = u32::from_be_bytes(data[..4].try_into().map_err(|_| INVALID)?) as usize;
        if n == 0 || n > 4096 || n + 68 >= data.len() {
            return Err(INVALID.into());
        }
        let offset = n + 68;
        let header = &data[68..offset];
        UnparsedPublicKey::new(&ED25519, key)
            .verify(header, &data[4..68])
            .map_err(|_| INVALID)?;
        let m: Manifest = serde_json::from_slice(header).map_err(|_| INVALID)?;
        if m.kind != "usque-tunnel-host"
            || m.version != VERSION
            || m.protocol != 1
            || m.source != SOURCE
            || m.os != std::env::consts::OS
            || m.arch != std::env::consts::ARCH
            || m.size != data.len() - offset
            || m.sha256 != sha256(&data[offset..])
        {
            return Err(INVALID.into());
        }
        Ok(Self {
            data,
            offset,
            hash: m.sha256,
        })
    }
    pub fn image(&self, root: &Path) -> Result<Image, String> {
        let image = self.unpack(root)?;
        #[cfg(windows)]
        usque_platform::windows_authenticode::verify_same_signer(
            &std::env::current_exe().map_err(|_| INVALID)?,
            &image.path,
        )
        .map_err(|_| INVALID)?;
        #[cfg(target_os = "macos")]
        {
            let fingerprint =
                include_str!("../../../../packaging/macos/release-certificate.sha256").trim();
            let check = std::process::Command::new("/usr/bin/codesign")
                .args(["--verify", "--strict"])
                .arg(&image.path)
                .output()
                .map_err(|_| INVALID)?;
            if !check.status.success()
                || !leaf_certificate(root, &image.path)?.eq_ignore_ascii_case(fingerprint)
            {
                return Err(INVALID.into());
            }
        }
        Ok(image)
    }
    // Only `image` may hand the result to a caller: this checks no platform signature.
    fn unpack(&self, root: &Path) -> Result<Image, String> {
        let mut file = tempfile::Builder::new()
            .prefix("usque-tunnel-")
            .suffix(std::env::consts::EXE_SUFFIX)
            .tempfile_in(root)
            .map_err(|_| INVALID)?;
        file.write_all(&self.data[self.offset..])
            .map_err(|_| INVALID)?;
        file.as_file().sync_all().map_err(|_| INVALID)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.as_file()
                .set_permissions(fs::Permissions::from_mode(0o700))
                .map_err(|_| INVALID)?;
        }
        let path = file.into_temp_path();
        #[cfg(windows)]
        let lock = {
            use std::os::windows::fs::OpenOptionsExt;
            let mut lock = fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(&path)
                .map_err(|_| INVALID)?;
            let mut bytes = Vec::new();
            (&mut lock)
                .take(LIMIT as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| INVALID)?;
            if sha256(&bytes) != self.hash {
                return Err(INVALID.into());
            }
            lock
        };
        Ok(Image {
            path,
            #[cfg(windows)]
            _lock: lock,
        })
    }
    pub async fn install(self, root: &Path) -> Result<(), String> {
        let image = self.image(root)?;
        let mut process = sandbox::spawn(&image).map_err(|_| INVALID)?;
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            bridge::check(&mut process),
        )
        .await
        .map_err(|_| INVALID)?
        .map_err(|_| INVALID)?;
        super::persist(root, &name(), &self.data)
    }
}

// codesign writes DER certificates to `<prefix>0`, `<prefix>1` and so on, leaf
// first. It never writes them to stdout.
#[cfg(target_os = "macos")]
fn leaf_certificate(root: &Path, image: &Path) -> Result<String, String> {
    let directory = tempfile::tempdir_in(root).map_err(|_| INVALID)?;
    let mut option = std::ffi::OsString::from("--extract-certificates=");
    option.push(directory.path().join("cert"));
    let result = std::process::Command::new("/usr/bin/codesign")
        .arg("--display")
        .arg(option)
        .arg(image)
        .output()
        .map_err(|_| INVALID)?;
    if !result.status.success() {
        return Err(INVALID.into());
    }
    let leaf = fs::read(directory.path().join("cert0")).map_err(|_| INVALID)?;
    Ok(sha256(&leaf))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair},
    };
    #[test]
    fn signature_binds_binary_and_platform() {
        let keys = Ed25519KeyPair::from_pkcs8(
            Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
                .unwrap()
                .as_ref(),
        )
        .unwrap();
        let body = b"non-executable test data";
        let header=serde_json::to_vec(&serde_json::json!({"kind":"usque-tunnel-host","version":VERSION,"protocol":1,"source":SOURCE,"os":std::env::consts::OS,"arch":std::env::consts::ARCH,"size":body.len(),"sha256":sha256(body)})).unwrap();
        let mut p = (header.len() as u32).to_be_bytes().to_vec();
        p.extend_from_slice(keys.sign(&header).as_ref());
        p.extend_from_slice(&header);
        p.extend_from_slice(body);
        assert!(Package::verify(p.clone(), keys.public_key().as_ref()).is_ok());
        assert!(Package::parse(p.clone()).is_err());
        for i in [0, 5, 69, p.len() - 1] {
            let mut b = p.clone();
            b[i] ^= 1;
            assert!(Package::verify(b, keys.public_key().as_ref()).is_err());
        }
    }
    // The release certificate cannot sign a test file, so read Apple's instead.
    #[cfg(target_os = "macos")]
    #[test]
    fn reads_the_signing_certificate_of_a_signed_file() {
        let root = tempfile::tempdir().unwrap();
        let leaf = leaf_certificate(root.path(), Path::new("/usr/bin/true")).unwrap();
        assert_eq!(leaf.len(), 64);
        assert_ne!(leaf, sha256(b""));
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
        let unsigned = root.path().join("unsigned");
        fs::write(&unsigned, b"not a signed program").unwrap();
        assert!(leaf_certificate(root.path(), &unsigned).is_err());
    }
    // Release signatures are the only part of installation this leaves out.
    #[tokio::test]
    #[ignore = "set USQUE_TUNNEL_HOST_IMAGE to a connector built for this machine"]
    async fn a_real_connector_starts_inside_the_platform_sandbox() {
        let image = std::env::var_os("USQUE_TUNNEL_HOST_IMAGE").expect("connector path");
        let data = fs::read(image).unwrap();
        let package = Package {
            hash: sha256(&data),
            offset: 0,
            data,
        };
        let root = tempfile::tempdir().unwrap();
        let image = package.unpack(root.path()).unwrap();
        let mut process = sandbox::spawn(&image).unwrap();
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            bridge::check(&mut process),
        )
        .await
        .expect("connector did not answer")
        .unwrap();
    }
}
