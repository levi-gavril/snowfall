//! The dog's toys, the treats it is tossed and the whistle that calls it.
//! Drawn low-poly like the dog: flat facets in two or three tones with
//! slightly darker edges. Sizes are in DIPs at `k` = 1, centred on the
//! origin.

use crate::bodies::{Toy, TREAT_COLOR};
use crate::canvas::{Canvas, Paint, Path};
use crate::dog::{WhistleFx, WHISTLE_FX_LIFE};
use crate::math::{smoothstep, v2, Color, Vec2};
use std::f32::consts::{PI, TAU};

struct Ink<'a> {
    c: &'a mut dyn Canvas,
    a: f32,
    path: Path,
}

impl Ink<'_> {
    fn new(c: &mut dyn Canvas, a: f32) -> Ink<'_> {
        Ink { c, a, path: Path::with_capacity(16) }
    }
    fn fill(&mut self, pts: &[Vec2], col: Color) {
        self.path.clear();
        self.path.polygon(pts);
        self.c.fill_path(&self.path, &Paint::Solid(col.mul_alpha(self.a)));
    }
    fn edge(&mut self, pts: &[Vec2], w: f32, col: Color) {
        self.path.clear();
        self.path.polygon(pts);
        self.c.stroke_path(&self.path, w, &Paint::Solid(col.mul_alpha(self.a)));
    }
    fn line(&mut self, pts: &[Vec2], w: f32, col: Color) {
        self.path.clear();
        self.path.move_to(pts[0]);
        for q in &pts[1..] {
            self.path.line_to(*q);
        }
        self.c.stroke_path(&self.path, w, &Paint::Solid(col.mul_alpha(self.a)));
    }
}

/// `N` points round an ellipse, starting at angle `phase`.
fn ring<const N: usize>(c: Vec2, rx: f32, ry: f32, phase: f32) -> [Vec2; N] {
    let mut out = [Vec2::ZERO; N];
    for (i, q) in out.iter_mut().enumerate() {
        let a = phase + i as f32 * TAU / N as f32;
        *q = c + v2(a.cos() * rx, a.sin() * ry);
    }
    out
}

fn scaled<const N: usize>(pts: [(f32, f32); N], k: f32) -> [Vec2; N] {
    pts.map(|(x, y)| v2(x * k, y * k))
}

/// A toy centred at the origin, `k` times its size in DIPs. `angle` turns
/// it (a ball keeps its light from the top left and only its seams turn).
#[allow(clippy::too_many_arguments)]
pub fn toy(c: &mut dyn Canvas, t: Toy, k: f32, color: Color, angle: f32, time: f32, alpha: f32) {
    if t == Toy::Ball {
        ball(c, k, color, angle, alpha);
        return;
    }
    c.save();
    c.rotate(angle);
    let mut ink = Ink::new(c, alpha);
    match t {
        Toy::Bone => bone(&mut ink, k, color, 12.5, 2.3, 2.9),
        Toy::Squeaky => duck(&mut ink, k, color),
        Toy::Frisbee => frisbee(&mut ink, k, color, time),
        Toy::Stick => stick(&mut ink, k, color),
        Toy::Ball => {}
    }
    ink.c.restore();
}

/// A tennis ball: fuzzy yellow-green with the white seam curling round it.
fn ball(c: &mut dyn Canvas, k: f32, col: Color, angle: f32, alpha: f32) {
    let r = 7.5 * k;
    let mut ink = Ink::new(c, alpha);
    let o: [Vec2; 10] = ring(Vec2::ZERO, r, r, PI / 10.0);
    ink.fill(&o, col);
    // Lit from the top left, shaded at the bottom right.
    ink.fill(&[o[4], o[5], o[6], o[7], v2(-0.12 * r, -0.18 * r)], col.lerp(Color::hex(0xf6ffa8), 0.5));
    ink.fill(&[o[7], o[8], v2(0.2 * r, -0.35 * r), v2(-0.12 * r, -0.18 * r)], col.lerp(Color::hex(0xf6ffa8), 0.25));
    ink.fill(&[o[9], o[0], o[1], o[2], v2(0.15 * r, 0.22 * r)], col.darken(0.2));
    ink.fill(&[o[2], o[3], v2(-0.1 * r, 0.3 * r), v2(0.15 * r, 0.22 * r)], col.darken(0.1));
    // The seams turn as it rolls.
    let seam = Color::hex(0xf7f9e6);
    let w = 0.16 * r;
    for side in [-1.0f32, 1.0] {
        let pts = [v2(-0.62, -0.72), v2(-0.36, -0.36), v2(-0.27, 0.0), v2(-0.36, 0.36), v2(-0.62, 0.72)].map(|q| v2(q.x * side * r, q.y * r).rotated(angle));
        ink.line(&pts, w, seam);
    }
    // Fuzz catching the light.
    let g = v2(-0.42 * r, -0.46 * r);
    let gr = 0.14 * r;
    ink.fill(&[g + v2(gr, 0.0), g + v2(0.0, gr), g - v2(gr, 0.0), g - v2(0.0, gr)], Color::rgba(1.0, 1.0, 1.0, 0.7));
    ink.edge(&o, 0.09 * r, col.darken(0.5).with_alpha(0.55));
}

/// A cartoon bone (also the treat biscuit): a shaft with two knobs at
/// each end. `l` half length, `sh` half thickness of the shaft, `kr` knob
/// radius (DIPs).
fn bone(ink: &mut Ink, k: f32, col: Color, l: f32, sh: f32, kr: f32) {
    let (l, sh, kr) = (l * k, sh * k, kr * k);
    let kx = l - kr;
    let ky = sh * 0.85;
    let light = col.lerp(Color::WHITE, 0.55);
    let shade = col.darken(0.16);
    let edge = col.darken(0.42).with_alpha(0.6);
    let knobs: [[Vec2; 6]; 4] = [ring(v2(-kx, -ky), kr, kr * 0.95, 0.3), ring(v2(kx, -ky), kr, kr * 0.95, 0.2), ring(v2(-kx, ky), kr, kr * 0.95, 0.4), ring(v2(kx, ky), kr, kr * 0.95, 0.1)];
    for o in knobs.iter() {
        ink.fill(o, col);
    }
    let shaft = [v2(-kx, -sh), v2(kx, -sh), v2(kx, sh), v2(-kx, sh)];
    ink.fill(&shaft, col);
    // The top catches the light, the bottom is in shade.
    ink.fill(&[v2(-kx, -sh), v2(kx, -sh), v2(kx, -sh * 0.25), v2(-kx, -sh * 0.25)], light);
    ink.fill(&[v2(-kx, sh * 0.45), v2(kx, sh * 0.45), v2(kx, sh), v2(-kx, sh)], shade);
    for (i, o) in knobs.iter().enumerate() {
        let c = (o[0] + o[3]) * 0.5;
        if i < 2 {
            ink.fill(&[o[3], o[4], o[5], c], light);
        } else {
            ink.fill(&[o[0], o[1], o[2], c], shade);
        }
    }
    for o in knobs.iter() {
        ink.edge(o, 0.5 * k, edge);
    }
    ink.line(&[v2(-kx + kr * 0.4, -sh), v2(kx - kr * 0.4, -sh)], 0.5 * k, edge);
    ink.line(&[v2(-kx + kr * 0.4, sh), v2(kx - kr * 0.4, sh)], 0.5 * k, edge);
}

/// A rubber duck (it squeaks), facing +x, sitting on its round bottom.
fn duck(ink: &mut Ink, k: f32, col: Color) {
    let light = col.lerp(Color::hex(0xfff3b0), 0.6);
    let shade = col.lerp(Color::hex(0xd98a10), 0.55);
    let edge = Color::hex(0x9a6408).with_alpha(0.6);
    let y = 1.8;
    let at = |x: f32, yy: f32| v2(x * k, (yy + y) * k);
    let body = [at(-9.5, -3.0), at(-8.2, 0.8), at(-6.4, 3.6), at(-3.0, 5.2), at(1.5, 5.4), at(5.4, 4.0), at(7.6, 1.4), at(7.4, -1.0), at(4.6, -1.6), at(1.0, -0.6), at(-3.5, -0.4), at(-6.8, -1.2)];
    ink.fill(&body, col);
    ink.fill(&[body[0], body[11], body[10], body[9], body[8], at(2.0, 1.0), at(-5.5, 0.8)], light);
    ink.fill(&[body[2], body[3], body[4], body[5], body[6], at(4.6, 2.6), at(-3.0, 3.6)], shade);
    // Wing.
    let wing = [at(-4.8, 0.6), at(-0.4, 0.0), at(2.6, 1.4), at(0.6, 3.4), at(-3.4, 3.0)];
    ink.fill(&wing, col.lerp(shade, 0.55));
    ink.fill(&[wing[0], wing[1], wing[2], at(-0.6, 1.2)], col.lerp(light, 0.3));
    ink.edge(&wing, 0.45 * k, edge);
    ink.edge(&body, 0.5 * k, edge);
    // Head.
    let head: [Vec2; 8] = ring(at(3.4, -4.8), 4.0 * k, 3.9 * k, 0.2);
    ink.fill(&head, col);
    ink.fill(&[head[4], head[5], head[6], head[7], at(3.1, -5.0)], light);
    ink.fill(&[head[0], head[1], head[2], at(3.9, -4.1)], shade);
    ink.edge(&head, 0.5 * k, edge);
    // Beak.
    let beak = [at(6.9, -5.4), at(10.2, -4.6), at(9.8, -3.2), at(6.8, -3.1)];
    ink.fill(&beak, Color::hex(0xff8a26));
    ink.fill(&[beak[2], beak[3], at(8.2, -4.0), at(10.0, -3.9)], Color::hex(0xd8611a));
    ink.edge(&beak, 0.45 * k, Color::hex(0x8a3a0a).with_alpha(0.6));
    // Eye with a glint.
    let eye: [Vec2; 6] = ring(at(4.6, -6.0), 0.9 * k, 1.0 * k, 0.0);
    ink.fill(&eye, Color::hex(0x1b1515));
    let g = at(4.3, -6.4);
    ink.fill(&[g, g + v2(0.5 * k, 0.0), g + v2(0.25 * k, 0.4 * k)], Color::WHITE);
}

/// A frisbee seen edge-on: a low dome over a rim, with marks on the rim
/// that go round as it spins.
fn frisbee(ink: &mut Ink, k: f32, col: Color, time: f32) {
    let w = 12.5 * k;
    let dome = [v2(-w, 0.9 * k), v2(-0.78 * w, -1.9 * k), v2(-0.36 * w, -3.4 * k), v2(0.36 * w, -3.4 * k), v2(0.78 * w, -1.9 * k), v2(w, 0.9 * k)];
    let rim = [v2(w, 0.9 * k), v2(0.95 * w, 2.5 * k), v2(-0.95 * w, 2.5 * k), v2(-w, 0.9 * k)];
    let edge = col.darken(0.5).with_alpha(0.6);
    ink.fill(&dome, col);
    ink.fill(&[dome[1], dome[2], v2(0.15 * w, -3.4 * k), v2(-0.2 * w, -1.7 * k)], col.lerp(Color::WHITE, 0.4));
    ink.fill(&[dome[3], dome[4], dome[5], v2(0.4 * w, 0.4 * k)], col.darken(0.12));
    ink.fill(&rim, col.darken(0.28));
    // A painted ring on top.
    ink.line(&[v2(-0.84 * w, -0.9 * k), v2(-0.45 * w, -2.0 * k), v2(0.45 * w, -2.0 * k), v2(0.84 * w, -0.9 * k)], 0.7 * k, col.lerp(Color::WHITE, 0.7));
    // Marks on the rim going round.
    for i in 0..3 {
        let u = (time * 1.7 + i as f32 / 3.0).fract() * 2.0 - 1.0;
        let x = u * 0.9 * w;
        let half = 1.6 * k * (1.0 - u * u).max(0.0).sqrt();
        if half > 0.2 * k {
            ink.line(&[v2(x - half, 1.75 * k), v2(x + half, 1.75 * k)], 0.8 * k, col.lerp(Color::WHITE, 0.6));
        }
    }
    ink.edge(&[dome[0], dome[1], dome[2], dome[3], dome[4], dome[5], rim[1], rim[2]], 0.5 * k, edge);
}

/// A frisbee held in the dog's teeth by its rim, hanging face-on: a disc
/// with a rim, a painted ring and the light on its top half.
pub fn frisbee_held(c: &mut dyn Canvas, k: f32, col: Color, alpha: f32) {
    let mut ink = Ink::new(c, alpha);
    let r = 12.5 * k;
    let rim: [Vec2; 12] = ring(Vec2::ZERO, r, r, PI / 12.0);
    let top: [Vec2; 12] = ring(Vec2::ZERO, r * 0.82, r * 0.82, PI / 12.0);
    ink.fill(&rim, col.darken(0.22));
    ink.fill(&top, col);
    ink.fill(&[top[6], top[7], top[8], top[9], v2(-0.1 * r, -0.15 * r)], col.lerp(Color::WHITE, 0.4));
    ink.fill(&[top[0], top[1], top[2], top[3], v2(0.1 * r, 0.15 * r)], col.darken(0.1));
    let band: [Vec2; 12] = ring(Vec2::ZERO, r * 0.5, r * 0.5, PI / 12.0);
    ink.edge(&band, 0.9 * k, col.lerp(Color::WHITE, 0.7));
    ink.edge(&rim, 0.5 * k, col.darken(0.5).with_alpha(0.6));
}

/// A stick with a little twig, a knot and a bit of snow on it.
fn stick(ink: &mut Ink, k: f32, col: Color) {
    let l = 17.0 * k;
    let light = col.lerp(Color::hex(0xd7a877), 0.45);
    let dark = col.darken(0.32);
    let edge = col.darken(0.55).with_alpha(0.6);
    let twig = [v2(0.1 * l, -1.1 * k), v2(0.36 * l, -5.6 * k), v2(0.46 * l, -5.3 * k), v2(0.27 * l, -0.9 * k)];
    ink.fill(&twig, col);
    ink.fill(&[twig[0], twig[1], v2(0.4 * l, -5.5 * k), v2(0.19 * l, -k)], light);
    ink.edge(&twig, 0.45 * k, edge);
    let main = [v2(-l, -1.4 * k), v2(-0.4 * l, -1.9 * k), v2(0.25 * l, -1.5 * k), v2(l, -0.8 * k), v2(l, 0.7 * k), v2(0.3 * l, 1.5 * k), v2(-0.35 * l, 1.9 * k), v2(-l, 1.4 * k)];
    ink.fill(&main, col);
    ink.fill(&[main[0], main[1], main[2], main[3], v2(l, -0.15 * k), v2(0.2 * l, -0.5 * k), v2(-l, -0.3 * k)], light);
    ink.fill(&[v2(-l, 0.7 * k), v2(-0.35 * l, 1.1 * k), v2(0.3 * l, 0.8 * k), v2(l, 0.3 * k), main[4], main[5], main[6], main[7]], dark);
    // Bark and a knot.
    ink.line(&[v2(-0.8 * l, 0.2 * k), v2(-0.55 * l, 0.45 * k), v2(-0.25 * l, 0.3 * k)], 0.45 * k, dark);
    ink.line(&[v2(0.05 * l, 0.1 * k), v2(0.4 * l, 0.35 * k), v2(0.7 * l, 0.1 * k)], 0.45 * k, dark);
    let knot: [Vec2; 5] = ring(v2(-0.1 * l, -0.4 * k), 1.0 * k, 0.75 * k, 0.4);
    ink.fill(&knot, dark);
    // The broken-off end shows pale wood.
    let end: [Vec2; 5] = ring(v2(l - 0.4 * k, 0.0), 0.55 * k, 0.75 * k, 0.0);
    ink.fill(&end, Color::hex(0xe2c193));
    ink.edge(&main, 0.5 * k, edge);
    // Snow resting on it.
    ink.fill(&[v2(-0.78 * l, -1.6 * k), v2(-0.64 * l, -2.8 * k), v2(-0.42 * l, -2.75 * k), v2(-0.3 * l, -1.85 * k)], Color::WHITE);
    ink.fill(&[v2(-0.64 * l, -2.8 * k), v2(-0.42 * l, -2.75 * k), v2(-0.5 * l, -2.2 * k)], Color::hex(0xdbe6f6));
}

/// A bone-shaped dog biscuit, `k` times its size, turned by `angle`.
pub fn treat(c: &mut dyn Canvas, k: f32, angle: f32, alpha: f32) {
    c.save();
    c.rotate(angle);
    let mut ink = Ink::new(c, alpha);
    bone(&mut ink, k, Color::hex(TREAT_COLOR), 5.6, 1.35, 1.65);
    for (x, y) in [(-1.6f32, -0.3f32), (0.4, 0.4), (2.0, -0.5)] {
        let d: [Vec2; 4] = ring(v2(x * k, y * k), 0.32 * k, 0.32 * k, 0.0);
        ink.fill(&d, Color::hex(0x8a5426));
    }
    ink.c.restore();
}

/// A silver sports whistle, mouthpiece to the left, a red lanyard ring on
/// the right. About 20 × 14 DIPs at `k` = 1.
pub fn whistle(c: &mut dyn Canvas, k: f32, alpha: f32) {
    let mut ink = Ink::new(c, alpha);
    let base = Color::hex(0xd7dde7);
    let light = Color::hex(0xffffff);
    let dark = Color::hex(0x8a94a6);
    let edge = Color::hex(0x3f4656).with_alpha(0.8);
    // Lanyard ring.
    let ring_pts: [Vec2; 8] = ring(v2(6.6 * k, -5.4 * k), 2.3 * k, 2.3 * k, 0.0);
    ink.edge(&ring_pts, 1.1 * k, Color::hex(0xd8433b));
    // Mouthpiece.
    let mouth = scaled([(-10.0, -3.6), (-1.0, -3.6), (-1.0, -0.2), (-10.0, -0.6)], k);
    ink.fill(&mouth, base);
    ink.fill(&[mouth[0], mouth[1], v2(-k, -2.4 * k), v2(-10.0 * k, -2.6 * k)], light);
    ink.edge(&mouth, 0.5 * k, edge);
    // Round barrel.
    let barrel: [Vec2; 10] = ring(v2(2.4 * k, 0.6 * k), 5.8 * k, 5.6 * k, 0.0);
    ink.fill(&barrel, base);
    ink.fill(&[barrel[5], barrel[6], barrel[7], barrel[8], v2(1.6 * k, -0.4 * k)], light);
    ink.fill(&[barrel[0], barrel[1], barrel[2], barrel[3], v2(2.8 * k, 1.8 * k)], dark);
    ink.edge(&barrel, 0.55 * k, edge);
    // The slot on top, where the sound comes out.
    ink.fill(&scaled([(-1.6, -3.9), (2.2, -4.9), (2.6, -3.8), (-1.2, -2.9)], k), Color::hex(0x2a2e38));
}

/// An eighth note, its head centred at the origin.
fn note(ink: &mut Ink, at: Vec2, k: f32, col: Color) {
    let head: [Vec2; 7] = ring(Vec2::ZERO, 2.5 * k, 1.8 * k, 0.0);
    let head = head.map(|q| at + q.rotated(-0.4));
    let stem = [at + v2(2.0 * k, -0.6 * k), at + v2(2.0 * k, -9.0 * k)];
    let flag = [at + v2(2.0 * k, -9.0 * k), at + v2(5.6 * k, -6.2 * k), at + v2(4.8 * k, -4.6 * k), at + v2(2.0 * k, -6.6 * k)];
    let ink_col = Color::hex(0x1d2236).with_alpha(0.55);
    // A dark rim keeps it readable on any wallpaper.
    ink.edge(&head, 1.3 * k, ink_col);
    ink.line(&stem, 2.0 * k, ink_col);
    ink.edge(&flag, 1.2 * k, ink_col);
    ink.fill(&head, col);
    ink.line(&stem, 0.9 * k, col);
    ink.fill(&flag, col);
}

/// The whistle being blown at a point: it pops up just above the pointer
/// and trembles, sound waves ripple out of it and music notes float up,
/// all fading after [`WHISTLE_FX_LIFE`] seconds. `s` is the monitor scale.
pub fn whistle_fx(c: &mut dyn Canvas, fx: &WhistleFx, s: f32, a: f32) {
    let u = (fx.age / WHISTLE_FX_LIFE).clamp(0.0, 1.0);
    let fade = smoothstep(0.0, 0.06, fx.age) * (1.0 - smoothstep(0.7, 1.0, u)) * a;
    if fade <= 0.0 {
        return;
    }
    let pop = 1.0 + 0.3 * (1.0 - smoothstep(0.0, 0.16, fx.age));
    let shake = (fx.age * 75.0).sin() * 0.7 * s * (1.0 - u);
    let at = fx.pos + v2(-18.0 * s + shake, -20.0 * s);
    // Sound waves out of the slot on top, rippling up and to the right.
    let src = at + v2(1.5 * s, -6.5 * s);
    {
        let mut ink = Ink::new(c, fade);
        for i in 0..3 {
            let ph = (fx.age * 2.4 + i as f32 / 3.0).fract();
            let r = (11.0 + 30.0 * ph) * s;
            let pts: [Vec2; 7] = std::array::from_fn(|j| {
                let ang = -2.1 + 1.5 * j as f32 / 6.0;
                src + v2(ang.cos(), ang.sin()) * r
            });
            let al = (1.0 - ph) * (1.0 - ph * 0.3);
            ink.line(&pts, 2.6 * s, Color::hex(0x1d2236).with_alpha(0.25 * al));
            ink.line(&pts, 1.5 * s, Color::rgba(1.0, 1.0, 1.0, 0.9 * al));
        }
    }
    c.save();
    c.translate(at);
    c.rotate(-0.32);
    whistle(c, 1.5 * s * pop, fade);
    c.restore();
    // Music notes floating up and swaying.
    let cols = [0xffd166, 0x7bdff2, 0xff8fab];
    let mut ink = Ink::new(c, 1.0);
    for (i, col) in cols.iter().enumerate() {
        let age = fx.age - i as f32 * 0.2;
        if age <= 0.0 {
            continue;
        }
        let v = (age / 0.95).min(1.0);
        let p = at + v2((10.0 + i as f32 * 11.0) * s + (age * 7.0 + i as f32 * 2.0).sin() * 5.0 * s, (-14.0 - 56.0 * v) * s);
        ink.a = fade * (1.0 - smoothstep(0.6, 1.0, v)) * smoothstep(0.0, 0.1, age);
        if ink.a > 0.01 {
            note(&mut ink, p, (1.0 + 0.3 * smoothstep(0.0, 0.3, v)) * s, Color::hex(*col));
        }
    }
}
