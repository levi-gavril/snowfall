//! Platforms that hold snow: real application windows, taskbars, the
//! companion dock and the desktop floor of each monitor.
//!
//! The platform layer reports the visible top-level windows in z-order
//! (topmost first) via [`World::sync_windows`]. This module turns those
//! reports into physical surfaces, works out which columns of each top
//! edge are actually visible (not covered by a higher window), and
//! applies physics when a window moves, resizes, minimises or closes.

use crate::heightfield::Heightfield;
use crate::math::{hash32, hash_f, smoothstep, v2, Rect, Vec2};
use crate::particles::{Debris, DebrisKind};
use crate::world::{sfx, Event, World, CELL};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SurfaceKind {
    /// Bottom of a monitor.
    Floor,
    /// A normal application window.
    Window,
    /// The OS taskbar.
    Taskbar,
    /// Snowfall's companion dock.
    Dock,
}

/// One visible top-level window as reported by the platform tracker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowInfo {
    /// Stable identity (HWND / CGWindowID).
    pub id: u64,
    /// Visible frame in world units (physical pixels on Windows, points on macOS).
    pub rect: Rect,
    pub kind: SurfaceKind,
    /// On another virtual desktop / Space: keep snow but hide it.
    pub dormant: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorInfo {
    pub id: u64,
    pub rect: Rect,
    pub work: Rect,
    /// Device pixels per DIP (1.0 = 96 DPI on Windows, always 1.0 on macOS).
    pub scale: f32,
}

pub const FLOOR_ID_BASE: u64 = 0xF100_0000_0000_0000;

/// Kinds of marks left in the snow (`Surface::print_kind`).
pub const PRINT_PAW: u8 = 1;
pub const PRINT_TRACK: u8 = 2;
pub const PRINT_DIG: u8 = 3;
pub const PRINT_ROLL: u8 = 4;

#[derive(Clone, Debug)]
pub struct Surface {
    pub id: u64,
    pub kind: SurfaceKind,
    /// Occluding rectangle. Snow sits on top of `rect.y` from `rect.x`.
    pub rect: Rect,
    pub hf: Heightfield,
    /// Liquid water per column (slush inside snow + free water).
    pub water: Heightfield,
    /// Solid ice per column (bottom layer).
    pub ice: Heightfield,
    /// Icicle length hanging under each column.
    pub icicles: Vec<f32>,
    pub(crate) icicle_drip: Vec<f32>,
    /// Temperature of whatever lies in each column (snow, ice, water), °C.
    pub temp: Vec<f32>,
    /// Water flux across each cell boundary (`n + 1` entries, units²/s).
    pub qx: Vec<f32>,
    /// Footprint / track marks per column, 0..1 (fade as fresh snow
    /// covers them). See [`World::stamp_print`].
    pub prints: Vec<f32>,
    /// What made the print in each column (see `PRINT_*` in `surfaces`).
    pub print_kind: Vec<u8>,
    /// Horizontal velocity the water saw last step (for sloshing).
    pub(crate) prev_vx: f32,
    /// Per-cell angle of repose and mobility (scratch for settling).
    pub(crate) rep: Vec<f32>,
    pub(crate) mob: Vec<f32>,
    pub exposed: Vec<bool>,
    /// Whether this surface can currently hold snow.
    pub platform: bool,
    pub dormant: bool,
    pub scale: f32,
    pub vel: Vec2,
    /// Unsmoothed velocity of the last move (for acceleration).
    pub(crate) vel_raw: Vec2,
    /// Displacement applied during the latest sync (bodies follow it).
    pub moved: Vec2,
    pub max_depth: f32,
    pub walls: (bool, bool),
    pub z: usize,
    pub(crate) seen: bool,
    pub(crate) last_change: f32,
    pub(crate) last_move: f32,
    pub(crate) shift_rem: f32,
    pub(crate) shed_acc: [f32; 2],
    /// Seconds since anything touched this surface (settle can rest).
    pub(crate) quiet: f32,
    /// How hard the window was jolted recently (0..1.5, decays); weakens
    /// the snow slab on it.
    pub(crate) jolt: f32,
    /// Which way the jolt threw the snow (-1 left, 1 right, 0 both).
    pub(crate) jolt_dir: f32,
    /// Seconds until the next slab stability check (or cool-down after a
    /// slab let go).
    pub(crate) slab_t: f32,
    /// Shake energy (0..4): every sharp reversal of a back-and-forth shake
    /// pumps it up, and it fades within a second or so of calm. The higher
    /// it is, the more snow each reversal throws off. Brought up to date on
    /// every move; [`Surface::shake_energy`] gives the value right now.
    pub shake: f32,
    /// World time `shake` was last brought up to date.
    pub(crate) shake_t: f32,
    /// The stroke the window is in along x and y.
    pub(crate) strokes: [Stroke; 2],
    /// When the last shake whoosh sounded (rate limit).
    pub(crate) shake_sfx: f32,
}

/// One stroke of a back-and-forth shake along one axis.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Stroke {
    /// Direction of travel (-1, 1; 0 = not moving fast enough to tell).
    pub dir: f32,
    /// When it started (world time).
    pub t0: f32,
    /// Distance covered along `dir` so far.
    pub travel: f32,
}

impl Stroke {
    /// Feed one move (`d` displacement, `v` velocity over the last `dt`).
    /// When the motion clearly turns around, the stroke that just ended is
    /// returned as (mean speed, duration, travel, direction). The speed is
    /// measured over the whole stroke, so it does not depend on how often
    /// the platform reports the window position.
    fn advance(&mut self, d: f32, v: f32, now: f32, dt: f32, v_reg: f32) -> Option<(f32, f32, f32, f32)> {
        let dir = if v > v_reg {
            1.0
        } else if v < -v_reg {
            -1.0
        } else {
            0.0
        };
        if dir != 0.0 && dir != self.dir {
            let prev = *self;
            *self = Stroke { dir, t0: now - dt, travel: d * dir };
            if prev.dir != 0.0 && prev.travel > 0.0 {
                let dur = (now - dt - prev.t0).max(1.0 / 480.0);
                return Some((prev.travel / dur, dur, prev.travel, prev.dir));
            }
            return None;
        }
        if self.dir != 0.0 {
            self.travel += d * self.dir;
        }
        None
    }
}

impl Surface {
    pub fn new(id: u64, kind: SurfaceKind, rect: Rect, scale: f32) -> Self {
        let hf = Heightfield::new(rect.w.max(CELL), CELL);
        let n = hf.len();
        Surface {
            id,
            kind,
            rect,
            water: Heightfield::new(rect.w.max(CELL), CELL),
            ice: Heightfield::new(rect.w.max(CELL), CELL),
            icicles: vec![0.0; n],
            icicle_drip: vec![0.0; n],
            temp: vec![-4.0; n],
            qx: vec![0.0; n + 1],
            prints: vec![0.0; n],
            print_kind: vec![0; n],
            prev_vx: 0.0,
            rep: vec![2.0; n],
            mob: vec![1.0; n],
            hf,
            exposed: vec![true; n],
            platform: true,
            dormant: false,
            scale,
            vel: Vec2::ZERO,
            vel_raw: Vec2::ZERO,
            moved: Vec2::ZERO,
            max_depth: 30.0,
            walls: (false, false),
            z: 0,
            seen: true,
            last_change: 0.0,
            last_move: -1.0,
            shift_rem: 0.0,
            shed_acc: [0.0; 2],
            quiet: 0.0,
            jolt: 0.0,
            jolt_dir: 0.0,
            slab_t: 0.0,
            shake: 0.0,
            shake_t: 0.0,
            strokes: [Stroke::default(); 2],
            shake_sfx: -1.0,
        }
    }

    /// Shake energy at world time `time` (it fades while the window rests).
    pub fn shake_energy(&self, time: f64) -> f32 {
        self.shake * (-(time as f32 - self.shake_t).max(0.0) / SHAKE_TAU).exp()
    }

    #[inline]
    pub fn top(&self) -> f32 {
        self.rect.y
    }
    #[inline]
    pub fn x0(&self) -> f32 {
        self.rect.x
    }
    /// World x of the right end of the snow field.
    #[inline]
    pub fn x1(&self) -> f32 {
        self.rect.x + self.hf.width()
    }
    #[inline]
    pub fn is_occluder(&self) -> bool {
        self.kind != SurfaceKind::Floor && !self.dormant
    }
    #[inline]
    pub fn active(&self) -> bool {
        self.platform && !self.dormant
    }
    /// Snow surface height (world y) at world x, if this surface is
    /// exposed and holds snow there.
    #[inline]
    pub fn snow_top_at(&self, x: f32) -> Option<f32> {
        let lx = x - self.rect.x;
        let i = self.hf.cell_of(lx)?;
        if !self.exposed[i] {
            return None;
        }
        Some(self.rect.y - self.hf.height_at(lx) - self.ice.height_at(lx))
    }
    /// Snow + ice height at local x.
    #[inline]
    pub fn solid_at(&self, lx: f32) -> f32 {
        self.hf.height_at(lx) + self.ice.height_at(lx)
    }
    #[inline]
    pub fn exposed_at(&self, x: f32) -> bool {
        match self.hf.cell_of(x - self.rect.x) {
            Some(i) => self.exposed[i],
            None => false,
        }
    }
    /// Fill ratio of the snow field relative to its maximum depth.
    pub fn fill(&self) -> f32 {
        if self.max_depth <= 0.0 {
            0.0
        } else {
            self.hf.mean_height() / self.max_depth
        }
    }
}

/// Request to turn a slab of snow into falling chunks (deferred so we
/// don't hold borrows on the surface list while spawning).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChunkSpawn {
    pub x: f32,
    pub y: f32,
    pub area: f32,
    pub vel: Vec2,
    pub src: u64,
    pub scale: f32,
    /// Density of the snow (0 = fresh snow of the surface it lands on).
    pub dens: f32,
}

/// How quickly shake energy fades (seconds).
const SHAKE_TAU: f32 = 0.7;
/// Shake energy never builds beyond this.
const SHAKE_MAX: f32 = 4.0;
/// With this much debris in the air, shaken-off material stays on its
/// window rather than being lost to the particle budget.
const SHAKE_DEBRIS_CAP: usize = 2200;

/// What a piece of material shaken off a window is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShakeKind {
    /// A section of bonded snow that broke off along a fracture line. It
    /// flies as a few big chunks that move together.
    Slab,
    /// Light dry powder: a spray cloud.
    Powder,
    /// Slush water and standing water: drops.
    Splash,
    /// Snapped-off icicles: ice shards.
    Shard,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ShakePiece {
    pub kind: ShakeKind,
    /// Centre (world units).
    pub x: f32,
    pub y: f32,
    /// Area carried: snow volume, water or ice.
    pub area: f32,
    /// Density of the snow (snow pieces).
    pub dens: f32,
    /// Length of the broken-off section.
    pub len: f32,
    /// Biggest chunk radius the snow holds together in (slabs).
    pub r_max: f32,
}

/// Everything one reversal of a shake knocked loose from a window.
#[derive(Clone, Debug)]
pub(crate) struct ShakeBurst {
    pub src: u64,
    pub scale: f32,
    pub energy: f32,
    /// Velocity the loose snow keeps as the window snaps back.
    pub throw: Vec2,
    pub pieces: Vec<ShakePiece>,
    pub whoosh: Option<f32>,
    /// (amount, x) of a big release.
    pub avalanche: Option<(f32, f32)>,
    /// (amount, x) of slabs cracking off or icicles snapping.
    pub crunch: Option<(f32, f32)>,
}

impl World {
    /// Throw what a shake knocked loose: bonded snow as big tumbling slab
    /// chunks, powder as a drifting spray cloud, water as splashing drops,
    /// icicles as ice shards. Everything carries its mass and lands
    /// somewhere; should the particle budget run out, the material simply
    /// stays on its window.
    pub(crate) fn shake_burst(&mut self, b: ShakeBurst) {
        use std::f32::consts::PI;
        let scale = b.scale;
        let e = b.energy.min(3.0);
        // How hard the snow pops off the window.
        let pop = 0.55 + 0.3 * e;
        let lim = |v: f32, m: f32| v.clamp(-m * scale, m * scale);
        for p in b.pieces.iter() {
            let tiny = if p.kind == ShakeKind::Splash { 0.3 } else { 0.6 } * scale * scale;
            if p.area < tiny || self.debris.len() > SHAKE_DEBRIS_CAP {
                self.shake_put_back(b.src, p);
                continue;
            }
            match p.kind {
                ShakeKind::Slab => {
                    // The section keeps its shape: a few big blocks side by
                    // side, flung together with the window's momentum and
                    // turning over as one. They only break up when they hit.
                    let k = ((p.area / (PI * p.r_max * p.r_max)).ceil() as usize).clamp(1, 12);
                    let per = p.area / k as f32;
                    let r = (per / PI).sqrt().clamp(1.5 * scale, 18.0 * scale);
                    let vx = lim(b.throw.x * 0.45, 550.0) + self.rng.range(-30.0, 30.0) * scale;
                    let vy = lim(b.throw.y * 0.4, 500.0).min(0.0) - self.rng.range(40.0, 150.0) * scale * pop;
                    let dir = if vx.abs() > 1.0 { vx.signum() } else { self.rng.sign() };
                    // Big blocks turn over slowly.
                    let spin = dir * self.rng.range(1.5, 4.0) * (8.0 * scale / r).sqrt().clamp(0.6, 1.4);
                    let rot = self.rng.range(-0.3, 0.3);
                    let ignore = self.rng.range(0.25, 0.6);
                    for j in 0..k {
                        let x = p.x + p.len * ((j as f32 + 0.5) / k as f32 - 0.5);
                        let d = Debris {
                            pos: v2(x, p.y - r * 0.3),
                            vel: v2(vx * self.rng.range(0.96, 1.04), vy + self.rng.range(-6.0, 6.0) * scale),
                            area: per,
                            r,
                            kind: DebrisKind::Chunk,
                            life: 30.0,
                            max_life: 30.0,
                            rot: rot + self.rng.range(-0.15, 0.15),
                            spin: spin * self.rng.range(0.9, 1.1),
                            src: b.src,
                            ignore_t: ignore,
                            no_land: false,
                            into_depth: false,
                            seed: self.rng.next_u32(),
                            dens: p.dens,
                        };
                        self.debris.push(d);
                    }
                }
                ShakeKind::Powder => {
                    let n = ((p.area / (16.0 * scale * scale)) as usize).clamp(2, 3);
                    for _ in 0..n {
                        let vx = lim(b.throw.x * 0.15, 250.0) + self.rng.range(-1.0, 1.0) * (60.0 + 40.0 * e) * scale;
                        let vy = lim(b.throw.y * 0.25, 300.0).min(0.0) - self.rng.range(30.0, 200.0) * scale * pop;
                        let at = v2(p.x + self.rng.range(-6.0, 6.0) * scale, p.y + self.rng.range(-3.0, 3.0) * scale);
                        let before = self.debris.len();
                        self.spawn_spray(at, v2(vx, vy), p.area / n as f32, scale, b.src, false);
                        let spin = self.rng.range(-4.0, 4.0);
                        // Most of it blows off the front of the window.
                        let ignore = self.rng.range(0.3, 0.6);
                        if let Some(d) = self.debris.get_mut(before) {
                            d.dens = p.dens;
                            d.ignore_t = ignore;
                            d.spin = spin;
                        }
                    }
                    // The cloud: soft puffs drifting off with the throw.
                    if self.debris.len() < SHAKE_DEBRIS_CAP - 200 {
                        let k = ((p.area / (18.0 * scale * scale) * self.quality) as usize).clamp(1, 3);
                        let before = self.debris.len();
                        self.spawn_puffs(v2(p.x, p.y), k, 50.0 + 25.0 * e, scale);
                        let drift = lim(b.throw.x * 0.1, 150.0);
                        let rng = &mut self.rng;
                        for d in self.debris[before..].iter_mut() {
                            d.life = rng.range(0.9, 1.9);
                            d.max_life = d.life;
                            d.r = rng.range(3.0, 7.0) * scale;
                            d.vel.x += drift;
                        }
                    }
                }
                ShakeKind::Splash => {
                    let n = ((p.area / (9.0 * scale * scale)) as usize).clamp(1, 4);
                    for _ in 0..n {
                        let at = v2(p.x + self.rng.range(-5.0, 5.0) * scale, p.y - 3.0 * scale);
                        let vel = v2(lim(b.throw.x * 0.4, 500.0) + self.rng.range(-80.0, 80.0) * scale, lim(b.throw.y * 0.3, 400.0).min(0.0) - self.rng.range(60.0, 220.0) * scale * pop);
                        let before = self.debris.len();
                        self.spawn_drop(at, p.area / n as f32, scale, 0, at.y);
                        if let Some(d) = self.debris.get_mut(before) {
                            d.vel = vel;
                        }
                    }
                }
                ShakeKind::Shard => {
                    let vel = v2(lim(b.throw.x * 0.3, 450.0), lim(b.throw.y * 0.2, 200.0).min(0.0) + 30.0 * scale);
                    self.spawn_ice(v2(p.x, p.y), p.area, scale, vel);
                }
            }
        }
        if let Some(amount) = b.whoosh {
            self.events.push(Event::Whoosh { amount });
        }
        if let Some((amount, x)) = b.crunch {
            self.emit_limited(sfx::CRUNCH, 0.08, amount, Event::Crunch { amount, x });
        }
        if let Some((amount, x)) = b.avalanche {
            self.emit_limited(sfx::AVALANCHE, 0.8, amount, Event::Avalanche { amount, x });
        }
    }

    /// Return a shaken-off piece to the window it came from.
    fn shake_put_back(&mut self, src: u64, p: &ShakePiece) {
        let Some(s) = self.surfaces.iter_mut().find(|s| s.id == src) else { return };
        let lx = (p.x - s.rect.x).clamp(0.0, (s.hf.width() - 0.01).max(0.0));
        let r = (p.len * 0.5).max(CELL);
        match p.kind {
            ShakeKind::Slab | ShakeKind::Powder => {
                s.hf.deposit_dens(lx, p.area, r, f32::MAX, p.dens);
            }
            ShakeKind::Splash => {
                s.water.deposit(lx, p.area, r, f32::MAX);
            }
            ShakeKind::Shard => {
                if let Some(i) = s.hf.cell_of(lx) {
                    s.icicles[i] += p.area / (0.25 * CELL);
                }
            }
        }
    }

    pub fn surface_index(&self, id: u64) -> Option<usize> {
        self.surfaces.iter().position(|s| s.id == id)
    }

    pub fn surface(&self, id: u64) -> Option<&Surface> {
        self.surfaces.iter().find(|s| s.id == id)
    }

    /// Monitor containing a point (or the nearest one).
    pub fn monitor_at(&self, p: Vec2) -> Option<&MonitorInfo> {
        if let Some(m) = self.monitors.iter().find(|m| m.rect.contains(p)) {
            return Some(m);
        }
        self.monitors.iter().min_by(|a, b| {
            let da = (a.rect.center() - p).len_sq();
            let db = (b.rect.center() - p).len_sq();
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
    }

    pub fn scale_at(&self, p: Vec2) -> f32 {
        self.monitor_at(p).map(|m| m.scale).unwrap_or(1.0)
    }

    #[inline]
    pub fn in_any_monitor(&self, p: Vec2) -> bool {
        self.monitors.iter().any(|m| m.rect.contains(p))
    }

    /// Replace the monitor layout. Floors are rebuilt; snow on floors
    /// whose geometry did not change is preserved.
    pub fn set_monitors(&mut self, monitors: &[MonitorInfo]) {
        if self.monitors.as_slice() == monitors {
            return;
        }
        self.monitors = monitors.to_vec();
        self.bounds = monitors.iter().map(|m| m.rect).reduce(|a, b| a.union(&b)).unwrap_or(Rect::new(0.0, 0.0, 1920.0, 1080.0));

        // Floor segments: bottom edges not continued by a monitor below.
        let mut floors = Vec::new();
        let mut sky = Vec::new();
        for (mi, m) in monitors.iter().enumerate() {
            let below: Vec<(f32, f32)> = monitors.iter().filter(|n| (n.rect.top() - m.rect.bottom()).abs() < 2.0).map(|n| (n.rect.left(), n.rect.right())).collect();
            for (si, (a, b)) in subtract_intervals(m.rect.left(), m.rect.right(), &below).into_iter().enumerate() {
                if b - a >= CELL * 4.0 {
                    floors.push((FLOOR_ID_BASE | ((mi as u64) << 8) | si as u64, Rect::new(a, m.rect.bottom(), b - a, 0.0), m.scale));
                }
            }
            let above: Vec<(f32, f32)> = monitors.iter().filter(|n| (n.rect.bottom() - m.rect.top()).abs() < 2.0).map(|n| (n.rect.left(), n.rect.right())).collect();
            for (a, b) in subtract_intervals(m.rect.left(), m.rect.right(), &above) {
                if b - a >= 8.0 {
                    sky.push(SkySegment { x0: a, x1: b, y: m.rect.top(), height: m.rect.h, scale: m.scale, acc: 0.0 });
                }
            }
        }
        self.sky = sky;

        let old_floors: Vec<Surface> = {
            let mut keep = Vec::new();
            let mut i = 0;
            while i < self.surfaces.len() {
                if self.surfaces[i].kind == SurfaceKind::Floor {
                    keep.push(self.surfaces.remove(i));
                } else {
                    i += 1;
                }
            }
            keep
        };
        for (id, rect, scale) in floors {
            let mut s = match old_floors.iter().find(|f| f.id == id && f.rect == rect) {
                Some(f) => f.clone(),
                None => Surface::new(id, SurfaceKind::Floor, rect, scale),
            };
            s.walls = (true, true);
            s.scale = scale;
            s.z = usize::MAX;
            self.surfaces.push(s);
        }
        self.layout_dirty = true;
        self.refresh_layout();
    }

    /// Update the set of visible windows (z-order, topmost first).
    pub fn sync_windows(&mut self, wins: &[WindowInfo]) {
        let now = self.time as f32;
        for s in self.surfaces.iter_mut() {
            if s.kind != SurfaceKind::Floor {
                s.seen = false;
            }
        }
        let mut spawns: Vec<ChunkSpawn> = Vec::new();
        let mut bursts: Vec<ShakeBurst> = Vec::new();
        for (z, w) in wins.iter().enumerate() {
            if w.rect.w < 8.0 || w.rect.h < 4.0 {
                continue;
            }
            match self.surface_index(w.id) {
                Some(i) => {
                    let scale = self.scale_at(v2(w.rect.center().x, w.rect.y + 2.0));
                    let s = &mut self.surfaces[i];
                    s.seen = true;
                    if s.z != z || s.dormant != w.dormant || s.kind != w.kind {
                        self.layout_dirty = true;
                    }
                    s.z = z;
                    s.dormant = w.dormant;
                    s.kind = w.kind;
                    s.scale = scale;
                    if s.rect != w.rect {
                        let sens = self.cfg.physics.slide_sensitivity;
                        apply_rect_change(s, w.rect, now, sens, &mut spawns, &mut bursts);
                        self.layout_dirty = true;
                    }
                }
                None => {
                    let scale = self.scale_at(v2(w.rect.center().x, w.rect.y + 2.0));
                    let mut s = Surface::new(w.id, w.kind, w.rect, scale);
                    s.z = z;
                    s.dormant = w.dormant;
                    s.last_change = now;
                    self.surfaces.push(s);
                    self.layout_dirty = true;
                }
            }
        }
        // Windows that vanished (closed, minimised, hidden): snow falls.
        let mut i = 0;
        while i < self.surfaces.len() {
            if !self.surfaces[i].seen && self.surfaces[i].kind != SurfaceKind::Floor {
                let s = self.surfaces.remove(i);
                self.release_surface(s, false);
                self.layout_dirty = true;
            } else {
                i += 1;
            }
        }
        for c in spawns {
            self.spawn_chunks(c, false);
        }
        for b in bursts {
            self.shake_burst(b);
        }
        self.refresh_layout();
    }

    /// Recompute z-sorting, exposure and platform flags if anything changed.
    pub fn refresh_layout(&mut self) {
        if !self.layout_dirty {
            return;
        }
        self.layout_dirty = false;
        self.surfaces.sort_by_key(|s| if s.kind == SurfaceKind::Floor { usize::MAX } else { s.z });
        let n = self.surfaces.len();
        let occluders: Vec<(usize, Rect)> = self.surfaces.iter().enumerate().filter(|(_, s)| s.is_occluder()).map(|(i, s)| (i, s.rect)).collect();
        let max_depth = self.weather.current.max_depth;
        for si in 0..n {
            let (top, x0, kind, scale, w) = {
                let s = &self.surfaces[si];
                (s.rect.y, s.rect.x, s.kind, s.scale, s.rect.w)
            };
            let cells = self.surfaces[si].hf.len();
            let mut exp = std::mem::take(&mut self.surfaces[si].exposed);
            exp.clear();
            exp.resize(cells, false);
            let probe_y = top - 1.0;
            for (i, e) in exp.iter_mut().enumerate() {
                let x = x0 + (i as f32 + 0.5) * CELL;
                *e = if kind == SurfaceKind::Floor { self.monitors.iter().any(|m| x >= m.rect.left() && x < m.rect.right()) } else { self.monitors.iter().any(|m| m.rect.contains(v2(x, probe_y))) };
            }
            for &(oi, r) in occluders.iter() {
                if oi >= si {
                    break;
                }
                if r.top() <= top - 0.5 && r.bottom() > top - 0.5 {
                    let a = ((r.left() - x0) / CELL).floor().max(0.0) as usize;
                    let b = (((r.right() - x0) / CELL).ceil().max(0.0) as usize).min(cells);
                    for e in exp.iter_mut().take(b).skip(a.min(cells)) {
                        *e = false;
                    }
                }
            }
            let platform = match kind {
                SurfaceKind::Floor => self.cfg.physics.accumulate_on_ground,
                SurfaceKind::Taskbar => self.cfg.physics.accumulate_on_taskbar,
                SurfaceKind::Dock => self.cfg.dock.snow_on_dock,
                SurfaceKind::Window => {
                    self.cfg.physics.accumulate_on_windows && w >= 40.0 * scale && {
                        let cx = x0 + w * 0.5;
                        match self.monitors.iter().find(|m| m.rect.contains(v2(cx, top + 1.0))) {
                            Some(m) => top - m.rect.top() >= 10.0 * m.scale,
                            None => false,
                        }
                    }
                }
            };
            let ground = matches!(kind, SurfaceKind::Floor | SurfaceKind::Taskbar);
            let deep = if ground && self.cfg.physics.deep_snow { self.deep_snow_cap(x0 + w * 0.5, top) } else { 0.0 };
            let s = &mut self.surfaces[si];
            s.exposed = exp;
            s.platform = platform;
            s.max_depth = (max_depth
                * scale
                * match kind {
                    SurfaceKind::Floor | SurfaceKind::Taskbar => 1.0,
                    SurfaceKind::Window => 0.9,
                    SurfaceKind::Dock => 0.85,
                })
            .max(deep);
            s.walls = match kind {
                SurfaceKind::Floor | SurfaceKind::Taskbar => (true, true),
                _ => (false, false),
            };
        }
    }

    /// Turn all snow on a surface into falling chunks and drop anything
    /// that was standing on it.
    pub(crate) fn release_surface(&mut self, s: Surface, off_screen: bool) {
        let vel = s.vel * 0.3;
        if !s.dormant {
            for c in pile_to_chunks(&s, vel) {
                self.spawn_chunks(c, off_screen);
            }
        }
        // Water pours off, ice and icicles fall as shards.
        if !s.dormant && !off_screen {
            let n = s.hf.len();
            let mut k = 0;
            while k < n {
                let j = (k + 6).min(n);
                let w: f32 = s.water.h[k..j].iter().sum::<f32>() * CELL;
                let ic: f32 = (s.ice.h[k..j].iter().sum::<f32>() + s.icicles[k..j].iter().sum::<f32>() * 0.25) * CELL;
                let x = s.rect.x + (k + j) as f32 * 0.5 * CELL;
                if w > 1.0 * s.scale {
                    self.spawn_drop(Vec2::new(x, s.rect.y), w, s.scale, 0, s.rect.y);
                }
                if ic > 2.0 * s.scale {
                    self.spawn_ice(Vec2::new(x, s.rect.y + 2.0), ic, s.scale, vel);
                }
                k = j;
            }
        }
        let sid = s.id;
        let tumble = self.rng.sign();
        for b in self.bodies.iter_mut() {
            if b.support == crate::bodies::Support::Surface(sid) {
                b.support = crate::bodies::Support::None;
                b.vel += vel + v2(0.0, -40.0 * s.scale);
                b.spin += tumble * 0.6;
                b.sleep = 0.0;
                b.grounded = false;
            }
        }
        for v in self.vehicles.iter_mut() {
            if v.surface == sid {
                v.lose_ground();
            }
        }
    }

    /// Empty a surface's snow into chunks (used by "clear all" and quit).
    pub(crate) fn dump_surface(&mut self, idx: usize, off_screen: bool) {
        let chunks = pile_to_chunks(&self.surfaces[idx], self.surfaces[idx].vel * 0.3);
        self.surfaces[idx].hf.clear();
        for c in chunks {
            self.spawn_chunks(c, off_screen);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SkySegment {
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub height: f32,
    pub scale: f32,
    pub acc: f32,
}

/// [a,b) minus a set of intervals.
pub fn subtract_intervals(a: f32, b: f32, cut: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut out = vec![(a, b)];
    for &(c0, c1) in cut {
        let mut next = Vec::new();
        for (s0, s1) in out {
            if c1 <= s0 || c0 >= s1 {
                next.push((s0, s1));
                continue;
            }
            if c0 > s0 {
                next.push((s0, c0));
            }
            if c1 < s1 {
                next.push((c1, s1));
            }
        }
        out = next;
    }
    out
}

fn pile_to_chunks(s: &Surface, vel: Vec2) -> Vec<ChunkSpawn> {
    pile_to_chunks_grouped(s, vel, 5)
}

fn pile_to_chunks_grouped(s: &Surface, vel: Vec2, group: usize) -> Vec<ChunkSpawn> {
    let mut out = Vec::new();
    let n = s.hf.len();
    let mut i = 0;
    let mut carry = 0.0;
    while i < n {
        let j = (i + group).min(n);
        let area: f32 = s.hf.h[i..j].iter().sum::<f32>() * CELL + carry;
        let hmax = s.hf.h[i..j].iter().cloned().fold(0.0, f32::max);
        let vol: f32 = s.hf.h[i..j].iter().sum();
        let dens = if vol > 0.0 { s.hf.h[i..j].iter().zip(&s.hf.d[i..j]).map(|(h, d)| h * d).sum::<f32>() / vol } else { 0.0 };
        if area < 2.0 * s.scale * s.scale {
            carry = area;
        } else {
            carry = 0.0;
            let x = s.rect.x + (i + j) as f32 * 0.5 * CELL;
            out.push(ChunkSpawn { x, y: s.rect.y - hmax * 0.5, area, vel, src: s.id, scale: s.scale, dens });
        }
        i = j;
    }
    out
}

fn apply_rect_change(s: &mut Surface, new: Rect, now: f32, sens: f32, spawns: &mut Vec<ChunkSpawn>, bursts: &mut Vec<ShakeBurst>) {
    let old = s.rect;
    let dt = (now - s.last_change).clamp(1.0 / 240.0, 0.25);
    s.last_change = now;
    s.quiet = 0.0;
    let same_size = (old.w - new.w).abs() < 0.5 && (old.h - new.h).abs() < 0.5;
    if same_size {
        let d = new.origin() - old.origin();
        let v = d * (1.0 / dt);
        let rested = now - s.last_move > 0.25;
        // If the window rested for a while, it starts from zero velocity.
        let prev_v = if now - s.last_move > 0.2 { Vec2::ZERO } else { s.vel_raw };
        s.last_move = now;
        let accel = (v - prev_v).len() / dt;
        s.vel_raw = v;
        s.vel = s.vel.lerp(v, 0.6);
        s.rect = new;
        s.moved += d;
        // A sharp jerk weakens the snow slab on the window; inertia throws
        // the snow against the change of motion.
        let j_thr = 20_000.0 * s.scale * (1.5 - sens);
        if sens > 0.0 && accel > j_thr {
            let j = ((accel - j_thr) / (j_thr * 3.0)).min(1.5);
            if j > s.jolt {
                let dv = v - prev_v;
                s.jolt = j;
                s.jolt_dir = if dv.x.abs() > dv.y.abs() * 0.5 { -dv.x.signum() } else { 0.0 };
            }
        }
        // Shaking: every sharp reversal of a back-and-forth shake builds up
        // shake energy and knocks loose a burst of snow, water and icicles.
        if !s.dormant {
            if let Some(throw) = shake_reversal(s, d, v, now, dt, sens, rested) {
                bursts.extend(shake_loose(s, now, throw));
            }
        }
        if s.dormant || s.hf.volume() <= 0.0 {
            return;
        }
        let scale = s.scale;
        // Horizontal inertia: fast drags make snow lag behind and slide off.
        let thr = 650.0 * scale * (1.45 - sens);
        let speed = v.x.abs();
        if sens > 0.0 && speed > thr {
            let k = smoothstep(thr, thr * 3.5, speed) * (0.25 + 0.5 * sens);
            s.shift_rem += -d.x * k;
            let cells = (s.shift_rem / CELL).trunc() as i32;
            if cells != 0 {
                s.shift_rem -= cells as f32 * CELL;
                // The snow that slides off keeps its density.
                let n = s.hf.len();
                let k = (cells.unsigned_abs() as usize).min(n);
                let (dl, dr) = if cells < 0 { (density_of(&s.hf, 0..k), 0.0) } else { (0.0, density_of(&s.hf, n - k..n)) };
                let (l, r) = s.hf.shift_cells(cells);
                let hl = s.hf.h.first().copied().unwrap_or(0.0);
                let hr = s.hf.h.last().copied().unwrap_or(0.0);
                if l > 0.0 {
                    spawns.push(ChunkSpawn { x: s.rect.x - 4.0, y: s.rect.y - hl.max(4.0), area: l, vel: v2(s.vel.x * 0.35, -20.0), src: s.id, scale, dens: dl });
                }
                if r > 0.0 {
                    spawns.push(ChunkSpawn { x: s.x1() + 4.0, y: s.rect.y - hr.max(4.0), area: r, vel: v2(s.vel.x * 0.35, -20.0), src: s.id, scale, dens: dr });
                }
            }
        }
        // Yanked downwards faster than gravity: part of the snow lifts off.
        let down = v.y;
        if down > 1100.0 * scale && sens > 0.0 {
            let frac = smoothstep(1100.0 * scale, 3500.0 * scale, down) * 0.35 * (0.4 + sens);
            let mut lifted = Surface { hf: s.hf.clone(), ..s.clone() };
            for (a, b) in lifted.hf.h.iter_mut().zip(s.hf.h.iter_mut()) {
                let take = *b * frac;
                *a = take;
                *b -= take;
            }
            for mut c in pile_to_chunks(&lifted, v2(s.vel.x * 0.2, down * 0.15)) {
                c.y -= d.y;
                spawns.push(c);
            }
        }
    } else {
        let left_delta = new.x - old.x;
        let old_d = s.hf.d.clone();
        let lost = s.hf.resize(new.w.max(CELL), left_delta);
        let _ = s.water.resize(new.w.max(CELL), left_delta);
        let _ = s.ice.resize(new.w.max(CELL), left_delta);
        let n = s.hf.len();
        s.icicles.resize(n, 0.0);
        s.icicle_drip.resize(n, 0.0);
        s.exposed.resize(n, true);
        s.moved += v2(0.0, new.y - old.y);
        s.rect = new;
        for (lx, area) in lost {
            let dens = old_d.get((lx / CELL) as usize).copied().unwrap_or(0.0);
            spawns.push(ChunkSpawn { x: old.x + lx, y: old.y - area / CELL * 0.5, area, vel: v2(0.0, -10.0), src: s.id, scale: s.scale, dens });
        }
    }
}

/// Mean density of the snow in a range of cells (0 if there is none).
fn density_of(hf: &Heightfield, r: std::ops::Range<usize>) -> f32 {
    let vol: f32 = hf.h[r.clone()].iter().sum();
    if vol <= 0.0 {
        return 0.0;
    }
    hf.h[r.clone()].iter().zip(&hf.d[r]).map(|(h, d)| h * d).sum::<f32>() / vol
}

/// Follow the window's motion stroke by stroke along each axis; every
/// sharp reversal pumps up the shake energy. Returns the velocity loose
/// snow keeps as the window snaps back (it flies on that way) when this
/// move turned a stroke around hard enough to count.
fn shake_reversal(s: &mut Surface, d: Vec2, v: Vec2, now: f32, dt: f32, sens: f32, rested: bool) -> Option<Vec2> {
    s.shake = s.shake_energy(now as f64);
    s.shake_t = now;
    if rested {
        s.strokes = [Stroke::default(); 2];
    }
    let scale = s.scale;
    let k = (1.6 - sens).max(0.6);
    let (v0, v1) = (400.0 * scale * k, 2000.0 * scale * k);
    let v_reg = 300.0 * scale;
    let mut gain = 0.0;
    let mut throw = Vec2::ZERO;
    for axis in 0..2 {
        let (da, va) = if axis == 0 { (d.x, v.x) } else { (d.y, v.y) };
        let Some((speed, dur, travel, dir)) = s.strokes[axis].advance(da, va, now, dt, v_reg) else {
            continue;
        };
        let hard = smoothstep(v0, v1, speed) + 0.35 * ((speed - v1) / v1).clamp(0.0, 2.0);
        // Slow sways and long drags are not shaking, nor is jitter.
        let quick = 1.0 - smoothstep(0.25, 0.7, dur);
        let wide = smoothstep(6.0 * scale, 20.0 * scale, travel);
        // Snapping down out of an upward stroke tosses the snow up; stopping
        // a downward stroke mostly presses it onto the window.
        let k_axis = if axis == 1 && dir > 0.0 { 0.35 } else { 1.0 };
        let de = 0.55 * hard * quick * wide * k_axis;
        if de <= 0.0 {
            continue;
        }
        gain += de;
        if axis == 0 {
            throw.x = dir * speed;
        } else if dir < 0.0 {
            throw.y = -speed;
        }
    }
    if gain <= 0.0 || sens <= 0.0 {
        return None;
    }
    s.shake = (s.shake + gain).min(SHAKE_MAX);
    Some(throw)
}

/// How well the snow in column `i` holds together (0 = loose, 1 = a
/// bonded slab): settled, sticky and slushy snow; never powder.
fn bond_of(s: &Surface, i: usize) -> f32 {
    let st = s.snow_state(i);
    st.cohesion.max(0.5 * st.slush).max(((s.hf.d[i] - 0.17) / 0.1).clamp(0.0, 1.0)) * (1.0 - st.powder)
}

/// Running sum of material along a surface, cut into pieces.
#[derive(Clone, Copy, Debug, Default)]
struct Gather {
    area: f32,
    mass: f32,
    xw: f32,
    yw: f32,
    first: usize,
    last: usize,
    any: bool,
}

impl Gather {
    fn put(&mut self, i: usize, area: f32, dens: f32, x: f32, y: f32) {
        if !self.any {
            self.first = i;
            self.any = true;
        }
        self.last = i;
        self.area += area;
        self.mass += area * dens;
        self.xw += area * x;
        self.yw += area * y;
    }

    fn piece(&mut self, kind: ShakeKind, r_max: f32) -> Option<ShakePiece> {
        let g = std::mem::take(self);
        if g.area <= 0.0 {
            return None;
        }
        Some(ShakePiece { kind, x: g.xw / g.area, y: g.yw / g.area, area: g.area, dens: g.mass / g.area, len: (g.last + 1 - g.first) as f32 * CELL, r_max })
    }

    /// Add to the running piece, cutting it at about `target` area, at
    /// most `span` cells long; a gap ends a piece.
    #[allow(clippy::too_many_arguments)]
    fn feed(&mut self, i: usize, area: f32, dens: f32, x: f32, y: f32, target: f32, span: usize, kind: ShakeKind, r_max: f32, out: &mut Vec<ShakePiece>) {
        if self.any && i > self.last + 2 {
            out.extend(self.piece(kind, r_max));
        }
        self.put(i, area, dens, x, y);
        if self.area >= target || self.last + 1 - self.first >= span {
            out.extend(self.piece(kind, r_max));
        }
    }
}

/// Totals of what one shake burst released.
#[derive(Default)]
struct Released {
    slab: f32,
    powder: f32,
    water: f32,
    ice: f32,
    ice_xw: f32,
    biggest: f32,
    big_x: f32,
}

impl Released {
    fn slab(&mut self, g: &mut Gather, r_max: f32, out: &mut Vec<ShakePiece>) {
        if let Some(p) = g.piece(ShakeKind::Slab, r_max) {
            self.slab += p.area;
            if p.area > self.biggest {
                self.biggest = p.area;
                self.big_x = p.x;
            }
            out.push(p);
        }
    }
}

/// No fracture section: thin left-overs (or nothing).
const NO_SECTION: u32 = u32::MAX;

/// Knock loose what one reversal of a shake (at energy `s.shake`) breaks
/// off the window.
///
/// Bonded snow (settled, wet, slush) fractures along lines that cut the
/// pile into sections, longer the more cohesive and deep it is, and a
/// broken section leaves whole, as a slab. The ends of the pile are its
/// weak points: a cornice overhanging an open end of the window breaks
/// off as soon as the shaking starts, then the pile peels from its free
/// edges inwards while cracks open across it more and more often as the
/// shaking goes on, until hardly anything is left. Light dry powder
/// sluffs off everywhere as spray; slush water and standing water splash
/// off; icicles snap, long ones first. What leaves the window is removed
/// from it here and carried by the returned pieces.
fn shake_loose(s: &mut Surface, now: f32, throw: Vec2) -> Option<ShakeBurst> {
    let e = s.shake;
    let n = s.hf.len();
    if n == 0 || e < 0.1 {
        return None;
    }
    let scale = s.scale;
    let s2 = scale * scale;
    let vol0 = s.hf.volume();
    let wsum = s.water.h.iter().sum::<f32>() * CELL;
    if vol0 <= 0.0 && wsum <= 0.0 && s.icicles.iter().all(|l| *l <= 0.0) {
        return None;
    }
    let seed = hash32((s.id as u32) ^ ((s.id >> 32) as u32).rotate_left(16) ^ (now * 1000.0) as u32);
    let rnd = |k: u32| hash_f(seed ^ hash32(k.wrapping_mul(0x9E37_79B9).wrapping_add(1)));
    // Everything escalates with the shake energy.
    let f_bond = 0.30 * smoothstep(0.5, 3.4, e);
    let f_crumb = 0.6 * smoothstep(1.2, 3.2, e);
    let f_powder = 0.36 * smoothstep(0.2, 3.2, e);
    let f_edge = smoothstep(0.15, 1.2, e);
    let f_water = 0.75 * smoothstep(0.1, 1.6, e);
    let deep = 0.6 + 0.1 * smoothstep(2.0, 4.0, e);
    // The end the snow is thrown towards lets go first.
    let tdir = if throw.x.abs() > throw.y.abs() * 0.3 { throw.x.signum() } else { 0.0 };
    let side = |d: f32| {
        if tdir == 0.0 {
            0.7
        } else if tdir == d {
            1.0
        } else {
            0.4
        }
    };
    let (kl, kr) = (side(-1.0), side(1.0));
    let (ol, or) = (if s.walls.0 { 0.0 } else { kl }, if s.walls.1 { 0.0 } else { kr });
    // Closeness to the open ends of the window (1 at the edge).
    let edge = |i: usize, reach: f32| {
        let dl = (i as f32 + 0.5) * CELL;
        let dr = (n as f32 - i as f32 - 0.5) * CELL;
        (ol * (-dl / reach).exp()).max(or * (-dr / reach).exp())
    };

    // 1. Fracture lines through the bonded pile: which sections break off
    //    (`cut` = share of their depth) and which section each cell is in.
    let thick = (0.3 * s.hf.max_height()).max(1.5 * scale);
    let pile = (0..n).find(|&i| s.hf.h[i] >= thick).zip((0..n).rev().find(|&i| s.hf.h[i] >= thick));
    let mut cut = vec![0.0f32; n];
    let mut sect = vec![NO_SECTION; n];
    let mut r_maxes: Vec<f32> = Vec::new();
    if let Some((l, r)) = pile {
        let end = r + 1;
        let reach = 60.0 * scale;
        // The pile's ends: an overhanging cornice at an open end of the
        // window goes at once; a free edge inside needs more; snow against
        // a wall is held.
        let weak_end = |at_window_end: bool, wall: bool, k_side: f32| {
            if at_window_end && wall {
                0.0
            } else if at_window_end {
                smoothstep(0.15, 1.0, e * k_side)
            } else {
                smoothstep(0.4, 3.0, e * k_side)
            }
        };
        let mut a = l;
        let mut k = 0u32;
        while a < end {
            // Sticky, settled, deep snow holds together in longer sections.
            let probe = (a + 4).min(end);
            let (mut hs, mut bs) = (0.0, 0.0);
            for i in a..probe {
                hs += s.hf.h[i];
                bs += s.hf.h[i] * bond_of(s, i);
            }
            let hm = hs / (probe - a) as f32;
            let bond = if hs > 0.0 { bs / hs } else { 0.0 };
            let len = (((14.0 + 36.0 * bond) * scale + 1.2 * hm) * (0.75 + 0.5 * rnd(k * 3))).clamp(8.0 * scale, 110.0 * scale);
            let cells = ((len / CELL).ceil() as usize).max(2);
            let mut b = (a + cells).min(end);
            if end - b < cells / 2 {
                b = end;
            }
            // Depth of the break: the bottom layer stays frozen to the window.
            let frac = (deep + 0.3 * bond).min(0.95);
            let mid = (a + b) / 2;
            let near = (kl * (-((mid - l) as f32 * CELL) / reach).exp()).max(kr * (-((r.saturating_sub(mid)) as f32 * CELL) / reach).exp());
            let mut p = (f_bond / frac * (1.0 + 1.5 * near)).min(1.0);
            if a == l {
                p = p.max(weak_end(l == 0, s.walls.0, kl));
            }
            if b == end {
                p = p.max(weak_end(end == n, s.walls.1, kr));
            }
            if rnd(k * 3 + 1) < p {
                let id = r_maxes.len() as u32;
                for i in a..b {
                    cut[i] = frac;
                    sect[i] = id;
                }
                // ... and comes off in blocks as big as the snow holds together.
                r_maxes.push(((7.0 + 9.0 * bond) * scale + 0.25 * hm).clamp(4.0 * scale, 16.0 * scale));
            }
            a = b;
            k += 1;
        }
    }

    // 2. Take it all off, cell by cell.
    let powder_target = (80.0 * s2).max(vol0 * f_powder / 18.0);
    let water_target = (14.0 * s2).max(wsum * f_water / 16.0);
    let mut pieces = Vec::new();
    let mut out = Released { big_x: s.rect.x + s.hf.width() * 0.5, ..Default::default() };
    let (mut slab, mut crumbs, mut powder, mut water, mut ice) = (Gather::default(), Gather::default(), Gather::default(), Gather::default(), Gather::default());
    let mut slab_sect = NO_SECTION;
    for i in 0..n {
        if sect[i] != slab_sect {
            if slab_sect != NO_SECTION {
                out.slab(&mut slab, r_maxes[slab_sect as usize], &mut pieces);
            }
            slab_sect = sect[i];
        }
        let h = s.hf.h[i];
        let w = s.water.h[i];
        let top = s.rect.y - s.ice.h[i];
        let x = s.rect.x + (i as f32 + 0.5) * CELL;
        let free = if w > 0.0 { s.free_water(i).min(w) } else { 0.0 };
        let mut share = 0.0;
        if h > 0.0 {
            let st = s.snow_state(i);
            let dens = s.hf.d[i];
            let left_over = pile.map_or(true, |(l, r)| i < l || i > r);
            let fp = (f_powder * (1.0 + 0.6 * edge(i, 60.0 * scale)) + f_edge * 0.8 * edge(i, 24.0 * scale)).min(0.92);
            let tp = h * st.powder * fp;
            // Thin left-overs only crumble off once the shaking is wild.
            let tb = h * (1.0 - st.powder) * if left_over { f_crumb } else { cut[i] };
            let took = tp + tb;
            if took > 0.0 {
                share = took / h;
                s.hf.h[i] = h - took;
                let y = top - (h - took) - took * 0.5;
                if tp > 0.0 {
                    powder.feed(i, tp * CELL, dens, x, y, powder_target, 14, ShakeKind::Powder, 0.0, &mut pieces);
                    out.powder += tp * CELL;
                }
                if tb > 0.0 && left_over {
                    crumbs.feed(i, tb * CELL, dens, x, y, 90.0 * s2, 16, ShakeKind::Slab, 6.0 * scale, &mut pieces);
                    out.slab += tb * CELL;
                } else if tb > 0.0 {
                    slab.put(i, tb * CELL, dens, x, y);
                }
            }
        }
        // Water held in the snow that left goes with it; standing water
        // splashes off.
        let tw = ((w - free) * share + free * f_water).min(w);
        if tw > 0.002 * scale {
            s.water.h[i] = w - tw;
            let y = top - s.hf.h[i] - 1.0 * scale;
            water.feed(i, tw * CELL, 1.0, x, y, water_target, 10, ShakeKind::Splash, 0.0, &mut pieces);
            out.water += tw * CELL;
        }
        // Icicles snap off, long ones (more leverage) first.
        let il = s.icicles[i];
        if il > 0.5 * scale && e > 0.3 {
            let lever = (il / (12.0 * scale)).sqrt();
            let strength = 0.8 + hash_f(hash32(s.id as u32 ^ (i as u32).wrapping_mul(0x85EB_CA6B)));
            if e * (0.35 + 0.65 * lever) > strength {
                let keep = if rnd(0x1CE0 + i as u32) < 0.6 { 0.0 } else { il * (0.15 + 0.4 * rnd(0x2CE0 + i as u32)) };
                let piece = il - keep;
                s.icicles[i] = keep;
                let area = piece * 0.25 * CELL;
                ice.feed(i, area, 1.0, x, s.rect.y + keep + piece * 0.5, 30.0 * s2, 3, ShakeKind::Shard, 0.0, &mut pieces);
                out.ice += area;
                out.ice_xw += area * x;
            }
        }
    }
    if slab_sect != NO_SECTION {
        out.slab(&mut slab, r_maxes[slab_sect as usize], &mut pieces);
    }
    pieces.extend(crumbs.piece(ShakeKind::Slab, 6.0 * scale));
    pieces.extend(powder.piece(ShakeKind::Powder, 0.0));
    pieces.extend(water.piece(ShakeKind::Splash, 0.0));
    pieces.extend(ice.piece(ShakeKind::Shard, 0.0));
    if pieces.is_empty() {
        return None;
    }

    // 3. Sounds.
    let snow_out = out.slab + out.powder;
    let total = snow_out + out.water + out.ice;
    let whoosh = if total > 6.0 * s2 && now - s.shake_sfx >= 0.12 {
        s.shake_sfx = now;
        Some((0.15 + 0.22 * e).min(1.0))
    } else {
        None
    };
    let avalanche = (snow_out >= (900.0 * s2).max(0.18 * vol0)).then(|| ((snow_out / (5000.0 * s2)).clamp(0.3, 1.0), out.big_x));
    let crunch = if out.ice > 0.0 {
        Some(((0.25 + out.ice / (60.0 * s2)).min(0.8), out.ice_xw / out.ice))
    } else if out.biggest > 150.0 * s2 {
        Some(((out.biggest / (2500.0 * s2)).clamp(0.15, 0.6), out.big_x))
    } else {
        None
    };
    Some(ShakeBurst { src: s.id, scale, energy: e, throw, pieces, whoosh, avalanche, crunch })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interval_subtraction() {
        assert_eq!(subtract_intervals(0.0, 10.0, &[(2.0, 4.0)]), vec![(0.0, 2.0), (4.0, 10.0)]);
        assert_eq!(subtract_intervals(0.0, 10.0, &[(-5.0, 15.0)]), vec![]);
        assert_eq!(subtract_intervals(0.0, 10.0, &[(10.0, 15.0)]), vec![(0.0, 10.0)]);
    }
}
