use super::*;
use backend::{Action, Command, Update};
use queue::Cmd;
impl App {
    pub(super) unsafe fn browse(&mut self, c: Option<String>) {
        let v = &mut self.v;
        v.list.requested = Some(v.query.clone());
        v.list.loading = true;
        v.list.list_error = false;
        v.list.scroll = 0.;
        v.q.notice.clear();
        v.list.next = None;
        v.list.prev = None;
        v.list.generation = self.backend.as_ref().unwrap().browse(
            v.search.clone(),
            v.prefs.jp,
            v.tab == 1,
            if v.tab == 1 {
                String::new()
            } else {
                v.query.clone()
            },
            c,
        );
    }
    pub(super) unsafe fn sync(&mut self, h: HWND) {
        let b = self.backend.as_mut().unwrap();
        let v = &mut self.v;
        for e in b.rx.try_iter() {
            match e {
                Update::Added(id, ok) => {
                    if ok {
                        v.q.ids.insert(id);
                        if v.flash == Some(id) {
                            v.flash = None;
                        }
                    } else {
                        v.flash = Some(id);
                        SetTimer(Some(h), timer::DOWNLOAD_ERROR, 1400, None);
                    }
                }
                Update::Local(id, result) => {
                    let q = &mut v.q;
                    if id == q.scan {
                        q.scanning = false;
                        match result {
                            Ok(list) => q.galleries = list,
                            Err(msg) => q.scan_error = Some(msg),
                        }
                        if q.local {
                            q.filter(true);
                            v.panel.invalidate();
                        }
                    }
                }
                Update::Queue(r) => v.q.replace(r),
                Update::Bytes(id, n) => v.q.bytes(id, n),
                Update::Progress(id, n, t) => v.q.progress(id, n, t),
                Update::Changed => b.send(Command::Refresh),
                Update::Notice(m) => {
                    if m != "已加入下载队列" && v.restriction().is_none() {
                        v.alert = m.clone();
                    }
                    v.q.notice = m;
                }
                Update::Cards(g, items, nav) => {
                    if g == v.list.generation {
                        b.send(Command::History(g, items.iter().map(|g| g.gid).collect()));
                        if let Some(rt) = self.rt.as_mut() {
                            rt.clear_covers()
                        }
                    }
                    if let Some(list) = v.list_for(g) {
                        list.items = items;
                        list.prev = nav.prev.clone();
                        list.next = nav.next.clone();
                        list.nav = nav;
                        list.list_error = false;
                        list.loading = false;
                        list.covers.clear();
                    }
                }
                Update::Cover(g, i, bytes) => {
                    if let Some(list) = v.list_for(g) {
                        list.covers.insert(i, bytes);
                    }
                }
                Update::Titles(g, titles) => {
                    if let Some(list) = v.list_for(g) {
                        for (id, title) in titles {
                            if let Some(row) = list.items.iter_mut().find(|r| r.gid == id) {
                                row.title_jpn = Some(title)
                            }
                        }
                    }
                }
                Update::Failed(g, m) => {
                    if g == v.list.generation {
                        v.q.notice = m;
                    }
                    if let Some(list) = v.list_for(g) {
                        list.loading = false;
                        list.items.clear();
                        list.covers.clear();
                        list.list_error = true;
                    }
                }
                Update::History(g, ids) if g == v.list.generation => {
                    v.q.history = ids.into_iter().collect()
                }
                Update::Book(gen, msg) => v.arrive(gen, msg),
                Update::Admin(r, reset) => {
                    if reset && r.is_ok() {
                        b.invalidate_lists();
                        v.list = Default::default();
                        v.other = Default::default();
                        v.q.history.clear();
                        if let Some(rt) = self.rt.as_mut() {
                            rt.clear_covers();
                        }
                    }
                    let imported =
                        matches!(&r, Ok(admin::Reply::Saved(_,msg)) if msg.starts_with("已导入"));
                    v.panel.receive(r, &mut v.prefs);
                    if v.tab != 3 {
                        v.q.notice = v.panel.note.clone();
                    }
                    if imported {
                        if let Ok(data) = serde_json::to_vec(&v.prefs) {
                            if std::fs::write(&b.prefs, data).is_err() {
                                v.panel.note = "已导入，阅读偏好未能写入磁盘".into();
                            }
                        }
                    }
                    v.q.options = backend::Options::from(&v.panel.s);
                    v.rtl = v.prefs.direction == 1;
                    b.folder = PathBuf::from(v.panel.s.download_dir.as_deref().unwrap_or_default());
                    b.send(Command::Refresh);
                }
                Update::Tiles(id, i, px) => {
                    if id == v.panel.epoch {
                        v.panel.images.push((i, px))
                    }
                }
                _ => {}
            }
        }
        if !b.events.hidden() {
            redraw(h)
        }
    }
    pub(super) unsafe fn input(&mut self, text: &str) {
        self.v.editing = true;
        let s = self.dpi as f32 / 96.;
        let (x, y, w) = if !self.v.q.label_targets.is_empty() {
            (self.v.w / 2. - 182., self.v.h / 2. + 19., 274.)
        } else if self.v.tab == 2 {
            (self.v.w - 297., 125., 260.)
        } else {
            (88., 66. - self.v.list.scroll, self.v.w - 214.)
        };
        let hint = windows::core::HSTRING::from(if self.v.q.label_targets.is_empty() {
            ""
        } else {
            "新建标签…"
        });
        // EM_SETCUEBANNER, including when focused.
        SendMessageW(
            self.edit,
            0x1501,
            Some(WPARAM(1)),
            Some(LPARAM(hint.as_ptr() as isize)),
        );
        let _ = SetWindowTextW(self.edit, &windows::core::HSTRING::from(text));
        let _ = SetWindowPos(
            self.edit,
            None,
            (x * s) as _,
            (y * s) as _,
            (w * s) as _,
            (21. * s) as _,
            SWP_SHOWWINDOW | SWP_NOZORDER,
        );
        let _ = SetFocus(Some(self.edit));
        SendMessageW(self.edit, EM_SETSEL_ID, Some(WPARAM(0)), Some(LPARAM(-1)));
    }
    pub(super) unsafe fn command(&mut self, c: Cmd) {
        use Cmd::*;
        let b = self.backend.as_ref().unwrap();
        let q = &mut self.v.q;
        q.notice.clear();
        match c {
            Local => {
                if !q.local {
                    q.query.clear();
                }
                q.scan_local(b)
            }
            ReadLocal(i) => {
                if let Some(dir) = q.galleries.get(i).map(|g| g.dir.clone()) {
                    self.open_local(&dir)
                }
            }
            Status(i) => {
                q.local = false;
                q.status = i;
                q.label = 0;
                q.query.clear();
                q.filter(true)
            }
            Label => {
                q.menu = Some(q.label);
                q.scroll_labels(0, self.v.h);
            }
            CloseLabels => q.menu = None,
            SelectLabel(i) => {
                q.local = false;
                q.menu = None;
                q.label = i;
                q.filter(true)
            }
            Search => {
                let text = q.query.clone();
                self.input(&text)
            }
            Row(id) if q.selecting => {
                if !q.selected.insert(id) {
                    q.selected.remove(&id);
                }
            }
            Row(id) => {
                if let Some(row) = q.rows.iter().find(|r| r.gid == id) {
                    let g = ehviewer_native::client::data::GalleryInfo {
                        gid: id,
                        title: row.title.clone(),
                        token: row.token.clone(),
                        thumb: Some(row.thumb.clone()),
                        pages: row.total,
                        ..Default::default()
                    };
                    self.open_gallery(g, None)
                }
            }
            Task(a, id) => {
                let ids = if id == 0 {
                    q.batch_targets(a).collect()
                } else {
                    vec![id]
                };
                if ids.is_empty() {
                    q.notice = "请先选择下载项".into();
                    return;
                }
                match a {
                    Action::Delete => {
                        q.confirm = ids;
                    }
                    Action::Label => {
                        q.label_targets = ids;
                        q.menu = None;
                        self.input("")
                    }
                    _ => b.send(Command::Batch(a, ids, String::new())),
                }
            }
            Batch => {
                q.selecting = !q.selecting;
                q.selected.clear()
            }
            All if q.local => {}
            All => q.selected = q.filtered.iter().map(|&i| q.rows[i].gid).collect(),
            Page(d) => q.turn(d, self.v.h),
            Details => {
                if q.failures.is_empty() {
                    q.notice = "暂无失败记录".into()
                } else if q.detail.take().is_none() {
                    q.detail = Some(0)
                }
            }
            Cancel => q.confirm.clear(),
            Confirm => b.send(Command::Batch(
                if q.erase {
                    Action::Erase
                } else {
                    Action::Delete
                },
                std::mem::take(&mut q.confirm),
                String::new(),
            )),
            Erase => {
                q.erase = !q.erase;
                if b.jobs
                    .send(admin::Job::Set(
                        "erase_download_files",
                        serde_json::json!(q.erase),
                    ))
                    .is_err()
                {
                    q.notice = "删除偏好保存失败".into()
                }
            }
        }
    }
}
