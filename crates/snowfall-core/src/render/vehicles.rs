//! Vector drawing of the snow-clearing vehicles.
//!
//! Vehicles are drawn in a local frame: ground contact at the origin,
//! facing +x, one unit = one DIP at scale 1. Mirroring for left-facing
//! vehicles and scaling are applied by the caller's transform.

use crate::canvas::{Canvas, Paint, Path, Stops};
use crate::math::{hash_f, v2, Color, Rect, Vec2};
use crate::render::snowman::{decoration, hat, star_path};
use crate::snowman::Hat;
use crate::vehicles::{VState, Vehicle, VehicleKind};

fn solid(c: Color, a: f32) -> Paint {
    Paint::Solid(c.mul_alpha(a))
}

fn body_paint(col: Color, top: f32, bottom: f32, a: f32) -> Paint {
    Paint::Linear { start: v2(0.0, top), end: v2(0.0, bottom), stops: Stops::three(col.lighten(0.28).mul_alpha(a), 0.35, col.mul_alpha(a), col.darken(0.28).mul_alpha(a)) }
}

fn wheel(c: &mut dyn Canvas, p: Vec2, r: f32, angle: f32, a: f32) {
    c.fill_ellipse(
        p,
        r,
        r,
        &Paint::Radial { center: p + v2(-r * 0.2, -r * 0.25), radius: v2(r * 1.2, r * 1.2), stops: Stops::two(Color::hex(0x3b3e48).mul_alpha(a), Color::hex(0x121318).mul_alpha(a)) },
    );
    for k in 0..10 {
        let ang = angle + k as f32 * std::f32::consts::TAU / 10.0;
        let d = v2(ang.cos(), ang.sin());
        c.line(p + d * (r * 0.78), p + d * (r * 0.98), r * 0.18, &solid(Color::hex(0x4a4e5a), a));
    }
    let hub = r * 0.52;
    c.fill_ellipse(
        p,
        hub,
        hub,
        &Paint::Radial { center: p + v2(-hub * 0.3, -hub * 0.35), radius: v2(hub * 1.3, hub * 1.3), stops: Stops::two(Color::hex(0xe4e8f0).mul_alpha(a), Color::hex(0x8a90a0).mul_alpha(a)) },
    );
    for k in 0..5 {
        let ang = angle + k as f32 * std::f32::consts::TAU / 5.0;
        let d = v2(ang.cos(), ang.sin());
        c.line(p + d * (hub * 0.25), p + d * (hub * 0.85), r * 0.1, &solid(Color::hex(0x6b7180), a));
    }
    c.fill_ellipse(p, hub * 0.28, hub * 0.28, &solid(Color::hex(0x3b3e48), a));
    // Snow stuck on the tyre top.
    let mut s = Path::new();
    s.move_to(p + v2(-r * 0.7, -r * 0.72));
    s.quad_to(p + v2(0.0, -r * 1.12), p + v2(r * 0.7, -r * 0.72));
    c.stroke_path(&s, r * 0.16, &solid(Color::WHITE, 0.75 * a));
}

fn glass(c: &mut dyn Canvas, r: Rect, rad: f32, a: f32) {
    c.fill_round_rect(
        r,
        rad,
        &Paint::Linear {
            start: v2(0.0, r.y),
            end: v2(0.0, r.bottom()),
            stops: Stops::three(Color::hex(0xd6efff).mul_alpha(a), 0.4, Color::hex(0x8cc1ec).mul_alpha(a), Color::hex(0x4a78b0).mul_alpha(a)),
        },
    );
    c.save();
    c.clip_rect(r);
    c.line(v2(r.x + r.w * 0.15, r.bottom()), v2(r.x + r.w * 0.55, r.y), r.w * 0.16, &solid(Color::WHITE, 0.28 * a));
    c.line(v2(r.x + r.w * 0.5, r.bottom()), v2(r.x + r.w * 0.8, r.y), r.w * 0.06, &solid(Color::WHITE, 0.22 * a));
    c.restore();
}

fn driver(c: &mut dyn Canvas, p: Vec2, a: f32) {
    c.fill_ellipse(p + v2(0.0, 6.0), 6.0, 4.0, &solid(Color::hex(0x2f5f9e), a));
    c.fill_ellipse(p, 4.6, 4.8, &solid(Color::hex(0xf2c7a5), a));
    let mut cap = Path::new();
    cap.move_to(p + v2(-4.8, -0.5));
    cap.cubic_to(p + v2(-5.0, -7.5), p + v2(5.0, -7.5), p + v2(4.8, -0.5));
    cap.close();
    c.fill_path(&cap, &solid(Color::hex(0xd93a3a), a));
    c.fill_ellipse(p + v2(0.0, -6.8), 1.8, 1.8, &solid(Color::WHITE, a));
    c.fill_ellipse(p + v2(2.2, -0.2), 0.8, 0.9, &solid(Color::hex(0x23242b), a));
}

fn beacon(c: &mut dyn Canvas, p: Vec2, time: f32, a: f32) {
    let pulse = ((time * 7.5).sin() * 0.5 + 0.5).powf(2.0);
    c.fill_ellipse(p, 26.0, 26.0, &Paint::Radial { center: p, radius: v2(26.0, 26.0), stops: Stops::two(Color::rgba(1.0, 0.66, 0.15, 0.42 * pulse * a), Color::rgba(1.0, 0.6, 0.1, 0.0)) });
    c.fill_rect(Rect::new(p.x - 4.5, p.y + 1.0, 9.0, 3.0), &solid(Color::hex(0x2c2f3a), a));
    let mut dome = Path::new();
    dome.move_to(p + v2(-4.0, 1.5));
    dome.cubic_to(p + v2(-4.0, -5.5), p + v2(4.0, -5.5), p + v2(4.0, 1.5));
    dome.close();
    c.fill_path(&dome, &Paint::Radial { center: p + v2(-1.0, -2.0), radius: v2(6.0, 6.0), stops: Stops::two(Color::rgba(1.0, 0.95, 0.7, a), Color::rgba(1.0, 0.55 + 0.25 * pulse, 0.1, a)) });
}

/// A headlight and its beam; `high` 0..1 flashes the high beam.
fn headlight(c: &mut dyn Canvas, p: Vec2, a: f32, high: f32) {
    let reach = 72.0 + 58.0 * high;
    let spread = 1.0 + 0.35 * high;
    let mut cone = Path::new();
    cone.polygon(&[p + v2(0.0, -3.0), p + v2(reach - 2.0, -14.0 * spread), p + v2(reach + 4.0, 16.0 * spread), p + v2(0.0, 3.0)]);
    c.fill_path(&cone, &Paint::Linear { start: p, end: p + v2(reach, 0.0), stops: Stops::two(Color::rgba(1.0, 0.95, 0.75, (0.22 + 0.3 * high) * a), Color::rgba(1.0, 0.95, 0.75, 0.0)) });
    if high > 0.0 {
        let r = 9.0 + 7.0 * high;
        c.fill_ellipse(p, r, r, &Paint::Radial { center: p, radius: v2(r, r), stops: Stops::two(Color::rgba(1.0, 0.98, 0.85, 0.7 * high * a), Color::rgba(1.0, 0.95, 0.75, 0.0)) });
    }
    c.fill_ellipse(p, 3.6, 3.2, &Paint::Radial { center: p, radius: v2(4.0, 4.0), stops: Stops::two(Color::rgba(1.0, 1.0, 0.92, a), Color::rgba(1.0, 0.85, 0.5, a)) });
}

/// Amber turn indicator lamp, lit with `on` 0..1.
fn indicator(c: &mut dyn Canvas, p: Vec2, on: f32, a: f32) {
    if on > 0.0 {
        c.fill_ellipse(p, 11.0, 11.0, &Paint::Radial { center: p, radius: v2(11.0, 11.0), stops: Stops::two(Color::rgba(1.0, 0.62, 0.1, 0.65 * on * a), Color::rgba(1.0, 0.55, 0.05, 0.0)) });
    }
    let lamp = Color::hex(0x8a4a10).lerp(Color::hex(0xffc04a), on);
    c.fill_round_rect(Rect::new(p.x - 2.2, p.y - 1.8, 4.4, 3.6), 1.4, &solid(lamp, a));
}

fn snow_cap(c: &mut dyn Canvas, x: f32, y: f32, w: f32, a: f32) {
    let mut p = Path::new();
    p.move_to(v2(x, y + 1.0));
    p.quad_to(v2(x + w * 0.1, y - 3.5), v2(x + w * 0.35, y - 3.0));
    p.quad_to(v2(x + w * 0.6, y - 4.5), v2(x + w * 0.8, y - 2.5));
    p.quad_to(v2(x + w, y - 2.0), v2(x + w, y + 1.0));
    p.close();
    c.fill_path(&p, &Paint::Linear { start: v2(0.0, y - 4.0), end: v2(0.0, y + 1.0), stops: Stops::two(Color::WHITE.mul_alpha(a), Color::hex(0xd6e2fa).mul_alpha(a)) });
}

fn blade(c: &mut dyn Canvas, x0: f32, w: f32, top: f32, frame: Color, load: f32, a: f32) {
    let x1 = x0 + w;
    let mut p = Path::new();
    p.move_to(v2(x0, top));
    p.quad_to(v2(x0 + w * 0.6, top - 3.0), v2(x1, top + 4.0));
    p.quad_to(v2(x1 - w * 0.55, -top * 0.45), v2(x1 - 1.0, -1.0));
    p.line_to(v2(x0, 0.5));
    p.close();
    c.fill_path(
        &p,
        &Paint::Linear { start: v2(x0, 0.0), end: v2(x1, 0.0), stops: Stops::three(Color::hex(0x6c7383).mul_alpha(a), 0.5, Color::hex(0xc7ccd6).mul_alpha(a), Color::hex(0x8d94a4).mul_alpha(a)) },
    );
    c.stroke_path(&p, 1.6, &solid(frame.darken(0.25), a));
    // Hazard stripes along the top lip.
    for k in 0..4 {
        let t = k as f32 / 4.0;
        let q = v2(x0 + w * t + 1.0, top + 1.0 + t * 3.0);
        let col = if k % 2 == 0 { Color::hex(0xf5b82e) } else { Color::hex(0x1b1e2b) };
        c.line(q, q + v2(w * 0.22, 1.0), 3.0, &solid(col, a));
    }
    if load > 0.02 {
        // Snow packed against the blade.
        let h = (-top) * (0.3 + 0.6 * load);
        let mut s = Path::new();
        s.move_to(v2(x1 - 2.0, 0.0));
        s.quad_to(v2(x1 + 4.0, -h * 0.9), v2(x1 - w * 0.25, -h));
        s.quad_to(v2(x1 - w * 0.4, -h * 0.4), v2(x1 - w * 0.45, 0.0));
        s.close();
        c.fill_path(&s, &Paint::Linear { start: v2(0.0, -h), end: v2(0.0, 0.0), stops: Stops::two(Color::WHITE.mul_alpha(a), Color::hex(0xc6d4f2).mul_alpha(a)) });
    }
}

fn exhaust(c: &mut dyn Canvas, x: f32, y: f32, h: f32, a: f32) {
    c.fill_rect(Rect::new(x, y - h, 4.0, h), &Paint::Linear { start: v2(x, 0.0), end: v2(x + 4.0, 0.0), stops: Stops::two(Color::hex(0x8a90a0).mul_alpha(a), Color::hex(0x3b3e48).mul_alpha(a)) });
    c.fill_rect(Rect::new(x - 1.0, y - h - 2.0, 6.0, 2.5), &solid(Color::hex(0x2c2f3a), a));
}

fn parachute(c: &mut dyn Canvas, top: f32, open: f32, time: f32, a: f32) {
    let k = open.clamp(0.0, 1.0);
    let cy = top - 52.0 * k;
    let rx = 40.0 * k;
    let ry = 26.0 * k;
    if rx < 2.0 {
        return;
    }
    for sx in [-1.0f32, -0.35, 0.35, 1.0] {
        c.line(v2(sx * rx * 0.95, cy + 2.0), v2(sx * 10.0, top + 2.0), 0.8, &solid(Color::hex(0x5a5f70), 0.9 * a));
    }
    let flutter = (time * 6.0).sin() * 1.5 * k;
    let panels = 6;
    for i in 0..panels {
        let a0 = std::f32::consts::PI + i as f32 / panels as f32 * std::f32::consts::PI;
        let a1 = std::f32::consts::PI + (i + 1) as f32 / panels as f32 * std::f32::consts::PI;
        let mut p = Path::new();
        p.move_to(v2(0.0, cy + 4.0));
        p.line_to(v2(a0.cos() * rx, cy + a0.sin() * ry));
        let mid = (a0 + a1) * 0.5;
        p.quad_to(v2(mid.cos() * rx * 1.08, cy + mid.sin() * ry * 1.08 + flutter), v2(a1.cos() * rx, cy + a1.sin() * ry));
        p.close();
        let col = if i % 2 == 0 { Color::hex(0xe8473f) } else { Color::hex(0xfbf7f0) };
        c.fill_path(&p, &Paint::Linear { start: v2(0.0, cy - ry), end: v2(0.0, cy + 4.0), stops: Stops::two(col.lighten(0.1).mul_alpha(a), col.darken(0.18).mul_alpha(a)) });
    }
    // Scalloped hem.
    let mut hem = Path::new();
    hem.move_to(v2(-rx, cy));
    for i in 0..panels {
        let x0 = -rx + (i as f32 + 0.5) * 2.0 * rx / panels as f32;
        let x1 = -rx + (i as f32 + 1.0) * 2.0 * rx / panels as f32;
        hem.quad_to(v2(x0, cy + 6.0 * k), v2(x1, cy));
    }
    c.stroke_path(&hem, 1.2, &solid(Color::hex(0xb8322c), 0.8 * a));
}

fn string_lights(c: &mut dyn Canvas, pts: &[Vec2], time: f32, seed: u32, a: f32) {
    if pts.len() < 2 {
        return;
    }
    let mut wire = Path::new();
    wire.move_to(pts[0]);
    for w in pts.windows(2) {
        let mid = (w[0] + w[1]) * 0.5 + v2(0.0, 2.5);
        wire.quad_to(mid, w[1]);
    }
    c.stroke_path(&wire, 0.7, &solid(Color::hex(0x2b3a2b), a));
    let cols = [0xff5a5a, 0xffd166, 0x5ee3a1, 0x6cc4ff, 0xff8ad8];
    let mut i = 0u32;
    for w in pts.windows(2) {
        for t in [0.25f32, 0.75] {
            let q = w[0].lerp(w[1], t) + v2(0.0, 2.0 * (1.0 - (t * 2.0 - 1.0).powi(2)));
            let on = ((time * 3.0 + hash_f(seed ^ i) * std::f32::consts::TAU).sin() * 0.5 + 0.5).max(0.2);
            let col = Color::hex(cols[(i as usize) % cols.len()]);
            c.fill_ellipse(q, 5.0, 5.0, &Paint::Radial { center: q, radius: v2(5.0, 5.0), stops: Stops::two(col.with_alpha(0.55 * on * a), col.with_alpha(0.0)) });
            c.fill_ellipse(q + v2(0.0, 1.2), 1.4, 1.9, &solid(col.lighten(0.35 * on), a));
            i += 1;
        }
    }
}

/// Draw a vehicle in world space.
pub fn vehicle(c: &mut dyn Canvas, v: &Vehicle, time: f32, alpha: f32) {
    let a = alpha;
    c.save();
    // Driving into or out of a monitor edge: the part beyond it is hidden.
    if let Some(r) = v.tour.clip {
        c.clip_rect(r);
    }
    c.translate(v2(v.x, v.y + v.bob));
    c.rotate(v.tilt * v.dir);
    c.scale(v.scale * v.dir, v.scale);
    let w = v.wheel;
    let reversing = v.state == VState::Reversing;
    // Crossing to another monitor: indicators blink, the high beam flashes twice.
    let flash = (v.tour.flash * 2.5).min(1.0);
    let blink = if flash > 0.0 && (time * 3.2).fract() < 0.55 { flash } else { 0.0 };
    let ph = (time * 1.4).fract();
    let high = if flash > 0.0 && (ph < 0.1 || (0.2..0.3).contains(&ph)) { flash } else { 0.0 };
    match v.kind {
        VehicleKind::Plow | VehicleKind::Christmas | VehicleKind::Random => {
            let xmas = v.kind == VehicleKind::Christmas;
            let col = v.color;
            wheel(c, v2(-22.0, -11.0), 11.0, w, a);
            wheel(c, v2(20.0, -11.0), 11.0, w, a);
            c.fill_round_rect(Rect::new(-38.0, -20.0, 72.0, 8.0), 3.0, &solid(Color::hex(0x3b3e48), a));
            exhaust(c, -33.0, -37.0, 14.0, a);
            c.fill_round_rect(Rect::new(-39.0, -38.0, 36.0, 22.0), 4.0, &body_paint(col, -38.0, -16.0, a));
            c.fill_round_rect(Rect::new(-6.0, -52.0, 34.0, 37.0), 6.0, &body_paint(col, -52.0, -15.0, a));
            glass(c, Rect::new(0.0, -48.0, 23.0, 17.0), 3.0, a);
            c.save();
            c.clip_rect(Rect::new(0.0, -48.0, 23.0, 17.0));
            driver(c, v2(11.0, -36.0), a);
            c.restore();
            let trim = if xmas { Color::hex(0x1f7a4d) } else { Color::hex(0x23242b) };
            c.fill_rect(Rect::new(-39.0, -23.0, 67.0, 3.2), &solid(trim, a));
            c.line(v2(22.0, -22.0), v2(41.0, -17.0), 4.0, &solid(Color::hex(0x5a606f), a));
            c.line(v2(22.0, -14.0), v2(41.0, -8.0), 3.0, &solid(Color::hex(0x5a606f), a));
            headlight(c, v2(28.0, -27.0), a, high);
            blade(c, 40.0, 17.0, -32.0, col, v.load_fill(), a);
            snow_cap(c, -6.0, -52.0, 34.0, a);
            snow_cap(c, -39.0, -38.0, 34.0, a);
            if xmas {
                c.save();
                c.translate(v2(11.0, -53.0));
                hat(c, Hat::Santa, Color::hex(0xd93a3a), 9.0, time, a);
                c.restore();
                string_lights(c, &[v2(-38.0, -39.0), v2(-20.0, -39.0), v2(-5.0, -40.0), v2(10.0, -53.0), v2(27.0, -52.0)], time, v.id, a);
                // Wreath on the blade.
                c.stroke_ellipse(v2(48.0, -17.0), 6.0, 6.0, 3.2, &solid(Color::hex(0x1f7a4d), a));
                c.fill_ellipse(v2(48.0, -11.5), 2.2, 1.6, &solid(Color::hex(0xd93a3a), a));
                for k in 0..5 {
                    let ang = k as f32 * 1.256;
                    c.fill_ellipse(v2(48.0 + ang.cos() * 6.0, -17.0 + ang.sin() * 6.0), 1.0, 1.0, &solid(Color::hex(0xff5a5a), a));
                }
                c.save();
                c.translate(v2(-27.0, -45.0));
                decoration(c, crate::bodies::DecorKind::Gift, 6.0, Color::hex(0x2e8b6e), time, 3, a);
                c.restore();
                c.save();
                c.translate(v2(-14.0, -44.0));
                decoration(c, crate::bodies::DecorKind::Gift, 5.0, Color::hex(0x5a5fd6), time, 5, a);
                c.restore();
            } else {
                beacon(c, v2(11.0, -55.0), time, a);
            }
        }
        VehicleKind::Bulldozer => {
            let col = Color::hex(0xf5b82e);
            c.fill_round_rect(Rect::new(-42.0, -19.0, 78.0, 19.0), 9.5, &solid(Color::hex(0x24262d), a));
            let off = (w * 9.0).rem_euclid(8.0);
            let mut x = -38.0 + off;
            while x < 32.0 {
                c.fill_rect(Rect::new(x, -21.0, 3.5, 3.0), &solid(Color::hex(0x3b3e48), a));
                c.fill_rect(Rect::new(x - off * 2.0 + 4.0, -1.0, 3.5, 2.5), &solid(Color::hex(0x3b3e48), a));
                x += 8.0;
            }
            for k in 0..4 {
                wheel(c, v2(-30.0 + k as f32 * 19.0, -9.5), 6.5, w * 1.6, a);
            }
            c.fill_round_rect(Rect::new(-38.0, -40.0, 62.0, 22.0), 4.0, &body_paint(col, -40.0, -18.0, a));
            for k in 0..4 {
                c.line(v2(-4.0 + k as f32 * 6.0, -37.0), v2(-4.0 + k as f32 * 6.0, -25.0), 1.6, &solid(col.darken(0.4), a));
            }
            c.fill_round_rect(Rect::new(-34.0, -66.0, 30.0, 28.0), 4.0, &body_paint(col, -66.0, -38.0, a));
            glass(c, Rect::new(-30.0, -62.0, 22.0, 16.0), 2.5, a);
            c.save();
            c.clip_rect(Rect::new(-30.0, -62.0, 22.0, 16.0));
            driver(c, v2(-18.0, -51.0), a);
            c.restore();
            for x in [-34.0f32, -6.0] {
                c.line(v2(x, -66.0), v2(x, -40.0), 2.5, &solid(Color::hex(0x23242b), a));
            }
            c.line(v2(-35.0, -67.0), v2(-3.0, -67.0), 2.5, &solid(Color::hex(0x23242b), a));
            exhaust(c, 12.0, -40.0, 18.0, a);
            c.line(v2(8.0, -28.0), v2(46.0, -20.0), 6.0, &solid(col.darken(0.15), a));
            c.line(v2(14.0, -16.0), v2(46.0, -10.0), 4.0, &solid(Color::hex(0x5a606f), a));
            headlight(c, v2(24.0, -34.0), a, high);
            blade(c, 44.0, 20.0, -42.0, col, v.load_fill(), a);
            beacon(c, v2(-19.0, -69.0), time, a);
            snow_cap(c, -34.0, -66.0, 30.0, a);
        }
        VehicleKind::Snowblower => {
            let col = Color::hex(0xe2462f);
            wheel(c, v2(-18.0, -12.0), 12.0, w, a);
            wheel(c, v2(14.0, -8.0), 8.0, w * 1.5, a);
            c.fill_round_rect(Rect::new(-31.0, -34.0, 50.0, 24.0), 7.0, &body_paint(col, -34.0, -10.0, a));
            c.fill_round_rect(Rect::new(-29.0, -46.0, 15.0, 12.0), 3.0, &solid(Color::hex(0x2c2f3a), a));
            driver(c, v2(-21.0, -54.0), a);
            c.line(v2(-6.0, -34.0), v2(0.0, -48.0), 2.5, &solid(Color::hex(0x3b3e48), a));
            c.line(v2(-5.0, -49.0), v2(5.0, -47.0), 2.8, &solid(Color::hex(0x23242b), a));
            // Intake housing with spinning auger.
            let housing = Rect::new(20.0, -30.0, 28.0, 29.0);
            c.fill_round_rect(housing, 6.0, &body_paint(col, -30.0, 0.0, a));
            let mouth = Rect::new(30.0, -26.0, 18.0, 23.0);
            c.fill_round_rect(mouth, 5.0, &solid(Color::hex(0x1b1d24), a));
            c.save();
            c.clip_rect(mouth);
            for k in 0..5 {
                let ph = w * 2.5 + k as f32 * 1.25;
                let y = -26.0 + ((ph.sin() * 0.5 + 0.5) * 23.0);
                c.line(v2(31.0, y), v2(48.0, y - 6.0), 2.2, &solid(Color::hex(0xc7ccd6), a));
            }
            c.restore();
            // Chute.
            let mut ch = Path::new();
            ch.move_to(v2(28.0, -30.0));
            ch.line_to(v2(28.0, -56.0));
            ch.quad_to(v2(28.0, -66.0), v2(16.0, -66.0));
            c.stroke_path(&ch, 7.0, &solid(col.darken(0.1), a));
            c.stroke_path(&ch, 3.0, &solid(col.lighten(0.25), a));
            c.fill_round_rect(Rect::new(9.0, -71.0, 12.0, 6.0), 2.0, &solid(col.darken(0.2), a));
            headlight(c, v2(19.0, -28.0), a, high);
            snow_cap(c, 20.0, -30.0, 28.0, a);
        }
        VehicleKind::Truck => {
            let cab = Color::hex(0x2f6fd1);
            for x in [-38.0f32, -13.0, 34.0] {
                wheel(c, v2(x, -13.0), 13.0, w, a);
            }
            c.fill_round_rect(Rect::new(-54.0, -22.0, 104.0, 9.0), 3.0, &solid(Color::hex(0x3b3e48), a));
            // Dump bed with the real collected snow.
            let bed = Rect::new(-54.0, -48.0, 58.0, 26.0);
            let fill = v.load_fill();
            if fill > 0.01 {
                let h = 4.0 + fill * 20.0;
                let mut s = Path::new();
                s.move_to(v2(bed.x + 2.0, bed.y + 2.0));
                for k in 0..=6 {
                    let t = k as f32 / 6.0;
                    let bump = (t * 9.0 + hash_f(v.id) * 6.0).sin() * 2.0;
                    s.line_to(v2(bed.x + 2.0 + t * (bed.w - 4.0), bed.y - h * (1.0 - (t * 2.0 - 1.0).powi(2) * 0.5) + bump));
                }
                s.line_to(v2(bed.right() - 2.0, bed.y + 2.0));
                s.close();
                c.fill_path(&s, &Paint::Linear { start: v2(0.0, bed.y - h), end: v2(0.0, bed.y + 2.0), stops: Stops::two(Color::WHITE.mul_alpha(a), Color::hex(0xcbd8f4).mul_alpha(a)) });
            }
            c.fill_round_rect(bed, 3.0, &body_paint(Color::hex(0xf08a24), -48.0, -22.0, a));
            for k in 0..5 {
                let x = bed.x + 6.0 + k as f32 * 11.0;
                c.line(v2(x, bed.y + 3.0), v2(x, bed.bottom() - 3.0), 2.0, &solid(Color::hex(0xb35f12), a));
            }
            c.fill_round_rect(Rect::new(6.0, -62.0, 42.0, 46.0), 7.0, &body_paint(cab, -62.0, -16.0, a));
            glass(c, Rect::new(20.0, -58.0, 24.0, 19.0), 3.0, a);
            c.save();
            c.clip_rect(Rect::new(20.0, -58.0, 24.0, 19.0));
            driver(c, v2(30.0, -46.0), a);
            c.restore();
            for k in 0..4 {
                let x = 44.0 + k as f32 * 1.6;
                c.line(v2(x, -36.0), v2(x, -22.0), 1.0, &solid(Color::hex(0xc7ccd6), a));
            }
            headlight(c, v2(47.0, -30.0), a, high);
            c.line(v2(44.0, -19.0), v2(56.0, -14.0), 4.0, &solid(Color::hex(0x5a606f), a));
            blade(c, 54.0, 18.0, -34.0, Color::hex(0xf08a24), 0.0, a);
            beacon(c, v2(16.0, -65.0), time, a);
            beacon(c, v2(38.0, -65.0), time + 0.4, a);
            snow_cap(c, 6.0, -62.0, 42.0, a);
        }
        VehicleKind::Robot => {
            c.fill_round_rect(Rect::new(-22.0, -13.0, 44.0, 13.0), 6.5, &solid(Color::hex(0x2a2c33), a));
            wheel(c, v2(-12.0, -6.5), 5.5, w * 2.0, a);
            wheel(c, v2(12.0, -6.5), 5.5, w * 2.0, a);
            // Nozzle.
            let mut nz = Path::new();
            nz.move_to(v2(16.0, -24.0));
            nz.quad_to(v2(30.0, -22.0), v2(31.0, -6.0));
            c.stroke_path(&nz, 6.0, &solid(Color::hex(0x8a90a0), a));
            c.fill_round_rect(Rect::new(26.0, -7.0, 10.0, 6.0), 2.0, &solid(Color::hex(0x5a606f), a));
            let body = Rect::new(-20.0, -50.0, 40.0, 38.0);
            c.fill_round_rect(
                body,
                15.0,
                &Paint::Linear {
                    start: v2(-20.0, -50.0),
                    end: v2(20.0, -12.0),
                    stops: Stops::three(Color::WHITE.mul_alpha(a), 0.5, Color::hex(0xe6f0ff).mul_alpha(a), Color::hex(0xb8cdee).mul_alpha(a)),
                },
            );
            let screen = Rect::new(-14.0, -45.0, 28.0, 16.0);
            c.fill_round_rect(screen, 6.0, &solid(Color::hex(0x12203a), a));
            let blink = ((time * 0.7 + hash_f(v.id) * 3.0).fract() > 0.95) as i32 as f32;
            let eye_h = 6.0 * (1.0 - blink * 0.85);
            let happy = v.load_fill() > 0.5;
            for x in [-6.0f32, 6.0] {
                let e = Rect::new(x - 2.6, -37.0 - eye_h * 0.5, 5.2, eye_h);
                c.fill_ellipse(
                    e.center(),
                    7.0,
                    7.0,
                    &Paint::Radial { center: e.center(), radius: v2(7.0, 7.0), stops: Stops::two(Color::rgba(0.3, 0.95, 1.0, 0.35 * a), Color::rgba(0.3, 0.95, 1.0, 0.0)) },
                );
                if happy {
                    let mut arc = Path::new();
                    arc.move_to(v2(x - 3.0, -35.5));
                    arc.quad_to(v2(x, -41.0), v2(x + 3.0, -35.5));
                    c.stroke_path(&arc, 1.8, &solid(Color::hex(0x7af3ff), a));
                } else {
                    c.fill_round_rect(e, 2.5, &solid(Color::hex(0x7af3ff), a));
                }
            }
            // Belly gauge shows collected snow.
            let gauge = Rect::new(-10.0, -25.0, 20.0, 8.0);
            c.fill_round_rect(gauge, 4.0, &solid(Color::hex(0x1b2a45), a));
            let f = v.load_fill();
            if f > 0.0 {
                c.fill_round_rect(Rect::new(gauge.x + 1.5, gauge.y + 1.5, (gauge.w - 3.0) * f, gauge.h - 3.0), 3.0, &solid(Color::WHITE, a));
            }
            c.line(v2(0.0, -50.0), v2(0.0, -59.0), 1.6, &solid(Color::hex(0x8a90a0), a));
            let on = ((time * 4.0).sin() > 0.0) as i32 as f32;
            let tip = if on > 0.5 { Color::hex(0xff5a5a) } else { Color::hex(0x5ee3a1) };
            c.fill_ellipse(v2(0.0, -61.0), 6.0, 6.0, &Paint::Radial { center: v2(0.0, -61.0), radius: v2(6.0, 6.0), stops: Stops::two(tip.with_alpha(0.5 * a), tip.with_alpha(0.0)) });
            c.fill_ellipse(v2(0.0, -61.0), 2.4, 2.4, &solid(tip, a));
            snow_cap(c, -12.0, -50.0, 24.0, a);
        }
    }
    if flash > 0.0 {
        let (front, rear) = match v.kind {
            VehicleKind::Plow | VehicleKind::Christmas | VehicleKind::Random => (v2(26.5, -34.0), v2(-37.5, -31.0)),
            VehicleKind::Bulldozer => (v2(21.5, -37.0), v2(-36.5, -36.0)),
            VehicleKind::Snowblower => (v2(15.5, -31.0), v2(-29.5, -28.0)),
            VehicleKind::Truck => (v2(46.0, -40.0), v2(-52.5, -26.0)),
            VehicleKind::Robot => (v2(17.5, -31.0), v2(-17.5, -31.0)),
        };
        indicator(c, front, blink, a);
        indicator(c, rear, blink, a);
    }
    if reversing {
        // Little reverse light.
        let blink = ((time * 4.0).sin() > 0.0) as i32 as f32;
        c.fill_ellipse(
            v2(-40.0, -26.0),
            6.0 * blink,
            6.0 * blink,
            &Paint::Radial { center: v2(-40.0, -26.0), radius: v2(6.0, 6.0), stops: Stops::two(Color::rgba(1.0, 1.0, 1.0, 0.7 * a), Color::rgba(1.0, 1.0, 1.0, 0.0)) },
        );
    }
    if v.state == VState::Blocked {
        // Honk!
        let t = (v.t * 2.0).fract();
        for k in 0..3 {
            let r = 6.0 + t * 14.0 + k as f32 * 4.0;
            let mut arc = Path::new();
            let ang0: f32 = -0.6;
            let ang1: f32 = 0.6;
            let ctr = v2(30.0, -40.0);
            arc.move_to(ctr + v2(ang0.cos() * r, ang0.sin() * r));
            arc.quad_to(ctr + v2(r * 1.15, 0.0), ctr + v2(ang1.cos() * r, ang1.sin() * r));
            c.stroke_path(&arc, 1.4, &solid(Color::hex(0xffd166), (1.0 - t) * 0.9 * a));
        }
    }
    if v.chute > 0.0 {
        parachute(c, -v.kind.dims().1, v.chute, time, a);
    }
    c.restore();
    let _ = star_path;
}
