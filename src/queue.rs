use super::*;
use backend::{Action, Options};
use ehviewer_native::db::DownloadRow;
use std::collections::{BTreeSet, HashSet};
use std::time::Instant;

pub const STATES: [&str; 6] = ["", "finished", "downloading", "wait", "paused", "failed"];
const CAP: [&str; 6] = ["共", "已完成", "下载中", "等待", "已暂停", "失败"];
#[derive(Default)]
pub struct Queue {
    pub rows: Vec<DownloadRow>,
    pub local: bool,
    pub local_root: Option<PathBuf>,
    pub galleries: Vec<backend::LocalGallery>,
    pub scan: u64,
    pub scanning: bool,
    pub scan_error: Option<&'static str>,
    pub filtered: Vec<usize>,
    pub selected: HashSet<u64>,
    pub selecting: bool,
    pub labels: Vec<String>,
    pub label: usize,
    pub menu: Option<usize>,
    pub status: usize,
    pub page: usize,
    pub top: usize,
    pub query: String,
    pub failures: Vec<String>,
    pub failure_groups: Vec<String>,
    pub detail: Option<usize>,
    pub options: Options,
    pub notice: String,
    pub demo: bool,
    pub history: HashSet<u64>,
    pub label_targets: Vec<u64>,
    pub confirm: Vec<u64>,
    pub erase: bool,
    pub counts: [usize; 6],
    pub ids: HashSet<u64>,
    pub samples: std::collections::VecDeque<(Instant, u64, usize)>,
    pub title_widths: RefCell<std::collections::HashMap<u64, f32>>,
    pub extra: f32,
    pub chips: Vec<(f32, f32, f32, String)>,
    pub speed: Option<(u64, u32, Instant)>,
}
fn state(row: &DownloadRow) -> usize {
    STATES.iter().position(|v| *v == row.state).unwrap_or(4)
}
fn label(row: &DownloadRow) -> &str {
    if row.label.is_empty() {
        "默认"
    } else {
        &row.label
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cmd {
    Status(usize),
    Local,
    ReadLocal(usize),
    Label,
    SelectLabel(usize),
    CloseLabels,
    Search,
    Row(u64),
    Task(Action, u64),
    Batch,
    All,
    Page(i32),
    Details,

    Cancel,
    Confirm,
    Erase,
}
const BATCH_BUTTONS: [(&str, Cmd); 5] = [
    ("全选", Cmd::All),
    ("删除", Cmd::Task(Action::Delete, 0)),
    ("改标签", Cmd::Task(Action::Label, 0)),
    ("暂停", Cmd::Task(Action::Pause, 0)),
    ("继续", Cmd::Task(Action::Resume, 0)),
];
impl Queue {
    fn chip(&self, i: usize) -> Cmd {
        if i < 3 {
            Cmd::SelectLabel(i)
        } else if i == 3 {
            Cmd::Local
        } else {
            Cmd::SelectLabel(i - 1)
        }
    }
    fn overflow(&self) -> bool {
        self.chips.len() < self.labels.len() + usize::from(self.labels.len() >= 3)
    }
    pub fn scan_local(&mut self, b: &backend::Backend) {
        self.local = true;
        self.menu = None;
        self.selecting = false;
        self.selected.clear();
        self.status = 0;
        self.label = 0;
        self.galleries.clear();
        self.scan += 1;
        self.scanning = true;
        self.scan_error = None;
        self.filter(true);
        b.scan_local(
            self.scan,
            self.local_root
                .clone()
                .unwrap_or_else(|| b.folder.join("已完成")),
        );
    }

    pub fn batch_targets(&self, a: Action) -> impl Iterator<Item = u64> + '_ {
        self.rows
            .iter()
            .filter(move |r| {
                self.selected.contains(&r.gid)
                    && match a {
                        Action::Resume => matches!(r.state, "paused" | "failed" | "none"),
                        Action::Pause => matches!(r.state, "downloading" | "wait"),
                        _ => true,
                    }
            })
            .map(|r| r.gid)
    }
    fn enabled(&self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::All => !self.filtered.is_empty(),
            Cmd::Task(a, 0) => self.batch_targets(a).next().is_some(),
            _ => true,
        }
    }

    pub fn replace(&mut self, rows: Vec<DownloadRow>) {
        let previous = self.labels.get(self.label).cloned();
        self.rows = rows;
        self.title_widths.borrow_mut().clear();
        self.counts = [0; 6];
        self.counts[0] = self.rows.len();
        self.ids.clear();
        self.failures.clear();
        self.failure_groups.clear();
        let mut labels = BTreeSet::new();
        for r in &self.rows {
            self.ids.insert(r.gid);
            self.counts[state(r)] += 1;
            if !matches!(label(r), "默认" | "已完成" | "全部标签") {
                labels.insert((r.label_order, label(r)));
            }
            if r.state == "failed" && r.failures.is_empty() {
                self.failure_groups.push(r.title.clone());
                self.failures.push("任务失败".into());
            }
            for f in &r.failures {
                self.failure_groups.push(r.title.clone());
                self.failures.push(format!(
                    "第 {} 页 · {} · 重试 {} 次",
                    f.page, f.reason, f.retries
                ));
            }
        }
        self.labels = ["全部标签", "默认", "已完成"]
            .into_iter()
            .chain(labels.into_iter().map(|(_, name)| name))
            .map(String::from)
            .collect();
        if self.label_targets.is_empty() {
            if let Some(start) = self.menu {
                self.menu = Some(start.min(self.labels.len().saturating_sub(1)))
            }
        }
        self.label = previous
            .and_then(|s| self.labels.iter().position(|a| *a == s))
            .unwrap_or(1);
        self.selected.retain(|id| self.ids.contains(id));
        if self.failures.is_empty() {
            self.detail = None
        }
        self.filter(false)
    }
    pub fn filter(&mut self, reset: bool) {
        if reset {
            self.top = 0;
            self.page = 0
        }
        self.filtered.clear();
        let q = self.query.to_lowercase();
        if self.local {
            self.filtered.extend(
                self.galleries
                    .iter()
                    .enumerate()
                    .filter(|(_, g)| g.title.to_lowercase().contains(&q))
                    .map(|(i, _)| i),
            );
            return;
        }
        for (i, r) in self.rows.iter().enumerate() {
            if self.status != 0 && self.status != state(r) {
                continue;
            }
            if self.label != 0 && self.labels[self.label] != label(r) {
                continue;
            }
            if !q.is_empty()
                && !r.title.to_lowercase().contains(&q)
                && !label(r).to_lowercase().contains(&q)
                && !r.gid.to_string().contains(&q)
            {
                continue;
            }
            self.filtered.push(i);
        }
    }
    pub fn bytes(&mut self, id: u64, n: usize) {
        let now = Instant::now();
        while self
            .samples
            .front()
            .is_some_and(|(t, g, _)| *g != id || t.elapsed().as_secs_f32() > 5.)
        {
            self.samples.pop_front();
        }
        self.samples.push_back((now, id, n));
    }
    pub fn layout(&mut self, w: f32, h: f32) {
        self.chips.clear();
        let mut counts = std::collections::HashMap::new();
        for r in &self.rows {
            *counts.entry(label(r)).or_insert(0usize) += 1;
        }
        let (mut x, mut y) = (76., 121.);
        for i in 0..self.labels.len() + usize::from(self.labels.len() >= 3) {
            let cmd = self.chip(i);
            let t = match cmd {
                Cmd::SelectLabel(j) => &self.labels[j],
                _ => "本地",
            };
            let text = if cmd == Cmd::Local {
                if self.scanning || self.scan == 0 {
                    t.to_owned()
                } else {
                    format!("本地  {}", self.galleries.len())
                }
            } else if i == 0 {
                t.to_owned()
            } else {
                format!("{}  {}", t, counts.get(t).copied().unwrap_or(0))
            };
            let width = (text
                .chars()
                .map(|c| if c.is_ascii() { 7. } else { 13. })
                .sum::<f32>()
                + 26.)
                .min(w - 400.);
            if x + width > w - 320. {
                x = 76.;
                y += 35.;
            }
            if y > h - 220. {
                self.chips.truncate(4);
                y = 121.;
                break;
            }
            self.chips.push((x, y, width, text));
            x += width + 6.;
        }
        self.extra = y - 121.;
    }
    fn pitch(&self) -> usize {
        if self.options.thumb {
            104
        } else {
            66
        }
    }
    pub fn progress(&mut self, id: u64, n: u32, total: u32) {
        if let Some(r) = self.rows.iter_mut().find(|r| r.gid == id) {
            if self.speed.is_none_or(|(g, start, _)| g != id || n < start) {
                self.speed = Some((id, r.complete, Instant::now()))
            }
            r.complete = n;
            r.total = total;
        }
    }
    fn rate(&self) -> String {
        let Some((id, start, t)) = self.speed else {
            return String::new();
        };
        let Some(r) = self
            .rows
            .iter()
            .find(|r| r.gid == id && r.state == "downloading")
        else {
            return String::new();
        };
        let secs = t.elapsed().as_secs_f32();
        let rate = (r.complete.saturating_sub(start) as f32) / secs.max(0.1);
        let left = r.total.saturating_sub(r.complete);
        let bytes: usize = self
            .samples
            .iter()
            .filter(|(t, g, _)| *g == id && t.elapsed().as_secs_f32() < 5.)
            .map(|r| r.2)
            .sum();
        let bps = bytes as f32 / secs.clamp(1., 5.);
        let speed = if bps >= 1048576. {
            format!("{:.1} MiB/s", bps / 1048576.)
        } else {
            format!("{:.0} KiB/s", bps / 1024.)
        };
        if rate <= 0. || secs < 0.7 || bytes == 0 {
            return format!("{speed} · 剩余 {left} 页");
        }
        let eta = (left as f32 / rate).ceil() as u64;
        format!(
            "{speed} · 剩余 {left} 页 · 约 {:02}:{:02}:{:02}",
            eta / 3600,
            eta / 60 % 60,
            eta % 60
        )
    }
    pub fn limit(&self, _h: f32) -> usize {
        self.options.nums[4].clamp(1, 100) as usize
    }
    fn page_len(&self, h: f32) -> usize {
        self.filtered
            .len()
            .saturating_sub(self.page.min(self.pages(h) - 1) * self.limit(h))
            .min(self.limit(h))
    }
    fn extent(&self, h: f32) -> usize {
        (self.page_len(h) * self.pitch())
            .saturating_sub(10 + (h - 235. - self.extra).max(1.) as usize)
    }
    fn offset(&self, h: f32) -> usize {
        self.top.min(self.extent(h))
    }
    pub fn window(&self, h: f32) -> std::ops::Range<usize> {
        let base = self.page.min(self.pages(h) - 1) * self.limit(h);
        let o = self.offset(h);
        base + o / self.pitch()
            ..base
                + ((o + (h - 235. - self.extra).max(1.) as usize).div_ceil(self.pitch()))
                    .min(self.page_len(h))
    }
    pub fn scroll_pixels(&mut self, n: isize, h: f32) {
        self.top = self.offset(h).saturating_add_signed(n).min(self.extent(h))
    }
    pub fn scroll_rows(&mut self, d: i32, h: f32) {
        if self.detail.is_some() || self.extent(h) == 0 {
            self.turn(d, h)
        } else {
            self.scroll_pixels(d.signum() as isize * 198, h)
        }
    }
    pub fn pages(&self, h: f32) -> usize {
        self.filtered.len().div_ceil(self.limit(h)).max(1)
    }
    pub fn turn(&mut self, d: i32, h: f32) {
        if let Some(i) = self.detail {
            self.detail = Some(
                i.saturating_add_signed(d as isize)
                    .min(self.failures.len().saturating_sub(1)),
            )
        } else {
            self.top = 0;
            self.page = self
                .page
                .saturating_add_signed(d as isize)
                .min(self.pages(h) - 1)
        }
    }
    pub fn scroll_labels(&mut self, d: i32, h: f32) -> bool {
        if let Some(start) = self.menu {
            self.menu = Some(
                start
                    .saturating_add_signed(d as isize * 3)
                    .min(self.labels.len().saturating_sub(Self::visible_labels(h))),
            );
            return true;
        }
        false
    }
    fn status_x(&self, i: usize) -> f32 {
        76. + (0..i)
            .map(|k| {
                CAP[k].chars().count() as f32 * 13.
                    + self.counts[k].to_string().len() as f32 * 7.
                    + 23.
            })
            .sum::<f32>()
    }
    fn visible_labels(h: f32) -> usize {
        ((h - 148.) / 32.).floor().clamp(1., 12.) as usize
    }
    pub fn hit(&self, w: f32, h: f32, x: f32, y: f32) -> Hit {
        use Cmd::*;
        if self.detail.is_some() {
            let top = (h - 520.).max(60.) / 2.;
            let right = w / 2. + 320.;
            return if (right - 80. ..right - 16.).contains(&x)
                && (top + 10. ..top + 44.).contains(&y)
            {
                Hit::Dl(Details)
            } else {
                Hit::None
            };
        }
        if let Some(start) = self.menu {
            let i = ((y - 132.) / 32.) as usize;
            return Hit::Dl(
                if (76.0..326.).contains(&x)
                    && y >= 132.
                    && i < Self::visible_labels(h)
                    && start + i < self.labels.len()
                {
                    SelectLabel(start + i)
                } else {
                    CloseLabels
                },
            );
        }
        let cmd = if !self.confirm.is_empty() {
            if (x - w * 0.5).abs() < 190. && (h * 0.5 - 20.0..h * 0.5 + 14.).contains(&y) {
                Erase
            } else if (h * 0.5 + 19.0..h * 0.5 + 59.).contains(&y) {
                if x >= w * 0.5 + 54.
                    && x < w * 0.5 + 190.
                    && (h * 0.5 + 24. ..h * 0.5 + 55.).contains(&y)
                {
                    Confirm
                } else {
                    Cancel
                }
            } else {
                return Hit::None;
            }
        } else if y >= h - 52. {
            if self.local && x > w - 223. {
                return if !self.demo
                    && (w - 120. ..w - 24.).contains(&x)
                    && y < h - 11.
                    && y >= h - 42.
                {
                    Hit::LocalFolder
                } else {
                    Hit::None
                };
            } else if x > w - 138. {
                if self.failures.is_empty() {
                    return Hit::None;
                }
                Details
            } else if self.detail.is_some() {
                if x < 160. {
                    Page(-1)
                } else {
                    Page(1)
                }
            } else if x > w - 223. {
                Batch
            } else if self.selecting && x > w - 527. {
                for (i, (_, cmd)) in BATCH_BUTTONS.iter().enumerate() {
                    let left = w - 283. - i as f32 * 61.;
                    if (left..left + 56.).contains(&x)
                        && (h - 42.0..h - 11.0).contains(&y)
                        && self.enabled(*cmd)
                    {
                        return Hit::Dl(*cmd);
                    }
                }
                return Hit::None;
            } else if (76.0..146.).contains(&x) {
                if self.page == 0 {
                    return Hit::None;
                }
                Page(if x < 112. { -i32::MAX } else { -1 })
            } else if (228.0..298.).contains(&x) {
                if self.page + 1 >= self.pages(h) {
                    return Hit::None;
                }
                Page(if x < 264. { 1 } else { i32::MAX })
            } else {
                return Hit::None;
            }
        } else if self.detail.is_some() {
            return Hit::None;
        } else if y >= 72. && y < 104. && x >= 76. && x < self.status_x(6) {
            Status((0..6).find(|&i| x < self.status_x(i + 1)).unwrap_or(5))
        } else if (119.0..166. + self.extra).contains(&y) {
            if let Some(i) = self
                .chips
                .iter()
                .position(|(l, t, span, _)| x >= *l && x < l + span && y >= *t && y < t + 29.)
            {
                self.chip(i)
            } else if self.overflow() && x >= 450. && x < 570. {
                Label
            } else if x >= w - 310. && y < 152. {
                Search
            } else {
                return Hit::None;
            }
        } else if y >= 166. + self.extra && y < h - 69. && x >= 76. && x < w - 24. {
            let pitch = self.pitch() as f32;
            let local = y - 166. - self.extra + (self.offset(h) % self.pitch()) as f32;
            let center = (pitch - 10.) * 0.5;
            if local % pitch >= pitch - 10. {
                return Hit::None;
            }
            let k = (local / pitch) as usize;
            if k >= self.window(h).len() {
                return Hit::None;
            }
            let start = self.window(h).start;
            let Some(&j) = self.filtered.get(start + k) else {
                return Hit::None;
            };
            if self.local {
                return Hit::Dl(ReadLocal(j));
            }
            let r = &self.rows[j];
            let button_y = (local % pitch - center).abs() < 15.5;
            if button_y && (w - 91. ..w - 39.).contains(&x) {
                Task(Action::Delete, r.gid)
            } else if button_y && (w - 164. ..w - 99.).contains(&x) {
                Task(Action::Label, r.gid)
            } else if button_y && (w - 252. ..w - 172.).contains(&x) {
                Task(
                    if matches!(r.state, "wait" | "downloading") {
                        Action::Pause
                    } else {
                        Action::Resume
                    },
                    r.gid,
                )
            } else if self.selecting
                || (x >= if self.options.thumb { 159. } else { 91. }
                    && x < self
                        .title_widths
                        .borrow()
                        .get(&r.gid)
                        .copied()
                        .unwrap_or(0.)
                    && (local % pitch - center).abs() < 11.)
            {
                Row(r.gid)
            } else {
                return Hit::None;
            }
        } else {
            return Hit::None;
        };
        Hit::Dl(cmd)
    }
    pub fn draw(&self, p: &Painter, w: f32, h: f32, hover: Hit, editing: bool) {
        use Cmd::*;
        let button =
            |x, y, width, text: &str, cmd, danger| button(p, hover, x, y, width, text, cmd, danger);
        p.txt(76., 17., 132., 32., "下载", 22, TEXT, false);
        for i in 0..6 {
            let x = self.status_x(i);
            let span = self.status_x(i + 1) - x - 10.;
            if hover == Hit::Dl(Status(i)) {
                p.block(x, 72., span, 32., 6., HOVER, 0);
            }
            if self.status == i || hover == Hit::Dl(Status(i)) {
                p.line(x + 4., 99., x + span - 4., 99., BLUE, 2.)
            }
            p.txt(
                x,
                72.,
                span,
                32.,
                &format!("{} {}", CAP[i], self.counts[i]),
                13,
                if self.status == i || hover == Hit::Dl(Status(i)) {
                    BLUE
                } else {
                    DIM
                },
                true,
            )
        }
        p.txt(w - 360., 72., 336., 32., &self.rate(), 12, DIM, true);
        if !self.chips.is_empty() {
            for (i, (x, y, width, t)) in self.chips.iter().enumerate() {
                let cmd = self.chip(i);
                let on =
                    cmd == if self.local {
                        Local
                    } else {
                        SelectLabel(self.label)
                    } || hover == Hit::Dl(cmd);
                p.block(
                    *x,
                    *y,
                    *width,
                    29.,
                    14.,
                    if on { ACCENT_SOFT } else { PANEL },
                    if on { BLUE } else { BORDER },
                );
                p.txt(*x, *y, *width, 29., t, 13, TEXT, true);
            }
        }
        if self.overflow() {
            button(
                450.,
                119.,
                120.,
                &format!(
                    "{} ",
                    if self.label >= 3 {
                        self.labels[self.label].as_str()
                    } else {
                        "更多标签"
                    }
                ),
                Label,
                false,
            );
        }
        p.block(
            w - 310.,
            119.,
            286.,
            32.,
            6.,
            BG,
            if editing && self.label_targets.is_empty() {
                BLUE
            } else {
                BORDER
            },
        );
        if !editing {
            p.txt(
                w - 297.,
                119.,
                260.,
                32.,
                if self.query.is_empty() {
                    if self.local {
                        "搜索画廊…"
                    } else {
                        "搜索标题 / 标签 / gid…"
                    }
                } else {
                    &self.query
                },
                13,
                DIM,
                false,
            )
        }
        let page = self.page.min(self.pages(h) - 1);
        let rh = self.pitch() as f32;
        self.title_widths.borrow_mut().clear();
        p.clip(166. + self.extra, w, h - 69.);
        if self.filtered.is_empty() {
            p.txt(
                76.,
                180. + self.extra,
                w - 100.,
                40.,
                if self.local {
                    if self.scanning {
                        "正在读取…"
                    } else {
                        self.scan_error.unwrap_or(if self.galleries.is_empty() {
                            "暂无本地画廊"
                        } else {
                            "没有匹配的画廊"
                        })
                    }
                } else if self.rows.is_empty() {
                    "暂无下载"
                } else {
                    "没有匹配的下载"
                },
                14,
                DIM,
                true,
            )
        }
        for (k, &idx) in self
            .filtered
            .iter()
            .skip(self.window(h).start)
            .take(self.window(h).len())
            .enumerate()
        {
            let y = 166. + self.extra + k as f32 * rh - (self.offset(h) % self.pitch()) as f32;
            if self.local {
                let g = &self.galleries[idx];
                let bg = if hover == Hit::Dl(ReadLocal(idx)) {
                    HOVER
                } else {
                    PANEL
                };
                p.block(76., y, w - 100., rh - 10., 8., bg, BORDER);
                let mut x = 91.;
                if self.options.thumb {
                    p.block(x, y + 11., 56., 72., 6., HOVER, 0);
                    if p.ready(BitmapKey::Thumb(k)) {
                        p.fitted(BitmapKey::Thumb(k), x, y + 11., 56., 72., None, false);
                        p.rounded_mask(x, y + 11., 56., 72., bg);
                    }
                    x += 68.;
                }
                p.txt(x, y, w - x - 140., rh - 10., &g.title, 14, TEXT, false);
                p.txt(
                    w - 128.,
                    y,
                    94.,
                    rh - 10.,
                    &format!("{} 页", g.pages),
                    13,
                    DIM,
                    true,
                );
                continue;
            }
            let r = &self.rows[idx];
            let selected = self.selected.contains(&r.gid);
            p.block(
                76.,
                y,
                w - 100.,
                rh - 10.,
                8.,
                if selected {
                    ACCENT_SOFT
                } else if self.selecting && hover == Hit::Dl(Row(r.gid)) {
                    HOVER
                } else {
                    PANEL
                },
                if selected { BLUE } else { BORDER },
            );
            let shift = if self.options.thumb {
                p.block(91., y + 11., 56., 72., 6., HOVER, 0);
                if p.ready(BitmapKey::Thumb(k)) {
                    p.fitted(BitmapKey::Thumb(k), 91., y + 11., 56., 72., None, false);
                    p.rounded_mask(
                        91.,
                        y + 11.,
                        56.,
                        72.,
                        if selected {
                            ACCENT_SOFT
                        } else if self.selecting && hover == Hit::Dl(Row(r.gid)) {
                            HOVER
                        } else {
                            PANEL
                        },
                    );
                }
                68.
            } else {
                0.
            };
            let line = y + (rh - 10.) * 0.5;
            let status = (w - 570.).max(265.);
            let bar = status + 60.;
            let width = (status - 99. - shift).max(0.);
            let end = 91. + shift + p.measure(&r.title, 14).min(width);
            self.title_widths.borrow_mut().insert(r.gid, end);
            let hot = !self.selecting && hover == Hit::Dl(Row(r.gid));
            p.txt(
                91. + shift,
                line - 11.,
                width,
                22.,
                &r.title,
                14,
                if hot { BLUE } else { TEXT },
                false,
            );
            if hot {
                p.line(91. + shift, line + 10., end, line + 10., BLUE, 1.);
            }
            if r.state == "failed" {
                p.block(status, line - 10., 52., 20., 10., DANGER_BG, 0)
            }
            p.txt(
                status,
                line - 10.,
                52.,
                20.,
                CAP[state(r)],
                12,
                if r.state == "failed" { DANGER } else { DIM },
                true,
            );
            let pct = r.complete.min(r.total) as f32 / r.total.max(1) as f32;
            let span = (w - 390. - bar).max(0.);
            if span >= 1. {
                p.block(bar, line - 3., span, 6., 3., HOVER, 0);
                if pct > 0. {
                    p.block(
                        bar,
                        line - 3.,
                        (span * pct).max(2.).min(span),
                        6.,
                        3.,
                        if r.state == "downloading" { BLUE } else { DIM },
                        0,
                    );
                }
            }
            p.txt(
                w - 390.,
                line - 11.,
                128.,
                22.,
                &format!("{} / {} 页（{:.0}%）", r.complete, r.total, pct * 100.),
                12,
                DIM,
                true,
            );
            let (name, op) = match r.state {
                "downloading" | "wait" => ("暂停", Action::Pause),
                "finished" => ("校验补缺", Action::Resume),
                _ => ("继续", Action::Resume),
            };
            let top = y + (rh - 10. - 31.) * 0.5;
            button(w - 252., top, 80., name, Task(op, r.gid), false);
            button(
                w - 164.,
                top,
                65.,
                "改标签",
                Task(Action::Label, r.gid),
                false,
            );
            button(
                w - 91.,
                top,
                52.,
                "删除",
                Task(Action::Delete, r.gid),
                false,
            );
        }
        p.unclip();
        if self.extent(h) > 0 {
            let height = h - 235. - self.extra;
            let ratio = height / (height + self.extent(h) as f32);
            p.draw_scrollbar(
                w - 11.,
                166. + self.extra + self.offset(h) as f32 * ratio,
                height * ratio,
                false,
            )
        }
        let y = h - 42.;
        p.block(52., y - 13., w - 52., 55., 0., BG, 0);
        p.line(52., y - 13., w, y - 13., BORDER, 1.);
        for (x, t, n) in [
            (76., "«", -i32::MAX),
            (114., "‹", -1),
            (228., "›", 1),
            (266., "»", i32::MAX),
        ] {
            let enabled = if n < 0 {
                page > 0
            } else {
                page + 1 < self.pages(h)
            };
            p.block(
                x,
                y,
                32.,
                31.,
                6.,
                if enabled && hover == Hit::Dl(Page(n)) {
                    HOVER
                } else {
                    PANEL
                },
                BORDER,
            );
            p.txt(
                x,
                y,
                32.,
                31.,
                t,
                13,
                if enabled { TEXT } else { DIM },
                true,
            );
        }
        p.txt(
            146.,
            y,
            82.,
            31.,
            &format!("第 {} / {} 页", page + 1, self.pages(h)),
            13,
            DIM,
            true,
        );
        let caption = format!("失败详情（{}）", self.failures.len());
        if self.local {
            if !self.demo {
                p.button(
                    w - 120.,
                    y,
                    96.,
                    "选择目录",
                    hover == Hit::LocalFolder,
                    false,
                );
            }
        } else {
            if self.selecting {
                p.txt(
                    300.,
                    y,
                    (w - 834.).max(0.),
                    31.,
                    &format!("已选 {} 项", self.selected.len()),
                    13,
                    BLUE,
                    true,
                );
                p.line(w - 223., y + 4., w - 223., y + 27., BORDER, 1.);
                for (i, (text, cmd)) in BATCH_BUTTONS.iter().enumerate() {
                    let x = w - 283. - i as f32 * 61.;
                    if self.enabled(*cmd) {
                        button(x, y, 56., text, *cmd, i == 1)
                    } else {
                        p.block(x, y, 56., 31., 6., PANEL, BORDER);
                        p.txt(x, y, 56., 31., text, 13, DIM, true);
                    }
                }
            }
            if self.selecting {
                p.block(
                    w - 219.,
                    y,
                    78.,
                    31.,
                    15.,
                    if hover == Hit::Dl(Batch) {
                        ACCENT_SOFT_HOVER
                    } else {
                        ACCENT_SOFT
                    },
                    BLUE,
                );
                p.txt(w - 219., y, 78., 31., "取消选择", 13, TEXT, true);
            } else {
                button(w - 219., y, 78., "批量选择", Batch, false);
            }
            if self.failures.is_empty() {
                p.block(w - 135., y, 111., 31., 15., PANEL, BORDER);
                p.txt(w - 135., y, 111., 31., &caption, 13, DIM, true);
            } else {
                button(w - 135., y, 111., &caption, Details, false);
            }
        }
        if let Some(start) = self.detail {
            let left = w / 2. - 320.;
            let top = (h - 520.).max(60.) / 2.;
            let height = h - 2. * top;
            p.shade(w, h);
            p.block(left, top, 640., height, 12., PANEL, BORDER);
            p.txt(left + 18., top + 10., 350., 34., &caption, 15, TEXT, false);
            button(left + 560., top + 10., 64., "关闭", Details, false);
            let mut y = top + 54.;
            let mut group = None;
            for i in start..self.failures.len() {
                let title = &self.failure_groups[i];
                if y + if group == Some(title) { 30. } else { 64. } > top + height - 12. {
                    break;
                }
                if group != Some(title) {
                    p.txt(left + 18., y, 602., 32., title, 113, TEXT, false);
                    y += 32.;
                    group = Some(title);
                }
                p.txt(left + 28., y, 590., 30., &self.failures[i], 13, DIM, false);
                y += 30.;
            }
            return;
        }
        if !self.label_targets.is_empty() {
            let x = w / 2. - 210.;
            let y = h / 2. - 112.;
            p.shade(w, h);
            p.block(x, y, 420., 224., 12., PANEL, BORDER);
            p.txt(x + 18., y + 10., 320., 32., "修改标签", 15, TEXT, false);
            let current = self
                .rows
                .iter()
                .find(|row| self.label_targets.len() == 1 && self.label_targets[0] == row.gid)
                .map(label);
            for (i, t) in self
                .labels
                .iter()
                .skip(1 + self.menu.unwrap_or(0))
                .take(8)
                .enumerate()
            {
                let (l, top) = chip_pos(i);
                let on = current == Some(t.as_str());
                p.block(
                    x + l,
                    y + top,
                    88.,
                    28.,
                    14.,
                    if on { ACCENT_SOFT } else { BG },
                    if on { BLUE } else { BORDER },
                );
                p.txt(x + l + 5., y + top, 78., 28., t, 13, TEXT, true);
            }
            if self.labels.len() > 9 {
                let track = 62.;
                let thumb = (track * 8. / (self.labels.len() - 1) as f32).max(10.);
                p.draw_scrollbar(
                    x + 404.,
                    y + 48.
                        + (track - thumb) * self.menu.unwrap_or(0) as f32
                            / (self.labels.len() - 9) as f32,
                    thumb,
                    false,
                );
            }
            p.block(x + 18., y + 124., 294., 34., 6., BG, BLUE);
            p.button(
                x + 322.,
                y + 124.,
                80.,
                "新建",
                hover == Hit::Panel(panel::Op::Save),
                true,
            );
            p.button(
                x + 322.,
                y + 174.,
                80.,
                "关闭",
                hover == Hit::Panel(panel::Op::Back),
                false,
            );
            return;
        }
        self.draw_confirm(p, w, h, hover);
        if let Some(start) = self.menu {
            let count = Self::visible_labels(h).min(self.labels.len().saturating_sub(start));
            p.block(76., 130., 250., count as f32 * 32. + 4., 6., PANEL, BORDER);
            for (k, name) in self.labels.iter().skip(start).take(count).enumerate() {
                let y = 132. + k as f32 * 32.;
                if hover == Hit::Dl(SelectLabel(start + k)) {
                    p.block(78., y, 246., 32., 4., HOVER, 0)
                }
                p.txt(
                    90.,
                    y,
                    217.,
                    32.,
                    name,
                    14,
                    if self.label == start + k { BLUE } else { TEXT },
                    false,
                );
            }
            if count < self.labels.len() {
                let unit = count as f32 * 32. / self.labels.len() as f32;
                p.draw_scrollbar(
                    314.,
                    132. + start as f32 * unit,
                    (unit * count as f32).max(8.),
                    false,
                )
            }
        }
    }
    pub fn draw_confirm(&self, p: &Painter, w: f32, h: f32, hover: Hit) {
        use Cmd::*;
        let button =
            |x, y, width, text: &str, cmd, danger| button(p, hover, x, y, width, text, cmd, danger);
        if !self.confirm.is_empty() {
            let x = w * 0.5;
            let cy = h * 0.5;
            p.shade(w, h);
            p.block(x - 210., cy - 82., 420., 155., 12., PANEL, BORDER);
            p.txt(
                x - 186.,
                cy - 67.,
                370.,
                35.,
                &if self.confirm.len() == 1 {
                    "删除下载".into()
                } else {
                    format!("删除（{} 项）", self.confirm.len())
                },
                16,
                TEXT,
                false,
            );
            p.checkbox(x - 186., cy - 13., self.erase);
            p.txt(
                x - 164.,
                cy - 21.,
                348.,
                30.,
                "同时删除已下载文件",
                14,
                if self.erase { DANGER } else { DIM },
                false,
            );
            button(x - 36., cy + 24., 79., "取消", Cancel, false);
            button(
                x + 54.,
                cy + 24.,
                136.,
                if self.erase {
                    "删除记录和文件"
                } else {
                    "移除记录"
                },
                Confirm,
                true,
            );
        }
    }
}

fn button(p: &Painter, hover: Hit, x: f32, y: f32, width: f32, text: &str, cmd: Cmd, danger: bool) {
    p.draw_button(
        x,
        y,
        width,
        text,
        hover == Hit::Dl(cmd),
        ButtonStyle::Queue {
            pill: matches!(cmd, Cmd::Batch | Cmd::Details),
            danger,
        },
    );
}
#[test]
fn label_popup_and_confirmation() {
    let mut q = Queue::default();
    q.labels = (0..23).map(|i| i.to_string()).collect();
    q.menu = Some(0);
    assert!(q.scroll_labels(10, 720.));
    assert_eq!(
        q.hit(1000., 720., 123., 146.),
        Hit::Dl(Cmd::SelectLabel(11))
    );
    assert_eq!(q.hit(1000., 720., 646., 146.), Hit::Dl(Cmd::CloseLabels));
    q.menu = None;
    q.confirm.push(9);
    assert_eq!(q.hit(1000., 720., 150., 164.), Hit::None);
    assert_eq!(q.hit(1000., 720., 650., 402.), Hit::Dl(Cmd::Confirm));
    assert!(!q.erase)
}

fn chip_pos(i: usize) -> (f32, f32) {
    (18. + 96. * (i % 4) as f32, 48. + 34. * (i / 4) as f32)
}
pub fn chip_hit(x: f32, y: f32) -> Option<usize> {
    (0..8).find(|&i| {
        let (l, t) = chip_pos(i);
        (l..l + 88.).contains(&x) && (t..t + 28.).contains(&y)
    })
}
#[test]
fn label_chip_hitboxes() {
    for i in 0..8 {
        let (l, t) = chip_pos(i);
        assert_eq!(chip_hit(l + 44., t + 14.), Some(i));
        assert_eq!(chip_hit(l + 90., t + 14.), None)
    }
    assert_eq!(chip_hit(345., 142.), None);
}

#[test]
fn batch_state_and_hit_targets_agree() {
    let mut q = Queue::default();
    q.selecting = true;
    q.replace(
        ["finished", "paused", "wait"]
            .iter()
            .enumerate()
            .map(|(i, s)| DownloadRow {
                label_order: 0,
                gid: i as u64 + 1,
                state: s,
                total: 5,
                complete: 1,
                title: "Example".into(),
                label: String::new(),
                thumb: String::new(),
                url: String::new(),
                token: String::new(),
                failures: vec![],
            })
            .collect(),
    );
    let hit = |q: &Queue, i: usize| q.hit(940., 720., 940. - 255. - i as f32 * 61., 693.);
    assert_eq!(hit(&q, 0), Hit::Dl(Cmd::All));
    for i in 1..5 {
        assert_eq!(hit(&q, i), Hit::None)
    }
    q.selected.insert(1);
    assert_eq!(hit(&q, 1), Hit::Dl(Cmd::Task(Action::Delete, 0)));
    assert_eq!(hit(&q, 3), Hit::None);
    assert_eq!(hit(&q, 4), Hit::None);
    q.selected.extend([2, 3]);
    assert_eq!(q.batch_targets(Action::Pause).collect::<Vec<_>>(), [3]);
    assert_eq!(q.batch_targets(Action::Resume).collect::<Vec<_>>(), [2]);
}

#[test]
fn local_chip_follows_completed_without_becoming_a_queue_label() {
    let mut q = Queue::default();
    q.replace(vec![]);
    q.layout(1000., 720.);
    assert_eq!(q.chips[3].3, "本地");
    let (x, y, _, _) = q.chips[3];
    assert_eq!(q.hit(1000., 720., x + 6., y + 5.), Hit::Dl(Cmd::Local));
    assert!(!q.labels.iter().any(|s| s == "本地"));
    q.local = true;
    q.galleries.push(backend::LocalGallery {
        title: "Vol2".into(),
        dir: PathBuf::new(),
        pages: 2,
        cover: PathBuf::new(),
    });
    q.replace(vec![]);
    assert_eq!(q.hit(1000., 720., 120., 182.), Hit::Dl(Cmd::ReadLocal(0)));
    q.query = "other".into();
    q.filter(true);
    assert!(q.filtered.is_empty());
}
