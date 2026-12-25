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

struct Gate {
    path: PathBuf,
    state: Mutex<Cooldown>,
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
            path,
            state: Mutex::new(state),
            next: AsyncMutex::new(Instant::now()),
            stop: watch::channel(0).0,
            changed: Box::new(changed),
        }
    }

    fn active(&self) -> Option<Cooldown> {
        let current = *self.state.lock().unwrap();
        (current.until > now()).then_some(current)
    }

    fn block(&self, seconds: Option<u64>) {
        let mut current = self.state.lock().unwrap();
        let until = now().saturating_add(seconds.unwrap_or(UNKNOWN).max(1));
        if current.until >= until {
            return;
        }
        let mut state = Cooldown {
            until,
            estimated: seconds.is_none(),
            save_failed: false,
        };
        let temp = self.path.with_extension("tmp");
        let bytes = serde_json::to_vec(&state).unwrap();
        state.save_failed = std::fs::write(&temp, bytes)
            .and_then(|_| std::fs::rename(&temp, &self.path))
            .is_err();
        *current = state;
        drop(current);
        self.stop.send_replace(until);
        (self.changed)(state);
    }

    // Only the explicit UI command uses this path. All background requests
    // stay blocked until a fresh response contains a valid gallery list.
    async fn recheck(
        &self,
        probe: impl std::future::Future<Output = Result<(u16, String), &'static str>>,
    ) -> Result<(), &'static str> {
        let Some(previous) = self.active() else {
            return Ok(());
        };
        let mut next = self.next.try_lock().map_err(|_| "已有请求正在检查")?;
        tokio::time::sleep_until(*next).await;
        *next = Instant::now() + GAP;
        let (code, body) = probe.await?;
        if let Some(EhError::Banned(duration)) = ban(&body) {
            self.block(duration);
            return Err("当前网络仍受限制");
        }
        if code != 200
            || EhError::classify(&body).is_some()
            || !super::parser::gallery_list::parse(&body)
                .is_ok_and(|list| list.items.iter().any(|g| g.gid > 0 && !g.token.is_empty()))
        {
            return Err("未确认首页正常，保留暂停状态");
        }
        let mut current = self.state.lock().unwrap();
        if current.until != previous.until {
            return Err("限制状态已更新");
        }
        match std::fs::remove_file(&self.path) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("无法清除本地暂停记录"),
        }
        super::client::invalidate_client();
        *current = Cooldown::default();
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

// Stop in-flight reads and backoff sleeps when any request detects a ban.
pub async fn interruptible<T>(op: impl std::future::Future<Output = EhResult<T>>) -> EhResult<T> {
    let Some(gate) = SITE.get() else {
        return op.await;
    };
    let mut signal = gate.stop.subscribe();
    if gate.active().is_some() {
        return Err(EhError::Cooling);
    }
    tokio::select! {
        biased;
        _ = signal.changed() => Err(EhError::Cooling),
        result = op => result,
    }
}

pub fn observe(err: &EhError) {
    if let (Some(gate), EhError::Banned(seconds)) = (SITE.get(), err) {
        gate.block(*seconds);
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
    if lower.contains("var gid") || lower.contains("class=\"glname") {
        return None;
    }
    let text = scraper::Html::parse_fragment(body)
        .root_element()
        .text()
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
}
