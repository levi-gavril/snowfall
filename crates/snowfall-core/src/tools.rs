//! Snowman Workshop tools (interactive mode): each tool manipulates the
//! real simulation — snow, water, ice and bodies.

use crate::audio::Ambience;
use crate::bodies::DecorKind;
use crate::interaction::Hit;
use crate::math::{v2, Color, Vec2};
use crate::particles::{Debris, DebrisKind};
use crate::snowman::Hat;
use crate::surfaces::SurfaceKind;
use crate::thermal::SNOW_TO_WATER;
use crate::world::{sfx, Event, World, CELL};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Hand,
    Shovel,
    SnowMaker,
    HeatGun,
    FreezeSpray,
    SnowmanStamp,
    Decorate,
    Plow,
}

impl Tool {
    pub const ALL: [Tool; 8] = [Tool::Hand, Tool::Shovel, Tool::SnowMaker, Tool::HeatGun, Tool::FreezeSpray, Tool::SnowmanStamp, Tool::Decorate, Tool::Plow];
    pub fn name(self) -> &'static str {
        match self {
            Tool::Hand => "Hand",
            Tool::Shovel => "Shovel",
            Tool::SnowMaker => "Snow maker",
            Tool::HeatGun => "Heat gun",
            Tool::FreezeSpray => "Freeze spray",
            Tool::SnowmanStamp => "Snowman",
            Tool::Decorate => "Decorate",
            Tool::Plow => "Plow",
        }
    }
    pub fn help(self) -> &'static str {
        match self {
            Tool::Hand => "Drag snow to roll a snowball · stack balls into a snowman · fling to throw",
            Tool::Shovel => "Hold to dig · release to fling the load",
            Tool::SnowMaker => "Hold to blow fresh snow",
            Tool::HeatGun => "Hold to blow hot air: snow turns to slush, then water, then steam",
            Tool::FreezeSpray => "Hold to freeze water into ice and grow icicles",
            Tool::SnowmanStamp => "Click to drop a finished snowman",
            Tool::Decorate => "Click to drop decorations · drop hats/carrots on snowmen",
            Tool::Plow => "Click a window or the ground to send a plow",
        }
    }
}

const DECOR_CYCLE: [DecorKind; 9] = [
    DecorKind::Hat(Hat::TopHat),
    DecorKind::Carrot,
    DecorKind::Scarf,
    DecorKind::Hat(Hat::Santa),
    DecorKind::Gift,
    DecorKind::Tree,
    DecorKind::Lantern,
    DecorKind::CandyCane,
    DecorKind::Hat(Hat::Beanie),
];

#[derive(Clone, Debug)]
pub struct ToolState {
    pub tool: Tool,
    /// Mouse button held with a continuous tool.
    pub active: bool,
    /// Snow carried on the shovel (area).
    pub load: f32,
    pub decor: usize,
    pub(crate) emit: f32,
    /// How hard the shovel dug into snow this frame, 0..1 (for audio).
    pub dig: f32,
}

impl Default for ToolState {
    fn default() -> Self {
        Self { tool: Tool::Hand, active: false, load: 0.0, decor: 0, emit: 0.0, dig: 0.0 }
    }
}

/// Snow a full shovel holds, per scale².
const SHOVEL_CAP: f32 = 1400.0;

/// What snow is like at an air temperature, when there is none to look
/// at: powder in the cold, sticky near 0 °C, slush above (weights 0..1).
fn snow_feel_in_air(t: f32) -> (f32, f32, f32) {
    let powder = ((-6.0 - t) / 4.0).clamp(0.0, 1.0);
    let wet = ((t + 2.5) / 2.0).clamp(0.0, 1.0);
    let slush = ((t - 0.5) / 2.5).clamp(0.0, 1.0);
    (powder, wet, slush)
}

impl World {
    /// Sound drivers from the snow being worked: what kind of snow it is,
    /// the shovel digging and its load, and the snow packed into
    /// snowballs (the engine fills in wind, rolling and engine).
    pub fn snow_ambience(&self) -> Ambience {
        let b = self.bounds;
        let pan = |x: f32| ((x - b.center().x) / (b.w * 0.5).max(1.0)).clamp(-1.0, 1.0) * 0.8;
        let shovel = self.interactive && self.tools.tool == Tool::Shovel && self.cursor.valid;
        // Where the action is: the shovel, else the fastest rolling (or
        // held) snowball, else the pointer.
        let ball = self.bodies.iter().filter(|b| b.is_snowball() && (b.roll > 1.0 || b.held)).max_by(|a, b| a.roll.total_cmp(&b.roll)).map(|b| v2(b.pos.x, b.pos.y + b.r * 0.9));
        let focus = if shovel && self.tools.active { Some(self.cursor.pos) } else { ball.or(if self.cursor.valid { Some(self.cursor.pos) } else { None }) };
        let (powder, wet, slush) = focus.and_then(|p| self.snow_feel_at(p)).unwrap_or_else(|| snow_feel_in_air(self.temperature()));
        let scale = self.scale_at(self.cursor.pos);
        // Snowballs, in units of a small hand-made one (radius 10).
        let packed = self.bodies.iter().filter(|b| b.is_snowball()).map(|b| (b.r / (10.0 * b.scale.max(0.1))).powi(2)).sum::<f32>();
        Ambience {
            powder,
            wet,
            slush,
            shovel: if shovel { self.tools.dig } else { 0.0 },
            load: self.tools.load / (SHOVEL_CAP * scale * scale).max(1.0),
            packed,
            pan: focus.map(|p| pan(p.x)).unwrap_or(0.0),
            ..Ambience::default()
        }
    }

    /// The kind of snow on the ground just below `p` (powder, wet, slush
    /// weights), if there is snow there.
    fn snow_feel_at(&self, p: Vec2) -> Option<(f32, f32, f32)> {
        let (si, _) = crate::particles::find_landing(&self.surfaces, p.x, p.y - 30.0, p.y + 400.0, None)?;
        let s = &self.surfaces[si];
        let i = s.hf.cell_of(p.x - s.rect.x)?;
        if s.hf.h.get(i).copied().unwrap_or(0.0) < 1.0 {
            return None;
        }
        let st = s.snow_state(i);
        Some((st.powder, st.wet, st.slush))
    }

    /// True if the current tool works anywhere (so the overlay must take
    /// mouse input everywhere while interactive).
    pub fn tool_is_global(&self) -> bool {
        self.tools.tool != Tool::Hand
    }

    pub fn tool_down(&mut self, p: Vec2) -> bool {
        self.last_interaction = self.time;
        let scale = self.scale_at(p);
        match self.tools.tool {
            Tool::Hand => self.begin_grab(p),
            Tool::Shovel | Tool::SnowMaker | Tool::HeatGun | Tool::FreezeSpray => {
                self.tools.active = true;
                true
            }
            Tool::SnowmanStamp => {
                let design = self.cfg.snowmen.design.clone();
                let ground = self.ground_below(p).map(|(_, y)| y).unwrap_or(p.y);
                let start = if ground - p.y < 220.0 * scale { v2(p.x, p.y) } else { v2(p.x, ground - 200.0 * scale) };
                self.spawn_snowman(start, design);
                self.spawn_puffs(p, 14, 150.0, scale);
                true
            }
            Tool::Decorate => {
                let kind = DECOR_CYCLE[self.tools.decor % DECOR_CYCLE.len()];
                self.tools.decor += 1;
                let color = match kind {
                    DecorKind::Hat(Hat::Santa) => Color::hex(0xd93a3a),
                    DecorKind::Hat(Hat::Beanie) => Color::hex(crate::snowman::PALETTE[self.rng.range_i(0, 9) as usize]),
                    DecorKind::Hat(_) => Color::hex(0x1b1e2b),
                    DecorKind::Scarf | DecorKind::Gift => Color::hex(crate::snowman::PALETTE[self.rng.range_i(0, 9) as usize]),
                    _ => Color::WHITE,
                };
                self.spawn_decor(kind, p, color);
                true
            }
            Tool::Plow => {
                // A window under the pointer gets a mini plow; otherwise the ground.
                let target = self.surfaces.iter().find(|s| s.kind == SurfaceKind::Window && s.active() && p.x >= s.rect.x && p.x < s.x1() && (p.y - s.rect.y).abs() < 60.0 * s.scale).map(|s| s.id);
                let ok = match target {
                    Some(id) => self.dispatch_window_plow(id),
                    None => self.dispatch_vehicle(None),
                };
                if !ok {
                    self.hint("No room for a plow there.", Some(p), 2.0);
                }
                true
            }
        }
    }

    pub fn tool_up(&mut self) {
        self.last_interaction = self.time;
        match self.tools.tool {
            Tool::Hand => self.end_grab(),
            Tool::Shovel => {
                self.tools.active = false;
                let load = std::mem::take(&mut self.tools.load);
                if load > 0.0 && self.cursor.valid {
                    // Fling the load with the shovel's momentum.
                    let p = self.cursor.pos;
                    let scale = self.scale_at(p);
                    let vel = self.cursor.vel * 0.7 + v2(0.0, -80.0 * scale);
                    self.spawn_chunks(crate::surfaces::ChunkSpawn { x: p.x, y: p.y - 6.0 * scale, area: load, vel, src: 0, scale, dens: 0.0 }, false);
                    self.events.push(Event::Whoosh { amount: (self.cursor.vel.len() / 2000.0).clamp(0.2, 1.0) });
                }
            }
            _ => self.tools.active = false,
        }
    }

    pub(crate) fn update_tools(&mut self, dt: f32) {
        self.tools.dig = 0.0;
        if !self.interactive || !self.tools.active || !self.cursor.valid {
            return;
        }
        let p = self.cursor.pos;
        let s = self.scale_at(p);
        match self.tools.tool {
            Tool::Shovel => {
                let cap = SHOVEL_CAP * s * s;
                if self.tools.load >= cap {
                    return;
                }
                if let Hit::Pile { surface, x } = self.hit_test(p) {
                    if let Some(si) = self.surface_index(surface) {
                        let sf = &mut self.surfaces[si];
                        let lx = x - sf.rect.x;
                        let per = (900.0 * s * dt).min(12.0 * s);
                        let got = sf.hf.take(lx - 14.0 * s, lx + 14.0 * s, per, 0.0);
                        sf.quiet = 0.0;
                        self.tools.load = (self.tools.load + got).min(cap);
                        // The audio plays real shovel strokes while this is up
                        // (about 2500 units²/s at scale 1 is digging hard).
                        if got > 0.0 {
                            self.tools.dig = (got / dt.max(1e-4) / (2500.0 * s * s)).sqrt().clamp(0.15, 1.0);
                        }
                    }
                }
            }
            Tool::SnowMaker => {
                self.tools.emit += 150.0 * dt;
                while self.tools.emit >= 1.0 {
                    self.tools.emit -= 1.0;
                    let a = self.rng.range(0.0, std::f32::consts::TAU);
                    let r = self.rng.range(0.0, 7.0) * s;
                    let at = p + v2(a.cos() * r, a.sin() * r);
                    let vel = v2(self.rng.range(-70.0, 70.0), self.rng.range(-40.0, 120.0)) * s + self.cursor.vel * 0.25;
                    self.spawn_spray(at, vel, 2.4 * s * s, s, 0, false);
                }
                if self.rng.chance(dt * 4.0) {
                    self.events.push(Event::Whoosh { amount: 0.15 });
                }
            }
            Tool::HeatGun => self.heat_at(p, s, dt),
            Tool::FreezeSpray => self.freeze_at(p, s, dt),
            _ => {}
        }
    }

    /// Heat gun: a jet of hot air blows down from the nozzle and widens as
    /// it goes. It warms cold snow to 0 °C, melts it into slush and then
    /// water, boils puddles into steam and blows dry powder away.
    fn heat_at(&mut self, p: Vec2, s: f32, dt: f32) {
        let power = 16.0 * s;
        let reach = 260.0 * s;
        let t_air = self.temperature();
        let spread = |dy: f32| 9.0 * s + 0.32 * dy.max(0.0);
        let jet = |dx: f32, dy: f32| {
            let sg = spread(dy);
            (-(dx * dx) / (2.0 * sg * sg)).exp() * (9.0 * s / sg) * (-dy.max(0.0) / (reach * 0.5)).exp()
        };
        let mut blown: Vec<(Vec2, f32, f32, f32)> = Vec::new();
        let mut steam: Vec<Vec2> = Vec::new();
        let mut drips: Vec<(Vec2, f32)> = Vec::new();
        // Snow and ice melted and water boiled this frame (mass, units²).
        let mut melted = 0.0f32;
        let mut boiled_total = 0.0f32;
        let solid = |sf: &crate::surfaces::Surface, i: usize| sf.hf.h[i] * sf.hf.d[i] + sf.ice.h[i] * crate::thermal::ICE_DENSITY;
        for sf in self.surfaces.iter_mut() {
            if !sf.active() {
                continue;
            }
            let dy0 = sf.rect.y - p.y;
            let half = spread(dy0) * 3.0;
            let pile = sf.hf.max_height() + sf.ice.max_height() + 40.0 * s;
            if dy0 > reach || dy0 < -pile - 60.0 * s || p.x < sf.rect.x - half || p.x > sf.x1() + half {
                continue;
            }
            sf.ensure_thermal(t_air.min(0.0));
            let i0 = (((p.x - half - sf.rect.x) / CELL).floor().max(0.0)) as usize;
            let i1 = ((((p.x + half - sf.rect.x) / CELL).ceil()).max(0.0) as usize).min(sf.hf.len());
            for i in i0..i1 {
                let x = sf.rect.x + (i as f32 + 0.5) * CELL;
                let top = sf.rect.y - sf.hf.h[i] - sf.ice.h[i] - sf.free_water(i);
                let dy = top - p.y;
                if dy < -14.0 * s {
                    // The nozzle is buried in a tall pile: only its tip melts.
                    if p.y > top && p.y < sf.rect.y && (x - p.x).abs() < 10.0 * s {
                        let m0 = solid(sf, i);
                        boiled_total += sf.add_heat(i, power * 0.6 * dt);
                        melted += (m0 - solid(sf, i)).max(0.0);
                    }
                    continue;
                }
                let k = jet(x - p.x, dy);
                if k < 0.01 {
                    continue;
                }
                let m0 = solid(sf, i);
                let boiled = sf.add_heat(i, power * k * dt);
                melted += (m0 - solid(sf, i)).max(0.0);
                boiled_total += boiled;
                if (boiled > 0.0 || (sf.temp[i] > 45.0 && sf.water.h[i] > 0.05)) && crate::math::hash_f((i as u32) ^ (self.time * 61.0) as u32) < 0.12 {
                    steam.push(v2(x, top));
                }
                // The air jet blows light, dry powder aside.
                let st = sf.snow_state(i);
                if st.powder > 0.3 && sf.hf.h[i] > 1.0 && k > 0.2 {
                    let take = sf.hf.h[i].min(7.0 * s * k * st.powder * dt);
                    sf.hf.h[i] -= take;
                    blown.push((v2(x, top), take * CELL, (x - p.x).signum(), sf.hf.d[i]));
                }
            }
            // Icicles under a ledge melt when the jet points at them.
            if p.y > sf.rect.y - 4.0 * s && p.y < sf.rect.y + 120.0 * s {
                for i in i0..i1 {
                    let il = sf.icicles[i];
                    if il <= 0.0 {
                        continue;
                    }
                    let x = sf.rect.x + (i as f32 + 0.5) * CELL;
                    let k = jet(x - p.x, (sf.rect.y + il * 0.5 - p.y).abs());
                    let m = il.min(60.0 * s * k * dt);
                    sf.icicles[i] -= m;
                    sf.icicle_drip[i] += m * 0.6 * s;
                    if sf.icicle_drip[i] > 1.2 * s * s {
                        drips.push((v2(x, sf.rect.y + sf.icicles[i] + 1.0), sf.icicle_drip[i]));
                        sf.icicle_drip[i] = 0.0;
                    }
                }
            }
            sf.quiet = 0.0;
        }
        // Snowballs and snowmen in the jet melt.
        let mut gone = Vec::new();
        let mut melt_drops = Vec::new();
        for b in self.bodies.iter_mut() {
            let (c, n) = b.circles();
            for (k, (cp, cr)) in c.iter().take(n).enumerate() {
                let dy = cp.y - cr - p.y;
                if dy < -cr * 2.0 || dy > reach {
                    continue;
                }
                let heat = jet((cp.x - p.x).abs().max(0.0) - cr * 0.6, dy.max(0.0));
                if heat < 0.02 {
                    continue;
                }
                let d = 12.0 * s * heat * dt;
                match &mut b.kind {
                    crate::bodies::BodyKind::Snowball => {
                        b.r -= d;
                        if b.r < 2.5 * s {
                            gone.push(b.id);
                        }
                    }
                    crate::bodies::BodyKind::Snowman(sm) => {
                        if let Some(pr) = sm.parts.get_mut(k) {
                            *pr = (*pr - d).max(0.0);
                        }
                        if sm.parts[0] < 4.0 * s {
                            gone.push(b.id);
                        } else {
                            b.r = sm.parts[0];
                        }
                    }
                    _ => {}
                }
                melted += std::f32::consts::PI * cr * d * 2.0 * SNOW_TO_WATER / CELL;
                if self.rng.chance((heat * dt * 6.0).min(1.0)) {
                    melt_drops.push((*cp + v2(0.0, *cr), std::f32::consts::PI * cr * d * 2.0 * SNOW_TO_WATER));
                }
                break;
            }
        }
        if !gone.is_empty() {
            self.bodies.retain(|b| !gone.contains(&b.id));
        }
        for (at, area) in melt_drops {
            self.spawn_drop(at, area, s, 0, at.y);
        }
        for (at, area) in drips {
            self.spawn_drop(at, area, s, 0, at.y);
        }
        for (at, area, dir, dens) in blown {
            let vel = v2(dir * self.rng.range(60.0, 160.0), -self.rng.range(40.0, 120.0)) * s;
            self.spawn_spray(at, vel, area, s, 0, false);
            if let Some(d) = self.debris.last_mut() {
                d.dens = dens;
            }
        }
        for at in steam {
            self.spawn_steam(at, s);
        }
        // Snow hissing into water and water boiling: louder the faster it goes.
        let rate = (melted + 6.0 * boiled_total) * CELL / dt.max(1e-4);
        let amount = (rate / (300.0 * s * s)).sqrt().min(1.0);
        if amount > 0.08 {
            self.emit_limited(sfx::SIZZLE, 0.15, 0.0, Event::Sizzle { amount, x: p.x });
        }
        // Hot air shimmering out of the nozzle.
        if self.rng.chance((dt * 22.0).min(1.0)) {
            let at = p + v2(self.rng.range(-4.0, 4.0), self.rng.range(6.0, 16.0)) * s;
            self.debris.push(Debris {
                pos: at,
                vel: v2(self.rng.range(-20.0, 20.0), self.rng.range(60.0, 140.0)) * s,
                area: 0.0,
                r: self.rng.range(2.0, 4.0) * s,
                kind: DebrisKind::Puff,
                life: 0.35,
                max_life: 0.35,
                rot: 0.0,
                spin: 0.0,
                src: 0,
                ignore_t: 0.0,
                no_land: true,
                into_depth: false,
                seed: 3,
                dens: 0.0,
            });
        }
    }

    /// Freeze spray: takes heat away, so water freezes into ice (and the
    /// meltwater in slush into a crust) and icicles grow towards the spray.
    fn freeze_at(&mut self, p: Vec2, s: f32, dt: f32) {
        let r = 46.0 * s;
        let power = 14.0 * s;
        let t_air = self.temperature();
        // Liquid water frozen this frame (units²).
        let mut froze = 0.0f32;
        for sf in self.surfaces.iter_mut() {
            if !sf.active() || p.x < sf.rect.x - r || p.x > sf.x1() + r {
                continue;
            }
            let below = p.y > sf.rect.y && p.y < sf.rect.y + 140.0 * s;
            let above = p.y <= sf.rect.y && p.y > sf.rect.y - sf.hf.max_height() - r * 1.5;
            if !below && !above {
                continue;
            }
            sf.ensure_thermal(t_air.min(0.0));
            let i0 = (((p.x - r - sf.rect.x) / CELL).floor().max(0.0)) as usize;
            let i1 = ((((p.x + r - sf.rect.x) / CELL).ceil()).max(0.0) as usize).min(sf.hf.len());
            for i in i0..i1 {
                let x = sf.rect.x + (i as f32 + 0.5) * CELL;
                let fall = (1.0 - (x - p.x).abs() / r).max(0.0);
                if fall <= 0.0 {
                    continue;
                }
                let w0 = sf.water.h[i];
                sf.add_heat(i, -power * fall * fall.sqrt() * dt);
                froze += (w0 - sf.water.h[i]).max(0.0) * CELL;
                // Icicles reach down towards the spray on window ledges.
                if below && matches!(sf.kind, SurfaceKind::Window | SurfaceKind::Dock) {
                    let target = (p.y - sf.rect.y).min(80.0 * s);
                    let seedy = crate::math::hash_f(i as u32 ^ 0x77);
                    if seedy < 0.45 && sf.icicles[i] < target {
                        sf.icicles[i] = (sf.icicles[i] + 30.0 * s * dt * fall * (0.6 + seedy)).min(target);
                    }
                }
            }
            sf.quiet = 0.0;
        }
        // Freeze nearby drops into ice pellets; frost sparkle.
        let mut frozen = Vec::new();
        for (k, d) in self.debris.iter().enumerate() {
            if d.kind == DebrisKind::Drop && (d.pos - p).len() < r {
                frozen.push(k);
            }
        }
        for k in frozen.into_iter().rev() {
            let d = self.debris.swap_remove(k);
            froze += d.area;
            self.spawn_ice(d.pos, d.area, s, d.vel * 0.5);
        }
        // The can hisses while it sprays, harder when it is freezing water.
        let amount = (0.3 + (froze / dt.max(1e-4) / (120.0 * s * s)).sqrt() * 0.7).min(1.0);
        self.emit_limited(sfx::HISS, 0.18, 0.0, Event::Hiss { amount, x: p.x });
        if self.rng.chance((dt * 30.0).min(1.0)) {
            let a = self.rng.range(0.0, std::f32::consts::TAU);
            self.debris.push(Debris {
                pos: p + v2(a.cos(), a.sin()) * self.rng.range(4.0, r * 0.7),
                vel: v2(a.cos(), a.sin()) * 30.0 * s,
                area: 0.0,
                r: 1.5 * s,
                kind: DebrisKind::Puff,
                life: 0.5,
                max_life: 0.5,
                rot: 0.0,
                spin: 0.0,
                src: 0,
                ignore_t: 0.0,
                no_land: true,
                into_depth: false,
                seed: 4,
                dens: 0.0,
            });
        }
    }
}
