use super::*;
impl Panel {
    pub(super) fn confirm_capacity(h: f32) -> usize {
        (((h - 50.).min(460.) - 154.) / 24.).floor().max(1.) as usize
    }
    pub(super) fn dialog(&self, w: f32, h: f32) -> (f32, f32, f32) {
        let height = if matches!(self.job, Some(Job::Split(_, _, false))) {
            (h - 50.).min(460.)
        } else if matches!(self.edit,Some(Field(k)) if multiline(k)) {
            (h - 100.).min(480.)
        } else {
            206.
        };
        ((w + 52. - 620.) / 2., (h - height) / 2., height)
    }
    pub fn draw(&self, p: &Painter, w: f32, h: f32, hover: Hit, prefs: &viewer::Prefs) {
        let editing = self.edit.is_some();
        let modal = editing || self.job.is_some();
        if self.page == Grid {
            p.shade(w, h);
        } else if self.page == Rename {
            let rows = self.page_lines(prefs, Home);
            p.txt(76., 14., 210., 42., "设置", 22, TEXT, false);
            dashboard::Layout::new(&self.chip_widths.borrow(), &rows, w, h, self.home_offset).draw(
                p,
                &rows,
                Hit::None,
                w,
                h,
                self.home_offset,
                None,
            );
            p.shade(w, h);
        }
        self.draw_base(p, w, h, if modal { Hit::None } else { hover }, prefs);
        if let Some((x, y, width)) = self.inline(w, h, prefs, 0.) {
            p.block(
                x,
                y,
                width,
                if self.page == Grid { 60. } else { 34. },
                6.,
                BG,
                if self.note.is_empty() { BLUE } else { DANGER },
            );
            if self.pickable() {
                p.txt(x + width - 32., y, 30., 34., "…", 16, TEXT, true);
            }
            return;
        }
        if !modal {
            return;
        }
        let (x, y, height) = self.dialog(w, h);
        p.shade(w, h);
        if let Some(Job::Index(k)) = &self.job {
            let clear = *k == "clear";
            let (x, y) = ((w - 360.) / 2., (h - 176.) / 2.);
            p.block(x, y, 360., 176., 12., PANEL, BORDER);
            p.txt(
                x + 18.,
                y + 14.,
                324.,
                30.,
                if clear {
                    "清空下载索引？"
                } else {
                    "重建下载索引？"
                },
                15,
                TEXT,
                false,
            );
            let message = if clear {
                "保留图片和下载队列。"
            } else {
                "根据已完成任务和本地画廊标记重建，找不到的旧记录会被移除。"
            };
            for (i, line) in p.wrap(message, 324., 14).iter().enumerate() {
                p.txt(
                    x + 18.,
                    y + 55. + i as f32 * 22.,
                    324.,
                    22.,
                    line,
                    14,
                    TEXT,
                    false,
                );
            }
            p.button(
                x + 210.,
                y + 124.,
                62.,
                "取消",
                hover == Hit::Panel(Abort),
                false,
            );
            p.block(
                x + 280.,
                y + 124.,
                62.,
                34.,
                6.,
                if hover == Hit::Panel(Accept) {
                    DANGER_FILL
                } else {
                    DANGER_PRESSED
                },
                0,
            );
            p.txt(
                x + 280.,
                y + 124.,
                62.,
                34.,
                if clear { "清空" } else { "重建" },
                13,
                TEXT,
                true,
            );
            return;
        }
        p.block(x, y, 620., height, 12., PANEL, BORDER);
        p.txt(
            x + 20.,
            y + 11.,
            580.,
            36.,
            if editing {
                &self.prompt
            } else {
                "确认操作"
            },
            16,
            TEXT,
            false,
        );
        let bottom = y + height - 54.;
        let button = |left, width, text: &str, op, primary| {
            p.button(
                x + left,
                bottom,
                width,
                text,
                hover == Hit::Panel(op),
                primary,
            )
        };
        if editing {
            p.block(x + 20., y + 53., 580., height - 155., 7., BG, BORDER);
            if self.pickable() {
                button(20., 112., "浏览…", Browse, false)
            }
        } else {
            if let Some(Job::Split(source, parts, false)) = &self.job {
                let capacity = Self::confirm_capacity(h);
                let first = self.confirm_start;
                p.txt(
                    x + 20.,
                    y + 49.,
                    580.,
                    28.,
                    &self.confirm,
                    14,
                    DANGER,
                    false,
                );
                for (i, part) in parts.iter().enumerate().skip(first).take(capacity) {
                    let end = parts
                        .get(i + 1)
                        .map(|p| p.start - 1)
                        .unwrap_or(source.total);
                    let row = y + 80. + 24. * (i - first) as f32;
                    p.txt(
                        x + 22.,
                        row,
                        156.,
                        23.,
                        &format!("{:02} · {}–{}", i + 1, part.start, end),
                        13,
                        DIM,
                        false,
                    );
                    p.txt(x + 180., row, 418., 23., &part.name, 13, TEXT, false);
                }
                if parts.len() > capacity {
                    button(20., 74., "上一页", Action("prev_parts"), false);
                    button(100., 74., "下一页", Action("next_parts"), false);
                    p.txt(
                        x + 182.,
                        bottom,
                        165.,
                        34.,
                        &format!(
                            "{} / {}",
                            first / capacity + 1,
                            parts.len().div_ceil(capacity)
                        ),
                        13,
                        DIM,
                        false,
                    );
                }
            } else {
                for (i, t) in p.wrap(&self.confirm, 568., 14).iter().take(3).enumerate() {
                    p.txt(
                        x + 23.,
                        y + 57. + i as f32 * 23.,
                        568.,
                        22.,
                        t,
                        14,
                        TEXT,
                        false,
                    )
                }
            }
        }
        p.txt(
            x + 20.,
            bottom - 42.,
            578.,
            32.,
            &self.note,
            13,
            self.note_color(),
            false,
        );
        button(
            388.,
            98.,
            "取消",
            if editing { Cancel } else { Abort },
            false,
        );
        button(
            498.,
            102.,
            if editing { "保存" } else { "确认" },
            if editing { Save } else { Accept },
            true,
        )
    }
    fn draw_base(&self, p: &Painter, w: f32, h: f32, hover: Hit, prefs: &viewer::Prefs) {
        let hot = |op| hover == Hit::Panel(op);
        let btn = |x: f32, y: f32, width: f32, text: &str, op: Op, primary: bool| {
            p.button(x, y, width, text, hot(op), primary)
        };
        let title = match self.page {
            Home => "设置",
            Rename => "重命名预览",
            Split => "拆分画廊",
            Merge => "合并画廊",
            Cuts => "分卷设置",
            Grid => "选择起始页",
            Report => "网络诊断",
            History => "搜索历史",
            Advanced => "高级筛选",
        };
        let y = h - 48.;
        if self.page == Grid {
            self.draw_grid(p, w, h, hover);
            return;
        }
        if self.arranged() {
            self.arrange(w, h, Some(p), (-1., -1.), hover);
            return;
        }
        let x = if self.page != Home {
            btn(76., 17., 105., "← 返回", Back, false);
            199.
        } else {
            76.
        };
        p.txt(x, 14., 210., 42., title, 22, TEXT, false);
        p.txt(
            x + 181.,
            15.,
            w - x - 211.,
            40.,
            if self.busy {
                "处理中…"
            } else {
                &self.note
            },
            13,
            self.note_color(),
            false,
        );
        if self.page == Home {
            if let Some((_, split)) = &self.output {
                btn(
                    w - 162.,
                    17.,
                    132.,
                    if *split {
                        "查看分卷"
                    } else {
                        "查看合集"
                    },
                    Open("output"),
                    false,
                )
            }
            let rows = self.lines(prefs);
            {
                let mut widths = self.chip_widths.borrow_mut();
                if widths.len() > rows.len() * 2 {
                    widths.clear();
                }
                for Line(name, _, op) in &rows {
                    if matches!(op, Chip(..)) && !widths.contains_key(name) {
                        widths.insert(
                            name.clone(),
                            p.measure(name.trim_start_matches("regex:"), 13).ceil() + 44.,
                        );
                    }
                }
            }
            dashboard::Layout::new(&self.chip_widths.borrow(), &rows, w, h, self.offset).draw(
                p,
                &rows,
                hover,
                w,
                h,
                self.offset,
                self.menu,
            );
            return;
        }
        {
            let lines = self.lines(prefs);
            let limit = Self::limit(h);
            let start = self.offset.min(lines.len().saturating_sub(limit));
            for (k, Line(left, right, act)) in lines.iter().skip(start).take(limit).enumerate() {
                let y = 68. + RH * k as f32;
                if *act == Heading && right.is_empty() {
                    p.txt(79., y, w - 121., 34., left, 16, TEXT, false);
                    continue;
                }
                let _ = act;
                p.line(76., y + RH - 1., w - 26., y + RH - 1., BORDER, 1.);
                p.txt(90., y, w - 345., RH, left, 14, TEXT, false);
                p.txt(
                    w - 240.,
                    y,
                    202.,
                    RH,
                    right,
                    13,
                    if [
                        "失败",
                        "拒绝",
                        "污染",
                        "不可",
                        "异常",
                        "超时",
                        "受限",
                        "未通过",
                    ]
                    .iter()
                    .any(|k| right.contains(k))
                    {
                        DANGER
                    } else {
                        DIM
                    },
                    true,
                );
            }
            if lines.len() > limit {
                let height = h - 133.;
                let len = (height * limit as f32 / lines.len() as f32).max(23.);
                p.draw_scrollbar(
                    w - 11.,
                    68. + (height - len) * start as f32 / (lines.len() - limit) as f32,
                    len,
                    false,
                )
            }
            p.txt(
                287.,
                y,
                300.,
                35.,
                &format!("{} / {}", (start + limit).min(lines.len()), lines.len()),
                13,
                DIM,
                false,
            )
        }
        btn(76., y, 84., "上一页", Step(-1), false);
        btn(171., y, 89., "下一页", Step(1), false);
        if !self.primary().is_empty() {
            btn(w - 166., y, 136., self.primary(), Apply, true)
        }
    }
}
#[test]
fn index_dialog_only_accepts_button_hits() {
    let mut p = Panel::default();
    p.job = Some(Job::Index("clear"));
    for (x, hit) in [
        (550., Hit::Panel(Abort)),
        (595., Hit::None),
        (620., Hit::Panel(Accept)),
        (750., Hit::None),
    ] {
        assert_eq!(p.hit(1000., 720., x, 411., &Default::default()), hit);
    }
}
