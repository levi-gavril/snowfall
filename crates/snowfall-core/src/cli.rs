//! Command-line options shared by the platform layers, and the recorder
//! behind `--bench`, which measures real frames and writes a report.

use crate::engine::{Command, Engine, Request};
use crate::weather::WeatherPreset;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// Started by the per-user startup entry.
    pub autostart: bool,
    /// Run for N seconds, then write measured performance to bench.txt.
    pub bench_seconds: Option<f64>,
    /// Do not create the tray / menu bar item.
    pub no_tray: bool,
    /// Ignore the saved configuration.
    pub fresh_config: bool,
    /// Never write the configuration (benchmarks, tests).
    pub no_save: bool,
    pub weather: Option<WeatherPreset>,
    pub open_settings: bool,
    /// Start in the Snowman Workshop (interactive mode with tools).
    pub workshop: bool,
    /// Bring the pet dog for this session (not saved).
    pub dog: bool,
    /// Start at this air temperature (°C).
    pub temperature: Option<f32>,
    /// Open the settings on this page (0-based).
    pub page: Option<usize>,
    /// Force the dock on for this session.
    pub dock: bool,
    /// Keep drawing snow even over fullscreen apps (this session only;
    /// used by the CI smoke tests, whose desktops may have a fullscreen window).
    pub ignore_fullscreen: bool,
}

/// Default benchmark length when `--bench` has no number after it.
pub const DEFAULT_BENCH_SECONDS: f64 = 30.0;

impl Options {
    /// Options from the process arguments.
    pub fn from_env() -> Self {
        Self::parse(std::env::args().skip(1))
    }

    /// Parse arguments (without the program name). Unknown arguments are
    /// ignored. A flag's value is only consumed when it is valid, so
    /// `--bench --fresh` still sees `--fresh`.
    pub fn parse<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let args: Vec<String> = args.into_iter().map(Into::into).collect();
        let mut o = Options::default();
        let mut i = 0;
        let value = |i: usize| args.get(i + 1).map(|s| s.as_str());
        while i < args.len() {
            match args[i].as_str() {
                "--autostart" => o.autostart = true,
                "--no-tray" => o.no_tray = true,
                "--fresh" => o.fresh_config = true,
                "--no-save" => o.no_save = true,
                "--settings" => o.open_settings = true,
                "--workshop" => o.workshop = true,
                "--dog" => o.dog = true,
                "--dock" => o.dock = true,
                "--ignore-fullscreen" => o.ignore_fullscreen = true,
                "--page" => {
                    o.open_settings = true;
                    if let Some(p) = value(i).and_then(|s| s.parse().ok()) {
                        o.page = Some(p);
                        i += 1;
                    }
                }
                "--temp" => {
                    if let Some(t) = value(i).and_then(|s| s.parse::<f32>().ok()).filter(|t| t.is_finite()) {
                        o.temperature = Some(t);
                        i += 1;
                    }
                }
                "--bench" => {
                    o.no_save = true;
                    match value(i).and_then(|s| s.parse::<f64>().ok()).filter(|s| s.is_finite() && *s > 0.0) {
                        Some(s) => {
                            o.bench_seconds = Some(s);
                            i += 1;
                        }
                        None => o.bench_seconds = Some(DEFAULT_BENCH_SECONDS),
                    }
                }
                "--weather" => {
                    if let Some(w) = value(i).and_then(weather_by_name) {
                        o.weather = Some(w);
                        i += 1;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        o
    }

    /// Apply the per-session overrides (weather, temperature, dock,
    /// workshop) to a freshly created engine. The overrides are not written
    /// to the configuration file by themselves; if the user later changes a
    /// setting, the configuration as it is then shown is saved.
    pub fn apply(&self, engine: &mut Engine) {
        let pending = engine.save_pending();
        if let Some(w) = self.weather {
            let mut c = engine.cfg.clone();
            c.weather = w;
            engine.set_config(c);
            engine.requests.clear();
        }
        if let Some(t) = self.temperature {
            engine.set_temperature(t);
            engine.requests.clear();
        }
        if self.dock && !engine.cfg.dock.enabled {
            let mut c = engine.cfg.clone();
            c.dock.enabled = true;
            engine.set_config(c);
            engine.requests.clear();
        }
        if self.dog && !engine.cfg.dog.enabled {
            let mut c = engine.cfg.clone();
            c.dog.enabled = true;
            engine.set_config(c);
            engine.requests.clear();
        }
        if self.workshop {
            engine.command(Command::Workshop);
            engine.requests.retain(|r| !matches!(r, Request::InteractiveChanged(_)));
        }
        if !pending {
            engine.discard_pending_save();
        }
    }
}

/// Case-insensitive preset lookup by its identifier (`heavy`, `blizzard`, …).
pub fn weather_by_name(name: &str) -> Option<WeatherPreset> {
    let name = name.to_lowercase();
    WeatherPreset::ALL.iter().copied().find(|p| format!("{p:?}").to_lowercase() == name)
}

/// Collects one line of measured numbers per second during `--bench`.
#[derive(Clone, Debug)]
pub struct Bench {
    pub seconds: f64,
    lines: Vec<String>,
}

/// Seconds of warm-up before the first sample is written.
const WARMUP: f64 = 3.0;

impl Bench {
    pub fn new(seconds: f64) -> Self {
        Self { seconds, lines: Vec::new() }
    }

    /// Call once per frame with the time since start. Returns true once the
    /// benchmark is over and the app should quit.
    pub fn sample(&mut self, elapsed: f64, engine: &Engine) -> bool {
        if elapsed >= WARMUP + self.lines.len() as f64 {
            let p = &engine.perf;
            self.lines.push(format!(
                "t={:>4.0}s fps={:>5.1} cpu_frame_avg={:>5.2}ms p95={:>5.2}ms sim={:>5.2}ms render={:>5.2}ms flakes={:>5} process_cpu={:>4.1}%",
                elapsed,
                p.fps(),
                p.avg_cpu_ms(),
                p.p95_cpu_ms(),
                p.sim_ms,
                p.render_ms,
                engine.world.flakes.len(),
                p.cpu_percent
            ));
        }
        elapsed > self.seconds
    }

    pub fn samples(&self) -> usize {
        self.lines.len()
    }

    /// The finished report. `monitors` describes the screens, e.g.
    /// `"3840x2160@150%"`.
    pub fn report(&self, monitors: &str, engine: &Engine) -> String {
        let mut r = String::from("Snowfall benchmark (measured)\n");
        r.push_str(&format!("platform: {} {}\n", std::env::consts::OS, std::env::consts::ARCH));
        r.push_str(&format!("monitors: {monitors}\n"));
        r.push_str(&format!("weather: {:?}, fps cap: {}\n", engine.cfg.weather, engine.cfg.performance.fps));
        for l in &self.lines {
            r.push_str(l);
            r.push('\n');
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flags_and_values() {
        let o = Options::parse(["--bench", "5", "--fresh", "--weather", "Heavy", "--temp", "-3.5", "--page", "2", "--no-tray"]);
        assert_eq!(o.bench_seconds, Some(5.0));
        assert!(o.no_save, "a benchmark never writes the configuration");
        assert!(o.fresh_config && o.no_tray && o.open_settings);
        assert_eq!(o.weather, Some(WeatherPreset::Heavy));
        assert_eq!(o.temperature, Some(-3.5));
        assert_eq!(o.page, Some(2));
    }

    #[test]
    fn missing_or_invalid_values_do_not_swallow_the_next_flag() {
        let o = Options::parse(["--bench", "--fresh", "--weather", "sunny", "--workshop", "--temp", "warm", "--dock"]);
        assert_eq!(o.bench_seconds, Some(DEFAULT_BENCH_SECONDS));
        assert!(o.fresh_config);
        assert_eq!(o.weather, None);
        assert!(o.workshop);
        assert_eq!(o.temperature, None);
        assert!(o.dock);
        let o = Options::parse(["--bench", "-2", "--temp", "NaN"]);
        assert_eq!(o.bench_seconds, Some(DEFAULT_BENCH_SECONDS));
        assert_eq!(o.temperature, None);
    }

    #[test]
    fn session_overrides_are_not_saved_by_themselves() {
        let mut engine = Engine::new(crate::config::Config::default(), None, 1);
        Options::parse(["--weather", "blizzard", "--temp", "4", "--dock", "--ignore-fullscreen"]).apply(&mut engine);
        assert_eq!(engine.cfg.weather, WeatherPreset::Blizzard);
        assert!(engine.cfg.dock.enabled);
        assert!(!engine.save_pending(), "a launch option alone must not rewrite the user's settings");
        assert!(engine.cfg.performance.pause_on_fullscreen, "--ignore-fullscreen never touches the configuration");
    }

    #[test]
    fn no_arguments_means_defaults() {
        assert_eq!(Options::parse(Vec::<String>::new()), Options::default());
    }

    #[test]
    fn bench_samples_once_per_second_after_warmup() {
        let engine = Engine::new(crate::config::Config::default(), None, 1);
        let mut b = Bench::new(5.0);
        let mut t = 0.0;
        let mut done = false;
        while !done {
            t += 1.0 / 60.0;
            done = b.sample(t, &engine);
        }
        assert_eq!(b.samples(), 3, "samples at 3, 4 and 5 s");
        let r = b.report("1920x1080@100%", &engine);
        assert!(r.starts_with("Snowfall benchmark (measured)\n"));
        assert!(r.contains("monitors: 1920x1080@100%"));
        assert_eq!(r.lines().filter(|l| l.starts_with("t=")).count(), 3);
    }
}
