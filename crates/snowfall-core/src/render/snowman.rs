//! Vector drawing of snowballs, snowmen and decorations.

use crate::bodies::{BallLook, DecorKind};
use crate::canvas::{Canvas, Paint, Path, Stops};
use crate::math::{hash_f, v2, Color, Vec2};
use crate::snowman::{Arms, Expression, Eyes, Glasses, Hat, Nose, Snowman, SnowmanDesign};

const COAL: u32 = 0x23242b;

fn coal() -> Color {
    Color::hex(COAL)
}

/// A shaded snow sphere.
pub fn ball(c: &mut dyn Canvas, p: Vec2, r: f32, tint: Color, seed: u32, alpha: f32) {
    packed_ball(c, p, r, tint, seed, 0.0, 0.0, alpha);
}

/// Packed snow with what was rolled into it: slush greys it, wet snow is
/// a touch cooler and clearer.
fn snow_color(tint: Color, look: BallLook) -> Color {
    tint.lerp(Color::rgba(0.63, 0.65, 0.67, tint.a), look.grey * 0.75).lerp(Color::rgba(0.9, 0.95, 1.0, tint.a), look.wet * 0.25 * (1.0 - look.grey))
}

/// The outline of a hand-packed ball: round, with a few gentle lumps
/// (`rough` = their size relative to the radius) that turn with `rot`.
fn lumpy_outline(p: Vec2, r: f32, seed: u32, rot: f32, rough: f32) -> Path {
    const K: usize = 22;
    let ph = |k: u32| hash_f(seed.wrapping_mul(0x9e37_79b1).wrapping_add(k)) * std::f32::consts::TAU;
    let (p2, p3, p5) = (ph(1), ph(2), ph(3));
    let mut pts = [Vec2::ZERO; K];
    for (i, q) in pts.iter_mut().enumerate() {
        let a = i as f32 / K as f32 * std::f32::consts::TAU;
        let bump = 0.4 * (2.0 * a + p2).sin() + 0.7 * (3.0 * a + p3).sin() + 0.35 * (5.0 * a + p5).sin() + 0.5 * (hash_f(seed ^ (i as u32 * 977)) - 0.5);
        let a = a + rot;
        *q = p + v2(a.cos(), a.sin()) * (r * (1.0 + rough * bump));
    }
    let mut path = Path::new();
    path.move_to((pts[K - 1] + pts[0]) * 0.5);
    for i in 0..K {
        let next = pts[(i + 1) % K];
        path.quad_to(pts[i], (pts[i] + next) * 0.5);
    }
    path.close();
    path
}

/// A shaded ball of packed snow. `rot` turns its texture (rolling) and
/// `rough` makes the silhouette hand-packed and lumpy (0 = a sphere).
#[allow(clippy::too_many_arguments)]
fn packed_ball(c: &mut dyn Canvas, p: Vec2, r: f32, tint: Color, seed: u32, rot: f32, rough: f32, alpha: f32) {
    let light = tint.lighten(0.6);
    let shadow = Color::rgba(tint.r * 0.70, tint.g * 0.78, tint.b * 0.95, 1.0);
    let paint =
        Paint::Radial { center: p + v2(-0.38 * r, -0.44 * r), radius: v2(r * 1.55, r * 1.55), stops: Stops::list(&[(0.0, light), (0.42, tint), (0.82, tint.lerp(shadow, 0.6)), (1.0, shadow)]) }
            .mul_alpha(alpha);
    // Cool ambient occlusion towards the bottom.
    let ao = Paint::Linear { start: v2(p.x, p.y + r * 0.1), end: v2(p.x, p.y + r), stops: Stops::two(Color::rgba(0.45, 0.55, 0.85, 0.0), Color::rgba(0.42, 0.5, 0.82, 0.22 * alpha)) };
    let rim = Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.22 * alpha));
    if rough > 0.0 {
        let outline = lumpy_outline(p, r, seed, rot, rough);
        c.fill_path(&outline, &paint);
        c.fill_path(&outline, &ao);
        c.stroke_path(&outline, 1.0, &rim);
    } else {
        c.fill_ellipse(p, r, r, &paint);
        c.fill_ellipse(p, r, r, &ao);
        c.stroke_ellipse(p, r - 0.5, r - 0.5, 1.0, &rim);
    }
    // Subtle packed-snow speckles (they turn with the ball).
    for k in 0..6u32 {
        let h1 = hash_f(seed.wrapping_add(k * 7919));
        let h2 = hash_f(seed.wrapping_add(k * 104_729 + 13));
        let a = h1 * std::f32::consts::TAU + rot;
        let rr = r * (0.25 + 0.6 * h2);
        let q = p + v2(a.cos() * rr, a.sin() * rr);
        c.fill_ellipse(q, r * 0.07, r * 0.045, &Paint::Solid(Color::rgba(0.55, 0.62, 0.82, 0.16 * alpha)));
    }
}

/// A rolling snowball. Its look comes with the drawing seed (see
/// [`BallLook`]): the spiral of layers it rolled up turns with `angle`,
/// dry powder leaves it crumbly, wet snow packs it smooth and glossy,
/// slush greys it, and resting on the ground its weight flattens it a
/// little at the contact patch.
pub fn snowball(c: &mut dyn Canvas, p: Vec2, r: f32, angle: f32, seed: u32, alpha: f32) {
    let look = BallLook::unpack(seed);
    let seed = seed & BallLook::SEED_MASK;
    let base = p + v2(0.0, r);
    c.save();
    if look.resting {
        let k = (0.035 + 0.02 * look.wet + 0.03 * look.grey).min(0.07);
        c.translate(base);
        c.scale(1.0 + k * 0.6, 1.0 - k);
        c.translate(-base);
    }
    packed_ball(c, p, r, snow_color(Color::WHITE, look), seed, angle, 0.01 + 0.014 * look.powder, alpha);
    roll_layers(c, p, r, angle, seed, look, alpha);
    // Seams between packed handfuls.
    for k in 0..4u32 {
        let a = angle + k as f32 * 1.571 + hash_f(seed ^ k) * 0.8;
        let rr = r * (0.45 + 0.25 * hash_f(seed.wrapping_mul(3) ^ k));
        let q = p + v2(a.cos() * rr, a.sin() * rr);
        let len = r * 0.28;
        let t = v2(-a.sin(), a.cos()) * len;
        c.line(q - t * 0.5, q + t * 0.5, (r * 0.06).max(1.0), &Paint::Solid(Color::rgba(0.6, 0.67, 0.86, 0.22 * alpha * (1.0 - 0.5 * look.wet))));
    }
    if look.wet > 0.2 {
        // Wet, packed snow has a soft sheen.
        let g = p + v2(-0.34 * r, -0.4 * r);
        let paint = Paint::Radial { center: g, radius: v2(r * 0.26, r * 0.16), stops: Stops::two(Color::rgba(1.0, 1.0, 1.0, 0.55 * look.wet * alpha), Color::rgba(1.0, 1.0, 1.0, 0.0)) };
        c.fill_ellipse(g, r * 0.26, r * 0.16, &paint);
    }
    if look.powder > 0.1 {
        powder_fuzz(c, p, r, angle, seed, look.powder, alpha);
    }
    if look.resting {
        // The pressed, flattened contact patch.
        let w = r * (0.4 + 0.15 * look.wet);
        let q = base - v2(0.0, r * 0.03);
        let paint = Paint::Radial { center: q, radius: v2(w, r * 0.06), stops: Stops::two(Color::rgba(0.32, 0.4, 0.66, 0.22 * alpha), Color::rgba(0.32, 0.4, 0.66, 0.0)) };
        c.fill_ellipse(q, w, r * 0.06, &paint);
    }
    c.restore();
}

/// The spiral of layers a rolled ball picks up (like a rolled-up rug),
/// turning as it rolls. Bigger balls have more turns; dry powder breaks
/// the layers up, wet snow and slush show crisp ones.
fn roll_layers(c: &mut dyn Canvas, p: Vec2, r: f32, angle: f32, seed: u32, look: BallLook, alpha: f32) {
    if r < 5.0 {
        return;
    }
    let turns = (0.7 + r / 14.0).min(3.6);
    let n = (turns * 30.0) as usize;
    let a0 = angle + hash_f(seed ^ 0x5bd1) * std::f32::consts::TAU;
    let width = (r * 0.03).clamp(0.7, 1.8);
    // Runs of the spiral between the breaks (dry powder breaks it up).
    let mut runs: Vec<Vec<Vec2>> = vec![Vec::new()];
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let th = a0 + t * turns * std::f32::consts::TAU;
        // Hand-rolled: the layers are not quite even.
        let wobble = 1.0 + 0.05 * ((t * 23.0 + hash_f(seed ^ 0x77) * 6.0).sin() + 0.6 * (hash_f(seed.wrapping_add(i as u32 / 6)) - 0.5));
        let q = p + v2(th.cos(), th.sin()) * (r * (0.16 + 0.72 * t) * wobble);
        if look.powder > 0.05 && hash_f(seed.wrapping_add((i / 4) as u32 * 7349)) < look.powder * 0.5 {
            if !runs.last().map(|r| r.is_empty()).unwrap_or(true) {
                runs.push(Vec::new());
            }
            continue;
        }
        if let Some(run) = runs.last_mut() {
            run.push(q);
        }
    }
    let mut shade = Path::new();
    let mut light = Path::new();
    let off = v2(-0.7, -0.7) * width;
    for run in runs.iter().filter(|r| r.len() >= 2) {
        shade.move_to(run[0]);
        shade.smooth_through(&run[1..]);
        light.move_to(run[0] + off);
        let lit: Vec<Vec2> = run[1..].iter().map(|q| *q + off).collect();
        light.smooth_through(&lit);
    }
    let a = (0.12 + 0.08 * look.wet + 0.08 * look.grey) * (1.0 - 0.4 * look.powder) * alpha;
    let col = Color::rgba(0.5, 0.58, 0.8, 1.0).lerp(Color::rgba(0.38, 0.39, 0.41, 1.0), look.grey);
    c.stroke_path(&light, width, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, a * 1.3)));
    c.stroke_path(&shade, width, &Paint::Solid(col.with_alpha(a)));
}

/// Loose powder clinging to the outside of a ball: a fuzz of crumbs
/// around the rim that turns with it.
fn powder_fuzz(c: &mut dyn Canvas, p: Vec2, r: f32, angle: f32, seed: u32, amount: f32, alpha: f32) {
    let n = (6.0 + 14.0 * amount) as u32;
    for k in 0..n {
        let a = angle + hash_f(seed ^ k.wrapping_mul(0x9e37_79b1)) * std::f32::consts::TAU;
        let q = p + v2(a.cos(), a.sin()) * (r * (0.88 + 0.1 * hash_f(seed.wrapping_add(k * 911))));
        let rr = r * (0.035 + 0.045 * hash_f(seed ^ (k * 31 + 7)));
        c.fill_ellipse(q + v2(0.0, rr * 0.35), rr, rr * 0.8, &Paint::Solid(Color::rgba(0.52, 0.6, 0.82, 0.25 * amount * alpha)));
        c.fill_ellipse(q, rr, rr * 0.85, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.9 * amount * alpha)));
    }
}

/// Crumbs of snow lying around a joint or the foot of a snowman: `x0..x1`
/// either side of the centre line at height `y`.
#[allow(clippy::too_many_arguments)]
fn crumbs(c: &mut dyn Canvas, y: f32, x0: f32, x1: f32, size: f32, n: u32, seed: u32, alpha: f32) {
    for k in 0..n {
        let side = if k % 2 == 0 { -1.0 } else { 1.0 };
        let x = side * (x0 + (x1 - x0) * hash_f(seed.wrapping_add(k * 613)));
        let rr = size * (0.6 + 0.6 * hash_f(seed ^ (k * 97 + 3)));
        let q = v2(x, y - rr * 0.6);
        c.fill_ellipse(q + v2(0.0, rr * 0.4), rr * 1.05, rr * 0.7, &Paint::Solid(Color::rgba(0.35, 0.42, 0.68, 0.22 * alpha)));
        c.fill_ellipse(
            q,
            rr,
            rr * 0.82,
            &Paint::Radial { center: q - v2(rr * 0.3, rr * 0.35), radius: v2(rr * 1.4, rr * 1.4), stops: Stops::two(Color::rgba(1.0, 1.0, 1.0, alpha), Color::rgba(0.8, 0.85, 0.96, alpha)) },
        );
    }
}

/// Fresh snow settled on the shoulders of a snowman: on top of each ball
/// beside the one stacked on it.
fn shoulder_snow(c: &mut dyn Canvas, centers: &[Vec2], parts: &[f32], amount: f32, seed: u32, alpha: f32) {
    for i in 0..parts.len().saturating_sub(1) {
        let (lc, lr, ur) = (centers[i], parts[i], parts[i + 1]);
        let (inner, outer) = (ur * 0.9, lr * 0.86);
        if outer - inner < lr * 0.08 {
            continue;
        }
        for side in [-1.0f32, 1.0] {
            let x = side * (inner + (outer - inner) * 0.45);
            let y = lc.y - (lr * lr - x * x).max(0.0).sqrt();
            let w = (outer - inner) * 0.55;
            let t = amount * lr * 0.13;
            c.save();
            c.translate(v2(lc.x + x, y + t * 0.15));
            c.rotate((x / lr).clamp(-1.0, 1.0).asin());
            snow_heap(c, Vec2::ZERO, w, t, seed ^ (i as u32 * 17 + (side > 0.0) as u32), alpha);
            c.restore();
        }
    }
}

/// Soft elliptical ground shadow.
pub fn ground_shadow(c: &mut dyn Canvas, p: Vec2, rx: f32, alpha: f32) {
    let paint = Paint::Radial { center: p, radius: v2(rx, rx * 0.24), stops: Stops::two(Color::rgba(0.1, 0.14, 0.32, 0.26 * alpha), Color::rgba(0.1, 0.14, 0.32, 0.0)) };
    c.fill_ellipse(p, rx, rx * 0.24, &paint);
}

/// Draw a complete snowman whose ground contact point is `ground`.
pub fn snowman(c: &mut dyn Canvas, ground: Vec2, sm: &Snowman, tilt: f32, alpha: f32) {
    let parts = &sm.parts;
    if parts.is_empty() {
        return;
    }
    let d = &sm.design;
    let centers = sm.part_centers();
    let n = parts.len();
    let r0 = parts[0];
    let body_i = if n >= 3 { 1 } else { 0 };
    let head_i = n - 1;

    c.save();
    c.translate(ground);
    if tilt.abs() < 0.05 {
        ground_shadow(c, v2(0.0, -1.0), r0 * 1.15, alpha);
    }
    c.rotate(tilt);
    // Set down with a crunch: a small squash that springs back.
    let t = sm.since_built;
    if (0.0..0.7).contains(&t) {
        let sy = 1.0 - 0.075 * (-t * 6.0).exp() * (t * 20.0).cos();
        c.scale(1.0 + (1.0 - sy) * 0.7, sy);
    }
    let look = BallLook::unpack(sm.seed);
    let tint = snow_color(d.snow_tint, look);
    let seed = sm.seed & BallLook::SEED_MASK;

    let bc = centers[body_i];
    let br = parts[body_i];
    if d.arms != Arms::None && n >= 2 {
        arms(c, bc, br, d, sm.wave_angle(), sm.time, alpha);
    }
    // Snow pushed up around its foot.
    crumbs(c, 0.0, r0 * 0.75, r0 * 1.08, r0 * 0.07, 5, seed ^ 0xf00d, alpha);
    for i in 0..n {
        let p = centers[i];
        // Hand-packed: never quite round.
        packed_ball(c, p, parts[i], tint, seed.wrapping_add(i as u32 * 31), 0.0, 0.02, alpha);
        if i + 1 < n {
            // Contact shadow of the ball above.
            let up = centers[i + 1];
            let ur = parts[i + 1];
            let sp = v2(up.x, up.y + ur * 0.9);
            c.save();
            let paint = Paint::Radial { center: sp, radius: v2(ur * 0.95, ur * 0.32), stops: Stops::two(Color::rgba(0.25, 0.3, 0.55, 0.2 * alpha), Color::rgba(0.25, 0.3, 0.55, 0.0)) };
            c.fill_ellipse(sp, ur * 0.95, ur * 0.32, &paint);
            c.restore();
        }
        if i > 0 {
            // Crumbs squeezed out of the joint below this ball.
            crumbs(c, p.y + parts[i] * 0.9, parts[i] * 0.55, parts[i] * 0.95, parts[i] * 0.075, 4, seed.wrapping_add(i as u32 * 131), alpha);
        }
    }
    if sm.snow_cap > 0.03 {
        shoulder_snow(c, &centers, parts, sm.snow_cap, seed, alpha);
    }
    // Buttons.
    if d.buttons > 0 && n >= 2 {
        let spacing = br * 0.3;
        let start = bc.y - br * 0.42;
        for k in 0..d.buttons as usize {
            let y = start + spacing * k as f32;
            let on = if y > bc.y + br * 0.7 && n >= 3 { centers[0] } else { bc };
            let x = on.x + ((k as f32) * 0.7).sin() * br * 0.03;
            coal_dot(c, v2(x, y), br * 0.085, alpha);
        }
    }
    let hc = centers[head_i];
    let hr = parts[head_i];
    if d.scarf && n >= 2 {
        scarf(c, hc, hr, d, sm.time, alpha);
    }
    face(c, hc, hr, d, sm.eye_closure(), sm.time, alpha);
    if d.glasses != Glasses::None {
        glasses(c, hc, hr, d.glasses, alpha);
    }
    if d.hat != Hat::None {
        c.save();
        c.translate(v2(hc.x, hc.y - hr * 0.78));
        c.rotate(-0.08);
        hat(c, d.hat, d.hat_color, hr, sm.time, alpha);
        if sm.snow_cap > 0.03 {
            hat_snow(c, d.hat, hr, sm.snow_cap, sm.seed, alpha);
        }
        c.restore();
    } else if sm.snow_cap > 0.03 {
        // Fresh snow on top of a bare head.
        let t = sm.snow_cap * hr * 0.22;
        snow_heap(c, v2(hc.x, hc.y - hr * 0.93), hr * 0.62, t, sm.seed, alpha);
    }
    c.restore();
}

/// A soft heap of fresh snow centred on `p` (its base), `w` half-width.
fn snow_heap(c: &mut dyn Canvas, p: Vec2, w: f32, t: f32, seed: u32, alpha: f32) {
    if t < 0.4 {
        return;
    }
    let mut path = Path::new();
    path.move_to(p + v2(-w, t * 0.25));
    let k = 5;
    for i in 0..=k {
        let f = i as f32 / k as f32;
        let x = -w + f * 2.0 * w;
        let bump = 1.0 - (f * 2.0 - 1.0).powi(2);
        let wobble = 0.85 + 0.3 * hash_f(seed ^ (i as u32 * 7919));
        let y = -t * bump * wobble;
        if i == 0 {
            path.line_to(p + v2(x, y));
        } else {
            let px = -w + (f - 0.5 / k as f32) * 2.0 * w;
            path.quad_to(p + v2(px, y - t * 0.15), p + v2(x, y));
        }
    }
    path.line_to(p + v2(w, t * 0.25));
    path.close();
    c.fill_path(&path, &Paint::Linear { start: v2(0.0, p.y - t), end: v2(0.0, p.y + t * 0.25), stops: Stops::two(Color::rgba(1.0, 1.0, 1.0, alpha), Color::rgba(0.82, 0.87, 0.98, alpha)) });
}

fn hat_snow(c: &mut dyn Canvas, h: Hat, hr: f32, amount: f32, seed: u32, alpha: f32) {
    let t = amount * hr * 0.24;
    match h {
        Hat::TopHat => {
            snow_heap(c, v2(0.0, -hr * 1.05), hr * 0.6, t, seed, alpha);
            snow_heap(c, v2(-hr * 0.85, 0.0), hr * 0.2, t * 0.45, seed ^ 3, alpha);
            snow_heap(c, v2(hr * 0.85, 0.0), hr * 0.2, t * 0.45, seed ^ 5, alpha);
        }
        Hat::Santa => snow_heap(c, v2(-hr * 0.25, -hr * 0.88), hr * 0.45, t * 0.8, seed, alpha),
        Hat::Beanie => snow_heap(c, v2(-hr * 0.1, -hr * 0.66), hr * 0.62, t * 0.8, seed, alpha),
        Hat::None => {}
    }
}

fn coal_dot(c: &mut dyn Canvas, p: Vec2, r: f32, alpha: f32) {
    c.fill_ellipse(
        p,
        r,
        r * 0.92,
        &Paint::Radial { center: p + v2(-r * 0.3, -r * 0.35), radius: v2(r * 1.4, r * 1.4), stops: Stops::two(Color::hex(0x5c6070).with_alpha(alpha), Color::hex(0x15161c).with_alpha(alpha)) },
    );
    c.fill_ellipse(p + v2(-r * 0.32, -r * 0.35), r * 0.25, r * 0.2, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.55 * alpha)));
}

fn arms(c: &mut dyn Canvas, bc: Vec2, br: f32, d: &SnowmanDesign, wave: f32, time: f32, alpha: f32) {
    let stick = Color::hex(0x6b4426).with_alpha(alpha);
    let stick_l = Color::hex(0x8d5d36).with_alpha(alpha);
    for side in [-1.0f32, 1.0] {
        let root = bc + v2(side * br * 0.7, -br * 0.18);
        let mut ang: f32 = if side < 0.0 { std::f32::consts::PI + 0.42 } else { -0.42 };
        if side > 0.0 {
            ang += wave;
        } else {
            ang += (time * 0.9).sin() * 0.03;
        }
        let len = br * 1.25;
        let dir = v2(ang.cos(), ang.sin());
        let tip = root + dir * len;
        let w = (br * 0.075).max(1.6);
        c.line(root, tip, w, &Paint::Solid(stick));
        c.line(root + dir * (len * 0.1), tip - dir * (len * 0.1), w * 0.45, &Paint::Solid(stick_l));
        // Twigs.
        for (f, a, l) in [(0.55f32, 0.6f32, 0.28f32), (0.75, -0.55, 0.2)] {
            let base = root + dir * (len * f);
            let tw = dir.rotated(-(a * side.signum())) * (len * l);
            c.line(base, base + tw, w * 0.65, &Paint::Solid(stick));
        }
        if d.arms == Arms::Mittens {
            let m = d.mitten_color.with_alpha(alpha);
            let mp = tip + dir * (br * 0.08);
            c.fill_ellipse(mp, br * 0.2, br * 0.17, &Paint::Radial { center: mp + v2(-br * 0.06, -br * 0.06), radius: v2(br * 0.3, br * 0.3), stops: Stops::two(m.lighten(0.3), m.darken(0.15)) });
            let thumb = mp + dir.rotated(-1.2 * side) * (br * 0.16);
            c.fill_ellipse(thumb, br * 0.075, br * 0.09, &Paint::Solid(m.darken(0.05)));
            let cuff = tip - dir * (br * 0.08);
            c.line(cuff + dir.perp() * (br * 0.13), cuff - dir.perp() * (br * 0.13), br * 0.08, &Paint::Solid(Color::hex(0xf4f1ea).with_alpha(alpha)));
        } else {
            for a in [-0.45f32, 0.0, 0.45] {
                let f = dir.rotated(a) * (len * 0.12);
                c.line(tip, tip + f, w * 0.5, &Paint::Solid(stick));
            }
        }
    }
}

fn scarf(c: &mut dyn Canvas, hc: Vec2, hr: f32, d: &SnowmanDesign, time: f32, alpha: f32) {
    let col = d.scarf_color.with_alpha(alpha);
    let stripe = d.scarf_stripe.with_alpha(alpha * 0.95);
    let y = hc.y + hr * 0.86;
    let hb = hr * 0.36;
    let lx = hc.x - hr * 0.98;
    let rx = hc.x + hr * 0.98;
    // Tail first (behind the band's knot).
    let sway = (time * 2.1).sin() * 0.12 + (time * 3.7).sin() * 0.05;
    let root = v2(hc.x + hr * 0.42, y + hb * 0.2);
    let tail_len = hr * 1.25;
    let dir = v2(0.18 + sway, 1.0).normalized();
    let side = dir.perp();
    let tw = hr * 0.18;
    let tip = root + dir * tail_len;
    let mut p = Path::new();
    p.move_to(root - side * tw);
    p.quad_to(root + dir * (tail_len * 0.5) - side * (tw * 1.1) + v2(sway * hr * 0.4, 0.0), tip - side * tw);
    p.line_to(tip + side * tw);
    p.quad_to(root + dir * (tail_len * 0.5) + side * (tw * 1.1) + v2(sway * hr * 0.4, 0.0), root + side * tw);
    p.close();
    c.fill_path(&p, &Paint::Linear { start: root, end: tip, stops: Stops::two(col.darken(0.12), col) });
    for f in [0.45f32, 0.7] {
        let q = root + dir * (tail_len * f);
        c.line(q - side * (tw * 1.05), q + side * (tw * 1.05), hr * 0.07, &Paint::Solid(stripe));
    }
    for k in 0..4 {
        let fx = -1.0 + k as f32 * 0.66;
        let a = tip + side * (tw * fx * 0.9);
        c.line(a, a + dir * (hr * 0.14) + side * (sway * hr * 0.1), hr * 0.035, &Paint::Solid(col.darken(0.05)));
    }
    // Band around the neck (slight smile curve).
    let mut b = Path::new();
    b.move_to(v2(lx, y - hb * 0.5));
    b.quad_to(v2(hc.x, y - hb * 0.5 + hr * 0.14), v2(rx, y - hb * 0.5));
    b.quad_to(v2(rx + hr * 0.06, y), v2(rx, y + hb * 0.5));
    b.quad_to(v2(hc.x, y + hb * 0.5 + hr * 0.16), v2(lx, y + hb * 0.5));
    b.quad_to(v2(lx - hr * 0.06, y), v2(lx, y - hb * 0.5));
    b.close();
    c.fill_path(&b, &Paint::Linear { start: v2(hc.x, y - hb), end: v2(hc.x, y + hb), stops: Stops::two(col.lighten(0.18), col.darken(0.1)) });
    for k in [-0.55f32, 0.05, 0.6] {
        let x = hc.x + k * hr;
        let yy = y + hr * 0.07 * (1.0 - k * k);
        c.line(v2(x - hr * 0.05, yy - hb * 0.45), v2(x + hr * 0.05, yy + hb * 0.45), hr * 0.07, &Paint::Solid(stripe));
    }
    // Knot.
    c.fill_ellipse(root + v2(0.0, -hb * 0.1), tw * 1.05, hb * 0.55, &Paint::Solid(col.darken(0.06)));
}

fn face(c: &mut dyn Canvas, hc: Vec2, hr: f32, d: &SnowmanDesign, closure: f32, time: f32, alpha: f32) {
    let er = hr * 0.11;
    let left = hc + v2(-hr * 0.33, -hr * 0.16);
    let right = hc + v2(hr * 0.33, -hr * 0.16);
    let ink = Paint::Solid(coal().with_alpha(alpha));
    if d.cheeks {
        for p in [hc + v2(-hr * 0.55, hr * 0.2), hc + v2(hr * 0.55, hr * 0.2)] {
            c.fill_ellipse(
                p,
                hr * 0.2,
                hr * 0.13,
                &Paint::Radial { center: p, radius: v2(hr * 0.2, hr * 0.13), stops: Stops::two(Color::rgba(1.0, 0.5, 0.58, 0.42 * alpha), Color::rgba(1.0, 0.5, 0.58, 0.0)) },
            );
        }
    }
    let wink = d.expression == Expression::Wink;
    for (i, p) in [left, right].into_iter().enumerate() {
        let closed = closure > 0.55 || (wink && i == 0);
        if closed {
            let mut a = Path::new();
            a.move_to(p + v2(-er * 1.1, 0.0));
            a.quad_to(p + v2(0.0, er * 0.9), p + v2(er * 1.1, 0.0));
            c.stroke_path(&a, (er * 0.45).max(1.0), &ink);
            continue;
        }
        let squash = 1.0 - closure.min(0.55);
        match d.eyes {
            Eyes::Coal => coal_dot(c, p, er * 1.05, alpha),
            Eyes::Buttons => {
                c.fill_ellipse(p, er * 1.2, er * 1.2 * squash, &Paint::Solid(Color::hex(0x2a2d3a).with_alpha(alpha)));
                c.stroke_ellipse(p, er * 0.85, er * 0.85 * squash, er * 0.22, &Paint::Solid(Color::hex(0x555b70).with_alpha(alpha)));
                for dx in [-0.3f32, 0.3] {
                    c.fill_ellipse(p + v2(er * dx, 0.0), er * 0.16, er * 0.16, &Paint::Solid(Color::hex(0x9aa0b5).with_alpha(alpha)));
                }
            }
            Eyes::Sleepy => {
                let mut a = Path::new();
                a.move_to(p + v2(-er * 1.15, -er * 0.1));
                a.quad_to(p + v2(0.0, er * 1.3), p + v2(er * 1.15, -er * 0.1));
                a.close();
                c.fill_path(&a, &ink);
                c.line(p + v2(-er * 1.3, -er * 0.15), p + v2(er * 1.3, -er * 0.15), er * 0.35, &ink);
            }
            Eyes::Sparkly => {
                c.fill_ellipse(
                    p,
                    er * 1.35,
                    er * 1.5 * squash,
                    &Paint::Radial { center: p + v2(0.0, er * 0.5), radius: v2(er * 1.6, er * 1.6), stops: Stops::two(Color::hex(0x3a3f66).with_alpha(alpha), Color::hex(0x12131a).with_alpha(alpha)) },
                );
                let tw = 0.75 + 0.25 * (time * 3.0).sin();
                c.fill_ellipse(p + v2(-er * 0.45, -er * 0.55), er * 0.42 * tw, er * 0.42 * tw, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.95 * alpha)));
                c.fill_ellipse(p + v2(er * 0.45, er * 0.45), er * 0.2, er * 0.2, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.8 * alpha)));
            }
        }
    }
    if d.expression == Expression::Grumpy {
        c.line(left + v2(-er * 1.4, -er * 2.2), left + v2(er * 1.2, -er * 1.4), er * 0.5, &ink);
        c.line(right + v2(er * 1.4, -er * 2.2), right + v2(-er * 1.2, -er * 1.4), er * 0.5, &ink);
    }
    // Mouth.
    let my = hc.y + hr * 0.38;
    match d.expression {
        Expression::Happy | Expression::Wink => {
            for k in -2..=2 {
                let t = k as f32;
                let p = v2(hc.x + t * hr * 0.17, my - t * t * hr * 0.035);
                coal_dot(c, p, hr * 0.052, alpha);
            }
        }
        Expression::Grin => {
            let w = hr * 0.36;
            let mut m = Path::new();
            m.move_to(v2(hc.x - w, my - hr * 0.08));
            m.quad_to(v2(hc.x, my - hr * 0.02), v2(hc.x + w, my - hr * 0.08));
            m.quad_to(v2(hc.x + w * 0.6, my + hr * 0.3), v2(hc.x, my + hr * 0.3));
            m.quad_to(v2(hc.x - w * 0.6, my + hr * 0.3), v2(hc.x - w, my - hr * 0.08));
            m.close();
            c.fill_path(&m, &Paint::Solid(Color::hex(0x3a1c2a).with_alpha(alpha)));
            c.fill_ellipse(v2(hc.x + w * 0.1, my + hr * 0.2), w * 0.45, hr * 0.08, &Paint::Solid(Color::hex(0xf06d8a).with_alpha(alpha)));
            c.line(v2(hc.x - w * 0.8, my - hr * 0.06), v2(hc.x + w * 0.8, my - hr * 0.06), hr * 0.05, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.85 * alpha)));
        }
        Expression::Surprised => {
            c.fill_ellipse(v2(hc.x, my + hr * 0.04), hr * 0.1, hr * 0.14, &Paint::Solid(Color::hex(0x2a1a22).with_alpha(alpha)));
        }
        Expression::Content => {
            let mut m = Path::new();
            m.move_to(v2(hc.x - hr * 0.3, my - hr * 0.04));
            m.quad_to(v2(hc.x, my + hr * 0.16), v2(hc.x + hr * 0.3, my - hr * 0.04));
            c.stroke_path(&m, hr * 0.065, &ink);
        }
        Expression::Grumpy => {
            for k in -2..=2 {
                let t = k as f32;
                let p = v2(hc.x + t * hr * 0.15, my + hr * 0.06 + t * t * hr * 0.03);
                coal_dot(c, p, hr * 0.05, alpha);
            }
        }
    }
    // Nose.
    match d.nose {
        Nose::Carrot => carrot(c, hc + v2(hr * 0.02, hr * 0.06), hr * 0.95, hr * 0.2, 0.12, alpha),
        Nose::Button => coal_dot(c, hc + v2(0.0, hr * 0.08), hr * 0.1, alpha),
        Nose::None => {}
    }
}

/// Carrot pointing right from `base`.
pub fn carrot(c: &mut dyn Canvas, base: Vec2, len: f32, width: f32, droop: f32, alpha: f32) {
    let tip = base + v2(len, len * droop);
    let mut p = Path::new();
    p.move_to(base + v2(0.0, -width * 0.5));
    p.quad_to(base + v2(len * 0.45, -width * 0.32), tip);
    p.quad_to(base + v2(len * 0.45, width * 0.45 + len * droop * 0.5), base + v2(0.0, width * 0.5));
    p.quad_to(base + v2(-width * 0.25, 0.0), base + v2(0.0, -width * 0.5));
    p.close();
    c.fill_path(
        &p,
        &Paint::Linear {
            start: base + v2(0.0, -width * 0.5),
            end: base + v2(0.0, width * 0.5),
            stops: Stops::three(Color::hex(0xffab52).with_alpha(alpha), 0.45, Color::hex(0xf07b1d).with_alpha(alpha), Color::hex(0xc4550f).with_alpha(alpha)),
        },
    );
    for f in [0.22f32, 0.42, 0.62] {
        let x = base.x + len * f;
        let hw = width * 0.5 * (1.0 - f * 0.9);
        let y = base.y + len * droop * f;
        c.line(v2(x, y - hw * 0.7), v2(x + len * 0.04, y + hw * 0.2), (width * 0.08).max(0.8), &Paint::Solid(Color::hex(0xb24b0c).with_alpha(0.6 * alpha)));
    }
}

fn glasses(c: &mut dyn Canvas, hc: Vec2, hr: f32, g: Glasses, alpha: f32) {
    let left = hc + v2(-hr * 0.33, -hr * 0.16);
    let right = hc + v2(hr * 0.33, -hr * 0.16);
    let fr = hr * 0.24;
    let frame = Paint::Solid(Color::hex(0x2b2d38).with_alpha(alpha));
    match g {
        Glasses::Round => {
            for p in [left, right] {
                c.fill_ellipse(p, fr, fr, &Paint::Solid(Color::rgba(0.85, 0.93, 1.0, 0.18 * alpha)));
                c.stroke_ellipse(p, fr, fr, hr * 0.05, &frame);
                let mut hl = Path::new();
                hl.move_to(p + v2(-fr * 0.6, -fr * 0.2));
                hl.quad_to(p + v2(-fr * 0.5, -fr * 0.6), p + v2(-fr * 0.1, -fr * 0.7));
                c.stroke_path(&hl, hr * 0.03, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.7 * alpha)));
            }
            c.line(left + v2(fr, 0.0), right - v2(fr, 0.0), hr * 0.045, &frame);
        }
        Glasses::Shades => {
            for p in [left, right] {
                let r = crate::math::Rect::new(p.x - fr * 1.15, p.y - fr * 0.75, fr * 2.3, fr * 1.55);
                c.fill_round_rect(
                    r,
                    fr * 0.55,
                    &Paint::Linear { start: v2(p.x, r.y), end: v2(p.x, r.bottom()), stops: Stops::two(Color::hex(0x3a3f5c).with_alpha(alpha), Color::hex(0x101219).with_alpha(alpha)) },
                );
                c.line(v2(r.x + fr * 0.4, r.y + fr * 0.5), v2(r.x + fr * 1.0, r.y + fr * 0.25), hr * 0.035, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.55 * alpha)));
            }
            c.line(left + v2(fr, -fr * 0.3), right - v2(fr, fr * 0.3), hr * 0.06, &frame);
        }
        Glasses::Stars => {
            let gold = Color::hex(0xf2c14e);
            for p in [left, right] {
                let star = star_path(p, fr * 1.25, fr * 0.6, 5, -std::f32::consts::FRAC_PI_2);
                c.fill_path(&star, &Paint::Solid(Color::rgba(1.0, 0.85, 0.95, 0.35 * alpha)));
                c.stroke_path(&star, hr * 0.05, &Paint::Solid(gold.with_alpha(alpha)));
            }
            c.line(left + v2(fr * 0.9, 0.0), right - v2(fr * 0.9, 0.0), hr * 0.045, &Paint::Solid(gold.with_alpha(alpha)));
        }
        Glasses::None => {}
    }
}

pub fn star_path(c: Vec2, ro: f32, ri: f32, n: usize, rot: f32) -> Path {
    let mut p = Path::new();
    for i in 0..n * 2 {
        let r = if i % 2 == 0 { ro } else { ri };
        let a = rot + i as f32 * std::f32::consts::PI / n as f32;
        let q = c + v2(a.cos() * r, a.sin() * r);
        if i == 0 {
            p.move_to(q);
        } else {
            p.line_to(q);
        }
    }
    p.close();
    p
}

/// Hat drawn with its brim centre at the origin (head radius `hr`).
pub fn hat(c: &mut dyn Canvas, h: Hat, color: Color, hr: f32, time: f32, alpha: f32) {
    let col = color.with_alpha(alpha);
    match h {
        Hat::TopHat => {
            let w = hr * 0.66;
            let hgt = hr * 1.05;
            // Crown.
            let mut p = Path::new();
            p.move_to(v2(-w, 0.0));
            p.line_to(v2(-w * 0.92, -hgt));
            p.line_to(v2(w * 0.92, -hgt));
            p.line_to(v2(w, 0.0));
            p.close();
            c.fill_path(&p, &Paint::Linear { start: v2(-w, 0.0), end: v2(w, 0.0), stops: Stops::three(col.lighten(0.22), 0.35, col, col.darken(0.35)) });
            c.fill_ellipse(v2(0.0, -hgt), w * 0.92, hr * 0.12, &Paint::Solid(col.lighten(0.12)));
            // Band.
            let band = if color.luminance() < 0.3 { Color::hex(0xc8302f) } else { color.darken(0.45) }.with_alpha(alpha);
            c.fill_rect(crate::math::Rect::new(-w * 0.99, -hr * 0.3, w * 1.98, hr * 0.2), &Paint::Solid(band));
            c.fill_ellipse(v2(w * 0.55, -hr * 0.2), hr * 0.12, hr * 0.13, &Paint::Solid(Color::hex(0x5bb66d).with_alpha(alpha)));
            c.fill_ellipse(v2(w * 0.72, -hr * 0.26), hr * 0.05, hr * 0.05, &Paint::Solid(Color::hex(0xd93a3a).with_alpha(alpha)));
            // Brim.
            c.fill_ellipse(v2(0.0, 0.0), hr * 1.08, hr * 0.17, &Paint::Linear { start: v2(0.0, -hr * 0.17), end: v2(0.0, hr * 0.17), stops: Stops::two(col.lighten(0.15), col.darken(0.3)) });
            // Snow on the brim and top.
            c.fill_ellipse(v2(-hr * 0.2, -hgt - hr * 0.06), w * 0.6, hr * 0.07, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.9 * alpha)));
        }
        Hat::Santa => {
            let sway = (time * 1.6).sin() * 0.08;
            let tip = v2(hr * (1.0 + sway), -hr * 0.55);
            let mut p = Path::new();
            p.move_to(v2(-hr * 0.92, hr * 0.12));
            p.cubic_to(v2(-hr * 0.8, -hr * 1.1), v2(hr * 0.35, -hr * 1.35), tip);
            p.cubic_to(v2(hr * 0.5, -hr * 0.75), v2(hr * 0.65, -hr * 0.3), v2(hr * 0.92, hr * 0.12));
            p.close();
            c.fill_path(&p, &Paint::Linear { start: v2(-hr, 0.0), end: v2(hr, -hr), stops: Stops::three(col.lighten(0.15), 0.5, col, col.darken(0.3)) });
            let white = Color::hex(0xfbfbff).with_alpha(alpha);
            for k in 0..7 {
                let t = k as f32 / 6.0;
                let x = -hr * 0.98 + t * hr * 1.96;
                let y = hr * 0.1 + (t * 9.0).sin() * hr * 0.02;
                ball_fluff(c, v2(x, y), hr * 0.2, white);
            }
            ball_fluff(c, tip + v2(hr * 0.06, hr * 0.08), hr * 0.22, white);
        }
        Hat::Beanie => {
            let mut dome = Path::new();
            dome.move_to(v2(-hr * 0.98, hr * 0.15));
            dome.cubic_to(v2(-hr * 1.0, -hr * 1.05), v2(hr * 1.0, -hr * 1.05), v2(hr * 0.98, hr * 0.15));
            dome.close();
            c.fill_path(&dome, &Paint::Radial { center: v2(-hr * 0.3, -hr * 0.6), radius: v2(hr * 1.6, hr * 1.6), stops: Stops::two(col.lighten(0.25), col.darken(0.2)) });
            let stripe = Color::hex(0xfff3e0).with_alpha(alpha * 0.9);
            c.save();
            c.clip_rect(crate::math::Rect::new(-hr * 1.1, -hr * 1.2, hr * 2.2, hr * 1.3));
            for y in [-hr * 0.55, -hr * 0.3] {
                let mut s = Path::new();
                let half = (hr * hr - (y + hr * 0.15).powi(2)).max(0.0).sqrt() * 0.98;
                s.move_to(v2(-half, y));
                s.quad_to(v2(0.0, y - hr * 0.06), v2(half, y));
                c.stroke_path(&s, hr * 0.1, &Paint::Solid(stripe));
            }
            c.restore();
            // Ribbed cuff.
            let cuff = crate::math::Rect::new(-hr * 1.02, -hr * 0.08, hr * 2.04, hr * 0.32);
            c.fill_round_rect(cuff, hr * 0.12, &Paint::Solid(col.darken(0.15)));
            let mut k = -hr * 0.9;
            while k < hr * 0.95 {
                c.line(v2(k, -hr * 0.04), v2(k, hr * 0.2), hr * 0.035, &Paint::Solid(col.darken(0.32)));
                k += hr * 0.16;
            }
            ball_fluff(c, v2(0.0, -hr * 0.82), hr * 0.26, Color::hex(0xfff3e0).with_alpha(alpha));
        }
        Hat::None => {}
    }
}

/// A fluffy pompom/trim ball made of a few lobes.
fn ball_fluff(c: &mut dyn Canvas, p: Vec2, r: f32, col: Color) {
    for (dx, dy, k) in [(-0.35f32, 0.1f32, 0.7f32), (0.3, -0.2, 0.72), (0.15, 0.3, 0.65), (0.0, 0.0, 0.85)] {
        let q = p + v2(dx * r, dy * r);
        c.fill_ellipse(
            q,
            r * k,
            r * k,
            &Paint::Radial { center: q + v2(-r * 0.25, -r * 0.3), radius: v2(r * k * 1.4, r * k * 1.4), stops: Stops::two(col, Color::rgba(col.r * 0.8, col.g * 0.84, col.b * 0.95, col.a)) },
        );
    }
}

/// Loose decoration centred at the origin (call after translate/rotate).
pub fn decoration(c: &mut dyn Canvas, kind: DecorKind, r: f32, color: Color, time: f32, seed: u32, alpha: f32) {
    match kind {
        DecorKind::Hat(h) => {
            c.save();
            c.translate(v2(0.0, r * 0.5));
            hat(c, h, color, r * 0.95, time, alpha);
            c.restore();
        }
        DecorKind::Carrot => carrot(c, v2(-r * 1.1, 0.0), r * 2.2, r * 0.6, 0.05, alpha),
        DecorKind::Scarf => {
            let col = color.with_alpha(alpha);
            c.fill_ellipse(v2(0.0, 0.0), r * 1.05, r * 0.7, &Paint::Radial { center: v2(-r * 0.3, -r * 0.3), radius: v2(r * 1.4, r * 1.4), stops: Stops::two(col.lighten(0.2), col.darken(0.2)) });
            for k in [-0.4f32, 0.2] {
                c.line(v2(k * r - r * 0.2, -r * 0.55), v2(k * r + r * 0.2, r * 0.55), r * 0.16, &Paint::Solid(Color::hex(0xfff3e0).with_alpha(alpha)));
            }
            c.fill_round_rect(crate::math::Rect::new(r * 0.5, -r * 0.1, r * 0.5, r * 1.1), r * 0.2, &Paint::Solid(col.darken(0.1)));
        }
        DecorKind::Glasses(g) => {
            let fake = SnowmanDesign::default();
            let _ = fake;
            glasses(c, v2(0.0, r * 0.25), r * 1.4, g, alpha);
        }
        DecorKind::Gift => {
            let col = color.with_alpha(alpha);
            let b = crate::math::Rect::new(-r, -r * 0.8, r * 2.0, r * 1.8);
            c.fill_round_rect(b, r * 0.15, &Paint::Linear { start: v2(-r, 0.0), end: v2(r, 0.0), stops: Stops::two(col.lighten(0.15), col.darken(0.25)) });
            let ribbon = Color::hex(0xf2c14e).with_alpha(alpha);
            c.fill_rect(crate::math::Rect::new(-r * 0.16, -r * 0.8, r * 0.32, r * 1.8), &Paint::Solid(ribbon));
            c.fill_rect(crate::math::Rect::new(-r, -r * 0.25, r * 2.0, r * 0.3), &Paint::Solid(ribbon));
            c.fill_rect(crate::math::Rect::new(-r * 1.08, -r * 1.05, r * 2.16, r * 0.4), &Paint::Solid(col.lighten(0.1)));
            c.fill_ellipse(v2(-r * 0.32, -r * 1.12), r * 0.35, r * 0.2, &Paint::Solid(ribbon));
            c.fill_ellipse(v2(r * 0.32, -r * 1.12), r * 0.35, r * 0.2, &Paint::Solid(ribbon));
            c.fill_ellipse(v2(0.0, -r * 1.1), r * 0.14, r * 0.14, &Paint::Solid(ribbon.darken(0.2)));
            c.fill_round_rect(crate::math::Rect::new(-r * 1.0, -r * 1.2, r * 1.6, r * 0.16), r * 0.08, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.85 * alpha)));
        }
        DecorKind::Tree => {
            let trunk = Color::hex(0x6b4426).with_alpha(alpha);
            c.fill_rect(crate::math::Rect::new(-r * 0.14, r * 0.55, r * 0.28, r * 0.45), &Paint::Solid(trunk));
            let green = Color::hex(0x1f6b4f);
            for (k, (w, y0, y1)) in [(1.0f32, 0.6f32, -0.15f32), (0.78, 0.15, -0.6), (0.55, -0.3, -1.05)].iter().enumerate() {
                let tier = [v2(-r * w, r * y0), v2(0.0, r * y1), v2(r * w, r * y0)];
                let mut p = Path::new();
                p.polygon(&tier);
                c.fill_path(&p, &Paint::Linear { start: v2(-r, 0.0), end: v2(r, 0.0), stops: Stops::two(green.lighten(0.15).with_alpha(alpha), green.darken(0.3).with_alpha(alpha)) });
                let mut snow = Path::new();
                snow.move_to(v2(-r * w * 0.9, r * y0 - r * 0.02));
                snow.quad_to(v2(0.0, r * (y0 - 0.12)), v2(r * w * 0.9, r * y0 - r * 0.02));
                c.stroke_path(&snow, r * 0.09, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.92 * alpha)));
                let _ = k;
            }
            for k in 0..6u32 {
                let h = hash_f(seed ^ (k * 977));
                let x = (h - 0.5) * r * 1.2 * (1.0 - k as f32 * 0.1);
                let y = r * (0.4 - k as f32 * 0.24);
                let on = ((time * 2.0 + k as f32 * 1.3).sin() * 0.5 + 0.5).max(0.25);
                let cols = [0xff6b6b, 0xffd166, 0x7bdff2, 0xb388ff];
                let col = Color::hex(cols[k as usize % 4]);
                c.fill_ellipse(
                    v2(x, y),
                    r * 0.22,
                    r * 0.22,
                    &Paint::Radial { center: v2(x, y), radius: v2(r * 0.22, r * 0.22), stops: Stops::two(col.with_alpha(0.5 * on * alpha), col.with_alpha(0.0)) },
                );
                c.fill_ellipse(v2(x, y), r * 0.07, r * 0.07, &Paint::Solid(col.lighten(0.3 * on).with_alpha(alpha)));
            }
            let star = star_path(v2(0.0, -r * 1.12), r * 0.22, r * 0.1, 5, -std::f32::consts::FRAC_PI_2);
            c.fill_path(&star, &Paint::Solid(Color::hex(0xffd166).with_alpha(alpha)));
        }
        DecorKind::Lantern => {
            let glow = 0.8 + 0.2 * (time * 5.3).sin() * (time * 3.1).cos();
            c.fill_ellipse(
                v2(0.0, 0.0),
                r * 2.6,
                r * 2.6,
                &Paint::Radial { center: v2(0.0, 0.0), radius: v2(r * 2.6, r * 2.6), stops: Stops::two(Color::rgba(1.0, 0.72, 0.35, 0.32 * glow * alpha), Color::rgba(1.0, 0.6, 0.3, 0.0)) },
            );
            let metal = Color::hex(0x2c2f3a).with_alpha(alpha);
            let body = crate::math::Rect::new(-r * 0.6, -r * 0.65, r * 1.2, r * 1.35);
            c.fill_round_rect(
                body,
                r * 0.2,
                &Paint::Radial { center: v2(0.0, 0.0), radius: v2(r * 0.8, r * 0.9), stops: Stops::two(Color::rgba(1.0, 0.93, 0.7, glow * alpha), Color::rgba(1.0, 0.6, 0.2, 0.9 * alpha)) },
            );
            c.stroke_round_rect(body, r * 0.2, r * 0.14, &Paint::Solid(metal));
            c.line(v2(0.0, -r * 0.65), v2(0.0, r * 0.7), r * 0.08, &Paint::Solid(metal));
            c.fill_round_rect(crate::math::Rect::new(-r * 0.75, -r * 0.95, r * 1.5, r * 0.32), r * 0.12, &Paint::Solid(metal));
            c.stroke_ellipse(v2(0.0, -r * 1.12), r * 0.25, r * 0.2, r * 0.08, &Paint::Solid(metal));
            c.fill_round_rect(crate::math::Rect::new(-r * 0.7, -r * 1.05, r * 1.4, r * 0.14), r * 0.07, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.85 * alpha)));
        }
        DecorKind::Toy(t) => super::toys::toy(c, t, crate::bodies::TOY_SIZE * r / t.radius().max(0.1), color, 0.0, time, alpha),
        DecorKind::Treat => super::toys::treat(c, r / DecorKind::Treat.radius(), 0.0, alpha),
        DecorKind::CandyCane => {
            let mut p = Path::new();
            p.move_to(v2(r * 0.25, r * 1.0));
            p.line_to(v2(r * 0.25, -r * 0.3));
            p.cubic_to(v2(r * 0.25, -r * 1.15), v2(-r * 0.75, -r * 1.15), v2(-r * 0.75, -r * 0.4));
            c.stroke_path(&p, r * 0.36, &Paint::Solid(Color::hex(0xfdfdfd).with_alpha(alpha)));
            // Stripes as short red dashes along the path.
            let pts = [v2(r * 0.25, r * 0.85), v2(r * 0.25, r * 0.45), v2(r * 0.25, r * 0.05), v2(r * 0.22, -r * 0.4), v2(-r * 0.05, -r * 0.82), v2(-r * 0.52, -r * 0.82), v2(-r * 0.74, -r * 0.5)];
            for q in pts {
                c.line(q + v2(-r * 0.15, r * 0.08), q + v2(r * 0.15, -r * 0.08), r * 0.13, &Paint::Solid(Color::hex(0xd93a3a).with_alpha(alpha)));
            }
        }
    }
}
