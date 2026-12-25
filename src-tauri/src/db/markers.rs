//! Search markers are independent of queue records. Only opaque history IDs
//! cross the WebView boundary; no search text, tokens or paths are stored here.
use super::{Db, DownloadState};
use rusqlite::{params, Connection, Result};
use serde::Deserialize;
use std::collections::HashMap;

pub(crate) fn init(conn: &Connection) -> Result<()> {
    conn.execute_batch("
        CREATE TABLE IF NOT EXISTS search_markers (
            site INTEGER NOT NULL, history TEXT NOT NULL, enabled INTEGER NOT NULL,
            gid INTEGER NOT NULL DEFAULT 0, posted INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY(site, history)
        );
        CREATE TABLE IF NOT EXISTS marker_pending (
            site INTEGER NOT NULL, history TEXT NOT NULL, gid INTEGER NOT NULL, posted INTEGER NOT NULL,
            PRIMARY KEY(gid, site, history)
        );
        CREATE TRIGGER IF NOT EXISTS remove_pending_marker AFTER DELETE ON downloads
        BEGIN DELETE FROM marker_pending WHERE gid=OLD.gid; END;
    ")
}

#[derive(Deserialize)]
pub struct Source {
    pub id: String,
    pub posted: String,
}

fn stamp(raw: &str) -> Option<i64> {
    let parts: Vec<_> = raw.split_whitespace().collect();
    let (year, month, day, time) = match parts.as_slice() {
        [date, time] => {
            let mut fields = date.split('-');
            let y = fields.next()?.parse::<i64>().ok()?;
            let m = fields.next()?.parse::<i64>().ok()?;
            let d = fields.next()?.parse::<i64>().ok()?;
            if fields.next().is_some() {
                return None;
            }
            (y, m, d, *time)
        }
        [day, month, year, time] => {
            let m = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ]
            .iter()
            .position(|v| month.get(..3).is_some_and(|p| p.eq_ignore_ascii_case(v)))?;
            (year.parse().ok()?, m as i64 + 1, day.parse().ok()?, *time)
        }
        _ => return None,
    };
    let (h, m) = time.split_once(':')?;
    let hour = h.parse::<i64>().ok()?;
    let minute = m.parse::<i64>().ok()?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=days).contains(&day)
        || !(0..24).contains(&hour)
        || !(0..60).contains(&minute)
    {
        return None;
    }
    Some((((year * 100 + month) * 100 + day) * 100 + hour) * 100 + minute)
}

impl Db {
    pub fn marker_toggle(&self, site: u8, id: &str, enabled: bool) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT INTO search_markers(site,history,enabled) VALUES(?1,?2,?3)
             ON CONFLICT(site,history) DO UPDATE SET enabled=excluded.enabled",
            params![site, id, enabled],
        )?;
        Ok(())
    }

    pub fn marker_remove(&self, ids: Vec<String>) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        for id in ids {
            tx.execute("DELETE FROM marker_pending WHERE history=?1", [&id])?;
            tx.execute("DELETE FROM search_markers WHERE history=?1", [&id])?;
        }
        tx.commit()
    }

    pub fn track_source(&self, site: u8, gid: u64, source: Source) -> Result<()> {
        let Some(posted) = stamp(&source.posted) else {
            return Ok(());
        };
        self.conn.lock().unwrap().execute(
            "INSERT OR REPLACE INTO marker_pending(site,history,gid,posted)
             SELECT site,history,?3,?4 FROM search_markers WHERE site=?1 AND history=?2 AND enabled=1",
            params![site,source.id,gid,posted])?;
        Ok(())
    }

    pub fn finish_and_mark(&self, gid: u64, enabled: bool) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE downloads SET state=?2 WHERE gid=?1",
            params![gid, DownloadState::Finish.as_i32()],
        )?;
        if enabled {
            tx.execute(
                "UPDATE search_markers AS m SET gid=?1, posted=p.posted
                FROM marker_pending AS p WHERE p.gid=?1 AND m.site=p.site AND m.history=p.history
                AND m.enabled=1 AND (p.posted,p.gid)>(m.posted,m.gid)
                AND EXISTS(SELECT 1 FROM downloads WHERE gid=?1)",
                [gid],
            )?;
        }
        tx.execute("DELETE FROM marker_pending WHERE gid=?1", [gid])?;
        tx.commit()
    }

    pub fn markers(
        &self,
        site: u8,
        id: Option<String>,
        items: Vec<(u64, String)>,
    ) -> Result<HashMap<String, u64>> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        if let Some(id) = id {
            let mut stmt = tx.prepare_cached("SELECT state FROM downloads WHERE gid=?1")?;
            use rusqlite::OptionalExtension;
            let mut best = (0, 0);
            for (gid, time) in items {
                if let Some(posted) = stamp(&time) {
                    if (posted, gid) > best
                        && stmt.query_row([gid], |r| r.get::<_, i32>(0)).optional()?
                            == Some(DownloadState::Finish.as_i32())
                    {
                        best = (posted, gid);
                    }
                }
            }
            if best.1 != 0 {
                tx.execute(
                    "UPDATE search_markers SET posted=?3,gid=?4 WHERE site=?1 AND history=?2
                    AND enabled=1 AND (?3,?4)>(posted,gid)",
                    params![site, id, best.0, best.1],
                )?;
            }
        }
        let result = tx
            .prepare("SELECT history,gid FROM search_markers WHERE site=?1 AND enabled=1")?
            .query_map([site], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_>>()?;
        tx.commit()?;
        Ok(result)
    }
}

#[tauri::command]
pub(crate) fn search_markers(
    state: tauri::State<'_, crate::AppState>,
    site: u8,
    id: Option<String>,
    items: Vec<(u64, String)>,
    toggle: Option<(String, bool)>,
    remove: Option<Vec<String>>,
) -> std::result::Result<HashMap<String, u64>, String> {
    let run = || -> Result<_> {
        if let Some(ids) = remove {
            state.db.marker_remove(ids)?;
        }
        if !state.settings.lock().unwrap().auto_mark_downloads {
            return Ok(HashMap::new());
        }
        if let Some((key, on)) = toggle {
            state.db.marker_toggle(site, &key, on)?;
        }
        state.db.markers(site, id, items)
    };
    run().map_err(|_| "无法更新下载标记".to_owned())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn queue(db: &Db, gid: u64, site: u8, id: &str, time: &str) {
        db.conn
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO downloads(gid,token,state) VALUES(?1,'sample',1)",
                [gid],
            )
            .unwrap();
        db.track_source(
            site,
            gid,
            Source {
                id: id.into(),
                posted: time.into(),
            },
        )
        .unwrap();
    }
    fn get(db: &Db, site: u8, id: &str) -> Option<u64> {
        db.markers(site, None, vec![]).unwrap().get(id).copied()
    }
    #[test]
    fn published_order_is_independent_of_completion_and_survives_removal() {
        let path = std::env::temp_dir().join(format!("marker-{}.db", std::process::id()));
        let db = Db::open(&path).unwrap();
        db.marker_toggle(0, "a", true).unwrap();
        db.marker_toggle(0, "b", true).unwrap();
        db.marker_toggle(1, "a", true).unwrap();
        queue(&db, 10, 0, "a", "2024-01-03 14:30");
        queue(&db, 30, 0, "a", "2024-01-02 14:30");
        db.set_download_state(10, DownloadState::Paused.as_i32())
            .unwrap();
        assert_eq!(get(&db, 0, "a"), Some(0));
        drop(db);
        let db = Db::open(&path).unwrap();
        db.finish_and_mark(10, true).unwrap();
        db.delete_download(10).unwrap();
        db.finish_and_mark(30, true).unwrap();
        assert_eq!(get(&db, 0, "a"), Some(10));
        assert_eq!(get(&db, 0, "b"), Some(0));
        assert_eq!(get(&db, 1, "a"), Some(0));
        db.marker_remove(vec!["a".into()]).unwrap();
        assert_eq!(get(&db, 1, "a"), None);
        assert_eq!(get(&db, 0, "a"), None);
        drop(db);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn seed_only_finished_skip_unknown_dates_and_keep_disabled_marker() {
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        db.marker_toggle(0, "a", true).unwrap();
        for gid in 1..=4 {
            queue(&db, gid, 0, "a", "2025-01-01 11:00");
            if gid < 4 {
                db.finish_and_mark(gid, false).unwrap();
            }
        }
        assert_eq!(get(&db, 0, "a"), Some(0));
        let result = db
            .markers(
                0,
                Some("a".into()),
                vec![
                    (1, "20 June 2020 10:00".into()),
                    (2, "2020-06-20 10:00".into()),
                    (3, "bad".into()),
                    (4, "2026-01-01 12:00".into()),
                ],
            )
            .unwrap();
        assert_eq!(result["a"], 2);
        db.marker_toggle(0, "a", false).unwrap();
        db.finish_and_mark(4, true).unwrap();
        assert_eq!(get(&db, 0, "a"), None);
        db.marker_toggle(0, "a", true).unwrap();
        assert_eq!(get(&db, 0, "a"), Some(2));
        queue(&db, 5, 0, "a", "2026-12-01 00:00");
        db.delete_download(5).unwrap();
        queue(&db, 5, 0, "b", "2026-12-01 00:00");
        db.finish_and_mark(5, true).unwrap();
        assert_eq!(get(&db, 0, "a"), Some(2));
        assert_eq!(stamp("2025-02-29 12:00"), None);
    }
}
