use super::{Db, SpiderInfo, SPIDER_INFO_FILENAME};
use std::path::Path;

pub(super) fn migrate(
    db: &Db,
    root: &Path,
    revision: u64,
    force: bool,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    if !db.seed_index(revision, force)? || db.history_imported()? {
        return Ok(());
    }
    let rows = collect(root, || db.current_scan(revision))?;
    db.import_history(revision, &rows, true)?;
    Ok(())
}

pub(super) fn collect(
    root: &Path,
    active: impl Fn() -> bool,
) -> std::io::Result<Vec<(u64, std::path::PathBuf, i32)>> {
    let mut batch = Vec::new();
    for label in std::fs::read_dir(root)? {
        let label = label?;
        if !label.file_type()?.is_dir() {
            continue;
        }
        for gallery in std::fs::read_dir(label.path())? {
            if !active() {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            let gallery = gallery?;
            if !gallery.file_type()?.is_dir() {
                continue;
            }
            let path = gallery.path();
            let marker = path.join(SPIDER_INFO_FILENAME);
            if !marker
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() < 1024 * 1024)
            {
                continue;
            }
            if let Some(info) = SpiderInfo::read(&marker) {
                if info.gid > 0 && info.pages > 0 {
                    batch.push((info.gid, path, info.pages));
                }
            }
        }
    }
    Ok(batch)
}
