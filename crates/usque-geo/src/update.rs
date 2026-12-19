use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::cache::{
    atomic_write, cached_geoip_countries, geoip_cache_path, global_geoip_cache_path,
    global_geosite_cache_path,
};
use crate::country::CountryCode;
use crate::error::{ArtifactKind, GeoError};
use crate::fetch::{
    ALLOWED_HOSTS, HttpFetch, MAX_CHECKSUM_BYTES, MAX_GEOIP_BYTES, MAX_GEOSITE_BYTES,
    MAX_GLOBAL_GEOIP_BYTES, fetch_first_ok, geoip_dat_url, geoip_sha256_url, geosite_dat_url,
    geosite_sha256_url,
};
use crate::geoip::GeoIpSet;
use crate::geosite::GeoSiteSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateStatus {
    UpToDate,
    Updated,
    Failed { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArtifactScope {
    Country(CountryCode),
    Global,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactResult {
    pub scope: ArtifactScope,
    pub kind: ArtifactKind,
    pub status: UpdateStatus,
}

pub struct GeoDownloader<F> {
    fetch: F,
    cache_dir: PathBuf,
    aggregate_update: tokio::sync::Mutex<()>,
}

impl<F: HttpFetch> GeoDownloader<F> {
    pub fn new(fetch: F, cache_dir: impl Into<PathBuf>) -> Self {
        Self {
            fetch,
            cache_dir: cache_dir.into(),
            aggregate_update: tokio::sync::Mutex::new(()),
        }
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    pub async fn download_geoip(&self, country: &CountryCode) -> Result<(), GeoError> {
        let bytes = self.fetch_verified_geoip(country).await?;
        atomic_write(&geoip_cache_path(&self.cache_dir, country), &bytes)
    }

    /// Fetches and verifies v2fly's global `dlc.dat` release artifact.
    pub async fn download_geosite(&self) -> Result<(), GeoError> {
        let bytes = self.fetch_verified_geosite().await?;
        if let Ok(previous) = std::fs::read(global_geosite_cache_path(&self.cache_dir)) {
            crate::ads::retain_valid_ads(&self.cache_dir, &previous)?;
        }
        if crate::AdsRules::load(&self.cache_dir).is_ok() && crate::AdsRules::parse(&bytes).is_err()
        {
            return Err(GeoError::InvalidGeoSite);
        }
        atomic_write(&global_geosite_cache_path(&self.cache_dir), &bytes)
    }

    pub async fn update_cached(&self) -> Vec<ArtifactResult> {
        let mut jobs = Vec::new();
        if let Ok(countries) = cached_geoip_countries(&self.cache_dir) {
            for country in countries {
                jobs.push(country);
            }
        }

        let mut results = Vec::with_capacity(jobs.len() + 1);
        for chunk in jobs.chunks(2) {
            if let [left, right] = chunk {
                let (left, right) = tokio::join!(self.update_geoip(left), self.update_geoip(right));
                results.push(left);
                results.push(right);
            } else if let [country] = chunk {
                results.push(self.update_geoip(country).await);
            }
        }
        results.push(self.update_geosite().await);
        results
    }

    pub async fn update_geoip(&self, country: &CountryCode) -> ArtifactResult {
        match self.update_geoip_inner(country).await {
            Ok(status) => ArtifactResult {
                scope: ArtifactScope::Country(country.clone()),
                kind: ArtifactKind::GeoIp,
                status,
            },
            Err(error) => ArtifactResult {
                scope: ArtifactScope::Country(country.clone()),
                kind: ArtifactKind::GeoIp,
                status: UpdateStatus::Failed {
                    reason: error.to_string(),
                },
            },
        }
    }

    /// Ads-only refresh requires the complete category even on first download.
    pub async fn update_ads(&self) -> ArtifactResult {
        ArtifactResult {
            scope: ArtifactScope::Global,
            kind: ArtifactKind::GeoSite,
            status: self
                .update_geosite_inner(true)
                .await
                .unwrap_or_else(|error| UpdateStatus::Failed {
                    reason: error.to_string(),
                }),
        }
    }

    pub async fn update_geosite(&self) -> ArtifactResult {
        match self.update_geosite_inner(false).await {
            Ok(status) => ArtifactResult {
                scope: ArtifactScope::Global,
                kind: ArtifactKind::GeoSite,
                status,
            },
            Err(error) => ArtifactResult {
                scope: ArtifactScope::Global,
                kind: ArtifactKind::GeoSite,
                status: UpdateStatus::Failed {
                    reason: error.to_string(),
                },
            },
        }
    }

    async fn update_geoip_inner(&self, country: &CountryCode) -> Result<UpdateStatus, GeoError> {
        if country.as_str() != "CN" {
            let bytes = self.fetch_verified_geoip(country).await?;
            let path = geoip_cache_path(&self.cache_dir, country);
            if std::fs::read(&path).is_ok_and(|existing| existing == bytes) {
                return Ok(UpdateStatus::UpToDate);
            }
            atomic_write(&path, &bytes)?;
            return Ok(UpdateStatus::Updated);
        }
        let expected = self.fetch_geoip_digest(country).await?;
        let path = geoip_cache_path(&self.cache_dir, country);
        if let Ok(existing) = std::fs::read(&path)
            && sha256_digest(&existing) == expected
        {
            GeoIpSet::from_v2ray_dat(&existing, country)?;
            return Ok(UpdateStatus::UpToDate);
        }
        let bytes = self.fetch_geoip_dat(country).await?;
        if sha256_digest(&bytes) != expected {
            return Err(GeoError::ChecksumMismatch);
        }
        GeoIpSet::from_v2ray_dat(&bytes, country)?;
        atomic_write(&path, &bytes)?;
        Ok(UpdateStatus::Updated)
    }

    async fn update_geosite_inner(&self, require_ads: bool) -> Result<UpdateStatus, GeoError> {
        let expected = self.fetch_geosite_digest().await?;
        let path = global_geosite_cache_path(&self.cache_dir);
        if let Ok(existing) = std::fs::read(&path)
            && sha256_digest(&existing) == expected
        {
            GeoSiteSet::validate_v2ray_dat(&existing)?;
            if require_ads {
                crate::AdsRules::parse(&existing)?;
            }
            return Ok(UpdateStatus::UpToDate);
        }
        let bytes = self.fetch_geosite_dat().await?;
        if sha256_digest(&bytes) != expected {
            return Err(GeoError::ChecksumMismatch);
        }
        GeoSiteSet::validate_v2ray_dat(&bytes)?;
        if require_ads {
            crate::AdsRules::parse(&bytes)?;
        }
        if let Ok(previous) = std::fs::read(&path) {
            crate::ads::retain_valid_ads(&self.cache_dir, &previous)?;
        }
        if crate::AdsRules::load(&self.cache_dir).is_ok() && crate::AdsRules::parse(&bytes).is_err()
        {
            return Err(GeoError::InvalidGeoSite);
        }
        atomic_write(&path, &bytes)?;
        Ok(UpdateStatus::Updated)
    }

    async fn fetch_verified_geoip(&self, country: &CountryCode) -> Result<Vec<u8>, GeoError> {
        if country.as_str() != "CN" {
            // Serialize shared-catalog checks and extraction within a downloader.
            let _guard = self.aggregate_update.lock().await;
            let expected = self.fetch_geoip_digest(country).await?;
            let path = global_geoip_cache_path(&self.cache_dir);
            if let Ok(existing) = read_aggregate(&path)
                && sha256_digest(&existing) == expected
            {
                return crate::geoip::extract_country(&existing, country);
            }
            let bytes = self.fetch_geoip_dat(country).await?;
            if sha256_digest(&bytes) != expected {
                return Err(GeoError::ChecksumMismatch);
            }
            let selected = crate::geoip::extract_country(&bytes, country)?;
            atomic_write(&path, &bytes)?;
            return Ok(selected);
        }
        let expected = self.fetch_geoip_digest(country).await?;
        let bytes = self.fetch_geoip_dat(country).await?;
        if sha256_digest(&bytes) != expected {
            return Err(GeoError::ChecksumMismatch);
        }
        GeoIpSet::from_v2ray_dat(&bytes, country)?;
        Ok(bytes)
    }

    async fn fetch_geoip_digest(&self, country: &CountryCode) -> Result<[u8; 32], GeoError> {
        let urls = url_fallbacks(|host| geoip_sha256_url(host, country))?;
        let body = fetch_first_ok(&self.fetch, urls, MAX_CHECKSUM_BYTES)
            .await
            .map_err(|error| map_geoip_404(country, error))?;
        let text = std::str::from_utf8(&body).map_err(|_| GeoError::InvalidChecksum)?;
        parse_sha256sum(text)
    }

    async fn fetch_geoip_dat(&self, country: &CountryCode) -> Result<Vec<u8>, GeoError> {
        let urls = url_fallbacks(|host| geoip_dat_url(host, country))?;
        let max_bytes = if country.as_str() == "CN" {
            MAX_GEOIP_BYTES
        } else {
            MAX_GLOBAL_GEOIP_BYTES
        };
        let body = fetch_first_ok(&self.fetch, urls, max_bytes)
            .await
            .map_err(|error| map_geoip_404(country, error))?;
        Ok(body.into())
    }

    async fn fetch_verified_geosite(&self) -> Result<Vec<u8>, GeoError> {
        let expected = self.fetch_geosite_digest().await?;
        let bytes = self.fetch_geosite_dat().await?;
        if sha256_digest(&bytes) != expected {
            return Err(GeoError::ChecksumMismatch);
        }
        GeoSiteSet::validate_v2ray_dat(&bytes)?;
        Ok(bytes)
    }

    async fn fetch_geosite_digest(&self) -> Result<[u8; 32], GeoError> {
        let body = fetch_first_ok(
            &self.fetch,
            url_fallbacks(geosite_sha256_url)?,
            MAX_CHECKSUM_BYTES,
        )
        .await?;
        let text = std::str::from_utf8(&body).map_err(|_| GeoError::InvalidChecksum)?;
        parse_sha256sum(text)
    }

    async fn fetch_geosite_dat(&self) -> Result<Vec<u8>, GeoError> {
        let body = fetch_first_ok(
            &self.fetch,
            url_fallbacks(geosite_dat_url)?,
            MAX_GEOSITE_BYTES,
        )
        .await?;
        Ok(body.into())
    }
}

fn url_fallbacks(
    build: impl Fn(&str) -> Result<String, GeoError>,
) -> Result<Vec<String>, GeoError> {
    ALLOWED_HOSTS.iter().copied().map(build).collect()
}

fn map_geoip_404(country: &CountryCode, error: GeoError) -> GeoError {
    match error {
        GeoError::HttpStatus(404) => GeoError::GeoIpNotFound(country.clone()),
        other => other,
    }
}

fn sha256_digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn read_aggregate(path: &Path) -> Result<Vec<u8>, GeoError> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take((MAX_GLOBAL_GEOIP_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_GLOBAL_GEOIP_BYTES {
        return Err(GeoError::PayloadTooLarge(MAX_GLOBAL_GEOIP_BYTES));
    }
    Ok(bytes)
}

pub(crate) fn parse_sha256sum(text: &str) -> Result<[u8; 32], GeoError> {
    let token = text
        .split_whitespace()
        .next()
        .ok_or(GeoError::InvalidChecksum)?;
    if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(GeoError::InvalidChecksum);
    }
    let mut digest = [0_u8; 32];
    for (index, chunk) in token.as_bytes().chunks_exact(2).enumerate() {
        let hex = std::str::from_utf8(chunk).map_err(|_| GeoError::InvalidChecksum)?;
        digest[index] = u8::from_str_radix(hex, 16).map_err(|_| GeoError::InvalidChecksum)?;
    }
    Ok(digest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;

    struct AdsFetch(Vec<u8>);
    impl HttpFetch for AdsFetch {
        async fn get_capped(&self, url: &str, _: usize) -> Result<crate::FetchedBody, GeoError> {
            let body = if url.ends_with(".sha256sum") {
                sha256_digest(&self.0)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
                    .into_bytes()
            } else {
                self.0.clone()
            };
            Ok(crate::FetchedBody {
                status: 200,
                url: url.into(),
                body: body.into(),
            })
        }
    }

    fn ads_catalogue(host: &str) -> Vec<u8> {
        crate::proto::GeoSiteList {
            entry: vec![crate::proto::GeoSite {
                country_code: "category-ads-all".into(),
                domain: vec![crate::proto::Domain {
                    r#type: crate::proto::DOMAIN_DOMAIN,
                    value: host.into(),
                }],
            }],
        }
        .encode_to_vec()
    }

    #[tokio::test]
    async fn failed_primary_commit_preserves_the_only_valid_ads_library() {
        for automatic in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let primary = global_geosite_cache_path(dir.path());
            std::fs::create_dir_all(&primary).unwrap(); // A deterministic replace failure.
            let old = ads_catalogue("old.test");
            crate::ads::retain_valid_ads(dir.path(), &old).unwrap();
            let downloader = GeoDownloader::new(AdsFetch(ads_catalogue("new.test")), dir.path());
            let failed = if automatic {
                downloader.update_geosite_inner(false).await.is_err()
            } else {
                downloader.download_geosite().await.is_err()
            };
            assert!(failed);
            let retained = crate::AdsRules::load(dir.path()).unwrap();
            assert!(retained.contains("old.test"));
            assert!(!retained.contains("new.test"));
            assert_eq!(
                std::fs::read(dir.path().join("geo/geosite/ads-last-good.dat")).unwrap(),
                old
            );
        }
    }

    #[tokio::test]
    async fn ads_only_update_rejects_incomplete_first_catalog_and_preserves_good_cache() {
        let dir = tempfile::tempdir().unwrap();
        let missing = crate::proto::GeoSiteList {
            entry: vec![crate::proto::GeoSite {
                country_code: "cn".into(),
                domain: vec![],
            }],
        }
        .encode_to_vec();
        let bad = GeoDownloader::new(AdsFetch(missing), dir.path());
        assert!(matches!(
            bad.update_ads().await.status,
            UpdateStatus::Failed { .. }
        ));
        assert!(!global_geosite_cache_path(dir.path()).exists());
        let good = GeoDownloader::new(AdsFetch(ads_catalogue("ads.test")), dir.path());
        assert_eq!(good.update_ads().await.status, UpdateStatus::Updated);
        assert_eq!(good.update_ads().await.status, UpdateStatus::UpToDate);
        assert!(matches!(
            bad.update_ads().await.status,
            UpdateStatus::Failed { .. }
        ));
        assert!(
            crate::AdsRules::load(dir.path())
                .unwrap()
                .contains("ads.test")
        );
        assert!(!dir.path().join("geo/geoip").exists());
    }

    use super::parse_sha256sum;
    use crate::error::GeoError;

    #[test]
    fn parses_gnu_sha256sum_lines() {
        let digest = parse_sha256sum(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  cn.dat\n",
        )
        .unwrap();
        assert_eq!(
            digest,
            [
                0xe3, 0xb0, 0xc4, 0x42, 0x98, 0xfc, 0x1c, 0x14, 0x9a, 0xfb, 0xf4, 0xc8, 0x99, 0x6f,
                0xb9, 0x24, 0x27, 0xae, 0x41, 0xe4, 0x64, 0x9b, 0x93, 0x4c, 0xa4, 0x95, 0x99, 0x1b,
                0x78, 0x52, 0xb8, 0x55
            ]
        );
    }

    #[test]
    fn rejects_truncated_checksums() {
        assert!(matches!(
            parse_sha256sum("deadbeef"),
            Err(GeoError::InvalidChecksum)
        ));
    }
}
