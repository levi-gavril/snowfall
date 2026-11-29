//! Deep snow on the ground, and the snow-clearing planes that come when it
//! gets too deep.
//!
//! With deep snow on, the ground of each monitor (desktop floor, taskbar)
//! can hold snow up to half the screen height. Blown snow on the ground is
//! treated as a view onto a wider snowfield: once a lee drift has formed at
//! the downwind wall, snow blown past it comes back in at the upwind end, so
//! the long-term cover stays level across the whole width while drifts still
//! form locally.
//!
//! When the snow at the bottom of a monitor reaches about half the screen
//! height, a small propeller plane (or a pair) flies across the top of that
//! monitor and drops snow-blasters (cartoon mini bombs that pop with a
//! burst of snow, blasting a crater and flinging the snow out as chunks;
//! part of it flies off into the distance), flame drops (fire that melts
//! the snow into water and steam) and sacks of road salt (see
//! [`crate::salt`]). Sorties repeat, with a cool-down in between, until the
//! snow is down to about a third of the screen. Everything is capped so a
//! raid stays cheap.

use crate::math::{v2, Vec2};
use crate::particles::{Debris, DebrisKind};
use crate::surfaces::{MonitorInfo, Surface, SurfaceKind};
use crate::thermal::VAPOUR;
use crate::world::{sfx, Event, World, CELL, GRAVITY};

/// Snow line (share of the screen height) that calls the planes ...
pub const START_LEVEL: f32 = 0.45;
/// ... and the one at which they stop coming.
pub const STOP_LEVEL: f32 = 1.0 / 3.0;
/// Seconds between the end of one sortie and the next over a monitor.
pub const SORTIE_COOLDOWN: f32 = 12.0;
/// Hard caps (all monitors together).
pub const MAX_PLANES: usize = 6;
pub const MAX_PAYLOADS: usize = 40;
pub const MAX_FX: usize = 280;
/// Cruise speed, DIPs/s.
const PLANE_SPEED: f32 = 290.0;
/// Payloads are light and a little draggy (cartoon physics).
const DROP_GRAVITY: f32 = GRAVITY * 0.55;
/// Share of a blast's snow that flies off into the distance.
const BLAST_AWAY: f32 = 0.4;
/// With more debris than this in the air a blast banks its snow in the rim
/// instead of throwing it.
const DEBRIS_BUDGET: usize = 1700;
/// Heat a flame drop gives off per second (melt units, × scale²).
const FLAME_POWER: f32 = 175.0;
const FLAME_LIFE: f32 = 2.6;
/// Salt in one sack (area units², × scale²).
const SACK_SALT: f32 = 260.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayloadKind {
    /// Cartoon mini bomb: pops in a burst of snow.
    Blaster,
    /// A ball of fire that keeps burning on the snow for a moment.
    Flame,
    /// A little sack of road salt that bursts open in the air.
    Salt,
}

/// A small propeller plane on a snow-clearing run.
#[derive(Clone, Debug)]
pub struct Plane {
    pub id: u32,
    pub monitor: u64,
    pub pos: Vec2,
    /// +1 flying right, -1 left.
    pub dir: f32,
    pub speed: f32,
    pub scale: f32,
    pub age: f32,
    /// Seconds before it shows up (a wingman follows its leader).
    pub delay: f32,
    /// Propeller angle.
    pub prop: f32,
    /// Nose up (+) / down (-), radians, in the flight direction.
    pub pitch: f32,
    /// Paint scheme.
    pub livery: u8,
    pub drops_left: u8,
    pub drop_t: f32,
    /// Bomb-bay doors, 0 shut .. 1 open.
    pub bay: f32,
    /// Recent tail positions, oldest first (the contrail).
    pub trail: Vec<Vec2>,
    pub(crate) trail_t: f32,
    /// Share of blasters and flame drops in the load (the rest is salt).
    pub mix: (f32, f32),
    pub cruise_y: f32,
    /// Ground span of the monitor it works on and the snow line there.
    pub x0: f32,
    pub x1: f32,
    pub ground_y: f32,
    pub entered: bool,
    pub seed: u32,
}

/// Something dropped by a plane, on its way down.
#[derive(Clone, Copy, Debug)]
pub struct Payload {
    pub kind: PayloadKind,
    pub monitor: u64,
    pub pos: Vec2,
    pub vel: Vec2,
    pub rot: f32,
    pub spin: f32,
    pub age: f32,
    pub scale: f32,
    pub seed: u32,
    /// Salt sacks burst open at this height.
    pub burst_y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FxKind {
    /// White-hot flash of a popping blaster.
    Flash,
    /// Shock ring of a blast.
    Ring,
    /// A flame drop burning on the snow (melts it).
    Fire,
    /// Glowing ember.
    Ember,
    /// Glittering bit of snow or a fuse spark.
    Spark,
    /// Dark puff of smoke.
    Smoke,
}

/// A short-lived visual effect (fires also heat the snow).
#[derive(Clone, Copy, Debug)]
pub struct Fx {
    pub kind: FxKind,
    pub pos: Vec2,
    pub vel: Vec2,
    pub r: f32,
    pub life: f32,
    pub max_life: f32,
    pub seed: u32,
    /// Fire: the surface it burns on.
    pub surface: u64,
    /// Fire: heat per second; others: unused.
    pub power: f32,
    /// Fire: boiled water waiting to show as steam.
    pub acc: f32,
}

/// What the planes keep an eye on over one monitor.
#[derive(Clone, Copy, Debug)]
pub struct SkyWatch {
    pub monitor: u64,
    /// Snow line at the bottom of the monitor (share of its height).
    pub level: f32,
    /// Planes keep coming until the snow is down to [`STOP_LEVEL`].
    pub clearing: bool,
    pub cooldown: f32,
}

#[derive(Clone, Debug, Default)]
pub struct AirOps {
    pub planes: Vec<Plane>,
    pub payloads: Vec<Payload>,
    pub fx: Vec<Fx>,
    pub skies: Vec<SkyWatch>,
    /// Sorties flown so far.
    pub sorties: u32,
    check_t: f32,
}

/// Height above which a ground surface's lee drift lets blown snow wrap
/// around to the upwind end (deep snow only; infinite otherwise).
pub fn lee_wrap_height(s: &Surface, deep: bool) -> f32 {
    if !deep || !matches!(s.kind, SurfaceKind::Floor | SurfaceKind::Taskbar) || s.walls != (true, true) {
        return f32::INFINITY;
    }
    s.hf.mean_height() * 1.12 + 10.0 * s.scale
}

/// The ground surface (desktop floor or taskbar) whose snow line a payload
/// falling at `x` from `y0` to `y1` crosses. Payloads are aimed at the
/// ground: they fall past windows (in front of them).
fn ground_hit(surfaces: &[Surface], x: f32, y0: f32, y1: f32) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, s) in surfaces.iter().enumerate() {
        if !matches!(s.kind, SurfaceKind::Floor | SurfaceKind::Taskbar) || !s.platform || s.dormant || x < s.rect.x || x >= s.x1() {
            continue;
        }
        if let Some(top) = s.snow_top_at(x) {
            if y1 >= top && y0 <= s.rect.y + 1.0 && best.map_or(true, |(_, bt)| top < bt) {
                best = Some((i, top));
            }
        }
    }
    best.map(|(i, _)| i)
}

impl World {
    /// Deepest snow the ground can hold with deep snow on: up to half the
    /// height of the monitor it lies on, measured from the monitor bottom.
    pub fn deep_snow_cap(&self, x: f32, top: f32) -> f32 {
        match self.monitor_at(v2(x, top - 1.0)) {
            Some(m) => (m.rect.h * 0.5 - (m.rect.bottom() - top)).max(0.0),
            None => 0.0,
        }
    }

    /// How high the snow at the bottom of monitor `m` reaches, as a share of
    /// the screen height (mean snow line of its ground surfaces).
    pub fn ground_level(&self, m: &MonitorInfo) -> f32 {
        let mut best: f32 = 0.0;
        for s in self.surfaces.iter() {
            if !matches!(s.kind, SurfaceKind::Floor | SurfaceKind::Taskbar) || !s.active() {
                continue;
            }
            // Only ground along the bottom of the monitor (not a taskbar
            // docked to the top or a side).
            let cx = s.rect.x + s.rect.w * 0.5;
            if cx < m.rect.left() || cx >= m.rect.right() || s.rect.y < m.rect.top() + m.rect.h * 0.5 || s.rect.y > m.rect.bottom() + 1.0 {
                continue;
            }
            let line = m.rect.bottom() - s.rect.y + s.hf.mean_height();
            best = best.max(line / m.rect.h.max(1.0));
        }
        best
    }

    /// Planes: watch the snow, fly sorties, drop things, burn and blast.
    pub(crate) fn update_aircraft(&mut self, dt: f32) {
        if !self.cfg.vehicles.planes || self.quitting.is_some() {
            let air = &mut self.air;
            air.planes.clear();
            air.payloads.clear();
            air.fx.clear();
            air.skies.clear();
            return;
        }
        self.watch_skies(dt);
        if !self.air.planes.is_empty() {
            self.fly_planes(dt);
        }
        if !self.air.payloads.is_empty() {
            self.fall_payloads(dt);
        }
        if !self.air.fx.is_empty() {
            self.update_air_fx(dt);
        }
    }

    fn watch_skies(&mut self, dt: f32) {
        let mons = &self.monitors;
        self.air.skies.retain(|w| mons.iter().any(|m| m.id == w.monitor));
        for m in mons.iter() {
            if !self.air.skies.iter().any(|w| w.monitor == m.id) {
                self.air.skies.push(SkyWatch { monitor: m.id, level: 0.0, clearing: false, cooldown: 3.0 });
            }
        }
        self.air.check_t -= dt;
        let check = self.air.check_t <= 0.0;
        if check {
            self.air.check_t = 0.5;
        }
        let mut launch: Vec<MonitorInfo> = Vec::new();
        for k in 0..self.air.skies.len() {
            let id = self.air.skies[k].monitor;
            let Some(m) = self.monitors.iter().find(|m| m.id == id).copied() else { continue };
            if check {
                let level = self.ground_level(&m);
                let w = &mut self.air.skies[k];
                w.level = level;
                if level >= START_LEVEL {
                    w.clearing = true;
                } else if level <= STOP_LEVEL {
                    w.clearing = false;
                }
            }
            let busy = self.air.planes.iter().any(|p| p.monitor == id) || self.air.payloads.iter().any(|p| p.monitor == id);
            let w = &mut self.air.skies[k];
            if busy {
                w.cooldown = w.cooldown.max(SORTIE_COOLDOWN);
            } else {
                w.cooldown -= dt;
                if w.clearing && w.cooldown <= 0.0 {
                    w.cooldown = SORTIE_COOLDOWN;
                    launch.push(m);
                }
            }
        }
        for m in launch {
            self.launch_sortie(&m);
        }
    }

    /// Send one plane, or a leader and its wingman, across monitor `m`.
    pub fn launch_sortie(&mut self, m: &MonitorInfo) {
        let level = self.ground_level(m);
        let scale = m.scale;
        let pair = level > 0.43 && self.rng.chance(0.8);
        let dir = self.rng.sign();
        let cruise = m.rect.top() + self.rng.range(58.0, 92.0) * scale;
        let ground_y = m.rect.bottom() - level * m.rect.h;
        let livery = self.rng.range_i(0, 3) as u8;
        for k in 0..(1 + usize::from(pair)) {
            if self.air.planes.len() >= MAX_PLANES {
                break;
            }
            let id = self.alloc_id();
            let x = if dir > 0.0 { m.rect.left() - 120.0 * scale } else { m.rect.right() + 120.0 * scale };
            let mix = if k == 0 { (0.55, 0.3) } else { (0.35, 0.3) };
            let drops = self.rng.range_i(7, 11) as u8;
            let seed = self.rng.next_u32();
            self.air.planes.push(Plane {
                id,
                monitor: m.id,
                pos: v2(x, cruise + k as f32 * 46.0 * scale),
                dir,
                speed: PLANE_SPEED * scale * self.rng.range(0.92, 1.08),
                scale,
                age: 0.0,
                delay: k as f32 * 0.9,
                prop: self.rng.range(0.0, std::f32::consts::TAU),
                pitch: 0.0,
                livery: (livery + k as u8) % 3,
                drops_left: drops,
                drop_t: 0.0,
                bay: 0.0,
                trail: Vec::with_capacity(40),
                trail_t: 0.0,
                mix,
                cruise_y: cruise + k as f32 * 46.0 * scale,
                x0: m.rect.left(),
                x1: m.rect.right(),
                ground_y,
                entered: false,
                seed,
            });
        }
        self.air.sorties += 1;
    }

    fn fly_planes(&mut self, dt: f32) {
        let mut planes = std::mem::take(&mut self.air.planes);
        let mut drops: Vec<Payload> = Vec::new();
        for p in planes.iter_mut() {
            if p.delay > 0.0 {
                p.delay -= dt;
                continue;
            }
            if !p.entered {
                p.entered = true;
                self.events.push(Event::Plane { x: p.pos.x });
            }
            p.age += dt;
            p.prop += dt * 62.0;
            let s = p.scale;
            let ph = p.age * 1.6 + (p.seed % 628) as f32 * 0.01;
            p.pos.x += p.dir * p.speed * dt;
            p.pos.y = p.cruise_y + ph.sin() * 6.0 * s;
            // Nose follows the gentle bob.
            p.pitch = (ph.cos() * 1.6 * 6.0 * s / p.speed).atan();
            // The contrail streams from the tail.
            p.trail_t -= dt;
            if p.trail_t <= 0.0 {
                p.trail_t = 0.035;
                let tail = p.pos + v2(-p.dir * 50.0 * s, -6.0 * s);
                if p.trail.len() >= 40 {
                    p.trail.remove(0);
                }
                p.trail.push(tail);
            }
            // Drop when what falls now lands over the monitor's ground.
            let fall = (p.ground_y - p.pos.y).max(40.0 * s);
            let t = (2.0 * fall / DROP_GRAVITY).sqrt();
            let hit_x = p.pos.x + p.dir * p.speed * 0.85 * t * 0.93;
            let over = hit_x > p.x0 + 30.0 * s && hit_x < p.x1 - 30.0 * s;
            let opening = over && p.drops_left > 0;
            p.bay = (p.bay + if opening { dt * 5.0 } else { -dt * 3.0 }).clamp(0.0, 1.0);
            p.drop_t -= dt;
            if opening && p.drop_t <= 0.0 && p.bay > 0.6 && self.air.payloads.len() + drops.len() < MAX_PAYLOADS {
                p.drops_left -= 1;
                p.drop_t = self.rng.range(0.38, 0.62);
                let r = self.rng.f32();
                let kind = if r < p.mix.0 {
                    PayloadKind::Blaster
                } else if r < p.mix.0 + p.mix.1 {
                    PayloadKind::Flame
                } else {
                    PayloadKind::Salt
                };
                let burst_y = p.ground_y - self.rng.range(140.0, 230.0) * s;
                drops.push(Payload {
                    kind,
                    monitor: p.monitor,
                    pos: p.pos + v2(-p.dir * 4.0 * s, 9.0 * s),
                    vel: v2(p.dir * p.speed * 0.85, 25.0 * s),
                    rot: 0.0,
                    spin: self.rng.range(-5.0, 5.0),
                    age: 0.0,
                    scale: s,
                    seed: self.rng.next_u32(),
                    burst_y,
                });
            }
        }
        planes.retain(|p| !p.entered || (p.dir > 0.0 && p.pos.x < p.x1 + 170.0 * p.scale) || (p.dir < 0.0 && p.pos.x > p.x0 - 170.0 * p.scale));
        planes.append(&mut self.air.planes);
        self.air.planes = planes;
        self.air.payloads.append(&mut drops);
    }

    fn fall_payloads(&mut self, dt: f32) {
        let bounds = self.bounds;
        let mut landed: Vec<(PayloadKind, usize, f32, f32)> = Vec::new();
        let mut bursts: Vec<(Vec2, Vec2, f32)> = Vec::new();
        let mut trails: Vec<Fx> = Vec::new();
        let mut payloads = std::mem::take(&mut self.air.payloads);
        let mut i = 0;
        while i < payloads.len() {
            let p = &mut payloads[i];
            p.age += dt;
            p.vel.y += DROP_GRAVITY * dt;
            p.vel.x *= 1.0 - (0.35 * dt).min(0.5);
            let prev = p.pos;
            p.pos += p.vel * dt;
            if p.kind == PayloadKind::Salt {
                p.rot += p.spin * dt;
            } else {
                // Nose along the flight path.
                let target = p.vel.y.atan2(p.vel.x);
                let mut d = target - p.rot;
                while d > std::f32::consts::PI {
                    d -= std::f32::consts::TAU;
                }
                while d < -std::f32::consts::PI {
                    d += std::f32::consts::TAU;
                }
                p.rot += d * (6.0 * dt).min(1.0);
            }
            let mut gone = p.pos.y > bounds.bottom() + 60.0 || p.pos.x < bounds.left() - 300.0 || p.pos.x > bounds.right() + 300.0 || p.age > 12.0;
            if !gone && p.kind == PayloadKind::Salt && p.pos.y >= p.burst_y {
                bursts.push((p.pos, p.vel, p.scale));
                gone = true;
            }
            if !gone {
                if let Some(si) = ground_hit(&self.surfaces, p.pos.x, prev.y, p.pos.y) {
                    if p.kind == PayloadKind::Salt {
                        bursts.push((p.pos, p.vel * 0.2, p.scale));
                    } else {
                        landed.push((p.kind, si, p.pos.x, p.scale));
                    }
                    gone = true;
                }
            }
            if !gone && self.air.fx.len() + trails.len() < MAX_FX {
                // Flame drops trail embers and smoke, blasters a fuse spark.
                let s = p.scale;
                let back = v2(-p.rot.cos(), -p.rot.sin());
                let h = crate::math::hash32(p.seed ^ (p.age * 60.0) as u32);
                match p.kind {
                    PayloadKind::Flame if h % 3 == 0 => trails.push(Fx {
                        kind: if h % 2 == 0 { FxKind::Ember } else { FxKind::Smoke },
                        pos: p.pos + back * (7.0 * s),
                        vel: back * (40.0 * s) + v2(0.0, -30.0 * s),
                        r: if h % 2 == 0 { 1.6 * s } else { 4.0 * s },
                        life: 0.6,
                        max_life: 0.6,
                        seed: h,
                        surface: 0,
                        power: 0.0,
                        acc: 0.0,
                    }),
                    PayloadKind::Blaster if h % 5 == 0 => trails.push(Fx {
                        kind: FxKind::Spark,
                        pos: p.pos + back * (-8.0 * s),
                        vel: v2(crate::math::hash_f(h) - 0.5, -0.6) * (90.0 * s),
                        r: 1.4 * s,
                        life: 0.3,
                        max_life: 0.3,
                        seed: h | 1,
                        surface: 0,
                        power: 0.0,
                        acc: 0.0,
                    }),
                    _ => {}
                }
            }
            if gone {
                payloads.swap_remove(i);
            } else {
                i += 1;
            }
        }
        payloads.append(&mut self.air.payloads);
        self.air.payloads = payloads;
        self.air.fx.append(&mut trails);
        for (at, vel, s) in bursts {
            self.burst_sack(at, vel, s);
        }
        for (kind, si, x, s) in landed {
            match kind {
                PayloadKind::Blaster => {
                    self.blast(si, x, s);
                }
                PayloadKind::Flame => self.ignite(si, x, s),
                PayloadKind::Salt => {}
            }
        }
    }

    /// A salt sack bursts: a cone of grains sprays down onto the snow.
    fn burst_sack(&mut self, at: Vec2, vel: Vec2, s: f32) {
        self.scatter_salt(at, v2(vel.x * 0.35, vel.y * 0.5 + 40.0 * s), v2(150.0, 90.0) * s, 110, SACK_SALT * s * s, s);
        self.spawn_puffs(at, 4, 50.0, s);
        for k in 0..6u32 {
            if self.air.fx.len() >= MAX_FX {
                break;
            }
            let a = -std::f32::consts::PI * (k as f32 + 0.5) / 6.0;
            self.air.fx.push(Fx { kind: FxKind::Spark, pos: at, vel: v2(a.cos(), a.sin()) * (110.0 * s), r: 1.8 * s, life: 0.35, max_life: 0.35, seed: k * 7 + 3, surface: 0, power: 0.0, acc: 0.0 });
        }
    }

    /// A snow-blaster pops at world x on surface `si`: a bowl-shaped crater
    /// opens and its snow is flung out as chunks (and partly off into the
    /// distance). Mass-conserving: every bit taken from the pile is in the
    /// thrown debris or banked back into the rim. Returns the snow volume
    /// moved (area units²).
    pub fn blast(&mut self, si: usize, x: f32, s: f32) -> f32 {
        let r = 80.0 * s * self.rng.range(0.9, 1.15);
        let Some(sf) = self.surfaces.get_mut(si) else { return 0.0 };
        let (sid, rect, cap) = (sf.id, sf.rect, sf.max_depth * 1.3);
        let lx = x - rect.x;
        let h0 = sf.hf.height_at(lx);
        let depth = (h0 * 0.85).min(170.0 * s);
        let n = sf.hf.len();
        // (world x, volume, density) per group of three columns.
        let mut pieces: Vec<(f32, f32, f32)> = Vec::new();
        let mut moved = 0.0;
        if depth > 0.5 * s {
            let a = ((lx - r) / CELL).floor().max(0.0) as usize;
            let b = (((lx + r) / CELL).ceil().max(0.0) as usize).min(n);
            let mut k = a;
            while k < b {
                let k1 = (k + 3).min(b);
                let (mut vol, mut mass) = (0.0, 0.0);
                for i in k..k1 {
                    let dx = ((i as f32 + 0.5) * CELL - lx) / r;
                    let bowl = depth * (1.0 - dx * dx).max(0.0);
                    let take = bowl.min(sf.hf.h[i] * 0.95).max(0.0);
                    sf.hf.h[i] -= take;
                    vol += take;
                    mass += take * sf.hf.d[i];
                }
                if vol > 0.0 {
                    pieces.push((rect.x + (k + k1) as f32 * 0.5 * CELL, vol * CELL, mass / vol));
                    moved += vol * CELL;
                }
                k = k1;
            }
            sf.quiet = 0.0;
        }
        let top = rect.y - sf.hf.height_at(lx) - sf.ice.height_at(lx);
        let throw = self.debris.len() < DEBRIS_BUDGET;
        for (px, area, dens) in pieces {
            let rel = ((px - x) / r).clamp(-1.0, 1.0);
            let side = if rel.abs() < 0.08 { self.rng.sign() * 0.3 } else { rel };
            let py = top - 2.0 * s;
            if !throw {
                // Too busy: bank it all in the rim instead.
                let sf = &mut self.surfaces[si];
                let over = sf.hf.deposit_dens(lx + side.signum() * r * 1.2, area, r * 0.5, cap, dens);
                if over > 0.0 {
                    sf.hf.deposit_dens(lx, over, r * 3.0, f32::MAX, dens);
                }
                continue;
            }
            // Off into the distance.
            let away = area * BLAST_AWAY;
            for _ in 0..2 {
                let a = -std::f32::consts::FRAC_PI_2 + side * 0.7 + self.rng.range(-0.4, 0.4);
                let sp = self.rng.range(380.0, 720.0) * s;
                self.debris.push(Debris {
                    pos: v2(px, py),
                    vel: v2(a.cos(), a.sin()) * sp,
                    area: away * 0.5,
                    r: self.rng.range(2.5, 4.0) * s,
                    kind: DebrisKind::Spray,
                    life: self.rng.range(0.8, 1.3),
                    max_life: 1.3,
                    rot: 0.0,
                    spin: 0.0,
                    src: sid,
                    ignore_t: 0.1,
                    no_land: true,
                    into_depth: true,
                    seed: self.rng.next_u32(),
                    dens,
                });
            }
            // The rest rains down around the crater.
            let rest = area - away;
            let m = ((rest / (320.0 * s * s)).ceil() as usize).clamp(1, 3);
            let per = rest / m as f32;
            for _ in 0..m {
                let a = -std::f32::consts::FRAC_PI_2 + side * 1.0 + self.rng.range(-0.35, 0.35);
                let sp = self.rng.range(300.0, 720.0) * s * (1.1 - 0.3 * rel.abs());
                let rc = (per / std::f32::consts::PI).sqrt().clamp(2.5 * s, 10.0 * s);
                self.debris.push(Debris {
                    pos: v2(px + self.rng.range(-3.0, 3.0) * s, py - self.rng.range(0.0, 6.0) * s),
                    vel: v2(a.cos(), a.sin()) * sp,
                    area: per,
                    r: rc,
                    kind: if rc >= 3.0 * s { DebrisKind::Chunk } else { DebrisKind::Spray },
                    life: 30.0,
                    max_life: 30.0,
                    rot: self.rng.range(0.0, std::f32::consts::TAU),
                    spin: self.rng.range(-9.0, 9.0),
                    src: sid,
                    ignore_t: 0.14,
                    no_land: false,
                    into_depth: false,
                    seed: self.rng.next_u32(),
                    dens,
                });
            }
        }
        // The pop: a flash, a shock ring, glitter and a cloud of powder.
        let at = v2(x, top);
        if self.air.fx.len() + 2 < MAX_FX {
            self.air.fx.push(Fx { kind: FxKind::Flash, pos: at, vel: Vec2::ZERO, r: r * 0.9, life: 0.22, max_life: 0.22, seed: self.rng.next_u32(), surface: sid, power: 0.0, acc: 0.0 });
            self.air.fx.push(Fx { kind: FxKind::Ring, pos: at, vel: Vec2::ZERO, r: r * 1.9, life: 0.4, max_life: 0.4, seed: 0, surface: sid, power: 0.0, acc: 0.0 });
        }
        for _ in 0..12 {
            if self.air.fx.len() >= MAX_FX {
                break;
            }
            let a = self.rng.range(-std::f32::consts::PI, 0.0);
            let sp = self.rng.range(150.0, 480.0) * s;
            let life = self.rng.range(0.4, 0.8);
            self.air.fx.push(Fx {
                kind: FxKind::Spark,
                pos: at,
                vel: v2(a.cos(), a.sin()) * sp,
                r: self.rng.range(1.5, 2.6) * s,
                life,
                max_life: life,
                seed: self.rng.next_u32(),
                surface: 0,
                power: 0.0,
                acc: 0.0,
            });
        }
        self.spawn_puffs(at, 14, 260.0, s);
        let amount = (moved / (12_000.0 * s * s)).clamp(0.3, 1.0);
        self.events.push(Event::Blast { amount, x });
        moved
    }

    /// A flame drop bursts into fire on surface `si` at world x.
    pub fn ignite(&mut self, si: usize, x: f32, s: f32) {
        let Some(sf) = self.surfaces.get(si) else { return };
        let top = sf.rect.y - sf.solid_at(x - sf.rect.x);
        let sid = sf.id;
        if self.air.fx.len() < MAX_FX {
            self.air.fx.push(Fx {
                kind: FxKind::Fire,
                pos: v2(x, top),
                vel: Vec2::ZERO,
                r: 60.0 * s,
                life: FLAME_LIFE,
                max_life: FLAME_LIFE,
                seed: self.rng.next_u32(),
                surface: sid,
                power: FLAME_POWER * s * s,
                acc: 0.0,
            });
        }
        for _ in 0..10 {
            if self.air.fx.len() >= MAX_FX {
                break;
            }
            let a = self.rng.range(-std::f32::consts::PI, 0.0);
            let sp = self.rng.range(60.0, 220.0) * s;
            self.air.fx.push(Fx {
                kind: FxKind::Ember,
                pos: v2(x, top - 4.0 * s),
                vel: v2(a.cos(), a.sin()) * sp,
                r: self.rng.range(1.2, 2.2) * s,
                life: 0.9,
                max_life: 0.9,
                seed: self.rng.next_u32(),
                surface: 0,
                power: 0.0,
                acc: 0.0,
            });
        }
        self.events.push(Event::Flame { amount: 0.8, x });
    }

    fn update_air_fx(&mut self, dt: f32) {
        let t_air = self.temperature();
        let mut fx = std::mem::take(&mut self.air.fx);
        let mut steam: Vec<(Vec2, f32)> = Vec::new();
        let mut embers: Vec<Fx> = Vec::new();
        let mut sizzle = 0.0f32;
        let mut sizzle_x = 0.0;
        for f in fx.iter_mut() {
            f.life -= dt;
            match f.kind {
                FxKind::Flash | FxKind::Ring => {}
                FxKind::Ember => {
                    f.vel.y += -50.0 * dt;
                    f.vel *= 1.0 - (1.5 * dt).min(0.5);
                    f.pos += f.vel * dt;
                }
                FxKind::Spark => {
                    f.vel.y += 700.0 * dt;
                    f.pos += f.vel * dt;
                }
                FxKind::Smoke => {
                    f.vel.y += -20.0 * dt;
                    f.vel *= 1.0 - (2.0 * dt).min(0.5);
                    f.pos += f.vel * dt;
                    f.r += dt * 9.0;
                }
                FxKind::Fire => {
                    let Some(s) = self.surfaces.iter_mut().find(|s| s.id == f.surface && s.active()) else {
                        f.life = 0.0;
                        continue;
                    };
                    s.ensure_thermal(t_air.min(0.0));
                    let scale = s.scale;
                    let lx = f.pos.x - s.rect.x;
                    let age = f.max_life - f.life;
                    let env = (age / 0.15).min(1.0) * (f.life / 0.6).clamp(0.0, 1.0);
                    let n = s.hf.len();
                    let a = ((lx - f.r) / CELL).floor().max(0.0) as usize;
                    let b = (((lx + f.r) / CELL).ceil().max(0.0) as usize).min(n);
                    // A flat-topped bump: the fire melts a wide, shallow pit.
                    let wgt = |i: usize| {
                        let d = ((i as f32 + 0.5) * CELL - lx) / f.r;
                        let q = (1.0 - d * d).max(0.0);
                        q * q
                    };
                    let wsum: f32 = (a..b).map(wgt).sum();
                    let e_total = f.power * env * dt;
                    let mut boiled = 0.0f32;
                    if wsum > 0.0 && e_total > 0.0 {
                        for i in a..b {
                            let e = e_total * wgt(i) / wsum;
                            boiled += s.add_heat(i, e * 0.7);
                            // Hot gases boil some meltwater straight off.
                            let v = (e * 0.3 / (VAPOUR + 0.63)).min(s.water.h[i]);
                            s.water.h[i] -= v;
                            boiled += v;
                        }
                        s.quiet = 0.0;
                    }
                    // The fire sinks into the pit it melts.
                    f.pos.y = s.rect.y - s.solid_at(lx.clamp(0.0, s.hf.width() - 0.01));
                    f.acc += boiled + e_total * 0.02;
                    let unit = 0.5 * scale;
                    while f.acc > unit && steam.len() < 6 {
                        f.acc -= unit;
                        steam.push((f.pos + v2((crate::math::hash_f(f.seed ^ steam.len() as u32 ^ (f.life * 100.0) as u32) - 0.5) * f.r * 0.8, -4.0 * scale), scale));
                    }
                    f.acc = f.acc.min(unit * 4.0);
                    if env > 0.2 && crate::math::hash_f(f.seed ^ (f.life * 997.0) as u32) < 0.35 {
                        let h = crate::math::hash32(f.seed ^ (f.life * 331.0) as u32);
                        embers.push(Fx {
                            kind: if h % 4 == 0 { FxKind::Smoke } else { FxKind::Ember },
                            pos: f.pos + v2((crate::math::hash_f(h) - 0.5) * f.r * 0.8, -6.0 * scale),
                            vel: v2((crate::math::hash_f(h >> 3) - 0.5) * 60.0, -60.0 - 90.0 * crate::math::hash_f(h >> 7)) * scale,
                            r: if h % 4 == 0 { 5.0 * scale } else { 1.3 * scale },
                            life: 0.8,
                            max_life: 0.8,
                            seed: h,
                            surface: 0,
                            power: 0.0,
                            acc: 0.0,
                        });
                    }
                    if env * f.power > sizzle {
                        sizzle = env * f.power;
                        sizzle_x = f.pos.x;
                    }
                }
            }
        }
        fx.retain(|f| f.life > 0.0);
        let room = MAX_FX.saturating_sub(fx.len());
        embers.truncate(room);
        fx.append(&mut embers);
        fx.append(&mut self.air.fx);
        self.air.fx = fx;
        for (p, s) in steam {
            self.spawn_steam(p, s);
        }
        if sizzle > 0.0 {
            let amount = (sizzle / (FLAME_POWER * 1.5)).clamp(0.2, 1.0);
            self.emit_limited(sfx::SIZZLE, 0.3, amount, Event::Sizzle { amount, x: sizzle_x });
        }
    }
}
