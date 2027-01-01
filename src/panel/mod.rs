use super::*;
mod actions;
mod dialogs;
mod grid;
pub use actions::{pick, starts};
use grid::GridBox;
mod organize;
use admin::{Job, Reply};
use ehviewer_native::{
    download::naming::{self, RenameReport},
    settings::Settings,
    split::{Source, Volume},
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
type R<T> = std::result::Result<T, String>;
#[derive(Default, Clone, Copy, PartialEq, Debug)]
pub enum Page {
    #[default]
    Home,
    Rename,
    Split,
    Merge,
    Cuts,
    Grid,
    Report,
    History,
    Advanced,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Op {
    Category(usize),
    Flag(i32),
    DeleteSearch(usize),
    RemoveAuthor(usize),
    Heading,
    Back,
    Go(Page),
    Field(&'static str),
    Toggle(&'static str),
    Cycle(&'static str, usize),
    Pick(&'static str, usize),
    Dismiss,
    Number(&'static str),
    Scan,
    Choose(usize),
    Filter,
    All,
    Accept,
    Abort,
    Apply,
    Open(&'static str),
    Action(&'static str),
    Volume(u32),
    Fold(usize),
    Chip(bool, usize),
    Move(usize),
    Side(i32),
    Start(u32),
    Locate(usize),
    Cut(u32),
    Step(i32),
    Browse,
    Save,
    Cancel,
}
use Op::*;
use Page::*;
pub struct Line(pub String, pub String, pub Op);
struct HomeCache {
    key: (u64, u32, u32, usize, (bool, u8, u8, u32)),
    measured: bool,
    rows: Vec<Line>,
    layout: dashboard::Layout,
}
#[derive(Default)]
pub struct Panel {
    pub chip_widths: std::cell::RefCell<std::collections::HashMap<String, f32>>,
    home_rev: std::cell::Cell<u64>,
    home_cache: std::cell::RefCell<Option<HomeCache>>,
    pub s: Box<Settings>,
    pub page: Page,
    pub offset: usize,
    pub pending_login: std::collections::BTreeMap<&'static str, String>,
    pub home_offset: usize,
    pub rename_focus: Option<usize>,
    pub menu: Option<&'static str>,
    pub busy: bool,
    pub note: String,
    pub output: Option<(PathBuf, bool)>,
    pub edit: Option<Op>,
    pub prompt: String,
    pub confirm: String,
    pub job: Option<Job>,
    pub report: Vec<(String, String)>,
    pub rename: RenameReport,
    pub selected: HashSet<usize>,
    pub expanded: HashSet<usize>,
    pub filter: usize,
    pub query: String,
    pub label: String,
    pub side: usize,
    pub list_top: usize,
    pub list_height: usize,
    pub saved_cuts: BTreeMap<u32, String>,
    pub rows: Vec<Source>,
    pub order: Vec<usize>,
    pub name: String,
    pub cuts: BTreeMap<u32, String>,
    pub at: usize,
    pub active_volume: usize,
    pub confirm_start: usize,
    pub epoch: u64,
    pub images: Vec<(usize, Pixels)>,
    pub worker: Option<tokio::task::JoinHandle<()>>,
    pub signature: Vec<u64>,
    pub loaded: bool,
    refresh_tiles: bool,
    pub keep: bool,
    pub full_backup: bool,
    pub history: Vec<String>,
    pub alphabetical: bool,
    pub advanced: crate::search::Filters,
}
const RH: f32 = 36.;
const TYPES: [&str; 5] = ["全部", "识别", "未识别", "跳过", "命名冲突"];
fn flag(v: bool) -> String {
    if v { "开启" } else { "关闭" }.into()
}
fn configured(v: bool) -> String {
    if v { "已设置" } else { "未设置" }.into()
}
pub fn secret(k: &str) -> bool {
    matches!(
        k,
        "cookies" | "ipb_pass_hash" | "ipb_member_id" | "igneous" | "proxy_url"
    )
}
pub fn add_field(k: &str) -> bool {
    matches!(k, "new_authors" | "new_terms" | "new_pattern")
}
pub fn multiline(k: &str) -> bool {
    matches!(
        k,
        "hosts_override" | "new_authors" | "new_terms" | "image_host_allowlist"
    )
}
fn state(e: &naming::RenameEntry) -> usize {
    if e.status != "renamed" {
        3
    } else if e.collision > 0 {
        4
    } else if e.new_name.starts_with('[') {
        1
    } else {
        2
    }
}
impl Panel {
    pub fn store_history(&self, path: &Path) {
        let _ = self.persist_history(path);
    }
    pub fn persist_history(&self, path: &Path) -> bool {
        let file = path.with_file_name("history.bin");
        if self.history.is_empty() {
            return std::fs::remove_file(file).is_ok();
        }
        if let Ok(raw) = serde_json::to_vec(&(&self.history, self.alphabetical)) {
            if let Ok(bytes) = ehviewer_native::dpapi::protect(&raw) {
                let temp = file.with_extension("tmp");
                return std::fs::write(&temp, bytes)
                    .and_then(|_| std::fs::rename(temp, file))
                    .is_ok();
            }
        }
        false
    }
    pub fn recall(&mut self, path: &Path) {
        if let Some((entries, sort)) = std::fs::read(path.with_file_name("history.bin"))
            .ok()
            .and_then(|b| ehviewer_native::dpapi::unprotect(&b).ok())
            .and_then(|raw| serde_json::from_slice::<(Vec<String>, bool)>(&raw).ok())
        {
            self.history = entries;
            self.alphabetical = sort;
        }
    }
    pub fn invalidate_home(&self) {
        self.home_rev.set(self.home_rev.get().wrapping_add(1));
        self.home_cache.borrow_mut().take();
    }
    pub fn with_home_layout<T>(
        &self,
        p: Option<&Painter>,
        w: f32,
        h: f32,
        offset: usize,
        prefs: &viewer::Prefs,
        f: impl FnOnce(&[Line], &dashboard::Layout) -> T,
    ) -> T {
        let key = (
            self.home_rev.get(),
            w.to_bits(),
            h.to_bits(),
            offset,
            (prefs.jp, prefs.direction, prefs.zoom, prefs.scale),
        );
        let mut cache = self.home_cache.borrow_mut();
        let needs_build = match cache.as_ref() {
            Some(c) if c.key == key => p.is_some() && !c.measured,
            _ => true,
        };
        if needs_build {
            let rows = self.page_lines(prefs, Home);
            if let Some(painter) = p {
                let mut widths = self.chip_widths.borrow_mut();
                if widths.len() > rows.len() * 2 {
                    widths.clear();
                }
                for Line(name, _, op) in &rows {
                    if matches!(op, Chip(..)) && !widths.contains_key(name) {
                        widths.insert(
                            name.clone(),
                            painter.measure(name.trim_start_matches("regex:"), 13).ceil() + 44.,
                        );
                    }
                }
            }
            let layout = dashboard::Layout::new(&self.chip_widths.borrow(), &rows, w, h, offset);
            *cache = Some(HomeCache {
                key,
                measured: p.is_some(),
                rows,
                layout,
            });
        }
        let c = cache.as_ref().unwrap();
        f(&c.rows, &c.layout)
    }
    pub fn invalidate(&mut self) {
        self.epoch += 1;
        self.images.clear();
        self.refresh_tiles = true;
        self.loaded = false
    }
    pub fn change(&mut self, page: Page) {
        self.menu = None;
        if self.page == Home {
            self.home_offset = self.offset;
        }
        self.rename_focus = None;
        self.page = page;
        self.offset = if page == Home { self.home_offset } else { 0 };
        self.note.clear();
        self.invalidate()
    }
    pub fn receive(&mut self, result: R<Reply>, prefs: &mut viewer::Prefs) {
        self.busy = false;
        match result {
            Err(e) => {
                self.note = if e.contains('\\') || e.contains("://") || e.contains("dpapi:") {
                    "操作失败，请检查配置或目录权限".into()
                } else {
                    e
                }
            }
            Ok(Reply::Saved(s, msg)) => {
                self.s = s;
                self.invalidate_home();
                self.note = msg;
                if self.note.starts_with("已导入") {
                    prefs.apply_settings(&self.s);
                }
            }
            Ok(Reply::Note(t)) => self.note = t,
            Ok(Reply::Report(rows)) => {
                self.report = rows;
                self.change(Report)
            }
            Ok(Reply::Renames(r)) => {
                self.rename = r;
                self.filter = 0;
                self.selected = self
                    .rename
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.status == "renamed")
                    .map(|(i, _)| i)
                    .collect();
                self.change(Rename)
            }
            Ok(Reply::Sources(merge, rows)) => {
                self.rows = rows;
                self.label = if self.rows.iter().any(|r| r.label == "已完成") {
                    "已完成".into()
                } else {
                    self.rows
                        .first()
                        .map(|r| r.label.clone())
                        .unwrap_or_default()
                };
                self.query.clear();
                self.side = 0;
                self.list_top = 0;
                self.order.clear();
                self.name.clear();
                self.change(if merge { Merge } else { Split });
                if self.rows.is_empty() {
                    self.note = "没有可用的完整画廊".into()
                }
            }
            Ok(Reply::Output(msg, path)) => {
                self.output = Some((path, self.page == Cuts));
                self.change(Home);
                self.rows.clear();
                self.order.clear();
                self.note = msg
            }
            Ok(Reply::Done(msg)) => {
                self.change(Home);
                self.rows.clear();
                self.rename = Default::default();
                self.note = msg
            }
            Ok(Reply::Confirm(p, n, bytes, msg)) => self.ask(msg, Job::Import(p, n, bytes)),
        }
    }
    fn confirm_count(&self) -> Option<usize> {
        match &self.job {
            Some(Job::Split(_, parts, false)) => Some(parts.len()),
            Some(Job::Merge(rows, _, true)) => Some(rows.len()),
            _ => None,
        }
    }
    fn ask(&mut self, msg: String, j: Job) {
        self.confirm_start = 0;
        self.confirm = msg;
        self.job = Some(j)
    }
    pub fn lines(&self, p: &viewer::Prefs) -> Vec<Line> {
        self.page_lines(p, self.page)
    }
    fn page_lines(&self, p: &viewer::Prefs, page: Page) -> Vec<Line> {
        let mut out = vec![];
        let s = &self.s;
        let mut add = |a: &str, b: String, o| out.push(Line(a.into(), b, o));
        macro_rules! group {
            ($a:expr) => {
                add($a, String::new(), Op::Heading)
            };
        }
        macro_rules! item {
            ($a:expr,$b:expr,$c:expr) => {
                add($a, ($b).into(), $c)
            };
        }
        macro_rules! toggle {
            ($a:expr,$b:ident) => {
                item!($a, flag(s.$b), Toggle(stringify!($b)))
            };
        }
        macro_rules! num {
            ($a:expr,$b:ident) => {
                item!($a, s.$b.to_string(), Number(stringify!($b)))
            };
        }
        match page {
            Home => {
                group!("画廊重命名、拆分与合并");
                item!(
                    "扫描目录",
                    if s.rename_scan_dir.is_empty() {
                        "下载目录"
                    } else {
                        "已指定"
                    },
                    Field("rename_scan_dir")
                );
                item!("打开扫描目录", "↗", Open("scan"));
                item!(
                    "收藏作者标签",
                    format!(
                        "{}  {}",
                        s.favorite_authors.len(),
                        if self.expanded.contains(&0) {
                            "⌄"
                        } else {
                            "›"
                        }
                    ),
                    Fold(0)
                );
                if self.expanded.contains(&0) {
                    for name in &s.favorite_authors {
                        item!(name, "×", Chip(true, 0))
                    }
                    item!("添加作者", "逗号或换行分隔", Field("new_authors"));
                }
                let terms = self.terms();
                item!(
                    "过滤标签库",
                    format!(
                        "{}  {}",
                        terms.len(),
                        if self.expanded.contains(&1) {
                            "⌄"
                        } else {
                            "›"
                        }
                    ),
                    Fold(1)
                );
                if self.expanded.contains(&1) {
                    static GROUPS: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
                    let groups = GROUPS.get_or_init(|| {
                        serde_json::from_str(include_str!("../../assets/renameTerms.json")).unwrap()
                    });
                    let active: HashSet<_> = terms.iter().map(String::as_str).collect();
                    let mut known = HashSet::new();
                    for (i, g) in groups.as_array().unwrap().iter().enumerate() {
                        let group = i + 2;
                        let list: Vec<_> = ["terms", "optional"]
                            .iter()
                            .flat_map(|k| g[*k].as_array().into_iter().flatten())
                            .filter_map(Value::as_str)
                            .collect();
                        known.extend(list.iter().copied());
                        let open = self.expanded.contains(&group);
                        item!(
                            g["title"].as_str().unwrap_or(""),
                            format!(
                                "{}  {}",
                                list.iter().filter(|t| active.contains(**t)).count(),
                                if open { "⌄" } else { "›" }
                            ),
                            Fold(group)
                        );
                        if open {
                            for t in list {
                                item!(
                                    t,
                                    if active.contains(t) { "×" } else { "＋" },
                                    Chip(false, 0)
                                )
                            }
                        }
                    }
                    item!(
                        "自定义",
                        if self.expanded.contains(&100) {
                            "⌄"
                        } else {
                            "›"
                        },
                        Fold(100)
                    );
                    if self.expanded.contains(&100) {
                        for t in &terms {
                            if !known.contains(t.as_str()) {
                                item!(t, "×", Chip(false, 0))
                            }
                        }
                    }
                    item!("添加标签", "每行一项", Field("new_terms"));
                    item!("添加正则", "输入正则表达式", Field("new_pattern"));
                    item!("补全默认", "保留自定义标签", Action("complete_defaults"));
                    item!("重置为默认", "恢复", Action("defaults"));
                }
                item!("扫描并预览", "重命名", Scan);
                item!("拆分画廊", "自定义分卷", Action("split"));
                item!("合并画廊", "按选择顺序", Action("merge"));
                toggle!("扫描全部子目录", rename_scan_all);
                group!("下载与重试");
                toggle!("始终下载原图", download_always_original);
                num!("并发线程数（1–10）", download_threads);
                num!("下载间隔（秒）", download_interval_secs);
                num!("单页重试次数", max_retries);
                num!("队列轮流重试次数", queue_retries);
                toggle!("预解析地址（下次下载生效）", download_lookahead);
                toggle!("关闭窗口后在托盘继续运行", close_to_tray);
                group!("下载目录与索引");
                item!(
                    "下载目录",
                    "队列为空时可更换，直接使用所选目录",
                    Field("download_dir")
                );
                item!("打开下载目录", "↗", Open("download"));
                num!("每页下载条数", download_list_page_size);
                toggle!("下载页显示缩略图", download_show_thumb);
                toggle!("建立已下载画廊索引", download_index_enabled);
                toggle!("自动归档已完成的下载", download_archive_completed);
                item!("刷新", "查看", Action("stats"));
                item!("重建下载索引", "扫描", Action("rebuild"));
                item!("清空索引", "保留文件", Action("clear"));

                group!("站点与登录");
                item!(
                    "站点",
                    if s.site == 0 { "E-Hentai" } else { "ExHentai" },
                    Cycle("site", 2)
                );

                for k in ["ipb_member_id", "ipb_pass_hash", "igneous"] {
                    item!(
                        k,
                        if self.pending_login.contains_key(k) {
                            "待保存".into()
                        } else {
                            configured(s.session_cookies.iter().any(|c| c.name == k))
                        },
                        Field(k)
                    )
                }
                item!("保存 Cookie", "", Action("login"));
                item!("验证站点", "检查", Action("verify"));
                item!("导入 Cookie", "粘贴 Cookie 请求头", Field("cookies"));
                item!("退出登录", "清除凭据", Action("logout"));
                group!("网络与代理");
                item!(
                    "代理类型",
                    ["直连", "系统", "HTTP", "SOCKS5"][s.proxy_type.min(3) as usize],
                    Cycle("proxy_type", 4)
                );
                item!(
                    "代理地址",
                    configured(s.proxy_url.is_some()),
                    Field("proxy_url")
                );
                num!("请求超时（秒）", timeout_secs);
                item!("网络诊断", "运行", Action("diag"));
                item!("重新检查连接", "检查", Action("check"));
                toggle!("使用内置站点 IP 表", use_builtin_hosts);
                for (k, t, yes) in [
                    ("doh_url", "DoH 解析器", !s.doh_url.is_empty()),
                    ("custom_host", "自定义 Host", s.custom_host.is_some()),
                    (
                        "hosts_override",
                        "自定义 Hosts",
                        !s.hosts_override.is_empty(),
                    ),
                    (
                        "image_host_allowlist",
                        "图片域名白名单",
                        !s.image_host_allowlist.is_empty(),
                    ),
                ] {
                    item!(t, configured(yes), Field(k))
                }
                group!("浏览与标签");
                item!(
                    "缩略图分辨率",
                    ["默认", "250", "300"][s.thumb_resolution.min(2) as usize],
                    Cycle("thumb_resolution", 3)
                );
                num!("图片缓存（MiB）", image_cache_size_mb);
                item!("清理内存图片缓存", "清理", Action("cache"));
                toggle!("启用标签翻译", tag_translation_enabled);
                item!(
                    "导入标签翻译库",
                    configured(s.tag_translation_file.is_some()),
                    Field("tag_translation_file")
                );
                group!("阅读");
                item!(
                    "翻页方向",
                    ["从左到右", "从右到左", "竖向滚动"][p.direction as usize],
                    Cycle("direction", 3)
                );
                item!(
                    "缩放模式",
                    ["原尺寸", "适配宽", "适配高", "适配屏幕", "固定缩放"][p.zoom as usize],
                    Cycle("zoom", 5)
                );
                item!(
                    "起始位置",
                    if s.reading_start_position == "resume" {
                        "续读"
                    } else {
                        "第一页"
                    },
                    Cycle("start", 2)
                );
                num!("纵向预载页数（0–20）", reading_vertical_preload);
                group!("备份与隐私");
                item!(
                    "完整备份（含敏感数据）",
                    flag(self.full_backup),
                    Toggle("backup_full")
                );
                item!("导出数据", "", Action("export"));
                item!("导入数据", "", Field("import"));
                item!("打开备份目录", "", Open("backup"));
            }
            Rename | Split | Merge | Cuts => {}
            Grid => {}
            Report => {
                for (a, b) in &self.report {
                    item!(a, b, Op::Heading)
                }
            }
            History => {
                let mut items = self.history.iter().enumerate().collect::<Vec<_>>();
                if self.alphabetical {
                    items.sort_by_key(|(_, t)| t.to_lowercase())
                }
                for (i, t) in items {
                    item!(t, "删除", Choose(i))
                }
            }
            Advanced => self.advanced.lines(&mut add),
        }
        for (i, row) in out.iter_mut().enumerate() {
            if let Chip(_, index) = &mut row.2 {
                *index = i
            }
        }
        out
    }
    fn add_terms(&self, extra: Vec<String>) -> Job {
        let mut terms = self.terms();
        for t in extra {
            if !terms.contains(&t) {
                terms.push(t)
            }
        }
        Job::Set("rename_filter_terms", json!(terms))
    }
    fn terms(&self) -> Vec<String> {
        if self.s.rename_filter_terms.is_empty() {
            naming::default_filter_terms()
        } else {
            self.s.rename_filter_terms.clone()
        }
    }
    fn src(&self) -> &Source {
        &self.rows[self.order[0]]
    }
    pub fn limit(h: f32) -> usize {
        ((h - 135.) / RH).floor().max(1.) as usize
    }
    pub fn scroll(&mut self, d: i32, w: f32, h: f32, p: &viewer::Prefs) {
        if self.menu == Some("folders") {
            self.list_top = self.list_top.saturating_add_signed(d as isize).min(
                self.labels()
                    .len()
                    .saturating_sub(((h - 132.) / 34.) as usize),
            );
            return;
        }
        self.menu = None;
        if self.arranged() {
            self.arrange_scroll(d, h);
            return;
        }
        if self.page == History {
            self.offset = self
                .offset
                .saturating_add_signed(d as isize)
                .min(self.history.len().saturating_sub(6));
            return;
        }
        if self.page == Home {
            self.offset = self.with_home_layout(None, w, h, self.offset, p, |_, layout| {
                layout.scroll(self.offset, d)
            });
        } else if self.page == Grid {
            self.at = self
                .at
                .saturating_add_signed(d.signum() as isize * 12)
                .min((self.src().total as usize - 1) / 12 * 12)
        } else {
            self.offset = self
                .offset
                .saturating_add_signed(d as isize)
                .min(self.lines(p).len().saturating_sub(Self::limit(h)))
        }
        if self.page == Grid {
            self.loaded = false
        } else {
            self.invalidate()
        }
    }
    fn note_color(&self) -> u32 {
        if !self.busy
            && [
                "失败",
                "无法",
                "无效",
                "冲突",
                "不能",
                "错误",
                "不合法",
                "不存在",
                "不允许",
                "请",
            ]
            .iter()
            .any(|k| self.note.contains(k))
        {
            DANGER
        } else {
            DIM
        }
    }
    fn primary(&self) -> &str {
        match self.page {
            Rename => "执行重命名",
            Merge => "下一步",
            Cuts => "开始拆分",
            Grid => "应用",
            Advanced => "应用筛选",
            _ => "",
        }
    }
    pub fn hit(&self, w: f32, h: f32, x: f32, y: f32, p: &viewer::Prefs) -> Hit {
        if self.busy {
            return Hit::None;
        }
        if self.page == Grid && self.edit.is_none() {
            return GridBox::new(w, h).hit(x, y, self.at, self.src().total as usize);
        }
        if let Some(Job::Index(_)) = &self.job {
            let x = x - (w - 360.) / 2.;
            let y = y - (h - 176.) / 2.;
            return if !(124.0..158.).contains(&y) {
                Hit::None
            } else if (210.0..272.).contains(&x) {
                Hit::Panel(Abort)
            } else if (280.0..342.).contains(&x) {
                Hit::Panel(Accept)
            } else {
                Hit::None
            };
        }
        let cmd = if self.edit.is_some() || self.job.is_some() {
            let (left, top, height) = self.dialog(w, h);
            if !(top + height - 54. ..top + height - 20.).contains(&y) {
                return Hit::None;
            }
            let x = x - left;
            if self.confirm_count().is_some() && (20.0..176.).contains(&x) {
                return Hit::Panel(if x < 98. {
                    Action("prev_parts")
                } else {
                    Action("next_parts")
                });
            }
            if self.pickable() && (20.0..132.).contains(&x) {
                Browse
            } else if (388.0..486.).contains(&x) {
                if self.edit.is_some() {
                    Cancel
                } else {
                    Abort
                }
            } else if (498.0..600.).contains(&x) {
                if self.edit.is_some() {
                    Save
                } else {
                    Accept
                }
            } else {
                return Hit::None;
            }
        } else if self.arranged() {
            return self.arrange(w, h, None, (x, y), Hit::None);
        } else if y < 65. {
            if self.page == Home
                && self.output.is_some()
                && (w - 162. ..w - 30.).contains(&x)
                && (17. ..51.).contains(&y)
            {
                Open("output")
            } else if self.page != Home && x < 195. {
                Back
            } else {
                return Hit::None;
            }
        } else if self.page == Home {
            if x >= w - 14. && self.menu.is_none() {
                return Hit::Scroll;
            }
            return self.with_home_layout(None, w, h, self.offset, p, |rows, layout| {
                layout.hit_menu(rows, x, y, h, self.menu)
            });
        } else if y > h - 60. {
            if x > w - 173. && !self.primary().is_empty() {
                Apply
            } else if x < 162. {
                Step(-1)
            } else if x < 271. {
                Step(1)
            } else if self.page == Rename && x < 420. {
                Filter
            } else if self.page == Rename && x < 571. {
                All
            } else if self.page == Advanced {
                Action("reset")
            } else {
                return Hit::None;
            }
        } else {
            let i = ((y - 68.) / RH) as usize;
            if i >= Self::limit(h) {
                return Hit::None;
            }
            let lines = self.lines(p);
            let start = self.offset.min(lines.len().saturating_sub(Self::limit(h)));
            lines
                .get(start + i)
                .map(|a| match a.2 {
                    Choose(n) if self.page == History && x > w - 300. => DeleteSearch(n),
                    Action("term" | "author") => Choose(start + i),
                    o => o,
                })
                .unwrap_or(Op::Heading)
        };
        if cmd == Op::Heading {
            Hit::None
        } else {
            Hit::Panel(cmd)
        }
    }
}
impl Panel {
    pub fn inline(
        &self,
        w: f32,
        h: f32,
        prefs: &viewer::Prefs,
        scroll: f32,
    ) -> Option<(f32, f32, f32)> {
        let op = self.edit?;
        let mid = if self.page == Merge {
            (w + 52.) / 2.
        } else {
            w - 18.
        };
        Some(match op {
            Field("from") => (347., 222. - scroll, 90.),
            Field("to") => (460., 222. - scroll, 90.),
            Field("folder_query") => (214., 71., mid - 302.),
            Field("starts") => GridBox::new(w, h).input(),
            Field("name") => (160., h - 57., mid - 166.),
            Start(n) | Volume(n) => {
                let row = self.cuts.keys().position(|k| *k == n)?;
                let skip = self.offset.min(
                    self.cuts
                        .len()
                        .saturating_sub(((h - 385.) / 46.).floor().max(1.) as usize),
                );
                let y = 263. + 46. * row.saturating_sub(skip) as f32;
                if matches!(op, Start(_)) {
                    (135., y, 142.)
                } else {
                    (618., y, w - 660.)
                }
            }
            Field("cookies" | "import") => return None,
            Field(k) if multiline(k) && !add_field(k) => return None,
            Number(_) | Field(_) if self.page == Home => {
                self.with_home_layout(None, w, h, self.offset, prefs, |rows, layout| {
                    layout.field_rect(rows, op)
                })?
            }
            _ => return None,
        })
    }
}
impl Panel {
    pub fn prepare(
        &mut self,
        p: &mut Painter,
        b: &backend::Backend,
        h: f32,
        tab: usize,
        q: &queue::Queue,
        inside: bool,
    ) {
        if inside {
            return;
        }
        let queue = tab == 2 && self.s.download_show_thumb && q.detail.is_none();
        let signature = if queue {
            q.filtered
                .iter()
                .skip(q.window(h).start)
                .take(q.window(h).len())
                .map(|&i| {
                    if q.local {
                        u64::MAX - i as u64
                    } else {
                        q.rows[i].gid
                    }
                })
                .collect()
        } else {
            vec![]
        };
        if matches!(self.page, Split | Merge) && self.list_height != h as usize {
            self.list_height = h as usize;
            self.loaded = false
        }
        if self.signature != signature {
            self.signature = signature;
            self.invalidate()
        }
        if !self.loaded {
            if let Some(t) = self.worker.take() {
                t.abort()
            }
            if std::mem::take(&mut self.refresh_tiles) {
                p.clear_tiles();
            }
            self.loaded = true;
            let mut rows = vec![];
            if tab == 3 {
                match self.page {
                    Grid => {
                        let start = self.at.saturating_sub(12);
                        let end = (self.at + 24).min(self.src().total as usize);
                        p.retain_tiles(|i| (start..end).contains(&i));
                        for i in (self.at..end).chain(start..self.at) {
                            if !p.ready(BitmapKey::Thumb(i)) {
                                rows.push((i, self.src().clone(), (i + 1) as u32))
                            }
                        }
                    }
                    Split | Merge => {
                        let mut seen = HashSet::new();
                        for i in self.sources_window(h).0 {
                            if seen.insert(i) && !p.ready(BitmapKey::Thumb(i)) {
                                rows.push((i, self.rows[i].clone(), 1))
                            }
                        }
                    }
                    _ => {}
                }
            }
            if queue && q.local {
                let paths = q
                    .filtered
                    .iter()
                    .skip(q.window(h).start)
                    .take(q.window(h).len())
                    .map(|&i| q.galleries[i].cover.clone())
                    .collect();
                self.worker = Some(b.local_covers(self.epoch, paths));
            } else {
                let tasks = self
                    .signature
                    .iter()
                    .filter_map(|gid| {
                        q.rows
                            .iter()
                            .find(|r| r.gid == *gid)
                            .map(|r| (*gid, r.thumb.clone()))
                    })
                    .collect::<Vec<_>>();
                if !rows.is_empty() || !tasks.is_empty() {
                    self.worker = Some(b.tiles(self.epoch, rows, tasks))
                }
            }
        }
        for (i, px) in self.images.drain(..) {
            p.install(BitmapKey::Thumb(i), px);
        }
    }
}
#[test]
fn settings_returns_to_previous_position() {
    let mut p = Panel::default();
    p.offset = 315;
    p.change(Split);
    p.offset = 4;
    p.change(Cuts);
    p.change(Grid);
    p.change(Cuts);
    p.change(Home);
    assert_eq!(p.offset, 315);
}
