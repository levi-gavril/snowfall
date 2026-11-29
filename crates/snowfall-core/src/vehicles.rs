//! Miniature snow-clearing vehicles that interact with the real snow
//! height-fields: plows push snow into a travelling mound and leave a
//! snowbank, the snowblower throws it off the plane, the truck and robot
//! carry it away.
//!
//! There is only ever one ground vehicle. It drives one route along the
//! bottom of the whole desktop ([`World::ground_route`]), from the left
//! edge of the leftmost monitor to the right: over a bezel straight onto
//! the next monitor's taskbar or floor (a short ramp where their heights
//! differ a little, a drop down a step, a hop up one), out of one monitor
//! edge and in at the next where the grounds do not meet, and from
//! the last monitor's outer edge round to the first one's while it still
//! has laps to drive. Mini plows parachute onto window tops on their own.

use crate::bodies::{BodyKind, Support};
use crate::math::{approach, lerp, smoothstep, v2, Color, Rect, Vec2};
use crate::particles::find_landing;
use crate::surfaces::SurfaceKind;
use crate::world::{Event, World, CELL, GRAVITY};
use serde::{Deserialize, Serialize};

/// Grounds whose facing ends are at most this far apart (DIPs) join up.
const BRIDGE: f32 = 24.0;
/// Biggest height step (DIPs) taken as a ramp (two taskbars of slightly
/// different heights). A bigger step down is driven off and dropped, a
/// step up of up to `HOP_MAX` is hopped up.
const RAMP_MAX: f32 = 14.0;
/// Highest step (DIPs) the vehicle hops up; beyond it, it leaves through
/// the monitor edge and comes in through the next one's.
const HOP_MAX: f32 = 160.0;
/// The automatic run starts at this share of the configured threshold, so
/// the ground gets cleared well before it is deep.
const EARLY: f32 = 0.5;
/// Laps the ground vehicle adds by itself while the ground stays snowy.
const AUTO_LAPS: u32 = 3;
/// Laps "Send snowplow" can queue up on the vehicle already out.
const MAX_QUEUED_LAPS: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VehicleKind {
    Plow,
    Bulldozer,
    Snowblower,
    Truck,
    Christmas,
    Robot,
    /// Pick a different vehicle each time.
    Random,
}

impl VehicleKind {
    pub const ALL: [VehicleKind; 6] = [VehicleKind::Plow, VehicleKind::Bulldozer, VehicleKind::Snowblower, VehicleKind::Truck, VehicleKind::Christmas, VehicleKind::Robot];
    pub fn name(self) -> &'static str {
        match self {
            VehicleKind::Plow => "Snowplow",
            VehicleKind::Bulldozer => "Bulldozer",
            VehicleKind::Snowblower => "Snowblower",
            VehicleKind::Truck => "Snow truck",
            VehicleKind::Christmas => "Christmas plow",
            VehicleKind::Robot => "Clean-up robot",
            VehicleKind::Random => "Surprise me",
        }
    }
    /// (body length, height, blade protrusion, base speed) in DIPs.
    pub fn dims(self) -> (f32, f32, f32, f32) {
        match self {
            VehicleKind::Plow => (78.0, 54.0, 18.0, 150.0),
            VehicleKind::Bulldozer => (88.0, 58.0, 20.0, 105.0),
            VehicleKind::Snowblower => (66.0, 50.0, 16.0, 118.0),
            VehicleKind::Truck => (106.0, 62.0, 18.0, 170.0),
            VehicleKind::Christmas => (80.0, 56.0, 18.0, 150.0),
            VehicleKind::Robot => (46.0, 52.0, 10.0, 125.0),
            VehicleKind::Random => (78.0, 54.0, 18.0, 150.0),
        }
    }
    fn pushes(self) -> bool {
        matches!(self, VehicleKind::Plow | VehicleKind::Bulldozer | VehicleKind::Christmas)
    }
    /// Height of the snow mound the blade can push.
    fn blade_height(self) -> f32 {
        match self {
            VehicleKind::Bulldozer => 34.0,
            VehicleKind::Truck => 26.0,
            _ => 26.0,
        }
    }
    /// Deepest snow (DIPs at scale 1) cleared down to the ground in one
    /// pass. Deeper snow is cut a layer at a time: the vehicle rides on the
    /// packed rest and the next lap takes the next layer.
    fn cut_depth(self) -> f32 {
        match self {
            VehicleKind::Bulldozer => 130.0,
            VehicleKind::Truck => 104.0,
            VehicleKind::Snowblower => 90.0,
            VehicleKind::Robot => 70.0,
            _ => 96.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VState {
    Driving,
    Blocked,
    Reversing,
    Falling,
    Done,
}

/// The ground vehicle's progress along the desktop route.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tour {
    /// This is the one ground vehicle driving the desktop route.
    pub on: bool,
    /// Surface of the route leg it is on (`Vehicle::surface` is the layer
    /// it is drawn in, which can be a neighbouring taskbar on a bezel).
    pub leg: u64,
    /// Laps still to drive after this pass (round from the outer edge).
    pub laps_left: u32,
    /// Laps driven so far.
    pub laps: u32,
    /// Seconds of indicator and headlight flashing left (crossing ahead).
    pub flash: f32,
    /// Drawing clip (world coordinates) while driving into or out of a
    /// monitor edge.
    pub clip: Option<Rect>,
    /// In the air after driving off a step down.
    pub air: bool,
    /// Height of the packed snow under the wheels (deep snow).
    pub ride: f32,
    /// Pitch the body settles to (positive = nose down).
    pub tilt_to: f32,
    /// Turned round (a snowman in the way): no more work, no more laps.
    pub leaving: bool,
    /// Landed on a window: drive off it and fall back to the ground.
    pub detour: bool,
}

/// One stretch of the desktop's ground route: the top of a bottom taskbar
/// or the exposed bottom edge of a monitor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leg {
    pub sid: u64,
    pub x0: f32,
    pub x1: f32,
    /// Ground level (world y).
    pub y: f32,
    pub scale: f32,
    /// A taskbar (drawn above the floors).
    pub occluder: bool,
}

/// How a vehicle gets from one leg onto the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// Straight over, along a short ramp where the heights differ.
    Ramp,
    /// Off the end and down onto lower ground.
    Drop,
    /// A hop up a step onto higher ground.
    Hop,
    /// Out through this monitor's edge and in through the next one's.
    Portal,
}

/// How a vehicle drives from leg `from` onto leg `to` (neighbours on the route).
pub fn link(from: &Leg, to: &Leg) -> Link {
    let s = from.scale.max(to.scale);
    let gap = if to.x0 >= from.x1 { to.x0 - from.x1 } else { from.x0 - to.x1 };
    if gap > BRIDGE * s {
        return Link::Portal;
    }
    let dy = to.y - from.y;
    if dy.abs() <= RAMP_MAX * s {
        Link::Ramp
    } else if dy > 0.0 {
        Link::Drop
    } else if -dy <= HOP_MAX * s {
        Link::Hop
    } else {
        Link::Portal
    }
}

fn ramp_len(dy: f32, scale: f32) -> f32 {
    (dy.abs() * 3.0).clamp(12.0 * scale, 240.0 * scale)
}

/// Road height over leg `i` at `x`, with the ramps up onto higher
/// neighbours (a ramp always lies on the lower leg, where the screen above
/// it is free).
fn leg_y(route: &[Leg], i: usize, x: f32) -> f32 {
    let l = &route[i];
    let mut y = l.y;
    if i > 0 {
        let p = &route[i - 1];
        if p.y < l.y && link(l, p) == Link::Ramp {
            let t = (x - l.x0) / ramp_len(l.y - p.y, l.scale);
            y = y.min(lerp(p.y, l.y, smoothstep(0.0, 1.0, t)));
        }
    }
    if let Some(n) = route.get(i + 1) {
        if n.y < l.y && link(l, n) == Link::Ramp {
            let t = (l.x1 - x) / ramp_len(l.y - n.y, l.scale);
            y = y.min(lerp(n.y, l.y, smoothstep(0.0, 1.0, t)));
        }
    }
    y
}

/// Road height at `x` for a vehicle on leg `i` heading `dir`. Past the
/// leg's ends it carries on over a neighbour it ramps onto, down onto a
/// lower one ahead, and stays level otherwise (into the monitor edge,
/// where the vehicle is clipped away).
fn road_y(route: &[Leg], i: usize, x: f32, dir: f32) -> f32 {
    let l = &route[i];
    let j = if x < l.x0 {
        i.checked_sub(1)
    } else if x >= l.x1 {
        Some(i + 1).filter(|&j| j < route.len())
    } else {
        return leg_y(route, i, x);
    };
    let Some(j) = j else { return l.y };
    let n = &route[j];
    match link(l, n) {
        Link::Ramp if x >= n.x0 && x < n.x1 => leg_y(route, j, x),
        Link::Ramp => leg_y(route, i, x),
        Link::Drop if (n.x0 - l.x0) * dir > 0.0 => n.y,
        Link::Drop | Link::Hop | Link::Portal => l.y,
    }
}

/// Neighbour of leg `i` in direction `dir`.
fn neighbour(route: &[Leg], i: usize, dir: f32) -> Option<usize> {
    if dir > 0.0 {
        Some(i + 1).filter(|&j| j < route.len())
    } else {
        i.checked_sub(1)
    }
}

#[derive(Clone, Debug)]
pub struct Vehicle {
    pub id: u32,
    pub kind: VehicleKind,
    pub surface: u64,
    /// Centre of the body.
    pub x: f32,
    /// Ground contact y.
    pub y: f32,
    /// Facing direction (+1 right, -1 left).
    pub dir: f32,
    /// Signed velocity along x.
    pub v: f32,
    pub wheel: f32,
    /// Snow carried in the blade / bed / tank (area).
    pub load: f32,
    pub state: VState,
    pub t: f32,
    pub age: f32,
    pub scale: f32,
    pub color: Color,
    pub mini: bool,
    pub vy: f32,
    pub chute: f32,
    pub tilt: f32,
    pub bob: f32,
    pub work_start: f32,
    pub work_end: f32,
    pub exit_x: f32,
    pub(crate) front_prev: f32,
    pub(crate) beep_t: f32,
    pub(crate) jingle_t: f32,
    pub(crate) exhaust_t: f32,
    pub(crate) blocked_by: Option<u32>,
    pub(crate) finished_work: bool,
    pub(crate) fall_t: f32,
    /// Desktop route state of the ground vehicle (default for mini plows).
    pub tour: Tour,
}

impl Vehicle {
    pub fn length(&self) -> f32 {
        self.kind.dims().0 * self.scale
    }
    pub fn height(&self) -> f32 {
        self.kind.dims().1 * self.scale
    }
    pub fn front(&self) -> f32 {
        let (len, _, blade, _) = self.kind.dims();
        self.x + self.dir * (len * 0.5 + blade) * self.scale
    }
    pub fn rear(&self) -> f32 {
        self.x - self.dir * self.kind.dims().0 * 0.5 * self.scale
    }
    /// The one ground vehicle touring the desktop (not a mini plow).
    pub fn on_tour(&self) -> bool {
        self.tour.on
    }
    /// Centre to blade tip.
    fn reach(&self) -> f32 {
        let (len, _, blade, _) = self.kind.dims();
        (len * 0.5 + blade) * self.scale
    }
    fn wheelbase(&self) -> f32 {
        self.length() * 0.62
    }
    fn blade_cap(&self) -> f32 {
        1800.0 * self.scale * self.scale
    }
    fn bed_cap(&self) -> f32 {
        9000.0 * self.scale * self.scale
    }
    /// Snow the blade is pushing (the truck keeps most in its bed).
    fn pushed(&self) -> f32 {
        match self.kind {
            VehicleKind::Truck => (self.load - self.bed_cap()).max(0.0),
            k if k.pushes() => self.load,
            _ => 0.0,
        }
    }
    pub(crate) fn lose_ground(&mut self) {
        if self.state != VState::Done {
            self.state = VState::Falling;
            self.vy = self.vy.min(0.0);
            self.fall_t = 0.0;
            self.finished_work = true;
            self.tour.air = false;
            self.tour.clip = None;
        }
    }
    /// 0..1 fill of the visible snow load (for drawing the truck bed etc.).
    pub fn load_fill(&self) -> f32 {
        let cap = match self.kind {
            VehicleKind::Truck => 9000.0,
            VehicleKind::Robot => 6000.0,
            _ => 1800.0,
        } * self.scale
            * self.scale;
        (self.load / cap).clamp(0.0, 1.0)
    }
}

impl World {
    /// The vehicle to send: the configured one, with bulldozers taking a
    /// bigger share of the mix the deeper the ground snow is.
    fn resolve_kind(&mut self, kind: Option<VehicleKind>, deep: f32) -> VehicleKind {
        let k = kind.unwrap_or(self.cfg.vehicles.kind);
        let dozer = match (kind, k) {
            (None, VehicleKind::Random) => 0.5 * smoothstep(0.35, 1.0, deep),
            (None, VehicleKind::Plow) => 0.45 * smoothstep(0.5, 1.2, deep),
            _ => 0.0,
        };
        if dozer > 0.0 && self.rng.chance(dozer) {
            VehicleKind::Bulldozer
        } else if k == VehicleKind::Random {
            VehicleKind::ALL[self.rng.range_i(0, VehicleKind::ALL.len() as i32) as usize]
        } else {
            k
        }
    }

    /// Ground surfaces that vehicles can drive on, with their fill.
    pub fn ground_surfaces(&self) -> Vec<(u64, f32)> {
        self.surfaces.iter().filter(|s| matches!(s.kind, SurfaceKind::Floor | SurfaceKind::Taskbar) && s.active()).map(|s| (s.id, s.fill())).collect()
    }

    /// The desktop's ground from left to right: wherever a monitor's
    /// bottom is open, the highest of its floor and a taskbar along its
    /// bottom edge. Side and top taskbars are not ground.
    pub fn ground_route(&self) -> Vec<Leg> {
        let mut cands: Vec<Leg> = Vec::new();
        for s in self.surfaces.iter() {
            if !s.active() || s.hf.width() < CELL * 4.0 {
                continue;
            }
            match s.kind {
                SurfaceKind::Floor => {}
                SurfaceKind::Taskbar => {
                    let r = s.rect;
                    if r.w < r.h * 2.0 {
                        continue;
                    }
                    let Some(m) = self.monitors.iter().find(|m| m.rect.contains(v2(r.center().x, r.y + 1.0))) else { continue };
                    if r.y < m.rect.y + m.rect.h * 0.5 {
                        continue;
                    }
                }
                _ => continue,
            }
            cands.push(Leg { sid: s.id, x0: s.x0(), x1: s.x1(), y: s.top(), scale: s.scale, occluder: s.kind != SurfaceKind::Floor });
        }
        let mut xs: Vec<f32> = cands.iter().flat_map(|c| [c.x0, c.x1]).collect();
        xs.sort_by(f32::total_cmp);
        xs.dedup_by(|a, b| (*a - *b).abs() < 0.5);
        let mut route: Vec<Leg> = Vec::new();
        for w in xs.windows(2) {
            let (a, b) = (w[0], w[1]);
            let m = (a + b) * 0.5;
            let Some(c) = cands.iter().filter(|c| c.x0 <= m && m < c.x1).min_by(|p, q| p.y.total_cmp(&q.y)) else { continue };
            if let Some(last) = route.last_mut() {
                if last.sid == c.sid && (last.x1 - a).abs() < 0.5 {
                    last.x1 = b;
                    continue;
                }
            }
            route.push(Leg { x0: a, x1: b, ..*c });
        }
        route.retain(|l| l.x1 - l.x0 >= 12.0 * l.scale);
        route
    }

    /// The ground vehicle out on the desktop, if any.
    pub fn ground_vehicle(&self) -> Option<&Vehicle> {
        self.vehicles.iter().find(|v| v.tour.on && v.state != VState::Done)
    }

    /// Typical snow depth on the snowiest leg (its median column), as a
    /// share of the weather's normal maximum depth there. Banks and drifts
    /// do not count, deep snow beyond the normal cap counts in full.
    fn route_snow(&self, route: &[Leg]) -> f32 {
        let mut best: f32 = 0.0;
        let mut col: Vec<f32> = Vec::new();
        for l in route.iter() {
            if l.x1 - l.x0 < 160.0 * l.scale {
                continue;
            }
            let Some(si) = self.surface_index(l.sid) else { continue };
            let s = &self.surfaces[si];
            let a = (((l.x0 - s.rect.x) / CELL).floor().max(0.0) as usize).min(s.hf.len());
            let b = (((l.x1 - s.rect.x) / CELL).ceil().max(0.0) as usize).min(s.hf.len());
            if b <= a {
                continue;
            }
            col.clear();
            col.extend_from_slice(&s.hf.h[a..b]);
            let mid = col.len() / 2;
            let (_, median, _) = col.select_nth_unstable_by(mid, f32::total_cmp);
            let normal = (self.weather.current.max_depth * l.scale).min(s.max_depth).max(1.0);
            best = best.max(*median / normal);
        }
        best
    }

    /// Send the ground vehicle along the bottom of the desktop. If it is
    /// already out it is sent round again instead (there is only ever one).
    /// Returns false if there is nowhere to drive.
    pub fn dispatch_vehicle(&mut self, kind: Option<VehicleKind>) -> bool {
        if let Some(v) = self.vehicles.iter_mut().find(|v| v.tour.on && v.state != VState::Done) {
            if !v.tour.leaving {
                v.tour.laps_left = (v.tour.laps_left + 1).min(MAX_QUEUED_LAPS);
            }
            v.tour.flash = v.tour.flash.max(1.4);
            let x = v.x;
            self.events.push(Event::Honk { x });
            self.plow_cooldown = self.cfg.vehicles.min_interval_minutes * 60.0;
            return true;
        }
        let route = self.ground_route();
        let Some(&first) = route.first() else { return false };
        let deep = self.route_snow(&route);
        let kind = self.resolve_kind(kind, deep);
        // Left to right across every monitor.
        let dir = 1.0;
        let scale = first.scale;
        let (len, _, blade, base_speed) = kind.dims();
        let reach = (len * 0.5 + blade) * scale;
        let color = if kind == VehicleKind::Christmas { Color::hex(0xc8302f) } else { self.cfg.vehicles.color };
        let last = route[route.len() - 1];
        let id = self.alloc_id();
        let mut v = Vehicle {
            id,
            kind,
            surface: first.sid,
            x: first.x0 - reach - 4.0 * scale,
            y: first.y,
            dir,
            v: dir * base_speed * scale * 0.6,
            wheel: 0.0,
            load: 0.0,
            state: VState::Driving,
            t: 0.0,
            age: 0.0,
            scale,
            color,
            mini: false,
            vy: 0.0,
            chute: 0.0,
            tilt: 0.0,
            bob: 0.0,
            work_start: first.x0,
            work_end: last.x1,
            exit_x: last.x1 + reach,
            front_prev: 0.0,
            beep_t: 0.0,
            jingle_t: 0.0,
            exhaust_t: 0.0,
            blocked_by: None,
            finished_work: false,
            fall_t: 0.0,
            tour: Tour { on: true, leg: first.sid, ..Default::default() },
        };
        self.enter_leg(&mut v, &route, 0);
        self.vehicles.push(v);
        self.events.push(Event::PlowStarted);
        self.plow_cooldown = self.cfg.vehicles.min_interval_minutes * 60.0;
        true
    }

    /// Send a miniature plow along the top of a snowy window.
    pub fn dispatch_window_plow(&mut self, surface: u64) -> bool {
        let Some(si) = self.surface_index(surface) else { return false };
        let s = &self.surfaces[si];
        if !s.active() || s.kind != SurfaceKind::Window {
            return false;
        }
        let kind = VehicleKind::Plow;
        let scale = s.scale * 0.6;
        let (len, _, _, base) = kind.dims();
        let dir = self.rng.sign();
        let (x0, x1, y) = (s.x0(), s.x1(), s.top());
        if x1 - x0 < len * scale * 3.0 {
            return false;
        }
        let start = if dir > 0.0 { x0 + len * scale * 0.55 } else { x1 - len * scale * 0.55 };
        let id = self.alloc_id();
        let mut v = Vehicle {
            id,
            kind,
            surface,
            x: start,
            y,
            dir,
            v: dir * base * scale,
            wheel: 0.0,
            load: 0.0,
            state: VState::Driving,
            t: 0.0,
            age: 0.0,
            scale,
            color: self.cfg.vehicles.color,
            mini: true,
            vy: 0.0,
            chute: 0.0,
            tilt: 0.0,
            bob: 0.0,
            work_start: x0,
            work_end: x1,
            exit_x: if dir > 0.0 { x1 + len * scale } else { x0 - len * scale },
            front_prev: 0.0,
            beep_t: 0.0,
            jingle_t: 0.0,
            exhaust_t: 0.0,
            blocked_by: None,
            finished_work: false,
            fall_t: 0.0,
            tour: Tour::default(),
        };
        v.front_prev = v.front();
        self.vehicles.push(v);
        self.window_plow_cooldown = self.cfg.vehicles.min_interval_minutes * 90.0;
        self.events.push(Event::PlowStarted);
        true
    }

    pub(crate) fn schedule_vehicles(&mut self, dt: f32) {
        self.plow_cooldown -= dt;
        self.window_plow_cooldown -= dt;
        self.schedule_timer += dt;
        if self.schedule_timer < 2.0 {
            return;
        }
        self.schedule_timer = 0.0;
        if !self.cfg.vehicles.auto_clean || self.quitting.is_some() {
            return;
        }
        let thr = self.cfg.vehicles.threshold;
        if self.plow_cooldown <= 0.0 && !self.vehicles.iter().any(|v| v.tour.on) {
            let route = self.ground_route();
            if self.route_snow(&route) > thr * EARLY {
                self.dispatch_vehicle(None);
            }
        }
        if self.cfg.vehicles.clear_windows && self.window_plow_cooldown <= 0.0 && !self.vehicles.iter().any(|v| v.mini) {
            let cand = self
                .surfaces
                .iter()
                .filter(|s| {
                    s.kind == SurfaceKind::Window && s.active() && s.fill() > (thr + 0.1).min(0.9) && s.rect.w > 280.0 * s.scale && s.exposed.iter().filter(|e| **e).count() * 10 > s.exposed.len() * 9
                })
                .map(|s| s.id)
                .next();
            if let Some(id) = cand {
                self.dispatch_window_plow(id);
            } else {
                self.window_plow_cooldown = 20.0;
            }
        }
    }

    pub(crate) fn update_vehicles(&mut self, dt: f32) {
        if self.vehicles.is_empty() {
            return;
        }
        let mut vehicles = std::mem::take(&mut self.vehicles);
        for v in vehicles.iter_mut() {
            v.age += dt;
            v.t += dt;
            v.tour.flash = (v.tour.flash - dt).max(0.0);
            v.bob = (v.age * 9.0).sin() * 0.6 * v.scale * (v.v.abs() / (60.0 * v.scale)).min(1.0);
            match v.state {
                VState::Driving | VState::Blocked | VState::Reversing if v.tour.on && !v.tour.detour => self.drive_tour(v, dt),
                VState::Driving | VState::Blocked | VState::Reversing => self.drive_vehicle(v, dt),
                VState::Falling => self.fall_vehicle(v, dt),
                VState::Done => {}
            }
            v.wheel += v.v * dt / (9.0 * v.scale);
            let tilt_to = if v.tour.on && v.state != VState::Falling { v.tour.tilt_to } else { 0.0 };
            v.tilt = approach(v.tilt, tilt_to, if v.tour.on { 9.0 } else { 5.0 }, dt);
            // Exhaust puffs (not out of a monitor edge it is hidden behind).
            if v.kind != VehicleKind::Robot && v.state != VState::Done && v.state != VState::Falling {
                v.exhaust_t -= dt;
                if v.exhaust_t <= 0.0 {
                    v.exhaust_t = 0.22 + self.rng.f32() * 0.25;
                    let ex = v.x - v.dir * v.length() * 0.38;
                    let ey = v.y - v.height() * 0.95;
                    if v.tour.clip.map_or(true, |r| ex > r.left() && ex < r.right()) {
                        self.debris.push(crate::particles::Debris {
                            pos: v2(ex, ey),
                            vel: v2(-v.dir * 12.0 * v.scale + self.rng.range(-6.0, 6.0), -self.rng.range(30.0, 55.0) * v.scale),
                            area: 0.0,
                            r: 2.5 * v.scale,
                            kind: crate::particles::DebrisKind::Puff,
                            life: 1.1,
                            max_life: 1.1,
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
            }
            if v.kind == VehicleKind::Christmas && v.state == VState::Driving {
                v.jingle_t -= dt;
                if v.jingle_t <= 0.0 {
                    v.jingle_t = 2.4;
                    self.events.push(Event::Jingle { x: v.x });
                }
            }
        }
        let before = vehicles.len();
        vehicles.retain(|v| v.state != VState::Done);
        if vehicles.len() < before {
            self.events.push(Event::PlowFinished);
        }
        // Keep vehicles spawned during this update (none today) and restore.
        vehicles.append(&mut self.vehicles);
        self.vehicles = vehicles;
    }

    /// Snowmen ahead stop the vehicle (configurable), loose objects get
    /// pushed along. Returns the blocking snowman.
    fn vehicle_obstacles(&mut self, v: &Vehicle, ground: f32) -> Option<u32> {
        let front = v.front();
        let look = 26.0 * v.scale;
        let mut blocker = None;
        for b in self.bodies.iter_mut() {
            if b.held {
                continue;
            }
            let on_this = b.support == Support::Surface(v.surface) || (b.bottom() - ground).abs() < 80.0 * v.scale || (b.bottom() - v.y).abs() < 40.0 * v.scale;
            if !on_this {
                continue;
            }
            let ahead = (b.pos.x - front) * v.dir;
            let reach = b.r + look;
            if ahead > -b.r && ahead < reach {
                let is_snowman = matches!(b.kind, BodyKind::Snowman(_));
                if is_snowman && self.cfg.vehicles.avoid_snowmen {
                    blocker = Some(b.id);
                } else if v.state == VState::Driving && ahead < b.r {
                    // Bulldoze it along.
                    b.pos.x = front + v.dir * b.r;
                    b.vel.x = v.v;
                    b.sleep = 0.0;
                }
            }
        }
        blocker
    }

    /// Put the vehicle at the near end of leg `i` (in its direction), just
    /// outside, to drive in from the monitor edge.
    fn enter_leg(&mut self, v: &mut Vehicle, route: &[Leg], i: usize) {
        let l = route[i];
        v.scale = l.scale;
        let s = v.scale;
        let reach = v.reach();
        v.x = if v.dir > 0.0 { l.x0 - reach - 4.0 * s } else { l.x1 + reach + 4.0 * s };
        v.tour.leg = l.sid;
        v.surface = l.sid;
        let (a, b) = if v.dir > 0.0 { (l.x0, l.x0 + 40.0 * s) } else { (l.x1 - 40.0 * s, l.x1) };
        let h = self.snow_height(l.sid, a, b).unwrap_or(0.0);
        v.tour.ride = (h - v.kind.cut_depth() * s).max(0.0);
        v.tour.air = false;
        v.vy = 0.0;
        v.tilt = 0.0;
        v.tour.tilt_to = 0.0;
        v.y = l.y - v.tour.ride;
        v.front_prev = v.front();
        let ext = reach + 90.0 * s;
        v.tour.clip = Some(Rect::new(l.x0.max(v.x - ext * 4.0), v.y - 420.0 * s, (l.x1.min(v.x + ext * 4.0) - l.x0.max(v.x - ext * 4.0)).max(0.0), 480.0 * s));
    }

    /// Mean snow height over world [a, b) on surface `sid`.
    fn snow_height(&self, sid: u64, a: f32, b: f32) -> Option<f32> {
        let s = self.surface(sid)?;
        if b - a < CELL {
            return None;
        }
        Some(s.hf.area_in(a - s.rect.x, b - s.rect.x) / (b - a))
    }

    /// The ground vehicle on its desktop route.
    fn drive_tour(&mut self, v: &mut Vehicle, dt: f32) {
        let route = self.ground_route();
        let dist = |l: &Leg| {
            if v.x < l.x0 {
                l.x0 - v.x
            } else if v.x > l.x1 {
                v.x - l.x1
            } else {
                0.0
            }
        };
        let own = route.iter().enumerate().filter(|(_, l)| l.sid == v.tour.leg).min_by(|a, b| dist(a.1).total_cmp(&dist(b.1))).map(|(i, _)| i);
        let li = match own {
            Some(i) => i,
            None => {
                // The leg went away under us (a taskbar appeared or vanished):
                // carry on over whatever ground is here now.
                match route.iter().enumerate().min_by(|a, b| dist(a.1).total_cmp(&dist(b.1))) {
                    Some((i, l)) if dist(l) < v.length() * 2.0 => {
                        v.tour.leg = l.sid;
                        i
                    }
                    _ => {
                        v.lose_ground();
                        return;
                    }
                }
            }
        };
        let (rx0, rx1) = (route[0].x0, route[route.len() - 1].x1);
        v.work_start = rx0;
        v.work_end = rx1;
        v.exit_x = if v.dir > 0.0 { rx1 + v.reach() } else { rx0 - v.reach() };
        v.scale = approach(v.scale, route[li].scale, 2.0, dt);
        let s = v.scale;
        let base = v.kind.dims().3 * s * self.cfg.vehicles.speed;
        let cut = v.kind.cut_depth() * s;

        // Legs whose snow the vehicle works: its own and any it ramps onto.
        let mut work: Vec<usize> = vec![li];
        for j in [li.checked_sub(1), Some(li + 1).filter(|&j| j < route.len())].into_iter().flatten() {
            if link(&route[li], &route[j]) == Link::Ramp {
                work.push(j);
            }
        }

        // Undisturbed snow just ahead of the blade sets how high the wheels
        // ride (deep snow is cut a layer at a time) and how hard it pushes.
        let road = road_y(&route, li, v.x, v.dir);
        let front = v.front();
        let (a, b) = if v.dir > 0.0 { (front + 4.0 * s, front + 32.0 * s) } else { (front - 32.0 * s, front - 4.0 * s) };
        let ahead = work.iter().map(|&j| route[j]).find(|l| a >= l.x0 && b <= l.x1).and_then(|l| self.snow_height(l.sid, a, b).map(|h| road - l.y + h));
        let mut cutting = 0.0;
        if let Some(h) = ahead {
            if !v.tour.air {
                let target = (h - cut).max(0.0);
                let r = v.tour.ride;
                let next = approach(r, target, if target > r { 3.0 } else { 1.8 }, dt);
                v.tour.ride = next.clamp(r - 150.0 * s * dt, r + 120.0 * s * dt);
            }
            cutting = ((h - v.tour.ride) / cut).clamp(0.0, 1.0);
        }

        let blocker = self.vehicle_obstacles(v, road);
        match v.state {
            VState::Driving => {
                if let Some(id) = blocker {
                    v.state = VState::Blocked;
                    v.t = 0.0;
                    v.blocked_by = Some(id);
                    self.events.push(Event::Honk { x: v.x });
                }
                if !v.tour.air {
                    let effort = if v.finished_work { 0.0 } else { 0.4 * cutting + 0.15 * (v.pushed() / v.blade_cap()).min(1.0) };
                    v.v = approach(v.v, v.dir * base * (1.0 - effort).max(0.35), 2.5, dt);
                }
            }
            VState::Blocked => {
                v.v = approach(v.v, 0.0, 9.0, dt);
                if blocker.is_none() && v.t > 0.6 {
                    v.state = VState::Driving;
                } else if v.t > 2.0 {
                    // Back off, leave the pushed snow here and turn round.
                    v.state = VState::Reversing;
                    v.t = 0.0;
                    if let Some(si) = self.surface_index(route[li].sid) {
                        self.drop_load(si, v);
                    }
                    v.finished_work = true;
                    v.tour.leaving = true;
                    v.tour.laps_left = 0;
                } else if (v.t - 1.0).abs() < dt * 0.6 {
                    self.events.push(Event::Honk { x: v.x });
                }
            }
            VState::Reversing => {
                v.v = approach(v.v, -v.dir * base * 0.8, 2.0, dt);
                v.beep_t -= dt;
                if v.beep_t <= 0.0 {
                    v.beep_t = 0.55;
                    self.events.push(Event::Beep { x: v.x });
                }
                if v.t > 1.6 {
                    v.dir = -v.dir;
                    v.state = VState::Driving;
                    v.t = 0.0;
                    v.front_prev = v.front();
                }
            }
            _ => {}
        }

        // Move along the road.
        let rear_before = v.rear();
        v.x += v.v * dt;
        let mut li = li;
        let here = route[li];
        if !v.tour.air && v.state == VState::Driving && v.v * v.dir > 0.0 {
            if let Some(n) = neighbour(&route, li, v.dir).map(|j| route[j]) {
                let edge = if v.dir > 0.0 { here.x1 } else { here.x0 };
                if link(&here, &n) == Link::Hop && (v.front() - edge) * v.dir > -3.0 * s {
                    self.hop(v, here.y - n.y, base);
                }
            }
        }
        let side = if v.x >= here.x1 {
            Some(li + 1).filter(|&j| j < route.len())
        } else if v.x < here.x0 {
            li.checked_sub(1)
        } else {
            None
        };
        if let Some(j) = side {
            let n = route[j];
            let mid = if j > li { (here.x1 + n.x0) * 0.5 } else { (n.x1 + here.x0) * 0.5 };
            let over = if j > li { v.x >= mid } else { v.x < mid };
            let lk = link(&here, &n);
            if over && lk != Link::Portal {
                li = j;
                v.tour.leg = n.sid;
                if v.v * v.dir > 0.0 {
                    self.cross_bezel(v, &here, &n);
                }
            }
        }
        let fwd = v.v * v.dir > 0.0;
        let l = route[li];
        let ahead_leg = neighbour(&route, li, v.dir);
        let lead_open = ahead_leg.map_or(true, |j| link(&l, &route[j]) == Link::Portal);
        let past = if v.dir > 0.0 { v.rear() - l.x1 } else { l.x0 - v.rear() };
        if fwd && lead_open && past > 4.0 * s && !v.tour.air {
            match ahead_leg {
                Some(j) => {
                    // Out through this monitor's edge, in through the next one's.
                    self.enter_leg(v, &route, j);
                    v.tour.flash = v.tour.flash.max(0.8);
                    return;
                }
                None => {
                    let auto = self.cfg.vehicles.auto_clean && v.tour.laps < AUTO_LAPS && self.route_snow(&route) > self.cfg.vehicles.threshold * EARLY * 0.6;
                    if !v.tour.leaving && (v.tour.laps_left > 0 || auto) {
                        // Round the back of the desktop and in again from the
                        // first monitor's outer edge.
                        v.tour.laps_left = v.tour.laps_left.saturating_sub(1);
                        v.tour.laps += 1;
                        v.finished_work = false;
                        let first = if v.dir > 0.0 { 0 } else { route.len() - 1 };
                        self.enter_leg(v, &route, first);
                        v.tour.flash = v.tour.flash.max(0.8);
                    } else {
                        v.state = VState::Done;
                    }
                    return;
                }
            }
        }
        if !fwd && v.state == VState::Reversing {
            // Backing out of a monitor edge: turn round straight away.
            let behind = if v.dir > 0.0 { l.x0 - v.x } else { v.x - l.x1 };
            if behind > 0.0 && neighbour(&route, li, -v.dir).map_or(true, |j| link(&l, &route[j]) == Link::Portal) {
                v.t = 10.0;
            }
        }

        // Up and down: follow the road (plus the packed snow under the
        // wheels), or fly off a drop.
        let support = road_y(&route, li, v.x, v.dir) - v.tour.ride;
        if v.tour.air {
            v.fall_t += dt;
            let big = support - v.y > 380.0 * s;
            if big && v.fall_t > 0.25 {
                v.chute = (v.chute + dt * 3.0).min(1.0);
            }
            let g = GRAVITY * if v.chute > 0.5 { 0.3 } else { 1.0 };
            v.vy = (v.vy + g * dt).min(if v.chute > 0.5 { 240.0 * s } else { 1500.0 });
            v.y += v.vy * dt;
            v.tour.tilt_to = (v.vy / (1400.0 * s)).clamp(-0.22, 0.3) * (1.0 - v.chute);
            if v.vy >= 0.0 && v.y >= support {
                v.y = support;
                let hit = v.vy;
                if hit > 320.0 * s && v.chute < 0.5 {
                    v.vy = -hit * 0.22;
                } else {
                    v.vy = 0.0;
                    v.tour.air = false;
                    v.chute = 0.0;
                }
                v.tilt -= 0.1 * (hit / (600.0 * s)).min(1.5);
                self.spawn_puffs(v2(v.x, support), 10, 110.0, s);
                self.events.push(Event::Thud { amount: (hit / (900.0 * s)).clamp(0.15, 0.9), x: v.x });
            }
        } else if support > v.y + 6.0 * s {
            // The ground fell away: off a drop or a vanished taskbar.
            v.tour.air = true;
            v.vy = 0.0;
            v.fall_t = 0.0;
        } else {
            v.y = support;
            let wb = v.wheelbase();
            let yf = road_y(&route, li, v.x + v.dir * wb * 0.5, v.dir);
            let yr = road_y(&route, li, v.x - v.dir * wb * 0.5, v.dir);
            let climb = ahead.map(|h| ((h - cut).max(0.0) - v.tour.ride).clamp(-wb * 0.4, wb * 0.4)).unwrap_or(0.0);
            v.tour.tilt_to = ((yf - yr - climb) / wb).atan().clamp(-0.35, 0.35);
        }

        // Indicators: a junction or the outer edge coming up.
        let to_end = if v.dir > 0.0 { l.x1 - v.front() } else { v.front() - l.x0 };
        let more = ahead_leg.is_some() || v.tour.laps_left > 0;
        if fwd && more && to_end < v.length() * 1.6 && to_end > -v.reach() * 2.0 {
            v.tour.flash = v.tour.flash.max(0.5);
        }

        // Drawn in the taskbar's layer while straddling its end.
        v.surface = l.sid;
        if !l.occluder {
            for &j in work.iter().chain([li.saturating_sub(1), (li + 1).min(route.len() - 1)].iter()) {
                let n = route[j];
                if n.occluder && link(&l, &n) != Link::Portal && v.x - v.reach() < n.x1 && v.x + v.reach() > n.x0 {
                    v.surface = n.sid;
                }
            }
        }

        // Hidden beyond an open monitor edge: the one it heads out of, and
        // the one it came in through.
        let ext = v.reach() + 90.0 * s;
        let behind_leg = neighbour(&route, li, -v.dir);
        let trail_open = behind_leg.map_or(true, |j| link(&route[j], &l) == Link::Portal);
        let (mut cx0, mut cx1) = (v.x - ext * 4.0, v.x + ext * 4.0);
        let mut clipped = false;
        let (open_left, open_right) = if v.dir > 0.0 { (trail_open, lead_open) } else { (lead_open, trail_open) };
        if open_left && v.x - ext < l.x0 {
            cx0 = l.x0;
            clipped = true;
        }
        if open_right && v.x + ext > l.x1 {
            cx1 = l.x1;
            clipped = true;
        }
        v.tour.clip = if clipped { Some(Rect::new(cx0, v.y - 420.0 * s, (cx1 - cx0).max(0.0), 480.0 * s)) } else { None };

        if v.state == VState::Reversing || v.tour.air {
            v.front_prev = v.front();
            return;
        }
        if fwd {
            for &j in work.iter() {
                if let Some(si) = self.surface_index(route[j].sid) {
                    self.lay_tracks(si, rear_before, v.rear());
                }
            }
        }

        // Blade work.
        let front = v.front();
        let rear = v.rear();
        let lo = v.front_prev.min(front).min(rear);
        let hi = v.front_prev.max(front).max(rear);
        v.front_prev = front;
        if v.state != VState::Driving {
            return;
        }
        let bank_zone = 46.0 * s.max(1.0);
        let in_work = front > rx0 - 2.0 && front < rx1 + 2.0;
        let near_end = if v.dir > 0.0 { front > rx1 - bank_zone } else { front < rx0 + bank_zone };
        let blade_leg = work.iter().copied().find(|&j| front >= route[j].x0 && front < route[j].x1);
        if in_work && !v.finished_work && !near_end {
            // A thin packed layer stays behind (the tyres print into it),
            // and on deep snow whatever the wheels ride on.
            let residue = 1.0 * s;
            let mut removed = 0.0;
            let mut src = None;
            for &j in work.iter() {
                let lj = route[j];
                let (a, b) = (lo.max(lj.x0), hi.min(lj.x1));
                if b <= a {
                    continue;
                }
                let Some(si) = self.surface_index(lj.sid) else { continue };
                let keep = residue.max(v.tour.ride);
                let sf = &mut self.surfaces[si];
                sf.quiet = 0.0;
                removed += sf.hf.take(a - sf.rect.x, b - sf.rect.x, f32::MAX, keep);
                src = src.or(Some(si));
            }
            if let (Some(si), true) = (src, removed > 0.0) {
                self.handle_removed_snow(si, v, removed, front);
                if removed > 0.5 * s * s && self.rng.chance(0.4 * self.quality) {
                    self.blade_plume(v, front);
                }
            }
            if v.kind.pushes() || v.kind == VehicleKind::Truck {
                if let Some(j) = blade_leg {
                    if let Some(si) = self.surface_index(route[j].sid) {
                        // On the leg it ramps onto, the mound sits on that leg's own snow.
                        let base = if route[j].sid == v.tour.leg { v.tour.ride } else { 0.0 };
                        self.push_mound(si, v, front, base);
                    }
                }
            }
        } else if near_end && !v.finished_work {
            // Leave a proper snowbank at the outer edge and drive on.
            v.finished_work = true;
            if let Some(si) = blade_leg.and_then(|j| self.surface_index(route[j].sid)) {
                self.drop_load(si, v);
            }
        }
    }

    /// Hop up a step of `climb` onto the next leg: enough lift to clear
    /// it and enough run to get the wheels over the edge.
    fn hop(&mut self, v: &mut Vehicle, climb: f32, base: f32) {
        let s = v.scale;
        let vy0 = (2.0 * GRAVITY * (climb + 12.0 * s)).sqrt();
        let airtime = (vy0 + (vy0 * vy0 - 2.0 * GRAVITY * climb).max(0.0).sqrt()) / GRAVITY;
        let run = (v.reach() + 18.0 * s) / airtime.max(0.05);
        v.v = v.dir * v.v.abs().max(run).max(base * 0.8);
        v.vy = -vy0;
        v.tour.air = true;
        v.fall_t = 0.0;
        v.tour.flash = v.tour.flash.max(0.9);
        let at = v2(v.x - v.dir * v.wheelbase() * 0.5, v.y);
        self.spawn_puffs(at, (10.0 * self.quality.max(0.3)) as usize, 120.0, s);
        self.emit_limited(crate::world::sfx::CRUNCH, 0.3, 0.4, Event::Crunch { amount: 0.4, x: v.x });
    }

    /// Driving over a bezel onto the next leg: snow kicked up into a
    /// plume, part of the pushed load thrown over in front (it lands and
    /// is pushed on, nothing is lost).
    fn cross_bezel(&mut self, v: &mut Vehicle, from: &Leg, to: &Leg) {
        let s = v.scale;
        let edge = if to.x0 >= from.x1 { (from.x1 + to.x0) * 0.5 } else { (to.x1 + from.x0) * 0.5 };
        let at = v2(edge, from.y.min(to.y) - 2.0 * s);
        self.spawn_puffs(at, (14.0 * self.quality.max(0.3)) as usize, 130.0, s);
        v.tour.flash = v.tour.flash.max(0.9);
        let thrown = v.pushed() * 0.3;
        if thrown > 4.0 * s * s {
            let n = ((thrown / (9.0 * s * s)) as usize).clamp(2, 14);
            v.load -= thrown;
            let from_y = v.y - v.kind.blade_height() * s;
            for _ in 0..n {
                let vel = v2(v.v + v.dir * self.rng.range(50.0, 150.0) * s, -self.rng.range(140.0, 300.0) * s);
                self.spawn_spray(v2(v.front(), from_y), vel, thrown / n as f32, s, 0, false);
            }
        }
        self.emit_limited(crate::world::sfx::CRUNCH, 0.3, 0.45, Event::Crunch { amount: 0.45, x: edge });
    }

    /// Powder kicked up off the blade while plowing.
    fn blade_plume(&mut self, v: &Vehicle, front: f32) {
        let s = v.scale;
        let n = 1 + (self.rng.f32() * 2.0) as usize;
        for _ in 0..n {
            let life = self.rng.range(0.4, 0.85);
            self.debris.push(crate::particles::Debris {
                pos: v2(front + v.dir * 3.0 * s, v.y - self.rng.range(8.0, 24.0) * s),
                vel: v2(v.v * 0.5 + v.dir * self.rng.range(20.0, 90.0) * s, -self.rng.range(40.0, 120.0) * s),
                area: 0.0,
                r: self.rng.range(2.0, 4.5) * s,
                kind: crate::particles::DebrisKind::Puff,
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

    /// A vehicle on a single surface: mini plows on windows (and the ground
    /// vehicle while it is on a window it fell onto).
    fn drive_vehicle(&mut self, v: &mut Vehicle, dt: f32) {
        let Some(si) = self.surface_index(v.surface) else {
            v.lose_ground();
            return;
        };
        let speed_mul = self.cfg.vehicles.speed;
        let (s_moved, s_top, s_x0, s_x1, s_active) = {
            let s = &self.surfaces[si];
            (s.moved, s.top(), s.x0(), s.x1(), s.active())
        };
        if !s_active {
            v.lose_ground();
            return;
        }
        v.x += s_moved.x;
        v.work_start += s_moved.x;
        v.work_end += s_moved.x;
        v.exit_x += s_moved.x;
        v.front_prev += s_moved.x;
        v.y = s_top;
        v.tour.clip = None;
        v.tour.tilt_to = 0.0;
        let base = v.kind.dims().3 * v.scale * speed_mul;
        // Falls off a window rather than finishing on it.
        let drops_off = v.mini || v.tour.on;

        let blocker = self.vehicle_obstacles(v, s_top);
        match v.state {
            VState::Driving => {
                if let Some(id) = blocker {
                    v.state = VState::Blocked;
                    v.t = 0.0;
                    v.blocked_by = Some(id);
                    self.events.push(Event::Honk { x: v.x });
                }
                v.v = approach(v.v, v.dir * base, 2.5, dt);
            }
            VState::Blocked => {
                v.v = approach(v.v, 0.0, 9.0, dt);
                if blocker.is_none() && v.t > 0.6 {
                    v.state = VState::Driving;
                } else if v.t > 2.0 {
                    v.state = VState::Reversing;
                    v.t = 0.0;
                    // Drop whatever we were pushing right here.
                    self.drop_load(si, v);
                    v.finished_work = true;
                } else if (v.t - 1.0).abs() < dt * 0.6 {
                    self.events.push(Event::Honk { x: v.x });
                }
            }
            VState::Reversing => {
                v.v = approach(v.v, -v.dir * base * 0.8, 2.0, dt);
                v.beep_t -= dt;
                if v.beep_t <= 0.0 {
                    v.beep_t = 0.55;
                    self.events.push(Event::Beep { x: v.x });
                }
                let gone = if v.dir > 0.0 { v.front() < s_x0 - 4.0 } else { v.front() > s_x1 + 4.0 };
                if gone {
                    if drops_off {
                        v.lose_ground();
                    } else {
                        v.state = VState::Done;
                    }
                }
                v.x += v.v * dt;
                v.front_prev = v.front();
                return;
            }
            _ => {}
        }
        let rear_before = v.rear();
        v.x += v.v * dt;
        if v.v * v.dir > 0.0 {
            self.lay_tracks(si, rear_before, v.rear());
        }

        // Blade work.
        let front = v.front();
        // The whole footprint (blade to rear) is solid: snow that the
        // repose solver lets slide back under the vehicle is collected again.
        let rear = v.rear();
        let lo = v.front_prev.min(front).min(rear);
        let hi = v.front_prev.max(front).max(rear);
        let (a, b) = (lo, hi);
        v.front_prev = front;
        let bank_zone = if v.mini { 0.0 } else { 46.0 * v.scale.max(1.0) };
        let in_work = front > v.work_start - 2.0 && front < v.work_end + 2.0;
        let near_end = if v.dir > 0.0 { front > v.work_end - bank_zone } else { front < v.work_start + bank_zone };
        if v.state == VState::Driving && in_work && !v.finished_work && !near_end {
            // A thin packed layer stays behind; the tyres print into it.
            let residue = 1.0 * v.scale;
            let removed = {
                let s = &mut self.surfaces[si];
                s.quiet = 0.0;
                s.hf.take(a - s.rect.x, b - s.rect.x, f32::MAX, residue)
            };
            if removed > 0.0 {
                self.handle_removed_snow(si, v, removed, front);
            }
            if v.kind.pushes() || v.kind == VehicleKind::Truck {
                self.push_mound(si, v, front, 0.0);
            }
        } else if v.state == VState::Driving && near_end && !v.finished_work {
            // Leave a proper snowbank at the end and drive on.
            v.finished_work = true;
            self.drop_load(si, v);
        }
        let passed_exit = if v.dir > 0.0 { v.x > v.exit_x } else { v.x < v.exit_x };
        if passed_exit {
            if drops_off {
                v.lose_ground();
            } else {
                v.state = VState::Done;
            }
        } else if drops_off && v.state == VState::Driving {
            // Drove off the end of the window: parachute time.
            let off = if v.dir > 0.0 { v.x > s_x1 } else { v.x < s_x0 };
            if off {
                self.drop_load(si, v);
                v.lose_ground();
            }
        }
    }

    /// Tyre tracks: every cell the rear of the vehicle has fully passed
    /// (between `from` and `to`) gets one track print.
    fn lay_tracks(&mut self, si: usize, from: f32, to: f32) {
        let (x0, n, scale) = {
            let s = &self.surfaces[si];
            (s.rect.x, s.hf.len() as i64, s.scale)
        };
        let ca = ((from - x0) / CELL).floor() as i64;
        let cb = ((to - x0) / CELL).floor() as i64;
        if ca == cb {
            return;
        }
        let (lo, hi) = if cb > ca { (ca, cb) } else { (cb + 1, ca + 1) };
        for c in lo.max(0)..hi.min(n) {
            let cx = x0 + (c as f32 + 0.5) * CELL;
            // A print packs the column by up to a third: on deep packed snow
            // only its top few DIPs go down.
            let h = self.surfaces[si].hf.h[c as usize];
            let strength = (4.0 * scale / (0.3 * h).max(1e-3)).min(0.8);
            self.stamp_print(si, cx, CELL * 0.45, strength, crate::surfaces::PRINT_TRACK);
        }
    }

    fn handle_removed_snow(&mut self, si: usize, v: &mut Vehicle, removed: f32, front: f32) {
        let scale = v.scale;
        match v.kind {
            VehicleKind::Snowblower => {
                // Throw it high and away, off the screen plane.
                let n = ((removed / (14.0 * scale * scale)) as usize).clamp(1, 24);
                let chute = v2(v.x - v.dir * v.length() * 0.05, v.y - v.height() * 1.05);
                for _ in 0..n {
                    let vel = v2(-v.dir * self.rng.range(60.0, 200.0) * scale, -self.rng.range(320.0, 520.0) * scale.max(0.7));
                    self.spawn_spray(chute, vel, removed / n as f32, scale, 0, true);
                }
                if self.rng.chance(0.3) {
                    self.events.push(Event::Crunch { amount: 0.3, x: v.x });
                }
            }
            VehicleKind::Robot => {
                v.load += removed;
                // Suction: powder streams into the nozzle.
                if self.rng.chance(0.6) {
                    let at = v2(front + v.dir * 10.0 * scale, v.y - 4.0 * scale);
                    self.debris.push(crate::particles::Debris {
                        pos: at,
                        vel: v2(-v.dir * 90.0 * scale, -30.0 * scale),
                        area: 0.0,
                        r: 2.0 * scale,
                        kind: crate::particles::DebrisKind::Puff,
                        life: 0.25,
                        max_life: 0.25,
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
            _ => {
                v.load += removed;
            }
        }
        let _ = si;
    }

    /// Deposit the carried load as a mound right in front of the blade,
    /// sitting on `base` (packed snow the wheels ride on). The more it
    /// pushes, the taller and longer the wall of snow in front grows.
    fn push_mound(&mut self, si: usize, v: &mut Vehicle, front: f32, base: f32) {
        let scale = v.scale;
        let pushable = v.pushed();
        if pushable <= 0.0 {
            return;
        }
        let full = (pushable / v.blade_cap()).min(1.0);
        let mound_cap = (v.kind.blade_height() * (1.0 + 1.2 * full)).min(v.kind.cut_depth() * 0.9) * scale;
        let width = 30.0 * scale * (1.0 + full);
        let (x0, n, top) = {
            let s = &self.surfaces[si];
            (s.rect.x, s.hf.len(), s.top())
        };
        let mut left = pushable;
        let mut placed = 0.0;
        let steps = (width / CELL).ceil() as usize;
        for k in 0..steps {
            if left <= 0.0 {
                break;
            }
            let x = front + v.dir * (k as f32 * CELL + CELL * 0.5);
            let lx = x - x0;
            if lx < 0.0 || lx >= n as f32 * CELL {
                continue;
            }
            let i = (lx / CELL) as usize;
            // Triangular mound profile: tallest at the blade.
            let profile = base + mound_cap * (1.0 - k as f32 / steps as f32 * 0.7);
            let s = &mut self.surfaces[si];
            let room = (profile - s.hf.h[i]).max(0.0);
            let add = (room * CELL).min(left);
            s.hf.h[i] += add / CELL;
            left -= add;
            placed += add;
        }
        v.load -= placed;
        // Overflow spills sideways off the road as spray.
        let blade_cap = v.blade_cap();
        let keep = if v.kind == VehicleKind::Truck { v.bed_cap() + blade_cap } else { blade_cap };
        if v.load > keep {
            let excess = v.load - keep;
            v.load = keep;
            let n = ((excess / (10.0 * scale * scale)) as usize).clamp(1, 10);
            let at = v2(front, top - base - mound_cap);
            for _ in 0..n {
                let vel = v2(v.dir * self.rng.range(40.0, 140.0) * scale, -self.rng.range(120.0, 300.0) * scale);
                self.spawn_spray(at, vel, excess / n as f32, scale, 0, true);
            }
        }
    }

    /// Dump everything carried in front of the vehicle as a snowbank
    /// (or off the edge of a window).
    fn drop_load(&mut self, si: usize, v: &mut Vehicle) {
        if v.load <= 0.0 || matches!(v.kind, VehicleKind::Truck | VehicleKind::Robot | VehicleKind::Snowblower) {
            // The truck and the robot carry theirs away.
            return;
        }
        let front = v.front();
        let (x0, top, cap, scale, id) = {
            let s = &self.surfaces[si];
            (s.rect.x, s.top(), s.max_depth * 1.9, s.scale, s.id)
        };
        let s = &mut self.surfaces[si];
        let over = s.hf.deposit(front - x0 + v.dir * 18.0 * v.scale, v.load, 26.0 * v.scale, cap);
        v.load = 0.0;
        if over > 0.0 {
            let x = if v.dir > 0.0 { s.x1() + 2.0 } else { s.x0() - 2.0 };
            let c = crate::surfaces::ChunkSpawn { x, y: top - 6.0 * scale, area: over, vel: v2(v.dir * 40.0 * scale, -30.0), src: id, scale, dens: 0.0 };
            self.spawn_chunks(c, false);
        }
    }

    fn fall_vehicle(&mut self, v: &mut Vehicle, dt: f32) {
        v.fall_t += dt;
        if v.fall_t > 0.18 && v.chute < 1.0 {
            v.chute = (v.chute + dt * 3.0).min(1.0);
        }
        let g = GRAVITY * if v.chute > 0.5 { 0.25 } else { 1.0 };
        v.vy += g * dt;
        let max_fall = if v.chute > 0.5 { 85.0 * v.scale.max(0.6) } else { 1500.0 };
        v.vy = v.vy.min(max_fall);
        v.v = approach(v.v, 0.0, 1.2, dt);
        let sway = (v.age * 2.2).sin() * 26.0 * v.scale * v.chute;
        let prev_y = v.y;
        v.x += (v.v + sway) * dt;
        v.y += v.vy * dt;
        v.tilt = (v.age * 2.2).cos() * 0.18 * v.chute;
        // While quitting everything just falls away.
        if v.fall_t > 0.08 && self.quitting.is_none() {
            if let Some((si, top)) = find_landing(&self.surfaces, v.x, prev_y, v.y, None) {
                let (skind, sid, scale, x0, x1) = {
                    let s = &self.surfaces[si];
                    (s.kind, s.id, s.scale, s.x0(), s.x1())
                };
                if matches!(skind, SurfaceKind::Floor | SurfaceKind::Taskbar | SurfaceKind::Window) {
                    v.y = top;
                    v.surface = sid;
                    v.chute = 0.0;
                    v.vy = 0.0;
                    v.state = VState::Driving;
                    v.front_prev = v.front();
                    v.tilt = 0.12 * v.dir;
                    self.spawn_puffs(v2(v.x, top), 6, 90.0, scale);
                    self.events.push(Event::Thud { amount: 0.4, x: v.x });
                    if v.tour.on && skind != SurfaceKind::Window {
                        // Back on the ground: carry on along the route.
                        v.tour.leg = sid;
                        v.tour.detour = false;
                        v.tour.air = false;
                        v.tour.ride = 0.0;
                        v.finished_work = v.tour.leaving;
                        return;
                    }
                    v.finished_work = true;
                    v.tour.detour = v.tour.on;
                    // Drive off towards the nearest edge of this surface.
                    v.dir = if v.x - x0 < x1 - v.x { -1.0 } else { 1.0 };
                    v.exit_x = if v.dir > 0.0 { x1 + v.length() * 1.4 } else { x0 - v.length() * 1.4 };
                    v.work_start = x0;
                    v.work_end = x1;
                    v.front_prev = v.front();
                    if v.mini && skind != SurfaceKind::Window {
                        v.mini = false;
                    }
                }
            }
        }
        if v.y > self.bounds.bottom() + 200.0 {
            v.state = VState::Done;
        }
    }

    /// Whether any vehicle is currently running (for audio).
    pub fn vehicle_activity(&self) -> (usize, f32) {
        let mut speed: f32 = 0.0;
        let mut n = 0;
        for v in self.vehicles.iter() {
            if v.state != VState::Done {
                n += 1;
                speed = speed.max((v.v.abs() / (150.0 * v.scale.max(0.3))).min(1.5));
            }
        }
        (n, speed)
    }
}

#[allow(dead_code)]
fn _assert_vec(_: Vec2) {}
