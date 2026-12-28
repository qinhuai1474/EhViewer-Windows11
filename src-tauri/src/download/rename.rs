use super::*;
use crate::split::normal_dir;
use naming::{RenameEntry, RenameReport};
use std::fs;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Action {
    from: PathBuf,
    to: PathBuf,
    pub(super) row: usize,
    queued: Option<u64>,
    marker: Option<u64>,
}

#[derive(Default)]
pub(super) struct Plan {
    pub moves: Vec<Action>,
    pub report: RenameReport,
}

fn path_key(path: &Path) -> String {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
    path.to_string_lossy().to_lowercase()
}

fn location(root: &Path, r: &DownloadRecord) -> PathBuf {
    if r.dir.is_empty() {
        gallery_download_path(root, &r.label, r.gid, &r.title)
    } else {
        PathBuf::from(&r.dir)
    }
}

fn busy(r: &DownloadRecord) -> bool {
    matches!(
        DownloadState::from_i32(r.state),
        DownloadState::Download | DownloadState::Wait
    )
}

impl Action {
    pub fn apply(self, db: &Db, running: Option<u64>, report: &mut RenameReport) {
        let entry = &mut report.entries[self.row];
        let result = (|| {
            if !normal_dir(&self.from) {
                return Err("目录已变化".into());
            }
            if let Some(id) = self.queued {
                let r = db
                    .get_download(id)
                    .map_err(|_| "读取任务失败")?
                    .ok_or("任务已变化")?;
                if running == Some(id)
                    || busy(&r)
                    || (!r.dir.is_empty() && path_key(Path::new(&r.dir)) != path_key(&self.from))
                {
                    return Err("任务已变化".into());
                }
            }
            folders::move_then(&self.from, &self.to, || {
                if let Some(id) = self.queued {
                    db.renamed(id, &self.to)
                } else if let Some(id) = self.marker {
                    db.rename_index_path(id, &self.from, &self.to)
                } else {
                    Ok(())
                }
            })
        })();
        if let Err(reason) = result {
            entry.status = "failed".into();
            entry.reason = Some(reason);
            report.renamed -= 1;
            report.failed += 1;
        }
    }
}

pub(super) fn plan(db: &Db, s: &Settings) -> Result<Plan, String> {
    let downloads = DownloadManager::root_for(s);
    let root = if s.rename_scan_dir.trim().is_empty() {
        downloads.clone()
    } else {
        PathBuf::from(s.rename_scan_dir.trim())
    };
    if !root.is_absolute() || !normal_dir(&root) {
        return Err("请选择有效的扫描目录".into());
    }
    let records = db.list_downloads().map_err(|_| "读取任务失败")?;
    let paths = records
        .iter()
        .map(|r| (path_key(&location(&downloads, r)), r))
        .collect();
    let terms = if s.rename_filter_terms.is_empty() {
        naming::default_filter_terms()
    } else {
        s.rename_filter_terms.clone()
    };
    let mut scan = Scan {
        root: &root,
        all: s.rename_scan_all,
        paths,
        filter: naming::Filter::new(&terms).with_authors(&s.favorite_authors),
        plan: Plan::default(),
    };
    scan.walk(&root)?;
    Ok(scan.plan)
}

struct Scan<'a> {
    root: &'a Path,
    all: bool,
    paths: HashMap<String, &'a DownloadRecord>,
    filter: naming::Filter,
    plan: Plan,
}

impl Scan<'_> {
    fn walk(&mut self, dir: &Path) -> Result<bool, String> {
        let mut children = Vec::new();
        let mut image = false;
        let mut marked = false;
        for item in fs::read_dir(dir).map_err(|_| "无法读取扫描目录或其子目录")? {
            let item = item.map_err(|_| "无法读取目录项")?;
            let ty = item.file_type().map_err(|_| "无法检查目录项")?;
            if ty.is_dir() && normal_dir(&item.path()) {
                children.push(item.path());
            }
            if ty.is_file() {
                marked |= item.file_name() == SPIDER_INFO_FILENAME;
                if !image && self.all {
                    image = item
                        .path()
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|ext| {
                            spider::IMAGE_EXTS
                                .iter()
                                .any(|e| e.eq_ignore_ascii_case(ext))
                        });
                }
            }
        }
        children.sort();
        let mut used = HashSet::new();
        let mut nested = false;
        for child in children {
            let Some(name) = child.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let parsed = naming::parse_old_folder_name(name);
            let gallery = if self.all {
                self.walk(&child)?
            } else if parsed.is_some() {
                child
                    .join(SPIDER_INFO_FILENAME)
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_file())
            } else {
                self.walk(&child)?;
                false
            };
            if !gallery {
                continue;
            }
            nested = true;
            self.add(&child, name, parsed, &mut used);
        }
        // A cover image in a category folder does not make it a gallery.
        Ok(marked || (image && !nested))
    }

    fn add(
        &mut self,
        path: &Path,
        name: &str,
        parsed: Option<(u64, &str)>,
        used: &mut HashSet<String>,
    ) {
        let marker = path.join(SPIDER_INFO_FILENAME);
        let id = marker
            .symlink_metadata()
            .ok()
            .filter(|m| m.is_file() && m.len() < 1024 * 1024)
            .and_then(|_| SpiderInfo::read(&marker))
            .map(|m| m.gid)
            .filter(|id| *id > 0);
        let rec = self.paths.get(&path_key(path)).copied();
        let parsed = parsed.filter(|(gid, _)| id.is_none_or(|v| v == *gid));
        let gid = rec
            .map(|r| r.gid)
            .or(id)
            .or(parsed.map(|p| p.0))
            .unwrap_or_default();
        let folder = parsed.map_or(name, |p| p.1);
        let (original, artist, language) = rename_source(folder, rec);
        let title = if parsed.is_none() { folder } else { original };
        let artist = artist.or_else(|| {
            if parsed.is_none() {
                self.filter.existing_credit(name)
            } else {
                None
            }
        });
        let circle = rec.and_then(|r| opt_str(&r.group));
        let mut entry = RenameEntry {
            gid,
            old_name: path
                .strip_prefix(self.root)
                .unwrap_or(path)
                .to_string_lossy()
                .into_owned(),
            new_name: String::new(),
            collision: 0,
            status: "skipped".into(),
            reason: None,
        };
        let result = self
            .filter
            .plan_with_circle(title, artist, circle, language);
        let report = &mut self.plan.report;
        if rec.is_some_and(busy) {
            entry.reason = Some("下载或等待中".into());
        } else if rec.is_some_and(|r| id.is_some_and(|v| r.gid != v)) {
            entry.reason = Some("画廊编号不符".into());
        } else {
            match result {
                Err(e) => entry.reason = Some(e.to_string()),
                Ok(base) => {
                    let mut candidate = base.clone();
                    let mut n = 0;
                    loop {
                        let key = candidate.to_lowercase();
                        if key == name.to_lowercase() {
                            entry.reason = Some("重命名无变化跳过".into());
                            break;
                        }
                        let to = path.with_file_name(&candidate);
                        if !used.contains(&key)
                            && to
                                .symlink_metadata()
                                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                        {
                            used.insert(key);
                            entry.collision = n;
                            entry.new_name = candidate;
                            entry.status = "renamed".into();
                            self.plan.moves.push(Action {
                                from: path.to_owned(),
                                to,
                                row: report.entries.len(),
                                queued: rec.map(|r| r.gid),
                                marker: id,
                            });
                            break;
                        }
                        if !used.contains(&key) && to.symlink_metadata().is_err() {
                            entry.reason = Some("无法检查目标名称".into());
                            break;
                        }
                        n += 1;
                        candidate = format!("{base} {n}");
                    }
                }
            }
        }
        if entry.status == "renamed" {
            report.renamed += 1
        } else {
            report.skipped += 1
        }
        report.entries.push(entry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn test_root(name: &str) -> (PathBuf, Db, Settings) {
        let root = std::env::temp_dir().join(format!("gallery-scan-{name}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let db = Db::open(Path::new(":memory:")).unwrap();
        let settings = Settings {
            rename_scan_dir: root.to_string_lossy().into(),
            ..Default::default()
        };
        (root, db, settings)
    }
    fn gallery(root: &Path, name: &str, gid: Option<u64>) -> PathBuf {
        let p = root.join(name);
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("page.JPG"), b"fixture").unwrap();
        if let Some(gid) = gid {
            SpiderInfo {
                gid,
                pages: 1,
                ..Default::default()
            }
            .write(&p.join(SPIDER_INFO_FILENAME))
            .unwrap()
        }
        p
    }
    fn run(db: &Db, mut p: Plan) {
        for m in p.moves {
            m.apply(db, None, &mut p.report);
        }
        assert_eq!(p.report.failed, 0);
    }
    #[test]
    fn all_includes_filtered_and_unmarked_and_is_repeatable() {
        let (root, db, mut s) = test_root("all");
        let old = gallery(&root, "A/1234567-Work [120P]", Some(1234567));
        let filtered = gallery(&root, "B/[Author] Work [120P]", Some(1234568));
        let local = gallery(&root, "C/Work [120P]", None);
        gallery(&root, "D/Work", None);
        fs::create_dir(root.join("Notes [120P]")).unwrap();
        assert_eq!(plan(&db, &s).unwrap().moves.len(), 1);
        s.rename_scan_all = true;
        let p = plan(&db, &s).unwrap();
        assert_eq!(p.moves.len(), 3);
        assert_eq!(p.report.skipped, 1);
        assert!(old.exists() && filtered.exists() && local.exists());
        run(&db, p);
        for name in ["A/Work", "B/[Author] Work", "C/Work", "D/Work"] {
            assert_eq!(
                fs::read(root.join(name).join("page.JPG")).unwrap(),
                b"fixture"
            );
        }
        assert!(root.join("Notes [120P]").exists());
        assert!(plan(&db, &s).unwrap().moves.is_empty());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn animated_copy_keeps_original_and_numbered_sibling() {
        let (root, db, mut s) = test_root("animated-copy");
        s.rename_scan_all = true;
        let original = gallery(&root, "[Artist] Book Vol. 2 2020-2025", None);
        let copy = gallery(&root, "[Artist] Book Vol. 2 2020-2025 Animated WebP", None);
        fs::write(copy.join("page.JPG"), b"animated").unwrap();
        let p = plan(&db, &s).unwrap();
        assert_eq!(p.moves.len(), 1);
        let new = root.join("[Artist] Book Vol. 2 2020-2025 1");
        assert_eq!(p.moves[0].to, new);
        assert_eq!(p.report.entries[p.moves[0].row].collision, 1);
        assert!(p.report.entries.iter().any(|e| e.reason.as_deref()==Some("重命名无变化跳过")));
        fs::create_dir(&new).unwrap();
        let second = plan(&db,&s).unwrap();
        assert_eq!(second.report.entries[second.moves[0].row].collision, 2);
        fs::remove_dir(&new).unwrap();
        run(&db, p);
        assert_eq!(fs::read(original.join("page.JPG")).unwrap(), b"fixture");
        assert_eq!(fs::read(new.join("page.JPG")).unwrap(), b"animated");
        assert!(plan(&db, &s).unwrap().moves.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn collisions_and_off_queue_copies_do_not_remove_another_task() {
        let (root, db, mut s) = test_root("copy");
        s.rename_scan_all = true;
        let a = gallery(&root, "A/1234567-Work [120P]", Some(1234567));
        let b = gallery(&root, "B/1234567-Work [120P]", Some(1234567));
        gallery(&root, "B/Work", None);
        let rec = DownloadRecord {
            gid: 1234567,
            title: "Work".into(),
            dir: a.to_string_lossy().into_owned(),
            state: DownloadState::Wait.as_i32(),
            total: 1,
            complete: 0,
            token: String::new(),
            label: String::new(),
            artist: "Writer".into(),
            artist_from_tag: true,
            language: String::new(),
            group: String::new(),
            thumb: String::new(),
            url: String::new(),
        };
        db.upsert_download(&rec).unwrap();
        let p = plan(&db, &s).unwrap();
        assert_eq!(p.moves.len(), 1);
        run(&db, p);
        assert!(a.exists() && !b.exists() && root.join("B/Work 1").exists());
        assert!(db.get_download(1234567).unwrap().is_some());
        db.finish_download(1234567).unwrap();
        run(&db, plan(&db, &s).unwrap());
        assert!(root.join("A/[Writer] Work").exists());
        assert!(db.get_download(1234567).unwrap().is_none());
        fs::remove_dir_all(root).unwrap();
    }
}
