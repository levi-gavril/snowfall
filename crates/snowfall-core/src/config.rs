//! User configuration, persisted as JSON in the per-user app data folder.
//!
//! Every struct uses `#[serde(default)]` so older or partial files load
//! cleanly and new settings get their defaults.

use crate::math::Color;
use crate::snowman::{NamedDesign, SnowmanDesign};
use crate::vehicles::VehicleKind;
use crate::weather::{WeatherParams, WeatherPreset};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const CONFIG_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    /// Snowfall running (false = paused from the tray).
    pub snowing: bool,
    pub weather: WeatherPreset,
    pub custom_weather: WeatherParams,
    /// Seconds for weather transitions.
    pub transition_seconds: f32,
    /// User thermostat: °C added to the weather's temperature
    /// (raise it to melt snow into water, lower it to freeze).
    pub thermostat: f32,
    pub physics: PhysicsConfig,
    pub interaction: InteractionConfig,
    pub snowmen: SnowmenConfig,
    pub vehicles: VehicleConfig,
    pub dock: DockConfig,
    pub performance: PerformanceConfig,
    pub audio: AudioConfig,
    pub general: GeneralConfig,
    pub wallpaper: WallpaperState,
    /// Which bundled wallpaper "Apply" uses (0 = the painted alpine cabin).
    pub wallpaper_choice: usize,
    pub dog: DogConfig,
}

/// Coat of the pet dog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DogCoat {
    Golden,
    Black,
    Husky,
    Dalmatian,
    Corgi,
}

impl DogCoat {
    pub const ALL: [DogCoat; 5] = [DogCoat::Golden, DogCoat::Black, DogCoat::Husky, DogCoat::Dalmatian, DogCoat::Corgi];
    pub fn name(self) -> &'static str {
        match self {
            DogCoat::Golden => "Golden",
            DogCoat::Black => "Black",
            DogCoat::Husky => "Husky",
            DogCoat::Dalmatian => "Dalmatian",
            DogCoat::Corgi => "Corgi",
        }
    }
}

/// The pet dog (off until the user adds it; remembered across restarts).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DogConfig {
    pub enabled: bool,
    pub coat: DogCoat,
    /// Now and then the dog runs off with the idle mouse pointer and
    /// brings it back. Moving the mouse makes it let go at once.
    pub steal_cursor: bool,
}

impl Default for DogConfig {
    fn default() -> Self {
        Self { enabled: false, coat: DogCoat::Golden, steal_cursor: true }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            snowing: true,
            weather: WeatherPreset::Gentle,
            custom_weather: WeatherParams::default(),
            transition_seconds: 6.0,
            thermostat: 0.0,
            physics: PhysicsConfig::default(),
            interaction: InteractionConfig::default(),
            snowmen: SnowmenConfig::default(),
            vehicles: VehicleConfig::default(),
            dock: DockConfig::default(),
            performance: PerformanceConfig::default(),
            audio: AudioConfig::default(),
            general: GeneralConfig::default(),
            wallpaper: WallpaperState::default(),
            wallpaper_choice: 0,
            dog: DogConfig::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PhysicsConfig {
    pub accumulate_on_windows: bool,
    pub accumulate_on_taskbar: bool,
    pub accumulate_on_ground: bool,
    /// Far flakes are drawn behind application windows (depth effect).
    pub background_layer_behind_windows: bool,
    /// How easily snow slides when a window is dragged, 0..1.
    pub slide_sensitivity: f32,
    /// Snow stickiness: higher keeps steeper, fluffier piles, 0..1.
    pub fluffiness: f32,
    /// Whether accumulated snow melts at the weather's melt rate.
    pub melting: bool,
    pub sparkles: bool,
    pub icicles: bool,
    /// Let the snow at the bottom of the screen build up to half the
    /// screen height (plows and planes come to clear it).
    pub deep_snow: bool,
    /// Windows only, experimental: snow also lands on buttons and panels
    /// inside apps. Reads only their positions through the accessibility
    /// interface (never text); can make some apps a little slower.
    pub snow_on_app_controls: bool,
}

impl Default for PhysicsConfig {
    fn default() -> Self {
        Self {
            accumulate_on_windows: true,
            accumulate_on_taskbar: true,
            accumulate_on_ground: true,
            background_layer_behind_windows: true,
            slide_sensitivity: 0.6,
            fluffiness: 0.6,
            melting: true,
            sparkles: true,
            icicles: true,
            deep_snow: true,
            snow_on_app_controls: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// Key name: "A".."Z", "0".."9" or "F1".."F12".
    pub key: String,
}

impl Default for Hotkey {
    fn default() -> Self {
        Self { ctrl: true, alt: true, shift: false, win: false, key: "S".into() }
    }
}

impl Hotkey {
    pub fn label(&self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push_str("Ctrl + ");
        }
        if self.alt {
            s.push_str(if cfg!(target_os = "macos") { "Option + " } else { "Alt + " });
        }
        if self.shift {
            s.push_str("Shift + ");
        }
        if self.win {
            s.push_str(if cfg!(target_os = "macos") { "Cmd + " } else { "Win + " });
        }
        s.push_str(&self.key);
        s
    }
    pub fn plow_default() -> Self {
        Self { ctrl: true, alt: true, shift: false, win: false, key: "P".into() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InteractionConfig {
    /// Cursor pushes snow aside in passive mode, 0..1 (0 = off).
    pub cursor_push: f32,
    /// Falling flakes swirl around the cursor.
    pub flake_wake: bool,
    /// Snow settles on the mouse pointer (and shakes off when you flick it).
    pub cursor_snow: bool,
    /// The pointer physically pushes snowballs, snowmen and decorations.
    pub cursor_pushes_objects: bool,
    pub toggle_hotkey: Hotkey,
    pub plow_hotkey: Hotkey,
    pub throw_strength: f32,
    /// How quickly rolled snowballs grow, 0.2..2.
    pub growth_rate: f32,
    pub show_hints: bool,
    /// Leave interactive mode automatically after this many idle seconds (0 = never).
    pub auto_exit_seconds: f32,
}

impl Default for InteractionConfig {
    fn default() -> Self {
        Self {
            cursor_push: 0.7,
            flake_wake: true,
            cursor_snow: true,
            cursor_pushes_objects: true,
            toggle_hotkey: Hotkey::default(),
            plow_hotkey: Hotkey::plow_default(),
            throw_strength: 1.0,
            growth_rate: 1.0,
            show_hints: true,
            auto_exit_seconds: 90.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnowmenConfig {
    /// Design applied to newly assembled snowmen.
    pub design: SnowmanDesign,
    pub saved: Vec<NamedDesign>,
    pub idle_animations: bool,
    pub max_snowmen: u32,
    /// Give newly assembled snowmen a face and accessories automatically.
    pub auto_decorate: bool,
}

impl Default for SnowmenConfig {
    fn default() -> Self {
        Self { design: SnowmanDesign::default(), saved: vec![NamedDesign { name: "Classic".into(), design: SnowmanDesign::default() }], idle_animations: true, max_snowmen: 12, auto_decorate: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VehicleConfig {
    pub auto_clean: bool,
    /// Ground fill level (0..1 of max depth, averaged) that triggers a plow.
    pub threshold: f32,
    /// Minimum minutes between automatic runs.
    pub min_interval_minutes: f32,
    pub speed: f32,
    pub kind: VehicleKind,
    pub color: Color,
    pub clear_windows: bool,
    pub avoid_snowmen: bool,
    /// Some trucks spread salt that melts the snow it lands on.
    pub salt: bool,
    /// When the snow reaches half the screen, planes fly over and drop
    /// snow-blasters, flame drops and salt.
    pub planes: bool,
}

impl Default for VehicleConfig {
    fn default() -> Self {
        Self {
            auto_clean: true,
            threshold: 0.55,
            min_interval_minutes: 4.0,
            speed: 1.0,
            kind: VehicleKind::Plow,
            color: Color::hex(0xf5b82e),
            clear_windows: true,
            avoid_snowmen: true,
            salt: true,
            planes: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PinnedApp {
    pub name: String,
    /// Executable, shortcut, folder or URI to launch.
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DockConfig {
    pub enabled: bool,
    pub icon_size: f32,
    pub magnification: f32,
    pub auto_hide: bool,
    pub snow_on_dock: bool,
    pub show_running: bool,
    /// `None` until first enabled; then filled with sensible defaults by the platform.
    pub pinned: Option<Vec<PinnedApp>>,
}

impl Default for DockConfig {
    fn default() -> Self {
        Self { enabled: false, icon_size: 52.0, magnification: 1.6, auto_hide: false, snow_on_dock: true, show_running: true, pinned: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BatteryMode {
    /// Reduce effects when on battery saver / low power mode.
    Auto,
    /// Always run in reduced battery-friendly mode.
    Always,
    Never,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerformanceConfig {
    /// 30, 60 or 120.
    pub fps: u32,
    pub adaptive_quality: bool,
    pub battery_mode: BatteryMode,
    pub pause_on_fullscreen: bool,
    pub reduce_under_load: bool,
    /// Hard cap on falling flakes across all monitors.
    pub max_particles: u32,
    pub show_fps: bool,
}

impl Default for PerformanceConfig {
    fn default() -> Self {
        Self { fps: 60, adaptive_quality: true, battery_mode: BatteryMode::Auto, pause_on_fullscreen: true, reduce_under_load: true, max_particles: 9000, show_fps: false }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    /// Master switch. Off by default.
    pub enabled: bool,
    pub master: f32,
    pub wind: f32,
    pub crunch: f32,
    pub rolling: f32,
    pub snowman: f32,
    pub engine: f32,
    /// The pet dog: barks, paws, digging, shaking and the whistle.
    pub dog: f32,
    /// Heat and freeze tools, and melt-water drips.
    pub tools: f32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self { enabled: false, master: 0.6, wind: 0.5, crunch: 0.7, rolling: 0.6, snowman: 0.7, engine: 0.5, dog: 0.7, tools: 0.6 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    /// Mirrors the OS startup registration (the OS state is authoritative).
    pub start_with_system: bool,
    pub theme: Theme,
    pub quit_animation: bool,
    pub first_run_done: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self { start_with_system: false, theme: Theme::System, quit_animation: true, first_run_done: false }
    }
}

/// What Snowfall needs to put the user's wallpaper back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpaperState {
    pub applied: bool,
    /// Per monitor (platform monitor id, original image path).
    pub backup: Vec<(String, String)>,
    /// Platform-specific extra data (e.g. fit mode, background colour).
    pub extra: String,
}

impl Config {
    /// Load from disk. On a missing file returns defaults; on a corrupt
    /// file the bad file is kept as `.corrupt` and defaults are returned.
    pub fn load(path: &Path) -> Config {
        match std::fs::read_to_string(path) {
            Ok(s) => match serde_json::from_str::<Config>(&s) {
                Ok(mut c) => {
                    c.sanitize();
                    c
                }
                Err(_) => {
                    let _ = std::fs::rename(path, path.with_extension("corrupt"));
                    Config::default()
                }
            },
            Err(_) => Config::default(),
        }
    }

    /// Atomic save (write temp file then rename).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        let data = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(&tmp, data)?;
        std::fs::rename(&tmp, path)
    }

    pub fn sanitize(&mut self) {
        self.custom_weather = self.custom_weather.sanitized();
        self.transition_seconds = self.transition_seconds.clamp(0.0, 60.0);
        self.thermostat = if self.thermostat.is_finite() { self.thermostat.clamp(-25.0, 25.0) } else { 0.0 };
        self.performance.fps = match self.performance.fps {
            0..=44 => 30,
            45..=89 => 60,
            _ => 120,
        };
        self.performance.max_particles = self.performance.max_particles.clamp(200, 20_000);
        let c01 = |v: &mut f32| *v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.5 };
        c01(&mut self.physics.slide_sensitivity);
        c01(&mut self.physics.fluffiness);
        c01(&mut self.interaction.cursor_push);
        c01(&mut self.vehicles.threshold);
        c01(&mut self.audio.master);
        c01(&mut self.audio.wind);
        c01(&mut self.audio.crunch);
        c01(&mut self.audio.rolling);
        c01(&mut self.audio.snowman);
        c01(&mut self.audio.engine);
        self.interaction.throw_strength = self.interaction.throw_strength.clamp(0.2, 3.0);
        self.interaction.growth_rate = self.interaction.growth_rate.clamp(0.2, 3.0);
        self.vehicles.speed = self.vehicles.speed.clamp(0.3, 3.0);
        self.vehicles.min_interval_minutes = self.vehicles.min_interval_minutes.clamp(0.5, 240.0);
        self.dock.icon_size = self.dock.icon_size.clamp(32.0, 96.0);
        self.dock.magnification = self.dock.magnification.clamp(1.0, 2.2);
        self.snowmen.max_snowmen = self.snowmen.max_snowmen.clamp(1, 50);
    }

    pub fn weather_params(&self) -> WeatherParams {
        self.weather.params(&self.custom_weather).sanitized()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_safe() {
        let c = Config::default();
        assert!(!c.audio.enabled, "audio must be disabled by default");
        assert!(!c.general.start_with_system, "startup must be disabled by default");
        assert!(!c.dock.enabled, "dock must be opt-in");
        assert!(!c.wallpaper.applied);
    }

    #[test]
    fn roundtrip_and_partial_files() {
        let dir = std::env::temp_dir().join(format!("snowfall-test-{}", std::process::id()));
        let p = dir.join("config.json");
        let mut c = Config::default();
        c.weather = WeatherPreset::Blizzard;
        c.performance.fps = 120;
        c.save(&p).unwrap();
        let back = Config::load(&p);
        assert_eq!(back, c);

        std::fs::write(&p, r#"{"weather":"FrozenMorning","performance":{"fps":33}}"#).unwrap();
        let partial = Config::load(&p);
        assert_eq!(partial.weather, WeatherPreset::FrozenMorning);
        assert_eq!(partial.performance.fps, 30);
        assert!(partial.physics.accumulate_on_windows);

        std::fs::write(&p, "{not json").unwrap();
        let bad = Config::load(&p);
        assert_eq!(bad, Config::default());
        assert!(p.with_extension("corrupt").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
