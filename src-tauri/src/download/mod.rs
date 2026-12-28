//! Download manager & Tauri integration (port of SXJ `DownloadManager`).
//!
//! One gallery = one serial `SpiderQueen` task pulled from a FIFO wait queue.
//! State lives in SQLite (mirrors SXJ Dao); the manager translates queue / cancel /
//! progress into `download-changed` and `download-progress` Tauri events.

mod folders;
mod rename;
mod storage;
mod history;
use folders::relocate_gallery_dir;
type DeleteRequest = (bool, tokio::sync::oneshot::Sender<Result<(), String>>);
pub mod queen;
pub mod spider;
pub mod naming;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Emitter};
use tokio::sync::{Mutex as TokioMutex, Notify};

use crate::db::{Db, DownloadDto, DownloadRecord, DownloadState};
use crate::settings::Settings;

use queen::{ImageFetcher, NetworkImageFetcher, QueenResult, SpiderQueen};
use spider::{gallery_dir_name, gallery_download_path, SpiderInfo, SPIDER_INFO_FILENAME};

/// Emitted with the full download list whenever a download changes.
pub const EV_DOWNLOAD_CHANGED: &str = "download-changed";
/// Emitted with `{ gid, complete, total }` on each page finished.
pub const EV_DOWNLOAD_PROGRESS: &str = "download-progress";
/// Label used by the optional automatic completed-download archive.
pub const ARCHIVED_LABEL: &str = "已完成";

/// Shared, mostly-immutable manager handle; individual gallery work is isolated
/// in `SpiderQueen` tasks so a stop only affects its own gallery.
pub struct DownloadManager {
    db: Arc<Db>,
    settings: Arc<std::sync::Mutex<Settings>>,
    handle: AppHandle,
    state: TokioMutex<AsyncState>,
    rename_lock: TokioMutex<()>,
    rename_preview: std::sync::Mutex<Option<Vec<rename::Action>>>,
    notify: Arc<Notify>,
}

struct AsyncState {
    queue: VecDeque<u64>,
    running: Option<u64>,
    cancels: HashMap<u64, Arc<AtomicBool>>,
    deletion: Option<DeleteRequest>,
    /// gid -> target label for labels changed while the gallery was still
    /// downloading; the move is applied once the active worker completes.
    pending_moves: HashMap<u64, String>,
    /// Additional queue rounds already granted to each gallery.
    retries: HashMap<u64, u32>,
}

impl AsyncState {
    fn pause_queue(&mut self) -> Vec<u64> {
        for cancel in self.cancels.values() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.retries.clear();
        self.running.into_iter().chain(self.queue.drain(..)).collect()
    }
}

impl AsyncState {
    fn defer_delete(&mut self, gid: u64, erase: bool)
        -> Option<tokio::sync::oneshot::Receiver<Result<(), String>>> {
        let cancel = self.cancels.get(&gid)?;
        cancel.store(true, Ordering::Relaxed);
        let (send, receive) = tokio::sync::oneshot::channel();
        self.deletion = Some((erase, send));
        Some(receive)
    }

    fn settle(&mut self, db: &Db, gid: u64, result: QueenResult, max: u32)
        -> rusqlite::Result<bool> {
        let cancelled = self.cancels.get(&gid).is_some_and(|c| c.load(Ordering::Relaxed));
        let complete = match result {
            QueenResult::DiskFull { complete } | QueenResult::Done { complete } | QueenResult::SetupFailed { complete } | QueenResult::Failed { complete, .. }
            | QueenResult::Cancelled { complete } | QueenResult::Restricted { complete, .. } => complete,
        };
        let used = self.retries.get(&gid).copied().unwrap_or(0);
        let state = match result {
            _ if cancelled && self.queue.contains(&gid) => DownloadState::Wait,
            _ if cancelled => DownloadState::Paused,
            QueenResult::Done { .. } => {
                db.finish_download(gid)?;
                self.retries.remove(&gid);
                return Ok(true);
            }
            QueenResult::SetupFailed { .. } | QueenResult::Failed { .. }
                if used < max => DownloadState::Wait,
            QueenResult::SetupFailed { .. } | QueenResult::Failed { .. } => DownloadState::Failed,
            _ => DownloadState::Paused,
        };
        if state == DownloadState::Wait && !cancelled {
            db.retry_at_tail(gid, complete, used + 1)?;
            self.retries.insert(gid, used + 1);
            self.queue.push_back(gid);
        } else {
            db.transition(gid, complete, state)?;
            self.retries.remove(&gid);
        }
        Ok(false)
    }
}

impl DownloadManager {
    pub fn new(
        db: Arc<Db>,
        settings: Arc<std::sync::Mutex<Settings>>,
        handle: AppHandle,
    ) -> Self {
        Self {
            db,
            settings,
            handle,
            state: TokioMutex::new(AsyncState {
                queue: VecDeque::new(),
                running: None,
                cancels: HashMap::new(),
                deletion: None,
                pending_moves: HashMap::new(),
                retries: HashMap::new(),
            }),
            rename_lock: TokioMutex::new(()),
            rename_preview: std::sync::Mutex::new(None),
            notify: Arc::new(Notify::new()),
        }
    }

    /// Spawns the queue worker and (re)queues any incomplete downloads from disk.
    pub fn start(self: Arc<Self>) {
        let me = self.clone();
        self.db.configure_index(self.settings.lock().unwrap().download_index_enabled);
        tauri::async_runtime::spawn(async move { me.run_loop().await });
        let me = self.clone();
        tauri::async_runtime::spawn(async move {
            me.restore().await;
            me.refresh_index(false);
        });
    }

    pub fn manage_index(&self,action:&str)->Result<(u64,u64),String>{
        if action!="stats" {
            let root=self.download_root();
            let revision=self.db.configure_index(self.settings.lock().unwrap().download_index_enabled);
            let rows=match action {
                "clear"=>None,
                "rebuild" if self.db.index_active()=>Some(history::collect(&root,||self.db.current_scan(revision)).map_err(|_|"扫描未完成，原索引已保留")?),
                _=>return Err("请先开启索引".into())
            };
            self.db.replace_index(revision,rows).map_err(|_|"索引更新失败")?;
            self.emit_changed();
        }
        self.db.index_stats().map_err(|_|"读取索引失败".into())
    }

    pub fn refresh_index(self: &Arc<Self>, force: bool) {
        let settings = self.settings.lock().unwrap();
        let revision = self.db.configure_index(settings.download_index_enabled);
        let root = Self::root_for(&settings);
        drop(settings);
        if !self.db.index_active() {
            self.emit_changed();
            return;
        }
        let me = self.clone();
        tauri::async_runtime::spawn_blocking(move || {
            if history::migrate(&me.db, &root, revision, force).is_err() {
                if root.exists() { log::warn!("Gallery index scan incomplete"); }
            }
            if me.db.current_scan(revision) { me.emit_changed(); }
        });
    }

    /// Adds (or resumes) a gallery download.
    pub async fn start_download(
        &self,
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
        let rec = DownloadRecord {
            gid,
            token,
            title,
            label,
            artist_from_tag: !artist.trim().is_empty(),
            artist,
            language,
            group,
            thumb,
            state: DownloadState::Wait.as_i32(),
            total: total.max(1),
            complete: 0,
            dir: String::new(),
            url,
        };
        self.enqueue(gid, Some(rec)).await
    }

    pub(crate) async fn pause_restricted(&self, reason: &'static str) {
        let mut st = self.state.lock().await;
        if st.running.is_none() && st.queue.is_empty() { return; }
        for id in st.pause_queue() {
            if self.db.set_download_state(id, DownloadState::Paused.as_i32()).is_err() {
                log::warn!("Failed to persist paused download state");
            }
        }
        drop(st);
        self.emit_changed();
        let _ = self.handle.emit("download-restricted", reason);
    }

    pub async fn resume_download(&self, gid: u64) -> Result<(), String> {
        self.enqueue(gid, None).await
    }

    async fn enqueue(&self, gid: u64, new: Option<DownloadRecord>) -> Result<(), String> {
        {
            let mut st = self.state.lock().await;
            if crate::client::cooldown::active().is_some() {
                return Err("访问暂停中，请等待倒计时结束后手动继续".into());
            }
            if st.running == Some(gid) && st.deletion.is_some() {
                return Err("正在删除该任务".into());
            }
            if st.running == Some(gid) && st.cancels.get(&gid).is_some_and(|c| c.load(Ordering::Relaxed)) {
                self.db.resume_download(gid).map_err(|_| "无法恢复下载")?;
                if !st.queue.contains(&gid) { st.queue.push_back(gid); }
                drop(st);
                self.emit_changed();
                return Ok(());
            }
            if st.running == Some(gid) || st.queue.contains(&gid) {
                return Ok(());
            }
            if self.db.get_download(gid).map_err(|e| e.to_string())?.is_none() {
                let rec = new.ok_or("下载记录不存在")?;
                self.db.upsert_download(&rec).map_err(|e| e.to_string())?;
            } else {
                self.db.resume_download(gid).map_err(|e| e.to_string())?;
            }
            st.queue.push_back(gid);
        }
        self.emit_changed();
        self.notify.notify_one();
        Ok(())
    }

    pub fn while_idle<T>(&self, action: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        let mut state = self.state.try_lock().map_err(|_| "下载队列忙，请稍后重试")?;
        if state.running.is_some() || !state.queue.is_empty() || !state.pending_moves.is_empty() {
            return Err("请先暂停全部下载，等待任务停止后再恢复完整备份".into());
        }
        let result = action()?;
        state.retries.clear();
        Ok(result)
    }

    /// Pauses (cancels) or un-queues a download; the record keeps its progress.
    pub async fn stop_download(&self, gid: u64) -> Result<(), String> {
        {
            let mut st = self.state.lock().await;
            if let Some(rec) = self.db.get_download(gid).map_err(|e| e.to_string())? {
                if rec.state == DownloadState::Finish.as_i32() { return Ok(()); }
                self.db.set_download_state(gid, DownloadState::Paused.as_i32()).map_err(|e| e.to_string())?;
            }
            st.retries.remove(&gid);
            st.queue.retain(|g| *g != gid);
            if st.running == Some(gid) {
                if let Some(c) = st.cancels.get(&gid) {
                    c.store(true, Ordering::Relaxed);
                }
            }
        }
        self.emit_changed();
        Ok(())
    }

    /// Removes a download from the DB and (optionally) its files on disk.
    pub async fn delete_download(&self, gid: u64, erase: bool) -> Result<(), String> {
        let mut st = self.state.lock().await;
        if st.running == Some(gid) && st.deletion.is_some() {
            return Err("正在删除该任务".into());
        }
        let rec = self.db.get_download(gid).map_err(|_| "读取记录失败")?;
        if rec.is_some_and(|r| r.state != DownloadState::Finish.as_i32()) {
            self.db.set_download_state(gid, DownloadState::Paused.as_i32()).map_err(|_|"暂停任务失败")?;
        }
        st.queue.retain(|g| *g != gid);
        st.retries.remove(&gid);
        st.pending_moves.remove(&gid);
        // The worker owns cleanup after all page writers have joined.
        let result = if let Some(receive) = st.defer_delete(gid, erase) {
            drop(st);
            receive.await.map_err(|_| "等待下载停止失败")?
        } else {
            let result = folders::remove(&self.db, &self.download_root(), gid, erase);
            drop(st);
            result
        };
        self.emit_changed();
        result
    }

    pub async fn relabel_download(&self, gid: u64, label: &str) -> Result<(), String> {
        let mut st = self.state.lock().await;
        if st.running == Some(gid) {
            if st.deletion.is_some() { return Err("正在删除该任务".into()); }
            st.pending_moves.insert(gid, label.into());
        } else {
            folders::relabel(&self.db, &self.download_root(), gid, label)?;
        }
        drop(st);
        self.emit_changed();
        Ok(())
    }

    /// Returns the full download list.
    pub fn list_downloads(&self) -> Result<Vec<DownloadDto>, String> {
        self.db.download_dtos().map_err(|e| e.to_string())
    }

    /// Archives every finished item still in the default label. Safe to call
    /// repeatedly: already-archived and non-default records are ignored.
    pub async fn archive_completed_defaults(&self) -> Result<usize, String> {
        if !self.archive_completed_enabled() {
            return Ok(0);
        }
        let recs = self.db.list_downloads().map_err(|e| e.to_string())?;
        let mut archived = 0usize;
        for rec in recs.iter().filter(|r| should_archive_completed(r)) {
            match self.relabel_download(rec.gid, ARCHIVED_LABEL).await {
                Ok(()) => archived += 1,
                Err(e) => log::warn!("failed to archive download {}: {}", rec.gid, e),
            }
        }
        Ok(archived)
    }

    pub async fn rename_dirs(&self, preview: bool, selected: Option<Vec<usize>>) -> Result<naming::RenameReport, String> {
        let _serial = self.rename_lock.lock().await;
        let settings = self.settings.lock().unwrap().clone();
        let db = self.db.clone();
        let plan = tokio::task::spawn_blocking(move || rename::plan(&db, &settings))
            .await.map_err(|_| "扫描失败")??;
        if preview {
            *self.rename_preview.lock().unwrap() = Some(plan.moves);
            return Ok(plan.report);
        }
        let expected = self.rename_preview.lock().unwrap().take();
        if expected.as_ref() != Some(&plan.moves) {
            return Err("目录或任务已变化，请重新扫描预览".into());
        }
        let mut report = plan.report;
        let selected = selected.map(|rows|rows.into_iter().collect::<HashSet<_>>());
        for action in plan.moves {
            if selected.as_ref().is_some_and(|rows| !rows.contains(&action.row)) {
                report.renamed -= 1;
                report.skipped += 1;
                report.entries[action.row].status = "skipped".into();
                continue;
            }
            let state = self.state.lock().await;
            action.apply(&self.db, state.running, &mut report);
        }
        if report.renamed > 0 { self.emit_changed(); }
        Ok(report)
    }

    /// Single background worker: pulls the next waiting gallery in FIFO order,
    /// runs it to completion, then rests the configured interval before the next
    /// task. Incomplete galleries return to the tail up to `queue_retries`
    /// so the whole queue drains to completion; once a task exceeds its limit it
    /// is dropped and the worker advances. The loop only idles when empty.
    async fn run_loop(&self) {
        loop {
            self.notify.notified().await;
            let cancel = Arc::new(AtomicBool::new(false));
            let gid = {
                let mut st = self.state.lock().await;
                if st.running.is_some() {
                    continue;
                }
                let Some(gid) = st.queue.pop_front() else { continue };
                st.cancels.insert(gid, cancel.clone());
                st.running = Some(gid);
                gid
            };
            let rounds = self.settings.lock().unwrap().queue_retries;
            let result = self.run_gallery(gid, cancel.clone()).await;
            {
                let mut st = self.state.lock().await;
                if matches!(&result, QueenResult::Restricted { .. } | QueenResult::DiskFull { .. }) {
                    for id in st.pause_queue() {
                        if id != gid && self.db.set_download_state(id, DownloadState::Paused.as_i32()).is_err() {
                            log::warn!("Failed to pause queued task");
                        }
                    }
                    if let QueenResult::Restricted{reason,..}=&result {
                        let _ = self.handle.emit("download-restricted", *reason);
                    } else {
                        let _ = self.handle.emit("download-error", "下载磁盘空间不足，队列已暂停。请释放空间后手动继续（预留 128 MiB）");
                    }
                }
                let done = st.settle(&self.db, gid, result, rounds)
                    .unwrap_or_else(|_| {
                        st.queue.retain(|id| *id != gid);
                        st.retries.remove(&gid);
                        let _ = self.db.set_download_state(gid, DownloadState::Paused.as_i32());
                        let _ = self.handle.emit("download-error", "保存任务状态失败，请检查存储空间");
                        false
                    });
                let root = self.download_root();
                if let Some((erase, send)) = st.deletion.take() {
                    let _ = send.send(folders::remove(&self.db, &root, gid, erase));
                } else {
                    let mut label = st.pending_moves.remove(&gid);
                    if done {
                        if let Ok(Some(rec)) = self.db.get_download(gid) {
                            if !crate::background::hidden(&self.handle) {
                                let _ = self.handle.emit(EV_DOWNLOAD_PROGRESS,
                                    serde_json::json!({"gid":gid,"complete":rec.total,"total":rec.total}));
                            }
                            if label.is_none() && self.archive_completed_enabled() && should_archive_completed(&rec) {
                                label = Some(ARCHIVED_LABEL.into());
                            }
                        }
                    }
                    if let Some(label) = label {
                        if let Err(message) = folders::relabel(&self.db, &root, gid, &label) {
                            let _ = self.handle.emit("download-error", message);
                        }
                    }
                }
                st.running = None;
                st.cancels.remove(&gid);
            }
            self.emit_changed();
            let interval = self.download_interval();
            if !cancel.load(Ordering::Relaxed) && !interval.is_zero() {
                tokio::time::sleep(interval).await;
            }
            self.notify.notify_one();
        }
    }

    async fn run_gallery(&self, gid: u64, cancel: Arc<AtomicBool>) -> QueenResult {
        let (rec, dir) = {
            let _guard = self.state.lock().await;
            let Some(mut rec) = self.db.get_download(gid).ok().flatten() else {
                return QueenResult::Cancelled { complete: 0 };
            };
            if cancel.load(Ordering::Relaxed) {
                return QueenResult::Cancelled { complete: rec.complete };
            }
            rec.total = rec.total.max(1);
            let dir = gallery_download_path(&self.download_root(), &rec.label, gid, &rec.title);
            if let Err(e)=std::fs::create_dir_all(&dir).and_then(|_|storage::ensure(&dir,0)){
                if storage::full(&e){return QueenResult::DiskFull{complete:rec.complete}}
                return QueenResult::SetupFailed{complete:rec.complete};
            }
            if self.db.begin_task(gid, &dir.to_string_lossy(), rec.total).is_err() {
                return QueenResult::SetupFailed { complete: rec.complete };
            }
            (rec, dir)
        };
        self.emit_changed();

        let fetch: Arc<dyn ImageFetcher> =
            Arc::new(NetworkImageFetcher::new(
            self.site(),
            gid,
            rec.token.clone(),
            self.download_always_original(),
        ));

        let db = self.db.clone();
        let handle = self.handle.clone();
        let reports = db.clone();
        let queen = SpiderQueen::new(
            rec.total,
            self.download_threads(),
            self.idle_timeout(),
            self.max_retries(),
            dir.clone(),
            fetch,
            cancel,
        )
        .with_previous(rec.complete)
        .with_lookahead(self.settings.lock().unwrap().download_lookahead)
        .with_report(Arc::new(move |page, failure| {
            if reports.report_page(gid, page, failure).is_err() {
                log::warn!("Failed to update page status");
            }
        }))
        .on_page(move |complete, total| {
            if complete < total && db.set_download_progress(gid, complete).is_err() { log::warn!("Progress update failed"); }
            if crate::background::hidden(&handle) { return; }
            // Per-page progress is delivered via the lightweight event only;
            // the full-list `download-changed` event fires on real state changes
            // (start/stop/delete/finish) via `emit_changed`.
            let _ = handle.emit(
                EV_DOWNLOAD_PROGRESS,
                serde_json::json!({ "gid": gid, "complete": complete, "total": total }),
            );
        });

        let result = queen.run().await;
        if matches!(result, QueenResult::Done { .. }) {
            let info = SpiderInfo { gid, token: rec.token, pages: rec.total as i32, ..Default::default() };
            let _ = info.write(&dir.join(SPIDER_INFO_FILENAME));
        }
        result
    }

    async fn restore(&self) {
        { let _guard = self.state.lock().await; self.migrate_flat_dirs().await; }
        let recs = self.db.list_downloads().unwrap_or_default();
        let mut any = false;
        for rec in &recs {
            let st = DownloadState::from_i32(rec.state);
            if rec.total == 0 {
                continue;
            }
            if !should_restore(st) {
                continue;
            }
            // The worker verifies the actual files once before scheduling any pages.
            let complete = rec.complete;
            let mut q = self.state.lock().await;
            if q.running == Some(rec.gid) || q.queue.contains(&rec.gid)
                || !matches!(self.db.get_download(rec.gid), Ok(Some(r)) if r.state == rec.state) {
                continue;
            }
            let state = if crate::client::cooldown::active().is_some() {
                DownloadState::Paused
            } else { DownloadState::Wait };
            if self.db.transition(rec.gid, complete, state).is_ok() && state == DownloadState::Wait {
                q.retries.insert(rec.gid,self.db.rounds(rec.gid).unwrap_or(0));
                q.queue.push_back(rec.gid);
                any = true;
            }
        }
        if any {
            self.notify.notify_one();
        }
        if self.archive_completed_enabled() {
            if let Err(e) = self.archive_completed_defaults().await {
                log::warn!("failed to migrate completed downloads to archive: {}", e);
            }
        }
        self.emit_changed();
    }

    /// Migrates galleries still sitting flat under the download root (the old
    /// `<root>/<gid>-<title>` layout) into their label sub-folder. Idempotent:
    /// after the first run the record's `dir` points inside the label folder,
    /// so nothing is moved again.
    async fn migrate_flat_dirs(&self) {
        let root = self.download_root();
        let recs = self.db.list_downloads().unwrap_or_default();
        for rec in &recs {
            let target = gallery_download_path(&root, &rec.label, rec.gid, &rec.title);
            if target.is_dir() {
                continue;
            }
            let old = if rec.dir.is_empty() {
                root.join(gallery_dir_name(rec.gid, &rec.title))
            } else {
                PathBuf::from(&rec.dir)
            };
            if is_flat_under(&root, &old) && old.is_dir() {
                relocate_gallery_dir(&self.db, rec.gid, &old, &target);
            }
        }
    }

    fn download_root(&self) -> PathBuf {
        Self::root_for(&self.settings.lock().unwrap())
    }

    pub(crate) fn root_for(settings: &Settings) -> PathBuf {
        if let Some(d) = &settings.download_dir {
            if !d.is_empty() {
                return PathBuf::from(d);
            }
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            PathBuf::from(profile).join("Pictures").join("EhViewer")
        } else {
            std::env::temp_dir().join("ehviewer")
        }
    }

    fn archive_completed_enabled(&self) -> bool {
        self.settings.lock().unwrap().download_archive_completed
    }

    fn site(&self) -> u8 {
        self.settings.lock().unwrap().site
    }

    fn download_always_original(&self) -> bool {
        self.settings.lock().unwrap().download_always_original
    }

    fn download_threads(&self) -> usize {
        self.settings
            .lock()
            .unwrap()
            .download_threads
            .clamp(1, 10) as usize
    }

    fn idle_timeout(&self) -> Duration {
        Duration::from_secs(self.settings.lock().unwrap().timeout_secs.max(1))
    }

    fn max_retries(&self) -> u32 {
        self.settings.lock().unwrap().max_retries
    }

    fn download_interval(&self) -> Duration {
        Duration::from_secs(self.settings.lock().unwrap().download_interval_secs)
    }

    pub(crate) fn emit_changed(&self) {
        if crate::background::hidden(&self.handle) { return; }
        let Ok(list) = self.list_downloads() else { return };
        let _ = self.handle.emit(EV_DOWNLOAD_CHANGED, list);
    }
}

// Restart must not grant an exhausted or manually paused task another budget.
fn should_restore(state: DownloadState) -> bool {
    matches!(state, DownloadState::Wait | DownloadState::Download)
}

/// True when `path` sits directly under `root` (the old flat layout) rather
/// than under a label sub-folder.
fn is_flat_under(root: &Path, path: &Path) -> bool {
    path.parent().map_or(false, |p| p == root)
}

/// `Some(s)` when the stored field is non-empty, else `None` (used to pass
/// optional author / language metadata into the rename pipeline).
fn opt_str(s: &str) -> Option<&str> {
    if s.trim().is_empty() {
        None
    } else {
        Some(s)
    }
}

fn rename_source<'a>(
    folder_title: &'a str,
    rec: Option<&'a DownloadRecord>,
) -> (&'a str, Option<&'a str>, Option<&'a str>) {
    match rec {
        Some(rec) => (
            rec.title.as_str(),
            // Older versions also stored uploader names here. Never infer
            // authorship from an unverified legacy value.
            opt_str(&rec.artist).filter(|_| rec.artist_from_tag).or_else(|| opt_str(&rec.group)),
            opt_str(rec.language.as_str()),
        ),
        None => (folder_title, None, None),
    }
}

fn should_archive_completed(rec: &DownloadRecord) -> bool {
    DownloadState::from_i32(rec.state) == DownloadState::Finish && rec.label.trim().is_empty()
}

/// Moves the gallery folder `old` -> `new` (creating `new`'s parent) and, on
/// success, updates the stored download `dir`. Must be called while the gallery
/// is not being written to, to avoid racing the active spider.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restriction_stops_active_and_waiting_jobs_but_keeps_pending_moves() {
        let cancel = Arc::new(AtomicBool::new(false));
        let mut state = AsyncState {
            queue: VecDeque::from([2, 3]),
            running: Some(1),
            cancels: HashMap::from([(1, cancel.clone())]),
            deletion: None,
            pending_moves: HashMap::from([(1, "sample".into())]),
            retries: HashMap::from([(2, 1)]),
        };
        assert_eq!(state.pause_queue(), [1, 2, 3]);
        assert!(cancel.load(Ordering::Relaxed));
        assert!(state.retries.is_empty() && state.queue.is_empty());
        assert!(state.pending_moves.contains_key(&1));
    }


    #[test]
    fn interval_helper_reads_configurable_setting() {
        let s = Settings::default();
        assert_eq!(s.download_interval_secs, 5, "default interval is 5s");
        let d = Duration::from_secs(s.download_interval_secs);
        assert_eq!(d, Duration::from_secs(5));
    }

    #[test]
    fn completed_defaults_are_archive_candidates() {
        let mut rec = DownloadRecord {
            gid: 1,
            token: String::new(),
            title: "Gal".into(),
            label: String::new(),
            artist_from_tag: false, artist: String::new(),
            language: String::new(),
            group: String::new(),
            thumb: String::new(),
            state: DownloadState::Finish.as_i32(),
            total: 1,
            complete: 1,
            dir: String::new(),
            url: String::new(),
        };
        assert!(should_archive_completed(&rec));
        rec.label = "  ".into();
        assert!(should_archive_completed(&rec));
        rec.label = "收藏".into();
        assert!(!should_archive_completed(&rec));
        rec.label.clear();
        rec.state = DownloadState::Wait.as_i32();
        assert!(!should_archive_completed(&rec));
    }

    #[test]
    fn offqueue_rename_uses_folder_title() {
        let title = "[Author] Folder Title";
        let (resolved, artist, language) = rename_source(title, None);
        assert_eq!(resolved, title);
        assert!(artist.is_none());
        assert!(language.is_none());

        let rec = DownloadRecord {
            gid: 1,
            token: String::new(),
            title: "DB Title".into(),
            label: String::new(),
            artist_from_tag: true,
            artist: "DB Artist".into(),
            language: "chinese".into(),
            group: String::new(),
            thumb: String::new(),
            state: DownloadState::Finish.as_i32(),
            total: 1,
            complete: 1,
            dir: String::new(),
            url: String::new(),
        };
        let (resolved, artist, language) = rename_source(title, Some(&rec));
        assert_eq!(resolved, "DB Title");
        assert_eq!(artist, Some("DB Artist"));
        assert_eq!(language, Some("chinese"));
    }

    #[test]
    fn flat_detection() {
        let root = Path::new("R");
        assert!(is_flat_under(root, &root.join("1-Gal")));
        assert!(!is_flat_under(root, &root.join("Fav").join("1-Gal")));
        assert!(!is_flat_under(root, Path::new("other")));
    }

    #[test]
    fn relocate_moves_folder_and_updates_dir() {
        let root = std::env::temp_dir().join(format!("ehv-mv-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let db = Db::open(&root.join("test.sqlite")).unwrap();
        db.upsert_download(&DownloadRecord {
            gid: 1,
            token: String::new(),
            title: "Gal".into(),
            label: String::new(),
            artist_from_tag: false, artist: String::new(),
            language: String::new(),
            group: String::new(),
            thumb: String::new(),
            state: DownloadState::Finish.as_i32(),
            total: 10,
            complete: 10,
            dir: String::new(),
            url: String::new(),
        })
        .unwrap();
        let flat = root.join("1-Gal");
        let wrapped = root.join("Fav").join("1-Gal");
        std::fs::create_dir_all(&flat).unwrap();
        std::fs::write(flat.join("00000001.jpg"), b"x").unwrap();

        assert!(relocate_gallery_dir(&db, 1, &flat, &wrapped));
        assert!(!flat.exists());
        assert!(wrapped.join("00000001.jpg").is_file());
        let rec = db.get_download(1).unwrap().unwrap();
        assert_eq!(rec.dir, wrapped.to_string_lossy());

        // Relocating again to the same place is a no-op.
        assert!(!relocate_gallery_dir(&db, 1, &wrapped, &wrapped));
        std::fs::remove_dir_all(&root).ok();
    }
}

#[cfg(test)]
mod lifecycle_tests;
