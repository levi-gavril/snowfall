//! How the snow itself is drawn: broken snow shows crumbs only where it
//! was really broken (not when a window just carries its snow along), the
//! crumbs settle away, and crystal facets flash near the pointer.

use snowfall_core::canvas::{Align, Canvas, ImageId, Paint, Path, Sprite, TextStyle};
use snowfall_core::config::Config;
use snowfall_core::math::{v2, Color, Rect, Vec2};
use snowfall_core::particles::sprite;
use snowfall_core::render::{atlas, RenderOptions, SceneRenderer};
use snowfall_core::surfaces::{MonitorInfo, SurfaceKind, WindowInfo};
use snowfall_core::weather::WeatherPreset;
use snowfall_core::world::World;

const SHELF: u64 = 10;

/// A canvas that only remembers which atlas sprites were drawn, and where.
#[derive(Default)]
struct Tally {
    sprites: Vec<(u8, Rect)>,
}

impl Tally {
    fn count(&self, kinds: &[u8]) -> usize {
        self.sprites.iter().filter(|(k, _)| kinds.contains(k)).count()
    }
}

impl Canvas for Tally {
    fn save(&mut self) {}
    fn restore(&mut self) {}
    fn translate(&mut self, _d: Vec2) {}
    fn scale(&mut self, _sx: f32, _sy: f32) {}
    fn rotate(&mut self, _r: f32) {}
    fn clip_rect(&mut self, _r: Rect) {}
    fn push_opacity(&mut self, _a: f32) {}
    fn clear_rect(&mut self, _r: Rect) {}
    fn fill_rect(&mut self, _r: Rect, _p: &Paint) {}
    fn fill_round_rect(&mut self, _r: Rect, _radius: f32, _p: &Paint) {}
    fn stroke_round_rect(&mut self, _r: Rect, _radius: f32, _w: f32, _p: &Paint) {}
    fn fill_ellipse(&mut self, _c: Vec2, _rx: f32, _ry: f32, _p: &Paint) {}
    fn stroke_ellipse(&mut self, _c: Vec2, _rx: f32, _ry: f32, _w: f32, _p: &Paint) {}
    fn fill_path(&mut self, _path: &Path, _p: &Paint) {}
    fn stroke_path(&mut self, _path: &Path, _w: f32, _p: &Paint) {}
    fn line(&mut self, _a: Vec2, _b: Vec2, _w: f32, _p: &Paint) {}
    fn draw_image(&mut self, _img: ImageId, _dst: Rect, _o: f32) {}
    fn draw_sprites(&mut self, _atlas: ImageId, sprites: &[Sprite]) {
        let cell = atlas::CELL as f32;
        for s in sprites {
            let idx = (s.src.y / cell) as u32 * atlas::COLS + (s.src.x / cell) as u32;
            self.sprites.push((idx as u8, s.dst));
        }
    }
    fn draw_text(&mut self, _t: &str, _r: Rect, _s: TextStyle, _c: Color, _h: Align, _v: Align) {}
    fn measure_text(&mut self, _t: &str, _s: TextStyle) -> Vec2 {
        Vec2::ZERO
    }
}

/// A window with an even shelf of settled snow (density `d`) and no
/// snowfall. The simulation is not stepped any further: tests change the
/// snow by hand and only advance the clock the renderer watches.
fn shelf_world(d: f32) -> World {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Gentle;
    cfg.snowing = false;
    cfg.vehicles.auto_clean = false;
    let mut w = World::new(cfg, 5);
    w.set_monitors(&[MonitorInfo { id: 1, rect: Rect::new(0.0, 0.0, 1920.0, 1080.0), work: Rect::new(0.0, 0.0, 1920.0, 1032.0), scale: 1.0 }]);
    w.snowing = false;
    let wins = [
        WindowInfo { id: 7, rect: Rect::new(0.0, 1032.0, 1920.0, 48.0), kind: SurfaceKind::Taskbar, dormant: false },
        WindowInfo { id: SHELF, rect: Rect::new(300.0, 500.0, 400.0, 300.0), kind: SurfaceKind::Window, dormant: false },
    ];
    for _ in 0..5 {
        w.sync_windows(&wins);
        w.step(1.0 / 60.0);
    }
    w.flakes.clear();
    w.debris.clear();
    let si = w.surface_index(SHELF).expect("shelf");
    let s = &mut w.surfaces[si];
    s.ensure_thermal(-6.0);
    for i in 0..s.hf.len() {
        s.hf.h[i] = 30.0 + 6.0 * (i as f32 * 0.3).sin();
        s.hf.d[i] = d;
        s.water.h[i] = 0.0;
        s.temp[i] = -6.0;
        s.prints[i] = 0.0;
    }
    w
}

/// Advance the watched clock by one frame and draw it.
fn frame(r: &mut SceneRenderer, w: &mut World) -> Tally {
    w.time += 1.0 / 60.0;
    let mut t = Tally::default();
    let o = RenderOptions { alpha: 1.0, atlas: 0, overlay_text: None, weather_fx: false, hints: false, occlusion: true };
    r.render(&mut t, w, Rect::new(0.0, 0.0, 1920.0, 1080.0), &o);
    t
}

const BROKEN: [u8; 3] = [atlas::CRUMB, atlas::GRAIN, atlas::LUMP];

#[test]
fn broken_snow_crumbles_and_then_settles() {
    let mut w = shelf_world(0.45);
    let mut r = SceneRenderer::new();
    frame(&mut r, &mut w);
    assert_eq!(frame(&mut r, &mut w).count(&BROKEN), 0, "untouched snow shows no crumbs");
    // Knock a stretch of the packed snow off in one frame (a fast push).
    let si = w.surface_index(SHELF).unwrap();
    for i in 40..60 {
        w.surfaces[si].hf.h[i] = 8.0;
    }
    let t = frame(&mut r, &mut w);
    let clods = t.count(&[atlas::CRUMB]);
    assert!(clods > 0, "packed snow breaks into clods");
    // They lie on the broken stretch, not elsewhere on the shelf.
    let (x0, x1) = (300.0 + 38.0 * 4.0, 300.0 + 62.0 * 4.0);
    for (k, dst) in t.sprites.iter() {
        if BROKEN.contains(k) {
            let cx = dst.x + dst.w * 0.5;
            assert!((x0..x1).contains(&cx), "crumb at x={cx} is off the break");
        }
    }
    // A few seconds later the crumbs are gone.
    let mut last = clods;
    for _ in 0..300 {
        last = frame(&mut r, &mut w).count(&BROKEN);
    }
    assert_eq!(last, 0, "crumbs fade within seconds");
}

#[test]
fn powder_spills_grains_instead_of_clods() {
    let mut w = shelf_world(0.08);
    let mut r = SceneRenderer::new();
    frame(&mut r, &mut w);
    let si = w.surface_index(SHELF).unwrap();
    for i in 40..60 {
        w.surfaces[si].hf.h[i] = 8.0;
    }
    let t = frame(&mut r, &mut w);
    assert!(t.count(&[atlas::GRAIN]) > 0, "powder spills as grains");
    assert_eq!(t.count(&[atlas::CRUMB, atlas::LUMP]), 0, "powder has no strength to break into clods");
}

#[test]
fn a_moving_window_carries_its_snow_without_crumbling() {
    let mut w = shelf_world(0.45);
    let mut r = SceneRenderer::new();
    frame(&mut r, &mut w);
    // The window moves two cells to the right and its snow goes with it.
    let si = w.surface_index(SHELF).unwrap();
    let s = &mut w.surfaces[si];
    s.rect.x += 8.0;
    s.hf.h.rotate_right(2);
    assert_eq!(frame(&mut r, &mut w).count(&BROKEN), 0);
}

#[test]
fn crystal_facets_flash_near_the_pointer() {
    let mut w = shelf_world(0.08);
    let mut r = SceneRenderer::new();
    let glints = [sprite::GLINT, sprite::STAR, atlas::PRISM];
    w.set_cursor(None);
    let without = frame(&mut r, &mut w).count(&glints);
    // Sweep the pointer over the snow: different facets light up.
    let mut seen = 0;
    let mut most = 0;
    for k in 0..40 {
        w.set_cursor(Some(v2(320.0 + k as f32 * 9.0, 430.0)));
        let n = frame(&mut r, &mut w).count(&glints);
        seen += n;
        most = most.max(n);
    }
    assert!(most > without + 3, "the pointer makes facets flash ({most} vs {without})");
    assert!(seen > 40 * without, "facets keep flashing as the pointer moves");
}
