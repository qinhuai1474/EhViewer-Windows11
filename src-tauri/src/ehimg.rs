//! Binary IPC image delivery and shared disk cache.
use crate::client::err::{EhError, EhResult};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::client::client;

static CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();
/// Disk-cache size cap in bytes (0 = unlimited). Mirrors `image_cache_size_mb`.
static MAX_BYTES: OnceLock<AtomicU64> = OnceLock::new();

/// Set the disk-cache directory. Called during setup.
pub fn set_cache_dir(dir: PathBuf) {
    let _ = CACHE_DIR.set(dir.join("ehimg"));
}

/// Sets the cache cap in bytes (0 = unlimited). Called at startup and whenever
/// the "缓存大小" setting changes so the cap takes effect immediately.
pub fn set_cache_max_bytes(bytes: u64) {
    let slot = MAX_BYTES.get_or_init(|| AtomicU64::new(0));
    slot.store(bytes, Ordering::Relaxed);
}

/// `image_cache_size_mb` -> bytes; `set_cache_max_mb(0)` disables the cap.
pub fn set_cache_max_mb(mb: u32) {
    set_cache_max_bytes(mb as u64 * 1024 * 1024);
}

fn cache_dir() -> PathBuf {
    CACHE_DIR
        .get()
        .cloned()
        .unwrap_or_else(|| std::env::temp_dir().join("ehviewer-ehimg"))
}

enum ImageRequest<'a> {
    Thumbnail(Option<&'a tauri::AppHandle>),
    Reader(&'a mut (dyn FnMut(u64, u64) + Send)),
}

// Keep the same cache names for both request types and across upgrades.
// Only thumbnails use the CDN pool. Reader restrictions must reach page_result.
async fn load_bytes(dir: &Path, url: &str, request: ImageRequest<'_>) -> EhResult<Vec<u8>> {
    if !crate::client::url::is_allowed_image_url(url) {
        return Err(EhError::Internal("图片地址不在允许的站点列表内".into()));
    }
    let file = dir.join(format!("{}.{}", cache_key(url), guess_ext(url)));
    if let Ok(bytes) = std::fs::read(&file) {
        if !bytes.is_empty() {
            return Ok(bytes);
        }
    }

    client::ensure_image_host(url).await;
    let result = match request {
        ImageRequest::Thumbnail(app) => {
            let visible = || !app.is_some_and(crate::background::hidden);
            client::get_thumbnail(url, &visible).await
        }
        ImageRequest::Reader(progress) => client::get_bytes_with_progress(url, None, progress).await,
    };
    match result {
        Ok(bytes) if !bytes.is_empty() => {
            if std::fs::write(&file, &bytes).is_ok() {
                enforce_cache_cap(dir);
            }
            Ok(bytes)
        }
        Err(e) if e.restriction().is_some() => Err(e),
        _ => Err(EhError::Network("图片获取失败（网络或已失效）".into())),
    }
}

/// Cache hits skip the progress channel.
pub async fn image_bytes_progress(
    url: &str,
    mut on_progress: impl FnMut(u64, u64) + Send,
) -> EhResult<Vec<u8>> {
    load_bytes(&cache_dir(), url, ImageRequest::Reader(&mut on_progress)).await
}

pub async fn image_bytes(url: &str, app: &tauri::AppHandle) -> Result<Vec<u8>, String> {
    load_bytes(&cache_dir(), url, ImageRequest::Thumbnail(Some(app)))
        .await
        .map_err(|e| match e {
            EhError::Internal(message) | EhError::Network(message) => message,
            _ => e.to_string(),
        })
}

fn cache_key(url: &str) -> String {
    // Stable hash: identical across builds/processes (DefaultHasher is not).
    let mut h = Sha256::new();
    h.update(url.as_bytes());
    format!("{:x}", h.finalize())
}

/// Evicts the oldest cache entries until the total stays under the configured
/// cap. A no-op when the cap is disabled or the directory is unreadable.
fn enforce_cache_cap(dir: &Path) {
    let cap = MAX_BYTES.get().map(|c| c.load(Ordering::Relaxed)).unwrap_or(0);
    if cap == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf, u64)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let p = e.path();
            let m = e.metadata().ok()?;
            Some((m.modified().unwrap_or(std::time::UNIX_EPOCH), p, m.len()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|(_, _, len)| len).sum();
    if total <= cap {
        return;
    }
    // Oldest first; drop entries until the directory fits under the cap.
    files.sort_by_key(|(t, _, _)| *t);
    for (_, path, len) in files {
        if total <= cap {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

fn guess_ext(url: &str) -> &'static str {
    let lower = url.to_ascii_lowercase();
    for ext in ["jpg", "jpeg", "png", "webp", "gif", "bmp"] {
        if lower.contains(&format!(".{ext}")) {
            return if ext == "jpeg" { "jpg" } else { ext };
        }
    }
    "bin"
}

/// Resolve only app-managed pages; the webview never supplies a filesystem path.
pub(crate) fn downloaded_page(db: &crate::db::Db, gid: u64, index: u32) -> Option<Vec<u8>> {
    use crate::download::spider::{self, SpiderInfo, SPIDER_INFO_FILENAME};
    let rec = db.get_download(gid).ok()??;
    if index >= rec.total || rec.dir.is_empty() { return None; }
    let dir = Path::new(&rec.dir);
    let marker = dir.join(SPIDER_INFO_FILENAME);
    if marker.is_file() {
        if SpiderInfo::read(&marker)?.gid != gid { return None; }
    } else if !dir.file_name()?.to_str()?.starts_with(&format!("{gid}-")) {
        return None;
    }
    for ext in spider::IMAGE_EXTS {
        let path = dir.join(spider::image_filename(index, ext));
        if !path.is_file() || path.is_symlink() { continue; }
        let Ok(bytes) = std::fs::read(path) else { continue };
        if spider::detect_image_ext(&bytes).is_some() { return Some(bytes); }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_pages_work_for_partial_and_finished_downloads() {
        use crate::download::spider::{write_image, SpiderInfo, SPIDER_INFO_FILENAME};
        use crate::db::{Db, DownloadRecord, DownloadState};
        let db = Db::open(Path::new(":memory:")).unwrap();
        let dir = std::env::temp_dir().join(format!("7-ehv-reader-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let rec = DownloadRecord {
            gid: 7, token: "demo".into(), title: "sample".into(), label: String::new(),
            artist_from_tag: false, artist: String::new(), language: String::new(), group: String::new(),
            state: DownloadState::Paused.as_i32(), total: 3, complete: 1,
            dir: dir.to_string_lossy().into_owned(), url: String::new(), thumb: String::new(),
        };
        db.upsert_download(&rec).unwrap();
        write_image(&dir, 1, b"GIF89a").unwrap();
        std::fs::write(dir.join("00000003.jpg"), b"<html>error</html>").unwrap();
        assert_eq!(downloaded_page(&db, 7, 1).unwrap(), b"GIF89a");
        for i in [0, 2, u32::MAX] { assert!(downloaded_page(&db, 7, i).is_none()); }
        assert!(downloaded_page(&db, 8, 1).is_none());
        db.set_download_state(7, DownloadState::Finish.as_i32()).unwrap();
        for gid in [7, 8] {
            SpiderInfo { gid, ..Default::default() }.write(&dir.join(SPIDER_INFO_FILENAME)).unwrap();
            assert_eq!(downloaded_page(&db, 7, 1).is_some(), gid == 7);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn extension() {
        assert_eq!(guess_ext("https://x/1.jpeg"), "jpg");
        assert_eq!(guess_ext("https://x/2.webp"), "webp");
    }

    #[test]
    fn cache_cap_evicts_oldest_until_under() {
        use std::thread::sleep;
        use std::time::Duration;

        let dir = std::env::temp_dir().join(format!("ehimg-cap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();

        // Distinct mtimes so eviction order is deterministic (newest survives).
        let f1 = dir.join("1.bin");
        let f2 = dir.join("2.bin");
        let f3 = dir.join("3.bin");
        std::fs::write(&f1, vec![0u8; 300]).unwrap();
        sleep(Duration::from_millis(20));
        std::fs::write(&f2, vec![0u8; 300]).unwrap();
        sleep(Duration::from_millis(20));
        std::fs::write(&f3, vec![0u8; 300]).unwrap();

        // 900 bytes total > 500 cap -> keep only the newest (~300 bytes).
        set_cache_max_bytes(500);
        enforce_cache_cap(&dir);
        assert!(!f1.exists() && !f2.exists(), "oldest files should be evicted");
        assert!(f3.exists(), "newest file should survive");
        let remaining: u64 = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter_map(|e| e.metadata().ok().map(|m| m.len()))
            .sum();
        assert!(remaining <= 500, "cache over cap: {remaining}");

        // Re-run must be idempotent / not panic when already under cap.
        enforce_cache_cap(&dir);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn cache_cap_disabled_is_noop() {
        let dir = std::env::temp_dir().join(format!("ehimg-nocap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.bin");
        std::fs::write(&f, vec![0u8; 5000]).unwrap();
        set_cache_max_bytes(0);
        enforce_cache_cap(&dir);
        assert!(f.exists(), "no-cap must not evict");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn binary_images_reject_untrusted_urls_before_fetch() {
        let url = "file:///example.jpg";
        assert!(load_bytes(Path::new("."), url, ImageRequest::Thumbnail(None)).await.is_err());
        assert!(image_bytes_progress(url, |_, _| panic!("unexpected progress")).await.is_err());
    }

    #[tokio::test]
    async fn binary_cache_preserves_non_utf8_bytes_without_network() {
        let dir = std::env::temp_dir().join(format!("image-bytes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let url = "https://ehgt.org/a.jpg";
        let bytes = [0xff, 0xd8, 0, 0x80, 0xff, 0xd9];
        std::fs::write(dir.join(format!("{}.jpg", cache_key(url))), bytes).unwrap();
        assert_eq!(load_bytes(&dir, url, ImageRequest::Thumbnail(None)).await.unwrap(), bytes);
        assert_eq!(load_bytes(&dir, url, ImageRequest::Reader(&mut |_, _| panic!("cached"))).await.unwrap(), bytes);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn cache_hit_cannot_bypass_image_host_validation() {
        let dir = std::env::temp_dir().join(format!("invalid-host-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let url = "https://invalid.example/image.jpg";
        std::fs::write(dir.join(format!("{}.jpg", cache_key(url))), b"cached").unwrap();
        for request in [ImageRequest::Thumbnail(None), ImageRequest::Reader(&mut |_, _| panic!("invalid"))] {
            assert!(matches!(load_bytes(&dir, url, request).await, Err(EhError::Internal(_))));
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn cache_key_is_stable_and_unique() {
        let a = cache_key("https://ehgt.org/a.jpg");
        let b = cache_key("https://ehgt.org/a.jpg");
        let c2 = cache_key("https://ehgt.org/b.jpg");
        // 64 hex chars (SHA-256) so cache keys are stable across builds/processes.
        assert_eq!(a.len(), 64, "sha256 hex should be 64 chars");
        assert!(a.chars().all(|ch| ch.is_ascii_hexdigit()));
        assert_eq!(a, b, "same url must hash identically");
        assert_ne!(a, c2, "different urls must hash differently");
        // Known fixed vector proves cross-build determinism.
        assert_eq!(a, "0144283b959a835f4792d07583410462446c9fde328683f66405f287de83f26b");
    }
}
