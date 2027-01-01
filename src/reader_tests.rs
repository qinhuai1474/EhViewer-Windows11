use super::*;
use ehviewer_native::{client::err::EhResult, db::Db, download::queen::ImageFetcher};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use viewer::*;
#[test]
fn single_page_and_thousand_page_slider() {
    let mut v = View {
        total: 1,
        ..Default::default()
    };
    v.slide(350.);
    assert_eq!(v.reader, Some(0));
    v.total = 1001;
    v.slide(280.);
    assert_eq!(v.reader, Some(500));
    v.slide(350.);
    assert_eq!(v.reader, Some(1000));
    v.jump(9999);
    assert_eq!(v.reader, Some(1000));
}
#[test]
fn preferences_and_titles() {
    assert_eq!(title("fallback", Some("  "), true), "fallback");
    assert_eq!(title("one", Some("two"), true), "two");
    assert_eq!(title("one", Some("two"), false), "one");
    let mut v = View::default();
    v.scale_at(0.);
    assert_eq!(v.prefs.scale, 20);
    v.scale_at(1200.);
    assert_eq!(v.prefs.scale, 500);
}
#[test]
fn progress_and_corrections_are_scoped() {
    let db = Db::open(Path::new(":memory:")).unwrap();
    db.save_reading_progress(1, 9).unwrap();
    db.set_orientation(1, 9, 3, true).unwrap();
    assert_eq!(db.orientations(1).unwrap()[&9], (3, true));
    assert!(db.orientations(2).unwrap().is_empty());
    assert_eq!(db.get_reading_progress(2).unwrap(), 0);
    db.set_orientation(1, 9, 0, false).unwrap();
    assert!(db.orientations(1).unwrap().is_empty());
    assert_eq!(db.get_reading_progress(1).unwrap(), 9);
}
type F<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = EhResult<T>> + Send + 'a>>;
struct Mock(AtomicUsize);
impl ImageFetcher for Mock {
    fn resolve(&self, _: u32) -> F<'_, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok("test".into()) })
    }
    fn fetch(&self, _: u32, _: String, _: std::time::Duration) -> F<'_, Vec<u8>> {
        Box::pin(async { Ok(COVERS[2].to_vec()) })
    }
}
#[test]
fn local_priority_missing_page_fallback_and_session_isolation() {
    let b = backend::Backend::open(HWND::default(), true, true, false).unwrap();
    let tmp = b.folder.parent().unwrap().to_owned();
    let net = Arc::new(Mock(AtomicUsize::new(0)));
    let source = Arc::new(Source {
        files: None,
        gid: 1,
        token: "test".into(),
        path: Some(b.folder.clone()),
        demo: false,
        net: net.clone(),
        preview: Default::default(),
    });
    std::fs::write(b.folder.join("00000001.jpg"), COVERS[0]).unwrap();
    std::fs::write(b.folder.join("00000003.jpg"), b"invalid").unwrap();
    for i in 0..3 {
        let task = b.page(77, source.clone(), i, 512);
        loop {
            if let backend::Update::Book(77, Message::Image(n, result)) =
                b.rx.recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap()
            {
                assert_eq!(n, i);
                assert!(result.is_ok());
                break;
            }
        }
        drop(task);
        assert_eq!(net.0.load(Ordering::SeqCst), i);
    }
    let mut a = App {
        backend: Some(b),
        ..Default::default()
    };
    a.v.q.demo = true;
    a.v.w = 1000.;
    a.v.h = 720.;
    a.open_gallery(a.v.gallery(0), Some(0));
    let serial = a.v.session.serial;
    a.scene(Act::Previews);
    a.scene(Act::Turn(-1));
    assert_eq!(a.v.session.book.as_ref().unwrap().previews, Some(0));
    a.scene(Act::Turn(500));
    assert_eq!(a.v.session.book.as_ref().unwrap().previews, Some(80));
    a.scene(Act::Page(99));
    a.v.arrive(serial, Message::Error("stale"));
    assert!(a.v.session.book.as_ref().unwrap().error.is_none());
    a.scene(Act::Dir(2));
    a.v.jump(0);
    let h = a.v.geometry(0).1;
    a.v.vertical(h + 15.);
    assert_eq!(a.v.reader, Some(1));
    assert!((a.v.session.py - 10.).abs() < 0.1);
    a.v.vertical(-15.);
    assert_eq!(a.v.reader, Some(0));
    a.scene(Act::Return);
    assert!(a.v.session.book.as_ref().unwrap().previews.is_none());
    a.close_scene();
    let dir = tmp.join("local-reader");
    std::fs::create_dir_all(dir.join("nested.jpg")).unwrap();
    std::fs::write(dir.join("note.txt"), b"text").unwrap();
    assert!(backend::local_files(&dir).is_err());
    for name in [
        "page10.JPG",
        "page2.png",
        "page1.jpeg",
        "page3.GIF",
        "page4.bmp",
        "page5.webp",
    ] {
        std::fs::write(dir.join(name), COVERS[0]).unwrap();
    }
    let files = backend::local_files(&dir).unwrap();
    assert_eq!(files.len(), 6);
    assert!(files[1].ends_with("page2.png") && files[5].ends_with("page10.JPG"));
    a.open_local(&dir);
    assert_eq!(a.v.reader, Some(0));
    assert_eq!(a.v.total, 6);
    let b = a.backend.as_ref().unwrap();
    let src = a.v.session.book.as_ref().unwrap().src.clone();
    let _task = b.page(88, src, 1, 500);
    loop {
        if let backend::Update::Book(88, Message::Image(1, result)) =
            b.rx.recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
        {
            assert!(result.is_ok());
            break;
        }
    }
    a.v.jump(2);
    a.scene(Act::Return);
    assert!(a.v.reader.is_none() && a.v.session.book.is_none());
    assert!(a
        .backend
        .as_ref()
        .unwrap()
        .db
        .get_download(0)
        .unwrap()
        .is_none());
    drop(a);
    assert_eq!(
        tmp,
        std::env::temp_dir().join(format!("ehv-native-bench-{}", std::process::id()))
    );
    std::fs::remove_dir_all(tmp).unwrap();
}

#[test]
fn toolbar_custom_scale_precedes_fullscreen() {
    let mut v = View::default();
    v.prefs.zoom = 4;
    assert_eq!(v.reader_hit(635., 22.), Hit::Scene(viewer::Act::Scale));
    v.scale_at(570.);
    assert_eq!(v.prefs.scale, 20);
    v.scale_at(699.);
    assert_eq!(v.prefs.scale, 500);
    assert_eq!(v.reader_hit(774., 22.), Hit::Full);
    v.prefs.zoom = 3;
    assert_eq!(v.reader_hit(590., 22.), Hit::Full);
}
