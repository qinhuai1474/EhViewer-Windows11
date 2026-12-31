use super::{
    db::{DownloadRecord, HistoryEntry, Orientation},
    download::spider::gallery_download_path,
    preserve_local_secrets, record_from_json,
    settings::Settings,
    Db, DownloadManager,
};
use serde_json::Value;
use std::{collections::HashSet, fs, path::Path};

pub struct Bundle {
    pub full: bool,
    pub records: Vec<DownloadRecord>,
    pub progress: Vec<(u64, u32)>,
    history: Option<Vec<HistoryEntry>>,
    orientations: Option<Vec<Orientation>>,
    settings: Settings,
}

fn id(row: &Value) -> Result<u64, String> {
    row["gid"]
        .as_u64()
        .filter(|n| *n > 0 && *n <= i64::MAX as u64)
        .ok_or_else(|| "备份中的画廊编号无效".into())
}

fn valid_folder(folder: &str) -> bool {
    if folder.is_empty() {
        return true;
    }
    let parts: Vec<_> = folder.split(['/', '\\']).collect();
    parts.len() <= 2
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.encode_utf16().count() <= 255
                && !p.ends_with(['.', ' '])
                && !p.contains([':', '*', '?', '"', '<', '>', '|'])
                && !p.chars().any(char::is_control)
        })
}

impl Bundle {
    pub fn preview(&self, current: usize) -> String {
        if !self.full {
            return "导入偏好？保留登录、作者和本机记录".into();
        }
        let count = |n: Option<usize>| n.map_or("保留".into(), |v| v.to_string());
        format!(
            "替换当前 {} 条下载？恢复下载 {}、阅读进度 {}、已下载索引 {}、方向记录 {}。图片不变",
            current,
            self.records.len(),
            self.progress.len(),
            count(self.history.as_ref().map(Vec::len)),
            count(self.orientations.as_ref().map(Vec::len))
        )
    }

    pub fn parse(payload: Value) -> Result<Self, String> {
        let full = match (
            payload.get("version"),
            payload.get("contains_sensitive_data"),
        ) {
            (Some(v), Some(Value::Bool(flag))) if v.as_u64() == Some(2) => *flag,
            (None, None) => true,
            (Some(v), None) if v.as_u64() == Some(1) => true,
            _ => return Err("备份版本或敏感数据标记无效".into()),
        };
        let raw = &payload["settings"];
        if !raw["site"].as_u64().is_some_and(|s| s <= 1) {
            return Err("备份缺少有效的站点设置".into());
        }
        if !raw["config"].is_object()
            || (full && !raw["session_cookies"].is_array())
            || (payload["version"] == 2 && raw["settings_version"].as_u64().is_none())
        {
            return Err("备份设置不完整，未导入".into());
        }
        let mut settings: Settings =
            serde_json::from_value(raw.clone()).map_err(|_| "设置格式错误")?;
        settings.apply_migrations();
        let downloads = payload["downloads"].as_array().ok_or("下载列表格式错误")?;
        let reading = payload["reading_progress"]
            .as_array()
            .ok_or("阅读记录格式错误")?;
        if !full && (!downloads.is_empty() || !reading.is_empty()) {
            return Err("偏好备份不应包含下载或阅读记录".into());
        }
        let mut records = Vec::new();
        let mut seen = HashSet::new();
        let root = DownloadManager::root_for(&settings);
        for row in downloads {
            let gid = id(row)?;
            let valid_state = matches!(
                row["state"].as_str(),
                Some("none" | "wait" | "downloading" | "finished" | "failed" | "paused")
            ) || matches!(row["state"].as_u64(), Some(0..=5));
            let total = row["total"].as_u64().ok_or("缺少下载总页数")?;
            if !seen.insert(gid)
                || !valid_state
                || total == 0
                || total > u32::MAX as u64
                || !row["complete"].as_u64().is_some_and(|n| n <= total)
                || ["title", "token"]
                    .iter()
                    .any(|k| !row[*k].as_str().is_some_and(|s| !s.trim().is_empty()))
                || [
                    "label", "artist", "language", "group", "thumb", "dir", "url",
                ]
                .iter()
                .any(|k| row.get(*k).is_some_and(|v| !v.is_string()))
            {
                return Err("下载记录不完整、重复或字段无效，未导入".into());
            }
            let mut rec = record_from_json(row).ok_or("下载记录错误")?;
            // Only reconnect the expected gallery folder. Never trust an arbitrary backup path.
            if !rec.dir.is_empty() {
                let expected = gallery_download_path(&root, &rec.label, gid, &rec.title);
                rec.dir = if expected.is_dir()
                    && expected.canonicalize().is_ok_and(|dir| {
                        root.canonicalize()
                            .is_ok_and(|base| dir.starts_with(&base) && dir != base)
                    }) {
                    expected.to_string_lossy().into_owned()
                } else {
                    String::new()
                };
            }
            records.push(rec);
        }
        seen.clear();
        let mut progress = Vec::new();
        for row in reading {
            let gid = id(row)?;
            if !seen.insert(gid) {
                return Err("阅读记录重复".into());
            }
            let page = row["page"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("阅读页码无效")?;
            progress.push((gid, page));
        }
        let mut history = None;
        let mut orientations = None;
        if let Some(v) = payload.get("downloaded_history") {
            if !v.as_array().is_some_and(|a| a.iter().all(Value::is_object)) {
                return Err("已下载索引格式错误".into());
            }
            let rows: Vec<HistoryEntry> =
                serde_json::from_value(v.clone()).map_err(|_| "已下载索引格式错误")?;
            seen.clear();
            for row in &rows {
                if !full
                    || row.gid == 0
                    || row.gid > i64::MAX as u64
                    || !seen.insert(row.gid)
                    || row.pages == 0
                    || row.pages > i32::MAX as u32
                    || row
                        .completed
                        .is_some_and(|t| !(0..=253402300799).contains(&t))
                    || row.title.contains('\0')
                    || row.title.len() > 65536
                    || !valid_folder(&row.folder)
                {
                    return Err("已下载索引无效或重复".into());
                }
            }
            history = Some(rows);
        }
        if let Some(v) = payload.get("reader_orientation") {
            if !v.as_array().is_some_and(|a| a.iter().all(Value::is_object)) {
                return Err("方向记录格式错误".into());
            }
            let rows: Vec<Orientation> =
                serde_json::from_value(v.clone()).map_err(|_| "方向记录格式错误")?;
            let mut keys = HashSet::new();
            for row in &rows {
                // Viewer page indices start at zero. Rotation is measured in quarter turns.
                if !full
                    || row.gid == 0
                    || row.gid > i64::MAX as u64
                    || row.rotation > 3
                    || row.page >= i32::MAX as u32
                    || !keys.insert((row.gid, row.page))
                {
                    return Err("方向记录无效或重复".into());
                }
            }
            orientations = Some(rows);
        }
        if !full && (history.is_some() || orientations.is_some()) {
            return Err("偏好不能包含历史或方向记录".into());
        }
        Ok(Self {
            history,
            orientations,
            full,
            records,
            progress,
            settings,
        })
    }

    pub fn restore(
        mut self,
        db: &Db,
        path: &Path,
        current: &Settings,
        confirmed: Option<usize>,
    ) -> Result<Settings, String> {
        if !self.full {
            preserve_local_secrets(&mut self.settings, current);
        }
        let staged = path.with_extension("import.tmp");
        let previous = path.with_extension("import.previous");
        if previous.exists() {
            return Err("检测到上次未完成的导入，请先检查配置备份".into());
        }
        if self.settings.save(&staged).is_err() {
            let _ = fs::remove_file(&staged);
            return Err("无法暂存设置，未导入".into());
        }
        let had_file = path.exists();
        let mut replaced = false;
        let mut swap = || -> anyhow::Result<()> {
            if had_file {
                fs::copy(path, &previous)?;
            }
            fs::rename(&staged, path)?;
            replaced = true;
            Ok(())
        };
        let result = if self.full {
            db.restore_backup(
                &self.records,
                &self.progress,
                self.history.as_deref(),
                self.orientations.as_deref(),
                confirmed,
                swap,
            )
        } else {
            swap()
        };
        if result.is_err() {
            let _ = fs::remove_file(staged);
            if replaced {
                let undo = if had_file {
                    fs::rename(&previous, path)
                } else {
                    fs::remove_file(path)
                };
                if undo.is_err() {
                    return Err("数据库已回滚，配置恢复失败，请检查配置备份".into());
                }
            } else if had_file {
                let _ = fs::remove_file(previous);
            }
            return Err("导入失败或队列已变化，未替换下载记录，请重新选择备份".into());
        }
        if had_file {
            let _ = fs::remove_file(previous);
        }
        Ok(self.settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "version":2, "contains_sensitive_data":true, "settings":Settings::default(),
            "downloads":[{"gid":7,"token":"demo","title":"Sample","label":"A","artist":"Art",
                "language":"L","group":"G","state":"failed","total":10,"complete":3,
                "url":"https://example.invalid/g/7/demo/","thumb":"sample"}],
            "reading_progress":[{"gid":7,"page":4}]
        })
    }

    fn database() -> Db {
        Db::open(Path::new(":memory:")).unwrap()
    }

    #[test]
    fn reject_invalid_or_duplicate_records_before_writing() {
        for (field, value) in [
            ("gid", json!(0)),
            ("token", json!("")),
            ("complete", json!(11)),
            ("state", json!("invalid")),
            ("total", json!(4294967296u64)),
        ] {
            let mut v = sample();
            v["downloads"][0][field] = value;
            assert!(Bundle::parse(v).is_err());
        }
        let mut v = sample();
        let duplicate = v["downloads"][0].clone();
        v["downloads"].as_array_mut().unwrap().push(duplicate);
        assert!(Bundle::parse(v).is_err());
        let mut v = sample();
        v["reading_progress"][0]["page"] = json!(-1);
        assert!(Bundle::parse(v).is_err());
        let mut v = sample();
        v["contains_sensitive_data"] = Value::Null;
        assert!(Bundle::parse(v).is_err());
    }

    #[test]
    fn rejects_invalid_index_and_orientation_before_restore() {
        let history = json!({"gid":9,"title":"Book","folder":"label/book","pages":5,"completed":null,"verified":false});
        let orientation = json!({"gid":9,"page":0,"rotation":1,"flip":true});
        for (key, row, field, bad) in [
            ("downloaded_history", &history, "folder", json!("../book")),
            ("downloaded_history", &history, "folder", json!("X:\\book")),
            ("downloaded_history", &history, "verified", json!(1)),
            ("downloaded_history", &history, "pages", json!(-1)),
            ("reader_orientation", &orientation, "rotation", json!(4)),
            ("reader_orientation", &orientation, "flip", json!(1)),
            ("reader_orientation", &orientation, "page", json!(-1)),
            ("reader_orientation", &orientation, "gid", json!(0)),
        ] {
            let mut v = sample();
            v[key] = json!([row, row]);
            assert!(Bundle::parse(v.clone()).is_err());
            v[key] = json!([row]);
            v[key][0][field] = bad;
            assert!(Bundle::parse(v).is_err());
        }
    }

    #[test]
    fn legacy_full_backup_and_incomplete_settings() {
        let mut v = sample();
        v["version"] = json!(1);
        v.as_object_mut().unwrap().remove("contains_sensitive_data");
        assert!(Bundle::parse(v).unwrap().full);
        let mut v = sample();
        v["settings"] = json!({"site":0});
        assert!(Bundle::parse(v).is_err());
    }

    #[test]
    fn paused_backup_round_trip() {
        let mut v = sample();
        v["downloads"][0]["state"] = json!("paused");
        let b = Bundle::parse(v).unwrap();
        let db = database();
        db.restore_backup(&b.records, &[], None, None, Some(0), || Ok(()))
            .unwrap();
        let rec = db.get_download(7).unwrap().unwrap();
        assert_eq!(crate::db::DownloadDto::from(&rec).state, "paused");
        db.resume_download(7).unwrap();
        assert_eq!(db.get_download(7).unwrap().unwrap().complete, 3);
    }

    #[test]
    fn resume_changes_only_state() {
        let db = database();
        let mut r = Bundle::parse(sample()).unwrap().records.remove(0);
        r.dir = "sample-folder".into();
        db.upsert_download(&r).unwrap();
        db.resume_download(7).unwrap();
        r.state = crate::db::DownloadState::Wait.as_i32();
        let dto =
            |x: &DownloadRecord| serde_json::to_value(crate::db::DownloadDto::from(x)).unwrap();
        assert_eq!(dto(&r), dto(&db.get_download(7).unwrap().unwrap()));
        assert!(db.resume_download(999).is_err());
    }

    #[test]
    fn rollback_restores_queue_and_progress_on_late_failure() {
        let db = database();
        let b = Bundle::parse(sample()).unwrap();
        let mut old = b.records[0].clone();
        old.gid = 42;
        db.upsert_download(&old).unwrap();
        db.save_reading_progress(7, 8).unwrap();
        db.import_history(0, &[(42, "label/old".into(), 9)], true)
            .unwrap();
        db.set_orientation(42, 0, 2, true).unwrap();
        assert!(db
            .restore_backup(
                &b.records,
                &b.progress,
                Some(&[]),
                Some(&[]),
                Some(1),
                || anyhow::bail!("mock error")
            )
            .is_err());
        assert_eq!(db.list_downloads().unwrap()[0].gid, 42);
        assert!(db.get_download(7).unwrap().is_none());
        assert_eq!(db.get_reading_progress(7).unwrap(), 8);
        assert_eq!(db.history_hits(vec![42]).unwrap(), [42]);
        assert_eq!(db.orientations(42).unwrap()[&0], (2, true));
        for confirmation in [None, Some(0)] {
            assert!(db
                .restore_backup(&[], &[], None, None, confirmation, || Ok(()))
                .is_err());
            assert!(db.get_download(42).unwrap().is_some());
        }
        db.restore_backup(&[], &[], Some(&[]), Some(&[]), Some(1), || Ok(()))
            .unwrap();
        assert_eq!(db.index_stats().unwrap().0, 0);
        assert!(db.orientations(42).unwrap().is_empty());
        assert!(db.list_downloads().unwrap().is_empty());
    }

    #[test]
    fn full_and_portable_import_round_trip() {
        let db = database();
        let root = std::env::temp_dir().join(format!(
            "ehv-restore-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = root.join("settings.json");
        let dir = gallery_download_path(&root, "A", 7, "Sample");
        fs::create_dir_all(&dir).unwrap();
        let mut v = sample();
        v["settings"]["download_dir"] = json!(root);
        v["downloads"][0]["dir"] = json!(dir);
        let full = Bundle::parse(v).unwrap();
        let current = full
            .restore(&db, &path, &Settings::default(), Some(0))
            .unwrap();
        let restored = db.get_download(7).unwrap().unwrap();
        assert_eq!(Path::new(&restored.dir), dir);
        assert_eq!(restored.url, "https://example.invalid/g/7/demo/");
        assert_eq!(db.get_reading_progress(7).unwrap(), 4);
        let mut safe = sample();
        safe["contains_sensitive_data"] = json!(false);
        safe["settings"]["site"] = json!(1);
        safe["downloads"] = json!([]);
        safe["reading_progress"] = json!([]);
        Bundle::parse(safe)
            .unwrap()
            .restore(&db, &path, &current, None)
            .unwrap();
        let saved = Settings::load(&path).unwrap();
        assert_eq!(saved.site, 1);
        assert_eq!(saved.download_dir, current.download_dir);
        assert_eq!(db.list_downloads().unwrap().len(), 1);
        assert_eq!(db.get_reading_progress(7).unwrap(), 4);
        fs::remove_dir_all(root).unwrap();
    }
}
