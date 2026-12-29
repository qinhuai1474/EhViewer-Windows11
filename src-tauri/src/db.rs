//! SQLite persistence (rusqlite, bundled): download items, tags, reading progress.
//! Mirrors the SXJ DAO layer.

use rusqlite::Connection;
use std::path::Path;
use std::sync::Mutex;

/// Download state machine, kept identical to SXJ's DownloadState.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadState {
    None,
    Wait,
    Download,
    Finish,
    Failed,
    Paused,
}

impl DownloadState {
    pub fn as_str(&self) -> &'static str {
        match self {
            DownloadState::None => "none",
            DownloadState::Wait => "wait",
            DownloadState::Download => "downloading",
            DownloadState::Finish => "finished",
            DownloadState::Failed => "failed",
            DownloadState::Paused => "paused",
        }
    }
}

/// A single SQLite-backed download entry.
#[derive(Debug, Clone)]
pub struct DownloadRecord {
    pub gid: u64,
    pub token: String,
    pub title: String,
    pub label: String,
    pub artist: String,
    pub artist_from_tag: bool,
    pub language: String,
    pub group: String,
    pub thumb: String,
    pub state: i32,
    pub total: u32,
    pub complete: u32,
    pub dir: String,
    pub url: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadRow {
    pub failures: Vec<PageFailure>,
    pub gid: u64,
    pub token: String,
    pub title: String,
    pub label: String,
    pub thumb: String,
    pub state: &'static str,
    pub total: u32,
    pub complete: u32,
    pub url: String,
}

const DOWNLOAD_ORDER: &str = "ORDER BY CASE state WHEN 2 THEN 0 WHEN 1 THEN 1 ELSE 2 END, CASE WHEN state=1 THEN position ELSE 0 END,gid";

// Full metadata and local paths are needed for backup only.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadDto {
    pub failures: Vec<PageFailure>,
    pub gid: u64,
    pub token: String,
    pub title: String,
    pub label: String,
    pub artist: String,
    pub artist_from_tag: bool,
    pub language: String,
    pub group: String,
    pub thumb: String,
    pub state: String,
    pub total: u32,
    pub complete: u32,
    pub dir: String,
    pub url: String,
}

impl From<&DownloadRecord> for DownloadDto {
    fn from(rec: &DownloadRecord) -> Self {
        Self {
            failures: Vec::new(),
            gid: rec.gid,
            token: rec.token.clone(),
            title: rec.title.clone(),
            label: rec.label.clone(),
            artist: rec.artist.clone(),
            artist_from_tag: rec.artist_from_tag,
            language: rec.language.clone(),
            group: rec.group.clone(),
            thumb: rec.thumb.clone(),
            state: DownloadState::from_i32(rec.state).as_str().to_string(),
            total: rec.total,
            complete: rec.complete,
            dir: rec.dir.clone(),
            url: rec.url.clone(),
        }
    }
}

impl DownloadState {
    pub fn from_i32(v: i32) -> Self {
        match v {
            1 => DownloadState::Wait,
            2 => DownloadState::Download,
            3 => DownloadState::Finish,
            4 => DownloadState::Failed,
            5 => DownloadState::Paused,
            _ => DownloadState::None,
        }
    }

    pub fn as_i32(&self) -> i32 {
        match self {
            DownloadState::None => 0,
            DownloadState::Wait => 1,
            DownloadState::Download => 2,
            DownloadState::Finish => 3,
            DownloadState::Failed => 4,
            DownloadState::Paused => 5,
        }
    }
}

mod queue;

pub struct Db {
    conn: Mutex<Connection>,
    index_enabled: std::sync::atomic::AtomicBool,
    index_revision: std::sync::atomic::AtomicU64,
}

impl Db {
    /// Opens (or creates) the database at `path` and applies the schema.
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS downloads (
                gid      INTEGER PRIMARY KEY,
                token    TEXT NOT NULL,
                title    TEXT NOT NULL DEFAULT '',
                label    TEXT NOT NULL DEFAULT '',
                artist   TEXT NOT NULL DEFAULT '',
                language TEXT NOT NULL DEFAULT '',
                circle   TEXT NOT NULL DEFAULT '',
                state    INTEGER NOT NULL DEFAULT 0,
                total    INTEGER NOT NULL DEFAULT 0,
                complete INTEGER NOT NULL DEFAULT 0,
                dir      TEXT NOT NULL DEFAULT '',
                url      TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS download_failures (
                gid INTEGER NOT NULL, page INTEGER NOT NULL, reason TEXT NOT NULL, retries INTEGER NOT NULL,
                PRIMARY KEY(gid,page)
            );
            CREATE TRIGGER IF NOT EXISTS remove_download_failures AFTER DELETE ON downloads
            BEGIN DELETE FROM download_failures WHERE gid=OLD.gid; END;
            CREATE TABLE IF NOT EXISTS reading_progress (
                gid    INTEGER PRIMARY KEY,
                page   INTEGER NOT NULL DEFAULT 1,
                updated INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS tags (
                id   INTEGER PRIMARY KEY AUTOINCREMENT,
                key  TEXT NOT NULL,
                name TEXT NOT NULL,
                UNIQUE(key, name)
            );
            "#,
        )?;
        // Retire the obsolete cleanup hook without deleting legacy user data.
        conn.execute_batch("DROP TRIGGER IF EXISTS remove_pending_marker;")?;
        // Idempotent migration for databases created before the rename metadata
        // columns existed (older installs keep their `downloads` table shape).
        for (col, decl) in [
            ("position","INTEGER NOT NULL DEFAULT 0"),
            ("rounds","INTEGER NOT NULL DEFAULT 0"),
            ("artist_from_tag", "INTEGER NOT NULL DEFAULT 0"),
            ("artist", "TEXT NOT NULL DEFAULT ''"),
            ("language", "TEXT NOT NULL DEFAULT ''"),
            ("circle", "TEXT NOT NULL DEFAULT ''"),
            ("thumb", "TEXT NOT NULL DEFAULT ''"),
        ] {
            let exists = conn
                .prepare(&format!(
                    "SELECT 1 FROM pragma_table_info('downloads') WHERE name=?1"
                ))?
                .query_map([col], |_| Ok(()))?
                .next()
                .is_some();
            if !exists {
                conn.execute_batch(&format!("ALTER TABLE downloads ADD COLUMN {col} {decl};"))?;
            }
        }
        Self::init_queue(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            index_enabled: true.into(),
            index_revision: 0.into(),
        })
    }

    pub fn upsert_download(&self, rec: &DownloadRecord) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        Self::write_download(&conn, rec)
    }

    fn write_download(conn: &Connection, rec: &DownloadRecord) -> rusqlite::Result<()> {
        conn.execute(
            "INSERT INTO downloads(gid,token,title,label,artist,language,circle,state,total,complete,dir,url,thumb,artist_from_tag)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
             ON CONFLICT(gid) DO UPDATE SET
               token=excluded.token, title=excluded.title, label=excluded.label,
               artist=excluded.artist, artist_from_tag=excluded.artist_from_tag, language=excluded.language, circle=excluded.circle,
               state=excluded.state, total=excluded.total, complete=excluded.complete,
               dir=excluded.dir, url=excluded.url, thumb=excluded.thumb",
            rusqlite::params![
                rec.gid,
                rec.token,
                rec.title,
                rec.label,
                rec.artist,
                rec.language,
                rec.group,
                rec.state,
                rec.total,
                rec.complete,
                rec.dir,
                rec.url,
                rec.thumb,
                rec.artist_from_tag
            ],
        )?;
        Ok(())
    }

    pub fn resume_download(&self, gid: u64) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        let changed = conn.execute("UPDATE downloads SET state=?2,rounds=0,position=(SELECT max(position)+1 FROM downloads) WHERE gid=?1",
            rusqlite::params![gid, DownloadState::Wait.as_i32()])?;
        if changed == 0 { return Err(rusqlite::Error::QueryReturnedNoRows); }
        Ok(())
    }

    pub fn restore_backup(
        &self, records: &[DownloadRecord], progress: &[(u64, u32)],
        confirmed: Option<usize>,
        save_settings: impl FnOnce() -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let count: usize = tx.query_row("SELECT COUNT(*) FROM downloads", [], |r| r.get(0))?;
        anyhow::ensure!(confirmed == Some(count), "download count changed");
        tx.execute("DELETE FROM downloads", [])?;
        for rec in records { Self::write_download(&tx, rec)?; }
        for &(gid, page) in progress {
            tx.execute(
                "INSERT INTO reading_progress(gid,page,updated) VALUES(?1,?2,unixepoch())
                 ON CONFLICT(gid) DO UPDATE SET page=excluded.page, updated=excluded.updated",
                rusqlite::params![gid, page],
            )?;
        }
        save_settings()?;
        tx.commit()?;
        Ok(())
    }

    pub fn queued_gallery_ids(&self) -> rusqlite::Result<Vec<u64>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT gid FROM downloads WHERE state != ?1")?;
        let rows = stmt.query_map([DownloadState::Finish.as_i32()], |row| row.get(0))?;
        rows.collect()
    }

    pub(crate) fn migration_paths(&self) -> rusqlite::Result<Vec<(u64, String, String, String)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!("SELECT gid,title,label,dir FROM downloads {DOWNLOAD_ORDER}"))?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect()
    }

    pub(crate) fn restore_candidates(&self) -> rusqlite::Result<Vec<(u64, i32)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT gid,state FROM downloads WHERE total>0 AND state IN (?1,?2) {DOWNLOAD_ORDER}"
        ))?;
        let rows = stmt.query_map([DownloadState::Wait.as_i32(), DownloadState::Download.as_i32()],
            |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    pub(crate) fn archive_candidates(&self) -> rusqlite::Result<Vec<u64>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT gid,label FROM downloads WHERE state=?1 ORDER BY gid")?;
        let mut rows = stmt.query([DownloadState::Finish.as_i32()])?;
        let mut ids = Vec::new();
        while let Some(row) = rows.next()? {
            if row.get::<_, String>(1)?.trim().is_empty() {
                ids.push(row.get(0)?);
            }
        }
        Ok(ids)
    }

    pub fn list_downloads(&self) -> rusqlite::Result<Vec<DownloadRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(&format!(
            "SELECT gid,token,title,label,artist,language,circle,state,total,complete,dir,url,thumb,artist_from_tag FROM downloads {DOWNLOAD_ORDER}"
        ))?;
        let rows = stmt
            .query_map([], map_record)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn get_download(&self, gid: u64) -> rusqlite::Result<Option<DownloadRecord>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT gid,token,title,label,artist,language,circle,state,total,complete,dir,url,thumb,artist_from_tag FROM downloads WHERE gid=?1")?;
        let mut rows = stmt.query_map([gid], map_record)?;
        rows.next().transpose()
    }

    pub fn relabel_download(&self, gid: u64, label: &str) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE downloads SET label=?2 WHERE gid=?1",
            rusqlite::params![gid, label],
        )?;
        Ok(())
    }

    pub fn set_download_progress(&self, gid: u64, complete: u32) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE downloads SET complete=?2 WHERE gid=?1",
            rusqlite::params![gid, complete],
        )?;
        Ok(())
    }

    pub fn delete_download(&self, gid: u64) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM downloads WHERE gid=?1", rusqlite::params![gid])?;
        Ok(())
    }

    pub fn save_reading_progress(&self, gid: u64, page: u32) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO reading_progress(gid,page,updated) VALUES(?1,?2,unixepoch())
             ON CONFLICT(gid) DO UPDATE SET page=excluded.page, updated=excluded.updated",
            rusqlite::params![gid, page],
        )?;
        Ok(())
    }

    pub fn all_reading_progress(&self) -> rusqlite::Result<Vec<(u64, u32)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT gid, page FROM reading_progress")?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Returns the last-read page for a gallery (0 if never read).
    pub fn get_reading_progress(&self, gid: u64) -> rusqlite::Result<u32> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT page FROM reading_progress WHERE gid=?1",
            rusqlite::params![gid],
            |r| r.get(0),
        )
        .or_else(|e| match e { rusqlite::Error::QueryReturnedNoRows => Ok(0), other => Err(other) })
    }

    pub fn set_download_state(&self, gid: u64, state: i32) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE downloads SET state=?2 WHERE gid=?1",
            rusqlite::params![gid, state],
        )?;
        Ok(())
    }
}

fn map_record(r: &rusqlite::Row<'_>) -> rusqlite::Result<DownloadRecord> {
    Ok(DownloadRecord {
        gid: r.get(0)?,
        token: r.get(1)?,
        title: r.get(2)?,
        label: r.get(3)?,
        artist: r.get(4)?,
        artist_from_tag: r.get(13)?,
        language: r.get(5)?,
        group: r.get(6)?,
        thumb: r.get(12)?,
        state: r.get(7)?,
        total: r.get(8)?,
        complete: r.get(9)?,
        dir: r.get(10)?,
        url: r.get(11)?,
    })
}



#[derive(Debug, Clone, serde::Serialize)]
pub struct PageFailure {
    page: u32,
    reason: String,
    retries: u32,
}

impl Db {
    pub(crate) fn reconcile_failures(&self, gid: u64, pages: &std::collections::HashSet<u32>) -> rusqlite::Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        {
            let mut query = tx.prepare("SELECT page FROM download_failures WHERE gid=?1")?;
            let repaired = query.query_map([gid], |row| row.get::<_, u32>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for page in repaired {
                if page > 0 && pages.contains(&(page - 1)) {
                    tx.execute("DELETE FROM download_failures WHERE gid=?1 AND page=?2", rusqlite::params![gid,page])?;
                }
            }
        }
        tx.commit()
    }

    pub fn report_page(&self, gid: u64, page: u32, failure: Option<(&'static str, u32)>) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        if let Some((reason, retries)) = failure {
            conn.execute("INSERT OR REPLACE INTO download_failures
                SELECT gid,?2,?3,?4 FROM downloads WHERE gid=?1",
                rusqlite::params![gid,page,reason,retries])?;
        } else {
            conn.execute("DELETE FROM download_failures WHERE gid=?1 AND (page=?2 OR ?2=0)",
                rusqlite::params![gid,page])?;
        }
        Ok(())
    }

    pub fn download_dtos(&self) -> rusqlite::Result<Vec<DownloadRow>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT gid,page,reason,retries FROM download_failures ORDER BY gid,page")?;
        let mut failures = std::collections::HashMap::<u64,Vec<PageFailure>>::new();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            failures.entry(row.get(0)?).or_default().push(PageFailure {
                page: row.get(1)?, reason: row.get(2)?, retries: row.get(3)?,
            });
        }
        let mut items = conn.prepare(&format!(
            "SELECT gid,token,title,label,thumb,state,total,complete,url FROM downloads {DOWNLOAD_ORDER}"
        ))?;
        let results = items.query_map([], |row| {
            let gid = row.get(0)?;
            Ok(DownloadRow {
                gid, token: row.get(1)?, title: row.get(2)?, label: row.get(3)?,
                thumb: row.get(4)?, state: DownloadState::from_i32(row.get(5)?).as_str(),
                total: row.get(6)?, complete: row.get(7)?, url: row.get(8)?,
                failures: failures.remove(&gid).unwrap_or_default(),
            })
        })?;
        results.collect()
    }
}

#[test]
fn gallery_markers_exclude_only_finished_tasks() {
    let db = Db::open(Path::new(":memory:")).unwrap();
    assert!(db.queued_gallery_ids().unwrap().is_empty());
    for state in 0..=5 {
        db.conn.lock().unwrap().execute("INSERT INTO downloads(gid,token,state) VALUES(?1,'test',?1)", [state]).unwrap();
    }
    let mut ids = db.queued_gallery_ids().unwrap();
    ids.sort_unstable();
    assert_eq!(ids, [0, 1, 2, 4, 5]);
    let full = db.list_downloads().unwrap();
    let rows = db.download_dtos().unwrap();
    assert_eq!(rows.len(), full.len());
    for (row, rec) in rows.iter().zip(full.iter()) {
        let ui = serde_json::to_value(row).unwrap();
        let backup = serde_json::to_value(DownloadDto::from(rec)).unwrap();
        assert!(ui.get("dir").is_none() && backup.get("dir").is_some());
        for (key, value) in ui.as_object().unwrap() {
            assert_eq!(value, &backup[key]);
        }
    }
    db.finish_download(2).unwrap();
    assert!(!db.queued_gallery_ids().unwrap().contains(&2));
}

#[test]
fn retry_preserves_progress_and_clears_only_repaired_pages() {
    let db = Db::open(Path::new(":memory:")).unwrap();
    db.conn.lock().unwrap().execute("INSERT INTO downloads(gid,token,total,complete) VALUES(7,'test',100,98)",[]).unwrap();
    db.report_page(7, 9, Some(("连接超时", 3))).unwrap();
    db.report_page(7, 3, Some(("图片格式无效", 2))).unwrap();
    db.resume_download(7).unwrap();
    let item = db.download_dtos().unwrap().remove(0);
    assert_eq!((item.state,item.complete,item.failures[0].page), ("wait",98,3));
    db.reconcile_failures(7, &std::collections::HashSet::from([2])).unwrap();
    assert_eq!(db.download_dtos().unwrap()[0].failures[0].page, 9);
    assert_eq!(db.download_dtos().unwrap()[0].failures.len(),1);
    db.delete_download(7).unwrap();
    db.report_page(7,9,Some(("连接超时", 3))).unwrap();
    assert_eq!(db.conn.lock().unwrap().query_row("SELECT COUNT(*) FROM download_failures",[],|row| row.get::<_,i64>(0)).unwrap(),0);
}

impl Db {
    fn update_task(&self, sql: &str, values: impl rusqlite::Params) -> rusqlite::Result<()> {
        if self.conn.lock().unwrap().execute(sql, values)? != 1 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    }

    pub(crate) fn begin_task(&self, gid:u64, dir:&str, total:u32) -> rusqlite::Result<()> {
        self.update_task("UPDATE downloads SET dir=?2,total=?3,state=?4 WHERE gid=?1",
            rusqlite::params![gid,dir,total,DownloadState::Download.as_i32()])
    }

    pub(crate) fn transition(&self, gid:u64, complete:u32, state:DownloadState) -> rusqlite::Result<()> {
        self.update_task("UPDATE downloads SET complete=?2,position=CASE WHEN state=2 AND ?3=1 THEN -1 ELSE position END,state=?3 WHERE gid=?1",
            rusqlite::params![gid,complete,state.as_i32()])
    }

    pub(crate) fn move_task(&self, gid:u64, dir:&str, label:Option<&str>) -> rusqlite::Result<()> {
        let mut c=self.conn.lock().unwrap();
        let tx=c.transaction()?;
        if tx.execute("UPDATE downloads SET dir=?2,label=COALESCE(?3,label) WHERE gid=?1",
            rusqlite::params![gid,dir,label])?!=1{return Err(rusqlite::Error::QueryReturnedNoRows)}
        if self.index_active() {
            tx.execute("UPDATE downloaded_history SET folder=?2 WHERE gid=?1",rusqlite::params![gid,queue::relative(Path::new(dir))])?;
        }
        tx.commit()
    }
}

#[test]
fn failed_finish_rolls_back_progress_state_and_errors() {
    let db = Db::open(Path::new(":memory:")).unwrap();
    db.conn.lock().unwrap().execute_batch(
        "INSERT INTO downloads(gid,token,total,complete,state) VALUES(7,'test',100,98,1);
         CREATE TRIGGER reject_cleanup BEFORE DELETE ON download_failures
         BEGIN SELECT RAISE(ABORT,'test'); END;"
    ).unwrap();
    db.report_page(7, 9, Some(("test", 3))).unwrap();
    assert!(db.finish_download(7).is_err());
    let rec = db.get_download(7).unwrap().unwrap();
    assert_eq!((rec.complete,rec.state),(98,1));
    assert_eq!(db.download_dtos().unwrap()[0].failures.len(),1);
}

#[test]
fn startup_queries_match_queue_and_archive_rules() {
    let db = Db::open(Path::new(":memory:")).unwrap();
    db.conn.lock().unwrap().execute_batch("INSERT INTO downloads(gid,token,state,total,position,label)
        VALUES(3,'x',1,4,1,''),(2,'x',2,3,7,''),(1,'x',1,5,9,''),(4,'x',1,0,0,''),
        (5,'x',3,2,0,'　'),(6,'x',3,2,0,'saved'),(7,'x',4,3,0,''),(8,'x',5,4,0,'')").unwrap();
    assert_eq!(db.restore_candidates().unwrap(), [(2,2),(3,1),(1,1)]);
    assert_eq!(db.archive_candidates().unwrap(), [5]);
    let paths: Vec<_> = db.list_downloads().unwrap().into_iter()
        .map(|r| (r.gid, r.title, r.label, r.dir)).collect();
    assert_eq!(db.migration_paths().unwrap(), paths);
}
