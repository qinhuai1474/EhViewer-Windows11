use super::*;
use std::fs;

fn setup() -> (Db, AsyncState) {
    let db = Db::open(Path::new(":memory:")).unwrap();
    db.upsert_download(&DownloadRecord {
        gid: 1,
        title: "Sample".into(),
        token: String::new(),
        label: String::new(),
        artist_from_tag: false, artist: String::new(),
        language: String::new(),
        group: String::new(),
        thumb: String::new(),
        total: 10,
        complete: 9,
        state: DownloadState::Download.as_i32(),
        dir: String::new(),
        url: String::new(),
    })
    .unwrap();
    let state = AsyncState {
        running: Some(1),
        queue: VecDeque::from([2]),
        pending_moves: HashMap::new(),
        cancels: HashMap::from([(1, Arc::new(AtomicBool::new(false)))]),
        deletion: None,
        retries: HashMap::new(),
    };
    (db, state)
}

fn failed() -> QueenResult {
    QueenResult::Failed {
        complete: 9,
        failed: 1,
    }
}

#[test]
fn separate_galleries_rotate_five_times_then_stop() {
    let (db, mut st) = setup();
    let mut second = db.get_download(1).unwrap().unwrap();
    second.gid = 2;
    db.upsert_download(&second).unwrap();
    st.queue.push_front(1);
    for round in 0..=5 {
        for gid in [1, 2] {
            assert_eq!(st.queue.pop_front(), Some(gid));
            st.running = Some(gid);
            st.settle(&db, gid, failed(), 5).unwrap();
            let rec = db.get_download(gid).unwrap().unwrap();
            assert_eq!(rec.complete, 9);
            if round < 5 {
                assert_eq!(rec.state, DownloadState::Wait.as_i32());
                assert_eq!(st.retries.get(&gid), Some(&(round + 1)));
                assert_eq!(st.queue.back(), Some(&gid));
            } else {
                assert_eq!(rec.state, DownloadState::Failed.as_i32());
            }
        }
    }
    assert!(st.queue.is_empty() && st.retries.is_empty());
}

#[test]
fn unavailable_skips_queue_retries_without_pausing_siblings() {
    let (db, mut st) = setup();
    st.settle(&db, 1, QueenResult::Unavailable { complete: 9 }, 5).unwrap();
    assert_eq!(st.queue, VecDeque::from([2]));
    let rec = db.get_download(1).unwrap().unwrap();
    assert_eq!((rec.state, rec.complete), (DownloadState::Failed.as_i32(), 9));
}

#[test]
fn successful_retry_clears_counter() {
    let (db, mut st) = setup();
    st.settle(&db, 1, failed(), 2).unwrap();
    assert_eq!(st.queue.pop_back(), Some(1));
    assert!(st.settle(&db, 1, QueenResult::Done { complete: 10 }, 2).unwrap());
    assert!(st.retries.is_empty());
    assert_eq!(st.queue, VecDeque::from([2]));
}

#[test]
fn zero_queue_retries_stops_until_explicit_resume() {
    let (db, mut st) = setup();
    st.settle(&db, 1, failed(), 0).unwrap();
    assert_eq!(st.queue, VecDeque::from([2]));
    let record = db.get_download(1).unwrap().unwrap();
    assert_eq!(record.complete, 9);
    assert_eq!(record.state, DownloadState::Failed.as_i32());
    assert!(!db.restore_candidates().unwrap().iter().any(|&(gid, _)| gid == 1));
    db.resume_download(1).unwrap();
    assert_eq!(db.get_download(1).unwrap().unwrap().state, DownloadState::Wait.as_i32());
}

#[test]
fn setup_retry_is_fifo_and_stops_at_limit() {
    let (db, mut st) = setup();
    st.settle(&db, 1, QueenResult::SetupFailed { complete: 9 }, 1).unwrap();
    assert_eq!(st.queue, VecDeque::from([2, 1]));
    assert_eq!(
        db.get_download(1).unwrap().unwrap().state,
        DownloadState::Wait.as_i32()
    );
    st.queue.clear();
    st.settle(&db, 1, QueenResult::SetupFailed { complete: 9 }, 1).unwrap();
    assert!(st.queue.is_empty());
    assert_eq!(
        db.get_download(1).unwrap().unwrap().state,
        DownloadState::Failed.as_i32()
    );
    db.delete_download(1).unwrap();
    assert!(st.settle(&db, 1, failed(), 5).is_err());
    assert!(st.queue.is_empty());
}

#[test]
fn pause_wins_over_late_result_and_resume_survives_cancel() {
    let (db, mut st) = setup();
    st.pause_queue();
    st.settle(&db, 1, failed(), 4).unwrap();
    assert_eq!(
        db.get_download(1).unwrap().unwrap().state,
        DownloadState::Paused.as_i32()
    );
    st.queue.push_back(1);
    st.settle(&db, 1, QueenResult::Cancelled { complete: 9 }, 4)
        .unwrap();
    assert_eq!(
        db.get_download(1).unwrap().unwrap().state,
        DownloadState::Wait.as_i32()
    );
    assert_eq!(st.queue, VecDeque::from([1]));
}

#[test]
fn finished_clears_errors_and_sets_progress() {
    let (db, mut st) = setup();
    db.report_page(1, 3, Some(("test", 1))).unwrap();
    assert!(st
        .settle(&db, 1, QueenResult::Done { complete: 10 }, 5)
        .unwrap());
    let dto = db.download_dtos().unwrap().remove(0);
    assert_eq!(dto.complete, 10);
    assert_eq!(dto.state, "finished");
    assert!(dto.failures.is_empty());
}

fn scratch(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("ehv-p0-{}-{name}", std::process::id()));
    fs::create_dir(&path).unwrap();
    path
}

#[test]
fn rollback_preserves_files_and_never_overwrites_a_competing_directory() {
    let root = scratch("rollback");
    let old = root.join("old");
    let new = root.join("new");
    fs::create_dir(&old).unwrap();
    fs::write(old.join("image"), b"original").unwrap();
    assert!(folders::move_then(&old, &new, || Err(rusqlite::Error::InvalidQuery)).is_err());
    assert_eq!(fs::read(old.join("image")).unwrap(), b"original");
    assert!(folders::move_then(&old, &new, || {
        fs::create_dir(&old).unwrap();
        Err(rusqlite::Error::InvalidQuery)
    })
    .is_err());
    assert!(old.is_dir());
    assert_eq!(fs::read(new.join("image")).unwrap(), b"original");
    assert!(folders::move_then(&old, &new, || panic!()).is_err());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn delete_failure_keeps_record_and_record_only_keeps_image() {
    let root = scratch("remove");
    let (db, _) = setup();
    let dir = gallery_download_path(&root, "", 1, "Sample");
    fs::create_dir_all(dir.parent().unwrap()).unwrap();
    fs::write(&dir, b"occupied").unwrap();
    assert!(folders::remove(&db, &root, 1, true).is_err());
    assert!(db.get_download(1).unwrap().is_some());
    fs::remove_file(&dir).unwrap();
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("00000001.jpg"), b"existing").unwrap();
    folders::remove(&db, &root, 1, false).unwrap();
    assert!(db.get_download(1).unwrap().is_none());
    assert!(dir.join("00000001.jpg").is_file());
    let (db, _) = setup();
    folders::remove(&db, &root, 1, true).unwrap();
    assert!(!dir.exists());
    let (db, _) = setup();
    folders::remove(&db, &root, 1, true).unwrap();
    assert!(db.get_download(1).unwrap().is_none());
    fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn active_delete_waits_for_worker_and_suppresses_retry() {
    let (db, mut st) = setup();
    let mut reply = st.defer_delete(1, false).unwrap();
    assert!(st.cancels[&1].load(Ordering::Relaxed));
    assert!(matches!(
        reply.try_recv(),
        Err(tokio::sync::oneshot::error::TryRecvError::Empty)
    ));
    assert!(db.get_download(1).unwrap().is_some());
    st.settle(&db, 1, failed(), 5).unwrap();
    assert!(!st.queue.contains(&1));
    let (erase, send) = st.deletion.take().unwrap();
    send.send(folders::remove(&db, Path::new(""), 1, erase))
        .unwrap();
    reply.await.unwrap().unwrap();
    assert!(db.get_download(1).unwrap().is_none());
}

#[test]
fn legacy_uploader_is_not_an_author_and_verified_credits_survive_backup() {
    let (db, _) = setup();
    let mut rec = db.get_download(1).unwrap().unwrap();
    rec.artist = "Poster".into();
    db.upsert_download(&rec).unwrap();
    let old = db.get_download(1).unwrap().unwrap();
    let (title, author, language) = rename_source("", Some(&old));
    assert!(author.is_none());
    assert_eq!(naming::plan_rename(title, author, language, &[]).unwrap(), "Sample");
    assert_eq!(naming::plan_rename("[Creator] Book", author, language, &[]).unwrap(), "Creator Book");
    rec.group = "Studio".into();
    assert_eq!(rename_source("", Some(&rec)).1, Some("Studio"));
    rec.artist = "Creator".into();
    rec.artist_from_tag = true;
    db.upsert_download(&rec).unwrap();
    let row = db.list_downloads().unwrap().remove(0);
    let mut json = serde_json::to_value(crate::db::DownloadDto::from(&row)).unwrap();
    let restored = crate::record_from_json(&json).unwrap();
    assert_eq!(rename_source("", Some(&restored)).1, Some("Creator"));
    json.as_object_mut().unwrap().remove("artistFromTag");
    assert!(!crate::record_from_json(&json).unwrap().artist_from_tag);
}
