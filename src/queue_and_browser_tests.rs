use super::*;
use backend::{Action, Options};
use ehviewer_native::{
    db::DownloadRow,
    events::{Event, Events},
    settings::Settings,
};
use queue::{Cmd, Queue};
fn row(id: u64, state: &'static str) -> DownloadRow {
    DownloadRow {
        label_order: 1,
        gid: id,
        title: format!("Sample {id}"),
        label: if id % 2 == 0 { "Book" } else { "" }.into(),
        token: String::new(),
        thumb: String::new(),
        state,
        complete: 0,
        total: 10,
        url: String::new(),
        failures: vec![],
    }
}
#[test]
fn filter_paging_and_stable_selection() {
    let mut q = Queue::default();
    q.options = Options::from(&Settings::default());
    q.replace((1..=10000).map(|id| row(id, "paused")).collect());
    q.label = 0;
    q.filter(true);
    assert_eq!(q.pages(720.), 1112);
    q.turn(9999, 720.);
    assert_eq!(q.page, 1111);
    q.selected.extend([2, 4]);
    q.label = q.labels.iter().position(|v| v == "Book").unwrap();
    q.query = "sample 2".into();
    q.filter(true);
    assert_eq!(q.page, 0);
    assert_eq!(q.filtered[0], 1);
    assert!(!q.filtered.contains(&2));
    q.replace(vec![row(2, "failed")]);
    assert_eq!(q.selected.len(), 1);
    assert_eq!(q.failures.len(), 1);
    q.status = 1;
    q.filter(true);
    assert!(q.filtered.is_empty());
}
#[test]
fn batch_actions_do_not_toggle_rows() {
    let mut q = Queue::default();
    q.replace(vec![row(1, "downloading")]);
    q.selecting = true;
    assert_eq!(q.hit(1000., 720., 154., 179.), Hit::Dl(Cmd::Row(1)));
    assert_eq!(
        q.hit(1000., 720., 767., 194.),
        Hit::Dl(Cmd::Task(Action::Pause, 1))
    );
    q.confirm = vec![1];
    assert_eq!(q.hit(1000., 720., 110., 360.), Hit::None);
    assert_eq!(q.hit(1000., 720., 650., 400.), Hit::Dl(Cmd::Confirm));
    assert!(!q.erase);
}
#[test]
fn minimize_suppresses_progress_but_preserves_alerts() {
    let (tx, rx) = std::sync::mpsc::channel();
    let ev = Events::new(move |e| tx.send(e).unwrap());
    ev.set_hidden(true);
    ev.changed();
    ev.progress(1, 2, 3);
    ev.notice("test");
    ev.set_hidden(false);
    ev.progress(1, 3, 3);
    assert!(matches!(rx.recv().unwrap(), Event::Notice(_)));
    assert!(matches!(rx.recv().unwrap(), Event::Progress(1, 3, 3)));
    assert!(rx.try_recv().is_err());
}
#[test]
fn no_sample_leak_on_empty_online_page() {
    let mut v = View::default();
    assert!(v.rows().is_empty());
    v.list.loading = true;
    assert_eq!(v.rows().len(), 12);
    v.list.loading = false;
    v.list.items.push(Default::default());
    assert_eq!(v.rows(), vec![0]);
}
#[test]
fn links_are_site_scoped() {
    let link = backend::gallery_link;
    assert_eq!(
        link("https://e-hentai.org/g/123/aaaaaaaaaa/", 0).unwrap().0,
        123
    );
    for s in [
        "https://example.invalid/g/123/a/",
        "https://e-hentai.org/g/0/a/",
        "http://e-hentai.org/g/123/a/",
        "https://e-hentai.org/g/123/a/extra",
    ] {
        assert!(link(s, 0).is_none())
    }
}
#[test]
fn long_page_scroll_preserves_configured_count() {
    let mut q = Queue::default();
    let mut s = Settings::default();
    s.download_list_page_size = 50;
    q.options = Options::from(&s);
    q.replace((1..=104).map(|id| row(id, "paused")).collect());
    q.label = 0;
    q.filter(true);
    assert_eq!(q.pages(720.), 3);
    for _ in 0..20 {
        q.scroll_rows(1, 720.)
    }
    assert_eq!(q.window(720.), 42..50);
    q.turn(1, 720.);
    assert_eq!(q.window(720.), 50..58);
    q.turn(1, 720.);
    assert_eq!(q.window(720.), 100..104);
    q.filter(true);
    assert_eq!(q.window(720.), 0..8);
    q.selecting = true;
    q.scroll_pixels(30, 720.);
    assert_eq!(q.hit(1000., 720., 154., 170.), Hit::Dl(Cmd::Row(1)));
    assert_eq!(q.hit(1000., 720., 154., 198.), Hit::None);
    assert_eq!(q.hit(1000., 720., 154., 210.), Hit::Dl(Cmd::Row(2)));
    q.scroll_pixels(-90, 720.);
    assert_eq!(q.top, 0);
}

#[test]
fn label_count_thumbnail_and_modals() {
    let mut q = Queue::default();
    q.options = Options::from(&Settings::default());
    q.options.thumb = true;
    q.replace((1..=12).map(|id| row(id, "paused")).collect());
    q.label = 0;
    q.filter(true);
    q.layout(1000., 720.);
    assert!(q.chips.iter().any(|c| c.3 == "Book  6"));
    q.selecting = true;
    assert_eq!(q.hit(1000., 720., 154., 244.), Hit::Dl(Cmd::Row(1)));
    assert_eq!(q.hit(1000., 720., 154., 273.), Hit::Dl(Cmd::Row(2)));
    assert_eq!(q.hit(1000., 720., 912., 693.), Hit::None);
    q.detail = Some(0);
    assert_eq!(q.hit(1000., 720., 154., 244.), Hit::None);
    assert_eq!(q.hit(1000., 720., 760., 125.), Hit::Dl(Cmd::Details));
}
#[test]
fn gallery_count_and_fullscreen_hit_area() {
    let mut v = View::default();
    v.list.nav.result_count = "Found 1,201 results".into();
    assert_eq!(v.list_pages(), 49);
    v.list.nav.pages = 37;
    assert_eq!(v.list_pages(), 37);
    v.full = true;
    v.reader = Some(0);
    assert_eq!(v.reader_left(), 0.);
    assert_eq!(v.hit(30., 22.), Hit::Scene(viewer::Act::Return));
    v.slide(228.);
    v.total = 101;
    v.slide(228.);
    assert_eq!(v.reader, Some(50));
}

#[test]
fn pinned_labels_and_creation_order_survive_refresh() {
    let mut q = Queue::default();
    q.replace(vec![]);
    assert_eq!(q.labels, ["全部标签", "默认", "已完成"]);
    assert_eq!(q.label, 1);
    let mut first = row(99, "paused");
    first.label = "Z".into();
    first.label_order = 1;
    let mut second = row(11, "paused");
    second.label = "A".into();
    second.label_order = 2;
    q.replace(vec![second, first]);
    assert_eq!(q.labels, ["全部标签", "默认", "已完成", "Z", "A"]);
    q.label = 4;
    q.replace(vec![]);
    assert_eq!(q.label, 1);
}
