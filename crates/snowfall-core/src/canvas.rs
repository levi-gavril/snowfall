//! Platform-neutral 2D drawing interface.
//!
//! Every visual element of Snowfall (snowflakes, snowbanks, snowmen,
//! vehicles, the dock and the settings UI) is drawn through this trait.
//! The Windows backend implements it with Direct2D/DirectWrite, the macOS
//! backend with CoreGraphics/CoreText and the headless backend (used for
//! asset generation and render tests) with tiny-skia.

use crate::math::{Color, Rect, Vec2};

pub type ImageId = u32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientStop {
    pub offset: f32,
    pub color: Color,
}

/// Up to four gradient stops, stored inline so `Paint` stays `Copy`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stops {
    pub n: u8,
    pub s: [GradientStop; 4],
}

impl Stops {
    const EMPTY: GradientStop = GradientStop { offset: 0.0, color: Color::TRANSPARENT };
    pub fn two(a: Color, b: Color) -> Self {
        Self { n: 2, s: [GradientStop { offset: 0.0, color: a }, GradientStop { offset: 1.0, color: b }, Self::EMPTY, Self::EMPTY] }
    }
    pub fn three(a: Color, mid: f32, b: Color, c: Color) -> Self {
        Self { n: 3, s: [GradientStop { offset: 0.0, color: a }, GradientStop { offset: mid, color: b }, GradientStop { offset: 1.0, color: c }, Self::EMPTY] }
    }
    pub fn list(stops: &[(f32, Color)]) -> Self {
        let mut s = [Self::EMPTY; 4];
        let n = stops.len().min(4);
        for (i, (o, c)) in stops.iter().take(4).enumerate() {
            s[i] = GradientStop { offset: *o, color: *c };
        }
        Self { n: n as u8, s }
    }
    pub fn as_slice(&self) -> &[GradientStop] {
        &self.s[..self.n as usize]
    }
    pub fn mul_alpha(mut self, k: f32) -> Self {
        for st in self.s.iter_mut() {
            st.color.a *= k;
        }
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Solid(Color),
    /// Linear gradient between two points (in the current coordinate space).
    Linear {
        start: Vec2,
        end: Vec2,
        stops: Stops,
    },
    /// Elliptical radial gradient.
    Radial {
        center: Vec2,
        radius: Vec2,
        stops: Stops,
    },
}

impl Paint {
    #[inline]
    pub fn solid(c: Color) -> Self {
        Paint::Solid(c)
    }
    pub fn vertical(top: f32, bottom: f32, a: Color, b: Color) -> Self {
        Paint::Linear { start: Vec2::new(0.0, top), end: Vec2::new(0.0, bottom), stops: Stops::two(a, b) }
    }
    pub fn linear(start: Vec2, end: Vec2, a: Color, b: Color) -> Self {
        Paint::Linear { start, end, stops: Stops::two(a, b) }
    }
    pub fn radial(center: Vec2, r: f32, a: Color, b: Color) -> Self {
        Paint::Radial { center, radius: Vec2::new(r, r), stops: Stops::two(a, b) }
    }
    pub fn mul_alpha(self, k: f32) -> Self {
        match self {
            Paint::Solid(c) => Paint::Solid(c.mul_alpha(k)),
            Paint::Linear { start, end, stops } => Paint::Linear { start, end, stops: stops.mul_alpha(k) },
            Paint::Radial { center, radius, stops } => Paint::Radial { center, radius, stops: stops.mul_alpha(k) },
        }
    }
}

impl From<Color> for Paint {
    fn from(c: Color) -> Self {
        Paint::Solid(c)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCmd {
    Move(Vec2),
    Line(Vec2),
    Quad(Vec2, Vec2),
    Cubic(Vec2, Vec2, Vec2),
    Close,
}

/// A reusable vector path. Reuse instances with [`Path::clear`] to avoid
/// per-frame allocation.
#[derive(Clone, Debug, Default)]
pub struct Path {
    pub cmds: Vec<PathCmd>,
}

impl Path {
    pub fn new() -> Self {
        Self { cmds: Vec::new() }
    }
    pub fn with_capacity(n: usize) -> Self {
        Self { cmds: Vec::with_capacity(n) }
    }
    #[inline]
    pub fn clear(&mut self) {
        self.cmds.clear();
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.cmds.is_empty()
    }
    #[inline]
    pub fn move_to(&mut self, p: Vec2) -> &mut Self {
        self.cmds.push(PathCmd::Move(p));
        self
    }
    #[inline]
    pub fn line_to(&mut self, p: Vec2) -> &mut Self {
        self.cmds.push(PathCmd::Line(p));
        self
    }
    #[inline]
    pub fn quad_to(&mut self, c: Vec2, p: Vec2) -> &mut Self {
        self.cmds.push(PathCmd::Quad(c, p));
        self
    }
    #[inline]
    pub fn cubic_to(&mut self, c1: Vec2, c2: Vec2, p: Vec2) -> &mut Self {
        self.cmds.push(PathCmd::Cubic(c1, c2, p));
        self
    }
    #[inline]
    pub fn close(&mut self) -> &mut Self {
        self.cmds.push(PathCmd::Close);
        self
    }
    /// Closed polygon through `pts`.
    pub fn polygon(&mut self, pts: &[Vec2]) -> &mut Self {
        if let Some((first, rest)) = pts.split_first() {
            self.move_to(*first);
            for p in rest {
                self.line_to(*p);
            }
            self.close();
        }
        self
    }
    /// Ellipse approximated by four cubic Béziers.
    pub fn ellipse(&mut self, c: Vec2, rx: f32, ry: f32) -> &mut Self {
        const K: f32 = 0.552_284_8;
        let (ox, oy) = (rx * K, ry * K);
        self.move_to(Vec2::new(c.x + rx, c.y));
        self.cubic_to(Vec2::new(c.x + rx, c.y + oy), Vec2::new(c.x + ox, c.y + ry), Vec2::new(c.x, c.y + ry));
        self.cubic_to(Vec2::new(c.x - ox, c.y + ry), Vec2::new(c.x - rx, c.y + oy), Vec2::new(c.x - rx, c.y));
        self.cubic_to(Vec2::new(c.x - rx, c.y - oy), Vec2::new(c.x - ox, c.y - ry), Vec2::new(c.x, c.y - ry));
        self.cubic_to(Vec2::new(c.x + ox, c.y - ry), Vec2::new(c.x + rx, c.y - oy), Vec2::new(c.x + rx, c.y));
        self.close()
    }
    pub fn round_rect(&mut self, r: Rect, radius: f32) -> &mut Self {
        let rad = radius.min(r.w * 0.5).min(r.h * 0.5).max(0.0);
        const K: f32 = 0.552_284_8;
        let o = rad * (1.0 - K);
        let (l, t, rr, b) = (r.x, r.y, r.right(), r.bottom());
        self.move_to(Vec2::new(l + rad, t));
        self.line_to(Vec2::new(rr - rad, t));
        self.cubic_to(Vec2::new(rr - o, t), Vec2::new(rr, t + o), Vec2::new(rr, t + rad));
        self.line_to(Vec2::new(rr, b - rad));
        self.cubic_to(Vec2::new(rr, b - o), Vec2::new(rr - o, b), Vec2::new(rr - rad, b));
        self.line_to(Vec2::new(l + rad, b));
        self.cubic_to(Vec2::new(l + o, b), Vec2::new(l, b - o), Vec2::new(l, b - rad));
        self.line_to(Vec2::new(l, t + rad));
        self.cubic_to(Vec2::new(l, t + o), Vec2::new(l + o, t), Vec2::new(l + rad, t));
        self.close()
    }
    /// Smooth curve through points using midpoint quadratic segments.
    /// Does not emit a MoveTo for the first point (caller decides).
    pub fn smooth_through(&mut self, pts: &[Vec2]) -> &mut Self {
        match pts.len() {
            0 => {}
            1 => {
                self.line_to(pts[0]);
            }
            2 => {
                self.line_to(pts[0]);
                self.line_to(pts[1]);
            }
            n => {
                self.line_to(pts[0]);
                for i in 1..n - 1 {
                    let mid = (pts[i] + pts[i + 1]) * 0.5;
                    self.quad_to(pts[i], mid);
                }
                self.line_to(pts[n - 1]);
            }
        }
        self
    }
    /// Apply an affine transform (rotation about origin then translation)
    /// to every point. Used for building rotated shapes once.
    pub fn transformed(&self, rot: f32, offset: Vec2) -> Path {
        let f = |p: Vec2| p.rotated(rot) + offset;
        Path {
            cmds: self
                .cmds
                .iter()
                .map(|c| match *c {
                    PathCmd::Move(p) => PathCmd::Move(f(p)),
                    PathCmd::Line(p) => PathCmd::Line(f(p)),
                    PathCmd::Quad(a, p) => PathCmd::Quad(f(a), f(p)),
                    PathCmd::Cubic(a, b, p) => PathCmd::Cubic(f(a), f(b), f(p)),
                    PathCmd::Close => PathCmd::Close,
                })
                .collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FontWeight {
    Regular,
    Medium,
    Semibold,
    Bold,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: FontWeight,
}

impl TextStyle {
    pub const fn new(size: f32, weight: FontWeight) -> Self {
        Self { size, weight }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

/// One textured quad from an atlas image.
#[derive(Clone, Copy, Debug)]
pub struct Sprite {
    /// Destination rectangle in the current coordinate space.
    pub dst: Rect,
    /// Source rectangle in atlas pixels.
    pub src: Rect,
    /// Opacity multiplier 0..1.
    pub alpha: f32,
    /// Rotation in radians about the destination centre.
    pub rot: f32,
    /// Tint (multiplied with the sprite colour). White = untinted.
    pub tint: Color,
}

pub trait Canvas {
    /// Push the transform/clip/opacity state.
    fn save(&mut self);
    /// Pop everything pushed since the matching `save`.
    fn restore(&mut self);
    fn translate(&mut self, d: Vec2);
    fn scale(&mut self, sx: f32, sy: f32);
    fn rotate(&mut self, radians: f32);
    /// Intersect the clip with an axis-aligned rectangle (until `restore`).
    fn clip_rect(&mut self, r: Rect);
    /// Render subsequent drawing with group opacity (until `restore`).
    fn push_opacity(&mut self, alpha: f32);

    /// Set every pixel inside `r` (respecting the clip) to fully transparent.
    fn clear_rect(&mut self, r: Rect);

    fn fill_rect(&mut self, r: Rect, p: &Paint);
    fn fill_round_rect(&mut self, r: Rect, radius: f32, p: &Paint);
    fn stroke_round_rect(&mut self, r: Rect, radius: f32, width: f32, p: &Paint);
    fn fill_ellipse(&mut self, c: Vec2, rx: f32, ry: f32, p: &Paint);
    fn stroke_ellipse(&mut self, c: Vec2, rx: f32, ry: f32, width: f32, p: &Paint);
    fn fill_path(&mut self, path: &Path, p: &Paint);
    fn stroke_path(&mut self, path: &Path, width: f32, p: &Paint);
    fn line(&mut self, a: Vec2, b: Vec2, width: f32, p: &Paint);

    fn draw_image(&mut self, img: ImageId, dst: Rect, opacity: f32);
    fn draw_sprites(&mut self, atlas: ImageId, sprites: &[Sprite]);

    fn draw_text(&mut self, text: &str, rect: Rect, style: TextStyle, color: Color, h: Align, v: Align);
    fn measure_text(&mut self, text: &str, style: TextStyle) -> Vec2;
}

/// Raw image data handed to a backend for upload.
/// Pixels are RGBA8 with **premultiplied** alpha, row-major, no padding.
#[derive(Clone, Debug)]
pub struct ImageData {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl ImageData {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, rgba: vec![0; (width * height * 4) as usize] }
    }
    /// Convert straight-alpha RGBA to premultiplied in place.
    pub fn premultiply(&mut self) {
        for px in self.rgba.chunks_exact_mut(4) {
            let a = px[3] as u32;
            px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
            px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
            px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
        }
    }
}

/// A canvas that records nothing. Useful for benchmarks of the simulation
/// without rendering, and as a fallback.
#[derive(Default)]
pub struct NullCanvas {
    pub calls: usize,
}

impl Canvas for NullCanvas {
    fn save(&mut self) {}
    fn restore(&mut self) {}
    fn translate(&mut self, _d: Vec2) {}
    fn scale(&mut self, _sx: f32, _sy: f32) {}
    fn rotate(&mut self, _r: f32) {}
    fn clip_rect(&mut self, _r: Rect) {}
    fn push_opacity(&mut self, _a: f32) {}
    fn clear_rect(&mut self, _r: Rect) {
        self.calls += 1;
    }
    fn fill_rect(&mut self, _r: Rect, _p: &Paint) {
        self.calls += 1;
    }
    fn fill_round_rect(&mut self, _r: Rect, _radius: f32, _p: &Paint) {
        self.calls += 1;
    }
    fn stroke_round_rect(&mut self, _r: Rect, _radius: f32, _w: f32, _p: &Paint) {
        self.calls += 1;
    }
    fn fill_ellipse(&mut self, _c: Vec2, _rx: f32, _ry: f32, _p: &Paint) {
        self.calls += 1;
    }
    fn stroke_ellipse(&mut self, _c: Vec2, _rx: f32, _ry: f32, _w: f32, _p: &Paint) {
        self.calls += 1;
    }
    fn fill_path(&mut self, _path: &Path, _p: &Paint) {
        self.calls += 1;
    }
    fn stroke_path(&mut self, _path: &Path, _w: f32, _p: &Paint) {
        self.calls += 1;
    }
    fn line(&mut self, _a: Vec2, _b: Vec2, _w: f32, _p: &Paint) {
        self.calls += 1;
    }
    fn draw_image(&mut self, _img: ImageId, _dst: Rect, _o: f32) {
        self.calls += 1;
    }
    fn draw_sprites(&mut self, _atlas: ImageId, sprites: &[Sprite]) {
        self.calls += sprites.len();
    }
    fn draw_text(&mut self, _t: &str, _r: Rect, _s: TextStyle, _c: Color, _h: Align, _v: Align) {
        self.calls += 1;
    }
    fn measure_text(&mut self, text: &str, style: TextStyle) -> Vec2 {
        Vec2::new(text.chars().count() as f32 * style.size * 0.55, style.size * 1.3)
    }
}
