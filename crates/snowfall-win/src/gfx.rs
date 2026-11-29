//! Direct3D 11 / Direct2D / DirectWrite / DirectComposition device stack
//! and the Direct2D implementation of the core `Canvas` trait.

use snowfall_core::canvas::{Align, Canvas, FontWeight, ImageData, ImageId, Paint, Path, PathCmd, Sprite, Stops, TextStyle};
use snowfall_core::math::{Color, Rect, Vec2};
use std::collections::HashMap;
use windows::core::{Interface, Result, HSTRING};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows_numerics::{Matrix3x2, Vector2};

/// 2D affine transform in Direct2D's row-vector convention.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub m: [f32; 6],
}

impl Affine {
    pub const IDENTITY: Affine = Affine { m: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] };
    pub fn translate(x: f32, y: f32) -> Self {
        Affine { m: [1.0, 0.0, 0.0, 1.0, x, y] }
    }
    pub fn scale(sx: f32, sy: f32) -> Self {
        Affine { m: [sx, 0.0, 0.0, sy, 0.0, 0.0] }
    }
    pub fn rotate(a: f32) -> Self {
        let (s, c) = a.sin_cos();
        Affine { m: [c, s, -s, c, 0.0, 0.0] }
    }
    /// `self` applied first, then `o`.
    pub fn then(&self, o: &Affine) -> Affine {
        let a = &self.m;
        let b = &o.m;
        Affine { m: [a[0] * b[0] + a[1] * b[2], a[0] * b[1] + a[1] * b[3], a[2] * b[0] + a[3] * b[2], a[2] * b[1] + a[3] * b[3], a[4] * b[0] + a[5] * b[2] + b[4], a[4] * b[1] + a[5] * b[3] + b[5]] }
    }
    pub fn to_d2d(self) -> Matrix3x2 {
        Matrix3x2 { M11: self.m[0], M12: self.m[1], M21: self.m[2], M22: self.m[3], M31: self.m[4], M32: self.m[5] }
    }
}

#[inline]
pub fn col(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a.clamp(0.0, 1.0) }
}
#[inline]
fn v(p: Vec2) -> Vector2 {
    Vector2 { X: p.x, Y: p.y }
}
#[inline]
fn rf(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}

/// CPU copies of uploaded images (survive GPU device loss).
#[derive(Default)]
pub struct ImageStore {
    images: Vec<(u32, u32, Vec<u8>, u32)>,
}

impl ImageStore {
    /// Add premultiplied RGBA image data.
    pub fn add(&mut self, img: &ImageData) -> ImageId {
        self.images.push((img.width, img.height, to_bgra(img), 1));
        (self.images.len() - 1) as ImageId
    }
    pub fn replace(&mut self, id: ImageId, img: &ImageData) {
        if let Some(e) = self.images.get_mut(id as usize) {
            *e = (img.width, img.height, to_bgra(img), e.3 + 1);
        }
    }
    pub fn size(&self, id: ImageId) -> Option<(u32, u32)> {
        self.images.get(id as usize).map(|e| (e.0, e.1))
    }
}

fn to_bgra(img: &ImageData) -> Vec<u8> {
    let mut out = img.rgba.clone();
    for px in out.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    out
}

pub struct Gfx {
    pub d3d: ID3D11Device,
    pub dxgi_device: IDXGIDevice,
    pub dxgi_factory: IDXGIFactory2,
    pub d2d_factory: ID2D1Factory1,
    pub ctx: ID2D1DeviceContext,
    pub ctx3: Option<ID2D1DeviceContext3>,
    pub dcomp: IDCompositionDevice,
    pub dwrite: IDWriteFactory,
    solid: ID2D1SolidColorBrush,
    stroke: ID2D1StrokeStyle,
    linear: HashMap<u64, ID2D1LinearGradientBrush>,
    radial: HashMap<u64, ID2D1RadialGradientBrush>,
    formats: HashMap<(u32, u8), IDWriteTextFormat>,
    layouts: HashMap<(String, u32, u8, u32, u32, u8), IDWriteTextLayout>,
    bitmaps: Vec<Option<(u32, ID2D1Bitmap1)>>,
    batch: Option<ID2D1SpriteBatch>,
    sp_dst: Vec<D2D_RECT_F>,
    sp_src: Vec<D2D_RECT_U>,
    sp_col: Vec<D2D1_COLOR_F>,
    sp_tf: Vec<Matrix3x2>,
    pub font_family: HSTRING,
    pub lost: bool,
}

impl Gfx {
    pub fn new() -> Result<Self> {
        unsafe {
            let mut device = None;
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
            let hw = D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), flags, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, None);
            if hw.is_err() || device.is_none() {
                // Software fallback (WARP) keeps Snowfall working without a GPU driver.
                D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), flags, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, None)?;
            }
            let d3d = device.ok_or_else(|| windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))?;
            let dxgi_device: IDXGIDevice = d3d.cast()?;
            let dxgi_factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let opts = D2D1_FACTORY_OPTIONS { debugLevel: D2D1_DEBUG_LEVEL_NONE };
            let d2d_factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, Some(&opts))?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;
            let ctx = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let ctx3: Option<ID2D1DeviceContext3> = ctx.cast().ok();
            let dcomp: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let solid = ctx.CreateSolidColorBrush(&col(Color::WHITE), None)?;
            let props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 10.0,
                dashStyle: D2D1_DASH_STYLE_SOLID,
                dashOffset: 0.0,
            };
            let base_factory: &ID2D1Factory = &d2d_factory;
            let stroke = base_factory.CreateStrokeStyle(&props, None)?;
            let font_family = pick_font(&dwrite);
            Ok(Gfx {
                d3d,
                dxgi_device,
                dxgi_factory,
                d2d_factory,
                ctx,
                ctx3,
                dcomp,
                dwrite,
                solid,
                stroke,
                linear: HashMap::new(),
                radial: HashMap::new(),
                formats: HashMap::new(),
                layouts: HashMap::new(),
                bitmaps: Vec::new(),
                batch: None,
                sp_dst: Vec::new(),
                sp_src: Vec::new(),
                sp_col: Vec::new(),
                sp_tf: Vec::new(),
                font_family,
                lost: false,
            })
        }
    }

    pub fn bitmap(&mut self, store: &ImageStore, id: ImageId) -> Option<ID2D1Bitmap1> {
        let (w, h, data, ver) = store.images.get(id as usize)?;
        let idx = id as usize;
        if self.bitmaps.len() <= idx {
            self.bitmaps.resize(idx + 1, None);
        }
        if let Some((v, b)) = &self.bitmaps[idx] {
            if v == ver {
                return Some(b.clone());
            }
        }
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        let bmp = unsafe { self.ctx.CreateBitmap(D2D_SIZE_U { width: *w, height: *h }, Some(data.as_ptr() as *const _), w * 4, &props).ok()? };
        self.bitmaps[idx] = Some((*ver, bmp.clone()));
        Some(bmp)
    }

    /// Bitmap wrapping a swap chain back buffer, for use as a render target.
    pub fn target_for(&self, swap: &IDXGISwapChain1) -> Result<ID2D1Bitmap1> {
        unsafe {
            let surface: IDXGISurface = swap.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            self.ctx.CreateBitmapFromDxgiSurface(&surface, Some(&props))
        }
    }

    pub fn create_swapchain(&self, w: u32, h: u32) -> Result<IDXGISwapChain1> {
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w.max(1),
            Height: h.max(1),
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        unsafe { self.dxgi_factory.CreateSwapChainForComposition(&self.d3d, &desc, None) }
    }

    fn stops_key(tag: u64, s: &Stops) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ tag;
        let mut mix = |x: u64| {
            h ^= x;
            h = h.wrapping_mul(0x0100_0000_01b3);
        };
        for st in s.as_slice() {
            mix((st.offset * 1000.0) as u64);
            mix(((st.color.r * 255.0) as u64) << 24 | ((st.color.g * 255.0) as u64) << 16 | ((st.color.b * 255.0) as u64) << 8 | (st.color.a.clamp(0.0, 1.0) * 255.0) as u64);
        }
        h
    }

    fn stop_collection(&self, s: &Stops) -> Option<ID2D1GradientStopCollection> {
        let stops: Vec<D2D1_GRADIENT_STOP> = s.as_slice().iter().map(|g| D2D1_GRADIENT_STOP { position: g.offset, color: col(g.color) }).collect();
        let rt: &ID2D1RenderTarget = &self.ctx;
        unsafe { rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok() }
    }

    /// Return a brush configured for `p`.
    fn brush(&mut self, p: &Paint) -> Option<ID2D1Brush> {
        unsafe {
            match *p {
                Paint::Solid(c) => {
                    self.solid.SetColor(&col(c));
                    Some(self.solid.clone().into())
                }
                Paint::Linear { start, end, stops } => {
                    let key = Self::stops_key(1, &stops);
                    if !self.linear.contains_key(&key) {
                        if self.linear.len() > 384 {
                            self.linear.clear();
                        }
                        let coll = self.stop_collection(&stops)?;
                        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: v(start), endPoint: v(end) };
                        let b = self.ctx.CreateLinearGradientBrush(&props, None, &coll).ok()?;
                        self.linear.insert(key, b);
                    }
                    let b = self.linear.get(&key)?;
                    b.SetStartPoint(v(start));
                    b.SetEndPoint(v(end));
                    Some(b.clone().into())
                }
                Paint::Radial { center, radius, stops } => {
                    let key = Self::stops_key(2, &stops);
                    if !self.radial.contains_key(&key) {
                        if self.radial.len() > 384 {
                            self.radial.clear();
                        }
                        let coll = self.stop_collection(&stops)?;
                        let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES { center: v(center), gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 }, radiusX: radius.x, radiusY: radius.y };
                        let b = self.ctx.CreateRadialGradientBrush(&props, None, &coll).ok()?;
                        self.radial.insert(key, b);
                    }
                    let b = self.radial.get(&key)?;
                    b.SetCenter(v(center));
                    b.SetRadiusX(radius.x.max(0.01));
                    b.SetRadiusY(radius.y.max(0.01));
                    Some(b.clone().into())
                }
            }
        }
    }

    fn geometry(&self, path: &Path) -> Option<ID2D1PathGeometry> {
        unsafe {
            let geo: ID2D1PathGeometry = self.d2d_factory.CreatePathGeometry().ok()?.into();
            let sink = geo.Open().ok()?;
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
            let mut open = false;
            for c in &path.cmds {
                match *c {
                    PathCmd::Move(p) => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        }
                        sink.BeginFigure(v(p), D2D1_FIGURE_BEGIN_FILLED);
                        open = true;
                    }
                    PathCmd::Line(p) => {
                        if !open {
                            sink.BeginFigure(v(p), D2D1_FIGURE_BEGIN_FILLED);
                            open = true;
                        } else {
                            sink.AddLine(v(p));
                        }
                    }
                    PathCmd::Quad(a, p) => {
                        if open {
                            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: v(a), point2: v(p) });
                        }
                    }
                    PathCmd::Cubic(a, b, p) => {
                        if open {
                            sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: v(a), point2: v(b), point3: v(p) });
                        }
                    }
                    PathCmd::Close => {
                        if open {
                            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            open = false;
                        }
                    }
                }
            }
            if open {
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
            sink.Close().ok()?;
            Some(geo)
        }
    }

    fn format(&mut self, style: TextStyle) -> Option<IDWriteTextFormat> {
        let key = ((style.size * 10.0) as u32, style.weight as u8);
        if let Some(f) = self.formats.get(&key) {
            return Some(f.clone());
        }
        let weight = match style.weight {
            FontWeight::Regular => DWRITE_FONT_WEIGHT_REGULAR,
            FontWeight::Medium => DWRITE_FONT_WEIGHT_MEDIUM,
            FontWeight::Semibold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            FontWeight::Bold => DWRITE_FONT_WEIGHT_BOLD,
        };
        let f = unsafe { self.dwrite.CreateTextFormat(&self.font_family, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, style.size.max(1.0), &HSTRING::from("en-us")).ok()? };
        self.formats.insert(key, f.clone());
        Some(f)
    }

    fn layout(&mut self, text: &str, style: TextStyle, w: f32, h: f32, ha: Align, va: Align) -> Option<IDWriteTextLayout> {
        let key = (text.to_string(), (style.size * 10.0) as u32, style.weight as u8, w.max(0.0) as u32, h.max(0.0) as u32, (ha as u8) << 2 | va as u8);
        if let Some(l) = self.layouts.get(&key) {
            return Some(l.clone());
        }
        let fmt = self.format(style)?;
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let l = self.dwrite.CreateTextLayout(&wide, &fmt, w.max(1.0), h.max(1.0)).ok()?;
            let _ = l.SetTextAlignment(match ha {
                Align::Start => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::End => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let _ = l.SetParagraphAlignment(match va {
                Align::Start => DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                Align::Center => DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                Align::End => DWRITE_PARAGRAPH_ALIGNMENT_FAR,
            });
            let _ = l.SetWordWrapping(if w > 9000.0 { DWRITE_WORD_WRAPPING_NO_WRAP } else { DWRITE_WORD_WRAPPING_WRAP });
            if self.layouts.len() > 800 {
                self.layouts.clear();
            }
            self.layouts.insert(key, l.clone());
            Some(l)
        }
    }

    /// Drop all device-bound resources (after device loss they are invalid).
    pub fn clear_caches(&mut self) {
        self.linear.clear();
        self.radial.clear();
        self.bitmaps.clear();
        self.batch = None;
    }
}

fn pick_font(dwrite: &IDWriteFactory) -> HSTRING {
    unsafe {
        let mut coll = None;
        if dwrite.GetSystemFontCollection(&mut coll, false).is_ok() {
            if let Some(coll) = coll {
                for name in ["Segoe UI Variable Text", "Segoe UI"] {
                    let mut idx = 0u32;
                    let mut exists = windows::core::BOOL(0);
                    if coll.FindFamilyName(&HSTRING::from(name), &mut idx, &mut exists).is_ok() && exists.as_bool() {
                        return HSTRING::from(name);
                    }
                }
            }
        }
    }
    HSTRING::from("Segoe UI")
}

#[derive(Clone, Copy)]
struct SaveState {
    tf: Affine,
    clips: u32,
    layers: u32,
}

/// A `Canvas` drawing into the Direct2D device context's current target
/// (between BeginDraw and EndDraw).
pub struct D2DCanvas<'a> {
    g: &'a mut Gfx,
    store: &'a ImageStore,
    tf: Affine,
    clips: u32,
    layers: u32,
    stack: Vec<SaveState>,
}

impl<'a> D2DCanvas<'a> {
    pub fn new(g: &'a mut Gfx, store: &'a ImageStore, base: Affine) -> Self {
        unsafe {
            g.ctx.SetTransform(&base.to_d2d());
            g.ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            g.ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }
        D2DCanvas { g, store, tf: base, clips: 0, layers: 0, stack: Vec::new() }
    }

    fn apply_tf(&self) {
        unsafe { self.g.ctx.SetTransform(&self.tf.to_d2d()) };
    }

    fn pop_to(&mut self, clips: u32, layers: u32) {
        // Clips and layers are popped together in LIFO order; we never
        // interleave them within one save level in practice, so pop
        // layers first then clips.
        unsafe {
            while self.layers > layers {
                self.g.ctx.PopLayer();
                self.layers -= 1;
            }
            while self.clips > clips {
                self.g.ctx.PopAxisAlignedClip();
                self.clips -= 1;
            }
        }
    }
}

impl Drop for D2DCanvas<'_> {
    fn drop(&mut self) {
        self.pop_to(0, 0);
    }
}

impl Canvas for D2DCanvas<'_> {
    fn save(&mut self) {
        self.stack.push(SaveState { tf: self.tf, clips: self.clips, layers: self.layers });
    }
    fn restore(&mut self) {
        if let Some(s) = self.stack.pop() {
            self.pop_to(s.clips, s.layers);
            self.tf = s.tf;
            self.apply_tf();
        }
    }
    fn translate(&mut self, d: Vec2) {
        self.tf = Affine::translate(d.x, d.y).then(&self.tf);
        self.apply_tf();
    }
    fn scale(&mut self, sx: f32, sy: f32) {
        self.tf = Affine::scale(sx, sy).then(&self.tf);
        self.apply_tf();
    }
    fn rotate(&mut self, radians: f32) {
        if radians != 0.0 {
            self.tf = Affine::rotate(radians).then(&self.tf);
            self.apply_tf();
        }
    }
    fn clip_rect(&mut self, r: Rect) {
        unsafe { self.g.ctx.PushAxisAlignedClip(&rf(r), D2D1_ANTIALIAS_MODE_ALIASED) };
        self.clips += 1;
    }
    fn push_opacity(&mut self, alpha: f32) {
        let params = D2D1_LAYER_PARAMETERS1 {
            contentBounds: D2D_RECT_F { left: -1.0e7, top: -1.0e7, right: 1.0e7, bottom: 1.0e7 },
            geometricMask: std::mem::ManuallyDrop::new(None),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Affine::IDENTITY.to_d2d(),
            opacity: alpha.clamp(0.0, 1.0),
            opacityBrush: std::mem::ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS1_NONE,
        };
        unsafe { self.g.ctx.PushLayer(&params, None) };
        self.layers += 1;
    }
    fn clear_rect(&mut self, r: Rect) {
        unsafe {
            self.g.ctx.PushAxisAlignedClip(&rf(r), D2D1_ANTIALIAS_MODE_ALIASED);
            self.g.ctx.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            self.g.ctx.PopAxisAlignedClip();
        }
    }
    fn fill_rect(&mut self, r: Rect, p: &Paint) {
        if let Some(b) = self.g.brush(p) {
            unsafe { self.g.ctx.FillRectangle(&rf(r), &b) };
        }
    }
    fn fill_round_rect(&mut self, r: Rect, radius: f32, p: &Paint) {
        if let Some(b) = self.g.brush(p) {
            let rr = D2D1_ROUNDED_RECT { rect: rf(r), radiusX: radius, radiusY: radius };
            unsafe { self.g.ctx.FillRoundedRectangle(&rr, &b) };
        }
    }
    fn stroke_round_rect(&mut self, r: Rect, radius: f32, width: f32, p: &Paint) {
        if let Some(b) = self.g.brush(p) {
            let rr = D2D1_ROUNDED_RECT { rect: rf(r), radiusX: radius, radiusY: radius };
            unsafe { self.g.ctx.DrawRoundedRectangle(&rr, &b, width, &self.g.stroke) };
        }
    }
    fn fill_ellipse(&mut self, c: Vec2, rx: f32, ry: f32, p: &Paint) {
        if let Some(b) = self.g.brush(p) {
            let e = D2D1_ELLIPSE { point: v(c), radiusX: rx, radiusY: ry };
            unsafe { self.g.ctx.FillEllipse(&e, &b) };
        }
    }
    fn stroke_ellipse(&mut self, c: Vec2, rx: f32, ry: f32, width: f32, p: &Paint) {
        if let Some(b) = self.g.brush(p) {
            let e = D2D1_ELLIPSE { point: v(c), radiusX: rx, radiusY: ry };
            unsafe { self.g.ctx.DrawEllipse(&e, &b, width, &self.g.stroke) };
        }
    }
    fn fill_path(&mut self, path: &Path, p: &Paint) {
        let Some(geo) = self.g.geometry(path) else { return };
        if let Some(b) = self.g.brush(p) {
            unsafe { self.g.ctx.FillGeometry(&geo, &b, None) };
        }
    }
    fn stroke_path(&mut self, path: &Path, width: f32, p: &Paint) {
        let Some(geo) = self.g.geometry(path) else { return };
        if let Some(b) = self.g.brush(p) {
            unsafe { self.g.ctx.DrawGeometry(&geo, &b, width, &self.g.stroke) };
        }
    }
    fn line(&mut self, a: Vec2, b2: Vec2, width: f32, p: &Paint) {
        if let Some(b) = self.g.brush(p) {
            unsafe { self.g.ctx.DrawLine(v(a), v(b2), &b, width, &self.g.stroke) };
        }
    }
    fn draw_image(&mut self, img: ImageId, dst: Rect, opacity: f32) {
        if let Some(bmp) = self.g.bitmap(self.store, img) {
            unsafe { self.g.ctx.DrawBitmap(&bmp, Some(&rf(dst)), opacity.clamp(0.0, 1.0), D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None) };
        }
    }
    fn draw_sprites(&mut self, atlas: ImageId, sprites: &[Sprite]) {
        if sprites.is_empty() {
            return;
        }
        let Some(bmp) = self.g.bitmap(self.store, atlas) else { return };
        let g = &mut *self.g;
        let Some(ctx3) = g.ctx3.clone() else {
            // Windows without sprite batches: draw one by one.
            for s in sprites {
                unsafe {
                    g.ctx.DrawBitmap(&bmp, Some(&rf(s.dst)), s.alpha.clamp(0.0, 1.0), D2D1_INTERPOLATION_MODE_LINEAR, Some(&rf(s.src)), None);
                }
            }
            return;
        };
        if g.batch.is_none() {
            g.batch = unsafe { ctx3.CreateSpriteBatch().ok() };
        }
        let Some(batch) = g.batch.clone() else { return };
        g.sp_dst.clear();
        g.sp_src.clear();
        g.sp_col.clear();
        g.sp_tf.clear();
        for s in sprites {
            if s.alpha <= 0.003 {
                continue;
            }
            g.sp_dst.push(rf(s.dst));
            g.sp_src.push(D2D_RECT_U { left: s.src.x as u32, top: s.src.y as u32, right: s.src.right() as u32, bottom: s.src.bottom() as u32 });
            let a = s.alpha.clamp(0.0, 1.0);
            g.sp_col.push(D2D1_COLOR_F { r: s.tint.r, g: s.tint.g, b: s.tint.b, a });
            if s.rot != 0.0 {
                let c = s.dst.center();
                let m = Affine::translate(-c.x, -c.y).then(&Affine::rotate(s.rot)).then(&Affine::translate(c.x, c.y));
                g.sp_tf.push(m.to_d2d());
            } else {
                g.sp_tf.push(Affine::IDENTITY.to_d2d());
            }
        }
        let n = g.sp_dst.len() as u32;
        if n == 0 {
            return;
        }
        unsafe {
            batch.Clear();
            if batch
                .AddSprites(
                    n,
                    g.sp_dst.as_ptr(),
                    Some(g.sp_src.as_ptr()),
                    Some(g.sp_col.as_ptr()),
                    Some(g.sp_tf.as_ptr()),
                    std::mem::size_of::<D2D_RECT_F>() as u32,
                    std::mem::size_of::<D2D_RECT_U>() as u32,
                    std::mem::size_of::<D2D1_COLOR_F>() as u32,
                    std::mem::size_of::<Matrix3x2>() as u32,
                )
                .is_ok()
            {
                g.ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
                ctx3.DrawSpriteBatch(&batch, 0, n, &bmp, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_SPRITE_OPTIONS_NONE);
                g.ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            }
        }
    }
    fn draw_text(&mut self, text: &str, rect: Rect, style: TextStyle, color: Color, h: Align, va: Align) {
        if text.is_empty() {
            return;
        }
        let Some(layout) = self.g.layout(text, style, rect.w, rect.h, h, va) else { return };
        if let Some(b) = self.g.brush(&Paint::Solid(color)) {
            unsafe { self.g.ctx.DrawTextLayout(v(rect.origin()), &layout, &b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) };
        }
    }
    fn measure_text(&mut self, text: &str, style: TextStyle) -> Vec2 {
        let Some(layout) = self.g.layout(text, style, 10000.0, 10000.0, Align::Start, Align::Start) else {
            return Vec2::new(text.len() as f32 * style.size * 0.5, style.size * 1.3);
        };
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe {
            if layout.GetMetrics(&mut m).is_ok() {
                return Vec2::new(m.widthIncludingTrailingWhitespace.ceil(), m.height.ceil());
            }
        }
        Vec2::new(text.len() as f32 * style.size * 0.5, style.size * 1.3)
    }
}

/// Decode a PNG/JPEG with WIC into premultiplied RGBA.
pub fn decode_image(bytes: &[u8]) -> Option<ImageData> {
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let converted = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPRGBA, &frame).ok()?;
        let (mut w, mut h) = (0u32, 0u32);
        converted.GetSize(&mut w, &mut h).ok()?;
        let mut buf = vec![0u8; (w * h * 4) as usize];
        converted.CopyPixels(std::ptr::null(), w * 4, &mut buf).ok()?;
        Some(ImageData { width: w, height: h, rgba: buf })
    }
}
