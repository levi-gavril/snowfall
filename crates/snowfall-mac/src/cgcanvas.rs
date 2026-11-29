//! CoreGraphics implementation of the core `Canvas` trait (drawing into a
//! flipped NSView, so y grows downwards like everywhere else in Snowfall).

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSColor, NSFont, NSFontAttributeName, NSFontWeightBold, NSFontWeightMedium, NSFontWeightRegular, NSFontWeightSemibold, NSForegroundColorAttributeName, NSStringDrawing};
use objc2_core_foundation::{CFData, CFRetained, CGAffineTransform, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::*;
use objc2_foundation::{NSDictionary, NSString};
use snowfall_core::canvas::{Align, Canvas, FontWeight, ImageData, ImageId, Paint, Path, PathCmd, Sprite, Stops, TextStyle};
use snowfall_core::math::{Color, Rect, Vec2};
use std::collections::HashMap;

fn r(r: Rect) -> CGRect {
    CGRect::new(CGPoint::new(r.x as CGFloat, r.y as CGFloat), CGSize::new(r.w as CGFloat, r.h as CGFloat))
}

/// CPU copies of images plus their CGImage (created lazily).
#[derive(Default)]
pub struct ImageCache {
    images: Vec<(ImageData, Option<CFRetained<CGImage>>)>,
    subs: HashMap<(u32, u32, u32), CFRetained<CGImage>>,
}

impl ImageCache {
    pub fn add(&mut self, img: ImageData) -> ImageId {
        self.images.push((img, None));
        (self.images.len() - 1) as ImageId
    }

    fn get(&mut self, id: ImageId) -> Option<CFRetained<CGImage>> {
        let (data, cached) = self.images.get_mut(id as usize)?;
        if cached.is_none() {
            let cf = CFData::from_bytes(&data.rgba);
            let provider = CGDataProvider::with_cf_data(Some(&cf))?;
            let cs = CGColorSpace::new_device_rgb()?;
            let img = unsafe {
                CGImage::new(
                    data.width as usize,
                    data.height as usize,
                    8,
                    32,
                    data.width as usize * 4,
                    Some(&cs),
                    CGBitmapInfo(CGImageAlphaInfo::PremultipliedLast.0),
                    Some(&provider),
                    std::ptr::null(),
                    true,
                    CGColorRenderingIntent::RenderingIntentDefault,
                )
            }?;
            *cached = Some(img);
        }
        cached.clone()
    }

    fn sub(&mut self, id: ImageId, src: Rect) -> Option<CFRetained<CGImage>> {
        let key = (id, src.x as u32, src.y as u32);
        if let Some(i) = self.subs.get(&key) {
            return Some(i.clone());
        }
        let full = self.get(id)?;
        let sub = CGImage::with_image_in_rect(Some(&full), r(src))?;
        self.subs.insert(key, sub.clone());
        Some(sub)
    }
}

pub struct CgCanvas<'a> {
    ctx: &'a CGContext,
    cache: &'a mut ImageCache,
    cs: CFRetained<CGColorSpace>,
    layers: Vec<u32>,
    fonts: HashMap<(u32, u8), Retained<NSFont>>,
}

impl<'a> CgCanvas<'a> {
    pub fn new(ctx: &'a CGContext, cache: &'a mut ImageCache) -> Self {
        CGContext::set_line_cap(Some(ctx), CGLineCap::Round);
        CGContext::set_line_join(Some(ctx), CGLineJoin::Round);
        CgCanvas { ctx, cache, cs: CGColorSpace::new_device_rgb().expect("rgb colour space"), layers: Vec::new(), fonts: HashMap::new() }
    }

    fn c(&self) -> Option<&CGContext> {
        Some(self.ctx)
    }

    fn emit(&self, path: &Path) {
        let c = self.c();
        CGContext::begin_path(c);
        for cmd in &path.cmds {
            match *cmd {
                PathCmd::Move(p) => CGContext::move_to_point(c, p.x as CGFloat, p.y as CGFloat),
                PathCmd::Line(p) => CGContext::add_line_to_point(c, p.x as CGFloat, p.y as CGFloat),
                PathCmd::Quad(a, p) => CGContext::add_quad_curve_to_point(c, a.x as CGFloat, a.y as CGFloat, p.x as CGFloat, p.y as CGFloat),
                PathCmd::Cubic(a, b, p) => CGContext::add_curve_to_point(c, a.x as CGFloat, a.y as CGFloat, b.x as CGFloat, b.y as CGFloat, p.x as CGFloat, p.y as CGFloat),
                PathCmd::Close => CGContext::close_path(c),
            }
        }
    }

    fn gradient(&self, stops: &Stops) -> Option<CFRetained<CGGradient>> {
        let mut comps: Vec<CGFloat> = Vec::new();
        let mut locs: Vec<CGFloat> = Vec::new();
        for s in stops.as_slice() {
            comps.extend_from_slice(&[s.color.r as CGFloat, s.color.g as CGFloat, s.color.b as CGFloat, s.color.a.clamp(0.0, 1.0) as CGFloat]);
            locs.push(s.offset as CGFloat);
        }
        unsafe { CGGradient::with_color_components(Some(&self.cs), comps.as_ptr(), locs.as_ptr(), locs.len()) }
    }

    /// Fill (or, with `stroke`, stroke) the current path with a paint.
    fn paint_current(&self, p: &Paint, stroke: Option<f32>) {
        let c = self.c();
        match *p {
            Paint::Solid(col) => {
                if let Some(w) = stroke {
                    CGContext::set_line_width(c, w as CGFloat);
                    CGContext::set_rgb_stroke_color(c, col.r as CGFloat, col.g as CGFloat, col.b as CGFloat, col.a as CGFloat);
                    CGContext::stroke_path(c);
                } else {
                    CGContext::set_rgb_fill_color(c, col.r as CGFloat, col.g as CGFloat, col.b as CGFloat, col.a as CGFloat);
                    CGContext::fill_path(c);
                }
            }
            Paint::Linear { start, end, stops } => {
                CGContext::save_g_state(c);
                if let Some(w) = stroke {
                    CGContext::set_line_width(c, w as CGFloat);
                    CGContext::replace_path_with_stroked_path(c);
                }
                CGContext::clip(c);
                let g = self.gradient(&stops);
                let opts = CGGradientDrawingOptions::DrawsBeforeStartLocation | CGGradientDrawingOptions::DrawsAfterEndLocation;
                CGContext::draw_linear_gradient(c, g.as_deref(), CGPoint::new(start.x as CGFloat, start.y as CGFloat), CGPoint::new(end.x as CGFloat, end.y as CGFloat), opts);
                CGContext::restore_g_state(c);
            }
            Paint::Radial { center, radius, stops } => {
                CGContext::save_g_state(c);
                if let Some(w) = stroke {
                    CGContext::set_line_width(c, w as CGFloat);
                    CGContext::replace_path_with_stroked_path(c);
                }
                CGContext::clip(c);
                let g = self.gradient(&stops);
                let rx = radius.x.max(0.01) as CGFloat;
                let ry = radius.y.max(0.01) as CGFloat;
                CGContext::translate_ctm(c, center.x as CGFloat, center.y as CGFloat);
                CGContext::scale_ctm(c, 1.0, ry / rx);
                let opts = CGGradientDrawingOptions::DrawsAfterEndLocation;
                CGContext::draw_radial_gradient(c, g.as_deref(), CGPoint::new(0.0, 0.0), 0.0, CGPoint::new(0.0, 0.0), rx, opts);
                CGContext::restore_g_state(c);
            }
        }
    }

    fn font(&mut self, st: TextStyle) -> Retained<NSFont> {
        let key = ((st.size * 10.0) as u32, st.weight as u8);
        if let Some(f) = self.fonts.get(&key) {
            return f.clone();
        }
        let w = unsafe {
            match st.weight {
                FontWeight::Regular => NSFontWeightRegular,
                FontWeight::Medium => NSFontWeightMedium,
                FontWeight::Semibold => NSFontWeightSemibold,
                FontWeight::Bold => NSFontWeightBold,
            }
        };
        let f = NSFont::systemFontOfSize_weight(st.size as CGFloat, w);
        self.fonts.insert(key, f.clone());
        f
    }

    fn attrs(&mut self, st: TextStyle, color: Color) -> Retained<NSDictionary<NSString, AnyObject>> {
        let font = self.font(st);
        let col = NSColor::colorWithSRGBRed_green_blue_alpha(color.r as CGFloat, color.g as CGFloat, color.b as CGFloat, color.a as CGFloat);
        unsafe {
            let keys: [&NSString; 2] = [NSFontAttributeName, NSForegroundColorAttributeName];
            let objs: [&AnyObject; 2] = [&*font as &AnyObject, &*col as &AnyObject];
            NSDictionary::from_slices(&keys, &objs)
        }
    }
}

impl Canvas for CgCanvas<'_> {
    fn save(&mut self) {
        CGContext::save_g_state(self.c());
        self.layers.push(0);
    }
    fn restore(&mut self) {
        let n = self.layers.pop().unwrap_or(0);
        for _ in 0..n {
            CGContext::end_transparency_layer(self.c());
        }
        CGContext::restore_g_state(self.c());
    }
    fn translate(&mut self, d: Vec2) {
        CGContext::translate_ctm(self.c(), d.x as CGFloat, d.y as CGFloat);
    }
    fn scale(&mut self, sx: f32, sy: f32) {
        CGContext::scale_ctm(self.c(), sx as CGFloat, sy as CGFloat);
    }
    fn rotate(&mut self, radians: f32) {
        CGContext::rotate_ctm(self.c(), radians as CGFloat);
    }
    fn clip_rect(&mut self, rr: Rect) {
        CGContext::clip_to_rect(self.c(), r(rr));
    }
    fn push_opacity(&mut self, alpha: f32) {
        CGContext::set_alpha(self.c(), alpha.clamp(0.0, 1.0) as CGFloat);
        unsafe { CGContext::begin_transparency_layer(self.c(), None) };
        if let Some(l) = self.layers.last_mut() {
            *l += 1;
        }
    }
    fn clear_rect(&mut self, rr: Rect) {
        CGContext::clear_rect(self.c(), r(rr));
    }
    fn fill_rect(&mut self, rr: Rect, p: &Paint) {
        CGContext::begin_path(self.c());
        CGContext::add_rect(self.c(), r(rr));
        self.paint_current(p, None);
    }
    fn fill_round_rect(&mut self, rr: Rect, radius: f32, p: &Paint) {
        let mut path = Path::new();
        path.round_rect(rr, radius);
        self.fill_path(&path, p);
    }
    fn stroke_round_rect(&mut self, rr: Rect, radius: f32, width: f32, p: &Paint) {
        let mut path = Path::new();
        path.round_rect(rr, radius);
        self.stroke_path(&path, width, p);
    }
    fn fill_ellipse(&mut self, c: Vec2, rx: f32, ry: f32, p: &Paint) {
        CGContext::begin_path(self.c());
        CGContext::add_ellipse_in_rect(self.c(), r(Rect::new(c.x - rx, c.y - ry, rx * 2.0, ry * 2.0)));
        self.paint_current(p, None);
    }
    fn stroke_ellipse(&mut self, c: Vec2, rx: f32, ry: f32, width: f32, p: &Paint) {
        CGContext::begin_path(self.c());
        CGContext::add_ellipse_in_rect(self.c(), r(Rect::new(c.x - rx, c.y - ry, rx * 2.0, ry * 2.0)));
        self.paint_current(p, Some(width));
    }
    fn fill_path(&mut self, path: &Path, p: &Paint) {
        self.emit(path);
        self.paint_current(p, None);
    }
    fn stroke_path(&mut self, path: &Path, width: f32, p: &Paint) {
        self.emit(path);
        self.paint_current(p, Some(width));
    }
    fn line(&mut self, a: Vec2, b: Vec2, width: f32, p: &Paint) {
        CGContext::begin_path(self.c());
        CGContext::move_to_point(self.c(), a.x as CGFloat, a.y as CGFloat);
        CGContext::add_line_to_point(self.c(), b.x as CGFloat, b.y as CGFloat);
        self.paint_current(p, Some(width));
    }
    fn draw_image(&mut self, img: ImageId, dst: Rect, opacity: f32) {
        let Some(image) = self.cache.get(img) else { return };
        let c = self.c();
        CGContext::save_g_state(c);
        CGContext::set_alpha(c, opacity.clamp(0.0, 1.0) as CGFloat);
        // The view is flipped; images must be drawn upright.
        CGContext::translate_ctm(c, dst.x as CGFloat, (dst.y + dst.h) as CGFloat);
        CGContext::scale_ctm(c, 1.0, -1.0);
        CGContext::draw_image(c, r(Rect::new(0.0, 0.0, dst.w, dst.h)), Some(&image));
        CGContext::restore_g_state(c);
    }
    fn draw_sprites(&mut self, atlas: ImageId, sprites: &[Sprite]) {
        for s in sprites {
            if s.alpha <= 0.01 {
                continue;
            }
            let Some(img) = self.cache.sub(atlas, s.src) else { continue };
            let c = self.c();
            let ctr = s.dst.center();
            CGContext::save_g_state(c);
            CGContext::set_alpha(c, s.alpha.clamp(0.0, 1.0) as CGFloat);
            CGContext::translate_ctm(c, ctr.x as CGFloat, ctr.y as CGFloat);
            if s.rot != 0.0 {
                CGContext::rotate_ctm(c, s.rot as CGFloat);
            }
            CGContext::scale_ctm(c, 1.0, -1.0);
            CGContext::draw_image(c, r(Rect::new(-s.dst.w * 0.5, -s.dst.h * 0.5, s.dst.w, s.dst.h)), Some(&img));
            CGContext::restore_g_state(c);
        }
    }
    fn draw_text(&mut self, text: &str, rect: Rect, style: TextStyle, color: Color, h: Align, v: Align) {
        if text.is_empty() {
            return;
        }
        let attrs = self.attrs(style, color);
        let s = NSString::from_str(text);
        let size = unsafe { s.sizeWithAttributes(Some(&attrs)) };
        let (w, hh) = (size.width as f32, size.height as f32);
        let x = match h {
            Align::Start => rect.x,
            Align::Center => rect.x + (rect.w - w) * 0.5,
            Align::End => rect.right() - w,
        };
        let y = match v {
            Align::Start => rect.y,
            Align::Center => rect.y + (rect.h - hh) * 0.5,
            Align::End => rect.bottom() - hh,
        };
        unsafe { s.drawInRect_withAttributes(r(Rect::new(x, y, w.max(rect.w.min(w + 2.0)), hh)), Some(&attrs)) };
    }
    fn measure_text(&mut self, text: &str, style: TextStyle) -> Vec2 {
        let attrs = self.attrs(style, Color::WHITE);
        let s = NSString::from_str(text);
        let size = unsafe { s.sizeWithAttributes(Some(&attrs)) };
        Vec2::new(size.width as f32, size.height as f32)
    }
}

#[allow(dead_code)]
fn _identity() -> CGAffineTransform {
    CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 }
}
