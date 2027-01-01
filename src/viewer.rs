use super::*;
use ehviewer_native::{
    client::{
        client,
        data::{GalleryComment, GalleryDetail, GalleryInfo, PreviewItem, TagGroup},
    },
    download::queen::NetworkImageFetcher,
};
use std::{cell::Cell, collections::HashMap, sync::Arc};
use tokio::task::JoinHandle;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Return,
    Read,
    Previews,
    Download,
    Title,
    TitleText,
    Retry,
    Page(usize),
    Turn(i32),
    Dir(u8),
    Zoom(u8),
    Scale,
    Again(usize),
    Bar,
}
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Prefs {
    pub jp: bool,
    pub direction: u8,
    pub zoom: u8,
    pub scale: u32,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            jp: false,
            direction: 0,
            zoom: 1,
            scale: 100,
        }
    }
}
impl Prefs {
    pub fn apply_settings(&mut self, s: &ehviewer_native::settings::Settings) {
        self.jp = s.config.gallery_title == ehviewer_native::client::config::GALLERY_TITLE_JAPANESE;
        self.direction = match s.reading_direction.as_str() {
            "rtl" => 1,
            "vertical" => 2,
            _ => 0,
        };
        self.zoom = [
            "original",
            "fit_width",
            "fit_height",
            "fit_screen",
            "custom",
        ]
        .iter()
        .position(|k| *k == s.zoom_mode)
        .unwrap_or(1) as u8;
    }

    pub fn load(path: &Path) -> Self {
        let mut v: Self = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        v.direction = v.direction.min(2);
        v.zoom = v.zoom.min(4);
        v.scale = v.scale.clamp(20, 500);
        v
    }
}
pub struct Source {
    pub files: Option<Vec<PathBuf>>,
    pub path: Option<PathBuf>,
    pub gid: u64,
    pub token: String,
    pub demo: bool,
    pub net: Arc<dyn ehviewer_native::download::queen::ImageFetcher>,
    pub preview: tokio::sync::Mutex<(usize, usize, Vec<PreviewItem>)>,
}
pub type Crop = Option<[f32; 4]>;
pub enum Message {
    PreviewSize(usize),
    Cover(Pixels),
    Percent(usize, u8),
    Detail(Box<GalleryDetail>),
    Error(&'static str),
    Image(usize, std::result::Result<Pixels, &'static str>),
    Thumb(usize, Pixels, Crop),
    Sprite(Pixels, Vec<(usize, Crop)>),
    Done,
}
#[derive(Default)]
pub struct Session {
    pub book: Option<Book>,
    pub serial: u64,
    pub menu: u8,
    pub fading: Option<std::time::Instant>,
    pub hidden: bool,
    pub px: f32,
    pub py: f32,
    pub pan: Option<(f32, f32, f32, f32)>,
    pub dragged: bool,
    pub rot: HashMap<usize, (i32, bool)>,
    pub saved: Option<usize>,
    pub scale_drag: bool,
    pub last_tap: Option<(std::time::Instant, i32)>,
    pub title_sel: Option<(usize, usize)>,
    pub title_drag: bool,
}
pub struct Book {
    pub cover: Option<Pixels>,
    pub pct: HashMap<usize, u8>,
    pub g: GalleryInfo,
    pub index: Option<usize>,
    pub src: Arc<Source>,
    pub meta: Option<GalleryDetail>,
    pub error: Option<&'static str>,
    pub detail_task: Option<JoinHandle<()>>,
    pub previews: Option<usize>,
    pub per: usize,
    pub preview_y: f32,
    pub preview_max: std::cell::Cell<f32>,
    pub offset: f32,
    pub extent: Cell<f32>,
    pub resume: usize,
    pub batch: Option<JoinHandle<()>>,
    pub jobs: HashMap<usize, JoinHandle<()>>,
    pub sizes: HashMap<usize, (u32, u32)>,
    pub failed: HashMap<usize, &'static str>,
    pub pending: Vec<(usize, Pixels)>,
    pub tiles: HashMap<usize, (usize, Crop)>,
    pub drawn: Cell<usize>,
    pub wait: bool,
}
fn vertical_ahead(drawn: usize, requested: u32, mb: u32) -> usize {
    // Reserve room for the previous and current decoded pages. Visible pages always win.
    let visible = drawn.clamp(1, 5) - 1;
    let budget = (mb as usize / 18).saturating_sub(2);
    (visible + requested.min(20) as usize).min(budget.max(visible))
}
#[test]
fn vertical_window() {
    assert_eq!(vertical_ahead(1, 20, 100), 3);
    assert_eq!(vertical_ahead(5, 0, 1), 4);
    assert_eq!(vertical_ahead(1, 20, 1024), 20);
}
impl Book {
    pub fn release(&mut self) {
        for (_, t) in self.jobs.drain() {
            t.abort()
        }
        if let Some(t) = self.batch.take() {
            t.abort()
        }
        self.pct.clear();
        self.tiles.clear();
        self.pending.clear();
        self.sizes.clear();
        self.failed.clear();
        self.drawn.set(0);
        self.wait = false;
    }
}
impl Drop for Book {
    fn drop(&mut self) {
        self.release();
        if let Some(t) = self.detail_task.take() {
            t.abort()
        }
    }
}
pub fn title<'a>(normal: &'a str, jp: Option<&'a str>, show: bool) -> &'a str {
    jp.filter(|s| show && !s.trim().is_empty())
        .unwrap_or(normal)
}
fn demo_detail(g: &GalleryInfo) -> GalleryDetail {
    GalleryDetail {
        gid: g.gid,
        title: g.title.clone(),
        title_jpn: Some(format!("風景写真集　{:02}", g.gid % 100)),
        category: g.category.clone(),
        artist: g.uploader.clone(),
        circle: "Studio North".into(),
        uploader: "Gallery Demo".into(),
        posted: g.posted.clone(),
        language: "中文".into(),
        pages: g.pages,
        size: format!("{:.1} MiB", g.pages as f32 / 4.),
        rating: g.rating,
        rating_count: 26,
        favorite_count: 128,
        tags: vec![
            TagGroup {
                name: "artist".into(),
                tags: vec![g.uploader.clone()],
            },
            TagGroup {
                name: "other".into(),
                tags: vec!["风景".into(), "摄影".into(), "自然".into()],
            },
        ],
        comments: vec![GalleryComment {
            user: "North".into(),
            time: "2026-01-21".into(),
            score: 6,
            comment: "最喜欢清晨那组，远处的山还藏在雾里。".into(),
            ..Default::default()
        }],
        ..Default::default()
    }
}
impl App {
    pub(super) fn open_gallery(&mut self, g: GalleryInfo, index: Option<usize>) {
        self.open_book(g, index, None)
    }
    pub(super) fn open_local(&mut self, dir: &Path) {
        match backend::local_files(dir) {
            Ok(files) => {
                let g = GalleryInfo {
                    title: dir
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    pages: files.len() as u32,
                    ..Default::default()
                };
                self.open_book(g, None, Some(files));
                self.v.jump(0);
            }
            Err(e) => self.v.alert = e.into(),
        }
    }
    fn open_book(&mut self, mut g: GalleryInfo, index: Option<usize>, files: Option<Vec<PathBuf>>) {
        let local = files.is_some();
        let b = self.backend.as_ref().unwrap();
        let path = if local {
            None
        } else {
            b.directory(g.gid)
                .or_else(|| if b.demo { self.samples.clone() } else { None })
        };
        if !local && b.demo && self.samples.is_some() {
            g.pages = COUNT as u32
        }
        let src = Arc::new(Source {
            files,
            gid: g.gid,
            token: g.token.clone(),
            path,
            demo: b.demo,
            net: Arc::new(NetworkImageFetcher::new(
                client::site(),
                g.gid,
                g.token.clone(),
                false,
            )),
            preview: Default::default(),
        });
        let v = &mut self.v;
        v.q.notice.clear();
        v.total = g.pages.max(1) as usize;
        let resume = if local || v.panel.s.reading_start_position == "first" {
            0
        } else {
            b.db.get_reading_progress(g.gid).unwrap_or(0) as usize
        };
        let serial = v.session.serial + 1;
        let meta = (b.demo && !local).then(|| demo_detail(&g));
        if let Some(d) = &meta {
            g.artist = d.artist.clone();
            g.circle = d.circle.clone();
            g.title_jpn = d.title_jpn.clone()
        }
        let detail_task = (!b.demo && !local).then(|| {
            b.details(
                serial,
                g.clone(),
                index.is_none_or(|i| !v.list.covers.contains_key(&i)),
            )
        });
        v.session = Session {
            rot: if local {
                HashMap::new()
            } else {
                b.db.orientations(g.gid).unwrap_or_default()
            },
            serial,
            book: Some(Book {
                cover: None,
                pct: Default::default(),
                g,
                index,
                src,
                meta,
                error: None,
                detail_task,
                previews: None,
                per: 20,
                preview_y: 0.,
                preview_max: Default::default(),
                offset: 0.,
                extent: Cell::new(0.),
                resume,
                batch: None,
                jobs: Default::default(),
                sizes: Default::default(),
                failed: Default::default(),
                pending: vec![],
                tiles: Default::default(),
                drawn: Cell::new(0),
                wait: false,
            }),
            ..Default::default()
        };
        if let Some(p) = &mut self.rt {
            p.clear_reader()
        }
    }
    pub(super) fn persist(&mut self) {
        let v = &mut self.v;
        if let (Some(b), Some(i), Some(book)) = (&self.backend, v.reader, &mut v.session.book) {
            if book.src.files.is_none()
                && v.session.saved != Some(i)
                && b.db.save_reading_progress(book.g.gid, i as u32).is_ok()
            {
                book.resume = i;
                v.session.saved = Some(i)
            }
        }
    }
    pub(super) fn close_scene(&mut self) {
        self.persist();
        let v = &mut self.v;
        v.reader = None;
        v.session = Session {
            serial: v.session.serial + 1,
            ..Default::default()
        };
        if let Some(p) = &mut self.rt {
            p.clear_reader()
        }
    }
    pub(super) fn scene(&mut self, a: Act) {
        use Act::*;
        self.persist();
        let b = self.backend.as_ref().unwrap();
        let v = &mut self.v;
        let Some(book) = v.session.book.as_mut() else {
            return;
        };
        v.session.menu = 0;
        v.session.last_tap = None;
        if book.src.files.is_none() && matches!(a, Read | Page(_) | Previews | Again(_)) {
            if let Some(path) = b.directory(book.g.gid) {
                if let Some(s) = Arc::get_mut(&mut book.src) {
                    s.path = Some(path)
                }
            }
        }
        match a {
            Return if book.src.files.is_some() => {
                self.close_scene();
                return;
            }
            Return => {
                if v.reader.is_some() {
                    v.reader = None;
                    book.previews = None;
                    v.session.hidden = false;
                    v.session.saved = None;
                } else if book.previews.is_some() {
                    book.previews = None
                } else {
                    self.close_scene();
                    return;
                }
            }
            Read => {
                let i = book.resume;
                v.jump(i)
            }
            Page(i) => v.jump(i),
            Previews => {
                book.preview_y = 0.;
                book.previews = Some(0)
            }
            Turn(d) => {
                if let Some(start) = book.previews {
                    book.preview_y = 0.;
                    book.previews = Some(
                        start
                            .saturating_add_signed((d as isize).saturating_mul(book.per as isize))
                            .min((v.total - 1) / book.per * book.per),
                    )
                }
            }
            Retry if book.previews.is_some() => {}
            Retry => {
                book.error = None;
                book.detail_task =
                    Some(b.details(v.session.serial, book.g.clone(), book.index.is_none()));
                return;
            }
            Title => {
                v.prefs.jp = !v.prefs.jp;
                if let Some(i) = book.index {
                    if let Some(g) = v.list.items.get_mut(i) {
                        g.title_jpn = book.g.title_jpn.clone()
                    }
                }
            }
            Download => {
                b.send(backend::Command::Add(
                    book.g.clone(),
                    Some(
                        book.meta
                            .as_ref()
                            .map(|d| {
                                d.tags
                                    .iter()
                                    .find(|t| {
                                        t.name
                                            .trim_end_matches(':')
                                            .eq_ignore_ascii_case("language")
                                    })
                                    .and_then(|g| g.tags.first())
                                    .unwrap_or(&d.language)
                                    .clone()
                            })
                            .unwrap_or_default(),
                    ),
                ));
                v.q.notice = "正在加入下载队列…".into();
                return;
            }
            Dir(n) => {
                v.prefs.direction = n;
                v.rtl = n == 1;
                v.session.py = 0.;
                v.session.px = 0.
            }
            Zoom(n) => {
                v.prefs.zoom = n;
                v.session.px = 0.;
                v.session.py = 0.
            }
            Scale => {
                v.session.scale_drag = true;
                return;
            }
            Again(i) => {
                book.failed.remove(&i);
                return;
            }
            Bar => {
                v.session.fading = None;
                v.session.hidden = !v.session.hidden;
                return;
            }
            TitleText => return,
        }
        if matches!(a, Title | Dir(_) | Zoom(_)) {
            self.save_prefs();
            return;
        }
        self.reset_images();
    }
    pub(super) fn save_prefs(&self) {
        if let Some(b) = &self.backend {
            if let Ok(bytes) = serde_json::to_vec(&self.v.prefs) {
                let _ = std::fs::write(&b.prefs, bytes);
            }
        }
    }
    pub(super) fn reset_images(&mut self) {
        if let Some(book) = &mut self.v.session.book {
            book.release();
            self.v.session.serial += 1;
            if book.meta.is_none() && book.error.is_none() {
                if let Some(task) = book.detail_task.take() {
                    task.abort()
                }
                if self.v.reader.is_none() {
                    book.detail_task = Some(self.backend.as_ref().unwrap().details(
                        self.v.session.serial,
                        book.g.clone(),
                        book.index.is_none(),
                    ))
                }
            }
        }
        if let Some(p) = &mut self.rt {
            p.clear_reader()
        }
    }
}
impl View {
    pub fn jump(&mut self, i: usize) {
        self.reader = Some(i.min(self.total.saturating_sub(1)));
        self.session.px = 0.;
        self.session.py = 0.;
        self.session.menu = 0;
        self.session.last_tap = None
    }
    pub fn arrive(&mut self, serial: u64, msg: Message) {
        if self.session.serial != serial {
            return;
        }
        let Some(book) = &mut self.session.book else {
            return;
        };
        match msg {
            Message::Percent(i, p) => {
                if book.jobs.contains_key(&i) {
                    book.pct.insert(i, p);
                }
            }
            Message::Cover(data) => book.cover = Some(data),
            Message::Error(e) => book.error = Some(e),
            Message::Detail(d) => {
                let g = &mut book.g;
                if d.pages > 0 {
                    g.pages = d.pages
                }
                self.total = g.pages.max(1) as usize;
                g.title = d.title.clone();
                g.title_jpn = d.title_jpn.clone();
                if !d.artist.is_empty() {
                    g.artist = d.artist.clone()
                }
                if !d.circle.is_empty() {
                    g.circle = d.circle.clone()
                }
                if let Some(row) = book.index.and_then(|i| self.list.items.get_mut(i)) {
                    if row.gid == g.gid {
                        row.title_jpn = g.title_jpn.clone()
                    }
                }
                book.meta = Some(*d);
            }
            Message::Image(i, result) => {
                book.pct.remove(&i);
                if book.jobs.remove(&i).is_none() || self.reader.is_none() {
                    return;
                }
                match result {
                    Ok(px) => {
                        book.sizes.insert(i, px.native);
                        book.pending.push((i, px))
                    }
                    Err(e) => {
                        book.failed.insert(i, e);
                    }
                }
            }
            Message::Thumb(i, p, c) => {
                book.sizes.insert(i, p.native);
                book.tiles.insert(i, (i, c));
                book.pending.push((i, p))
            }
            Message::Sprite(p, items) => {
                if let Some(&(key, _)) = items.first() {
                    book.sizes.insert(key, p.native);
                    for (i, c) in items {
                        book.tiles.insert(i, (key, c));
                    }
                    book.pending.push((key, p))
                }
            }
            Message::PreviewSize(per) => {
                if per > 0 && book.per != per && book.previews.is_some() {
                    book.release();
                    book.per = per;
                    book.previews = Some(0);
                    book.preview_y = 0.;
                }
            }
            Message::Done => book.wait = false,
        }
    }
    pub fn prepare(&mut self, p: &mut Painter, b: &backend::Backend, dpi: u32) {
        let Some(book) = &mut self.session.book else {
            return;
        };
        for (i, px) in book.pending.drain(..) {
            if !p.install(BitmapKey::Page(i), px) {
                book.failed.insert(i, "渲染失败");
            }
        }
        let id = self.session.serial;
        if let Some(i) = self.reader {
            let vertical = self.prefs.direction == 2;
            let ahead = if vertical {
                vertical_ahead(
                    book.drawn.get(),
                    self.panel.s.reading_vertical_preload,
                    self.panel.s.image_cache_size_mb,
                )
            } else {
                1
            };
            let keep = |n: usize| n >= i.saturating_sub(1) && n <= i + ahead;
            book.pct.retain(|&k, _| keep(k));
            p.retain_pages(keep);
            book.sizes.retain(|&k, _| keep(k));
            book.failed.retain(|&k, _| keep(k));
            book.jobs.retain(|&k, t| {
                if keep(k) {
                    true
                } else {
                    t.abort();
                    false
                }
            });
            let limit = if !book.src.demo || matches!(self.prefs.zoom, 0 | 4) {
                4096
            } else {
                ((self.w.max(self.h) * dpi as f32 / 96.).ceil() as u32).min(4096)
            };
            for n in (i..(i + ahead + 1).min(self.total)).chain(i.checked_sub(1)) {
                if !p.ready(BitmapKey::Page(n))
                    && !book.failed.contains_key(&n)
                    && !book.jobs.contains_key(&n)
                {
                    if n != i && !book.src.demo && !p.ready(BitmapKey::Page(i)) {
                        continue;
                    }
                    book.jobs.insert(n, b.page(id, book.src.clone(), n, limit));
                }
            }
        } else if let Some(start) = book.previews {
            if book.batch.is_none() {
                book.wait = true;
                book.batch = Some(b.previews(
                    id,
                    book.src.clone(),
                    start,
                    (start + book.per).min(self.total),
                ))
            }
        }
    }
}
