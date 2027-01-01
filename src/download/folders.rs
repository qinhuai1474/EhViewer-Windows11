use super::*;
use std::fs;

/// Keep both names intact if a competing operation prevents rollback.
pub(super) fn move_then(
    old: &Path,
    new: &Path,
    commit: impl FnOnce() -> rusqlite::Result<()>,
) -> Result<(), String> {
    if new.try_exists().map_err(|_| "无法检查目标目录")? {
        return Err("目标目录已存在".into());
    }
    if let Some(parent) = new.parent() {
        fs::create_dir_all(parent).map_err(|_| "无法创建目标目录")?;
    }
    fs::rename(old, new).map_err(|_| "无法移动目录，请检查占用或磁盘位置")?;
    if commit().is_err() {
        if !matches!(old.try_exists(), Ok(false)) || fs::rename(new, old).is_err() {
            return Err("记录更新失败，目录未能还原，请检查新旧目录".into());
        }
        return Err("记录更新失败，已还原目录".into());
    }
    Ok(())
}

pub(super) fn relocate_gallery_dir(db: &Db, gid: u64, old: &Path, new: &Path) -> bool {
    old != new
        && old.is_dir()
        && move_then(old, new, || db.move_task(gid, &new.to_string_lossy(), None)).is_ok()
}

fn location(root: &Path, rec: &DownloadRecord) -> PathBuf {
    if rec.dir.is_empty() {
        gallery_download_path(root, &rec.label, rec.gid, &rec.title)
    } else {
        PathBuf::from(&rec.dir)
    }
}

pub(super) fn relabel(db: &Db, root: &Path, gid: u64, label: &str) -> Result<(), String> {
    let rec = db
        .get_download(gid)
        .map_err(|_| "读取记录失败")?
        .ok_or("下载记录不存在")?;
    let old = location(root, &rec);
    let new = gallery_download_path(root, label, gid, &rec.title);
    let commit = || db.move_task(gid, &new.to_string_lossy(), Some(label));
    if old == new || !old.try_exists().map_err(|_| "无法读取下载目录")? {
        return commit().map_err(|_| "更新下载记录失败".into());
    }
    if !old.is_dir() {
        return Err("下载目录无效".into());
    }
    move_then(&old, &new, commit)
}

pub(super) fn remove(db: &Db, root: &Path, gid: u64, erase: bool) -> Result<(), String> {
    if erase {
        if let Some(rec) = db.get_download(gid).map_err(|_| "读取记录失败")? {
            let path = location(root, &rec);
            if path.try_exists().map_err(|_| "无法检查下载目录")? {
                let name = gallery_dir_name(gid, &rec.title);
                let in_root = root
                    .canonicalize()
                    .ok()
                    .zip(path.canonicalize().ok())
                    .is_some_and(|(base, dir)| dir.starts_with(&base) && dir != base);
                if !in_root
                    || path.file_name() != Some(std::ffi::OsStr::new(&name))
                    || !path.is_dir()
                    || path.is_symlink()
                {
                    return Err("目录与下载记录不符，已保留记录".into());
                }
                fs::remove_dir_all(&path)
                    .map_err(|_| "文件未能全部删除，已保留记录，请检查文件占用后重试")?;
            }
            return db
                .removed_folder(gid, &path, true)
                .map_err(|_| "移除下载记录失败".into());
        }
    }
    db.delete_download(gid)
        .map_err(|_| "移除下载记录失败".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::DownloadRecord;

    #[test]
    fn remove_rejects_folder_outside_download_root() {
        let base = std::env::temp_dir().join(format!("eh_folders_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let root = base.join("downloads");
        let outside = base.join("outside");
        let name = gallery_dir_name(42, "Sample");
        let valid_dir = root.join(&name);
        let foreign_dir = outside.join(&name);
        fs::create_dir_all(&valid_dir).unwrap();
        fs::create_dir_all(&foreign_dir).unwrap();

        let db = Db::open(Path::new(":memory:")).unwrap();
        let mut rec = DownloadRecord {
            gid: 42,
            token: "abc".into(),
            title: "Sample".into(),
            label: String::new(),
            artist: String::new(),
            artist_from_tag: false,
            language: String::new(),
            group: String::new(),
            thumb: String::new(),
            state: 0,
            total: 1,
            complete: 1,
            dir: foreign_dir.to_string_lossy().into_owned(),
            url: String::new(),
        };
        db.upsert_download(&rec).unwrap();
        assert!(remove(&db, &root, 42, true).is_err());
        assert!(foreign_dir.is_dir());
        assert!(db.get_download(42).unwrap().is_some());

        rec.dir = valid_dir.to_string_lossy().into_owned();
        db.upsert_download(&rec).unwrap();
        assert!(remove(&db, &root, 42, true).is_ok());
        assert!(!valid_dir.exists());
        assert!(db.get_download(42).unwrap().is_none());

        let _ = fs::remove_dir_all(&base);
    }
}
