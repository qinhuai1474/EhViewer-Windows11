//! Shared site request pacing and persisted, server-directed cooldown.
use super::err::{EhError, EhResult};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{watch, Mutex as AsyncMutex};
use tokio::time::Instant;

static SITE: OnceLock<Gate> = OnceLock::new();
const GAP: Duration = Duration::from_millis(500);
const UNKNOWN: u64 = 15 * 60;

#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub struct Cooldown {
    until: u64,
    estimated: bool,
    #[serde(skip_deserializing, default)]
    save_failed: bool,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

struct ActiveRoute {
    path: PathBuf,
    value: Cooldown,
    revision: u64,
}

tokio::task_local! { static REQUEST_REVISION: u64; }

fn route_id(site: u8, host: &str, proxy: Option<&str>) -> String {
    use sha2::{Digest, Sha256};
    let endpoint = proxy.and_then(|raw| url::Url::parse(raw).ok()).map(|u| {
        format!("{}://{}:{}", u.scheme(), u.host_str().unwrap_or_default(), u.port_or_known_default().unwrap_or(0))
    }).unwrap_or_default();
    format!("{:x}", Sha256::digest(format!("{site}|{host}|{endpoint}")))
}

pub fn select_route(site: u8) {
    if let Some(gate) = SITE.get() {
        let proxy = super::client::proxy_url();
        gate.select(&route_id(site, &super::url::host(site), proxy.as_deref()));
    }
}

struct Gate {
    path: PathBuf,
    state: Mutex<ActiveRoute>,
    next: AsyncMutex<Instant>,
    stop: watch::Sender<u64>,
    changed: Box<dyn Fn(Cooldown) + Send + Sync>,
}

impl Gate {
    fn new(path: PathBuf, changed: impl Fn(Cooldown) + Send + Sync + 'static) -> Self {
        let state = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            path: path.clone(),
            state: Mutex::new(ActiveRoute { path, value: state, revision: 0 }),
            next: AsyncMutex::new(Instant::now()),
            stop: watch::channel(0).0,
            changed: Box::new(changed),
        }
    }

    fn select(&self, key: &str) {
        let path = self.path.with_extension(format!("{key}.json"));
        let mut state = self.state.lock().unwrap();
        if state.path == path { return; }
        // Claim the legacy, unscoped record once, without copying it to other routes.
        if state.path == self.path && self.path.exists() && !path.exists() {
            if std::fs::rename(&self.path, &path).is_err() {
                let mut value = state.value;
                value.save_failed = true;
                drop(state);
                (self.changed)(value);
                return;
            }
        }
        let value = std::fs::read(&path).ok()
            .and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        *state = ActiveRoute { path, value, revision: state.revision + 1 };
        drop(state);
        if value.until > now() { self.stop.send_replace(value.until); }
        (self.changed)(value);
    }

    fn active(&self) -> Option<Cooldown> {
        let current = self.state.lock().unwrap().value;
        (current.until > now()).then_some(current)
    }

    #[cfg(test)]
    fn block(&self, seconds: Option<u64>) {
        self.record(seconds, None, false);
    }

    fn record(&self, seconds: Option<u64>, revision: Option<u64>, verified: bool) -> bool {
        let mut current = self.state.lock().unwrap();
        if revision.is_some_and(|r| r != current.revision) { return false; }
        let until = now().saturating_add(seconds.unwrap_or(UNKNOWN).max(1));
        if current.value.until >= until && !(verified && seconds.is_some()) { return true; }
        let mut value = Cooldown { until, estimated: seconds.is_none(), save_failed: false };
        let temp = current.path.with_extension("tmp");
        let bytes = serde_json::to_vec(&value).unwrap();
        value.save_failed = std::fs::write(&temp, bytes)
            .and_then(|_| std::fs::rename(&temp, &current.path)).is_err();
        current.value = value;
        current.revision += 1;
        drop(current);
        self.stop.send_replace(until);
        (self.changed)(value);
        true
    }

    // Only the explicit UI command uses this path. All background requests
    // stay blocked until a fresh response contains a valid gallery list.
    async fn recheck(
        &self,
        probe: impl std::future::Future<Output = Result<(u16, String), &'static str>>,
    ) -> Result<(), &'static str> {
        let revision = {
            let current = self.state.lock().unwrap();
            if current.value.until <= now() { return Ok(()); }
            current.revision
        };
        let mut next = self.next.try_lock().map_err(|_| "已有请求正在检查")?;
        tokio::time::sleep_until(*next).await;
        *next = Instant::now() + GAP;
        if self.state.lock().unwrap().revision != revision { return Err("网络状态已更新，请重新检查"); }
        let (code, body) = probe.await?;
        if self.state.lock().unwrap().revision != revision { return Err("网络状态已更新，请重新检查"); }
        if let Some(EhError::Banned(duration)) = ban(&body) {
            if !self.record(duration, Some(revision), true) { return Err("网络状态已更新，请重新检查"); }
            return Err("当前站点仍返回临时封禁提示");
        }
        if let Some(error) = EhError::classify(&body).or_else(|| EhError::status(code)) {
            return Err(match error {
                EhError::Validation(_) => "站点要求验证，尚未确认恢复",
                EhError::Denied(_) => "访问被拒绝，尚未确认恢复",
                EhError::Limited => "请求过于频繁，尚未确认恢复",
                EhError::BandwidthExceeded => "流量额度已用尽，尚未确认恢复",
                _ => "首页请求异常，尚未确认恢复",
            });
        }
        if code != 200
            || !super::parser::gallery_list::parse(&body)
                .is_ok_and(|list| list.items.iter().any(|g| g.gid > 0 && !g.token.is_empty()))
        {
            return Err("未确认首页正常，保留暂停状态");
        }
        let mut current = self.state.lock().unwrap();
        if current.revision != revision {
            return Err("限制状态已更新");
        }
        match std::fs::remove_file(&current.path) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("无法清除本地暂停记录"),
        }
        super::client::invalidate_client();
        current.value = Cooldown::default();
        current.revision += 1;
        drop(current);
        (self.changed)(Cooldown::default());
        Ok(())
    }

    async fn permit(&self) -> EhResult<()> {
        let mut signal = self.stop.subscribe();
        if self.active().is_some() {
            return Err(EhError::Cooling);
        }
        tokio::select! {
            biased;
            _ = signal.changed() => Err(EhError::Cooling),
            result = async {
                let mut next = self.next.lock().await;
                tokio::time::sleep_until(*next).await;
                if self.active().is_some() { return Err(EhError::Cooling); }
                *next = Instant::now() + GAP;
                Ok(())
            } => result,
        }
    }
}

pub fn init(path: PathBuf, changed: impl Fn(Cooldown) + Send + Sync + 'static) {
    SITE.get_or_init(|| Gate::new(path, changed));
}

pub fn countdown() -> Option<String> {
 let state=active()?;
 Some(countdown_text(state.until.saturating_sub(now()),state.estimated))
}
fn countdown_text(secs:u64,estimate:bool)->String{
 format!("站点暂时限制访问 · {}{:02}:{:02}:{:02} · 下载需手动恢复",if estimate{"约 "}else{""},secs/3600,secs/60%60,secs%60)
}
#[test]
fn countdown_labels(){
 assert!(countdown_text(14040,false).contains("03:54:00"));
 assert!(countdown_text(62,true).contains("约 00:01:02"));
}
pub fn active() -> Option<Cooldown> {
    SITE.get().and_then(Gate::active)
}

pub async fn recheck() -> Result<(), &'static str> {
    let gate = SITE.get().ok_or("网络状态尚未初始化")?;
    gate.recheck(super::client::check_current_home()).await
}

pub async fn permit() -> EhResult<()> {
    if let Some(gate) = SITE.get() {
        gate.permit().await?;
    }
    Ok(())
}

// Only gallery thumbnails on the dedicated CDN use these slots. Hold a slot
// through the body read and pace starts even when responses are very fast.
const THUMBNAILS: usize = 4;
struct ThumbnailPool {
    slots: tokio::sync::Semaphore,
    starts: AsyncMutex<[Instant; THUMBNAILS]>,
}

impl ThumbnailPool {
    fn new() -> Self {
        Self {
            slots: tokio::sync::Semaphore::new(THUMBNAILS),
            starts: AsyncMutex::new([Instant::now(); THUMBNAILS]),
        }
    }

    async fn acquire(&self) -> tokio::sync::SemaphorePermit<'_> {
        let permit = self.slots.acquire().await.expect("thumbnail pool never closed");
        let mut starts = self.starts.lock().await;
        tokio::time::sleep_until(starts[0]).await;
        starts.rotate_left(1);
        starts[THUMBNAILS - 1] = Instant::now() + GAP;
        permit
    }
}

pub(super) async fn thumbnail_permit() -> EhResult<tokio::sync::SemaphorePermit<'static>> {
    static POOL: OnceLock<ThumbnailPool> = OnceLock::new();
    let slot = POOL.get_or_init(ThumbnailPool::new).acquire().await;
    if active().is_some() {
        return Err(EhError::Cooling);
    }
    Ok(slot)
}

// Stop in-flight reads and backoff sleeps when any request detects a ban.
pub async fn interruptible<T>(op: impl std::future::Future<Output = EhResult<T>>) -> EhResult<T> {
    let Some(gate) = SITE.get() else {
        return op.await;
    };
    let mut signal = gate.stop.subscribe();
    let revision = gate.state.lock().unwrap().revision;
    if gate.active().is_some() {
        return Err(EhError::Cooling);
    }
    tokio::select! {
        biased;
        _ = signal.changed() => Err(EhError::Cooling),
        result = REQUEST_REVISION.scope(revision, op) => result,
    }
}

pub fn observe(err: &EhError) {
    if let (Some(gate), EhError::Banned(seconds)) = (SITE.get(), err) {
        gate.record(*seconds, REQUEST_REVISION.try_with(|v| *v).ok(), false);
    }
}

pub fn ban(body: &str) -> Option<EhError> {
    if body.len() > 65536 {
        return None;
    }
    let lower = body.to_ascii_lowercase();
    if !lower.contains("banned") {
        return None;
    }
    if lower.contains("var gid") || lower.contains("class=\"glname") || lower.contains("/g/") {
        return None;
    }
    let html = scraper::Html::parse_fragment(body);
    let text = html.root_element().descendants()
        .filter(|node| node.value().is_text())
        .filter(|node| !node.ancestors().any(|a| a.value().as_element()
            .is_some_and(|e| matches!(e.name(), "script" | "style" | "blockquote" | "pre" | "code"))))
        .filter_map(|node| node.value().as_text().map(|text| text.as_ref()))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    if !["this ip address", "your ip address", "your ip", "this ip"]
        .iter()
        .any(|prefix| text.contains(&format!("{prefix} has been temporarily banned")))
    {
        return None;
    }
    let Some((_, rest)) = text.split_once("ban expires in ") else {
        return Some(EhError::Banned(None));
    };
    static UNITS: OnceLock<regex::Regex> = OnceLock::new();
    let re = UNITS.get_or_init(|| {
        regex::Regex::new(r"(\d{1,7})\s*(days?|hours?|minutes?|seconds?)\b").unwrap()
    });
    let seconds = re
        .captures_iter(rest.split(['.', '!', '\n']).next().unwrap_or_default())
        .map(|m| {
            let n = m[1].parse::<u64>().unwrap_or_default();
            n * match &m[2][..1] {
                "d" => 86400,
                "h" => 3600,
                "m" => 60,
                _ => 1,
            }
        })
        .sum::<u64>();
    Some(EhError::Banned((seconds > 0).then_some(seconds)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn actual_ban_and_variants() {
        for (msg, expected) in [
            ("This IP address has been temporarily banned due to an excessive request rate. The ban expires in 3 hours and 54 minutes",Some(14040)),
            ("YOUR IP has been temporarily banned. The ban expires in <b>1 hour</b> and 1 minute",Some(3660)),
            ("Your IP address has been temporarily banned", None),
            ("This IP address has been temporarily banned. The ban expires in 1 day, 2 hours and 5 seconds.",Some(93605)),
        ] {
            assert!(matches!(EhError::classify(msg),Some(EhError::Banned(value)) if value==expected));
        }
        assert!(
            EhError::classify("var gid = 1; This IP address has been temporarily banned").is_none()
        );
    }

    #[tokio::test]
    async fn recheck_requires_a_valid_list_and_clears_persisted_pause() {
        let path = std::env::temp_dir().join(format!("ehv-recheck-{}.json", std::process::id()));
        let gate = Gate::new(path.clone(), |_| {});
        gate.block(Some(120));
        let list = r#"<table><tr><td class="glname"><a href="/g/123456/abcdef1234/">sample</a></td></tr></table>"#;
        for result in [
            Err("offline"),
            Ok((403, list.into())),
            Ok((200, "login".into())),
            Ok((
                200,
                "This IP address has been temporarily banned. The ban expires in 2 hours".into(),
            )),
        ] {
            assert!(gate.recheck(async { result }).await.is_err());
            assert!(gate.permit().await.is_err());
            assert!(path.exists());
        }
        assert!(gate.active().unwrap().until > now() + 7000);
        gate.recheck(async { Ok((200, list.into())) })
            .await
            .unwrap();
        assert!(gate.permit().await.is_ok());
        assert!(!path.exists());
        assert!(Gate::new(path, |_| {}).active().is_none());
    }

    #[tokio::test]
    async fn pacing_cancellation_and_restart() {
        let dir = std::env::temp_dir().join(format!("ehv-gate-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("cooldown.json");
        let gate = Gate::new(path.clone(), |_| {});
        let start = Instant::now();
        let (a, b) = tokio::join!(gate.permit(), gate.permit());
        assert!(a.is_ok() && b.is_ok() && start.elapsed() >= GAP);
        let (blocked, _) = tokio::join!(gate.permit(), async {
            tokio::task::yield_now().await;
            gate.block(Some(14040))
        });
        assert!(matches!(blocked, Err(EhError::Cooling)));
        let expiry = gate.active().unwrap().until;
        gate.block(Some(10));
        let restarted = Gate::new(path.clone(), |_| {});
        assert_eq!(restarted.active().unwrap().until, expiry);
        assert!(restarted.permit().await.is_err());
        std::fs::write(&path, br#"{"until":1,"estimated":false}"#).unwrap();
        assert!(Gate::new(path.clone(), |_| {}).permit().await.is_ok());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[tokio::test]
    async fn four_thumbnails_overlap_and_the_fifth_waits_for_a_free_slot() {
        let pool = ThumbnailPool::new();
        let start = Instant::now();
        let permits = tokio::time::timeout(GAP, async {
            tokio::join!(pool.acquire(), pool.acquire(), pool.acquire(), pool.acquire())
        }).await.expect("four thumbnails should start together");
        assert!(tokio::time::timeout(Duration::from_millis(20), pool.acquire()).await.is_err());
        drop(permits);
        let _next = pool.acquire().await;
        assert!(start.elapsed() >= GAP);
    }

    #[test]
    fn diagnostic_quotes_and_gallery_text_are_not_bans() {
        for tag in ["script","style","blockquote","pre","code"] {
            assert!(ban(&format!("<{tag}>Your IP has been temporarily banned</{tag}>")).is_none());
        }
        assert!(ban("<a href='/g/123/abc/'>Your IP has been temporarily banned</a>").is_none());
    }

    #[tokio::test]
    async fn scoped_recheck_replaces_only_the_current_deadline() {
        let dir = std::env::temp_dir().join(format!("ehv-scope-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("site.json");
        let gate = Gate::new(path.clone(), |_| {});
        let key = route_id(0,"test",Some("http://user:secret@proxy.invalid:8080"));
        assert_eq!(key,route_id(0,"test",Some("http://proxy.invalid:8080")));
        assert_ne!(key,route_id(1,"test",Some("http://proxy.invalid:8080")));
        gate.block(Some(7200));
        gate.select(&key);
        let old = gate.state.lock().unwrap().revision;
        gate.select("direct");
        assert!(gate.active().is_none());
        assert!(!gate.record(Some(1200),Some(old),false));
        gate.block(Some(600));
        gate.select(&key);
        assert!(gate.active().unwrap().until > now()+7100);
        let response = "Your IP has been temporarily banned. The ban expires in 2 minutes";
        assert!(gate.recheck(async { Ok((200,response.into())) }).await.is_err());
        assert!(gate.active().unwrap().until <= now()+120);
        let restarted = Gate::new(path, |_| {});
        restarted.select(&key);
        assert_eq!(restarted.active().unwrap().until,gate.active().unwrap().until);
        let list = r#"<table><tr><td class="glname"><a href="/g/123456/abcdef1234/">sample</a></td></tr></table>"#;
        gate.recheck(async { Ok((200,list.into())) }).await.unwrap();
        assert!(gate.active().is_none());
        gate.select("direct");
        assert!(gate.active().unwrap().until > now()+590);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn stale_recheck_cannot_clear_another_route() {
        let path = std::env::temp_dir().join(format!("ehv-stale-{}.json", std::process::id()));
        let gate = Gate::new(path.clone(), |_| {});
        gate.select("first");
        gate.block(Some(3600));
        let result=gate.recheck(async {
            gate.select("next");
            gate.block(Some(3600));
            Ok((200,"Your IP has been temporarily banned. The ban expires in 1 minute".into()))
        }).await;
        assert!(result.is_err());
        assert!(gate.active().unwrap().until > now()+3500);
        for key in ["first","next"] { std::fs::remove_file(path.with_extension(format!("{key}.json"))).unwrap(); }
    }

    #[tokio::test]
    async fn validation_and_network_errors_preserve_known_expiry() {
        let path = std::env::temp_dir().join(format!("ehv-validation-{}.json", std::process::id()));
        let gate = Gate::new(path.clone(), |_| {});
        gate.block(Some(7200));
        let until = gate.active().unwrap().until;
        for (result, message) in [
            (Ok((200, "Just a moment...".into())), "验证"),
            (Ok((403, String::new())), "拒绝"),
            (Ok((429, String::new())), "频繁"),
            (Err("连接失败"), "连接失败"),
        ] {
            assert!(gate.recheck(async { result }).await.unwrap_err().contains(message));
            assert_eq!(gate.active().unwrap().until, until);
        }
        std::fs::remove_file(path).unwrap();
    }
}
