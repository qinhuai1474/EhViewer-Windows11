use super::*;
use viewer::{title, Act::*};
struct Layout {
    toggle: f32,
    columns: usize,
    actions: f32,
}
impl Layout {
    fn new(w: f32, rows: usize, count: usize) -> Self {
        let toggle = 68. + 27. * rows.max(1) as f32 + 6.;
        let columns = (((w - 342.) / 228.).floor() as usize).max(1);
        let actions = toggle + 42. + count.div_ceil(columns) as f32 * 25. + 10.;
        Self {
            toggle,
            columns,
            actions,
        }
    }
}
struct PreviewGrid {
    cols: usize,
    cw: f32,
    ch: f32,
}
impl PreviewGrid {
    fn new(w: f32, _h: f32) -> Self {
        let cols = (((w - 88.) / 132.).floor() as usize).clamp(4, 12);

        let cw = (w - 88.) / cols as f32;
        let ch = (cw - 12.) * 4. / 3. + 12.;
        Self { cols, cw, ch }
    }
    fn cell(&self, k: usize) -> (f32, f32) {
        (
            76. + (k % self.cols) as f32 * self.cw,
            106. + (k / self.cols) as f32 * self.ch,
        )
    }
    fn index(&self, x: f32, y: f32, count: usize) -> Option<usize> {
        (0..count).find(|&k| {
            let (l, t) = self.cell(k);
            (l..l + self.cw - 12.).contains(&x) && (t..t + self.ch - 10.).contains(&y)
        })
    }
}
impl View {
    fn detail_layout(&self) -> Layout {
        let g = &self.session.book.as_ref().unwrap().g;
        Layout::new(
            self.w,
            self.title_rows.get(),
            8 + usize::from(!g.artist.is_empty()) + usize::from(!g.circle.is_empty()),
        )
    }
    pub fn detail_hit(&self, x: f32, y: f32) -> Hit {
        let b = self.session.book.as_ref().unwrap();
        let act = if let Some(start) = b.previews {
            if (14.0..48.).contains(&y) && (76.0..196.).contains(&x) {
                Return
            } else if (self.h - 48. ..self.h - 14.).contains(&y) {
                if (76.0..110.).contains(&x) && start > 0 {
                    Turn(-1000000)
                } else if (116.0..150.).contains(&x) && start > 0 {
                    Turn(-1)
                } else if (self.w - 185. ..self.w - 25.).contains(&x) {
                    Page(start)
                } else if (290.0..324.).contains(&x) && start + b.per < self.total {
                    Turn(1)
                } else if (330.0..364.).contains(&x) && start + b.per < self.total {
                    Turn(1000000)
                } else if (430.0..530.).contains(&x)
                    && !b.wait
                    && b.tiles.len() < (self.total - start).min(b.per)
                {
                    Retry
                } else {
                    return Hit::None;
                }
            } else {
                if y < 106. || y >= self.h - 59. {
                    return Hit::None;
                }
                let Some(k) = PreviewGrid::new(self.w, self.h).index(x, y + b.preview_y, b.per)
                else {
                    return Hit::None;
                };
                let i = start + k;
                if i >= self.total {
                    return Hit::None;
                }
                Page(i)
            }
        } else {
            let y = y + b.offset;
            if (16.0..51.).contains(&y) && x < 176. {
                Return
            } else if b.meta.is_none() {
                if (16.0..51.).contains(&y) && x < 360. && b.src.path.is_some() {
                    Read
                } else if b.error.is_some() && (16.0..51.).contains(&y) && x > 365. && x < 475. {
                    Retry
                } else {
                    return Hit::None;
                }
            } else {
                let l = self.detail_layout();
                if (68.0..l.toggle).contains(&y) && (336.0..self.w - 24.).contains(&x) {
                    TitleText
                } else if (l.toggle..l.toggle + 32.).contains(&y) && (336.0..465.).contains(&x) {
                    Title
                } else if (l.actions..l.actions + 34.).contains(&y) {
                    match x as i32 {
                        336..=422 => Read,
                        432..=531 => Previews,
                        541..=601 => Download,
                        _ => return Hit::None,
                    }
                } else {
                    return Hit::None;
                }
            }
        };
        Hit::Scene(act)
    }
    pub fn detail_title(&self) -> Option<&str> {
        if self.reader.is_some() {
            return None;
        }
        let b = self.session.book.as_ref()?;
        if b.previews.is_some() {
            return None;
        }
        let t = title(&b.g.title, b.g.title_jpn.as_deref(), self.prefs.jp);
        (!t.is_empty()).then_some(t)
    }
    pub fn detail_copy_text(&self) -> Option<String> {
        let full = self.detail_title()?;
        if let Some((a, b)) = self.session.title_sel {
            if a != b {
                let utf: Vec<u16> = full.encode_utf16().collect();
                let lo = a.min(b).min(utf.len());
                let hi = a.max(b).min(utf.len());
                if lo < hi {
                    return Some(String::from_utf16_lossy(&utf[lo..hi]));
                }
            }
        }
        Some(full.to_owned())
    }
    pub fn detail(&self, p: &mut Painter) {
        let b = self.session.book.as_ref().unwrap();
        let w = self.w;
        let h = self.h;
        let g = &b.g;
        let hot = |a| self.hover == Hit::Scene(a);
        let name = title(&g.title, g.title_jpn.as_deref(), self.prefs.jp);
        if let Some(start) = b.previews {
            p.button(76., 14., 120., "← 返回详情", hot(Return), false);
            p.txt(214., 14., w - 248., 34., name, 14, DIM, false);
            p.txt(76., 58., w - 100., 31., "缩略图", 22, TEXT, false);
            let grid = PreviewGrid::new(w, h);
            let (cw, ch) = (grid.cw, grid.ch);
            let extent = ((self.total - start).min(b.per).div_ceil(grid.cols) as f32 * ch + 165.
                - h)
                .max(0.);
            b.preview_max.set(extent);
            p.clip(106., w, h - 59.);
            for k in 0..b.per {
                let i = start + k;
                if i >= self.total {
                    break;
                }
                let (x, y) = grid.cell(k);
                let y = y - b.preview_y.min(extent);
                if y + ch < 106. || y >= h - 59. {
                    continue;
                }
                p.block(
                    x,
                    y,
                    cw - 12.,
                    ch - 10.,
                    8.,
                    PANEL,
                    if hot(Page(i)) { BLUE } else { BORDER },
                );
                if let Some(&(key, crop)) = b.tiles.get(&i) {
                    p.fitted(
                        BitmapKey::Page(key),
                        x + 1.,
                        y + 1.,
                        cw - 14.,
                        ch - 12.,
                        crop,
                        false,
                    );
                    p.rounded_mask(x + 1., y + 1., cw - 14., ch - 12., PANEL);
                } else if !b.wait {
                    p.txt(x, y, cw - 12., ch - 32., "暂无缩略图", 13, DIM, true)
                }
                p.overlay(x + cw - 61., y + ch - 33., 45., 19., 4., INSET, 0.78);
                p.txt(
                    x + cw - 61.,
                    y + ch - 33.,
                    45.,
                    19.,
                    &(i + 1).to_string(),
                    11,
                    TEXT,
                    true,
                )
            }
            p.unclip();
            if extent > 0. {
                let visible = h - 165.;
                let ratio = visible / (visible + extent);
                p.draw_scrollbar(
                    w - 11.,
                    106. + b.preview_y.min(extent) * ratio,
                    visible * ratio,
                    false,
                );
            }
            let y = h - 48.;
            for (x, t, d) in [
                (76., "«", -1000000),
                (116., "‹", -1),
                (290., "›", 1),
                (330., "»", 1000000),
            ] {
                p.button(x, y, 34., t, hot(Turn(d)), false);
            }
            p.txt(
                150.,
                y,
                140.,
                34.,
                &format!(
                    "第 {} / {} 页",
                    start / b.per + 1,
                    self.total.div_ceil(b.per)
                ),
                13,
                TEXT,
                true,
            );
            if !b.wait && b.tiles.len() < (self.total - start).min(b.per) {
                p.button(430., y, 100., "重试", hot(Retry), false)
            }
            p.button(w - 185., y, 160., "从此页开始阅读", hot(Page(start)), true);
            return;
        }
        let y = -b.offset;
        p.button(76., 16. + y, 96., "← 返回", hot(Return), false);
        let Some(d) = &b.meta else {
            if b.src.path.is_some() {
                p.button(184., 16., 174., "阅读已下载内容", hot(Read), true)
            }
            if b.error.is_some() {
                p.button(370., 16., 100., "重试", hot(Retry), false)
            }
            p.block(76., 68., 240., 320., 8., PANEL, BORDER);
            for (i, width) in [0.95, 0.65, 0.36, 0.5, 0.7].iter().enumerate() {
                p.block(
                    336.,
                    76. + i as f32 * 46.,
                    (w - 348.) * width,
                    20.,
                    6.,
                    PANEL,
                    0,
                )
            }
            p.txt(
                76.,
                389.,
                w - 100.,
                32.,
                b.error.unwrap_or("正在获取画廊详情…"),
                14,
                DIM,
                false,
            );
            return;
        };
        p.block(76., 68. + y, 240., 320., 8., PANEL, BORDER);
        if let Some(cover) = &b.cover {
            p.picture(
                BitmapKey::Detail,
                77.,
                69. + y,
                238.,
                318.,
                Some(cover),
                true,
            )
        } else if let Some(i) = b
            .index
            .or_else(|| self.q.demo.then_some(g.gid.saturating_sub(10001) as usize))
        {
            if self.q.demo || self.list.covers.contains_key(&i) {
                p.picture(
                    BitmapKey::Cover(i),
                    77.,
                    69. + y,
                    238.,
                    318.,
                    self.list.covers.get(&i),
                    true,
                )
            }
        }
        let rows = p.draw_selectable_lines(
            336.,
            68. + y,
            w - 360.,
            27.,
            name,
            20,
            TEXT,
            self.session.title_sel,
        );
        self.title_rows.set(rows);
        let layout = self.detail_layout();
        let copy_text = self.detail_copy_text().unwrap_or_else(|| name.to_owned());
        p.copy_zone(336., 68. + y, w - 360., layout.toggle - 68., &copy_text);
        let ty = layout.toggle + y;
        if hot(Title) {
            p.block(336., ty, 129., 32., 6., HOVER, 0);
        }
        p.checkbox(345., ty + 9., self.prefs.jp);
        p.txt(366., ty, 99., 32., "显示日文标题", 13, DIM, false);
        let rating = if d.rating < 0. {
            "未评分".into()
        } else {
            format!("{:.2}（{} 票）", d.rating, d.rating_count)
        };
        let pages = g.pages.to_string();
        let fav = d.favorite_count.to_string();
        let col = (w - 342.) / layout.columns as f32;
        let fields = [
            ("分类", &g.category),
            ("作者", &g.artist),
            ("社团", &g.circle),
            ("上传者", &d.uploader),
            ("发布时间", &d.posted),
            ("语言", &d.language),
            ("大小", &d.size),
            ("页数", &pages),
            ("评分", &rating),
            ("收藏", &fav),
        ];
        for (k, (key, t)) in fields
            .into_iter()
            .filter(|(k, v)| !matches!(*k, "作者" | "社团") || !v.is_empty())
            .enumerate()
        {
            let x = 336. + (k % layout.columns) as f32 * col;
            let yy = ty + 42. + (k / layout.columns) as f32 * 25.;
            let label = (key.chars().count() + 1) as f32 * 14.;
            p.txt(x, yy, label, 21., &format!("{key}："), 14, DIM, false);
            p.txt(x + label, yy, col - label - 18., 21., t, 14, TEXT, false);
        }
        let ay = y + layout.actions;
        p.button(336., ay, 86., "开始阅读", hot(Read), true);
        p.button(432., ay, 99., "预览缩略图", hot(Previews), false);
        p.button(541., ay, 60., "下载", hot(Download), false);
        p.txt(
            336.,
            ay + 35.,
            w - 360.,
            24.,
            &self.q.notice,
            13,
            DIM,
            false,
        );
        let mut yy = (y + 388.).max(ay + 59.) + 22.;
        p.txt(76., yy, 150., 24., "标签", 16, TEXT, false);
        p.line(76., yy + 28., w - 24., yy + 28., BORDER, 1.);
        yy += 37.;
        if d.comments.is_empty() {
            p.txt(76., yy, 200., 30., "无评论", 14, DIM, false);
            yy += 30.;
        };
        if d.tags.is_empty() {
            p.txt(76., yy, 170., 28., "无标签", 14, DIM, false);
            yy += 32.
        }
        for group in &d.tags {
            p.txt(76., yy, 76., 26., &group.name, 13, DIM, false);
            let mut x = 158.;
            for tag in &group.tags {
                let width = (p.measure(tag, 13) + 20.).min(w - 190.);
                if x + width > w - 26. {
                    yy += 33.;
                    x = 158.
                }
                if yy >= -28. && yy < h {
                    p.copy_zone(x, yy, width, 26., tag);
                    p.block(x, yy, width, 26., 12., PANEL, BORDER);
                    p.txt(x, yy, width, 26., tag, 13, TEXT, true)
                }
                x += width + 7.
            }
            yy += 32.
        }
        {
            yy += 12.;
            p.txt(76., yy, 200., 24., "评论", 16, TEXT, false);
            p.line(76., yy + 28., w - 24., yy + 28., BORDER, 1.);
            yy += 37.;
            if d.comments.is_empty() {
                p.txt(76., yy, 200., 30., "无评论", 14, DIM, false);
                yy += 30.;
            }
        }
        for c in &d.comments {
            let body = p.wrap(&c.comment, w - 126., 14);
            let height = 48. + body.len() as f32 * 22.;
            if yy + height >= 0. && yy < h {
                p.copy_zone(76., yy, w - 100., height, &c.comment);
                p.block(76., yy, w - 100., height, 8., PANEL, BORDER);
                let username = (p.measure(&c.user, 113) + 8.).min((w - 126.) * 0.5);
                p.txt(89., yy + 10., username, 21., &c.user, 113, TEXT, false);
                p.txt(
                    89. + username,
                    yy + 10.,
                    w - 126. - username,
                    21.,
                    &format!("{} · {} 分", c.time, c.score),
                    14,
                    DIM,
                    false,
                );
                for (k, t) in body.iter().enumerate() {
                    let top = yy + 37. + 22. * k as f32;
                    if top >= -22. && top < h {
                        p.txt(89., top, w - 126., 22., t, 14, TEXT, false);
                    }
                }
            }
            yy += height + 8.;
        }
        let extent = (yy - y + 18. - h).max(0.);
        b.extent.set(extent);
        if extent > 0. {
            let len = h * h / (extent + h);
            p.draw_scrollbar(w - 11., (h - len) * b.offset / extent, len, false)
        }
    }
}

#[test]
fn metadata_flows_below_title() {
    let short = Layout::new(1000., 1, 10);
    let long = Layout::new(1000., 3, 10);
    assert_eq!(short.columns, 2);
    assert!(long.actions > short.actions);
    assert_eq!(long.actions - short.actions, long.toggle - short.toggle);
    assert_eq!(short.actions - Layout::new(1000., 1, 8).actions, 25.);
    assert_eq!(Layout::new(1280., 1, 10).columns, 4);
}

#[test]
fn preview_gaps_are_inert() {
    for w in [860., 1000., 1280., 1920.] {
        let g = PreviewGrid::new(w, 720.);
        for k in 0..12 {
            let (x, y) = g.cell(k);
            assert_eq!(g.index(x + 10., y + 10., 20), Some(k));
            assert_eq!(g.index(x + g.cw - 5., y + 10., 20), None);
            assert!(g.ch > 12.);
        }
    }
}
