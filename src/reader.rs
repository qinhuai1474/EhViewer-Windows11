use super::*;
use viewer::Act::{self, *};
const DIR: [&str; 3] = ["LTR", "RTL", "纵式滚动"];
const ZOOM: [&str; 5] = ["原尺寸", "适配宽", "适配高", "适配屏幕", "固定缩放"];
impl View {
    pub fn reader_left(&self) -> f32 {
        if self.full {
            0.
        } else {
            52.
        }
    }
    pub fn tool_x(&self, x: f32) -> f32 {
        x + 52. - self.reader_left()
    }
    pub fn top_bar(&self) -> f32 {
        if self.session.hidden {
            0.
        } else {
            46.
        }
    }
    pub fn geometry(&self, i: usize) -> (f32, f32) {
        let b = self.session.book.as_ref().unwrap();
        let (mut w, mut h) = b.sizes.get(&i).copied().unwrap_or((960, 1400));
        if self.session.rot.get(&i).is_some_and(|(r, _)| r % 2 != 0) {
            std::mem::swap(&mut w, &mut h)
        }
        let (w, h) = (w as f32, h as f32);
        let fx = (self.w - self.reader_left()) / w;
        let fy = (self.h - self.top_bar()) / h;
        let k = match self.prefs.zoom {
            0 => 1.,
            1 => fx,
            2 => fy,
            3 => fx.min(fy),
            _ => self.prefs.scale as f32 / 100.,
        };
        (w * k, h * k)
    }
    pub fn vertical(&mut self, delta: f32) {
        let Some(mut i) = self.reader else { return };
        let mut y = self.session.py + delta;
        while y < 0. && i > 0 {
            i -= 1;
            y += self.geometry(i).1 + 5.
        }
        while i + 1 < self.total && y >= self.geometry(i).1 + 5. {
            y -= self.geometry(i).1 + 5.;
            i += 1;
        }
        if i + 1 >= self.total {
            y = y.min((self.geometry(i).1 - self.h + self.top_bar()).max(0.))
        }
        self.session.py = y.max(0.);
        self.reader = Some(i)
    }
    fn full_left(&self) -> f32 {
        if self.prefs.zoom == 4 {
            759.
        } else {
            570.
        }
    }
    pub fn reader_hit(&self, x: f32, y: f32) -> Hit {
        let x = self.tool_x(x);
        let s = &self.session;
        if s.menu != 0 && y >= 41. {
            let k = ((y - 41.) / 34.) as u8;
            return if s.menu == 1 && k < 3 && (362.0..454.).contains(&x) {
                Hit::Scene(Dir(k))
            } else if s.menu == 2 && k < 5 && (466.0..558.).contains(&x) {
                Hit::Scene(Zoom(k))
            } else {
                Hit::Dismiss
            };
        }
        if y < self.top_bar() {
            if !(8.0..38.).contains(&y) {
                return Hit::None;
            }
            let full = self.full_left();
            return if (full..full + if self.full { 82. } else { 56. }).contains(&x) {
                Hit::Full
            } else {
                match x as i32 {
                    66..=136 => Hit::Scene(Return),
                    204..=356 => Hit::Slider,
                    362..=453 => Hit::Direction,
                    466..=557 => Hit::Zoom,
                    564..=705 if self.prefs.zoom == 4 => Hit::Scene(Scale),
                    _ => Hit::None,
                }
            };
        }
        let b = s.book.as_ref().unwrap();
        let first = self.reader.unwrap();
        let mut top = self.top_bar() - s.py;
        for i in first..(first + 5).min(self.total) {
            let h = if self.prefs.direction == 2 {
                self.geometry(i).1
            } else {
                self.h - self.top_bar()
            };
            if b.failed.contains_key(&i) && (self.prefs.direction != 2 || y >= top && y < top + h) {
                return Hit::Scene(Again(i));
            }
            top += h + 5.;
        }
        Hit::Canvas
    }
    pub fn reader_draw(&self, p: &Painter) {
        let s = &self.session;
        let b = s.book.as_ref().unwrap();
        let i = self.reader.unwrap();
        let (w, h) = (self.w, self.h);
        let top = self.top_bar();
        let vert = self.prefs.direction == 2;
        let left = self.reader_left();
        p.block(left, top, w - left, h - top, 0., INSET, 0);
        p.clip_from(left, top, w, h);
        let mut y = top - s.py;
        let mut drawn = 0;
        for n in i..(i + 5).min(self.total) {
            let (dw, dh) = self.geometry(n);
            if y >= h {
                break;
            }
            let x = left + ((w - left - dw) / 2.)
                - s.px.clamp(
                    -((dw - w + left) / 2.).max(0.),
                    ((dw - w + left) / 2.).max(0.),
                );
            if !vert {
                y = top + ((h - top - dh) / 2.).max(0.) - s.py.clamp(0., (dh - h + top).max(0.))
            }
            let (rot, flip) = s.rot.get(&n).copied().unwrap_or_default();
            if p.ready(BitmapKey::Page(n)) {
                p.bitmap(BitmapKey::Page(n), x, y, dw, dh, None, rot, flip)
            } else {
                let cy = if vert {
                    (y.max(top) + (y + dh).min(h)) * 0.5
                } else {
                    (h + top) * 0.5
                };
                if let Some(reason) = b.failed.get(&n) {
                    p.txt(left, cy - 40., w - left, 32., reason, 14, DIM, true);
                    p.button(
                        (w + left) / 2. - 50.,
                        cy,
                        100.,
                        "重试",
                        self.hover == Hit::Scene(Again(n)),
                        false,
                    )
                } else {
                    p.ring((w + left) * 0.5, cy, b.pct.get(&n).copied())
                }
            }
            drawn += 1;
            y += dh + 5.;
            if !vert {
                break;
            }
        }
        b.drawn.set(drawn);
        p.unclip();
        let fraction = (i + 1) as f32 / self.total.max(1) as f32;
        p.line(left, h - 1.5, w, h - 1.5, BORDER, 3.);
        p.line(
            left,
            h - 1.5,
            left + (w - left) * fraction,
            h - 1.5,
            BLUE,
            3.,
        );
        if vert {
            p.txt(
                w - 68.,
                h - 26.,
                64.,
                20.,
                &format!("{:.1}%", fraction * 100.),
                11,
                DIM,
                true,
            );
        }
        if top == 0. {
            return;
        }
        p.block(left, 0., w - left, top, 0., PANEL, 0);
        p.line(left, top - 0.5, w, top - 0.5, BORDER, 1.);
        if self.full {
            p.translate(-52., 0.);
        }
        for (x, width, text, t) in [
            (66., 70., "← 退出", Hit::Scene(Return)),
            (
                362.,
                92.,
                DIR[self.prefs.direction as usize],
                Hit::Direction,
            ),
            (466., 92., ZOOM[self.prefs.zoom as usize], Hit::Zoom),
            (
                self.full_left(),
                if self.full { 82. } else { 56. },
                if self.full { "退出全屏" } else { "全屏" },
                Hit::Full,
            ),
        ] {
            let hot = self.hover == t;
            p.block(
                x,
                8.,
                width,
                30.,
                6.,
                if hot { HOVER } else { BG },
                if hot { DIM } else { BORDER },
            );
            p.txt(x, 8., width, 30., text, 13, TEXT, true);
        }
        p.txt(
            140.,
            8.,
            68.,
            30.,
            &format!("{} / {}", i + 1, self.total),
            113,
            TEXT,
            true,
        );
        let slider = |left: f32, width: f32, ratio: f32| {
            let x = left + width * ratio;
            p.line(left, 23., left + width, 23., BORDER, 5.);
            p.line(left, 23., x, 23., BLUE, 5.);
            p.block(x - 7., 16., 14., 14., 7., BLUE, 0);
        };
        slider(
            210.,
            140.,
            i as f32 / self.total.saturating_sub(1).max(1) as f32,
        );
        if self.prefs.zoom == 4 {
            slider(570., 129., (self.prefs.scale - 20) as f32 / 480.);
            p.txt(
                702.,
                8.,
                46.,
                30.,
                &format!("{}%", self.prefs.scale),
                13,
                DIM,
                true,
            );
        }
        if b.failed.contains_key(&i) {
            let left = self.full_left() + 90.;
            if w - left > 68. {
                p.txt(w - 86., 8., 80., 30., "加载失败", 13, DIM, true);
            }
        }
        if s.menu != 0 {
            let (x, list): (f32, &[&str]) = if s.menu == 1 {
                (362., &DIR)
            } else {
                (466., &ZOOM)
            };
            p.block(
                x - 4.,
                37.,
                100.,
                list.len() as f32 * 34. + 8.,
                6.,
                PANEL,
                BORDER,
            );
            for (k, label) in list.iter().enumerate() {
                let a = if s.menu == 1 {
                    Dir(k as u8)
                } else {
                    Zoom(k as u8)
                };
                let y = 41. + k as f32 * 34.;
                p.block(
                    x,
                    y,
                    92.,
                    34.,
                    6.,
                    if self.hover == Hit::Scene(a)
                        || k == if s.menu == 1 {
                            self.prefs.direction as usize
                        } else {
                            self.prefs.zoom as usize
                        }
                    {
                        HOVER
                    } else {
                        PANEL
                    },
                    0,
                );
                p.txt(x, y, 92., 34., label, 13, TEXT, true)
            }
        }
        if self.full {
            p.translate(0., 0.);
        }
        if let Some(t) = self.session.fading {
            p.overlay(
                left,
                0.,
                w - left,
                top,
                0.,
                INSET,
                (t.elapsed().as_secs_f32() / 0.18).min(1.),
            );
        }
    }
    pub fn scale_at(&mut self, x: f32) {
        self.prefs.scale =
            20 + (((self.tool_x(x) - 570.) / 129.).clamp(0., 1.) * 480.).round() as u32
    }
}
impl App {
    pub(super) unsafe fn book_keys(&mut self, h: HWND, key: VIRTUAL_KEY) {
        let v = &mut self.v;
        let s = &v.session;
        if key == VK_C && GetKeyState(VK_CONTROL.0 as i32) < 0 {
            if let Some(text) = v.detail_copy_text() {
                copy_clipboard(h, &text);
            }
            return;
        }
        if key == VK_ESCAPE {
            if s.menu != 0 {
                v.session.menu = 0
            } else if v.full {
                let _ = PostMessageW(Some(h), WM_APP + 1, WPARAM(0), LPARAM(0));
            } else {
                self.scene(Return)
            }
            return;
        }
        if let Some(i) = v.reader {
            let vert = v.prefs.direction == 2;
            v.session.last_tap = None;
            match key {
                VK_LEFT | VK_A | VK_RIGHT | VK_D if !vert => {
                    let d = if matches!(key, VK_LEFT | VK_A) ^ v.rtl {
                        -1
                    } else {
                        1
                    };
                    self.move_page(d)
                }
                VK_UP | VK_PRIOR | VK_DOWN | VK_NEXT | VK_SPACE => {
                    let d = if matches!(key, VK_UP | VK_PRIOR) {
                        -1
                    } else {
                        1
                    };
                    if vert {
                        v.vertical(d as f32 * (v.h - v.top_bar()) * 0.86)
                    } else {
                        self.move_page(d)
                    }
                }
                VK_HOME => v.jump(0),
                VK_END => v.jump(v.total - 1),
                VK_OEM_4 | VK_OEM_6 | VK_0 | VK_OEM_5 => {
                    let entry = v.session.rot.entry(i).or_default();
                    if key == VK_OEM_5 {
                        entry.1 = !entry.1
                    } else {
                        entry.0 = (entry.0
                            + match key {
                                VK_OEM_4 => 3,
                                VK_OEM_6 => 1,
                                _ => 2,
                            })
                            % 4
                    }
                    if let (Some(b), Some(book)) = (&self.backend, &v.session.book) {
                        if book.src.files.is_none() {
                            let _ = b.db.set_orientation(book.g.gid, i, entry.0, entry.1);
                        }
                    }
                }
                VK_T => self.scene(Bar),
                VK_F => {
                    let _ = PostMessageW(Some(h), WM_APP + 1, WPARAM(0), LPARAM(0));
                }
                VK_F5 => self.scene(Again(i)),
                _ => {}
            }
        } else {
            match key {
                VK_LEFT | VK_UP | VK_PRIOR => self.move_page(-1),
                VK_RIGHT | VK_DOWN | VK_NEXT | VK_SPACE => self.move_page(1),
                VK_F5 => self.scene(Retry),
                _ => {}
            }
        }
    }
    pub(super) fn drag_canvas(&mut self, x: f32, y: f32) {
        let v = &mut self.v;
        if let Some((sx, sy, old_x, old_y)) = v.session.pan {
            if (x - sx).abs() + (y - sy).abs() > 4. || v.session.dragged {
                v.session.dragged = true;
                v.session.px = old_x + sx - x;
                if v.prefs.direction == 2 {
                    v.vertical(sy - y);
                    v.session.pan = Some((sx, y, old_x, old_y))
                } else {
                    v.session.py = (old_y + sy - y).max(0.)
                }
            }
        }
    }
    pub(super) unsafe fn tap(&mut self, h: HWND, x: f32) {
        let v = &mut self.v;
        if v.session.dragged || v.prefs.direction == 2 {
            return;
        }
        let pos = (x - v.reader_left()) / (v.w - v.reader_left());
        if (0.333..=0.667).contains(&pos) {
            return;
        }
        let now = std::time::Instant::now();
        if v.session
            .last_tap
            .take()
            .is_some_and(|(t, _)| now.duration_since(t).as_millis() < 350)
        {
            let _ = KillTimer(Some(h), timer::SINGLE_TAP);
            let n = if v.prefs.zoom == 1 { 3 } else { 1 };
            self.scene(Act::Zoom(n))
        } else {
            let d = if (pos < 0.333) ^ v.rtl { -1 } else { 1 };
            v.session.last_tap = Some((now, d));
            SetTimer(Some(h), timer::SINGLE_TAP, 350, None);
        }
    }
}
