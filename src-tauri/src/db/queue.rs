use super::*;
use rusqlite::{params, Result};
use std::sync::atomic::Ordering;

pub(super) fn relative(dir: &Path) -> String {
    let Some(name) = dir.file_name() else {
        return String::new();
    };
    let label = dir.parent().and_then(Path::file_name).unwrap_or_default();
    Path::new(label).join(name).to_string_lossy().into_owned()
}

impl Db {
    pub(super) fn init_queue(conn: &Connection) -> Result<()> {
        conn.execute_batch("CREATE INDEX IF NOT EXISTS queue_position ON downloads(position);
        CREATE TRIGGER IF NOT EXISTS queue_append AFTER INSERT ON downloads WHEN NEW.state=1 BEGIN
        UPDATE downloads SET position=(SELECT max(position)+1 FROM downloads) WHERE gid=NEW.gid; END;
        CREATE TABLE IF NOT EXISTS history_migration(done INTEGER PRIMARY KEY);
        CREATE TABLE IF NOT EXISTS downloaded_history(gid INTEGER PRIMARY KEY,title TEXT,folder TEXT,pages INTEGER,completed INTEGER,verified INTEGER);")
    }
    pub fn retry_at_tail(&self, gid: u64, complete: u32, round: u32) -> Result<()> {
        self.update_task("UPDATE downloads SET state=1,complete=?2,rounds=?3,position=(SELECT max(position)+1 FROM downloads) WHERE gid=?1",params![gid,complete,round])
    }
    pub fn rounds(&self, gid: u64) -> Result<u32> {
        self.conn.lock().unwrap().query_row(
            "SELECT rounds FROM downloads WHERE gid=?1",
            [gid],
            |r| r.get(0),
        )
    }
    pub fn save_order(&self, queue: &std::collections::VecDeque<u64>) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        for (i, id) in queue.iter().enumerate() {
            if tx.execute(
                "UPDATE downloads SET position=?2 WHERE gid=?1 AND state=1",
                params![id, i + 1],
            )? != 1
            {
                return Err(rusqlite::Error::QueryReturnedNoRows);
            }
        }
        tx.commit()
    }
    pub fn index_active(&self) -> bool {
        self.index_enabled.load(Ordering::Acquire)
    }
    pub fn configure_index(&self, enabled: bool) -> u64 {
        let _guard = self.conn.lock().unwrap();
        self.index_enabled.store(enabled, Ordering::Release);
        self.index_revision.fetch_add(1, Ordering::AcqRel) + 1
    }
    pub fn current_scan(&self, revision: u64) -> bool {
        self.index_active() && self.index_revision.load(Ordering::Acquire) == revision
    }
    pub fn seed_index(&self, revision: u64, force: bool) -> Result<bool> {
        let c = self.conn.lock().unwrap();
        if !self.current_scan(revision) {
            return Ok(false);
        }
        if force {
            c.execute("DELETE FROM history_migration", [])?;
        }
        c.execute("INSERT OR IGNORE INTO downloaded_history SELECT gid,title,'',total,NULL,0 FROM downloads WHERE state=3",[])?;
        Ok(true)
    }
    pub fn finish_download(&self, gid: u64) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        if tx.execute(
            "UPDATE downloads SET state=?2,complete=total WHERE gid=?1",
            params![gid, DownloadState::Finish.as_i32()],
        )? != 1
        {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        tx.execute("DELETE FROM download_failures WHERE gid=?1", [gid])?;
        if self.index_active() {
            Self::remember(&tx, gid)?;
        }
        tx.commit()
    }
    pub fn history_hits(&self, ids: Vec<u64>) -> Result<Vec<u64>> {
        let c = self.conn.lock().unwrap();
        if !self.index_active() {
            return Ok(vec![]);
        }
        let mut q = c.prepare("SELECT 1 FROM downloaded_history WHERE gid=?1")?;
        let mut hits = Vec::new();
        for id in ids {
            if q.exists([id])? {
                hits.push(id)
            }
        }
        Ok(hits)
    }
    pub(super) fn remember(tx: &Connection, gid: u64) -> Result<()> {
        let dir: String = tx.query_row("SELECT dir FROM downloads WHERE gid=?1", [gid], |r| {
            r.get(0)
        })?;
        tx.execute("INSERT OR REPLACE INTO downloaded_history SELECT gid,title,?2,total,unixepoch(),1 FROM downloads WHERE gid=?1",params![gid,relative(Path::new(&dir))])?;
        Ok(())
    }
    pub fn history_imported(&self) -> Result<bool> {
        self.conn.lock().unwrap().query_row(
            "SELECT EXISTS(SELECT 1 FROM history_migration)",
            [],
            |r| r.get(0),
        )
    }
    pub fn import_history(
        &self,
        revision: u64,
        batch: &[(u64, std::path::PathBuf, i32)],
        finish: bool,
    ) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        if !self.current_scan(revision) {
            return Ok(());
        }
        for (gid, path, pages) in batch {
            tx.execute("INSERT INTO downloaded_history VALUES(?1,?2,?3,?4,NULL,0) ON CONFLICT(gid) DO UPDATE SET folder=excluded.folder WHERE folder=''",params![gid,path.file_name().unwrap_or_default().to_string_lossy(),relative(path),pages])?;
        }
        if finish {
            tx.execute("INSERT OR IGNORE INTO history_migration VALUES(1)", [])?;
        }
        tx.commit()
    }
    pub fn rename_index_path(&self,gid:u64,from:&Path,to:&Path)->Result<()> {
        let c=self.conn.lock().unwrap();
        if self.index_active(){
            c.execute("UPDATE downloaded_history SET folder=?3 WHERE gid=?1 AND folder=?2", params![gid,relative(from),relative(to)])?;
        }
        Ok(())
    }
    pub fn renamed(&self, gid: u64, path: &Path) -> Result<()> {
        let mut c = self.conn.lock().unwrap();
        let tx = c.transaction()?;
        if self.index_active() {
            tx.execute(
                "UPDATE downloaded_history SET folder=?2 WHERE gid=?1",
                params![gid, relative(path)],
            )?;
        }
        tx.execute("DELETE FROM downloads WHERE gid=?1", [gid])?;
        tx.commit()
    }
}

#[test]
fn persisted_order_rounds_and_history() {
    let db = Db::open(Path::new(":memory:")).unwrap();
    db.conn.lock().unwrap().execute_batch("INSERT INTO downloads(gid,token,total,state) VALUES(9,'private',4,1),(2,'x',4,1),(7,'x',4,1)").unwrap();
    let ids = || {
        db.list_downloads()
            .unwrap()
            .iter()
            .map(|r| r.gid)
            .collect::<Vec<_>>()
    };
    assert!(!db.history_imported().unwrap());
    db.import_history(0, &[(22, "private/label/renamed".into(), 55)], true)
        .unwrap();
    assert!(db.history_imported().unwrap());
    assert_eq!(db.history_hits(vec![22, 7]).unwrap(), [22]);
    assert_eq!(ids(), [9, 2, 7]);
    db.save_order(&[7, 9, 2].into()).unwrap();
    db.retry_at_tail(9, 3, 4).unwrap();
    assert_eq!(ids(), [7, 2, 9]);
    assert_eq!(db.rounds(9).unwrap(), 4);
    db.finish_download(9).unwrap();
    db.renamed(9, Path::new("root/label/title")).unwrap();
    assert_eq!(db.history_hits(vec![9, 2]).unwrap(), [9]);
    assert!(db.get_download(9).unwrap().is_none());
}

#[test]
fn restart_retains_running_first_and_retry_count() {
    let path = std::env::temp_dir().join(format!("queue-reopen-{}.sqlite", std::process::id()));
    assert!(!path.exists());
    {
        let db = Db::open(&path).unwrap();
        db.conn.lock().unwrap().execute_batch("INSERT INTO downloads(gid,token,total,state) VALUES(3,'',5,1),(8,'',5,1),(9,'',5,1)").unwrap();
        db.retry_at_tail(9, 4, 3).unwrap();
        db.begin_task(9, "", 5).unwrap();
        db.save_order(&[8, 3].into()).unwrap();
    }
    {
        let db = Db::open(&path).unwrap();
        db.transition(9, 4, DownloadState::Wait).unwrap();
        assert_eq!(
            db.list_downloads()
                .unwrap()
                .iter()
                .map(|r| r.gid)
                .collect::<Vec<_>>(),
            [9, 8, 3]
        );
        assert_eq!(db.rounds(9).unwrap(), 3);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn disabling_hides_retains_and_stops_indexing() {
    let db = Db::open(Path::new(":memory:")).unwrap();
    db.conn
        .lock()
        .unwrap()
        .execute_batch("INSERT INTO downloads(gid,token,total,state) VALUES(1,'',4,1),(2,'',4,1)")
        .unwrap();
    db.finish_download(1).unwrap();
    let off = db.configure_index(false);
    db.finish_download(2).unwrap();
    assert!(db.history_hits(vec![1, 2]).unwrap().is_empty());
    assert!(!db.seed_index(off, true).unwrap());
    let on = db.configure_index(true);
    db.import_history(0, &[(3, "stale".into(), 2)], true)
        .unwrap();
    assert_eq!(db.history_hits(vec![1, 2, 3]).unwrap(), [1]);
    assert!(db.seed_index(on, true).unwrap());
    assert_eq!(db.history_hits(vec![1, 2, 3]).unwrap(), [1, 2]);
    assert!(!db.history_imported().unwrap());
}
