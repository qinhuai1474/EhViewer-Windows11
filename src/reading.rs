use super::*;
use ehviewer_native::client::data::PreviewItem;
use std::collections::HashMap;
use tokio::task::{spawn_blocking, JoinHandle};
use viewer::{Message, Source};
pub(crate) struct LocalGallery {
    pub title: String,
    pub dir: PathBuf,
    pub pages: usize,
    pub cover: PathBuf,
}
fn galleries(root: &Path) -> std::result::Result<Vec<LocalGallery>, &'static str> {
    let mut list = Vec::new();
    let mut add = |dir: PathBuf| {
        if let Ok(files) = local_files(&dir) {
            list.push(LocalGallery {
                title: dir
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                dir,
                pages: files.len(),
                cover: files.into_iter().next().unwrap(),
            });
        }
    };
    for entry in std::fs::read_dir(root)
        .map_err(|_| "无法读取目录，请选择其他目录")?
        .flatten()
    {
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            add(entry.path())
        }
    }
    add(root.to_owned());
    list.sort_by(|a, b| {
        natural(&a.title.to_lowercase(), &b.title.to_lowercase())
            .then_with(|| a.title.cmp(&b.title))
    });
    Ok(list)
}
impl Backend {
    pub fn scan_local(&self, id: u64, root: PathBuf) {
        let ui = self.ui.clone();
        self.runtime
            .spawn_blocking(move || ui.post(Update::Local(id, galleries(&root))));
    }
    pub fn local_covers(&self, epoch: u64, paths: Vec<PathBuf>) -> JoinHandle<()> {
        let ui = self.ui.clone();
        self.runtime.spawn(async move {
            for (i, path) in paths.into_iter().enumerate() {
                if let Ok(Some(px)) = spawn_blocking(move || local_pixels(path, 128)).await {
                    ui.post(Update::Tiles(epoch, i, px))
                }
            }
        })
    }

    pub fn directory(&self, gid: u64) -> Option<PathBuf> {
        let path = PathBuf::from(self.db.get_download(gid).ok()??.dir);
        if !path.is_absolute() {
            return None;
        }
        let path = path.canonicalize().ok()?;
        let root = self.folder.canonicalize().ok()?;
        (path != root && path.starts_with(&root) && path.is_dir()).then_some(path)
    }
    pub fn details(&self, id: u64, g: GalleryInfo, need_cover: bool) -> JoinHandle<()> {
        let ui = self.ui.clone();
        let m = self.manager.clone();
        self.runtime.spawn(async move {
            let mut thumb = None;
            let msg = match engine::get_gallery_detail(client::client::site(), g.gid, &g.token, 0)
                .await
            {
                Ok(d) => {
                    thumb = d.thumb.clone();
                    Message::Detail(Box::new(d))
                }
                Err(e) => {
                    if let Some(r) = e.restriction() {
                        m.pause_restricted(r).await
                    }
                    Message::Error(e.restriction().unwrap_or("加载详情失败"))
                }
            };
            ui.post(Update::Book(id, msg));
            if need_cover {
                if let Some(url) = thumb {
                    if let Ok(bytes) = client::client::get_thumbnail(&url, &|| true).await {
                        if bytes.len() <= 4 * 1024 * 1024 {
                            if let Ok(Some(px)) =
                                tokio::task::spawn_blocking(move || render::pixels(&bytes, 640))
                                    .await
                            {
                                ui.post(Update::Book(id, Message::Cover(px)))
                            }
                        }
                    }
                }
            }
        })
    }
    pub fn page(&self, id: u64, s: Arc<Source>, index: usize, limit: u32) -> JoinHandle<()> {
        let slots = self.slots.clone();
        let ui = self.ui.clone();
        let m = self.manager.clone();
        self.runtime.spawn(async move {
            let Ok(_slot) = slots.acquire().await else {
                return;
            };
            let mut px = local(s.clone(), index, limit).await;
            let mut reason = "本页加载失败";
            if px.is_none() && !s.demo && s.files.is_none() {
                let i = index as u32;
                let fetch = async {
                    let url = s.net.resolve(i).await?;
                    let out = ui.clone();
                    client::client::READING_PROGRESS
                        .scope(
                            Box::new(move |pct| {
                                out.post(Update::Book(id, Message::Percent(index, pct)))
                            }),
                            s.net.fetch(i, url, Duration::from_secs(45)),
                        )
                        .await
                };
                match tokio::time::timeout(Duration::from_secs(90), fetch).await {
                    Ok(Ok(bytes)) => {
                        px = spawn_blocking(move || render::page_pixels(&bytes, limit))
                            .await
                            .ok()
                            .flatten();
                        if px.is_some() {
                            s.net.saved(i)
                        } else {
                            s.net.retry(i)
                        }
                    }
                    Ok(Err(e)) => {
                        s.net.retry(i);
                        if let Some(r) = e.restriction() {
                            m.pause_restricted(r).await;
                            reason = r
                        }
                    }
                    Err(_) => {
                        s.net.retry(i);
                        reason = "图片加载超时"
                    }
                }
            }
            ui.post(Update::Book(id, Message::Image(index, px.ok_or(reason))))
        })
    }
    pub fn previews(&self, id: u64, s: Arc<Source>, start: usize, end: usize) -> JoinHandle<()> {
        let ui = self.ui.clone();
        let m = self.manager.clone();
        let events = self.events.clone();
        self.runtime.spawn(async move {
            let mut missing = Vec::new();
            for i in start..end {
                if let Some(px) = local(s.clone(), i, 360).await {
                    ui.post(Update::Book(id, Message::Thumb(i, px, None)))
                } else {
                    missing.push(i)
                }
            }
            if !s.demo && s.files.is_none() && !missing.is_empty() {
                if start == 0 {
                    match preview(&s, 0).await {
                        Ok(_) => {
                            let per = s.preview.lock().await.0;
                            if per > 0 && per != end && per != 20 {
                                ui.post(Update::Book(id, Message::PreviewSize(per)));
                                return;
                            }
                        }
                        Err(e) => {
                            if let Some(reason) = e.restriction() {
                                m.pause_restricted(reason).await;
                            }
                            ui.post(Update::Book(id, Message::Done));
                            return;
                        }
                    }
                }
                let mut groups: HashMap<String, Vec<PreviewItem>> = HashMap::new();
                for i in missing {
                    match preview(&s, i).await {
                        Ok(Some(p)) => groups.entry(p.image_url.clone()).or_default().push(p),
                        Err(e) if e.restriction().is_some() => {
                            m.pause_restricted(e.restriction().unwrap()).await;
                            break;
                        }
                        _ => {}
                    }
                }
                use futures_util::{stream, StreamExt};
                stream::iter(groups)
                    .for_each_concurrent(3, |(url, items)| {
                        let ui = ui.clone();
                        let events = events.clone();
                        async move {
                            if let Ok(data) =
                                client::client::get_thumbnail(&url, &|| !events.hidden()).await
                            {
                                let _ = spawn_blocking(move || {
                                    if let Some(px) = render::pixels(&data, 4096) {
                                        let (w, h) = (px.native.0 as f32, px.native.1 as f32);
                                        let mut tiles = Vec::new();
                                        for p in items {
                                            let crop = match (p.clip_width, p.clip_height) {
                                                (Some(a), Some(b)) if a > 0 && b > 0 => Some([
                                                    p.x_offset.unwrap_or(0).max(0) as f32 / w,
                                                    p.y_offset.unwrap_or(0).max(0) as f32 / h,
                                                    a as f32 / w,
                                                    b as f32 / h,
                                                ]),
                                                _ => None,
                                            };
                                            tiles.push((p.index as usize, crop))
                                        }
                                        ui.post(Update::Book(id, Message::Sprite(px, tiles)))
                                    }
                                })
                                .await;
                            }
                        }
                    })
                    .await;
            }
            ui.post(Update::Book(id, Message::Done))
        })
    }
}
fn local_pixels(path: PathBuf, limit: u32) -> Option<Pixels> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > 32 * 1024 * 1024 {
        return None;
    }
    render::page_pixels(&std::fs::read(path).ok()?, limit)
}
async fn local(s: Arc<Source>, i: usize, limit: u32) -> Option<Pixels> {
    if let Some(files) = &s.files {
        let path = files.get(i)?.clone();
        return spawn_blocking(move || local_pixels(path, limit))
            .await
            .ok()
            .flatten();
    }
    if s.path.is_none() && !s.demo {
        return None;
    }
    spawn_blocking(move || render::page_pixels(&render::bytes(i, s.path.as_deref())?, limit))
        .await
        .ok()
        .flatten()
}
async fn preview(s: &Source, i: usize) -> EhResult<Option<PreviewItem>> {
    let mut cache = s.preview.lock().await;
    let site = client::client::site();
    if cache.0 == 0 {
        let list = engine::get_preview_set(site, s.gid, &s.token, 0).await?;
        cache.0 = list.len();
        cache.1 = 0;
        cache.2 = list;
        if cache.0 == 0 {
            return Ok(None);
        }
    }
    let n = i / cache.0;
    if n != cache.1 {
        cache.2 = engine::get_preview_set(site, s.gid, &s.token, n as u32).await?;
        cache.1 = n
    }
    Ok(cache.2.iter().find(|p| p.index == i as u32).cloned())
}

// Compare complete digit runs without overflowing on long page numbers.
fn natural(mut a: &str, mut b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    while !a.is_empty() && !b.is_empty() {
        let (x, y) = (a.as_bytes()[0], b.as_bytes()[0]);
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let na = a.bytes().take_while(u8::is_ascii_digit).count();
            let nb = b.bytes().take_while(u8::is_ascii_digit).count();
            let (da, db) = (
                a[..na].trim_start_matches('0'),
                b[..nb].trim_start_matches('0'),
            );
            let order = da.len().cmp(&db.len()).then_with(|| da.cmp(db));
            if order != Ordering::Equal {
                return order;
            }
            a = &a[na..];
            b = &b[nb..];
        } else {
            let c = a.chars().next().unwrap();
            let d = b.chars().next().unwrap();
            if c != d {
                return c.cmp(&d);
            }
            a = &a[c.len_utf8()..];
            b = &b[d.len_utf8()..];
        }
    }
    a.len().cmp(&b.len())
}
pub(crate) fn local_files(dir: &Path) -> std::result::Result<Vec<PathBuf>, &'static str> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|_| "无法读取所选文件夹")? {
        let entry = entry.map_err(|_| "无法读取文件夹中的文件")?;
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_file())
            && path.extension().is_some_and(|e| {
                matches!(
                    e.to_string_lossy().to_ascii_lowercase().as_str(),
                    "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp"
                )
            })
        {
            files.push((entry.file_name().to_string_lossy().to_lowercase(), path));
        }
    }
    if files.is_empty() {
        return Err("所选文件夹中没有可阅读的图片");
    }
    files.sort_by(|(a, x), (b, y)| natural(a, b).then_with(|| x.cmp(y)));
    Ok(files.into_iter().map(|(_, path)| path).collect())
}

#[test]
fn gallery_list_is_natural_and_skips_empty_directories() {
    let root = std::env::temp_dir().join(format!("ehv-gallery-list-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    for name in ["vol10", "vol2", "empty"] {
        let dir = root.join(name);
        std::fs::create_dir(&dir).unwrap();
        if name != "empty" {
            for n in ["10.jpg", "2.png"] {
                std::fs::write(dir.join(n), b"test").unwrap();
            }
        }
    }
    let rows = galleries(&root).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].title, "vol2");
    assert_eq!(rows[0].pages, 2);
    assert!(rows[0].cover.ends_with("2.png"));
    assert_eq!(galleries(&rows[0].dir).unwrap().len(), 1);
    std::fs::remove_dir_all(root).unwrap();
}
