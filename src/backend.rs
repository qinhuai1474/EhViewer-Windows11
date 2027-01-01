use super::*;
use ehviewer_native::{
    client::{self, cooldown, data::GalleryInfo, engine, err::EhResult, list_url::ListQuery, url},
    db::{Db, DownloadRow},
    download::{queen::ImageFetcher, DownloadManager},
    events::{Event, Events},
    settings::Settings,
};
use std::{
    fs,
    os::windows::fs::OpenOptionsExt,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::Duration,
};
use tokio::runtime::Runtime;

pub const WAKE: u32 = WM_APP + 10;
pub enum Update {
    Local(u64, std::result::Result<Vec<LocalGallery>, &'static str>),
    Added(u64, bool),
    Bytes(u64, usize),
    Queue(Vec<DownloadRow>),
    Changed,
    Progress(u64, u32, u32),
    Notice(String),
    Cards(u64, Vec<GalleryInfo>, client::data::ListNav),
    Failed(u64, String),
    Titles(u64, Vec<(u64, String)>),
    Cover(u64, usize, Pixels),
    Admin(std::result::Result<admin::Reply, String>, bool),
    Tiles(u64, usize, Pixels),
    Book(u64, viewer::Message),
    History(u64, Vec<u64>),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Resume,
    Pause,
    Label,
    Delete,
    Erase,
}
pub enum Command {
    Refresh,
    Add(GalleryInfo, Option<String>),
    Batch(Action, Vec<u64>, String),

    History(u64, Vec<u64>),
}
#[derive(Default, Clone)]
pub struct Options {
    pub thumb: bool,
    pub nums: [i32; 9],
}
impl Options {
    pub fn from(s: &Settings) -> Self {
        Self {
            thumb: s.download_show_thumb,
            nums: [
                s.download_threads as _,
                s.max_retries as _,
                s.queue_retries as _,
                s.download_interval_secs as _,
                s.download_list_page_size as _,
                s.download_lookahead as _,
                s.download_always_original as _,
                s.download_archive_completed as _,
                s.close_to_tray as _,
            ],
        }
    }
}

#[derive(Clone)]
struct SendUi(usize, mpsc::Sender<Update>);
impl SendUi {
    fn post(&self, u: Update) {
        if self.1.send(u).is_ok() {
            unsafe {
                let _ = PostMessageW(Some(HWND(self.0 as _)), WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
}
pub struct Backend {
    pub snapshot: Box<Settings>,
    pub jobs: tokio::sync::mpsc::UnboundedSender<admin::Job>,
    pub db: Arc<Db>,
    pub prefs: PathBuf,
    slots: Arc<tokio::sync::Semaphore>,
    pub rx: mpsc::Receiver<Update>,
    tx: tokio::sync::mpsc::UnboundedSender<Command>,
    manager: Arc<DownloadManager>,
    pub events: Events,
    pub options: Options,
    pub folder: PathBuf,
    pub demo: bool,
    runtime: Runtime,
    ui: SendUi,
    generation: [Arc<AtomicU64>; 2],
    pub first: [Arc<AtomicU64>; 2],
    cover_batch: Arc<tokio::sync::Semaphore>,
    _lock: fs::File,
}
type Fetch<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = EhResult<T>> + Send + 'a>>;
pub struct LocalTransport;
impl ImageFetcher for LocalTransport {
    fn resolve(&self, i: u32) -> Fetch<'_, String> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            Ok(i.to_string())
        })
    }
    fn fetch(&self, i: u32, _: String, _: Duration) -> Fetch<'_, Vec<u8>> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            let mut data = render::COVERS[i as usize % 12].to_vec();
            data.resize(262144, 0);
            Ok(data)
        })
    }
}

// Publish only a fully checked copy. A racing startup cannot replace a non-empty profile.
fn adopt_profile(roaming: &std::path::Path) -> anyhow::Result<PathBuf> {
    let root = roaming.join("com.ehviewer.windows11.native");
    if root.try_exists()? {
        anyhow::ensure!(root.is_dir(), "配置目录不可用");
        return Ok(root);
    }
    let old = roaming.join("com.ehviewer.windows11");
    let stage = roaming.join(format!(
        "native-migration-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&stage)?;
    let readonly = |p: &std::path::Path| -> std::io::Result<()> {
        let mut perms = fs::metadata(p)?.permissions();
        perms.set_readonly(true);
        fs::set_permissions(p, perms)
    };
    let settings = old.join("settings.json");
    // Deny concurrent writes while capturing both files.
    let handle = if settings.try_exists()? {
        let mut f = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&settings)?;
        let mut raw = String::new();
        std::io::Read::read_to_string(&mut f, &mut raw)?;
        let bak = stage.join("settings.json.pre-native.bak");
        fs::write(&bak, ehviewer_native::dpapi::protect(raw.as_bytes())?)?;
        readonly(&bak)?;
        Settings::decode(&raw, None)?.save(&stage.join("settings.json"))?;
        Some(f)
    } else {
        None
    };
    let src = old.join("ehviewer.db");
    if src.try_exists()? {
        let bak = stage.join("ehviewer.db.pre-native.bak");
        let db =
            rusqlite::Connection::open_with_flags(src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        // SQLite snapshot includes committed WAL pages, unlike a raw file copy.
        db.execute(
            "VACUUM INTO ?1",
            [bak.to_str()
                .ok_or_else(|| anyhow::anyhow!("备份路径无效"))?],
        )?;
        let work = stage.join("queue.db");
        fs::copy(&bak, &work)?;
        readonly(&bak)?;
        let check = rusqlite::Connection::open(&work)?;
        let status: String = check.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        anyhow::ensure!(status == "ok", "旧库校验失败");
        drop(check);
        Db::open(&work)?;
    }
    fs::rename(&stage, &root)?;
    drop(handle);
    Ok(root)
}

impl Backend {
    pub fn open(h: HWND, bench: bool, demo: bool, large: bool) -> anyhow::Result<Self> {
        let demo = demo || bench;
        let root = if bench {
            std::env::temp_dir().join(format!("ehv-native-bench-{}", std::process::id()))
        } else if demo {
            PathBuf::from(
                std::env::var_os("LOCALAPPDATA").ok_or_else(|| anyhow::anyhow!("profile"))?,
            )
            .join("EhViewer-Windows11-Native")
            .join("demo")
        } else {
            let roaming = PathBuf::from(
                std::env::var_os("APPDATA").ok_or_else(|| anyhow::anyhow!("profile"))?,
            );
            adopt_profile(&roaming)?
        };
        if bench {
            fs::create_dir(&root)?
        } else {
            fs::create_dir_all(&root)?
        }
        let lock = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .share_mode(0)
            .open(root.join("instance.lock"))
            .map_err(|e| {
                if e.raw_os_error() == Some(32) {
                    anyhow::anyhow!("profile already open")
                } else {
                    e.into()
                }
            })?;
        let file = root.join("settings.json");
        let mut s = Settings::load(&file)?;
        let folder = if demo {
            s.rename_scan_dir.clear();
            s.tag_translation_file = None;
            root.join("Downloads")
        } else {
            DownloadManager::root_for(&s)
        };
        anyhow::ensure!(folder.is_absolute(), "下载目录无效");
        fs::create_dir_all(&folder)?;
        s.download_dir = Some(folder.to_string_lossy().into());
        admin::load_tags(&s);
        if demo && !file.exists() {
            s.download_interval_secs = 0;
            s.download_archive_completed = false;
        }
        if bench {
            s.download_threads = 5;
            s.download_lookahead = true;
            s.close_to_tray = false;
        }
        let snapshot = admin::snapshot(&s);
        let options = Options::from(&s);
        let dbpath = root.join("queue.db");
        let db = Arc::new(Db::open(&dbpath)?);
        if bench && large {
            let mut conn = rusqlite::Connection::open(&dbpath)?;
            let t = conn.transaction()?;
            {
                let mut q=t.prepare("INSERT INTO downloads(gid,token,title,state,total,complete) VALUES(?1,'aaaaaaaaaa',?2,5,60,15)")?;
                for i in 0..10000 {
                    q.execute(rusqlite::params![
                        8000000 + i,
                        format!("Synthetic gallery {i}")
                    ])?;
                }
            }
            t.execute(
                "UPDATE downloads SET state=3,complete=total WHERE gid=8000000",
                [],
            )?;
            t.commit()?;
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(3)
            .enable_all()
            .build()?;
        let (to, rx) = mpsc::channel();
        let ui = SendUi(h.0 as usize, to);
        let out = ui.clone();
        let pending = Arc::new(AtomicBool::new(false));
        let dirty = pending.clone();
        let events = Events::new(move |e| match e {
            Event::Changed => {
                if !dirty.swap(true, Ordering::AcqRel) {
                    out.post(Update::Changed)
                }
            }
            Event::Bytes(g, n) => out.post(Update::Bytes(g, n)),
            Event::Progress(g, n, t) => out.post(Update::Progress(g, n, t)),
            Event::Notice(m) => out.post(Update::Notice(m)),
        });
        let settings = Arc::new(Mutex::new(s));
        let mut m = DownloadManager::new(db.clone(), settings.clone(), events.clone());
        if demo {
            m = m.with_fetcher(Arc::new(LocalTransport))
        }
        let m = Arc::new(m);
        let (tx, mut commands) = tokio::sync::mpsc::unbounded_channel();
        let out = ui.clone();
        {
            let _entered = runtime.enter();
            let snap = settings.lock().unwrap().clone();
            if !demo {
                engine::apply_settings(&snap);
                client::client::set_max_retries(snap.max_retries);
                client::thumb::set_resolution(snap.thumb_resolution);
                client::dns::set_allow_network_resolve(true);
                let weak = Arc::downgrade(&m);
                let rt = runtime.handle().clone();
                cooldown::init(root.join("site-cooldown.json"), move |_| {
                    if cooldown::active().is_some() {
                        if let Some(m) = weak.upgrade() {
                            rt.spawn(async move {
                                m.pause_restricted("站点暂时限制访问").await;
                            });
                        }
                    }
                });
                cooldown::select_route(snap.site);
            }
            m.clone().start();
        }
        let manager = m.clone();
        let reader_db = db.clone();
        let service = admin::Service {
            m: m.clone(),
            db: db.clone(),
            settings: settings.clone(),
            file: file.clone(),
            demo,
        };
        let (jobs, mut inbox) = tokio::sync::mpsc::unbounded_channel();
        let responses = ui.clone();
        runtime.spawn(async move {
            while let Some(job) = inbox.recv().await {
                let reset = matches!(
                    &job,
                    admin::Job::Import(..)
                        | admin::Job::Set(
                            "site"
                                | "cookies"
                                | "login_patch"
                                | "ipb_member_id"
                                | "ipb_pass_hash"
                                | "igneous"
                                | "clear_login"
                                | "download_index_enabled",
                            _
                        )
                        | admin::Job::Index(_)
                );
                let res = service.run(job).await;
                responses.post(Update::Admin(res, reset))
            }
        });
        runtime.spawn(async move {
            while let Some(c) = commands.recv().await {
                let adding = if let Command::Add(g, None) = &c {
                    Some(g.gid)
                } else {
                    None
                };
                let result: std::result::Result<(), String> = async {
                    match c {
                        Command::Refresh => {
                            pending.store(false, Ordering::Release);
                            out.post(Update::Queue(m.list_downloads()?));
                        }
                        Command::History(g, ids) => {
                            out.post(Update::History(
                                g,
                                db.history_hits(ids).map_err(|_| "索引查询失败")?,
                            ));
                        }
                        Command::Add(mut g, language) => {
                            if !demo && g.pages == 0 && g.gid != 0 && !g.token.is_empty() {
                                let site = settings.lock().unwrap().site;
                                match engine::get_gallery_detail(site, g.gid, &g.token, 0).await {
                                    Ok(d) => {
                                        g.pages = d.pages;
                                        g.artist = d.artist;
                                        g.circle = d.circle;
                                    }
                                    Err(e) => {
                                        if let Some(reason) = e.restriction() {
                                            m.pause_restricted(reason).await;
                                            return Err(reason.into());
                                        }
                                        return Err("获取页数失败".into());
                                    }
                                }
                            }
                            if g.gid == 0 || g.pages == 0 || g.token.is_empty() {
                                return Err("无法确定画廊页数".into());
                            }
                            let site = settings.lock().unwrap().site;
                            let u = url::gallery_detail_url(site, g.gid, &g.token, 0, false);
                            m.start_download(
                                g.gid,
                                g.token,
                                g.title,
                                String::new(),
                                g.artist,
                                language.unwrap_or_default(),
                                g.circle,
                                g.pages,
                                u,
                                g.thumb.unwrap_or_default(),
                            )
                            .await?;
                            out.post(Update::Notice("已加入下载队列".into()));
                        }
                        Command::Batch(act, ids, label) => {
                            let mut failures = 0;
                            for gid in ids {
                                let r = match act {
                                    Action::Resume => m.resume_download(gid).await,
                                    Action::Pause => m.stop_download(gid).await,
                                    Action::Label => m.relabel_download(gid, &label).await,
                                    Action::Delete | Action::Erase => {
                                        m.delete_download(gid, act == Action::Erase).await
                                    }
                                };
                                if r.is_err() {
                                    failures += 1
                                }
                            }
                            if failures > 0 {
                                return Err(format!(
                                    "{failures} 项未完成，请检查任务状态或访问限制"
                                ));
                            }
                        }
                    }
                    Ok(())
                }
                .await;
                if let Some(id) = adding {
                    out.post(Update::Added(id, result.is_ok()));
                } else if let Err(e) = result {
                    out.post(Update::Notice(if e.contains('\\') || e.contains("://") {
                        "任务操作失败".into()
                    } else {
                        e
                    }))
                }
            }
        });
        let this = Self {
            snapshot,
            jobs,
            db: reader_db,
            prefs: root.join("reader.json"),
            slots: Arc::new(tokio::sync::Semaphore::new(3)),
            manager,
            rx,
            tx,
            events,
            options,
            folder,
            demo,
            runtime,
            ui,
            generation: [Arc::new(0.into()), Arc::new(1.into())],
            first: Default::default(),
            cover_batch: Arc::new(tokio::sync::Semaphore::new(1)),
            _lock: lock,
        };
        this.send(Command::Refresh);
        Ok(this)
    }
    pub fn send(&self, c: Command) {
        let _ = self.tx.send(c);
    }
    pub fn invalidate_lists(&self) {
        for epoch in &self.generation {
            epoch.fetch_add(2, Ordering::Relaxed);
        }
    }
    pub fn browse(
        &self,
        filters: search::Filters,
        japanese: bool,
        hot: bool,
        query: String,
        cursor: Option<String>,
    ) -> u64 {
        let epoch = self.generation[hot as usize].clone();
        // Even generations identify home requests, odd generations popular requests.
        let gen = epoch.fetch_add(2, Ordering::Relaxed) + 2;
        let first = self.first[hot as usize].clone();
        first.store(0, Ordering::Relaxed);
        let gate = self.cover_batch.clone();
        let manager = self.manager.clone();

        let ui = self.ui.clone();
        let ev = self.events.clone();
        self.runtime.spawn(async move {
            let site = client::client::site();
            let list = if let Some((gid, tok)) = gallery_link(&query, site) {
                engine::get_gallery_detail(site, gid, &tok, 0)
                    .await
                    .map(|d| {
                        (
                            vec![GalleryInfo {
                                gid,
                                token: tok,
                                title: d.title,
                                title_jpn: d.title_jpn,
                                thumb: d.thumb,
                                category: d.category,
                                artist: d.artist,
                                circle: d.circle,
                                rating: d.rating,
                                uploader: d.uploader,
                                pages: d.pages,
                                posted: d.posted,
                                ..Default::default()
                            }],
                            Default::default(),
                        )
                    })
            } else {
                let u = search::cursor(
                    {
                        ListQuery {
                            site,
                            mode: if hot { 3 } else { 0 },
                            keyword: (!hot && !query.trim().is_empty()).then_some(query),
                            category: filters.category,
                            advance: if hot { -1 } else { 3 | filters.flags },
                            min_rating: filters.rating,
                            page_from: if filters.from == 0 { -1 } else { filters.from },
                            page_to: if filters.to == 0 { -1 } else { filters.to },
                            ..Default::default()
                        }
                        .build()
                    },
                    cursor,
                )
                .unwrap_or_default();
                if !u.starts_with("https://") || !url::is_allowed_url(&u) {
                    ui.post(Update::Failed(gen, "无效的翻页地址".into()));
                    return;
                }
                engine::get_gallery_list(&u).await.map(|r| (r.items, r.nav))
            };
            if epoch.load(Ordering::Relaxed) != gen {
                return;
            }
            let (items, nav) = match list {
                Ok(r) => r,
                Err(e) => {
                    if let Some(reason) = e.restriction() {
                        manager.pause_restricted(reason).await;
                        ev.notice(reason)
                    }
                    ui.post(Update::Failed(
                        gen,
                        "加载失败，请检查网络或访问限制，按 F5 重试".into(),
                    ));
                    return;
                }
            };
            let mut thumbs: Vec<_> = items
                .iter()
                .enumerate()
                .filter_map(|(i, g)| Some((i, g.thumb.clone()?)))
                .collect();
            let mut missing: Vec<_> = if japanese {
                items
                    .iter()
                    .filter(|g| g.title_jpn.as_deref().unwrap_or("").is_empty())
                    .cloned()
                    .collect()
            } else {
                vec![]
            };
            ui.post(Update::Cards(gen, items, nav));
            if !missing.is_empty() {
                let ui = ui.clone();
                let epoch = epoch.clone();
                let ev = ev.clone();
                tokio::spawn(async move {
                    for batch in missing.chunks_mut(25) {
                        if ev.hidden()
                            || epoch.load(Ordering::Relaxed) != gen
                            || engine::fill_japanese_titles(site, batch).await.is_err()
                        {
                            break;
                        }
                        ui.post(Update::Titles(
                            gen,
                            batch
                                .iter_mut()
                                .filter_map(|g| Some((g.gid, g.title_jpn.take()?)))
                                .collect(),
                        ));
                    }
                });
            }
            use futures_util::{stream, StreamExt};
            while !thumbs.is_empty() && epoch.load(Ordering::Relaxed) == gen {
                if ev.hidden() {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    continue;
                }
                let Ok(_permit) = gate.acquire().await else {
                    break;
                };
                let start = first.load(Ordering::Relaxed) as usize;
                stream::iter(cover_batch(&mut thumbs, start))
                    .for_each_concurrent(4, |(index, u)| {
                        let ui = ui.clone();
                        let ev = ev.clone();
                        let epoch = epoch.clone();
                        async move {
                            while ev.hidden() && epoch.load(Ordering::Relaxed) == gen {
                                tokio::time::sleep(Duration::from_millis(500)).await;
                            }
                            let visible = || !ev.hidden() && epoch.load(Ordering::Relaxed) == gen;
                            if !visible() || !url::is_allowed_image_url(&u) {
                                return;
                            }
                            if let Ok(data) = client::client::get_thumbnail(&u, &visible).await {
                                if visible() && data.len() <= 4 * 1024 * 1024 {
                                    if let Ok(Some(px)) = tokio::task::spawn_blocking(move || {
                                        render::pixels(&data, 640)
                                    })
                                    .await
                                    {
                                        if visible() {
                                            ui.post(Update::Cover(gen, index, px));
                                        }
                                    }
                                }
                            }
                        }
                    })
                    .await;
            }
        });
        gen
    }
}

pub(super) fn gallery_link(text: &str, site: u8) -> Option<(u64, String)> {
    let parsed = ::url::Url::parse(text.trim()).ok()?;
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || parsed.scheme() != "https"
        || parsed.host_str() != Some(url::domain(site).as_str())
    {
        return None;
    }
    if !parsed.path().starts_with("/g/")
        || parsed.path().trim_end_matches('/').split('/').count() != 4
    {
        return None;
    }
    let (id, token) = client::parser::gallery_list::parse_detail_url(&format!(
        "{}/",
        parsed.path().trim_end_matches('/')
    ))?;
    (id > 0 && token.len() <= 64 && token.bytes().all(|c| c.is_ascii_alphanumeric()))
        .then_some((id, token))
}

#[path = "reading.rs"]
mod reading;
pub(crate) use reading::{local_files, LocalGallery};
impl Backend {
    pub fn tiles(
        &self,
        epoch: u64,
        rows: Vec<(usize, ehviewer_native::split::Source, u32)>,
        queue: Vec<(u64, String)>,
    ) -> tokio::task::JoinHandle<()> {
        let root = self.folder.clone();
        let ui = self.ui.clone();
        let db = self.db.clone();
        let demo = self.demo;
        let ev = self.events.clone();
        self.runtime.spawn(async move {
            for (i, s, n) in rows {
                let path = root.clone();
                if let Ok(Some(px)) = tokio::task::spawn_blocking(move || {
                    let data = ehviewer_native::split::thumbnail(&path, &s, n).ok()?;
                    render::pixels(&data, 380)
                })
                .await
                {
                    ui.post(Update::Tiles(epoch, i, px))
                }
            }
            for (i, (gid, url)) in queue.into_iter().enumerate() {
                let path = db
                    .get_download(gid)
                    .ok()
                    .flatten()
                    .map(|r| PathBuf::from(r.dir))
                    .filter(|p| {
                        p.canonicalize()
                            .is_ok_and(|d| root.canonicalize().is_ok_and(|r| d.starts_with(r)))
                    });
                let mut bytes = path
                    .and_then(|d| render::bytes(0, Some(&d)))
                    .map(|b| b.into_owned());
                if bytes.is_none()
                    && !demo
                    && !url.is_empty()
                    && client::url::is_allowed_image_url(&url)
                {
                    bytes = client::client::get_thumbnail(&url, &|| !ev.hidden())
                        .await
                        .ok()
                }
                if let Some(data) = bytes {
                    if let Ok(Some(px)) =
                        tokio::task::spawn_blocking(move || render::pixels(&data, 128)).await
                    {
                        ui.post(Update::Tiles(epoch, i, px))
                    }
                }
            }
        })
    }
}

#[test]
fn legacy_snapshot_is_independent_and_repeatable() {
    let dir = std::env::temp_dir().join(format!(
        "native-adopt-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let old = dir.join("com.ehviewer.windows11");
    fs::create_dir_all(&old).unwrap();
    let mut s = Settings::default();
    s.favorite_authors = vec!["Example Artist".into()];
    s.rename_filter_terms = vec!["example".into()];
    s.download_dir = Some(dir.join("books").to_string_lossy().into());
    admin::modify(
        &mut s,
        "cookies",
        serde_json::json!("ipb_member_id=123; ipb_pass_hash=synthetic"),
    )
    .unwrap();
    let file = old.join("settings.json");
    s.save(&file).unwrap();
    let mut raw: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    raw["proxy_url"] = serde_json::json!("http://example.invalid:8000");
    let original = serde_json::to_vec(&raw).unwrap();
    fs::write(&file, &original).unwrap();
    let source = old.join("ehviewer.db");
    Db::open(&source).unwrap();
    let c = rusqlite::Connection::open(&source).unwrap();
    c.execute_batch("DROP TABLE reader_orientation; PRAGMA journal_mode=WAL;
        INSERT INTO downloads(gid,token,title,state,total,complete) VALUES(12,'sample','Book',5,9,3);
        INSERT INTO reading_progress(gid,page) VALUES(12,2);
        INSERT INTO downloaded_history VALUES(33,'Old','label/book',12,NULL,0);").unwrap();
    let root = adopt_profile(&dir).unwrap();
    assert_eq!(fs::read(file).unwrap(), original);
    let backup = root.join("settings.json.pre-native.bak");
    assert!(backup.metadata().unwrap().permissions().readonly());
    assert_eq!(
        ehviewer_native::dpapi::unprotect(&fs::read(&backup).unwrap()).unwrap(),
        original
    );
    let dbbak = root.join("ehviewer.db.pre-native.bak");
    assert!(dbbak.metadata().unwrap().permissions().readonly());
    let loaded = Settings::load(&root.join("settings.json")).unwrap();
    assert_eq!(loaded.favorite_authors, s.favorite_authors);
    assert_eq!(loaded.rename_filter_terms, s.rename_filter_terms);
    assert_eq!(loaded.download_dir, s.download_dir);
    assert_eq!(loaded.session_cookies[1].value, "synthetic");
    assert_eq!(
        loaded.proxy_url.as_deref(),
        Some("http://example.invalid:8000")
    );
    assert!(!fs::read_to_string(root.join("settings.json"))
        .unwrap()
        .contains("example.invalid"));
    let db = Db::open(&root.join("queue.db")).unwrap();
    assert_eq!(db.get_download(12).unwrap().unwrap().complete, 3);
    assert_eq!(db.get_reading_progress(12).unwrap(), 2);
    assert_eq!(db.history_hits(vec![33]).unwrap(), [33]);
    db.set_orientation(12, 0, 1, true).unwrap();
    drop(db);
    let again = adopt_profile(&dir).unwrap();
    assert_eq!(
        Db::open(&again.join("queue.db"))
            .unwrap()
            .orientations(12)
            .unwrap()[&0],
        (1, true)
    );
    assert!(c.prepare("SELECT * FROM reader_orientation").is_err());
    drop(c);
    for f in [backup, dbbak] {
        let mut perm = fs::metadata(&f).unwrap().permissions();
        perm.set_readonly(false);
        fs::set_permissions(f, perm).unwrap();
    }
    fs::remove_dir_all(dir).unwrap();
}

fn cover_batch<T>(pending: &mut Vec<(usize, T)>, first: usize) -> std::vec::Drain<'_, (usize, T)> {
    pending.sort_by_key(|(i, _)| (*i < first, *i));
    pending.drain(..pending.len().min(4))
}
#[test]
fn batches_follow_scroll_without_missing_covers() {
    let mut pending: Vec<_> = (0..10).map(|i| (i, ())).collect();
    for (first, expected) in [
        (0, vec![0, 1, 2, 3]),
        (7, vec![7, 8, 9, 4]),
        (0, vec![5, 6]),
    ] {
        assert_eq!(
            cover_batch(&mut pending, first)
                .map(|x| x.0)
                .collect::<Vec<_>>(),
            expected
        );
    }
    assert!(pending.is_empty());
}
