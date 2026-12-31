use super::*;
use panel::{Line, Op::*};
struct Cell {
    index: usize,
    x: f32,
    y: f32,
    w: f32,
}
#[derive(Default)]
pub struct Layout {
    cells: Vec<Cell>,
    groups: Vec<(usize, f32, f32)>,
    width: f32,
    pub max: usize,
}
impl Layout {
    pub fn new(
        widths: &std::collections::HashMap<String, f32>,
        rows: &[Line],
        w: f32,
        h: f32,
        offset: usize,
    ) -> Self {
        let width = (w - 100.).clamp(280., 760.);
        let mut out = Self {
            width,
            ..Default::default()
        };
        let mut y = 74.;
        let mut i = 0;
        while i < rows.len() {
            let head = i;
            let top = y;
            let downloads = rows[head].0 == "下载与重试" && width >= 650.;
            y += if head == 0 {
                78.
            } else if downloads {
                47.
            } else {
                40.
            };
            i += 1;
            while i < rows.len() && rows[i].2 != Heading {
                if downloads {
                    let col = (i - head - 1) % 3;
                    let cw = (width - 64.) / 3.;
                    out.cells.push(Cell {
                        index: i,
                        x: 92. + col as f32 * (cw + 16.),
                        y: y + if matches!(rows[i].2, Number(_)) {
                            22.
                        } else if col == 0 && i - head > 6 {
                            2.
                        } else {
                            12.
                        },
                        w: cw,
                    });
                    if col == 2 {
                        y += 67.;
                    }
                    i += 1;
                    continue;
                }
                if rows[i].2 == Scan && width >= 460. {
                    y += 10.;
                    for (dx, cw) in [(0., 95.), (105., 56.), (171., 56.), (width - 166., 134.)] {
                        out.cells.push(Cell {
                            index: i,
                            x: 93. + dx,
                            y,
                            w: cw,
                        });
                        i += 1;
                    }
                    y += 41.;
                    continue;
                }
                if matches!(rows[i].2,Field(k) if panel::add_field(k))
                    || rows[i].2 == Toggle("backup_full")
                {
                    out.cells.push(Cell {
                        index: i,
                        x: 92.,
                        y,
                        w: width - 32.,
                    });
                    y += if rows[i].2 == Toggle("backup_full") {
                        86.
                    } else {
                        44.
                    };
                    i += 1;
                    continue;
                }
                if matches!(rows[i].2, Chip(..)) {
                    let mut x = 92.;
                    while i < rows.len() && matches!(rows[i].2, Chip(..)) {
                        let span = widths
                            .get(&rows[i].0)
                            .copied()
                            .unwrap_or(100.)
                            .min(width - 32.);
                        if x + span > 60. + width + 0.1 {
                            x = 92.;
                            y += 32.
                        }
                        out.cells.push(Cell {
                            index: i,
                            x,
                            y,
                            w: span,
                        });
                        x += span + 6.;
                        i += 1;
                    }
                    y += 35.;
                    continue;
                }
                if width >= 590. {
                    let credentials = matches!(rows[i].2, Field("ipb_member_id"));
                    let group = match rows[i].2 {
                        Field("ipb_member_id") | Action("stats" | "export") => 3,
                        Action("login") => 4,
                        _ => 0,
                    };
                    if group > 0 && i + group <= rows.len() {
                        if credentials {
                            y += 24.;
                        }
                        let cw = (width - 32. - 10. * (group - 1) as f32) / group as f32;
                        for col in 0..group {
                            out.cells.push(Cell {
                                index: i + col,
                                x: 92. + col as f32 * (cw + 10.),
                                y,
                                w: cw,
                            });
                        }
                        i += group;
                        y += 46.;
                        continue;
                    }
                }
                let mut count = match rows[i].2 {
                    Cycle("site", _) => 1,
                    Field("rename_scan_dir" | "download_dir") => 2,
                    Scan => 3,
                    Fold(_)
                    | Toggle("rename_scan_all")
                    | Field(
                        "cookies"
                        | "hosts_override"
                        | "image_host_allowlist"
                        | "tag_translation_file",
                    ) => 1,
                    _ => 2,
                };
                if i + 1 >= rows.len()
                    || matches!(
                        rows[i + 1].2,
                        Heading
                            | Scan
                            | Fold(_)
                            | Chip(..)
                            | Field(
                                "cookies"
                                    | "hosts_override"
                                    | "image_host_allowlist"
                                    | "tag_translation_file"
                            )
                    )
                {
                    count = 1
                }
                if width < 590.
                    && count == 2
                    && !matches!(rows[i].2, Field("rename_scan_dir" | "download_dir"))
                {
                    count = 1
                }
                let folder = matches!(rows[i].2, Field("rename_scan_dir" | "download_dir"));
                if rows[i..i + count].iter().any(|r| {
                    matches!(r.2, Number(_) | Cycle(..) | Field(_))
                        && !matches!(r.2, Field("import" | "cookies"))
                }) {
                    y += 24.;
                }
                let space = width - 32.;
                let mut x = 92.;
                for col in 0..count.min(rows.len() - i) {
                    let cw = if folder {
                        if col == 0 {
                            space - 54.
                        } else {
                            44.
                        }
                    } else {
                        (space - 10. * (count - 1) as f32) / count as f32
                    };
                    out.cells.push(Cell {
                        index: i + col,
                        x,
                        y,
                        w: cw,
                    });
                    x += cw + 10.;
                }
                y += match rows[i].2 {
                    Field("rename_scan_dir") => 48.,
                    Fold(0 | 1) => 50.,
                    _ => 42.,
                };
                i += count;
            }
            y += if downloads {
                94.
            } else if rows[head].0 == "下载目录与索引" {
                38.
            } else {
                10.
            };
            out.groups.push((head, top, y - top));
            y += 16.;
        }
        out.max = (y - h).ceil().max(0.) as usize;
        let dy = offset.min(out.max) as f32;
        for c in &mut out.cells {
            c.y -= dy
        }
        for (_, top, _) in &mut out.groups {
            *top -= dy
        }
        out
    }
    pub fn field_rect(&self, rows: &[Line], op: panel::Op) -> Option<(f32, f32, f32)> {
        let c = self.cells.iter().find(|c| rows[c.index].2 == op)?;
        let width = if matches!(op,Field(k) if panel::add_field(k)) {
            c.w - 108.
        } else {
            c.w
        };
        matches!(op, Number(_) | Field(_)).then_some((c.x, c.y, width))
    }
    pub fn drag(&self, offset: usize, h: f32, delta: f32) -> usize {
        let track = h - 64.;
        let length = (track * track / (track + self.max as f32)).max(25.);
        if self.max == 0 {
            return 0;
        }
        (offset as f32 + delta * self.max as f32 / (track - length).max(1.))
            .round()
            .clamp(0., self.max as f32) as usize
    }
    pub fn scroll(&self, offset: usize, d: i32) -> usize {
        offset
            .min(self.max)
            .saturating_add_signed(d as isize * 36)
            .min(self.max)
    }
    pub fn hit(&self, rows: &[Line], x: f32, y: f32) -> Hit {
        if y < 64. {
            return Hit::None;
        }
        self.cells
            .iter()
            .find(|c| {
                x >= c.x
                    && x < c.x + c.w
                    && y >= c.y
                    && y < c.y
                        + match rows[c.index].2 {
                            Chip(..) => 26.,
                            Fold(_) => 40.,
                            _ => 34.,
                        }
            })
            .map_or(Hit::None, |c| {
                Hit::Panel(match rows[c.index].2 {
                    Chip(true, i) if x >= c.x + c.w - 30. => RemoveAuthor(i),
                    op => op,
                })
            })
    }
    fn menu(
        &self,
        rows: &[Line],
        h: f32,
        menu: Option<&str>,
    ) -> Option<(&'static str, f32, f32, &'static [&'static str])> {
        let key = menu?;
        let c = self
            .cells
            .iter()
            .find(|c| matches!(rows[c.index].2,Cycle(k,_) if k==key))?;
        let Cycle(k, _) = rows[c.index].2 else {
            return None;
        };
        let options: &[&str] = match k {
            "site" => &["E-Hentai", "ExHentai"],
            "proxy_type" => &["直连", "系统", "HTTP", "SOCKS5"],
            "thumb_resolution" => &["默认", "250", "300"],
            "direction" => &["从左到右", "从右到左", "竖向滚动"],
            "zoom" => &["原尺寸", "适配宽", "适配高", "适配屏幕", "固定缩放"],
            "start" => &["续读", "第一页"],
            _ => return None,
        };
        let height = options.len() as f32 * 34. + 4.;
        let y = if c.y + 38. + height < h {
            c.y + 38.
        } else {
            c.y - height - 4.
        };
        Some((k, c.x + c.w - 180., y.max(64.), options))
    }
    pub fn hit_menu(&self, rows: &[Line], x: f32, y: f32, h: f32, menu: Option<&str>) -> Hit {
        if let Some((key, left, top, options)) = self.menu(rows, h, menu) {
            if x >= left
                && x < left + 180.
                && y >= top + 2.
                && y < top + 2. + 34. * options.len() as f32
            {
                return Hit::Panel(Pick(key, ((y - top - 2.) / 34.) as usize));
            }
            return Hit::Panel(Dismiss);
        }
        self.hit(rows, x, y)
    }
    pub fn draw(
        &self,
        p: &Painter,
        rows: &[Line],
        hover: Hit,
        w: f32,
        h: f32,
        offset: usize,
        menu: Option<&str>,
    ) {
        p.clip(64., w, h);
        for &(i, y, height) in &self.groups {
            if y + height <= 64. || y >= h {
                continue;
            }
            p.block(76., y, self.width, height, 10., PANEL, BORDER);
            p.txt(
                92.,
                y + 9.,
                self.width - 32.,
                34.,
                &rows[i].0,
                15,
                TEXT,
                false,
            );
            if rows[i].0 == "下载与重试" && self.width >= 650. {
                p.txt(
                    93.,
                    y + height - 48.,
                    self.width - 34.,
                    24.,
                    "连续 5 页失败后跳过本轮。重试次数填 0 可关闭重试。",
                    13,
                    DIM,
                    false,
                );
            }
            if rows[i].0 == "下载目录与索引" {
                p.txt(
                    93.,
                    y + height - 36.,
                    self.width - 34.,
                    25.,
                    "直接使用所选目录。队列非空时不能更换目录。",
                    13,
                    DIM,
                    false,
                );
            }
            if i == 0 {
                p.txt(
                    93.,
                    y + 42.,
                    self.width - 34.,
                    25.,
                    if rows
                        .iter()
                        .any(|r| r.2 == Toggle("rename_scan_all") && r.1 == "开启")
                    {
                        "扫描指定目录下的全部子目录。"
                    } else {
                        "仅扫描带画廊标记的原名文件夹。改名后移除下载记录，保留图片。"
                    },
                    13,
                    DIM,
                    false,
                );
            }
        }
        for c in &self.cells {
            let (x, y, width) = (c.x, c.y, c.w);
            if y + 34. < 64. || y - 24. >= h {
                continue;
            }
            let Line(name, value, op) = &rows[c.index];
            let hot = hover == Hit::Panel(*op);
            let fill = if hot { HOVER } else { PANEL };
            match op {
                Field(k) if panel::add_field(k) => {
                    p.block(
                        x,
                        y,
                        width - 108.,
                        34.,
                        6.,
                        BG,
                        if hot { DIM } else { BORDER },
                    );
                    p.txt(x + 10., y, width - 128., 34., value, 13, DIM, false);
                    p.block(
                        x + width - 98.,
                        y,
                        98.,
                        34.,
                        6.,
                        if hot { HOVER } else { BG },
                        BORDER,
                    );
                    p.txt(x + width - 98., y, 98., 34., name, 13, TEXT, true);
                }
                Toggle(_) => {
                    let on = value == "开启";
                    p.block(x, y, width, 34., 6., fill, 0);
                    p.txt(x + 7., y, width - 32., 34., name, 13, TEXT, false);
                    p.checkbox(x + width - 21., y + 10., on);
                    if *op == Toggle("backup_full") {
                        let notes = if on {
                            ["Windows DPAPI 加密（.ehb），含登录凭据、代理、收藏作者和过滤标签库。","包含下载队列、阅读进度、已下载索引和逐页方向，不含图片和搜索历史。"]
                        } else {
                            [
                                "仅导出常规偏好（JSON）。",
                                "不含 Cookie、代理、本机路径、收藏作者和历史记录。",
                            ]
                        };
                        for (i, t) in notes.iter().enumerate() {
                            p.txt(
                                x + 7.,
                                y + 34. + 21. * i as f32,
                                width - 14.,
                                21.,
                                t,
                                13,
                                DIM,
                                false,
                            )
                        }
                    }
                }
                Open("backup") => {
                    p.block(x, y, width, 34., 6., if hot { HOVER } else { BG }, BORDER);
                    p.txt(x, y, width, 34., name, 14, TEXT, true);
                }
                Field("rename_scan_dir" | "download_dir") => {
                    p.txt(x, y - 23., width, 22., name, 13, DIM, false);
                    p.block(x, y, width + 54., 34., 6., BG, BORDER);
                    p.txt(
                        x + 10.,
                        y,
                        width - 16.,
                        34.,
                        if value == "下载目录" {
                            "留空使用下载目录"
                        } else {
                            value
                        },
                        13,
                        DIM,
                        false,
                    );
                }
                Open("scan" | "download") => {
                    if hot {
                        p.block(x + 3., y + 3., 36., 32., 6., HOVER, 0);
                    }
                    p.block(x + 14., y + 13., 7., 6., 1., TEXT, 0);
                    p.block(x + 14., y + 16., 16., 10., 1., BG, TEXT);
                    p.line(x + 14., y + 25., x + 17., y + 19., TEXT, 1.);
                    p.line(x + 17., y + 19., x + 31., y + 19., TEXT, 1.);
                }
                Open(_) => {
                    p.block(x, y, width, 34., 6., BG, BORDER);
                    p.block(x + 11., y + 9., 10., 6., 2., DIM, 0);
                    p.block(x + 11., y + 12., 22., 14., 2., DIM, 0);
                    p.block(x + 12., y + 13., 20., 12., 1., fill, 0);
                }
                Scan
                | Action(
                    "login" | "split" | "merge" | "diag" | "verify" | "logout" | "rebuild"
                    | "clear" | "export" | "check" | "cache" | "stats",
                )
                | Field("import" | "cookies") => {
                    let label = match op {
                        Action("split") => "拆分",
                        Action("merge") => "合并",
                        _ => name,
                    };
                    p.draw_button(
                        x,
                        y,
                        width,
                        label,
                        hot,
                        ButtonStyle::Settings {
                            primary: *op == Scan,
                        },
                    );
                }
                Chip(..) => {
                    if y >= 64. {
                        p.copy_zone(x, y, width, 26., name);
                    }
                    p.block(x, y, width, 26., 13., if hot { HOVER } else { BG }, BORDER);
                    p.txt(
                        x + 12.,
                        y,
                        width - 42.,
                        26.,
                        name.trim_start_matches("regex:"),
                        13,
                        if value == "＋" { DIM } else { TEXT },
                        false,
                    );
                    p.txt(
                        x + width - 30.,
                        y,
                        24.,
                        26.,
                        value,
                        14,
                        if (hot && matches!(op, Chip(false, _)) && value == "×")
                            || hover == Hit::Panel(RemoveAuthor(c.index))
                        {
                            DANGER
                        } else {
                            DIM
                        },
                        true,
                    )
                }
                Action("defaults" | "complete_defaults") => {
                    p.block(x, y, width, 34., 6., if hot { HOVER } else { BG }, BORDER);
                    p.txt(x, y, width, 34., name, 14, TEXT, true)
                }
                Fold(_) => {
                    if hot {
                        p.block(x, y, width, 40., 6., HOVER, 0);
                    }
                    p.line(x, y + 39., x + width, y + 39., BORDER, 1.);
                    p.txt(x + 12., y, width - 50., 40., name, 13, TEXT, false);
                    p.txt(
                        x + width - 35.,
                        y,
                        32.,
                        40.,
                        if value.contains("⌄") { "▾" } else { "▸" },
                        13,
                        DIM,
                        true,
                    );
                }
                _ => {
                    p.txt(x, y - 23., width, 22., name, 13, DIM, false);
                    p.block(x, y, width, 34., 6., BG, if hot { DIM } else { BORDER });
                    p.txt(x + 10., y, width - 20., 34., value, 13, TEXT, false);
                }
            }
        }
        if let Some((key, x, y, options)) = self.menu(rows, h, menu) {
            p.block(
                x,
                y,
                180.,
                options.len() as f32 * 34. + 4.,
                6.,
                PANEL,
                BORDER,
            );
            for (i, t) in options.iter().enumerate() {
                let top = y + 2. + i as f32 * 34.;
                if hover == Hit::Panel(Pick(key, i)) {
                    p.block(x + 2., top, 176., 34., 4., HOVER, 0)
                }
                p.txt(x + 12., top, 154., 34., t, 14, TEXT, false);
            }
        }
        p.unclip();
        if self.max > 0 {
            let track = h - 64.;
            let len = (track * track / (track + self.max as f32)).max(25.);
            p.draw_scrollbar(
                w - 11.,
                64. + (track - len) * offset.min(self.max) as f32 / self.max as f32,
                len,
                false,
            )
        }
    }
}
#[test]
fn settings_layout() {
    let rows = panel::Panel::default().lines(&Default::default());
    for w in [600., 800., 1000., 1440.] {
        let l = Layout::new(&Default::default(), &rows, w, 720., 0);
        assert_eq!(l.cells.len() + l.groups.len(), rows.len());
        for c in &l.cells {
            assert!(c.x + c.w <= w);
            assert_eq!(
                l.hit(&rows, c.x + 4., c.y + 10.),
                Hit::Panel(rows[c.index].2)
            );
        }
        let end = Layout::new(&Default::default(), &rows, w, 720., usize::MAX);
        assert!(end.cells.last().unwrap().y + 34. <= 720.);
    }
}

#[test]
fn expanded_settings_keep_entries_and_actions_separate() {
    let mut p = panel::Panel::default();
    p.s.favorite_authors = vec!["One Author".into()];
    p.expanded.extend([0, 1, 2, 100]);
    let rows = p.lines(&Default::default());
    let l = Layout::new(&Default::default(), &rows, 940., 720., 0);
    let cell = |op| l.cells.iter().find(|c| rows[c.index].2 == op).unwrap();
    let scan = cell(Scan);
    assert_eq!(scan.y, cell(Action("split")).y);
    assert_eq!(scan.y, cell(Action("merge")).y);
    assert_eq!(scan.y, cell(Toggle("rename_scan_all")).y);
    assert!(scan.y >= cell(Action("defaults")).y + 44.);
    for k in ["new_authors", "new_terms", "new_pattern"] {
        p.edit = Some(Field(k));
        let (_, _, w) = p.inline(940., 720., &Default::default(), 0.).unwrap();
        assert_eq!(w, cell(Field(k)).w - 108.);
    }
    let chip = l
        .cells
        .iter()
        .find(|c| matches!(rows[c.index].2, Chip(true, _)))
        .unwrap();
    assert_eq!(
        l.hit(&rows, chip.x + 8., chip.y + 10.),
        Hit::Panel(Chip(true, chip.index))
    );
    assert_eq!(
        l.hit(&rows, chip.x + chip.w - 12., chip.y + 10.),
        Hit::Panel(RemoveAuthor(chip.index))
    );
    assert_eq!(cell(Action("export")).y, cell(Open("backup")).y);
    assert_eq!(cell(Action("export")).y, cell(Field("import")).y);
}
