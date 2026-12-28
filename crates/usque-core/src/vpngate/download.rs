use super::{
    CatalogueStore, DirectoryError, MAX_CONFIG_JSON_BYTES, MAX_DIRECTORY_BYTES, MAX_INDEX_BYTES,
    NodeProgress,
};
use crate::http_body::{AcceptEncoding, BodyError, BoundedBody};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{Mutex, watch};
use tokio_util::sync::CancellationToken;

pub const RAW_URL: &str =
    "https://raw.githubusercontent.com/GeorgeXie2333/vpngate-list-mirror/main/pool/latest.json";
pub(super) const DEFAULT_CDN: &str = "cdn.jsdelivr.net";
pub const CDN_HOSTS: [&str; 5] = [
    DEFAULT_CDN,
    "fastly.jsdelivr.net",
    "gcore.jsdelivr.net",
    "testingcf.jsdelivr.net",
    "quantil.jsdelivr.net",
];
pub const CDN_PATH: &str = "/gh/GeorgeXie2333/vpngate-list-mirror@latest/pool/latest.json";
pub const RESPONSE_TIMEOUT: Duration = Duration::from_secs(15);
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStage {
    #[default]
    Idle,
    PrimaryRaw,
    PrimaryCdn,
    PreparingWarp,
    WarpRaw,
    WarpCdn,
    Complete,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StageFailure {
    pub stage: DownloadStage,
    pub source_url: Option<String>,
    pub error: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct DownloadProgress {
    pub stage: DownloadStage,
    pub failures: Vec<StageFailure>,
    pub source_url: Option<String>,
    pub fetched_at_unix_ms: Option<u64>,
}

/// Implementations bound both the wire body and the decoded bytes returned
/// for verification. Tunnel implementations must use an internal dialer.
#[async_trait]
pub trait CatalogueHttp: Send + Sync {
    /// The primary path can already be an active WARP or chain session.
    fn tunneled(&self) -> bool {
        false
    }

    async fn get(
        &self,
        url: &str,
        cancellation: &CancellationToken,
    ) -> Result<Vec<u8>, DirectoryError>;
    /// Waits until the tunnel that carries requests is up and names its
    /// session, or returns `None` once it is gone. Other networks are always up.
    async fn session(&self) -> Option<u32> {
        Some(0)
    }
    /// The tunnel left `session`, so a request that failed meanwhile says
    /// nothing about its server.
    fn interrupted(&self, _session: u32) -> bool {
        false
    }
    /// Close an owned temporary WARP session; borrowed active sessions do nothing.
    async fn close(&self) {}
}

#[async_trait]
pub trait WarpCatalogueSource: Send + Sync {
    async fn open(
        &self,
        cancellation: &CancellationToken,
    ) -> Result<Arc<dyn CatalogueHttp>, DirectoryError>;
}

pub struct DirectCatalogueHttp {
    client: reqwest::Client,
}
impl DirectCatalogueHttp {
    pub fn new() -> Result<Self, DirectoryError> {
        let client = reqwest::Client::builder()
            .no_proxy()
            // Keep the wire budget and coding checks even if another crate
            // enables reqwest's transparent decoding features.
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(RESPONSE_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| DirectoryError::Request)?;
        Ok(Self { client })
    }

    async fn download(&self, url: &str, limit: usize) -> Result<Vec<u8>, DirectoryError> {
        let encoding = AcceptEncoding::BrotliThenGzip;
        let mut response = self
            .client
            .get(url)
            .header(reqwest::header::ACCEPT_ENCODING, encoding.as_str())
            .send()
            .await
            .map_err(request_error)?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(DirectoryError::Request);
        }
        if response.content_length().is_some_and(|n| n > limit as u64) {
            return Err(DirectoryError::SizeLimit);
        }
        let mut body = BoundedBody::new(response.headers(), encoding, limit)?;
        while let Some(chunk) = response.chunk().await.map_err(request_error)? {
            body.push(&chunk).await?;
        }
        Ok(std::mem::take(&mut *body.finish()?))
    }
}
impl From<BodyError> for DirectoryError {
    fn from(error: BodyError) -> Self {
        match error {
            BodyError::SizeLimit => Self::SizeLimit,
            BodyError::Encoding => Self::InvalidDirectory,
        }
    }
}
#[async_trait]
impl CatalogueHttp for DirectCatalogueHttp {
    async fn get(
        &self,
        url: &str,
        cancellation: &CancellationToken,
    ) -> Result<Vec<u8>, DirectoryError> {
        if !approved_url(url) {
            return Err(DirectoryError::Request);
        }
        tokio::select! {
            biased;
            _ = cancellation.cancelled() => Err(DirectoryError::Cancelled),
            result = self.download(url, response_limit(url)) => result,
        }
    }
}
fn request_error(error: reqwest::Error) -> DirectoryError {
    if error.is_timeout() {
        DirectoryError::Timeout
    } else {
        DirectoryError::Request
    }
}

pub fn approved_url(url: &str) -> bool {
    url == RAW_URL
        || CDN_HOSTS
            .iter()
            .any(|host| url == format!("https://{host}{CDN_PATH}"))
        || pinned_path(url).is_some()
}
pub(super) fn legacy_cache_url(url: &str) -> bool {
    approved_url(url)
        || url
            == "https://raw.githubusercontent.com/GeorgeXie2333/vpngate-list-mirror/refs/heads/main/data/servers.json"
        || CDN_HOSTS.iter().any(|host| {
            url == format!(
                "https://{host}/gh/GeorgeXie2333/vpngate-list-mirror@latest/data/servers.json"
            )
        })
}

fn pinned_path(url: &str) -> Option<&str> {
    let rest = url
        .strip_prefix("https://raw.githubusercontent.com/GeorgeXie2333/vpngate-list-mirror/")
        .or_else(|| {
            CDN_HOSTS.iter().find_map(|host| {
                url.strip_prefix(&format!(
                    "https://{host}/gh/GeorgeXie2333/vpngate-list-mirror@"
                ))
            })
        })?;
    let (commit, path) = rest.split_once('/')?;
    if !super::pool::valid_commit(commit) {
        return None;
    }
    if matches!(path, "pool/servers.json" | "pool/countries.json")
        || path
            .strip_prefix("pool/configs/")
            .and_then(|s| s.strip_suffix(".json"))
            .is_some_and(super::valid_hash)
    {
        Some(path)
    } else {
        None
    }
}
pub fn response_limit(url: &str) -> usize {
    match pinned_path(url) {
        Some(path) if path.starts_with("pool/configs/") => MAX_CONFIG_JSON_BYTES,
        Some(_) => MAX_DIRECTORY_BYTES,
        None => MAX_INDEX_BYTES,
    }
}
pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

struct RefreshResult {
    generation: u64,
    result: Result<DownloadProgress, DirectoryError>,
}

/// Shared by desktop and Android. Overlapping requests reuse one refresh result;
/// replacing a cache is the final operation after complete validation.
pub struct DirectoryDownloader {
    pub(super) store: CatalogueStore,
    generation: AtomicU64,
    refresh: Mutex<RefreshResult>,
    pub(super) progress: watch::Sender<DownloadProgress>,
    cancel: std::sync::Mutex<CancellationToken>,
    pub(super) node_progress: watch::Sender<NodeProgress>,
    pub(super) node_cancel: std::sync::Mutex<CancellationToken>,
    pub(super) prepared_operation: std::sync::Mutex<Option<(String, super::Selection)>>,
    /// How long the primary source may hold a small file before the mirrors.
    pub(super) raw_timeout: Duration,
}
impl DirectoryDownloader {
    pub fn new(store: CatalogueStore) -> Self {
        let (progress, _) = watch::channel(DownloadProgress::default());
        Self {
            store,
            generation: AtomicU64::new(0),
            refresh: Mutex::new(RefreshResult {
                generation: 0,
                result: Err(DirectoryError::Unavailable),
            }),
            progress,
            cancel: std::sync::Mutex::new(CancellationToken::new()),
            node_progress: watch::channel(NodeProgress::default()).0,
            node_cancel: std::sync::Mutex::new(CancellationToken::new()),
            prepared_operation: std::sync::Mutex::new(None),
            raw_timeout: RESPONSE_TIMEOUT,
        }
    }
    pub(super) fn with_raw_timeout(mut self, limit: Duration) -> Self {
        self.raw_timeout = limit;
        self
    }
    /// Called after joining the last job, while new starts are excluded.
    pub async fn reset_after_clear(&self) {
        let mut refresh = self.refresh.lock().await;
        refresh.result = Err(DirectoryError::Unavailable);
        self.prepared_operation
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        self.progress.send_replace(DownloadProgress::default());
        self.node_progress.send_replace(NodeProgress::default());
    }

    pub fn subscribe(&self) -> watch::Receiver<DownloadProgress> {
        self.progress.subscribe()
    }
    pub fn progress(&self) -> DownloadProgress {
        self.progress.borrow().clone()
    }
    pub fn cancel(&self) {
        self.cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cancel();
    }
    pub async fn refresh(
        &self,
        primary: Arc<dyn CatalogueHttp>,
        warp: &dyn WarpCatalogueSource,
        parent: &CancellationToken,
    ) -> Result<DownloadProgress, DirectoryError> {
        let observed = self.generation.load(Ordering::Acquire);
        let mut refresh = tokio::select! {
            _ = parent.cancelled() => return Err(DirectoryError::Cancelled),
            guard = self.refresh.lock() => guard,
        };
        if refresh.generation != observed {
            return refresh.result.clone();
        }
        let cancellation = parent.child_token();
        *self.cancel.lock().unwrap_or_else(|e| e.into_inner()) = cancellation.clone();
        self.progress.send_replace(DownloadProgress::default());
        let result = self.run_pool(primary, warp, &cancellation).await;
        self.progress.send_modify(|p| {
            p.stage = match &result {
                Ok(_) => DownloadStage::Complete,
                Err(DirectoryError::Cancelled) => DownloadStage::Cancelled,
                Err(_) => DownloadStage::Failed,
            }
        });
        let result = result.map(|()| self.progress());
        refresh.generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        refresh.result = result.clone();
        result
    }

    pub(super) fn set_stage(&self, stage: DownloadStage) {
        self.progress.send_modify(|p| p.stage = stage);
    }
    pub(super) fn failure(
        &self,
        stage: DownloadStage,
        source_url: Option<String>,
        error: &DirectoryError,
    ) {
        self.progress.send_modify(|p| {
            if p.failures.len() == 16 {
                p.failures.remove(0);
            }
            p.failures.push(StageFailure {
                stage,
                source_url,
                error: error.to_string(),
            })
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vpngate::pool_tests::{COMMIT, Fixture, node_request};
    use crate::vpngate::{Catalogue, NodeAction, NodeRequest};
    use std::collections::BTreeMap;
    use std::sync::Mutex as StdMutex;
    use std::sync::atomic::AtomicUsize;

    #[tokio::test]
    async fn direct_chunked_brotli_and_gzip_preserve_pinned_configuration_bytes() {
        use base64::Engine;
        use flate2::{Compression, write::GzEncoder};
        use std::io::Write;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let fixture = Fixture::new();
        let pool = fixture.pool();
        let node = &pool.nodes[0];
        let config = &fixture.configs[node.config_path()];
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(config).unwrap();
        // The first synthetic pool configuration, compressed once using
        // Node's brotliCompressSync. No Brotli encoder in the application.
        let br = base64::engine::general_purpose::STANDARD
            .decode(concat!(
                "G10BSByn6Sr5SiUatLNpz9pHDhoFlS4WnRSJ6dPJAfP1exJGLcAMA+FSSk9WXsIHiYDBv9ppoMfpsAb+",
                "Xke/ZQTADlU1ZR15nsRBKfo6ZTEB+b23G9YcHGJc7xXtMcj0PMjWkz9ouy5mYOazuLGZ7zaP46rgQvN5",
                "2rQJd8wSdXbDKDAC8W3ziOBuTT2TJZj6iOcx7aOKkhS+4cvczDcXagK/l5BBnucQLpzpHukUFVf8PjuN",
                "iof0+1B3eGaTBriePd+38Yq5KHnVdWlRggR1WEf3TNdjJNnR6IRSI96iJNHCnmj7kelwrMfRloLTyGAE",
                "047Y2EKGnjoSUi02YDTgQVYPUGAD",
            ))
            .unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!(
            "http://{}/{}",
            listener.local_addr().unwrap(),
            node.config_path()
        );
        let client = DirectCatalogueHttp::new().unwrap();
        assert_eq!(
            client.get(&url, &CancellationToken::new()).await,
            Err(DirectoryError::Request)
        );
        for (coding, wire) in [("br", br), ("gzip", encoder.finish().unwrap())] {
            let peer = async {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    assert!(request.len() < 4096);
                    request.push(stream.read_u8().await.unwrap());
                }
                let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
                assert!(request.contains("\r\naccept-encoding: br, gzip;q=0.8\r\n"));
                let headers = format!(
                    "HTTP/1.1 200 OK\r\nContent-Encoding: {coding}\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
                );
                stream.write_all(headers.as_bytes()).await.unwrap();
                for chunk in wire.chunks(13) {
                    stream
                        .write_all(format!("{:x}\r\n", chunk.len()).as_bytes())
                        .await
                        .unwrap();
                    stream.write_all(chunk).await.unwrap();
                    stream.write_all(b"\r\n").await.unwrap();
                }
                stream.write_all(b"0\r\n\r\n").await.unwrap();
            };
            let (result, ()) = tokio::join!(client.download(&url, MAX_CONFIG_JSON_BYTES), peer);
            let mut decoded = result.unwrap();
            assert_eq!(&decoded, config);
            node.configuration(&decoded).unwrap();
            decoded.push(b' ');
            assert!(node.configuration(&decoded).is_err());
        }
    }

    struct Reply {
        delay: Duration,
        body: Result<Vec<u8>, DirectoryError>,
    }
    #[derive(Default)]
    struct MockHttp {
        replies: BTreeMap<String, Reply>,
        calls: StdMutex<Vec<String>>,
        closed: AtomicUsize,
        active: AtomicUsize,
    }
    struct Active<'a>(&'a AtomicUsize);
    impl Drop for Active<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    #[async_trait]
    impl CatalogueHttp for MockHttp {
        async fn get(
            &self,
            url: &str,
            cancel: &CancellationToken,
        ) -> Result<Vec<u8>, DirectoryError> {
            self.calls.lock().unwrap().push(url.into());
            self.active.fetch_add(1, Ordering::SeqCst);
            let _active = Active(&self.active);
            let Some(reply) = self.replies.get(url) else {
                return Err(DirectoryError::Request);
            };
            tokio::select! {
                _ = cancel.cancelled() => Err(DirectoryError::Cancelled),
                _ = tokio::time::sleep(reply.delay) => reply.body.clone(),
            }
        }
        async fn close(&self) {
            self.closed.fetch_add(1, Ordering::SeqCst);
        }
    }
    struct Warp {
        http: Arc<MockHttp>,
        opens: AtomicUsize,
    }
    #[async_trait]
    impl WarpCatalogueSource for Warp {
        async fn open(
            &self,
            _: &CancellationToken,
        ) -> Result<Arc<dyn CatalogueHttp>, DirectoryError> {
            self.opens.fetch_add(1, Ordering::SeqCst);
            Ok(self.http.clone())
        }
    }
    fn reply(delay: u64, body: Result<Vec<u8>, DirectoryError>) -> Reply {
        Reply {
            delay: Duration::from_millis(delay),
            body,
        }
    }
    fn warp() -> Warp {
        Warp {
            http: Arc::new(MockHttp::default()),
            opens: AtomicUsize::new(0),
        }
    }
    fn fixture() -> Vec<u8> {
        Fixture::new().index
    }

    fn with_assets(mut replies: BTreeMap<String, Reply>) -> BTreeMap<String, Reply> {
        let fixture = Fixture::new();
        for (path, bytes) in [
            ("pool/servers.json", fixture.servers),
            ("pool/countries.json", fixture.countries),
        ] {
            replies.insert(format!("https://raw.githubusercontent.com/GeorgeXie2333/vpngate-list-mirror/{COMMIT}/{path}"), reply(1, Ok(bytes.clone())));
            for host in CDN_HOSTS {
                replies.insert(
                    format!("https://{host}/gh/GeorgeXie2333/vpngate-list-mirror@{COMMIT}/{path}"),
                    reply(1, Ok(bytes.clone())),
                );
            }
        }
        replies
    }
    #[tokio::test(start_paused = true)]
    async fn raw_success_does_not_start_cdn_or_warp() {
        let directory = tempfile::tempdir().unwrap();
        let downloader = DirectoryDownloader::new(CatalogueStore::new(directory.path()));
        let http = Arc::new(MockHttp {
            replies: with_assets([(RAW_URL.into(), reply(5, Ok(fixture())))].into()),
            ..Default::default()
        });
        let warp = warp();
        let progress = downloader
            .refresh(http.clone(), &warp, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(progress.source_url.as_deref(), Some(RAW_URL));
        assert_eq!(progress.stage, DownloadStage::Complete);
        assert_eq!(http.calls.lock().unwrap().len(), 3);
        assert_eq!(warp.opens.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn an_unchanged_pool_only_fetches_its_index_and_renews_the_check_time() {
        let directory = tempfile::tempdir().unwrap();
        let store = CatalogueStore::new(directory.path());
        store
            .save_pool(&Fixture::new().pool(), 42, RAW_URL, false)
            .unwrap();
        let downloader = DirectoryDownloader::new(store.clone());
        let http = Arc::new(MockHttp {
            replies: [(RAW_URL.into(), reply(1, Ok(fixture())))].into(),
            ..Default::default()
        });
        let warp = warp();
        downloader
            .refresh(http.clone(), &warp, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(*http.calls.lock().unwrap(), [RAW_URL]);
        assert_eq!(warp.opens.load(Ordering::SeqCst), 0);
        let list = store.list(&Default::default()).unwrap();
        assert_eq!(list.source_server_count, 3);
        assert!(list.fetched_at_unix_ms.unwrap() > 42);

        // One changed file is fetched; the unchanged one still comes from disk.
        let mut changed = Fixture::new();
        changed.edit_servers(|d| d["servers"][0]["score"] = serde_json::json!(8));
        let servers = format!(
            "https://raw.githubusercontent.com/GeorgeXie2333/vpngate-list-mirror/{COMMIT}/pool/servers.json"
        );
        let http = Arc::new(MockHttp {
            replies: [
                (RAW_URL.into(), reply(1, Ok(changed.index))),
                (servers.clone(), reply(1, Ok(changed.servers))),
            ]
            .into(),
            ..Default::default()
        });
        downloader
            .refresh(http.clone(), &warp, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(*http.calls.lock().unwrap(), [RAW_URL.to_owned(), servers]);
        assert!(
            store
                .list(&Default::default())
                .unwrap()
                .servers
                .iter()
                .any(|s| s.score == Some(8))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn raw_timeout_then_first_complete_valid_cdn_wins_and_losers_drop() {
        let directory = tempfile::tempdir().unwrap();
        let downloader = DirectoryDownloader::new(CatalogueStore::new(directory.path()));
        let mut replies = BTreeMap::from([(RAW_URL.into(), reply(20_000, Ok(fixture())))]);
        for (i, host) in CDN_HOSTS.into_iter().enumerate() {
            replies.insert(
                format!("https://{host}{CDN_PATH}"),
                if i == 0 {
                    reply(1, Ok(b"{invalid}".to_vec()))
                } else if i == 1 {
                    reply(10, Ok(fixture()))
                } else {
                    reply(1_000, Ok(fixture()))
                },
            );
        }
        let http = Arc::new(MockHttp {
            replies: with_assets(replies),
            ..Default::default()
        });
        let warp = warp();
        let progress = downloader
            .refresh(http.clone(), &warp, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(
            progress.source_url,
            Some(format!("https://{}{CDN_PATH}", CDN_HOSTS[1]))
        );
        assert_eq!(http.calls.lock().unwrap().len(), 16);
        assert_eq!(http.active.load(Ordering::SeqCst), 0);
        assert_eq!(progress.failures.len(), 2);
        assert_eq!(
            progress.failures[0].error,
            DirectoryError::Timeout.to_string()
        );
        assert_eq!(warp.opens.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn only_after_all_primary_sources_fail_warp_repeats_once_and_closes() {
        let directory = tempfile::tempdir().unwrap();
        let downloader = DirectoryDownloader::new(CatalogueStore::new(directory.path()));
        let http = Arc::new(MockHttp::default());
        let warp = Warp {
            http: Arc::new(MockHttp {
                replies: with_assets(
                    [(
                        format!("https://{}{CDN_PATH}", CDN_HOSTS[0]),
                        reply(1, Ok(fixture())),
                    )]
                    .into(),
                ),
                ..Default::default()
            }),
            opens: AtomicUsize::new(0),
        };
        let progress = downloader
            .refresh(http.clone(), &warp, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(progress.failures.len(), 6);
        assert_eq!(http.calls.lock().unwrap().len(), 6);
        assert_eq!(warp.http.calls.lock().unwrap().len(), 3);
        assert_eq!(warp.http.closed.load(Ordering::SeqCst), 1);
        assert_eq!(warp.opens.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn total_failure_preserves_cache_and_concurrent_refreshes_share_result() {
        let directory = tempfile::tempdir().unwrap();
        let store = CatalogueStore::new(directory.path());
        store
            .save(
                &Catalogue::parse(&super::super::tests::fixture()).unwrap(),
                42,
                RAW_URL,
            )
            .unwrap();
        let downloader = DirectoryDownloader::new(store.clone());
        let http = Arc::new(MockHttp {
            replies: [(RAW_URL.into(), reply(1, Err(DirectoryError::Request)))].into(),
            ..Default::default()
        });
        let warp = warp();
        let cancel = CancellationToken::new();
        let (first, second) = tokio::join!(
            downloader.refresh(http.clone(), &warp, &cancel),
            downloader.refresh(http.clone(), &warp, &cancel)
        );
        assert_eq!(first, Err(DirectoryError::Unavailable));
        assert_eq!(first, second);
        assert_eq!(http.calls.lock().unwrap().len(), 6);
        assert_eq!(
            *warp.http.calls.lock().unwrap(),
            [format!("https://{}{CDN_PATH}", CDN_HOSTS[0])]
        );
        assert_eq!(warp.http.closed.load(Ordering::SeqCst), 1);
        assert_eq!(
            store.list(&Default::default()).unwrap().fetched_at_unix_ms,
            Some(42)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_warp_download_closes_temporary_session_and_keeps_cache() {
        let directory = tempfile::tempdir().unwrap();
        let store = CatalogueStore::new(directory.path());
        let downloader = DirectoryDownloader::new(store.clone());
        let warp = Warp {
            http: Arc::new(MockHttp {
                replies: [(
                    format!("https://{}{CDN_PATH}", CDN_HOSTS[0]),
                    reply(100_000, Ok(fixture())),
                )]
                .into(),
                ..Default::default()
            }),
            opens: AtomicUsize::new(0),
        };
        let parent = CancellationToken::new();
        let cancel = async {
            tokio::time::sleep(Duration::from_millis(10)).await;
            downloader.cancel();
        };
        let (result, ()) = tokio::join!(
            downloader.refresh(Arc::new(MockHttp::default()), &warp, &parent),
            cancel
        );
        assert_eq!(result, Err(DirectoryError::Cancelled));
        assert_eq!(warp.http.closed.load(Ordering::SeqCst), 1);
        assert_eq!(warp.http.active.load(Ordering::SeqCst), 0);
        assert!(store.load().unwrap().is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn raw_timeout_skips_raw_in_warp_and_lazy_configuration_but_resets_next_refresh() {
        let directory = tempfile::tempdir().unwrap();
        let store = CatalogueStore::new(directory.path());
        let downloader = DirectoryDownloader::new(store.clone());
        let http = Arc::new(MockHttp {
            replies: [(RAW_URL.into(), reply(1, Err(DirectoryError::Timeout)))].into(),
            ..Default::default()
        });
        let source = Warp {
            http: Arc::new(MockHttp {
                replies: with_assets(
                    [(
                        format!("https://{}{CDN_PATH}", CDN_HOSTS[0]),
                        reply(1, Ok(fixture())),
                    )]
                    .into(),
                ),
                ..Default::default()
            }),
            opens: AtomicUsize::new(0),
        };
        downloader
            .refresh(http.clone(), &source, &CancellationToken::new())
            .await
            .unwrap();
        assert!(
            source
                .http
                .calls
                .lock()
                .unwrap()
                .iter()
                .all(|url| !url.contains("raw.githubusercontent.com"))
        );
        assert_eq!(source.http.closed.load(Ordering::SeqCst), 1);
        let server = store.list(&Default::default()).unwrap().servers.remove(0);
        let request =
            super::super::pool_tests::node_request(&server, super::super::NodeAction::Prepare);
        let f = Fixture::new();
        let replies = f
            .configs
            .iter()
            .map(|(path, bytes)| {
                (
                    format!(
                        "https://{}/gh/GeorgeXie2333/vpngate-list-mirror@{COMMIT}/{path}",
                        CDN_HOSTS[0]
                    ),
                    reply(1, Ok(bytes.clone())),
                )
            })
            .collect();
        let configs = Arc::new(MockHttp {
            replies,
            ..Default::default()
        });
        downloader.begin_node(&request);
        downloader
            .node_operation(
                &request,
                configs.clone(),
                &warp(),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert!(
            configs
                .calls
                .lock()
                .unwrap()
                .iter()
                .all(|url| !url.contains("raw.githubusercontent.com"))
        );
        assert!(store.load_selection(&request.selection()).is_ok());
        downloader
            .refresh(http.clone(), &source, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(
            http.calls
                .lock()
                .unwrap()
                .iter()
                .filter(|url| url.as_str() == RAW_URL)
                .count(),
            2
        );
    }

    #[tokio::test(start_paused = true)]
    async fn warp_retries_only_missing_files_at_the_already_chosen_commit() {
        let directory = tempfile::tempdir().unwrap();
        let downloader = DirectoryDownloader::new(CatalogueStore::new(directory.path()));
        let f = Fixture::new();
        let servers = format!(
            "https://raw.githubusercontent.com/GeorgeXie2333/vpngate-list-mirror/{COMMIT}/pool/servers.json"
        );
        let countries = format!(
            "https://cdn.jsdelivr.net/gh/GeorgeXie2333/vpngate-list-mirror@{COMMIT}/pool/countries.json"
        );
        let http = Arc::new(MockHttp {
            replies: [
                (RAW_URL.into(), reply(1, Ok(f.index))),
                (servers, reply(1, Ok(f.servers))),
            ]
            .into(),
            ..Default::default()
        });
        let source = Warp {
            http: Arc::new(MockHttp {
                replies: [(countries.clone(), reply(1, Ok(f.countries)))].into(),
                ..Default::default()
            }),
            opens: AtomicUsize::new(0),
        };
        downloader
            .refresh(http, &source, &CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(*source.http.calls.lock().unwrap(), vec![countries]);
    }

    #[tokio::test(start_paused = true)]
    async fn favorite_cycles_failures_and_cancellation_preserve_the_prepared_draft() {
        let directory = tempfile::tempdir().unwrap();
        let store = CatalogueStore::new(directory.path());
        store
            .save(
                &Catalogue::parse(&crate::vpngate::tests::fixture()).unwrap(),
                42,
                RAW_URL,
            )
            .unwrap();
        let server = store.list(&Default::default()).unwrap().servers.remove(0);
        let downloader = DirectoryDownloader::new(store.clone());
        let parent = CancellationToken::new();
        let favorite = node_request(&server, NodeAction::Favorite);
        run_local_node(&downloader, &favorite, &parent)
            .await
            .unwrap();
        let prepare = node_request(&server, NodeAction::Prepare);
        run_local_node(&downloader, &prepare, &parent)
            .await
            .unwrap();
        let selection = prepare.selection();
        let before = store
            .load_selection(&selection)
            .unwrap()
            .1
            .content()
            .to_owned();
        // The pool may no longer contain this configuration. From this point
        // only local references can keep the user's exact draft usable.
        std::fs::remove_file(directory.path().join("vpngate/directory.json")).unwrap();
        let mut remove = node_request(&server, NodeAction::RemoveFavorite);
        remove.expected_favorite_hash = server.config_sha256.clone();
        store.remove_favorite(&remove, &[]).unwrap();

        let second_favorite = node_request(&server, NodeAction::Favorite);
        run_local_node(&downloader, &second_favorite, &parent)
            .await
            .unwrap();
        // Cancelling a completed favorite must not release an earlier Prepare.
        downloader.cancel_node(&second_favorite.operation_id);
        let duplicate = node_request(&server, NodeAction::Favorite);
        assert_eq!(
            run_local_node(&downloader, &duplicate, &parent).await,
            Err(DirectoryError::FavoriteChanged)
        );
        store.remove_favorite(&remove, &[]).unwrap();
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        let third_favorite = node_request(&server, NodeAction::Favorite);
        assert_eq!(
            run_local_node(&downloader, &third_favorite, &cancelled).await,
            Err(DirectoryError::Cancelled)
        );
        assert_eq!(
            store.load_selection(&selection).unwrap().1.content(),
            before
        );
        assert_eq!(store.list(&Default::default()).unwrap().favorite_count, 0);
        assert_eq!(
            std::fs::read_dir(directory.path().join("vpngate/preparing"))
                .unwrap()
                .count(),
            0
        );
        // Save is still completely local; disposing the draft after Save does
        // not remove the durable selected snapshot.
        store.pin(&selection).unwrap();
        store.release_prepared(&selection);
        assert_eq!(
            store.load_selection(&selection).unwrap().1.content(),
            before
        );
        store.retain_selections(&[]).unwrap();
        assert!(store.load_selection(&selection).is_err());
    }

    async fn run_local_node(
        downloader: &DirectoryDownloader,
        request: &NodeRequest,
        parent: &CancellationToken,
    ) -> Result<(), DirectoryError> {
        let http = Arc::new(MockHttp::default());
        let warp = warp();
        downloader.begin_node(request);
        let result = downloader
            .node_operation(request, http.clone(), &warp, parent)
            .await;
        assert!(http.calls.lock().unwrap().is_empty());
        assert_eq!(warp.opens.load(Ordering::SeqCst), 0);
        result
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_a_favorite_download_closes_warp_and_never_saves_membership() {
        let directory = tempfile::tempdir().unwrap();
        let store = CatalogueStore::new(directory.path());
        let fixture = Fixture::new();
        store
            .save_pool(&fixture.pool(), 42, RAW_URL, false)
            .unwrap();
        let server = store.list(&Default::default()).unwrap().servers.remove(0);
        let request =
            super::super::pool_tests::node_request(&server, super::super::NodeAction::Favorite);
        let replies = fixture.configs.into_iter().map(|(path, bytes)| (format!("https://cdn.jsdelivr.net/gh/GeorgeXie2333/vpngate-list-mirror@{COMMIT}/{path}"), reply(100_000, Ok(bytes)))).collect();
        let warp = Warp {
            http: Arc::new(MockHttp {
                replies,
                ..Default::default()
            }),
            opens: AtomicUsize::new(0),
        };
        let downloader = DirectoryDownloader::new(store.clone());
        downloader.begin_node(&request);
        let parent = CancellationToken::new();
        let cancellation = async {
            tokio::time::sleep(Duration::from_millis(10)).await;
            parent.cancel();
        };
        let (result, ()) = tokio::join!(
            downloader.node_operation(&request, Arc::new(MockHttp::default()), &warp, &parent),
            cancellation
        );
        assert_eq!(result, Err(DirectoryError::Cancelled));
        assert_eq!(downloader.node_progress().stage, "cancelled");
        assert_eq!(warp.http.closed.load(Ordering::SeqCst), 1);
        assert_eq!(warp.http.active.load(Ordering::SeqCst), 0);
        assert_eq!(store.list(&Default::default()).unwrap().favorite_count, 0);
        assert!(store.load_selection(&request.selection()).is_err());
    }
}
