//! The simulation world: weather, falling particles, accumulated snow on
//! surfaces, rigid bodies (snowballs, snowmen, decorations) and vehicles.

use crate::bodies::Body;
use crate::config::Config;
use crate::math::{Rect, Rng, Vec2};
use crate::particles::{Debris, Flake};
use crate::surfaces::{MonitorInfo, SkySegment, Surface};
use crate::vehicles::Vehicle;
use crate::weather::WeatherState;

/// World units per height-field column.
pub const CELL: f32 = 4.0;

/// Snow letting go of a pile end: x, y, area, direction, source surface,
/// snow state at the end, density, water carried along.
type Shed = (f32, f32, f32, f32, u64, crate::thermal::SnowState, f32, f32);

/// Gravity for heavy objects (chunks, bodies) in DIPs/s².
pub const GRAVITY: f32 = 1150.0;

/// Slots of the sound-event gate: frequent sounds of one kind are spaced
/// out so a storm of impacts stays a pleasant patter (see
/// [`World::emit_limited`]).
pub(crate) mod sfx {
    pub const PLOP: usize = 0;
    pub const DRIP: usize = 1;
    pub const SIZZLE: usize = 2;
    pub const HISS: usize = 3;
    pub const AVALANCHE: usize = 4;
    pub const CRUNCH: usize = 5;
    pub const SLOTS: usize = 6;
}

/// Marker in `Debris::ignore_t` for a chunk of a slab avalanche that is
/// still sliding down its surface (`Debris::src`).
pub(crate) const SLIDING: f32 = 1.0e9;

/// Things that happened this frame (drained by the engine for audio and UI).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// The dog barked.
    Bark {
        x: f32,
    },
    /// The dog whined happily.
    Whine {
        x: f32,
    },
    /// A paw step in snow.
    Paw {
        amount: f32,
        x: f32,
    },
    /// The dog digs (paws scraping snow).
    Dig {
        x: f32,
    },
    /// The dog shakes snow off its coat.
    Shake {
        x: f32,
    },
    /// The user whistled for the dog.
    Whistle,
    /// A clump of snow lands softly (`amount` 0..1).
    Plop {
        amount: f32,
        x: f32,
    },
    /// Heat on snow or water (`amount` 0..1).
    Sizzle {
        amount: f32,
        x: f32,
    },
    /// Freeze spray hissing (`amount` 0..1).
    Hiss {
        amount: f32,
        x: f32,
    },
    /// A water drop lands.
    Drip {
        x: f32,
    },
    /// A slab of snow lets go and slides (`amount` 0..1).
    Avalanche {
        amount: f32,
        x: f32,
    },
    /// Snow crunch/swoosh; `amount` 0..1.
    Crunch {
        amount: f32,
        x: f32,
    },
    /// Heavy object landed.
    Thud {
        amount: f32,
        x: f32,
    },
    /// Snowman assembled or accessory attached.
    SnowmanBuilt {
        x: f32,
    },
    Accessory {
        x: f32,
    },
    /// Snowball or snowman smashed.
    Splat {
        amount: f32,
        x: f32,
    },
    Honk {
        x: f32,
    },
    Beep {
        x: f32,
    },
    Jingle {
        x: f32,
    },
    PlowStarted,
    PlowFinished,
    Whoosh {
        amount: f32,
    },
    // Air support: planes and what they drop.
    /// A snow-clearing plane flies in over a monitor (propeller drone).
    Plane {
        x: f32,
    },
    /// A snow-blaster pops and throws snow out of a crater (`amount` 0..1).
    Blast {
        amount: f32,
        x: f32,
    },
    /// A flame drop bursts into fire on the snow (`amount` 0..1).
    Flame {
        amount: f32,
        x: f32,
    },
    /// A happy (or startled) little yip from the dog.
    Yip {
        x: f32,
    },
    /// The dog's jaws snapping shut on nothing (a playful snap).
    Chomp {
        x: f32,
    },
    /// The dog sneezed.
    Sneeze {
        x: f32,
    },
    /// Quick sniffs (or a grumpy huff).
    Snuffle {
        x: f32,
    },
    /// A squeaky toy squeezed (bitten, grabbed or dropped hard).
    Squeak {
        x: f32,
    },
    /// The dog crunching a treat.
    Munch {
        x: f32,
    },
}

#[derive(Clone, Debug)]
pub struct Hint {
    pub text: String,
    /// Where to show it; `None` = bottom centre of the primary monitor.
    pub at: Option<Vec2>,
    pub life: f32,
    pub max_life: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Cursor {
    pub pos: Vec2,
    pub prev: Vec2,
    /// Smoothed velocity in world units per second.
    pub vel: Vec2,
    pub valid: bool,
    pub(crate) history: [(Vec2, f32); 6],
    pub(crate) hist_i: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Grab {
    pub body: u32,
    pub offset: Vec2,
    pub start_pos: Vec2,
    pub start_time: f64,
    /// Snowball freshly scooped out of a pile on this press.
    pub scooped: Option<(u64, f32)>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WorldStats {
    pub flakes: usize,
    pub debris: usize,
    pub bodies: usize,
    pub snowmen: usize,
    pub vehicles: usize,
    /// Total accumulated snow area (units²).
    pub snow_area: f32,
}

pub struct World {
    pub cfg: Config,
    pub weather: WeatherState,
    pub rng: Rng,
    pub time: f64,
    pub monitors: Vec<MonitorInfo>,
    pub bounds: Rect,
    pub sky: Vec<SkySegment>,
    /// z-order: index 0 topmost; floors always last.
    pub surfaces: Vec<Surface>,
    pub flakes: Vec<Flake>,
    pub debris: Vec<Debris>,
    pub bodies: Vec<Body>,
    pub vehicles: Vec<Vehicle>,
    pub cursor: Cursor,
    pub interactive: bool,
    pub grab: Option<Grab>,
    pub events: Vec<Event>,
    pub hints: Vec<Hint>,
    /// Spawning of new flakes (false while paused / quitting).
    pub snowing: bool,
    /// Quit animation progress (seconds) — collisions disabled.
    pub quitting: Option<f32>,
    /// 0.15..1 adaptive quality multiplier for particle counts.
    pub quality: f32,
    pub next_id: u32,
    pub(crate) layout_dirty: bool,
    pub(crate) plow_cooldown: f32,
    pub(crate) window_plow_cooldown: f32,
    pub(crate) schedule_timer: f32,
    pub(crate) side_acc: f32,
    pub(crate) last_interaction: f64,
    /// Snow resting on the mouse pointer (area).
    pub cursor_snow: f32,
    pub(crate) cursor_prev_vel: Vec2,
    pub(crate) roller_timer: f32,
    pub(crate) drift_acc: f32,
    /// Snowman Workshop tool state.
    pub tools: crate::tools::ToolState,
    pub dog: Option<crate::dog::Dog>,
    /// Where the dog wants the mouse pointer this frame (the platform
    /// moves it there), if it is carrying it.
    pub cursor_request: Option<Vec2>,
    /// The platform says moving the pointer is harmless right now (it is
    /// visible, no button is held, no full-screen app under it).
    pub cursor_free: bool,
    /// Sound-event gate: (cool-down left, last amount) per `sfx` slot.
    pub(crate) sfx_gate: [(f32, f32); sfx::SLOTS],
    /// Road salt: grains in flight and salt lying in the snow.
    pub salt: crate::salt::Salt,
    /// Snow-clearing planes, what they drop and their effects.
    pub air: crate::aircraft::AirOps,
    /// Frosty paw prints the dog left on the glass while walking on air.
    pub glass_prints: Vec<crate::dog::GlassPrint>,
    /// A whistle being blown at a point (drawn for a moment).
    pub whistle_fx: Option<crate::dog::WhistleFx>,
}

impl World {
    pub fn new(cfg: Config, seed: u64) -> Self {
        let params = cfg.weather_params();
        let mut w = World {
            weather: WeatherState::new(params),
            cfg,
            rng: Rng::new(seed),
            time: 0.0,
            monitors: Vec::new(),
            bounds: Rect::new(0.0, 0.0, 1920.0, 1080.0),
            sky: Vec::new(),
            surfaces: Vec::new(),
            flakes: Vec::with_capacity(4096),
            debris: Vec::with_capacity(1024),
            bodies: Vec::new(),
            vehicles: Vec::new(),
            cursor: Cursor::default(),
            interactive: false,
            grab: None,
            events: Vec::new(),
            hints: Vec::new(),
            snowing: true,
            quitting: None,
            quality: 1.0,
            next_id: 1,
            layout_dirty: true,
            plow_cooldown: 30.0,
            window_plow_cooldown: 90.0,
            schedule_timer: 0.0,
            side_acc: 0.0,
            last_interaction: 0.0,
            cursor_snow: 0.0,
            cursor_prev_vel: Vec2::ZERO,
            roller_timer: 0.0,
            drift_acc: 0.0,
            tools: crate::tools::ToolState::default(),
            dog: None,
            cursor_request: None,
            cursor_free: false,
            sfx_gate: [(0.0, 0.0); sfx::SLOTS],
            salt: crate::salt::Salt::default(),
            air: crate::aircraft::AirOps::default(),
            glass_prints: Vec::new(),
            whistle_fx: None,
        };
        w.snowing = w.cfg.snowing;
        w
    }

    /// Apply a changed configuration (weather transitions smoothly).
    pub fn set_config(&mut self, cfg: Config) {
        let new_params = cfg.weather_params();
        let preset_changed = cfg.weather != self.cfg.weather;
        let layout = cfg.physics != self.cfg.physics || cfg.dock.snow_on_dock != self.cfg.dock.snow_on_dock;
        self.cfg = cfg;
        if preset_changed {
            self.weather.transition_to(new_params, self.cfg.transition_seconds);
        } else if *self.weather.target() != new_params {
            // Live slider edits: short transition so it feels responsive.
            self.weather.transition_to(new_params, 0.6);
        }
        if layout {
            self.layout_dirty = true;
        }
        self.snowing = self.cfg.snowing && self.quitting.is_none();
    }

    pub fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        id
    }

    /// Push a sound event unless one from the same `slot` went out less
    /// than `gap` seconds ago. A clearly bigger one (`amount` more than
    /// twice the last) may still cut in, so a heavy plop is never lost
    /// behind a patter of small ones.
    pub(crate) fn emit_limited(&mut self, slot: usize, gap: f32, amount: f32, e: Event) -> bool {
        let (cool, last) = &mut self.sfx_gate[slot];
        if *cool > 0.0 && amount < *last * 2.0 + 0.15 {
            return false;
        }
        *cool = gap;
        *last = amount;
        self.events.push(e);
        true
    }

    pub fn hint(&mut self, text: impl Into<String>, at: Option<Vec2>, seconds: f32) {
        if !self.cfg.interaction.show_hints {
            return;
        }
        let text = text.into();
        self.hints.retain(|h| h.text != text);
        self.hints.push(Hint { text, at, life: seconds, max_life: seconds });
        if self.hints.len() > 3 {
            self.hints.remove(0);
        }
    }

    /// Advance the simulation by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 {
            return;
        }
        self.time += dt as f64;
        for g in self.sfx_gate.iter_mut() {
            g.0 -= dt;
        }
        self.weather.update(dt);
        if self.layout_dirty {
            self.refresh_layout();
        }
        if let Some(t) = self.quitting.as_mut() {
            *t += dt;
        }
        self.update_cursor_physics(dt);
        self.update_tools(dt);
        self.spawn_flakes(dt);
        self.update_flakes(dt);
        self.update_debris(dt);
        self.update_surfaces(dt);
        self.update_thermal(dt);
        self.update_bodies(dt);
        self.update_dog(dt);
        self.update_vehicles(dt);
        self.schedule_vehicles(dt);
        self.update_salt(dt);
        self.update_aircraft(dt);
        for h in self.hints.iter_mut() {
            h.life -= dt;
        }
        self.hints.retain(|h| h.life > 0.0);
        for s in self.surfaces.iter_mut() {
            s.moved = Vec2::ZERO;
        }
    }

    pub fn stats(&self) -> WorldStats {
        WorldStats {
            flakes: self.flakes.len(),
            debris: self.debris.len(),
            bodies: self.bodies.len(),
            snowmen: self.bodies.iter().filter(|b| b.snowman().is_some()).count(),
            vehicles: self.vehicles.len(),
            snow_area: self.surfaces.iter().map(|s| s.hf.volume()).sum(),
        }
    }

    /// Leave a mark in the snow of surface `si` around world x: the snow is
    /// pressed down (denser, lower) and the mark is remembered for drawing
    /// until fresh snow covers it. `strength` 0..1, `half_width` in world units.
    pub fn stamp_print(&mut self, si: usize, x: f32, half_width: f32, strength: f32, kind: u8) {
        let t_init = self.temperature().min(0.0);
        let Some(s) = self.surfaces.get_mut(si) else { return };
        s.ensure_thermal(t_init);
        let lx = x - s.rect.x;
        let Some(c) = s.hf.cell_of(lx) else { return };
        if s.hf.h[c] < 0.5 {
            return;
        }
        let k = strength.clamp(0.0, 1.0);
        s.hf.compact(lx - half_width, lx + half_width, 1.0 - 0.3 * k, 0.0);
        let a = ((lx - half_width) / CELL).floor().max(0.0) as usize;
        let b = (((lx + half_width) / CELL).ceil().max(0.0) as usize).min(s.prints.len());
        for i in a..b {
            s.prints[i] = (s.prints[i] + k).min(1.0);
            s.print_kind[i] = kind;
        }
        s.quiet = 0.0;
    }

    /// Settle, melt and shed snow on every active surface.
    fn update_surfaces(&mut self, dt: f32) {
        let fluff = self.cfg.physics.fluffiness;
        let melt = if self.cfg.physics.melting { self.weather.current.melt_rate } else { 0.0 };
        let t_init = self.temperature().min(0.0);
        // x, y, area, direction, source, end-of-pile snow state, density, water
        let mut sheds: Vec<Shed> = Vec::new();
        let k_fluff = 0.7 + 0.6 * fluff;
        for s in self.surfaces.iter_mut() {
            if !s.active() {
                continue;
            }
            s.quiet += dt;
            s.ensure_thermal(t_init);
            // Fresh snow slowly fills footprints and tracks.
            let fill = (-dt * (0.01 + if self.snowing { 0.08 * self.weather.current.intensity } else { 0.0 })).exp();
            for p in s.prints.iter_mut() {
                *p *= fill;
            }
            let scale = s.scale;
            // Each kind of snow stands at its own angle: wet, sticky snow
            // in steep walls, powder in soft mounds, slush nearly flat.
            let n = s.hf.len();
            let mut rep = std::mem::take(&mut s.rep);
            let mut mob = std::mem::take(&mut s.mob);
            rep.resize(n, 0.0);
            mob.resize(n, 1.0);
            for i in 0..n {
                let st = s.snow_state(i);
                rep[i] = (2.4 - 0.8 * st.powder + 3.8 * st.cohesion) * (1.0 - 0.85 * st.slush) * k_fluff * (CELL / 4.0);
                mob[i] = 1.0 + 0.6 * st.slush;
            }
            // Cornices: sticky snow overhangs an open edge much further.
            // The dock's rounded capsule ends hold a soft snow cap.
            let cap_k = if s.kind == crate::surfaces::SurfaceKind::Dock { 2.2 } else { 1.0 };
            let hold = |st: crate::thermal::SnowState| (0.8 + 1.6 * fluff + 7.0 * st.cohesion) * (1.0 - st.slush) * scale * cap_k;
            let (end_l, end_r) = if n > 0 { (s.snow_state(0), s.snow_state(n - 1)) } else { Default::default() };
            let shed = s.hf.settle_var(&rep, &mob, 0.55, 0.022, s.walls, (hold(end_l), hold(end_r)));
            s.rep = rep;
            s.mob = mob;
            if s.moved == Vec2::ZERO {
                s.vel *= (-8.0 * dt).exp();
            }
            if melt > 0.0 {
                s.hf.melt(melt * 0.03 * scale * dt);
            }
            // Gently relax towards a lowered maximum depth.
            let cap = s.max_depth * 2.0;
            if s.hf.max_height() > cap {
                for v in s.hf.h.iter_mut() {
                    if *v > cap {
                        *v = (*v - 8.0 * scale * dt).max(cap);
                    }
                }
            }
            s.shed_acc[0] += shed.left;
            s.shed_acc[1] += shed.right;
            // Powder sluffs off in small amounts, wet snow lets go in heavy clumps.
            let thr = |st: crate::thermal::SnowState| (10.0 - 5.0 * st.powder + 14.0 * st.cohesion) * scale * scale;
            for (side, st) in [(0usize, end_l), (1usize, end_r)] {
                if s.shed_acc[side] <= thr(st) || n == 0 {
                    continue;
                }
                let i = if side == 0 { 0 } else { n - 1 };
                let h = s.hf.h[i];
                // Slush takes its water with it.
                let water = if st.slush > 0.2 { (s.water.h[i] * 0.6).max(0.0) } else { 0.0 };
                s.water.h[i] -= water;
                let (x, dir) = if side == 0 { (s.rect.x - 2.0, -1.0) } else { (s.x1() + 2.0, 1.0) };
                sheds.push((x, s.rect.y - h * 0.6, s.shed_acc[side], dir, s.id, st, s.hf.d[i], water * CELL));
                s.shed_acc[side] = 0.0;
            }
        }
        for (x, y, area, dir, src, st, dens, water) in sheds {
            let scale = self.scale_at(Vec2::new(x, y));
            if st.powder > 0.5 {
                // A fine powder sluff that drifts down.
                let parts = 4;
                for _ in 0..parts {
                    let vel = Vec2::new(dir * self.rng.range(15.0, 60.0) * scale, self.rng.range(-30.0, 10.0) * scale);
                    let at = Vec2::new(x, y + self.rng.range(-4.0, 4.0) * scale);
                    self.spawn_spray(at, vel, area / parts as f32, scale, src, false);
                    if let Some(d) = self.debris.last_mut() {
                        d.dens = dens;
                    }
                }
            } else {
                let vel = Vec2::new(dir * self.rng.range(10.0, 35.0) * scale, self.rng.range(-10.0, 15.0));
                self.spawn_chunks(crate::surfaces::ChunkSpawn { x, y, area, vel, src, scale, dens }, false);
            }
            if water > 0.0 {
                self.spawn_drop(Vec2::new(x + dir * 2.0 * scale, y), water, scale, 0, y);
            }
        }
        self.wind_transport(dt);
        self.update_slabs(dt);
    }

    /// Slab avalanches. Settled or wet snow is a bonded layer: on an open
    /// ledge it builds up steep and heavy near the edge until the slab
    /// cracks along a fracture line (the crown) and slides off as a train
    /// of connected blocks, leaving a step in the remaining snow. A jolted
    /// window lowers the load the slab can hold. Powder never forms slabs;
    /// it sluffs off in small amounts instead (see `update_surfaces`).
    fn update_slabs(&mut self, dt: f32) {
        if self.quitting.is_some() {
            return;
        }
        // (surface index, side 0 = left / 1 = right, zone cells, stability)
        let mut releases: Vec<(usize, usize, usize, f32)> = Vec::new();
        for (si, s) in self.surfaces.iter_mut().enumerate() {
            s.jolt *= (-5.0 * dt).exp();
            s.slab_t -= dt;
            if !s.active() || s.walls == (true, true) || matches!(s.kind, crate::surfaces::SurfaceKind::Floor | crate::surfaces::SurfaceKind::Taskbar) {
                continue;
            }
            let jolted = s.jolt > 0.25 && s.slab_t < 0.3;
            if s.slab_t > 0.0 && !jolted {
                continue;
            }
            // Check a few times a second, staggered between surfaces.
            s.slab_t = 0.22 + 0.06 * crate::math::hash_f(s.id as u32 ^ (self.time * 13.0) as u32);
            let n = s.hf.len();
            let scale = s.scale;
            let zone = ((40.0 * scale) as usize).min(n * 2 / 5);
            if zone < 6 || s.hf.max_height() < 6.0 * scale {
                continue;
            }
            for side in 0..2usize {
                if (side == 0 && s.walls.0) || (side == 1 && s.walls.1) {
                    continue;
                }
                // Only the edge the jolt throws the snow towards gets the boost.
                let dir_k = if s.jolt_dir == 0.0 || (side == 0) == (s.jolt_dir < 0.0) { 1.0 } else { 0.25 };
                let stab = slab_stability(s, side, zone) * (1.0 + s.jolt * dir_k);
                if stab <= 1.0 {
                    continue;
                }
                // Hazard grows quickly past the threshold.
                let rate = 0.8 + 6.0 * (stab - 1.0);
                if self.rng.chance(1.0 - (-rate * 0.25).exp()) || stab > 1.5 {
                    releases.push((si, side, zone, stab));
                    s.slab_t = 2.5;
                    break;
                }
            }
        }
        for (si, side, zone, stab) in releases {
            self.release_slab(si, side, zone, stab);
        }
    }

    /// Break a slab off the `side` end of surface `si` and send it sliding.
    fn release_slab(&mut self, si: usize, side: usize, zone: usize, stab: f32) {
        let (sid, scale, n, rect, jolt) = {
            let s = &self.surfaces[si];
            (s.id, s.scale, s.hf.len(), s.rect, s.jolt)
        };
        // The fracture line runs somewhere in the loaded zone, but never
        // behind a snowman or ball sitting on the slab: it anchors the snow.
        let mut crown = self.rng.range_i((zone as i32 / 2).max(3), zone as i32 + 1) as usize;
        for b in self.bodies.iter() {
            if b.support != crate::bodies::Support::Surface(sid) {
                continue;
            }
            let c = ((b.pos.x - b.r - rect.x) / CELL).floor();
            let c2 = ((b.pos.x + b.r - rect.x) / CELL).ceil();
            let from_edge = if side == 0 { c } else { n as f32 - c2 };
            if from_edge >= 0.0 {
                crown = crown.min(from_edge as usize);
            } else if (side == 0 && c2 > 0.0) || (side == 1 && c < n as f32) {
                crown = 0;
            }
        }
        if crown < 3 {
            return;
        }
        let bond = {
            let s = &self.surfaces[si];
            let mid = if side == 0 { crown / 2 } else { n - 1 - crown / 2 };
            let st = s.snow_state(mid);
            st.cohesion.max(st.slush).max(((s.hf.d[mid] - 0.17) / 0.1).clamp(0.0, 1.0))
        };
        let frac = (0.5 + 0.25 * bond + 0.1 * jolt).min(0.85);
        let dir = if side == 0 { -1.0 } else { 1.0 };
        let speed = (55.0 + 50.0 * (stab - 1.0).min(1.0) + 70.0 * jolt.min(1.5)) * scale;
        let block = ((3.0 * scale).round() as usize).max(2);
        let mut total = 0.0;
        let mut k = 0;
        while k < crown {
            let k1 = (k + block).min(crown);
            let (vol, mass, x, ground) = {
                let s = &mut self.surfaces[si];
                let mut vol = 0.0;
                let mut mass = 0.0;
                for kk in k..k1 {
                    let i = if side == 0 { kk } else { n - 1 - kk };
                    let h = s.hf.h[i];
                    let t = (h * frac).min(h - 1.0 * scale).max(0.0);
                    s.hf.h[i] -= t;
                    vol += t;
                    mass += t * s.hf.d[i];
                }
                s.quiet = 0.0;
                let mid = (k + k1) as f32 * 0.5;
                let lx = if side == 0 { mid * CELL } else { (n as f32 - mid) * CELL };
                (vol * CELL, mass * CELL, rect.x + lx, rect.y - s.hf.height_at(lx) - s.ice.height_at(lx))
            };
            k = k1;
            if vol <= 0.0 {
                continue;
            }
            total += vol;
            let r = (vol / std::f32::consts::PI).sqrt().clamp(1.5 * scale, 16.0 * scale);
            let d = crate::particles::Debris {
                pos: Vec2::new(x, ground - r * 0.75),
                vel: Vec2::new(dir * speed, 0.0),
                area: vol,
                r,
                kind: crate::particles::DebrisKind::Chunk,
                life: 6.0,
                max_life: 6.0,
                rot: self.rng.range(-0.2, 0.2),
                spin: 0.0,
                src: sid,
                ignore_t: SLIDING,
                no_land: false,
                into_depth: false,
                seed: self.rng.next_u32(),
                dens: (mass / vol).clamp(crate::heightfield::MIN_DENSITY, crate::heightfield::MAX_DENSITY),
            };
            self.debris.push(d);
        }
        if total <= 0.0 {
            return;
        }
        // A puff of powder bursts out along the crack.
        let crack_x = rect.x + if side == 0 { crown as f32 * CELL } else { (n - crown) as f32 * CELL };
        let crack_y = rect.y - self.surfaces[si].hf.height_at(crack_x - rect.x);
        self.spawn_puffs(Vec2::new(crack_x, crack_y), 5, 70.0, scale);
        let amount = (total / (6000.0 * scale * scale)).clamp(0.25, 1.0);
        self.emit_limited(sfx::AVALANCHE, 1.0, amount, Event::Avalanche { amount, x: crack_x });
    }

    /// Wind moves loose surface snow downwind (drifts pile up against
    /// walls and on the lee side), whips spindrift off the crests and, in
    /// strong gusts, forms natural snow rollers.
    fn wind_transport(&mut self, dt: f32) {
        let wind = self.weather.wind;
        let erode = crate::thermal::wind_erodibility(self.temperature());
        let eff = ((wind.abs() - 140.0) / 380.0).clamp(0.0, 1.6) * erode;
        if eff <= 0.0 || self.quitting.is_some() {
            return;
        }
        let dir: i32 = if wind > 0.0 { 1 } else { -1 };
        let mut spills: Vec<(f32, f32, f32, f32)> = Vec::new();
        let mut spindrift: Vec<(f32, f32, f32)> = Vec::new();
        let q = self.quality;
        let deep = self.cfg.physics.deep_snow;
        for s in self.surfaces.iter_mut() {
            if !s.active() || s.hf.max_height() < 1.0 {
                continue;
            }
            let scale = s.scale;
            let wrap_above = crate::aircraft::lee_wrap_height(s, deep);
            // The packed bottom layer does not blow away.
            let base = 2.0 * scale;
            // Upwind advection of the loose layer at ~14 px/s per unit of wind effect.
            let rate = (3.5 * eff * dt).min(0.5);
            let n = s.hf.len();
            let mut out = 0.0;
            // Walk from the downwind end so snow moves one cell per step.
            for step in 0..n {
                let i = if dir > 0 { n - 1 - step } else { step };
                if !s.exposed[i] {
                    continue;
                }
                let loose = (s.hf.h[i] - base).max(0.0);
                if loose <= 0.0 {
                    continue;
                }
                // Sticky wet snow and slush do not blow; powder does.
                let st = s.snow_state(i);
                let m = loose * rate * (1.0 - st.cohesion) * (1.0 - st.slush) * (0.7 + 0.6 * st.powder);
                let j = i as i32 + dir;
                if j < 0 || j >= n as i32 {
                    if s.walls == (true, true) {
                        // Deep ground snow: past the lee drift, blown snow
                        // comes back in at the upwind end.
                        if s.hf.h[i] > wrap_above {
                            s.hf.transfer(i, if dir > 0 { 0 } else { n - 1 }, m);
                        }
                        continue;
                    }
                    s.hf.h[i] -= m;
                    out += m;
                } else {
                    s.hf.transfer(i, j as usize, m);
                }
            }
            if out > 0.0 {
                let x = if dir > 0 { s.x1() } else { s.x0() };
                let h = if dir > 0 { s.hf.h[n - 1] } else { s.hf.h[0] };
                spills.push((x, s.rect.y - h, out * CELL, scale));
            }
            // Spindrift streaming off the crests.
            let mut k = eff * 0.9 * q * dt * (n as f32 / 120.0);
            while k > 0.0 {
                if self.rng.f32() < k.min(1.0) {
                    let i = self.rng.range_i(0, n as i32) as usize;
                    let h = s.hf.h[i];
                    if s.exposed[i] && h > 3.0 * scale {
                        let take = (1.4 * scale * scale / CELL).min(h - 2.0 * scale);
                        s.hf.h[i] -= take;
                        spindrift.push((s.rect.x + (i as f32 + 0.5) * CELL, s.rect.y - h, take * CELL));
                    }
                }
                k -= 1.0;
            }
        }
        for (x, y, area, scale) in spills {
            self.drift_acc += area;
            if self.drift_acc > 3.0 * scale * scale {
                let a = self.drift_acc;
                self.drift_acc = 0.0;
                let vel = Vec2::new(wind * 0.55, -self.rng.range(20.0, 70.0) * scale);
                self.spawn_spray(Vec2::new(x, y), vel, a, scale, 0, false);
            }
        }
        for (x, y, area) in spindrift {
            let scale = self.scale_at(Vec2::new(x, y));
            let vel = Vec2::new(wind * self.rng.range(0.45, 0.8), -self.rng.range(30.0, 110.0) * scale);
            self.spawn_spray(Vec2::new(x, y), vel, area, scale, 0, false);
        }
        // Snow rollers: in a strong gale loose snow occasionally curls
        // into a little cylinder that rolls downwind and grows.
        self.roller_timer -= dt;
        if eff > 0.5 && self.roller_timer <= 0.0 {
            self.roller_timer = self.rng.range(6.0, 16.0) / eff;
            let rollers = self.bodies.iter().filter(|b| b.is_snowball() && b.r < 25.0 * b.scale).count();
            if rollers < 5 {
                let cands: Vec<usize> = self.surfaces.iter().enumerate().filter(|(_, s)| s.active() && s.fill() > 0.35).map(|(i, _)| i).collect();
                if !cands.is_empty() {
                    let si = cands[self.rng.range_i(0, cands.len() as i32) as usize];
                    let n = self.surfaces[si].hf.len();
                    let i = self.rng.range_i((n / 8) as i32, (7 * n / 8).max(n / 8 + 1) as i32) as usize;
                    let (x, top, scale, ok) = {
                        let s = &mut self.surfaces[si];
                        let scale = s.scale;
                        let r = 4.0 * scale;
                        let need = std::f32::consts::PI * r * r;
                        let lx = (i as f32 + 0.5) * CELL;
                        let got = s.hf.take(lx - 10.0 * scale, lx + 10.0 * scale, need / (5.0 * scale), 0.0);
                        (s.rect.x + lx, s.rect.y - s.hf.height_at(lx), scale, got > need * 0.5)
                    };
                    if ok {
                        let vel = Vec2::new(wind * 0.3, -40.0 * scale);
                        self.spawn_snowball(Vec2::new(x, top - 4.0 * scale), 4.0 * scale, vel);
                    }
                }
            }
        }
    }

    /// Start the quit animation: remaining snow and objects fall away.
    pub fn begin_quit(&mut self) {
        if self.quitting.is_some() {
            return;
        }
        self.quitting = Some(0.0);
        self.snowing = false;
        self.grab = None;
        for i in 0..self.surfaces.len() {
            self.dump_surface(i, true);
        }
        for b in self.bodies.iter_mut() {
            b.held = false;
            b.support = crate::bodies::Support::None;
            b.sleep = 0.0;
            b.vel.y -= 120.0;
            b.spin += 1.5;
        }
        for v in self.vehicles.iter_mut() {
            v.lose_ground();
        }
        for f in self.flakes.iter_mut() {
            f.vel.y += 150.0;
        }
    }

    /// True once the quit animation has finished (or nothing is left).
    pub fn quit_done(&self) -> bool {
        match self.quitting {
            Some(t) => t > 3.5 || (t > 0.4 && self.debris.is_empty() && self.bodies.is_empty() && self.flakes.len() < 30),
            None => false,
        }
    }

    /// Quit animation fade factor (1 → 0).
    pub fn quit_fade(&self) -> f32 {
        match self.quitting {
            Some(t) => (1.0 - (t - 2.5).max(0.0)).clamp(0.0, 1.0),
            None => 1.0,
        }
    }

    /// Remove all accumulated snow and loose snowballs (snowmen stay).
    pub fn clear_all_snow(&mut self) {
        for i in 0..self.surfaces.len() {
            self.dump_surface(i, true);
        }
        let mut gone = Vec::new();
        for b in self.bodies.iter() {
            if b.is_snowball() && !b.held {
                gone.push(b.id);
            }
        }
        for id in gone {
            self.splat_body(id, true);
        }
        self.events.push(Event::Whoosh { amount: 1.0 });
    }

    /// Total snow area on floors and taskbars of one monitor relative to capacity.
    pub fn ground_fill(&self) -> f32 {
        let mut best: f32 = 0.0;
        for s in self.surfaces.iter() {
            if matches!(s.kind, crate::surfaces::SurfaceKind::Floor | crate::surfaces::SurfaceKind::Taskbar) && s.active() {
                best = best.max(s.fill());
            }
        }
        best
    }

    pub fn drain_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }
}

/// How close the snow near one open end of a surface is to breaking off as
/// a slab (> 1 = unstable). It weighs the load (water-equivalent depth)
/// on the edge zone against what the bonded layer can hold, and steep,
/// cornice-like edges are the most fragile. Only bonded snow (settled,
/// wet or slush) counts; loose powder scores 0.
pub(crate) fn slab_stability(s: &Surface, side: usize, zone: usize) -> f32 {
    let n = s.hf.len();
    if zone < 4 || zone > n {
        return 0.0;
    }
    let idx = |k: usize| if side == 0 { k } else { n - 1 - k };
    let mut vol = 0.0;
    let mut mass = 0.0;
    for k in 0..zone {
        let i = idx(k);
        vol += s.hf.h[i];
        mass += s.hf.h[i] * s.hf.d[i];
    }
    if vol <= 0.0 {
        return 0.0;
    }
    let mut coh = 0.0;
    let mut slush = 0.0;
    for k in [zone / 4, zone / 2, 3 * zone / 4] {
        let st = s.snow_state(idx(k));
        coh += st.cohesion / 3.0;
        slush += st.slush / 3.0;
    }
    let dm = mass / vol;
    let settled = ((dm - 0.17) / 0.1).clamp(0.0, 1.0);
    let bond = settled.max(coh).max(slush);
    if bond < 0.35 {
        return 0.0;
    }
    let load = mass / zone as f32 / 0.3;
    let h_edge = 0.5 * (s.hf.h[idx(0)] + s.hf.h[idx(1)]);
    let h_in = s.hf.h[idx(zone / 2)];
    let steep = ((h_in - h_edge) / (zone as f32 * 0.5 * CELL) / 0.5).clamp(0.0, 1.0);
    let hold = (s.max_depth * (0.36 + 0.3 * coh) * (1.0 - 0.4 * slush)).max(4.0 * s.scale);
    load / hold * (0.8 + 0.4 * steep) * (0.6 + 0.4 * bond)
}
