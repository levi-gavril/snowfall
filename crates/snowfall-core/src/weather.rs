//! Weather presets, parameters and smooth transitions between them.

use crate::math::{fbm1, lerp, noise1, smoothstep};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WeatherPreset {
    Gentle,
    CozyEvening,
    Heavy,
    Blizzard,
    MagicalChristmas,
    Snowstorm,
    PeacefulNight,
    FrozenMorning,
    Relax,
    Custom,
}

impl WeatherPreset {
    pub const ALL: [WeatherPreset; 10] = [
        WeatherPreset::Gentle,
        WeatherPreset::CozyEvening,
        WeatherPreset::Heavy,
        WeatherPreset::Blizzard,
        WeatherPreset::MagicalChristmas,
        WeatherPreset::Snowstorm,
        WeatherPreset::PeacefulNight,
        WeatherPreset::FrozenMorning,
        WeatherPreset::Relax,
        WeatherPreset::Custom,
    ];

    pub fn name(self) -> &'static str {
        match self {
            WeatherPreset::Gentle => "Gentle snowfall",
            WeatherPreset::CozyEvening => "Cozy winter evening",
            WeatherPreset::Heavy => "Heavy snowfall",
            WeatherPreset::Blizzard => "Blizzard",
            WeatherPreset::MagicalChristmas => "Magical Christmas",
            WeatherPreset::Snowstorm => "Snowstorm",
            WeatherPreset::PeacefulNight => "Peaceful night",
            WeatherPreset::FrozenMorning => "Frozen morning",
            WeatherPreset::Relax => "Relax",
            WeatherPreset::Custom => "Custom weather",
        }
    }

    pub fn blurb(self) -> &'static str {
        match self {
            WeatherPreset::Gentle => "Soft flakes drifting down",
            WeatherPreset::CozyEvening => "Warm glow, lazy fluffy flakes",
            WeatherPreset::Heavy => "Big flakes, fast accumulation",
            WeatherPreset::Blizzard => "Howling wind and whiteout gusts",
            WeatherPreset::MagicalChristmas => "Sparkling flakes and twinkles",
            WeatherPreset::Snowstorm => "Dense snow with shifting wind",
            WeatherPreset::PeacefulNight => "Sparse, slow, glistening flakes",
            WeatherPreset::FrozenMorning => "Frost on the edges, icicles",
            WeatherPreset::Relax => "Slow, soft flakes and a calm glow to unwind",
            WeatherPreset::Custom => "Your own recipe",
        }
    }

    pub fn params(self, custom: &WeatherParams) -> WeatherParams {
        let base = WeatherParams::default();
        match self {
            WeatherPreset::Gentle => base,
            WeatherPreset::CozyEvening => {
                WeatherParams { intensity: 0.8, flake_size: 1.25, wind_speed: 0.08, turbulence: 0.25, gravity: 0.8, accumulation: 1.0, warm_glow: 0.6, temperature: -3.0, ..base }
            }
            WeatherPreset::Heavy => WeatherParams { intensity: 2.5, flake_size: 1.35, wind_speed: 0.15, turbulence: 0.35, accumulation: 2.5, max_depth: 130.0, temperature: -1.5, ..base },
            WeatherPreset::Blizzard => WeatherParams {
                intensity: 3.4,
                flake_size: 0.8,
                wind_dir: 1.0,
                wind_speed: 0.85,
                gustiness: 0.9,
                turbulence: 0.8,
                gravity: 1.3,
                accumulation: 2.8,
                max_depth: 140.0,
                density: 1.4,
                haze: 0.55,
                temperature: -14.0,
                ..base
            },
            WeatherPreset::MagicalChristmas => {
                WeatherParams { intensity: 1.1, flake_size: 1.15, wind_speed: 0.06, turbulence: 0.3, gravity: 0.85, sparkle: 1.0, warm_glow: 0.25, temperature: -5.0, ..base }
            }
            WeatherPreset::Snowstorm => WeatherParams {
                intensity: 2.9,
                flake_size: 1.0,
                wind_dir: -1.0,
                wind_speed: 0.55,
                gustiness: 0.7,
                turbulence: 0.65,
                gravity: 1.15,
                accumulation: 2.4,
                max_depth: 120.0,
                density: 1.25,
                haze: 0.2,
                temperature: -9.0,
                ..base
            },
            WeatherPreset::PeacefulNight => {
                WeatherParams { intensity: 0.45, flake_size: 1.1, wind_speed: 0.04, turbulence: 0.15, gravity: 0.7, accumulation: 0.6, sparkle: 0.35, night: 0.6, temperature: -6.0, ..base }
            }
            WeatherPreset::FrozenMorning => WeatherParams {
                intensity: 0.35,
                flake_size: 0.85,
                wind_speed: 0.05,
                turbulence: 0.2,
                gravity: 0.75,
                accumulation: 0.5,
                melt_rate: 0.0,
                frost: 0.85,
                icicles: 1.0,
                sparkle: 0.2,
                temperature: -16.0,
                ..base
            },
            WeatherPreset::Relax => WeatherParams {
                intensity: 0.55,
                flake_size: 1.25,
                wind_speed: 0.02,
                gustiness: 0.05,
                turbulence: 0.12,
                gravity: 0.5,
                accumulation: 0.75,
                warm_glow: 0.45,
                night: 0.35,
                sparkle: 0.25,
                temperature: -2.0,
                ..base
            },
            WeatherPreset::Custom => *custom,
        }
    }
}

/// All tunable weather inputs. Multipliers are relative to "Gentle".
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherParams {
    /// How much snow falls (spawn rate multiplier), 0..4.
    pub intensity: f32,
    /// Flake size multiplier, 0.5..2.
    pub flake_size: f32,
    /// Prevailing wind direction: -1 (towards left) .. 1 (towards right).
    pub wind_dir: f32,
    /// Wind strength 0..1.
    pub wind_speed: f32,
    /// Gust amplitude 0..1.
    pub gustiness: f32,
    /// Small-scale turbulence 0..1.
    pub turbulence: f32,
    /// Gravity multiplier 0.4..2.
    pub gravity: f32,
    /// Accumulation speed multiplier 0..4.
    pub accumulation: f32,
    /// Maximum resting snow depth on the ground in DIPs (windows get ~90%).
    pub max_depth: f32,
    /// Melting rate 0..1 (0 = never melts).
    pub melt_rate: f32,
    /// Particle count multiplier 0.25..2.
    pub density: f32,
    /// How strongly snow reacts to the cursor and objects, 0..2.
    pub interaction: f32,
    /// Magical sparkle amount 0..1.
    pub sparkle: f32,
    /// Frost vignette 0..1.
    pub frost: f32,
    /// Blizzard whiteout haze 0..1.
    pub haze: f32,
    /// Warm evening glow at the screen bottom 0..1.
    pub warm_glow: f32,
    /// Night-time blue mood 0..1.
    pub night: f32,
    /// Icicle amount under snowy window edges 0..1.
    pub icicles: f32,
    /// Air temperature in °C (before the user's thermostat offset).
    pub temperature: f32,
}

impl Default for WeatherParams {
    fn default() -> Self {
        Self {
            intensity: 1.0,
            flake_size: 1.0,
            wind_dir: 1.0,
            wind_speed: 0.1,
            gustiness: 0.3,
            turbulence: 0.3,
            gravity: 1.0,
            accumulation: 1.0,
            max_depth: 72.0,
            melt_rate: 0.05,
            density: 1.0,
            interaction: 1.0,
            sparkle: 0.0,
            frost: 0.0,
            haze: 0.0,
            warm_glow: 0.0,
            night: 0.0,
            icicles: 0.0,
            temperature: -4.0,
        }
    }
}

impl WeatherParams {
    pub fn lerp(&self, o: &WeatherParams, t: f32) -> WeatherParams {
        WeatherParams {
            intensity: lerp(self.intensity, o.intensity, t),
            flake_size: lerp(self.flake_size, o.flake_size, t),
            wind_dir: lerp(self.wind_dir, o.wind_dir, t),
            wind_speed: lerp(self.wind_speed, o.wind_speed, t),
            gustiness: lerp(self.gustiness, o.gustiness, t),
            turbulence: lerp(self.turbulence, o.turbulence, t),
            gravity: lerp(self.gravity, o.gravity, t),
            accumulation: lerp(self.accumulation, o.accumulation, t),
            max_depth: lerp(self.max_depth, o.max_depth, t),
            melt_rate: lerp(self.melt_rate, o.melt_rate, t),
            density: lerp(self.density, o.density, t),
            interaction: lerp(self.interaction, o.interaction, t),
            sparkle: lerp(self.sparkle, o.sparkle, t),
            frost: lerp(self.frost, o.frost, t),
            haze: lerp(self.haze, o.haze, t),
            warm_glow: lerp(self.warm_glow, o.warm_glow, t),
            night: lerp(self.night, o.night, t),
            icicles: lerp(self.icicles, o.icicles, t),
            temperature: lerp(self.temperature, o.temperature, t),
        }
    }

    /// Clamp every value into its supported range (defensive against
    /// hand-edited configuration files).
    pub fn sanitized(mut self) -> Self {
        let fix = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        let d = WeatherParams::default();
        self.intensity = fix(self.intensity, 0.0, 4.0, d.intensity);
        self.flake_size = fix(self.flake_size, 0.4, 2.5, d.flake_size);
        self.wind_dir = fix(self.wind_dir, -1.0, 1.0, d.wind_dir);
        self.wind_speed = fix(self.wind_speed, 0.0, 1.0, d.wind_speed);
        self.gustiness = fix(self.gustiness, 0.0, 1.0, d.gustiness);
        self.turbulence = fix(self.turbulence, 0.0, 1.0, d.turbulence);
        self.gravity = fix(self.gravity, 0.3, 2.5, d.gravity);
        self.accumulation = fix(self.accumulation, 0.0, 5.0, d.accumulation);
        self.max_depth = fix(self.max_depth, 4.0, 400.0, d.max_depth);
        self.melt_rate = fix(self.melt_rate, 0.0, 1.0, d.melt_rate);
        self.density = fix(self.density, 0.1, 2.5, d.density);
        self.interaction = fix(self.interaction, 0.0, 2.0, d.interaction);
        self.sparkle = fix(self.sparkle, 0.0, 1.0, 0.0);
        self.frost = fix(self.frost, 0.0, 1.0, 0.0);
        self.haze = fix(self.haze, 0.0, 1.0, 0.0);
        self.warm_glow = fix(self.warm_glow, 0.0, 1.0, 0.0);
        self.night = fix(self.night, 0.0, 1.0, 0.0);
        self.icicles = fix(self.icicles, 0.0, 1.0, 0.0);
        self.temperature = fix(self.temperature, -30.0, 25.0, -4.0);
        self
    }
}

/// Maximum wind speed in DIPs per second at `wind_speed == 1`.
pub const MAX_WIND: f32 = 520.0;

/// Live weather: interpolates parameters and produces wind over time.
#[derive(Clone, Debug)]
pub struct WeatherState {
    pub current: WeatherParams,
    from: WeatherParams,
    target: WeatherParams,
    t: f32,
    duration: f32,
    pub time: f32,
    /// Current horizontal wind in DIPs/s (includes gusts).
    pub wind: f32,
    /// 0..1 how gusty right now (for audio / haze).
    pub gust: f32,
}

impl WeatherState {
    pub fn new(p: WeatherParams) -> Self {
        Self { current: p, from: p, target: p, t: 1.0, duration: 0.0, time: 0.0, wind: 0.0, gust: 0.0 }
    }

    /// Begin a smooth transition to new parameters.
    pub fn transition_to(&mut self, p: WeatherParams, seconds: f32) {
        if p == self.target {
            return;
        }
        self.from = self.current;
        self.target = p;
        self.t = 0.0;
        self.duration = seconds.max(0.0);
        if self.duration == 0.0 {
            self.t = 1.0;
            self.current = p;
        }
    }

    /// Jump immediately (used for live slider edits).
    pub fn set_immediate(&mut self, p: WeatherParams) {
        self.from = p;
        self.target = p;
        self.current = p;
        self.t = 1.0;
    }

    pub fn target(&self) -> &WeatherParams {
        &self.target
    }

    pub fn in_transition(&self) -> bool {
        self.t < 1.0
    }

    pub fn update(&mut self, dt: f32) {
        self.time += dt;
        if self.t < 1.0 {
            self.t = (self.t + dt / self.duration.max(0.001)).min(1.0);
            let k = smoothstep(0.0, 1.0, self.t);
            self.current = self.from.lerp(&self.target, k);
        }
        let p = &self.current;
        let base = p.wind_dir * p.wind_speed * MAX_WIND;
        // Gusts: slow fractal noise, mostly positive along the wind direction.
        let g = (fbm1(self.time * 0.18, 3) * 0.5 + 0.5).powf(1.6);
        self.gust = g * p.gustiness;
        let gust_amp = p.gustiness * (0.35 + p.wind_speed) * MAX_WIND * 0.6;
        let dir = if p.wind_dir.abs() < 0.05 { 1.0 } else { p.wind_dir.signum() };
        // A slow sway so that windless weather still drifts a little.
        let sway = noise1(self.time * 0.05 + 100.0) * 18.0 * (1.0 - p.wind_speed);
        self.wind = base + dir * g * gust_amp + sway;
    }

    /// Small-scale turbulence at a point (DIPs/s), independent per axis.
    pub fn turbulence_at(&self, x: f32, y: f32) -> (f32, f32) {
        let p = &self.current;
        if p.turbulence <= 0.001 {
            return (0.0, 0.0);
        }
        let t = self.time;
        let s = 0.0021;
        let nx = crate::math::noise2(x * s + t * 0.21, y * s - t * 0.13);
        let ny = crate::math::noise2(x * s - 40.0 - t * 0.17, y * s + 12.0 + t * 0.09);
        let amp = p.turbulence * (40.0 + p.wind_speed * 120.0);
        (nx * amp, ny * amp * 0.45)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transitions_are_smooth_and_complete() {
        let mut w = WeatherState::new(WeatherPreset::Gentle.params(&WeatherParams::default()));
        let target = WeatherPreset::Blizzard.params(&WeatherParams::default());
        w.transition_to(target, 2.0);
        let mut last = w.current.intensity;
        for _ in 0..200 {
            w.update(0.016);
            assert!(w.current.intensity >= last - 1e-6);
            last = w.current.intensity;
        }
        assert_eq!(w.current, target);
        assert!(!w.in_transition());
    }

    #[test]
    fn sanitize_rejects_garbage() {
        let p = WeatherParams { intensity: f32::NAN, gravity: 99.0, ..Default::default() }.sanitized();
        assert_eq!(p.intensity, 1.0);
        assert_eq!(p.gravity, 2.5);
    }

    #[test]
    fn blizzard_is_windy() {
        let mut w = WeatherState::new(WeatherPreset::Blizzard.params(&WeatherParams::default()));
        let mut max: f32 = 0.0;
        for _ in 0..600 {
            w.update(0.05);
            max = max.max(w.wind.abs());
        }
        assert!(max > 300.0, "blizzard wind too weak: {max}");
    }
}
