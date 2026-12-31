use super::*;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    List(usize),
    Queue,
    Settings,
    Detail,
    Preview,
    Reader,
    Zoom,
    Pages,
    Labels,
    Side,
    Menu(panel::Page),
}

#[derive(Default)]
pub(super) struct Motion {
    target: Option<Target>,
    last: Option<Instant>,
    frame: Option<Instant>,
    pending: f32,
    fraction: f32,
    ticks: f32,
}
impl Motion {
    fn push(&mut self, delta: f32) {
        if self.pending * delta < 0. {
            self.pending = 0.;
            self.fraction = 0.;
        }
        self.pending = (self.pending + delta * 0.6).clamp(-216., 216.);
    }
    fn step(&mut self, dt: f32) -> f32 {
        let old = self.pending;
        self.pending *= (-dt.min(0.05) / 0.045).exp();
        if self.pending.abs() < 0.35 {
            self.pending = 0.;
        }
        old - self.pending
    }
    fn discrete(&mut self, d: f32) -> i32 {
        if self.ticks * d < 0. {
            self.ticks = 0.;
        }
        self.ticks += d;
        let n = (self.ticks / 120.) as i32;
        self.ticks %= 120.;
        n.clamp(-3, 3)
    }
}
impl App {
    fn target(&self) -> Target {
        let v = &self.v;
        if v.reader.is_some() {
            return if v.prefs.direction == 2 {
                Target::Reader
            } else {
                Target::Pages
            };
        }
        if let Some(b) = &v.session.book {
            return if b.previews.is_some() {
                Target::Preview
            } else {
                Target::Detail
            };
        }
        if !v.q.label_targets.is_empty() {
            return Target::Labels;
        }
        if v.tab == 3 && v.panel.page == panel::Page::Home && v.panel.menu.is_none() {
            return Target::Settings;
        }
        if v.tab == 3 || v.panel.page == panel::Page::History {
            return Target::Menu(v.panel.page);
        }
        if v.tab == 2 {
            return if v.q.menu.is_some() || v.q.detail.is_some() {
                Target::Pages
            } else {
                Target::Queue
            };
        }
        Target::List(v.tab)
    }
    pub(super) unsafe fn stop_motion(&mut self, h: HWND) {
        if self.motion.frame.is_some() {
            let _ = KillTimer(Some(h), timer::SCROLL);
        }
        self.motion = Motion::default();
    }
    pub(super) unsafe fn wheel_input(&mut self, h: HWND, a: WPARAM, l: LPARAM, scale: f32) {
        let d = -((a.0 >> 16) as i16 as f32);
        if d == 0.
            || !self.v.q.confirm.is_empty()
            || self.v.panel.edit.is_some()
            || self.v.panel.job.is_some()
        {
            return;
        }
        if self.v.q.label_targets.is_empty() {
            self.finish(h);
        }
        let mut t = self.target();
        if self.v.reader.is_some() && a.0 & 8 != 0 {
            t = Target::Zoom;
        }
        if t == Target::Menu(panel::Page::Merge) && self.v.panel.menu.is_none() {
            let mut pos = POINT {
                x: l.0 as i16 as i32,
                y: (l.0 >> 16) as i16 as i32,
            };
            if ScreenToClient(h, &mut pos).as_bool() && pos.x as f32 / scale > (self.v.w + 52.) / 2.
            {
                t = Target::Side;
            }
        }
        let now = Instant::now();
        if self.motion.target != Some(t)
            || self
                .motion
                .last
                .is_some_and(|x| x.elapsed().as_millis() > 300)
        {
            self.stop_motion(h);
            self.motion.target = Some(t);
        }
        self.motion.last = Some(now);
        if matches!(
            t,
            Target::List(_)
                | Target::Queue
                | Target::Preview
                | Target::Detail
                | Target::Settings
                | Target::Reader
        ) {
            self.motion.push(d);
            if self.motion.frame.is_none() {
                self.motion.frame = Some(now);
                SetTimer(Some(h), timer::SCROLL, 12, None);
            }
            return;
        }
        let n = self.motion.discrete(d);
        if n == 0 {
            return;
        }
        match t {
            Target::Zoom => {
                self.v.prefs.zoom = 4;
                self.v.prefs.scale = (self.v.prefs.scale as i32 - n * 10).clamp(20, 500) as u32;
                self.save_prefs()
            }
            Target::Labels => {
                let q = &mut self.v.q;
                q.menu = Some(
                    q.menu
                        .unwrap_or(0)
                        .saturating_add_signed(n as isize)
                        .min(q.labels.len().saturating_sub(9)),
                );
            }
            Target::Side => self.panel_cmd(h, panel::Op::Side(n)),
            Target::Menu(_) => self.v.panel.scroll(n, self.v.w, self.v.h, &self.v.prefs),
            _ => self.move_page(n),
        }
        redraw(h)
    }
    pub(super) unsafe fn tick_wheel(&mut self, h: HWND) {
        let Some(last) = self.motion.frame.take() else {
            return;
        };
        let t = self.target();
        if self.motion.target != Some(t) {
            self.stop_motion(h);
            return;
        }
        let dy = self.motion.step(last.elapsed().as_secs_f32());
        let v = &mut self.v;
        match t {
            Target::List(_) => v.list.scroll = (v.list.scroll + dy).clamp(0., v.max()),
            Target::Reader => v.vertical(dy),
            Target::Preview => {
                if let Some(b) = &mut v.session.book {
                    b.preview_y = (b.preview_y + dy).clamp(0., b.preview_max.get())
                }
            }
            Target::Detail => {
                if let Some(b) = &mut v.session.book {
                    b.offset = (b.offset + dy).clamp(0., b.extent.get())
                }
            }
            Target::Queue | Target::Settings => {
                let px = self.motion.fraction + dy;
                let n = px.round() as isize;
                self.motion.fraction = px - n as f32;
                if t == Target::Queue {
                    v.q.scroll_pixels(n, v.h)
                } else {
                    let max = dashboard::Layout::new(
                        &v.panel.chip_widths.borrow(),
                        &v.panel.lines(&v.prefs),
                        v.w,
                        v.h,
                        0,
                    )
                    .max;
                    v.panel.offset = v.panel.offset.min(max).saturating_add_signed(n).min(max);
                }
            }
            _ => return,
        }
        if self.motion.pending != 0. {
            self.motion.frame = Some(Instant::now());
            SetTimer(Some(h), timer::SCROLL, 12, None);
        }
        redraw(h)
    }
}
#[test]
fn precision_and_reversal() {
    let mut m = Motion::default();
    for _ in 0..11 {
        m.push(10.);
        assert_eq!(m.discrete(10.), 0);
    }
    m.push(10.);
    assert_eq!(m.discrete(10.), 1);
    let mut sum = 0.;
    for _ in 0..32 {
        let d = m.step(0.016);
        assert!(d >= 0.);
        sum += d;
    }
    assert!((sum - 72.).abs() < 0.001);
    m.push(120.);
    m.push(-1.);
    assert!(m.step(0.016) < 0.);
}
