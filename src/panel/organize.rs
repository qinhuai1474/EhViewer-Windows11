use super::*;
struct Surface<'a> {
    paint: Option<&'a Painter>,
    point: (f32, f32),
    hover: Hit,
    hit: Hit,
}
impl Surface<'_> {
    fn rect(&self, x: f32, y: f32, w: f32, h: f32, bg: u32, edge: u32) {
        if let Some(p) = self.paint {
            p.block(x, y, w, h, 7., bg, edge)
        }
    }
    fn label(&self, x: f32, y: f32, w: f32, h: f32, t: &str, size: u32, color: u32) {
        if let Some(p) = self.paint {
            p.txt(x, y, w, h, t, size, color, false)
        }
    }
    fn area(&mut self, x: f32, y: f32, w: f32, h: f32, op: Op) {
        if self.point.0 >= x && self.point.0 < x + w && self.point.1 >= y && self.point.1 < y + h {
            self.hit = Hit::Panel(op)
        }
    }
    fn btn(&mut self, x: f32, y: f32, w: f32, t: &str, op: Op, on: bool) {
        self.area(x, y, w, 34., op);
        if let Some(p) = self.paint {
            let hot = self.hover == Hit::Panel(op);
            match op {
                Field(_) | Start(_) | Volume(_) => {
                    p.block(x, y, w, 34., 6., BG, BORDER);
                    p.txt(x + 9., y, w - 18., 34., t, 13, TEXT, false);
                }
                Pick(_, _) | Go(Grid) | Cut(_) => {
                    if hot {
                        p.block(x, y, w, 34., 5., HOVER, 0);
                    }
                    p.txt(
                        x,
                        y,
                        w,
                        34.,
                        t,
                        13,
                        if matches!(op, Cut(_)) && hot {
                            DANGER
                        } else {
                            TEXT
                        },
                        true,
                    );
                }
                _ => p.button(x, y, w, t, hot, on),
            }
        }
    }
    fn cover(&self, i: usize, x: f32, y: f32) {
        self.rect(x, y, 60., 80., BG, 0);
        if let Some(p) = self.paint {
            p.fitted(BitmapKey::Thumb(i), x, y, 60., 80., None, true)
        }
    }
    fn line(&self, x: f32, y: f32, end: f32, color: u32) {
        if let Some(p) = self.paint {
            p.line(x, y, end, y, color, 1.)
        }
    }
    fn bar(&self, x: f32, y: f32, height: f32, n: usize, count: usize, skip: usize) {
        if n > count {
            let unit = height / n as f32;
            let thumb = (unit * count as f32).max(16.);
            if let Some(p) = self.paint {
                p.draw_scrollbar(
                    x,
                    y + (height - thumb) * skip.min(n - count) as f32 / (n - count) as f32,
                    thumb,
                    false,
                )
            }
        }
    }
}
fn cap(h: f32, top: f32, rh: f32) -> usize {
    ((h - 76. - top) / rh).floor().max(1.) as usize
}
impl Panel {
    pub fn rename_key(&mut self, key: VIRTUAL_KEY, h: f32) -> Option<Op> {
        let mut available = self
            .rename
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| self.filter == 0 || state(e) == self.filter)
            .enumerate()
            .filter(|(_, (_, e))| e.status == "renamed")
            .map(|(row, (i, _))| (row, i))
            .peekable();
        let first = *available.peek()?;
        let n = cap((h - 48.).min(600.), 100., 46.);
        let mut last = None;
        let mut current = None;
        let mut next = None;
        let mut start = None;
        for (row, i) in available {
            if start.is_none() && row >= self.offset {
                start = Some((row, i));
            }
            if Some(i) == self.rename_focus {
                current = Some((row, i));
            } else if current.is_some() {
                next = Some((row, i));
                break;
            } else {
                last = Some((row, i));
            }
        }
        if matches!(key, VK_RETURN | VK_SPACE) {
            return current
                .filter(|(row, _)| (*row >= self.offset) && (*row < self.offset + n))
                .map(|(_, i)| Choose(i));
        }
        let (row, i) = if current.is_none() {
            start.unwrap_or(first)
        } else if key == VK_UP {
            last.or(current)?
        } else {
            next.or(current)?
        };
        self.offset = self.offset.clamp((row + 1).saturating_sub(n), row);
        self.rename_focus = Some(i);
        None
    }
    pub(super) fn arranged(&self) -> bool {
        matches!(self.page, Rename | Split | Merge | Cuts)
    }
    pub(super) fn filtered_sources(&self) -> Vec<usize> {
        let query = self.query.trim().to_lowercase();
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.label == self.label
                    && (query.is_empty() || r.folder.to_lowercase().contains(&query))
            })
            .map(|(i, _)| i)
            .collect()
    }
    pub(super) fn labels(&self) -> Vec<&str> {
        let mut labels: Vec<_> = self.rows.iter().map(|r| r.label.as_str()).collect();
        labels.sort();
        labels.dedup();
        labels
    }
    pub(super) fn sources_window(&self, h: f32) -> (Vec<usize>, usize) {
        let count = cap(h, 118., 94.);
        let shown = self.filtered_sources();
        let start = self.offset.min(shown.len().saturating_sub(count));
        let mut ids: Vec<_> = shown.into_iter().skip(start).take(count).collect();
        let n = ids.len();
        if self.page == Merge {
            ids.extend(
                self.order
                    .iter()
                    .copied()
                    .skip(self.side.min(self.order.len().saturating_sub(count)))
                    .take(count),
            )
        }
        (ids, n)
    }
    pub(super) fn arrange_scroll(&mut self, d: i32, h: f32) {
        let (len, count) = match self.page {
            Rename => (
                self.rename
                    .entries
                    .iter()
                    .filter(|e| self.filter == 0 || state(e) == self.filter)
                    .count(),
                cap((h - 48.).min(600.), 100., 46.),
            ),
            Cuts => (self.cuts.len(), cap(h, 309., 46.)),
            _ => (self.filtered_sources().len(), cap(h, 118., 94.)),
        };
        self.offset = self
            .offset
            .saturating_add_signed(d as isize)
            .min(len.saturating_sub(count));
        self.loaded = false
    }
    pub(super) fn arrange(
        &self,
        w: f32,
        h: f32,
        paint: Option<&Painter>,
        point: (f32, f32),
        hover: Hit,
    ) -> Hit {
        let mut s = Surface {
            paint,
            point,
            hover,
            hit: Hit::None,
        };
        let s = &mut s;
        match self.page {
            Rename => self.preview(s, w, h),
            Cuts => self.volumes(s, w, h),
            _ => self.library(s, w, h),
        }
        if self.page != Rename && (!self.note.is_empty() || self.busy) {
            s.rect(364., 15., w - 552., 38., BG, 0);
            s.label(
                372.,
                15.,
                w - 570.,
                38.,
                if self.busy {
                    "处理中…"
                } else {
                    &self.note
                },
                13,
                self.note_color(),
            );
        }
        s.hit
    }
    fn preview(&self, s: &mut Surface, w: f32, h: f32) {
        let width = (w - 48.).min(840.);
        let height = (h - 48.).min(600.);
        let top = (h - height) / 2.;
        let bottom = top + height;
        let left = (w - width) * 0.5;
        let right = left + width;
        let middle = left + (width - 114.) * 0.49;
        let status = right - 110.;
        let n = cap((h - 48.).min(600.), 100., 46.);
        let visible: Vec<_> = self
            .rename
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| self.filter == 0 || self.filter == state(e))
            .collect();
        let enabled = visible.iter().any(|(_, e)| e.status == "renamed");
        let all = enabled
            && visible
                .iter()
                .filter(|(_, e)| e.status == "renamed")
                .all(|(i, _)| self.selected.contains(i));
        let offset = self.offset.min(visible.len().saturating_sub(n));
        s.rect(left, top, width, height, PANEL, BORDER);
        s.line(left, top + 62., right, BORDER);
        s.line(left, bottom - 72., right, BORDER);
        s.label(left + 18., top + 14., 180., 34., "重命名预览", 15, TEXT);
        s.btn(
            right - 262.,
            top + 14.,
            124.,
            &format!("{}", TYPES[self.filter]),
            Filter,
            false,
        );
        if enabled {
            s.btn(
                right - 127.,
                top + 14.,
                110.,
                if all { "取消全选" } else { "全选" },
                All,
                false,
            );
        } else {
            s.rect(right - 127., top + 14., 110., 34., BG, BORDER);
            if let Some(p) = s.paint {
                p.txt(right - 127., top + 14., 110., 34., "全选", 13, DIM, true)
            }
        }
        for (x, t) in [
            (left + 18., "重命名前"),
            (middle, "重命名后"),
            (status, "状态"),
        ] {
            s.label(x, top + 63., 84., 36., t, 13, DIM)
        }
        s.line(left + 12., top + 99., right - 12., BORDER);
        for (k, &(i, e)) in visible.iter().skip(offset).take(n).enumerate() {
            let y = top + 100. + 46. * k as f32;
            let cat = state(e);
            let off = cat != 3 && !self.selected.contains(&i);
            if cat != 3 {
                s.area(left + 10., y, width - 20., 45., Choose(i));
                if s.hover == Hit::Panel(Choose(i)) || self.rename_focus == Some(i) {
                    s.rect(left + 10., y, width - 20., 45., HOVER, 0)
                }
            }
            for (x, end, t) in [
                (left + 18., middle - 12., e.old_name.as_str()),
                (
                    middle,
                    status - 10.,
                    if e.new_name.is_empty() {
                        "—"
                    } else {
                        &e.new_name
                    },
                ),
            ] {
                let Some(p) = s.paint else { continue };
                let lines = p.two_lines(t, end - x, 13);
                let yy = y + if lines.len() > 1 { 4. } else { 13. };
                for (line, text) in lines.iter().take(2).enumerate() {
                    let top = yy + line as f32 * 18.;
                    s.label(
                        x,
                        top,
                        end - x,
                        18.,
                        text,
                        13,
                        if off || cat == 3 { DIM } else { TEXT },
                    );
                    if off {
                        let tw = p.measure(text, 13);
                        s.line(x, top + 9., (x + tw).min(end), DIM)
                    }
                }
            }
            let description = if cat == 4 {
                format!("命名冲突+{}", e.collision)
            } else {
                TYPES[cat].into()
            };
            s.label(
                status,
                y,
                99.,
                44.,
                &description,
                13,
                if cat == 4 { ATTENTION } else { DIM },
            );
            let mut dx = left + 14.;
            while dx < right - 14. {
                s.line(dx, y + 45., (dx + 4.).min(right - 14.), BORDER);
                dx += 8.;
            }
        }
        if visible.is_empty() {
            s.label(
                left + 18.,
                top + 112.,
                width - 36.,
                44.,
                "没有符合条件的画廊",
                14,
                DIM,
            )
        }
        s.bar(
            right - 8.,
            top + 100.,
            46. * n as f32,
            visible.len(),
            n,
            offset,
        );
        s.label(
            left + 18.,
            bottom - 53.,
            230.,
            34.,
            &format!("将重命名 {} 项", self.selected.len()),
            14,
            DIM,
        );
        s.btn(right - 264., bottom - 53., 94., "取消", Back, false);
        let active = !self.selected.is_empty() && !self.busy;
        if active {
            s.area(right - 158., bottom - 53., 140., 34., Apply);
        }
        s.rect(
            right - 158.,
            bottom - 53.,
            140.,
            34.,
            if !active {
                HOVER
            } else if s.hover == Hit::Panel(Apply) {
                DANGER_HOVER
            } else {
                DANGER_BG
            },
            0,
        );
        if let Some(p) = s.paint {
            p.txt(
                right - 158.,
                bottom - 53.,
                140.,
                34.,
                if self.busy {
                    "处理中…"
                } else {
                    "确认重命名"
                },
                13,
                if active { DANGER } else { DIM },
                true,
            )
        }

        if self.busy || !self.note.is_empty() {
            s.label(
                left + 157.,
                top + 13.,
                width - 440.,
                34.,
                if self.busy {
                    "处理中…"
                } else {
                    &self.note
                },
                13,
                self.note_color(),
            );
        }
        if self.menu == Some("filter") {
            s.rect(
                right - 265.,
                top + 46.,
                130.,
                TYPES.len() as f32 * 34. + 6.,
                PANEL,
                BORDER,
            );
            s.hit = Hit::Panel(Dismiss);
            for (i, t) in TYPES.iter().enumerate() {
                s.btn(
                    right - 262.,
                    top + 49. + i as f32 * 34.,
                    124.,
                    t,
                    Pick("filter", i),
                    false,
                )
            }
        }
    }
    fn library(&self, s: &mut Surface, w: f32, h: f32) {
        let merge = self.page == Merge;
        let mid = if merge { (w + 52.) / 2. } else { w - 18. };
        let right = w - 26.;
        let count = cap(h, 118., 94.);
        let (ids, n) = self.sources_window(h);
        let total = self.filtered_sources().len();
        s.btn(76., 16., 108., "← 设置", Back, false);
        s.label(
            204.,
            16.,
            160.,
            34.,
            if merge {
                "画廊合并"
            } else {
                "画廊拆分"
            },
            20,
            TEXT,
        );
        s.btn(
            right - 94.,
            16.,
            94.,
            "刷新",
            Action("refresh_sources"),
            false,
        );
        s.rect(76., 61., mid - 86., h - 134., PANEL, BORDER);
        s.btn(
            86.,
            71.,
            120.,
            &format!("{}", self.label),
            Action("labels"),
            false,
        );
        s.btn(
            214.,
            71.,
            mid - 302.,
            if self.query.is_empty() {
                "搜索文件夹"
            } else {
                &self.query
            },
            Field("folder_query"),
            false,
        );
        s.label(mid - 79., 71., 64., 34., &format!("{total} 项"), 13, DIM);
        for (k, &i) in ids[..n].iter().enumerate() {
            let r = &self.rows[i];
            let y = 118. + k as f32 * 94.;
            let rank = self.order.iter().position(|v| *v == i);
            s.area(85., y, mid - 110., 90., Choose(i));
            if s.hover == Hit::Panel(Choose(i)) || merge && rank.is_some() {
                s.rect(
                    85.,
                    y,
                    mid - 110.,
                    90.,
                    if rank.is_some() { ACCENT_SOFT } else { HOVER },
                    0,
                )
            }
            if merge {
                s.label(
                    93.,
                    y,
                    28.,
                    90.,
                    &rank.map(|v| (v + 1).to_string()).unwrap_or("＋".into()),
                    13,
                    BLUE,
                )
            }
            let x = if merge { 123. } else { 95. };
            s.cover(i, x, y + 5.);
            s.label(
                x + 70.,
                y,
                mid - x - 170.,
                90.,
                &r.folder,
                14,
                if rank.is_some() { BLUE } else { TEXT },
            );
            s.label(mid - 98., y, 70., 90., &format!("{} 页", r.total), 12, DIM)
        }
        if n == 0 {
            s.label(98., 134., mid - 125., 36., "没有符合条件的文件夹", 14, DIM)
        }
        s.bar(
            mid - 19.,
            118.,
            count as f32 * 94.,
            total,
            count,
            self.offset,
        );
        if merge {
            let pages: u64 = self.order.iter().map(|i| self.rows[*i].total as u64).sum();
            s.rect(mid, 61., right - mid, h - 134., PANEL, BORDER);
            s.label(
                mid + 12.,
                71.,
                right - mid - 152.,
                34.,
                &format!("合并顺序   {} 项 · {pages} 页", self.order.len()),
                14,
                TEXT,
            );
            s.btn(right - 144., 71., 32., "▲", Side(-1), false);
            s.btn(right - 108., 71., 32., "▼", Side(1), false);
            s.btn(right - 72., 71., 62., "清空", Action("clear_order"), false);
            let start = self.side.min(self.order.len().saturating_sub(count));
            let mut page: u64 = 1 + self
                .order
                .iter()
                .take(start)
                .map(|i| self.rows[*i].total as u64)
                .sum::<u64>();
            for (k, &i) in ids[n..].iter().enumerate() {
                let r = &self.rows[i];
                let pos = k + start;
                let y = 118. + k as f32 * 94.;
                s.label(mid + 10., y, 30., 90., &(pos + 1).to_string(), 13, BLUE);
                s.cover(i, mid + 39., y + 5.);
                s.label(
                    mid + 108.,
                    y + 18.,
                    right - mid - 233.,
                    26.,
                    &r.folder,
                    13,
                    TEXT,
                );
                let end = page + r.total as u64 - 1;
                s.label(
                    mid + 108.,
                    y + 44.,
                    right - mid - 233.,
                    24.,
                    &format!("第 {page}–{end} 页"),
                    12,
                    DIM,
                );
                page = end + 1;
                if pos > 0 {
                    s.btn(right - 119., y + 28., 32., "↑", Move(pos), false)
                }
                if pos + 1 < self.order.len() {
                    s.btn(right - 83., y + 28., 32., "↓", Move(pos + 1), false)
                }
                s.btn(right - 47., y + 28., 32., "×", Choose(i), false);
            }
            if self.order.is_empty() {
                s.label(
                    mid + 14.,
                    134.,
                    right - mid - 30.,
                    36.,
                    "按顺序选择至少两个文件夹",
                    14,
                    DIM,
                )
            }
            s.label(76., h - 57., 80., 34., "合集名称", 14, TEXT);
            s.btn(
                160.,
                h - 57.,
                mid - 166.,
                if self.name.is_empty() {
                    "输入合集名称"
                } else {
                    &self.name
                },
                Field("name"),
                false,
            );
            let keep = self.s.merge_keep_sources;
            s.area(mid, h - 57., 142., 34., Action("merge_keep"));
            if let Some(p) = s.paint {
                p.checkbox(mid + 6., h - 47., keep);
                p.txt(
                    mid + 28.,
                    h - 57.,
                    112.,
                    34.,
                    "保留原文件夹",
                    14,
                    TEXT,
                    false,
                );
            }
            if keep {
                s.label(
                    mid + 144.,
                    h - 57.,
                    (right - mid - 270.).max(0.),
                    34.,
                    &format!("保存至「{}」", self.label),
                    13,
                    DIM,
                );
            } else {
                s.label(
                    mid,
                    h - 72.,
                    right - mid,
                    18.,
                    "合并校验通过后永久删除原文件夹",
                    13,
                    ATTENTION,
                );
            }
            s.btn(right - 120., h - 57., 120., "合并", Apply, true)
        }
        if self.menu == Some("folders") {
            s.hit = Hit::Panel(Dismiss);
            let labels = self.labels();
            let max = ((h - 132.) / 34.) as usize;
            let first = self.list_top.min(labels.len().saturating_sub(max));
            s.rect(
                83.,
                105.,
                208.,
                (labels.len() - first).min(max) as f32 * 34. + 6.,
                PANEL,
                BORDER,
            );
            for (k, t) in labels.iter().skip(first).take(max).enumerate() {
                s.btn(
                    86.,
                    108. + k as f32 * 34.,
                    202.,
                    t,
                    Pick("folders", first + k),
                    false,
                )
            }
        }
    }
}
impl Panel {
    fn volumes(&self, s: &mut Surface, w: f32, h: f32) {
        let total = self.src().total;
        let count = self.cuts.len();
        let right = w - 26.;
        let start = 366.;
        s.btn(76., 16., 128., "← 选择画廊", Back, false);
        s.label(221., 16., 140., 34., "画廊拆分", 20, TEXT);
        s.btn(right - 100., 16., 100., "重置", Action("reset_cuts"), false);
        s.rect(76., 61., right - 76., 57., PANEL, BORDER);
        s.label(92., 61., right - 371., 57., &self.src().folder, 16, TEXT);
        if let Some(p) = s.paint {
            for (x, n, t, c) in [
                (right - 230., total as usize, "原始页数", TEXT),
                (right - 112., count, "拆分卷数", BLUE),
            ] {
                p.txt(x, 62., 100., 30., &n.to_string(), 22, c, true);
                p.txt(x, 92., 100., 23., t, 12, DIM, true);
            }
            p.txt(
                right - 130.,
                143.,
                115.,
                34.,
                &format!("{total} 页"),
                13,
                DIM,
                true,
            );
        }
        s.rect(76., 132., 276., h - 209., PANEL, BORDER);
        s.rect(start, 132., right - start, h - 209., PANEL, BORDER);
        s.label(92., 143., 124., 34., "自定义分卷", 16, TEXT);
        s.btn(223., 143., 115., "批量输入", Go(Grid), false);
        s.line(76., 187., 352., BORDER);
        s.line(start, 187., right, BORDER);
        s.label(92., 226., 184., 32., "各卷起始页", 13, DIM);
        s.label(start + 13., 143., 160., 34., "拆分预览", 16, TEXT);
        let width = right - start - 28.;
        s.rect(start + 1., 226., right - start - 2., 32., BG, 0);
        s.line(start, 258., right, BORDER);
        let mut names = std::collections::HashMap::new();
        for name in self.cuts.values() {
            *names.entry(name.to_uppercase()).or_insert(0usize) += 1;
        }
        let mut valid = count > 1;
        let active = self.active_volume.min(count.saturating_sub(1));
        let cap = cap(h, 309., 46.);
        let skip = self.offset.min(count.saturating_sub(cap));
        let entries: Vec<_> = self.cuts.iter().collect();
        for (i, &(&page, name)) in entries.iter().enumerate() {
            let end = entries.get(i + 1).map(|p| *p.0 - 1).unwrap_or(total);
            let size = end - page + 1;
            let x = start + 14. + (page - 1) as f32 / total as f32 * width;
            let span = size as f32 / total as f32 * width;
            if span > 1. {
                s.rect(
                    x,
                    194.,
                    span - 1.,
                    26.,
                    if active == i {
                        ACCENT
                    } else if i % 2 == 0 {
                        SELECTED_HOVER
                    } else {
                        SELECTED
                    },
                    0,
                )
            }
            s.area(x, 194., span, 26., Locate(i));
            if span > 24. {
                if let Some(p) = s.paint {
                    p.txt(
                        x,
                        194.,
                        span - 1.,
                        26.,
                        &format!("{:02}", i + 1),
                        12,
                        TEXT,
                        true,
                    )
                }
            }
            let invalid = !ehviewer_native::split::valid_name(name);
            let duplicate = names[&name.to_uppercase()] > 1;
            valid &= !invalid && !duplicate;
            if i < skip || i >= skip + cap {
                continue;
            }
            let y = 263. + 46. * (i - skip) as f32;
            let no = format!("{:02}", i + 1);
            s.area(start + 2., y - 4., right - start - 4., 43., Locate(i));
            if active == i
                || matches!(s.hover,Hit::Panel(Locate(k)) if k==i)
                || s.hover == Hit::Panel(Volume(page))
            {
                s.rect(
                    start + 2.,
                    y - 4.,
                    right - start - 4.,
                    43.,
                    if active == i { ACCENT_SOFT } else { HOVER },
                    0,
                );
            }
            s.line(start + 9., y + 40., right - 10., BORDER);
            let left_y = y;
            s.label(93., left_y, 44., 34., &no, 13, DIM);
            if page == 1 {
                s.rect(135., left_y, 142., 34., BG, BORDER);
                s.label(144., left_y, 124., 34., "1", 13, DIM)
            } else {
                s.btn(135., left_y, 142., &page.to_string(), Start(page), false);
                s.btn(295., left_y, 32., "×", Cut(page), false)
            }
            s.label(start + 14., y, 47., 34., &no, 13, TEXT);
            s.label(
                start + 63.,
                y,
                119.,
                34.,
                &format!("{page} – {end}"),
                13,
                TEXT,
            );
            s.label(start + 190., y, 62., 34., &size.to_string(), 13, DIM);
            s.btn(
                start + 252.,
                y,
                right - start - 268.,
                name,
                Volume(page),
                false,
            );
            if duplicate || invalid {
                s.rect(
                    start + 252.,
                    y,
                    right - start - 268.,
                    34.,
                    BG,
                    if invalid { DANGER } else { ATTENTION },
                );
                s.label(start + 261., y, right - start - 286., 34., name, 13, TEXT);
            }
        }
        for (dx, t) in [
            (14., "卷"),
            (63., "原始页码"),
            (190., "页数"),
            (252., "文件夹名称"),
        ] {
            s.label(start + dx, 226., 110., 32., t, 13, DIM)
        }
        s.bar(right - 9., 263., 46. * cap as f32, count, cap, skip);
        let ay = 263. + 46. * cap.min(count) as f32;
        if count < total as usize && self.cuts.keys().next_back().is_some_and(|n| *n < total) {
            s.area(90., ay, 248., 34., Action("add_cut"));
            if let Some(p) = s.paint {
                p.block(
                    90.,
                    ay,
                    248.,
                    34.,
                    6.,
                    if s.hover == Hit::Panel(Action("add_cut")) {
                        ACCENT_SOFT_HOVER
                    } else {
                        ACCENT_SOFT
                    },
                    0,
                );
                for dx in (0..248).step_by(8) {
                    for y in [ay, ay + 34.] {
                        p.line(90. + dx as f32, y, 94. + dx as f32, y, BLUE, 1.);
                    }
                }
                for dy in (0..32).step_by(8) {
                    for x in [90., 338.] {
                        p.line(x, ay + dy as f32, x, ay + 4. + dy as f32, BLUE, 1.);
                    }
                }
                p.txt(90., ay, 248., 34., "＋ 添加分卷", 13, BLUE, true);
            }
        }
        s.label(76., h - 57., 176., 34., "保存至原合集同级目录", 13, DIM);
        s.area(252., h - 57., 156., 34., Action("keep"));
        if let Some(p) = s.paint {
            p.checkbox(260., h - 47., self.keep);
            p.txt(282., h - 57., 120., 34., "保留原合集", 14, TEXT, false);
        }
        if !self.keep {
            s.label(
                425.,
                h - 57.,
                273.,
                34.,
                "校验后永久删除原合集",
                13,
                ATTENTION,
            )
        }
        if valid {
            s.btn(
                right - 148.,
                h - 57.,
                148.,
                &format!("拆分为 {count} 卷"),
                Apply,
                true,
            );
        } else {
            s.rect(right - 148., h - 57., 148., 34., HOVER, BORDER);
            s.label(
                right - 132.,
                h - 57.,
                125.,
                34.,
                if count < 2 {
                    "至少拆分为两卷"
                } else {
                    "请检查文件夹名称"
                },
                13,
                DIM,
            );
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn panel() -> Panel {
        let mut p = Panel::default();
        for i in 0..15 {
            p.rows.push(Source {
                label: if i == 0 { "默认" } else { "已完成" }.into(),
                gid: i,
                total: 100,
                folder: format!("Book {i}"),
                title: format!("Name {i}"),
            })
        }
        p.label = "已完成".into();
        p.page = Merge;
        p.order = vec![7, 3];
        p
    }
    #[test]
    fn selection_preserves_thumbnail_generation() {
        let mut p = panel();
        p.refresh_tiles = false;
        let epoch = p.epoch;
        p.toggle_source(2, 720.).unwrap();
        assert!(p.order.contains(&2));
        p.toggle_source(2, 720.).unwrap();
        assert!(!p.order.contains(&2));
        assert_eq!(epoch, p.epoch);
        assert!(!p.refresh_tiles);
    }
    #[test]
    fn filtered_sources_keep_original_indices_and_order() {
        let mut p = panel();
        p.query = "book 12".into();
        assert_eq!(p.sources_window(720.), (vec![12, 7, 3], 1));
        assert_eq!(
            p.hit(1000., 720., 144., 144., &Default::default()),
            Hit::Panel(Choose(12))
        );
        assert_eq!(
            p.hit(1000., 720., 936., 160., &Default::default()),
            Hit::Panel(Choose(7))
        );
        p.query.clear();
        p.offset = 55;
        let (ids, count) = p.sources_window(720.);
        assert_eq!(ids[count - 1], 14);
        assert_eq!(&ids[count..], &[7, 3]);
    }
    #[test]
    fn split_actions_require_distinct_valid_names() {
        let mut p = panel();
        p.page = Cuts;
        let hit = |p: &Panel| p.hit(1000., 720., 905., 666., &Default::default());
        p.cuts.insert(1, "Book".into());
        assert_eq!(hit(&p), Hit::None);
        p.cuts.insert(25, "book".into());
        assert_eq!(hit(&p), Hit::None);
        p.cuts.insert(25, "CON".into());
        assert_eq!(hit(&p), Hit::None);
        p.cuts.insert(25, "Book B".into());
        assert_eq!(
            p.hit(1000., 720., 165., 320., &Default::default()),
            Hit::Panel(Start(25))
        );
        assert_eq!(
            p.hit(1000., 720., 165., 279., &Default::default()),
            Hit::None
        );
        assert_eq!(hit(&p), Hit::Panel(Apply));
        assert_eq!(
            p.hit(1000., 720., 768., 320., &Default::default()),
            Hit::Panel(Volume(25))
        );
    }
    #[test]
    fn destructive_confirmation_is_paged_and_cancelable() {
        let mut p = panel();
        p.page = Cuts;
        let parts = (1..=35)
            .map(|start| Volume {
                start,
                name: format!("vol-{start}"),
            })
            .collect();
        p.ask("test".into(), Job::Split(p.src().clone(), parts, false));
        let (x, y, h) = p.dialog(1000., 720.);
        for (dx, op) in [
            (42., Action("prev_parts")),
            (130., Action("next_parts")),
            (420., Abort),
            (543., Accept),
        ] {
            assert_eq!(
                p.hit(1000., 720., x + dx, y + h - 40., &Default::default()),
                Hit::Panel(op)
            );
        }
        assert!(Panel::confirm_capacity(720.) < 35);
    }
    #[test]
    fn volume_boundaries_keep_names() {
        let mut p = panel();
        p.page = Cuts;
        p.cuts = BTreeMap::from([(1, "A".into()), (25, "B".into()), (50, "C".into())]);
        for t in ["0", "1", "50", "101"] {
            assert!(p.parse(Start(25), t).is_err())
        }
        p.parse(Start(25), "26").unwrap();
        assert_eq!(p.cuts[&26], "B");
        assert_eq!(p.cuts.len(), 3);
        p.parse(Field("starts"), "26, 40").unwrap();
        assert_eq!(p.cuts[&26], "B");
        assert_eq!(p.cuts[&40], "Name 7");
    }
    #[test]
    fn preview_status_and_filter_hits() {
        let mut p = panel();
        p.page = Rename;
        for (name, status, collision) in [
            ("[A] Title", "renamed", 0),
            ("Title", "renamed", 0),
            ("", "skipped", 0),
            ("Title", "renamed", 1),
        ] {
            p.rename.entries.push(naming::RenameEntry {
                gid: 3,
                old_name: "old".into(),
                new_name: name.into(),
                collision,
                status: status.into(),
                reason: None,
            });
        }
        assert_eq!(p.rename_key(VK_DOWN, 720.), None);
        assert_eq!(p.rename_key(VK_RETURN, 720.), Some(Choose(0)));
        p.rename_key(VK_DOWN, 720.);
        p.rename_key(VK_DOWN, 720.);
        assert_eq!(p.rename_key(VK_SPACE, 720.), Some(Choose(3)));
        assert_eq!(
            p.hit(1000., 720., 800., 620., &Default::default()),
            Hit::None
        );
        for i in 1..=4 {
            p.filter = i;
            let hit = p.hit(1000., 720., 173., 180., &Default::default());
            assert_eq!(
                hit,
                if i == 3 {
                    Hit::None
                } else {
                    Hit::Panel(Choose(i - 1))
                }
            )
        }
    }
    #[test]
    fn expandable_chips_match_clicks() {
        let mut p = Panel::default();
        p.s.favorite_authors = vec!["Test Name".into()];
        p.expanded.extend([0, 1, 2]);
        let rows = p.lines(&Default::default());
        assert!(rows
            .iter()
            .any(|r| r.0 == "Test Name" && matches!(r.2, Chip(true, _))));
        assert!(rows.iter().any(|r| matches!(r.2, Chip(false, _))));
        for (i, row) in rows.iter().enumerate() {
            if let Chip(_, id) = row.2 {
                assert_eq!(i, id)
            }
        }
    }
}
