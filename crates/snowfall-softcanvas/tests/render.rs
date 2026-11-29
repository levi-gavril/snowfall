//! Renders simulated scenes headlessly. Images are written to
//! `target/render-tests/` for visual inspection; assertions check that
//! the renderer produced sensible, non-empty output with correct occlusion.

use snowfall_core::canvas::{Canvas, ImageData, Paint, Stops};
use snowfall_core::config::Config;
use snowfall_core::math::{v2, Color, Rect};
use snowfall_core::render::{atlas, RenderOptions, SceneRenderer};
use snowfall_core::snowman::{Hat, SnowmanDesign};
use snowfall_core::surfaces::{MonitorInfo, SurfaceKind, WindowInfo};
use snowfall_core::vehicles::VehicleKind;
use snowfall_core::weather::WeatherPreset;
use snowfall_core::world::World;
use snowfall_softcanvas::SoftCanvas;

const W: f32 = 1600.0;
const H: f32 = 900.0;

fn out_dir() -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/render-tests");
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn windows() -> Vec<WindowInfo> {
    vec![
        WindowInfo { id: 7, rect: Rect::new(0.0, H - 48.0, W, 48.0), kind: SurfaceKind::Taskbar, dormant: false },
        WindowInfo { id: 1, rect: Rect::new(160.0, 330.0, 720.0, 420.0), kind: SurfaceKind::Window, dormant: false },
        WindowInfo { id: 2, rect: Rect::new(640.0, 190.0, 760.0, 420.0), kind: SurfaceKind::Window, dormant: false },
    ]
}

/// Desktop background with fake application windows (what the overlay sits on).
fn desktop(c: &mut SoftCanvas, wins: &[WindowInfo]) {
    c.fill_rect(
        Rect::new(0.0, 0.0, W, H),
        &Paint::Linear { start: v2(0.0, 0.0), end: v2(0.0, H), stops: Stops::list(&[(0.0, Color::hex(0x0d1430)), (0.6, Color::hex(0x27305e)), (1.0, Color::hex(0x463a6b))]) },
    );
    for w in wins.iter().rev() {
        let (body, bar) = match w.kind {
            SurfaceKind::Taskbar => (Color::hex(0x1c1f2b), Color::hex(0x1c1f2b)),
            _ => (Color::hex(0xf4f5f8), Color::hex(0xdde1ea)),
        };
        c.fill_round_rect(w.rect.translate(v2(0.0, 6.0)), 10.0, &Paint::Solid(Color::rgba(0.0, 0.0, 0.0, 0.25)));
        c.fill_round_rect(w.rect, 8.0, &Paint::Solid(body));
        if w.kind == SurfaceKind::Window {
            c.fill_round_rect(Rect::new(w.rect.x, w.rect.y, w.rect.w, 34.0), 8.0, &Paint::Solid(bar));
            for k in 0..6 {
                c.fill_round_rect(Rect::new(w.rect.x + 24.0, w.rect.y + 60.0 + k as f32 * 36.0, w.rect.w * (0.4 + (k % 3) as f32 * 0.15), 14.0), 7.0, &Paint::Solid(Color::hex(0xc9cfdc)));
            }
        }
    }
}

fn render_scene(world: &World, wins: &[WindowInfo], name: &str) -> SoftCanvas {
    let mut overlay = SoftCanvas::new(W as u32, H as u32);
    let atlas_img = overlay.add_image(&atlas::build_atlas());
    let mut r = SceneRenderer::new();
    r.render(&mut overlay, world, Rect::new(0.0, 0.0, W, H), &RenderOptions { alpha: 1.0, atlas: atlas_img, overlay_text: None, weather_fx: true, hints: true, occlusion: true });

    let mut composite = SoftCanvas::new(W as u32, H as u32);
    desktop(&mut composite, wins);
    let data = ImageData { width: W as u32, height: H as u32, rgba: overlay.pixmap.data().to_vec() };
    let id = composite.add_image(&data);
    composite.draw_image(id, Rect::new(0.0, 0.0, W, H), 1.0);
    composite.save_png(&out_dir().join(format!("{name}.png"))).unwrap();
    overlay
}

fn world(preset: WeatherPreset) -> World {
    let mut cfg = Config::default();
    cfg.weather = preset;
    cfg.vehicles.auto_clean = false;
    let mut w = World::new(cfg, 3);
    w.set_monitors(&[MonitorInfo { id: 1, rect: Rect::new(0.0, 0.0, W, H), work: Rect::new(0.0, 0.0, W, H - 48.0), scale: 1.0 }]);
    w
}

fn simulate(w: &mut World, wins: &[WindowInfo], seconds: f32) {
    for _ in 0..(seconds * 60.0) as usize {
        w.sync_windows(wins);
        w.step(1.0 / 60.0);
    }
}

fn alpha_at(c: &SoftCanvas, x: u32, y: u32) -> u8 {
    c.pixmap.pixel(x, y).map(|p| p.alpha()).unwrap_or(0)
}

#[test]
fn heavy_snow_scene() {
    let wins = windows();
    let mut w = world(WeatherPreset::Heavy);
    simulate(&mut w, &wins, 240.0);
    w.spawn_snowman(v2(420.0, 330.0), SnowmanDesign::default());
    w.spawn_snowman(v2(1180.0, H - 48.0), SnowmanDesign { hat: Hat::Santa, hat_color: Color::hex(0xd93a3a), ..SnowmanDesign::default() });
    w.spawn_snowman(
        v2(980.0, 190.0),
        SnowmanDesign {
            hat: Hat::Beanie,
            hat_color: Color::hex(0x2f7dd1),
            expression: snowfall_core::snowman::Expression::Grin,
            glasses: snowfall_core::snowman::Glasses::Round,
            ..SnowmanDesign::default()
        },
    );
    w.spawn_snowball(v2(300.0, 600.0), 18.0, v2(0.0, 0.0));
    simulate(&mut w, &wins, 2.0);
    assert!(w.dispatch_vehicle(Some(VehicleKind::Plow)));
    simulate(&mut w, &wins, 3.5);
    let overlay = render_scene(&w, &wins, "heavy");
    // Snow must be visible on the uncovered part of window 1's top edge…
    let s1 = w.surface(1).unwrap();
    let x = 200;
    let h = s1.hf.height_at(x as f32 - s1.rect.x);
    assert!(h > 2.0, "expected a snow pile on window 1, height {h}");
    let y = (s1.rect.y - h * 0.5) as u32;
    assert!(alpha_at(&overlay, x, y) > 128, "snow pile should be opaque");
    // …but nothing is drawn inside the area of window 2 (occluder) except
    // falling flakes; check a pixel well inside window 2 is mostly clear.
    let mut clear = 0;
    for k in 0..40 {
        if alpha_at(&overlay, 1000 + k * 3, 400) < 40 {
            clear += 1;
        }
    }
    assert!(clear > 30, "window 2 interior should be mostly transparent ({clear}/40)");
}

#[test]
fn frozen_morning_scene() {
    let wins = windows();
    let mut w = world(WeatherPreset::FrozenMorning);
    // Pre-fill some snow so icicles show.
    simulate(&mut w, &wins, 5.0);
    for s in w.surfaces.iter_mut() {
        for (i, h) in s.hf.h.iter_mut().enumerate() {
            *h = 10.0 + ((i as f32) * 0.07).sin() * 4.0;
        }
    }
    simulate(&mut w, &wins, 3.0);
    render_scene(&w, &wins, "frozen-morning");
}

#[test]
fn magical_christmas_scene() {
    let wins = windows();
    let mut w = world(WeatherPreset::MagicalChristmas);
    simulate(&mut w, &wins, 120.0);
    w.dispatch_vehicle(Some(VehicleKind::Christmas));
    simulate(&mut w, &wins, 4.0);
    render_scene(&w, &wins, "magical-christmas");
}

#[test]
fn vehicle_and_snowman_gallery() {
    let mut c = SoftCanvas::new(1500, 520);
    c.fill_rect(Rect::new(0.0, 0.0, 1500.0, 520.0), &Paint::vertical(0.0, 520.0, Color::hex(0x1a2350), Color::hex(0x3d3a6e)));
    let mut w = world(WeatherPreset::Gentle);
    w.snowing = false;
    let kinds = VehicleKind::ALL;
    for (i, k) in kinds.iter().enumerate() {
        w.dispatch_vehicle(Some(*k));
        let v = w.vehicles.last_mut().unwrap();
        v.x = 130.0 + i as f32 * 240.0;
        v.y = 200.0;
        v.dir = 1.0;
        v.scale = 1.6;
        v.load = if matches!(k, VehicleKind::Truck | VehicleKind::Robot) { 6000.0 * 2.56 } else { 800.0 };
        snowfall_core::render::vehicles::vehicle(&mut c, v, 0.3, 1.0);
    }
    let designs = [
        SnowmanDesign::default(),
        SnowmanDesign { hat: Hat::Santa, hat_color: Color::hex(0xd93a3a), expression: snowfall_core::snowman::Expression::Grin, ..Default::default() },
        SnowmanDesign { hat: Hat::Beanie, hat_color: Color::hex(0x5bb66d), glasses: snowfall_core::snowman::Glasses::Shades, arms: snowfall_core::snowman::Arms::Mittens, ..Default::default() },
        SnowmanDesign {
            hat: Hat::None,
            eyes: snowfall_core::snowman::Eyes::Sparkly,
            glasses: snowfall_core::snowman::Glasses::Stars,
            expression: snowfall_core::snowman::Expression::Surprised,
            scarf_color: Color::hex(0x9b59d0),
            ..Default::default()
        },
        SnowmanDesign { hat: Hat::TopHat, hat_color: Color::hex(0x5a5fd6), expression: snowfall_core::snowman::Expression::Wink, eyes: snowfall_core::snowman::Eyes::Buttons, ..Default::default() },
        SnowmanDesign {
            hat: Hat::Beanie,
            hat_color: Color::hex(0xe36fa8),
            expression: snowfall_core::snowman::Expression::Grumpy,
            eyes: snowfall_core::snowman::Eyes::Sleepy,
            scarf: false,
            ..Default::default()
        },
    ];
    for (i, d) in designs.iter().enumerate() {
        let mut sm = snowfall_core::snowman::Snowman::new(vec![42.0, 31.0, 22.0], d.clone(), i as u32 * 7 + 1);
        sm.since_built = 5.0;
        snowfall_core::render::snowman::snowman(&mut c, v2(130.0 + i as f32 * 240.0, 500.0), &sm, 0.0, 1.0);
    }
    c.save_png(&out_dir().join("gallery.png")).unwrap();
}
