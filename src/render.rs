use super::*;
use std::collections::HashMap;
use windows::Win32::Graphics::{
    Direct2D::{Common::*, *},
    DirectWrite::*,
    Imaging::*,
};
use windows_numerics::Vector2;

pub const BG: u32 = 0x0d1117;
pub const PANEL: u32 = 0x161b22;
pub const HOVER: u32 = 0x21262d;
pub const BORDER: u32 = 0x30363d;
pub const TEXT: u32 = 0xe6edf3;
pub const DIM: u32 = 0x8b949e;
pub const ATTENTION: u32 = 0xd29922;
pub const DANGER_BG: u32 = 0x49232a;
pub const DANGER_HOVER: u32 = 0x702c34;
pub const BLUE: u32 = 0x58a6ff;

pub const INSET: u32 = 0x010409;
pub const ACCENT_SOFT: u32 = 0x14283e;
pub const BG_BGR: u32 = 0x17110d;
pub const ACCENT_SOFT_HOVER: u32 = 0x1b3959;
pub const ACCENT: u32 = 0x1f6feb;
pub const SELECTED: u32 = 0x224569;
pub const SELECTED_HOVER: u32 = 0x285583;
pub const ACCENT_HOVER: u32 = 0x388bfd;
pub const SUCCESS_FG: u32 = 0x3fb950;
pub const SCROLLBAR: u32 = 0x6e7681;
pub const DANGER_PRESSED: u32 = 0xb62324;
pub const DANGER_FILL: u32 = 0xda3633;
pub const ORANGE: u32 = 0xf0883e;
pub const TEXT_BGR: u32 = 0xf3ede6;
pub const DANGER: u32 = 0xf85149;
pub const WHITE: u32 = 0xffffff;

fn color(c: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((c >> 16) & 255) as f32 / 255.,
        g: ((c >> 8) & 255) as f32 / 255.,
        b: (c & 255) as f32 / 255.,
        a: 1.,
    }
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
pub fn page_pixels(data: &[u8], limit: u32) -> Option<Pixels> {
    let mut px = pixels(data, limit)?;
    if data.starts_with(b"GIF") && limit > 360 {
        px.clip = animation::Clip::decode(data, px.size.width, px.size.height);
    }
    Some(px)
}
pub struct Pixels {
    clip: Option<animation::Clip>,
    data: Vec<u8>,
    size: D2D_SIZE_U,
    pub native: (u32, u32),
}
pub fn bytes(id: usize, path: Option<&Path>) -> Option<std::borrow::Cow<'static, [u8]>> {
    if let Some(dir) = path {
        let file = ehviewer_native::download::spider::IMAGE_EXTS
            .iter()
            .map(|ext| dir.join(format!("{:08}.{ext}", id + 1)))
            .find(|p| p.symlink_metadata().is_ok_and(|m| m.is_file()))?;
        if !file.metadata().is_ok_and(|m| m.len() <= 32 * 1024 * 1024) {
            return None;
        }
        Some(std::borrow::Cow::Owned(std::fs::read(file).ok()?))
    } else {
        Some(std::borrow::Cow::Borrowed(COVERS[id % 12]))
    }
}
pub fn pixels(data: &[u8], limit: u32) -> Option<Pixels> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
        let result = CoCreateInstance::<_, IWICImagingFactory>(
            &CLSID_WICImagingFactory,
            None,
            CLSCTX_INPROC_SERVER,
        )
        .ok()
        .and_then(|wic| decode(&wic, data, limit).ok());
        CoUninitialize();
        result
    }
}
#[derive(Hash, Eq, PartialEq, Clone, Copy, Debug)]
pub enum BitmapKey {
    Demo(usize),
    Cover(usize),
    Detail,
    Page(usize),
    Thumb(usize),
}
// COM resources are owned by the UI thread. Drawing borrows them only for
// synchronous calls. Pixels are created by the decoder with matching stride.
pub struct Painter {
    rt: ID2D1HwndRenderTarget,
    pub copies: RefCell<Vec<(f32, f32, f32, f32, String)>>,
    dw: IDWriteFactory,
    brush: ID2D1SolidColorBrush,
    fonts: HashMap<u32, IDWriteTextFormat>,
    wic: IWICImagingFactory,
    maps: HashMap<BitmapKey, ID2D1Bitmap>,
    clips: HashMap<usize, animation::Clip>,
}
impl Painter {
    pub unsafe fn new(hwnd: HWND, w: u32, h: u32, dpi: u32) -> Result<Self> {
        let f: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let rt = f.CreateHwndRenderTarget(
            &D2D1_RENDER_TARGET_PROPERTIES {
                dpiX: dpi as _,
                dpiY: dpi as _,
                ..Default::default()
            },
            &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U {
                    width: w,
                    height: h,
                },
                ..Default::default()
            },
        )?;
        let brush = rt.CreateSolidColorBrush(&color(TEXT), None)?;
        let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut fonts = HashMap::new();
        for size in [10, 11, 12, 13, 14, 15, 16, 20, 22, 24, 26, 32, 113] {
            let face = if size == 24 {
                w!("Segoe Fluent Icons")
            } else {
                w!("Segoe UI")
            };
            let fmt = dw.CreateTextFormat(
                face,
                None,
                if matches!(size, 22 | 20 | 15 | 113) {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                if size == 113 { 13. } else { size as f32 },
                w!("zh-CN"),
            )?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            if size != 24 {
                let sign = dw.CreateEllipsisTrimmingSign(&fmt)?;
                fmt.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &sign,
                )?;
            }
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            fonts.insert(size, fmt);
        }
        Ok(Self {
            rt,
            copies: Default::default(),
            dw,
            brush,
            fonts,
            wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
            maps: HashMap::new(),
            clips: HashMap::new(),
        })
    }
    pub fn copy_zone(&self, x: f32, y: f32, w: f32, h: f32, t: &str) {
        self.copies.borrow_mut().push((x, y, w, h, t.into()));
    }
    pub fn wrap(&self, text: &str, width: f32, size: u32) -> Vec<String> {
        unsafe {
            let utf: Vec<_> = text.encode_utf16().collect();
            if utf.is_empty() {
                return Vec::new();
            }
            if let Ok(layout) = self
                .dw
                .CreateTextLayout(&utf, &self.fonts[&size], width, 100000.)
            {
                let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
                let mut m = DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    let mut rows = vec![DWRITE_LINE_METRICS::default(); m.lineCount as usize];
                    let mut actual = 0;
                    if layout.GetLineMetrics(Some(&mut rows), &mut actual).is_ok() {
                        let mut start = 0;
                        return rows
                            .into_iter()
                            .take(actual as usize)
                            .map(|r| {
                                let end = start + r.length as usize;
                                let line = String::from_utf16_lossy(
                                    &utf[start..end - r.newlineLength as usize],
                                );
                                start = end;
                                line
                            })
                            .collect();
                    }
                }
            }
            text.lines().map(str::to_owned).collect()
        }
    }
    pub fn end(&self) -> Result<()> {
        unsafe { self.rt.EndDraw(None, None) }
    }
    pub fn translate(&self, x: f32, y: f32) {
        unsafe {
            self.rt
                .SetTransform(&windows_numerics::Matrix3x2::translation(x, y))
        }
    }
    pub fn begin(&self) {
        unsafe {
            self.copies.borrow_mut().clear();
            self.rt.BeginDraw();
            self.rt.Clear(Some(&color(BG)));
        }
    }
    pub fn checkbox(&self, x: f32, y: f32, on: bool) {
        self.block(
            x,
            y,
            14.,
            14.,
            3.,
            if on { BLUE } else { BG },
            if on { BLUE } else { BORDER },
        );
        if on {
            self.line(x + 3., y + 7., x + 6., y + 10., WHITE, 1.6);
            self.line(x + 6., y + 10., x + 11., y + 4., WHITE, 1.6)
        }
    }
    pub fn two_lines(&self, text: &str, width: f32, size: u32) -> Vec<String> {
        let mut lines = self.wrap(text, width, size);
        if lines.len() > 2 {
            lines[1] = lines[1..].concat();
            lines.truncate(2)
        }
        lines
    }
    pub fn measure(&self, t: &str, size: u32) -> f32 {
        unsafe {
            let utf: Vec<_> = t.encode_utf16().collect();
            let mut m = DWRITE_TEXT_METRICS::default();
            if let Ok(layout) = self
                .dw
                .CreateTextLayout(&utf, &self.fonts[&size], 100000., 10000.)
            {
                if layout.GetMetrics(&mut m).is_ok() {
                    return m.widthIncludingTrailingWhitespace;
                }
            }
            0.
        }
    }
    pub fn overlay(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: u32, alpha: f32) {
        unsafe {
            let mut shade = color(c);
            shade.a = alpha;
            self.brush.SetColor(&shade);
            self.rt.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect(x, y, w, h),
                    radiusX: r,
                    radiusY: r,
                },
                &self.brush,
            );
        }
    }
    pub fn shade(&self, w: f32, h: f32) {
        unsafe {
            let mut shade = color(INSET);
            shade.a = 0.68;
            self.brush.SetColor(&shade);
            self.rt.FillRectangle(&rect(0., 0., w, h), &self.brush);
        }
    }
    pub fn block(&self, x: f32, y: f32, w: f32, h: f32, r: f32, c: u32, edge: u32) {
        unsafe {
            let shape = D2D1_ROUNDED_RECT {
                rect: rect(x + 0.5, y + 0.5, w - 1., h - 1.),
                radiusX: r,
                radiusY: r,
            };
            self.brush.SetColor(&color(c));
            self.rt.FillRoundedRectangle(&shape, &self.brush);
            if edge != 0 {
                self.brush.SetColor(&color(edge));
                self.rt.DrawRoundedRectangle(&shape, &self.brush, 1., None);
            }
        }
    }
    pub fn line(&self, x: f32, y: f32, x2: f32, y2: f32, c: u32, t: f32) {
        unsafe {
            self.brush.SetColor(&color(c));
            self.rt.DrawLine(
                Vector2 { X: x, Y: y },
                Vector2 { X: x2, Y: y2 },
                &self.brush,
                t,
                None,
            );
        }
    }
    pub fn txt(&self, x: f32, y: f32, w: f32, h: f32, s: &str, size: u32, c: u32, center: bool) {
        unsafe {
            let f = &self.fonts[&size];
            let _ = f.SetTextAlignment(if center {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            });
            self.brush.SetColor(&color(c));
            self.rt.DrawText(
                &s.encode_utf16().collect::<Vec<_>>(),
                f,
                &rect(x, y, w, h),
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}
unsafe fn decode(wic: &IWICImagingFactory, bytes: &[u8], limit: u32) -> Result<Pixels> {
    let stream = wic.CreateStream()?;
    stream.InitializeFromMemory(bytes)?;
    let decoder =
        wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)?;
    let frame = decoder.GetFrame(0)?;
    let (mut w, mut h) = (0, 0);
    frame.GetSize(&mut w, &mut h)?;
    if w == 0 || h == 0 || w > 32768 || h > 32768 {
        return Err(Error::from_hresult(E_INVALIDARG));
    }
    let scaler = wic.CreateBitmapScaler()?;
    let scale = (limit as f64 / w.max(h) as f64).min(1.);
    scaler.Initialize(
        &frame,
        ((w as f64 * scale) as u32).max(1),
        ((h as f64 * scale) as u32).max(1),
        WICBitmapInterpolationModeLinear,
    )?;
    let cv = wic.CreateFormatConverter()?;
    cv.Initialize(
        &scaler,
        &GUID_WICPixelFormat32bppPBGRA,
        WICBitmapDitherTypeNone,
        None,
        0.,
        WICBitmapPaletteTypeCustom,
    )?;
    let mut size = D2D_SIZE_U::default();
    cv.GetSize(&mut size.width, &mut size.height)?;
    let stride = 4 * size.width;
    let mut data = vec![0; (stride * size.height) as usize];
    cv.CopyPixels(std::ptr::null(), stride, &mut data)?;
    Ok(Pixels {
        clip: None,
        data,
        size,
        native: (w, h),
    })
}
impl Painter {
    unsafe fn upload(&self, p: Pixels) -> Result<ID2D1Bitmap> {
        self.rt.CreateBitmap(
            p.size,
            Some(p.data.as_ptr().cast()),
            p.size.width * 4,
            &D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
            },
        )
    }

    pub fn nav(&self, i: usize, on: bool, y: f32) {
        unsafe {
            const PATHS: &[&[&[(f32, f32)]]] = include!("nav_paths.rs");
            let c = if on { TEXT } else { DIM };
            let scale = 22. / 24.;
            let point = |(x, v): (f32, f32)| Vector2 {
                X: 15. + scale * x,
                Y: y + 9. + v * scale,
            };
            self.brush.SetColor(&color(c));
            for path in PATHS[i] {
                for pair in path.windows(2) {
                    self.rt
                        .DrawLine(point(pair[0]), point(pair[1]), &self.brush, 1.7, None);
                }
                for &v in *path {
                    self.rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: point(v),
                            radiusX: 0.85,
                            radiusY: 0.85,
                        },
                        &self.brush,
                    );
                }
            }
            if i == 3 {
                self.rt.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: point((12., 12.)),
                        radiusX: 2.75,
                        radiusY: 2.75,
                    },
                    &self.brush,
                    1.7,
                    None,
                );
            }
        }
    }
    pub fn picture(
        &mut self,
        key: BitmapKey,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        cover: Option<&Vec<u8>>,
        contain: bool,
    ) {
        let (key, data) = match (key, cover) {
            (key, Some(data)) => (key, data.as_slice()),
            (BitmapKey::Cover(i), None) => {
                let i = i % COVERS.len();
                (BitmapKey::Demo(i), COVERS[i])
            }
            _ => return,
        };
        if !self.maps.contains_key(&key) {
            let Ok(b) = (unsafe { decode(&self.wic, data, 640).and_then(|px| self.upload(px)) })
            else {
                return;
            };
            self.maps.insert(key, b);
        }
        self.fitted(key, x, y, w, h, None, contain);
    }
    pub fn fitted(
        &self,
        key: BitmapKey,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        crop: Option<[f32; 4]>,
        contain: bool,
    ) {
        let Some(b) = self.maps.get(&key) else { return };
        let s = unsafe { b.GetSize() };
        let Some(([dx, dy, dw, dh], src)) = fit_image(
            s.width,
            s.height,
            w,
            h,
            crop.unwrap_or([0., 0., 1., 1.]),
            contain,
        ) else {
            return;
        };
        self.bitmap(key, x + dx, y + dy, dw, dh, Some(src), 0, false)
    }
    pub fn rounded_mask(&self, x: f32, y: f32, w: f32, h: f32, bg: u32) {
        unsafe {
            self.rt
                .PushAxisAlignedClip(&rect(x, y, w, h), D2D1_ANTIALIAS_MODE_ALIASED);
            self.brush.SetColor(&color(bg));
            self.rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect(x - 4., y - 4., w + 8., h + 8.),
                    radiusX: 10.,
                    radiusY: 10.,
                },
                &self.brush,
                8.,
                None,
            );
            self.rt.PopAxisAlignedClip();
        }
    }
    pub fn ready(&self, id: BitmapKey) -> bool {
        self.maps.contains_key(&id)
    }
    pub fn retain_pages(&mut self, keep: impl Fn(usize) -> bool) {
        self.clips.retain(|k, _| keep(*k));
        self.maps
            .retain(|k, _| !matches!(k,BitmapKey::Page(i) if !keep(*i)))
    }
    pub fn animate(&mut self, i: usize, visible: usize) -> Option<u32> {
        let now = std::time::Instant::now();
        let mut next = None;
        for key in i..i + visible {
            if let (Some(b), Some(c)) = (
                self.maps.get(&BitmapKey::Page(key)),
                self.clips.get_mut(&key),
            ) {
                let stride = c.stride;
                let (frame, delay) = c.tick(now);
                if let Some(data) = frame {
                    let _ = unsafe { b.CopyFromMemory(None, data.as_ptr().cast(), stride) };
                }
                if let Some(d) = delay {
                    next = Some(next.unwrap_or(u32::MAX).min(d))
                }
            }
        }
        next
    }
    pub fn install(&mut self, key: BitmapKey, mut px: Pixels) -> bool {
        if let BitmapKey::Page(key) = key {
            self.clips.remove(&key);
            if let Some(c) = px.clip.take() {
                self.clips.insert(key, c);
            }
        }
        if let Ok(b) = unsafe { self.upload(px) } {
            self.maps.insert(key, b);
            true
        } else {
            false
        }
    }
    pub fn clip_from(&self, left: f32, y: f32, w: f32, h: f32) {
        unsafe {
            self.rt
                .PushAxisAlignedClip(&rect(left, y, w - left, h - y), D2D1_ANTIALIAS_MODE_ALIASED);
        }
    }
    pub fn ring(&self, x: f32, y: f32, pct: Option<u8>) {
        let r = if pct.is_some() { 30. } else { 22. };
        let offset = if pct.is_some() {
            0.
        } else {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .subsec_millis() as f32
                / 1000.
        };
        for i in 0..100 {
            let a = (offset + i as f32 / 100.) * std::f32::consts::TAU;
            let b = a + std::f32::consts::TAU / 100.;
            self.line(
                x + r * a.sin(),
                y - r * a.cos(),
                x + r * b.sin(),
                y - r * b.cos(),
                if i < pct.unwrap_or(26) { BLUE } else { BORDER },
                3.,
            );
        }
        if let Some(n) = pct {
            self.txt(
                x - r,
                y - 12.,
                r * 2.,
                24.,
                &format!("{n}%"),
                13,
                TEXT,
                true,
            )
        }
    }
    pub fn clip(&self, y: f32, w: f32, h: f32) {
        unsafe {
            self.rt
                .PushAxisAlignedClip(&rect(52., y, w - 52., h - y), D2D1_ANTIALIAS_MODE_ALIASED);
        }
    }
    pub fn unclip(&self) {
        unsafe { self.rt.PopAxisAlignedClip() }
    }
    pub fn bitmap(
        &self,
        key: BitmapKey,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        crop: Option<[f32; 4]>,
        rot: i32,
        flip: bool,
    ) {
        unsafe {
            let Some(b) = self.maps.get(&key) else { return };
            let size = b.GetSize();
            let src = crop.map(|[a, b, c, d]| {
                rect(
                    a * size.width,
                    b * size.height,
                    c * size.width,
                    d * size.height,
                )
            });
            let (cx, cy) = (x + w / 2., y + h / 2.);
            let (s, c) = (rot as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
            let f = if flip { -1. } else { 1. };
            let transform = windows_numerics::Matrix3x2 {
                M11: c * f,
                M12: s * f,
                M21: -s,
                M22: c,
                M31: cx - cx * c * f + cy * s,
                M32: cy - cx * s * f - cy * c,
            };
            self.rt.SetTransform(&transform);
            let (dw, dh) = if rot % 2 == 0 { (w, h) } else { (h, w) };
            self.rt.DrawBitmap(
                b,
                Some(&rect(cx - dw / 2., cy - dh / 2., dw, dh)),
                1.,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                src.as_ref().map(|r| r as *const _),
            );
            self.rt
                .SetTransform(&windows_numerics::Matrix3x2::identity());
        }
    }
    pub fn cover_edge(&self, x: f32, y: f32, w: f32, h: f32, c: u32) {
        unsafe {
            self.rt.PushAxisAlignedClip(
                &rect(x - 6., y - 6., w + 12., 20.),
                D2D1_ANTIALIAS_MODE_ALIASED,
            );
            self.brush.SetColor(&color(BG));
            self.rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect(x - 4., y - 4., w + 8., h + 8.),
                    radiusX: 14.,
                    radiusY: 14.,
                },
                &self.brush,
                8.,
                None,
            );
            self.rt.PopAxisAlignedClip();
            self.brush.SetColor(&color(c));
            self.rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: rect(x + 0.5, y + 0.5, w - 1., h - 1.),
                    radiusX: 10.,
                    radiusY: 10.,
                },
                &self.brush,
                1.,
                None,
            );
        }
    }
    pub fn clear_covers(&mut self) {
        self.maps.retain(|k, _| !matches!(k, BitmapKey::Cover(_)));
    }
    pub fn clear_tiles(&mut self) {
        self.maps.retain(|k, _| !matches!(k, BitmapKey::Thumb(_)))
    }
    pub fn clear_reader(&mut self) {
        self.clips.clear();
        self.maps
            .retain(|k, _| matches!(k, BitmapKey::Demo(_) | BitmapKey::Cover(_)))
    }
}
pub static COVERS: [&[u8]; 12] = [
    include_bytes!("../assets/0.jpg"),
    include_bytes!("../assets/1.jpg"),
    include_bytes!("../assets/2.jpg"),
    include_bytes!("../assets/3.jpg"),
    include_bytes!("../assets/4.jpg"),
    include_bytes!("../assets/5.jpg"),
    include_bytes!("../assets/6.jpg"),
    include_bytes!("../assets/7.jpg"),
    include_bytes!("../assets/8.jpg"),
    include_bytes!("../assets/9.jpg"),
    include_bytes!("../assets/10.jpg"),
    include_bytes!("../assets/11.jpg"),
];

fn fit_image(
    sw: f32,
    sh: f32,
    w: f32,
    h: f32,
    src: [f32; 4],
    contain: bool,
) -> Option<([f32; 4], [f32; 4])> {
    let [x, y, u, v] = src;
    if ![sw, sh, w, h, u, v]
        .iter()
        .all(|n| n.is_finite() && *n > 0.)
    {
        return None;
    }
    let (a, b) = (sw * u, sh * v);
    if contain {
        let scale = (w / a).min(h / b);
        let (dw, dh) = (a * scale, b * scale);
        return Some(([(w - dw) * 0.5, (h - dh) * 0.5, dw, dh], src));
    }
    let scale = (w / a).max(h / b);
    let (du, dv) = ((w / scale / sw).min(u), (h / scale / sh).min(v));
    Some((
        [0., 0., w, h],
        [x + (u - du) * 0.5, y + (v - dv) * 0.5, du, dv],
    ))
}
#[test]
fn thumbnails_preserve_aspect_and_sprite_bounds() {
    for (sw, sh) in [(1600., 500.), (800., 800.), (250., 1800.)] {
        for (w, h, contain) in [
            (210., 280., false),
            (56., 72., false),
            (31., 44., true),
            (132., 172., false),
        ] {
            for src in [[0., 0., 1., 1.], [0.25, 0.5, 0.25, 0.5]] {
                let ([l, t, dw, dh], [x, y, u, v]) = fit_image(sw, sh, w, h, src, contain).unwrap();
                assert!((dw / dh - sw * u / (sh * v)).abs() < 0.0001);
                assert!(
                    (2. * x + u - 2. * src[0] - src[2]).abs() < 0.0001
                        && (2. * y + v - 2. * src[1] - src[3]).abs() < 0.0001
                );
                assert!(u <= src[2] && v <= src[3]);
                if contain {
                    assert_eq!([x, y, u, v], src);
                    assert!((2. * l + dw - w).abs() < 0.001 && (2. * t + dh - h).abs() < 0.001)
                } else {
                    assert_eq!([dw, dh], [w, h])
                }
            }
        }
    }
    assert!(fit_image(0., 1., 1., 1., [0., 0., 1., 1.], false).is_none());
}

pub enum ButtonStyle {
    Standard { primary: bool },
    Settings { primary: bool },
    Queue { pill: bool, danger: bool },
}
impl Painter {
    pub fn button(&self, x: f32, y: f32, w: f32, text: &str, hot: bool, primary: bool) {
        self.draw_button(x, y, w, text, hot, ButtonStyle::Standard { primary })
    }
    pub fn draw_button(&self, x: f32, y: f32, w: f32, text: &str, hot: bool, style: ButtonStyle) {
        let (h, r, size, bg, edge, fg) = match style {
            ButtonStyle::Standard { primary } | ButtonStyle::Settings { primary } => {
                let standard = matches!(style, ButtonStyle::Standard { .. });
                let bg = match (primary, hot) {
                    (true, true) => ACCENT_HOVER,
                    (true, false) => ACCENT,
                    (false, true) => HOVER,
                    _ if standard => PANEL,
                    _ => BG,
                };
                (
                    34.,
                    if standard { 7. } else { 6. },
                    14,
                    bg,
                    if primary { 0 } else { BORDER },
                    if primary && standard { WHITE } else { TEXT },
                )
            }
            ButtonStyle::Queue { pill, danger } => {
                let bg = match (danger, hot) {
                    (true, true) => DANGER_HOVER,
                    (true, false) => DANGER_BG,
                    (false, true) => HOVER,
                    _ if pill => PANEL,
                    _ => BG,
                };
                (
                    31.,
                    if pill { 15. } else { 6. },
                    13,
                    bg,
                    if hot { DIM } else { BORDER },
                    if danger { DANGER } else { TEXT },
                )
            }
        };
        self.block(x, y, w, h, r, bg, edge);
        self.txt(x, y, w, h, text, size, fg, true)
    }
    pub fn draw_scrollbar(&self, x: f32, y: f32, height: f32, hot: bool) {
        self.block(x, y, 8., height, 4., if hot { DIM } else { SCROLLBAR }, 0)
    }
}
