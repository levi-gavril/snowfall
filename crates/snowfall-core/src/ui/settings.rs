//! The Snowfall settings application, shared by all platforms.

use super::{sidebar_icon, Input, Theme, Ui, UiState};
use crate::canvas::{Align, Canvas, FontWeight, ImageId, Paint, Stops, TextStyle};
use crate::config::{BatteryMode, Config, PinnedApp, Theme as ThemePref};
use crate::engine::Command;
use crate::math::{approach, v2, Color, Rect, Vec2};
use crate::render::{RenderOptions, SceneRenderer};
use crate::snowman::{Arms, BodySize, Expression, Eyes, Glasses, Hat, NamedDesign, Nose, Snowman, SnowmanDesign, PALETTE, SNOW_TINTS};
use crate::surfaces::{MonitorInfo, SurfaceKind, WindowInfo};
use crate::vehicles::{VState, Vehicle, VehicleKind};
use crate::weather::WeatherPreset;
use crate::world::World;

pub const PAGES: [&str; 11] = ["Overview", "Weather", "Snow physics", "Interactions", "Snowmen", "Snowplows", "Wallpaper", "Liquid Glass Dock", "Performance", "General", "About"];

/// Things the settings UI asks the platform to do.
#[derive(Clone, Debug, PartialEq)]
pub enum UiAction {
    Command(Command),
    AddDockApp,
    ResetDockPins,
    ResetSettings,
    RestoreEverything,
    OpenDataFolder,
}

/// Live numbers shown in the UI (measured by the engine).
#[derive(Clone, Debug, Default)]
pub struct LiveStats {
    pub fps: f32,
    pub avg_ms: f32,
    pub p95_ms: f32,
    pub sim_ms: f32,
    pub render_ms: f32,
    pub flakes: usize,
    pub quality: f32,
    pub cpu_percent: f32,
    pub snowmen: usize,
    pub snow_area: f32,
    pub water_area: f32,
    pub temperature: f32,
    pub interactive: bool,
    pub monitors: usize,
}

pub struct SettingsCtx<'a> {
    pub stats: LiveStats,
    pub atlas: ImageId,
    pub wallpapers: &'a [crate::wallpapers::WallpaperView],
    pub icon: Option<ImageId>,
    pub version: &'a str,
    pub os_name: &'a str,
    pub preview: &'a mut Preview,
}

/// A miniature live simulation used for previews.
pub struct Preview {
    world: World,
    renderer: SceneRenderer,
    pub snowman: Snowman,
    last_cfg: Option<Config>,
    time: f32,
}

const PW: f32 = 640.0;
const PH: f32 = 300.0;

impl Default for Preview {
    fn default() -> Self {
        Self::new()
    }
}

impl Preview {
    pub fn new() -> Self {
        let mut world = World::new(Config::default(), 77);
        world.set_monitors(&[MonitorInfo { id: 1, rect: Rect::new(0.0, 0.0, PW, PH), work: Rect::new(0.0, 0.0, PW, PH), scale: 0.8 }]);
        let mut p = Preview { world, renderer: SceneRenderer::new(), snowman: Snowman::new(vec![46.0, 34.0, 25.0], SnowmanDesign::default(), 5), last_cfg: None, time: 0.0 };
        // Pre-warm so the preview opens with snow already resting.
        let mut c = Config::default();
        c.weather = WeatherPreset::Heavy;
        p.world.set_config(c);
        for _ in 0..900 {
            p.world.sync_windows(&Self::windows());
            p.world.step(1.0 / 30.0);
        }
        p
    }

    fn windows() -> [WindowInfo; 1] {
        [WindowInfo { id: 900, rect: Rect::new(170.0, 150.0, 300.0, 132.0), kind: SurfaceKind::Window, dormant: false }]
    }

    pub fn update(&mut self, cfg: &Config, dt: f32) {
        let mut c = cfg.clone();
        c.vehicles.auto_clean = false;
        c.performance.max_particles = 900;
        c.interaction.show_hints = false;
        c.snowing = true;
        if self.last_cfg.as_ref() != Some(&c) {
            self.world.set_config(c.clone());
            self.last_cfg = Some(c);
        }
        self.time += dt;
        self.world.sync_windows(&Self::windows());
        self.world.step(dt.min(0.05));
        // Keep the preview tidy: cap accumulated snow.
        for s in self.world.surfaces.iter_mut() {
            let cap = s.max_depth * 0.9;
            for v in s.hf.h.iter_mut() {
                *v = v.min(cap);
            }
        }
        self.snowman.design = cfg.snowmen.design.clone();
        self.snowman.update(dt, true);
    }

    pub fn render(&mut self, c: &mut dyn Canvas, r: Rect, atlas: ImageId) {
        c.save();
        c.clip_rect(r);
        c.fill_round_rect(
            r,
            14.0,
            &Paint::Linear { start: v2(0.0, r.y), end: v2(0.0, r.bottom()), stops: Stops::list(&[(0.0, Color::hex(0x0b1336)), (0.7, Color::hex(0x2b2c63)), (1.0, Color::hex(0x5a4a86))]) },
        );
        let k = r.w / PW;
        c.translate(v2(r.x, r.y + (r.h - PH * k) * 0.5));
        c.scale(k, k);
        // The fake application window under the snow.
        let w = Self::windows()[0].rect;
        c.fill_round_rect(w.translate(v2(0.0, 6.0)), 10.0, &Paint::Solid(Color::rgba(0.0, 0.0, 0.0, 0.3)));
        c.fill_round_rect(w, 9.0, &Paint::Solid(Color::hex(0xf4f6fa)));
        c.fill_round_rect(Rect::new(w.x, w.y, w.w, 26.0), 9.0, &Paint::Solid(Color::hex(0xe2e6ee)));
        for i in 0..4 {
            c.fill_round_rect(Rect::new(w.x + 16.0, w.y + 42.0 + i as f32 * 24.0, w.w * (0.35 + 0.12 * (i % 3) as f32), 9.0), 4.5, &Paint::Solid(Color::hex(0xd3d8e3)));
        }
        let o = RenderOptions { alpha: 1.0, atlas, overlay_text: None, weather_fx: true, hints: false, occlusion: false };
        self.renderer.render(c, &self.world, Rect::new(0.0, 0.0, PW, PH), &o);
        c.restore();
    }

    pub fn temperature(&self) -> f32 {
        self.world.temperature()
    }
}

fn pct(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

fn weather_colors(p: WeatherPreset) -> (u32, u32) {
    match p {
        WeatherPreset::Gentle => (0x24407e, 0x6f8fd6),
        WeatherPreset::CozyEvening => (0x3a2846, 0xd9875a),
        WeatherPreset::Heavy => (0x2b3552, 0x9aa8c8),
        WeatherPreset::Blizzard => (0x56607a, 0xdfe6f2),
        WeatherPreset::MagicalChristmas => (0x2a1446, 0xc0496b),
        WeatherPreset::Snowstorm => (0x1f2738, 0x6f7f9c),
        WeatherPreset::PeacefulNight => (0x060b24, 0x2a3a7a),
        WeatherPreset::FrozenMorning => (0x8fb6e0, 0xe9f4ff),
        WeatherPreset::Relax => (0x6b5ca8, 0xf3c9a0),
        WeatherPreset::Custom => (0x31305a, 0x7a69c9),
    }
}

/// Draw the whole settings window. Mutates `cfg` in place; returns
/// actions for the platform.
pub fn draw_settings(c: &mut dyn Canvas, input: &Input, theme: Theme, st: &mut UiState, size: Vec2, cfg: &mut Config, ctx: &mut SettingsCtx) -> Vec<UiAction> {
    let mut actions = Vec::new();
    st.time += input.dt;
    st.busy = false;
    st.page_anim = approach(st.page_anim, 1.0, 10.0, input.dt);
    if st.page_anim < 0.999 {
        st.busy = true;
    }

    // ---------- Sidebar
    let side_w = 236.0;
    c.fill_rect(Rect::new(0.0, 0.0, size.x, size.y), &Paint::Solid(theme.window));
    c.fill_rect(Rect::new(0.0, 0.0, side_w, size.y), &Paint::Solid(theme.sidebar));
    c.line(v2(side_w, 0.0), v2(side_w, size.y), 1.0, &Paint::Solid(theme.card_border));
    if let Some(icon) = ctx.icon {
        c.draw_image(icon, Rect::new(22.0, 22.0, 40.0, 40.0), 1.0);
    }
    c.draw_text("Snowfall", Rect::new(72.0, 20.0, 150.0, 26.0), TextStyle::new(18.0, FontWeight::Semibold), theme.text, Align::Start, Align::Center);
    c.draw_text(&format!("Version {}", ctx.version), Rect::new(72.0, 44.0, 150.0, 18.0), TextStyle::new(12.0, FontWeight::Regular), theme.text_dim, Align::Start, Align::Center);

    {
        let mut ui = Ui::new(c, input, theme, st, Rect::new(12.0, 84.0, side_w - 24.0, size.y - 84.0));
        for (i, name) in PAGES.iter().enumerate() {
            let r = Rect::new(12.0, 84.0 + i as f32 * 42.0, side_w - 24.0, 38.0);
            let id = super::hash_id(name, 0xabc);
            let (hov, _, clicked) = ui.interact(id, r);
            if clicked {
                ui.st.set_page(i);
            }
            let sel = ui.st.page == i;
            let k = ui.anim(
                id,
                if sel {
                    1.0
                } else if hov {
                    0.45
                } else {
                    0.0
                },
                16.0,
            );
            if k > 0.01 {
                ui.c.fill_round_rect(r, 10.0, &Paint::Solid(if sel { theme.accent.with_alpha(0.22 * k + 0.02) } else { theme.control.mul_alpha(k * 2.0) }));
            }
            if sel {
                ui.c.fill_round_rect(Rect::new(r.x + 2.0, r.y + 11.0, 3.0, 16.0), 1.5, &Paint::Solid(theme.accent));
            }
            let col = if sel { theme.accent } else { theme.text_dim };
            sidebar_icon(ui.c, i, v2(r.x + 26.0, r.center().y), col);
            ui.c.draw_text(
                name,
                Rect::new(r.x + 46.0, r.y, r.w - 50.0, r.h),
                TextStyle::new(14.0, if sel { FontWeight::Semibold } else { FontWeight::Medium }),
                if sel { theme.text } else { theme.text.mul_alpha(0.85) },
                Align::Start,
                Align::Center,
            );
        }
    }
    // Status pill.
    let status = format!(
        "{}  ·  {:+.0} °C",
        if !cfg.snowing {
            "Paused"
        } else if ctx.stats.temperature > 2.5 {
            "Raining"
        } else {
            "Snowing"
        },
        ctx.stats.temperature
    );
    let pill = Rect::new(18.0, size.y - 52.0, side_w - 36.0, 34.0);
    c.fill_round_rect(pill, 17.0, &Paint::Solid(theme.control));
    let dot = if cfg.snowing { Color::hex(0x5ee3a1) } else { Color::hex(0xffb347) };
    c.fill_ellipse(v2(pill.x + 18.0, pill.center().y), 4.5, 4.5, &Paint::Solid(dot));
    c.draw_text(&status, Rect::new(pill.x + 30.0, pill.y, pill.w - 36.0, pill.h), TextStyle::new(13.0, FontWeight::Medium), theme.text, Align::Start, Align::Center);

    // ---------- Content (scrolling)
    let cx = side_w + 36.0;
    let cw = (size.x - cx - 36.0).min(820.0);
    let area = Rect::new(cx, 0.0, cw, size.y);
    if input.mouse_valid && area.contains(input.mouse) && input.wheel != 0.0 {
        st.scroll_target -= input.wheel * 90.0;
    }
    let max_scroll = (st.content_h - size.y + 40.0).max(0.0);
    st.scroll_target = st.scroll_target.clamp(0.0, max_scroll);
    st.scroll = approach(st.scroll, st.scroll_target, 14.0, input.dt);
    if (st.scroll - st.scroll_target).abs() > 0.3 {
        st.busy = true;
    }
    let slide = (1.0 - st.page_anim) * 24.0;
    c.save();
    c.clip_rect(Rect::new(side_w + 1.0, 0.0, size.x - side_w - 1.0, size.y));
    c.push_opacity(st.page_anim.clamp(0.0, 1.0));
    let top = 30.0 - st.scroll + slide;
    {
        let mut ui = Ui::new(c, input, theme, st, Rect::new(cx, top, cw, size.y));
        ui.clip = Rect::new(side_w, 0.0, size.x - side_w, size.y);
        let page = ui.st.page;
        match page {
            0 => page_overview(&mut ui, cfg, ctx, &mut actions),
            1 => page_weather(&mut ui, cfg, ctx),
            2 => page_physics(&mut ui, cfg),
            3 => page_interactions(&mut ui, cfg, &mut actions),
            4 => page_snowmen(&mut ui, cfg, ctx, &mut actions),
            5 => page_plows(&mut ui, cfg, &mut actions),
            6 => page_wallpaper(&mut ui, cfg, ctx, &mut actions),
            7 => page_dock(&mut ui, cfg, ctx, &mut actions),
            8 => page_performance(&mut ui, cfg, ctx),
            9 => page_general(&mut ui, cfg, &mut actions),
            _ => page_about(&mut ui, ctx, &mut actions),
        }
        let h = ui.y - top + 40.0;
        ui.st.content_h = h;
    }
    c.restore();
    // Scroll indicator.
    if max_scroll > 0.0 {
        let frac = size.y / (st.content_h + 40.0);
        let bar_h = (size.y * frac).max(40.0);
        let y = (st.scroll / max_scroll) * (size.y - bar_h);
        c.fill_round_rect(Rect::new(size.x - 8.0, y + 4.0, 4.0, bar_h - 8.0), 2.0, &Paint::Solid(theme.text_dim.mul_alpha(0.35)));
    }
    if ctx.stats.interactive {
        st.busy = true;
    }
    actions
}

fn page_overview(ui: &mut Ui, cfg: &mut Config, ctx: &mut SettingsCtx, actions: &mut Vec<UiAction>) {
    ui.title("Snowfall", "A living winter on your desktop");
    let r = ui.reserve(ui.w * 0.42);
    if !ui.measuring {
        ctx.preview.render(ui.c, r, ctx.atlas);
        let label = format!("{}  ·  {:+.0} °C", cfg.weather.name(), ctx.stats.temperature);
        let pill = Rect::new(r.x + 14.0, r.y + 14.0, ui.c.measure_text(&label, TextStyle::new(13.0, FontWeight::Semibold)).x + 28.0, 30.0);
        ui.c.fill_round_rect(pill, 15.0, &Paint::Solid(Color::rgba(0.03, 0.05, 0.15, 0.6)));
        ui.c.draw_text(&label, pill, TextStyle::new(13.0, FontWeight::Semibold), Color::WHITE, Align::Center, Align::Center);
    }
    ui.st.busy = true;
    ui.section("Quick actions");
    let labels = [if cfg.snowing { "Pause snowfall" } else { "Resume snowfall" }, "Snowman Workshop", "Build a snowman", "Send snowplow", "Clear snow"];
    match ui.button_row("quick", &labels, true) {
        Some(0) => actions.push(UiAction::Command(Command::TogglePause)),
        Some(1) => actions.push(UiAction::Command(Command::Workshop)),
        Some(2) => actions.push(UiAction::Command(Command::BuildSnowman)),
        Some(3) => actions.push(UiAction::Command(Command::SendPlow)),
        Some(4) => actions.push(UiAction::Command(Command::ClearSnow)),
        _ => {}
    }
    ui.space(6.0);
    ui.card("ov.toggles", |ui| {
        ui.toggle("snowing", "Snowfall", "Let it snow on every monitor", &mut cfg.snowing);
        ui.toggle("dock", "Liquid Glass Dock", "A floating glass dock for your apps", &mut cfg.dock.enabled);
        let mut startup = cfg.general.start_with_system;
        if ui.toggle("startup", "Start with the computer", "Off by default", &mut startup) {
            actions.push(UiAction::Command(Command::ToggleStartup));
        }
        ui.toggle("audio", "Sound effects", "Wind, crunchy snow, jingling bells", &mut cfg.audio.enabled);
    });
    ui.section("Right now");
    ui.card("ov.stats", |ui| {
        ui.info("Falling flakes", &format!("{}", ctx.stats.flakes));
        ui.info("Snow on screen", &format!("{:.0} cm² (as if 1 px = 1 mm)", ctx.stats.snow_area / 100.0));
        ui.info("Melt water", &format!("{:.0} cm²", ctx.stats.water_area / 100.0));
        ui.info("Snowmen", &format!("{}", ctx.stats.snowmen));
        ui.info("Frame rate (measured)", &format!("{:.0} fps · {:.2} ms per frame", ctx.stats.fps, ctx.stats.avg_ms));
    });
}

fn page_weather(ui: &mut Ui, cfg: &mut Config, ctx: &mut SettingsCtx) {
    ui.title("Weather", "Pick a mood, or craft your own");
    let r = ui.reserve(ui.w * 0.36);
    if !ui.measuring {
        ctx.preview.render(ui.c, r, ctx.atlas);
    }
    ui.st.busy = true;
    // Preset cards.
    let cols = 3;
    let gap = 12.0;
    let cw = (ui.w - gap * (cols as f32 - 1.0)) / cols as f32;
    let ch = 92.0;
    let y0 = ui.y;
    for (i, p) in WeatherPreset::ALL.iter().enumerate() {
        let r = Rect::new(ui.x + (i % cols) as f32 * (cw + gap), y0 + (i / cols) as f32 * (ch + gap), cw, ch);
        let id = ui.id(&format!("preset{i}"));
        let (hov, _, clicked) = ui.interact(id, r);
        if clicked {
            cfg.weather = *p;
        }
        let sel = cfg.weather == *p;
        let k = ui.anim(
            id,
            if sel {
                1.0
            } else if hov {
                0.5
            } else {
                0.0
            },
            14.0,
        );
        if !ui.measuring {
            let (a, b) = weather_colors(*p);
            let lift = k * 2.0;
            let rr = r.translate(v2(0.0, -lift));
            ui.c.fill_round_rect(rr, 14.0, &Paint::Linear { start: v2(rr.x, rr.y), end: v2(rr.right(), rr.bottom()), stops: Stops::two(Color::hex(a), Color::hex(b)) });
            // Little flakes for character.
            for f in 0..10 {
                let fx = rr.x + ((f * 37 + i * 13) % 100) as f32 / 100.0 * rr.w;
                let fy = rr.y + (((f * 53 + i * 7) % 100) as f32 / 100.0 * rr.h + ui.st.time * (12.0 + f as f32)) % rr.h;
                ui.c.fill_ellipse(v2(fx, fy), 1.6, 1.6, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.7)));
            }
            ui.c.fill_round_rect(Rect::new(rr.x, rr.bottom() - 46.0, rr.w, 46.0), 14.0, &Paint::Solid(Color::rgba(0.0, 0.02, 0.08, 0.35)));
            ui.c.draw_text(p.name(), Rect::new(rr.x + 12.0, rr.bottom() - 44.0, rr.w - 20.0, 22.0), TextStyle::new(13.5, FontWeight::Semibold), Color::WHITE, Align::Start, Align::Center);
            ui.c.draw_text(
                p.blurb(),
                Rect::new(rr.x + 12.0, rr.bottom() - 24.0, rr.w - 20.0, 18.0),
                TextStyle::new(11.5, FontWeight::Regular),
                Color::rgba(1.0, 1.0, 1.0, 0.8),
                Align::Start,
                Align::Center,
            );
            if k > 0.01 {
                ui.c.stroke_round_rect(rr.inset(-2.0), 16.0, 2.5, &Paint::Solid(ui.t.accent.mul_alpha(k)));
            }
        }
    }
    ui.y = y0 + 3.0 * (ch + gap) + 6.0;
    ui.section("Temperature");
    ui.card("w.temp", |ui| {
        let base = cfg.weather_params().temperature;
        let mut t = base + cfg.thermostat;
        let phase = |t: f32| -> String {
            let p = if t > 2.5 {
                "rain · snow melts into water"
            } else if t > 0.0 {
                "sleet · thawing"
            } else if t > -3.0 {
                "wet, sticky snow"
            } else if t > -12.0 {
                "freezing · water turns to ice"
            } else {
                "deep frost · powder snow"
            };
            format!("{t:+.0} °C · {p}")
        };
        if ui.slider("temp", "Air temperature", &mut t, -25.0, 15.0, phase) {
            cfg.thermostat = (t.round() - base).clamp(-25.0, 25.0);
        }
        ui.paragraph(
            "Above 0 °C the snow melts into real water that runs down your windows and pools on the taskbar. Below 0 °C water freezes into ice and icicles. Shortcut: Ctrl+Alt+Up / Down.",
            12.5,
        );
    });
    ui.section("Fine tuning");
    let is_custom = cfg.weather == WeatherPreset::Custom;
    if !is_custom {
        ui.paragraph("Moving any slider switches to Custom weather, starting from the selected preset.", 12.5);
    }
    let mut p = cfg.weather_params();
    let before = p;
    ui.card("w.custom", |ui| {
        ui.slider("int", "Snowfall intensity", &mut p.intensity, 0.0, 4.0, pct);
        ui.slider("size", "Flake size", &mut p.flake_size, 0.5, 2.0, pct);
        ui.slider("wdir", "Wind direction", &mut p.wind_dir, -1.0, 1.0, |v| {
            if v < -0.1 {
                "← left".into()
            } else if v > 0.1 {
                "right →".into()
            } else {
                "none".into()
            }
        });
        ui.slider("wspd", "Wind speed", &mut p.wind_speed, 0.0, 1.0, pct);
        ui.slider("gust", "Gusts", &mut p.gustiness, 0.0, 1.0, pct);
        ui.slider("turb", "Turbulence", &mut p.turbulence, 0.0, 1.0, pct);
        ui.slider("grav", "Gravity", &mut p.gravity, 0.4, 2.0, pct);
        ui.slider("acc", "Accumulation speed", &mut p.accumulation, 0.0, 4.0, pct);
        ui.slider("depth", "Maximum snow depth", &mut p.max_depth, 6.0, 300.0, |v| format!("{v:.0} px"));
        ui.slider("melt", "Melting (when above 0 °C)", &mut p.melt_rate, 0.0, 1.0, pct);
        ui.slider("dens", "Particle density", &mut p.density, 0.25, 2.0, pct);
        ui.slider("inter", "Snow interaction strength", &mut p.interaction, 0.0, 2.0, pct);
        ui.slider("spark", "Magical sparkle", &mut p.sparkle, 0.0, 1.0, pct);
        ui.slider("frost", "Frost on screen corners", &mut p.frost, 0.0, 1.0, pct);
        ui.slider("trans", "Weather transition time", &mut cfg.transition_seconds, 0.0, 30.0, |v| format!("{v:.0} s"));
    });
    if p != before {
        cfg.custom_weather = p;
        cfg.weather = WeatherPreset::Custom;
    }
}

fn page_physics(ui: &mut Ui, cfg: &mut Config) {
    ui.title("Snow physics", "How snow lands, piles, slides and melts");
    let ph = &mut cfg.physics;
    ui.section("Where snow collects");
    ui.card("p.where", |ui| {
        ui.toggle("win", "Application windows", "Snow piles on the top edge of real windows", &mut ph.accumulate_on_windows);
        ui.toggle("tb", "Taskbar", "Drifts build up along the taskbar", &mut ph.accumulate_on_taskbar);
        ui.toggle("gr", "Screen bottom", "Snow settles at the bottom of each monitor", &mut ph.accumulate_on_ground);
    });
    ui.section("Behaviour");
    ui.card("p.beh", |ui| {
        ui.slider("fluff", "Fluffiness (stickiness)", &mut ph.fluffiness, 0.0, 1.0, pct);
        ui.slider("slide", "Slides off moving windows", &mut ph.slide_sensitivity, 0.0, 1.0, pct);
        ui.toggle("melt", "Melting and freezing", "Temperature turns snow into water and water into ice", &mut ph.melting);
        ui.toggle("behind", "Distant flakes behind windows", "Adds depth: far snow is only visible over the desktop", &mut ph.background_layer_behind_windows);
        ui.toggle("spark", "Glinting snow", "Snow crystals catch the light", &mut ph.sparkles);
        ui.toggle("ice", "Frost icicles", "Decorative icicles in frosty weather", &mut ph.icicles);
        ui.toggle("deep", "Deep snow", "Snow at the bottom can build up to half the screen; plows and planes clear it", &mut ph.deep_snow);
        ui.toggle(
            "appctl",
            "Snow on buttons inside apps (Windows, experimental)",
            "Uses only the positions of buttons and panels, never their text. Can make some apps slightly slower.",
            &mut ph.snow_on_app_controls,
        );
    });
    ui.paragraph("Snow is simulated as height fields on every visible surface with an angle-of-repose solver, so it forms soft drifts. Strong wind carries loose snow downwind; shaking a window knocks snow loose; closing or minimising a window drops everything on it.", 12.5);
}

fn page_interactions(ui: &mut Ui, cfg: &mut Config, actions: &mut Vec<UiAction>) {
    ui.title("Interactions", "Touch the snow");
    let it = &mut cfg.interaction;
    ui.card("i.passive", |ui| {
        ui.slider("push", "Pointer pushes snow aside", &mut it.cursor_push, 0.0, 1.0, |v| if v < 0.01 { "off".into() } else { pct(v) });
        ui.toggle("wake", "Flakes swirl around the pointer", "", &mut it.flake_wake);
        ui.toggle("cursnow", "Snow settles on the pointer", "Flick the mouse to shake it off", &mut it.cursor_snow);
        ui.toggle("curpush", "Pointer rolls snowballs", "Nudge snowballs and decorations without clicking", &mut it.cursor_pushes_objects);
    });
    ui.section("Snowman Workshop (interactive mode)");
    ui.paragraph(&format!("Press {} or choose Snowman Workshop in the tray to pick up snow, roll snowballs, build snowmen and use the shovel, snow maker, heat gun and freeze spray. Normal clicks pass through everywhere else.", it.toggle_hotkey.label()), 12.5);
    ui.card("i.workshop", |ui| {
        ui.slider("throw", "Throw strength", &mut it.throw_strength, 0.2, 3.0, pct);
        ui.slider("grow", "Snowball growth when rolling", &mut it.growth_rate, 0.2, 3.0, pct);
        ui.slider("exit", "Leave interactive mode after idle", &mut it.auto_exit_seconds, 0.0, 600.0, |v| if v < 1.0 { "never".into() } else { format!("{v:.0} s") });
        ui.toggle("hints", "Show hints", "", &mut it.show_hints);
        let keys = ["S", "W", "X", "F8", "F9"];
        let mut k = keys.iter().position(|k| *k == it.toggle_hotkey.key).unwrap_or(0);
        if ui.segmented("hk", "Workshop shortcut (Ctrl + Alt + …)", &keys, &mut k) {
            it.toggle_hotkey.key = keys[k].to_string();
            it.toggle_hotkey.ctrl = true;
            it.toggle_hotkey.alt = true;
        }
        ui.info("Workshop shortcut", &it.toggle_hotkey.label());
        ui.info("Snowplow shortcut", &it.plow_hotkey.label());
        ui.info("Warmer / colder", "Ctrl + Alt + Up / Down");
    });
    if ui.button("open-ws", "Open the Snowman Workshop", true) {
        actions.push(UiAction::Command(Command::Workshop));
    }
    ui.section("Pet dog");
    let dog = &mut cfg.dog;
    ui.card("i.dog", |ui| {
        ui.toggle("dog", "Dog on the desktop", "Walks your windows and taskbar, digs, chases snowballs. Click to pet, drag to pick up.", &mut dog.enabled);
        let names: Vec<&str> = crate::config::DogCoat::ALL.iter().map(|c| c.name()).collect();
        let mut k = crate::config::DogCoat::ALL.iter().position(|c| *c == dog.coat).unwrap_or(0);
        if ui.segmented("coat", "Coat", &names, &mut k) {
            dog.coat = crate::config::DogCoat::ALL[k];
        }
        ui.toggle("steal", "Plays with your idle pointer", "Now and then it runs off with the mouse pointer and brings it back. Move the mouse and it lets go at once.", &mut dog.steal_cursor);
    });
    if ui.button("calldog", "Call the dog", false) {
        actions.push(UiAction::Command(Command::CallDog));
    }
}

fn page_snowmen(ui: &mut Ui, cfg: &mut Config, ctx: &mut SettingsCtx, actions: &mut Vec<UiAction>) {
    ui.title("Snowmen", "Design the snowmen you build");
    let r = ui.reserve(300.0);
    if !ui.measuring {
        ui.c.fill_round_rect(
            r,
            16.0,
            &Paint::Linear { start: v2(0.0, r.y), end: v2(0.0, r.bottom()), stops: Stops::list(&[(0.0, Color::hex(0x101a44)), (0.75, Color::hex(0x34336a)), (1.0, Color::hex(0x6b5c9a))]) },
        );
        let ground = r.bottom() - 34.0;
        ui.c.fill_round_rect(Rect::new(r.x, ground, r.w, 34.0), 16.0, &Paint::Solid(Color::hex(0xe8ecff)));
        let mut sm = ctx.preview.snowman.clone();
        let k = 1.0;
        sm.parts = vec![56.0 * k, 41.0 * k, 30.0 * k];
        sm.snow_cap = 0.0;
        crate::render::snowman::snowman(ui.c, v2(r.center().x, ground + 4.0), &sm, (ui.st.time * 0.8).sin() * 0.015, 1.0);
    }
    ui.st.busy = true;
    let d = &mut cfg.snowmen.design;
    ui.card("s.design", |ui| {
        let mut hat = match d.hat {
            Hat::None => 0,
            Hat::TopHat => 1,
            Hat::Santa => 2,
            Hat::Beanie => 3,
        };
        if ui.segmented("hat", "Hat", &["None", "Top hat", "Santa", "Beanie"], &mut hat) {
            d.hat = [Hat::None, Hat::TopHat, Hat::Santa, Hat::Beanie][hat];
        }
        ui.swatches("hatc", "Hat colour", &PALETTE, &mut d.hat_color);
        ui.toggle("scarf", "Scarf", "", &mut d.scarf);
        ui.swatches("scarfc", "Scarf colour", &PALETTE, &mut d.scarf_color);
        let mut e = d.expression as usize;
        if ui.segmented("expr", "Expression", &["Happy", "Grin", "Surprised", "Content", "Wink", "Grumpy"], &mut e) {
            d.expression = [Expression::Happy, Expression::Grin, Expression::Surprised, Expression::Content, Expression::Wink, Expression::Grumpy][e];
        }
        let mut eyes = d.eyes as usize;
        if ui.segmented("eyes", "Eyes", &["Coal", "Buttons", "Sleepy", "Sparkly"], &mut eyes) {
            d.eyes = [Eyes::Coal, Eyes::Buttons, Eyes::Sleepy, Eyes::Sparkly][eyes];
        }
        let mut nose = d.nose as usize;
        if ui.segmented("nose", "Nose", &["Carrot", "Button", "None"], &mut nose) {
            d.nose = [Nose::Carrot, Nose::Button, Nose::None][nose];
        }
        let mut g = d.glasses as usize;
        if ui.segmented("glasses", "Glasses", &["None", "Round", "Shades", "Stars"], &mut g) {
            d.glasses = [Glasses::None, Glasses::Round, Glasses::Shades, Glasses::Stars][g];
        }
        let mut arms = d.arms as usize;
        if ui.segmented("arms", "Arms", &["Sticks", "Mittens", "None"], &mut arms) {
            d.arms = [Arms::Sticks, Arms::Mittens, Arms::None][arms];
        }
        ui.swatches("mitt", "Mitten colour", &PALETTE, &mut d.mitten_color);
        let mut b = d.buttons as f32;
        if ui.slider("buttons", "Coal buttons", &mut b, 0.0, 5.0, |v| format!("{:.0}", v.round())) {
            d.buttons = b.round() as u8;
        }
        ui.toggle("cheeks", "Rosy cheeks", "", &mut d.cheeks);
        ui.swatches("tint", "Snow colour", &SNOW_TINTS, &mut d.snow_tint);
        let mut size = d.size as usize;
        if ui.segmented("size", "Size", &["Small", "Medium", "Large"], &mut size) {
            d.size = [BodySize::Small, BodySize::Medium, BodySize::Large][size];
        }
    });
    match ui.button_row("s.btns", &["Build one now", "Surprise me", "Save as favourite", "Melt all snowmen"], true) {
        Some(0) => actions.push(UiAction::Command(Command::BuildSnowman)),
        Some(1) => {
            let mut rng = crate::math::Rng::new((ui.st.time * 1000.0) as u64);
            let size = cfg.snowmen.design.size;
            cfg.snowmen.design = SnowmanDesign::random(&mut rng);
            cfg.snowmen.design.size = size;
        }
        Some(2) => {
            let n = cfg.snowmen.saved.len() + 1;
            cfg.snowmen.saved.push(NamedDesign { name: format!("Favourite {n}"), design: cfg.snowmen.design.clone() });
        }
        Some(3) => actions.push(UiAction::Command(Command::RemoveAllSnowmen)),
        _ => {}
    }
    if !cfg.snowmen.saved.is_empty() {
        ui.section("Saved designs");
        let mut apply = None;
        let mut delete = None;
        let saved = cfg.snowmen.saved.clone();
        ui.card("s.saved", |ui| {
            for (i, nd) in saved.iter().enumerate() {
                let row = Rect::new(ui.x, ui.y, ui.w, 48.0);
                if !ui.measuring {
                    ui.c.draw_text(&nd.name, Rect::new(row.x, row.y, row.w * 0.5, row.h), TextStyle::new(14.0, FontWeight::Medium), ui.t.text, Align::Start, Align::Center);
                }
                if ui.button_at(&format!("apply{i}"), "Use", Rect::new(row.right() - 150.0, row.y + 6.0, 70.0, 34.0), false) {
                    apply = Some(i);
                }
                if ui.button_at(&format!("del{i}"), "Delete", Rect::new(row.right() - 72.0, row.y + 6.0, 72.0, 34.0), false) {
                    delete = Some(i);
                }
                ui.y += 48.0;
            }
        });
        if let Some(i) = apply {
            cfg.snowmen.design = cfg.snowmen.saved[i].design.clone();
        }
        if let Some(i) = delete {
            cfg.snowmen.saved.remove(i);
        }
    }
    ui.section("Behaviour");
    ui.card("s.beh", |ui| {
        ui.toggle("idle", "Idle animations", "Blinking, waving and fluttering scarves", &mut cfg.snowmen.idle_animations);
        ui.toggle("auto", "Dress new snowmen automatically", "Stacked snowballs get a face and accessories", &mut cfg.snowmen.auto_decorate);
        let mut m = cfg.snowmen.max_snowmen as f32;
        if ui.slider("max", "Maximum snowmen", &mut m, 1.0, 50.0, |v| format!("{:.0}", v)) {
            cfg.snowmen.max_snowmen = m.round() as u32;
        }
    });
}

fn vehicle_preview(c: &mut dyn Canvas, kind: VehicleKind, center: Vec2, scale: f32, time: f32, color: Color) {
    let mut v = Vehicle {
        id: kind as u32 + 1,
        kind,
        surface: 0,
        x: center.x,
        y: center.y,
        dir: 1.0,
        v: 60.0,
        wheel: time * 6.0,
        load: if matches!(kind, VehicleKind::Truck | VehicleKind::Robot) { 9000.0 * scale * scale * 0.7 } else { 500.0 * scale * scale },
        state: VState::Driving,
        t: 0.0,
        age: time,
        scale,
        color: if kind == VehicleKind::Christmas { Color::hex(0xc8302f) } else { color },
        mini: false,
        vy: 0.0,
        chute: 0.0,
        tilt: 0.0,
        bob: (time * 9.0).sin() * 0.6 * scale,
        work_start: 0.0,
        work_end: 0.0,
        exit_x: 0.0,
        front_prev: 0.0,
        beep_t: 0.0,
        jingle_t: 0.0,
        exhaust_t: 0.0,
        blocked_by: None,
        finished_work: false,
        fall_t: 0.0,
        tour: Default::default(),
    };
    v.x = center.x;
    crate::render::vehicles::vehicle(c, &v, time, 1.0);
}

fn page_plows(ui: &mut Ui, cfg: &mut Config, actions: &mut Vec<UiAction>) {
    ui.title("Snowplows", "Little helpers that clear real snow");
    let vc = &mut cfg.vehicles;
    let kinds = [VehicleKind::Plow, VehicleKind::Bulldozer, VehicleKind::Snowblower, VehicleKind::Truck, VehicleKind::Christmas, VehicleKind::Robot, VehicleKind::Random];
    let cols = 4;
    let gap = 12.0;
    let cw = (ui.w - gap * (cols as f32 - 1.0)) / cols as f32;
    let ch = 124.0;
    let y0 = ui.y;
    for (i, k) in kinds.iter().enumerate() {
        let r = Rect::new(ui.x + (i % cols) as f32 * (cw + gap), y0 + (i / cols) as f32 * (ch + gap), cw, ch);
        let id = ui.id(&format!("veh{i}"));
        let (hov, _, clicked) = ui.interact(id, r);
        if clicked {
            vc.kind = *k;
        }
        let sel = vc.kind == *k;
        let a = ui.anim(
            id,
            if sel {
                1.0
            } else if hov {
                0.5
            } else {
                0.0
            },
            14.0,
        );
        if !ui.measuring {
            ui.c.fill_round_rect(r, 14.0, &Paint::Linear { start: v2(0.0, r.y), end: v2(0.0, r.bottom()), stops: Stops::two(Color::hex(0x1a2350), Color::hex(0x3d3a6e)) });
            ui.c.fill_round_rect(Rect::new(r.x, r.y + 76.0, r.w, 14.0), 0.0, &Paint::Solid(Color::hex(0xdfe5ff)));
            if *k == VehicleKind::Random {
                ui.c.draw_text("?", Rect::new(r.x, r.y + 14.0, r.w, 60.0), TextStyle::new(40.0, FontWeight::Bold), Color::rgba(1.0, 1.0, 1.0, 0.85), Align::Center, Align::Center);
            } else {
                let t = ui.st.time + i as f32;
                vehicle_preview(ui.c, *k, v2(r.center().x - 6.0, r.y + 78.0), 0.78, t, vc.color);
            }
            ui.c.draw_text(k.name(), Rect::new(r.x, r.y + 92.0, r.w, 28.0), TextStyle::new(13.0, FontWeight::Semibold), Color::WHITE, Align::Center, Align::Center);
            if a > 0.01 {
                ui.c.stroke_round_rect(r.inset(-2.0), 16.0, 2.5, &Paint::Solid(ui.t.accent.mul_alpha(a)));
            }
        }
    }
    ui.st.busy = true;
    ui.y = y0 + 2.0 * (ch + gap) + 6.0;
    ui.card("v.opts", |ui| {
        ui.toggle("auto", "Clear snow automatically", "A plow drives in when the ground gets deep", &mut vc.auto_clean);
        ui.slider("thr", "Start clearing at", &mut vc.threshold, 0.1, 1.0, |v| format!("{:.0}% full", v * 100.0));
        ui.slider("int", "At most every", &mut vc.min_interval_minutes, 0.5, 60.0, |v| format!("{v:.1} min"));
        ui.slider("spd", "Vehicle speed", &mut vc.speed, 0.3, 3.0, pct);
        ui.swatches("col", "Plow colour", &[0xf5b82e, 0xe8873a, 0xd93a3a, 0x5bb66d, 0x2f7dd1, 0x9b59d0, 0xe36fa8, 0x1b1e2b], &mut vc.color);
        ui.toggle("win", "Clear window tops too", "A mini plow parachutes onto snowy windows", &mut vc.clear_windows);
        ui.toggle("avoid", "Never flatten snowmen", "Plows stop, honk and back away", &mut vc.avoid_snowmen);
        ui.toggle("salt", "Salt trucks", "Some trucks spread salt that melts the snow", &mut vc.salt);
        ui.toggle("planes", "Snow-clearing planes", "When the snow reaches half the screen, planes drop snow-blasters, flame drops and salt", &mut vc.planes);
    });
    if ui.button("send", "Send a snowplow now", true) {
        actions.push(UiAction::Command(Command::SendPlow));
    }
}

fn page_wallpaper(ui: &mut Ui, cfg: &mut Config, ctx: &mut SettingsCtx, actions: &mut Vec<UiAction>) {
    ui.title("Wallpaper", "4K winter wallpapers for your desktop");
    let n = ctx.wallpapers.len();
    if n > 1 {
        let names: Vec<&str> = ctx.wallpapers.iter().map(|w| w.name).collect();
        let mut k = cfg.wallpaper_choice.min(n - 1);
        if ui.segmented("wpchoice", "Wallpaper", &names, &mut k) {
            cfg.wallpaper_choice = k;
        }
    }
    let chosen = ctx.wallpapers.get(cfg.wallpaper_choice.min(n.max(1) - 1)).copied();
    let r = ui.reserve(ui.w * 9.0 / 16.0);
    if !ui.measuring {
        ui.c.fill_round_rect(r.translate(v2(0.0, 4.0)), 16.0, &Paint::Solid(ui.t.shadow));
        if let Some(img) = chosen.and_then(|w| w.thumb) {
            ui.c.save();
            ui.c.clip_rect(r);
            ui.c.draw_image(img, r, 1.0);
            ui.c.restore();
        }
        ui.c.stroke_round_rect(r.inset(0.5), 14.0, 1.0, &Paint::Solid(ui.t.card_border));
    }
    if let Some(w) = chosen {
        ui.paragraph(w.about, 13.0);
    }
    ui.paragraph("Snowfall asks before changing your wallpaper and saves your current one first.", 12.5);
    ui.info("Status", if cfg.wallpaper.applied { "Winter wallpaper applied" } else { "Your own wallpaper" });
    let labels: &[&str] = if cfg.wallpaper.applied { &["Restore my wallpaper", "Apply this one"] } else { &["Apply this wallpaper"] };
    match ui.button_row("wp", labels, true) {
        Some(0) if cfg.wallpaper.applied => actions.push(UiAction::Command(Command::RestoreWallpaper)),
        Some(_) => actions.push(UiAction::Command(Command::ApplyWallpaper)),
        None => {}
    }
}

fn page_dock(ui: &mut Ui, cfg: &mut Config, ctx: &mut SettingsCtx, actions: &mut Vec<UiAction>) {
    ui.title("Liquid Glass Dock", "A floating, frosted glass dock — optional");
    if ctx.os_name == "macOS" {
        ui.paragraph("The companion dock is available on Windows. On macOS Snowfall respects the native Dock and never modifies it; snow still settles along the bottom of each screen.", 13.0);
    }
    let d = &mut cfg.dock;
    let r = ui.reserve(110.0);
    if !ui.measuring {
        // Mini preview of the dock.
        ui.c.fill_round_rect(
            r,
            16.0,
            &Paint::Linear { start: v2(r.x, r.y), end: v2(r.right(), r.bottom()), stops: Stops::list(&[(0.0, Color::hex(0x2a3d7a)), (0.5, Color::hex(0x5b4a86)), (1.0, Color::hex(0xc06a6a))]) },
        );
        let n = 7.0;
        let icon = 40.0;
        let w = n * (icon + 10.0) + 16.0;
        let pill = Rect::new(r.center().x - w * 0.5, r.center().y - 30.0, w, 60.0);
        ui.c.fill_round_rect(pill.translate(v2(0.0, 4.0)), 30.0, &Paint::Solid(Color::rgba(0.0, 0.0, 0.1, 0.25)));
        ui.c.fill_round_rect(pill, 30.0, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.22)));
        ui.c.stroke_round_rect(pill.inset(0.5), 30.0, 1.0, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.55)));
        let cols = [0x5b8cff, 0xffb347, 0x5ee3a1, 0xff6b9a, 0x9b8cff, 0x6cc4ff, 0xffd166];
        let mouse_x = if ui.input.mouse_valid && r.contains(ui.input.mouse) { ui.input.mouse.x } else { f32::MAX };
        for (i, col) in cols.iter().enumerate() {
            let cx = pill.x + 13.0 + icon * 0.5 + i as f32 * (icon + 10.0);
            let dist = (cx - mouse_x).abs();
            let mag = 1.0 + (d.magnification - 1.0) * (-dist * dist / 3000.0).exp();
            let s = icon * mag;
            let ir = Rect::new(cx - s * 0.5, pill.bottom() - 10.0 - s, s, s);
            ui.c.fill_round_rect(ir, s * 0.24, &Paint::Linear { start: v2(0.0, ir.y), end: v2(0.0, ir.bottom()), stops: Stops::two(Color::hex(*col).lighten(0.25), Color::hex(*col)) });
        }
        ui.st.busy = true;
    }
    ui.card("d.opts", |ui| {
        ui.toggle("on", "Show the dock", "Restores your normal desktop when off", &mut d.enabled);
        ui.slider("size", "Icon size", &mut d.icon_size, 32.0, 96.0, |v| format!("{v:.0} px"));
        ui.slider("mag", "Magnification", &mut d.magnification, 1.0, 2.2, |v| format!("{:.1}×", v));
        ui.toggle("hide", "Hide automatically", "Slides away until the pointer reaches the bottom edge", &mut d.auto_hide);
        ui.toggle("snow", "Snow on the dock", "", &mut d.snow_on_dock);
        ui.toggle("run", "Show running apps", "", &mut d.show_running);
    });
    ui.section("Pinned apps");
    let pinned: Vec<PinnedApp> = d.pinned.clone().unwrap_or_default();
    let mut remove = None;
    let mut up = None;
    ui.card("d.pins", |ui| {
        if pinned.is_empty() {
            ui.paragraph("Default apps are pinned the first time the dock is shown.", 12.5);
        }
        for (i, p) in pinned.iter().enumerate() {
            let row = Rect::new(ui.x, ui.y, ui.w, 46.0);
            if !ui.measuring {
                ui.c.draw_text(&p.name, Rect::new(row.x, row.y, row.w - 180.0, row.h), TextStyle::new(14.0, FontWeight::Medium), ui.t.text, Align::Start, Align::Center);
            }
            if i > 0 && ui.button_at(&format!("up{i}"), "Move up", Rect::new(row.right() - 176.0, row.y + 6.0, 90.0, 34.0), false) {
                up = Some(i);
            }
            if ui.button_at(&format!("rm{i}"), "Remove", Rect::new(row.right() - 80.0, row.y + 6.0, 80.0, 34.0), false) {
                remove = Some(i);
            }
            ui.y += 46.0;
        }
    });
    if let Some(list) = d.pinned.as_mut() {
        if let Some(i) = remove {
            list.remove(i);
        }
        if let Some(i) = up {
            list.swap(i, i - 1);
        }
    }
    match ui.button_row("d.btns", &["Add an app…", "Reset pinned apps"], false) {
        Some(0) => actions.push(UiAction::AddDockApp),
        Some(1) => actions.push(UiAction::ResetDockPins),
        _ => {}
    }
    ui.paragraph("Tip: drag icons in the dock to reorder them, right-click an icon for more options.", 12.5);
}

fn page_performance(ui: &mut Ui, cfg: &mut Config, ctx: &mut SettingsCtx) {
    ui.title("Performance", "Lightweight enough to leave running");
    let pf = &mut cfg.performance;
    ui.card("pf.opts", |ui| {
        let mut fps = match pf.fps {
            30 => 0,
            60 => 1,
            _ => 2,
        };
        if ui.segmented("fps", "Frame rate limit", &["30", "60", "120"], &mut fps) {
            pf.fps = [30, 60, 120][fps];
        }
        let mut bm = pf.battery_mode as usize;
        if ui.segmented("bat", "Battery saver mode", &["Automatic", "Always", "Never"], &mut bm) {
            pf.battery_mode = [BatteryMode::Auto, BatteryMode::Always, BatteryMode::Never][bm];
        }
        ui.toggle("adapt", "Adaptive quality", "Fewer particles when frames get expensive", &mut pf.adaptive_quality);
        ui.toggle("full", "Pause over fullscreen apps", "Games and videos stay snow-free", &mut pf.pause_on_fullscreen);
        ui.toggle("load", "Back off under heavy system load", "", &mut pf.reduce_under_load);
        let mut mp = pf.max_particles as f32;
        if ui.slider("max", "Maximum falling flakes", &mut mp, 500.0, 20000.0, |v| format!("{:.0}", v)) {
            pf.max_particles = mp as u32;
        }
        ui.toggle("show", "Show frame statistics on screen", "", &mut pf.show_fps);
    });
    ui.section("Measured right now");
    ui.card("pf.live", |ui| {
        ui.info("Frame rate", &format!("{:.1} fps", ctx.stats.fps));
        ui.info("CPU time per frame", &format!("{:.2} ms average · {:.2} ms p95", ctx.stats.avg_ms, ctx.stats.p95_ms));
        ui.info("Simulation / drawing", &format!("{:.2} ms / {:.2} ms", ctx.stats.sim_ms, ctx.stats.render_ms));
        ui.info("Snowfall process CPU", &format!("{:.1}% of all cores", ctx.stats.cpu_percent));
        ui.info("Falling flakes", &format!("{}", ctx.stats.flakes));
        ui.info("Adaptive quality", &pct(ctx.stats.quality));
        ui.info("Monitors", &format!("{}", ctx.stats.monitors));
    });
    ui.paragraph("Snowfall pauses completely while the computer is locked, asleep or the display is off, and drops to a slow heartbeat when nothing is moving.", 12.5);
}

fn page_general(ui: &mut Ui, cfg: &mut Config, actions: &mut Vec<UiAction>) {
    ui.title("General", "Startup, appearance and sound");
    ui.card("g.main", |ui| {
        let mut startup = cfg.general.start_with_system;
        if ui.toggle("startup", "Start with the computer", "Uses your per-user startup list — no admin rights", &mut startup) {
            actions.push(UiAction::Command(Command::ToggleStartup));
        }
        let mut th = cfg.general.theme as usize;
        if ui.segmented("theme", "Appearance", &["System", "Light", "Dark"], &mut th) {
            cfg.general.theme = [ThemePref::System, ThemePref::Light, ThemePref::Dark][th];
        }
        ui.toggle("quit", "Snow falls away when quitting", "", &mut cfg.general.quit_animation);
    });
    ui.section("Sound");
    let a = &mut cfg.audio;
    ui.card("g.audio", |ui| {
        ui.toggle("on", "Sound effects", "Off by default · dog barks are real recordings", &mut a.enabled);
        ui.slider("master", "Master volume", &mut a.master, 0.0, 1.0, pct);
        ui.slider("wind", "Winter wind", &mut a.wind, 0.0, 1.0, pct);
        ui.slider("crunch", "Snow crunch", &mut a.crunch, 0.0, 1.0, pct);
        ui.slider("roll", "Snowball rolling", &mut a.rolling, 0.0, 1.0, pct);
        ui.slider("sm", "Snowman assembly", &mut a.snowman, 0.0, 1.0, pct);
        ui.slider("eng", "Snowplow engine", &mut a.engine, 0.0, 1.0, pct);
        ui.slider("dog", "Dog", &mut a.dog, 0.0, 1.0, pct);
        ui.slider("tools", "Heat, frost & drips", &mut a.tools, 0.0, 1.0, pct);
    });
    ui.section("Restore");
    match ui.button_row("g.reset", &["Restore my desktop", "Reset all settings", "Open data folder"], false) {
        Some(0) => actions.push(UiAction::RestoreEverything),
        Some(1) => actions.push(UiAction::ResetSettings),
        Some(2) => actions.push(UiAction::OpenDataFolder),
        _ => {}
    }
    ui.paragraph("Restore my desktop puts your original wallpaper back, hides the dock and removes Snowfall from startup.", 12.5);
}

fn page_about(ui: &mut Ui, ctx: &mut SettingsCtx, actions: &mut Vec<UiAction>) {
    ui.title("About Snowfall", &format!("Version {} for {}", ctx.version, ctx.os_name));
    ui.card("a.main", |ui| {
        ui.paragraph("Snowfall turns your real desktop into a living winter: snow piles on the windows you actually use, slides off when you drag them, melts into water when it warms up and freezes into icicles when it gets cold. Build snowmen, throw snowballs and watch tiny plows clear the drifts.", 13.5);
    });
    ui.section("Privacy");
    ui.card("a.privacy", |ui| {
        ui.paragraph("• Works completely offline. No accounts, no telemetry, no network access.", 13.0);
        ui.paragraph("• Reads only the position and size of visible windows — never titles, contents or keystrokes, and never captures the screen.", 13.0);
        ui.paragraph("• Settings stay in your user profile. Nothing is modified outside it except the wallpaper and startup entry you explicitly choose.", 13.0);
    });
    ui.section("Made with");
    ui.card("a.credits", |ui| {
        ui.info("Language", "Rust");
        ui.info("Windows graphics", "Direct2D · DirectComposition");
        ui.info("macOS graphics", "AppKit · CoreGraphics");
        ui.info("Artwork and sounds", "Original, generated by Snowfall");
        ui.info("Licence", "MIT");
    });
    if ui.button("data", "Open data folder", false) {
        actions.push(UiAction::OpenDataFolder);
    }
}
