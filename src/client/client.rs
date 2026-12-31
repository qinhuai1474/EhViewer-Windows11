//! HTTP client singleton (port of SXJ `EhClient` + `EhRequestBuilder`).
//! Uses reqwest (rustls) with a persistent cookie store, plus per-request
//! Referer / Origin / uconfig headers so E-Hentai serves the right content.

use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderValue, COOKIE, ORIGIN, REFERER};

use super::dns;
use super::err::{EhError, EhResult};

pub const USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

/// Which EH site is active (E or EX), mirroring Settings.getGallerySite().
static SITE: AtomicU8 = AtomicU8::new(0);

// Rebuild only when settings change. HeaderValue clones share the bytes.
static COOKIE_HEADER: RwLock<Option<HeaderValue>> = RwLock::new(None);

/// Max automatic retries for transient list/detail GET failures (network).
static MAX_RETRIES: AtomicU32 = AtomicU32::new(3);

/// Sets the retry count (mirrors `Settings.max_retries`); applied on settings change.
pub fn set_max_retries(n: u32) {
    MAX_RETRIES.store(n, Ordering::Relaxed);
}

fn max_retries() -> u32 {
    MAX_RETRIES.load(Ordering::Relaxed)
}

pub fn set_site(site: u8) {
    SITE.store(if site == 1 { 1 } else { 0 }, Ordering::Relaxed);
}

pub fn site() -> u8 {
    SITE.load(Ordering::Relaxed)
}

fn cookie_header(settings: &crate::settings::Settings) -> Option<HeaderValue> {
    let mut value = String::new();
    for cookie in &settings.session_cookies {
        value.push_str(&cookie.name);
        value.push('=');
        value.push_str(&cookie.value);
        value.push_str("; ");
    }
    value.push_str("uconfig=");
    value.push_str(&settings.config.uconfig());
    let mut header = HeaderValue::from_str(&value).ok()?;
    header.set_sensitive(true);
    Some(header)
}

pub(super) fn apply_cookies(settings: &crate::settings::Settings) {
    let header = cookie_header(settings);
    *COOKIE_HEADER.write().unwrap() = header;
}

fn build_headers(url: &str, referer: &str) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(
        reqwest::header::USER_AGENT,
        HeaderValue::from_static(USER_AGENT),
    );
    h.insert(
        reqwest::header::ACCEPT,
        HeaderValue::from_static(
            "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8",
        ),
    );
    h.insert(
        reqwest::header::ACCEPT_LANGUAGE,
        HeaderValue::from_static("zh-CN,zh;q=0.9,en;q=0.8"),
    );
    h.insert(
        reqwest::header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache"),
    );
    h.insert(
        reqwest::header::HeaderName::from_static("sec-fetch-site"),
        HeaderValue::from_static("same-origin"),
    );
    h.insert(
        reqwest::header::HeaderName::from_static("sec-fetch-mode"),
        HeaderValue::from_static("navigate"),
    );
    // Cookies + Referer travel only to the EH site family/CDN; a dynamically
    // trusted image host (parsed from a reader/preview page) gets the EH Referer
    // but never our session cookies.
    let host = super::url::url_host(url).unwrap_or_default();
    if super::url::is_eh_host(&host) {
        if !referer.is_empty() {
            h.insert(REFERER, HeaderValue::from_str(referer).unwrap());
            h.insert(ORIGIN, HeaderValue::from_str(referer).unwrap());
        }
        if let Some(cookie) = COOKIE_HEADER.read().unwrap().clone() {
            h.insert(COOKIE, cookie);
        }
    } else if super::url::is_trusted_image_host(&host) {
        if !referer.is_empty() {
            h.insert(REFERER, HeaderValue::from_str(referer).unwrap());
            h.insert(ORIGIN, HeaderValue::from_str(referer).unwrap());
        }
    }
    h
}

/// Proxy setting: `(type, addr)` where type is 0=direct, 1=system, 2=HTTP,
/// 3=SOCKS5 (mirrors SXJ `EhProxySelector`) and `addr` is `host:port`.
static PROXY: OnceLock<RwLock<(u8, Option<String>)>> = OnceLock::new();

/// The lazily-built client; set to `None` by `apply_proxy` to force a rebuild.
static CLIENT: OnceLock<Mutex<Option<Arc<reqwest::Client>>>> = OnceLock::new();

/// Sets/clears the proxy and invalidates the cached client so it is rebuilt
/// lazily on the next request (making settings changes take effect immediately).
/// Read-only snapshot of the current proxy address (used by diagnostics).
pub fn proxy_url() -> Option<String> {
    let (kind, addr) = PROXY.get()?.read().unwrap().clone();
    match kind {
        1 => system_proxy(),
        2 => addr.map(|s| proxy_http(&s)),
        3 => addr.map(|s| proxy_socks(&s)),
        _ => None,
    }
}

pub fn apply_proxy(ty: u8, addr: Option<String>) {
    let cleaned = addr.filter(|p| !p.trim().is_empty());
    let lock = PROXY.get_or_init(|| RwLock::new((0, None)));
    *lock.write().unwrap() = (ty, cleaned);
    if let Some(slot) = CLIENT.get() {
        *slot.lock().unwrap() = None;
    }
}

/// Best-effort resolution of the Windows system proxy from the environment
/// (HTTPS_PROXY / HTTP_PROXY). Returns `None` when unset so the client falls
/// back to a direct connection.
fn system_proxy() -> Option<String> {
    for key in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] {
        if let Ok(v) = std::env::var(key) {
            let v = v.trim().to_string();
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

fn proxy_http(addr: &str) -> String {
    if addr.contains("://") { addr.to_string() } else { format!("http://{addr}") }
}

fn proxy_socks(addr: &str) -> String {
    // `socks5h` resolves the host on the proxy side (avoids local DNS pollution).
    if addr.contains("://") { addr.to_string() } else { format!("socks5h://{addr}") }
}

/// Request timeouts (seconds) used when (re)building the client.
static CONNECT_TIMEOUT: OnceLock<RwLock<u64>> = OnceLock::new();
static REQUEST_TIMEOUT: OnceLock<RwLock<u64>> = OnceLock::new();

fn stored_timeout(slot: &OnceLock<RwLock<u64>>, default: u64) -> u64 {
    slot.get().map(|l| *l.read().unwrap()).unwrap_or(default)
}
fn connect_timeout() -> u64 { stored_timeout(&CONNECT_TIMEOUT, 15) }
fn request_timeout() -> u64 { stored_timeout(&REQUEST_TIMEOUT, 90) }

/// Applies DNS + timeout settings and forces the client to be rebuilt so the
/// new values take effect immediately (mirrors SXJ's network config flow).
pub fn apply_network(timeout_secs: u64, use_builtin: bool, doh: Option<String>) {
    dns::set_use_builtin(use_builtin);
    dns::set_doh_url(doh);
    let slot = CONNECT_TIMEOUT.get_or_init(|| RwLock::new(15));
    *slot.write().unwrap() = timeout_secs.min(15);
    let slot = REQUEST_TIMEOUT.get_or_init(|| RwLock::new(90));
    *slot.write().unwrap() = (timeout_secs * 3).max(60);
    if let Some(sl) = CLIENT.get() {
        *sl.lock().unwrap() = None;
    }
}

/// Drops the cached client so the next request re-resolves and reconnects
/// (used to escalate DNS resolution after a transient connect failure).
pub fn invalidate_client() {
    if let Some(sl) = CLIENT.get() {
        *sl.lock().unwrap() = None;
    }
}

/// Builds a fresh client honouring the current `PROXY`/timeout/DNS settings. The
/// default path keeps the loopback-friendly direct connection used by the
/// mock-server test. EH hosts are pinned to bundled/resolved IPs (SNI intact).
async fn build_client() -> reqwest::Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .cookie_store(true)
        .connect_timeout(std::time::Duration::from_secs(connect_timeout()))
        .timeout(std::time::Duration::from_secs(request_timeout()));
    let (pty, paddr) = PROXY.get().map(|l| l.read().unwrap().clone()).unwrap_or((0u8, None));
    match pty {
        2 => match paddr {
            Some(a) => builder = builder.proxy(reqwest::Proxy::all(&proxy_http(&a))?),
            None => builder = builder.no_proxy(),
        },
        3 => match paddr {
            Some(a) => builder = builder.proxy(reqwest::Proxy::all(&proxy_socks(&a))?),
            None => builder = builder.no_proxy(),
        },
        1 => match system_proxy() {
            Some(u) => builder = builder.proxy(reqwest::Proxy::all(&u)?),
            None => builder = builder.no_proxy(),
        },
        _ => builder = builder.no_proxy(),
    }
    // Pin EH hosts to resolved IPs (SNI stays intact). The live path resolves all
    // pinned hosts concurrently (each DoH lookup is bounded) and, for a direct
    // connection, quick-probes candidates so a currently-reachable anycast IP is
    // pinned first - mirroring OkHttp advancing through a request's addresses so a
    // dead edge does not burn a connect_timeout. Proxied connections skip the probe
    // because the proxy itself decides reachability.
    if dns::should_pin() {
        let hosts = dns::pinned_hosts();
        let mut resolved: std::collections::HashMap<String, Vec<std::net::IpAddr>> =
            std::collections::HashMap::new();
        {
            let mut set = tokio::task::JoinSet::new();
            for host in hosts {
                let h = host.clone();
                set.spawn(async move { (h, dns::resolve(&host).await) });
            }
            while let Some(out) = set.join_next().await {
                if let Ok((h, ips)) = out {
                    resolved.insert(h, ips);
                }
            }
        }
        for (host, ips) in resolved {
            let ordered = if pty == 0 { dns::probe_order(ips).await } else { ips };
            for ip in ordered {
                if ip.is_unspecified() {
                    continue;
                }
                builder = builder.resolve(&host, SocketAddr::new(ip, 443));
            }
        }
    }
    builder.build()
}

async fn client() -> Arc<reqwest::Client> {
    // Read the cached client without holding the lock across any await.
    {
        let slot = CLIENT.get_or_init(|| Mutex::new(None));
        let guard = slot.lock().unwrap();
        if let Some(cached) = guard.as_ref() {
            return Arc::clone(cached);
        }
    }
    let built = match build_client().await {
        Ok(c) => Arc::new(c),
        // A malformed proxy must never brick the singleton: fall back to a
        // direct connection (the bad setting is cached as-is and will be
        // repaired the next time the client is rebuilt).
        Err(_) => Arc::new(
            reqwest::Client::builder()
                .user_agent(USER_AGENT)
                .cookie_store(true)
                .no_proxy()
                .build()
                .expect("failed to build HTTP client"),
        ),
    };
    let slot = CLIENT.get_or_init(|| Mutex::new(None));
    let mut guard = slot.lock().unwrap();
    *guard = Some(Arc::clone(&built));
    built
}

/// Default referer for the active site.
pub fn default_referer() -> String {
    super::url::referer(site())
}

/// Exponential backoff with ±25% jitter for transient retries.
fn backoff_delay(attempt: u64) -> std::time::Duration {
    let base_ms = 800u64.saturating_mul(1u64 << attempt.min(6));
    let jitter = base_ms / 4;
    let low = base_ms.saturating_sub(jitter);
    let span = jitter.max(1).saturating_mul(2).saturating_add(1);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let offset = (nanos ^ attempt.wrapping_mul(0x9E3779B97F4A7C15)) % span;
    std::time::Duration::from_millis(low + offset)
}

use super::cooldown;

/// A user-initiated check must not reuse a connection from the old network.
pub(super) async fn check_current_home() -> Result<(u16, String), &'static str> {
    let url = super::url::host(site());
    if !super::url::is_allowed_url(&url) {
        return Err("当前站点无法验证");
    }
    let fresh = build_client().await.map_err(|_| "请检查网络配置")?;
    let response = fresh.get(&url).headers(build_headers(&url, &url))
        .header(reqwest::header::CACHE_CONTROL, "no-cache")
        .send().await.map_err(|_| "连接失败，请检查网络")?;
    let code = response.status().as_u16();
    let body = response.text().await.map_err(|_| "无法读取首页")?;
    Ok((code, body))
}

async fn checked_response(request: reqwest::RequestBuilder) -> EhResult<reqwest::Response> {
    cooldown::permit().await?;
    send_checked(request).await
}

async fn send_checked(request: reqwest::RequestBuilder) -> EhResult<reqwest::Response> {
    let response = request.send().await.map_err(|e| EhError::Network(e.without_url().to_string()))?;
    if let Some(error) = EhError::status(response.status().as_u16()) {
        if matches!(error, EhError::Denied(_) | EhError::Limited | EhError::BandwidthExceeded) {
            if let Ok(body) = response.text().await {
                if let Some(reason) = EhError::classify(&body).filter(|e| e.restriction().is_some()) {
                    cooldown::observe(&reason);
                    return Err(reason);
                }
            }
        }
        return Err(error);
    }
    Ok(response)
}

fn check_image_response(bytes: &[u8]) -> EhResult<()> {
    if let Ok(body) = std::str::from_utf8(&bytes[..bytes.len().min(32768)]) {
        if let Some(err) = EhError::classify(body) {
            cooldown::observe(&err);
            return Err(err);
        }
    }
    Ok(())
}

// The page downloader owns its own retry budget and never enters this loop.
// Expand the request in place so each attempt can reborrow the progress callback.
macro_rules! retry_transient {
    ($max:expr, $request:expr, $prepare:expr, $delay:expr $(,)?) => {{
        cooldown::interruptible(async {
            let max = $max;
            let mut attempt = 0u32;
            loop {
                match ($request).await {
                    Err(e) if attempt < max && e.is_transient() => {
                        attempt += 1;
                        ($prepare)();
                        tokio::time::sleep(($delay)(u64::from(attempt))).await;
                    }
                    result => break result,
                }
            }
        })
    }};
}

// Preview and page requests inside a download share the outer page budget.
// Task scope prevents concurrent reader/list requests inheriting this setting.
tokio::task_local! { pub(crate) static DOWNLOAD_RESOLVE: (); }
tokio::task_local! { pub static READING_PROGRESS: Box<dyn Fn(u8)+Send+Sync>; }

pub(crate) fn text_retries() -> u32 {
    if DOWNLOAD_RESOLVE.try_with(|_| ()).is_ok() { 0 } else { max_retries() }
}

/// GET a URL and return its body as text, classifying known EH errors. Transient
/// failures (network) are retried a few times with jittered backoff so a
/// bandwidth hiccup doesn't immediately fail list/detail loads.
pub async fn get_text(url: &str, referer: Option<&str>) -> EhResult<String> {
    retry_transient!(
        text_retries(),
        get_text_once(url, referer),
        || { dns::set_allow_network_resolve(true); invalidate_client(); },
        backoff_delay,
    ).await
}

pub(crate) static TRANSFERRED: std::sync::atomic::AtomicU64=std::sync::atomic::AtomicU64::new(0);

async fn download_page_slot(){
    use tokio::time::{Instant,Duration};
    static NEXT: tokio::sync::Mutex<Option<Instant>>=tokio::sync::Mutex::const_new(None);
    let mut slot=NEXT.lock().await;
    if let Some(t)=*slot {tokio::time::sleep_until(t).await}
    *slot=Some(Instant::now()+Duration::from_secs(1));
}

#[tokio::test]
async fn download_page_spacing(){
    let start=tokio::time::Instant::now();
    tokio::join!(download_page_slot(),download_page_slot());
    assert!(start.elapsed()>=std::time::Duration::from_secs(1));
}

async fn get_text_once(url: &str, referer: Option<&str>) -> EhResult<String> {
    if DOWNLOAD_RESOLVE.try_with(|_|()).is_ok(){ download_page_slot().await; }
    let headers = build_headers(url, referer.map(str::to_owned).unwrap_or_else(default_referer).as_str());
    let resp = checked_response(client().await
        .get(url)
        .headers(headers)).await?;
    let body = resp
        .text()
        .await
        .map_err(|e| EhError::Network(e.without_url().to_string()))?;

    if let Some(err) = EhError::classify(&body) {
        cooldown::observe(&err);
        return Err(err);
    }
    Ok(body)
}

/// Resolves-and-pins the host of a dynamically trusted image URL (reader origin
/// / thumbnails not in the builtin table) via the DoH/custom DNS layer, so the
/// fetch does not fall through to a possibly-poisoned system resolver. No-op for
/// the EH site family (already pinned) and for untrusted hosts.
pub async fn ensure_image_host(url: &str) {
    if cooldown::active().is_some() { return; }
    let Some(host) = super::url::url_host(url) else {
        return;
    };
    if super::url::is_eh_host(&host) || !super::url::is_trusted_image_host(&host) {
        return;
    }
    if dns::is_pinned(&host) {
        return;
    }
    let ips = dns::resolve(&host).await;
    if ips.is_empty() {
        return;
    }
    dns::set_image_host_ips(&host, &ips);
    invalidate_client();
}

/// GET binary bytes (used for images / downloads). Mirrors `get_text`: transient
/// network failures (Cloudflare resets, etc.) are retried so a single hiccup
/// doesn't break thumbnails/images.
pub async fn get_bytes(url: &str, referer: Option<&str>) -> EhResult<Vec<u8>> {
    fetch_bytes(url, referer, None).await
}

type Foreground<'a> = &'a (dyn Fn() -> bool + Sync);

pub async fn get_thumbnail(url: &str, visible: Foreground<'_>) -> EhResult<Vec<u8>> {
    fetch_bytes(url, None, Some(visible)).await
}

fn thumbnail_cdn(url: &str) -> bool {
    super::url::url_host(url).is_some_and(|host| host == "ehgt.org" || host.ends_with(".ehgt.org"))
}

async fn fetch_bytes(url: &str, referer: Option<&str>, visible: Option<Foreground<'_>>) -> EhResult<Vec<u8>> {
    retry_transient!(
        max_retries(),
        get_bytes_once(url, referer, visible),
        || {},
        backoff_delay,
    ).await
}

// An expired CDN link is page-local. Explicit restrictions always win.
fn image_download_error(url: &str, error: EhError) -> EhError {
    if matches!(error, EhError::Denied(403))
        && super::url::url_host(url).is_some_and(|host| !super::url::is_eh_host(&host))
    {
        return EhError::Http(403);
    }
    error
}

/// One attempt. Queue pacing is separate from header and read deadlines.
pub(crate) async fn download_image(url: &str, referer: &str, idle: std::time::Duration) -> EhResult<Vec<u8>> {
    use tokio::time::timeout;
    if !super::url::is_allowed_image_url(url) {
        return Err(EhError::Parse("图片地址无效".into()));
    }
    cooldown::interruptible(async {
        timeout(idle, ensure_image_host(url)).await
            .map_err(|_| EhError::Network("域名解析超时".into()))?;
        cooldown::permit().await?;
        // Override the shared client's whole-request timeout for active streams.
        let request = client().await.get(url).headers(build_headers(url, referer))
            .timeout(std::time::Duration::from_secs(3600));
        let mut response = timeout(idle, send_checked(request)).await
            .map_err(|_| EhError::Network("连接超时".into()))?
            .map_err(|e| image_download_error(url, e))?;
        let total=response.content_length().filter(|n|*n>0);
        let mut last=0;
        let reading=READING_PROGRESS.try_with(|_|()).is_ok();
        let mut bytes = Vec::new();
        while let Some(chunk) = timeout(idle, response.chunk()).await
            .map_err(|_| EhError::Network("传输超时".into()))?
            .map_err(|_| EhError::Network("传输中断".into()))? {
            TRANSFERRED.fetch_add(chunk.len() as u64,std::sync::atomic::Ordering::Relaxed);
            bytes.extend_from_slice(&chunk);
            if reading{
                if bytes.len()>64*1024*1024{return Err(EhError::Internal("图片过大".into()))}
                if let Some(size)=total{
                    let pct=(bytes.len() as u64*100/size).min(100) as u8;
                    if pct>=last+4||pct==100{last=pct;READING_PROGRESS.with(|report|report(pct));}
                }
            }
        }
        check_image_response(&bytes)?;
        Ok(bytes)
    }).await
}

async fn get_bytes_once(
    url: &str,
    referer: Option<&str>,
    visible: Option<Foreground<'_>>,
) -> EhResult<Vec<u8>> {
    let headers = build_headers(url, referer.map(str::to_owned).unwrap_or_else(default_referer).as_str());
    let request = client().await.get(url).headers(headers);
    let Some(visible) = visible else {
        return read_checked_image(checked_response(request).await?).await;
    };
    let _slot = thumbnail_slot(url, visible).await?;
    read_checked_image(send_checked(request).await?).await
}

async fn thumbnail_slot(
    url: &str,
    visible: Foreground<'_>,
) -> EhResult<Option<tokio::sync::SemaphorePermit<'static>>> {
    let slot = if thumbnail_cdn(url) {
        Some(cooldown::thumbnail_permit().await?)
    } else {
        cooldown::permit().await?;
        None
    };
    if !visible() {
        return Err(EhError::Internal("后台暂停缩略图加载".into()));
    }
    Ok(slot)
}

async fn read_checked_image(resp: reqwest::Response) -> EhResult<Vec<u8>> {
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| EhError::Network(e.without_url().to_string()))?;
    check_image_response(&bytes)?;
    Ok(bytes.to_vec())
}

/// Like [`get_bytes`] but invokes `on_progress(received, total)` periodically
/// while the body streams in. `total` is the Content-Length when the server
/// provides one, otherwise `0` (callers should treat `total == 0` as "unknown").
/// This mirrors SXJ's reader page progress (`receivedSize / contentLength`).
pub async fn get_bytes_with_progress<F>(
    url: &str,
    referer: Option<&str>,
    mut on_progress: F,
) -> EhResult<Vec<u8>>
where
    F: FnMut(u64, u64),
{
    retry_transient!(
        max_retries(),
        get_bytes_once_with_progress(url, referer, &mut on_progress),
        || {},
        backoff_delay,
    ).await
}

async fn get_bytes_once_with_progress<F>(
    url: &str,
    referer: Option<&str>,
    on_progress: &mut F,
) -> EhResult<Vec<u8>>
where
    F: FnMut(u64, u64),
{
    let headers = build_headers(url, referer.map(str::to_owned).unwrap_or_else(default_referer).as_str());
    let resp = checked_response(client().await
        .get(url)
        .headers(headers)).await?;
    let total = resp.content_length().unwrap_or(0);
    let mut received = 0u64;
    let mut bytes = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| EhError::Network(e.without_url().to_string()))?;
        received += chunk.len() as u64;
        bytes.extend_from_slice(&chunk);
        if total > 0 {
            on_progress(received, total);
        }
    }
    check_image_response(&bytes)?;
    Ok(bytes)
}

/// POST a JSON body (e.g. `api.php` gdata/showpage) to `url` and return text.
pub async fn post_json(url: &str, body: &serde_json::Value) -> EhResult<String> {
    cooldown::interruptible(async {
        let headers = build_headers(url, &default_referer());
        let resp = checked_response(client().await
            .post(url)
            .headers(headers)
            .json(body)).await?;
        let text = resp
            .text()
            .await
            .map_err(|e| EhError::Network(e.without_url().to_string()))?;
        if let Some(err) = EhError::classify(&text) {
            cooldown::observe(&err);
            return Err(err);
        }
        Ok(text)
    }).await
}




#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::MutexGuard;

    #[test]
    fn only_plain_external_image_denial_is_page_local() {
        let cdn = "https://images.example.org/photo";
        assert!(image_download_error(cdn, EhError::Denied(403)).restriction().is_none());
        assert!(image_download_error("https://e-hentai.org/fullimg", EhError::Denied(403)).restriction().is_some());
        for e in [EhError::Banned(None), EhError::Denied(401), EhError::Limited,
                  EhError::BandwidthExceeded, EhError::Validation(String::new())] {
            assert!(image_download_error(cdn, e).restriction().is_some());
        }
        assert!(EhError::classify("A comment has been removed").is_none());
        assert!(matches!(EhError::classify("This gallery has been removed"), Some(EhError::GalleryNotFound)));
    }

    #[test]
    fn only_dedicated_cdn_hosts_get_thumbnail_slots() {
        assert!(thumbnail_cdn("https://ehgt.org/a.jpg"));
        assert!(thumbnail_cdn("https://preview.ehgt.org/a.jpg"));
        assert!(!thumbnail_cdn("https://e-hentai.org/t/a.jpg"));
        assert!(!thumbnail_cdn("https://ehgt.org.example.org/a.jpg"));
        assert!(!thumbnail_cdn("https://other-ehgt.org/a.jpg"));
    }

    #[tokio::test]
    async fn queued_cover_checks_visibility_after_waiting() {
        use std::sync::atomic::AtomicBool;
        let shown = AtomicBool::new(true);
        let visible = || shown.load(Ordering::SeqCst);
        let url = "https://ehgt.org/a.jpg";
        let mut slots = Vec::new();
        for _ in 0..4 {
            slots.push(thumbnail_slot(url, &visible).await.unwrap().unwrap());
        }
        let queued = thumbnail_slot(url, &visible);
        tokio::pin!(queued);
        assert!(tokio::time::timeout(std::time::Duration::from_millis(20), &mut queued).await.is_err());
        shown.store(false, Ordering::SeqCst);
        drop(slots);
        assert!(matches!(queued.await, Err(EhError::Internal(_))));
    }

    static PROXY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    async fn locked_async<F>(f: F) -> F::Output
    where
        F: std::future::Future,
    {
        let _guard: MutexGuard<'_, ()> = PROXY_LOCK.lock().unwrap();
        let _dns = dns::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        f.await
    }

    #[tokio::test]
    async fn build_client_direct_ok() {
        locked_async(async {
            apply_proxy(0, None);
            apply_network(30, true, None);
            assert!(build_client().await.is_ok());
        })
        .await;
    }

    #[tokio::test]
    async fn build_client_with_proxy_ok() {
        locked_async(async {
            apply_proxy(2, Some("127.0.0.1:9999".into()));
            assert!(build_client().await.is_ok());
            apply_proxy(0, None);
        })
        .await;
    }

    #[tokio::test]
    async fn build_client_invalid_proxy_errors() {
        locked_async(async {
            apply_proxy(2, Some("::not a url::".into()));
            assert!(build_client().await.is_err());
            apply_proxy(0, None);
        })
        .await;
    }

    #[tokio::test]
    async fn build_client_socks_ok() {
        locked_async(async {
            apply_proxy(3, Some("127.0.0.1:1080".into()));
            assert!(build_client().await.is_ok());
            apply_proxy(0, None);
        })
        .await;
    }

    /// Regression: the UA string must be the header VALUE under the real
    /// `User-Agent` key, never used as a header NAME (which Cloudflare rejects).
    #[test]
    fn build_headers_sets_real_user_agent() {
        let h = build_headers("https://e-hentai.org", "https://e-hentai.org");
        assert_eq!(
            h.get(reqwest::header::USER_AGENT).and_then(|v| v.to_str().ok()),
            Some(USER_AGENT)
        );
        // The UA string must not appear as a header name.
        assert!(!h.contains_key(USER_AGENT), "UA string must not be a header name");
        // referer/origin present.
        assert_eq!(
            h.get(reqwest::header::REFERER).and_then(|v| v.to_str().ok()),
            Some("https://e-hentai.org")
        );
    }

    #[test]
    fn build_headers_omits_cookies_for_foreign_hosts() {
        let mut settings = crate::settings::Settings::default();
        settings.session_cookies.push(crate::settings::CookiePair {
            name: "test".into(), value: "sample".into(),
        });
        let previous = COOKIE_HEADER.write().unwrap().replace(cookie_header(&settings).unwrap());
        let h = build_headers("https://img.evil.example.com/x.jpg", "https://e-hentai.org");
        // Credentials must never be forwarded to a host outside the EH site family.
        assert!(!h.contains_key(reqwest::header::COOKIE));
        assert!(!h.contains_key(reqwest::header::REFERER));
        assert!(h.contains_key(reqwest::header::USER_AGENT));
        // Reset the shared global so parallel tests are unaffected.
        *COOKIE_HEADER.write().unwrap() = previous;
    }

    #[test]
    fn cookies_preserve_order_and_reject_invalid_values() {
        let mut settings = crate::settings::Settings::default();
        settings.session_cookies.push(crate::settings::CookiePair {
            name: "test".into(), value: "sample".into(),
        });
        let header = cookie_header(&settings).unwrap();
        assert!(header.is_sensitive());
        assert_eq!(header.to_str().unwrap(), format!("test=sample; uconfig={}", settings.config.uconfig()));
        settings.session_cookies[0].value.push('\n');
        assert!(cookie_header(&settings).is_none());
    }
}

#[tokio::test]
async fn retry_budget_counts_only_transient_failures() {
    for (limit, expected) in [(0, 1), (1, 2), (5, 3)] {
        let mut calls = 0;
        let mut resets = 0;
        let result: EhResult<i32> = retry_transient!(limit, async {
            calls += 1;
            if calls < 3 { Err(EhError::Network("test".into())) } else { Ok(42) }
        }, || resets += 1, |_| std::time::Duration::ZERO).await;
        assert_eq!((calls, resets), (expected, expected - 1));
        assert_eq!(result.ok(), (expected == 3).then_some(42));
    }
}

#[tokio::test]
async fn restrictions_and_parse_errors_never_back_off() {
    for code in [401, 403, 429, 509, 0] {
        let result: EhResult<()> = retry_transient!(5, async {
            Err(if code == 0 { EhError::Parse("test".into()) } else { EhError::status(code).unwrap() })
        }, || panic!("unexpected retry"), |_| std::time::Duration::ZERO).await;
        assert!(result.is_err());
    }
}
