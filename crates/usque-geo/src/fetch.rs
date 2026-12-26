use std::future::Future;
use std::time::Duration;

use bytes::Bytes;
use reqwest::Client;
use reqwest::header::ACCEPT_ENCODING;
use reqwest::redirect::{Attempt, Policy};
use usque_http_body::{AcceptEncoding, BodyError, BoundedBody};

use crate::country::CountryCode;
use crate::error::GeoError;

pub const ALLOWED_HOSTS: [&str; 3] = [
    "cdn.jsdelivr.net",
    "testingcf.jsdelivr.net",
    "fastly.jsdelivr.net",
];

const GEOIP_PATH_PREFIX: &str = "/gh/v2fly/geoip@";
const GEOSITE_PATH_PREFIX: &str = "/gh/v2fly/domain-list-community@";
const RULE_ENCODINGS: AcceptEncoding = AcceptEncoding::BrotliThenGzip;

pub const MAX_GEOIP_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_GLOBAL_GEOIP_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_GEOSITE_BYTES: usize = 16 * 1024 * 1024;
pub(crate) const MAX_CHECKSUM_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone)]
pub struct FetchedBody {
    pub status: u16,
    pub url: String,
    pub body: Bytes,
}

pub trait HttpFetch: Send + Sync {
    /// Limit both wire and decoded sizes. Return decoded bytes for SHA-256 verification.
    fn get_capped(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> impl Future<Output = Result<FetchedBody, GeoError>> + Send;

    /// Retry a stale compressed CDN variant. Simple fetchers that do not
    /// negotiate compression can use their existing bounded request.
    fn get_identity_capped(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> impl Future<Output = Result<FetchedBody, GeoError>> + Send {
        self.get_capped(url, max_bytes)
    }
}

#[derive(Clone)]
pub struct ReqwestFetch {
    client: Client,
}

impl ReqwestFetch {
    pub fn new() -> Result<Self, GeoError> {
        Self::from_builder(
            Client::builder()
                .connect_timeout(Duration::from_secs(8))
                .timeout(Duration::from_secs(30)),
        )
    }

    pub fn from_builder(builder: reqwest::ClientBuilder) -> Result<Self, GeoError> {
        Ok(Self {
            // Keep the wire limit effective even if Cargo enables automatic decoding.
            client: builder
                .no_gzip()
                .no_brotli()
                .no_deflate()
                .no_zstd()
                .redirect(jsdelivr_redirect_policy())
                .build()?,
        })
    }

    fn request(
        &self,
        url: &str,
        encoding: AcceptEncoding,
    ) -> Result<reqwest::RequestBuilder, GeoError> {
        Ok(self
            .client
            .get(parse_allowed_url(url)?)
            .header(ACCEPT_ENCODING, encoding.as_str()))
    }

    async fn read_response(
        mut response: reqwest::Response,
        max_bytes: usize,
        encoding: AcceptEncoding,
    ) -> Result<FetchedBody, GeoError> {
        let final_url = response.url().to_string();
        parse_allowed_url(&final_url)?;
        let status = response.status().as_u16();
        if response
            .content_length()
            .is_some_and(|length| length > max_bytes as u64)
        {
            return Err(GeoError::PayloadTooLarge(max_bytes));
        }
        let body_error = |error| match error {
            BodyError::SizeLimit => GeoError::PayloadTooLarge(max_bytes),
            BodyError::Encoding => GeoError::InvalidContentEncoding,
        };
        let mut body =
            BoundedBody::new(response.headers(), encoding, max_bytes).map_err(body_error)?;
        while let Some(chunk) = response.chunk().await? {
            body.push(&chunk).await.map_err(body_error)?;
        }
        let mut decoded = body.finish().map_err(body_error)?;
        Ok(FetchedBody {
            status,
            url: final_url,
            body: Bytes::from(std::mem::take(&mut *decoded)),
        })
    }
}

impl HttpFetch for ReqwestFetch {
    async fn get_capped(&self, url: &str, max_bytes: usize) -> Result<FetchedBody, GeoError> {
        let response = self.request(url, RULE_ENCODINGS)?.send().await?;
        Self::read_response(response, max_bytes, RULE_ENCODINGS).await
    }

    async fn get_identity_capped(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> Result<FetchedBody, GeoError> {
        let encoding = AcceptEncoding::Identity;
        let response = self.request(url, encoding)?.send().await?;
        Self::read_response(response, max_bytes, encoding).await
    }
}

pub(crate) fn jsdelivr_redirect_policy() -> Policy {
    Policy::custom(|attempt: Attempt| {
        let next = attempt.url().clone();
        if attempt.previous().len() >= 4 {
            return attempt.error(GeoError::DisallowedUrl(next.to_string()));
        }
        match parse_allowed_url(next.as_str()) {
            Ok(_) => attempt.follow(),
            Err(error) => attempt.error(error),
        }
    })
}

pub(crate) fn parse_allowed_url(url: &str) -> Result<reqwest::Url, GeoError> {
    let parsed = reqwest::Url::parse(url).map_err(|_| GeoError::DisallowedUrl(url.to_owned()))?;
    if parsed.scheme() != "https" {
        return Err(GeoError::DisallowedUrl(url.to_owned()));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(GeoError::DisallowedUrl(url.to_owned()));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| GeoError::DisallowedUrl(url.to_owned()))?;
    if !ALLOWED_HOSTS.contains(&host) {
        return Err(GeoError::DisallowedHost(host.to_owned()));
    }
    if parsed
        .path()
        .split('/')
        .any(|segment| segment == ".." || segment.eq_ignore_ascii_case("%2e%2e"))
    {
        return Err(GeoError::DisallowedUrl(url.to_owned()));
    }
    if !jsdelivr_path_allowed(parsed.path()) {
        return Err(GeoError::DisallowedUrl(url.to_owned()));
    }
    Ok(parsed)
}

fn jsdelivr_path_allowed(path: &str) -> bool {
    path.starts_with(GEOIP_PATH_PREFIX) || path.starts_with(GEOSITE_PATH_PREFIX)
}

pub(crate) fn geoip_release_object(country: &CountryCode) -> String {
    if country.as_str() == "CN" {
        "cn.dat".to_owned()
    } else {
        // Upstream only publishes checksums for its root release artifacts.
        "geoip.dat".to_owned()
    }
}

pub(crate) fn geoip_dat_url(host: &str, country: &CountryCode) -> Result<String, GeoError> {
    allowlisted_host(host)?;
    Ok(format!(
        "https://{host}/gh/v2fly/geoip@release/{}",
        geoip_release_object(country)
    ))
}

pub(crate) fn geoip_sha256_url(host: &str, country: &CountryCode) -> Result<String, GeoError> {
    allowlisted_host(host)?;
    Ok(format!(
        "https://{host}/gh/v2fly/geoip@release/{}.sha256sum",
        geoip_release_object(country)
    ))
}

pub(crate) fn geosite_dat_url(host: &str) -> Result<String, GeoError> {
    allowlisted_host(host)?;
    Ok(format!(
        "https://{host}/gh/v2fly/domain-list-community@release/dlc.dat"
    ))
}

pub(crate) fn geosite_sha256_url(host: &str) -> Result<String, GeoError> {
    allowlisted_host(host)?;
    Ok(format!(
        "https://{host}/gh/v2fly/domain-list-community@release/dlc.dat.sha256sum"
    ))
}

fn allowlisted_host(host: &str) -> Result<(), GeoError> {
    if ALLOWED_HOSTS.contains(&host) {
        Ok(())
    } else {
        Err(GeoError::DisallowedHost(host.to_owned()))
    }
}

/// An HTTP success is only a candidate. Keep the first integrity error if
/// later mirrors are unavailable, and permit just one extra identity request.
pub(crate) async fn fetch_first_valid<F: HttpFetch, T>(
    fetch: &F,
    urls: impl IntoIterator<Item = String>,
    max_bytes: usize,
    validate: impl Fn(Bytes) -> Result<T, GeoError>,
) -> Result<T, GeoError> {
    let mut integrity_error = None;
    let mut last_error = None;
    for url in urls {
        parse_allowed_url(&url)?;
        let check = |response: FetchedBody| {
            parse_allowed_url(&response.url)?;
            if response.status != 200 {
                return Err(GeoError::HttpStatus(response.status));
            }
            if response.body.len() > max_bytes {
                return Err(GeoError::PayloadTooLarge(max_bytes));
            }
            validate(response.body)
        };
        match fetch.get_capped(&url, max_bytes).await.and_then(check) {
            Ok(value) => return Ok(value),
            Err(
                error @ (GeoError::ChecksumMismatch
                | GeoError::InvalidChecksum
                | GeoError::InvalidContentEncoding),
            ) => {
                if integrity_error.is_none() {
                    integrity_error = Some(error);
                    if let Ok(value) = fetch
                        .get_identity_capped(&url, max_bytes)
                        .await
                        .and_then(check)
                    {
                        return Ok(value);
                    }
                }
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(integrity_error
        .or(last_error)
        .unwrap_or(GeoError::HttpStatus(404)))
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use reqwest::ResponseBuilderExt;
    use reqwest::header::{ACCEPT_ENCODING, CONTENT_ENCODING};

    use super::{
        ALLOWED_HOSTS, FetchedBody, HttpFetch, RULE_ENCODINGS, ReqwestFetch, fetch_first_valid,
        geoip_dat_url, geoip_sha256_url, parse_allowed_url,
    };
    use crate::country::CountryCode;
    use crate::error::GeoError;

    #[test]
    fn rejects_disallowed_hosts_and_http() {
        assert!(matches!(
            parse_allowed_url("https://evil.example/gh/v2fly/geoip@release/cn.dat"),
            Err(GeoError::DisallowedHost(_))
        ));
        assert!(matches!(
            parse_allowed_url("http://cdn.jsdelivr.net/gh/v2fly/geoip@release/cn.dat"),
            Err(GeoError::DisallowedUrl(_))
        ));
        assert!(
            parse_allowed_url("https://cdn.jsdelivr.net/gh/v2fly/geoip@release/cn.dat").is_ok()
        );
        assert!(
            parse_allowed_url(
                "https://cdn.jsdelivr.net/gh/v2fly/domain-list-community@release/dlc.dat"
            )
            .is_ok()
        );
        assert!(matches!(
            parse_allowed_url("https://cdn.jsdelivr.net/gh/other/repo@release/cn.dat"),
            Err(GeoError::DisallowedUrl(_))
        ));
        assert!(matches!(
            parse_allowed_url("https://cdn.jsdelivr.net/gh/v2fly/other@release/cn.dat"),
            Err(GeoError::DisallowedUrl(_))
        ));
    }

    #[test]
    fn builds_geoip_urls_from_country_code_only() {
        let cn = CountryCode::parse("CN").unwrap();
        let us = CountryCode::parse("US").unwrap();
        assert_eq!(
            geoip_dat_url(ALLOWED_HOSTS[0], &cn).unwrap(),
            "https://cdn.jsdelivr.net/gh/v2fly/geoip@release/cn.dat"
        );
        assert_eq!(
            geoip_dat_url(ALLOWED_HOSTS[0], &us).unwrap(),
            "https://cdn.jsdelivr.net/gh/v2fly/geoip@release/geoip.dat"
        );
        assert_eq!(
            geoip_sha256_url(ALLOWED_HOSTS[0], &us).unwrap(),
            "https://cdn.jsdelivr.net/gh/v2fly/geoip@release/geoip.dat.sha256sum"
        );
        assert_eq!(
            geoip_sha256_url(ALLOWED_HOSTS[0], &cn).unwrap(),
            "https://cdn.jsdelivr.net/gh/v2fly/geoip@release/cn.dat.sha256sum"
        );
        assert!(geoip_dat_url("evil.example", &cn).is_err());
    }

    // Node zlib.brotliCompressSync and gzipSync of the checksum and data in tests/fixtures.
    const BR_SUM: &[u8] = &[
        27, 72, 0, 248, 197, 214, 102, 183, 36, 67, 218, 1, 40, 66, 139, 8, 191, 184, 180, 146, 4,
        166, 56, 225, 16, 74, 17, 246, 80, 98, 205, 78, 119, 227, 232, 190, 247, 208, 14, 41, 39,
        112, 185, 30, 113, 52, 154, 58, 13, 136, 218, 203, 22, 19, 80, 7, 239, 156, 245, 61, 254,
        1,
    ];
    const GZIP_DAT: &[u8] = &[
        31, 139, 8, 0, 0, 0, 0, 0, 0, 10, 227, 82, 225, 98, 114, 246, 19, 226, 224, 98, 97, 100,
        98, 102, 16, 144, 16, 18, 225, 18, 80, 96, 228, 221, 193, 128, 4, 4, 20, 0, 230, 163, 150,
        16, 38, 0, 0, 0,
    ];

    fn response(url: &str, coding: &str, wire: &'static [u8]) -> reqwest::Response {
        let chunks = wire.chunks(3).map(Ok::<_, std::io::Error>);
        http::Response::builder()
            .url(url.parse().unwrap())
            .header(CONTENT_ENCODING, coding)
            .body(reqwest::Body::wrap_stream(futures::stream::iter(chunks)))
            .unwrap()
            .into()
    }

    struct CompressedFetch(ReqwestFetch);

    impl HttpFetch for CompressedFetch {
        async fn get_capped(&self, url: &str, max_bytes: usize) -> Result<FetchedBody, GeoError> {
            let request = self.0.request(url, RULE_ENCODINGS)?.build()?;
            assert_eq!(request.headers()[ACCEPT_ENCODING], "br, gzip;q=0.8");
            let reply = if url.ends_with(".sha256sum") {
                response(url, "br", BR_SUM)
            } else {
                response(url, "gzip", GZIP_DAT)
            };
            ReqwestFetch::read_response(reply, max_bytes, RULE_ENCODINGS).await
        }
    }

    #[tokio::test]
    async fn identity_retry_requires_an_uncompressed_body_with_the_pinned_digest() {
        struct StaleVariant(ReqwestFetch);
        impl HttpFetch for StaleVariant {
            async fn get_capped(
                &self,
                url: &str,
                max_bytes: usize,
            ) -> Result<FetchedBody, GeoError> {
                assert!(url.starts_with(&format!("https://{}/", ALLOWED_HOSTS[0])));
                if url.ends_with(".sha256sum") {
                    return ReqwestFetch::read_response(
                        response(url, "br", BR_SUM),
                        max_bytes,
                        RULE_ENCODINGS,
                    )
                    .await;
                }
                Ok(FetchedBody {
                    url: url.to_owned(),
                    status: 200,
                    body: Bytes::from_static(b"stale"),
                })
            }

            async fn get_identity_capped(
                &self,
                url: &str,
                max_bytes: usize,
            ) -> Result<FetchedBody, GeoError> {
                let encoding = usque_http_body::AcceptEncoding::Identity;
                let request = self.0.request(url, encoding)?.build()?;
                assert_eq!(request.headers()[ACCEPT_ENCODING], "identity");
                let reply = response(url, "gzip", GZIP_DAT);
                assert!(matches!(
                    ReqwestFetch::read_response(reply, max_bytes, encoding).await,
                    Err(GeoError::InvalidContentEncoding)
                ));
                let bytes = include_bytes!("../tests/fixtures/geoip-cn.dat");
                ReqwestFetch::read_response(response(url, "identity", bytes), max_bytes, encoding)
                    .await
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let fetch = StaleVariant(ReqwestFetch::new().unwrap());
        let downloader = crate::GeoDownloader::new(fetch, dir.path());
        downloader
            .download_geoip(&CountryCode::parse("CN").unwrap())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn verifies_and_caches_decoded_rules_from_compressed_responses() {
        let dir = tempfile::tempdir().unwrap();
        let fetch = CompressedFetch(ReqwestFetch::new().unwrap());
        let downloader = crate::GeoDownloader::new(fetch, dir.path());
        let cn = CountryCode::parse("CN").unwrap();
        downloader.download_geoip(&cn).await.unwrap();
        assert_eq!(
            std::fs::read(crate::geoip_cache_path(dir.path(), &cn)).unwrap(),
            include_bytes!("../tests/fixtures/geoip-cn.dat")
        );
    }

    #[tokio::test]
    async fn rejects_malformed_and_oversized_streams_before_verification() {
        let url = "https://cdn.jsdelivr.net/gh/v2fly/geoip@release/cn.dat";
        for (coding, wire) in [
            ("br", &BR_SUM[..BR_SUM.len() - 1]),
            ("gzip", &GZIP_DAT[..GZIP_DAT.len() - 1]),
            ("gzip, br", GZIP_DAT),
            ("deflate", GZIP_DAT),
        ] {
            assert!(matches!(
                ReqwestFetch::read_response(response(url, coding, wire), 128, RULE_ENCODINGS).await,
                Err(GeoError::InvalidContentEncoding)
            ));
        }
        // No Content-Length. Check decoded, wire and uncompressed limits respectively.
        for (coding, wire, cap) in [
            ("br", BR_SUM, BR_SUM.len()),
            ("gzip", GZIP_DAT, GZIP_DAT.len() - 1),
            ("identity", GZIP_DAT, GZIP_DAT.len() - 1),
        ] {
            assert!(matches!(
                ReqwestFetch::read_response(response(url, coding, wire), cap, RULE_ENCODINGS).await,
                Err(GeoError::PayloadTooLarge(limit)) if limit == cap
            ));
        }
    }

    struct PoisonedFetch;

    impl HttpFetch for PoisonedFetch {
        async fn get_capped(&self, _url: &str, _max_bytes: usize) -> Result<FetchedBody, GeoError> {
            Ok(FetchedBody {
                status: 200,
                url: "https://evil.example/stolen".to_owned(),
                body: Bytes::from_static(b"nope"),
            })
        }
    }

    #[tokio::test]
    async fn rejects_redirects_off_allowlisted_hosts() {
        let error = fetch_first_valid(
            &PoisonedFetch,
            [format!(
                "https://{}/gh/v2fly/geoip@release/cn.dat",
                ALLOWED_HOSTS[0]
            )],
            16,
            Ok,
        )
        .await
        .unwrap_err();
        assert!(matches!(error, GeoError::DisallowedHost(_)));
    }

    struct SameHostWrongRepoFetch;

    impl HttpFetch for SameHostWrongRepoFetch {
        async fn get_capped(&self, _url: &str, _max_bytes: usize) -> Result<FetchedBody, GeoError> {
            Ok(FetchedBody {
                status: 200,
                url: format!("https://{}/gh/other/repo@main/cn.dat", ALLOWED_HOSTS[0]),
                body: Bytes::from_static(b"nope"),
            })
        }
    }

    #[tokio::test]
    async fn rejects_same_host_redirects_off_v2fly_path() {
        let error = fetch_first_valid(
            &SameHostWrongRepoFetch,
            [format!(
                "https://{}/gh/v2fly/geoip@release/cn.dat",
                ALLOWED_HOSTS[0]
            )],
            16,
            Ok,
        )
        .await
        .unwrap_err();
        assert!(matches!(error, GeoError::DisallowedUrl(_)));
    }
}
