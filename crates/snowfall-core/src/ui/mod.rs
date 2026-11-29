//! A small immediate-mode UI toolkit drawn through [`Canvas`], used for
//! the settings window on every platform. Widgets animate (hover, press,
//! toggles, page transitions) with per-widget springs keyed by id.

pub mod settings;

use crate::canvas::{Align, Canvas, FontWeight, Paint, Path, Stops, TextStyle};
use crate::math::{approach, v2, Color, Rect, Vec2};
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct Input {
    pub mouse: Vec2,
    pub mouse_valid: bool,
    pub down: bool,
    pub pressed: bool,
    pub released: bool,
    pub wheel: f32,
    pub dt: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub dark: bool,
    pub window: Color,
    pub sidebar: Color,
    pub card: Color,
    pub card_border: Color,
    pub control: Color,
    pub control_hover: Color,
    pub text: Color,
    pub text_dim: Color,
    pub accent: Color,
    pub accent_text: Color,
    pub danger: Color,
    pub shadow: Color,
}

impl Theme {
    pub fn dark() -> Self {
        Theme {
            dark: true,
            window: Color::rgba(0.07, 0.08, 0.13, 0.55),
            sidebar: Color::rgba(0.05, 0.06, 0.11, 0.35),
            card: Color::rgba(1.0, 1.0, 1.0, 0.055),
            card_border: Color::rgba(1.0, 1.0, 1.0, 0.08),
            control: Color::rgba(1.0, 1.0, 1.0, 0.09),
            control_hover: Color::rgba(1.0, 1.0, 1.0, 0.15),
            text: Color::rgba(0.96, 0.97, 1.0, 1.0),
            text_dim: Color::rgba(0.75, 0.79, 0.9, 0.8),
            accent: Color::hex(0x6ea8ff),
            accent_text: Color::WHITE,
            danger: Color::hex(0xff6b6b),
            shadow: Color::rgba(0.0, 0.0, 0.05, 0.35),
        }
    }
    pub fn light() -> Self {
        Theme {
            dark: false,
            window: Color::rgba(0.97, 0.98, 1.0, 0.55),
            sidebar: Color::rgba(0.93, 0.95, 1.0, 0.35),
            card: Color::rgba(1.0, 1.0, 1.0, 0.7),
            card_border: Color::rgba(0.2, 0.3, 0.6, 0.1),
            control: Color::rgba(0.15, 0.2, 0.4, 0.08),
            control_hover: Color::rgba(0.15, 0.2, 0.4, 0.14),
            text: Color::rgba(0.07, 0.09, 0.18, 1.0),
            text_dim: Color::rgba(0.3, 0.35, 0.5, 0.85),
            accent: Color::hex(0x2f6fe4),
            accent_text: Color::WHITE,
            danger: Color::hex(0xd93a3a),
            shadow: Color::rgba(0.1, 0.15, 0.35, 0.12),
        }
    }
}

#[derive(Default)]
pub struct UiState {
    anim: HashMap<u64, f32>,
    active: Option<u64>,
    pub scroll: f32,
    scroll_target: f32,
    pub content_h: f32,
    pub page: usize,
    page_anim: f32,
    pub time: f32,
    /// Something is animating; keep redrawing.
    pub busy: bool,
}

impl UiState {
    pub fn set_page(&mut self, p: usize) {
        if p != self.page {
            self.page = p;
            self.page_anim = 0.0;
            self.scroll = 0.0;
            self.scroll_target = 0.0;
        }
    }
}

pub fn hash_id(s: &str, salt: u64) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ salt;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Layout + interaction context for one frame of one content column.
pub struct Ui<'a> {
    pub c: &'a mut dyn Canvas,
    pub input: &'a Input,
    pub t: Theme,
    pub st: &'a mut UiState,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub clip: Rect,
    /// Measuring pass: lay out but draw nothing and ignore input.
    pub measuring: bool,
    salt: u64,
}

pub const ROW: f32 = 52.0;

impl<'a> Ui<'a> {
    pub fn new(c: &'a mut dyn Canvas, input: &'a Input, t: Theme, st: &'a mut UiState, area: Rect) -> Self {
        Ui { c, input, t, st, x: area.x, y: area.y, w: area.w, clip: area, measuring: false, salt: 0 }
    }

    pub fn id(&self, key: &str) -> u64 {
        hash_id(key, self.salt ^ (self.st.page as u64) << 40)
    }

    pub fn push_salt(&mut self, s: u64) -> u64 {
        let old = self.salt;
        self.salt = self.salt.wrapping_mul(31).wrapping_add(s);
        old
    }
    pub fn pop_salt(&mut self, old: u64) {
        self.salt = old;
    }

    /// Smoothly animated value for a widget.
    pub fn anim(&mut self, id: u64, target: f32, rate: f32) -> f32 {
        let dt = self.input.dt;
        let e = self.st.anim.entry(id).or_insert(target);
        *e = approach(*e, target, rate, dt);
        if (*e - target).abs() > 0.002 {
            self.st.busy = true;
        }
        *e
    }

    pub fn hovered(&self, r: Rect) -> bool {
        !self.measuring && self.input.mouse_valid && r.contains(self.input.mouse) && self.clip.contains(self.input.mouse)
    }

    /// Standard button behaviour; returns (hovered, held, clicked).
    pub fn interact(&mut self, id: u64, r: Rect) -> (bool, bool, bool) {
        if self.measuring {
            return (false, false, false);
        }
        let hov = self.hovered(r);
        if hov && self.input.pressed {
            self.st.active = Some(id);
        }
        let held = self.st.active == Some(id) && self.input.down;
        let clicked = self.st.active == Some(id) && self.input.released && hov;
        if self.input.released && self.st.active == Some(id) {
            self.st.active = None;
        }
        (hov, held, clicked)
    }

    pub fn space(&mut self, h: f32) {
        self.y += h;
    }

    // ------------------------------------------------------------ text

    pub fn text_at(&mut self, s: &str, r: Rect, size: f32, weight: FontWeight, color: Color, h: Align) {
        if !self.measuring {
            self.c.draw_text(s, r, TextStyle::new(size, weight), color, h, Align::Center);
        }
    }

    pub fn title(&mut self, s: &str, sub: &str) {
        let r = Rect::new(self.x, self.y, self.w, 40.0);
        self.text_at(s, r, 28.0, FontWeight::Semibold, self.t.text, Align::Start);
        self.y += 42.0;
        if !sub.is_empty() {
            let r = Rect::new(self.x, self.y, self.w, 22.0);
            self.text_at(sub, r, 14.0, FontWeight::Regular, self.t.text_dim, Align::Start);
            self.y += 26.0;
        }
        self.y += 14.0;
    }

    pub fn section(&mut self, s: &str) {
        self.y += 6.0;
        let r = Rect::new(self.x + 4.0, self.y, self.w, 22.0);
        self.text_at(s, r, 13.5, FontWeight::Semibold, self.t.text_dim, Align::Start);
        self.y += 28.0;
    }

    pub fn paragraph(&mut self, s: &str, size: f32) {
        // Simple word wrap using measured widths.
        let style = TextStyle::new(size, FontWeight::Regular);
        let mut line = String::new();
        let mut lines = Vec::new();
        for word in s.split_whitespace() {
            let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if self.c.measure_text(&candidate, style).x > self.w - 8.0 && !line.is_empty() {
                lines.push(std::mem::replace(&mut line, word.to_string()));
            } else {
                line = candidate;
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        let lh = size * 1.45;
        for l in lines {
            let r = Rect::new(self.x + 4.0, self.y, self.w, lh);
            self.text_at(&l, r, size, FontWeight::Regular, self.t.text_dim, Align::Start);
            self.y += lh;
        }
        self.y += 6.0;
    }

    // ------------------------------------------------------------ cards

    /// A rounded card; content is laid out inside with padding.
    pub fn card(&mut self, key: &str, f: impl FnOnce(&mut Ui)) {
        let pad = 18.0;
        let start = self.y;
        let (x, w) = (self.x, self.w);
        // Measure.
        let was = self.measuring;
        self.measuring = true;
        self.x = x + pad;
        self.w = w - pad * 2.0;
        self.y = start + pad * 0.6;
        let old = self.push_salt(hash_id(key, 7));
        // Run once to measure by layout only (draw nothing).
        // We cannot run `f` twice (FnOnce), so measure via a recorded height cache.
        let id = self.id(key);
        self.pop_salt(old);
        let h = self.st.anim.get(&(id ^ 0x5151)).copied().unwrap_or(120.0);
        self.measuring = was;
        let r = Rect::new(x, start, w, h);
        if !self.measuring && r.intersects(&self.clip) {
            self.c.fill_round_rect(r.translate(v2(0.0, 2.0)), 16.0, &Paint::Solid(self.t.shadow.mul_alpha(0.4)));
            self.c.fill_round_rect(r, 16.0, &Paint::Solid(self.t.card));
            self.c.stroke_round_rect(r.inset(0.5), 16.0, 1.0, &Paint::Solid(self.t.card_border));
        }
        let old = self.push_salt(hash_id(key, 7));
        self.x = x + pad;
        self.w = w - pad * 2.0;
        self.y = start + pad * 0.6;
        f(self);
        self.pop_salt(old);
        let real_h = self.y - start + pad * 0.6;
        if (real_h - h).abs() > 0.5 {
            self.st.busy = true;
        }
        self.st.anim.insert(id ^ 0x5151, real_h);
        self.x = x;
        self.w = w;
        self.y = start + real_h + 14.0;
    }

    fn row_label(&mut self, label: &str, desc: &str, r: Rect) {
        if desc.is_empty() {
            self.text_at(label, r, 14.5, FontWeight::Medium, self.t.text, Align::Start);
        } else {
            let top = Rect::new(r.x, r.y + 4.0, r.w, r.h * 0.5);
            let bot = Rect::new(r.x, r.y + r.h * 0.5 - 1.0, r.w, r.h * 0.45);
            self.text_at(label, top, 14.5, FontWeight::Medium, self.t.text, Align::Start);
            self.text_at(desc, bot, 12.5, FontWeight::Regular, self.t.text_dim, Align::Start);
        }
    }

    fn divider(&mut self) {
        if !self.measuring {
            let y = self.y - 0.5;
            self.c.line(v2(self.x, y), v2(self.x + self.w, y), 1.0, &Paint::Solid(self.t.card_border));
        }
    }

    // ------------------------------------------------------------ controls

    pub fn toggle(&mut self, key: &str, label: &str, desc: &str, v: &mut bool) -> bool {
        let id = self.id(key);
        let r = Rect::new(self.x, self.y, self.w, ROW);
        let sw = Rect::new(r.right() - 50.0, r.center().y - 13.0, 46.0, 26.0);
        let (hov, _, clicked) = self.interact(id, r);
        if clicked {
            *v = !*v;
        }
        let k = self.anim(id, if *v { 1.0 } else { 0.0 }, 16.0);
        let h = self.anim(id ^ 1, if hov { 1.0 } else { 0.0 }, 14.0);
        if !self.measuring {
            self.row_label(label, desc, Rect::new(r.x, r.y, r.w - 70.0, r.h));
            let off = self.t.control.lerp(self.t.control_hover, h);
            let track = off.lerp(self.t.accent, k);
            self.c.fill_round_rect(sw, 13.0, &Paint::Solid(track));
            if k < 0.5 {
                self.c.stroke_round_rect(sw.inset(0.5), 13.0, 1.0, &Paint::Solid(self.t.text_dim.mul_alpha(0.5 * (1.0 - k))));
            }
            let kx = sw.x + 13.0 + k * 20.0;
            let kr = 9.5 + h * 1.0;
            self.c.fill_ellipse(v2(kx, sw.center().y + 1.0), kr, kr, &Paint::Solid(Color::rgba(0.0, 0.0, 0.1, 0.2)));
            let knob = if self.t.dark || k > 0.5 { Color::WHITE } else { self.t.text_dim };
            self.c.fill_ellipse(v2(kx, sw.center().y), kr, kr, &Paint::Solid(knob));
        }
        self.y += ROW;
        self.divider();
        clicked
    }

    /// Slider with a value label; `fmt` renders the value.
    pub fn slider(&mut self, key: &str, label: &str, v: &mut f32, min: f32, max: f32, fmt: impl Fn(f32) -> String) -> bool {
        let id = self.id(key);
        let r = Rect::new(self.x, self.y, self.w, ROW + 6.0);
        let track_w = (self.w * 0.48).min(320.0);
        let track = Rect::new(r.right() - track_w - 6.0, r.center().y - 2.5, track_w, 5.0);
        let hit = track.inset_xy(-10.0, -14.0);
        let (hov, held, _) = self.interact(id, hit);
        let mut changed = false;
        if held {
            let t = ((self.input.mouse.x - track.x) / track.w).clamp(0.0, 1.0);
            let nv = min + (max - min) * t;
            if (nv - *v).abs() > f32::EPSILON {
                *v = nv;
                changed = true;
            }
        }
        let t = ((*v - min) / (max - min)).clamp(0.0, 1.0);
        let k = self.anim(id, t, 22.0);
        let h = self.anim(id ^ 1, if hov || held { 1.0 } else { 0.0 }, 14.0);
        if !self.measuring {
            let lr = Rect::new(r.x, r.y, r.w - track_w - 90.0, r.h);
            self.row_label(label, "", lr);
            let vr = Rect::new(track.x - 84.0, r.y, 74.0, r.h);
            self.text_at(&fmt(*v), vr, 13.0, FontWeight::Medium, self.t.text_dim, Align::End);
            self.c.fill_round_rect(track, 2.5, &Paint::Solid(self.t.control_hover));
            let fill = Rect::new(track.x, track.y, track.w * k, track.h);
            self.c.fill_round_rect(fill, 2.5, &Paint::Linear { start: v2(track.x, 0.0), end: v2(track.right(), 0.0), stops: Stops::two(self.t.accent.lighten(0.2), self.t.accent) });
            let kx = track.x + track.w * k;
            let kr = 9.0 + h * 2.0;
            self.c.fill_ellipse(v2(kx, track.center().y + 1.2), kr, kr, &Paint::Solid(Color::rgba(0.0, 0.0, 0.1, 0.22)));
            self.c.fill_ellipse(v2(kx, track.center().y), kr, kr, &Paint::Solid(Color::WHITE));
            self.c.fill_ellipse(v2(kx, track.center().y), kr * 0.4, kr * 0.4, &Paint::Solid(self.t.accent));
        }
        self.y += ROW + 6.0;
        self.divider();
        changed
    }

    /// Segmented control; returns true if the selection changed.
    pub fn segmented(&mut self, key: &str, label: &str, options: &[&str], sel: &mut usize) -> bool {
        let id = self.id(key);
        let has_label = !label.is_empty();
        let style = TextStyle::new(13.0, FontWeight::Medium);
        let widths: Vec<f32> = options.iter().map(|o| self.c.measure_text(o, style).x + 26.0).collect();
        let total: f32 = widths.iter().sum::<f32>() + 8.0;
        let stacked = has_label && total > self.w * 0.62;
        let h = 34.0;
        let row_h = if stacked { ROW + h } else { ROW };
        let seg_x = if stacked || !has_label { self.x } else { self.x + self.w - total };
        let seg_y = if stacked { self.y + ROW - 10.0 } else { self.y + (ROW - h) * 0.5 };
        let seg = Rect::new(seg_x, seg_y, total.min(self.w), h);
        if has_label && !self.measuring {
            self.row_label(label, "", Rect::new(self.x, self.y, self.w - if stacked { 0.0 } else { total }, ROW));
        }
        let mut changed = false;
        let mut xs = Vec::new();
        let mut x = seg.x + 4.0;
        for (i, w) in widths.iter().enumerate() {
            let r = Rect::new(x, seg.y + 4.0, *w, h - 8.0);
            xs.push(r);
            let (_, _, clicked) = self.interact(id ^ ((i as u64 + 1) * 977), r);
            if clicked && *sel != i {
                *sel = i;
                changed = true;
            }
            x += w;
        }
        let target = xs.get(*sel).copied().unwrap_or(seg);
        let ax = self.anim(id, target.x, 18.0);
        let aw = self.anim(id ^ 3, target.w, 18.0);
        if !self.measuring {
            self.c.fill_round_rect(seg, 10.0, &Paint::Solid(self.t.control));
            let pill = Rect::new(ax, target.y, aw, target.h);
            self.c.fill_round_rect(pill, 8.0, &Paint::Solid(self.t.accent));
            for (i, (o, r)) in options.iter().zip(xs.iter()).enumerate() {
                let col = if i == *sel { self.t.accent_text } else { self.t.text };
                self.c.draw_text(o, *r, style, col, Align::Center, Align::Center);
            }
        }
        self.y += row_h;
        if has_label {
            self.divider();
        }
        changed
    }

    pub fn button(&mut self, key: &str, label: &str, primary: bool) -> bool {
        let style = TextStyle::new(14.0, FontWeight::Semibold);
        let w = self.c.measure_text(label, style).x + 36.0;
        let r = Rect::new(self.x, self.y, w, 38.0);
        let clicked = self.button_at(key, label, r, primary);
        self.y += 46.0;
        clicked
    }

    /// Horizontal row of buttons; returns the index clicked.
    pub fn button_row(&mut self, key: &str, labels: &[&str], primary_first: bool) -> Option<usize> {
        let style = TextStyle::new(14.0, FontWeight::Semibold);
        let mut x = self.x;
        let mut y = self.y;
        let mut out = None;
        for (i, l) in labels.iter().enumerate() {
            let w = self.c.measure_text(l, style).x + 36.0;
            if x + w > self.x + self.w {
                x = self.x;
                y += 46.0;
            }
            let r = Rect::new(x, y, w, 38.0);
            if self.button_at(&format!("{key}.{i}"), l, r, primary_first && i == 0) {
                out = Some(i);
            }
            x += w + 10.0;
        }
        self.y = y + 46.0;
        out
    }

    pub fn button_at(&mut self, key: &str, label: &str, r: Rect, primary: bool) -> bool {
        let id = self.id(key);
        let (hov, held, clicked) = self.interact(id, r);
        let h = self.anim(
            id,
            if held {
                2.0
            } else if hov {
                1.0
            } else {
                0.0
            },
            18.0,
        );
        if !self.measuring {
            let rr = r.inset(h.clamp(1.0, 2.0) * 0.5 - 0.5 + (h - 1.0).max(0.0));
            if primary {
                self.c.fill_round_rect(rr.translate(v2(0.0, 2.0)), 11.0, &Paint::Solid(self.t.accent.with_alpha(0.25)));
                self.c.fill_round_rect(rr, 11.0, &Paint::Linear { start: v2(0.0, rr.y), end: v2(0.0, rr.bottom()), stops: Stops::two(self.t.accent.lighten(0.15 + 0.1 * h.min(1.0)), self.t.accent) });
            } else {
                let bg = self.t.control.lerp(self.t.control_hover, h.min(1.0));
                self.c.fill_round_rect(rr, 11.0, &Paint::Solid(bg));
                self.c.stroke_round_rect(rr.inset(0.5), 11.0, 1.0, &Paint::Solid(self.t.card_border));
            }
            let col = if primary { self.t.accent_text } else { self.t.text };
            self.c.draw_text(label, rr, TextStyle::new(14.0, FontWeight::Semibold), col, Align::Center, Align::Center);
        }
        clicked
    }

    /// Row of colour swatches; returns true if a new colour was picked.
    pub fn swatches(&mut self, key: &str, label: &str, palette: &[u32], v: &mut Color) -> bool {
        let id = self.id(key);
        let size = 26.0;
        let gap = 8.0;
        let total = palette.len() as f32 * (size + gap);
        let stacked = total > self.w * 0.62;
        let row_h = if stacked { ROW + size + 6.0 } else { ROW };
        if !self.measuring {
            self.row_label(label, "", Rect::new(self.x, self.y, self.w, ROW));
        }
        let start_x = if stacked { self.x } else { self.x + self.w - total };
        let y = if stacked { self.y + ROW - 8.0 } else { self.y + (ROW - size) * 0.5 };
        let mut changed = false;
        for (i, hex) in palette.iter().enumerate() {
            let r = Rect::new(start_x + i as f32 * (size + gap), y, size, size);
            let (hov, _, clicked) = self.interact(id ^ ((i as u64 + 1) * 7919), r);
            let col = Color::hex(*hex);
            if clicked {
                *v = col;
                changed = true;
            }
            let sel = v.to_u32() == *hex;
            let k = self.anim(
                id ^ ((i as u64 + 1) * 131),
                if sel {
                    1.0
                } else if hov {
                    0.5
                } else {
                    0.0
                },
                16.0,
            );
            if !self.measuring {
                let c = r.center();
                if k > 0.01 {
                    self.c.stroke_ellipse(c, size * 0.5 + 3.0, size * 0.5 + 3.0, 2.0, &Paint::Solid(self.t.accent.mul_alpha(k)));
                }
                self.c.fill_ellipse(c, size * 0.5, size * 0.5, &Paint::Radial { center: c + v2(-4.0, -5.0), radius: v2(size * 0.8, size * 0.8), stops: Stops::two(col.lighten(0.25), col) });
                self.c.stroke_ellipse(c, size * 0.5, size * 0.5, 1.0, &Paint::Solid(Color::rgba(0.0, 0.0, 0.0, 0.15)));
            }
        }
        self.y += row_h;
        self.divider();
        changed
    }

    /// Key/value information row.
    pub fn info(&mut self, label: &str, value: &str) {
        let r = Rect::new(self.x, self.y, self.w, 40.0);
        if !self.measuring {
            self.text_at(label, r, 14.0, FontWeight::Regular, self.t.text_dim, Align::Start);
            self.text_at(value, r, 14.0, FontWeight::Semibold, self.t.text, Align::End);
        }
        self.y += 40.0;
        self.divider();
    }

    /// Reserve a rectangle of the given height for custom drawing.
    pub fn reserve(&mut self, h: f32) -> Rect {
        let r = Rect::new(self.x, self.y, self.w, h);
        self.y += h + 10.0;
        r
    }
}

/// Simple vector icons for the sidebar, drawn centred at `c`.
pub fn sidebar_icon(cv: &mut dyn Canvas, index: usize, c: Vec2, col: Color) {
    let p = Paint::Solid(col);
    let w = 1.8;
    match index {
        0 => {
            // Overview: house.
            let mut path = Path::new();
            path.polygon(&[c + v2(-8.0, -1.0), c + v2(0.0, -8.0), c + v2(8.0, -1.0), c + v2(8.0, 8.0), c + v2(-8.0, 8.0)]);
            cv.stroke_path(&path, w, &p);
        }
        1 => {
            // Weather: cloud with snow.
            cv.stroke_ellipse(c + v2(-3.0, -2.0), 5.0, 4.5, w, &p);
            cv.stroke_ellipse(c + v2(3.0, -1.0), 5.5, 4.0, w, &p);
            for dx in [-4.0f32, 0.0, 4.0] {
                cv.fill_ellipse(c + v2(dx, 7.0), 1.3, 1.3, &p);
            }
        }
        2 => {
            // Physics: snowflake.
            for k in 0..3 {
                let a = k as f32 * std::f32::consts::PI / 3.0;
                let d = v2(a.cos(), a.sin()) * 8.5;
                cv.line(c - d, c + d, w, &p);
            }
        }
        3 => {
            // Interactions: pointer.
            let mut path = Path::new();
            path.polygon(&[c + v2(-6.0, -8.0), c + v2(6.0, 2.0), c + v2(0.0, 2.5), c + v2(-3.0, 8.5)]);
            cv.stroke_path(&path, w, &p);
        }
        4 => {
            // Snowmen.
            cv.stroke_ellipse(c + v2(0.0, 4.0), 5.5, 5.5, w, &p);
            cv.stroke_ellipse(c + v2(0.0, -5.0), 3.8, 3.8, w, &p);
        }
        5 => {
            // Snowplows.
            cv.stroke_round_rect(Rect::new(c.x - 9.0, c.y - 3.0, 12.0, 7.0), 2.0, w, &p);
            cv.stroke_round_rect(Rect::new(c.x - 4.0, c.y - 8.0, 6.0, 5.0), 1.5, w, &p);
            cv.line(c + v2(5.0, -5.0), c + v2(9.0, 5.0), w, &p);
            cv.fill_ellipse(c + v2(-6.0, 6.0), 2.0, 2.0, &p);
            cv.fill_ellipse(c + v2(1.0, 6.0), 2.0, 2.0, &p);
        }
        6 => {
            // Wallpaper: picture.
            cv.stroke_round_rect(Rect::new(c.x - 9.0, c.y - 7.0, 18.0, 14.0), 2.5, w, &p);
            let mut m = Path::new();
            m.move_to(c + v2(-8.0, 5.0));
            m.line_to(c + v2(-2.0, -1.0));
            m.line_to(c + v2(2.0, 3.0));
            m.line_to(c + v2(5.0, 0.0));
            m.line_to(c + v2(8.0, 4.0));
            cv.stroke_path(&m, w, &p);
        }
        7 => {
            // Dock.
            cv.stroke_round_rect(Rect::new(c.x - 10.0, c.y + 1.0, 20.0, 7.0), 3.5, w, &p);
            for dx in [-5.0f32, 0.0, 5.0] {
                cv.fill_round_rect(Rect::new(c.x + dx - 1.8, c.y - 6.0, 3.6, 3.6), 1.0, &p);
            }
        }
        8 => {
            // Performance: gauge.
            let mut a = Path::new();
            a.move_to(c + v2(-8.0, 4.0));
            a.quad_to(c + v2(0.0, -12.0), c + v2(8.0, 4.0));
            cv.stroke_path(&a, w, &p);
            cv.line(c + v2(0.0, 4.0), c + v2(4.0, -3.0), w, &p);
        }
        9 => {
            // General: gear.
            cv.stroke_ellipse(c, 4.0, 4.0, w, &p);
            for k in 0..8 {
                let a = k as f32 * std::f32::consts::PI / 4.0;
                let d = v2(a.cos(), a.sin());
                cv.line(c + d * 6.0, c + d * 8.5, w, &p);
            }
        }
        _ => {
            // About: info.
            cv.stroke_ellipse(c, 8.5, 8.5, w, &p);
            cv.line(c + v2(0.0, -1.0), c + v2(0.0, 4.5), w, &p);
            cv.fill_ellipse(c + v2(0.0, -4.5), 1.2, 1.2, &p);
        }
    }
}
