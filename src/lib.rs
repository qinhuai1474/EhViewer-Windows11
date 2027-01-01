pub mod client;
pub mod db;
pub mod download;
pub mod dpapi;
pub mod settings;
pub mod split;
use db::Db;
use download::DownloadManager;
pub mod backup;
pub mod events;

fn record_from_json(v: &serde_json::Value) -> Option<db::DownloadRecord> {
    Some(db::DownloadRecord {
        gid: v.get("gid")?.as_u64()?,
        token: v
            .get("token")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        title: v
            .get("title")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        label: v
            .get("label")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        artist_from_tag: v
            .get("artistFromTag")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        artist: v
            .get("artist")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        language: v
            .get("language")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        group: v
            .get("group")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        state: state_from_json(v.get("state")),
        total: v.get("total").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        complete: v.get("complete").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
        dir: v
            .get("dir")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        url: v
            .get("url")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
        thumb: v
            .get("thumb")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string(),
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

pub fn settings_for_export(
    source: &settings::Settings,
    include_sensitive: bool,
) -> settings::Settings {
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
        out.proxy_type = 0;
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
    target.proxy_type = current.proxy_type;
    target.proxy_url = current.proxy_url.clone();
    target.hosts_override = current.hosts_override.clone();
    target.custom_host = current.custom_host.clone();
    target.image_host_allowlist = current.image_host_allowlist.clone();
    target.doh_url = current.doh_url.clone();
}

pub fn set_setting_field(
    s: &mut settings::Settings,
    key: &str,
    value: &serde_json::Value,
) -> Result<(), String> {
    let str_v = value.as_str().map(str::to_string);
    let some_str = str_v.clone().filter(|v| !v.is_empty());
    match key {
        "show_japanese_title" => {
            use client::config::{GALLERY_TITLE_DEFAULT, GALLERY_TITLE_JAPANESE};
            s.config.gallery_title = match value.as_bool() {
                Some(true) => GALLERY_TITLE_JAPANESE,
                Some(false) => GALLERY_TITLE_DEFAULT,
                None => return Err("标题语言设置无效".into()),
            }
            .into();
        }
        "site" => s.site = value.as_u64().unwrap_or(0) as u8,
        "tag_translation_enabled" => s.tag_translation_enabled = value.as_bool().unwrap_or(false),
        "tag_translation_file" => s.tag_translation_file = some_str,
        "thumb_resolution" => s.thumb_resolution = value.as_u64().unwrap_or(0) as u8,
        "reading_direction" => {
            s.reading_direction = str_v.unwrap_or_else(|| s.reading_direction.clone())
        }
        "zoom_mode" => s.zoom_mode = str_v.unwrap_or_else(|| s.zoom_mode.clone()),
        "reading_start_position" => {
            s.reading_start_position = str_v.unwrap_or_else(|| s.reading_start_position.clone())
        }
        "reading_vertical_preload" => {
            s.reading_vertical_preload = (value.as_u64().unwrap_or(20) as u32).min(20)
        }
        "download_dir" => s.download_dir = some_str,
        "download_index_enabled" => s.download_index_enabled = value.as_bool().unwrap_or(false),
        "download_lookahead" => s.download_lookahead = value.as_bool().unwrap_or(false),
        "download_threads" => s.download_threads = value.as_u64().unwrap_or(1) as u32,
        "download_always_original" => s.download_always_original = value.as_bool().unwrap_or(false),
        "download_list_page_size" => {
            s.download_list_page_size = value.as_u64().unwrap_or(9).max(1) as u32
        }
        "merge_keep_sources" => s.merge_keep_sources = value.as_bool().unwrap_or(true),
        "download_show_thumb" => s.download_show_thumb = value.as_bool().unwrap_or(false),
        "download_archive_completed" => {
            s.download_archive_completed = value.as_bool().unwrap_or(false)
        }
        "download_interval_secs" => s.download_interval_secs = value.as_u64().unwrap_or(5) as u64,
        "favorite_authors" => {
            let entries: Vec<String> =
                serde_json::from_value(value.clone()).map_err(|_| "收藏作者格式无效")?;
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
        "queue_retries" => {
            s.queue_retries = value
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("队列循环重试次数须为非负整数")?
        }
        "max_retries" => {
            s.max_retries = value
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("下载重试次数须为非负整数")?
        }
        "image_cache_size_mb" => s.image_cache_size_mb = value.as_u64().unwrap_or(100) as u32,
        "custom_host" => s.custom_host = some_str,
        "image_host_allowlist" => s.image_host_allowlist = str_v.unwrap_or_default(),
        "doh_url" => s.doh_url = str_v.unwrap_or_else(|| s.doh_url.clone()),
        "use_builtin_hosts" => s.use_builtin_hosts = value.as_bool().unwrap_or(true),
        "erase_download_files" => s.erase_download_files = value.as_bool().ok_or("无效删除选项")?,
        "close_to_tray" => s.close_to_tray = value.as_bool().unwrap_or(true),
        _ => return Err(format!("未知设置项: {key}")),
    }
    Ok(())
}
