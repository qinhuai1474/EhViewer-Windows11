use gif::{DisposalMethod, Repeat};
use image_webp::{DecodingError, LoopCount, WebPDecoder};
use std::{
    io::Cursor,
    num::NonZeroU64,
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

static USED: AtomicUsize = AtomicUsize::new(0);
const GLOBAL_MAX: usize = 96 * 1024 * 1024;
const CACHE_BUDGET: usize = 24 * 1024 * 1024;
const CACHE_MAX_FRAMES: usize = 240;
const MAX_DIM: u32 = 16384;
const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;
const MIN_DELAY_MS: u64 = 16;

pub struct DecodedPage {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub native: (u32, u32),
    pub clip: Option<Clip>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RepeatMode {
    Forever,
    Finite(u32),
}

struct CachedClip {
    frames: Vec<(Vec<u8>, Duration)>,
    index: usize,
    repeat: RepeatMode,
    bytes: usize,
}

impl Drop for CachedClip {
    fn drop(&mut self) {
        USED.fetch_sub(self.bytes, Ordering::Relaxed);
    }
}

struct GifStream {
    raw: Vec<u8>,
    decoder: Option<gif::Decoder<Cursor<Vec<u8>>>>,
    src_w: u32,
    src_h: u32,
    out_w: u32,
    out_h: u32,
    canvas: Vec<u8>,
    prev_canvas: Option<Vec<u8>>,
    pending_dispose: Option<(DisposalMethod, usize, usize, usize, usize)>,
    out: Vec<u8>,
    repeat: RepeatMode,
    current_delay: Duration,
    finished: bool,
}

struct WebpStream {
    decoder: WebPDecoder<Cursor<Vec<u8>>>,
    src_w: u32,
    src_h: u32,
    out_w: u32,
    out_h: u32,
    channels: usize,
    raw_frame: Vec<u8>,
    out: Vec<u8>,
    repeat: RepeatMode,
    current_delay: Duration,
    finished: bool,
}

enum Source {
    Cached(CachedClip),
    GifStream(Box<GifStream>),
    WebpStream(Box<WebpStream>),
}

pub struct Clip {
    source: Source,
    next: Option<Instant>,
    pub stride: u32,
}

fn scaled_size(w: u32, h: u32, limit: u32) -> Option<(u32, u32)> {
    if w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM {
        return None;
    }
    let scale = (limit as f64 / w.max(h) as f64).min(1.);
    let sw = ((w as f64 * scale) as u32).max(1);
    let sh = ((h as f64 * scale) as u32).max(1);
    let bytes = (sw as usize).checked_mul(sh as usize)?.checked_mul(4)?;
    (bytes <= MAX_FRAME_BYTES).then_some((sw, sh))
}

fn normalize_gif_delay(delay_cs: u16) -> Duration {
    let ms = if delay_cs < 2 {
        100
    } else {
        (delay_cs as u64 * 10).max(MIN_DELAY_MS)
    };
    Duration::from_millis(ms)
}

fn normalize_webp_delay(delay_ms: u32) -> Duration {
    let ms = if delay_ms == 0 {
        100
    } else {
        (delay_ms as u64).max(MIN_DELAY_MS)
    };
    Duration::from_millis(ms)
}

fn reserve_cache(size: usize) -> bool {
    USED.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
        v.checked_add(size).filter(|&n| n <= GLOBAL_MAX)
    })
    .is_ok()
}

#[inline]
fn premul(c: u8, a: u8) -> u8 {
    match a {
        0 => 0,
        255 => c,
        _ => ((c as u16 * a as u16 + 127) / 255) as u8,
    }
}

fn convert_to_bgra(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    channels: usize,
    dst: &mut [u8],
    dst_w: u32,
    dst_h: u32,
) {
    debug_assert!(channels == 3 || channels == 4);
    if src_w == dst_w && src_h == dst_h {
        if channels == 4 {
            for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                let a = s[3];
                d[0] = premul(s[2], a);
                d[1] = premul(s[1], a);
                d[2] = premul(s[0], a);
                d[3] = a;
            }
        } else {
            for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(3)) {
                d[0] = s[2];
                d[1] = s[1];
                d[2] = s[0];
                d[3] = 255;
            }
        }
        return;
    }

    let sw = src_w as usize;
    let sh = src_h as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;
    let x_scale = src_w as f32 / dst_w as f32;
    let y_scale = src_h as f32 / dst_h as f32;

    for dy in 0..dh {
        let fy = ((dy as f32 + 0.5) * y_scale - 0.5).clamp(0., (sh - 1) as f32);
        let y0 = fy as usize;
        let y1 = (y0 + 1).min(sh - 1);
        let wy = ((fy - y0 as f32) * 256. + 0.5) as u32;
        let iwy = 256 - wy;
        let row0 = y0 * sw * channels;
        let row1 = y1 * sw * channels;
        let dst_row = dy * dw * 4;

        for dx in 0..dw {
            let fx = ((dx as f32 + 0.5) * x_scale - 0.5).clamp(0., (sw - 1) as f32);
            let x0 = fx as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let wx = ((fx - x0 as f32) * 256. + 0.5) as u32;
            let iwx = 256 - wx;

            let w00 = iwx * iwy;
            let w10 = wx * iwy;
            let w01 = iwx * wy;
            let w11 = wx * wy;

            let p00 = row0 + x0 * channels;
            let p10 = row0 + x1 * channels;
            let p01 = row1 + x0 * channels;
            let p11 = row1 + x1 * channels;

            let r = (src[p00] as u32 * w00
                + src[p10] as u32 * w10
                + src[p01] as u32 * w01
                + src[p11] as u32 * w11
                + 32768)
                >> 16;
            let g = (src[p00 + 1] as u32 * w00
                + src[p10 + 1] as u32 * w10
                + src[p01 + 1] as u32 * w01
                + src[p11 + 1] as u32 * w11
                + 32768)
                >> 16;
            let b = (src[p00 + 2] as u32 * w00
                + src[p10 + 2] as u32 * w10
                + src[p01 + 2] as u32 * w01
                + src[p11 + 2] as u32 * w11
                + 32768)
                >> 16;
            let a = if channels == 4 {
                ((src[p00 + 3] as u32 * w00
                    + src[p10 + 3] as u32 * w10
                    + src[p01 + 3] as u32 * w01
                    + src[p11 + 3] as u32 * w11
                    + 32768)
                    >> 16) as u8
            } else {
                255
            };

            let out = dst_row + dx * 4;
            dst[out] = premul(b as u8, a);
            dst[out + 1] = premul(g as u8, a);
            dst[out + 2] = premul(r as u8, a);
            dst[out + 3] = a;
        }
    }
}

fn open_gif(raw: Vec<u8>) -> Option<gif::Decoder<Cursor<Vec<u8>>>> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    options.check_frame_consistency(true);
    options.set_memory_limit(gif::MemoryLimit::Bytes(NonZeroU64::new(32 * 1024 * 1024)?));
    options.read_info(Cursor::new(raw)).ok()
}

fn apply_gif_dispose(
    canvas: &mut Vec<u8>,
    prev_canvas: &mut Option<Vec<u8>>,
    dispose: Option<(DisposalMethod, usize, usize, usize, usize)>,
    canvas_w: usize,
) {
    let Some((method, left, top, width, height)) = dispose else {
        return;
    };
    match method {
        DisposalMethod::Previous => {
            if let Some(old) = prev_canvas.take() {
                *canvas = old;
            }
        }
        DisposalMethod::Background => {
            for y in 0..height {
                let i = ((top + y) * canvas_w + left) * 4;
                if let Some(slice) = canvas.get_mut(i..i + width * 4) {
                    slice.fill(0);
                }
            }
            *prev_canvas = None;
        }
        _ => {
            *prev_canvas = None;
        }
    }
}

fn composite_gif_frame(
    canvas: &mut [u8],
    canvas_w: u32,
    canvas_h: u32,
    f: &gif::Frame<'_>,
) -> Option<(DisposalMethod, usize, usize, usize, usize)> {
    let width = f.width as usize;
    let height = f.height as usize;
    if width == 0
        || f.left as u32 + f.width as u32 > canvas_w
        || f.top as u32 + f.height as u32 > canvas_h
    {
        return None;
    }
    let w = canvas_w as usize;
    for (y, row) in f.buffer.chunks_exact(width * 4).enumerate() {
        let i = ((y + f.top as usize) * w + f.left as usize) * 4;
        for (dst, src) in canvas
            .get_mut(i..i + width * 4)?
            .chunks_exact_mut(4)
            .zip(row.chunks_exact(4))
        {
            if src[3] != 0 {
                dst.copy_from_slice(src);
            }
        }
    }
    Some((f.dispose, f.left as usize, f.top as usize, width, height))
}

impl GifStream {
    fn step(&mut self) -> Option<(&[u8], Duration)> {
        if self.finished {
            return None;
        }
        let mut looped = false;
        loop {
            let dec = self.decoder.as_mut()?;
            match dec.read_next_frame() {
                Ok(Some(f)) => {
                    apply_gif_dispose(
                        &mut self.canvas,
                        &mut self.prev_canvas,
                        self.pending_dispose.take(),
                        self.src_w as usize,
                    );
                    if f.dispose == DisposalMethod::Previous {
                        self.prev_canvas = Some(self.canvas.clone());
                    }
                    self.pending_dispose =
                        composite_gif_frame(&mut self.canvas, self.src_w, self.src_h, f);
                    self.pending_dispose?;
                    convert_to_bgra(
                        &self.canvas,
                        self.src_w,
                        self.src_h,
                        4,
                        &mut self.out,
                        self.out_w,
                        self.out_h,
                    );
                    self.current_delay = normalize_gif_delay(f.delay);
                    return Some((&self.out, self.current_delay));
                }
                Ok(None) => {
                    if looped {
                        self.finished = true;
                        return None;
                    }
                    match self.repeat {
                        RepeatMode::Finite(0) => {
                            self.finished = true;
                            return None;
                        }
                        RepeatMode::Finite(n) => self.repeat = RepeatMode::Finite(n - 1),
                        RepeatMode::Forever => {}
                    }
                    self.canvas.fill(0);
                    self.prev_canvas = None;
                    self.pending_dispose = None;
                    self.decoder = open_gif(self.raw.clone());
                    looped = true;
                }
                Err(_) => {
                    self.finished = true;
                    return None;
                }
            }
        }
    }
}

impl WebpStream {
    fn step(&mut self) -> Option<(&[u8], Duration)> {
        if self.finished {
            return None;
        }
        let mut looped = false;
        loop {
            match self.decoder.read_frame(&mut self.raw_frame) {
                Ok(delay_ms) => {
                    convert_to_bgra(
                        &self.raw_frame,
                        self.src_w,
                        self.src_h,
                        self.channels,
                        &mut self.out,
                        self.out_w,
                        self.out_h,
                    );
                    self.current_delay = normalize_webp_delay(delay_ms);
                    return Some((&self.out, self.current_delay));
                }
                Err(DecodingError::NoMoreFrames) => {
                    if looped {
                        self.finished = true;
                        return None;
                    }
                    match self.repeat {
                        RepeatMode::Finite(0) => {
                            self.finished = true;
                            return None;
                        }
                        RepeatMode::Finite(n) => self.repeat = RepeatMode::Finite(n - 1),
                        RepeatMode::Forever => {}
                    }
                    self.decoder.reset_animation();
                    looped = true;
                }
                Err(_) => {
                    self.finished = true;
                    return None;
                }
            }
        }
    }
}

fn is_gif(data: &[u8]) -> bool {
    data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a")
}

fn is_webp(data: &[u8]) -> bool {
    data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP"
}

fn decode_gif_page(data: &[u8], limit: u32) -> Option<DecodedPage> {
    let mut dec = open_gif(data.to_vec())?;
    let src_w = dec.width() as u32;
    let src_h = dec.height() as u32;
    let (out_w, out_h) = scaled_size(src_w, src_h, limit)?;
    let src_bytes = (src_w as usize).checked_mul(src_h as usize)?.checked_mul(4)?;
    if src_bytes > MAX_FRAME_BYTES {
        return None;
    }
    let out_bytes = out_w as usize * out_h as usize * 4;
    let repeat = match dec.repeat() {
        Repeat::Infinite => RepeatMode::Forever,
        Repeat::Finite(n) => RepeatMode::Finite(n as u32),
    };

    let mut canvas = vec![0u8; src_bytes];
    let mut prev_canvas = None;
    let mut frame0_out = vec![0u8; out_bytes];

    let (mut pending_dispose, delay0) = {
        let f = dec.read_next_frame().ok()??;
        if f.dispose == DisposalMethod::Previous {
            prev_canvas = Some(canvas.clone());
        }
        let dispose = composite_gif_frame(&mut canvas, src_w, src_h, f)?;
        convert_to_bgra(&canvas, src_w, src_h, 4, &mut frame0_out, out_w, out_h);
        (Some(dispose), normalize_gif_delay(f.delay))
    };

    // Peek if a second frame exists; if not, return static page without a Clip.
    let mut first_stream_out = vec![0u8; out_bytes];
    let delay1 = match dec.read_next_frame().ok()? {
        None => {
            return Some(DecodedPage {
                data: frame0_out,
                width: out_w,
                height: out_h,
                native: (src_w, src_h),
                clip: None,
            });
        }
        Some(f) => {
            apply_gif_dispose(&mut canvas, &mut prev_canvas, pending_dispose.take(), src_w as usize);
            if f.dispose == DisposalMethod::Previous {
                prev_canvas = Some(canvas.clone());
            }
            pending_dispose = composite_gif_frame(&mut canvas, src_w, src_h, f);
            pending_dispose?;
            convert_to_bgra(&canvas, src_w, src_h, 4, &mut first_stream_out, out_w, out_h);
            normalize_gif_delay(f.delay)
        }
    };

    // Try caching all frames if within budget; otherwise fall back to streaming mode.
    let mut cached = CachedClip {
        frames: Vec::new(),
        index: 0,
        repeat,
        bytes: 0,
    };
    let mut use_cache = out_bytes * 2 <= CACHE_BUDGET && reserve_cache(out_bytes * 2);
    if use_cache {
        cached.bytes = out_bytes * 2;
        cached.frames.push((frame0_out.clone(), delay0));
        cached.frames.push((first_stream_out, delay1));
        loop {
            match dec.read_next_frame().ok()? {
                None => break,
                Some(f) => {
                    if cached.frames.len() >= CACHE_MAX_FRAMES
                        || cached.bytes + out_bytes > CACHE_BUDGET
                        || !reserve_cache(out_bytes)
                    {
                        use_cache = false;
                        break;
                    }
                    cached.bytes += out_bytes;
                    apply_gif_dispose(
                        &mut canvas,
                        &mut prev_canvas,
                        pending_dispose.take(),
                        src_w as usize,
                    );
                    if f.dispose == DisposalMethod::Previous {
                        prev_canvas = Some(canvas.clone());
                    }
                    pending_dispose = composite_gif_frame(&mut canvas, src_w, src_h, f);
                    pending_dispose?;
                    let mut buf = vec![0u8; out_bytes];
                    convert_to_bgra(&canvas, src_w, src_h, 4, &mut buf, out_w, out_h);
                    cached.frames.push((buf, normalize_gif_delay(f.delay)));
                }
            }
        }
    }

    if use_cache {
        return Some(DecodedPage {
            data: frame0_out,
            width: out_w,
            height: out_h,
            native: (src_w, src_h),
            clip: Some(Clip {
                source: Source::Cached(cached),
                next: None,
                stride: out_w * 4,
            }),
        });
    }
    drop(cached);

    // Streaming mode: re-open fresh decoder and advance past frame 0 (already in frame0_out).
    let raw = data.to_vec();
    let mut stream_dec = open_gif(raw.clone())?;
    let mut stream_canvas = vec![0u8; src_bytes];
    let mut stream_prev = None;
    let stream_dispose = {
        let f = stream_dec.read_next_frame().ok()??;
        if f.dispose == DisposalMethod::Previous {
            stream_prev = Some(stream_canvas.clone());
        }
        composite_gif_frame(&mut stream_canvas, src_w, src_h, f)?
    };
    Some(DecodedPage {
        data: frame0_out,
        width: out_w,
        height: out_h,
        native: (src_w, src_h),
        clip: Some(Clip {
            source: Source::GifStream(Box::new(GifStream {
                raw,
                decoder: Some(stream_dec),
                src_w,
                src_h,
                out_w,
                out_h,
                canvas: stream_canvas,
                prev_canvas: stream_prev,
                pending_dispose: Some(stream_dispose),
                out: vec![0u8; out_bytes],
                repeat,
                current_delay: delay0,
                finished: false,
            })),
            next: None,
            stride: out_w * 4,
        }),
    })
}

fn decode_webp_page(data: &[u8], limit: u32) -> Option<DecodedPage> {
    let mut dec = WebPDecoder::new(Cursor::new(data.to_vec())).ok()?;
    dec.set_memory_limit(MAX_FRAME_BYTES);
    if !dec.is_animated() || dec.num_frames() <= 1 {
        return None;
    }
    let (src_w, src_h) = dec.dimensions();
    let (out_w, out_h) = scaled_size(src_w, src_h, limit)?;
    let channels = if dec.has_alpha() { 4 } else { 3 };
    let raw_size = dec.output_buffer_size()?;
    if raw_size > MAX_FRAME_BYTES {
        return None;
    }
    let out_bytes = out_w as usize * out_h as usize * 4;
    let num_frames = dec.num_frames() as usize;
    let repeat = match dec.loop_count() {
        LoopCount::Forever => RepeatMode::Forever,
        LoopCount::Times(n) => RepeatMode::Finite((n.get() as u32).saturating_sub(1)),
    };

    let mut raw_frame = vec![0u8; raw_size];
    let delay0 = normalize_webp_delay(dec.read_frame(&mut raw_frame).ok()?);
    let mut frame0_out = vec![0u8; out_bytes];
    convert_to_bgra(
        &raw_frame,
        src_w,
        src_h,
        channels,
        &mut frame0_out,
        out_w,
        out_h,
    );

    let total_cache = num_frames.saturating_mul(out_bytes);
    if num_frames <= CACHE_MAX_FRAMES && total_cache <= CACHE_BUDGET && reserve_cache(total_cache) {
        let mut cached = CachedClip {
            frames: Vec::with_capacity(num_frames),
            index: 0,
            repeat,
            bytes: total_cache,
        };
        cached.frames.push((frame0_out.clone(), delay0));
        loop {
            match dec.read_frame(&mut raw_frame) {
                Ok(ms) => {
                    let mut buf = vec![0u8; out_bytes];
                    convert_to_bgra(&raw_frame, src_w, src_h, channels, &mut buf, out_w, out_h);
                    cached.frames.push((buf, normalize_webp_delay(ms)));
                }
                Err(DecodingError::NoMoreFrames) => break,
                Err(_) => return None,
            }
        }
        if cached.frames.len() <= 1 {
            return Some(DecodedPage {
                data: frame0_out,
                width: out_w,
                height: out_h,
                native: (src_w, src_h),
                clip: None,
            });
        }
        return Some(DecodedPage {
            data: frame0_out,
            width: out_w,
            height: out_h,
            native: (src_w, src_h),
            clip: Some(Clip {
                source: Source::Cached(cached),
                next: None,
                stride: out_w * 4,
            }),
        });
    }

    // Streaming mode: keep decoder positioned right after frame 0.
    Some(DecodedPage {
        data: frame0_out,
        width: out_w,
        height: out_h,
        native: (src_w, src_h),
        clip: Some(Clip {
            source: Source::WebpStream(Box::new(WebpStream {
                decoder: dec,
                src_w,
                src_h,
                out_w,
                out_h,
                channels,
                raw_frame,
                out: vec![0u8; out_bytes],
                repeat,
                current_delay: delay0,
                finished: false,
            })),
            next: None,
            stride: out_w * 4,
        }),
    })
}

pub fn decode_page(data: &[u8], limit: u32) -> Option<DecodedPage> {
    if is_gif(data) {
        decode_gif_page(data, limit)
    } else if is_webp(data) {
        decode_webp_page(data, limit)
    } else {
        None
    }
}

pub fn decode_static_webp(data: &[u8], limit: u32) -> Option<DecodedPage> {
    if !is_webp(data) {
        return None;
    }
    let mut dec = WebPDecoder::new(Cursor::new(data)).ok()?;
    dec.set_memory_limit(MAX_FRAME_BYTES);
    let (src_w, src_h) = dec.dimensions();
    let (out_w, out_h) = scaled_size(src_w, src_h, limit)?;
    let channels = if dec.has_alpha() { 4 } else { 3 };
    let raw_size = dec.output_buffer_size()?;
    if raw_size > MAX_FRAME_BYTES {
        return None;
    }
    let mut raw = vec![0u8; raw_size];
    dec.read_image(&mut raw).ok()?;
    let mut out = vec![0u8; out_w as usize * out_h as usize * 4];
    convert_to_bgra(&raw, src_w, src_h, channels, &mut out, out_w, out_h);
    Some(DecodedPage {
        data: out,
        width: out_w,
        height: out_h,
        native: (src_w, src_h),
        clip: None,
    })
}

impl Clip {
    pub fn tick(&mut self, now: Instant) -> (Option<&[u8]>, Option<u32>) {
        match &mut self.source {
            Source::Cached(c) => {
                let mut changed = false;
                if self.next.is_some_and(|t| t <= now) {
                    if c.index + 1 == c.frames.len() {
                        match c.repeat {
                            RepeatMode::Finite(0) => return (None, None),
                            RepeatMode::Finite(n) => c.repeat = RepeatMode::Finite(n - 1),
                            RepeatMode::Forever => {}
                        }
                        c.index = 0;
                    } else {
                        c.index += 1;
                    }
                    changed = true;
                    self.next = None;
                }
                let (bytes, delay) = &c.frames[c.index];
                let due = *self.next.get_or_insert(now + *delay);
                (
                    changed.then_some(bytes.as_slice()),
                    Some((due.saturating_duration_since(now)).as_millis().max(1) as u32),
                )
            }
            Source::GifStream(s) => {
                if self.next.is_none() {
                    let due = now + s.current_delay;
                    self.next = Some(due);
                    return (
                        None,
                        Some((due.saturating_duration_since(now)).as_millis().max(1) as u32),
                    );
                }
                if self.next.is_some_and(|t| t <= now) {
                    if let Some((frame, delay)) = s.step() {
                        let due = now + delay;
                        self.next = Some(due);
                        return (
                            Some(frame),
                            Some((due.saturating_duration_since(now)).as_millis().max(1) as u32),
                        );
                    }
                    self.next = None;
                    return (None, None);
                }
                let due = self.next.unwrap();
                (
                    None,
                    Some((due.saturating_duration_since(now)).as_millis().max(1) as u32),
                )
            }
            Source::WebpStream(s) => {
                if self.next.is_none() {
                    let due = now + s.current_delay;
                    self.next = Some(due);
                    return (
                        None,
                        Some((due.saturating_duration_since(now)).as_millis().max(1) as u32),
                    );
                }
                if self.next.is_some_and(|t| t <= now) {
                    if let Some((frame, delay)) = s.step() {
                        let due = now + delay;
                        self.next = Some(due);
                        return (
                            Some(frame),
                            Some((due.saturating_duration_since(now)).as_millis().max(1) as u32),
                        );
                    }
                    self.next = None;
                    return (None, None);
                }
                let due = self.next.unwrap();
                (
                    None,
                    Some((due.saturating_duration_since(now)).as_millis().max(1) as u32),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_gif(w: u16, h: u16, frames: usize, repeat: Repeat) -> Vec<u8> {
        let mut buf = vec![];
        {
            let mut e = gif::Encoder::new(&mut buf, w, h, &[255, 0, 0, 0, 255, 0]).unwrap();
            e.set_repeat(repeat).unwrap();
            for i in 0..frames {
                let mut f = gif::Frame {
                    width: w,
                    height: h,
                    buffer: vec![(i % 2) as u8; w as usize * h as usize].into(),
                    delay: 5,
                    ..Default::default()
                };
                if w == 2 && h == 1 && frames == 2 {
                    f.width = 1;
                    f.height = 1;
                    f.left = i as u16;
                    f.buffer = vec![i as u8].into();
                }
                e.write_frame(&f).unwrap();
            }
        }
        buf
    }

    fn make_webp_chunk(fourcc: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + payload.len() + 1);
        out.extend_from_slice(fourcc);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            out.push(0);
        }
        out
    }

    fn encode_vp8l_chunk(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
        let mut webp = Vec::new();
        image_webp::WebPEncoder::new(&mut webp)
            .encode(rgba, w, h, image_webp::ColorType::Rgba8)
            .unwrap();
        // Extract the VP8L chunk inside the RIFF container (starts at offset 12).
        webp[12..].to_vec()
    }

    fn make_animated_webp(w: u32, h: u32, frames: &[(Vec<u8>, u32)], loops: u16) -> Vec<u8> {
        let mut body = Vec::new();
        // VP8X: flags = alpha (0x10) | animation (0x02) = 0x12
        let mut vp8x = [0u8; 10];
        vp8x[0] = 0x12;
        let wm1 = w - 1;
        let hm1 = h - 1;
        vp8x[4..7].copy_from_slice(&wm1.to_le_bytes()[..3]);
        vp8x[7..10].copy_from_slice(&hm1.to_le_bytes()[..3]);
        body.extend_from_slice(&make_webp_chunk(b"VP8X", &vp8x));

        // ANIM: bg_color (BGRA) + loop_count
        let mut anim = [0u8; 6];
        anim[4..6].copy_from_slice(&loops.to_le_bytes());
        body.extend_from_slice(&make_webp_chunk(b"ANIM", &anim));

        for (rgba, dur_ms) in frames {
            let mut anmf = Vec::new();
            anmf.extend_from_slice(&[0, 0, 0]); // x = 0
            anmf.extend_from_slice(&[0, 0, 0]); // y = 0
            anmf.extend_from_slice(&wm1.to_le_bytes()[..3]);
            anmf.extend_from_slice(&hm1.to_le_bytes()[..3]);
            anmf.extend_from_slice(&dur_ms.to_le_bytes()[..3]);
            anmf.push(0x02); // do not blend (replace), no dispose
            anmf.extend_from_slice(&encode_vp8l_chunk(w, h, rgba));
            body.extend_from_slice(&make_webp_chunk(b"ANMF", &anmf));
        }

        let mut riff = Vec::with_capacity(12 + body.len());
        riff.extend_from_slice(b"RIFF");
        riff.extend_from_slice(&((4 + body.len()) as u32).to_le_bytes());
        riff.extend_from_slice(b"WEBP");
        riff.extend_from_slice(&body);
        riff
    }

    #[test]
    fn gif_frames() {
        let buf = make_gif(2, 1, 2, Repeat::Finite(0));
        let page = decode_page(&buf, 640).unwrap();
        assert_eq!((page.width, page.height), (2, 1));
        assert_eq!(page.data, [0, 0, 255, 255, 0, 0, 0, 0]);
        let mut c = page.clip.unwrap();
        let now = Instant::now();
        assert_eq!(c.tick(now).1, Some(50));
        assert_eq!(
            c.tick(now + Duration::from_millis(50)).0.unwrap(),
            [0, 0, 255, 255, 0, 255, 0, 255]
        );
    }

    #[test]
    fn scaled_gif_still_animates() {
        let buf = make_gif(8, 4, 2, Repeat::Infinite);
        let page = decode_page(&buf, 4).unwrap();
        assert_eq!(page.native, (8, 4));
        assert_eq!((page.width, page.height), (4, 2));
        let mut c = page.clip.unwrap();
        let now = Instant::now();
        assert_eq!(c.tick(now).1, Some(50));
        let f1 = c.tick(now + Duration::from_millis(50)).0.unwrap();
        assert_eq!(f1.len(), 4 * 2 * 4);
        assert_eq!(&f1[..4], &[0, 255, 0, 255]);
    }

    #[test]
    fn long_gif_uses_streaming_and_loops() {
        let buf = make_gif(2, 2, CACHE_MAX_FRAMES + 2, Repeat::Infinite);
        let page = decode_page(&buf, 640).unwrap();
        let mut c = page.clip.unwrap();
        assert!(matches!(c.source, Source::GifStream(_)));
        let now = Instant::now();
        assert_eq!(c.tick(now).1, Some(50));
        let f1 = c.tick(now + Duration::from_millis(50)).0.unwrap();
        assert_eq!(&f1[..4], &[0, 255, 0, 255]);
    }

    #[test]
    fn animated_webp_decodes_premultiplied_frames() {
        // Frame 0: semi-transparent red (200, 0, 0, 128) -> premul BGRA (0, 0, 100, 128)
        // Frame 1: opaque green (0, 255, 0, 255) -> BGRA (0, 255, 0, 255)
        let f0 = vec![200, 0, 0, 128, 200, 0, 0, 128, 200, 0, 0, 128, 200, 0, 0, 128];
        let f1 = vec![0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255];
        let buf = make_animated_webp(2, 2, &[(f0, 60), (f1, 80)], 0);
        let page = decode_page(&buf, 640).unwrap();
        assert_eq!((page.width, page.height), (2, 2));
        assert_eq!(&page.data[..4], &[0, 0, 100, 128]);
        let mut c = page.clip.unwrap();
        let now = Instant::now();
        assert_eq!(c.tick(now).1, Some(60));
        let (frame, next) = c.tick(now + Duration::from_millis(60));
        assert_eq!(next, Some(80));
        assert_eq!(&frame.unwrap()[..4], &[0, 255, 0, 255]);
        // Loops back to frame 0
        let (looped, _) = c.tick(now + Duration::from_millis(140));
        assert_eq!(&looped.unwrap()[..4], &[0, 0, 100, 128]);
    }

    #[test]
    fn static_webp_has_no_clip() {
        let mut webp = Vec::new();
        image_webp::WebPEncoder::new(&mut webp)
            .encode(&[10, 20, 30, 255], 1, 1, image_webp::ColorType::Rgba8)
            .unwrap();
        assert!(decode_page(&webp, 640).is_none());
        let st = decode_static_webp(&webp, 640).unwrap();
        assert!(st.clip.is_none());
        assert_eq!(st.data, [30, 20, 10, 255]);
    }
}
