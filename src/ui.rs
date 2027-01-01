use super::*;
const TITLES: [&str; 12] = [
    "雾岛来信",
    "落日航线",
    "北岸的清晨",
    "樱色山谷",
    "雨后的森林",
    "星夜远行",
    "橙色海岸",
    "深蓝日记",
    "初夏与潮汐",
    "赤霞漫游",
    "月下溪谷",
    "山间的风",
];
const NAMES: [&str; 6] = ["Aoi", "North", "Mori", "Yuu", "Sora", "Kite"];
const TYPES: [&str; 4] = ["IMAGE SET", "MISC", "MANGA", "ARTIST CG"];
pub const COUNT: usize = 60;
pub const NAV: [&str; 4] = ["主页", "热门", "下载", "设置"];
pub const STEP: f32 = 46.;
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Hit {
    #[default]
    None,
    Nav(usize),
    Dl(queue::Cmd),
    Cursor(i8),
    LocalFolder,
    Search,
    Filter,
    Panel(panel::Op),
    Card(usize),
    Check(usize),
    Scroll,
    Scene(viewer::Act),
    Canvas,
    Dismiss,

    Refresh,
    Slider,
    Direction,
    Zoom,
    Full,
}
#[derive(Default)]
pub struct ListState {
    pub scroll: f32,
    pub items: Vec<ehviewer_native::client::data::GalleryInfo>,
    pub covers: std::collections::HashMap<usize, Pixels>,
    pub generation: u64,
    pub nav: ehviewer_native::client::data::ListNav,
    pub list_page: usize,
    pub list_error: bool,
    pub prev: Option<String>,
    pub next: Option<String>,
    pub loading: bool,
    pub requested: Option<String>,
}
#[derive(Default)]
pub(crate) struct CardTextCache {
    key: (u64, bool, bool, u32, bool),
    titles: std::collections::HashMap<usize, (String, Vec<String>)>,
    badges: std::collections::HashMap<u32, (String, f32)>,
}
#[derive(Default)]
pub struct View {
    pub list: ListState,
    pub other: ListState,
    pub hot: bool,

    pub title_rows: std::cell::Cell<usize>,
    pub(crate) card_cache: std::cell::RefCell<CardTextCache>,
    pub w: f32,
    pub h: f32,
    pub tab: usize,
    pub query: String,
    pub panel: panel::Panel,
    pub search: search::Filters,

    pub q: queue::Queue,
    pub alert: String,
    pub flash: Option<u64>,
    pub total: usize,
    pub hover: Hit,
    pub reader: Option<usize>,

    pub editing: bool,
    pub rtl: bool,
    pub session: viewer::Session,
    pub prefs: viewer::Prefs,
    pub full: bool,
}
fn cols(w: f32) -> usize {
    (((w - 100. + 14.) / 184.).floor() as usize).max(1)
}
impl View {
    pub fn gallery(&self, i: usize) -> ehviewer_native::client::data::GalleryInfo {
        if !self.q.demo {
            return self.list.items[i].clone();
        }
        ehviewer_native::client::data::GalleryInfo {
            gid: 10001 + i as u64,
            title: format!("{}  ·  Vol. {:02}", TITLES[i % 12], i + 1),
            title_jpn: Some(format!("風景写真集　{:02}", i + 1)),
            pages: if i == 0 { 100 } else { 60 },
            token: "aaaaaaaaaa".into(),
            category: TYPES[i % 4].into(),
            posted: format!("2026-01-{:02} 12:00", 1 + i % 28),
            rating: 4.9 - (i % 6) as f32 / 10.,
            uploader: NAMES[i % 6].into(),
            ..Default::default()
        }
    }
    pub fn rows(&self) -> Vec<usize> {
        if self.tab >= 2 {
            return vec![];
        }
        if !self.q.demo {
            if self.list.loading {
                return (0..12).collect();
            }
            return (0..self.list.items.len()).collect();
        }
        let q = self.query.to_lowercase();
        let mut v: Vec<_> = (0..COUNT)
            .filter(|&i| match self.tab {
                0 => {
                    (self.search.category & [32, 1, 4, 8][i % 4] == 0
                        && self.search.from <= self.gallery(i).pages as i32
                        && (self.search.to == 0 || self.search.to >= self.gallery(i).pages as i32))
                        && (q.is_empty()
                            || format!(
                                "{} {} {} {:02}",
                                TITLES[i % 12],
                                NAMES[i % 6],
                                TYPES[i % 4],
                                i + 1
                            )
                            .to_lowercase()
                            .contains(q.trim()))
                }
                1 => true,

                _ => false,
            })
            .collect();
        if self.tab == 1 {
            v.sort_by_key(|i| (i * 37 + 7) % COUNT);
        }
        v
    }
    pub fn live_search(&self, query: &str) -> bool {
        self.editing
            && self.tab == 0
            && self.session.book.is_none()
            && query != self.query
            && self.search.validate().is_ok()
            && (self.panel.page != panel::Page::Advanced || self.panel.advanced == self.search)
    }
    pub fn select_list(&mut self, hot: bool) -> bool {
        if self.hot == hot {
            return false;
        }
        std::mem::swap(&mut self.list, &mut self.other);
        self.hot = hot;
        self.q.history.clear();
        true
    }
    pub fn list_for(&mut self, g: u64) -> Option<&mut ListState> {
        if self.list.generation == g {
            Some(&mut self.list)
        } else if self.other.generation == g {
            Some(&mut self.other)
        } else {
            None
        }
    }
    pub fn first_visible(&self) -> usize {
        let (n, _, ch) = self.size();
        ((self.list.scroll - self.top()).max(0.) / (ch + 14.)) as usize * n
    }
    fn top(&self) -> f32 {
        if self.tab == 1 {
            58.
        } else if self.tab == 0 {
            if self.panel.page == panel::Page::Advanced {
                364.
            } else {
                152.
            }
        } else {
            68.
        }
    }
    fn size(&self) -> (usize, f32, f32) {
        let n = cols(self.w);
        let cw = (self.w - 100. + 14.) / n as f32 - 14.;
        (n, cw, (cw - 2.) * 4. / 3. + 117.)
    }
    fn footer(&self) -> f32 {
        let (n, _, ch) = self.size();
        self.top() + self.rows().len().div_ceil(n) as f32 * (ch + 14.) + 4.
    }
    pub fn list_pages(&self) -> usize {
        if self.list.nav.pages > 0 {
            return self.list.nav.pages as usize;
        }
        self.list
            .nav
            .result_count
            .chars()
            .filter(char::is_ascii_digit)
            .collect::<String>()
            .parse::<usize>()
            .unwrap_or(0)
            .div_ceil(25)
    }
    fn footer_visible(&self) -> bool {
        self.tab == 0 && !self.list.loading && !self.list.items.is_empty() && !self.q.demo
    }
    pub fn max(&self) -> f32 {
        let (n, _, ch) = self.size();
        (self.top()
            + self.rows().len().div_ceil(n) as f32 * (ch + 14.)
            + if self.footer_visible() { 58. } else { 8. }
            - self.h)
            .max(0.)
    }
    fn thumb(&self) -> (f32, f32) {
        let m = self.max();
        let h = (self.h * self.h / (m + self.h)).max(32.);
        ((self.h - h) * self.list.scroll / m.max(1.), h)
    }
    pub fn drag(&mut self, delta: f32) {
        let m = self.max();
        self.list.scroll =
            (self.list.scroll + delta * m / (self.h - self.thumb().1).max(1.)).clamp(0., m)
    }
    pub fn slide(&mut self, x: f32) {
        self.reader = Some(
            (((self.tool_x(x) - 210.) / 140.).clamp(0., 1.) * self.total.saturating_sub(1) as f32)
                .round() as usize,
        )
    }
    pub fn restriction(&self) -> Option<String> {
        ehviewer_native::client::cooldown::countdown()
    }
    pub fn hit(&self, x: f32, y: f32) -> Hit {
        let banner = (self.w - 509.) / 2.;
        if !self.alert.is_empty()
            && (banner..banner + 509.).contains(&x)
            && (self.h - 54. ..self.h - 14.).contains(&y)
        {
            return if x >= banner + 411. {
                Hit::Panel(panel::Op::Action("ack"))
            } else {
                Hit::None
            };
        }
        if (banner..banner + 509.).contains(&x)
            && (14.0..54.).contains(&y)
            && self.restriction().is_some()
        {
            return if x >= banner + 391. {
                Hit::Panel(panel::Op::Action("check"))
            } else {
                Hit::None
            };
        }
        if !self.q.label_targets.is_empty() {
            let dx = x - self.w / 2. + 210.;
            let dy = y - self.h / 2. + 112.;
            return if (322.0..402.).contains(&dx) && (124.0..158.).contains(&dy) {
                Hit::Panel(panel::Op::Save)
            } else if (322.0..402.).contains(&dx) && (174.0..208.).contains(&dy) {
                Hit::Panel(panel::Op::Back)
            } else if queue::chip_hit(dx, dy).is_some() {
                Hit::Dl(queue::Cmd::Label)
            } else {
                Hit::None
            };
        }
        if !self.q.confirm.is_empty() || self.q.detail.is_some() && self.tab == 2 {
            return self.q.hit(self.w, self.h, x, y);
        }
        if self.tab == 3
            && self.session.book.is_none()
            && (self.panel.page != panel::Page::Home
                || self.panel.edit.is_some()
                || self.panel.job.is_some())
        {
            return self.panel.hit(self.w, self.h, x, y, &self.prefs);
        }
        if self.full && self.reader.is_some() {
            return self.reader_hit(x, y);
        }
        if x < 52. {
            for i in 0..4 {
                if (10. + i as f32 * STEP..50. + i as f32 * STEP).contains(&y) {
                    return Hit::Nav(i);
                }
            }
            return Hit::None;
        }
        if self.reader.is_some() {
            return self.reader_hit(x, y);
        }
        if self.session.book.is_some() {
            return self.detail_hit(x, y);
        }
        if self.tab == 2 {
            return self.q.hit(self.w, self.h, x, y);
        }
        if self.tab == 0
            && (self.panel.page == panel::Page::History
                || self.panel.page == panel::Page::Advanced
                    && (y + self.list.scroll < 352. || self.panel.menu.is_some()))
        {
            if self.panel.edit.is_some() {
                return self.panel.hit(self.w, self.h, x, y, &self.prefs);
            }
            if self.panel.page == panel::Page::History
                && (58. ..96.).contains(&(y + self.list.scroll))
                && x > self.w - 95.
            {
                return Hit::Search;
            }
            return self.popup_hit(x, y);
        }
        if self.tab < 2
            && self.list.list_error
            && !self.list.loading
            && (self.top() + 44. ..self.top() + 78.).contains(&y)
            && (self.w / 2. - 15. ..self.w / 2. + 67.).contains(&x)
        {
            return Hit::Refresh;
        }
        if self.footer_visible()
            && (self.footer()..self.footer() + 32.).contains(&(y + self.list.scroll))
        {
            let d = self.w - x;
            for (left, op, active) in [
                (226., -2, self.list.list_page > 0),
                (188., -1, self.list.prev.is_some()),
                (62., 1, self.list.next.is_some()),
                (
                    24.,
                    2,
                    self.list.nav.last.is_some() || self.list.nav.pages > 0,
                ),
            ] {
                if active && (left..left + 32.).contains(&d) {
                    return Hit::Cursor(op);
                }
            }
        }
        if self.tab == 3 || (self.panel.edit.is_some() && self.panel.page != panel::Page::Advanced)
        {
            return self.panel.hit(self.w, self.h, x, y, &self.prefs);
        }
        if x > self.w - 14. && self.max() > 0. {
            return Hit::Scroll;
        }
        if self.tab == 1 && !self.list.loading && x > self.w - 113. && y > self.h - 65. {
            return Hit::Refresh;
        }
        let v = y + self.list.scroll;
        if self.tab == 0 && x >= 76. && x <= self.w - 24. {
            if (58.0..94.).contains(&v) {
                return Hit::Search;
            }
            if (101.0..137.).contains(&v) {
                return Hit::Filter;
            }
        }
        if self.list.loading || v < self.top() || x < 76. {
            return Hit::None;
        }
        let (n, cw, ch) = self.size();
        let a = x - 76.;
        let z = v - self.top();
        let col = (a / (cw + 14.)) as usize;
        let dx = a % (cw + 14.);
        let dy = z % (ch + 14.);
        if col >= n || dx >= cw || dy >= ch {
            return Hit::None;
        }
        if let Some(&i) = self.rows().get(((z / (ch + 14.)) as usize) * n + col) {
            if (dx - (cw - 20.)).hypot(dy - 20.) <= 14. {
                Hit::Check(i)
            } else {
                Hit::Card(i)
            }
        } else {
            Hit::None
        }
    }
    pub fn draw(&self, p: &mut Painter) {
        let w = self.w;
        let h = self.h;
        let hot = self.hover;
        p.begin();
        if self.full && self.reader.is_some() {
            self.reader_draw(p);
            return;
        }
        p.line(51.5, 0., 51.5, h, BORDER, 1.);
        for i in 0..4 {
            let y = 10. + i as f32 * STEP;
            let on = i == self.tab || hot == Hit::Nav(i);
            if on {
                p.block(
                    6.,
                    y,
                    40.,
                    40.,
                    10.,
                    if self.tab == i { HOVER } else { PANEL },
                    0,
                )
            }
            p.nav(i, on, y);
        }
        if self.reader.is_some() {
            self.reader_draw(p);
            return;
        }
        if self.session.book.is_some() {
            self.detail(p);
            return;
        }
        if self.tab == 2 {
            self.q.draw(p, w, h, hot, self.editing);
            return;
        }
        let y = -self.list.scroll;
        if self.tab == 3 || (self.panel.edit.is_some() && self.panel.page != panel::Page::Advanced)
        {
            self.panel.draw(p, w, h, hot, &self.prefs);
            return;
        }
        if self.tab == 1 {
            p.txt(76., 20. + y, 270., 31., "热门画廊", 22, TEXT, false);
        } else {
            p.txt(76., 20. + y, 270., 31., NAV[self.tab], 22, TEXT, false);
        }

        if self.tab == 0 {
            p.block(
                76.,
                58. + y,
                w - 171.,
                35.,
                6.,
                BG,
                if self.editing { BLUE } else { BORDER },
            );
            if !self.editing {
                p.txt(
                    88.,
                    58. + y,
                    w - 214.,
                    36.,
                    if self.query.is_empty() {
                        "搜索画廊（标题/标签）…"
                    } else {
                        &self.query
                    },
                    13,
                    if self.query.is_empty() { DIM } else { TEXT },
                    false,
                )
            }
            p.block(
                w - 87.,
                58. + y,
                63.,
                34.,
                8.,
                if hot == Hit::Search {
                    ACCENT_HOVER
                } else {
                    ACCENT
                },
                0,
            );
            p.txt(w - 87., 58. + y, 63., 34., "搜索", 14, WHITE, true);

            if hot == Hit::Filter {
                p.block(76., 101. + y, w - 100., 36., 6., HOVER, 0)
            }
            p.txt(
                82.,
                101. + y,
                w - 120.,
                36.,
                &if self.panel.page == panel::Page::Advanced {
                    if !self.panel.note.is_empty() {
                        format!("▼  高级筛选 · {}", self.panel.note)
                    } else if self.panel.advanced != self.search {
                        "▼  高级筛选 · 待应用".into()
                    } else if self.search != Default::default() {
                        "▼  高级筛选 · 已应用".into()
                    } else {
                        "▼  高级筛选".into()
                    }
                } else if self.search != Default::default() {
                    String::from("▶  高级筛选 · 已应用")
                } else {
                    String::from("▶  高级筛选")
                },
                13,
                DIM,
                false,
            );
        }
        let (n, cw, ch) = self.size();
        let rows = self.rows();
        if rows.is_empty() {
            p.txt(
                76.,
                self.top(),
                w - 114.,
                40.,
                if self.q.notice.is_empty() {
                    "没有结果"
                } else {
                    &self.q.notice
                },
                14,
                DIM,
                true,
            )
        }
        for (k, i) in rows.into_iter().enumerate() {
            let y = y + self.top() + (k / n) as f32 * (ch + 14.);
            if y >= h {
                break;
            }
            if y + ch < 0. {
                continue;
            }
            let x = 76. + (k % n) as f32 * (cw + 14.);
            let over = hot == Hit::Card(i) || hot == Hit::Check(i);
            let prior = !self.list.loading
                && !self.q.history.is_empty()
                && self.q.history.contains(&self.gallery(i).gid);
            let edge = if prior {
                ORANGE
            } else if over {
                BLUE
            } else {
                BORDER
            };
            let b = y + ch - 116.;
            p.block(x, y, cw, ch, 10., if over { HOVER } else { PANEL }, edge);
            if self.list.loading {
                p.block(x + 2., y + 2., cw - 4., ch - 119., 8., HOVER, 0);
                for (j, a) in [0.35, 0.84, 0.6, 0.46].iter().enumerate() {
                    p.block(x + 11., b + 12. + j as f32 * 23., cw * a, 12., 4., HOVER, 0)
                }
                continue;
            }
            let g = self.gallery(i);
            let marked = self.q.ids.contains(&g.gid);
            if self.q.demo || self.list.covers.contains_key(&i) {
                p.picture(
                    BitmapKey::Cover(i),
                    x + 1.,
                    y + 1.,
                    cw - 2.,
                    ch - 117.,
                    self.list.covers.get(&i),
                    false,
                );
            } else {
                p.block(x + 1., y + 1., cw - 2., ch - 117., 8., HOVER, 0);
            }
            p.cover_edge(x, y, cw, ch, edge);
            if prior {
                p.cover_edge(x - 1., y - 1., cw + 2., ch + 2., edge);
                p.overlay(x + 6., b - 28., 55., 22., 11., INSET, 0.78);
                p.txt(x + 6., b - 28., 55., 22., "已下载", 11, TEXT, true)
            }
            let (pages, badge) = {
                let mut cache = self.card_cache.borrow_mut();
                if cache.badges.len() > 512 {
                    cache.badges.clear();
                }
                let entry = cache.badges.entry(g.pages).or_insert_with(|| {
                    let s = format!("{} 页", g.pages);
                    let w = p.measure(&s, 11).ceil() + 14.;
                    (s, w)
                });
                (entry.0.clone(), entry.1)
            };
            p.overlay(x + cw - 6. - badge, b - 28., badge, 22., 8., INSET, 0.78);
            p.txt(
                x + cw - 6. - badge,
                b - 28.,
                badge,
                22.,
                &pages,
                11,
                WHITE,
                true,
            );
            let queued = marked;
            let failed = self.flash == Some(g.gid);
            if queued || failed || prior || over {
                let (u, v) = (x + cw - 20., y + 20.);
                let hot = hot == Hit::Check(i);
                let bg = if failed {
                    DANGER_FILL
                } else if hot && !prior && !queued {
                    ACCENT_HOVER
                } else {
                    INSET
                };
                p.overlay(
                    u - 14.,
                    v - 14.,
                    28.,
                    28.,
                    14.,
                    bg,
                    if bg == INSET { 0.78 } else { 1. },
                );
                let color = if prior && !queued && !failed {
                    SUCCESS_FG
                } else {
                    WHITE
                };
                let stroke = |a: f32, b: f32, c: f32, d: f32| {
                    p.line(u + a, v + b, u + c, v + d, color, 1.8);
                    for (dx, dy) in [(a, b), (c, d)] {
                        p.block(u + dx - 0.9, v + dy - 0.9, 1.8, 1.8, 0.9, color, 0);
                    }
                };
                if failed {
                    stroke(-4., -4., 4., 4.);
                    stroke(-4., 4., 4., -4.);
                } else if queued || prior {
                    stroke(-6., 0., -2., 4.);
                    stroke(-2., 4., 6., -4.);
                } else {
                    stroke(0., -7., 0., 3.);
                    stroke(-4., -1., 0., 3.);
                    stroke(4., -1., 0., 3.);
                    stroke(-6., 6., 6., 6.);
                }
            }
            p.txt(
                x + 11.,
                b + 10.,
                cw - 22.,
                16.,
                &g.category.to_uppercase(),
                10,
                DIM,
                false,
            );
            let title = viewer::title(&g.title, g.title_jpn.as_deref(), self.prefs.jp);
            let cache_key = (
                self.list.generation,
                self.hot,
                self.q.demo,
                cw.to_bits(),
                self.prefs.jp,
            );
            let mut cache = self.card_cache.borrow_mut();
            if cache.key != cache_key {
                cache.key = cache_key;
                cache.titles.clear();
            }
            let needs_wrap = cache
                .titles
                .get(&i)
                .is_none_or(|(src, _)| src.as_str() != title);
            if needs_wrap {
                let wrapped = p.two_lines(title, cw - 22., 113);
                cache.titles.insert(i, (title.to_owned(), wrapped));
            }
            if let Some((_, lines)) = cache.titles.get(&i) {
                for (row, line) in lines.iter().take(2).enumerate() {
                    p.txt(
                        x + 11.,
                        b + 30. + 18. * row as f32,
                        cw - 22.,
                        18.,
                        line,
                        113,
                        TEXT,
                        false,
                    );
                }
            }
            drop(cache);
            p.txt(
                x + 11.,
                b + 71.,
                cw - 21.,
                18.,
                &{
                    let mut rating = if g.rating < 0. {
                        "未评分".to_string()
                    } else {
                        format!("★ {:.2}", g.rating)
                            .trim_end_matches('0')
                            .trim_end_matches('.')
                            .to_string()
                    };
                    if !g.uploader.is_empty() {
                        rating.push_str(" · ");
                        rating.push_str(&g.uploader);
                    }
                    rating
                },
                12,
                DIM,
                false,
            );
            p.txt(x + 11., b + 89., cw - 21., 16., &g.posted, 11, DIM, false);
        }
        if self.list.list_error && !self.list.loading {
            p.button(
                w / 2. - 15.,
                self.top() + 44.,
                82.,
                "重试",
                hot == Hit::Refresh,
                false,
            );
        }
        if self.footer_visible() {
            let y = self.footer() - self.list.scroll;
            p.txt(
                76.,
                y,
                w - 380.,
                32.,
                &self.list.nav.result_count,
                13,
                DIM,
                false,
            );
            let count = self.list_pages();
            let caption = if count == 0 {
                format!("第 {} 页", self.list.list_page + 1)
            } else {
                format!("第 {} / {} 页", self.list.list_page + 1, count)
            };
            p.txt(w - 188., y, 94., 32., &caption, 12, DIM, true);
            for (d, op, t, on) in [
                (258., -2, "«", self.list.list_page > 0),
                (220., -1, "‹", self.list.prev.is_some()),
                (94., 1, "›", self.list.next.is_some()),
                (
                    56.,
                    2,
                    "»",
                    self.list.nav.last.is_some() || self.list.nav.pages > 0,
                ),
            ] {
                p.block(
                    w - d,
                    y,
                    32.,
                    32.,
                    6.,
                    if on && hot == Hit::Cursor(op) {
                        HOVER
                    } else {
                        PANEL
                    },
                    BORDER,
                );
                p.txt(w - d, y, 32., 32., t, 14, if on { TEXT } else { DIM }, true);
            }
        }
        if self.max() > 0. {
            let (y, len) = self.thumb();
            p.draw_scrollbar(w - 11., y, len, hot == Hit::Scroll)
        }
        if self.tab == 0
            && matches!(
                self.panel.page,
                panel::Page::History | panel::Page::Advanced
            )
        {
            self.popup_draw(p)
        }
        self.q.draw_confirm(p, w, h, hot);
        if self.tab == 1 {
            let active = hot == Hit::Refresh && !self.list.loading;
            p.block(
                w - 113.,
                h - 65.,
                89.,
                40.,
                20.,
                if active { HOVER } else { PANEL },
                if active { BLUE } else { BORDER },
            );
            p.txt(
                w - 103.,
                h - 65.,
                24.,
                40.,
                "↻",
                16,
                if self.list.loading { DIM } else { BLUE },
                true,
            );
            p.txt(
                w - 79.,
                h - 65.,
                45.,
                40.,
                "刷新",
                14,
                if self.list.loading { DIM } else { TEXT },
                true,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn view() -> View {
        View {
            w: 1000.,
            h: 720.,
            total: COUNT,
            q: queue::Queue {
                demo: true,
                ..Default::default()
            },
            ..Default::default()
        }
    }
    #[test]
    fn independent_lists_reject_stale_results() {
        let mut v = view();
        v.list.generation = 2;
        v.list.scroll = 310.;
        v.list.list_page = 3;
        v.q.label = 2;
        v.q.page = 4;
        v.q.top = 6;
        assert!(v.select_list(true));
        v.list.generation = 3;
        v.list.scroll = 130.;
        v.list_for(2).unwrap().covers.insert(0, Pixels::dummy(42));
        assert!(v.list.covers.is_empty());
        v.select_list(false);
        assert_eq!((v.list.scroll, v.list.list_page), (310., 3));
        assert_eq!(v.list.covers[&0].native, (42, 42));
        v.list.generation = 4;
        assert!(v.list_for(2).is_none());
        assert_eq!(v.list_for(3).unwrap().scroll, 130.);
        assert_eq!((v.q.label, v.q.page, v.q.top), (2, 4, 6));
    }
    #[test]
    fn live_keywords_respect_pending_filters() {
        let mut v = view();
        v.editing = true;
        assert!(v.live_search("普通搜索"));
        assert!(v.live_search(&"a".repeat(1024)));
        assert!(!v.live_search(&v.query));
        v.panel.page = panel::Page::Advanced;
        v.panel.advanced.from = 10;
        assert!(!v.live_search("test"));
        assert!(v.panel.history.is_empty());
    }
    #[test]
    fn fixed_sidebar_and_responsive_grid() {
        let v = view();
        assert_eq!(v.hit(24., 30.), Hit::Nav(0));
        assert_eq!(v.hit(24., 168.), Hit::Nav(3));
        assert_eq!(cols(1000.), 4);
        assert_eq!(cols(940.), 4);
        assert_eq!(cols(1280.), 6);
        assert_eq!(v.hit(133., 212.), Hit::Card(0));
        assert_eq!(v.hit(266., 170.), Hit::Check(0));
        assert_eq!(v.hit(295., 200.), Hit::None);
    }
    #[test]
    fn scroll_preserves_hit_testing() {
        let mut v = view();
        v.drag(10000.);
        assert_eq!(v.list.scroll, v.max());
        assert_eq!(v.hit(880., 660.), Hit::Card(COUNT - 1));
        v.drag(-10000.);
        assert_eq!(v.list.scroll, 0.);
    }
    #[test]
    fn filtered_rows_use_original_indices() {
        let mut v = view();
        v.query = "落日".into();
        assert_eq!(v.rows(), vec![1, 13, 25, 37, 49]);
        assert_eq!(v.hit(123., 255.), Hit::Card(1));
        v.search.category = 1023 ^ 32;
        assert!(v.rows().is_empty());
        v.tab = 2;

        assert!(v.rows().is_empty());
    }
    #[test]
    fn slider_is_clamped_to_gallery() {
        let mut v = view();
        v.slide(1.);
        assert_eq!(v.reader, Some(0));
        v.slide(1000.);
        assert_eq!(v.reader, Some(COUNT - 1));
        v.slide(280.);
        assert_eq!(v.reader, Some(30));
    }
}
