use super::*;
use ehviewer_native::{
    self as corelib,
    client::{client, cooldown, diag, engine, tags, thumb, url},
    db::Db,
    download::{naming::RenameReport, DownloadManager},
    settings::{CookiePair, Settings},
    split::{self, Source, Volume},
};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    sync::{Arc, Mutex},
};
type R<T> = std::result::Result<T, String>;
pub enum Job {
    Set(&'static str, Value),
    Verify,
    Diag,
    Check,
    Index(&'static str),
    Rename(Option<Vec<usize>>),
    List(bool),
    Split(Source, Vec<Volume>, bool),
    Merge(Vec<Source>, String),
    Export(bool),
    Inspect(PathBuf),
    Import(PathBuf, usize, Vec<u8>),
}
pub enum Reply {
    Saved(Box<Settings>, String),
    Note(String),
    Report(Vec<(String, String)>),
    Renames(RenameReport),
    Sources(bool, Vec<Source>),
    Done(String),
    Output(String, PathBuf),
    Confirm(PathBuf, usize, Vec<u8>, String),
}
pub fn snapshot(s: &Settings) -> Box<Settings> {
    let mut copy = s.clone();
    for c in &mut copy.session_cookies {
        c.value.clear()
    }
    copy.proxy_url = copy.proxy_url.map(|_| String::new());
    Box::new(copy)
}
pub fn activate(s: &Settings, demo: bool) {
    if !demo {
        engine::apply_settings(s);
        client::set_max_retries(s.max_retries);
        thumb::set_resolution(s.thumb_resolution);
    }
    tags::set_enabled(s.tag_translation_enabled);
}
pub fn load_tags(s: &Settings) {
    if let Some(path) = &s.tag_translation_file {
        if let Ok(data) = fs::read(path) {
            if let Ok(db) = tags::TagDb::load_file(&data) {
                tags::install(db)
            }
        }
    }
    tags::set_enabled(s.tag_translation_enabled)
}
fn cookie(s: &mut Settings, key: &str, text: &str) -> R<()> {
    let raw = text.trim();
    if raw.len() > 4096
        || raw.starts_with("dpapi:")
        || !raw.bytes().all(|c| c.is_ascii_graphic() && c != b';')
        || key == "ipb_member_id" && !raw.bytes().all(|c| c.is_ascii_digit())
    {
        return Err("Cookie 格式无效".into());
    }
    s.session_cookies.retain(|c| c.name != key);
    if !raw.is_empty() {
        s.session_cookies.push(CookiePair {
            name: key.into(),
            value: raw.into(),
        })
    }
    Ok(())
}
pub fn modify(s: &mut Settings, key: &str, value: Value) -> R<()> {
    let text = value.as_str().unwrap_or("").trim();
    match key {
        "login_patch" => {
            let mut updated = s.clone();
            for (key, val) in value.as_object().ok_or("输入无效")? {
                let name = match key.as_str() {
                    "ipb_member_id" => "ipb_member_id",
                    "ipb_pass_hash" => "ipb_pass_hash",
                    "igneous" => "igneous",
                    _ => return Err("无效字段".into()),
                };
                cookie(&mut updated, name, val.as_str().ok_or("输入无效")?)?;
            }
            s.session_cookies = updated.session_cookies;
            return Ok(());
        }
        "clear_login" => {
            s.session_cookies.clear();
            return Ok(());
        }
        "ipb_member_id" | "ipb_pass_hash" | "igneous" => return cookie(s, key, text),
        "cookies" => {
            let mut fresh = s.clone();
            fresh.session_cookies.clear();
            for part in text.trim_start_matches("Cookie:").split(';') {
                if let Some((name, v)) = part.trim().split_once('=') {
                    if matches!(name, "ipb_member_id" | "ipb_pass_hash" | "igneous") {
                        cookie(&mut fresh, name, v)?
                    }
                }
            }
            if !["ipb_member_id", "ipb_pass_hash"]
                .iter()
                .all(|k| fresh.session_cookies.iter().any(|c| c.name == *k))
            {
                return Err("需要会员 ID 和登录凭据".into());
            }
            s.session_cookies = fresh.session_cookies;
            return Ok(());
        }
        "proxy_url" if !text.is_empty() => {
            let raw = if text.contains("://") {
                text.to_owned()
            } else {
                format!("http://{text}")
            };
            if !::url::Url::parse(&raw).is_ok_and(|u| {
                matches!(u.scheme(), "http" | "https" | "socks5" | "socks5h")
                    && u.host_str().is_some()
                    && u.port_or_known_default().is_some()
            }) {
                return Err("代理地址格式无效".into());
            }
        }
        "rename_scan_dir" if !text.is_empty() => {
            let p = Path::new(text);
            if !p.is_absolute() || p.parent().is_none() || !p.is_dir() {
                return Err("请输入有效文件夹，不能选择磁盘根目录".into());
            }
        }
        "download_threads" if !matches!(value.as_u64(), Some(1..=10)) => {
            return Err("线程范围 1–10".into())
        }
        "max_retries" | "queue_retries" if !matches!(value.as_u64(), Some(0..=50)) => {
            return Err("重试次数范围 0–50".into())
        }
        "download_list_page_size" if !matches!(value.as_u64(), Some(1..=100)) => {
            return Err("每页条数范围 1–100".into())
        }
        "timeout_secs" if !matches!(value.as_u64(), Some(1..=3600)) => {
            return Err("超时范围 1–3600 秒".into())
        }
        "image_cache_size_mb" if !matches!(value.as_u64(), Some(1..=2048)) => {
            return Err("缓存范围 1–2048 MiB".into())
        }
        "download_interval_secs" if !matches!(value.as_u64(), Some(0..=86400)) => {
            return Err("下载间隔应在一天内".into())
        }
        "reading_vertical_preload" if !matches!(value.as_u64(), Some(0..=20)) => {
            return Err("预载范围 0–20".into())
        }
        "custom_host"
            if !text.is_empty()
                && (text.contains(['/', ':', '@']) || ::url::Host::parse(text).is_err()) =>
        {
            return Err("请仅填写主机名".into())
        }
        _ => {}
    }
    corelib::set_setting_field(s, key, &value)?;
    if key == "favorite_authors" {
        s.favorite_authors.sort_by_key(|s| s.to_lowercase())
    }
    Ok(())
}
pub struct Service {
    pub m: Arc<DownloadManager>,
    pub db: Arc<Db>,
    pub settings: Arc<Mutex<Settings>>,
    pub file: PathBuf,
    pub demo: bool,
}
impl Service {
    fn current(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }
    pub async fn run(&self, job: Job) -> R<Reply> {
        use Job::*;
        let mut s = self.current();
        let root = PathBuf::from(s.download_dir.as_ref().unwrap());
        let m = self.m.clone();
        let db = self.db.clone();
        match job {
            Set("download_dir" | "rename_scan_dir" | "tag_translation_file", _)
            | Inspect(_)
            | Import(..)
                if self.demo =>
            {
                Err("演示模式仅使用独立目录，不导入外部数据".into())
            }
            Set(k, v) => {
                let mut next = v;
                if k == "download_dir" {
                    let input = next.as_str().unwrap_or_default();
                    let p = if input.is_empty() {
                        corelib::download::DownloadManager::root_for(&Settings::default())
                    } else {
                        PathBuf::from(input)
                    };
                    if !p.is_absolute() {
                        return Err("请选择绝对路径".into());
                    }
                    if !p.exists() {
                        fs::create_dir(&p).map_err(|_| "无法创建独立目录")?
                    }
                    if !p
                        .symlink_metadata()
                        .is_ok_and(|m| m.is_dir() && !m.is_symlink())
                    {
                        return Err("目录不可用".into());
                    }
                    next = json!(p);
                }
                if k == "tag_translation_file" {
                    let path = PathBuf::from(next.as_str().unwrap_or_default());
                    let raw = read_limited(&path)?;
                    let parsed = tags::TagDb::load_file(&raw).map_err(|_| "标签库格式错误")?;
                    if parsed.is_empty() {
                        return Err("标签库为空".into());
                    }
                    let file = self.file.with_file_name("tags.bin");
                    fs::write(&file, raw).map_err(|_| "标签库保存失败")?;
                    tags::install(parsed);
                    next = json!(file)
                }
                modify(&mut s, k, next)?;
                let save = || {
                    s.save(&self.file)
                        .map_err(|_| "保存失败，原配置保留".to_string())?;
                    *self.settings.lock().unwrap() = s.clone();
                    Ok(())
                };
                if k == "download_dir" {
                    m.while_idle(|| {
                        if !m.list_downloads()?.is_empty() {
                            return Err("队列非空时不能更换下载目录".into());
                        }
                        save()
                    })?;
                } else {
                    save()?
                }
                if matches!(
                    k,
                    "site"
                        | "cookies"
                        | "login_patch"
                        | "ipb_member_id"
                        | "ipb_pass_hash"
                        | "igneous"
                        | "clear_login"
                        | "proxy_type"
                        | "proxy_url"
                        | "timeout_secs"
                        | "hosts_override"
                        | "doh_url"
                        | "custom_host"
                        | "use_builtin_hosts"
                        | "image_host_allowlist"
                        | "thumb_resolution"
                        | "max_retries"
                        | "tag_translation_enabled"
                ) {
                    activate(&s, self.demo)
                }
                if matches!(k, "download_dir" | "download_index_enabled") {
                    m.refresh_index(true)
                }
                let mut note = "已保存";
                if k == "download_archive_completed"
                    && s.download_archive_completed
                    && m.archive_completed_defaults().await.is_err()
                {
                    note = "设置已保存，部分目录未归档"
                }
                Ok(Reply::Saved(snapshot(&s), note.into()))
            }
            Verify | Check | Diag if self.demo => Ok(Reply::Note("离线模式不发送网络请求".into())),
            Verify => {
                let page = client::get_text(&url::home_url(s.site), None)
                    .await
                    .map_err(|e| e.restriction().unwrap_or("无法连接站点"))?;
                let login = page.contains("act=Login&CODE=03")
                    || page.contains("Log Out")
                    || page.contains("Logout")
                    || page.contains("Sign Out");
                let list = corelib::client::parser::gallery_list::parse(&page).is_ok();
                Ok(Reply::Note(
                    if login {
                        "已识别登录状态"
                    } else if list {
                        "站点可达，未确认登录状态"
                    } else {
                        "未识别画廊列表"
                    }
                    .into(),
                ))
            }
            Check => {
                cooldown::recheck().await.map_err(|_| "站点检查未通过")?;
                Ok(Reply::Note("连接正常，请手动继续下载".into()))
            }
            Diag => {
                let d = diag::run().await;
                let mut rows = vec![(
                    "站点首页".into(),
                    if d.ok { "正常" } else { "未通过" }.into(),
                )];
                for step in d.steps {
                    if !step.label.starts_with("TCP ") {
                        rows.push((step.label, step.status))
                    }
                }
                Ok(Reply::Report(rows))
            }
            Rename(ids) => {
                let preview = ids.is_none();
                let r = m.rename_dirs(preview, ids).await?;
                if preview {
                    Ok(Reply::Renames(r))
                } else {
                    Ok(Reply::Done(format!(
                        "已重命名 {}，跳过 {}，失败 {}",
                        r.renamed, r.skipped, r.failed
                    )))
                }
            }
            job => {
                let file = self.file.clone();
                let settings = self.settings.clone();
                let result = tokio::task::spawn_blocking(move || match job {
                    Index(a) => {
                        let (n, size) = m.manage_index(a)?;
                        Ok(Reply::Note(format!("索引 {n} 项 · {size} 字节")))
                    }
                    List(merge) => Ok(Reply::Sources(merge, split::sources(&root, &db, merge)?)),
                    Split(src, parts, keep) => {
                        let result =
                            m.while_idle(|| split::run(&db, &root, &src, &parts, !keep))?;
                        Ok(Reply::Output(result.message, PathBuf::from(result.output)))
                    }
                    Merge(rows, name) => {
                        m.while_idle(|| split::combine(&root, &db, &rows, &name))?;
                        Ok(Reply::Output(
                            "已合并，原目录已保留".into(),
                            root.join(&rows[0].label).join(name),
                        ))
                    }
                    Export(full) => export(&file, &s, &db, full),
                    Inspect(p) => {
                        let bytes = read_limited(&p)?;
                        let bundle = parse_bundle(&bytes, &s)?;
                        let count = m.list_downloads()?.len();
                        let msg = bundle.preview(count);
                        Ok(Reply::Confirm(p, count, bytes, msg))
                    }
                    Import(path, n, bytes) => m.while_idle(|| {
                        if read_limited(&path)? != bytes {
                            return Err("备份已变化，请重新选择".into());
                        }
                        let bundle = parse_bundle(&bytes, &s)?;
                        let updated = bundle.restore(&db, &file, &s, Some(n))?;
                        *settings.lock().unwrap() = updated.clone();
                        Ok(Reply::Saved(
                            snapshot(&updated),
                            "已导入，请手动继续下载".into(),
                        ))
                    }),
                    _ => Err("未知操作".into()),
                })
                .await
                .map_err(|_| "操作中断")??;
                if matches!(result, Reply::Saved(..)) {
                    let next = self.current();
                    activate(&next, self.demo);
                    load_tags(&next);
                    self.m.refresh_index(false)
                }
                Ok(result)
            }
        }
    }
}
fn read_limited(path: &Path) -> R<Vec<u8>> {
    if !path.is_absolute()
        || !path
            .symlink_metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 128 * 1024 * 1024)
    {
        return Err("请选择有效文件（上限 128 MiB）".into());
    }
    fs::read(path).map_err(|_| "读取失败".into())
}
fn export(path: &Path, s: &Settings, db: &Db, full: bool) -> R<Reply> {
    let mut updated = s.clone();
    let file = path.with_file_name("reader.json");
    if file.exists() {
        let prefs = viewer::Prefs::load(&file);
        corelib::set_setting_field(&mut updated, "show_japanese_title", &json!(prefs.jp))?;
        updated.reading_direction =
            ["ltr", "rtl", "vertical"][prefs.direction.min(2) as usize].into();
        updated.zoom_mode = [
            "original",
            "fit_width",
            "fit_height",
            "fit_screen",
            "custom",
        ][prefs.zoom.min(4) as usize]
            .into();
    }
    let s = &updated;
    let mut payload = json!({"version":2,"contains_sensitive_data":full,"settings":corelib::settings_for_export(s,full),"downloads":[],"reading_progress":[]});
    if full {
        let rows = db.backup_rows().map_err(|_| "读取完整备份数据失败")?;
        if let Value::Object(rows) = rows {
            payload.as_object_mut().unwrap().extend(rows);
        }
        corelib::backup::Bundle::parse(payload.clone())?;
    } else {
        for key in [
            "session_cookies",
            "proxy_type",
            "proxy_url",
            "download_dir",
            "rename_scan_dir",
            "tag_translation_file",
            "favorite_authors",
        ] {
            payload["settings"].as_object_mut().unwrap().remove(key);
        }
    }
    let bytes = serde_json::to_vec_pretty(&payload).map_err(|_| "无法编码")?;
    let bytes = if full {
        corelib::dpapi::protect(&bytes).map_err(|_| "加密失败")?
    } else {
        bytes
    };
    if bytes.len() > 128 * 1024 * 1024 {
        return Err("备份超过导入上限 128 MiB".into());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let name = format!("Native-{stamp}.{}", if full { "ehb" } else { "json" });
    let dir = path.with_file_name("Backups");
    fs::create_dir_all(&dir).map_err(|_| "创建目录失败")?;
    let mut f = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(dir.join(&name))
        .map_err(|_| "创建备份失败")?;
    f.write_all(&bytes)
        .and_then(|_| f.sync_all())
        .map_err(|_| "写入失败")?;
    Ok(Reply::Note(format!("已保存到备份目录 · {name}")))
}
fn parse_bundle(bytes: &[u8], s: &Settings) -> R<corelib::backup::Bundle> {
    let mut v: Value = if let Ok(v) = serde_json::from_slice::<Value>(bytes) {
        if !v.is_object()
            || v.get("downloaded_history").is_some()
            || v.get("reader_orientation").is_some()
        {
            return Err("仅支持旧版 JSON 或本用户加密备份".into());
        }
        v
    } else {
        serde_json::from_slice(&corelib::dpapi::unprotect(bytes).map_err(|_| "无法解密备份")?)
            .map_err(|_| "无效备份")?
    };
    if !v["settings"].is_object() {
        return Err("无效设置".into());
    }
    for k in ["download_dir", "rename_scan_dir", "tag_translation_file", "erase_download_files"] {
        v["settings"][k] = json!(s)[k].clone()
    }
    let mut checked = s.clone();
    for key in [
        "download_threads",
        "max_retries",
        "queue_retries",
        "download_list_page_size",
        "timeout_secs",
        "image_cache_size_mb",
        "download_interval_secs",
        "reading_vertical_preload",
        "favorite_authors",
        "rename_filter_terms",
    ] {
        if let Some(value) = v["settings"].get(key).filter(|x| !x.is_null()) {
            modify(&mut checked, key, value.clone())?;
        }
    }
    let mut b = corelib::backup::Bundle::parse(v)?;
    for rec in &mut b.records {
        if rec.state == 1 || rec.state == 2 {
            rec.state = 5
        }
    }
    Ok(b)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protected_roundtrip() {
        let dir = std::env::temp_dir().join(format!("native-export-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let db = Db::open(Path::new(":memory:")).unwrap();
        db.save_reading_progress(42, 8).unwrap();
        db.import_history(0, &[(37, "label/renamed".into(), 12)], true)
            .unwrap();
        db.set_orientation(42, 0, 3, true).unwrap();
        let mut s = Settings::default();
        modify(
            &mut s,
            "cookies",
            json!("ipb_member_id=123; ipb_pass_hash=synthetic-key"),
        )
        .unwrap();
        modify(
            &mut s,
            "proxy_url",
            json!("http://user:synthetic-key@example.invalid:8080"),
        )
        .unwrap();
        s.favorite_authors = vec!["Sample Author".into()];
        s.rename_filter_terms = vec!["test-term".into()];
        assert!(!json!(snapshot(&s)).to_string().contains("synthetic-key"));
        fs::write(
            dir.join("reader.json"),
            br#"{"direction":2,"zoom":1,"scale":100,"jp":false}"#,
        )
        .unwrap();
        for full in [false, true] {
            export(&dir.join("settings.json"), &s, &db, full).unwrap();
            let file = fs::read_dir(dir.join("Backups"))
                .unwrap()
                .flatten()
                .map(|f| f.path())
                .find(|p| p.extension().unwrap() == if full { "ehb" } else { "json" })
                .unwrap();
            let mut bytes = read_limited(&file).unwrap();
            assert!(!String::from_utf8_lossy(&bytes).contains("synthetic-key"));
            let b = parse_bundle(&bytes, &s).unwrap();
            assert_eq!(b.full, full);
            if full {
                assert_eq!(b.progress, vec![(42, 8)]);
                let preview = b.preview(0);
                for label in ["下载 0", "阅读进度 1", "已下载索引 1", "方向记录 1"] {
                    assert!(preview.contains(label));
                }
                let target = Db::open(Path::new(":memory:")).unwrap();
                target.set_orientation(91, 1, 1, false).unwrap();
                let restored = b
                    .restore(
                        &target,
                        &dir.join("settings.json"),
                        &Settings::default(),
                        Some(0),
                    )
                    .unwrap();
                assert_eq!(restored.favorite_authors, s.favorite_authors);
                assert_eq!(restored.rename_filter_terms, s.rename_filter_terms);
                assert_eq!(target.history_hits(vec![37]).unwrap(), [37]);
                assert_eq!(target.orientations(42).unwrap()[&0], (3, true));
                assert!(target.orientations(91).unwrap().is_empty());
                assert_eq!(target.get_reading_progress(42).unwrap(), 8);
                bytes.truncate(bytes.len() / 2);
                assert!(parse_bundle(&bytes, &s).is_err());
            } else {
                let j: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(j["settings"]["reading_direction"], "vertical");
                for key in [
                    "session_cookies",
                    "proxy_type",
                    "proxy_url",
                    "download_dir",
                    "rename_scan_dir",
                    "tag_translation_file",
                    "favorite_authors",
                ] {
                    assert!(j["settings"].get(key).is_none());
                }
                let mut current = s.clone();
                current.proxy_type = 2;
                let saved = b
                    .restore(&db, &dir.join("settings.json"), &current, None)
                    .unwrap();
                assert_eq!(saved.proxy_type, 2);
                assert_eq!(saved.proxy_url, current.proxy_url);
                assert_eq!(saved.favorite_authors, current.favorite_authors);
                assert!(j.get("reader_orientation").is_none());
            }
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn legacy_json_and_encrypted_keep_unrepresented_rows() {
        let dir = std::env::temp_dir().join(format!("native-legacy-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let db = Db::open(Path::new(":memory:")).unwrap();
        db.import_history(0, &[(81, "label/old".into(), 9)], true)
            .unwrap();
        db.set_orientation(81, 2, 2, true).unwrap();
        let s = Settings::default();
        let data = json!({"version":2,"contains_sensitive_data":true,"settings":s,
            "downloads":[{"gid":15,"token":"test","title":"Example","state":"wait","total":10,"complete":3}],
            "reading_progress":[{"gid":15,"page":3}]});
        let raw = serde_json::to_vec(&data).unwrap();
        for bytes in [raw.clone(), corelib::dpapi::protect(&raw).unwrap()] {
            let b = parse_bundle(&bytes, &s).unwrap();
            assert!(b.preview(1).contains("已下载索引 保留"));
            b.restore(
                &db,
                &dir.join("settings.json"),
                &s,
                Some(db.list_downloads().unwrap().len()),
            )
            .unwrap();
            assert_eq!(db.get_download(15).unwrap().unwrap().state, 5);
            assert_eq!(db.get_reading_progress(15).unwrap(), 3);
            assert_eq!(db.history_hits(vec![81]).unwrap(), [81]);
            assert_eq!(db.orientations(81).unwrap()[&2], (2, true));
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn invalid_settings() {
        let mut s = Settings::default();
        for (key, value) in [
            ("cookies", json!("ipb_member_id=123")),
            ("proxy_url", json!("file:///example")),
            ("download_threads", json!(11)),
            ("queue_retries", json!(51)),
            ("rename_filter_terms", json!(["regex:("])),
        ] {
            assert!(modify(&mut s, key, value).is_err(), "{key}");
        }
        assert!(parse_bundle(
            br#"{"version":2,"contains_sensitive_data":false,"settings":{"download_threads":0}}"#,
            &s
        )
        .is_err());
    }
    #[test]
    fn authors() {
        let mut s = Settings::default();
        modify(
            &mut s,
            "favorite_authors",
            json!(["Test Name", "Alpha", "Test Name"]),
        )
        .unwrap();
        assert_eq!(s.favorite_authors, ["Alpha", "Test Name"]);
    }
    #[test]
    fn page_cuts() {
        assert_eq!(panel::starts("51，20、51", 100).unwrap(), [1, 20, 51]);
        for v in ["0", "101", "2.5"] {
            assert!(panel::starts(v, 100).is_err());
        }
    }
    #[test]
    fn advanced_pagination() {
        let base = "https://example.invalid/?f_search=test&f_cats=2";
        assert!(search::cursor(base.into(), Some("//other.invalid/".into())).is_none());
        let u = search::cursor(base.into(), Some("?next=7&f_cats=3".into())).unwrap();
        assert!(u.contains("next=7") && u.contains("f_cats=2") && !u.contains("f_cats=3"));
        let mut f = search::Filters {
            from: 100,
            to: 110,
            ..Default::default()
        };
        assert!(f.validate().is_err());
        f.to = 150;
        assert!(f.validate().is_ok());
    }
}
