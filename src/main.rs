#![windows_subsystem = "windows"]
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};
use windows::Win32::UI::Accessibility::HIGHCONTRASTW;
use windows::{
    core::{w, Error, Result, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{Com::*, LibraryLoader::*},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};
mod timer {
    pub const DEMO_LIST: usize = 1;
    pub const MINIMIZE: usize = 2;
    pub const PERSIST: usize = 3;
    pub const SINGLE_TAP: usize = 4;
    pub const HIDE_TOOLBAR: usize = 5;
    pub const ANIMATION: usize = 6;
    pub const REFRESH_STATUS: usize = 7;
    pub const SCROLL: usize = 8;
    pub const SEARCH: usize = 9;
    pub const FADE: usize = 11;
    pub const DOWNLOAD_ERROR: usize = 15;
}
mod admin;
mod animation;
mod backend;
mod browser;
mod dashboard;
mod detail;
mod glue;
mod history;
mod panel;
mod queue;
#[cfg(test)]
mod queue_and_browser_tests;
mod reader;
#[cfg(test)]
mod reader_tests;
mod render;
mod search;
mod tray;
mod viewer;
mod wheel;
use render::*;
mod ui;
use ui::*;
#[derive(Default)]
struct App {
    motion: wheel::Motion,
    v: View,
    rt: Option<Painter>,
    dpi: u32,
    drag: Option<f32>,
    edit: HWND,
    field: HWND,
    bench: bool,
    backend: Option<backend::Backend>,
    tray: bool,
    samples: Option<PathBuf>,
    normal: RECT,
}
thread_local! {static STATE: RefCell<App>=RefCell::new(App::default());}
unsafe fn redraw(h: HWND) {
    let _ = InvalidateRect(Some(h), None, false);
}
unsafe fn copy_clipboard(h: HWND, text: &str) {
    if let Ok(temp) = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("EDIT"),
        &windows::core::HSTRING::from(text),
        WS_CHILD | WINDOW_STYLE(ES_MULTILINE as u32),
        0,
        0,
        1,
        1,
        Some(h),
        None,
        None,
        None,
    ) {
        SendMessageW(temp, EM_SETSEL_ID, Some(WPARAM(0)), Some(LPARAM(-1)));
        SendMessageW(temp, WM_COPY, None, None);
        let _ = DestroyWindow(temp);
    }
}
impl App {
    unsafe fn size(&mut self, h: HWND) {
        let mut r = RECT::default();
        let _ = GetClientRect(h, &mut r);
        self.dpi = GetDpiForWindow(h).max(96);
        let scale = self.dpi as f32 / 96.;
        self.v.panel.invalidate();
        self.v.w = r.right as f32 / scale;
        self.v.h = r.bottom as f32 / scale;
        self.position_field();
        if self.v.tab < 2 {
            self.v.list.scroll = self.v.list.scroll.min(self.v.max());
        }
        let pw = r.right.max(0) as u32;
        let ph = r.bottom.max(0) as u32;
        if let Some(rt) = &self.rt {
            if pw > 0 && ph > 0 && rt.resize(pw, ph, self.dpi).is_err() {
                self.rt = None;
            }
        }
    }
    unsafe fn paint(&mut self, h: HWND) {
        if self.v.tab < 2 {
            if let Some(b) = &self.backend {
                b.first[self.v.tab].store(
                    self.v.first_visible() as u64,
                    std::sync::atomic::Ordering::Relaxed,
                );
            }
        }
        let mut ps = PAINTSTRUCT::default();
        let _ = BeginPaint(h, &mut ps);
        if IsIconic(h).as_bool() {
            let _ = EndPaint(h, &ps);
            return;
        }
        let scale = self.dpi as f32 / 96.;
        if self.rt.is_none() && self.v.w > 0. {
            if self.v.session.book.as_ref().is_some_and(|b| {
                b.previews.is_some() && self.v.reader.is_none() && b.batch.is_some()
            }) {
                self.reset_images()
            }
            self.rt = Painter::new(
                h,
                (self.v.w * scale).round() as u32,
                (self.v.h * scale).round() as u32,
                self.dpi,
            )
            .ok();
        }
        if let Some(p) = &mut self.rt {
            if let Some(b) = &self.backend {
                if self.v.tab == 2 {
                    self.v.q.layout(self.v.w, self.v.h);
                }
                self.v.prepare(p, b, self.dpi);
                self.v.panel.prepare(
                    p,
                    b,
                    self.v.h,
                    self.v.tab,
                    &self.v.q,
                    self.v.reader.is_some() || self.v.session.book.is_some(),
                )
            }
            if let Some(i) = self.v.reader {
                let visible = if self.v.prefs.direction == 2 {
                    self.v
                        .session
                        .book
                        .as_ref()
                        .map_or(1, |b| b.drawn.get().max(1))
                } else {
                    1
                };
                if let Some(delay) = p.animate(i, visible) {
                    SetTimer(Some(h), timer::ANIMATION, delay, None);
                }
            }
            self.v.draw(p);
            if self.v.reader.is_some_and(|i| {
                !p.ready(BitmapKey::Page(i))
                    && self
                        .v
                        .session
                        .book
                        .as_ref()
                        .is_some_and(|b| !b.failed.contains_key(&i))
            }) {
                SetTimer(Some(h), timer::ANIMATION, 40, None);
            }

            if !self.v.alert.is_empty() {
                let left = (self.v.w - 509.) / 2.;
                let top = self.v.h - 54.;
                p.block(left, top, 509., 40., 7., PANEL, ATTENTION);
                p.txt(
                    left + 9.,
                    top,
                    396.,
                    40.,
                    &self.v.alert,
                    13,
                    ATTENTION,
                    false,
                );
                p.button(
                    left + 411.,
                    top + 3.,
                    90.,
                    "知道了",
                    self.v.hover == Hit::Panel(panel::Op::Action("ack")),
                    false,
                );
            }
            if let Some(text) = self.v.restriction() {
                let left = (self.v.w - 509.) / 2.;
                p.block(left, 14., 509., 40., 7., PANEL, ATTENTION);
                p.txt(left + 9., 14., 381., 40., &text, 13, ATTENTION, false);
                p.button(
                    left + 391.,
                    17.,
                    110.,
                    if self.v.panel.busy {
                        "检查中…"
                    } else {
                        "重新检查连接"
                    },
                    self.v.hover == Hit::Panel(panel::Op::Action("check")),
                    false,
                );
                SetTimer(Some(h), timer::REFRESH_STATUS, 1000, None);
            }
            if self.v.reader.is_some()
                && self.v.session.saved != self.v.reader
                && self
                    .v
                    .session
                    .book
                    .as_ref()
                    .is_some_and(|b| b.src.files.is_none())
            {
                SetTimer(Some(h), timer::PERSIST, 400, None);
            }
            if p.end().is_err() {
                self.rt = None;
                redraw(h)
            } else if self.bench {
                let _ = SetPropW(
                    h,
                    w!("NativeBenchQueue"),
                    Some(HANDLE(if self.v.tab == 2 {
                        self.v.q.rows.len() + 1
                    } else {
                        0
                    } as _)),
                );
                let id = self
                    .v
                    .reader
                    .map(|i| {
                        if p.ready(BitmapKey::Page(i)) {
                            i + 1
                        } else {
                            900000
                        }
                    })
                    .unwrap_or(if self.v.list.loading { 101 } else { 100 });
                let state = if let Some(book) = self.v.session.book.as_ref() {
                    if let Some(start) = book.previews {
                        if book.wait {
                            3
                        } else {
                            1000 + start
                        }
                    } else if book.meta.is_some() {
                        2
                    } else {
                        1
                    }
                } else {
                    0
                };
                let _ = SetPropW(h, w!("NativeBenchDetail"), Some(HANDLE(state as _)));
                let _ = SetPropW(h, w!("NativeBenchFrame"), Some(HANDLE(id as _)));
            }
        }
        let _ = EndPaint(h, &ps);
    }
    fn switch_list(&mut self, hot: bool) {
        if self.v.select_list(hot) {
            if let Some(rt) = self.rt.as_mut() {
                rt.clear_covers();
            }
            if let Some(b) = &self.backend {
                let list = &self.v.list;
                let ids = if self.v.q.demo {
                    (0..COUNT).map(|i| self.v.gallery(i).gid).collect()
                } else {
                    list.items.iter().map(|g| g.gid).collect()
                };
                b.send(backend::Command::History(list.generation, ids));
            }
        }
    }
    unsafe fn edit_text(&self) -> String {
        let mut buf = vec![0u16; GetWindowTextLengthW(self.edit).max(0) as usize + 1];
        let n = GetWindowTextW(self.edit, &mut buf) as usize;
        String::from_utf16_lossy(&buf[..n])
    }
    unsafe fn reload(&mut self, h: HWND) {
        if self.v.tab == 2 && self.v.q.local {
            self.command(queue::Cmd::Local);
            return;
        }
        if self.v.tab >= 2 {
            self.backend
                .as_ref()
                .unwrap()
                .send(backend::Command::Refresh);
            return;
        }
        self.v.list.list_page = 0;
        self.v.list.scroll = 0.;
        self.v.list.requested = Some(self.v.query.clone());
        if self.v.tab == 0 {
            self.v.panel.change(panel::Page::Home);
        }
        if !self.v.q.demo {
            self.browse(None);
            return;
        }
        let ids = (0..COUNT).map(|i| self.v.gallery(i).gid).collect();
        self.backend
            .as_ref()
            .unwrap()
            .send(backend::Command::History(self.v.list.generation, ids));
        self.v.list.loading = true;
        SetTimer(Some(h), timer::DEMO_LIST, 260, None);
    }
    unsafe fn cancel(&mut self, h: HWND) {
        if self.v.panel.page == panel::Page::History {
            self.v.panel.change(panel::Page::Home)
        }
        if self.v.editing {
            self.v.editing = false;
            self.v.q.menu = None;
            self.v.q.label_targets.clear();
            self.v.q.notice.clear();
            let _ = ShowWindow(self.edit, SW_HIDE);
            let _ = SetFocus(Some(h));
            redraw(h)
        }
    }
    unsafe fn finish(&mut self, h: HWND) {
        if !self.v.editing {
            return;
        }
        let text = self.edit_text();
        if !self.v.q.label_targets.is_empty() && text.trim().is_empty() {
            let _ = SetFocus(Some(self.edit));
            return;
        }
        self.v.editing = false;
        if self.v.tab == 2 {
            let q = &mut self.v.q;
            if !q.label_targets.is_empty() {
                q.menu = None;
                q.notice.clear();
                self.backend.as_ref().unwrap().send(backend::Command::Batch(
                    backend::Action::Label,
                    std::mem::take(&mut q.label_targets),
                    if text.trim() == "默认" {
                        String::new()
                    } else {
                        text.trim().to_owned()
                    },
                ))
            } else {
                q.query = text;
                q.filter(true)
            }
        } else {
            self.v.query = text;
        }
        let _ = ShowWindow(self.edit, SW_HIDE);
        let _ = SetFocus(Some(h));
        redraw(h)
    }
    unsafe fn click(&mut self, h: HWND, x: f32, y: f32) {
        if let Some((left, top, width)) =
            self.v
                .panel
                .inline(self.v.w, self.v.h, &self.v.prefs, self.v.list.scroll)
        {
            if matches!(self.v.panel.edit,Some(panel::Op::Field(k)) if panel::add_field(k)) {
                if (left + width + 10. ..left + width + 108.).contains(&x)
                    && (top..top + 34.).contains(&y)
                {
                    self.panel_cmd(h, panel::Op::Save);
                    return;
                }
                if (left..left + width).contains(&x) && (top..top + 34.).contains(&y) {
                    return;
                }
                self.close_editor(h);
            } else if self.v.panel.pickable()
                && (left + width - 32. ..left + width).contains(&x)
                && (top..top + 34.).contains(&y)
            {
                self.panel_cmd(h, panel::Op::Browse);
                return;
            }
            if self.v.panel.edit.is_some() {
                self.panel_cmd(h, panel::Op::Save);
            }
            if self.v.panel.busy || self.v.panel.edit.is_some() {
                return;
            }
        }

        if !self.v.q.label_targets.is_empty() {
            let x = x - self.v.w / 2. + 210.;
            let y = y - self.v.h / 2. + 112.;
            if (322.0..402.).contains(&x) && (124.0..158.).contains(&y) {
                self.finish(h)
            } else if let Some(i) = queue::chip_hit(x, y) {
                if let Some(label) = self.v.q.labels.get(1 + self.v.q.menu.unwrap_or(0) + i) {
                    let _ =
                        SetWindowTextW(self.edit, &windows::core::HSTRING::from(label.as_str()));
                    self.finish(h)
                }
            } else if !(0.0..420.).contains(&x)
                || !(0.0..224.).contains(&y)
                || ((322.0..402.).contains(&x) && (174.0..208.).contains(&y))
            {
                self.cancel(h)
            } else {
                let _ = SetFocus(Some(self.edit));
            }
            return;
        }
        let hit = self.v.hit(x, y);
        if hit == Hit::Panel(panel::Op::Action("ack")) {
            self.v.alert.clear();
            redraw(h);
            return;
        }
        self.finish(h);
        match hit {
            Hit::Nav(t) => {
                if self.v.panel.busy {
                    return;
                }
                self.close_editor(h);
                self.v.panel.job = None;
                self.v.panel.change(panel::Page::Home);
                self.close_scene();
                self.v.q.menu = None;
                self.v.q.confirm.clear();
                self.v.tab = t;
                if t < 2 {
                    self.switch_list(t == 1);
                    if self.v.list.requested.is_none()
                        || self.v.list.list_error
                        || t == 0 && self.v.list.requested.as_ref() != Some(&self.v.query)
                    {
                        self.reload(h)
                    }
                }
            }
            Hit::Search if x < self.v.w - 95. => {
                self.v.list.scroll = self.v.list.scroll.min(58.);
                if !self.v.panel.history.is_empty() {
                    self.v.panel.change(panel::Page::History)
                }
                self.input(&self.v.query.clone())
            }
            Hit::Search => self.reload(h),
            Hit::LocalFolder => {
                let _ = PostMessageW(Some(h), WM_APP + 44, WPARAM(0), LPARAM(0));
            }
            Hit::Dl(c) => self.command(c),
            Hit::Cursor(d) => {
                let last = self.v.list_pages().saturating_sub(1);
                let (page, c) = match d {
                    -2 => (0, self.v.list.nav.first.clone()),
                    -1 => (
                        self.v.list.list_page.saturating_sub(1),
                        self.v.list.prev.clone(),
                    ),
                    1 => (self.v.list.list_page + 1, self.v.list.next.clone()),
                    _ => (
                        last,
                        self.v
                            .list
                            .nav
                            .last
                            .clone()
                            .or_else(|| Some(format!("?page={last}"))),
                    ),
                };
                self.v.list.list_page = page;
                self.browse(c);
            }
            Hit::Filter => {
                self.v.panel.advanced = self.v.search.clone();
                self.v.panel.change(panel::Page::Advanced)
            }
            Hit::Panel(op) => self.panel_cmd(h, op),
            Hit::Card(i) => self.open_gallery(self.v.gallery(i), Some(i)),
            Hit::Check(i) => {
                let g = self.v.gallery(i);
                if self.v.q.ids.contains(&g.gid) {
                    self.command(queue::Cmd::Task(backend::Action::Delete, g.gid));
                } else {
                    self.backend
                        .as_ref()
                        .unwrap()
                        .send(backend::Command::Add(g, None));
                }
            }
            Hit::Scene(viewer::Act::TitleText) => {
                if let (Some(rt), Some(title), Some(b)) = (
                    self.rt.as_ref(),
                    self.v.detail_title(),
                    self.v.session.book.as_ref(),
                ) {
                    let idx = rt.hit_wrapped(
                        title,
                        self.v.w - 360.,
                        20,
                        27.,
                        x - 336.,
                        y + b.offset - 68.,
                    );
                    self.v.session.title_sel = Some((idx, idx));
                    self.v.session.title_drag = true;
                    let _ = SetCapture(h);
                }
            }
            Hit::Scene(a) => {
                self.v.session.title_sel = None;
                self.v.session.title_drag = false;
                self.scene(a);
                if a == viewer::Act::Scale {
                    self.v.scale_at(x);
                    let _ = SetCapture(h);
                }
            }
            Hit::Direction => self.v.session.menu = if self.v.session.menu == 1 { 0 } else { 1 },
            Hit::Zoom => self.v.session.menu = if self.v.session.menu == 2 { 0 } else { 2 },
            Hit::Dismiss => self.v.session.menu = 0,
            Hit::Canvas => {
                let s = &mut self.v.session;
                s.pan = Some((x, y, s.px, s.py));
                s.dragged = false;
                let _ = SetCapture(h);
            }
            Hit::Full => {
                PostMessageW(Some(h), WM_APP + 1, WPARAM(0), LPARAM(0)).ok();
            }
            Hit::Refresh => self.reload(h),
            Hit::Scroll | Hit::Slider => {
                self.drag = Some(y);
                let _ = SetCapture(h);
                if hit == Hit::Slider {
                    self.v.slide(x);
                    self.v.session.py = 0.;
                    self.v.session.px = 0.;
                }
            }
            _ => {
                self.v.session.title_sel = None;
                self.v.session.title_drag = false;
            }
        }
        if self.v.reader.is_none() {
            if self.v.full {
                PostMessageW(Some(h), WM_APP + 1, WPARAM(0), LPARAM(0)).ok();
            }
        }
        redraw(h)
    }
    fn move_page(&mut self, d: i32) {
        if !self.v.q.confirm.is_empty() {
            return;
        }
        if self.v.session.book.is_none()
            && (self.v.tab == 3
                || matches!(
                    self.v.panel.page,
                    panel::Page::History | panel::Page::Advanced
                ))
        {
            if self.v.panel.edit.is_none() && self.v.panel.job.is_none() {
                self.v
                    .panel
                    .scroll(d * 3, self.v.w, self.v.h, &self.v.prefs)
            }
            return;
        }
        if let Some(i) = self.v.reader {
            if self.v.prefs.direction == 2 {
                self.v.vertical(135. * d as f32)
            } else {
                self.v.jump(i.saturating_add_signed(d as isize))
            }
        } else {
            if let Some(book) = &mut self.v.session.book {
                if book.previews.is_some() {
                    self.scene(viewer::Act::Turn(d))
                } else {
                    book.offset = (book.offset + 100. * d as f32).clamp(0., book.extent.get())
                }
                return;
            }
            if self.v.tab == 2 {
                if !self.v.q.confirm.is_empty() {
                    return;
                }
                if !self.v.q.scroll_labels(d, self.v.h) {
                    self.v.q.scroll_rows(d, self.v.h);
                }
                return;
            }
            self.v.list.scroll = (self.v.list.scroll + d as f32 * 110.).clamp(0., self.v.max())
        }
    }
    unsafe fn event(&mut self, h: HWND, m: u32, a: WPARAM, l: LPARAM) -> Option<LRESULT> {
        if matches!(
            m,
            WM_SIZE | WM_KEYDOWN | WM_LBUTTONDOWN | WM_KILLFOCUS | WM_CLOSE
        ) {
            self.stop_motion(h);
        }
        let scale = self.dpi.max(96) as f32 / 96.;
        let x = l.0 as i16 as f32 / scale;
        let y = (l.0 >> 16) as i16 as f32 / scale;
        if matches!(m, WM_MOUSEMOVE | WM_MOUSEWHEEL | WM_SIZE)
            && self.v.full
            && self.v.reader.is_some()
        {
            self.v.session.fading = None;
            if self.v.session.hidden && m == WM_MOUSEMOVE && y < 50. {
                self.v.session.hidden = false;
                redraw(h)
            }
            SetTimer(Some(h), timer::HIDE_TOOLBAR, 1800, None);
        }
        match m {
            backend::WAKE => self.sync(h),
            WM_SIZE => {
                if let Some(b) = &self.backend {
                    let hidden = a.0 == SIZE_MINIMIZED as usize;
                    if !hidden && b.events.hidden() {
                        b.send(backend::Command::Refresh)
                    }
                    b.events.set_hidden(hidden)
                }
                if a.0 == SIZE_MINIMIZED as usize {
                    self.persist();
                    if self.bench {
                        let _ = RemovePropW(h, w!("NativeBenchFrame"));
                    }
                    SetTimer(Some(h), timer::MINIMIZE, 3000, None);
                } else {
                    let _ = KillTimer(Some(h), timer::MINIMIZE);
                    self.cancel(h);
                    self.size(h);
                    redraw(h)
                }
            }
            WM_TIMER => {
                let _ = KillTimer(Some(h), a.0);
                if a.0 == timer::DOWNLOAD_ERROR {
                    self.v.flash = None;
                    redraw(h);
                } else if a.0 == timer::SEARCH {
                    if self.v.editing && self.v.tab == 0 {
                        let query = self.edit_text();
                        if self.v.live_search(&query) {
                            let scale = self.dpi as f32 / 96.;
                            let _ = SetWindowPos(
                                self.edit,
                                None,
                                (88. * scale) as _,
                                (66. * scale) as _,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                            self.v.query = query;
                            self.reload(h);
                            if self.v.session.book.is_some() {
                                self.cancel(h);
                            }
                            redraw(h);
                        }
                    }
                } else if a.0 == timer::SCROLL {
                    self.tick_wheel(h)
                } else if a.0 == timer::REFRESH_STATUS {
                    if !IsIconic(h).as_bool() {
                        redraw(h)
                    }
                } else if a.0 == timer::ANIMATION {
                    if !IsIconic(h).as_bool() && self.v.reader.is_some() {
                        redraw(h)
                    }
                } else if a.0 == timer::SINGLE_TAP {
                    if let Some((_, d)) = self.v.session.last_tap.take() {
                        if self.v.reader.is_some() {
                            self.move_page(d);
                            redraw(h)
                        }
                    }
                } else if a.0 == timer::HIDE_TOOLBAR {
                    if self.v.full && self.v.reader.is_some() && self.v.session.menu == 0 {
                        self.v.session.fading = Some(std::time::Instant::now());
                        SetTimer(Some(h), timer::FADE, 15, None);
                        redraw(h)
                    }
                } else if a.0 == timer::FADE {
                    if let Some(t) = self.v.session.fading {
                        if t.elapsed().as_millis() >= 180 {
                            self.v.session.fading = None;
                            self.v.session.hidden = self.v.full;
                        } else {
                            SetTimer(Some(h), timer::FADE, 15, None);
                        }
                        redraw(h);
                    }
                } else if a.0 == timer::PERSIST {
                    self.persist()
                } else if a.0 == timer::DEMO_LIST {
                    self.v.list.loading = false;
                    self.v.other.loading = false;
                    if !IsIconic(h).as_bool() {
                        redraw(h)
                    }
                } else if IsIconic(h).as_bool() {
                    if self.v.reader.is_some()
                        || self
                            .v
                            .session
                            .book
                            .as_ref()
                            .is_some_and(|b| b.previews.is_some())
                    {
                        self.reset_images();
                    }
                    self.rt = None;
                }
            }
            n if n == WM_APP + 47 => {
                if !self.field.is_invalid()
                    && self.field.0 as isize == l.0
                    && GetFocus() != self.field
                    && self
                        .v
                        .panel
                        .inline(self.v.w, self.v.h, &self.v.prefs, self.v.list.scroll)
                        .is_some()
                {
                    self.panel_cmd(h, panel::Op::Save);
                }
            }
            WM_PAINT => self.paint(h),
            WM_ERASEBKGND => return Some(LRESULT(1)),
            WM_LBUTTONDOWN => self.click(h, x, y),
            WM_LBUTTONUP | WM_CAPTURECHANGED => {
                self.drag = None;
                if self.v.session.title_drag {
                    self.v.session.title_drag = false;
                    if self.v.session.title_sel.is_some_and(|(a, b)| a == b) {
                        self.v.session.title_sel = None;
                    }
                    redraw(h);
                }
                if self.v.session.scale_drag {
                    self.v.session.scale_drag = false;
                    self.save_prefs()
                }
                if self.v.session.pan.take().is_some() && m == WM_LBUTTONUP {
                    self.tap(h, x);
                    redraw(h)
                }
                if m == WM_LBUTTONUP {
                    let _ = ReleaseCapture();
                }
            }
            WM_MOUSEMOVE => {
                if self.v.session.title_drag {
                    if let Ok(c) = LoadCursorW(None, IDC_IBEAM) {
                        SetCursor(Some(c));
                    }
                    if let (Some(rt), Some(title), Some(b), Some((anchor, _))) = (
                        self.rt.as_ref(),
                        self.v.detail_title(),
                        self.v.session.book.as_ref(),
                        self.v.session.title_sel,
                    ) {
                        let idx = rt.hit_wrapped(
                            title,
                            self.v.w - 360.,
                            20,
                            27.,
                            x - 336.,
                            y + b.offset - 68.,
                        );
                        if self.v.session.title_sel != Some((anchor, idx)) {
                            self.v.session.title_sel = Some((anchor, idx));
                            redraw(h);
                        }
                    }
                } else if self.v.session.pan.is_some() {
                    if let Ok(c) = LoadCursorW(None, IDC_SIZEALL) {
                        SetCursor(Some(c));
                    }
                    self.drag_canvas(x, y);
                    redraw(h)
                } else if self.v.session.scale_drag {
                    self.v.scale_at(x);
                    redraw(h)
                } else if let Some(prev) = self.drag {
                    self.drag = Some(y);
                    if self.v.reader.is_some() {
                        self.v.slide(x);
                        self.v.session.py = 0.;
                        self.v.session.px = 0.;
                    } else {
                        if self.v.tab == 3 {
                            let p = &mut self.v.panel;
                            p.offset = p.with_home_layout(
                                None,
                                self.v.w,
                                self.v.h,
                                p.offset,
                                &self.v.prefs,
                                |_, layout| layout.drag(p.offset, self.v.h, y - prev),
                            );
                        } else {
                            self.v.drag(y - prev)
                        }
                    }
                    redraw(h)
                } else {
                    let t = self.v.hit(x, y);
                    if self.v.hover != t {
                        self.v.hover = t;
                        redraw(h)
                    }
                    if t != Hit::None {
                        let cursor = match t {
                            Hit::Search if x < self.v.w - 95. => IDC_IBEAM,
                            Hit::Scene(viewer::Act::TitleText) => IDC_IBEAM,
                            Hit::Panel(panel::Op::Field("rating" | "cookies" | "import")) => {
                                IDC_HAND
                            }
                            Hit::Dl(queue::Cmd::Search)
                            | Hit::Panel(
                                panel::Op::Field(_)
                                | panel::Op::Number(_)
                                | panel::Op::Volume(_)
                                | panel::Op::Start(_),
                            ) => IDC_IBEAM,
                            _ => IDC_HAND,
                        };
                        if let Ok(cur) = LoadCursorW(None, cursor) {
                            SetCursor(Some(cur));
                        }
                    }
                }
            }
            WM_COMMAND
                if l.0 == self.edit.0 as isize
                    && (a.0 >> 16) == 0x300
                    && self.v.editing
                    && self.v.tab == 0 =>
            {
                SetTimer(Some(h), timer::SEARCH, 400, None);
            }
            WM_MOUSEWHEEL => self.wheel_input(h, a, l, scale),
            WM_KEYDOWN
                if self.v.tab == 2
                    && self.v.q.detail.is_some()
                    && VIRTUAL_KEY(a.0 as u16) == VK_ESCAPE =>
            {
                self.v.q.detail = None;
                redraw(h);
            }
            WM_KEYDOWN if self.v.session.book.is_some() => {
                self.book_keys(h, VIRTUAL_KEY(a.0 as u16));
                redraw(h)
            }
            WM_KEYDOWN
                if self.v.tab == 3
                    || matches!(
                        self.v.panel.page,
                        panel::Page::History | panel::Page::Advanced
                    ) =>
            {
                use panel::Op;
                if self.v.panel.page == panel::Page::Rename
                    && self.v.panel.job.is_none()
                    && self.v.panel.edit.is_none()
                    && self.v.panel.menu.is_none()
                    && !self.v.panel.busy
                    && matches!(
                        VIRTUAL_KEY(a.0 as u16),
                        VK_RETURN | VK_SPACE | VK_UP | VK_DOWN
                    )
                {
                    if !matches!(VIRTUAL_KEY(a.0 as u16), VK_RETURN | VK_SPACE)
                        || l.0 & (1 << 30) == 0
                    {
                        if let Some(op) = self.v.panel.rename_key(VIRTUAL_KEY(a.0 as u16), self.v.h)
                        {
                            self.panel_cmd(h, op);
                        }
                        redraw(h);
                    }
                    return Some(LRESULT(0));
                }
                let op = if self.v.panel.job.is_some() {
                    if VIRTUAL_KEY(a.0 as u16) == VK_ESCAPE {
                        Op::Abort
                    } else {
                        return Some(LRESULT(0));
                    }
                } else {
                    match VIRTUAL_KEY(a.0 as u16) {
                        VK_ESCAPE if self.v.panel.menu.is_some() => Op::Dismiss,
                        VK_ESCAPE => Op::Back,
                        VK_HOME if self.v.panel.page == panel::Page::Home => Op::Step(-1000),
                        VK_END if self.v.panel.page == panel::Page::Home => Op::Step(1000),
                        VK_LEFT | VK_PRIOR => Op::Step(-1),
                        VK_RIGHT | VK_NEXT => Op::Step(1),
                        VK_UP => {
                            self.move_page(-1);
                            redraw(h);
                            return Some(LRESULT(0));
                        }
                        VK_DOWN => {
                            self.move_page(1);
                            redraw(h);
                            return Some(LRESULT(0));
                        }
                        _ => return None,
                    }
                };
                self.panel_cmd(h, op)
            }
            WM_KEYDOWN => {
                match VIRTUAL_KEY(a.0 as u16) {
                    VK_ESCAPE if self.v.full => {
                        PostMessageW(Some(h), WM_APP + 1, WPARAM(0), LPARAM(0)).ok();
                    }
                    VK_ESCAPE => {
                        self.v.q.menu = None;
                        self.v.q.confirm.clear();
                        self.v.q.detail = None;
                        self.v.reader = None;
                        if let Some(p) = &mut self.rt {
                            p.clear_reader()
                        }
                    }
                    VK_LEFT | VK_RIGHT if self.v.rtl && self.v.reader.is_some() => {
                        self.move_page(if VIRTUAL_KEY(a.0 as u16) == VK_LEFT {
                            1
                        } else {
                            -1
                        })
                    }
                    VK_LEFT | VK_UP | VK_PRIOR => self.move_page(-1),
                    VK_RIGHT | VK_DOWN | VK_NEXT | VK_SPACE => self.move_page(1),
                    VK_HOME => self.move_page(-10000),
                    VK_END => self.move_page(10000),
                    VK_F5 => self.reload(h),
                    VK_RETURN if self.v.reader.is_none() => self.reload(h),
                    _ => return None,
                }
                redraw(h)
            }
            _ => return None,
        }
        Some(LRESULT(0))
    }
}
const EM_SETSEL_ID: u32 = 0xb1;
unsafe extern "system" fn proc(h: HWND, m: u32, a: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WAKE_INSTANCE => {
            let _ = ShowWindow(h, SW_SHOW);
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            let _ = SetForegroundWindow(h);
            return LRESULT(0);
        }
        n if n == WM_APP + 1 => {
            let (full, old) = STATE.with(|s| {
                let mut app = s.borrow_mut();
                if !app.v.full {
                    let _ = GetWindowRect(h, &mut app.normal);
                }
                app.v.full = !app.v.full;
                app.v.session.hidden = false;
                app.v.session.fading = None;
                (app.v.full, app.normal)
            });
            let mut mi = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as _,
                ..Default::default()
            };
            let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi);
            let r = if full { mi.rcMonitor } else { old };
            SetWindowLongPtrW(
                h,
                GWL_STYLE,
                (if full { WS_POPUP } else { WS_OVERLAPPEDWINDOW } | WS_VISIBLE | WS_CLIPCHILDREN).0
                    as isize,
            );
            let _ = SetWindowPos(
                h,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_FRAMECHANGED,
            );
            return LRESULT(0);
        }
        WM_CLOSE if STATE.with(|s| s.try_borrow().is_ok_and(|a| a.v.panel.busy)) => {
            let _ = ShowWindow(h, SW_MINIMIZE);
            return LRESULT(0);
        }
        WM_CLOSE
            if STATE.with(|s| {
                s.try_borrow()
                    .is_ok_and(|a| a.tray && a.v.q.options.nums[8] != 0)
            }) =>
        {
            let _ = ShowWindow(h, SW_MINIMIZE);
            let _ = ShowWindow(h, SW_HIDE);
            return LRESULT(0);
        }
        tray::MSG_ID => {
            tray::event(h, l);
            return LRESULT(0);
        }
        WM_DESTROY => {
            STATE.with(|s| {
                if let Ok(mut a) = s.try_borrow_mut() {
                    a.persist()
                }
            });
            tray::icon(h, false);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        WM_GETMINMAXINFO => {
            let mm = &mut *(l.0 as *mut MINMAXINFO);
            let dpi = GetDpiForWindow(h).max(96);
            let mut r = RECT {
                right: (940 * dpi / 96) as _,
                bottom: (600 * dpi / 96) as _,
                ..Default::default()
            };
            let _ = AdjustWindowRectExForDpi(
                &mut r,
                WS_OVERLAPPEDWINDOW,
                false,
                WINDOW_EX_STYLE(0),
                dpi,
            );
            mm.ptMinTrackSize = POINT {
                x: r.right - r.left,
                y: r.bottom - r.top,
            };
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let r = *(l.0 as *const RECT);
            let _ = SetWindowPos(
                h,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            return LRESULT(0);
        }
        WM_COMMAND if (a.0 >> 16) == 0x200 && l.0 != 0 => {
            let _ = PostMessageW(Some(h), WM_APP + 47, WPARAM(0), l);
        }
        WM_RBUTTONUP => {
            let pt = POINT {
                x: l.0 as i16 as i32,
                y: (l.0 >> 16) as i16 as i32,
            };
            let text = STATE.with(|s| {
                let app = s.try_borrow().ok()?;
                if app.v.panel.edit.is_some() || app.v.panel.job.is_some() {
                    return None;
                }
                let scale = 96. / app.dpi.max(96) as f32;
                let (x, y) = (pt.x as f32 * scale, pt.y as f32 * scale);
                let painter = app.rt.as_ref()?;
                let value = painter
                    .copies
                    .borrow()
                    .iter()
                    .rev()
                    .find(|(a, b, w, h, _)| x >= *a && x < a + w && y >= *b && y < b + h)
                    .map(|r| r.4.clone());
                value
            });
            if let Some(text) = text {
                let mut pos = pt;
                let _ = ClientToScreen(h, &mut pos);
                if let Ok(menu) = CreatePopupMenu() {
                    let _ = AppendMenuW(menu, MF_STRING, 1, w!("复制"));
                    let chosen = TrackPopupMenu(
                        menu,
                        TPM_RETURNCMD | TPM_RIGHTBUTTON,
                        pos.x,
                        pos.y,
                        None,
                        h,
                        None,
                    )
                    .0;
                    let _ = DestroyMenu(menu);
                    if chosen == 1 {
                        copy_clipboard(h, &text);
                    }
                }
            }
            return LRESULT(0);
        }
        WM_CTLCOLOREDIT => {
            let dc = HDC(a.0 as _);
            SetTextColor(dc, COLORREF(TEXT_BGR));
            SetBkColor(dc, COLORREF(BG_BGR));
            SetDCBrushColor(dc, COLORREF(BG_BGR));
            return LRESULT(GetStockObject(DC_BRUSH).0 as _);
        }
        _ => {}
    }
    STATE
        .with(|s| {
            s.try_borrow_mut()
                .ok()
                .and_then(|mut app| app.event(h, m, a, l))
        })
        .unwrap_or_else(|| DefWindowProcW(h, m, a, l))
}
// Win11 menu theming is optional. Leave high contrast and unsupported systems alone.
unsafe fn theme_menus() {
    use windows::core::PCSTR;
    let mut high = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    if SystemParametersInfoW(
        SPI_GETHIGHCONTRAST,
        high.cbSize,
        Some((&mut high as *mut HIGHCONTRASTW).cast()),
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
    )
    .is_err()
        || high.dwFlags.0 & 1 != 0
    {
        return;
    }
    let Ok(lib) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else {
        return;
    };
    if let (Some(mode), Some(flush)) = (
        GetProcAddress(lib, PCSTR(135usize as _)),
        GetProcAddress(lib, PCSTR(136usize as _)),
    ) {
        let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(mode);
        let refresh: unsafe extern "system" fn() = std::mem::transmute(flush);
        set(2);
        refresh();
    }
}
const WAKE_INSTANCE: u32 = WM_APP + 48;
struct Instance(HANDLE);
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
unsafe fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().collect();
    let bench = args.iter().any(|a| a == "--bench");
    let demo = bench || args.iter().any(|a| a == "--demo");
    let class = if bench {
        w!("EhViewerNative.Bench")
    } else if demo {
        w!("EhViewerNative.Demo")
    } else {
        w!("EhViewerNative.Desktop")
    };
    // Bench instances use independent per-process profiles.
    let _instance = if bench {
        None
    } else {
        let name = if demo {
            w!("Local\\EhViewer.Windows11.Demo")
        } else {
            w!("Local\\EhViewer.Windows11.Desktop")
        };
        let guard = Instance(windows::Win32::System::Threading::CreateMutexW(
            None, false, name,
        )?);
        if GetLastError() == ERROR_ALREADY_EXISTS {
            for _ in 0..60 {
                if let Ok(other) = FindWindowW(class, None) {
                    let mut pid = 0;
                    GetWindowThreadProcessId(other, Some(&mut pid));
                    if pid != 0 {
                        let _ = AllowSetForegroundWindow(pid);
                    }
                    let _ = PostMessageW(Some(other), WAKE_INSTANCE, WPARAM(0), LPARAM(0));
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            return Ok(());
        }
        Some(guard)
    };

    theme_menus();
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    let instance: HINSTANCE = GetModuleHandleW(None)?.into();

    let wc = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: instance,
        lpszClassName: class,
        hIcon: LoadIconW(Some(instance), PCWSTR(1usize as _))?,
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        ..Default::default()
    };
    if RegisterClassW(&wc) == 0 {
        return Err(Error::from_win32());
    }
    let dpi = GetDpiForSystem();
    let mut r = RECT {
        right: (1000 * dpi / 96) as _,
        bottom: (720 * dpi / 96) as _,
        ..Default::default()
    };
    AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE(0), dpi)?;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    // Older builds hold only the profile lock, without the named mutex.
    let previous = FindWindowW(class, None).ok();
    let hwnd = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        class,
        w!("EhViewer for Windows 11"),
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        (GetSystemMetrics(SM_CXSCREEN) - w) / 2,
        (GetSystemMetrics(SM_CYSCREEN) - h) / 2,
        w,
        h,
        None,
        None,
        Some(instance),
        None,
    )?;
    let c = BG_BGR;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        &1u32 as *const _ as _,
        4,
    );
    let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &c as *const _ as _, 4);
    let edit = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("EDIT"),
        w!(""),
        WS_CHILD | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        0,
        0,
        100,
        24,
        Some(hwnd),
        None,
        Some(instance),
        None,
    )?;
    let font = CreateFontW(
        -((14 * dpi / 96) as i32),
        0,
        0,
        0,
        400,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        0,
        w!("Microsoft YaHei UI"),
    );
    SendMessageW(
        edit,
        WM_SETFONT,
        Some(WPARAM(font.0 as usize)),
        Some(LPARAM(0)),
    );

    let b = match backend::Backend::open(hwnd, bench, demo, args.iter().any(|a| a == "--large")) {
        Ok(b) => b,
        Err(e) => {
            if let Some(other) = previous.filter(|_| e.to_string() == "profile already open") {
                let _ = ShowWindowAsync(other, SW_SHOW);
                if IsIconic(other).as_bool() {
                    let _ = ShowWindowAsync(other, SW_RESTORE);
                }
                let _ = SetForegroundWindow(other);
                return Ok(());
            }
            return Err(Error::from(E_FAIL));
        }
    };
    if demo {
        SetWindowTextW(
            hwnd,
            &windows::core::HSTRING::from(concat!(
                "EhViewer for Windows 11 · v",
                env!("CARGO_PKG_VERSION"),
                " · 离线测试"
            )),
        )?;
    }
    STATE.with(|s| {
        let mut a = s.borrow_mut();
        a.size(hwnd);
        a.edit = edit;
        a.v.total = COUNT;
        a.v.q.options = b.options.clone();
        a.v.q.demo = demo;
        a.v.q.erase = b.snapshot.erase_download_files;
        a.v.prefs = viewer::Prefs::load(&b.prefs);
        if !demo && !b.prefs.exists() {
            a.v.prefs.apply_settings(&b.snapshot);
        }
        a.v.rtl = a.v.prefs.direction == 1;
        a.v.panel.recall(&b.prefs);
        if !demo {
            history::migrate(&mut a.v.panel, &b.prefs);
        }
        a.v.panel.s = b.snapshot.clone();
        a.v.panel.invalidate_home();
        a.v.panel.keep = std::fs::read(b.prefs.with_file_name("keep"))
            .ok()
            .and_then(|v| v.first().copied())
            != Some(0);
        a.backend = Some(b);
        a.tray = !bench && tray::icon(hwnd, true);
        a.bench = args.iter().any(|arg| arg == "--bench");
        a.samples = args
            .windows(2)
            .find(|v| v[0] == "--samples" && bench)
            .map(|v| PathBuf::from(&v[1]));
        if demo {
            a.v.list.requested = Some(String::new());
            a.v.list.loading = true;
            SetTimer(Some(hwnd), timer::DEMO_LIST, 16, None);
        } else {
            a.browse(None)
        }
    });
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = UpdateWindow(hwnd);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
        if msg.message == WM_APP + 44 && msg.hwnd == hwnd && !demo {
            if let Some(path) = panel::pick(hwnd, true) {
                STATE.with(|s| {
                    let mut a = s.borrow_mut();
                    a.v.q.local_root = Some(PathBuf::from(path));
                    a.v.q.query.clear();
                    a.command(queue::Cmd::Local);
                });
                redraw(hwnd);
            }
            continue;
        }
        if msg.message == WM_APP + 43 {
            let field = STATE.with(|s| s.borrow().field);
            if let Some(path) = panel::pick(hwnd, msg.wParam.0 != 0) {
                if STATE.with(|s| s.borrow().field == field) {
                    let _ = SetWindowTextW(field, &windows::core::HSTRING::from(path));
                    let _ = SetFocus(Some(field));
                }
            }
            continue;
        }
        if msg.message == WM_KEYDOWN
            && matches!(VIRTUAL_KEY(msg.wParam.0 as u16), VK_RETURN | VK_ESCAPE)
            && STATE.with(|s| {
                let a = s.borrow();
                a.v.panel.edit.is_some() && msg.hwnd == a.field
            })
        {
            let multi=STATE.with(|s|matches!(s.borrow().v.panel.edit,Some(panel::Op::Field(k)) if panel::multiline(k)||k=="starts"));
            if VIRTUAL_KEY(msg.wParam.0 as u16) == VK_ESCAPE
                || !multi
                || GetKeyState(VK_CONTROL.0 as i32) < 0
            {
                STATE.with(|s| {
                    s.borrow_mut().panel_cmd(
                        hwnd,
                        if VIRTUAL_KEY(msg.wParam.0 as u16) == VK_ESCAPE {
                            panel::Op::Cancel
                        } else {
                            panel::Op::Save
                        },
                    )
                });
                continue;
            }
        }
        if msg.hwnd == edit
            && msg.message == WM_KEYDOWN
            && matches!(VIRTUAL_KEY(msg.wParam.0 as u16), VK_RETURN | VK_ESCAPE)
        {
            STATE.with(|s| {
                let mut a = s.borrow_mut();
                if VIRTUAL_KEY(msg.wParam.0 as u16) == VK_ESCAPE {
                    a.cancel(hwnd)
                } else {
                    let submit = a.v.editing && a.v.tab == 0;
                    a.finish(hwnd);
                    if submit {
                        let query = a.v.query.clone();
                        if history::record(&mut a.v.panel.history, &query) {
                            a.v.panel.store_history(&a.backend.as_ref().unwrap().prefs);
                        }
                        if a.v.list.requested.as_ref() != Some(&query) || a.v.list.list_error {
                            a.reload(hwnd)
                        } else {
                            a.v.panel.change(panel::Page::Home)
                        }
                    }
                }
            });
            continue;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    STATE.with(|s| *s.borrow_mut() = App::default());
    let _ = DeleteObject(font.into());
    CoUninitialize();
    Ok(())
}
fn main() {
    unsafe {
        if let Err(e) = run() {
            let text = windows::core::HSTRING::from(format!(
                "EhViewer for Windows 11 v{} · {:?}",
                env!("CARGO_PKG_VERSION"),
                e.code()
            ));
            MessageBoxW(None, &text, w!("启动失败"), MB_ICONERROR);
        }
    }
}
