//! Per-gallery download worker (port of SXJ `SpiderQueen`).
//!
//! One gallery = one `SpiderQueen` task. Pages are resolved and written with a
//! bounded worker pool (`download_threads`), already-downloaded files are skipped
//! (resume), network failures retry with backoff, and an idle timeout / stop
//! flag aborts the task. The disk layout lives in [`super::spider`].

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use crate::client::client;
use crate::client::data::PreviewItem;
use crate::client::engine;
use crate::client::err::{EhError, EhResult};
use crate::client::url;

use super::spider::write_image;
use tokio::sync::Semaphore;

/// Result of a completed `SpiderQueen.run()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueenResult {
    Unavailable { complete: u32 },
    DiskFull {complete:u32},
    Restricted {
        complete: u32,
        reason: &'static str,
    },
    /// All pages finished.
    Done {
        complete: u32,
    },
    /// Aborted by user / stop.
    Cancelled {
        complete: u32,
    },
    /// Setup failed before any page acquired a retry budget.
    SetupFailed { complete: u32 },
    /// The page budget is exhausted. The queue decides whether to retry this gallery.
    Failed {
        complete: u32,
        failed: u32,
    },
}

/// Abstraction over how a single page image is obtained, so the worker state
/// machine can be tested without a live network.
type FetchFuture<'a, T> = Pin<Box<dyn Future<Output = EhResult<T>> + Send + 'a>>;

pub trait ImageFetcher: Send + Sync {
    fn retry(&self, _index: u32) {}
    fn saved(&self, _index: u32) {}
    fn resolve(&self, index: u32) -> FetchFuture<'_, String>;
    fn fetch(&self, index: u32, url: String, _idle: Duration) -> FetchFuture<'_, Vec<u8>>;
}

/// Resolves each page's `p_token` (from preview sets) and downloads the full-size
/// image with the correct Referer/Cookie, exactly like the reader flow does.
pub struct NetworkImageFetcher {
    site: u8,
    gid: u64,
    token: String,
    always_original: bool,
    sources: RwLock<std::collections::HashMap<u32, (String, Option<String>)>>,
    preview_lock: tokio::sync::Mutex<()>,
    ptok: RwLock<std::collections::HashMap<u32, String>>,
    per_page: AtomicU32,
}

impl NetworkImageFetcher {
    pub fn new(site: u8, gid: u64, token: String, always_original: bool) -> Self {
        Self {
            site,
            gid,
            token,
            always_original,
            sources: Default::default(),
            preview_lock: tokio::sync::Mutex::new(()),
            ptok: RwLock::new(std::collections::HashMap::new()),
            per_page: AtomicU32::new(0),
        }
    }

    async fn resolve_ptoken(&self, index: u32) -> EhResult<String> {
        {
            let cache = self.ptok.read().unwrap();
            if let Some(tok) = cache.get(&index) {
                if !tok.is_empty() {
                    return Ok(tok.clone());
                }
            }
        }
        // Coalesce cache misses without serializing image transfers.
        let _guard = self.preview_lock.lock().await;
        if self.per_page.load(Ordering::Relaxed) == 0 {
            let first = engine::get_preview_set(self.site, self.gid, &self.token, 0).await
                .map_err(|e| match e {
                    EhError::Http(404 | 410) => EhError::GalleryNotFound,
                    other => other,
                })?;
            if first.is_empty() {
                return Err(EhError::Parse("预览列表为空".into()));
            }
            self.record_items(first);
        }
        if let Some(token) = self.ptok.read().unwrap().get(&index).cloned() {
            return Ok(token);
        }
        let per_page = self.known_per_page();
        let preview_page = index / per_page;
        let items = engine::get_preview_set(self.site, self.gid, &self.token, preview_page).await?;
        self.record_items(items);
        let cache = self.ptok.read().unwrap();
        cache
            .get(&index)
            .filter(|t| !t.is_empty())
            .cloned()
            .ok_or_else(|| EhError::Parse("无法解析该页 p_token".into()))
    }

    fn known_per_page(&self) -> u32 {
        let pp = self.per_page.load(Ordering::Relaxed);
        if pp > 0 {
            pp
        } else {
            20
        }
    }

    fn record_items(&self, items: Vec<PreviewItem>) {
        let mut cache = self.ptok.write().unwrap();
        if self.per_page.load(Ordering::Relaxed) == 0 && !items.is_empty() {
            self.per_page.store(items.len() as u32, Ordering::Relaxed);
        }
        for it in items {
            if let Some(tok) = url::page_token_from(&it.page_url) {
                let entry = cache.entry(it.index).or_default();
                *entry = tok;
            }
        }
    }
}

impl ImageFetcher for NetworkImageFetcher {
    fn retry(&self, index: u32) {
        self.ptok.write().unwrap().remove(&index);
    }

    fn saved(&self, index: u32) {
        self.sources.write().unwrap().remove(&index);
    }

    fn resolve(&self, index: u32) -> FetchFuture<'_, String> {
        // `self` is borrowed (lifetime `'_`), so the future may reuse the shared
        // p_token cache without owning any state.
        Box::pin(async move {
            let p_tok = self.resolve_ptoken(index).await?;
            let previous = self.sources.write().unwrap().remove(&index);
            let key = previous.as_ref().and_then(|(_, key)| key.as_deref());
            let mut online = engine::get_online_page_with_reload(
                self.site, self.gid, &self.token, index, &p_tok, key
            ).await?;
            // If a refreshed page repeats the failed address, use its new reload link.
            if let Some((old, _)) = &previous {
                if *old == online.image_url && !self.always_original {
                    if let Some(next) = online.reload_key.as_deref().filter(|k| Some(*k) != key) {
                        online = engine::get_online_page_with_reload(
                            self.site, self.gid, &self.token, index, &p_tok, Some(next)
                        ).await?;
                    }
                }
            }
            // Default to the direct reading-page image (a real webp/jpg). Only
            // download the `/fullimg` original when the user enabled it — the
            // origin link needs a session showkey and often returns an HTML
            // interstitial otherwise (which used to be saved as `.bin`).
            let url = if self.always_original {
                pick_fullsize_url(&online)
            } else if !online.image_url.trim().is_empty() {
                online.image_url.clone()
            } else {
                online.origin_image_url.clone().unwrap_or_default()
            };
            if url.is_empty() {
                return Err(EhError::Parse("empty image url".into()));
            }
            self.sources.write().unwrap().insert(index, (url.clone(), online.reload_key));
            Ok(url)
        })
    }

    fn fetch(&self, _index: u32, url: String, _idle: Duration) -> FetchFuture<'_, Vec<u8>> {
        let referer = url::gallery_detail_url(self.site, self.gid, &self.token, 0, false);
        Box::pin(async move { client::download_image(&url, &referer, _idle).await })
    }
}

fn pick_fullsize_url(online: &crate::client::data::OnlinePage) -> String {
    if let Some(o) = online.origin_image_url.as_deref() {
        if !o.is_empty() {
            return o.to_string();
        }
    }
    online.image_url.clone()
}

type PageReport = Arc<dyn Fn(u32, Option<(&'static str, u32)>) + Send + Sync>;

struct SpiderQueenInner {
    on_scan: Option<Box<dyn Fn(&std::collections::HashSet<u32>) + Send + Sync>>,
    report: Option<PageReport>,
    total: u32,
    threads: usize,
    lookahead: bool,
    previous: Option<u32>,
    idle_timeout: Duration,
    max_retries: u32,
    dir: PathBuf,
    fetcher: Arc<dyn ImageFetcher>,
    cancel: Arc<AtomicBool>,
    on_bytes: Option<Arc<dyn Fn(usize)+Send+Sync>>,
    on_page: Option<Arc<dyn Fn(u32, u32) + Send + Sync>>,
}

/// A single gallery download task.
#[derive(Clone)]
pub struct SpiderQueen {
    inner: Arc<SpiderQueenInner>,
}

// Transfers finish out of order. Only consecutive page numbers count.
fn record_failure(pages: &mut std::collections::HashSet<u32>, index: u32) -> bool {
    const LIMIT: u32 = 5;
    pages.insert(index);
    let before = (0..index).rev().take_while(|i| pages.contains(i)).count();
    let after = (index + 1..).take_while(|i| pages.contains(i)).count();
    before + 1 + after >= LIMIT as usize
}

impl SpiderQueen {
    pub fn new(
        total: u32,
        threads: usize,
        idle_timeout: Duration,
        max_retries: u32,
        dir: PathBuf,
        fetcher: Arc<dyn ImageFetcher>,
        cancel: Arc<AtomicBool>,
    ) -> Self {
        Self {
            inner: Arc::new(SpiderQueenInner {
                on_scan: None,
                report: None,
                total,
                threads: threads.max(1),
                lookahead: false,
                previous: None,
                idle_timeout,
                max_retries,
                dir,
                fetcher,
                cancel,
                on_bytes:None,on_page: None,
            }),
        }
    }

    pub fn with_previous(mut self, previous:u32, scan: impl Fn(&std::collections::HashSet<u32>) + Send + Sync + 'static)->Self {
        Arc::get_mut(&mut self.inner).unwrap().on_scan = Some(Box::new(scan));
        Arc::get_mut(&mut self.inner).unwrap().previous=Some(previous);
        self
    }

    pub fn with_report(mut self, report: PageReport) -> Self {
        Arc::get_mut(&mut self.inner).unwrap().report = Some(report);
        self
    }

    pub fn with_lookahead(mut self, enabled: bool) -> Self {
        Arc::get_mut(&mut self.inner).unwrap().lookahead = enabled;
        self
    }

    pub fn on_bytes(mut self, f:impl Fn(usize)+Send+Sync+'static)->Self{
Arc::get_mut(&mut self.inner).unwrap().on_bytes=Some(Arc::new(f));self
}
    pub fn on_page<F: Fn(u32, u32) + Send + Sync + 'static>(mut self, f: F) -> Self {
        let inner = Arc::get_mut(&mut self.inner).unwrap();
        inner.on_page = Some(Arc::new(f));
        self
    }

    pub fn cancel(&self) -> Arc<AtomicBool> {
        self.inner.cancel.clone()
    }

    /// Runs the download task to completion, cancellation, or failure.
    pub async fn run(&self) -> QueenResult {
        let inner = self.inner.as_ref();
        let dir = inner.dir.clone();
        let total = inner.total;
        let scan = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&dir)?;
            super::spider::repair_scan(&dir, total)
        })
        .await;
        let Ok(Ok(existing)) = scan else {
            return QueenResult::SetupFailed { complete: inner.previous.unwrap_or(0) };
        };
        if let Some(scan) = &inner.on_scan { scan(&existing); }
        let mut done = existing.len() as u32;
        if inner.previous.is_some_and(|p|p!=done) && done<total {
            if let Some(cb)=&inner.on_page {cb(done,total);}
        }
        let mut missing = (0..total).filter(|i| !existing.contains(i));
        let mut failed = 0;
        let mut failed_pages = std::collections::HashSet::new();
        let mut skip_round = false;
        let mut unavailable = false;
        let mut restricted = None;
        let mut disk_full=false;
        // Allow one lookahead job per gallery. Only the URL is prepared while
        // all transfer slots are occupied; decoded bytes are never queued.
        let transfers = Arc::new(Semaphore::new(inner.threads));
        let mut tasks = tokio::task::JoinSet::new();
        loop {
            // Exhausted pages are gaps for the next queue round.
            while !skip_round && !unavailable && !disk_full && restricted.is_none()
                && tasks.len() < inner.threads + usize::from(inner.lookahead)
                && !inner.cancel.load(Ordering::Relaxed)
            {
                let Some(index) = missing.next() else { break };
                let job = self.inner.clone();
                let slots = transfers.clone();
                tasks.spawn(async move {
                    (index, fetch_with_retry(&job, index, &slots).await)
                });
            }
            let Some(result) = tasks.join_next().await else {
                break;
            };
            if let Ok((index, Err(err))) = &result {
                if matches!(err,EhError::StorageFull){ disk_full=true; tasks.abort_all(); }
                if let Some(reason) = err.restriction() {
                    restricted = Some(reason);
                    tasks.abort_all();
                } else if matches!(err, EhError::GalleryNotFound) {
                    unavailable = true;
                    tasks.abort_all();
                } else if !disk_full && !skip_round && record_failure(&mut failed_pages, *index) {
                    skip_round = true;
                    tasks.abort_all();
                }
            }
            if matches!(result, Ok((_, Ok(())))) {
                done += 1;
                if let Some(cb) = &inner.on_page {
                    cb(done, total);
                }
            } else if !matches!(result, Err(e) if e.is_cancelled()) {
                failed += 1;
            }
        }
        if let Some(reason) = restricted {
            QueenResult::Restricted {
                complete: done,
                reason,
            }
        } else if disk_full { QueenResult::DiskFull{complete:done} } else if inner.cancel.load(Ordering::Relaxed) {
            QueenResult::Cancelled { complete: done }
        } else if unavailable {
            QueenResult::Unavailable { complete: done }
        } else if done == total {
            QueenResult::Done { complete: done }
        } else {
            QueenResult::Failed {
                complete: done,
                failed,
            }
        }
    }
}

/// Fetches one page with exponential-backoff retry and an idle timeout.
async fn fetch_with_retry(
    job: &SpiderQueenInner,
    index: u32,
    slots: &Semaphore,
) -> EhResult<()> {
    let mut attempt = 0u32;
    let mut last: EhError;
    let idle = job.idle_timeout;
    loop {
        if job.cancel.load(Ordering::Relaxed) {
            return Err(EhError::Network("已取消".into()));
        }
        // A retry must obtain a fresh URL. Waiting for a transfer permit
        // is not network inactivity and must not consume the timeout.
        if attempt > 0 { job.fetcher.retry(index); }
        let mut stage = "页面解析失败";
        let fut = async {
            let url = tokio::time::timeout(idle, client::DOWNLOAD_RESOLVE.scope((), job.fetcher.resolve(index)))
                .await
                .map_err(|_| EhError::Network("解析超时".into()))??;
            stage = "图片请求失败";
            let _slot = slots
                .acquire()
                .await
                .map_err(|_| EhError::Internal("下载队列已关闭".into()))?;
            if job.cancel.load(Ordering::Relaxed) {
                return Err(EhError::Network("已取消".into()));
            }
            let bytes = job.fetcher.fetch(index, url, idle).await?;
            if job.cancel.load(Ordering::Relaxed) {
                return Err(EhError::Network("已取消".into()));
            }
            if super::spider::detect_image_ext(&bytes).is_none() {
                stage = "图片格式无效";
                return Err(EhError::Internal(stage.into()));
            }
            if let Some(cb)=&job.on_bytes{cb(bytes.len());}
            stage = "图片写入失败";
            super::storage::ensure(&job.dir,bytes.len() as u64)
                .and_then(|_|write_image(&job.dir,index,&bytes)).map(|_| ())
                .map_err(|e|if super::storage::full(&e){EhError::StorageFull}else{EhError::Internal(stage.into())})
        };
        let outcome = tokio::select! {
            result = fut => result,
            _ = async {
                while !job.cancel.load(Ordering::Relaxed) {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
            } => return Err(EhError::Network("已取消".into())),
        };
        match outcome {
            Ok(()) => {
                job.fetcher.saved(index);
                if let Some(report) = &job.report { report(index + 1, None); }
                return Ok(());
            }
            Err(e) if matches!(e,EhError::StorageFull) || e.restriction().is_some() => {
                job.cancel.store(true, Ordering::Relaxed);
                return Err(e);
            }
            Err(EhError::GalleryNotFound) => {
                if !job.cancel.load(Ordering::Relaxed) {
                    if let Some(report) = &job.report {
                        report(index + 1, Some(("画廊已移除或不可用", attempt)));
                    }
                }
                return Err(EhError::GalleryNotFound);
            }
            Err(e) => last = e,
        }
        if attempt >= job.max_retries || job.cancel.load(Ordering::Relaxed) {
            if !job.cancel.load(Ordering::Relaxed) {
                if let Some(report) = &job.report {
                    let reason = match &last {
                        EhError::Network(msg) => match msg.as_str() {
                            "解析超时" => "解析超时",
                            "连接超时" => "连接超时",
                            "域名解析超时" => "域名解析超时",
                            "传输超时" => "传输超时",
                            "传输中断" => "传输中断",
                            _ => stage,
                        },
                        EhError::Http(403) => "图片地址被拒绝",
                        EhError::Http(404) => "资源不存在",
                        _ => stage,
                    };
                    report(index + 1, Some((reason, attempt)));
                }
            }
            return Err(last);
        }
        attempt += 1;
        let backoff = Duration::from_secs(1u64 << attempt.min(3));
        let deadline = tokio::time::Instant::now() + backoff;
        while !job.cancel.load(Ordering::Relaxed) {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() { break; }
            tokio::time::sleep(remaining.min(Duration::from_millis(200))).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::spider::scan_completed_pages;
    use super::*;

    struct MockFetcher {
        tag: &'static str,
        fail_first: std::collections::HashMap<u32, u32>,
        delay_ms: u64,
    }

    impl ImageFetcher for MockFetcher {
        fn resolve(&self, index: u32) -> FetchFuture<'_, String> {
            Box::pin(async move { Ok(index.to_string()) })
        }
        fn fetch(&self, index: u32, _url: String, _idle: Duration) -> FetchFuture<'_, Vec<u8>> {
            let tag = self.tag;
            let fails = self.fail_first.get(&index).copied().unwrap_or(0);
            let delay = self.delay_ms;
            Box::pin(async move {
                if tag == "pending" {
                    // Never returns; exercises idle timeout / cancel paths.
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    return Ok(Vec::new());
                }
                if fails > 0 {
                    return Err(EhError::Network("boom".into()));
                }
                tokio::time::sleep(Duration::from_millis(delay)).await;
                Ok(vec![0xFF, 0xD8, 0xFF, index as u8, 0, 0, 0, 0])
            })
        }
    }

    fn tmp_dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("ehv-{}-{}", name, std::process::id()))
    }

    #[tokio::test]
    async fn downloads_all_pages_and_emits_progress() {
        let dir = tmp_dir("queen-all");
        std::fs::create_dir_all(&dir).unwrap();
        let fetcher = Arc::new(MockFetcher {
            tag: "ok",
            fail_first: Default::default(),
            delay_ms: 1,
        });
        let q = SpiderQueen::new(
            6,
            3,
            Duration::from_secs(5),
            2,
            dir.clone(),
            fetcher,
            Arc::new(AtomicBool::new(false)),
        );
        use std::sync::Mutex;
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        let q2 = q.on_page(move |c, _t| seen2.lock().unwrap().push(c));
        let res = q2.run().await;
        assert_eq!(res, QueenResult::Done { complete: 6 });
        assert_eq!(scan_completed_pages(&dir, 6), 6);
        assert_eq!(seen.lock().unwrap().iter().copied().max(), Some(6));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn skips_existing_files_on_resume() {
        let dir = tmp_dir("queen-resume");
        std::fs::create_dir_all(&dir).unwrap();
        // Pre-seed pages 0 and 2.
        write_image(&dir, 0, &[0xFF, 0xD8, 0xFF, 0x00]).unwrap();
        let fetcher = Arc::new(MockFetcher {
            tag: "ok",
            fail_first: Default::default(),
            delay_ms: 1,
        });
        let q = SpiderQueen::new(
            4,
            2,
            Duration::from_secs(5),
            2,
            dir.clone(),
            fetcher,
            Arc::new(AtomicBool::new(false)),
        );
        let res = q.run().await;
        assert_eq!(res, QueenResult::Done { complete: 4 });
        assert_eq!(scan_completed_pages(&dir, 4), 4);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn retries_transient_failure_then_succeeds() {
        struct RetryMock(AtomicU32);
        impl ImageFetcher for RetryMock {
            fn resolve(&self, index: u32) -> FetchFuture<'_, String> {
                Box::pin(async move {
                    let version = if index == 0 {
                        self.0.fetch_add(1, Ordering::SeqCst)
                    } else {
                        1
                    };
                    Ok(version.to_string())
                })
            }
            fn fetch(&self, index: u32, url: String, _idle: Duration) -> FetchFuture<'_, Vec<u8>> {
                Box::pin(async move {
                    if url == "0" {
                        Err(EhError::Network("expired".into()))
                    } else {
                        Ok(vec![0xFF, 0xD8, 0xFF, index as u8, 0])
                    }
                })
            }
        }
        let fetcher = Arc::new(RetryMock(AtomicU32::new(0)));
        let dir = tmp_dir("queen-retry");
        std::fs::create_dir_all(&dir).unwrap();
        let q = SpiderQueen::new(
            3,
            1,
            Duration::from_secs(2),
            3,
            dir.clone(),
            fetcher.clone(),
            Arc::new(AtomicBool::new(false)),
        );
        let res = q.run().await;
        assert_eq!(res, QueenResult::Done { complete: 3 });
        assert_eq!(fetcher.0.load(Ordering::SeqCst), 2);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn disk_full_stops_without_retrying() {
        struct Blocked(AtomicU32);
        impl ImageFetcher for Blocked {
            fn resolve(&self, index: u32) -> FetchFuture<'_, String> {
                Box::pin(async move { Ok(index.to_string()) })
            }
            fn fetch(&self, _: u32, _: String, _: Duration) -> FetchFuture<'_, Vec<u8>> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Err(EhError::StorageFull) })
            }
        }
        let dir = tmp_dir("queen-storage");
        std::fs::create_dir(&dir).unwrap();
        write_image(&dir, 0, b"GIF89a").unwrap();
        let fetcher = Arc::new(Blocked(AtomicU32::new(0)));
        let q = SpiderQueen::new(
            30,
            1,
            Duration::from_secs(2),
            3,
            dir.clone(),
            fetcher.clone(),
            Arc::new(AtomicBool::new(false)),
        );
        assert!(matches!(
            q.run().await,
            QueenResult::DiskFull { complete: 1, .. }
        ));
        assert_eq!(fetcher.0.load(Ordering::SeqCst), 1);
        assert_eq!(scan_completed_pages(&dir, 30), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[tokio::test]
    async fn restriction_aborts_lookahead_and_preserves_resume_progress() {
        struct Blocked(AtomicU32);
        impl ImageFetcher for Blocked {
            fn resolve(&self, index: u32) -> FetchFuture<'_, String> {
                Box::pin(async move { Ok(index.to_string()) })
            }
            fn fetch(&self, _: u32, _: String, _: Duration) -> FetchFuture<'_, Vec<u8>> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Err(EhError::Limited) })
            }
        }
        let dir = tmp_dir("queen-limit");
        std::fs::create_dir(&dir).unwrap();
        write_image(&dir, 0, b"GIF89a").unwrap();
        let fetcher = Arc::new(Blocked(AtomicU32::new(0)));
        let q = SpiderQueen::new(
            30,
            1,
            Duration::from_secs(2),
            3,
            dir.clone(),
            fetcher.clone(),
            Arc::new(AtomicBool::new(false)),
        );
        assert!(matches!(
            q.run().await,
            QueenResult::Restricted { complete: 1, .. }
        ));
        assert_eq!(fetcher.0.load(Ordering::SeqCst), 1);
        assert_eq!(scan_completed_pages(&dir, 30), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    struct GatedFetcher {
        resolved: std::sync::Mutex<Vec<u32>>,
        started: AtomicU32,
        release: Semaphore,
    }

    impl ImageFetcher for GatedFetcher {
        fn resolve(&self, index: u32) -> FetchFuture<'_, String> {
            Box::pin(async move {
                self.resolved.lock().unwrap().push(index);
                Ok(index.to_string())
            })
        }
        fn fetch(&self, index: u32, url: String, _idle: Duration) -> FetchFuture<'_, Vec<u8>> {
            Box::pin(async move {
                assert_eq!(url, index.to_string());
                self.started.fetch_add(1, Ordering::SeqCst);
                self.release.acquire().await.unwrap().forget();
                Ok(b"GIF89a".to_vec())
            })
        }
    }

    async fn gated_resume(cancel_queued: bool, lookahead: bool) {
        let dir = tmp_dir(if !lookahead {
            "queen-no-lookahead"
        } else if cancel_queued {
            "queen-stop-ready"
        } else {
            "queen-lookahead"
        });
        std::fs::create_dir(&dir).unwrap();
        write_image(&dir, 1, b"GIF89a-existing").unwrap();
        let fetcher = Arc::new(GatedFetcher {
            resolved: Default::default(),
            started: AtomicU32::new(0),
            release: Semaphore::new(0),
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let q = SpiderQueen::new(
            5,
            1,
            Duration::from_secs(5),
            0,
            dir.clone(),
            fetcher.clone(),
            cancel.clone(),
        );
        let task = tokio::spawn(async move { q.with_lookahead(lookahead).run().await });
        // The first transfer cannot finish. The next missing URL must still
        // become ready, but neither a second transfer nor a third URL may start.
        tokio::time::timeout(Duration::from_secs(2), async {
            while fetcher.resolved.lock().unwrap().len() < 1 + usize::from(lookahead)
                || fetcher.started.load(Ordering::SeqCst) == 0
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        tokio::task::yield_now().await;
        let mut pages = fetcher.resolved.lock().unwrap().clone();
        pages.sort_unstable();
        assert_eq!(pages, if lookahead { vec![0, 2] } else { vec![0] });
        assert_eq!(fetcher.started.load(Ordering::SeqCst), 1);
        cancel.store(cancel_queued, Ordering::Relaxed);
        fetcher.release.add_permits(4);
        let result = task.await.unwrap();
        if cancel_queued {
            assert_eq!(result, QueenResult::Cancelled { complete: 1 });
            assert_eq!(fetcher.started.load(Ordering::SeqCst), 1);
            assert_eq!(scan_completed_pages(&dir, 5), 1);
        } else {
            assert_eq!(result, QueenResult::Done { complete: 5 });
            let mut pages = fetcher.resolved.lock().unwrap().clone();
            pages.sort_unstable();
            assert_eq!(pages, [0, 2, 3, 4]);
        }
        assert_eq!(
            std::fs::read(dir.join("00000002.gif")).unwrap(),
            b"GIF89a-existing"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn lookahead_is_bounded_and_skips_completed_pages() {
        gated_resume(false, true).await;
    }

    #[tokio::test]
    async fn disabled_lookahead_waits_for_transfer() {
        gated_resume(false, false).await;
    }

    #[tokio::test]
    async fn cancellation_discards_prepared_url() {
        gated_resume(true, true).await;
    }

    #[tokio::test]
    async fn cancellation_returns_cancelled() {
        let dir = tmp_dir("queen-cancel");
        std::fs::create_dir_all(&dir).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let q = SpiderQueen::new(
            5,
            2,
            Duration::from_secs(60),
            0,
            dir.clone(),
            Arc::new(MockFetcher {
                tag: "pending",
                fail_first: Default::default(),
                delay_ms: 0,
            }),
            cancel.clone(),
        );
        let q2 = q.clone();
        let handle = tokio::spawn(async move { q2.run().await });
        tokio::time::sleep(Duration::from_millis(150)).await;
        cancel.store(true, Ordering::Relaxed);
        let res = handle.await.unwrap();
        assert_eq!(res, QueenResult::Cancelled { complete: 0 });
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn refresh_invalidates_only_failed_token() {
        let f = NetworkImageFetcher::new(0, 1, String::new(), false);
        f.ptok.write().unwrap().extend([(0,"first".into()),(1,"second".into())]);
        f.retry(0);
        assert_eq!(f.ptok.read().unwrap().len(), 1);
        assert_eq!(f.ptok.read().unwrap()[&1],"second");
    }

    #[tokio::test]
    async fn repairs_only_gap_after_html_and_reports_disk_failure() {
        struct Repair(AtomicU32);
        impl ImageFetcher for Repair {
            fn resolve(&self, index: u32) -> FetchFuture<'_, String> {
                Box::pin(async move {
                    assert!(index > 0);
                    tokio::time::sleep(Duration::from_millis(140)).await;
                    Ok(String::new())
                })
            }
            fn fetch(&self, index: u32, _: String, idle: Duration) -> FetchFuture<'_, Vec<u8>> {
                Box::pin(async move {
                    assert_eq!(idle, Duration::from_millis(250));
                    tokio::time::sleep(Duration::from_millis(140)).await;
                    if index == 1 && self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                        return Ok(b"<html>fail</html>".to_vec());
                    }
                    Ok(b"GIF89a".to_vec())
                })
            }
        }
        let dir = tmp_dir("repair-gaps");
        let original = write_image(&dir,0,b"GIF89a-existing").unwrap();
        std::fs::create_dir_all(dir.join("00000003.gif")).unwrap();
        let reports = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = reports.clone();
        let q = SpiderQueen::new(3,2,Duration::from_millis(250),1,dir.clone(),
            Arc::new(Repair(AtomicU32::new(0))),Arc::new(AtomicBool::new(false)))
            .with_report(Arc::new(move |page,status| log.lock().unwrap().push((page,status))));
        assert_eq!(q.run().await,QueenResult::Failed{ complete:2,failed:1 });
        assert_eq!(std::fs::read(original).unwrap(),b"GIF89a-existing");
        assert!(reports.lock().unwrap().contains(&(2,None)));
        assert!(reports.lock().unwrap().contains(&(3,Some(("图片写入失败",1)))));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn removed_gallery_stops_at_first_page() {
        struct Gone(AtomicU32);
        impl ImageFetcher for Gone {
            fn resolve(&self, _: u32) -> FetchFuture<'_, String> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Err(EhError::GalleryNotFound) })
            }
            fn fetch(&self, _: u32, _: String, _: Duration) -> FetchFuture<'_, Vec<u8>> {
                panic!("unexpected fetch")
            }
        }
        let dir = tmp_dir("removed");
        let gone = Arc::new(Gone(AtomicU32::new(0)));
        let queen = SpiderQueen::new(30, 1, Duration::from_secs(2), 5, dir.clone(),
            gone.clone(), Arc::new(AtomicBool::new(false)));
        assert_eq!(queen.run().await, QueenResult::Unavailable { complete: 0 });
        assert_eq!(gone.0.load(Ordering::SeqCst), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn consecutive_failures_follow_page_numbers() {
        let mut pages = std::collections::HashSet::new();
        for index in [0, 3, 5, 1, 4, 4] {
            assert!(!record_failure(&mut pages, index));
        }
        assert!(record_failure(&mut pages, 2));
    }

    #[tokio::test]
    async fn five_failed_pages_skip_only_the_current_round() {
        struct Broken(AtomicU32);
        impl ImageFetcher for Broken {
            fn resolve(&self, index: u32) -> FetchFuture<'_, String> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Box::pin(async move {
                    if index == 4 { Ok("ok".into()) } else { Err(EhError::Network("timeout".into())) }
                })
            }
            fn fetch(&self, _: u32, _: String, _: Duration) -> FetchFuture<'_, Vec<u8>> {
                Box::pin(async { Ok(b"GIF89a-next".to_vec()) })
            }
        }
        let dir = tmp_dir("skip-round");
        let broken = Arc::new(Broken(AtomicU32::new(0)));
        let cancel = Arc::new(AtomicBool::new(false));
        for attempts in [10, 19] {
            let queen = SpiderQueen::new(30, 1, Duration::from_secs(2), 0, dir.clone(),
                broken.clone(), cancel.clone()).with_lookahead(false);
            assert!(matches!(queen.run().await, QueenResult::Failed { complete: 1, failed: 9 }));
            assert_eq!(broken.0.load(Ordering::SeqCst), attempts);
            assert!(!cancel.load(Ordering::Relaxed));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn fifth_retry_exhausts_page_once_and_resume_only_fetches_gaps() {
        struct Broken(AtomicU32);
        impl ImageFetcher for Broken {
            fn resolve(&self, index: u32) -> FetchFuture<'_, String> {
                Box::pin(async move {
                    if index==2 {return Ok("next".into())}
                    assert_eq!(index, 1);
                    assert_eq!(client::text_retries(), 0);
                    self.0.fetch_add(1, Ordering::SeqCst);
                    Err(EhError::Network("解析超时".into()))
                })
            }
            fn fetch(&self, _: u32, _: String, _: Duration) -> FetchFuture<'_, Vec<u8>> {
                Box::pin(async {Ok(b"GIF89a-next".to_vec())})
            }
        }
        let dir = tmp_dir("five-retries");
        let original = write_image(&dir, 0, b"GIF89a-existing").unwrap();
        let broken = Arc::new(Broken(AtomicU32::new(0)));
        let reports = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = reports.clone();
        let q = SpiderQueen::new(3, 1, Duration::from_secs(2), 5, dir.clone(),
            broken.clone(), Arc::new(AtomicBool::new(false)))
            .with_report(Arc::new(move |page,status| log.lock().unwrap().push((page,status))));
        assert_eq!(q.run().await, QueenResult::Failed { complete: 2, failed: 1 });
        assert_eq!(broken.0.load(Ordering::SeqCst), 6);
        assert!(reports.lock().unwrap().contains(&(2, Some(("解析超时", 5)))));
        let fetcher = Arc::new(MockFetcher { tag: "resume", fail_first: Default::default(), delay_ms: 0 });
        let resume = SpiderQueen::new(3, 1, Duration::from_secs(2), 5, dir.clone(),
            fetcher, Arc::new(AtomicBool::new(false)));
        assert_eq!(resume.run().await, QueenResult::Done { complete: 3 });
        assert_eq!(std::fs::read(original).unwrap(), b"GIF89a-existing");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
