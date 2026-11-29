//! Scene rendering, written once against [`Canvas`] for every backend.
//!
//! Draw order (back to front) for one view:
//! 1. far flakes (optionally *behind* windows),
//! 2. for every surface from the bottom of the z-order to the top:
//!    clear the window's rectangle (so anything behind it is hidden),
//!    then draw its snowbank, glints, icicles and the bodies/vehicles
//!    standing on it,
//! 3. debris, free bodies, mid and near flakes,
//! 4. weather overlays, hints and the optional FPS readout.

pub mod aircraft;
pub mod atlas;
pub mod dog;
pub mod snowman;
pub mod toys;
pub mod vehicles;

use crate::bodies::{BodyKind, DecorKind, Support, TOY_SIZE};
use crate::canvas::{Align, Canvas, FontWeight, ImageId, Paint, Path, Sprite, Stops, TextStyle};
use crate::heightfield::{MAX_DENSITY, MIN_DENSITY};
use crate::math::{hash32, hash_f, smoothstep, v2, Color, Rect, Rng, Vec2};
use crate::particles::{sprite, DebrisKind, LAYER_FAR, LAYER_NEAR};
use crate::surfaces::{MonitorInfo, Surface, SurfaceKind, PRINT_DIG, PRINT_PAW, PRINT_ROLL, PRINT_TRACK};
use crate::vehicles::VState;
use crate::world::{World, CELL};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct RenderOptions<'a> {
    /// Global opacity (quit fade, preview fades).
    pub alpha: f32,
    pub atlas: ImageId,
    /// Optional diagnostic text drawn at the top-left of each monitor.
    pub overlay_text: Option<&'a str>,
    pub weather_fx: bool,
    pub hints: bool,
    /// Clear window rectangles so snow behind windows is hidden (the
    /// desktop overlay). Previews that draw their own windows disable it.
    pub occlusion: bool,
}

pub struct SceneRenderer {
    path: Path,
    line: Path,
    pts: Vec<Vec2>,
    sprites: Vec<Sprite>,
    front: Vec<Sprite>,
    /// Marks, glints and glitter of the surface being drawn (one batch).
    detail: Vec<Sprite>,
    /// Drawn snow line (world y) of every column of the current run.
    surf_y: Vec<f32>,
    /// Per-column scratch values (groove depths).
    aux: Vec<f32>,
    layers: Vec<(usize, usize)>,
    frost: HashMap<(u64, i32, i32), Vec<Path>>,
    /// Loose new snow lying on top of each surface's columns.
    fresh: HashMap<u64, FreshLayer>,
    fresh_t: f64,
    /// Fracture lines of the stretch being drawn: dark gap, lit lip.
    crack: Path,
    crack_lit: Path,
    /// Where crystal glints are seen from: the mouse pointer, so facets
    /// flash as it moves near the snow, like sparkles when you walk by.
    eye: Option<Vec2>,
}

/// Height history of one surface, used to tell a layer of new snow from
/// the older (maybe crusted) snow below it: the heightfield only keeps an
/// average density per column. It also remembers where snow was just
/// knocked off or shoved onto (pointer, plough, dog, slides), so the
/// broken surface can show crumbs, spilled grains and cracks.
struct FreshLayer {
    h: Vec<f32>,
    layer: Vec<f32>,
    /// Snow recently taken off each column (decays within seconds).
    cut: Vec<f32>,
    /// Snow recently shoved onto each column, other than snowfall.
    heap: Vec<f32>,
    /// Left edge of the surface last time (a moving window carries its
    /// snow along, which is not a disturbance).
    x: f32,
}

/// The sun's direction as seen from the snow (upper left, matching the
/// lighting baked into the atlas).
const SUN_ANGLE: f32 = -2.2;

impl Default for SceneRenderer {
    fn default() -> Self {
        Self::new()
    }
}

const SPARKLE_TINTS: [u32; 3] = [0xffe08a, 0xa8e6ff, 0xffb8e8];

/// Marks fainter than this are not drawn at all.
const PRINT_MIN: f32 = 0.04;

/// How visible a mark of strength `p` is (0..1).
#[inline]
fn mark_vis(p: f32) -> f32 {
    smoothstep(PRINT_MIN, 0.5, p)
}

impl SceneRenderer {
    pub fn new() -> Self {
        Self {
            path: Path::with_capacity(2048),
            line: Path::with_capacity(2048),
            pts: Vec::with_capacity(2048),
            sprites: Vec::with_capacity(4096),
            front: Vec::with_capacity(4096),
            detail: Vec::with_capacity(512),
            surf_y: Vec::with_capacity(2048),
            aux: Vec::with_capacity(512),
            layers: Vec::with_capacity(64),
            frost: HashMap::new(),
            fresh: HashMap::new(),
            fresh_t: f64::NAN,
            crack: Path::with_capacity(64),
            crack_lit: Path::with_capacity(64),
            eye: None,
        }
    }

    /// Follow column heights between simulation steps: snow that piles up
    /// is a loose fresh layer; whatever is pressed, dug or melted comes off
    /// the top first. The layer slowly merges with the snow below.
    fn track_fresh(&mut self, w: &World) {
        self.eye = if w.cursor.valid { Some(w.cursor.pos) } else { None };
        let now = w.time;
        if now == self.fresh_t {
            // Another view of the same simulation step.
            return;
        }
        let dt = if self.fresh_t.is_finite() { ((now - self.fresh_t) as f32).clamp(0.0, 1.0) } else { 0.0 };
        self.fresh_t = now;
        let keep = (-dt / 75.0).exp();
        // Broken snow shows for a second or two.
        let fade = (-dt / 0.9).exp();
        for s in w.surfaces.iter() {
            if !s.active() {
                continue;
            }
            let n = s.hf.len();
            let e = self.fresh.entry(s.id).or_insert_with(|| FreshLayer { h: s.hf.h.clone(), layer: vec![0.0; n], cut: vec![0.0; n], heap: vec![0.0; n], x: s.rect.x });
            if e.h.len() != n {
                e.h.clear();
                e.h.extend_from_slice(&s.hf.h);
                for v in [&mut e.layer, &mut e.cut, &mut e.heap] {
                    v.clear();
                    v.resize(n, 0.0);
                }
                e.x = s.rect.x;
                continue;
            }
            // Faster than snowfall or settling: pushed, dug or ploughed.
            let moved = (s.rect.x - e.x).abs() > 0.01;
            e.x = s.rect.x;
            let thr = if moved || dt <= 0.0 { f32::MAX } else { (30.0 * s.scale * dt).max(0.25 * s.scale) };
            let cap = 30.0 * s.scale;
            for (k, &h) in s.hf.h.iter().enumerate() {
                let dh = h - e.h[k];
                e.h[k] = h;
                e.layer[k] = ((e.layer[k] + dh) * keep).clamp(0.0, h.max(0.0));
                e.cut[k] *= fade;
                e.heap[k] *= fade;
                if -dh > thr {
                    e.cut[k] = (e.cut[k] - dh).min(cap);
                } else if dh > thr {
                    e.heap[k] = (e.heap[k] + dh).min(cap);
                }
            }
        }
        if self.fresh.len() > w.surfaces.len() {
            self.fresh.retain(|id, _| w.surfaces.iter().any(|s| s.id == *id));
        }
    }

    /// Lowest drawn snow line around column `q` of the current run: a
    /// mark placed below it never pokes out of the smoothed outline.
    #[inline]
    fn safe_y(&self, i0: usize, q: usize) -> f32 {
        let ys = &self.surf_y;
        let j = q - i0;
        let mut y = ys[j];
        if j > 0 {
            y = y.max(ys[j - 1]);
        }
        if j + 1 < ys.len() {
            y = y.max(ys[j + 1]);
        }
        y
    }

    /// Render the part of the world inside `view` (world coordinates).
    /// The canvas origin corresponds to `view`'s top-left corner.
    pub fn render(&mut self, c: &mut dyn Canvas, w: &World, view: Rect, o: &RenderOptions) {
        let a = o.alpha.clamp(0.0, 1.0);
        if a <= 0.0 {
            return;
        }
        let t = w.weather.time;
        self.track_fresh(w);
        c.save();
        c.translate(v2(-view.x, -view.y));
        let behind = w.cfg.physics.background_layer_behind_windows;

        // 1. Far flakes.
        self.flake_sprites(w, view, a, true);
        if behind {
            let s = std::mem::take(&mut self.sprites);
            c.draw_sprites(o.atlas, &s);
            self.sprites = s;
            self.sprites.clear();
        }

        // Which surface layer each body is drawn in. A toy in the dog's
        // mouth is drawn by the dog, with its head.
        let in_mouth = w.dog.as_ref().filter(|d| d.toy.is_some()).and_then(|d| d.ball);
        self.layers.clear();
        for (bi, b) in w.bodies.iter().enumerate() {
            if Some(b.id) == in_mouth {
                continue;
            }
            let layer = if b.held {
                usize::MAX
            } else {
                match b.support {
                    Support::Surface(id) => w.surface_index(id).unwrap_or(usize::MAX),
                    Support::Body(id) => match w.body(id).map(|x| x.support) {
                        Some(Support::Surface(sid)) => w.surface_index(sid).unwrap_or(usize::MAX),
                        _ => usize::MAX,
                    },
                    Support::None => usize::MAX,
                }
            };
            self.layers.push((layer, bi));
        }

        // 2. Surfaces from the bottom of the z-order to the top.
        let icicles = if w.cfg.physics.icicles { w.weather.current.icicles } else { 0.0 };
        let sparkles = w.cfg.physics.sparkles;
        for si in (0..w.surfaces.len()).rev() {
            let s = &w.surfaces[si];
            if s.dormant {
                continue;
            }
            let reach = s.max_depth * 2.2 + 20.0;
            let region = Rect::new(s.rect.x - 20.0, s.rect.y - reach, s.rect.w + 40.0, reach + 30.0);
            if s.is_occluder() && o.occlusion {
                if let Some(r) = s.rect.intersection(&view.inset(-2.0)) {
                    c.clear_rect(r);
                }
            }
            let liquids = s.water.max_height() > 0.2 || s.ice.max_height() > 0.2 || s.icicles.iter().any(|v| *v > 0.5);
            if s.active() && region.intersects(&view) && (s.hf.max_height() > 0.2 || liquids) {
                if liquids {
                    self.draw_ice_and_water(c, s, t, a, true);
                }
                self.draw_pile(c, s, t, a, o.atlas, sparkles, icicles);
                if liquids {
                    self.draw_ice_and_water(c, s, t, a, false);
                }
            }
            // Drops trickling down this window's glass.
            self.front.clear();
            for d in w.debris.iter() {
                if d.kind == DebrisKind::Drop && d.src == s.id && d.ignore_t > 1e8 && view.contains(d.pos) {
                    let sc = (d.r / 2.0).max(0.5);
                    c.line(
                        d.pos - v2(0.0, d.r * 5.0),
                        d.pos - v2(0.0, d.r),
                        d.r * 0.9,
                        &Paint::Linear { start: d.pos - v2(0.0, d.r * 5.0), end: d.pos, stops: Stops::two(Color::rgba(0.7, 0.85, 1.0, 0.0), Color::rgba(0.75, 0.88, 1.0, 0.35 * a)) },
                    );
                    let he = d.r * 1.25;
                    self.front.push(Sprite { dst: Rect::new(d.pos.x - he, d.pos.y - he * 1.2, he * 2.0, he * 2.4), src: atlas::src_rect(sprite::DROP), alpha: 0.95 * a, rot: 0.0, tint: Color::WHITE });
                    let _ = sc;
                }
            }
            if !self.front.is_empty() {
                let sp = std::mem::take(&mut self.front);
                c.draw_sprites(o.atlas, &sp);
                self.front = sp;
                self.front.clear();
            }
            // Bodies and vehicles resting on this surface.
            for k in 0..self.layers.len() {
                let (layer, bi) = self.layers[k];
                if layer == si {
                    draw_body(c, w, bi, a);
                }
            }
            for v in w.vehicles.iter() {
                if v.surface == s.id && v.state != VState::Falling {
                    vehicles::vehicle(c, v, t, a);
                }
            }
            // The dog walking on this surface (windows above hide it).
            if let Some(d) = w.dog.as_ref() {
                if !d.is_airborne() && d.support == Some(s.id) {
                    dog::draw(c, d, t, a);
                }
            }
        }

        if !behind {
            let s = std::mem::take(&mut self.sprites);
            c.draw_sprites(o.atlas, &s);
            self.sprites = s;
        }
        self.sprites.clear();

        // 3. Debris, free bodies, falling vehicles, flakes.
        self.front.clear();
        for d in w.debris.iter() {
            if !view.inset(-30.0).contains(d.pos) {
                continue;
            }
            match d.kind {
                DebrisKind::Chunk => chunk(c, d.pos, d.r, d.rot, d.seed, a),
                DebrisKind::Spray => {
                    let k = if d.into_depth { (d.life / d.max_life).clamp(0.0, 1.0) } else { 1.0 };
                    let he = atlas::half_extent(d.r);
                    self.front.push(Sprite {
                        dst: Rect::new(d.pos.x - he, d.pos.y - he, he * 2.0, he * 2.0),
                        src: atlas::src_rect(sprite::FLUFF),
                        alpha: 0.95 * k * a,
                        rot: d.rot,
                        tint: Color::WHITE,
                    });
                }
                DebrisKind::Puff => {
                    let k = (d.life / d.max_life).clamp(0.0, 1.0);
                    let he = atlas::half_extent(d.r);
                    self.front.push(Sprite { dst: Rect::new(d.pos.x - he, d.pos.y - he, he * 2.0, he * 2.0), src: atlas::src_rect(sprite::PUFF), alpha: 0.75 * k * a, rot: 0.0, tint: Color::WHITE });
                }
                DebrisKind::Drop => {
                    if d.ignore_t > 1e8 {
                        continue;
                    }
                    let he = d.r * 1.25;
                    let stretch = (d.vel.y / 400.0).clamp(1.0, 1.8);
                    self.front.push(Sprite {
                        dst: Rect::new(d.pos.x - he, d.pos.y - he * 1.2 * stretch, he * 2.0, he * 2.4 * stretch),
                        src: atlas::src_rect(sprite::DROP),
                        alpha: 0.95 * a,
                        rot: -d.vel.x.atan2(d.vel.y.max(1.0)) * 0.5,
                        tint: Color::WHITE,
                    });
                }
                DebrisKind::Ice => {
                    c.save();
                    c.translate(d.pos);
                    c.rotate(d.rot);
                    let r = d.r;
                    let mut p = Path::new();
                    p.polygon(&[v2(-r, -r * 0.3), v2(-r * 0.2, -r * 0.9), v2(r * 0.9, -r * 0.2), v2(r * 0.4, r * 0.8), v2(-r * 0.7, r * 0.5)]);
                    c.fill_path(&p, &Paint::Linear { start: v2(-r, -r), end: v2(r, r), stops: Stops::two(Color::rgba(0.92, 0.98, 1.0, 0.85 * a), Color::rgba(0.55, 0.78, 0.98, 0.7 * a)) });
                    c.stroke_path(&p, 0.8, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.7 * a)));
                    c.restore();
                }
            }
        }
        if !self.front.is_empty() {
            let s = std::mem::take(&mut self.front);
            c.draw_sprites(o.atlas, &s);
            self.front = s;
            self.front.clear();
        }
        for k in 0..self.layers.len() {
            let (layer, bi) = self.layers[k];
            if layer == usize::MAX {
                draw_body(c, w, bi, a);
            }
        }
        for v in w.vehicles.iter() {
            if v.state == VState::Falling {
                vehicles::vehicle(c, v, t, a);
            }
        }
        // Frosty paw prints the dog left on the glass while walking on air.
        dog::glass_prints(c, &w.glass_prints, view, a);
        if let Some(d) = w.dog.as_ref() {
            if d.is_airborne() || d.support.and_then(|id| w.surface_index(id)).is_none() {
                dog::draw(c, d, t, a);
            }
        }
        aircraft::draw(c, w, view, a, o.atlas);
        // Assembly sparkles.
        for b in w.bodies.iter() {
            if let Some(sm) = b.snowman() {
                let st = sm.since_built;
                if (0.0..1.1).contains(&st) {
                    let k = st / 1.1;
                    let h = sm.height();
                    let ctr = v2(b.pos.x, b.pos.y + b.r - h * 0.5);
                    for i in 0..12u32 {
                        let ang = i as f32 / 12.0 * std::f32::consts::TAU + hash_f(sm.seed ^ i) * 0.5;
                        let rr = h * (0.35 + 0.5 * k) * (0.8 + 0.4 * hash_f(i * 31 + sm.seed));
                        let p = ctr + v2(ang.cos() * rr, ang.sin() * rr * 0.8);
                        let he = atlas::half_extent((3.0 + 3.0 * hash_f(i)) * b.scale * (1.0 - k * 0.5));
                        self.front.push(Sprite {
                            dst: Rect::new(p.x - he, p.y - he, he * 2.0, he * 2.0),
                            src: atlas::src_rect(sprite::STAR),
                            alpha: (1.0 - k) * a,
                            rot: 0.0,
                            tint: Color::hex(SPARKLE_TINTS[(i % 3) as usize]),
                        });
                    }
                }
            }
        }
        self.flake_sprites(w, view, a, false);
        self.front.append(&mut self.sprites);
        if !self.front.is_empty() {
            let s = std::mem::take(&mut self.front);
            c.draw_sprites(o.atlas, &s);
            self.front = s;
            self.front.clear();
        }

        // Snow resting on the mouse pointer (the OS draws the pointer on top).
        if w.cursor.valid && w.cursor_snow > 0.4 && view.contains(w.cursor.pos) {
            cursor_cap(c, w.cursor.pos, w.cursor_snow, w.scale_at(w.cursor.pos), a);
        }
        // A whistle blown for the dog.
        if let Some(fx) = w.whistle_fx.as_ref() {
            if view.inset(-80.0).contains(fx.pos) {
                toys::whistle_fx(c, fx, w.scale_at(fx.pos), a);
            }
        }

        // 4. Overlays per monitor.
        for m in w.monitors.iter() {
            if !m.rect.intersects(&view) {
                continue;
            }
            if o.weather_fx {
                self.weather_overlays(c, w, m, a);
            }
            if let Some(text) = o.overlay_text {
                let st = TextStyle::new(12.0 * m.scale, FontWeight::Medium);
                let size = c.measure_text(text, st);
                let r = Rect::new(m.rect.x + 12.0 * m.scale, m.rect.y + 12.0 * m.scale, size.x + 20.0 * m.scale, size.y + 10.0 * m.scale);
                c.fill_round_rect(r, 8.0 * m.scale, &Paint::Solid(Color::rgba(0.06, 0.08, 0.16, 0.7 * a)));
                c.draw_text(text, r, st, Color::rgba(1.0, 1.0, 1.0, 0.92 * a), Align::Center, Align::Center);
            }
        }
        if o.hints {
            self.draw_hints(c, w, a);
        }
        c.restore();
    }

    fn flake_sprites(&mut self, w: &World, view: Rect, a: f32, far: bool) {
        let t = w.weather.time;
        let v = view.inset(-24.0);
        for f in w.flakes.iter() {
            if (f.layer == LAYER_FAR) != far {
                continue;
            }
            if !v.contains(f.pos) {
                continue;
            }
            if f.rain {
                let speed = f.vel.len().max(1.0);
                let w = 2.2 * f.scale * f.size;
                let h = (14.0 + speed * 0.025) * f.scale * f.size;
                let alpha = f.alpha * f.fade * a * if f.layer == LAYER_FAR { 0.4 } else { 0.75 };
                self.sprites.push(Sprite { dst: Rect::new(f.pos.x - w, f.pos.y - h, w * 2.0, h * 2.0), src: atlas::src_rect(sprite::RAIN), alpha, rot: -f.vel.x.atan2(f.vel.y), tint: Color::WHITE });
                continue;
            }
            let he = atlas::half_extent(f.size);
            let mut alpha = f.alpha * f.fade * a;
            let mut tint = Color::WHITE;
            if f.sparkle > 0 {
                tint = Color::hex(SPARKLE_TINTS[(f.sparkle as usize - 1) % 3]);
                alpha *= 0.55 + 0.45 * (t * 4.0 + f.phase * 3.0).sin().abs();
            }
            let mut rot = match f.sprite {
                sprite::CRYSTAL_A | sprite::CRYSTAL_B | sprite::CRYSTAL_C | sprite::CRYSTAL_D | sprite::FLUFF => f.rot,
                _ => 0.0,
            };
            let mut spr = f.sprite;
            let mut dst = Rect::new(f.pos.x - he, f.pos.y - he, he * 2.0, he * 2.0);
            if f.layer == LAYER_FAR && matches!(spr, sprite::DOT | sprite::DOT_SMALL) {
                // Distance haze: far flakes are soft and slightly blue.
                spr = atlas::DOT_FAR;
            } else if f.layer == LAYER_NEAR && f.sparkle == 0 && matches!(spr, sprite::DOT | sprite::BOKEH) {
                // Close, fast flakes smear a little along their motion.
                let k = (f.vel.len() / (f.scale.max(0.5) * 500.0)).min(0.4);
                if k > 0.04 {
                    let (hw, hh) = (he * (1.0 - 0.15 * k), he * (1.0 + k));
                    dst = Rect::new(f.pos.x - hw, f.pos.y - hh, hw * 2.0, hh * 2.0);
                    rot = -f.vel.x.atan2(f.vel.y);
                }
            }
            self.sprites.push(Sprite { dst, src: atlas::src_rect(spr), alpha, rot, tint });
        }
    }

    /// One surface's snow. What it is built on:
    /// * sunlit snow is white, but light that scatters deeper inside comes
    ///   back bluer, and dense, old or wet snow lets it go deeper: cool
    ///   layers follow the snow line further down the pile;
    /// * shade on slopes turned from the sun and in hollows is lit by the
    ///   blue sky only; thin overhangs glow where light passes through;
    /// * powder is sugary and glitters, settled snow sinters smoother,
    ///   packed snow has a satin sheen, wet snow turns grey and glassy with
    ///   coarse grains, slush darkens to translucent grey-blue;
    /// * crystal facets flash only when they mirror the sun into the eye
    ///   (the pointer), so different ones light up as it moves;
    /// * broken snow crumbles: cohesive snow into clods along crack lines,
    ///   loose powder into spilled grains.
    #[allow(clippy::too_many_arguments)]
    fn draw_pile(&mut self, c: &mut dyn Canvas, s: &Surface, t: f32, a: f32, atlas_img: ImageId, sparkles: bool, icicles: f32) {
        let base = s.rect.y;
        let scale = s.scale;
        let seed = hash32(s.id as u32 ^ (s.id >> 32) as u32);
        let is_window = s.kind != SurfaceKind::Floor;
        let runs = s.hf.runs(0.25);
        let n = s.hf.len();
        // Fresh snow on top (taken out of the map while this surface draws).
        let fresh = self.fresh.remove(&s.id).filter(|f| f.layer.len() == n && f.cut.len() == n);
        let fresh_at = |k: usize| fresh.as_ref().map_or(0.0, |f| f.layer[k]);
        let print_at = |k: usize| s.prints.get(k).copied().unwrap_or(0.0);
        self.detail.clear();
        for (i0, i1) in runs {
            let len = i1 - i0;
            let step = if len > 300 { 2 } else { 1 };
            self.pts.clear();
            self.surf_y.clear();
            let mut maxh: f32 = 0.0;
            // Averages over the run, weighted by depth.
            let (mut wsum, mut sat, mut slush) = (0.0f32, 0.0f32, 0.0f32);
            for k in i0..i1 {
                let st = s.snow_state(k);
                let wgt = s.hf.h[k].max(0.0) + 0.5;
                wsum += wgt;
                sat += st.saturation * wgt;
                slush += st.slush * wgt;
            }
            let wetness = (sat / wsum).clamp(0.0, 1.0);
            let slush = slush / wsum;
            for k in i0..i1 {
                let h = s.hf.h[k] + s.ice.h[k];
                // Fluffy micro-relief, stable per cell: powder is lumpy and
                // soft; wet, packed and trodden snow is smooth.
                let st = s.snow_state(k);
                let packed = smoothstep(0.36, 0.62, s.hf.d[k]);
                let smooth_k = (1.0 - st.wet) * (1.0 - mark_vis(print_at(k))) * (1.0 - 0.7 * packed);
                let fluff = (hash_f(seed ^ (k as u32).wrapping_mul(2654435761)) - 0.5) * s.hf.h[k].min(3.0 * scale) * (0.25 + 0.45 * st.powder) * smooth_k;
                let x = s.rect.x + (k as f32 + 0.5) * CELL;
                let y = base - (h + fluff).max(0.0);
                self.surf_y.push(y);
                if (k - i0) % step == 0 || k + 1 == i1 {
                    self.pts.push(v2(x, y));
                }
                maxh = maxh.max(h);
            }
            if self.pts.is_empty() {
                continue;
            }
            // Cornice: snow overhangs open window edges; sticky wet snow
            // reaches much further out than powder.
            let lip_at = |k: usize| if is_window { ((2.0 + 7.0 * s.snow_state(k).cohesion) * scale).min(s.hf.h[k] * 0.8 + 2.0 * scale) } else { 0.0 };
            let lip_l = if i0 == 0 { lip_at(0) } else { 0.0 };
            let lip_r = if i1 == n { lip_at(n - 1) } else { 0.0 };
            let x_start = s.rect.x + i0 as f32 * CELL - lip_l;
            let x_end = s.rect.x + i1 as f32 * CELL + lip_r;
            let bottom = base + if is_window { 1.5 * scale } else { 0.5 };

            self.path.clear();
            self.path.move_to(v2(x_start, bottom));
            let first = self.pts[0];
            self.path.quad_to(v2(x_start, first.y), v2((x_start + first.x) * 0.5, first.y));
            self.path.smooth_through(&self.pts);
            let last = *self.pts.last().unwrap();
            self.path.quad_to(v2(x_end, last.y), v2(x_end, bottom));
            self.path.close();

            let top = base - maxh - 2.0;
            // Dry snow reflects nearly all light (kept just under white so
            // the sunlit crest and crystal glints, far brighter in life,
            // still stand out); meltwater coarsens the grains and wet snow
            // turns grey; water-logged slush reflects under half and lets
            // some of the background through.
            let wt = smoothstep(0.0, 0.25, wetness) * 0.65;
            let sl = slush * 0.85;
            let shade_at = |dry: (f32, f32, f32), wet: (f32, f32, f32), sludge: (f32, f32, f32)| {
                Color::rgba(dry.0, dry.1, dry.2, 1.0).lerp(Color::rgba(wet.0, wet.1, wet.2, 1.0), wt).lerp(Color::rgba(sludge.0, sludge.1, sludge.2, 1.0), sl).with_alpha(a * (1.0 - 0.16 * sl))
            };
            let fill = Paint::Linear {
                start: v2(0.0, top),
                end: v2(0.0, bottom),
                stops: Stops::list(&[
                    (0.0, shade_at((0.955, 0.966, 0.99), (0.9, 0.92, 0.95), (0.8, 0.85, 0.92))),
                    (0.4, shade_at((0.935, 0.95, 0.99), (0.84, 0.87, 0.92), (0.68, 0.75, 0.86))),
                    (0.8, shade_at((0.88, 0.91, 0.985), (0.75, 0.79, 0.87), (0.55, 0.64, 0.79))),
                    (1.0, shade_at((0.79, 0.84, 0.955), (0.65, 0.7, 0.8), (0.45, 0.55, 0.72))),
                ]),
            };
            if is_window {
                // Contact shadow on the window just under the snow…
                let sh = Rect::new(x_start + 2.0, base, (x_end - x_start - 4.0).max(0.0), 6.0 * scale);
                c.fill_rect(
                    sh,
                    &Paint::Linear { start: v2(0.0, base), end: v2(0.0, base + 6.0 * scale), stops: Stops::two(Color::rgba(0.08, 0.12, 0.3, 0.22 * a), Color::rgba(0.08, 0.12, 0.3, 0.0)) },
                );
                // …and a softer one curling under each overhanging cornice.
                for (lip, x_edge, dir) in [(lip_l, s.rect.x, -1.0f32), (lip_r, s.x1(), 1.0)] {
                    if lip > 1.5 * scale {
                        let ctr = v2(x_edge + dir * lip * 0.35, base + 1.2 * scale);
                        let rad = v2(lip * 0.95 + 2.5 * scale, 3.4 * scale);
                        c.fill_ellipse(ctr, rad.x, rad.y, &Paint::Radial { center: ctr, radius: rad, stops: Stops::two(Color::rgba(0.06, 0.1, 0.28, 0.2 * a), Color::rgba(0.06, 0.1, 0.28, 0.0)) });
                    }
                }
            }
            c.fill_path(&self.path, &fill);
            // Thin ambient occlusion where the snow meets what it lies on.
            let ao = (2.2 * scale).min(maxh * 0.5).max(0.8);
            c.fill_path(&self.path, &Paint::Linear { start: v2(0.0, base - ao), end: v2(0.0, bottom), stops: Stops::two(Color::rgba(0.16, 0.22, 0.45, 0.0), Color::rgba(0.16, 0.22, 0.45, 0.3 * a)) });

            // Light on the top surface (warm: the sun), a soft cool shade on
            // the face under it and the bright crest.
            self.line.clear();
            self.line.move_to(v2((x_start + first.x) * 0.5, first.y));
            self.line.smooth_through(&self.pts);
            if maxh > 2.0 * scale {
                let shade = self.line.transformed(0.0, v2(0.0, 3.4 * scale));
                c.stroke_path(&shade, 3.2 * scale, &Paint::Solid(Color::rgba(0.62, 0.7, 0.92, 0.07 * a * (1.0 - wt))));
                let lit = self.line.transformed(0.0, v2(0.0, 1.1 * scale));
                c.stroke_path(&lit, 2.0 * scale, &Paint::Solid(Color::rgba(1.0, 0.99, 0.965, 0.55 * a * (1.0 - 0.4 * sl))));
            }
            c.stroke_path(&self.line, 1.3 * scale, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.9 * a * (1.0 - 0.3 * sl))));

            // Wet snow turns grey, slush grey-blue and glossy, packed snow
            // greyer with a satin sheen, refrozen crust gets an icy glaze
            // (under any new powder). Drawn in short strips per column group.
            self.kind_strips(c, s, i0, i1, t, a, fresh.as_ref());

            // The grain of the surface, then footprints, tracks, dig holes
            // and roll marks on top of it.
            self.texture(s, i0, i1, a, seed, fresh.as_ref());
            self.draw_marks(c, s, i0, i1, t, a, seed);

            // Cornice rims: crisp where the sun catches the rounded top,
            // glowing where the thin overhang lets light through, dark and
            // glassy where it is soaked.
            if is_window && maxh > 2.0 * scale {
                for (lip, x_edge, dir, end_pt, k) in [(lip_l, x_start, -1.0f32, first, i0), (lip_r, x_end, 1.0, last, i1 - 1)] {
                    if lip <= 1.5 * scale {
                        continue;
                    }
                    let st = s.snow_state(k);
                    let (p0, p1, p2) = (v2(x_edge, bottom), v2(x_edge, end_pt.y), v2((x_edge + end_pt.x) * 0.5, end_pt.y));
                    let q = |u: f32| p0 * ((1.0 - u) * (1.0 - u)) + p1 * (2.0 * u * (1.0 - u)) + p2 * (u * u);
                    let inward = v2(-dir * 0.55 * scale, 0.35 * scale);
                    let hh = (bottom - end_pt.y).max(1.0);
                    let gw = lip * 2.0 + 6.0 * scale;
                    let gh = hh * 0.85;
                    self.detail.push(Sprite {
                        dst: Rect::new(x_edge - dir * gw * 0.42 - gw * 0.5, bottom - hh * 0.38 - gh * 0.5, gw, gh),
                        src: atlas::src_rect(atlas::GLOW),
                        alpha: 0.7 * a * (1.0 - 0.75 * st.wet),
                        rot: 0.0,
                        tint: Color::WHITE,
                    });
                    self.line.clear();
                    for j in 0..=6 {
                        let p = q(0.4 + 0.6 * j as f32 / 6.0) + inward;
                        if j == 0 {
                            self.line.move_to(p);
                        } else {
                            self.line.line_to(p);
                        }
                    }
                    let sun = if dir < 0.0 { 0.95 } else { 0.6 };
                    c.stroke_path(&self.line, 1.15 * scale, &Paint::Solid(Color::rgba(1.0, 0.995, 0.97, sun * a * (1.0 - 0.6 * st.wet))));
                    self.line.clear();
                    for j in 0..=5 {
                        let p = q(0.5 * j as f32 / 5.0) + inward;
                        if j == 0 {
                            self.line.move_to(p);
                        } else {
                            self.line.line_to(p);
                        }
                    }
                    let edge = Color::rgba(0.82, 0.93, 1.0, 0.55 * a).lerp(Color::rgba(0.4, 0.5, 0.66, 0.5 * a), st.wet);
                    c.stroke_path(&self.line, 1.4 * scale, &Paint::Solid(edge));
                }
            }

            // Snow just broken by the pointer, a plough, the dog or a slide.
            if let Some(f) = fresh.as_ref() {
                self.crumble(c, s, i0, i1, a, seed, f);
            }

            // Glints, glitter and icicles.
            for i in i0..i1 {
                let h = s.hf.h[i];
                let hs = hash_f(seed ^ (i as u32).wrapping_mul(0x9E37_79B1));
                let x = s.rect.x + (i as f32 + 0.5) * CELL;
                let sy = self.surf_y[i - i0];
                let st = s.snow_state(i);
                // Dry powder (and new snow on top) glitters, wet or
                // trodden snow much less.
                let powder = st.powder.max(smoothstep(0.6 * scale, 3.0 * scale, fresh_at(i)) * 0.8 * (1.0 - st.wet));
                let dull = 1.0 - 0.7 * mark_vis(print_at(i));
                let glitter = (0.05 + 0.07 * powder) * dull;
                if sparkles && h > 3.0 * scale && hs < glitter {
                    let ph = hs * 97.0;
                    let tw = (t * (1.3 + hs * 9.0) + ph).sin().max(0.0).powi(10);
                    if tw > 0.02 {
                        let y = sy + 1.5 * scale + hash_f(i as u32 ^ seed ^ 77) * (h * 0.4);
                        // The rarest, brightest ones flash as four-ray stars;
                        // a few split into colours through a crystal edge.
                        let star = hs < glitter * 0.22 && powder > 0.3;
                        let hue = hash32(seed ^ (i as u32) ^ 0x5EED);
                        let prism = hs < 0.02 || hue % 7 == 0;
                        let r = if star { (3.0 + hs * 40.0) * scale } else { (2.0 + hs * 30.0) * scale };
                        let he = atlas::half_extent(r);
                        self.detail.push(Sprite {
                            dst: Rect::new(x - he, y - he, he * 2.0, he * 2.0),
                            src: atlas::src_rect(if prism {
                                atlas::PRISM
                            } else if star {
                                sprite::STAR
                            } else {
                                sprite::GLINT
                            }),
                            alpha: tw * a * if star { 0.85 } else { 1.0 },
                            rot: 0.0,
                            tint: Color::WHITE,
                        });
                    }
                }
                // Powder is full of tiny facets that wink slowly.
                if sparkles && powder > 0.15 && h > 2.0 * scale {
                    let hm = hash_f(seed ^ (i as u32).wrapping_mul(0x85EB_CA6B) ^ 0x1234);
                    if hm < 0.16 * powder * dull {
                        let tw = 0.5 + 0.5 * (t * (0.5 + hm * 9.0) + hm * 61.0).sin();
                        let tw = tw * tw * tw;
                        if tw > 0.04 {
                            let y = sy + 0.9 * scale + hash_f(i as u32 ^ seed ^ 0x77) * (h * 0.5).min(9.0 * scale);
                            let he = atlas::half_extent((0.45 + 0.6 * hash_f(i as u32 ^ 0x3c3)) * scale);
                            self.detail.push(Sprite { dst: Rect::new(x - he, y - he, he * 2.0, he * 2.0), src: atlas::src_rect(sprite::DOT_SMALL), alpha: tw * 0.9 * a, rot: 0.0, tint: Color::WHITE });
                        }
                    }
                }
                if is_window && icicles > 0.01 && h > 2.0 * scale && hs > 0.55 && hs < 0.55 + 0.22 * icicles {
                    let k = ((h / (10.0 * scale)).min(1.0)) * icicles;
                    let len = (6.0 + 18.0 * hash_f(i as u32 ^ seed ^ 5)) * scale * k;
                    if len > 2.0 {
                        let wdt = (1.6 + 1.4 * hash_f(i as u32 + 3)) * scale;
                        let drift = (hash_f(i as u32 ^ 0xabc) - 0.5) * 1.5 * scale;
                        let mut ic = Path::new();
                        ic.move_to(v2(x - wdt, base - 0.5));
                        ic.quad_to(v2(x - wdt * 0.3, base + len * 0.55), v2(x + drift, base + len));
                        ic.quad_to(v2(x + wdt * 0.3, base + len * 0.55), v2(x + wdt, base - 0.5));
                        ic.close();
                        c.fill_path(
                            &ic,
                            &Paint::Linear { start: v2(0.0, base), end: v2(0.0, base + len), stops: Stops::two(Color::rgba(0.96, 0.99, 1.0, 0.92 * a), Color::rgba(0.7, 0.88, 1.0, 0.25 * a)) },
                        );
                        c.line(v2(x - wdt * 0.35, base + 1.0), v2(x + drift * 0.6, base + len * 0.7), 0.7 * scale, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.75 * a)));
                    }
                }
            }
            if sparkles {
                self.facets(s, i0, i1, t, a, seed, fresh.as_ref());
            }
        }
        if let Some(f) = fresh {
            self.fresh.insert(s.id, f);
        }
        if !self.detail.is_empty() {
            let d = std::mem::take(&mut self.detail);
            c.draw_sprites(atlas_img, &d);
            self.detail = d;
            self.detail.clear();
        }
    }

    /// The grain of the snow surface, as sprites of the surface's batch:
    /// skylight shade on slopes turned from the sun and in hollows, light
    /// on slopes facing it, sugary grains in dry snow (most in powder, few
    /// in sintered or packed snow, none where it was pressed smooth),
    /// coarse glassy grains in wet snow and loose crystals standing out of
    /// the powder's outline. Expects the run's snow line in `surf_y`.
    fn texture(&mut self, s: &Surface, i0: usize, i1: usize, a: f32, seed: u32, fresh: Option<&FreshLayer>) {
        let scale = s.scale;
        let base = s.rect.y;
        let len = i1 - i0;
        if len < 2 {
            return;
        }
        let fresh_at = |q: usize| fresh.map_or(0.0, |f| f.layer[q]);
        for i in i0..i1 {
            if s.hf.h[i] < 1.2 * scale {
                continue;
            }
            let j = i - i0;
            let x = s.rect.x + (i as f32 + 0.5) * CELL;
            let sy = self.surf_y[j];
            let room = base - sy;
            if room < 1.5 * scale {
                continue;
            }
            let st = s.snow_state(i);
            let new_snow = smoothstep(0.6 * scale, 3.0 * scale, fresh_at(i)) * (1.0 - st.wet);
            let powder = st.powder.max(new_snow);
            let packed = smoothstep(0.3, 0.6, s.hf.d[i]) * (1.0 - new_snow);
            let pressed = mark_vis(s.prints.get(i).copied().unwrap_or(0.0));
            let rough = (1.0 - 0.85 * packed) * (1.0 - st.wet) * (1.0 - 0.85 * pressed);
            let hs = hash32(seed ^ (i as u32).wrapping_mul(0x632B_E5AB));
            let band = room.min(10.0 * scale);
            // Every other column (the soft sprites overlap into smooth
            // shading): light scattered deep inside the snow, then light and
            // shade from the shape of the snow line.
            if j % 2 == 0 {
                // Light that went deeper before scattering back out comes
                // back bluer (ice absorbs red); dense, old and wet snow let
                // it travel further. Fresh powder hardly lets any in.
                let (da, db) = (j.saturating_sub(2), (j + 2).min(len - 1));
                let ylow = self.surf_y[da..=db].iter().fold(f32::MIN, |m, y| m.max(*y));
                let top = ylow + 1.0 * scale;
                let depth = base + 0.5 * scale - top;
                if depth > 3.0 * scale {
                    let dense = smoothstep(0.16, 0.5, s.hf.d[i]);
                    let k = (0.19 + 0.14 * dense) * (1.0 - 0.45 * st.wet) * smoothstep(3.0 * scale, 30.0 * scale, base - ylow);
                    self.detail.push(Sprite { dst: Rect::new(x - 2.0 * CELL, top, 4.0 * CELL, depth), src: atlas::src_rect(atlas::DEEP), alpha: k * a, rot: 0.0, tint: Color::WHITE });
                }
                let ja = j.saturating_sub(3);
                let jb = (j + 3).min(len - 1);
                let pa = v2(s.rect.x + ((i0 + ja) as f32 + 0.5) * CELL, self.surf_y[ja]);
                let pb = v2(s.rect.x + ((i0 + jb) as f32 + 0.5) * CELL, self.surf_y[jb]);
                let dir = pb - pa;
                let l = dir.len().max(1.0);
                // > 0: the snow falls away to the right, turned from the sun
                // and lit by the blue sky only; < 0: it faces the sun.
                let slope = dir.y / dir.x.max(1.0);
                let chord = (pa.y + pb.y) * 0.5;
                let hollow = sy - chord;
                let ylow = self.surf_y[ja..=jb].iter().fold(f32::MIN, |m, y| m.max(*y));
                let deep = (base - ylow).min(16.0 * scale);
                if deep > 2.0 * scale {
                    if slope.abs() > 0.1 {
                        // A soft band along the slope, just under the surface.
                        let rot = dir.y.atan2(dir.x);
                        let nrm = v2(-rot.sin(), rot.cos());
                        let away = slope > 0.0;
                        let hh = deep.min(if away { 9.0 } else { 6.0 } * scale) * 1.2;
                        let ctr = v2(x, sy.max(chord)) + nrm * (hh * 0.5 + 0.3 * scale);
                        let k = smoothstep(0.1, 1.2, slope.abs());
                        let (src, alpha) = if away { (atlas::SHADE, 0.2 * k * (1.0 - 0.5 * st.wet)) } else { (sprite::PUFF, 0.26 * k) };
                        self.detail.push(Sprite { dst: Rect::new(ctr.x - l * 0.6, ctr.y - hh * 0.5, l * 1.2, hh), src: atlas::src_rect(src), alpha: alpha * a, rot, tint: Color::WHITE });
                    }
                    if hollow > 0.5 * scale {
                        // Hollows collect shade.
                        let k = smoothstep(0.5 * scale, 4.0 * scale, hollow);
                        let hd = deep.min(5.0 * scale) * 1.2;
                        self.detail.push(Sprite {
                            dst: Rect::new(x - 2.0 * CELL, ylow - hd * 0.1, 4.0 * CELL, hd),
                            src: atlas::src_rect(atlas::SHADE),
                            alpha: 0.18 * k * a,
                            rot: 0.0,
                            tint: Color::WHITE,
                        });
                    }
                }
            }
            // Sugary grain of dry snow.
            if rough > 0.04 && room > 3.0 * scale && hash_f(hs) < 0.35 + 0.35 * powder {
                // Patches shrink to fit thin snow; their grains stay inside.
                let hh = ((8.0 + 6.0 * hash_f(hs ^ 1)) * scale * 0.72).min(room * 0.9);
                let w = hh / 0.72;
                let u = hash_f(hs ^ 2);
                let y = (sy + 0.2 * scale + u * u * (band - hh * 0.6).max(0.0)).min(base - hh * 0.85);
                let rot = (hash_f(hs ^ 3) - 0.5) * 0.5;
                let alpha = rough * (0.45 + 0.4 * powder) * (1.0 - 0.45 * u) * a;
                self.detail.push(Sprite { dst: Rect::new(x - w * 0.5, y, w, hh), src: atlas::src_rect(atlas::SUGAR), alpha, rot, tint: Color::WHITE });
                // Deep powder shows its grain further down too.
                if powder > 0.4 && room > 14.0 * scale && hash_f(hs ^ 4) < powder * 0.6 {
                    let y2 = sy + (6.0 + hash_f(hs ^ 5) * 8.0) * scale;
                    if y2 + hh < base {
                        self.detail.push(Sprite { dst: Rect::new(x - w * 0.5 + CELL * 0.5, y2, w, hh), src: atlas::src_rect(atlas::SUGAR), alpha: alpha * 0.55, rot: -rot, tint: Color::WHITE });
                    }
                }
            }
            // Coarse, glassy grains of wet snow.
            if st.wet > 0.2 && pressed < 0.7 && room > 3.0 * scale && hash_f(hs ^ 6) < 0.3 + 0.3 * st.wet {
                let hh = ((9.0 + 5.0 * hash_f(hs ^ 7)) * scale * 0.7).min(room * 0.9);
                let w = hh / 0.7;
                let u = hash_f(hs ^ 8);
                let y = (sy + 0.3 * scale + u * u * (band - hh * 0.6).max(0.0)).min(base - hh * 0.85);
                let alpha = st.wet * (0.6 - 0.3 * st.slush) * (1.0 - 0.4 * u) * a;
                self.detail.push(Sprite { dst: Rect::new(x - w * 0.5, y, w, hh), src: atlas::src_rect(atlas::CORN), alpha, rot: (hash_f(hs ^ 9) - 0.5) * 0.6, tint: Color::WHITE });
            }
            // Powder: loose crystals stand out of the outline.
            if powder > 0.25 && pressed < 0.5 && hash_f(hs ^ 10) < 0.25 + 0.45 * powder {
                let w = (3.6 + 2.4 * hash_f(hs ^ 11)) * scale;
                let hh = w * 0.8;
                let xj = (hash_f(hs ^ 12) - 0.5) * CELL;
                self.detail.push(Sprite { dst: Rect::new(x + xj - w * 0.5, sy - hh * 0.42, w, hh), src: atlas::src_rect(atlas::FUZZ), alpha: powder * 0.9 * a, rot: 0.0, tint: Color::WHITE });
            }
        }
    }

    /// Crystal facets that mirror the sun into the eye (the pointer): only
    /// the few tilted to halve the angle between sun and eye flash, and a
    /// different few as the eye moves, like snow sparkling as you walk by.
    /// The reflected beam is narrow (a facet is a tiny mirror), so each
    /// one lights for a few pixels of pointer movement.
    #[allow(clippy::too_many_arguments)]
    fn facets(&mut self, s: &Surface, i0: usize, i1: usize, t: f32, a: f32, seed: u32, fresh: Option<&FreshLayer>) {
        let Some(eye) = self.eye else { return };
        let scale = s.scale;
        let reach = 240.0 * scale;
        if eye.y > s.rect.y + reach || eye.y < s.rect.y - s.max_depth * 2.2 - reach {
            return;
        }
        let lo = ((eye.x - reach - s.rect.x) / CELL).floor().max(i0 as f32) as usize;
        let hi = (((eye.x + reach - s.rect.x) / CELL).ceil().max(0.0) as usize).min(i1);
        let fresh_at = |q: usize| fresh.map_or(0.0, |f| f.layer[q]);
        let sun = v2(SUN_ANGLE.cos(), SUN_ANGLE.sin());
        for i in lo..hi {
            let h = s.hf.h[i];
            if h < 2.0 * scale {
                continue;
            }
            let st = s.snow_state(i);
            // Separate dry crystals sparkle; settled snow less, wet snow's
            // merged, rounded grains hardly at all.
            let new_snow = smoothstep(0.6 * scale, 3.0 * scale, fresh_at(i));
            let crisp = st.powder.max(new_snow).max(0.3) * (1.0 - st.wet) * (1.0 - 0.8 * mark_vis(s.prints.get(i).copied().unwrap_or(0.0)));
            if crisp < 0.05 {
                continue;
            }
            let sy = self.surf_y[i - i0];
            for f in 0..3u32 {
                let hf = hash32(seed ^ (i as u32).wrapping_mul(0x7FEB_352D) ^ f.wrapping_mul(0x846C_A68B));
                if hash_f(hf ^ 0x99) > crisp {
                    continue;
                }
                // Facets all over the face of the pile (seen best where the snow
                // is shaded bluer, deeper down or on slopes turned away).
                let p = v2(s.rect.x + (i as f32 + hash_f(hf)) * CELL, sy + 0.8 * scale + hash_f(hf ^ 1).powf(1.5) * (h * 0.6).min(20.0 * scale));
                let to_eye = eye - p;
                let dist = to_eye.len();
                if !(1.0..reach).contains(&dist) {
                    continue;
                }
                let view = to_eye * (1.0 / dist);
                let half = sun + view;
                let normal = -std::f32::consts::FRAC_PI_2 + (hash_f(hf ^ 2) - 0.5) * 2.2;
                let mut d = half.y.atan2(half.x) - normal;
                d = (d + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                let k = (-(d / 0.07) * (d / 0.07)).exp() * (1.0 - dist / reach).powf(0.6);
                if k < 0.06 {
                    continue;
                }
                let shimmer = 0.85 + 0.15 * (t * 9.0 + hash_f(hf ^ 3) * 40.0).sin();
                let kind = hash_f(hf ^ 4);
                let r = (2.5 + 3.5 * hash_f(hf ^ 5)) * scale * (0.7 + 0.3 * k);
                let he = atlas::half_extent(r);
                let src = if kind < 0.16 {
                    atlas::PRISM
                } else if kind < 0.45 && k > 0.5 {
                    sprite::STAR
                } else {
                    sprite::GLINT
                };
                self.detail.push(Sprite { dst: Rect::new(p.x - he, p.y - he, he * 2.0, he * 2.0), src: atlas::src_rect(src), alpha: (k * 1.4 * shimmer).min(1.0) * a, rot: 0.0, tint: Color::WHITE });
            }
        }
    }

    /// Snow broken in the last second or two (pushed by the pointer,
    /// ploughed, dug or slid): cohesive snow (packed, sintered or wet)
    /// breaks into angular clods and cracks along lines next to the break;
    /// loose powder has no strength and just spills as grains.
    #[allow(clippy::too_many_arguments)]
    fn crumble(&mut self, c: &mut dyn Canvas, s: &Surface, i0: usize, i1: usize, a: f32, seed: u32, f: &FreshLayer) {
        let scale = s.scale;
        let base = s.rect.y;
        let cohesive = |q: usize| {
            let st = s.snow_state(q);
            st.cohesion.max(smoothstep(0.22, 0.4, s.hf.d[q])) * (1.0 - st.slush)
        };
        for i in i0..i1 {
            let amt = f.cut[i] + 0.7 * f.heap[i];
            if amt < 1.0 * scale {
                continue;
            }
            let vis = smoothstep(1.0 * scale, 4.0 * scale, amt);
            let coh = cohesive(i);
            let count = (amt / (4.0 * scale)).min(2.0) as u32 + 1;
            for j in 0..count {
                let hj = hash32(seed ^ (i as u32).wrapping_mul(0x2545_F491) ^ j.wrapping_mul(0x9E37_79B9));
                // About every other column gets one.
                if hash_f(hj ^ 6) > 0.55 {
                    continue;
                }
                let x = s.rect.x + (i as f32 + hash_f(hj)) * CELL;
                let q = (((x - s.rect.x) / CELL) as usize).clamp(i0, i1 - 1);
                let sy = self.surf_y[q - i0];
                if base - sy < 1.5 * scale {
                    continue;
                }
                if hash_f(hj ^ 1) < coh {
                    // A clod resting on the surface, half sunk in: cold
                    // packed snow is brittle and breaks into angular bits,
                    // wet snow is plastic and balls into rounded lumps.
                    let r = (0.7 + 1.3 * hash_f(hj ^ 2) * (0.5 + 0.5 * coh)) * scale * (0.7 + 0.3 * vis);
                    let wet = s.snow_state(q).wet > 0.5;
                    let he = if wet { r * 1.45 } else { r / 0.6 };
                    let y = sy + r * (0.05 + 0.3 * hash_f(hj ^ 3));
                    let src = if wet { atlas::LUMP } else { atlas::CRUMB };
                    self.detail.push(Sprite { dst: Rect::new(x - he, y - he, he * 2.0, he * 2.0), src: atlas::src_rect(src), alpha: vis * a, rot: (hash_f(hj ^ 4) - 0.5) * 1.4, tint: Color::WHITE });
                } else {
                    // Spilled powder grains, settled into the surface.
                    let r = (0.45 + 0.45 * hash_f(hj ^ 2)) * scale;
                    let he = r / 0.36;
                    let y = (sy + r * 0.4 + hash_f(hj ^ 3) * 1.8 * scale).min(base - r * 1.3);
                    self.detail.push(Sprite { dst: Rect::new(x - he, y - he, he * 2.0, he * 2.0), src: atlas::src_rect(atlas::GRAIN), alpha: vis * 0.65 * a, rot: 0.0, tint: Color::WHITE });
                }
            }
        }
        // Cracks: a cohesive slab breaks along lines, not at a point. They
        // run down into the snow from the wall the break left behind.
        let thr = 1.5 * scale;
        let mut k = i0;
        while k < i1 {
            if f.cut[k] < thr {
                k += 1;
                continue;
            }
            let r0 = k;
            let mut cmax: f32 = 0.0;
            while k < i1 && f.cut[k] >= thr {
                cmax = cmax.max(f.cut[k]);
                k += 1;
            }
            let r1 = k;
            let lo = r0.saturating_sub(3).max(i0);
            let hi = (r1 + 3).min(i1);
            let coh = (lo..hi).map(cohesive).sum::<f32>() / (hi - lo) as f32;
            let fade = smoothstep(thr, 6.0 * scale, cmax) * smoothstep(0.35, 0.7, coh);
            if fade < 0.03 {
                continue;
            }
            self.crack.clear();
            self.crack_lit.clear();
            for (inside, dir) in [(r0 as isize, -1isize), (r1 as isize - 1, 1)] {
                let edge = inside + dir;
                if edge < i0 as isize || edge >= i1 as isize {
                    continue;
                }
                // Only where the break left a step in the snow.
                let (qi, qe) = (inside as usize, edge as usize);
                let wall = self.surf_y[qi - i0] - self.surf_y[qe - i0];
                if wall < 1.5 * scale || s.hf.h[qe] < 5.0 * scale {
                    continue;
                }
                for m in 0..2u32 {
                    let hq0 = hash32(seed ^ (qe as u32).wrapping_mul(0x5851_F42D) ^ m);
                    let q = edge + dir * (m as isize) * (2 + (hash_f(hq0) * 3.0) as isize);
                    if q < i0 as isize || q >= i1 as isize {
                        break;
                    }
                    let q = q as usize;
                    if f.cut[q] > thr {
                        continue;
                    }
                    let y0 = self.surf_y[q - i0] + 0.3 * scale;
                    let depth = (base - y0 - 1.5 * scale).min(4.0 * scale + cmax * 0.9).min(s.hf.h[q] * 0.7) * if m == 0 { 1.0 } else { 0.5 };
                    if depth < 2.0 * scale {
                        continue;
                    }
                    let sd = dir as f32;
                    let lit = v2(sd * 0.55 * scale, 0.2 * scale);
                    let mut p = v2(s.rect.x + (q as f32 + 0.5 - 0.4 * sd) * CELL, y0);
                    self.crack.move_to(p);
                    self.crack_lit.move_to(p + lit);
                    for g in 0..3u32 {
                        let hg = hash32(hq0 ^ g.wrapping_mul(0x27D4_EB2F));
                        let dy = depth / 3.0 * (0.75 + 0.5 * hash_f(hg));
                        let dx = sd * dy * (0.1 + 0.35 * hash_f(hg ^ 1)) * if g == 1 { -0.5 } else { 1.0 };
                        p = v2(p.x + dx, (p.y + dy).min(base - 1.0 * scale));
                        self.crack.line_to(p);
                        self.crack_lit.line_to(p + lit);
                    }
                }
            }
            if !self.crack.is_empty() {
                c.stroke_path(&self.crack, (0.6 * scale).max(0.6), &Paint::Solid(Color::rgba(0.42, 0.52, 0.76, 0.6 * fade * a)));
                c.stroke_path(&self.crack_lit, (0.5 * scale).max(0.5), &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.55 * fade * a)));
            }
        }
    }

    /// Marks pressed into a run of columns `i0..i1` (whose drawn snow line
    /// is in `surf_y`): paw prints, trampled tracks, dug holes and the
    /// smooth band a rolling snowball leaves. Stable per column, faded by
    /// the mark's strength; strips are paths, everything else joins the
    /// surface's sprite batch.
    #[allow(clippy::too_many_arguments)]
    fn draw_marks(&mut self, c: &mut dyn Canvas, s: &Surface, i0: usize, i1: usize, t: f32, a: f32, seed: u32) {
        let i1 = i1.min(s.prints.len()).min(s.print_kind.len());
        let mut k = i0;
        while k < i1 {
            if s.prints[k] < PRINT_MIN {
                k += 1;
                continue;
            }
            let kind = s.print_kind[k];
            let r0 = k;
            let mut pmax: f32 = 0.0;
            while k < i1 && s.prints[k] >= PRINT_MIN && s.print_kind[k] == kind {
                pmax = pmax.max(s.prints[k]);
                k += 1;
            }
            let kmax = mark_vis(pmax);
            if kmax < 0.02 {
                continue;
            }
            match kind {
                PRINT_TRACK => self.groove(c, s, i0, r0, k, kmax, t, a, seed, false),
                PRINT_ROLL => self.groove(c, s, i0, r0, k, kmax, t, a, seed, true),
                PRINT_DIG => self.dig(s, i0, i1, r0, k, kmax, a, seed),
                _ => self.paws(s, i0, r0, k, a, seed, kind == PRINT_PAW),
            }
        }
    }

    /// Paw prints (or plain dents) along a marked stretch, one per paw.
    #[allow(clippy::too_many_arguments)]
    fn paws(&mut self, s: &Surface, i0: usize, r0: usize, r1: usize, a: f32, seed: u32, paw: bool) {
        let scale = s.scale;
        let base = s.rect.y;
        let len_px = (r1 - r0) as f32 * CELL;
        let nominal = 6.5 * scale;
        let count = ((len_px / (nominal * 1.6)).round() as usize).max(1);
        let seg = len_px / count as f32;
        for j in 0..count {
            let xc = s.rect.x + r0 as f32 * CELL + (j as f32 + 0.5) * seg;
            let q = (((xc - s.rect.x) / CELL) as usize).clamp(r0, r1 - 1);
            let k = mark_vis(s.prints[q]);
            if k < 0.02 {
                continue;
            }
            let hs = hash32(seed ^ (q as u32).wrapping_mul(0x2C1B_3C6D));
            let w = (seg * 0.95).clamp(4.5 * scale, 8.0 * scale) * (0.92 + 0.16 * hash_f(hs));
            let ytop = self.safe_y(i0, q) + 0.25 * scale;
            let room = base - ytop - 0.3 * scale;
            if room < 1.5 * scale {
                continue;
            }
            let h = (w * 0.62).min(room);
            let rot = (hash_f(hs ^ 0x51ED) - 0.5) * 0.3;
            let (src, strength) = if paw { (atlas::PAW, 1.0) } else { (atlas::DENT, 0.85) };
            self.detail.push(Sprite { dst: Rect::new(xc - w * 0.5, ytop, w, h), src: atlas::src_rect(src), alpha: k * strength * a, rot, tint: Color::WHITE });
        }
    }

    /// A trampled groove (`roll == false`) or the smooth pressed band a
    /// rolling snowball leaves, with a shiny edge (`roll == true`).
    #[allow(clippy::too_many_arguments)]
    fn groove(&mut self, c: &mut dyn Canvas, s: &Surface, i0: usize, r0: usize, r1: usize, kmax: f32, t: f32, a: f32, seed: u32, roll: bool) {
        let scale = s.scale;
        let base = s.rect.y;
        self.pts.clear();
        self.aux.clear();
        for q in r0..r1 {
            let x = s.rect.x + (q as f32 + 0.5) * CELL;
            let y = self.safe_y(i0, q) + if roll { 0.2 } else { 0.4 } * scale;
            let k = mark_vis(s.prints[q]);
            let th = if roll { (1.6 + 1.2 * k) * scale } else { (1.6 + 1.4 * k + 0.9 * hash_f(seed ^ (q as u32).wrapping_mul(0x27D4_EB2F))) * scale };
            self.pts.push(v2(x, y));
            self.aux.push(th.min((base - y - 0.4 * scale).max(0.0)));
        }
        let xl = s.rect.x + r0 as f32 * CELL;
        let xr = s.rect.x + r1 as f32 * CELL;
        let (y0, y1) = (self.pts[0].y, self.pts[self.pts.len() - 1].y);
        self.path.clear();
        self.path.move_to(v2(xl, y0));
        for p in self.pts.iter() {
            self.path.line_to(*p);
        }
        self.path.line_to(v2(xr, y1));
        for (p, th) in self.pts.iter().zip(self.aux.iter()).rev() {
            self.path.line_to(v2(p.x, p.y + th));
        }
        self.path.close();
        // A trampled groove is shaded blue-grey; a rolled band is lighter
        // and smooth.
        let body = if roll { Color::rgba(0.74, 0.8, 0.95, 0.36 * kmax * a) } else { Color::rgba(0.6, 0.66, 0.83, 0.32 * kmax * a) };
        c.fill_path(&self.path, &Paint::Solid(body));
        // Far edge: shadow under the lip.
        self.line.clear();
        self.line.move_to(v2(xl, y0));
        for p in self.pts.iter() {
            self.line.line_to(*p);
        }
        self.line.line_to(v2(xr, y1));
        let far = if roll { Color::rgba(0.5, 0.58, 0.82, 0.3 * kmax * a) } else { Color::rgba(0.44, 0.52, 0.76, 0.36 * kmax * a) };
        c.stroke_path(&self.line, if roll { 0.7 } else { 0.8 } * scale, &Paint::Solid(far));
        // Near edge: the packed rim of a groove; the polished, shiny edge
        // of a rolled band.
        self.line.clear();
        self.line.move_to(v2(xl, y0));
        for (p, th) in self.pts.iter().zip(self.aux.iter()) {
            self.line.line_to(v2(p.x, p.y + th));
        }
        self.line.line_to(v2(xr, y1));
        let (near_w, near_a) = if roll { (1.3, 0.95) } else { (0.9, 0.7) };
        c.stroke_path(&self.line, near_w * scale, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, near_a * kmax * a)));
        for (j, q) in (r0..r1).enumerate() {
            let k = mark_vis(s.prints[q]);
            let hs = hash32(seed ^ (q as u32).wrapping_mul(0x1656_67B1));
            let p = self.pts[j];
            let th = self.aux[j];
            if roll {
                // The polished edge catches the light here and there.
                if hash_f(hs) < 0.14 {
                    let tw = (t * (1.1 + hash_f(hs ^ 9) * 5.0) + hash_f(hs ^ 3) * 40.0).sin().max(0.0).powi(6);
                    if tw > 0.03 {
                        let he = atlas::half_extent((2.0 + 2.5 * hash_f(hs ^ 5)) * scale);
                        let y = p.y + th;
                        self.detail.push(Sprite { dst: Rect::new(p.x - he, y - he, he * 2.0, he * 2.0), src: atlas::src_rect(sprite::GLINT), alpha: tw * k * a, rot: 0.0, tint: Color::WHITE });
                    }
                }
            } else if hash_f(hs) < 0.5 && th > 1.2 * scale {
                // Trampled: scattered small dents.
                let w = (2.0 + 1.6 * hash_f(hs ^ 0x11)) * scale;
                let h = (w * 0.55).min(th + 0.4 * scale);
                let x = p.x + (hash_f(hs ^ 0x22) - 0.5) * 2.5 * scale;
                let y = p.y + (th - h).max(0.0) * hash_f(hs ^ 0x33);
                let rot = (hash_f(hs ^ 0x44) - 0.5) * 0.6;
                self.detail.push(Sprite { dst: Rect::new(x - w * 0.5, y, w, h), src: atlas::src_rect(atlas::DENT), alpha: 0.55 * k * a, rot, tint: Color::WHITE });
            }
        }
    }

    /// A dug hole with clumps of snow thrown out to both sides.
    #[allow(clippy::too_many_arguments)]
    fn dig(&mut self, s: &Surface, i0: usize, i1: usize, r0: usize, r1: usize, kmax: f32, a: f32, seed: u32) {
        let scale = s.scale;
        let base = s.rect.y;
        let len_px = (r1 - r0) as f32 * CELL;
        let mid = (r0 + r1) / 2;
        let xc = s.rect.x + (r0 + r1) as f32 * 0.5 * CELL;
        let ytop = self.safe_y(i0, mid) + 0.2 * scale;
        let room = base - ytop - 0.3 * scale;
        // Keep the hole round enough when the snow is shallow.
        let w = (len_px * 0.85).clamp(5.0 * scale, 26.0 * scale).min((room / 0.3).max(3.0 * scale));
        if room > 1.5 * scale {
            let h = (w * 0.45).min(room);
            self.detail.push(Sprite { dst: Rect::new(xc - w * 0.5, ytop, w, h), src: atlas::src_rect(atlas::HOLE), alpha: kmax * a, rot: 0.0, tint: Color::WHITE });
        }
        let hs0 = hash32(seed ^ (r0 as u32).wrapping_mul(0x7FEB_352D));
        let count = (3.0 + len_px / (3.0 * scale)).min(10.0) as u32;
        for j in 0..count {
            let hj = hash32(hs0 ^ j.wrapping_mul(0x9E37_79B9));
            let side = if j % 2 == 0 { -1.0 } else { 1.0 };
            let x = xc + side * (w * 0.4 + hash_f(hj) * (5.0 + 9.0 * kmax) * scale);
            let lx = x - s.rect.x;
            if lx < 0.0 {
                continue;
            }
            let q = (lx / CELL) as usize;
            if q < i0 || q >= i1 || s.hf.h[q] < 1.0 * scale {
                continue;
            }
            let r = (0.9 + 1.5 * hash_f(hj ^ 7)) * scale * (0.7 + 0.3 * kmax);
            let y = self.safe_y(i0, q) - r * (0.15 + 0.35 * hash_f(hj ^ 3));
            let he = r * 1.45;
            let rot = (hash_f(hj ^ 11) - 0.5) * 0.5;
            self.detail.push(Sprite { dst: Rect::new(x - he, y - he, he * 2.0, he * 2.0), src: atlas::src_rect(atlas::LUMP), alpha: kmax * a, rot, tint: Color::WHITE });
        }
    }

    /// Tints for wet snow, slush, packed snow and refrozen crust over a
    /// run of columns: one smooth shape per stretch of the same kind, so
    /// there are no seams. Expects the run's drawn snow line in `surf_y`.
    #[allow(clippy::too_many_arguments)]
    fn kind_strips(&mut self, c: &mut dyn Canvas, s: &Surface, i0: usize, i1: usize, t: f32, a: f32, fresh: Option<&FreshLayer>) {
        let base = s.rect.y;
        let scale = s.scale;
        let fresh_at = |q: usize| fresh.map_or(0.0, |f| f.layer[q]);
        // Density of the snow under any fresh layer.
        let under = |q: usize| {
            let (h, d, l) = (s.hf.h[q], s.hf.d[q], fresh_at(q));
            if l <= 0.3 * scale || h - l < 0.5 {
                d
            } else {
                ((d * h - s.hf.fresh.min(d) * l) / (h - l)).clamp(MIN_DENSITY, MAX_DENSITY)
            }
        };
        // 0 = wet, 1 = slush, 2 = refrozen crust, 3 = packed
        for kind in 0..4 {
            let weight = |q: usize| -> f32 {
                let st = s.snow_state(q);
                match kind {
                    0 => st.wet * (1.0 - st.slush),
                    1 => st.slush,
                    2 => {
                        let tq = s.temp.get(q).copied().unwrap_or(-4.0);
                        if under(q) > 0.45 && tq < -1.0 && st.saturation < 0.05 {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    _ => {
                        // Averaged with the neighbours: single trodden
                        // columns shouldn't show as stripes.
                        let lo = q.saturating_sub(1).max(i0);
                        let hi = (q + 2).min(i1);
                        let d = (lo..hi).map(&under).sum::<f32>() / (hi - lo) as f32;
                        smoothstep(0.38, 0.62, d) * (1.0 - st.wet)
                    }
                }
            };
            let thr = [0.06, 0.04, 0.5, 0.08][kind];
            let mut k = i0;
            while k < i1 {
                if weight(k) <= thr || s.hf.h[k] + s.ice.h[k] <= 1.0 {
                    k += 1;
                    continue;
                }
                let start = k;
                let mut sum = 0.0;
                while k < i1 && weight(k) > thr && s.hf.h[k] + s.ice.h[k] > 1.0 {
                    sum += weight(k);
                    k += 1;
                }
                let avg = sum / (k - start) as f32;
                let x0 = s.rect.x + start as f32 * CELL;
                let x1 = s.rect.x + k as f32 * CELL;
                // Top of the old snow: the drawn line, below any new powder.
                let top_at = |q: usize| (self.surf_y[q - i0] + 0.9 * scale + if kind >= 2 { fresh_at(q) } else { 0.0 }).min(base);
                let hmax = (start..k).map(|q| s.hf.h[q] + s.ice.h[q]).fold(0.0, f32::max);
                let ytop = base - hmax;
                if kind == 2 {
                    // New powder on top of the crust stays bright white.
                    if (start..k).any(|q| fresh_at(q) > 0.6 * scale) {
                        self.path.clear();
                        self.path.move_to(v2(x0, self.surf_y[start - i0] + 0.3 * scale));
                        for q in start..k {
                            self.path.line_to(v2(s.rect.x + (q as f32 + 0.5) * CELL, self.surf_y[q - i0] + 0.3 * scale));
                        }
                        self.path.line_to(v2(x1, self.surf_y[k - 1 - i0] + 0.3 * scale));
                        for q in (start..k).rev() {
                            self.path.line_to(v2(s.rect.x + (q as f32 + 0.5) * CELL, top_at(q) + 0.2 * scale));
                        }
                        self.path.close();
                        c.fill_path(&self.path, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.7 * a)));
                    }
                    self.line.clear();
                    for q in start..k {
                        let pt = v2(s.rect.x + (q as f32 + 0.5) * CELL, top_at(q) + 0.2 * scale);
                        if q == start {
                            self.line.move_to(pt);
                        } else {
                            self.line.line_to(pt);
                        }
                    }
                    c.stroke_path(&self.line, (1.0 * scale).max(0.6), &Paint::Solid(Color::rgba(0.8, 0.93, 1.0, 0.65 * a)));
                    // The glaze's flat faces are big mirrors: rarer, longer
                    // flashes than powder.
                    glassy_glints(&mut self.detail, s, start, k, t, a, 0.05, |q| top_at(q) + 0.2 * scale);
                    continue;
                }
                self.pts.clear();
                for q in start..k {
                    self.pts.push(v2(s.rect.x + (q as f32 + 0.5) * CELL, top_at(q)));
                }
                self.path.clear();
                self.path.move_to(v2(x0, base));
                self.path.line_to(v2(x0, top_at(start)));
                self.path.smooth_through(&self.pts);
                self.path.line_to(v2(x1, top_at(k - 1)));
                self.path.line_to(v2(x1, base));
                self.path.close();
                match kind {
                    0 => {
                        // Wet snow: grey and translucent, darkest low down
                        // where the meltwater collects, with a glassy sheen.
                        let cols = [Color::rgba(0.82, 0.86, 0.93, 0.18 * avg * a), Color::rgba(0.66, 0.71, 0.82, 0.3 * avg * a), Color::rgba(0.48, 0.55, 0.7, 0.44 * avg * a)];
                        c.fill_path(&self.path, &strip_fill(ytop, base, x0, x1, start > i0, k < i1, cols, 0.6));
                        if self.pts.len() > 1 {
                            self.line.clear();
                            for (j, pt) in self.pts.iter().enumerate() {
                                let pt = *pt + v2(0.0, 0.5 * scale);
                                if j == 0 {
                                    self.line.move_to(pt);
                                } else {
                                    self.line.line_to(pt);
                                }
                            }
                            c.stroke_path(&self.line, (0.9 * scale).max(0.6), &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.45 * avg * a)));
                        }
                    }
                    3 => {
                        // Fades in and out sideways (quantised so brushes
                        // can be reused from frame to frame).
                        let f = ((2.5 * CELL / (x1 - x0).max(1.0)).min(0.5) * 20.0).round() / 20.0;
                        let col = Color::rgba(0.64, 0.69, 0.83, (0.18 * avg * a * 64.0).round() / 64.0);
                        let clear = col.with_alpha(0.0);
                        let stops = if f >= 0.5 { Stops::three(clear, 0.5, col, clear) } else { Stops::list(&[(0.0, clear), (f, col), (1.0 - f, col), (1.0, clear)]) };
                        c.fill_path(&self.path, &Paint::Linear { start: v2(x0, 0.0), end: v2(x1, 0.0), stops });
                        // Pressed and sintered snow is smooth: a soft satin
                        // sheen just under its top instead of glitter.
                        if self.pts.len() > 1 && x1 - x0 > 3.0 * CELL {
                            self.line.clear();
                            for (j, pt) in self.pts.iter().enumerate() {
                                let pt = *pt + v2(0.0, 1.6 * scale);
                                if j == 0 {
                                    self.line.move_to(pt);
                                } else {
                                    self.line.line_to(pt);
                                }
                            }
                            let sheen = Color::rgba(1.0, 1.0, 1.0, (0.3 * avg * a * 64.0).round() / 64.0);
                            let clear = sheen.with_alpha(0.0);
                            c.stroke_path(
                                &self.line,
                                2.2 * scale,
                                &Paint::Linear { start: v2(x0, 0.0), end: v2(x1, 0.0), stops: Stops::list(&[(0.0, clear), (f, sheen), (1.0 - f, sheen), (1.0, clear)]) },
                            );
                        }
                    }
                    _ => {
                        // Slush: water fills the pores, so it reflects less
                        // than half the light (dry snow nearly all of it).
                        let cols = [Color::rgba(0.6, 0.7, 0.85, 0.48 * avg * a), Color::rgba(0.45, 0.56, 0.74, 0.58 * avg * a), Color::rgba(0.3, 0.42, 0.62, 0.7 * avg * a)];
                        c.fill_path(&self.path, &strip_fill(ytop, base, x0, x1, start > i0, k < i1, cols, 0.55));
                        // Wet shine along the top of the slush.
                        let shine = 0.5 + 0.3 * (t * 1.7 + start as f32 * 0.1).sin();
                        self.line.clear();
                        for (j, pt) in self.pts.iter().enumerate() {
                            let pt = *pt + v2(0.0, 0.6 * scale);
                            if j == 0 {
                                self.line.move_to(pt);
                            } else {
                                self.line.line_to(pt);
                            }
                        }
                        c.stroke_path(&self.line, (1.1 * scale).max(0.7), &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, shine * 0.8 * avg * a)));
                        // Sun glinting on the water film.
                        glassy_glints(&mut self.detail, s, start, k, t, a * avg, 0.1, |q| top_at(q) + 0.6 * scale);
                    }
                }
            }
        }
    }

    /// Ice sheets and liquid water (puddles, slush films) on a surface,
    /// plus real icicles grown from dripping water.
    /// `under` draws the layers below the snow; otherwise the ones above.
    fn draw_ice_and_water(&mut self, c: &mut dyn Canvas, s: &Surface, t: f32, a: f32, under: bool) {
        let base = s.rect.y;
        let scale = s.scale;
        let n = s.hf.len();
        if under {
            // Ice layer.
            let mut i = 0;
            while i < n {
                if s.ice.h[i] <= 0.3 {
                    i += 1;
                    continue;
                }
                let start = i;
                while i < n && s.ice.h[i] > 0.3 {
                    i += 1;
                }
                self.path.clear();
                let x0 = s.rect.x + start as f32 * CELL;
                let x1 = s.rect.x + i as f32 * CELL;
                self.path.move_to(v2(x0, base + 0.5));
                let mut maxh: f32 = 0.0;
                for k in start..i {
                    let h = s.ice.h[k];
                    maxh = maxh.max(h);
                    self.path.line_to(v2(s.rect.x + (k as f32 + 0.5) * CELL, base - h));
                }
                self.path.line_to(v2(x1, base + 0.5));
                self.path.close();
                c.fill_path(
                    &self.path,
                    &Paint::Linear { start: v2(0.0, base - maxh), end: v2(0.0, base), stops: Stops::two(Color::rgba(0.88, 0.97, 1.0, 0.75 * a), Color::rgba(0.5, 0.74, 0.96, 0.6 * a)) },
                );
                c.line(v2(x0 + 1.0, base - maxh * 0.5), v2(x1 - 1.0, base - maxh * 0.5), (0.8 * scale).max(0.6), &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.35 * a)));
            }
            return;
        }
        // Free water on top of ice/snow: glossy film or puddle.
        let mut i = 0;
        while i < n {
            let free = |k: usize| s.free_water(k);
            if free(i) <= 0.25 {
                i += 1;
                continue;
            }
            let start = i;
            while i < n && free(i) > 0.25 {
                i += 1;
            }
            self.pts.clear();
            self.path.clear();
            let x0 = s.rect.x + start as f32 * CELL;
            let ground = |k: usize| base - s.hf.h[k] - s.ice.h[k];
            self.path.move_to(v2(x0, ground(start)));
            let mut top: f32 = f32::MAX;
            for k in start..i {
                let y = ground(k) - free(k).max(1.2 * scale);
                top = top.min(y);
                self.path.line_to(v2(s.rect.x + (k as f32 + 0.5) * CELL, y));
            }
            for k in (start..i).rev() {
                self.path.line_to(v2(s.rect.x + (k as f32 + 0.5) * CELL, ground(k) + 0.5));
            }
            self.path.close();
            c.fill_path(&self.path, &Paint::Linear { start: v2(0.0, top), end: v2(0.0, base), stops: Stops::two(Color::rgba(0.72, 0.86, 1.0, 0.55 * a), Color::rgba(0.3, 0.5, 0.85, 0.5 * a)) });
            // Specular highlight that follows the waves and shimmers.
            let shimmer = 0.55 + 0.35 * (t * 2.3 + start as f32 * 0.1).sin();
            self.line.clear();
            for k in start..i {
                let p = v2(s.rect.x + (k as f32 + 0.5) * CELL, ground(k) - free(k).max(1.2 * scale) + 0.7);
                if k == start {
                    self.line.move_to(p);
                } else {
                    self.line.line_to(p);
                }
            }
            if i - start > 1 {
                c.stroke_path(&self.line, (1.0 * scale).max(0.7), &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, shimmer * 0.8 * a)));
            }
            // Foam where the water runs fast (sloshing, pouring).
            for k in start..i {
                let q = s.qx.get(k).copied().unwrap_or(0.0).abs().max(s.qx.get(k + 1).copied().unwrap_or(0.0).abs());
                let depth = free(k).max(0.3 * scale);
                let speed = q / depth;
                if speed > 60.0 * scale {
                    let f = ((speed - 60.0 * scale) / (200.0 * scale)).min(1.0);
                    let jitter = hash_f((k as u32) ^ ((t * 30.0) as u32)) - 0.5;
                    let x = s.rect.x + (k as f32 + 0.5 + jitter) * CELL;
                    let y = ground(k) - free(k);
                    c.fill_ellipse(v2(x, y), 1.4 * scale * (0.6 + f), 0.9 * scale * (0.6 + f), &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.75 * f * a)));
                }
            }
        }
        // Real icicles.
        for k in 0..n {
            let len = s.icicles[k];
            if len <= 0.5 {
                continue;
            }
            let x = s.rect.x + (k as f32 + 0.5) * CELL;
            let wdt = (1.2 * scale + len * 0.12).min(4.5 * scale);
            let drift = (hash_f(k as u32 ^ 0x51) - 0.5) * scale;
            let mut ic = Path::new();
            ic.move_to(v2(x - wdt, base - 0.5));
            ic.quad_to(v2(x - wdt * 0.25, base + len * 0.6), v2(x + drift, base + len));
            ic.quad_to(v2(x + wdt * 0.25, base + len * 0.6), v2(x + wdt, base - 0.5));
            ic.close();
            c.fill_path(&ic, &Paint::Linear { start: v2(0.0, base), end: v2(0.0, base + len), stops: Stops::two(Color::rgba(0.93, 0.99, 1.0, 0.9 * a), Color::rgba(0.62, 0.85, 1.0, 0.45 * a)) });
            c.line(v2(x - wdt * 0.4, base + 1.0), v2(x + drift * 0.6, base + len * 0.75), (0.7 * scale).max(0.5), &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.8 * a)));
        }
    }

    fn weather_overlays(&mut self, c: &mut dyn Canvas, w: &World, m: &MonitorInfo, a: f32) {
        let p = &w.weather.current;
        let r = m.rect;
        if p.night > 0.01 {
            c.fill_rect(
                r,
                &Paint::Radial {
                    center: r.center(),
                    radius: v2(r.w * 0.78, r.h * 0.85),
                    stops: Stops::three(Color::rgba(0.04, 0.06, 0.2, 0.0), 0.6, Color::rgba(0.04, 0.06, 0.2, 0.0), Color::rgba(0.03, 0.05, 0.18, 0.3 * p.night * a)),
                },
            );
        }
        if p.warm_glow > 0.01 {
            let h = r.h * 0.42;
            c.fill_rect(
                Rect::new(r.x, r.bottom() - h, r.w, h),
                &Paint::Linear { start: v2(0.0, r.bottom()), end: v2(0.0, r.bottom() - h), stops: Stops::two(Color::rgba(1.0, 0.62, 0.25, 0.16 * p.warm_glow * a), Color::rgba(1.0, 0.62, 0.25, 0.0)) },
            );
        }
        if p.haze > 0.01 {
            let g = 0.35 + 0.65 * w.weather.gust;
            c.fill_rect(
                r,
                &Paint::Linear {
                    start: v2(0.0, r.y),
                    end: v2(0.0, r.bottom()),
                    stops: Stops::two(Color::rgba(0.92, 0.95, 1.0, 0.05 * p.haze * a), Color::rgba(0.92, 0.95, 1.0, 0.16 * p.haze * g * a)),
                },
            );
        }
        if p.frost > 0.01 {
            let key = (m.id, r.w as i32, r.h as i32);
            let paths = self.frost.entry(key).or_insert_with(|| build_frost(r, m.scale, m.id));
            let k = p.frost * a;
            let reach = r.w.min(r.h) * 0.34;
            for (cx, cy) in [(r.x, r.y), (r.right(), r.y), (r.x, r.bottom()), (r.right(), r.bottom())] {
                c.fill_rect(
                    Rect::new(cx - reach, cy - reach, reach * 2.0, reach * 2.0),
                    &Paint::Radial {
                        center: v2(cx, cy),
                        radius: v2(reach, reach),
                        stops: Stops::three(Color::rgba(0.9, 0.96, 1.0, 0.34 * k), 0.45, Color::rgba(0.85, 0.93, 1.0, 0.1 * k), Color::rgba(0.85, 0.93, 1.0, 0.0)),
                    },
                );
            }
            for (i, path) in paths.iter().enumerate() {
                let wdt = if i % 3 == 0 { 1.4 } else { 0.9 } * m.scale;
                c.stroke_path(path, wdt, &Paint::Solid(Color::rgba(0.95, 0.98, 1.0, 0.42 * k)));
            }
        }
    }

    fn draw_hints(&mut self, c: &mut dyn Canvas, w: &World, a: f32) {
        let Some(primary) = w.monitors.first() else { return };
        for (k, h) in w.hints.iter().enumerate() {
            let scale = h.at.map(|p| w.scale_at(p)).unwrap_or(primary.scale);
            let st = TextStyle::new(13.5 * scale, FontWeight::Medium);
            let size = c.measure_text(&h.text, st);
            let pad = v2(16.0 * scale, 10.0 * scale);
            let bw = size.x + pad.x * 2.0;
            let bh = size.y + pad.y * 2.0;
            let anchor = h.at.unwrap_or(v2(primary.work.center().x, primary.work.bottom() - 110.0 * scale - k as f32 * (bh + 8.0 * scale)));
            let mut x = anchor.x - bw * 0.5;
            let mut y = if h.at.is_some() { anchor.y - bh - 28.0 * scale } else { anchor.y };
            if let Some(m) = w.monitor_at(anchor) {
                x = x.clamp(m.rect.x + 8.0, m.rect.right() - bw - 8.0);
                y = y.clamp(m.rect.y + 8.0, m.rect.bottom() - bh - 8.0);
            }
            let fade = (h.life / 0.35).min(1.0) * ((h.max_life - h.life) / 0.25).min(1.0);
            let al = a * fade;
            let r = Rect::new(x, y, bw, bh);
            c.fill_round_rect(r.translate(v2(0.0, 3.0 * scale)), bh * 0.5, &Paint::Solid(Color::rgba(0.0, 0.02, 0.1, 0.25 * al)));
            c.fill_round_rect(
                r,
                bh * 0.5,
                &Paint::Linear { start: v2(0.0, r.y), end: v2(0.0, r.bottom()), stops: Stops::two(Color::rgba(0.16, 0.2, 0.36, 0.9 * al), Color::rgba(0.08, 0.1, 0.22, 0.9 * al)) },
            );
            c.stroke_round_rect(r, bh * 0.5, 1.0, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.18 * al)));
            c.draw_text(&h.text, r, st, Color::rgba(1.0, 1.0, 1.0, 0.95 * al), Align::Center, Align::Center);
        }
    }
}

fn draw_body(c: &mut dyn Canvas, w: &World, bi: usize, a: f32) {
    let b = &w.bodies[bi];
    let t = w.weather.time;
    match &b.kind {
        BodyKind::Snowball => {
            if b.grounded {
                snowman::ground_shadow(c, v2(b.pos.x, b.pos.y + b.r - 1.0), b.r * 0.95, a);
            }
            snowman::snowball(c, b.pos, b.r, b.angle, b.seed, a);
        }
        BodyKind::Snowman(sm) => {
            let ground = b.pos + v2(-b.angle.sin() * b.r, b.angle.cos() * b.r);
            snowman::snowman(c, ground, sm, b.angle, a);
        }
        BodyKind::Decor(DecorKind::Toy(toy)) => {
            let k = b.r / toy.radius().max(0.1);
            if b.grounded {
                snowman::ground_shadow(c, v2(b.pos.x, b.pos.y + b.r - 0.5), toy.extent().0 * k * 0.9, a * 0.8);
            }
            let k = k * TOY_SIZE;
            c.save();
            c.translate(b.pos);
            toys::toy(c, *toy, k, b.color, b.angle, t, a);
            c.restore();
        }
        BodyKind::Decor(kind) => {
            c.save();
            c.translate(b.pos);
            c.rotate(b.angle);
            snowman::decoration(c, *kind, b.r, b.color, t, b.seed, a);
            c.restore();
        }
    }
}

/// The sun flashing on a glassy surface (a water film, a glazed crust):
/// about `rate` of the columns `start..end` twinkle where `y_at` puts the
/// surface. Flat faces are big mirrors, so the flashes are rarer but
/// longer than powder's.
#[allow(clippy::too_many_arguments)]
fn glassy_glints(out: &mut Vec<Sprite>, s: &Surface, start: usize, end: usize, t: f32, a: f32, rate: f32, y_at: impl Fn(usize) -> f32) {
    let scale = s.scale;
    for q in start..end {
        let hq = hash_f((q as u32).wrapping_mul(0x9E37_79B1) ^ (s.id as u32) ^ 0x6A55);
        if hq >= rate {
            continue;
        }
        let tw = (t * (0.9 + hq * 30.0) + hq * 113.0).sin().max(0.0).powi(8);
        if tw < 0.04 {
            continue;
        }
        let he = atlas::half_extent((1.6 + hq / rate * 3.0) * scale);
        let x = s.rect.x + (q as f32 + 0.5) * CELL;
        let y = y_at(q);
        out.push(Sprite { dst: Rect::new(x - he, y - he, he * 2.0, he * 2.0), src: atlas::src_rect(sprite::GLINT), alpha: tw * a, rot: 0.0, tint: Color::WHITE });
    }
}

/// Fill for a strip of wet snow or slush between `x0` and `x1`: darker
/// downwards (`cols` top, at `mid`, bottom) when the strip spans its whole
/// pile; where it ends inside the pile (`open_l`, `open_r`) it fades out
/// sideways instead, so there is no seam against drier snow. Fade widths
/// and alphas are quantised so brushes can be reused between frames.
#[allow(clippy::too_many_arguments)]
fn strip_fill(ytop: f32, base: f32, x0: f32, x1: f32, open_l: bool, open_r: bool, cols: [Color; 3], mid: f32) -> Paint {
    if !open_l && !open_r {
        return Paint::Linear { start: v2(0.0, ytop), end: v2(0.0, base), stops: Stops::three(cols[0], mid, cols[1], cols[2]) };
    }
    let f = ((2.5 * CELL / (x1 - x0).max(1.0)).min(0.5) * 20.0).round() / 20.0;
    let col = cols[1].with_alpha((cols[1].a * 64.0).round() / 64.0);
    let clear = col.with_alpha(0.0);
    let (fl, fr) = (if open_l { f } else { 0.0 }, if open_r { f } else { 0.0 });
    let stops = Stops::list(&[(0.0, if open_l { clear } else { col }), (fl, col), (1.0 - fr, col), (1.0, if open_r { clear } else { col })]);
    Paint::Linear { start: v2(x0, 0.0), end: v2(x1, 0.0), stops }
}

/// A little heap of snow balanced on the upper edge of the arrow pointer.
fn cursor_cap(c: &mut dyn Canvas, tip: Vec2, area: f32, cs: f32, a: f32) {
    let edge = v2(1.0, 0.85).normalized();
    let out = v2(0.85, -1.0).normalized();
    let len = (area.sqrt() * 1.5).clamp(3.0 * cs, 13.0 * cs);
    let thick = (area / len).clamp(1.0 * cs, 9.0 * cs);
    let fill =
        |p: Vec2, r: f32| Paint::Radial { center: p + v2(-r * 0.3, -r * 0.45), radius: v2(r * 1.5, r * 1.5), stops: Stops::two(Color::rgba(1.0, 1.0, 1.0, a), Color::rgba(0.78, 0.84, 0.97, a)) };
    let blobs = 4;
    for i in 0..blobs {
        let t = (i as f32 + 0.5) / blobs as f32;
        // Thicker in the middle, like real snow on a narrow ridge.
        let bulge = 1.0 - (t * 2.0 - 1.0).powi(2) * 0.55;
        let r = (thick * 0.62 * bulge).max(0.9 * cs);
        let p = tip + edge * (len * t) + out * (r * 0.62) + v2(-0.6 * cs, 0.0);
        c.fill_ellipse(p, r * 1.15, r, &fill(p, r));
    }
    // Crest highlight.
    let top = tip + edge * (len * 0.5) + out * (thick * 0.95);
    c.fill_ellipse(top, thick * 0.35, thick * 0.18, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.8 * a)));
}

fn chunk(c: &mut dyn Canvas, p: Vec2, r: f32, rot: f32, seed: u32, a: f32) {
    let fill =
        |q: Vec2, rr: f32| Paint::Radial { center: q + v2(-rr * 0.35, -rr * 0.4), radius: v2(rr * 1.5, rr * 1.5), stops: Stops::two(Color::rgba(1.0, 1.0, 1.0, a), Color::rgba(0.76, 0.82, 0.96, a)) };
    let off = v2(rot.cos(), rot.sin()) * (r * 0.45);
    let q1 = p + off;
    let q2 = p - off.perp() * 0.8;
    let r1 = r * (0.55 + 0.2 * hash_f(seed));
    let r2 = r * (0.5 + 0.2 * hash_f(seed ^ 9));
    c.fill_ellipse(q1, r1, r1 * 0.9, &fill(q1, r1));
    c.fill_ellipse(q2, r2, r2, &fill(q2, r2));
    c.fill_ellipse(p, r * 0.78, r * 0.7, &fill(p, r * 0.78));
}

/// Procedural frost feathers growing from the monitor corners.
fn build_frost(r: Rect, scale: f32, seed: u64) -> Vec<Path> {
    let mut rng = Rng::new(seed ^ 0xF205_7000);
    let mut out = Vec::new();
    let reach = r.w.min(r.h) * 0.24;
    let corners = [
        (v2(r.x, r.y), std::f32::consts::FRAC_PI_4),
        (v2(r.right(), r.y), std::f32::consts::FRAC_PI_4 * 3.0),
        (v2(r.x, r.bottom()), -std::f32::consts::FRAC_PI_4),
        (v2(r.right(), r.bottom()), -std::f32::consts::FRAC_PI_4 * 3.0),
    ];
    for (origin, dir) in corners {
        let mut p = Path::new();
        let mut fine = Path::new();
        let branches = 9;
        for b in 0..branches {
            let ang = dir + (b as f32 / (branches - 1) as f32 - 0.5) * 1.75 + rng.range(-0.08, 0.08);
            let len = reach * rng.range(0.45, 1.0) * (1.0 - ((b as f32 / (branches - 1) as f32) - 0.5).abs() * 0.6);
            grow_frost(&mut p, &mut fine, &mut rng, origin, ang, len, 0, scale);
        }
        out.push(p);
        out.push(fine);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn grow_frost(p: &mut Path, fine: &mut Path, rng: &mut Rng, start: Vec2, ang: f32, len: f32, depth: u32, scale: f32) {
    if len < 6.0 * scale || depth > 3 {
        return;
    }
    let steps = 5;
    let mut pos = start;
    let mut a = ang;
    let target = if depth == 0 { &mut *p } else { &mut *fine };
    target.move_to(pos);
    let mut points = Vec::new();
    for _ in 0..steps {
        a += rng.range(-0.12, 0.12);
        pos += v2(a.cos(), a.sin()) * (len / steps as f32);
        target.line_to(pos);
        points.push((pos, a));
    }
    for (i, (q, qa)) in points.iter().enumerate() {
        if i == 0 || rng.chance(0.25) {
            continue;
        }
        let remain = len * (1.0 - i as f32 / steps as f32);
        for side in [-1.0f32, 1.0] {
            if rng.chance(0.75) {
                let na = qa + side * rng.range(0.85, 1.15);
                let nl = remain * rng.range(0.3, 0.55);
                grow_frost(p, fine, rng, *q, na, nl, depth + 1, scale);
            }
        }
    }
}
