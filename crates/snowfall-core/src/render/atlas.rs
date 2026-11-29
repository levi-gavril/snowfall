//! Procedurally rasterised sprite atlas for flakes, sparkles, powder,
//! the marks left in the snow (paw prints, trampled dents, dug holes,
//! thrown clumps) and the grain of the snow itself (sugary powder, coarse
//! wet grains, broken clods, crystal glints, soft shade and glow).
//!
//! Generated once at start-up (a few milliseconds) so no image assets are
//! needed and every backend draws identical flakes. Colours are baked in
//! (sprite tints are not honoured by every backend).

use crate::canvas::ImageData;
use crate::math::{hash_f, noise1, Rect};

pub const CELL: u32 = 64;
pub const COLS: u32 = 8;
pub const ROWS: u32 = 5;

/// Paw print pressed into the snow (top-down, squash it for perspective):
/// main pad and four toes, blue-grey shadow on the far side, bright rim
/// of packed snow on the near side.
pub const PAW: u8 = 14;
/// Generic oval dent with the same shading (trampled snow).
pub const DENT: u8 = 15;
/// Dark dug hole with a bright near rim.
pub const HOLE: u8 = 16;
/// Lit clump of snow with a soft contact shadow.
pub const LUMP: u8 = 17;
/// Soft dot tinted by distance (far, hazy flakes).
pub const DOT_FAR: u8 = 18;
/// Number of sprites in the atlas.
pub const COUNT: u8 = 19;
/// Patch of dry, sugary snow surface: lit grains with cool pits between
/// them, fading out at the edges so patches blend.
pub const SUGAR: u8 = 24;
/// Patch of coarse, rounded wet grains (corn snow): translucent grey-blue
/// with tiny specular highlights.
pub const CORN: u8 = 25;
/// Angular clod broken off cohesive snow: lit facets on top, blue-grey
/// facets below, a soft contact shadow.
pub const CRUMB: u8 = 26;
/// Crystal glint split into colours by the facet (prismatic dispersion).
pub const PRISM: u8 = 27;
/// Soft blue-grey blob: skylight shade in hollows and on slopes turned away
/// from the sun.
pub const SHADE: u8 = 28;
/// Soft cyan-white blob: light shining through thin snow.
pub const GLOW: u8 = 29;
/// Loose crystals sticking out of a powder surface.
pub const FUZZ: u8 = 30;
/// One small lit grain with its shadow (spilled powder).
pub const GRAIN: u8 = 31;
/// Blue of light scattered deep inside the snow: clear at the top edge,
/// building up downwards; drawn side by side every half width.
pub const DEEP: u8 = 32;
/// Fraction of the cell half-size that is the sprite's nominal radius.
pub const NOMINAL: f32 = 0.75;

/// Source rectangle of a sprite in atlas pixels.
pub fn src_rect(index: u8) -> Rect {
    let i = index as u32;
    Rect::new(((i % COLS) * CELL) as f32, ((i / COLS) * CELL) as f32, CELL as f32, CELL as f32)
}

/// Destination half-extent for a sprite whose visual radius is `r`.
#[inline]
pub fn half_extent(r: f32) -> f32 {
    r / NOMINAL
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn seg_dist(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let (qx, qy) = (px - ax, py - ay);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { ((qx * dx + qy * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let (cx, cy) = (ax + dx * t - px, ay + dy * t - py);
    (cx * cx + cy * cy).sqrt()
}

/// Fold a point into the 0..30° wedge of a six-fold symmetric crystal.
fn fold6(x: f32, y: f32) -> (f32, f32) {
    let r = (x * x + y * y).sqrt();
    let sector = std::f32::consts::PI / 3.0;
    let mut a = y.atan2(x).rem_euclid(sector);
    if a > sector * 0.5 {
        a = sector - a;
    }
    (r * a.cos(), r * a.sin())
}

fn hexagon_dist(x: f32, y: f32, r: f32) -> f32 {
    // Distance to a regular hexagon boundary (positive outside).
    let (qx, qy) = fold6(x, y);
    // Edge of hexagon with a vertex on +x: apothem direction at 30°.
    let ap = r * (std::f32::consts::PI / 6.0).cos();
    let n = ((std::f32::consts::PI / 6.0).cos(), (std::f32::consts::PI / 6.0).sin());
    qx * n.0 + qy * n.1 - ap
}

/// Returns (coverage, glow) at a point in [-1, 1]² for crystal variant `v`.
fn crystal(v: u8, x: f32, y: f32) -> (f32, f32) {
    let (qx, qy) = fold6(x, y);
    let px = 1.0 / 32.0;
    let mut d = f32::MAX;
    let w: f32;
    match v {
        0 => {
            // Dendrite.
            d = d.min(seg_dist(qx, qy, 0.0, 0.0, 0.9, 0.0));
            for &(b, lb) in &[(0.34f32, 0.27f32), (0.58, 0.2), (0.76, 0.11)] {
                d = d.min(seg_dist(qx, qy, b, 0.0, b + lb * 0.5, lb * 0.866));
            }
            d = d.min((hexagon_dist(x, y, 0.13)).max(0.0));
            w = 0.052;
        }
        1 => {
            // Plate with stubby tips.
            let taper = 0.1 - qx * 0.06;
            d = d.min(seg_dist(qx, qy, 0.0, 0.0, 0.82, 0.0) - (taper - 0.06).max(0.0));
            let hex = hexagon_dist(x, y, 0.36);
            d = d.min(hex.max(0.0));
            let ring = (hexagon_dist(x, y, 0.24)).abs() - 0.012;
            // Inner line drawn as a darker groove (handled through glow).
            d = d.min(seg_dist(qx, qy, 0.64, 0.0, 0.64 + 0.06, 0.1));
            let _ = ring;
            w = 0.06;
        }
        2 => {
            // Fern.
            d = d.min(seg_dist(qx, qy, 0.0, 0.0, 0.93, 0.0));
            for (k, &b) in [0.22f32, 0.36, 0.5, 0.63, 0.76].iter().enumerate() {
                let lb = 0.24 - k as f32 * 0.035;
                d = d.min(seg_dist(qx, qy, b, 0.0, b + lb * 0.5, lb * 0.866));
            }
            w = 0.038;
        }
        _ => {
            // Stellar with sector-plate tips.
            d = d.min(seg_dist(qx, qy, 0.0, 0.0, 0.86, 0.0));
            // Diamond tip.
            let tx = qx - 0.68;
            let diamond = tx.abs() * 0.55 + qy.abs() - 0.09;
            d = d.min(diamond.max(0.0) + if tx.abs() < 0.17 { 0.0 } else { 1.0 });
            d = d.min(seg_dist(qx, qy, 0.4, 0.0, 0.48, 0.13));
            d = d.min(hexagon_dist(x, y, 0.1).max(0.0));
            w = 0.055;
        }
    }
    let aa = px * 1.2;
    let cov = smooth(w + aa, w - aa, d);
    let glow = (-(d.max(0.0)) * 14.0).exp();
    (cov, glow)
}

/// Build the full atlas (premultiplied RGBA).
pub fn build_atlas() -> ImageData {
    let w = CELL * COLS;
    let h = CELL * ROWS;
    let mut img = ImageData::new(w, h);
    for idx in 0..(COLS * ROWS) as u8 {
        let ox = (idx as u32 % COLS) * CELL;
        let oy = (idx as u32 / COLS) * CELL;
        for py in 0..CELL {
            for px in 0..CELL {
                // 3x3 supersampling.
                let mut acc = [0.0f32; 4];
                for sy in 0..3 {
                    for sx in 0..3 {
                        let fx = (px as f32 + (sx as f32 + 0.5) / 3.0) / CELL as f32 * 2.0 - 1.0;
                        let fy = (py as f32 + (sy as f32 + 0.5) / 3.0) / CELL as f32 * 2.0 - 1.0;
                        // Accumulate premultiplied so transparent samples
                        // don't pull edge colours towards black.
                        let c = sample(idx, fx, fy);
                        let ca = c[3].clamp(0.0, 1.0);
                        acc[0] += c[0] * ca;
                        acc[1] += c[1] * ca;
                        acc[2] += c[2] * ca;
                        acc[3] += ca;
                    }
                }
                let a = (acc[3] / 9.0).clamp(0.0, 1.0);
                let o = (((oy + py) * w + ox + px) * 4) as usize;
                // Premultiplied output.
                img.rgba[o] = ((acc[0] / 9.0).min(a) * 255.0 + 0.5) as u8;
                img.rgba[o + 1] = ((acc[1] / 9.0).min(a) * 255.0 + 0.5) as u8;
                img.rgba[o + 2] = ((acc[2] / 9.0).min(a) * 255.0 + 0.5) as u8;
                img.rgba[o + 3] = (a * 255.0 + 0.5) as u8;
            }
        }
    }
    img
}

/// Straight-alpha colour of sprite `idx` at (x, y) in [-1, 1]².
fn sample(idx: u8, x: f32, y: f32) -> [f32; 4] {
    let r = (x * x + y * y).sqrt();
    let n = r / NOMINAL;
    let white = |a: f32| [1.0, 1.0, 1.0, a];
    match idx {
        0 => {
            // Soft dot: bright core, gaussian falloff.
            let a = (-3.0 * n * n).exp() * smooth(1.25, 0.9, n);
            white((a * 1.25).min(1.0))
        }
        1 => white(smooth(1.0, 0.55, n)),
        2 => {
            // Bokeh disc with a gentle bright rim.
            let disc = smooth(1.02, 0.55, n);
            let a = disc * 0.8 * (1.0 - 0.25 * n * n);
            [0.93, 0.97, 1.0, a]
        }
        3 | 4 | 5 | 10 => {
            let v = match idx {
                3 => 0,
                4 => 1,
                5 => 2,
                _ => 3,
            };
            let (cov, glow) = crystal(v, x / NOMINAL * 0.98, y / NOMINAL * 0.98);
            let a = (cov + glow * 0.22).min(1.0);
            // Glow is slightly icy blue; the crystal is white.
            let t = if a > 0.0 { cov / a } else { 1.0 };
            [0.82 + 0.18 * t, 0.9 + 0.1 * t, 1.0, a]
        }
        6 => {
            // Clump: a few overlapping blobs.
            let blobs = [(-0.25f32, 0.1f32, 0.42f32), (0.22, -0.12, 0.38), (0.05, 0.28, 0.33), (0.18, 0.2, 0.3)];
            let mut a: f32 = 0.0;
            for (bx, by, br) in blobs {
                let d = ((x - bx).powi(2) + (y - by).powi(2)).sqrt() / br;
                a = a.max(smooth(1.0, 0.7, d));
            }
            let shade = 1.0 - 0.12 * smooth(-0.2, 0.6, y);
            [shade, shade * 1.0, 1.0, a]
        }
        7 => {
            // Twinkle star: glow + 4 thin rays.
            let glow = (-r * r * 14.0).exp();
            let ray = |u: f32, v: f32| (-(v.abs() * 40.0)).exp() * (1.0 - u.abs()).max(0.0).powf(1.5);
            let rays = ray(x, y).max(ray(y, x)) * 0.95;
            let diag = {
                let (u, v) = ((x + y) * std::f32::consts::FRAC_1_SQRT_2, (x - y) * std::f32::consts::FRAC_1_SQRT_2);
                (ray(u, v).max(ray(v, u))) * 0.35
            };
            let a = (glow + rays + diag).min(1.0);
            white(a)
        }
        8 => white((-3.5 * r * r).exp() * 0.75 * smooth(1.0, 0.7, r)),
        9 => {
            let core = (-r * r * 60.0).exp();
            let ray = |u: f32, v: f32| (-(v.abs() * 55.0)).exp() * (1.0 - u.abs() * 1.3).max(0.0).powi(2);
            white((core + ray(x, y).max(ray(y, x))).min(1.0))
        }
        11 => {
            // Fluffy flake: noisy-edged soft disc.
            let ang = y.atan2(x);
            let edge = 0.78 + 0.16 * noise1(ang * 2.2 + 3.0) + 0.08 * noise1(ang * 5.7 + 9.0);
            let a = smooth(edge * 1.08, edge * 0.7, r) * (0.82 + 0.18 * hash_f((ang * 40.0) as i32 as u32));
            white(a)
        }
        12 => {
            // Rain streak: thin, brighter towards the falling end.
            let core = (-(x / 0.075).powi(2)).exp();
            let along = smooth(-1.0, 0.7, y) * smooth(1.0, 0.86, y.abs());
            [0.82, 0.9, 1.0, (core * along * 0.95).min(1.0)]
        }
        13 => {
            // Water drop: round bottom, tapered top, refraction shading.
            let cy = 0.28;
            let rb = 0.52;
            let inside = if y > cy {
                ((x * x + (y - cy) * (y - cy)).sqrt() / rb) < 1.0
            } else {
                let w = rb * ((y + 0.8) / (cy + 0.8)).max(0.0).powf(0.85);
                x.abs() < w && y > -0.8
            };
            let edge_d = if y > cy { ((x * x + (y - cy) * (y - cy)).sqrt() / rb).min(1.0) } else { (x.abs() / (rb * 0.8)).min(1.0) };
            if !inside {
                [0.0, 0.0, 0.0, 0.0]
            } else {
                let rim = edge_d.powf(3.0);
                let hl = (-((x + 0.18).powi(2) + (y - 0.12).powi(2)) / 0.012).exp();
                let a = 0.45 + 0.45 * rim + hl * 0.4;
                let c = 0.75 + 0.25 * hl;
                [c * 0.8 + 0.2 * hl, c * 0.9 + 0.1 * hl, 1.0, a.min(1.0)]
            }
        }
        PAW => {
            let shapes = [
                // Main pad (near side), then four toes on the far side.
                (0.0, 0.3, 0.4, 0.29),
                (-0.55, -0.12, 0.15, 0.19),
                (-0.2, -0.42, 0.16, 0.2),
                (0.2, -0.42, 0.16, 0.2),
                (0.55, -0.12, 0.15, 0.19),
            ];
            dent(&shapes, x, y, 0.13, 1.0)
        }
        DENT => dent(&[(0.0, 0.0, 0.72, 0.5)], x, y, 0.18, 0.8),
        HOLE => {
            let (cx, cy, rx, ry) = (0.0, 0.02, 0.8, 0.6);
            let (qx, qy) = ((x - cx) / rx, (y - cy) / ry);
            let k = (qx * qx + qy * qy).sqrt();
            let d = (k - 1.0) * ry;
            let aa = 1.5 / 32.0;
            let cov = smooth(aa, -aa, d);
            // Deep and dark towards the far side; the lit far wall shows
            // nearer the front; a thick bright lip of thrown-up snow below.
            let depth = ((qx * qx * 0.8 + (qy + 0.35).powi(2)).sqrt()).min(1.4);
            let t = smooth(0.15, 1.15, depth);
            let inside = mix3([0.13, 0.17, 0.33], [0.5, 0.58, 0.8], t * (0.55 + 0.45 * smooth(-0.6, 0.9, qy)));
            let a_in = cov * (0.95 - 0.2 * t * smooth(0.0, 1.0, qy));
            let rim = (1.0 - cov) * smooth(0.2, 0.0, d) * smooth(-0.35, 0.45, qy) * 0.95;
            let far = (1.0 - cov) * smooth(0.1, 0.0, d) * smooth(0.2, -0.6, qy) * 0.4;
            over(&[(inside, a_in), ([1.0, 1.0, 1.0], rim), ([0.42, 0.5, 0.74], far)])
        }
        LUMP => {
            let blobs = [(-0.26f32, 0.04f32, 0.36f32), (0.22, 0.08, 0.34), (0.0, -0.16, 0.38)];
            let mut d = f32::MAX;
            for (bx, by, br) in blobs {
                d = d.min(((x - bx).powi(2) + (y - by).powi(2)).sqrt() - br);
            }
            let aa = 1.5 / 32.0;
            let cov = smooth(aa, -aa, d);
            // Lit from above-left: white top, blue-grey underside.
            let shade = smooth(-0.45, 0.5, y + 0.25 * x);
            let body = mix3([1.0, 1.0, 1.0], [0.66, 0.73, 0.9], shade);
            let sd = ((x / 0.62).powi(2) + ((y - 0.5) / 0.16).powi(2)).sqrt();
            let shadow = smooth(1.0, 0.3, sd) * 0.38;
            over(&[(body, cov), ([0.3, 0.37, 0.6], shadow * (1.0 - cov))])
        }
        DOT_FAR => {
            let a = (-3.2 * n * n).exp() * smooth(1.25, 0.9, n);
            [0.8, 0.86, 1.0, (a * 1.1).min(1.0)]
        }
        SUGAR => sugar(x, y),
        CORN => corn(x, y),
        CRUMB => crumb(x, y),
        PRISM => prism(x, y, r),
        SHADE => [0.5, 0.58, 0.84, (-2.6 * n * n).exp() * smooth(1.3, 1.0, n)],
        GLOW => [0.86, 0.95, 1.0, (-2.2 * n * n).exp() * smooth(1.3, 1.0, n)],
        FUZZ => fuzz(x, y),
        GRAIN => grain(x, y, -0.05, -0.12, 0.36),
        DEEP => {
            // Shaped so two neighbours drawn over each other add up to an
            // even tint (at the usual strength, 0.3).
            let w = (x.clamp(-1.0, 1.0) * std::f32::consts::FRAC_PI_2).cos().powi(2);
            let across = (1.0 - 0.7f32.powf(w)) / 0.3;
            [0.55, 0.7, 0.95, across * smooth(-1.0, 0.45, y) * smooth(1.0, 0.9, y)]
        }
        _ => [0.0, 0.0, 0.0, 0.0],
    }
}

/// One lit grain of snow at (cx, cy) with radius `r`: white towards the
/// upper left (the sun), blue-grey on the far side, and a small cool
/// shadow on the snow below it. Straight-alpha colour.
fn grain(x: f32, y: f32, cx: f32, cy: f32, r: f32) -> [f32; 4] {
    let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() / r;
    let cov = smooth(1.0, 0.78, d);
    let shade = smooth(-0.5, 0.7, ((x - cx) * 0.45 + (y - cy) * 0.9) / r);
    let body = mix3([1.0, 1.0, 1.0], [0.72, 0.79, 0.94], shade);
    let sd = (((x - cx - r * 0.35) / (r * 1.15)).powi(2) + ((y - cy - r * 0.85) / (r * 0.7)).powi(2)).sqrt();
    let shadow = smooth(1.0, 0.25, sd) * 0.55;
    over(&[(body, cov), ([0.46, 0.54, 0.8], shadow * (1.0 - cov))])
}

/// Grains of one texture patch: (x, y, radius, lit) inside an ellipse.
fn patch_grains(seed: u32, count: u32, r0: f32, r1: f32) -> impl Iterator<Item = (f32, f32, f32, bool)> {
    (0..count).map(move |k| {
        let h = seed.wrapping_add(k.wrapping_mul(0x9E37_79B9));
        let ang = hash_f(h) * std::f32::consts::TAU;
        let rad = hash_f(h ^ 0x51).sqrt();
        let px = ang.cos() * rad * 0.8;
        let py = ang.sin() * rad * 0.55;
        let r = r0 + (r1 - r0) * hash_f(h ^ 0x77);
        (px, py, r, hash_f(h ^ 0x3A) < 0.68)
    })
}

/// Dry, sugary surface: a scatter of lit grains and cool pits that fades
/// towards the edge of the patch.
fn sugar(x: f32, y: f32) -> [f32; 4] {
    let edge = smooth(1.0, 0.55, ((x / 0.85).powi(2) + (y / 0.62).powi(2)).sqrt());
    if edge <= 0.0 {
        return [1.0, 1.0, 1.0, 0.0];
    }
    let mut best = [1.0, 1.0, 1.0, 0.0];
    for (gx, gy, r, lit) in patch_grains(0x5EED_0001, 26, 0.045, 0.1) {
        let c = if lit {
            grain(x, y, gx, gy, r)
        } else {
            let d = ((x - gx).powi(2) + ((y - gy) * 1.6).powi(2)).sqrt() / (r * 1.1);
            [0.5, 0.58, 0.82, smooth(1.0, 0.2, d) * 0.6]
        };
        if c[3] > best[3] {
            best = c;
        }
    }
    best[3] *= edge;
    best
}

/// Coarse wet grains: rounded, glassy, grey-blue, each with a specular
/// highlight.
fn corn(x: f32, y: f32) -> [f32; 4] {
    let edge = smooth(1.0, 0.6, ((x / 0.85).powi(2) + (y / 0.6).powi(2)).sqrt());
    if edge <= 0.0 {
        return [1.0, 1.0, 1.0, 0.0];
    }
    let mut best = [1.0, 1.0, 1.0, 0.0];
    for (gx, gy, r, _) in patch_grains(0xC0_4401, 11, 0.1, 0.17) {
        let d = ((x - gx).powi(2) + (y - gy).powi(2)).sqrt() / r;
        if d > 1.05 {
            continue;
        }
        let cov = smooth(1.0, 0.85, d);
        let rim = smooth(0.55, 1.0, d);
        let body = mix3([0.78, 0.84, 0.92], [0.5, 0.6, 0.76], rim);
        let hl = smooth(0.45, 0.1, ((x - gx + r * 0.35).powi(2) + (y - gy + r * 0.4).powi(2)).sqrt() / r);
        let c = over(&[([1.0, 1.0, 1.0], hl * 0.95), (body, cov * (0.42 + 0.3 * rim))]);
        if c[3] > best[3] {
            best = c;
        }
    }
    best[3] *= edge;
    best
}

/// A broken-off clod: a convex chunk with flat facets lit from the upper
/// left and a soft shadow underneath.
fn crumb(x: f32, y: f32) -> [f32; 4] {
    let v: [(f32, f32); 6] = [(-0.62, 0.16), (-0.36, -0.42), (0.14, -0.56), (0.6, -0.18), (0.48, 0.34), (-0.06, 0.48)];
    let (cx, cy) = (0.02, -0.03);
    let mut d = f32::MIN;
    let mut facet = 0;
    let mut best_t = f32::MIN;
    for k in 0..v.len() {
        let (ax, ay) = v[k];
        let (bx, by) = v[(k + 1) % v.len()];
        let (ex, ey) = (bx - ax, by - ay);
        let l = (ex * ex + ey * ey).sqrt();
        let (nx, ny) = (ey / l, -ex / l);
        // Outward normal, whichever way the outline winds.
        let (nx, ny) = if nx * (ax - cx) + ny * (ay - cy) < 0.0 { (-nx, -ny) } else { (nx, ny) };
        d = d.max((x - ax) * nx + (y - ay) * ny);
        // The facet a point belongs to: the edge it lies furthest towards.
        let t = ((x - cx) * nx + (y - cy) * ny) / (((ax + bx) * 0.5 - cx) * nx + ((ay + by) * 0.5 - cy) * ny).max(0.05);
        if t > best_t {
            best_t = t;
            facet = k;
        }
    }
    let aa = 1.4 / 32.0;
    let cov = smooth(aa, -aa, d);
    let (ax, ay) = v[facet];
    let (bx, by) = v[(facet + 1) % v.len()];
    let (mx, my) = ((ax + bx) * 0.5 - cx, (ay + by) * 0.5 - cy);
    let ml = (mx * mx + my * my).sqrt().max(1e-3);
    // Facets tilt further away from the viewer towards the outline.
    let tilt = best_t.clamp(0.0, 1.0) * 0.8;
    let (nx, ny) = (mx / ml * tilt, my / ml * tilt);
    // Mostly rounded light (snow is matte), a little from the facets.
    let facet_lit = (0.6 - 0.55 * nx - 0.85 * ny).clamp(0.0, 1.0);
    let lit = 0.8 * smooth(0.55, -0.6, y + 0.45 * x) + 0.2 * facet_lit;
    let body = mix3([0.7, 0.76, 0.92], [1.0, 1.0, 1.0], lit);
    let sd = ((x / 0.7).powi(2) + ((y - 0.52) / 0.17).powi(2)).sqrt();
    let shadow = smooth(1.0, 0.3, sd) * 0.4;
    over(&[(body, cov), ([0.4, 0.47, 0.7], shadow * (1.0 - cov))])
}

/// A glint seen through a crystal edge: a white core with rays that split
/// into colours (blue inside, green, then orange-pink further out).
fn prism(x: f32, y: f32, r: f32) -> [f32; 4] {
    let core = (-r * r * 70.0).exp();
    let ray = |u: f32, v: f32| (-(v.abs() * 40.0)).exp() * (1.0 - u.abs() * 1.05).max(0.0).powf(1.4);
    let rays = ray(x, y).max(ray(y, x));
    let t = smooth(0.08, 0.75, r);
    let col = if t < 0.5 { mix3([0.75, 0.9, 1.0], [0.85, 1.0, 0.8], t * 2.0) } else { mix3([0.85, 1.0, 0.8], [1.0, 0.68, 0.82], t * 2.0 - 1.0) };
    let a = (rays * 0.95).min(1.0);
    over(&[([1.0, 1.0, 1.0], core.min(1.0)), (col, a)])
}

/// Loose crystals standing proud of a powder surface: specks and needles,
/// mostly in the upper half.
fn fuzz(x: f32, y: f32) -> [f32; 4] {
    let mut a: f32 = 0.0;
    for k in 0..14u32 {
        let h = 0xF022_0000u32.wrapping_add(k.wrapping_mul(0x2C1B_3C6D));
        let px = ((k as f32 + hash_f(h)) / 14.0 - 0.5) * 1.6;
        let py = 0.15 - hash_f(h ^ 0x11).powf(0.7) * 0.5;
        let rr = 0.045 + 0.05 * hash_f(h ^ 0x22);
        let d = ((x - px).powi(2) + (y - py).powi(2)).sqrt() / rr;
        a = a.max(smooth(1.0, 0.6, d));
        if k % 3 == 0 {
            let ang = -1.2 - hash_f(h ^ 0x33) * 0.8;
            let l = 0.16 + 0.12 * hash_f(h ^ 0x44);
            let sd = seg_dist(x, y, px, py, px + ang.cos() * l, py + ang.sin() * l);
            a = a.max(smooth(0.035, 0.012, sd) * 0.9);
        }
    }
    [0.97, 0.99, 1.0, a]
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Composite straight-alpha layers (listed top first) into one colour.
fn over(layers: &[([f32; 3], f32)]) -> [f32; 4] {
    let mut rgb = [0.0f32; 3];
    let mut a = 0.0f32;
    for &(c, la) in layers.iter().rev() {
        let la = la.clamp(0.0, 1.0);
        for k in 0..3 {
            rgb[k] = c[k] * la + rgb[k] * (1.0 - la);
        }
        a = la + a * (1.0 - la);
    }
    if a <= 1e-5 {
        return [1.0, 1.0, 1.0, 0.0];
    }
    [rgb[0] / a, rgb[1] / a, rgb[2] / a, a]
}

/// A dent pressed into snow, made of ellipses (cx, cy, rx, ry): inside
/// it is blue-grey and darkest along the far (upper) wall; outside along
/// the near (lower) edge a bright rim of packed snow catches the light.
fn dent(shapes: &[(f32, f32, f32, f32)], x: f32, y: f32, rim_w: f32, depth: f32) -> [f32; 4] {
    let mut d = f32::MAX;
    let mut v = 0.0;
    for &(cx, cy, rx, ry) in shapes {
        let (qx, qy) = ((x - cx) / rx, (y - cy) / ry);
        let k = (qx * qx + qy * qy).sqrt();
        let sd = (k - 1.0) * rx.min(ry);
        if sd < d {
            d = sd;
            v = qy;
        }
    }
    let aa = 1.4 / 32.0;
    let cov = smooth(aa, -aa, d);
    // Far wall in shadow, floor lighter towards the near side.
    let shade = smooth(0.7, -0.9, v);
    let wall = smooth(-0.12, 0.0, d);
    let inside = mix3([0.8, 0.85, 0.95], [0.46, 0.54, 0.78], (shade * 0.9 + wall * 0.25 * shade) * depth);
    let a_in = cov * (0.5 + 0.4 * shade) * (0.7 + 0.3 * depth);
    let rim = (1.0 - cov) * smooth(rim_w, 0.0, d) * smooth(-0.3, 0.5, v) * 0.95;
    let far = (1.0 - cov) * smooth(0.07, 0.0, d) * smooth(0.1, -0.7, v) * 0.3 * depth;
    over(&[(inside, a_in), ([1.0, 1.0, 1.0], rim), ([0.55, 0.62, 0.84], far)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_has_content_everywhere() {
        let img = build_atlas();
        assert_eq!(img.width, 512);
        assert_eq!(img.height, 320);
        assert!((COUNT as u32) <= COLS * ROWS && (DEEP as u32) < COLS * ROWS);
        for idx in (0..COUNT).chain(SUGAR..=DEEP) {
            let r = src_rect(idx);
            let mut alpha_sum = 0u64;
            for y in r.y as u32..(r.y + r.h) as u32 {
                for x in r.x as u32..(r.x + r.w) as u32 {
                    alpha_sum += img.rgba[((y * img.width + x) * 4 + 3) as usize] as u64;
                }
            }
            assert!(alpha_sum > 20_000, "sprite {idx} looks empty ({alpha_sum})");
            // Corners must be transparent (no hard square edges).
            let corner = ((r.y as u32 * img.width + r.x as u32) * 4 + 3) as usize;
            assert!(img.rgba[corner] < 8, "sprite {idx} has an opaque corner");
        }
    }
}
