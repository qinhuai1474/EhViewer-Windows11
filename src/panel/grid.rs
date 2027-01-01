use super::*;
pub(super) struct GridBox {
    left: f32,
    top: f32,
    width: f32,
    bottom: f32,
}
impl GridBox {
    pub(super) fn new(w: f32, h: f32) -> Self {
        let width = (w - 48.).min(940.);
        let top = ((h - 680.) / 2.).max(20.);
        Self {
            left: (w - width) / 2.,
            top,
            width,
            bottom: h - top,
        }
    }
    pub(super) fn input(&self) -> (f32, f32, f32) {
        (self.left + 18., self.bottom - 126., self.width - 36.)
    }
    fn cell(&self, k: usize) -> (f32, f32, f32, f32) {
        let cw = (self.width - 28.) / 6.;
        let ch = (self.bottom - self.top - 188.) / 2.;
        (
            self.left + 18. + (k % 6) as f32 * cw,
            self.top + 56. + (k / 6) as f32 * ch,
            cw - 8.,
            ch - 8.,
        )
    }
    pub(super) fn hit(&self, x: f32, y: f32, at: usize, total: usize) -> Hit {
        let dx = x - self.left;
        if (self.bottom - 126. ..self.bottom - 66.).contains(&y)
            && (18. ..self.width - 18.).contains(&dx)
        {
            return Hit::Panel(Field("starts"));
        }
        if (self.bottom - 52. ..self.bottom - 18.).contains(&y) {
            for (l, width, op) in [
                (18., 84., Step(-1)),
                (112., 84., Step(1)),
                (self.width - 190., 80., Back),
                (self.width - 100., 82., Apply),
            ] {
                if (l..l + width).contains(&dx) {
                    return Hit::Panel(op);
                }
            }
        }
        for k in 0..12 {
            let (l, t, w, h) = self.cell(k);
            if at + k < total && (l..l + w).contains(&x) && (t..t + h).contains(&y) {
                return Hit::Panel(Cut((at + k + 1) as u32));
            }
        }
        Hit::None
    }
}

impl Panel {
    pub(super) fn draw_grid(&self, p: &Painter, w: f32, h: f32, hover: Hit) {
        let hot = |op| hover == Hit::Panel(op);
        let btn = |x: f32, y: f32, width: f32, text: &str, op: Op, primary: bool| {
            p.button(x, y, width, text, hot(op), primary)
        };
        let g = GridBox::new(w, h);
        let x = g.left;
        let bottom = g.bottom;
        p.block(x, g.top, g.width, bottom - g.top, 12., PANEL, BORDER);
        p.txt(
            x + 18.,
            g.top + 10.,
            166.,
            34.,
            "选择起始页",
            16,
            TEXT,
            false,
        );
        p.txt(
            x + 190.,
            g.top + 10.,
            g.width - 210.,
            34.,
            &self.note,
            13,
            self.note_color(),
            false,
        );
        for k in 0..12 {
            let (l, t, cw, ch) = g.cell(k);
            let n = (self.at + k + 1) as u32;
            let on = self.cuts.contains_key(&n);
            p.block(
                l,
                t,
                cw,
                ch,
                7.,
                if hot(Cut(n)) { HOVER } else { BG },
                if on { BLUE } else { BORDER },
            );
            if n <= self.src().total {
                p.fitted(
                    BitmapKey::Thumb(self.at + k),
                    l + 4.,
                    t + 4.,
                    cw - 8.,
                    ch - 35.,
                    None,
                    true,
                );
                p.txt(
                    l,
                    t + ch - 30.,
                    cw,
                    25.,
                    &format!("{}{}", if on { "✓ " } else { "" }, n),
                    13,
                    if on { BLUE } else { TEXT },
                    true,
                );
            }
        }
        p.block(x + 18., bottom - 126., g.width - 36., 60., 6., BG, BORDER);
        let list = self.field(Field("starts")).1;
        for (i, t) in p.two_lines(&list, g.width - 56., 14).iter().enumerate() {
            p.txt(
                x + 28.,
                bottom - 120. + i as f32 * 22.,
                g.width - 56.,
                22.,
                t,
                14,
                TEXT,
                false,
            );
        }
        let y = bottom - 52.;
        btn(x + 18., y, 84., "上一页", Step(-1), false);
        btn(x + 112., y, 84., "下一页", Step(1), false);
        p.txt(
            x + 213.,
            y,
            g.width - 420.,
            34.,
            &format!(
                "{}/{} · {} 卷",
                self.at / 12 + 1,
                self.src().total.div_ceil(12),
                self.cuts.len()
            ),
            13,
            DIM,
            false,
        );
        btn(x + g.width - 190., y, 80., "取消", Back, false);
        btn(x + g.width - 100., y, 82., "应用", Apply, true);
    }
}
#[test]
fn grid_cells_and_empty_slots() {
    for (w, h) in [(800., 600.), (1000., 720.), (1600., 900.)] {
        let g = GridBox::new(w, h);
        for k in 0..12 {
            let (x, y, cw, ch) = g.cell(k);
            assert_eq!(
                g.hit(x + 5., y + 5., 12, 24),
                Hit::Panel(Cut(13 + k as u32))
            );
            assert_eq!(g.hit(x + cw + 2., y + ch - 1., 12, 24), Hit::None);
            if k > 0 {
                assert_eq!(g.hit(x + 1., y + 1., 12, 13), Hit::None)
            }
        }
        assert_eq!(
            g.hit(g.left + 24., g.bottom - 105., 0, 12),
            Hit::Panel(Field("starts"))
        );
    }
}
