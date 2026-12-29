#![cfg_attr(mobile, tauri::mobile_entry_point)]

mod background;
pub mod client;
pub mod db;
pub mod download;
pub mod dpapi;
pub mod ehimg;
pub mod settings;
mod split;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{Emitter, Manager};
use tauri::ipc::Channel;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;

use db::Db;
use download::DownloadManager;

/// Managed application state shared with commands.
pub struct AppState {
    pub db: Arc<Db>,
    pub settings_path: PathBuf,
    pub settings: Arc<std::sync::Mutex<settings::Settings>>,
    pub quit: Arc<AtomicBool>,
}

/// Runs an end-to-end network diagnostic for the current machine (proxy / DNS /
/// TCP / HTTPS probe) so connectivity trouble like "error sending request for
/// url (https://e-hentai.org/popular)" can be traced to its real cause.
#[tauri::command]
async fn recheck_site() -> Result<(), String> {
    client::cooldown::recheck().await.map_err(str::to_owned)
}

#[tauri::command]
fn site_cooldown() -> Option<client::cooldown::Cooldown> {
    client::cooldown::active()
}

#[tauri::command]
async fn network_diag() -> client::diag::NetDiag {
    client::diag::run().await
}

/// Fetches a gallery list page (normal or popular) and returns parsed items + navigation.
#[tauri::command]
async fn get_gallery_list(state: tauri::State<'_, AppState>, url: String) -> Result<client::data::GalleryListResult, String> {
    if !client::url::is_allowed_url(&url) {
        return Err("仅允许访问 E-Hentai / ExHentai 站点".to_string());
    }
    let japanese = state.settings.lock().unwrap().config.gallery_title
        == client::config::GALLERY_TITLE_JAPANESE;
    client::engine::get_gallery_list(&url, japanese)
        .await
        .map_err(|e| e.to_string())
}

async fn page_result<T>(
    manager: &DownloadManager,
    result: client::err::EhResult<T>,
) -> Result<T, String> {
    if let Err(error) = &result {
        if let Some(reason) = error.restriction() {
            manager.pause_restricted(reason).await;
            return Err(format!("访问受限：{error}"));
        }
    }
    result.map_err(|error| error.to_string())
}

/// Fetches gallery detail metadata.
#[tauri::command]
async fn get_gallery_detail(
    manager: tauri::State<'_, Arc<DownloadManager>>,
    site: u8,
    gid: u64,
    token: String,
    index: u32,
) -> Result<client::data::GalleryDetail, String> {
    page_result(manager.inner(), client::engine::get_gallery_detail(site, gid, &token, index).await).await
}

/// Fetches a preview thumbnail set page.
#[tauri::command]
async fn get_preview_set(
    manager: tauri::State<'_, Arc<DownloadManager>>,
    site: u8,
    gid: u64,
    token: String,
    index: u32,
) -> Result<Vec<client::data::PreviewItem>, String> {
    page_result(manager.inner(), client::engine::get_preview_set(site, gid, &token, index).await).await
}

/// Fetches one online reading page image.
#[tauri::command]
async fn get_online_page(
    manager: tauri::State<'_, Arc<DownloadManager>>,
    site: u8,
    gid: u64,
    token: String,
    index: u32,
    p_token: String,
) -> Result<client::data::OnlinePage, String> {
    page_result(manager.inner(), client::engine::get_online_page(site, gid, &token, index, &p_token).await).await
}

/// Builds a list/search/popular URL from structured query parameters.
#[tauri::command]
fn build_list_url(
    site: u8,
    mode: u8,
    keyword: Option<String>,
    category: i64,
    page: u32,
    advance: i32,
    min_rating: i32,
    page_from: i32,
    page_to: i32,
) -> String {
    let q = client::list_url::ListQuery {
        mode,
        site,
        keyword,
        category,
        page,
        advance,
        min_rating,
        page_from,
        page_to,
        ..Default::default()
    };
    q.build()
}

#[tauri::command]
async fn downloaded_page(app: tauri::AppHandle, gid: u64, index: u32) -> tauri::ipc::Response {
    let db = app.state::<AppState>().db.clone();
    let bytes = tauri::async_runtime::spawn_blocking(move || ehimg::downloaded_page(&db, gid, index))
        .await.ok().flatten().unwrap_or_default();
    tauri::ipc::Response::new(bytes)
}

/// Fetches an image via the backend (with proper UA/Referer/cookies) and
/// returns raw image bytes without JSON or Base64 expansion.
#[tauri::command]
async fn fetch_image(app: tauri::AppHandle, url: String) -> Result<tauri::ipc::Response, String> {
    ehimg::image_bytes(&url, &app).await.map(tauri::ipc::Response::new)
}

/// Per-image download progress emitted while `fetch_image_progress` streams the
/// body. `total == 0` means the server did not send a Content-Length.
#[derive(Clone, serde::Serialize)]
struct ImageProgress {
    received: u64,
    total: u64,
}

/// Like `fetch_image` but streams progress events on `on_event` while the image
/// downloads. Percent = `received / total` when `total > 0`; consumes the same
/// disk cache, so hot images resolve instantly without intermediate events.
#[tauri::command]
async fn fetch_image_progress(
    manager: tauri::State<'_, Arc<DownloadManager>>,
    url: String,
    on_event: Channel<ImageProgress>,
) -> Result<tauri::ipc::Response, String> {
    let result = ehimg::image_bytes_progress(&url, |received, total| {
        let _ = on_event.send(ImageProgress { received, total });
    })
    .await;
    page_result(manager.inner(), result).await.map(tauri::ipc::Response::new)
}

// ----- download commands -----

/// Creates (or resumes) a download for a gallery.
#[tauri::command]
async fn download_start(
    app: tauri::AppHandle,
    gid: u64,
    token: String,
    title: String,
    label: String,
    artist: String,
    language: String,
    group: String,
    total: u32,
    url: String,
    thumb: String,
) -> Result<(), String> {
    let m = app.state::<Arc<DownloadManager>>();
    m.start_download(gid, token, title, label, artist, language, group, total, url, thumb)
        .await
}

/// Re-queues an existing download without rewriting its metadata.
#[tauri::command]
async fn download_resume(app: tauri::AppHandle, gid: u64) -> Result<(), String> {
    app.state::<Arc<DownloadManager>>().resume_download(gid).await
}

#[tauri::command]
async fn download_stop(app: tauri::AppHandle, gid: u64) -> Result<(), String> {
    let m = app.state::<Arc<DownloadManager>>();
    m.stop_download(gid).await
}

/// Removes a download; `erase` also deletes the files on disk.
#[tauri::command]
async fn download_delete(app: tauri::AppHandle, gid: u64, erase: bool) -> Result<(), String> {
    let m = app.state::<Arc<DownloadManager>>();
    m.delete_download(gid, erase).await
}

/// Renames a download's label.
#[tauri::command]
async fn download_relabel(app: tauri::AppHandle, gid: u64, label: String) -> Result<(), String> {
    let m = app.state::<Arc<DownloadManager>>();
    m.relabel_download(gid, &label).await
}

#[tauri::command]
fn download_bytes()->u64{
    client::client::TRANSFERRED.load(std::sync::atomic::Ordering::Relaxed)
}

#[tauri::command]
async fn downloaded_history(app:tauri::AppHandle,ids:Vec<u64>)->Result<Vec<u64>,String>{
    app.state::<AppState>().db.history_hits(ids).map_err(|_|"读取下载历史失败".into())
}

/// Returns the full download list.
#[tauri::command]
async fn queued_gallery_ids(app: tauri::AppHandle) -> Result<Vec<u64>, String> {
    app.state::<AppState>().db.queued_gallery_ids().map_err(|_| "读取下载状态失败".into())
}

#[tauri::command]
async fn has_local_download(app: tauri::AppHandle, gid: u64) -> Result<bool, String> {
    app.state::<AppState>().db.get_download(gid)
        .map(|rec| rec.is_some_and(|r| r.complete > 0))
        .map_err(|_| "读取下载状态失败".into())
}

#[tauri::command]
async fn download_list(app: tauri::AppHandle) -> Result<Vec<db::DownloadRow>, String> {
    let m = app.state::<Arc<DownloadManager>>();
    m.list_downloads()
}

/// Recursively renames selected gallery folders to `[Author] Title`. Queued items
/// are removed from the download queue after success; off-queue items are renamed
/// in place. `preview = true` only builds the before/after plan in memory.
#[tauri::command]
async fn rename_download_dirs(
    app: tauri::AppHandle,
    preview: bool, selected: Option<Vec<usize>>,
) -> Result<download::naming::RenameReport, String> {
    let m = app.state::<Arc<DownloadManager>>();
    m.rename_dirs(preview,selected).await
}


#[tauri::command]
async fn manage_index(app:tauri::AppHandle,action:String)->Result<(u64,u64),String>{
    let manager=app.state::<Arc<DownloadManager>>().inner().clone();
    tokio::task::spawn_blocking(move||manager.manage_index(&action)).await.map_err(|_|"索引操作失败")?
}

#[tauri::command]
fn open_scan_folder(app:tauri::AppHandle,path:String)->Result<(),String>{
    let dir=if path.trim().is_empty(){ DownloadManager::root_for(&app.state::<AppState>().settings.lock().unwrap()) }else{std::path::PathBuf::from(path.trim())};
    if !dir.is_absolute() || !dir.is_dir(){return Err("目录不存在或不可访问".into())}
    std::process::Command::new("explorer.exe").arg(dir).spawn().map_err(|_|"无法打开目录")?;
    Ok(())
}

// ----- settings commands -----

const EV_SETTINGS_CHANGED: &str = "settings-changed";

fn apply_media_settings(s: &settings::Settings) {
    ehimg::set_cache_max_mb(s.image_cache_size_mb);
    client::client::set_max_retries(s.max_retries);
    client::thumb::set_resolution(s.thumb_resolution);
}

/// Applies tag-translation state (enabled flag + imported file) to the singleton.
fn apply_tag_settings(s: &settings::Settings) {
    client::tags::set_enabled(s.tag_translation_enabled);
    if let Some(path) = &s.tag_translation_file {
        if let Ok(bytes) = std::fs::read(path) {
            if let Ok(db) = client::tags::TagDb::load_file(&bytes) {
                client::tags::install(db);
            }
        }
    }
}

/// Returns the current settings (session cookies are decrypted in memory).
#[tauri::command]
fn settings_get(app: tauri::AppHandle) -> Result<settings::Settings, String> {
    let state = app.state::<AppState>();
    let guard = state.settings.lock().unwrap();
    Ok(guard.clone())
}

/// Updates a single settings key, persists, and applies it to the HTTP client.
#[tauri::command]
fn settings_set(
    app: tauri::AppHandle,
    key: String,
    value: serde_json::Value,
) -> Result<settings::Settings, String> {
    let archive_requested = key == "download_archive_completed"
        && value.as_bool() == Some(true);
    let state = app.state::<AppState>();
    let snapshot = {
        let mut guard = state.settings.lock().unwrap();
        set_setting_field(&mut *guard, &key, &value)?;
        guard.save(&state.settings_path).map_err(|e| e.to_string())?;
        let snap = guard.clone();
        client::engine::apply_settings(&snap);
        apply_media_settings(&snap);
        apply_tag_settings(&snap);
        snap
    };
    let _ = app.emit(EV_SETTINGS_CHANGED, ());
    if matches!(key.as_str(),"download_index_enabled" | "download_dir") {
        app.state::<Arc<DownloadManager>>().refresh_index(true);
    }
    if archive_requested {
        let manager = app.state::<Arc<DownloadManager>>().inner().clone();
        tauri::async_runtime::spawn(async move {
            if let Err(e) = manager.archive_completed_defaults().await {
                log::warn!("failed to archive existing completed downloads: {}", e);
            }
        });
    }
    Ok(snapshot)
}

/// Replaces the session cookies (ipb_* / igneous); stored DPAPI-encrypted on disk.
#[tauri::command]
fn cookie_save(
    app: tauri::AppHandle,
    site: u8,
    pairs: Vec<settings::CookiePair>,
) -> Result<settings::Settings, String> {
    let state = app.state::<AppState>();
    let snapshot = {
        let mut guard = state.settings.lock().unwrap();
        guard.site = site;
        guard.session_cookies = pairs.into_iter().filter(|c| !c.value.trim().is_empty()).collect();
        guard.save(&state.settings_path).map_err(|e| e.to_string())?;
        let snap = guard.clone();
        client::engine::apply_settings(&snap);
        apply_media_settings(&snap);
        snap
    };
    let _ = app.emit(EV_SETTINGS_CHANGED, ());
    Ok(snapshot)
}

/// Best-effort verification that `site` responds without a hard block.
#[tauri::command]
async fn cookie_verify(app: tauri::AppHandle, site: u8) -> Result<serde_json::Value, String> {
    let state = app.state::<AppState>();
    {
        let guard = state.settings.lock().unwrap();
        let mut preview = guard.clone();
        preview.site = site;
        client::engine::apply_settings(&preview);
    }
    let url = client::url::home_url(site);
    let result = client::client::get_text(&url, None).await;
    let current = state.settings.lock().unwrap().clone();
    if current.site != site { client::engine::apply_settings(&current); }
    match result {
        Ok(_) => Ok(serde_json::json!({ "ok": true, "message": "站点连接正常" })),
        Err(e) => Ok(serde_json::json!({ "ok": false, "message": format!("验证失败：{e}") })),
    }
}

fn settings_for_export(source: &settings::Settings, include_sensitive: bool) -> settings::Settings {
    let mut out = source.clone();
    if !include_sensitive {
        out.session_cookies.clear();
        out.config.hah_client_ip.clear();
        out.config.hah_client_port = -1;
        out.config.hah_client_passkey.clear();
        out.download_dir = None;
        out.rename_scan_dir.clear();
        out.favorite_authors.clear();
        out.tag_translation_file = None;
        out.proxy_url = None;
        out.hosts_override.clear();
        out.custom_host = None;
        out.image_host_allowlist.clear();
        out.doh_url.clear();
    }
    out
}

fn preserve_local_secrets(target: &mut settings::Settings, current: &settings::Settings) {
    target.session_cookies = current.session_cookies.clone();
    target.config.hah_client_ip = current.config.hah_client_ip.clone();
    target.config.hah_client_port = current.config.hah_client_port;
    target.config.hah_client_passkey = current.config.hah_client_passkey.clone();
    target.download_dir = current.download_dir.clone();
    target.rename_scan_dir = current.rename_scan_dir.clone();
    target.favorite_authors = current.favorite_authors.clone();
    target.tag_translation_file = current.tag_translation_file.clone();
    target.proxy_url = current.proxy_url.clone();
    target.hosts_override = current.hosts_override.clone();
    target.custom_host = current.custom_host.clone();
    target.image_host_allowlist = current.image_host_allowlist.clone();
    target.doh_url = current.doh_url.clone();
}

/// Exports settings + downloads + reading progress as a portable JSON bundle.
/// Credentials and machine-local paths are omitted unless explicitly requested.
#[tauri::command]
fn export_data(
    app: tauri::AppHandle,
    include_sensitive: bool,
) -> Result<serde_json::Value, String> {
    let state = app.state::<AppState>();
    let settings = settings_for_export(
        &state.settings.lock().unwrap().clone(),
        include_sensitive,
    );
    let (downloads, reading) = if include_sensitive {
        (
            state
                .db
                .list_downloads()
                .map_err(|e| e.to_string())?
                .iter()
                .map(db::DownloadDto::from)
                .collect::<Vec<_>>(),
            state.db.all_reading_progress().map_err(|e| e.to_string())?,
        )
    } else {
        (Vec::new(), Vec::new())
    };
    Ok(serde_json::json!({
        "version": 2,
        "contains_sensitive_data": include_sensitive,
        "settings": settings,
        "downloads": downloads,
        "reading_progress": reading
            .iter()
            .map(|(g, p)| serde_json::json!({ "gid": g, "page": p }))
            .collect::<Vec<_>>(),
    }))
}

/// Imports an EhTagDatabase binary so gallery tags get translated.
#[tauri::command]
fn import_tag_translation(app: tauri::AppHandle, path: String) -> Result<serde_json::Value, String> {
    let bytes = std::fs::read(&path).map_err(|e| format!("读取文件失败: {e}"))?;
    let db = client::tags::TagDb::load_file(&bytes)?;
    let count = db.len();
    client::tags::install(db);
    let state = app.state::<AppState>();
    {
        let mut guard = state.settings.lock().unwrap();
        guard.tag_translation_file = Some(path.clone());
        guard.save(&state.settings_path).map_err(|e| e.to_string())?;
    }
    apply_tag_settings(&state.settings.lock().unwrap().clone());
    let _ = app.emit(EV_SETTINGS_CHANGED, ());
    Ok(serde_json::json!({ "count": count, "path": path }))
}

mod backup;

#[tauri::command]
fn preview_import(app: tauri::AppHandle, payload: serde_json::Value) -> Result<serde_json::Value, String> {
    let bundle = backup::Bundle::parse(payload)?;
    let count = app.state::<AppState>().db.list_downloads().map_err(|_| "无法读取下载队列")?.len();
    Ok(serde_json::json!({
        "full": bundle.full, "existing": count,
        "downloads": bundle.records.len(), "progress": bundle.progress.len()
    }))
}

#[tauri::command]
fn import_data(
    app: tauri::AppHandle, payload: serde_json::Value, confirmed_count: Option<usize>,
) -> Result<serde_json::Value, String> {
    let state = app.state::<AppState>();
    let manager = app.state::<Arc<DownloadManager>>();
    let bundle = backup::Bundle::parse(payload)?;
    let full = bundle.full;
    let result = serde_json::json!({
        "imported_downloads": bundle.records.len(),
        "imported_progress": bundle.progress.len(),
    });
    let apply = || {
        let mut current = state.settings.lock().unwrap();
        let snap = bundle.restore(&state.db, &state.settings_path, &current, confirmed_count)?;
        *current = snap;
        client::engine::apply_settings(&current);
        apply_media_settings(&current);
        apply_tag_settings(&current);
        Ok(())
    };
    if full { manager.while_idle(apply)?; } else { apply()?; }
    let _ = app.emit(EV_SETTINGS_CHANGED, ());
    manager.refresh_index(true);
    Ok(result)
}

/// Maps a settings key + value onto the Settings struct.
fn set_setting_field(s: &mut settings::Settings, key: &str, value: &serde_json::Value) -> Result<(), String> {
    let str_v = value.as_str().map(str::to_string);
    let some_str = str_v.clone().filter(|v| !v.is_empty());
    match key {
        "show_japanese_title" => {
            use client::config::{GALLERY_TITLE_DEFAULT, GALLERY_TITLE_JAPANESE};
            s.config.gallery_title = match value.as_bool() {
                Some(true) => GALLERY_TITLE_JAPANESE,
                Some(false) => GALLERY_TITLE_DEFAULT,
                None => return Err("标题语言设置无效".into()),
            }.into();
        }
        "site" => s.site = value.as_u64().unwrap_or(0) as u8,
        "tag_translation_enabled" => s.tag_translation_enabled = value.as_bool().unwrap_or(false),
        "tag_translation_file" => s.tag_translation_file = some_str,
        "thumb_resolution" => s.thumb_resolution = value.as_u64().unwrap_or(0) as u8,
        "reading_direction" => s.reading_direction = str_v.unwrap_or_else(|| s.reading_direction.clone()),
        "zoom_mode" => s.zoom_mode = str_v.unwrap_or_else(|| s.zoom_mode.clone()),
        "reading_start_position" => s.reading_start_position = str_v.unwrap_or_else(|| s.reading_start_position.clone()),
        "reading_vertical_preload" => s.reading_vertical_preload = (value.as_u64().unwrap_or(20) as u32).min(20),
        "download_dir" => s.download_dir = some_str,
        "download_index_enabled" => s.download_index_enabled = value.as_bool().unwrap_or(false),
        "download_lookahead" => s.download_lookahead = value.as_bool().unwrap_or(false),
        "download_threads" => s.download_threads = value.as_u64().unwrap_or(1) as u32,
        "download_always_original" => s.download_always_original = value.as_bool().unwrap_or(false),
        "download_list_page_size" => {
            s.download_list_page_size = value.as_u64().unwrap_or(9).max(1) as u32
        }
        "download_show_thumb" => s.download_show_thumb = value.as_bool().unwrap_or(false),
        "download_archive_completed" => {
            s.download_archive_completed = value.as_bool().unwrap_or(false)
        }
        "download_interval_secs" => s.download_interval_secs = value.as_u64().unwrap_or(5) as u64,
        "favorite_authors" => {
            let entries: Vec<String> = serde_json::from_value(value.clone()).map_err(|_| "收藏作者格式无效")?;
            s.favorite_authors = download::naming::validate_authors(entries)?;
        }
        "rename_filter_terms" => {
            let terms: Vec<String> = value
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str())
                        .map(|v| v.to_string())
                        .filter(|v| !v.trim().is_empty())
                        .collect()
                })
                .unwrap_or_default();
            download::naming::validate_terms(&terms)?;
            s.rename_filter_terms = terms;
        }
        "rename_scan_all" => s.rename_scan_all = value.as_bool().unwrap_or(false),
        "rename_scan_dir" => s.rename_scan_dir = str_v.unwrap_or_default(),
        "proxy_type" => s.proxy_type = (value.as_u64().unwrap_or(0) as u8).min(3),
        "proxy_url" => s.proxy_url = some_str,
        "hosts_override" => s.hosts_override = str_v.unwrap_or_default(),
        "timeout_secs" => s.timeout_secs = value.as_u64().unwrap_or(30),
        "queue_retries" => s.queue_retries = value.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("队列循环重试次数须为非负整数")?,
        "max_retries" => s.max_retries = value.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("下载重试次数须为非负整数")?,
        "image_cache_size_mb" => s.image_cache_size_mb = value.as_u64().unwrap_or(100) as u32,
        "custom_host" => s.custom_host = some_str,
        "image_host_allowlist" => s.image_host_allowlist = str_v.unwrap_or_default(),
        "doh_url" => s.doh_url = str_v.unwrap_or_else(|| s.doh_url.clone()),
        "use_builtin_hosts" => s.use_builtin_hosts = value.as_bool().unwrap_or(true),
        "close_to_tray" => s.close_to_tray = value.as_bool().unwrap_or(true),
        _ => return Err(format!("未知设置项: {key}")),
    }
    Ok(())
}

/// Builds a download record from the export JSON shape (state may be a number or
/// the string form emitted by `DownloadDto`).
fn record_from_json(v: &serde_json::Value) -> Option<db::DownloadRecord> {
    Some(db::DownloadRecord {
        gid: v.get("gid")?.as_u64()?,
        token: v.get("token").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        title: v.get("title").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        label: v.get("label").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        artist_from_tag: v.get("artistFromTag").and_then(|v| v.as_bool()).unwrap_or(false),
        artist: v.get("artist").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        language: v.get("language").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        group: v.get("group").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        state: state_from_json(v.get("state")),
        total: v.get("total").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        complete: v.get("complete").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        dir: v.get("dir").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        url: v.get("url").and_then(|x| x.as_str()).unwrap_or("").to_string(),
        thumb: v.get("thumb").and_then(|x| x.as_str()).unwrap_or("").to_string(),
    })
}

fn state_from_json(v: Option<&serde_json::Value>) -> i32 {
    match v {
        Some(val) => {
            if let Some(n) = val.as_i64() {
                return n as i32;
            }
            if let Some(s) = val.as_str() {
                return match s {
                    "wait" => 1,
                    "downloading" => 2,
                    "finished" => 3,
                    "failed" => 4,
                    "paused" => 5,
                    _ => 0,
                };
            }
            0
        }
        None => 0,
    }
}
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(background::Background::default())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            // A second launch of the exe focuses the already-running main window
            // instead of spawning a new process.
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
                background::sync(&w);
            }
        }))
        .setup(|app| {
            let config_dir = app.path().app_config_dir().unwrap_or_else(|_| {
                // Never depend on a developer-local path: key off the per-user
                // AppData / HOME directory instead.
                let base = std::env::var_os("LOCALAPPDATA")
                    .or_else(|| std::env::var_os("APPDATA"))
                    .or_else(|| std::env::var_os("HOME"))
                    .unwrap_or_else(|| ".".into());
                std::path::PathBuf::from(base).join("EhViewer-Windows11")
            });
            std::fs::create_dir_all(&config_dir).ok();

            let settings_path = settings::Settings::default_path(&config_dir);
            let settings = settings::Settings::load(&settings_path).unwrap_or_default();
            client::engine::apply_settings(&settings);
            // Enable the live-resolver path from cold start so EH hosts ship with
            // fresh DoH + reachability-ordered pins instead of waiting for a
            // transient failure to escalate (aligns with SXJ's self-healing).
            client::dns::set_allow_network_resolve(true);
            apply_tag_settings(&settings);
            let db_path = config_dir.join("ehviewer.db");
            let db = Db::open(&db_path).map_err(|e| {
                log::error!("failed to open database: {}", e);
                e.to_string()
            })?;
            let cache_dir = app
                .path()
                .app_cache_dir()
                .unwrap_or_else(|_| config_dir.clone());
            ehimg::set_cache_dir(cache_dir);
            apply_media_settings(&settings);

            let db = Arc::new(db);
            let settings = Arc::new(std::sync::Mutex::new(settings));
            let manager = Arc::new(DownloadManager::new(
                db.clone(),
                settings.clone(),
                app.handle().clone(),
            ));
            let weak = Arc::downgrade(&manager);
            let handle = app.handle().clone();
            client::cooldown::init(config_dir.join("site-cooldown.json"), move |state| {
                let _ = handle.emit("site-cooldown", state);
                if client::cooldown::active().is_none() { return; }
                if let Some(manager) = weak.upgrade() {
                    tauri::async_runtime::spawn(async move {
                        manager.pause_restricted("站点暂时限制访问").await;
                    });
                }
            });
            client::cooldown::select_route(settings.lock().unwrap().site);
            let manager_clone = manager.clone();
            manager_clone.start();

            let quit = Arc::new(AtomicBool::new(false));
            app.manage(AppState {
                db,
                settings_path,
                settings,
                quit: quit.clone(),
            });
            app.manage(manager);

            // System tray: keep the process alive for background downloads when
            // the window is closed (handled by the CloseRequested hook below).
            let show_item = MenuItem::with_id(app, "show", "显示主界面", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &quit_item])?;
            let tray_quit = quit.clone();
            let _tray = TrayIconBuilder::with_id("main-tray")
                .icon(app.default_window_icon().cloned().ok_or("no window icon")?)
                .menu(&menu)
                .tooltip("EhViewer - download running in background (click to restore)")
                .show_menu_on_left_click(true)
                .on_menu_event(move |app_handle, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(w) = app_handle.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.unminimize();
                            let _ = w.set_focus();
                            background::sync(&w);
                        }
                    }
                    "quit" => {
                        tray_quit.store(true, Ordering::SeqCst);
                        app_handle.exit(0);
                    }
                    _ => {}
                })
                .build(app)?;

            if let Some(window) = app.get_webview_window("main") {
                let win = window.clone();
                #[cfg(windows)]
                if let Ok(hwnd) = window.hwnd() {
                    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CAPTION_COLOR};
                    // COLORREF stores #0d1117 in BGR order. Unsupported hosts keep the system color.
                    let canvas: u32 = 0x0017110d;
                    // SAFETY: the live window owns this HWND and the value outlives the synchronous call.
                    unsafe {
                        DwmSetWindowAttribute(hwnd.0, DWMWA_CAPTION_COLOR as u32,
                            std::ptr::from_ref(&canvas).cast(), std::mem::size_of_val(&canvas) as u32);
                    }
                }
                background::sync(&window);
                window.on_window_event(move |event| {
                    if matches!(event, tauri::WindowEvent::Resized(_) | tauri::WindowEvent::Focused(true)) {
                        background::sync(&win);
                    }
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        let state = win.state::<AppState>();
                        let hide = state.settings.lock().unwrap().close_to_tray;
                        let quitting = state.quit.load(Ordering::SeqCst);
                        if hide && !quitting {
                            api.prevent_close();
                            let _ = win.hide();
                            background::sync(&win);
                            let _ = win.emit("tray-hidden", ());
                        }
                    }
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            background::window_background,
            get_gallery_list,
            get_gallery_detail,
            get_preview_set,
            get_online_page,
            split::split_sources,
            split::split_thumbnail,
            split::split_gallery,
            split::merge::merge_sources,
            split::merge::merge_cover,
            split::merge::merge_input_mode,
            split::merge::merge_gallery,
            downloaded_page,
            fetch_image,
            fetch_image_progress,
            build_list_url,
            save_reading_progress,
            get_reading_progress,
            download_start,
            download_resume,
            download_stop,
            download_delete,
            download_relabel,
            queued_gallery_ids,
            has_local_download,
            download_list,
            download_bytes,
            downloaded_history,
            rename_download_dirs,
            manage_index,
            open_scan_folder,
            settings_get,
            settings_set,
            cookie_save,
            cookie_verify,
            export_data,
            preview_import,
            import_data,
            import_tag_translation,
            recheck_site,
            site_cooldown,
            network_diag
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// Saves the reading position of a gallery so the reader can resume later.
#[tauri::command]
async fn save_reading_progress(app: tauri::AppHandle, gid: u64, page: u32) -> Result<(), String> {
    let state = app.state::<AppState>();
    state
        .db
        .save_reading_progress(gid, page)
        .map_err(|e| e.to_string())
}

/// Returns the last-read page for a gallery (0 if never read), for resume.
#[tauri::command]
fn get_reading_progress(app: tauri::AppHandle, gid: u64) -> Result<u32, String> {
    let state = app.state::<AppState>();
    state
        .db
        .get_reading_progress(gid)
        .map_err(|e| e.to_string())
}






#[cfg(test)]
mod tests {
    use super::*;
    use db::Db;

    #[test]
    fn import_roundtrips_export_shape() {
        // Shape mirrors what `export_data` emits (DownloadDto serialize_all = camelCase,
        // state as string).
        let export = serde_json::json!([
            {
                "gid": 42,
                "token": "tok42",
                "title": "示例画廊",
                "label": "收藏",
                "state": "downloading",
                "total": 12,
                "complete": 5,
                "dir": "C:\\Downloads\\EhViewer\\42-示例画廊",
                "url": "https://e-hentai.org/g/42/tok42/"
            }
        ]);
        let rec = record_from_json(&export[0]).unwrap();
        assert_eq!(rec.gid, 42);
        assert_eq!(rec.state, 2); // downloading
        assert_eq!(rec.total, 12);
        assert_eq!(rec.complete, 5);
        assert_eq!(rec.token, "tok42");

        let path = std::env::temp_dir().join(format!("ehv-import-test-{}", std::process::id()));
        let db = Db::open(&path).unwrap();
        db.upsert_download(&rec).unwrap();
        let list = db.list_downloads().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].gid, 42);
        assert_eq!(list[0].complete, 5);
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn state_from_json_accepts_number_and_string() {
        assert_eq!(state_from_json(Some(&serde_json::json!(3))), 3);
        assert_eq!(state_from_json(Some(&serde_json::json!("failed"))), 4);
        assert_eq!(state_from_json(None), 0);
    }

    #[test]
    fn favorite_authors_are_private_and_independent() {
        let mut s: settings::Settings = serde_json::from_str("{}").unwrap();
        assert!(s.favorite_authors.is_empty());
        set_setting_field(&mut s, "favorite_authors", &serde_json::json!([
            " Sample ", "sample", "ＳＡＭＰＬＥ", "Second  Name", "second  NAME"
        ])).unwrap();
        assert!(set_setting_field(&mut s, "favorite_authors", &serde_json::json!(["Bad/Name"])).is_err());
        set_setting_field(&mut s, "rename_filter_terms", &serde_json::json!([])).unwrap();
        assert_eq!(s.favorite_authors, ["Sample","Second  Name"]);
        let mut safe = settings_for_export(&s, false);
        assert!(safe.favorite_authors.is_empty());
        preserve_local_secrets(&mut safe, &s);
        assert_eq!(safe.favorite_authors,s.favorite_authors);
        let saved: settings::Settings = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
        assert_eq!(saved.favorite_authors, s.favorite_authors);
        set_setting_field(&mut s, "favorite_authors", &serde_json::json!([])).unwrap();
        assert!(s.favorite_authors.is_empty());
    }

    #[test]
    fn japanese_title_preference_round_trips() {
        let mut s = settings::Settings::default();
        set_setting_field(&mut s, "show_japanese_title", &serde_json::json!(true)).unwrap();
        let mut restored: settings::Settings =
            serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
        assert!(restored.config.uconfig().contains("-tl_j-"));
        set_setting_field(&mut restored, "show_japanese_title", &serde_json::json!(false)).unwrap();
        assert!(restored.config.uconfig().contains("-tl_r-"));
    }

    #[test]
    fn independent_retry_settings_survive_old_and_new_configs() {
        let defaults = settings::Settings::default();
        assert_eq!((defaults.max_retries, defaults.queue_retries), (5, 5));
        let mut s: settings::Settings = serde_json::from_str(r#"{"max_retries":2}"#).unwrap();
        assert_eq!((s.max_retries, s.queue_retries), (2, 5));
        set_setting_field(&mut s, "queue_retries", &serde_json::json!(0)).unwrap();
        assert_eq!((s.max_retries, s.queue_retries), (2, 0));
        set_setting_field(&mut s, "max_retries", &serde_json::json!(3)).unwrap();
        assert!(set_setting_field(&mut s, "queue_retries", &serde_json::json!(-1)).is_err());
        let restored: settings::Settings = serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
        assert_eq!((restored.max_retries, restored.queue_retries), (3, 0));
    }

    #[test]
    fn download_page_and_archive_settings_are_wired() {
        let mut s = settings::Settings::default();
        assert!(!s.download_lookahead);
        set_setting_field(&mut s, "download_lookahead", &serde_json::json!(true)).unwrap();
        assert!(s.download_lookahead);
        set_setting_field(&mut s, "download_list_page_size", &serde_json::json!(0)).unwrap();
        assert_eq!(s.download_list_page_size, 1);
        set_setting_field(
            &mut s,
            "download_archive_completed",
            &serde_json::json!(true),
        )
        .unwrap();
        assert!(s.download_archive_completed);
    }

    #[test]
    fn portable_export_redacts_credentials_and_local_paths() {
        let mut source = settings::Settings::default();
        source.session_cookies.push(settings::CookiePair {
            name: "ipb_pass_hash".into(),
            value: "secret".into(),
        });
        source.config.hah_client_ip = "10.0.0.2".into();
        source.config.hah_client_port = 1234;
        source.config.hah_client_passkey = "hah-secret".into();
        source.download_dir = Some(r"C:\private\downloads".into());
        source.rename_scan_dir = r"C:\private\rename".into();
        source.proxy_url = Some("user:pass@proxy.example:8080".into());

        let safe = settings_for_export(&source, false);
        assert!(safe.session_cookies.is_empty());
        assert!(safe.config.hah_client_ip.is_empty());
        assert_eq!(safe.config.hah_client_port, -1);
        assert!(safe.config.hah_client_passkey.is_empty());
        assert!(safe.download_dir.is_none());
        assert!(safe.rename_scan_dir.is_empty());
        assert!(safe.proxy_url.is_none());

        let full = settings_for_export(&source, true);
        assert_eq!(full.session_cookies[0].value, "secret");
        assert_eq!(full.proxy_url.as_deref(), Some("user:pass@proxy.example:8080"));
    }

    #[test]
    fn portable_import_preserves_current_local_secrets() {
        let mut current = settings::Settings::default();
        current.session_cookies.push(settings::CookiePair {
            name: "ipb_member_id".into(),
            value: "current".into(),
        });
        current.download_dir = Some(r"C:\current".into());
        current.config.hah_client_passkey = "local".into();

        let mut imported = settings::Settings::default();
        imported.session_cookies.clear();
        preserve_local_secrets(&mut imported, &current);
        assert_eq!(imported.session_cookies[0].value, "current");
        assert_eq!(imported.download_dir.as_deref(), Some(r"C:\current"));
        assert_eq!(imported.config.hah_client_passkey, "local");
    }
}
