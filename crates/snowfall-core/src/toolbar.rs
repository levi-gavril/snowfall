//! The Snowman Workshop toolbar shown in interactive mode: a floating
//! frosted panel with tools, the dog whistle, a thermometer slider and a
//! close button.

use crate::canvas::{Align, Canvas, FontWeight, Paint, Path, Stops, TextStyle};
use crate::math::{approach, v2, Color, Rect, Vec2};
use crate::render::snowman::{ball, carrot, star_path};
use crate::surfaces::MonitorInfo;
use crate::tools::Tool;
use crate::world::World;

pub const T_MIN: f32 = -25.0;
pub const T_MAX: f32 = 15.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Item {
    Tool(Tool),
    /// The dog whistle: click anywhere and the dog comes to that spot.
    Whistle,
    Temperature,
    Close,
}

#[derive(Clone, Debug, Default)]
pub struct Toolbar {
    pub rect: Rect,
    pub scale: f32,
    pub hover: Option<Item>,
    pub dragging_temp: bool,
    /// The whistle is picked: clicks whistle for the dog instead of using
    /// a tool.
    pub whistle: bool,
    appear: f32,
    hover_anim: [f32; 10],
}

/// Toolbar slots: the tools, then the whistle.
const SLOTS: usize = Tool::ALL.len() + 1;
const WHISTLE_SLOT: usize = Tool::ALL.len();

impl Toolbar {
    fn btn(&self) -> f32 {
        46.0 * self.scale
    }
    fn pad(&self) -> f32 {
        8.0 * self.scale
    }

    pub fn layout(&mut self, m: &MonitorInfo) {
        self.scale = m.scale;
        let s = self.scale;
        let w = SLOTS as f32 * (46.0 + 6.0) * s + 230.0 * s + 52.0 * s + 16.0 * s;
        let h = 62.0 * s;
        self.rect = Rect::new(m.work.center().x - w * 0.5, m.work.y + 16.0 * s, w, h);
    }

    fn tool_rect(&self, i: usize) -> Rect {
        let s = self.scale;
        Rect::new(self.rect.x + self.pad() + i as f32 * (46.0 + 6.0) * s, self.rect.y + (self.rect.h - self.btn()) * 0.5, self.btn(), self.btn())
    }

    pub fn temp_rect(&self) -> Rect {
        let s = self.scale;
        let x = self.tool_rect(SLOTS - 1).right() + 14.0 * s;
        Rect::new(x, self.rect.y + 10.0 * s, 222.0 * s, self.rect.h - 20.0 * s)
    }

    fn track(&self) -> Rect {
        let r = self.temp_rect();
        let s = self.scale;
        Rect::new(r.x + 34.0 * s, r.center().y + 7.0 * s, r.w - 44.0 * s, 6.0 * s)
    }

    fn close_rect(&self) -> Rect {
        let s = self.scale;
        Rect::new(self.rect.right() - 44.0 * s, self.rect.y + (self.rect.h - 36.0 * s) * 0.5, 36.0 * s, 36.0 * s)
    }

    pub fn contains(&self, p: Vec2) -> bool {
        self.rect.inset(-4.0).contains(p)
    }

    pub fn item_at(&self, p: Vec2) -> Option<Item> {
        if !self.contains(p) {
            return None;
        }
        for (i, t) in Tool::ALL.iter().enumerate() {
            if self.tool_rect(i).inset(-3.0).contains(p) {
                return Some(Item::Tool(*t));
            }
        }
        if self.tool_rect(WHISTLE_SLOT).inset(-3.0).contains(p) {
            return Some(Item::Whistle);
        }
        if self.temp_rect().contains(p) {
            return Some(Item::Temperature);
        }
        if self.close_rect().contains(p) {
            return Some(Item::Close);
        }
        None
    }

    /// Temperature (°C) for a pointer x over the slider.
    pub fn temp_for_x(&self, x: f32) -> f32 {
        let tr = self.track();
        let t = ((x - tr.x) / tr.w).clamp(0.0, 1.0);
        (T_MIN + (T_MAX - T_MIN) * t).round()
    }

    pub fn update(&mut self, dt: f32, visible: bool, cursor: Option<Vec2>) {
        self.appear = approach(self.appear, if visible { 1.0 } else { 0.0 }, 12.0, dt);
        self.hover = cursor.and_then(|p| self.item_at(p));
        for i in 0..SLOTS.min(self.hover_anim.len()) {
            let item = Tool::ALL.get(i).map(|t| Item::Tool(*t)).unwrap_or(Item::Whistle);
            let target = if self.hover == Some(item) { 1.0 } else { 0.0 };
            self.hover_anim[i] = approach(self.hover_anim[i], target, 14.0, dt);
        }
    }

    pub fn visible(&self) -> bool {
        self.appear > 0.01
    }

    pub fn render(&self, c: &mut dyn Canvas, w: &World) {
        if !self.visible() {
            return;
        }
        let s = self.scale;
        let a = self.appear;
        let lift = (1.0 - a) * -18.0 * s;
        c.save();
        c.translate(v2(0.0, lift));
        let r = self.rect;
        // Shadow, glass, border.
        c.fill_round_rect(r.translate(v2(0.0, 6.0 * s)).inset(-2.0 * s), 22.0 * s, &Paint::Solid(Color::rgba(0.0, 0.02, 0.1, 0.28 * a)));
        c.fill_round_rect(
            r,
            20.0 * s,
            &Paint::Linear { start: v2(0.0, r.y), end: v2(0.0, r.bottom()), stops: Stops::two(Color::rgba(0.17, 0.21, 0.38, 0.9 * a), Color::rgba(0.07, 0.09, 0.19, 0.92 * a)) },
        );
        c.stroke_round_rect(r.inset(0.5), 20.0 * s, 1.0, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.2 * a)));
        c.line(v2(r.x + 22.0 * s, r.y + 1.5), v2(r.right() - 22.0 * s, r.y + 1.5), 1.0, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.25 * a)));

        for i in 0..SLOTS {
            let tool = Tool::ALL.get(i).copied();
            let br = self.tool_rect(i);
            let sel = match tool {
                Some(t) => w.tools.tool == t && !self.whistle,
                None => self.whistle,
            };
            let h = self.hover_anim.get(i).copied().unwrap_or(0.0);
            if sel {
                c.fill_round_rect(
                    br,
                    13.0 * s,
                    &Paint::Linear { start: v2(0.0, br.y), end: v2(0.0, br.bottom()), stops: Stops::two(Color::rgba(0.45, 0.68, 1.0, 0.55 * a), Color::rgba(0.25, 0.42, 0.95, 0.45 * a)) },
                );
                c.stroke_round_rect(br.inset(0.5), 13.0 * s, 1.2 * s, &Paint::Solid(Color::rgba(0.7, 0.9, 1.0, 0.8 * a)));
            } else if h > 0.01 {
                c.fill_round_rect(br, 13.0 * s, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.1 * h * a)));
            }
            let center = br.center();
            c.save();
            c.translate(center);
            let k = s * (1.0 + 0.08 * h);
            c.scale(k, k);
            match tool {
                Some(t) => icon(c, t, a, w.time as f32),
                None => whistle_icon(c, a, w.time as f32),
            }
            c.restore();
        }

        // Thermometer.
        let tr = self.temp_rect();
        let temp = w.temperature();
        let thermo = v2(tr.x + 14.0 * s, tr.center().y);
        let warm = ((temp - T_MIN) / (T_MAX - T_MIN)).clamp(0.0, 1.0);
        let hot = Color::hex(0xff7a45);
        let cold = Color::hex(0x6cc4ff);
        let mercury = cold.lerp(hot, warm);
        c.fill_round_rect(Rect::new(thermo.x - 3.5 * s, thermo.y - 18.0 * s, 7.0 * s, 26.0 * s), 3.5 * s, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.85 * a)));
        c.fill_ellipse(thermo + v2(0.0, 10.0 * s), 7.0 * s, 7.0 * s, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.85 * a)));
        let fill_h = 4.0 * s + warm * 18.0 * s;
        c.fill_round_rect(Rect::new(thermo.x - 1.8 * s, thermo.y + 6.0 * s - fill_h, 3.6 * s, fill_h + 2.0 * s), 1.8 * s, &Paint::Solid(mercury.with_alpha(a)));
        c.fill_ellipse(thermo + v2(0.0, 10.0 * s), 5.0 * s, 5.0 * s, &Paint::Solid(mercury.with_alpha(a)));
        let label = format!("{:+.0} °C  ·  {}", temp, phase_label(temp));
        c.draw_text(
            &label,
            Rect::new(tr.x + 34.0 * s, tr.y - 1.0 * s, tr.w - 34.0 * s, 20.0 * s),
            TextStyle::new(13.0 * s, FontWeight::Semibold),
            Color::rgba(1.0, 1.0, 1.0, 0.95 * a),
            Align::Start,
            Align::Center,
        );
        let track = self.track();
        c.fill_round_rect(
            track,
            track.h * 0.5,
            &Paint::Linear {
                start: v2(track.x, 0.0),
                end: v2(track.right(), 0.0),
                stops: Stops::list(&[
                    (0.0, Color::hex(0x3b7cff).with_alpha(a)),
                    (0.6, Color::hex(0xbfe6ff).with_alpha(a)),
                    (0.66, Color::hex(0xffe0a3).with_alpha(a)),
                    (1.0, Color::hex(0xff5a3c).with_alpha(a)),
                ]),
            },
        );
        // 0 °C tick.
        let zero = track.x + track.w * ((0.0 - T_MIN) / (T_MAX - T_MIN));
        c.line(v2(zero, track.y - 3.0 * s), v2(zero, track.bottom() + 3.0 * s), 1.2 * s, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.7 * a)));
        let kx = track.x + track.w * warm;
        let knob_r = if self.dragging_temp || self.hover == Some(Item::Temperature) { 8.5 } else { 7.0 } * s;
        c.fill_ellipse(v2(kx, track.center().y + 1.5 * s), knob_r, knob_r, &Paint::Solid(Color::rgba(0.0, 0.0, 0.1, 0.3 * a)));
        c.fill_ellipse(v2(kx, track.center().y), knob_r, knob_r, &Paint::Solid(Color::WHITE.with_alpha(a)));
        c.fill_ellipse(v2(kx, track.center().y), knob_r * 0.45, knob_r * 0.45, &Paint::Solid(mercury.with_alpha(a)));

        // Close.
        let cr = self.close_rect();
        let hov = self.hover == Some(Item::Close);
        c.fill_ellipse(cr.center(), cr.w * 0.5, cr.h * 0.5, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, if hov { 0.2 } else { 0.08 } * a)));
        let d = 6.0 * s;
        c.line(cr.center() - v2(d, d), cr.center() + v2(d, d), 2.0 * s, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.85 * a)));
        c.line(cr.center() + v2(-d, d), cr.center() + v2(d, -d), 2.0 * s, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.85 * a)));

        // Tooltip for the hovered (or selected) tool.
        let tip_tool = match self.hover {
            Some(Item::Tool(t)) => Some(t),
            _ => None,
        };
        let text = match (tip_tool, self.hover) {
            (Some(t), _) => format!("{} — {}", t.name(), t.help()),
            (None, Some(Item::Whistle)) => WHISTLE_HELP.to_string(),
            (None, Some(Item::Temperature)) => "Drag to change the temperature · above 0 °C snow melts into water, below it freezes".to_string(),
            (None, Some(Item::Close)) => "Leave the Snowman Workshop".to_string(),
            _ if self.whistle => WHISTLE_HELP.to_string(),
            _ => format!("{} — {}", w.tools.tool.name(), w.tools.tool.help()),
        };
        let st = TextStyle::new(12.5 * s, FontWeight::Medium);
        let size = c.measure_text(&text, st);
        let tw = size.x + 26.0 * s;
        let th = size.y + 12.0 * s;
        let tip = Rect::new(r.center().x - tw * 0.5, r.bottom() + 8.0 * s, tw, th);
        c.fill_round_rect(tip, th * 0.5, &Paint::Solid(Color::rgba(0.06, 0.08, 0.17, 0.82 * a)));
        c.draw_text(&text, tip, st, Color::rgba(1.0, 1.0, 1.0, 0.9 * a), Align::Center, Align::Center);
        c.restore();
    }

    /// Visual feedback for the active tool at the pointer.
    pub fn render_cursor(&self, c: &mut dyn Canvas, w: &World) {
        if !self.visible() || !w.cursor.valid || self.contains(w.cursor.pos) {
            return;
        }
        let p = w.cursor.pos;
        let s = w.scale_at(p);
        let t = w.time as f32;
        let active = w.tools.active;
        if self.whistle {
            // The whistle hangs by the pointer, ready to blow.
            if w.whistle_fx.is_none() {
                c.save();
                c.translate(p + v2(-14.0 * s, -15.0 * s));
                c.rotate(-0.32 + (t * 2.0).sin() * 0.05);
                crate::render::toys::whistle(c, 1.05 * s, 0.95);
                c.restore();
            }
            return;
        }
        match w.tools.tool {
            Tool::HeatGun => {
                // The jet of hot air widens as it goes down from the nozzle.
                let len = 150.0 * s;
                let spread = |dy: f32| 9.0 * s + 0.32 * dy;
                let pulse = 0.85 + 0.15 * (t * 9.0).sin();
                let k = if active { 1.0 } else { 0.3 };
                let mut cone = Path::new();
                cone.polygon(&[v2(p.x - 5.0 * s, p.y), v2(p.x + 5.0 * s, p.y), v2(p.x + spread(len) * 1.6, p.y + len), v2(p.x - spread(len) * 1.6, p.y + len)]);
                c.fill_path(
                    &cone,
                    &Paint::Linear {
                        start: p,
                        end: p + v2(0.0, len),
                        stops: Stops::three(Color::rgba(1.0, 0.62, 0.25, 0.42 * k * pulse), 0.35, Color::rgba(1.0, 0.45, 0.15, 0.18 * k), Color::rgba(1.0, 0.35, 0.1, 0.0)),
                    },
                );
                if active {
                    for j in 0..4 {
                        let ph = (t * 2.6 + j as f32 * 0.25).fract();
                        let y = p.y + ph * len * 0.8;
                        let w = spread(ph * len * 0.8);
                        let x = p.x + ((j as f32 * 1.9 + t * 3.0).sin()) * w * 0.6;
                        c.line(v2(x, y), v2(x + w * 0.15, y + 10.0 * s), 1.2 * s, &Paint::Solid(Color::rgba(1.0, 0.85, 0.6, 0.35 * (1.0 - ph))));
                    }
                }
                c.fill_ellipse(
                    p,
                    4.0 * s,
                    4.0 * s,
                    &Paint::Radial { center: p, radius: v2(6.0 * s, 6.0 * s), stops: Stops::two(Color::rgba(1.0, 0.8, 0.45, 0.9 * k.max(0.5)), Color::rgba(1.0, 0.5, 0.2, 0.0)) },
                );
                // The gun itself, nozzle pointing down at the pointer.
                c.save();
                c.translate(p);
                c.rotate(std::f32::consts::FRAC_PI_2);
                c.scale(s * 1.1, s * 1.1);
                c.translate(v2(-13.5, 3.2));
                heat_gun_icon(c, 0.95, t, if active { 1.0 } else { 0.2 });
                c.restore();
            }
            Tool::FreezeSpray => {
                let r = 42.0 * s * if active { 1.0 } else { 0.7 };
                c.fill_ellipse(
                    p,
                    r,
                    r,
                    &Paint::Radial { center: p, radius: v2(r, r), stops: Stops::two(Color::rgba(0.6, 0.9, 1.0, if active { 0.35 } else { 0.12 }), Color::rgba(0.6, 0.9, 1.0, 0.0)) },
                );
                let star = star_path(p, r * 0.35, r * 0.12, 6, t * 0.6);
                c.stroke_path(&star, 1.2 * s, &Paint::Solid(Color::rgba(0.85, 0.97, 1.0, 0.7)));
                c.save();
                c.translate(p + v2(-20.0 * s, 16.0 * s));
                c.rotate(-0.5);
                c.scale(s, s);
                freeze_can_icon(c, 0.95, t);
                c.restore();
            }
            Tool::Shovel => {
                c.save();
                c.translate(p + v2(12.0 * s, -10.0 * s));
                c.rotate(0.5);
                c.scale(s, s);
                shovel_icon(c, 1.0, w.tools.load / (1400.0 * s * s));
                c.restore();
            }
            Tool::SnowMaker if active => {
                c.stroke_ellipse(p, 9.0 * s, 9.0 * s, 1.2 * s, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.6)));
            }
            _ => {}
        }
    }
}

const WHISTLE_HELP: &str = "Dog whistle — click anywhere: the dog comes running to that spot";

/// The whistle button: a whistle with a note above it.
fn whistle_icon(c: &mut dyn Canvas, a: f32, time: f32) {
    c.save();
    c.translate(v2(-1.5, 3.5));
    c.rotate(-0.3);
    crate::render::toys::whistle(c, 1.15, a);
    c.restore();
    let bob = (time * 3.0).sin() * 0.8;
    let head = v2(7.5, -9.0 + bob);
    c.fill_ellipse(head, 2.3, 1.7, &Paint::Solid(Color::hex(0xffd166).with_alpha(a)));
    c.line(head + v2(2.0, -0.4), head + v2(2.0, -8.0), 1.0, &Paint::Solid(Color::hex(0xffd166).with_alpha(a)));
    let mut flag = Path::new();
    flag.polygon(&[head + v2(2.0, -8.0), head + v2(5.2, -5.6), head + v2(4.6, -4.2), head + v2(2.0, -5.8)]);
    c.fill_path(&flag, &Paint::Solid(Color::hex(0xffd166).with_alpha(a)));
}

fn phase_label(t: f32) -> &'static str {
    if t <= -12.0 {
        "deep frost"
    } else if t < -2.0 {
        "freezing"
    } else if t < 0.5 {
        "wet snow"
    } else if t < 2.5 {
        "sleet · thawing"
    } else {
        "rain · melting"
    }
}

fn white(a: f32) -> Paint {
    Paint::Solid(Color::rgba(1.0, 1.0, 1.0, a))
}

fn lin(a: Vec2, b: Vec2, c0: u32, c1: u32, alpha: f32) -> Paint {
    Paint::Linear { start: a, end: b, stops: Stops::two(Color::hex(c0).with_alpha(alpha), Color::hex(c1).with_alpha(alpha)) }
}

/// A rounded capsule from `a` to `b` (fingers, handles, legs).
fn capsule(c: &mut dyn Canvas, a: Vec2, b: Vec2, w: f32, paint: &Paint) {
    let d = b - a;
    let len = d.len().max(0.01);
    c.save();
    c.translate(a);
    c.rotate(d.y.atan2(d.x));
    c.fill_round_rect(Rect::new(-w * 0.5, -w * 0.5, len + w, w), w * 0.5, paint);
    c.restore();
}

/// A real snow shovel standing upright: D-grip on top, aluminium shaft,
/// ribbed plastic blade with a metal wear strip. ~36 px tall, centred.
fn shovel_icon(c: &mut dyn Canvas, a: f32, load: f32) {
    let dark = Paint::Solid(Color::hex(0x23262e).with_alpha(a));
    // D-grip.
    c.stroke_round_rect(Rect::new(-4.2, -19.0, 8.4, 5.6), 2.4, 1.9, &dark);
    c.fill_rect(Rect::new(-1.3, -14.2, 2.6, 2.2), &dark);
    // Shaft.
    c.fill_rect(Rect::new(-1.25, -12.5, 2.5, 15.5), &lin(v2(-1.25, 0.0), v2(1.25, 0.0), 0xf1f3f6, 0x7d8696, a));
    c.line(v2(-0.5, -12.0), v2(-0.5, 2.5), 0.5, &white(0.6 * a));
    // Collar.
    c.fill_round_rect(Rect::new(-2.0, 2.0, 4.0, 3.4), 1.0, &dark);
    // Blade: a slightly flared scoop.
    let mut blade = Path::new();
    blade.move_to(v2(-5.0, 4.6));
    blade.line_to(v2(5.0, 4.6));
    blade.quad_to(v2(6.2, 10.0), v2(6.8, 15.6));
    blade.line_to(v2(-6.8, 15.6));
    blade.quad_to(v2(-6.2, 10.0), v2(-5.0, 4.6));
    blade.close();
    c.fill_path(&blade, &lin(v2(-6.8, 0.0), v2(6.8, 0.0), 0x5aa2ff, 0x1d4fb8, a));
    c.stroke_path(&blade, 0.6, &Paint::Solid(Color::hex(0x153b8a).with_alpha(0.9 * a)));
    for x in [-2.6f32, 0.0, 2.6] {
        c.line(v2(x * 0.95, 6.2), v2(x * 1.15, 14.2), 0.7, &Paint::Solid(Color::hex(0x163f93).with_alpha(0.55 * a)));
    }
    c.line(v2(-4.4, 5.4), v2(4.4, 5.4), 0.6, &white(0.45 * a));
    // Wear strip.
    c.fill_rect(Rect::new(-6.9, 15.0, 13.8, 2.0), &lin(v2(0.0, 15.0), v2(0.0, 17.0), 0xe3e7ee, 0x8a93a3, a));
    if load > 0.02 {
        let l = load.min(1.0);
        let r = 3.0 + l * 4.5;
        c.fill_ellipse(
            v2(0.0, 13.0 - r * 0.5),
            r * 1.25,
            r * 0.85,
            &Paint::Linear { start: v2(0.0, 13.0 - r * 1.4), end: v2(0.0, 13.0), stops: Stops::two(Color::rgba(1.0, 1.0, 1.0, a), Color::rgba(0.82, 0.87, 0.97, a)) },
        );
    }
}

/// A red knitted winter glove with a cream cuff, fingers spread.
fn glove_icon(c: &mut dyn Canvas, a: f32) {
    let outline = Paint::Solid(Color::hex(0x6e1a17).with_alpha(0.85 * a));
    let knit = |x0: f32, x1: f32| lin(v2(x0, 0.0), v2(x1, 0.0), 0xf0625a, 0xa82a25, a);
    // Thumb.
    capsule(c, v2(-5.5, 3.5), v2(-12.0, -3.5), 4.2, &knit(-13.0, -6.0));
    // Fingers: index, middle, ring, little.
    let fingers = [(-5.2f32, -14.5f32, 3.5f32), (-1.6, -16.5, 3.6), (2.0, -15.5, 3.5), (5.4, -12.0, 3.0)];
    for (x, top, w) in fingers {
        let r = Rect::new(x - w * 0.5, top, w, -1.0 - top);
        c.fill_round_rect(r, w * 0.5, &knit(x - w * 0.5, x + w * 0.5));
        c.stroke_round_rect(r, w * 0.5, 0.5, &outline);
        c.line(v2(x - w * 0.2, top + 1.6), v2(x - w * 0.2, top + 4.5), 0.6, &white(0.35 * a));
    }
    // Back of the hand.
    let palm = Rect::new(-7.2, -4.0, 14.4, 12.0);
    c.fill_round_rect(palm, 4.5, &knit(-7.2, 7.2));
    c.stroke_round_rect(palm, 4.5, 0.5, &outline);
    // Knit texture: little V stitches.
    for row in 0..3 {
        for col in 0..4 {
            let x = -4.8 + col as f32 * 3.2;
            let y = -1.5 + row as f32 * 3.0;
            c.line(v2(x - 0.9, y - 0.8), v2(x, y), 0.45, &Paint::Solid(Color::hex(0x8f2420).with_alpha(0.55 * a)));
            c.line(v2(x + 0.9, y - 0.8), v2(x, y), 0.45, &Paint::Solid(Color::hex(0x8f2420).with_alpha(0.55 * a)));
        }
    }
    // Cuff with ribs.
    let cuff = Rect::new(-7.8, 7.4, 15.6, 6.2);
    c.fill_round_rect(cuff, 2.2, &lin(v2(0.0, 7.4), v2(0.0, 13.6), 0xfbf7ee, 0xd8cfbe, a));
    for k in 0..6 {
        let x = -5.8 + k as f32 * 2.3;
        c.line(v2(x, 8.3), v2(x, 12.8), 0.6, &Paint::Solid(Color::hex(0xbdb3a1).with_alpha(0.8 * a)));
    }
    // A dusting of snow on the fingertips.
    for (x, top, _) in fingers {
        c.fill_ellipse(v2(x, top + 0.9), 1.4, 0.8, &white(0.95 * a));
    }
}

/// A heat gun: orange body, metal nozzle with a glowing tip, black grip.
/// The nozzle points to +x; its tip is at (13.5, -3.2).
fn heat_gun_icon(c: &mut dyn Canvas, a: f32, time: f32, hot: f32) {
    let dark = Paint::Solid(Color::hex(0x24272f).with_alpha(a));
    // Grip.
    let mut grip = Path::new();
    grip.polygon(&[v2(-8.8, 0.5), v2(-2.6, 0.5), v2(-4.2, 12.5), v2(-10.4, 12.5)]);
    c.fill_path(&grip, &dark);
    for k in 0..3 {
        let y = 4.0 + k as f32 * 2.6;
        c.line(v2(-8.6 + k as f32 * -0.3, y), v2(-4.0 + k as f32 * -0.3, y), 0.5, &Paint::Solid(Color::hex(0x4a4f5c).with_alpha(a)));
    }
    // Trigger.
    c.fill_round_rect(Rect::new(-2.6, 1.0, 1.6, 3.2), 0.7, &Paint::Solid(Color::hex(0xf5b82e).with_alpha(a)));
    // Body.
    let body = Rect::new(-12.0, -7.8, 17.5, 8.8);
    c.fill_round_rect(body, 3.6, &lin(v2(0.0, -7.8), v2(0.0, 1.0), 0xff7a45, 0xc23b1c, a));
    c.stroke_round_rect(body, 3.6, 0.5, &Paint::Solid(Color::hex(0x7f2410).with_alpha(0.8 * a)));
    c.line(v2(-10.0, -6.4), v2(3.0, -6.4), 0.7, &white(0.45 * a));
    // Air intake slits.
    for k in 0..3 {
        let x = -9.6 + k as f32 * 1.8;
        c.line(v2(x, -5.0), v2(x, -1.2), 0.8, &Paint::Solid(Color::hex(0x5c1a0b).with_alpha(0.8 * a)));
    }
    // Nozzle.
    c.fill_rect(Rect::new(5.0, -5.8, 8.0, 5.2), &lin(v2(0.0, -5.8), v2(0.0, -0.6), 0xeef1f5, 0x7d8696, a));
    c.fill_rect(Rect::new(4.6, -6.3, 1.4, 6.2), &dark);
    let glow = 0.55 + 0.45 * hot;
    c.fill_ellipse(v2(13.2, -3.2), 1.6, 2.6, &Paint::Solid(Color::hex(0x2a1208).with_alpha(a)));
    c.fill_ellipse(v2(13.4, -3.2), 1.1, 2.0, &Paint::Solid(Color::hex(0xffa040).with_alpha(glow * a)));
    // Heat shimmer.
    for k in 0..3 {
        let ph = time * 3.0 + k as f32 * 2.1;
        let x0 = 15.0 + (ph.fract()) * 4.0;
        let y = -7.0 + k as f32 * 3.4;
        let mut w = Path::new();
        w.move_to(v2(x0, y));
        w.quad_to(v2(x0 + 1.5, y + 0.9), v2(x0 + 3.0, y));
        w.quad_to(v2(x0 + 4.5, y - 0.9), v2(x0 + 6.0, y));
        c.stroke_path(&w, 0.8, &Paint::Solid(Color::hex(0xff9b55).with_alpha((0.3 + 0.5 * hot) * (1.0 - ph.fract()) * a)));
    }
}

/// An aerosol can of freeze spray with a frosty mist.
fn freeze_can_icon(c: &mut dyn Canvas, a: f32, time: f32) {
    // Mist out of the nozzle, up and to the right.
    for k in 0..5 {
        let ph = (time * 1.6 + k as f32 * 0.21).fract();
        let p = v2(4.0 + ph * 10.0, -13.5 - ph * 4.0 + (k as f32 * 1.7).sin() * 1.5);
        c.fill_ellipse(p, 1.2 + ph * 2.6, 1.0 + ph * 2.0, &Paint::Solid(Color::rgba(0.88, 0.97, 1.0, (1.0 - ph) * 0.7 * a)));
    }
    let can = Rect::new(-6.5, -8.0, 13.0, 21.0);
    c.fill_round_rect(can, 3.0, &lin(v2(-6.5, 0.0), v2(6.5, 0.0), 0x9fdcff, 0x2f7fd0, a));
    c.stroke_round_rect(can, 3.0, 0.5, &Paint::Solid(Color::hex(0x1d5794).with_alpha(0.8 * a)));
    // Shoulder and cap.
    c.fill_ellipse(v2(0.0, -8.0), 6.5, 2.2, &lin(v2(-6.5, 0.0), v2(6.5, 0.0), 0xe9eef5, 0x8a93a3, a));
    c.fill_round_rect(Rect::new(-2.6, -13.8, 5.2, 5.2), 1.2, &Paint::Solid(Color::hex(0x24272f).with_alpha(a)));
    c.fill_rect(Rect::new(2.4, -12.8, 2.0, 1.6), &Paint::Solid(Color::hex(0x24272f).with_alpha(a)));
    // Label with a snowflake.
    c.fill_rect(Rect::new(-6.5, -1.5, 13.0, 7.5), &white(0.92 * a));
    let star = star_path(v2(0.0, 2.25), 3.2, 0.9, 6, 0.0);
    c.fill_path(&star, &Paint::Solid(Color::hex(0x2f7fd0).with_alpha(a)));
    c.line(v2(-4.8, -6.0), v2(-4.8, 11.5), 0.8, &white(0.5 * a));
}

/// A fan snow cannon on a tripod blowing fresh snow.
fn snow_cannon_icon(c: &mut dyn Canvas, a: f32, time: f32) {
    let dark = Paint::Solid(Color::hex(0x2a2d36).with_alpha(a));
    // Tripod.
    c.line(v2(-1.0, 2.0), v2(-8.0, 13.5), 1.4, &dark);
    c.line(v2(-1.0, 2.0), v2(5.0, 13.5), 1.4, &dark);
    c.line(v2(-1.0, 2.0), v2(-1.5, 13.5), 1.2, &dark);
    c.save();
    c.translate(v2(-1.0, -1.0));
    c.rotate(-0.42);
    // Barrel.
    c.fill_round_rect(Rect::new(-10.0, -5.5, 16.0, 11.0), 3.0, &lin(v2(0.0, -5.5), v2(0.0, 5.5), 0xffd54a, 0xc48f0e, a));
    c.line(v2(-8.5, -3.8), v2(4.5, -3.8), 0.7, &white(0.5 * a));
    // Nozzle ring and mouth.
    c.fill_rect(Rect::new(5.0, -6.6, 3.2, 13.2), &dark);
    c.fill_ellipse(v2(8.2, 0.0), 1.8, 6.4, &Paint::Solid(Color::hex(0x15171d).with_alpha(a)));
    for k in 0..5 {
        let y = -4.6 + k as f32 * 2.3;
        c.fill_ellipse(v2(8.4, y), 0.5, 0.5, &white(0.8 * a));
    }
    c.restore();
    // Fresh snow streaming out.
    for k in 0..7 {
        let ph = (time * 1.8 + k as f32 * 0.143).fract();
        let ang = -0.42 + ((k as f32 * 2.7).sin()) * 0.25;
        let d = 9.0 + ph * 12.0;
        let p = v2(6.5, -4.5) + v2(ang.cos(), ang.sin()) * d + v2(0.0, ph * ph * 6.0);
        c.fill_ellipse(p, 1.1, 1.1, &white((1.0 - ph * 0.7) * a));
    }
}

/// Tool icon centred at the origin, ~30 px across.
fn icon(c: &mut dyn Canvas, t: Tool, a: f32, time: f32) {
    match t {
        Tool::Hand => glove_icon(c, a),
        Tool::Shovel => {
            c.save();
            c.rotate(0.62);
            c.scale(0.86, 0.86);
            shovel_icon(c, a, 0.25);
            c.restore();
        }
        Tool::SnowMaker => snow_cannon_icon(c, a, time),
        Tool::HeatGun => {
            c.save();
            c.scale(0.95, 0.95);
            c.translate(v2(-1.5, 0.0));
            heat_gun_icon(c, a, time, 0.5);
            c.restore();
        }
        Tool::FreezeSpray => freeze_can_icon(c, a, time),
        Tool::SnowmanStamp => {
            ball(c, v2(0.0, 7.0), 7.0, Color::WHITE, 1, a);
            ball(c, v2(0.0, -4.0), 5.2, Color::WHITE, 2, a);
            c.fill_rect(Rect::new(-4.0, -15.0, 8.0, 6.0), &Paint::Solid(Color::hex(0x1b1e2b).with_alpha(a)));
            c.fill_rect(Rect::new(-6.0, -9.5, 12.0, 1.6), &Paint::Solid(Color::hex(0x1b1e2b).with_alpha(a)));
            carrot(c, v2(0.5, -3.5), 6.0, 1.8, 0.1, a);
        }
        Tool::Decorate => {
            crate::render::snowman::decoration(c, crate::bodies::DecorKind::Gift, 10.0, Color::hex(0xd93a3a), time, 1, a);
        }
        Tool::Plow => {
            c.fill_round_rect(Rect::new(-12.0, -6.0, 16.0, 10.0), 2.5, &Paint::Solid(Color::hex(0xf5b82e).with_alpha(a)));
            c.fill_round_rect(Rect::new(-4.0, -12.0, 9.0, 8.0), 2.0, &Paint::Solid(Color::hex(0xf5b82e).with_alpha(a)));
            c.fill_rect(Rect::new(-2.5, -10.5, 6.0, 4.0), &Paint::Solid(Color::hex(0x8cc1ec).with_alpha(a)));
            let mut b = Path::new();
            b.polygon(&[v2(6.0, -8.0), v2(13.0, -6.0), v2(14.0, 6.0), v2(6.0, 6.0)]);
            c.fill_path(&b, &Paint::Solid(Color::hex(0xc7ccd6).with_alpha(a)));
            for x in [-8.0f32, 1.0] {
                c.fill_ellipse(v2(x, 6.0), 3.6, 3.6, &Paint::Solid(Color::hex(0x23252b).with_alpha(a)));
            }
        }
    }
}
