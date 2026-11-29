//! Road salt. About half of the ground snow trucks spread it from a
//! spinner at the back, and the snow-clearing planes drop sacks of it.
//!
//! Grains fly in little arcs and settle into the snow, where the salt
//! lowers the melting point. Snow touching brine that is weaker than the
//! equilibrium concentration for its temperature dissolves into it (about
//! -0.6 °C per percent of salt, down to the eutectic point of brine at
//! -21 °C, below which salt cannot melt anything), so a salted patch turns
//! into speckled grey slush and then water within a few seconds. Melting
//! this way draws its latent heat partly out of the snow itself, so a
//! salted column ends up a little colder than the air, which then warms it
//! again. Brine that runs off carries its salt along to the neighbouring
//! columns; when the brine gets diluted (or the air turns colder) the
//! surplus water refreezes into a crust. Salt slowly soaks away for good.
//!
//! Every phase change is mass-conserving: snow and ice become the same mass
//! of water, water becomes the same mass of ice.

use crate::math::{hash32, v2, Vec2};
use crate::particles::find_landing;
use crate::surfaces::{Surface, SurfaceKind};
use crate::thermal::{ICE_DENSITY, KAPPA};
use crate::vehicles::{VState, Vehicle};
use crate::world::{World, CELL, GRAVITY};

/// Most salt grains in flight at once (all sources).
pub const MAX_GRAINS: usize = 700;
/// Salt mass fraction of brine at the eutectic point, and its temperature.
const EUTECTIC_C: f32 = 0.233;
const EUTECTIC_T: f32 = -21.1;
/// Seconds for snow to dissolve into brine that is too weak.
const DISSOLVE_TAU: f32 = 1.6;
/// Seconds for surplus brine water to refreeze.
const REFREEZE_TAU: f32 = 7.0;
/// Salt soaking away into the ground, seconds.
const SOAK_TAU: f32 = 100.0;
/// Share of the latent heat of dissolving that the column itself supplies
/// (the rest comes from the air and the ground).
const ENDOTHERMIC: f32 = 0.03;
/// Most brine a column holds before it simply runs off (DIPs × scale).
const BRINE_CAP: f32 = 24.0;
/// Salt spread per DIP driven by a salting truck (water-equivalent height
/// per column, × scale): enough to melt ~15 DIPs of fresh snow at -4 °C.
const TRUCK_SALT: f32 = 0.35;
/// Grains a salting truck throws per second (at full quality).
const TRUCK_GRAINS: f32 = 55.0;

/// One grain of salt in flight.
#[derive(Clone, Copy, Debug)]
pub struct Grain {
    pub pos: Vec2,
    pub vel: Vec2,
    /// Salt carried (water-equivalent area, units²).
    pub mass: f32,
    pub scale: f32,
    pub seed: u32,
    pub age: f32,
    pub rot: f32,
    pub spin: f32,
}

/// Salt lying in the snow of one surface.
#[derive(Clone, Debug)]
pub struct SaltField {
    pub surface: u64,
    /// Salt per column (water-equivalent height units).
    pub salt: Vec<f32>,
    /// Water per column after the last update (to see brine run off).
    prev_water: Vec<f32>,
    /// Total salt (area units²).
    pub total: f32,
}

/// The salt system of the world.
#[derive(Clone, Debug, Default)]
pub struct Salt {
    pub grains: Vec<Grain>,
    pub fields: Vec<SaltField>,
}

impl Salt {
    /// Salt lying on a surface, if any.
    pub fn field(&self, surface: u64) -> Option<&SaltField> {
        self.fields.iter().find(|f| f.surface == surface)
    }

    /// Total salt on surfaces and in the air (area units²).
    pub fn total(&self) -> f32 {
        self.fields.iter().map(|f| f.total).sum::<f32>() + self.grains.iter().map(|g| g.mass).sum::<f32>()
    }
}

/// Salt mass fraction of brine that coexists with ice at `t` °C (the
/// freezing-point curve of salt water, fitted through 1 % at -0.6 °C,
/// 10 % at -6.6 °C and 23 % at -21 °C).
pub fn brine_concentration(t: f32) -> f32 {
    if t >= 0.0 {
        return 0.0;
    }
    EUTECTIC_C * (t / EUTECTIC_T).min(1.0).powf(0.85)
}

/// Water that `salt` can keep liquid at `t` °C (`f32::INFINITY` above 0 °C,
/// 0 below the eutectic point).
pub fn brine_capacity(salt: f32, t: f32) -> f32 {
    if t <= EUTECTIC_T {
        return 0.0;
    }
    let c = brine_concentration(t);
    if c <= 0.0 {
        return f32::INFINITY;
    }
    salt * (1.0 - c) / c
}

/// Turn up to `m` water-equivalent mass of the snow (then ice) of column
/// `i` into brine water. Returns the mass melted.
fn dissolve(s: &mut Surface, i: usize, m: f32) -> f32 {
    let mut left = m;
    let ms = s.hf.h[i] * s.hf.d[i];
    if ms > 0.0 && left > 0.0 {
        let take = left.min(ms);
        s.hf.h[i] -= take / s.hf.d[i].max(0.01);
        if s.hf.h[i] < 1e-4 {
            s.hf.h[i] = 0.0;
        }
        s.water.h[i] += take;
        left -= take;
    }
    let mi = s.ice.h[i] * ICE_DENSITY;
    if mi > 0.0 && left > 0.0 {
        let take = left.min(mi);
        s.ice.h[i] -= take / ICE_DENSITY;
        if s.ice.h[i] < 1e-4 {
            s.ice.h[i] = 0.0;
        }
        s.water.h[i] += take;
        left -= take;
    }
    m - left
}

impl World {
    /// Whether a vehicle is one of the salting trucks: about half of the
    /// full-size ground vehicles, picked by id (stable for its whole run).
    pub fn is_salter(&self, v: &Vehicle) -> bool {
        self.cfg.vehicles.salt && !v.mini && hash32(v.id.wrapping_mul(0x9e37_79b9) ^ 0x05a1_7ed5) & 1 == 0
    }

    /// Put `mass` (area units²) of salt into the snow of surface `si`,
    /// spread over a tent of half-width `radius` around world x.
    pub fn salt_surface(&mut self, si: usize, x: f32, mass: f32, radius: f32) {
        let Some(s) = self.surfaces.get(si) else { return };
        if mass <= 0.0 || !s.active() {
            return;
        }
        let (id, n, lx) = (s.id, s.hf.len(), x - s.rect.x);
        let fi = match self.salt.fields.iter().position(|f| f.surface == id) {
            Some(fi) => fi,
            None => {
                self.salt.fields.push(SaltField { surface: id, salt: vec![0.0; n], prev_water: s.water.h.clone(), total: 0.0 });
                self.salt.fields.len() - 1
            }
        };
        let f = &mut self.salt.fields[fi];
        if f.salt.len() != n {
            f.salt.resize(n, 0.0);
            f.prev_water.resize(n, 0.0);
        }
        let radius = radius.max(CELL * 0.5);
        let i0 = ((lx - radius) / CELL).floor().max(0.0) as usize;
        let i1 = (((lx + radius) / CELL).ceil().max(0.0) as usize).min(n);
        if i0 >= i1 {
            return;
        }
        let w = |i: usize| (1.0 - ((i as f32 + 0.5) * CELL - lx).abs() / (radius + CELL)).max(0.05);
        let wsum: f32 = (i0..i1).map(w).sum();
        for i in i0..i1 {
            f.salt[i] += mass * w(i) / wsum / CELL;
        }
        f.total += mass;
    }

    /// Throw `count` salt grains carrying `mass` (area units²) in total from
    /// `at`, around velocity `vel` with a random spread of `spread`.
    pub fn scatter_salt(&mut self, at: Vec2, vel: Vec2, spread: Vec2, count: usize, mass: f32, scale: f32) {
        let room = MAX_GRAINS.saturating_sub(self.salt.grains.len());
        let n = count.min(room);
        if n == 0 || mass <= 0.0 {
            return;
        }
        let per = mass / n as f32;
        for _ in 0..n {
            let g = Grain {
                pos: at + v2(self.rng.range(-3.0, 3.0), self.rng.range(-2.0, 2.0)) * scale,
                vel: vel + v2(self.rng.range(-1.0, 1.0) * spread.x, self.rng.range(-1.0, 1.0) * spread.y),
                mass: per,
                scale,
                seed: self.rng.next_u32(),
                age: 0.0,
                rot: self.rng.range(0.0, std::f32::consts::TAU),
                spin: self.rng.range(-14.0, 14.0),
            };
            self.salt.grains.push(g);
        }
    }

    /// Salt trucks spread, grains fly and land, salted snow melts.
    pub(crate) fn update_salt(&mut self, dt: f32) {
        if self.quitting.is_some() {
            self.salt.grains.clear();
            return;
        }
        self.spread_from_trucks(dt);
        self.fly_grains(dt);
        self.melt_salted(dt);
    }

    fn spread_from_trucks(&mut self, dt: f32) {
        if !self.cfg.vehicles.salt || self.vehicles.is_empty() {
            return;
        }
        let mut throws: Vec<(Vec2, f32, f32, f32)> = Vec::new(); // spinner, truck speed, dir, scale
        for v in self.vehicles.iter() {
            if !self.is_salter(v) || v.state != VState::Driving || v.v * v.dir < 20.0 * v.scale {
                continue;
            }
            let Some(s) = self.surface(v.surface) else { continue };
            if !matches!(s.kind, SurfaceKind::Floor | SurfaceKind::Taskbar) || !s.active() {
                continue;
            }
            let spinner = v2(v.rear() + v.dir * 3.0 * v.scale, v.y - 11.0 * v.scale);
            if spinner.x < s.x0() || spinner.x > s.x1() || !self.in_any_monitor(spinner) {
                continue;
            }
            throws.push((spinner, v.v, v.dir, v.scale));
        }
        let q = self.quality.max(0.3);
        for (at, speed, dir, scale) in throws {
            let k = TRUCK_GRAINS * q * dt;
            let n = k as usize + usize::from(self.rng.f32() < k.fract());
            if n == 0 {
                continue;
            }
            // Salt per second for TRUCK_SALT per column along the way.
            let mass = speed.abs() * dt * TRUCK_SALT * scale;
            let per = mass / n as f32;
            for _ in 0..n {
                if self.salt.grains.len() >= MAX_GRAINS {
                    break;
                }
                let back = self.rng.range(20.0, 160.0) * scale;
                let vel = v2(speed - dir * back + self.rng.range(-50.0, 50.0) * scale, -self.rng.range(40.0, 170.0) * scale);
                let g = Grain {
                    pos: at + v2(self.rng.range(-2.0, 2.0), self.rng.range(-2.0, 2.0)) * scale,
                    vel,
                    mass: per,
                    scale,
                    seed: self.rng.next_u32(),
                    age: 0.0,
                    rot: self.rng.range(0.0, std::f32::consts::TAU),
                    spin: self.rng.range(-14.0, 14.0),
                };
                self.salt.grains.push(g);
            }
        }
    }

    fn fly_grains(&mut self, dt: f32) {
        if self.salt.grains.is_empty() {
            return;
        }
        let wind = self.weather.wind;
        let bounds = self.bounds;
        let mut landed: Vec<(usize, f32, f32, f32)> = Vec::new();
        let mut grains = std::mem::take(&mut self.salt.grains);
        let mut i = 0;
        while i < grains.len() {
            let g = &mut grains[i];
            g.age += dt;
            g.vel.y += GRAVITY * 0.85 * dt;
            g.vel.x += (wind * 0.06 - g.vel.x) * (0.3 * dt).min(1.0);
            let prev = g.pos;
            g.pos += g.vel * dt;
            g.rot += g.spin * dt;
            let mut gone = g.age > 12.0 || g.pos.y > bounds.bottom() + 40.0 || g.pos.x < bounds.left() - 300.0 || g.pos.x > bounds.right() + 300.0;
            if !gone && g.vel.y > 0.0 {
                if let Some((si, _)) = find_landing(&self.surfaces, g.pos.x, prev.y, g.pos.y, None) {
                    landed.push((si, g.pos.x, g.mass, g.scale));
                    gone = true;
                }
            }
            if gone {
                grains.swap_remove(i);
            } else {
                i += 1;
            }
        }
        self.salt.grains = grains;
        for (si, x, mass, scale) in landed {
            self.salt_surface(si, x, mass, 2.5 * scale);
        }
    }

    fn melt_salted(&mut self, dt: f32) {
        if self.salt.fields.is_empty() {
            return;
        }
        let t_air = self.temperature();
        let soak = (-dt / SOAK_TAU).exp();
        let k_dissolve = 1.0 - (-dt / DISSOLVE_TAU).exp();
        let k_freeze = 1.0 - (-dt / REFREEZE_TAU).exp();
        let mut fields = std::mem::take(&mut self.salt.fields);
        fields.retain_mut(|f| {
            let Some(s) = self.surfaces.iter_mut().find(|s| s.id == f.surface) else { return false };
            if !s.active() {
                return true;
            }
            s.ensure_thermal(t_air.min(0.0));
            let n = s.hf.len();
            if f.salt.len() != n {
                f.salt.resize(n, 0.0);
                f.prev_water.resize(n, 0.0);
            }
            let scale = s.scale;
            let cap = BRINE_CAP * scale;
            let mut total = 0.0;
            for i in 0..n {
                let w = s.water.h[i];
                let prev = f.prev_water[i];
                // Brine that ran off took its salt along to where it went.
                if f.salt[i] > 0.0 && w < prev - 1e-4 && prev > 1e-4 {
                    let lost = f.salt[i] * (1.0 - w / prev);
                    f.salt[i] -= lost;
                    let gain = |j: usize| (s.water.h[j] - f.prev_water[j]).max(0.0) + 1e-4;
                    match (i > 0, i + 1 < n) {
                        (true, true) => {
                            let (gl, gr) = (gain(i - 1), gain(i + 1));
                            f.salt[i - 1] += lost * gl / (gl + gr);
                            f.salt[i + 1] += lost * gr / (gl + gr);
                        }
                        (true, false) => f.salt[i - 1] += lost,
                        (false, true) => f.salt[i + 1] += lost,
                        (false, false) => f.salt[i] += lost,
                    }
                }
                let salt = f.salt[i] * soak;
                f.salt[i] = salt;
                if salt <= 1e-6 {
                    // Brine that lost its salt is just water: in the frost it refreezes.
                    f.salt[i] = 0.0;
                    if w > 0.02 * scale && s.temp[i] < 0.0 {
                        s.add_heat(i, -w * k_freeze);
                    }
                    f.prev_water[i] = s.water.h[i];
                    continue;
                }
                total += salt;
                let t = s.temp[i].min(-0.3);
                let w_eq = brine_capacity(salt, t).min(cap);
                if w < w_eq {
                    let m = dissolve(s, i, (w_eq - w) * k_dissolve);
                    if m > 0.0 {
                        // Dissolving is endothermic: the column cools a little.
                        let c = KAPPA * (0.8 * scale + s.hf.h[i] * s.hf.d[i] + s.ice.h[i] * ICE_DENSITY + s.water.h[i]);
                        let floor = EUTECTIC_T.max(t_air - 8.0);
                        if s.temp[i] > floor {
                            s.temp[i] = (s.temp[i] - ENDOTHERMIC * m / c.max(1e-4)).max(floor);
                        }
                        s.quiet = 0.0;
                    }
                } else if s.temp[i] < 0.0 && w > w_eq * 1.15 + 0.05 * scale {
                    // Diluted brine: the surplus water freezes into a crust.
                    s.add_heat(i, -(w - w_eq) * k_freeze);
                }
                f.prev_water[i] = s.water.h[i];
            }
            f.total = total * CELL;
            f.total > 1e-3 * scale * scale
        });
        // Fields created meanwhile (none today) are kept.
        fields.append(&mut self.salt.fields);
        self.salt.fields = fields;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brine_curve() {
        assert_eq!(brine_concentration(1.0), 0.0);
        assert!((brine_concentration(-0.6) - 0.01).abs() < 0.004, "{}", brine_concentration(-0.6));
        assert!((brine_concentration(-6.6) - 0.1).abs() < 0.02, "{}", brine_concentration(-6.6));
        assert!((brine_concentration(-21.1) - EUTECTIC_C).abs() < 1e-4);
        // Salt melts more snow near 0 °C than in hard frost, nothing below the eutectic.
        assert!(brine_capacity(1.0, -2.0) > brine_capacity(1.0, -12.0) * 3.0);
        assert_eq!(brine_capacity(1.0, -25.0), 0.0);
    }

    #[test]
    fn dissolving_conserves_mass() {
        let mut s = Surface::new(1, SurfaceKind::Floor, crate::math::Rect::new(0.0, 500.0, 40.0, 0.0), 1.0);
        s.ensure_thermal(-5.0);
        s.hf.h[2] = 10.0;
        s.hf.d[2] = 0.3;
        s.ice.h[2] = 1.0;
        let before = s.hf.h[2] * s.hf.d[2] + s.ice.h[2] * ICE_DENSITY + s.water.h[2];
        let m = dissolve(&mut s, 2, 3.5);
        let after = s.hf.h[2] * s.hf.d[2] + s.ice.h[2] * ICE_DENSITY + s.water.h[2];
        assert!((m - 3.5).abs() < 1e-4 && (before - after).abs() < 1e-4);
        assert_eq!(s.hf.h[2], 0.0);
    }
}
