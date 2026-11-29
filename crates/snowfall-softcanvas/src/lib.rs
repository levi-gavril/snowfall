//! Headless CPU implementation of [`snowfall_core::canvas::Canvas`] on top
//! of tiny-skia. Used to generate assets (wallpaper, icons, preview
//! renders) and to render scenes in tests without a GPU or a window.
//!
//! Text is not rasterised (there is no font engine here); `draw_text` is a
//! no-op and `measure_text` returns an estimate.

use snowfall_core::canvas::{Align, Canvas, ImageData, ImageId, Paint, Path, PathCmd, Sprite, TextStyle};
use snowfall_core::math::{Color, Rect, Vec2};
use tiny_skia as sk;

#[derive(Clone)]
struct State {
    transform: sk::Transform,
    clip: Option<Rect>,
    alpha: f32,
}

pub struct SoftCanvas {
    pub pixmap: sk::Pixmap,
    state: State,
    stack: Vec<State>,
    images: Vec<sk::Pixmap>,
    mask: Option<(Rect, sk::Mask)>,
}

impl SoftCanvas {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            pixmap: sk::Pixmap::new(width.max(1), height.max(1)).expect("pixmap"),
            state: State { transform: sk::Transform::identity(), clip: None, alpha: 1.0 },
            stack: Vec::new(),
            images: Vec::new(),
            mask: None,
        }
    }

    pub fn width(&self) -> u32 {
        self.pixmap.width()
    }
    pub fn height(&self) -> u32 {
        self.pixmap.height()
    }

    /// Fill the whole canvas (ignores transform and clip).
    pub fn fill_all(&mut self, c: Color) {
        self.pixmap.fill(sk::Color::from_rgba(c.r, c.g, c.b, c.a).unwrap_or(sk::Color::TRANSPARENT));
    }

    /// Upload premultiplied RGBA image data, returning its id.
    pub fn add_image(&mut self, img: &ImageData) -> ImageId {
        let mut pm = sk::Pixmap::new(img.width, img.height).expect("image pixmap");
        pm.data_mut().copy_from_slice(&img.rgba);
        self.images.push(pm);
        (self.images.len() - 1) as ImageId
    }

    pub fn save_png(&self, path: &std::path::Path) -> std::io::Result<()> {
        self.pixmap.save_png(path).map_err(std::io::Error::other)
    }

    /// Straight-alpha RGBA bytes.
    pub fn to_rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixmap.data().len());
        for px in self.pixmap.pixels() {
            let c = px.demultiply();
            out.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
        }
        out
    }

    fn mask(&mut self) -> Option<&sk::Mask> {
        let clip = self.state.clip?;
        let rebuild = !matches!(&self.mask, Some((r, _)) if *r == clip);
        if rebuild {
            let mut m = sk::Mask::new(self.pixmap.width(), self.pixmap.height())?;
            if let Some(r) = sk::Rect::from_xywh(clip.x, clip.y, clip.w.max(0.01), clip.h.max(0.01)) {
                let p = sk::PathBuilder::from_rect(r);
                m.fill_path(&p, sk::FillRule::Winding, true, sk::Transform::identity());
            }
            self.mask = Some((clip, m));
        }
        self.mask.as_ref().map(|(_, m)| m)
    }

    fn sk_color(&self, c: Color) -> sk::Color {
        sk::Color::from_rgba(c.r.clamp(0.0, 1.0), c.g.clamp(0.0, 1.0), c.b.clamp(0.0, 1.0), (c.a * self.state.alpha).clamp(0.0, 1.0)).unwrap_or(sk::Color::TRANSPARENT)
    }

    fn sk_paint(&self, p: &Paint) -> sk::Paint<'static> {
        let shader = match *p {
            Paint::Solid(c) => sk::Shader::SolidColor(self.sk_color(c)),
            Paint::Linear { start, end, stops } => {
                let st: Vec<sk::GradientStop> = stops.as_slice().iter().map(|s| sk::GradientStop::new(s.offset, self.sk_color(s.color))).collect();
                let (s, e) = if (start - end).len() < 1e-3 { (start, end + Vec2::new(0.0, 0.01)) } else { (start, end) };
                sk::LinearGradient::new(sk::Point::from_xy(s.x, s.y), sk::Point::from_xy(e.x, e.y), st, sk::SpreadMode::Pad, sk::Transform::identity())
                    .unwrap_or(sk::Shader::SolidColor(self.sk_color(stops.s[0].color)))
            }
            Paint::Radial { center, radius, stops } => {
                let st: Vec<sk::GradientStop> = stops.as_slice().iter().map(|s| sk::GradientStop::new(s.offset, self.sk_color(s.color))).collect();
                let rx = radius.x.max(0.01);
                let ry = radius.y.max(0.01);
                let tf = sk::Transform::from_translate(center.x, center.y).pre_scale(1.0, ry / rx).pre_translate(-center.x, -center.y);
                let c = sk::Point::from_xy(center.x, center.y);
                sk::RadialGradient::new(c, 0.0, c, rx, st, sk::SpreadMode::Pad, tf).unwrap_or(sk::Shader::SolidColor(self.sk_color(stops.s[0].color)))
            }
        };
        sk::Paint { shader, anti_alias: true, ..Default::default() }
    }

    fn build(path: &Path) -> Option<sk::Path> {
        let mut pb = sk::PathBuilder::new();
        for c in &path.cmds {
            match *c {
                PathCmd::Move(p) => pb.move_to(p.x, p.y),
                PathCmd::Line(p) => pb.line_to(p.x, p.y),
                PathCmd::Quad(a, p) => pb.quad_to(a.x, a.y, p.x, p.y),
                PathCmd::Cubic(a, b, p) => pb.cubic_to(a.x, a.y, b.x, b.y, p.x, p.y),
                PathCmd::Close => pb.close(),
            }
        }
        pb.finish()
    }

    fn fill_sk(&mut self, path: &sk::Path, p: &Paint) {
        let paint = self.sk_paint(p);
        let tf = self.state.transform;
        let mask = self.mask().cloned();
        self.pixmap.fill_path(path, &paint, sk::FillRule::Winding, tf, mask.as_ref());
    }

    fn stroke_sk(&mut self, path: &sk::Path, width: f32, p: &Paint) {
        let paint = self.sk_paint(p);
        let stroke = sk::Stroke { width, line_cap: sk::LineCap::Round, line_join: sk::LineJoin::Round, ..Default::default() };
        let tf = self.state.transform;
        let mask = self.mask().cloned();
        self.pixmap.stroke_path(path, &paint, &stroke, tf, mask.as_ref());
    }

    fn device_rect(&self, r: Rect) -> Rect {
        let t = self.state.transform;
        let mut pts = [sk::Point::from_xy(r.x, r.y), sk::Point::from_xy(r.right(), r.y), sk::Point::from_xy(r.x, r.bottom()), sk::Point::from_xy(r.right(), r.bottom())];
        t.map_points(&mut pts);
        let (mut l, mut tp, mut rr, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in pts {
            l = l.min(p.x);
            tp = tp.min(p.y);
            rr = rr.max(p.x);
            b = b.max(p.y);
        }
        Rect::from_ltrb(l, tp, rr, b)
    }
}

impl Canvas for SoftCanvas {
    fn save(&mut self) {
        self.stack.push(self.state.clone());
    }
    fn restore(&mut self) {
        if let Some(s) = self.stack.pop() {
            self.state = s;
        }
    }
    fn translate(&mut self, d: Vec2) {
        self.state.transform = self.state.transform.pre_translate(d.x, d.y);
    }
    fn scale(&mut self, sx: f32, sy: f32) {
        self.state.transform = self.state.transform.pre_scale(sx, sy);
    }
    fn rotate(&mut self, radians: f32) {
        self.state.transform = self.state.transform.pre_concat(sk::Transform::from_rotate(radians.to_degrees()));
    }
    fn clip_rect(&mut self, r: Rect) {
        let d = self.device_rect(r);
        self.state.clip = Some(match self.state.clip {
            Some(c) => c.intersection(&d).unwrap_or(Rect::new(d.x, d.y, 0.0, 0.0)),
            None => d,
        });
    }
    fn push_opacity(&mut self, alpha: f32) {
        self.state.alpha *= alpha.clamp(0.0, 1.0);
    }
    fn clear_rect(&mut self, r: Rect) {
        if let Some(rect) = sk::Rect::from_xywh(r.x, r.y, r.w.max(0.01), r.h.max(0.01)) {
            let paint = sk::Paint { blend_mode: sk::BlendMode::Clear, anti_alias: false, ..Default::default() };
            let tf = self.state.transform;
            let mask = self.mask().cloned();
            self.pixmap.fill_rect(rect, &paint, tf, mask.as_ref());
        }
    }
    fn fill_rect(&mut self, r: Rect, p: &Paint) {
        if let Some(rect) = sk::Rect::from_xywh(r.x, r.y, r.w, r.h) {
            let path = sk::PathBuilder::from_rect(rect);
            self.fill_sk(&path, p);
        }
    }
    fn fill_round_rect(&mut self, r: Rect, radius: f32, p: &Paint) {
        let mut path = Path::new();
        path.round_rect(r, radius);
        self.fill_path(&path, p);
    }
    fn stroke_round_rect(&mut self, r: Rect, radius: f32, width: f32, p: &Paint) {
        let mut path = Path::new();
        path.round_rect(r, radius);
        self.stroke_path(&path, width, p);
    }
    fn fill_ellipse(&mut self, c: Vec2, rx: f32, ry: f32, p: &Paint) {
        if let Some(rect) = sk::Rect::from_xywh(c.x - rx, c.y - ry, rx * 2.0, ry * 2.0) {
            if let Some(path) = sk::PathBuilder::from_oval(rect) {
                self.fill_sk(&path, p);
            }
        }
    }
    fn stroke_ellipse(&mut self, c: Vec2, rx: f32, ry: f32, width: f32, p: &Paint) {
        if let Some(rect) = sk::Rect::from_xywh(c.x - rx, c.y - ry, rx * 2.0, ry * 2.0) {
            if let Some(path) = sk::PathBuilder::from_oval(rect) {
                self.stroke_sk(&path, width, p);
            }
        }
    }
    fn fill_path(&mut self, path: &Path, p: &Paint) {
        if let Some(sp) = Self::build(path) {
            self.fill_sk(&sp, p);
        }
    }
    fn stroke_path(&mut self, path: &Path, width: f32, p: &Paint) {
        if let Some(sp) = Self::build(path) {
            self.stroke_sk(&sp, width, p);
        }
    }
    fn line(&mut self, a: Vec2, b: Vec2, width: f32, p: &Paint) {
        let mut pb = sk::PathBuilder::new();
        pb.move_to(a.x, a.y);
        pb.line_to(b.x + 0.001, b.y);
        if let Some(path) = pb.finish() {
            self.stroke_sk(&path, width, p);
        }
    }
    fn draw_image(&mut self, img: ImageId, dst: Rect, opacity: f32) {
        let Some(pm) = self.images.get(img as usize) else { return };
        let (w, h) = (pm.width() as f32, pm.height() as f32);
        let pm = pm.clone();
        let sx = dst.w / w;
        let sy = dst.h / h;
        let shader = sk::Pattern::new(pm.as_ref(), sk::SpreadMode::Pad, sk::FilterQuality::Bicubic, opacity * self.state.alpha, sk::Transform::identity());
        let paint = sk::Paint { shader, anti_alias: true, ..Default::default() };
        let tf = self.state.transform.pre_translate(dst.x, dst.y).pre_scale(sx, sy);
        let mask = self.mask().cloned();
        if let Some(r) = sk::Rect::from_xywh(0.0, 0.0, w, h) {
            self.pixmap.fill_rect(r, &paint, tf, mask.as_ref());
        }
    }
    fn draw_sprites(&mut self, atlas: ImageId, sprites: &[Sprite]) {
        let Some(pm) = self.images.get(atlas as usize) else { return };
        let pm = pm.clone();
        let mask = self.mask().cloned();
        for s in sprites {
            if s.alpha <= 0.003 || s.dst.w <= 0.0 {
                continue;
            }
            let shader = sk::Pattern::new(pm.as_ref(), sk::SpreadMode::Pad, sk::FilterQuality::Bilinear, (s.alpha * self.state.alpha).min(1.0), sk::Transform::identity());
            let paint = sk::Paint { shader, anti_alias: true, ..Default::default() };
            let c = s.dst.center();
            let tf = self
                .state
                .transform
                .pre_translate(c.x, c.y)
                .pre_concat(sk::Transform::from_rotate(s.rot.to_degrees()))
                .pre_scale(s.dst.w / s.src.w, s.dst.h / s.src.h)
                .pre_translate(-(s.src.x + s.src.w * 0.5), -(s.src.y + s.src.h * 0.5));
            if let Some(r) = sk::Rect::from_xywh(s.src.x, s.src.y, s.src.w, s.src.h) {
                self.pixmap.fill_rect(r, &paint, tf, mask.as_ref());
            }
        }
    }
    fn draw_text(&mut self, _text: &str, _rect: Rect, _style: TextStyle, _color: Color, _h: Align, _v: Align) {}
    fn measure_text(&mut self, text: &str, style: TextStyle) -> Vec2 {
        Vec2::new(text.chars().count() as f32 * style.size * 0.52, style.size * 1.3)
    }
}
