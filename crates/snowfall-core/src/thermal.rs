//! Temperature-driven physics: an energy balance per surface column with
//! real phase changes, four kinds of snow, flowing water with momentum,
//! ice and icicles.
//!
//! Every column (one heightfield cell) holds snow (height + density), ice,
//! liquid water and a temperature. Heat comes from the air (exchange that
//! grows with wind), from rain and from the heat gun; the freeze spray
//! takes it away. Heat first warms a column to 0 °C, then melts snow and
//! ice (latent heat), and only then warms the water. A cold powder pile
//! therefore needs a moment before it starts to melt, and nothing melts
//! while it is still below freezing. Taking heat away freezes standing
//! water into ice and refreezes meltwater inside snow into a dense crust.
//!
//! Liquid water first soaks into the snow's pores (wet snow, then slush as
//! the pores fill up); whatever can drain flows as a shallow-water layer
//! with momentum. It runs downhill, seeps out of slushy banks, sloshes and
//! makes waves when its window is dragged, ripples where drops land, pours
//! over open ledges and drips down the glass. Below 0 °C dripping water
//! grows icicles.

use crate::bodies::{BodyKind, DecorKind};
use crate::heightfield::MAX_DENSITY;
use crate::math::{v2, Color, Vec2};
use crate::particles::{Debris, DebrisKind};
use crate::surfaces::{Surface, SurfaceKind};
use crate::world::{Event, World, CELL, GRAVITY};

/// Density of packed snowballs and snowmen (water = 1).
pub const SNOW_TO_WATER: f32 = 0.4;
/// Ice density relative to water.
pub const ICE_DENSITY: f32 = 0.917;
/// Heat that warms one unit of water-equivalent mass by 1 °C, in units of
/// the heat that melts one unit (c_ice / L_f = 2.1 / 334).
pub const KAPPA: f32 = 0.0063;
/// Latent heat of vaporisation relative to melting (2257 / 334).
pub const VAPOUR: f32 = 6.76;
/// Share of the pore space that capillary forces keep from draining.
const RETAIN: f32 = 0.06;
/// Most liquid a column can hold (DIPs, times the monitor scale).
const WATER_CAP: f32 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precip {
    Snow,
    Sleet,
    Rain,
}

pub fn precip_for(t: f32) -> Precip {
    if t < 0.5 {
        Precip::Snow
    } else if t < 2.5 {
        Precip::Sleet
    } else {
        Precip::Rain
    }
}

/// How well snow packs into snowballs at a temperature (wet snow near
/// 0 °C is best, cold powder barely sticks).
pub fn stickiness(t: f32) -> f32 {
    if t > 0.5 {
        1.2
    } else if t > -3.0 {
        1.6
    } else {
        (1.6 - (-3.0 - t) * 0.085).max(0.3)
    }
}

/// Flake size multiplier: big wet flakes near 0 °C, fine powder when cold.
pub fn flake_size_factor(t: f32) -> f32 {
    if t > -2.5 {
        1.3
    } else if t > -10.0 {
        1.0 + (t + 10.0) / 7.5 * 0.3
    } else {
        (1.0 - (-10.0 - t) * 0.03).max(0.7)
    }
}

/// Wind erodes dry powder more easily than wet snow.
pub fn wind_erodibility(t: f32) -> f32 {
    if t > -1.0 {
        0.35
    } else if t > -8.0 {
        0.35 + (-1.0 - t) / 7.0 * 0.65
    } else {
        1.0 + ((-8.0 - t) * 0.03).min(0.4)
    }
}

/// Density of freshly fallen snow (water = 1): fluffy powder in the cold,
/// heavy wet snow near 0 °C. Wind packs it into denser slabs.
pub fn fresh_density(t: f32, wind: f32) -> f32 {
    let d = if t <= -15.0 {
        0.06
    } else if t <= -5.0 {
        0.06 + (t + 15.0) / 10.0 * 0.04
    } else if t <= -1.0 {
        0.10 + (t + 5.0) / 4.0 * 0.08
    } else if t <= 1.0 {
        0.18 + (t + 1.0) / 2.0 * 0.14
    } else {
        0.35
    };
    d + ((wind - 200.0) / 1500.0).clamp(0.0, 0.12)
}

/// Pore space of snow (share of its volume that is air).
#[inline]
pub fn porosity(d: f32) -> f32 {
    (1.0 - d / ICE_DENSITY).clamp(0.05, 0.95)
}

/// Liquid water a column of snow can hold in its pores.
#[inline]
pub fn pore_capacity(h: f32, d: f32) -> f32 {
    h.max(0.0) * porosity(d)
}

/// What kind of snow a column is, as smooth 0..1 weights.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SnowState {
    /// Light, dry, fresh powder: soft, blows in the wind, sluffs off.
    pub powder: f32,
    /// Moist, sticky snow: stacks steep, builds cornices, falls in clumps.
    pub wet: f32,
    /// Water-logged slush: slumps, flows and slides.
    pub slush: f32,
    /// How strongly the grains stick together.
    pub cohesion: f32,
    /// Share of the pore space filled with water.
    pub saturation: f32,
}

pub fn snow_state(h: f32, d: f32, water: f32, temp: f32) -> SnowState {
    if h <= 0.05 {
        return SnowState::default();
    }
    let sat = (water / pore_capacity(h, d).max(1e-3)).clamp(0.0, 1.0);
    let slush = ((sat - 0.45) / 0.4).clamp(0.0, 1.0);
    // A few percent of liquid makes snow sticky; so does settled snow right at 0 °C.
    let at_zero = ((temp + 1.0) / 1.0).clamp(0.0, 1.0) * ((d - 0.18) / 0.12).clamp(0.0, 1.0) * 0.7;
    let wet = (sat / 0.12).clamp(0.0, 1.0).max(at_zero);
    let powder = ((0.16 - d) / 0.07).clamp(0.0, 1.0) * (1.0 - wet);
    SnowState { powder, wet, slush, cohesion: wet * (1.0 - slush), saturation: sat }
}

impl Surface {
    /// Liquid water standing on top of the snow (more than its pores hold).
    #[inline]
    pub fn free_water(&self, i: usize) -> f32 {
        (self.water.h[i] - pore_capacity(self.hf.h[i], self.hf.d[i])).max(0.0)
    }

    /// The kind of snow in column `i`.
    #[inline]
    pub fn snow_state(&self, i: usize) -> SnowState {
        snow_state(self.hf.h[i], self.hf.d[i], self.water.h[i], self.temp.get(i).copied().unwrap_or(-4.0))
    }

    /// Heat that warms column `i` by 1 °C (melt units).
    #[inline]
    fn heat_capacity(&self, i: usize) -> f32 {
        KAPPA * (0.8 * self.scale + self.hf.h[i] * self.hf.d[i] + self.ice.h[i] * ICE_DENSITY + self.water.h[i])
    }

    /// Water that can drain (not held by capillarity).
    #[inline]
    fn mobile_water(&self, i: usize) -> f32 {
        (self.water.h[i] - RETAIN * pore_capacity(self.hf.h[i], self.hf.d[i])).max(0.0)
    }

    /// Height of the water table above the surface top (without ice).
    #[inline]
    fn water_level(&self, i: usize) -> f32 {
        let w = self.mobile_water(i);
        let h = self.hf.h[i];
        if h <= 0.05 {
            return w;
        }
        let room = porosity(self.hf.d[i]) * (1.0 - RETAIN);
        let cap = h * room;
        if w <= cap {
            w / room
        } else {
            h + (w - cap)
        }
    }

    /// Make sure the per-column thermal arrays match the field size.
    pub fn ensure_thermal(&mut self, t_init: f32) {
        let n = self.hf.len();
        if self.temp.len() != n {
            self.temp.resize(n, t_init);
        }
        if self.qx.len() != n + 1 {
            self.qx.clear();
            self.qx.resize(n + 1, 0.0);
        }
        if self.prints.len() != n {
            self.prints.resize(n, 0.0);
            self.print_kind.resize(n, 0);
        }
    }

    /// Add `e` units of heat to column `i` (negative removes heat), with
    /// melting, freezing and boiling. Returns the water that boiled away.
    pub fn add_heat(&mut self, i: usize, e: f32) -> f32 {
        if e > 0.0 {
            self.heat_up(i, e)
        } else if e < 0.0 {
            self.cool_down(i, -e);
            0.0
        } else {
            0.0
        }
    }

    fn heat_up(&mut self, i: usize, mut e: f32) -> f32 {
        let c = self.heat_capacity(i);
        if self.temp[i] < 0.0 {
            let need = c * -self.temp[i];
            if e <= need {
                self.temp[i] += e / c;
                return 0.0;
            }
            e -= need;
            self.temp[i] = 0.0;
        }
        // Latent heat: at 0 °C heat melts snow, then ice.
        let ms = self.hf.h[i] * self.hf.d[i];
        if ms > 0.0 {
            let m = e.min(ms);
            self.hf.h[i] -= m / self.hf.d[i].max(0.01);
            if self.hf.h[i] < 1e-4 {
                self.hf.h[i] = 0.0;
            }
            self.water.h[i] += m;
            e -= m;
        }
        let mi = self.ice.h[i] * ICE_DENSITY;
        if e > 0.0 && mi > 0.0 {
            let m = e.min(mi);
            self.ice.h[i] -= m / ICE_DENSITY;
            if self.ice.h[i] < 1e-4 {
                self.ice.h[i] = 0.0;
            }
            self.water.h[i] += m;
            e -= m;
        }
        let mut boiled = 0.0;
        if e > 0.0 {
            let c = self.heat_capacity(i);
            let t = self.temp[i] + e / c;
            if t > 100.0 && self.water.h[i] > 0.0 {
                let v = ((t - 100.0) * c / VAPOUR).min(self.water.h[i]);
                self.water.h[i] -= v;
                boiled = v;
                self.temp[i] = 100.0;
            } else {
                self.temp[i] = t.min(160.0);
            }
        }
        boiled
    }

    fn cool_down(&mut self, i: usize, mut e: f32) {
        let c = self.heat_capacity(i);
        if self.temp[i] > 0.0 {
            let avail = c * self.temp[i];
            if e <= avail {
                self.temp[i] -= e / c;
                return;
            }
            e -= avail;
            self.temp[i] = 0.0;
        }
        // Latent heat: standing water freezes to ice first ...
        let free = self.free_water(i);
        if free > 0.0 {
            let m = e.min(free);
            self.water.h[i] -= m;
            self.ice.h[i] += m / ICE_DENSITY;
            e -= m;
        }
        // ... then meltwater inside the snow refreezes into a dense crust.
        let held = self.water.h[i];
        if e > 0.0 && held > 0.0 {
            let m = e.min(held);
            self.water.h[i] -= m;
            let h = self.hf.h[i];
            if h > 0.05 {
                let mass = h * self.hf.d[i] + m;
                let d = (mass / h).min(MAX_DENSITY);
                self.hf.d[i] = d;
                let over = mass - h * d;
                if over > 0.0 {
                    self.ice.h[i] += over / ICE_DENSITY;
                }
            } else {
                self.ice.h[i] += m / ICE_DENSITY;
            }
            e -= m;
        }
        if e > 0.0 {
            let c = self.heat_capacity(i);
            self.temp[i] = (self.temp[i] - e / c).max(-60.0);
        }
    }
}

impl World {
    /// Current air temperature in °C (preset + thermostat).
    pub fn temperature(&self) -> f32 {
        (self.weather.current.temperature + self.cfg.thermostat).clamp(-30.0, 25.0)
    }

    pub(crate) fn update_thermal(&mut self, dt: f32) {
        let t_air = self.temperature();
        let melting = self.cfg.physics.melting;
        // With melting switched off the air never brings snow above 0 °C.
        let t_env = if melting { t_air } else { t_air.min(0.0) };
        let wind = self.weather.wind.abs();
        let fresh = fresh_density(t_air, wind);
        let time = self.time;
        let mut drips: Vec<(f32, f32, f32, f32, u64, f32)> = Vec::new(); // x, y, area, scale, src, bottom
        let mut icicle_drops: Vec<(f32, f32, f32, f32)> = Vec::new();
        let mut steam: Vec<(Vec2, f32)> = Vec::new();
        for s in self.surfaces.iter_mut() {
            if !s.active() {
                continue;
            }
            s.ensure_thermal(t_air.min(0.0));
            s.hf.fresh = fresh;
            let scale = s.scale;
            let n = s.hf.len();
            let is_window = matches!(s.kind, SurfaceKind::Window | SurfaceKind::Dock);

            // 1. Heat exchange with the air. Calibrated so that at +5 °C a
            //    deep pile melts away in a few minutes (sped up for a desktop).
            let ha = 0.012 * scale * (1.0 + wind / 900.0);
            let mut uneven = false;
            for i in 0..n {
                let snow_or_ice = s.hf.h[i] > 0.0 || s.ice.h[i] > 0.0;
                let phase = (t_env > 0.0 && snow_or_ice) || (t_env < 0.0 && s.water.h[i] > 0.0);
                let gap = t_env - s.temp[i];
                if gap.abs() < 0.02 && !phase {
                    continue;
                }
                if gap.abs() > 1.0 {
                    uneven = true;
                }
                // Water on and in the snow conducts heat in faster.
                let k = ha * (1.0 + s.water.h[i] / (4.0 * scale));
                let e = if phase {
                    k * gap * dt
                } else {
                    let c = s.heat_capacity(i);
                    c * gap * (1.0 - (-k * dt / c).exp())
                };
                let boiled = s.add_heat(i, e);
                let mut vapour = boiled;
                // Hot water evaporates and cools as it does.
                if s.temp[i] > 25.0 && s.water.h[i] > 0.0 {
                    let ev = (0.0005 * scale * (s.temp[i] - 25.0).powf(1.4) * dt).min(s.water.h[i]);
                    s.water.h[i] -= ev;
                    let c = s.heat_capacity(i);
                    s.temp[i] = (s.temp[i] - ev * VAPOUR / c).max(20.0);
                    vapour += ev;
                }
                // Gentle evaporation in mild air.
                if t_air > 0.0 && melting && s.water.h[i] > 0.0 {
                    s.water.h[i] = (s.water.h[i] - (0.004 + 0.0012 * t_air) * scale * dt).max(0.0);
                }
                if vapour > 0.0 && hash_rand(i as u32, s.id, time) < (vapour / (0.015 * scale)).min(0.6) {
                    let x = s.rect.x + (i as f32 + 0.5) * CELL;
                    let y = s.rect.y - s.hf.h[i] - s.ice.h[i] - s.free_water(i);
                    steam.push((v2(x, y), scale));
                }
            }

            // 2. Heat spreads to neighbouring columns (the heat gun's warm
            //    spot widens and lingers for a moment).
            if uneven {
                let kc = (5.0 * dt).min(0.25);
                for i in 1..n {
                    let gap = s.temp[i - 1] - s.temp[i];
                    if gap.abs() < 0.05 {
                        continue;
                    }
                    let q = kc * gap * s.heat_capacity(i - 1).min(s.heat_capacity(i)) * 0.5;
                    s.add_heat(i - 1, -q);
                    s.add_heat(i, q);
                }
            }

            // 3. Snow settles and densifies: slowly when cold, quickly when
            //    deep, near 0 °C or wet (fresh powder sinks to a fraction).
            for i in 0..n {
                let h = s.hf.h[i];
                if h <= 0.05 {
                    continue;
                }
                let st = s.snow_state(i);
                let d = s.hf.d[i];
                let dmax = 0.3 + 0.1 * (h / (60.0 * scale)).min(1.0) + 0.25 * st.wet;
                if d < dmax {
                    let k = 0.004 * (0.08 * s.temp[i].min(0.0)).exp() * (1.0 + h / (40.0 * scale)) + 0.05 * st.wet;
                    s.hf.densify(i, d + (dmax - d) * (k * dt).min(1.0));
                }
            }

            // 4. Water flows with momentum and pours over open ends.
            let (spill_l, spill_r) = water_flow(s, dt);
            if spill_l > 0.05 * scale {
                drips.push((s.rect.x - 1.0, s.rect.y, spill_l, scale, 0, s.rect.y));
            }
            if spill_r > 0.05 * scale {
                drips.push((s.x1() + 1.0, s.rect.y, spill_r, scale, 0, s.rect.y));
            }

            // 5. Icicles melt in warm air and drip from their tips.
            if t_air > 0.0 && melting {
                for i in 0..n {
                    let il = s.icicles[i];
                    if il > 0.0 {
                        let m = il.min(0.08 * t_air * scale * dt);
                        s.icicles[i] -= m;
                        s.icicle_drip[i] += m * 0.6 * scale;
                        if s.icicle_drip[i] > 1.2 * scale * scale {
                            icicle_drops.push((s.rect.x + (i as f32 + 0.5) * CELL, s.rect.y + s.icicles[i] + 1.0, s.icicle_drip[i], scale));
                            s.icicle_drip[i] = 0.0;
                        }
                    }
                }
            }

            // 6. Water running over a window's front edge: drips down the
            //    glass, or freezes into icicles below 0 °C.
            if is_window {
                for i in 0..n {
                    let free = s.free_water(i);
                    let thr = 0.35 * scale;
                    if free <= thr {
                        continue;
                    }
                    let x = s.rect.x + (i as f32 + 0.5) * CELL;
                    if t_air < 0.0 {
                        let f = (free - thr) * (0.6 * dt).min(1.0);
                        s.water.h[i] -= f;
                        s.icicles[i] = (s.icicles[i] + f * 2.2).min(60.0 * scale);
                    } else {
                        let p = ((free - thr) / (2.0 * scale)).min(1.0) * 3.0 * dt;
                        if hash_rand(i as u32, s.id, time) < p {
                            let a = (free - thr * 0.5) * CELL;
                            s.water.h[i] -= a / CELL;
                            drips.push((x, s.rect.y + 1.0, a, scale, s.id, s.rect.bottom()));
                        }
                    }
                }
            }
        }
        for (x, y, area, scale, src, bottom) in drips {
            self.spawn_drop(v2(x, y), area, scale, src, bottom);
        }
        for (x, y, area, scale) in icicle_drops {
            self.spawn_drop(v2(x, y), area, scale, 0, y);
        }
        for (p, scale) in steam {
            self.spawn_steam(p, scale);
        }
        if t_air > 0.0 && melting {
            self.melt_bodies(t_air, dt);
        }
    }

    /// A wisp of steam rising from hot water.
    pub(crate) fn spawn_steam(&mut self, at: Vec2, scale: f32) {
        if self.debris.len() > 2500 {
            return;
        }
        self.debris.push(Debris {
            pos: at + v2(self.rng.range(-3.0, 3.0), -2.0) * scale,
            vel: v2(self.rng.range(-15.0, 15.0), -self.rng.range(35.0, 80.0)) * scale,
            area: 0.0,
            r: self.rng.range(3.0, 6.5) * scale,
            kind: DebrisKind::Puff,
            life: 1.1,
            max_life: 1.1,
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

    /// A water drop. With `src != 0` it first trickles down that window's
    /// glass until `run_until`, then falls freely.
    pub fn spawn_drop(&mut self, at: Vec2, area: f32, scale: f32, src: u64, run_until: f32) {
        if self.debris.len() > 2600 || area <= 0.0 {
            return;
        }
        let r = ((area / std::f32::consts::PI).sqrt()).clamp(1.0 * scale, 3.2 * scale);
        let running = src != 0 && run_until > at.y + 4.0;
        self.debris.push(Debris {
            pos: at,
            vel: if running { v2(0.0, self.rng.range(18.0, 40.0) * scale) } else { v2(0.0, 30.0) },
            area,
            r,
            kind: DebrisKind::Drop,
            life: if running { run_until } else { 0.0 },
            max_life: 0.0,
            rot: 0.0,
            spin: self.rng.range(0.0, std::f32::consts::TAU),
            src,
            ignore_t: if running { 1e9 } else { 0.05 },
            no_land: false,
            into_depth: false,
            seed: self.rng.next_u32(),
            dens: 0.0,
        });
    }

    /// Snowballs and snowmen shrink in the warmth; accessories fall off.
    fn melt_bodies(&mut self, t: f32, dt: f32) {
        let mut remove: Vec<u32> = Vec::new();
        let mut drops: Vec<(Vec2, f32, f32)> = Vec::new();
        let mut falling: Vec<(DecorKind, Vec2, Color)> = Vec::new();
        for b in self.bodies.iter_mut() {
            let dr = 0.045 * t * b.scale * dt;
            let (circ, ncirc) = b.circles();
            let head = circ[ncirc.max(1) - 1];
            match &mut b.kind {
                BodyKind::Snowball => {
                    let old = b.r;
                    b.r -= dr;
                    b.pos.y += dr;
                    let melted = std::f32::consts::PI * (old * old - b.r.max(0.0).powi(2)) * SNOW_TO_WATER;
                    drops.push((v2(b.pos.x, b.pos.y + b.r), melted, b.scale));
                    if b.r < 2.0 * b.scale {
                        remove.push(b.id);
                    }
                }
                BodyKind::Snowman(sm) => {
                    let n = sm.parts.len();
                    let mut melted = 0.0;
                    for (k, r) in sm.parts.iter_mut().enumerate() {
                        // The sunny top melts a little faster.
                        let f = 0.8 + 0.25 * k as f32 / n.max(1) as f32;
                        let old = *r;
                        *r -= dr * f;
                        melted += std::f32::consts::PI * (old * old - r.max(0.0).powi(2)) * SNOW_TO_WATER;
                    }
                    let base_drop = dr * 0.8;
                    b.pos.y += base_drop;
                    drops.push((v2(b.pos.x, b.pos.y + b.r), melted, b.scale));
                    // Head gone: everything on it falls.
                    if sm.parts.last().map(|r| *r < 3.0 * b.scale).unwrap_or(false) {
                        let d = &mut sm.design;
                        if d.hat != crate::snowman::Hat::None {
                            falling.push((DecorKind::Hat(d.hat), head.0 - v2(0.0, head.1), d.hat_color));
                            d.hat = crate::snowman::Hat::None;
                        }
                        if d.nose == crate::snowman::Nose::Carrot {
                            falling.push((DecorKind::Carrot, head.0, Color::hex(0xf07b1d)));
                            d.nose = crate::snowman::Nose::None;
                        }
                        if d.scarf {
                            falling.push((DecorKind::Scarf, head.0 + v2(0.0, head.1), d.scarf_color));
                            d.scarf = false;
                        }
                        if d.glasses != crate::snowman::Glasses::None {
                            falling.push((DecorKind::Glasses(d.glasses), head.0, Color::hex(0x1b1e2b)));
                            d.glasses = crate::snowman::Glasses::None;
                        }
                        sm.parts.pop();
                    }
                    if sm.parts.is_empty() || sm.parts[0] < 3.0 * b.scale {
                        remove.push(b.id);
                    } else {
                        b.r = sm.parts[0];
                    }
                }
                BodyKind::Decor(_) => {}
            }
        }
        for (p, area, scale) in drops {
            if area <= 0.0 {
                continue;
            }
            // Melt water runs into the surface below.
            if let Some((si, _)) = crate::particles::find_landing(&self.surfaces, p.x, p.y - 4.0, p.y + 30.0, None) {
                let s = &mut self.surfaces[si];
                let lx = p.x - s.rect.x;
                s.water.deposit(lx, area, 10.0 * scale, WATER_CAP * scale);
            } else if self.rng.chance(0.3) {
                self.spawn_drop(p, area, scale, 0, p.y);
            }
        }
        for (kind, p, color) in falling {
            let id = self.spawn_decor(kind, p, color);
            if let Some(b) = self.bodies.iter_mut().find(|b| b.id == id) {
                b.vel = v2(0.0, -60.0);
            }
            self.events.push(Event::Accessory { x: p.x });
        }
        if !remove.is_empty() {
            self.bodies.retain(|b| !remove.contains(&b.id));
            if let Some(g) = self.grab {
                if remove.contains(&g.body) {
                    self.grab = None;
                }
            }
        }
    }

    /// Water/ice arriving on a surface (from rain, drops or tools).
    pub(crate) fn wet_surface(&mut self, si: usize, x: f32, area: f32, radius: f32) {
        let t = self.temperature();
        let s = &mut self.surfaces[si];
        let lx = x - s.rect.x;
        if t < 0.0 {
            // Freezing rain: glaze ice.
            s.ice.deposit(lx, area * 1.09, radius, 30.0 * s.scale);
        } else {
            // A tight deposit: the bump spreads out as ripples.
            s.water.deposit(lx, area, radius, WATER_CAP * s.scale);
            // Rain carries heat into the snow (rain-on-snow melt).
            if let Some(i) = s.hf.cell_of(lx) {
                s.ensure_thermal(t.min(0.0));
                let e = area / CELL * (0.05 + KAPPA * t);
                s.add_heat(i, e);
            }
        }
        s.quiet = 0.0;
    }
}

/// Shallow-water flow of the drainable water on one surface. Returns the
/// water area that poured over the (left, right) open ends.
fn water_flow(s: &mut Surface, dt: f32) -> (f32, f32) {
    let n = s.hf.len();
    let scale = s.scale;
    // Sloshing: when the window changes speed its water keeps going.
    let dv = s.vel.x - s.prev_vx;
    s.prev_vx = s.vel.x;
    if !s.water.h.iter().any(|w| *w > 0.02) {
        s.qx.iter_mut().for_each(|q| *q = 0.0);
        return (0.0, 0.0);
    }
    let g = GRAVITY * 0.6;
    if dv.abs() > 1.0 {
        let dv = dv.clamp(-4000.0, 4000.0);
        for k in 1..n {
            let depth = 0.5 * (s.mobile_water(k - 1) + s.mobile_water(k));
            s.qx[k] -= dv * depth * 0.9;
        }
    }
    let steps = ((dt / 0.008).ceil() as usize).clamp(1, 8);
    let h = dt / steps as f32;
    let mut spill = (0.0, 0.0);
    for _ in 0..steps {
        for k in 1..n {
            let (a, b) = (k - 1, k);
            let depth = 0.5 * (s.mobile_water(a) + s.mobile_water(b));
            if depth < 1e-3 {
                s.qx[k] = 0.0;
                continue;
            }
            let ea = s.ice.h[a] + s.water_level(a);
            let eb = s.ice.h[b] + s.water_level(b);
            // Thin films are viscous; water seeping through snow is slow.
            let snowy = ((s.hf.h[a] + s.hf.h[b]) / (4.0 * scale)).min(1.0);
            let mu = 0.9 + 6.0 * scale * scale / (depth * depth + 0.5 * scale * scale) + 45.0 * snowy;
            let q = s.qx[k] - h * g * depth * (eb - ea) / CELL;
            s.qx[k] = q / (1.0 + h * mu);
        }
        s.qx[0] = 0.0;
        s.qx[n] = 0.0;
        // Never move more water out of a cell than it has.
        for i in 0..n {
            let out = s.qx[i + 1].max(0.0) + (-s.qx[i]).max(0.0);
            if out <= 0.0 {
                continue;
            }
            let avail = s.mobile_water(i) * CELL;
            if out * h > avail {
                let f = avail / (out * h);
                if s.qx[i + 1] > 0.0 {
                    s.qx[i + 1] *= f;
                }
                if s.qx[i] < 0.0 {
                    s.qx[i] *= f;
                }
            }
        }
        for i in 0..n {
            s.water.h[i] = (s.water.h[i] + h * (s.qx[i] - s.qx[i + 1]) / CELL).max(0.0);
        }
        // Open ends: standing water pours over the edge.
        let lip = 0.25 * scale;
        let pour = 1.0 - (-10.0 * h).exp();
        if !s.walls.0 {
            let f = s.free_water(0) - lip;
            if f > 0.0 {
                s.water.h[0] -= f * pour;
                spill.0 += f * pour * CELL;
            }
        }
        if !s.walls.1 {
            let f = s.free_water(n - 1) - lip;
            if f > 0.0 {
                s.water.h[n - 1] -= f * pour;
                spill.1 += f * pour * CELL;
            }
        }
    }
    let cap = WATER_CAP * scale;
    for w in s.water.h.iter_mut() {
        *w = w.min(cap);
    }
    spill
}

#[inline]
fn hash_rand(i: u32, id: u64, t: f64) -> f32 {
    crate::math::hash_f(i.wrapping_mul(2654435761) ^ (id as u32) ^ ((t * 997.0) as u32).wrapping_mul(40503))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Rect;

    fn ledge(width: f32) -> Surface {
        let mut s = Surface::new(1, SurfaceKind::Window, Rect::new(0.0, 500.0, width, 300.0), 1.0);
        s.walls = (true, true);
        s.ensure_thermal(-5.0);
        s
    }

    fn water(s: &Surface) -> f32 {
        s.water.h.iter().sum::<f32>()
    }

    #[test]
    fn precipitation_by_temperature() {
        assert_eq!(precip_for(-10.0), Precip::Snow);
        assert_eq!(precip_for(1.5), Precip::Sleet);
        assert_eq!(precip_for(6.0), Precip::Rain);
        assert!(stickiness(-1.0) > stickiness(-15.0));
        assert!(flake_size_factor(-1.0) > flake_size_factor(-20.0));
        assert!(fresh_density(-20.0, 0.0) < fresh_density(-2.0, 0.0));
        assert!(fresh_density(0.5, 0.0) > 0.25);
    }

    #[test]
    fn snow_kinds() {
        let powder = snow_state(20.0, 0.07, 0.0, -12.0);
        assert!(powder.powder > 0.9 && powder.wet < 0.05);
        let wet = snow_state(20.0, 0.35, 1.5, 0.0);
        assert!(wet.wet > 0.9 && wet.slush < 0.1 && wet.cohesion > 0.8);
        let slush = snow_state(20.0, 0.5, 10.0, 0.0);
        assert!(slush.slush > 0.9 && slush.cohesion < 0.1);
    }

    #[test]
    fn cold_snow_warms_before_it_melts_and_mass_is_conserved() {
        let mut s = ledge(40.0);
        s.hf.h.iter_mut().for_each(|h| *h = 10.0);
        s.hf.d.iter_mut().for_each(|d| *d = 0.2);
        s.temp.iter_mut().for_each(|t| *t = -10.0);
        let mass0 = s.hf.h[3] * s.hf.d[3];
        // A little heat only warms the snow.
        s.add_heat(3, KAPPA * 0.5);
        assert_eq!(s.hf.h[3], 10.0);
        assert!(s.temp[3] > -10.0 && s.temp[3] < 0.0);
        // A lot of heat melts it: snow mass turns into the same mass of water.
        s.add_heat(3, 1.0);
        assert_eq!(s.temp[3], 0.0);
        let mass1 = s.hf.h[3] * s.hf.d[3] + s.water.h[3];
        assert!((mass1 - mass0).abs() < 1e-3, "{mass0} -> {mass1}");
        // Part of the heat went into warming the cold snow first.
        assert!(s.water.h[3] > 0.75 && s.water.h[3] < 1.0, "{}", s.water.h[3]);
    }

    #[test]
    fn freezing_turns_standing_water_into_ice() {
        let mut s = ledge(40.0);
        s.water.h.iter_mut().for_each(|w| *w = 2.0);
        s.temp.iter_mut().for_each(|t| *t = 0.0);
        s.add_heat(2, -1.5);
        assert!((s.water.h[2] - 0.5).abs() < 1e-3);
        assert!((s.ice.h[2] - 1.5 / ICE_DENSITY).abs() < 1e-3);
    }

    #[test]
    fn hot_water_boils_away() {
        let mut s = ledge(40.0);
        s.water.h[1] = 2.0;
        s.temp[1] = 20.0;
        let boiled = s.add_heat(1, 50.0);
        assert!(boiled > 0.0 && s.temp[1] == 100.0);
        assert!(s.water.h[1] < 2.0);
    }

    #[test]
    fn water_levels_out_and_is_conserved() {
        let mut s = ledge(200.0);
        for i in 0..10 {
            s.water.h[i] = 8.0;
        }
        let w0 = water(&s);
        for _ in 0..3600 {
            water_flow(&mut s, 1.0 / 60.0);
        }
        assert!((water(&s) - w0).abs() < w0 * 1e-3, "{} vs {w0}", water(&s));
        let (lo, hi) = s.water.h.iter().fold((f32::MAX, 0.0f32), |(a, b), w| (a.min(*w), b.max(*w)));
        assert!(hi - lo < 0.8, "not level: {lo}..{hi}");
    }

    #[test]
    fn dragging_a_window_sloshes_its_water() {
        let mut s = ledge(200.0);
        s.water.h.iter_mut().for_each(|w| *w = 4.0);
        // The window jerks to the right: water piles up on the left.
        s.vel.x = 900.0;
        for _ in 0..9 {
            water_flow(&mut s, 1.0 / 60.0);
        }
        let n = s.water.h.len();
        assert!(s.water.h[0] > s.water.h[n - 1] + 0.5, "{} vs {}", s.water.h[0], s.water.h[n - 1]);
    }

    #[test]
    fn water_pours_off_open_ledges() {
        let mut s = ledge(80.0);
        s.walls = (false, false);
        s.water.h.iter_mut().for_each(|w| *w = 3.0);
        let mut spilled = 0.0;
        for _ in 0..240 {
            let (l, r) = water_flow(&mut s, 1.0 / 60.0);
            spilled += l + r;
        }
        assert!(spilled > 0.0);
        assert!(water(&s) * CELL + spilled > 3.0 * 80.0 - 1.0);
    }

    #[test]
    fn puddle_soaks_into_a_snow_bank() {
        let mut s = ledge(120.0);
        for i in 15..30 {
            s.hf.h[i] = 20.0;
            s.hf.d[i] = 0.3;
        }
        for i in 0..10 {
            s.water.h[i] = 6.0;
        }
        for _ in 0..1200 {
            water_flow(&mut s, 1.0 / 60.0);
        }
        let in_snow: f32 = s.water.h[15..30].iter().sum();
        assert!(in_snow > 1.0, "water did not seep into the snow: {in_snow}");
    }
}
