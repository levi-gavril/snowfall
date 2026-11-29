//! Drawing the snow-clearing planes, what they drop (snow-blasters, flame
//! drops, salt sacks), fire and blast effects, salt grains in flight and
//! the speckled slush of salted snow.
//!
//! The plane is a low-poly, flat-shaded cartoon propeller plane seen from
//! the side, built like the dog and the vehicles: flat polygons in two or
//! three tones per part with slightly darker facet edges. Local units: the
//! origin is the middle of the fuselage, +x is the flight direction, one
//! unit is one DIP at scale 1 (mirrored for planes flying left).

use crate::aircraft::{FxKind, PayloadKind, Plane};
use crate::canvas::{Canvas, ImageId, Paint, Path, Sprite, Stops};
use crate::math::{hash32, hash_f, v2, Color, Rect, Vec2};
use crate::particles::sprite;
use crate::render::atlas;
use crate::surfaces::Surface;
use crate::world::{World, CELL};

/// Drawing size of the planes and their payloads (relative to DIPs).
const PLANE_SIZE: f32 = 1.15;
const PAYLOAD_SIZE: f32 = 1.3;

fn solid(c: Color, a: f32) -> Paint {
    Paint::Solid(c.mul_alpha(a))
}

/// Fill a flat facet and trace its edge a shade darker.
fn facet(c: &mut dyn Canvas, pts: &[Vec2], col: Color, a: f32) {
    let mut p = Path::new();
    p.polygon(pts);
    c.fill_path(&p, &solid(col, a));
    c.stroke_path(&p, 0.7, &solid(col.darken(0.22), 0.8 * a));
}

struct Livery {
    body: Color,
    stripe: Color,
    wing: Color,
}

fn livery(k: u8) -> Livery {
    match k % 3 {
        0 => Livery { body: Color::hex(0xe0463c), stripe: Color::hex(0xfbf3e4), wing: Color::hex(0xf4ead8) },
        1 => Livery { body: Color::hex(0xf5b82e), stripe: Color::hex(0x2b3a67), wing: Color::hex(0xfbf6ea) },
        _ => Livery { body: Color::hex(0x3d8fd6), stripe: Color::hex(0xfbf3e4), wing: Color::hex(0xeef3fa) },
    }
}

/// Everything airborne, plus the salted patches of snow. Called once per
/// view after the debris is drawn.
pub fn draw(c: &mut dyn Canvas, w: &World, view: Rect, a: f32, atlas_img: ImageId) {
    if w.salt.fields.is_empty() && w.salt.grains.is_empty() && w.air.planes.is_empty() && w.air.payloads.is_empty() && w.air.fx.is_empty() {
        return;
    }
    let t = w.weather.time;
    let mut sprites: Vec<Sprite> = Vec::new();
    salt_patches(c, w, view, a, &mut sprites);
    // Salt grains in flight.
    let v = view.inset(-20.0);
    for g in w.salt.grains.iter() {
        if !v.contains(g.pos) {
            continue;
        }
        let he = atlas::half_extent(0.9 * g.scale);
        sprites.push(Sprite { dst: Rect::new(g.pos.x - he, g.pos.y - he, he * 2.0, he * 2.0), src: atlas::src_rect(sprite::DOT_SMALL), alpha: 0.95 * a, rot: g.rot, tint: Color::WHITE });
    }
    if !sprites.is_empty() {
        c.draw_sprites(atlas_img, &sprites);
        sprites.clear();
    }
    // Fires, flashes and sparks.
    for f in w.air.fx.iter() {
        if !view.inset(-f.r * 3.0 - 40.0).contains(f.pos) {
            continue;
        }
        let k = 1.0 - (f.life / f.max_life).clamp(0.0, 1.0);
        let fade = (f.life / f.max_life).clamp(0.0, 1.0);
        match f.kind {
            FxKind::Fire => fire(c, f.pos, f.r * 0.5, (k * f.max_life / 0.15).min(1.0) * (f.life / 0.6).clamp(0.0, 1.0), t, f.seed, a),
            FxKind::Flash => flash(c, f.pos, f.r, k, a),
            FxKind::Ring => {
                let r = f.r * (0.25 + 0.75 * k.sqrt());
                c.stroke_ellipse(f.pos, r, r * 0.55, 1.0 + 4.0 * fade, &solid(Color::WHITE, 0.6 * fade * a));
            }
            FxKind::Ember => {
                let r = f.r * (0.6 + 0.4 * fade);
                c.fill_ellipse(
                    f.pos,
                    r * 2.4,
                    r * 2.4,
                    &Paint::Radial { center: f.pos, radius: v2(r * 2.4, r * 2.4), stops: Stops::two(Color::rgba(1.0, 0.6, 0.15, 0.35 * fade * a), Color::rgba(1.0, 0.4, 0.1, 0.0)) },
                );
                c.fill_ellipse(f.pos, r, r, &solid(Color::hex(0xffc15a), fade * a));
            }
            FxKind::Smoke => {
                c.fill_ellipse(
                    f.pos,
                    f.r,
                    f.r,
                    &Paint::Radial { center: f.pos, radius: v2(f.r, f.r), stops: Stops::two(Color::rgba(0.32, 0.33, 0.38, 0.38 * fade * a), Color::rgba(0.32, 0.33, 0.38, 0.0)) },
                );
            }
            FxKind::Spark => {
                let he = atlas::half_extent(f.r * (0.5 + fade));
                sprites.push(Sprite { dst: Rect::new(f.pos.x - he, f.pos.y - he, he * 2.0, he * 2.0), src: atlas::src_rect(sprite::STAR), alpha: fade * a, rot: f.seed as f32, tint: Color::WHITE });
            }
        }
    }
    if !sprites.is_empty() {
        c.draw_sprites(atlas_img, &sprites);
        sprites.clear();
    }
    // Payloads on their way down.
    for p in w.air.payloads.iter() {
        if !view.inset(-40.0).contains(p.pos) {
            continue;
        }
        c.save();
        c.translate(p.pos);
        c.rotate(p.rot);
        c.scale(p.scale * PAYLOAD_SIZE, p.scale * PAYLOAD_SIZE);
        match p.kind {
            PayloadKind::Blaster => blaster(c, p.age, a),
            PayloadKind::Flame => fireball(c, p.age, p.seed, a),
            PayloadKind::Salt => salt_sack(c, a),
        }
        c.restore();
    }
    // Contrails (a soft streak with puffs along it), then the planes.
    for p in w.air.planes.iter() {
        if p.delay > 0.0 {
            continue;
        }
        let n = p.trail.len();
        if n < 2 {
            continue;
        }
        let age_of = |k: usize| (n - 1 - k) as f32 * 0.035;
        let drift = |k: usize| v2(0.0, age_of(k) * 6.0 * p.scale);
        // Four bands from the fresh, narrow streak to the old, wide haze;
        // each is one stroke so the segments do not bead up.
        let mut line = Path::new();
        for band in 0..4usize {
            let k1 = n - (band * n) / 4;
            let k0 = (n - ((band + 1) * n) / 4).saturating_sub(1);
            if k1 <= k0 + 1 {
                continue;
            }
            let age = age_of((k0 + k1) / 2);
            let al = 0.22 * (1.0 - age / 1.45).max(0.0);
            if al <= 0.01 {
                continue;
            }
            line.clear();
            line.move_to(p.trail[k0] + drift(k0));
            for k in k0 + 1..k1 {
                line.line_to(p.trail[k] + drift(k));
            }
            c.stroke_path(&line, (3.0 + age * 10.0) * p.scale, &solid(Color::WHITE, al * a));
        }
        for k in (0..n).step_by(3) {
            let age = age_of(k);
            let al = 0.32 * (1.0 - age / 1.45).max(0.0);
            let q = p.trail[k] + drift(k);
            if al <= 0.01 || !v.contains(q) {
                continue;
            }
            let he = atlas::half_extent((3.0 + age * 8.0) * p.scale);
            sprites.push(Sprite { dst: Rect::new(q.x - he, q.y - he, he * 2.0, he * 2.0), src: atlas::src_rect(sprite::PUFF), alpha: al * a, rot: 0.0, tint: Color::WHITE });
        }
    }
    if !sprites.is_empty() {
        c.draw_sprites(atlas_img, &sprites);
    }
    for p in w.air.planes.iter() {
        if p.delay > 0.0 || !view.inset(-140.0 * p.scale).contains(p.pos) {
            continue;
        }
        plane(c, p, t, a);
    }
}

/// Salt lying in the snow: grey-blue slush along the top of each salted
/// run and white crystals and grit speckled over it. Parts hidden behind
/// windows higher in the z-order are skipped.
fn salt_patches(c: &mut dyn Canvas, w: &World, view: Rect, a: f32, sprites: &mut Vec<Sprite>) {
    let mut budget = 1400usize;
    for f in w.salt.fields.iter() {
        let Some(si) = w.surface_index(f.surface) else { continue };
        let s = &w.surfaces[si];
        if !s.active() || s.hf.len() != f.salt.len() {
            continue;
        }
        let reach = s.max_depth * 2.2 + 20.0;
        if !Rect::new(s.rect.x, s.rect.y - reach, s.rect.w, reach + 10.0).intersects(&view) {
            continue;
        }
        let covers: Vec<Rect> = w.surfaces[..si].iter().filter(|o| o.is_occluder()).map(|o| o.rect).collect();
        let hidden = |p: Vec2| covers.iter().any(|r| r.contains(p));
        let sc = s.scale;
        let n = s.hf.len();
        // Slush: the top of the salted snow turns translucent grey.
        let mut strip: Vec<Vec2> = Vec::new();
        let mut depth: Vec<f32> = Vec::new();
        let flush = |c: &mut dyn Canvas, strip: &mut Vec<Vec2>, depth: &mut Vec<f32>| {
            if strip.len() >= 2 {
                let k = depth.iter().sum::<f32>() / depth.len() as f32;
                let mut poly = strip.clone();
                for (q, d) in strip.iter().zip(depth.iter()).rev() {
                    poly.push(*q + v2(0.0, (1.5 + 5.0 * d) * sc));
                }
                let mut p = Path::new();
                p.polygon(&poly);
                let y0 = strip.iter().map(|q| q.y).fold(f32::MAX, f32::min);
                c.fill_path(
                    &p,
                    &Paint::Linear {
                        start: v2(0.0, y0),
                        end: v2(0.0, y0 + 7.0 * sc),
                        stops: Stops::two(Color::hex(0x8a94a6).mul_alpha(0.6 * k.max(0.3) * a), Color::hex(0x9aa3b5).mul_alpha(0.1 * a)),
                    },
                );
            }
            strip.clear();
            depth.clear();
        };
        for i in 0..n {
            let salt = f.salt[i];
            let wet = if salt < 0.01 * sc || !s.exposed[i] { 0.0 } else { (s.water.h[i] / (2.5 * sc)).min(1.0) * (salt / (0.08 * sc)).min(1.0) };
            let p = v2(s.rect.x + (i as f32 + 0.5) * CELL, top_at(s, i) + 0.8 * sc);
            if wet > 0.03 && s.hf.h[i] > 0.5 * sc && !hidden(p) {
                strip.push(p);
                depth.push(wet);
            } else {
                flush(c, &mut strip, &mut depth);
            }
        }
        flush(c, &mut strip, &mut depth);
        // Speckles: crystals and a little grit.
        for i in 0..n {
            let salt = f.salt[i];
            if salt < 0.015 * sc || !s.exposed[i] || budget == 0 {
                continue;
            }
            let count = ((salt / (0.1 * sc)).ceil() as usize).min(3);
            let vis = (salt / (0.05 * sc)).min(1.0);
            for k in 0..count {
                let h = hash32((f.surface as u32) ^ (i as u32).wrapping_mul(7919) ^ (k as u32).wrapping_mul(104_729));
                let x = s.rect.x + (i as f32 + hash_f(h)) * CELL;
                let lx = x - s.rect.x;
                let y = s.rect.y - s.hf.height_at(lx) - s.ice.height_at(lx) + (0.8 + 3.5 * hash_f(h >> 9)) * sc;
                let p = v2(x, y);
                if !view.contains(p) || hidden(p) {
                    continue;
                }
                budget = budget.saturating_sub(1);
                if h % 4 == 0 {
                    c.fill_ellipse(p, 0.7 * sc, 0.6 * sc, &solid(Color::hex(0x7d7468), 0.7 * vis * a));
                } else {
                    let he = atlas::half_extent((0.55 + 0.5 * hash_f(h >> 17)) * sc);
                    sprites.push(Sprite { dst: Rect::new(p.x - he, p.y - he, he * 2.0, he * 2.0), src: atlas::src_rect(sprite::DOT_SMALL), alpha: 0.9 * vis * a, rot: 0.0, tint: Color::WHITE });
                }
            }
        }
    }
}

#[inline]
fn top_at(s: &Surface, i: usize) -> f32 {
    s.rect.y - s.hf.h[i] - s.ice.h[i]
}

/// Flames of a fire burning on the snow, `env` 0..1 its strength.
fn fire(c: &mut dyn Canvas, at: Vec2, r: f32, env: f32, t: f32, seed: u32, a: f32) {
    if env <= 0.01 {
        return;
    }
    let glow = r * 1.9;
    c.fill_ellipse(
        at,
        glow,
        glow * 0.55,
        &Paint::Radial { center: at, radius: v2(glow, glow * 0.55), stops: Stops::two(Color::rgba(1.0, 0.55, 0.15, 0.45 * env * a), Color::rgba(1.0, 0.4, 0.1, 0.0)) },
    );
    let tones = [Color::hex(0xe8473f), Color::hex(0xff8a2a), Color::hex(0xffd35a), Color::hex(0xfff4c2)];
    let ph = (seed % 1000) as f32 * 0.37;
    for k in 0..5 {
        let off = (k as f32 - 2.0) * r * 0.32;
        let fl = (t * 11.0 + k as f32 * 1.7 + ph).sin() * 0.5 + (t * 17.3 + k as f32 * 2.9).sin() * 0.25;
        let h = r * (1.35 - 0.2 * (k as f32 - 2.0).abs()) * (0.85 + 0.25 * fl) * env;
        let wd = r * 0.46;
        let sway = (t * 6.0 + k as f32 + ph).sin() * r * 0.12;
        for (layer, col) in tones.iter().enumerate() {
            let sh = 1.0 - layer as f32 * 0.24;
            let (hh, ww) = (h * sh, wd * (1.0 - layer as f32 * 0.22));
            let base = at + v2(off, 1.0);
            let pts = [
                base + v2(-ww * 0.5, 0.0),
                base + v2(-ww * 0.55, -hh * 0.35),
                base + v2(-ww * 0.2 + sway * 0.5, -hh * 0.7),
                base + v2(sway, -hh),
                base + v2(ww * 0.3 + sway * 0.5, -hh * 0.62),
                base + v2(ww * 0.55, -hh * 0.3),
                base + v2(ww * 0.5, 0.0),
            ];
            let mut p = Path::new();
            p.polygon(&pts);
            c.fill_path(&p, &solid(*col, (0.92 - layer as f32 * 0.05) * a));
        }
    }
}

/// The white-hot pop of a blaster with a cartoon star burst.
fn flash(c: &mut dyn Canvas, at: Vec2, r: f32, k: f32, a: f32) {
    let fade = 1.0 - k;
    let rr = r * (0.45 + 0.75 * k);
    c.fill_ellipse(
        at,
        rr * 1.4,
        rr * 1.1,
        &Paint::Radial {
            center: at,
            radius: v2(rr * 1.4, rr * 1.1),
            stops: Stops::three(Color::rgba(1.0, 1.0, 0.95, 0.9 * fade * a), 0.4, Color::rgba(0.85, 0.93, 1.0, 0.5 * fade * a), Color::rgba(0.8, 0.9, 1.0, 0.0)),
        },
    );
    let mut star = Path::new();
    let spikes = 10;
    let mut pts = Vec::with_capacity(spikes * 2);
    for i in 0..spikes * 2 {
        let ang = i as f32 / (spikes * 2) as f32 * std::f32::consts::TAU + 0.2;
        let rad = if i % 2 == 0 { rr } else { rr * 0.48 };
        pts.push(at + v2(ang.cos() * rad, ang.sin() * rad * 0.8));
    }
    star.polygon(&pts);
    c.fill_path(&star, &solid(Color::hex(0xfffbe8), 0.95 * fade * a));
    c.fill_ellipse(at, rr * 0.4, rr * 0.34, &solid(Color::hex(0xfff3b0), fade * a));
}

/// Cartoon mini bomb, nose along +x: navy teardrop with a snowflake decal,
/// a yellow band, red fins and a little arming vane on the nose.
fn blaster(c: &mut dyn Canvas, age: f32, a: f32) {
    let navy = Color::hex(0x2b3a67);
    let red = Color::hex(0xe0463c);
    for sy in [-1.0f32, 1.0] {
        facet(c, &[v2(-6.0, 2.5 * sy), v2(-13.5, 7.5 * sy), v2(-14.5, 6.0 * sy), v2(-11.5, 0.8 * sy)], if sy < 0.0 { red.lighten(0.12) } else { red.darken(0.1) }, a);
    }
    c.line(v2(-8.0, 0.0), v2(-15.0, 0.0), 1.6, &solid(red.darken(0.2), a));
    let up = [v2(10.0, 0.0), v2(8.0, -4.0), v2(4.0, -6.2), v2(-1.5, -6.0), v2(-6.5, -3.6), v2(-9.5, -1.4), v2(-9.5, 0.0)];
    let down: Vec<Vec2> = up.iter().rev().map(|p| v2(p.x, -p.y)).collect();
    facet(c, &up.iter().copied().chain([v2(-9.5, 0.0), v2(10.0, 0.0)]).collect::<Vec<_>>(), navy.lighten(0.18), a);
    facet(c, &down.iter().copied().chain([v2(10.0, 0.0)]).collect::<Vec<_>>(), navy.darken(0.12), a);
    facet(c, &[v2(-2.5, -5.9), v2(-0.5, -6.2), v2(-0.5, 6.2), v2(-2.5, 5.9)], Color::hex(0xf5b82e), a);
    // Snowflake decal.
    let ctr = v2(4.0, -0.3);
    for k in 0..3 {
        let ang = k as f32 * std::f32::consts::PI / 3.0;
        let d = v2(ang.cos(), ang.sin()) * 2.4;
        c.line(ctr - d, ctr + d, 0.7, &solid(Color::WHITE, 0.9 * a));
    }
    c.fill_ellipse(v2(6.5, -3.2), 1.4, 0.8, &solid(Color::WHITE, 0.35 * a));
    // Arming vane.
    let s = (age * 40.0).sin() * 3.5;
    c.line(v2(10.0, 0.0), v2(12.0, 0.0), 1.0, &solid(Color::hex(0x8a90a0), a));
    c.line(v2(12.0, -s), v2(12.0, s), 1.3, &solid(Color::hex(0xc7ccd6), a));
}

/// A ball of fire with a flickering flame tail (nose along +x).
fn fireball(c: &mut dyn Canvas, age: f32, seed: u32, a: f32) {
    let fl = (age * 31.0 + seed as f32).sin() * 2.0;
    let tones = [(Color::hex(0xe8473f), 1.0), (Color::hex(0xff8a2a), 0.78), (Color::hex(0xffd35a), 0.55)];
    for (col, k) in tones {
        let pts = [
            v2(7.0 * k, 0.0),
            v2(5.0 * k, -5.5 * k),
            v2(-2.0 * k, -6.5 * k),
            v2(-14.0 * k - fl, -2.5 * k),
            v2(-22.0 * k - fl * 1.5, 0.0),
            v2(-14.0 * k - fl, 2.5 * k),
            v2(-2.0 * k, 6.5 * k),
            v2(5.0 * k, 5.5 * k),
        ];
        let mut p = Path::new();
        p.polygon(&pts);
        c.fill_path(&p, &solid(col, 0.95 * a));
    }
    c.fill_ellipse(v2(2.5, 0.0), 3.4, 3.0, &solid(Color::hex(0xfff6d0), a));
    c.fill_ellipse(v2(0.0, 0.0), 16.0, 16.0, &Paint::Radial { center: Vec2::ZERO, radius: v2(16.0, 16.0), stops: Stops::two(Color::rgba(1.0, 0.6, 0.2, 0.3 * a), Color::rgba(1.0, 0.5, 0.1, 0.0)) });
}

/// A small burlap sack of salt with a tied neck and a crystal label.
fn salt_sack(c: &mut dyn Canvas, a: f32) {
    let burlap = Color::hex(0xd8c49a);
    facet(c, &[v2(-6.5, -4.5), v2(0.0, -6.0), v2(0.5, 7.0), v2(-7.0, 6.5)], burlap.lighten(0.08), a);
    facet(c, &[v2(0.0, -6.0), v2(6.5, -4.8), v2(7.2, 6.2), v2(0.5, 7.0)], burlap.darken(0.1), a);
    facet(c, &[v2(-2.0, -6.0), v2(2.0, -6.2), v2(3.2, -9.5), v2(-3.0, -9.5)], burlap.darken(0.05), a);
    c.line(v2(-2.6, -6.6), v2(2.6, -6.8), 1.3, &solid(Color::hex(0xb5382f), a));
    facet(c, &[v2(-5.5, -0.5), v2(6.0, -1.0), v2(6.2, 3.4), v2(-5.8, 3.8)], Color::hex(0x3d8fd6), a);
    facet(c, &[v2(-1.2, 0.0), v2(1.4, -0.2), v2(1.5, 2.6), v2(-1.1, 2.8)], Color::WHITE, a);
}

/// The plane: fuselage in three flat tones, cowling, spinning propeller,
/// canopy with a goggled pilot and a fluttering scarf, near wing, tail,
/// fixed landing gear, bomb-bay doors, nav lights, beacon and strobe.
fn plane(c: &mut dyn Canvas, p: &Plane, t: f32, a: f32) {
    let l = livery(p.livery);
    let edge = l.body.darken(0.35);
    c.save();
    c.translate(p.pos);
    c.rotate(p.pitch * p.dir);
    c.scale(p.scale * p.dir * PLANE_SIZE, p.scale * PLANE_SIZE);
    // Horizontal stabiliser (far side peeks out) and tail fin.
    facet(c, &[v2(-40.0, -4.0), v2(-57.0, -5.0), v2(-59.0, -2.0), v2(-44.0, -1.0)], l.wing.darken(0.2), a);
    facet(c, &[v2(-37.0, -7.0), v2(-47.0, -27.0), v2(-56.0, -27.5), v2(-55.0, -6.0)], l.body, a);
    facet(c, &[v2(-47.0, -27.0), v2(-56.0, -27.5), v2(-55.6, -20.0), v2(-50.5, -19.0)], l.body.lighten(0.15), a);
    facet(c, &[v2(-44.5, -21.0), v2(-55.5, -21.5), v2(-55.4, -18.0), v2(-43.0, -17.5)], l.stripe, a);
    flake_mark(c, v2(-50.5, -12.0), 3.0, a);
    // Landing gear.
    c.line(v2(6.0, 8.0), v2(10.0, 19.0), 2.2, &solid(Color::hex(0x3b3e48), a));
    c.line(v2(-2.0, 8.0), v2(9.0, 19.0), 1.6, &solid(Color::hex(0x2c2f3a), a));
    c.fill_ellipse(v2(10.0, 20.0), 4.6, 4.6, &solid(Color::hex(0x1b1e2b), a));
    c.fill_ellipse(v2(10.0, 20.0), 2.0, 2.0, &solid(Color::hex(0xc7ccd6), a));
    c.line(v2(-48.0, 0.0), v2(-50.0, 4.0), 1.4, &solid(Color::hex(0x3b3e48), a));
    c.fill_ellipse(v2(-50.0, 4.5), 1.8, 1.8, &solid(Color::hex(0x1b1e2b), a));
    // Bomb-bay doors swing open under the belly.
    let open = p.bay * 1.15;
    for (hx, sgn) in [(-12.0f32, 1.0f32), (2.0, -1.0)] {
        let d = v2((open * sgn).cos() * 6.0 * sgn, open.sin() * 6.0);
        c.line(v2(hx, 8.6), v2(hx, 8.6) + d, 1.6, &solid(l.body.darken(0.3), a));
    }
    if p.bay > 0.05 {
        c.fill_rect(Rect::new(-11.0, 7.4, 12.0, 2.0 * p.bay), &solid(Color::hex(0x1b1e2b), a));
    }
    // Fuselage: light top, livery stripe, darker belly.
    let top = [v2(40.0, -9.0), v2(24.0, -13.0), v2(2.0, -14.0), v2(-20.0, -11.0), v2(-42.0, -7.0), v2(-55.0, -6.5)];
    let l1 = [v2(40.0, -5.0), v2(24.0, -7.0), v2(2.0, -7.5), v2(-20.0, -6.0), v2(-42.0, -4.0), v2(-55.0, -4.2)];
    let l2 = [v2(40.0, 1.0), v2(24.0, 2.5), v2(2.0, 3.0), v2(-20.0, 2.2), v2(-42.0, -0.5), v2(-55.0, -2.0)];
    let bot = [v2(-55.0, -1.0), v2(-40.0, 2.0), v2(-18.0, 8.0), v2(6.0, 9.5), v2(28.0, 7.5), v2(40.0, 4.0)];
    let band = |a0: &[Vec2], b0: &[Vec2]| -> Vec<Vec2> { a0.iter().copied().chain(b0.iter().rev().copied()).collect() };
    facet(c, &band(&top, &l1), l.body.lighten(0.16), a);
    facet(c, &band(&l1, &l2), l.stripe, a);
    let belly: Vec<Vec2> = l2.iter().copied().chain(bot.iter().copied()).collect();
    facet(c, &belly, l.body.darken(0.14), a);
    let mut outline = Path::new();
    let all: Vec<Vec2> = top.iter().copied().chain(bot.iter().copied()).collect();
    outline.polygon(&all);
    c.stroke_path(&outline, 1.0, &solid(edge, 0.85 * a));
    // A little snow on the back.
    let mut cap = Path::new();
    cap.move_to(v2(-6.0, -13.0));
    cap.quad_to(v2(-12.0, -16.0), v2(-18.0, -12.8));
    cap.quad_to(v2(-24.0, -14.5), v2(-30.0, -10.2));
    cap.line_to(v2(-6.0, -12.0));
    cap.close();
    c.fill_path(&cap, &solid(Color::WHITE, 0.92 * a));
    // Canopy with the pilot.
    let canopy = [v2(23.0, -12.6), v2(15.0, -21.0), v2(1.0, -22.0), v2(-5.0, -13.6)];
    let mut cp = Path::new();
    cp.polygon(&canopy);
    c.fill_path(&cp, &Paint::Linear { start: v2(0.0, -22.0), end: v2(0.0, -12.0), stops: Stops::two(Color::hex(0xd6efff).mul_alpha(a), Color::hex(0x6aa3d8).mul_alpha(a)) });
    pilot(c, v2(7.0, -16.5), t, a);
    c.stroke_path(&cp, 1.2, &solid(Color::hex(0x2c2f3a), a));
    c.line(v2(9.0, -21.6), v2(10.0, -13.2), 1.0, &solid(Color::hex(0x2c2f3a), 0.8 * a));
    c.line(v2(14.0, -20.0), v2(3.0, -14.0), 1.6, &solid(Color::WHITE, 0.4 * a));
    // Near wing, slightly towards the viewer.
    facet(c, &[v2(19.0, 1.0), v2(-11.0, 1.0), v2(-19.0, 14.0), v2(5.0, 15.5)], l.wing, a);
    facet(c, &[v2(-11.0, 1.0), v2(-19.0, 14.0), v2(-15.5, 14.5), v2(-6.0, 1.5)], l.wing.darken(0.16), a);
    facet(c, &[v2(-14.0, 11.0), v2(4.0, 12.5), v2(5.0, 15.5), v2(-19.0, 14.0)], l.body, a);
    // Wing-tip nav light: red on the left wing, green on the right.
    let nav = if p.dir > 0.0 { Color::hex(0xff4b4b) } else { Color::hex(0x4bff8a) };
    light(c, v2(4.0, 14.5), nav, 0.9, 7.0, a);
    // Cowling and spinner.
    facet(c, &[v2(40.0, -9.0), v2(45.5, -7.0), v2(47.5, -1.5), v2(45.5, 4.0), v2(40.0, 4.0)], Color::hex(0x4a4e5a), a);
    facet(c, &[v2(40.0, -9.0), v2(45.5, -7.0), v2(46.2, -4.5), v2(40.0, -5.5)], Color::hex(0x6b7180), a);
    for k in 0..3 {
        let x = 41.0 + k as f32 * 1.8;
        c.line(v2(x, -3.0), v2(x, 1.5), 0.6, &solid(Color::hex(0x23242b), 0.8 * a));
    }
    facet(c, &[v2(47.5, -5.0), v2(54.5, -1.5), v2(47.5, 2.0)], l.stripe, a);
    // Propeller: a motion-blur disc and two blades seen edge-on.
    let hub = v2(49.5, -1.5);
    c.fill_ellipse(hub, 2.6, 20.0, &Paint::Radial { center: hub, radius: v2(2.6, 20.0), stops: Stops::two(Color::rgba(0.9, 0.92, 0.98, 0.32 * a), Color::rgba(0.9, 0.92, 0.98, 0.05 * a)) });
    for ang in [p.prop, p.prop + std::f32::consts::FRAC_PI_2] {
        let tip = ang.sin() * 19.0;
        c.line(hub, hub + v2(0.0, tip), 2.6, &solid(Color::hex(0x6b4528), 0.8 * a));
        c.line(hub, hub - v2(0.0, tip), 2.6, &solid(Color::hex(0x6b4528), 0.8 * a));
        for end in [tip, -tip] {
            if end.abs() > 14.0 {
                c.line(hub + v2(0.0, end * 0.82), hub + v2(0.0, end), 2.8, &solid(Color::hex(0xf5b82e), 0.85 * a));
            }
        }
    }
    // Red beacon on the back, white strobe on the fin.
    let beacon = ((t * 6.5 + p.seed as f32 * 0.1).sin() * 0.5 + 0.5).powf(3.0);
    light(c, v2(-9.0, -14.8), Color::hex(0xff3b3b), beacon, 9.0, a);
    let ph = (t * 0.9 + (p.seed % 97) as f32 * 0.01).fract();
    let strobe = if ph < 0.05 || (0.12..0.17).contains(&ph) { 1.0 } else { 0.0 };
    light(c, v2(-56.0, -27.0), Color::WHITE, strobe, 12.0, a);
    c.restore();
}

/// Goggled pilot with a leather cap and a scarf fluttering in the wind.
fn pilot(c: &mut dyn Canvas, p: Vec2, t: f32, a: f32) {
    let mut scarf = Path::new();
    let w1 = (t * 13.0).sin() * 1.5;
    let w2 = (t * 13.0 + 1.3).sin() * 2.0;
    scarf.move_to(p + v2(-1.0, 3.6));
    scarf.quad_to(p + v2(-8.0, 2.5 + w1), p + v2(-15.0, 1.0 + w2));
    scarf.line_to(p + v2(-14.0, 3.6 + w2));
    scarf.quad_to(p + v2(-8.0, 5.2 + w1), p + v2(-1.0, 5.4));
    scarf.close();
    c.fill_path(&scarf, &solid(Color::hex(0xe0463c), a));
    c.fill_ellipse(p + v2(0.0, 4.6), 4.6, 2.6, &solid(Color::hex(0x6b4528), a));
    c.fill_ellipse(p, 4.2, 4.4, &solid(Color::hex(0xf2c7a5), a));
    let mut cap = Path::new();
    cap.move_to(p + v2(-4.4, 0.6));
    cap.cubic_to(p + v2(-4.6, -6.0), p + v2(4.4, -6.2), p + v2(4.4, -0.2));
    cap.close();
    c.fill_path(&cap, &solid(Color::hex(0x7a4a1c), a));
    c.line(p + v2(-4.2, -0.8), p + v2(4.0, -1.2), 1.0, &solid(Color::hex(0x3b2a1a), a));
    c.fill_ellipse(p + v2(2.6, -1.0), 1.7, 1.5, &solid(Color::hex(0x9ad3f5), a));
    c.stroke_ellipse(p + v2(2.6, -1.0), 1.7, 1.5, 0.6, &solid(Color::hex(0x3b3e48), a));
    c.fill_ellipse(p + v2(3.4, 1.8), 0.9, 0.6, &solid(Color::hex(0xd88c7a), a));
}

/// A small light with a soft glow (`on` 0..1).
fn light(c: &mut dyn Canvas, p: Vec2, col: Color, on: f32, glow: f32, a: f32) {
    if on > 0.02 {
        c.fill_ellipse(p, glow, glow, &Paint::Radial { center: p, radius: v2(glow, glow), stops: Stops::two(col.mul_alpha(0.55 * on * a), col.mul_alpha(0.0)) });
    }
    c.fill_ellipse(p, 1.6, 1.6, &solid(col.lerp(Color::WHITE, 0.35 * on).darken(0.35 * (1.0 - on)), a));
}

/// Six-armed snowflake emblem.
fn flake_mark(c: &mut dyn Canvas, at: Vec2, r: f32, a: f32) {
    for k in 0..3 {
        let ang = k as f32 * std::f32::consts::PI / 3.0 + std::f32::consts::FRAC_PI_2;
        let d = v2(ang.cos(), ang.sin()) * r;
        c.line(at - d, at + d, 0.9, &solid(Color::WHITE, 0.95 * a));
    }
}
