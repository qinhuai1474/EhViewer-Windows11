use crate::{
    download::spider::{image_filename, SpiderInfo, IMAGE_EXTS, SPIDER_INFO_FILENAME},
    download::{DownloadManager, ARCHIVED_LABEL},
    AppState,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};
use tauri::Manager;

#[derive(Deserialize)]
pub(crate) struct Volume {
    start: u32,
    name: String,
}
pub(crate) mod merge;

fn valid_name(name: &str) -> bool {
    let key = name.to_uppercase();
    !(name.is_empty()
        || name.trim() != name
        || name.ends_with('.')
        || name.encode_utf16().count() > 255
        || name
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        || crate::download::naming::reserved_device(&key))
}

fn validate(parts: &[Volume], total: u32) -> Result<(), String> {
    if parts.len() < 2 || parts[0].start != 1 {
        return Err("至少拆为两卷，第一页须为 1".into());
    }
    let mut last = 0;
    let mut names = HashSet::new();
    for v in parts {
        if v.start <= last || v.start > total {
            return Err("起始页必须递增且不能超过总页数".into());
        }
        last = v.start;
        let name = &v.name;
        let key = name.to_uppercase();
        if !valid_name(name) || !names.insert(key) {
            return Err("文件夹名称无效或重复".into());
        }
    }
    Ok(())
}

fn inspect(dir: &Path, total: u32) -> Result<Vec<String>, String> {
    inspect_pages(dir, Some(total), false)
}

fn inspect_pages(dir: &Path, expected: Option<u32>, strict: bool) -> Result<Vec<String>, String> {
    let mut pages = std::collections::BTreeMap::new();
    for entry in fs::read_dir(dir).map_err(|_| "无法读取下载目录")? {
        let entry = entry.map_err(|_| "目录读取失败")?;
        let path = entry.path();
        let Some(ext) = path.extension().and_then(|x| x.to_str()) else {
            continue;
        };
        if !IMAGE_EXTS.contains(&ext.to_ascii_lowercase().as_str()) {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|x| x.to_str())
            .unwrap_or_default();
        let page = stem.parse::<u32>().unwrap_or(0);
        if page == 0 || expected.is_some_and(|total| page > total) || stem != format!("{page:08}") {
            if strict {
                return Err("图片页码无效".into());
            }
            continue;
        }
        if !entry.file_type().is_ok_and(|t| t.is_file())
            || !entry.metadata().is_ok_and(|m| m.len() > 0)
            || pages.insert(page, ext.to_owned()).is_some()
        {
            return Err(format!("第 {page} 页重复或不可用"));
        }
    }
    let total = expected.unwrap_or(pages.len() as u32);
    for n in 1..=total {
        if !pages.contains_key(&n) {
            return Err(format!("缺少第 {n} 页"));
        }
    }
    Ok(pages.into_values().collect())
}

fn copy_volumes(
    dir: &Path,
    gid: u64,
    parts: &[Volume],
    exts: &[String],
) -> Result<PathBuf, String> {
    validate(parts, exts.len() as u32)?;
    let parent = dir.parent().ok_or("目录不可用")?;
    for part in parts {
        if parent
            .join(&part.name)
            .try_exists()
            .map_err(|_| "无法检查输出目录")?
        {
            return Err(format!("「{}」已存在，请修改卷名", part.name));
        }
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| "时间异常")?
        .as_nanos();
    let tmp = parent.join(format!(".split-{gid}-{stamp}"));
    fs::create_dir(&tmp).map_err(|_| "无法创建临时目录")?;
    let result = (|| -> Result<PathBuf, String> {
        for (i, v) in parts.iter().enumerate() {
            let out = tmp.join(&v.name);
            fs::create_dir(&out).map_err(|_| format!("第 {} 卷目录创建失败", i + 1))?;
            let end = parts
                .get(i + 1)
                .map_or(exts.len() as u32, |next| next.start - 1);
            for page in v.start..=end {
                let ext = &exts[page as usize - 1];
                let src = dir.join(image_filename(page - 1, ext));
                let dst = out.join(image_filename(page - v.start, ext));
                let meta = fs::symlink_metadata(&src).map_err(|_| format!("第 {page} 页不存在"))?;
                if !meta.is_file() || meta.len() == 0 || fs::copy(src, dst).ok() != Some(meta.len())
                {
                    return Err(format!("第 {page} 页复制失败，请检查磁盘空间"));
                }
            }
        }
        for (i, v) in parts.iter().enumerate() {
            if fs::rename(tmp.join(&v.name), parent.join(&v.name)).is_err() {
                for done in parts[..i].iter().rev() {
                    if fs::rename(parent.join(&done.name), tmp.join(&done.name)).is_err() {
                        return Err("保存失败，部分分卷未能撤回，请检查同级目录".into());
                    }
                }
                return Err("无法保存分卷，原合集已保留".into());
            }
        }
        let _ = fs::remove_dir(&tmp);
        Ok(parent.join(&parts[0].name))
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
    result
}

#[derive(Serialize, Clone, PartialEq, Debug)]
pub(crate) struct Source {
    label: String,
    folder: String,
    gid: u64,
    total: u32,
    title: String,
}

pub(crate) fn normal_dir(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    meta.is_dir() && !meta.is_symlink()
}

const MERGE_MARKER: &str = ".ehviewer-merge";

fn source(dir: &Path) -> Option<Source> {
    gallery_source(dir, false)
}

fn gallery_source(dir: &Path, merging: bool) -> Option<Source> {
    if !normal_dir(dir) {
        return None;
    }
    let marker = dir.join(SPIDER_INFO_FILENAME);
    let local = dir.join(MERGE_MARKER);
    let (gid, total) = if marker.try_exists().ok()? {
        if !fs::symlink_metadata(&marker).ok()?.is_file() {
            return None;
        }
        let info = SpiderInfo::read(&marker)?;
        if info.gid == 0 || info.pages < 1 {
            return None;
        }
        (info.gid, info.pages as u32)
    } else if local.try_exists().ok()? {
        let meta = fs::symlink_metadata(&local).ok()?;
        if !meta.is_file() || meta.len() > 10 {
            return None;
        }
        (0, fs::read_to_string(local).ok()?.parse::<u32>().ok()?)
    } else if merging {
        // Older split outputs contain only numbered images, no gallery token.
        (0, inspect_pages(dir, None, true).ok()?.len() as u32)
    } else {
        return None;
    };
    if total < 1 || (!merging && total < 2) {
        return None;
    }
    let folder = dir.file_name()?.to_str()?.to_owned();
    let label = dir.parent()?.file_name()?.to_str()?.to_owned();
    let title = folder
        .strip_prefix(&format!("{gid}-"))
        .unwrap_or(&folder)
        .to_owned();
    Some(Source {
        label,
        folder,
        gid,
        total,
        title,
    })
}

fn list(root: &Path) -> Result<Vec<Source>, String> {
    list_sources(root, false)
}

fn list_sources(root: &Path, merging: bool) -> Result<Vec<Source>, String> {
    let mut result = Vec::new();
    if !root.exists() {
        return Ok(result);
    }
    for entry in fs::read_dir(root)
        .map_err(|_| "无法读取下载目录")?
        .flatten()
    {
        let label = entry.path();
        if !normal_dir(&label) {
            continue;
        }
        let Ok(entries) = fs::read_dir(label) else {
            continue;
        };
        for dir in entries.flatten() {
            if dir.file_name().to_string_lossy().starts_with(".merge-") {
                continue;
            }
            if let Some(item) = gallery_source(&dir.path(), merging) {
                result.push(item)
            }
        }
    }
    result.sort_by(|a, b| {
        (a.label != ARCHIVED_LABEL, &a.label, &a.folder).cmp(&(
            b.label != ARCHIVED_LABEL,
            &b.label,
            &b.folder,
        ))
    });
    Ok(result)
}

fn resolve(
    root: &Path,
    label: &str,
    folder: &str,
    gid: u64,
    total: u32,
) -> Result<PathBuf, String> {
    for name in [label, folder] {
        if name.is_empty()
            || name == "."
            || name == ".."
            || name.contains(['/', '\\', ':'])
            || name.ends_with(['.', ' '])
        {
            return Err("目录无效".into());
        }
    }
    let parent = root.join(label);
    let dir = parent.join(folder);
    if !normal_dir(&parent) || !source(&dir).is_some_and(|s| s.gid == gid && s.total == total) {
        return Err("画廊已变化，请重新选择".into());
    }
    Ok(dir)
}

fn root(app: &tauri::AppHandle) -> PathBuf {
    DownloadManager::root_for(&app.state::<AppState>().settings.lock().unwrap())
}

#[tauri::command]
pub(crate) async fn split_sources(app: tauri::AppHandle) -> Result<Vec<Source>, String> {
    let root = root(&app);
    tauri::async_runtime::spawn_blocking(move || list(&root))
        .await
        .map_err(|_| "扫描中断".to_string())?
}

fn page_bytes(dir: &Path, page: u32, total: u32) -> Result<Vec<u8>, String> {
    if page == 0 || page > total {
        return Err("页码无效".into());
    }
    for ext in IMAGE_EXTS {
        let path = dir.join(image_filename(page - 1, ext));
        if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let bytes = fs::read(path).map_err(|_| "图片读取失败")?;
        if super::download::spider::detect_image_ext(&bytes).is_some() {
            return Ok(bytes);
        }
    }
    Err("图片不可用".into())
}

#[tauri::command]
pub(crate) async fn split_thumbnail(
    app: tauri::AppHandle,
    label: String,
    folder: String,
    gid: u64,
    total: u32,
    page: u32,
) -> Result<tauri::ipc::Response, String> {
    let root = root(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let dir = resolve(&root, &label, &folder, gid, total)?;
        page_bytes(&dir, page, total).map(tauri::ipc::Response::new)
    })
    .await
    .map_err(|_| "加载中断".to_string())?
}

#[derive(Serialize)]
pub(crate) struct SplitResult {
    output: String,
    message: String,
}

fn delete_verified(
    dir: &Path,
    gid: u64,
    parts: &[Volume],
    exts: &[String],
) -> Result<(), &'static str> {
    let total = exts.len() as u32;
    let changed = "原合集有变动或额外文件，已保留";
    let parent = dir.parent().ok_or(changed)?;
    if !normal_dir(parent)
        || !source(dir).is_some_and(|s| s.gid == gid && s.total == total)
        || inspect(dir, total).as_deref() != Ok(exts)
        || fs::read_dir(dir).map_err(|_| changed)?.count() != exts.len() + 1
    {
        return Err(changed);
    }
    let mismatch = "分卷校验失败，原合集已保留";
    for (i, v) in parts.iter().enumerate() {
        let folder = parent.join(&v.name);
        if !normal_dir(&folder) {
            return Err(mismatch);
        }
        let end = parts.get(i + 1).map_or(total, |next| next.start - 1);
        for page in v.start..=end {
            let ext = &exts[page as usize - 1];
            let src = dir.join(image_filename(page - 1, ext));
            let dst = folder.join(image_filename(page - v.start, ext));
            if !fs::symlink_metadata(&dst).is_ok_and(|m| m.is_file())
                || fs::read(src).map_err(|_| mismatch)? != fs::read(dst).map_err(|_| mismatch)?
            {
                return Err(mismatch);
            }
        }
    }
    // Never recursively erase a user directory, even if a file appears during verification.
    let incomplete = "原合集未完全删除，请检查原目录";
    for (i, ext) in exts.iter().enumerate() {
        fs::remove_file(dir.join(image_filename(i as u32, ext))).map_err(|_| incomplete)?;
    }
    fs::remove_file(dir.join(if gid == 0 {
        MERGE_MARKER
    } else {
        SPIDER_INFO_FILENAME
    }))
    .map_err(|_| incomplete)?;
    fs::remove_dir(dir).map_err(|_| incomplete)
}

#[tauri::command]
pub(crate) async fn split_gallery(
    app: tauri::AppHandle,
    label: String,
    folder: String,
    gid: u64,
    parts: Vec<Volume>,
    total: u32,
    delete_original: Option<bool>,
) -> Result<SplitResult, String> {
    let db = app.state::<AppState>().db.clone();
    let root = root(&app);
    tauri::async_runtime::spawn_blocking(move || {
        let dir = resolve(&root, &label, &folder, gid, total)?;
        let extensions = inspect(&dir, total)?;
        let output = copy_volumes(&dir, gid, &parts, &extensions)?
            .to_string_lossy()
            .into_owned();
        let status = if delete_original.unwrap_or(false) {
            match delete_verified(&dir, gid, &parts, &extensions) {
                Ok(()) if gid == 0 => "原合集已删除",
                Ok(()) => match db.get_download(gid) {
                    Ok(Some(record)) if Path::new(&record.dir) == dir => {
                        if db.delete_download(gid).is_err() {
                            "原合集已删除，下载记录清理失败"
                        } else {
                            "原合集已删除"
                        }
                    }
                    Err(_) => "原合集已删除，下载记录检查失败",
                    _ => "原合集已删除",
                },
                Err(reason) => reason,
            }
        } else {
            "原合集已保留"
        };
        Ok(SplitResult {
            output,
            message: format!("已拆分，{status}"),
        })
    })
    .await
    .map_err(|_| "拆分任务中断".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    fn vol(start: u32, name: &str) -> Volume {
        Volume {
            start,
            name: name.into(),
        }
    }
    #[test]
    fn archived_original_and_renamed_without_queue() {
        let root = std::env::temp_dir().join(format!("ehv-source-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        for (label, folder) in [
            ("默认", "7-other"),
            ("已完成", "7-original"),
            ("已完成", "[作者] 新名"),
        ] {
            let d = root.join(label).join(folder);
            fs::create_dir_all(&d).unwrap();
            SpiderInfo {
                gid: 7,
                pages: 3,
                ..Default::default()
            }
            .write(&d.join(SPIDER_INFO_FILENAME))
            .unwrap();
            assert_eq!(resolve(&root, label, folder, 7, 3).unwrap(), d);
        }
        fs::create_dir(root.join("已完成/其他文件")).unwrap();
        let renamed = resolve(&root, "已完成", "[作者] 新名", 7, 3).unwrap();
        fs::write(renamed.join("00000002.gif"), b"GIF89a").unwrap();
        assert_eq!(page_bytes(&renamed, 2, 3).unwrap(), b"GIF89a");
        for n in [0, 1, 4] {
            assert!(page_bytes(&renamed, n, 3).is_err());
        }
        let items = list(&root).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].label, "已完成");
        assert!(items.iter().any(|i| i.title == "original"));
        assert!(items.iter().any(|i| i.title == "[作者] 新名"));
        assert!(resolve(&root, "已完成", "7-original", 8, 3).is_err());
        assert!(resolve(&root, "已完成", "../默认/7-other", 7, 3).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn invalid_plans() {
        for pair in [
            [vol(1, "A"), vol(2, "a")],
            [vol(1, "A"), vol(2, "../x")],
            [vol(1, "A"), vol(1, "B")],
            [vol(1, "A"), vol(4, "B")],
            [vol(1, "A"), vol(2, "NUL.jpg")],
        ] {
            assert!(validate(&pair, 3).is_err())
        }
    }
    #[test]
    fn copy_preserves_source_and_restarts_numbering() {
        let root = std::env::temp_dir().join(format!("ehv-split-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let dir = root.join("7-demo");
        fs::create_dir(&dir).unwrap();
        for (i, ext) in ["jpg", "png", "webp"].iter().enumerate() {
            fs::write(dir.join(image_filename(i as u32, ext)), [i as u8]).unwrap()
        }
        let exts = inspect(&dir, 3).unwrap();
        let plan = [vol(1, "甲"), vol(3, "乙")];
        let a = copy_volumes(&dir, 7, &plan, &exts).unwrap();
        assert_eq!(fs::read(root.join("乙/00000001.webp")).unwrap(), [2]);
        assert_eq!(fs::read(root.join("甲/00000002.png")).unwrap(), [1]);
        assert_eq!(a, root.join("甲"));
        assert!(copy_volumes(&dir, 7, &plan, &exts).is_err());
        assert!(copy_volumes(&dir, 7, &[vol(1, "新卷"), vol(2, "7-demo")], &exts).is_err());
        assert_eq!(inspect(&dir, 3).unwrap(), exts);
        fs::remove_file(dir.join("00000002.png")).unwrap();
        assert!(inspect(&dir, 3).is_err());
        assert!(copy_volumes(&dir, 7, &[vol(1, "新卷"), vol(2, "末卷")], &exts).is_err());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 3);
        fs::remove_dir_all(root).unwrap()
    }

    #[test]
    fn delete_only_after_full_verification() {
        let root = std::env::temp_dir().join(format!("ehv-verify-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let d = root.join("合集");
        fs::create_dir(&d).unwrap();
        SpiderInfo {
            gid: 7,
            pages: 2,
            ..Default::default()
        }
        .write(&d.join(SPIDER_INFO_FILENAME))
        .unwrap();
        for i in 0..2 {
            fs::write(d.join(image_filename(i, "jpg")), [i as u8]).unwrap();
        }
        let plan = [vol(1, "一"), vol(2, "二")];
        let exts = inspect(&d, 2).unwrap();
        copy_volumes(&d, 7, &plan, &exts).unwrap();
        let dst = root.join("二/00000001.jpg");
        fs::write(&dst, [9]).unwrap();
        assert!(delete_verified(&d, 7, &plan, &exts).is_err());
        fs::write(&dst, [1]).unwrap();
        fs::write(d.join("notes"), [1]).unwrap();
        assert!(delete_verified(&d, 7, &plan, &exts).is_err());
        assert_eq!(inspect(&d, 2).unwrap(), exts);
        fs::remove_file(d.join("notes")).unwrap();
        delete_verified(&d, 7, &plan, &exts).unwrap();
        assert!(!d.exists());
        assert_eq!(fs::read(dst).unwrap(), [1]);
        fs::remove_dir_all(root).unwrap();
    }
}
