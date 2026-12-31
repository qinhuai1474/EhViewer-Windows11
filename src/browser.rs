use super::*;
use panel::{Line, Op, Op::*, Page};
struct Item {
    x: f32,
    y: f32,
    w: f32,
    text: String,
    op: Op,
    on: bool,
}
impl View {
    fn popup_items(&self) -> Vec<Item> {
        let mut out = vec![];
        let mut add = |x, y, w, text, op, on| {
            out.push(Item {
                x,
                y,
                w,
                text,
                op,
                on,
            })
        };
        let w = self.w;
        let rows = self.panel.lines(&self.prefs);
        if self.panel.page == Page::History {
            let right = w - 120.;
            add(
                right - 216.,
                102.,
                75.,
                "按时间".into(),
                Action("time"),
                !self.panel.alphabetical,
            );
            add(
                right - 138.,
                102.,
                75.,
                "按名称".into(),
                Action("name_order"),
                self.panel.alphabetical,
            );
            add(right - 60., 102., 54., "清空".into(), Action("wipe"), false);
            let start = self
                .panel
                .offset
                .min(self.panel.history.len().saturating_sub(6));
            for (k, Line(t, _, op)) in rows.into_iter().skip(start).take(6).enumerate() {
                let y = 138. + k as f32 * 36.;
                if let Choose(i) = op {
                    add(82., y, right - 135., t, Choose(i), false);
                    add(right - 52., y, 46., "×".into(), DeleteSearch(i), false);
                }
            }
        } else {
            let cw = (w - 144.) / 5.;
            for Line(t, value, op) in rows {
                match op {
                    Category(i) => add(
                        89. + cw * (i % 5) as f32,
                        144. + (i / 5) as f32 * 37.,
                        cw - 6.,
                        t,
                        op,
                        value == "包含",
                    ),
                    Flag(mask) => {
                        let (x, width) = match mask {
                            16 => (89., 112.),
                            128 => (201., 138.),
                            _ => {
                                let width = (w - 520.) / 3.;
                                (475. + (mask.trailing_zeros() - 8) as f32 * width, width)
                            }
                        };
                        add(x, 260., width - 4., t, op, value == "开启")
                    }
                    Field(key) => {
                        let (x, width, label) = match key {
                            "from" => (
                                347.,
                                90.,
                                if value == "不限" {
                                    "≥".into()
                                } else {
                                    value
                                },
                            ),
                            "to" => (
                                460.,
                                90.,
                                if value == "不限" {
                                    "≤".into()
                                } else {
                                    value
                                },
                            ),
                            _ => (
                                163.,
                                100.,
                                if value == "不限" {
                                    "不限 ".into()
                                } else {
                                    format!("{value}.0 ")
                                },
                            ),
                        };
                        add(x, 222., width, label, op, false)
                    }
                    _ => {}
                }
            }
            add(89., 304., 75., "全选".into(), Action("include"), false);
            add(170., 304., 75., "反选".into(), Action("invert"), false);
            add(
                w - 268.,
                304.,
                98.,
                "重置筛选".into(),
                Action("reset"),
                false,
            );
            add(w - 162., 304., 105., "应用".into(), Apply, true);
        }
        out
    }
    pub fn popup_hit(&self, x: f32, y: f32) -> Hit {
        let y = y + self.list.scroll;
        if self.panel.menu == Some("rating") {
            return Hit::Panel(
                if (163.0..263.).contains(&x) && (255.0..405.).contains(&y) {
                    Pick("rating", [0, 2, 3, 4, 5][((y - 255.) / 30.) as usize])
                } else {
                    Dismiss
                },
            );
        }
        if self.panel.page == Page::Advanced && (101.0..137.).contains(&y) {
            return Hit::Panel(Back);
        }
        self.popup_items()
            .into_iter()
            .find(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + 32.)
            .map_or_else(
                || {
                    if self.panel.page == Page::History
                        && (98.0..138. + 36. * self.panel.history.len().min(6) as f32).contains(&y)
                        && x >= 76.
                        && x < self.w - 120.
                    {
                        Hit::None
                    } else if self.panel.page == Page::Advanced && y >= 134. && y < 352. {
                        Hit::None
                    } else {
                        Hit::Panel(Back)
                    }
                },
                |r| Hit::Panel(r.op),
            )
    }
    pub fn popup_draw(&self, p: &Painter) {
        let history = self.panel.page == Page::History;
        let dy = self.list.scroll;
        if history {
            p.block(
                76.,
                98. - dy,
                self.w - 196.,
                44. + 36. * self.panel.history.len().min(6) as f32,
                8.,
                PANEL,
                BORDER,
            );
            p.txt(94., 102. - dy, 200., 32., "搜索记录", 13, DIM, false);
        } else {
            p.block(76., 134. - dy, self.w - 114., 216., 8., PANEL, BORDER);
        }
        for mut r in self.popup_items() {
            r.y -= dy;
            let hover = self.hover == Hit::Panel(r.op);
            let primary = r.op == Apply;
            if !matches!(r.op, Category(_) | Flag(_)) {
                p.block(
                    r.x,
                    r.y,
                    r.w,
                    32.,
                    6.,
                    if primary {
                        ACCENT
                    } else if hover || r.on {
                        HOVER
                    } else if history {
                        PANEL
                    } else {
                        BG
                    },
                    if history || primary { 0 } else { BORDER },
                );
            }
            if matches!(r.op, Category(_) | Flag(_)) {
                p.block(r.x, r.y, r.w, 32., 6., if hover { HOVER } else { PANEL }, 0);
                p.checkbox(r.x + 5., r.y + 9., r.on);
                p.txt(r.x + 26., r.y, r.w - 27., 32., &r.text, 13, TEXT, false);
                continue;
            }
            if hover && matches!(r.op, DeleteSearch(_)) {
                p.block(r.x, r.y, r.w, 32., 6., DANGER_BG, 0);
                p.txt(r.x, r.y, r.w, 32., "×", 14, DANGER, true);
                continue;
            }
            let left = matches!(r.op, Choose(_));
            p.txt(
                r.x + 8.,
                r.y,
                r.w - 16.,
                32.,
                &r.text,
                13,
                if left || r.on || hover || matches!(r.op, Field(..)) {
                    TEXT
                } else {
                    DIM
                },
                !left,
            )
        }
        if !history {
            for (x, t) in [(89., "最低评分"), (286., "页数"), (441., "—")] {
                p.txt(x, 222. - dy, 70., 32., t, 13, DIM, false);
            }
            p.txt(
                260.,
                304. - dy,
                self.w - 532.,
                32.,
                "部分选项需配合关键词使用",
                13,
                DIM,
                false,
            );
            p.txt(
                345.,
                260. - dy,
                128.,
                32.,
                "忽略站点默认过滤",
                13,
                DIM,
                false,
            );
            if let Some((x, y, width)) =
                self.panel
                    .inline(self.w, self.h, &self.prefs, self.list.scroll)
            {
                p.block(x, y, width, 34., 6., BG, BLUE);
            }
            if self.panel.menu == Some("rating") {
                p.block(163., 255. - dy, 100., 150., 6., BG, BORDER);
                for (i, t) in ["不限", "2.0", "3.0", "4.0", "5.0"].iter().enumerate() {
                    let y = 255. - dy + 30. * i as f32;
                    let n = [0, 2, 3, 4, 5][i];
                    let selected = self.panel.advanced.rating == n;
                    if self.hover == Hit::Panel(Pick("rating", n as usize)) || selected {
                        p.block(
                            165.,
                            y + 1.,
                            96.,
                            28.,
                            4.,
                            if selected { ACCENT_SOFT } else { HOVER },
                            0,
                        );
                    }
                    p.txt(
                        163.,
                        y,
                        100.,
                        30.,
                        t,
                        13,
                        if selected { BLUE } else { TEXT },
                        true,
                    );
                }
            }
        }
    }
}
#[test]
fn popup_targets() {
    let mut v = View::default();
    v.w = 1000.;
    v.h = 720.;
    v.panel.change(Page::Advanced);
    for item in v.popup_items() {
        assert_eq!(v.popup_hit(item.x + 5., item.y + 5.), Hit::Panel(item.op))
    }
    v.list.scroll = 97.;
    for (field, left) in [("from", 347.), ("to", 460.)] {
        v.panel.edit = Some(Op::Field(field));
        assert_eq!(
            v.panel.inline(v.w, v.h, &v.prefs, v.list.scroll),
            Some((left, 125., 90.))
        );
    }
    v.panel.edit = None;
    for item in v.popup_items() {
        assert_eq!(
            v.hit(item.x + 5., item.y + 5. - v.list.scroll),
            Hit::Panel(item.op)
        );
    }
    v.panel.menu = Some("rating");
    assert_eq!(
        v.popup_hit(166., 255. - v.list.scroll + 32.),
        Hit::Panel(Pick("rating", 2))
    );
    v.list.scroll = 0.;
    v.panel.history = vec!["B".into(), "A".into()];
    v.panel.alphabetical = true;
    v.panel.change(Page::History);
    assert_eq!(v.popup_hit(160., 146.), Hit::Panel(Choose(1)));
    assert_eq!(v.popup_hit(854., 146.), Hit::Panel(DeleteSearch(1)));
}

#[test]
fn advanced_flags_stay_inside_panel_and_clear_caption() {
    let mut v = View::default();
    v.h = 720.;
    v.panel.change(Page::Advanced);
    for width in [800., 1000., 1366., 1920.] {
        v.w = width;
        let items = v.popup_items();
        let mut right = 76.;
        for mask in [16, 128, 256, 512, 1024] {
            let item = items.iter().find(|r| r.op == Flag(mask)).unwrap();
            assert!(item.x >= right);
            right = item.x + item.w;
            assert!(right <= 345. || item.x >= 473.);
            assert!(right <= width - 38.);
        }
    }
}
