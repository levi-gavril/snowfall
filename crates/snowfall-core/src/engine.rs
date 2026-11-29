//! The engine ties configuration, simulation, rendering, audio and
//! power/pause policy together. Platform layers own windows and the OS
//! integration and drive the engine every frame.

use crate::audio::{Ambience, Sfx, SharedSynth};
use crate::bodies::{DecorKind, Toy};
use crate::canvas::{Canvas, ImageId};
use crate::config::{BatteryMode, Config, DogCoat};
use crate::dog::Trick;
use crate::interaction::{ContextMenu, ContextTarget, MenuKind};
use crate::math::{Rect, Vec2};
use crate::render::{RenderOptions, SceneRenderer};
use crate::snowman::{NamedDesign, SnowmanAction};
use crate::surfaces::{MonitorInfo, WindowInfo};
use crate::weather::WeatherPreset;
use crate::world::{Event, World};
use std::path::PathBuf;

/// Things users can ask for (tray menu, hotkeys, settings buttons).
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    TogglePause,
    SetSnowing(bool),
    SetWeather(WeatherPreset),
    ToggleInteractive,
    SetInteractive(bool),
    BuildSnowman,
    SendPlow,
    SendWindowPlow,
    ClearSnow,
    RemoveAllSnowmen,
    AddDecoration(DecorKind),
    ToggleDock,
    ApplyWallpaper,
    RestoreWallpaper,
    OpenSettings,
    ToggleStartup,
    /// Raise the thermostat by 2 °C.
    Warmer,
    /// Lower the thermostat by 2 °C.
    Colder,
    /// Back to the weather preset's own temperature.
    ResetTemperature,
    /// Open the Snowman Workshop (interactive mode with tools).
    Workshop,
    /// Add or remove the pet dog.
    ToggleDog,
    /// Call the dog over.
    CallDog,
    /// Whistle for the dog at the pointer: it comes running to that spot.
    Whistle,
    /// Drop one of the dog's toys near the pointer (it fetches it).
    DropToy(Toy),
    /// Ask the dog for a trick.
    DogTrick(Trick),
    /// Toss the dog a treat.
    DogTreat,
    /// Nap time for the dog.
    DogNap,
    SetDogCoat(DogCoat),
    /// Let the dog play with the mouse pointer (or not).
    ToggleDogPointer,
    Quit,
}

/// Things the engine needs the platform to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    OpenSettings,
    ApplyWallpaper,
    RestoreWallpaper,
    SetStartup(bool),
    DockChanged(bool),
    InteractiveChanged(bool),
    /// Terminate the process now (quit animation done).
    Exit,
    /// The configuration changed; platform UI may need refreshing.
    ConfigChanged,
}

/// Why the engine is not running at full speed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Environment {
    pub session_locked: bool,
    pub display_off: bool,
    pub suspended: bool,
    pub battery_saver: bool,
    pub on_battery: bool,
    pub heavy_load: bool,
    /// Monitors with a fullscreen application in front.
    pub fullscreen_monitors: Vec<u64>,
}

/// Measured (not estimated) frame statistics.
#[derive(Clone, Debug)]
pub struct Perf {
    samples: Vec<f32>,
    intervals: Vec<f32>,
    idx: usize,
    pub sim_ms: f32,
    pub render_ms: f32,
    pub cpu_percent: f32,
    pub frames: u64,
}

impl Default for Perf {
    fn default() -> Self {
        Self { samples: vec![0.0; 240], intervals: vec![0.0; 240], idx: 0, sim_ms: 0.0, render_ms: 0.0, cpu_percent: 0.0, frames: 0 }
    }
}

impl Perf {
    pub fn record(&mut self, frame_cpu_ms: f32, interval_ms: f32) {
        self.samples[self.idx] = frame_cpu_ms;
        self.intervals[self.idx] = interval_ms;
        self.idx = (self.idx + 1) % self.samples.len();
        self.frames += 1;
    }
    fn filled(&self) -> usize {
        (self.frames as usize).min(self.samples.len())
    }
    pub fn avg_cpu_ms(&self) -> f32 {
        let n = self.filled();
        if n == 0 {
            return 0.0;
        }
        self.samples[..n].iter().sum::<f32>() / n as f32
    }
    pub fn p95_cpu_ms(&self) -> f32 {
        let n = self.filled();
        if n == 0 {
            return 0.0;
        }
        let mut v = self.samples[..n].to_vec();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        v[((n as f32 * 0.95) as usize).min(n - 1)]
    }
    pub fn fps(&self) -> f32 {
        let n = self.filled();
        if n == 0 {
            return 0.0;
        }
        let avg = self.intervals[..n].iter().sum::<f32>() / n as f32;
        if avg > 0.0 {
            1000.0 / avg
        } else {
            0.0
        }
    }
}

pub struct Engine {
    pub cfg: Config,
    pub world: World,
    pub renderer: SceneRenderer,
    pub perf: Perf,
    pub env: Environment,
    pub requests: Vec<Request>,
    pub audio: Option<SharedSynth>,
    pub config_path: Option<PathBuf>,
    /// Set once the dock is actually visible (platform confirms).
    pub dock_visible: bool,
    pub toolbar: crate::toolbar::Toolbar,
    save_in: Option<f32>,
    wake: f32,
    quality_timer: f32,
    last_events: Vec<Event>,
}

impl Engine {
    pub fn new(cfg: Config, config_path: Option<PathBuf>, seed: u64) -> Self {
        let world = World::new(cfg.clone(), seed);
        Self {
            cfg,
            world,
            renderer: SceneRenderer::new(),
            perf: Perf::default(),
            env: Environment::default(),
            requests: Vec::new(),
            audio: None,
            config_path,
            dock_visible: false,
            toolbar: crate::toolbar::Toolbar::default(),
            save_in: None,
            wake: 5.0,
            quality_timer: 0.0,
            last_events: Vec::new(),
        }
    }

    /// Apply a new configuration (from the settings UI) immediately and
    /// schedule a save.
    pub fn set_config(&mut self, mut cfg: Config) {
        cfg.sanitize();
        if cfg == self.cfg {
            return;
        }
        let dock_changed = cfg.dock.enabled != self.cfg.dock.enabled;
        self.cfg = cfg;
        self.world.set_config(self.cfg.clone());
        if let Some(a) = &self.audio {
            if let Ok(mut s) = a.lock() {
                s.cfg = self.cfg.audio.clone();
            }
        }
        if dock_changed {
            self.requests.push(Request::DockChanged(self.cfg.dock.enabled));
        }
        self.requests.push(Request::ConfigChanged);
        self.schedule_save();
        self.wake();
    }

    pub fn schedule_save(&mut self) {
        self.save_in = Some(1.5);
    }

    /// Forget a pending save (used after applying per-session overrides).
    pub fn discard_pending_save(&mut self) {
        self.save_in = None;
    }

    pub fn save_pending(&self) -> bool {
        self.save_in.is_some()
    }

    pub fn save_now(&mut self) {
        self.save_in = None;
        if let Some(p) = &self.config_path {
            let _ = self.cfg.save(p);
        }
    }

    pub fn command(&mut self, c: Command) {
        self.wake();
        match c {
            Command::TogglePause => {
                let mut cfg = self.cfg.clone();
                cfg.snowing = !cfg.snowing;
                self.set_config(cfg);
            }
            Command::SetSnowing(on) => {
                let mut cfg = self.cfg.clone();
                cfg.snowing = on;
                self.set_config(cfg);
            }
            Command::SetWeather(p) => {
                let mut cfg = self.cfg.clone();
                cfg.weather = p;
                cfg.snowing = true;
                self.set_config(cfg);
            }
            Command::ToggleInteractive => {
                let on = !self.world.interactive;
                self.set_interactive(on);
            }
            Command::SetInteractive(on) => self.set_interactive(on),
            Command::BuildSnowman => {
                let near = if self.world.cursor.valid { Some(self.world.cursor.pos) } else { None };
                self.world.auto_build_snowman(near);
            }
            Command::SendPlow => {
                if !self.world.dispatch_vehicle(None) {
                    self.world.hint("There is no snowy ground for the plow yet.", None, 3.0);
                }
            }
            Command::SendWindowPlow => {
                let id = self
                    .world
                    .surfaces
                    .iter()
                    .filter(|s| s.kind == crate::surfaces::SurfaceKind::Window && s.active())
                    .max_by(|a, b| a.hf.volume().partial_cmp(&b.hf.volume()).unwrap_or(std::cmp::Ordering::Equal))
                    .map(|s| s.id);
                if let Some(id) = id {
                    self.world.dispatch_window_plow(id);
                }
            }
            Command::ClearSnow => self.world.clear_all_snow(),
            Command::RemoveAllSnowmen => {
                let ids: Vec<u32> = self.world.bodies.iter().filter(|b| b.snowman().is_some()).map(|b| b.id).collect();
                for id in ids {
                    if let Some(i) = self.world.body_index(id) {
                        let b = self.world.bodies.remove(i);
                        self.world.spawn_puffs(b.pos, 16, 120.0, b.scale);
                    }
                }
            }
            Command::AddDecoration(kind) => {
                let near = if self.world.cursor.valid { Some(self.world.cursor.pos) } else { None };
                self.world.drop_decoration(kind, near);
            }
            Command::ToggleDock => {
                let mut cfg = self.cfg.clone();
                cfg.dock.enabled = !cfg.dock.enabled;
                self.set_config(cfg);
            }
            Command::ApplyWallpaper => self.requests.push(Request::ApplyWallpaper),
            Command::RestoreWallpaper => self.requests.push(Request::RestoreWallpaper),
            Command::OpenSettings => self.requests.push(Request::OpenSettings),
            Command::ToggleStartup => {
                let on = !self.cfg.general.start_with_system;
                self.requests.push(Request::SetStartup(on));
            }
            Command::Warmer => self.nudge_temperature(2.0),
            Command::Colder => self.nudge_temperature(-2.0),
            Command::ResetTemperature => {
                let mut cfg = self.cfg.clone();
                cfg.thermostat = 0.0;
                self.set_config(cfg);
                self.temperature_hint();
            }
            Command::Workshop => {
                self.set_interactive(true);
                self.world.hint("Snowman Workshop: pick a tool at the top of the screen.", None, 4.0);
            }
            Command::ToggleDog => {
                let mut cfg = self.cfg.clone();
                cfg.dog.enabled = !cfg.dog.enabled;
                let on = cfg.dog.enabled;
                self.set_config(cfg);
                if on {
                    self.world.hint("Woof! Click the dog to pet it, drag to pick it up, right-click it for toys and tricks.", None, 4.5);
                }
            }
            Command::CallDog => {
                self.ensure_dog();
                self.world.call_dog();
            }
            Command::Whistle => {
                self.ensure_dog();
                self.world.whistle_for_dog();
            }
            Command::DropToy(t) => {
                self.ensure_dog();
                let near = if self.world.cursor.valid { Some(self.world.cursor.pos) } else { None };
                self.world.drop_toy(t, near);
            }
            Command::DogTrick(t) => {
                self.ensure_dog();
                self.world.dog_trick(t);
            }
            Command::DogTreat => {
                self.ensure_dog();
                self.world.dog_treat();
            }
            Command::DogNap => {
                self.ensure_dog();
                self.world.dog_nap();
            }
            Command::SetDogCoat(coat) => {
                let mut cfg = self.cfg.clone();
                cfg.dog.coat = coat;
                self.set_config(cfg);
            }
            Command::ToggleDogPointer => {
                let mut cfg = self.cfg.clone();
                cfg.dog.steal_cursor = !cfg.dog.steal_cursor;
                self.set_config(cfg);
            }
            Command::Quit => {
                if self.cfg.general.quit_animation && self.world.quitting.is_none() {
                    self.set_interactive(false);
                    self.world.begin_quit();
                    self.save_now();
                } else {
                    self.save_now();
                    self.requests.push(Request::Exit);
                }
            }
        }
    }

    /// Switch the dog on if it is not (asking it for something brings it).
    fn ensure_dog(&mut self) {
        if !self.cfg.dog.enabled {
            let mut cfg = self.cfg.clone();
            cfg.dog.enabled = true;
            self.set_config(cfg);
        }
    }

    /// Set the effective air temperature (°C) via the thermostat.
    pub fn set_temperature(&mut self, target: f32) {
        let base = self.world.weather.target().temperature;
        let mut cfg = self.cfg.clone();
        cfg.thermostat = (target - base).clamp(-25.0, 25.0);
        if (cfg.thermostat - self.cfg.thermostat).abs() > 0.01 {
            self.set_config(cfg);
        }
    }

    fn nudge_temperature(&mut self, d: f32) {
        let t = self.world.temperature() + d;
        self.set_temperature(t.clamp(crate::toolbar::T_MIN, crate::toolbar::T_MAX));
        self.temperature_hint();
    }

    fn temperature_hint(&mut self) {
        let t = self.world.weather.target().temperature + self.cfg.thermostat;
        let what = if t > 2.5 {
            "it's raining and the snow is melting into water"
        } else if t > 0.0 {
            "sleet — snow is starting to melt"
        } else if t > -3.0 {
            "perfect sticky snowman snow"
        } else if t > -12.0 {
            "freezing — water turns to ice"
        } else {
            "deep frost — fine powder snow"
        };
        self.world.hint(format!("{:+.0} °C: {what}", t), None, 3.0);
    }

    /// True while the pointer is held by a grab, a tool or the toolbar.
    pub fn pointer_captured(&self) -> bool {
        self.world.grab.is_some() || self.world.tools.active || self.toolbar.dragging_temp || self.world.dog_pressed()
    }

    fn set_interactive(&mut self, on: bool) {
        if self.world.interactive == on {
            return;
        }
        self.world.interactive = on;
        if !on {
            self.world.end_grab();
            self.world.tools.active = false;
            self.toolbar.dragging_temp = false;
            self.toolbar.whistle = false;
        } else {
            self.world.note_interaction();
            let key = self.cfg.interaction.toggle_hotkey.label();
            self.world.hint(format!("Interactive mode: grab snow to make snowballs. {key} to finish."), None, 4.5);
        }
        self.requests.push(Request::InteractiveChanged(on));
    }

    /// Platform confirms the startup registration state.
    pub fn startup_changed(&mut self, on: bool) {
        if self.cfg.general.start_with_system != on {
            let mut cfg = self.cfg.clone();
            cfg.general.start_with_system = on;
            self.set_config(cfg);
        }
    }

    pub fn set_monitors(&mut self, m: &[MonitorInfo]) {
        self.world.set_monitors(m);
        self.wake();
    }

    pub fn sync_windows(&mut self, w: &[WindowInfo]) {
        self.world.sync_windows(w);
    }

    /// Keep full frame rate for a few seconds (something changed).
    pub fn wake(&mut self) {
        self.wake = 4.0;
    }

    /// Whether frames should run at all (locked / display off / suspended).
    pub fn should_run(&self) -> bool {
        !(self.env.session_locked || self.env.display_off || self.env.suspended)
    }

    fn power_saving(&self) -> bool {
        match self.cfg.performance.battery_mode {
            BatteryMode::Always => true,
            BatteryMode::Never => false,
            BatteryMode::Auto => self.env.battery_saver,
        }
    }

    /// Target frames per second right now.
    pub fn target_fps(&self) -> u32 {
        if self.world.quitting.is_some() {
            return self.cfg.performance.fps.max(60);
        }
        let mut fps = self.cfg.performance.fps;
        if self.power_saving() || (self.cfg.performance.reduce_under_load && self.env.heavy_load) {
            fps = fps.min(30);
        }
        if self.is_idle() && self.wake <= 0.0 {
            // Nothing moving: a slow heartbeat keeps snow in sync with windows.
            return 8;
        }
        fps
    }

    /// True when nothing is animating.
    pub fn is_idle(&self) -> bool {
        let w = &self.world;
        !w.snowing
            && w.flakes.is_empty()
            && w.debris.is_empty()
            && w.vehicles.is_empty()
            && w.grab.is_none()
            && w.hints.is_empty()
            && w.bodies.iter().all(|b| b.sleep > 0.5 && b.snowman().map(|s| !self.cfg.snowmen.idle_animations || s.since_built > 2.0).unwrap_or(true))
            && !w.weather.in_transition()
            && w.bodies.iter().all(|b| b.snowman().is_none() || !self.cfg.snowmen.idle_animations)
            && !self.toolbar.visible()
            && w.surfaces.iter().all(|s| s.water.max_height() < 0.05)
    }

    /// Advance one frame. `cursor` is in world coordinates.
    pub fn update(&mut self, dt: f32, cursor: Option<Vec2>) {
        if self.wake > 0.0 {
            self.wake -= dt;
        }
        // Quality: power policy and measured frame cost.
        let budget = 1000.0 / self.cfg.performance.fps.max(1) as f32;
        self.quality_timer += dt;
        if self.quality_timer > 0.5 {
            self.quality_timer = 0.0;
            let mut q = self.world.quality;
            if self.cfg.performance.adaptive_quality && self.perf.frames > 30 {
                let cost = self.perf.avg_cpu_ms();
                if cost > budget * 0.6 {
                    q -= 0.08;
                } else if cost < budget * 0.3 {
                    q += 0.03;
                }
            } else {
                q = 1.0;
            }
            let cap = if self.power_saving() {
                0.45
            } else if self.env.heavy_load && self.cfg.performance.reduce_under_load {
                0.6
            } else {
                1.0
            };
            self.world.quality = q.clamp(0.2, cap);
        }

        self.world.set_cursor(cursor);
        if let Some(m) = self.world.monitors.first().copied() {
            self.toolbar.layout(&m);
        }
        self.toolbar.update(dt, self.world.interactive, cursor);
        if self.toolbar.dragging_temp {
            if let Some(p) = cursor {
                let t = self.toolbar.temp_for_x(p.x);
                self.set_temperature(t);
                self.world.note_interaction();
            }
        }
        self.world.step(dt);

        // Interactive mode auto-exit.
        if self.world.interactive && self.world.grab.is_none() {
            let limit = self.cfg.interaction.auto_exit_seconds;
            if limit > 0.0 && self.world.idle_interaction() > limit {
                self.set_interactive(false);
            }
        }

        // Feed audio.
        let events = self.world.drain_events();
        if !events.is_empty() {
            self.wake();
        }
        if let Some(a) = &self.audio {
            if self.cfg.audio.enabled {
                if let Ok(mut s) = a.lock() {
                    let b = self.world.bounds;
                    let pan = |x: f32| ((x - b.center().x) / (b.w * 0.5).max(1.0)).clamp(-1.0, 1.0) * 0.8;
                    for e in events.iter() {
                        match *e {
                            Event::Crunch { amount, x } => s.trigger(Sfx::Crunch(amount), pan(x)),
                            Event::Thud { amount, x } => s.trigger(Sfx::Thud(amount), pan(x)),
                            Event::SnowmanBuilt { x } => s.trigger(Sfx::SnowmanBuilt, pan(x)),
                            Event::Accessory { x } => s.trigger(Sfx::Accessory, pan(x)),
                            Event::Splat { amount, x } => s.trigger(Sfx::Splat(amount), pan(x)),
                            Event::Honk { x } => s.trigger(Sfx::Honk, pan(x)),
                            Event::Beep { x } => s.trigger(Sfx::Beep, pan(x)),
                            Event::Jingle { x } => s.trigger(Sfx::Jingle, pan(x)),
                            Event::Whoosh { amount } => s.trigger(Sfx::Whoosh(amount), 0.0),
                            Event::Bark { x } => s.trigger(Sfx::Bark, pan(x)),
                            Event::Whine { x } => s.trigger(Sfx::Whine, pan(x)),
                            Event::Paw { amount, x } => s.trigger(Sfx::Paw(amount), pan(x)),
                            Event::Dig { x } => s.trigger(Sfx::Dig, pan(x)),
                            Event::Shake { x } => s.trigger(Sfx::Shake, pan(x)),
                            Event::Whistle => s.trigger(Sfx::Whistle, 0.0),
                            Event::Plop { amount, x } => s.trigger(Sfx::Plop(amount), pan(x)),
                            Event::Sizzle { amount, x } => s.trigger(Sfx::Sizzle(amount), pan(x)),
                            Event::Hiss { amount, x } => s.trigger(Sfx::Hiss(amount), pan(x)),
                            Event::Drip { x } => s.trigger(Sfx::Drip, pan(x)),
                            Event::Avalanche { amount, x } => s.trigger(Sfx::Avalanche(amount), pan(x)),
                            Event::Yip { x } => s.trigger(Sfx::Yip, pan(x)),
                            Event::Chomp { x } => s.trigger(Sfx::Chomp, pan(x)),
                            Event::Sneeze { x } => s.trigger(Sfx::Sneeze, pan(x)),
                            Event::Snuffle { x } => s.trigger(Sfx::Snuffle, pan(x)),
                            Event::Squeak { x } => s.trigger(Sfx::Yip, pan(x)),
                            Event::Munch { x } => s.trigger(Sfx::Chomp, pan(x)),
                            Event::PlowStarted | Event::PlowFinished => {}
                            Event::Plane { x } => s.trigger(Sfx::Whoosh(0.8), pan(x)),
                            Event::Blast { amount, x } => {
                                s.trigger(Sfx::Thud(amount), pan(x));
                                s.trigger(Sfx::Plop(amount), pan(x));
                            }
                            Event::Flame { amount, x } => s.trigger(Sfx::Sizzle(amount), pan(x)),
                        }
                    }
                    let rolling = self.world.bodies.iter().map(|b| b.roll).fold(0.0f32, f32::max);
                    let (n, speed) = self.world.vehicle_activity();
                    let wind = (self.world.weather.wind.abs() / crate::weather::MAX_WIND).min(1.0);
                    s.set_ambience(Ambience {
                        wind: if self.world.snowing { wind.max(0.08) } else { wind * 0.3 },
                        gust: self.world.weather.gust,
                        rolling: (rolling / 600.0).min(1.0),
                        engine: if n > 0 { 0.4 + speed * 0.6 } else { 0.0 },
                        ..self.world.snow_ambience()
                    });
                }
            }
        }
        self.last_events = events;

        if self.world.quit_done() {
            self.requests.push(Request::Exit);
        }
        if let Some(t) = self.save_in.as_mut() {
            *t -= dt;
            if *t <= 0.0 {
                self.save_now();
            }
        }
    }

    /// Events produced by the last update (for platform-side reactions).
    pub fn last_events(&self) -> &[Event] {
        &self.last_events
    }

    /// Render one overlay view.
    pub fn render(&mut self, c: &mut dyn Canvas, view: Rect, atlas: ImageId) {
        let text = if self.cfg.performance.show_fps {
            Some(format!("{:.0} fps  ·  {:.2} ms cpu  ·  {} flakes  ·  quality {:.0}%", self.perf.fps(), self.perf.avg_cpu_ms(), self.world.flakes.len(), self.world.quality * 100.0))
        } else {
            None
        };
        let o = RenderOptions { alpha: self.world.quit_fade(), atlas, overlay_text: text.as_deref(), weather_fx: true, hints: true, occlusion: true };
        self.renderer.render(c, &self.world, view, &o);
        if self.toolbar.visible() {
            c.save();
            c.translate(Vec2::new(-view.x, -view.y));
            if self.toolbar.rect.intersects(&view) {
                self.toolbar.render(c, &self.world);
            }
            self.toolbar.render_cursor(c, &self.world);
            c.restore();
        }
    }

    // ----- Interactive mode input -----

    pub fn mouse_down(&mut self, p: Vec2) -> bool {
        self.wake();
        self.world.set_cursor(Some(p));
        let on_bar = self.world.interactive && self.toolbar.contains(p);
        // The workshop's whistle: it blows wherever you click.
        if self.world.interactive && self.toolbar.whistle && !on_bar {
            self.world.note_interaction();
            self.ensure_dog();
            self.world.whistle_at(p);
            return true;
        }
        // The toy in the dog's mouth can be grabbed: a tug of war.
        let hand = !self.world.interactive || self.world.tools.tool == crate::tools::Tool::Hand;
        if !on_bar && hand && self.world.dog_toy_at(p) {
            return self.world.begin_grab(p);
        }
        if !on_bar && self.world.dog_press(p) {
            return true;
        }
        // Snowballs, snowmen and decorations can be grabbed, rolled, thrown
        // (and smashed with a quick click) any time, not only in the workshop.
        if !self.world.interactive && self.world.passive_body_at(p) {
            return self.world.begin_grab(p);
        }
        if self.world.interactive && self.toolbar.contains(p) {
            self.world.note_interaction();
            match self.toolbar.item_at(p) {
                Some(crate::toolbar::Item::Tool(t)) => {
                    self.world.tools.tool = t;
                    self.world.tools.active = false;
                    self.toolbar.whistle = false;
                }
                Some(crate::toolbar::Item::Whistle) => {
                    self.toolbar.whistle = !self.toolbar.whistle;
                    self.world.tools.active = false;
                    if self.toolbar.whistle {
                        self.world.hint("Click anywhere to whistle: the dog comes running to that spot.", None, 3.5);
                    }
                }
                Some(crate::toolbar::Item::Temperature) => {
                    self.toolbar.dragging_temp = true;
                    let t = self.toolbar.temp_for_x(p.x);
                    self.set_temperature(t);
                }
                Some(crate::toolbar::Item::Close) => self.set_interactive(false),
                None => {}
            }
            return true;
        }
        self.world.tool_down(p)
    }

    pub fn mouse_up(&mut self) {
        self.wake();
        if self.world.dog_pressed() {
            self.world.dog_release();
            return;
        }
        if !self.world.interactive && self.world.grab.is_some() {
            // A quick click on a snowball smashes it; otherwise it is thrown.
            if let Some(g) = self.world.grab {
                let quick = (self.world.time - g.start_time) < 0.22 && (self.world.cursor.pos - g.start_pos).len() < 6.0;
                if quick && g.scooped.is_none() && self.world.body(g.body).map(|b| b.is_snowball()).unwrap_or(false) {
                    self.world.grab = None;
                    self.world.splat_body(g.body, false);
                    return;
                }
            }
            self.world.end_grab();
            return;
        }
        if self.toolbar.dragging_temp {
            self.toolbar.dragging_temp = false;
            self.temperature_hint();
            return;
        }
        self.world.tool_up();
    }

    /// The menu for what is under the pointer: the dog's menu on the dog,
    /// the customisation menu on a snowman.
    pub fn context_menu(&mut self, p: Vec2) -> Option<ContextMenu> {
        match self.world.context_target(p)? {
            ContextTarget::Dog => Some(crate::dog_menu::context_menu(&self.cfg.dog)),
            ContextTarget::Snowman(id) => self.world.snowman_menu(id),
        }
    }

    pub fn apply_menu(&mut self, menu: &ContextMenu, id: u32) {
        if menu.kind == MenuKind::Dog {
            if let Some(c) = crate::dog_menu::command(id) {
                self.command(c);
            }
            return;
        }
        let Some(action) = menu.action_for(id) else { return };
        if let Some(design) = self.world.apply_snowman_action(menu.target, action) {
            let mut cfg = self.cfg.clone();
            cfg.snowmen.design = design.clone();
            let n = cfg.snowmen.saved.len() + 1;
            cfg.snowmen.saved.push(NamedDesign { name: format!("Favourite {n}"), design });
            self.set_config(cfg);
            self.world.hint("Saved! New snowmen will use this design.", None, 3.0);
        }
        if action == SnowmanAction::Knock {
            self.wake();
        }
    }

    pub fn interactive_at(&self, p: Vec2) -> bool {
        // The dog can be petted and picked up any time.
        self.world.dog_at(p)
            || self.world.dog_pressed()
            || (!self.world.interactive && (self.world.grab.is_some() || self.world.passive_body_at(p)))
            || (self.world.interactive && (self.toolbar.contains(p) || self.toolbar.whistle || self.world.tool_is_global() || self.world.is_interactive_at(p)))
    }

    /// Where the platform should move the mouse pointer now (the dog is
    /// playing with it), if anywhere.
    pub fn cursor_request(&self) -> Option<Vec2> {
        self.world.cursor_request
    }

    /// Tell the engine whether moving the pointer is harmless right now:
    /// it is visible, no mouse button is held and no full-screen app is
    /// under it. The dog only plays with the pointer while this is true.
    pub fn set_cursor_free(&mut self, free: bool) {
        self.world.cursor_free = free;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::Rect;

    fn engine() -> Engine {
        let mut e = Engine::new(Config::default(), None, 1);
        e.set_monitors(&[MonitorInfo { id: 1, rect: Rect::new(0.0, 0.0, 1920.0, 1080.0), work: Rect::new(0.0, 0.0, 1920.0, 1040.0), scale: 1.0 }]);
        e
    }

    #[test]
    fn pause_toggles_spawning() {
        let mut e = engine();
        e.command(Command::TogglePause);
        assert!(!e.cfg.snowing);
        for _ in 0..60 {
            e.update(1.0 / 60.0, None);
        }
        assert!(e.world.flakes.is_empty());
        e.command(Command::TogglePause);
        for _ in 0..60 {
            e.update(1.0 / 60.0, None);
        }
        assert!(!e.world.flakes.is_empty());
    }

    #[test]
    fn quit_with_animation_requests_exit() {
        let mut e = engine();
        for _ in 0..120 {
            e.update(1.0 / 60.0, None);
        }
        e.command(Command::Quit);
        let mut exited = false;
        for _ in 0..600 {
            e.update(1.0 / 60.0, None);
            if e.requests.contains(&Request::Exit) {
                exited = true;
                break;
            }
        }
        assert!(exited);
    }

    #[test]
    fn idle_drops_frame_rate() {
        let mut e = engine();
        e.command(Command::SetSnowing(false));
        for _ in 0..1200 {
            e.update(1.0 / 60.0, None);
        }
        assert!(e.is_idle());
        assert!(e.target_fps() < 30);
    }

    #[test]
    fn battery_saver_caps_fps() {
        let mut e = engine();
        e.env.battery_saver = true;
        assert_eq!(e.target_fps(), 30);
    }

    #[test]
    fn interactive_mode_auto_exits() {
        let mut e = engine();
        e.cfg.interaction.auto_exit_seconds = 1.0;
        e.world.cfg.interaction.auto_exit_seconds = 1.0;
        e.command(Command::SetInteractive(true));
        assert!(e.world.interactive);
        for _ in 0..120 {
            e.update(1.0 / 60.0, None);
        }
        assert!(!e.world.interactive);
    }
}
