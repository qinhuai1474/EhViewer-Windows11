use gif::{DisposalMethod, Repeat};
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};
static USED: AtomicUsize = AtomicUsize::new(0);
const MAX: usize = 96 * 1024 * 1024;
pub struct Clip {
    frames: Vec<(Vec<u8>, Duration)>,
    index: usize,
    repeat: Repeat,
    next: Option<Instant>,
    pub stride: u32,
    bytes: usize,
}
impl Drop for Clip {
    fn drop(&mut self) {
        USED.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}
impl Clip {
    pub fn decode(data: &[u8], w: u32, h: u32) -> Option<Self> {
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        options.check_frame_consistency(true);
        options.set_memory_limit(gif::MemoryLimit::Bytes(std::num::NonZeroU64::new(
            16 * 1024 * 1024,
        )?));
        let mut r = options.read_info(data).ok()?;
        if (r.width() as u32, r.height() as u32) != (w, h) || w == 0 || h == 0 {
            return None;
        }
        let size = w as usize * h as usize * 4;
        if size > 16 * 1024 * 1024 {
            return None;
        }
        let mut clip = Self {
            frames: vec![],
            index: 0,
            repeat: r.repeat(),
            next: None,
            stride: w * 4,
            bytes: 0,
        };
        let mut canvas = vec![0; size];
        while let Some(f) = r.read_next_frame().ok()? {
            if clip.frames.len() >= 512 || clip.bytes + size > MAX {
                return None;
            }
            USED.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                (v + size <= MAX).then_some(v + size)
            })
            .ok()?;
            clip.bytes += size;
            let old = (f.dispose == DisposalMethod::Previous).then(|| canvas.clone());
            let width = f.width as usize;
            if width == 0
                || f.left as u32 + f.width as u32 > w
                || f.top as u32 + f.height as u32 > h
            {
                return None;
            }
            let start = |y: usize| ((y + f.top as usize) * w as usize + f.left as usize) * 4;
            for (y, row) in f.buffer.chunks_exact(width * 4).enumerate() {
                let i = start(y);
                for (dst, src) in canvas
                    .get_mut(i..i + width * 4)?
                    .chunks_exact_mut(4)
                    .zip(row.chunks_exact(4))
                {
                    if src[3] != 0 {
                        dst.copy_from_slice(&[src[2], src[1], src[0], src[3]])
                    }
                }
            }
            let delay = if f.delay < 2 {
                100
            } else {
                f.delay as u64 * 10
            };
            clip.frames
                .push((canvas.clone(), Duration::from_millis(delay)));
            if let Some(old) = old {
                canvas = old
            } else if f.dispose == DisposalMethod::Background {
                for y in 0..f.height as usize {
                    let i = start(y);
                    canvas[i..i + width * 4].fill(0)
                }
            }
        }
        (clip.frames.len() > 1).then_some(clip)
    }
    pub fn tick(&mut self, now: Instant) -> (Option<&[u8]>, Option<u32>) {
        let mut changed = false;
        if self.next.is_some_and(|t| t <= now) {
            if self.index + 1 == self.frames.len() {
                match self.repeat {
                    Repeat::Finite(0) => return (None, None),
                    Repeat::Finite(n) => self.repeat = Repeat::Finite(n - 1),
                    _ => {}
                }
                self.index = 0;
            } else {
                self.index += 1
            }
            changed = true;
            self.next = None;
        }
        let (bytes, delay) = &self.frames[self.index];
        let due = *self.next.get_or_insert(now + *delay);
        (
            changed.then_some(bytes.as_slice()),
            Some((due - now).as_millis().max(1) as u32),
        )
    }
}
#[test]
fn gif_frames() {
    let mut buf = vec![];
    {
        let mut e = gif::Encoder::new(&mut buf, 2, 1, &[255, 0, 0, 0, 255, 0]).unwrap();
        for i in [0u8, 1] {
            let f = gif::Frame {
                width: 1,
                height: 1,
                left: i as u16,
                buffer: vec![i].into(),
                delay: 5,
                ..Default::default()
            };
            e.write_frame(&f).unwrap();
        }
    }
    let mut c = Clip::decode(&buf, 2, 1).unwrap();
    let now = Instant::now();
    assert_eq!(c.tick(now).1, Some(50));
    assert_eq!(
        c.tick(now + Duration::from_millis(50)).0.unwrap(),
        [0, 0, 255, 255, 0, 255, 0, 255]
    );
    assert!(Clip::decode(&buf, 1, 1).is_none());
}
