//! Falling snow: flakes in three depth layers, plus debris (chunks of
//! accumulated snow, spray and powder puffs).

use crate::math::{approach, smoothstep, v2, Rect, Vec2};
use crate::surfaces::ChunkSpawn;
#[allow(unused_imports)]
use crate::thermal;
use crate::world::{sfx, Event, World, CELL, GRAVITY};

/// Depth layers. Far flakes drift behind application windows (optional)
/// and never accumulate; mid and near flakes land and accumulate.
pub const LAYER_FAR: u8 = 0;
pub const LAYER_MID: u8 = 1;
pub const LAYER_NEAR: u8 = 2;

/// Sprite indices in the flake atlas (see `render::atlas`).
pub mod sprite {
    pub const DOT: u8 = 0;
    pub const DOT_SMALL: u8 = 1;
    pub const BOKEH: u8 = 2;
    pub const CRYSTAL_A: u8 = 3;
    pub const CRYSTAL_B: u8 = 4;
    pub const CRYSTAL_C: u8 = 5;
    pub const CLUMP: u8 = 6;
    pub const STAR: u8 = 7;
    pub const PUFF: u8 = 8;
    pub const GLINT: u8 = 9;
    pub const CRYSTAL_D: u8 = 10;
    pub const FLUFF: u8 = 11;
    pub const RAIN: u8 = 12;
    pub const DROP: u8 = 13;
}

#[derive(Clone, Copy, Debug)]
pub struct Flake {
    pub pos: Vec2,
    pub vel: Vec2,
    /// Visual radius in world units.
    pub size: f32,
    pub layer: u8,
    pub sprite: u8,
    pub phase: f32,
    pub sway_amp: f32,
    pub sway_freq: f32,
    pub alpha: f32,
    pub rot: f32,
    pub spin: f32,
    /// Terminal fall speed.
    pub fall: f32,
    /// Far flakes fade out approaching this y.
    pub end_y: f32,
    pub scale: f32,
    /// 0 = normal, 1..=3 = sparkle colour variants.
    pub sparkle: u8,
    pub age: f32,
    /// Fade-in at spawn and fade-out when blown away.
    pub fade: f32,
    /// Raindrop (or sleet pellet) instead of a snowflake.
    pub rain: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebrisKind {
    /// A clump of accumulated snow; deposits on landing.
    Chunk,
    /// Small thrown snow; deposits on landing.
    Spray,
    /// Powder; never deposits, fades out.
    Puff,
    /// Liquid water drop (runs down window glass, then falls).
    Drop,
    /// Shard of ice (from icicles / frozen puddles).
    Ice,
}

#[derive(Clone, Copy, Debug)]
pub struct Debris {
    pub pos: Vec2,
    pub vel: Vec2,
    /// Snow area carried (deposited on landing).
    pub area: f32,
    /// Visual radius.
    pub r: f32,
    pub kind: DebrisKind,
    pub life: f32,
    pub max_life: f32,
    pub rot: f32,
    pub spin: f32,
    /// Surface to ignore while `ignore_t > 0` (where it came from).
    pub src: u64,
    pub ignore_t: f32,
    /// Falls through everything (quit / clear-all).
    pub no_land: bool,
    /// Flies "into the distance": shrinks and fades, never lands.
    pub into_depth: bool,
    pub seed: u32,
    /// Density of the snow carried (0 = use the landing surface's fresh snow).
    pub dens: f32,
}

/// Spawn rate at intensity 1 for a 1920 DIP-wide strip (flakes/second).
const BASE_RATE: f32 = 120.0;
/// Area deposited per landed flake (DIP²) at accumulation 1, density 1.
const K_DEPOSIT: f32 = 2.6;

impl World {
    pub(crate) fn spawn_flakes(&mut self, dt: f32) {
        if !self.snowing {
            return;
        }
        let p = self.weather.current;
        let cap = (self.cfg.performance.max_particles as f32 * self.quality.max(0.15)) as usize;
        if self.flakes.len() >= cap {
            return;
        }
        let wind = self.weather.wind;
        let quality = self.quality;
        let n_sky = self.sky.len();
        for si in 0..n_sky {
            let seg = self.sky[si];
            let width_dip = (seg.x1 - seg.x0) / seg.scale;
            let rate = BASE_RATE * p.intensity * p.density * quality * width_dip / 1920.0;
            // Strong wind: part of the snow enters from the upwind side.
            let mean_fall = 60.0;
            let side_frac = (wind.abs() / (wind.abs() + mean_fall * 2.2)).clamp(0.0, 0.75);
            let top_rate = rate * (1.0 - side_frac);
            self.sky[si].acc += top_rate * dt;
            let margin = (wind * seg.height / mean_fall * 0.35 * seg.scale).clamp(-seg.height * 2.0, seg.height * 2.0);
            while self.sky[si].acc >= 1.0 {
                self.sky[si].acc -= 1.0;
                let (a, b) = if margin < 0.0 { (seg.x0, seg.x1 - margin) } else { (seg.x0 - margin, seg.x1) };
                let x = self.rng.range(a, b);
                let y = seg.y - self.rng.range(4.0, 30.0) * seg.scale;
                self.spawn_flake(v2(x, y), seg.scale, seg.y, seg.height);
            }
            if side_frac > 0.01 {
                self.side_acc += rate * side_frac * dt;
                while self.side_acc >= 1.0 {
                    self.side_acc -= 1.0;
                    // Spawn just outside the upwind edge, if no monitor continues there.
                    let ex = if wind > 0.0 { seg.x0 - 6.0 * seg.scale } else { seg.x1 + 6.0 * seg.scale };
                    let y = seg.y + self.rng.range(0.0, seg.height * 0.95);
                    if self.in_any_monitor(v2(ex, y)) {
                        continue;
                    }
                    self.spawn_flake(v2(ex, y), seg.scale, seg.y, seg.height);
                }
            }
        }
    }

    fn spawn_flake(&mut self, pos: Vec2, scale: f32, top: f32, height: f32) {
        let p = self.weather.current;
        let r = self.rng.f32();
        let layer = if r < 0.40 {
            LAYER_FAR
        } else if r < 0.82 {
            LAYER_MID
        } else {
            LAYER_NEAR
        };
        let rng = &mut self.rng;
        let (mut size, mut fall, alpha, sprite, sway) = match layer {
            LAYER_FAR => (
                rng.pow_range(0.45, 1.0, 1.4),
                rng.range(18.0, 34.0),
                rng.range(0.30, 0.6),
                if rng.chance(0.6) { crate::particles::sprite::DOT_SMALL } else { crate::particles::sprite::DOT },
                rng.range(4.0, 10.0),
            ),
            LAYER_MID => {
                let crystal = rng.chance(0.12);
                (
                    if crystal { rng.range(1.8, 2.8) } else { rng.pow_range(0.8, 1.8, 1.3) },
                    rng.range(36.0, 66.0),
                    rng.range(0.62, 0.92),
                    if crystal {
                        [sprite::CRYSTAL_A, sprite::CRYSTAL_B, sprite::CRYSTAL_C, sprite::CRYSTAL_D][rng.range_i(0, 4) as usize]
                    } else if rng.chance(0.35) {
                        sprite::FLUFF
                    } else {
                        sprite::DOT
                    },
                    rng.range(6.0, 18.0),
                )
            }
            _ => {
                let crystal = rng.chance(0.3);
                (
                    if crystal { rng.range(2.6, 4.2) } else { rng.pow_range(1.4, 2.8, 1.2) },
                    rng.range(58.0, 104.0),
                    rng.range(0.75, 1.0),
                    if crystal {
                        [sprite::CRYSTAL_A, sprite::CRYSTAL_B, sprite::CRYSTAL_C, sprite::CRYSTAL_D][rng.range_i(0, 4) as usize]
                    } else if rng.chance(0.15) {
                        sprite::BOKEH
                    } else {
                        sprite::FLUFF
                    },
                    rng.range(10.0, 26.0),
                )
            }
        };
        let temp = (p.temperature + self.cfg.thermostat).clamp(-30.0, 25.0);
        let precip = crate::thermal::precip_for(temp);
        let rain = match precip {
            crate::thermal::Precip::Snow => false,
            crate::thermal::Precip::Sleet => rng.chance(0.55),
            crate::thermal::Precip::Rain => true,
        };
        size *= p.flake_size * crate::thermal::flake_size_factor(temp);
        fall *= p.gravity * p.flake_size.sqrt().clamp(0.7, 1.4);
        let (sprite, mut size, fall) = if rain { (sprite::RAIN, rng.range(0.7, 1.3) * if layer == LAYER_FAR { 0.6 } else { 1.0 }, fall * rng.range(7.0, 10.0)) } else { (sprite, size, fall) };
        let mut sparkle = 0;
        let mut spr = sprite;
        if p.sparkle > 0.01 && layer != LAYER_FAR && rng.chance(p.sparkle * 0.14) {
            sparkle = 1 + rng.range_i(0, 3) as u8;
            spr = sprite::STAR;
            size *= 1.3;
        }
        let end_y = top + height * rng.range(0.55, 1.02);
        let f = Flake {
            pos,
            vel: v2(self.weather.wind * 0.5 * scale, fall * scale * 0.6),
            size: size * scale,
            layer,
            sprite: spr,
            phase: rng.range(0.0, std::f32::consts::TAU),
            sway_amp: sway * scale,
            sway_freq: rng.range(0.5, 1.4),
            alpha,
            rot: rng.range(0.0, std::f32::consts::TAU),
            spin: rng.range(-1.2, 1.2),
            fall: fall * scale,
            end_y,
            scale,
            sparkle: if rain { 0 } else { sparkle },
            age: 0.0,
            fade: 0.0,
            rain,
        };
        self.flakes.push(f);
    }

    pub(crate) fn update_flakes(&mut self, dt: f32) {
        let wind = self.weather.wind;
        let t = self.weather.time;
        let acc = self.weather.current.accumulation;
        let density = self.weather.current.density.max(0.1);
        let interaction = self.weather.current.interaction;
        let cursor = self.cursor;
        let wake = self.cfg.interaction.flake_wake && cursor.valid && cursor.vel.len_sq() > 400.0;
        let quitting = self.quitting.is_some();
        let bounds = self.bounds;
        // Snow settling on the mouse pointer.
        let catch = self.cfg.interaction.cursor_snow && cursor.valid && !quitting && self.grab.is_none();
        let cs = if cursor.valid { self.scale_at(cursor.pos) } else { 1.0 };
        let cap_max = 110.0 * cs * cs;
        let cap_h = (self.cursor_snow / (11.0 * cs)).max(0.0) + 2.5 * cs;
        let cursor_room = catch && self.cursor_snow < cap_max;
        let mut caught = 0.0f32;
        let mut wet: Vec<(usize, f32, f32, f32)> = Vec::new();
        let mut puffs: Vec<(f32, f32, f32)> = Vec::new();
        let puff_q = if self.debris.len() < 1500 { self.quality } else { 0.0 };
        // Windows being dragged push the air (and the flakes in it) along.
        let movers: Vec<(Rect, Vec2)> = self.surfaces.iter().filter(|s| s.is_occluder() && s.vel.len() > 150.0 * s.scale).map(|s| (s.rect.inset(-90.0 * s.scale), s.vel)).collect();
        let mut flakes = std::mem::take(&mut self.flakes);
        let mut i = 0;
        while i < flakes.len() {
            let f = &mut flakes[i];
            f.age += dt;
            f.fade = (f.fade + dt * 2.5).min(1.0);
            let wind_k = match f.layer {
                LAYER_FAR => 0.45,
                LAYER_MID => 0.78,
                _ => 1.0,
            };
            let (tx, ty) = self.weather.turbulence_at(f.pos.x, f.pos.y);
            let sway_v = (t * f.sway_freq + f.phase).cos() * f.sway_amp * f.sway_freq;
            let target = v2(wind * wind_k * f.scale + tx * f.scale + sway_v, f.fall + ty * f.scale);
            let drag = match f.layer {
                LAYER_FAR => 3.0,
                LAYER_MID => 2.4,
                _ => 1.8,
            };
            f.vel.x = approach(f.vel.x, target.x, drag, dt);
            f.vel.y = approach(f.vel.y, target.y, drag, dt);
            if wake && f.layer != LAYER_FAR {
                let d = f.pos - cursor.pos;
                let r = 85.0 * f.scale;
                let d2 = d.len_sq();
                if d2 < r * r && d2 > 0.5 {
                    let dist = d2.sqrt();
                    let fall = 1.0 - dist / r;
                    let n = d * (1.0 / dist);
                    // Vortex shedding: flakes curl around the pointer path,
                    // spinning in opposite senses on either side of it.
                    let side = (cursor.vel.x * d.y - cursor.vel.y * d.x).signum();
                    let tangential = n.perp() * (side * cursor.vel.len() * 0.9);
                    let push = (cursor.vel * 1.5 + tangential) * (fall * fall * dt * interaction * 2.0) + n * (fall * 240.0 * f.scale * dt);
                    f.vel += push;
                }
            }
            for (r, mv) in movers.iter() {
                if r.contains(f.pos) {
                    let k = (5.0 * dt).min(1.0) * 0.7;
                    f.vel += (*mv - f.vel) * k;
                }
            }
            let prev = f.pos;
            f.pos += f.vel * dt;
            f.rot += f.spin * dt;

            let mut remove = false;
            if f.layer == LAYER_FAR {
                if f.pos.y > f.end_y {
                    f.alpha -= dt * 1.6;
                    if f.alpha <= 0.0 {
                        remove = true;
                    }
                }
            } else if !quitting {
                if cursor_room && f.vel.y > 0.0 {
                    let rel = f.pos - cursor.pos;
                    // Settles on the upper edge of the arrow pointer.
                    if rel.x > -4.0 * cs && rel.x < 16.0 * cs && rel.y > rel.x * 0.85 - cap_h - 5.0 * cs && rel.y < rel.x * 0.85 + 2.0 * cs {
                        let size_k = (f.size / (1.6 * f.scale)).clamp(0.3, 3.0);
                        caught += K_DEPOSIT * acc / density * f.scale * f.scale * size_k * 3.0;
                        flakes.swap_remove(i);
                        continue;
                    }
                }
                if let Some((si, top)) = find_landing(&self.surfaces, f.pos.x, prev.y, f.pos.y, None) {
                    if f.rain {
                        wet.push((si, f.pos.x, top, f.scale));
                    } else {
                        let s = &mut self.surfaces[si];
                        let lx = f.pos.x - s.rect.x;
                        let size_k = (f.size / (1.6 * f.scale)).clamp(0.3, 3.0);
                        let area = K_DEPOSIT * acc / density * f.scale * f.scale * size_k;
                        s.hf.deposit(lx, area, (f.size * 1.2).max(CELL), s.max_depth);
                        s.quiet = 0.0;
                        // Now and then a flake landing in deep powder kicks up a tiny puff.
                        let p = if f.layer == LAYER_NEAR { 0.07 } else { 0.025 } * puff_q;
                        if p > 0.0 && self.rng.f32() < p {
                            if let Some(c) = s.hf.cell_of(lx) {
                                if s.hf.h[c] > 6.0 * f.scale && s.snow_state(c).powder > 0.5 {
                                    puffs.push((f.pos.x, top, f.scale));
                                }
                            }
                        }
                    }
                    remove = true;
                }
            }
            if !remove {
                let p = f.pos;
                let out_of_bounds = p.y > bounds.bottom() + 40.0 || p.x < bounds.left() - 400.0 || p.x > bounds.right() + 400.0 || p.y < bounds.top() - 400.0;
                // Between monitors of different sizes there is no screen to land on.
                let off_screen = f.age > 0.5 && !in_monitors(&self.monitors, p, 60.0 * f.scale);
                remove = out_of_bounds || off_screen;
            }
            if remove {
                flakes.swap_remove(i);
            } else {
                i += 1;
            }
        }
        self.flakes = flakes;
        for (si, x, top, scale) in wet {
            let area = K_DEPOSIT * acc / density * scale * scale * 0.5;
            self.wet_surface(si, x, area, 3.0 * scale);
            if self.rng.chance(0.25) {
                for _ in 0..2 {
                    self.debris.push(Debris {
                        pos: v2(x, top - 1.0),
                        vel: v2(self.rng.range(-50.0, 50.0), -self.rng.range(40.0, 110.0)) * scale,
                        area: 0.0,
                        r: 0.8 * scale,
                        kind: DebrisKind::Puff,
                        life: 0.2,
                        max_life: 0.2,
                        rot: 0.0,
                        spin: 0.0,
                        src: 0,
                        ignore_t: 0.0,
                        no_land: true,
                        into_depth: false,
                        seed: 1,
                        dens: 0.0,
                    });
                }
            }
        }
        for (x, top, scale) in puffs {
            let life = self.rng.range(0.25, 0.5);
            self.debris.push(Debris {
                pos: v2(x, top - 1.0 * scale),
                vel: v2(self.rng.range(-25.0, 25.0), -self.rng.range(15.0, 45.0)) * scale,
                area: 0.0,
                r: self.rng.range(0.8, 1.6) * scale,
                kind: DebrisKind::Puff,
                life,
                max_life: life,
                rot: 0.0,
                spin: 0.0,
                src: 0,
                ignore_t: 0.0,
                no_land: true,
                into_depth: false,
                seed: 5,
                dens: 0.0,
            });
        }
        if caught > 0.0 {
            self.cursor_snow = (self.cursor_snow + caught).min(cap_max);
        }
    }

    /// Create one or more chunks from an area of snow.
    pub(crate) fn spawn_chunks(&mut self, c: ChunkSpawn, no_land: bool) {
        if c.area <= 0.0 {
            return;
        }
        let max_r = 11.0 * c.scale;
        let max_area = std::f32::consts::PI * max_r * max_r;
        let n = ((c.area / max_area).ceil() as usize).clamp(1, 6);
        let per = c.area / n as f32;
        for k in 0..n {
            if self.debris.len() > 2400 {
                // Too much debris: put the snow straight back where it lands.
                break;
            }
            let r = (per / std::f32::consts::PI).sqrt().clamp(1.5 * c.scale, max_r);
            let jitter = v2(self.rng.range(-3.0, 3.0), -(k as f32) * r * 1.2) * c.scale.max(1.0);
            let d = Debris {
                pos: v2(c.x, c.y) + jitter,
                vel: c.vel + v2(self.rng.range(-25.0, 25.0), self.rng.range(-40.0, 5.0)) * c.scale,
                area: per,
                r,
                kind: if r < 3.0 * c.scale { DebrisKind::Spray } else { DebrisKind::Chunk },
                life: 30.0,
                max_life: 30.0,
                rot: self.rng.range(0.0, std::f32::consts::TAU),
                spin: self.rng.range(-3.0, 3.0),
                src: c.src,
                ignore_t: 0.12,
                no_land,
                into_depth: false,
                seed: self.rng.next_u32(),
                dens: c.dens,
            };
            self.debris.push(d);
        }
    }

    /// Small decorative powder burst.
    pub fn spawn_puffs(&mut self, at: Vec2, n: usize, speed: f32, scale: f32) {
        for _ in 0..n {
            if self.debris.len() > 2600 {
                return;
            }
            let a = self.rng.range(-std::f32::consts::PI, 0.0);
            let s = self.rng.range(0.3, 1.0) * speed * scale;
            let life = self.rng.range(0.35, 0.9);
            self.debris.push(Debris {
                pos: at + v2(self.rng.range(-4.0, 4.0), self.rng.range(-3.0, 1.0)) * scale,
                vel: v2(a.cos() * s, a.sin() * s * 0.8),
                area: 0.0,
                r: self.rng.range(1.5, 4.0) * scale,
                kind: DebrisKind::Puff,
                life,
                max_life: life,
                rot: 0.0,
                spin: 0.0,
                src: 0,
                ignore_t: 0.0,
                no_land: true,
                into_depth: false,
                seed: self.rng.next_u32(),
                dens: 0.0,
            });
        }
    }

    /// The puff where something thrown crosses the side of the desktop: a
    /// soft swirl of powder streaming in from the edge point `at`
    /// (`inward` -1 or +1), spread along the edge over `half` either side
    /// of it, so the crossing reads on both sides.
    pub fn spawn_wrap_puff(&mut self, at: Vec2, inward: f32, half: f32, n: usize, scale: f32) {
        for k in 0..n {
            if self.debris.len() > 2600 {
                return;
            }
            let f = (k as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let a = self.rng.range(-1.1, 1.1);
            let sp = self.rng.range(50.0, 170.0) * scale;
            let life = self.rng.range(0.4, 0.95);
            let along = f * half * 0.9 + self.rng.range(-2.0, 2.0) * scale;
            self.debris.push(Debris {
                pos: at + v2(inward * self.rng.range(1.0, 7.0) * scale, along),
                // Fanning out of the edge, curling away from the middle.
                vel: v2(inward * a.cos().abs() * sp, a.sin() * sp * 0.6 + f * 40.0 * scale),
                area: 0.0,
                r: self.rng.range(2.0, 4.5) * scale,
                kind: DebrisKind::Puff,
                life,
                max_life: life,
                rot: 0.0,
                spin: 0.0,
                src: 0,
                ignore_t: 0.0,
                no_land: true,
                into_depth: false,
                seed: self.rng.next_u32(),
                dens: 0.0,
            });
        }
    }

    /// A falling shard of ice.
    pub fn spawn_ice(&mut self, at: Vec2, area: f32, scale: f32, vel: Vec2) {
        if self.debris.len() > 2600 {
            return;
        }
        let r = ((area / std::f32::consts::PI).sqrt()).clamp(1.5 * scale, 7.0 * scale);
        self.debris.push(Debris {
            pos: at,
            vel: vel + v2(self.rng.range(-30.0, 30.0), self.rng.range(-20.0, 10.0)) * scale,
            area,
            r,
            kind: DebrisKind::Ice,
            life: 30.0,
            max_life: 30.0,
            rot: self.rng.range(0.0, std::f32::consts::TAU),
            spin: self.rng.range(-6.0, 6.0),
            src: 0,
            ignore_t: 0.1,
            no_land: false,
            into_depth: false,
            seed: self.rng.next_u32(),
            dens: 0.0,
        });
    }

    /// Thrown snow (plow spray, sweeping, snowblower). Deposits on landing
    /// unless `into_depth`.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_spray(&mut self, at: Vec2, vel: Vec2, area: f32, scale: f32, src: u64, into_depth: bool) {
        if self.debris.len() > 2600 {
            return;
        }
        let r = ((area / std::f32::consts::PI).sqrt()).clamp(1.0 * scale, 4.0 * scale);
        let life = if into_depth { self.rng.range(0.7, 1.3) } else { 20.0 };
        self.debris.push(Debris {
            pos: at,
            vel,
            area,
            r,
            kind: DebrisKind::Spray,
            life,
            max_life: life,
            rot: 0.0,
            spin: 0.0,
            src,
            ignore_t: 0.08,
            no_land: into_depth,
            into_depth,
            seed: self.rng.next_u32(),
            dens: 0.0,
        });
    }

    /// Thrown snow of a known density (`dens` 0 = the landing surface's
    /// fresh snow), so the mass it carries lands again.
    pub(crate) fn spawn_snow(&mut self, at: Vec2, vel: Vec2, area: f32, scale: f32, dens: f32) {
        let n = self.debris.len();
        self.spawn_spray(at, vel, area, scale, 0, false);
        if self.debris.len() > n {
            if let Some(d) = self.debris.last_mut() {
                d.dens = dens;
            }
        }
    }

    pub(crate) fn update_debris(&mut self, dt: f32) {
        let wind = self.weather.wind;
        let quitting = self.quitting.is_some();
        let bounds = self.bounds;
        let mut debris = std::mem::take(&mut self.debris);
        let mut landed: Vec<(usize, f32, f32, f32, f32, DebrisKind, f32)> = Vec::new();
        let surfaces_snapshot: Vec<(u64, f32)> = self.surfaces.iter().filter(|s| s.is_occluder()).map(|s| (s.id, s.rect.bottom())).collect();
        let mut i = 0;
        while i < debris.len() {
            let d = &mut debris[i];
            let mut remove = false;
            if d.kind == DebrisKind::Chunk && d.ignore_t > 1e8 {
                // A block of a slab avalanche sliding down its ledge.
                match slide_on(&self.surfaces, d, dt, quitting) {
                    Slide::Riding => {
                        i += 1;
                        continue;
                    }
                    Slide::Stalled(si) => {
                        landed.push((si, d.pos.x, d.area, d.r, 0.0, DebrisKind::Spray, d.dens));
                        debris.swap_remove(i);
                        continue;
                    }
                    Slide::Off => {
                        // Over the edge: from here on it falls like any chunk.
                        d.ignore_t = 0.15;
                        d.vel.y = d.vel.y.max(0.0);
                        d.spin = d.vel.x.signum() * self.rng.range(1.5, 4.0);
                        d.life = 30.0;
                    }
                }
            }
            if d.kind == DebrisKind::Drop && d.ignore_t > 1e8 {
                // Trickling down window glass: slow, wobbly, gathering speed.
                let glass = surfaces_snapshot.iter().find(|(id, _)| *id == d.src).map(|(_, b)| *b);
                match glass {
                    Some(bottom) if d.pos.y < bottom.min(d.life) => {
                        d.spin += dt * 3.0;
                        d.vel.y = (d.vel.y + dt * 6.0).min(160.0);
                        d.pos.x += d.spin.sin() * 6.0 * dt;
                        d.pos.y += d.vel.y * dt;
                        i += 1;
                        continue;
                    }
                    _ => {
                        d.ignore_t = 0.05;
                        d.src = 0;
                    }
                }
            }
            match d.kind {
                DebrisKind::Puff => {
                    d.life -= dt;
                    d.vel.x = approach(d.vel.x, wind * 0.4, 2.0, dt);
                    d.vel.y = approach(d.vel.y, 15.0, 3.0, dt);
                    d.pos += d.vel * dt;
                    d.r += dt * 4.0;
                    remove = d.life <= 0.0;
                }
                _ => {
                    let scale = (d.r / 6.0).clamp(0.5, 2.0);
                    let _ = scale;
                    d.vel.y += GRAVITY * dt * if d.kind == DebrisKind::Spray { 0.8 } else { 1.0 };
                    if d.kind == DebrisKind::Drop && d.vel.y > 700.0 {
                        d.vel.y = 700.0;
                    }
                    d.vel.x = approach(d.vel.x, wind * 0.12, 0.5, dt);
                    if d.vel.y > 900.0 {
                        d.vel.y = 900.0;
                    }
                    let prev = d.pos;
                    d.pos += d.vel * dt;
                    d.rot += d.spin * dt;
                    d.ignore_t -= dt;
                    if d.into_depth {
                        d.life -= dt;
                        d.r *= 1.0 - dt * 0.9;
                        remove = d.life <= 0.0;
                    } else if !d.no_land && !quitting {
                        let ignore = if d.ignore_t > 0.0 { Some(d.src) } else { None };
                        if let Some((si, _top)) = find_landing(&self.surfaces, d.pos.x, prev.y, d.pos.y + d.r * 0.3, ignore) {
                            landed.push((si, d.pos.x, d.area, d.r, d.vel.y, d.kind, d.dens));
                            remove = true;
                        }
                    }
                    // Thrown snow loops round the sides of the desktop
                    // like everything thrown (and is not lost off-screen).
                    if !remove && !quitting && !d.no_land && matches!(d.kind, DebrisKind::Chunk | DebrisKind::Spray) {
                        if let Some(c) = self.wrap_crossing(d.pos, d.vel.x, d.r + 2.0) {
                            d.pos += c.shift;
                        }
                    }
                    if d.pos.y > bounds.bottom() + 60.0 || d.pos.x < bounds.left() - 300.0 || d.pos.x > bounds.right() + 300.0 {
                        remove = true;
                    }
                }
            }
            if remove {
                debris.swap_remove(i);
            } else {
                i += 1;
            }
        }
        self.debris = debris;
        for (si, x, area, r, vy, kind, dens) in landed {
            if kind == DebrisKind::Drop || kind == DebrisKind::Ice {
                let scale = self.surfaces[si].scale;
                let top = self.surfaces[si].snow_top_at(x).unwrap_or(self.surfaces[si].rect.y);
                if kind == DebrisKind::Drop {
                    self.wet_surface(si, x, area, (r * 2.5).max(CELL));
                    self.emit_limited(sfx::DRIP, 0.07, 0.0, Event::Drip { x });
                    for _ in 0..3 {
                        let a = self.rng.range(-2.7, -0.4);
                        let sp = self.rng.range(40.0, 120.0) * scale;
                        self.debris.push(Debris {
                            pos: v2(x, top - 1.0),
                            vel: v2(a.cos() * sp, a.sin() * sp),
                            area: 0.0,
                            r: 0.7 * scale,
                            kind: DebrisKind::Puff,
                            life: 0.25,
                            max_life: 0.25,
                            rot: 0.0,
                            spin: 0.0,
                            src: 0,
                            ignore_t: 0.0,
                            no_land: true,
                            into_depth: false,
                            seed: 2,
                            dens: 0.0,
                        });
                    }
                } else {
                    let t = self.temperature();
                    let s = &mut self.surfaces[si];
                    let lx = x - s.rect.x;
                    if t < 0.0 {
                        s.ice.deposit(lx, area, r * 1.5, 30.0 * scale);
                    } else {
                        s.water.deposit(lx, area * 0.9, r * 1.5, 20.0 * scale);
                    }
                    self.emit_limited(sfx::CRUNCH, 0.05, 0.25, Event::Crunch { amount: 0.25, x });
                }
                let _ = vy;
                continue;
            }
            self.land_snow(si, x, area, r, vy, kind, dens);
        }
    }

    /// Snow debris arriving on a surface. Spray simply settles. A chunk
    /// depends on what it hits and what it is made of: in deep, dry powder
    /// it bursts into spray and a puff of powder and punches a little
    /// crater; a wet, sticky clump splats and sticks as a lump; anything
    /// else lands with a soft plop. Mass is conserved throughout (snow
    /// thrown up as spray lands again).
    fn land_snow(&mut self, si: usize, x: f32, area: f32, r: f32, vy: f32, kind: DebrisKind, dens: f32) {
        let t_air = self.temperature();
        let room = self.debris.len() < 1800;
        let (st, h, scale, fresh, cap, lx) = {
            let s = &self.surfaces[si];
            let lx = x - s.rect.x;
            let i = s.hf.cell_of(lx).unwrap_or(0).min(s.hf.len().saturating_sub(1));
            (s.snow_state(i), s.hf.h.get(i).copied().unwrap_or(0.0), s.scale, s.hf.fresh, s.max_depth * 1.15, lx)
        };
        let dens = if dens > 0.0 { dens } else { fresh };
        let chunk = kind == DebrisKind::Chunk && r >= 2.5 * scale;
        if !chunk {
            self.settle_snow(si, lx, area, r * 1.7, cap, dens);
            return;
        }
        // How hard it hits (1 = a clump that fell about half a screen).
        let e = (vy / 700.0).clamp(0.0, 1.6);
        // Sticky: dense clumps, and anything at the melting point.
        let wet = smoothstep(0.24, 0.38, dens).max(((t_air + 1.5) / 1.5).clamp(0.0, 1.0) * smoothstep(0.15, 0.26, dens));
        let size = r / (10.0 * scale);
        // Snow thrown up again: volume, density, speed, spread (1 = all
        // around, small = low and sideways).
        let mut thrown: Vec<(f32, f32, f32, f32)> = Vec::new();
        let mut puffs = 2 + (size * 3.0) as usize;
        let mut puff_speed = 60.0 + vy * 0.08;
        let plop;
        if st.powder > 0.35 && h > 3.0 * scale && wet < 0.6 && room {
            // Burst: the clump breaks up and blasts powder out of a crater.
            let burst = (0.25 + 0.35 * st.powder) * (1.0 - wet) * (0.4 + 0.6 * e.min(1.0));
            self.settle_snow(si, lx, area * (1.0 - burst), r * 1.3, cap, dens);
            thrown.push((area * burst, dens, 160.0 + vy * 0.2, 1.0));
            let s = &mut self.surfaces[si];
            let depth = (r * (0.35 + 0.45 * e)).min(h * 0.7);
            let (vol, d) = s.hf.crater(lx, r * 1.15, depth, 0.5, cap);
            thrown.push((vol, d, 130.0 + vy * 0.15, 1.0));
            puffs += 3 + (size * 4.0) as usize;
            puff_speed *= 1.6;
            plop = (size * (0.45 + 0.4 * e)).clamp(0.06, 0.8);
        } else if wet >= 0.5 {
            // Splat: a wet clump flattens a little, sticks where it hits and
            // packs the snow underneath.
            let s = &mut self.surfaces[si];
            if h > 1.0 * scale {
                s.hf.compact(lx - r * 0.8, lx + r * 0.8, 1.0 - 0.18 * e.min(1.0), 0.0);
            }
            let splash = if room { 0.1 + 0.08 * e.min(1.0) } else { 0.0 };
            self.settle_snow(si, lx, area * (1.0 - splash), r * 0.95, cap, dens);
            thrown.push((area * splash, dens, 110.0 + vy * 0.1, 0.35));
            puffs = 1 + (size * 1.5) as usize;
            plop = (size * (0.6 + 0.4 * e)).clamp(0.1, 1.0);
        } else {
            self.settle_snow(si, lx, area, r * 1.6, cap, dens);
            if e > 0.6 && h > 4.0 * scale && room {
                // A heavy clump still leaves a dent.
                let s = &mut self.surfaces[si];
                let (vol, d) = s.hf.crater(lx, r * 0.9, r * 0.25 * e, 0.3, cap);
                thrown.push((vol, d, 100.0 + vy * 0.1, 0.8));
            }
            plop = (size * (0.4 + 0.4 * e)).clamp(0.05, 0.8);
        }
        let top = {
            let s = &mut self.surfaces[si];
            s.quiet = 0.0;
            s.rect.y - s.hf.height_at(lx)
        };
        for (vol, d, speed, spread) in thrown {
            if vol <= 0.0 {
                continue;
            }
            if vol <= 0.5 * scale * scale {
                // Too little to fly: it just stays.
                self.settle_snow(si, lx, vol, r, cap, d);
                continue;
            }
            let n = ((vol / (5.0 * scale * scale)) as usize).clamp(2, 8);
            for _ in 0..n {
                let side = if spread < 0.5 { self.rng.sign() * 1.1 } else { 0.0 };
                let a = -std::f32::consts::FRAC_PI_2 + self.rng.range(-1.25, 1.25) * spread.max(0.2) + side;
                let sp = self.rng.range(0.45, 1.0) * speed * scale;
                let at = v2(x + self.rng.range(-0.6, 0.6) * r, top - 1.0 * scale);
                self.spawn_spray(at, v2(a.cos() * sp, a.sin() * sp), vol / n as f32, scale, 0, false);
                if let Some(db) = self.debris.last_mut() {
                    db.dens = d;
                }
            }
        }
        self.spawn_puffs(v2(x, top), puffs.min(14), puff_speed, scale);
        self.emit_limited(sfx::PLOP, 0.06, plop, Event::Plop { amount: plop, x });
        if r > 8.0 * scale && vy > 500.0 {
            let amount = (size * (vy / 900.0)).clamp(0.1, 1.0);
            self.events.push(Event::Thud { amount, x });
        }
    }

    /// Put snow down on surface `si` at local x; what does not fit is
    /// spread wider instead of being lost.
    fn settle_snow(&mut self, si: usize, lx: f32, area: f32, radius: f32, cap: f32, dens: f32) {
        let s = &mut self.surfaces[si];
        let over = s.hf.deposit_dens(lx, area, radius, cap, dens);
        if over > 0.0 {
            s.hf.deposit_dens(lx, over, radius * 4.0 + 20.0 * s.scale, cap * 1.3, dens);
        }
        s.quiet = 0.0;
    }
}

/// What a sliding slab block did this frame.
enum Slide {
    Riding,
    /// Came to rest on surface index `.0`: it settles there.
    Stalled(usize),
    /// Left its surface (over the edge, or the surface went away).
    Off,
}

/// Move a slab block along the snow of its source surface: it is pushed
/// out towards the open edge, speeds up downhill, rides the remaining bed
/// and follows the window if it is dragged.
fn slide_on(surfaces: &[crate::surfaces::Surface], d: &mut Debris, dt: f32, quitting: bool) -> Slide {
    if quitting {
        return Slide::Off;
    }
    let Some((si, s)) = surfaces.iter().enumerate().find(|(_, s)| s.id == d.src && s.active()) else {
        return Slide::Off;
    };
    d.pos += s.moved;
    let lx = d.pos.x - s.rect.x;
    if lx < 0.0 || lx >= s.hf.width() {
        return Slide::Off;
    }
    let dir = if d.vel.x < 0.0 { -1.0 } else { 1.0 };
    // Downhill (in the direction of travel) speeds it up, uphill brakes.
    let slope = s.hf.slope_at(lx) * dir;
    let push = GRAVITY * (0.22 - 0.7 * slope).clamp(-0.3, 0.9);
    d.vel.x += dir * push * dt;
    d.vel.x *= 1.0 - (0.8 * dt).min(0.5);
    d.vel.x = d.vel.x.clamp(-700.0 * s.scale, 700.0 * s.scale);
    d.life -= dt;
    if d.vel.x * dir < 8.0 * s.scale || d.life <= 0.0 {
        return Slide::Stalled(si);
    }
    d.pos.x += d.vel.x * dt;
    let lx = (d.pos.x - s.rect.x).clamp(0.0, s.hf.width() - 0.01);
    d.pos.y = s.rect.y - s.solid_at(lx) - d.r * 0.75;
    d.vel.y = d.vel.x.abs() * (-slope).max(0.0) * 0.5;
    d.rot = approach(d.rot, (-s.hf.slope_at(lx)).atan(), 8.0, dt);
    Slide::Riding
}

#[inline]
fn in_monitors(monitors: &[crate::surfaces::MonitorInfo], p: Vec2, margin: f32) -> bool {
    monitors.iter().any(|m| p.x >= m.rect.left() - margin && p.x < m.rect.right() + margin && p.y >= m.rect.top() - margin * 4.0 && p.y < m.rect.bottom() + margin)
}

/// Find the first exposed snow surface crossed between `y0` and `y1` at `x`.
/// Returns (surface index, snow top y).
pub(crate) fn find_landing(surfaces: &[crate::surfaces::Surface], x: f32, y0: f32, y1: f32, ignore: Option<u64>) -> Option<(usize, f32)> {
    let mut best: Option<(usize, f32)> = None;
    for (i, s) in surfaces.iter().enumerate() {
        if !s.platform || s.dormant {
            continue;
        }
        if x < s.rect.x || x >= s.x1() {
            continue;
        }
        if y1 < s.rect.y - s.max_depth * 2.0 - 8.0 || y0 > s.rect.y + 1.0 {
            continue;
        }
        if ignore == Some(s.id) {
            continue;
        }
        if let Some(top) = s.snow_top_at(x) {
            if y1 >= top && y0 <= s.rect.y + 1.0 {
                match best {
                    Some((_, bt)) if bt <= top => {}
                    _ => best = Some((i, top)),
                }
            }
        }
    }
    best
}
