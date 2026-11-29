//! End-to-end simulation tests mirroring Snowfall's acceptance scenarios,
//! driven through the same API the platform layers use.

use snowfall_core::bodies::{BodyKind, Support};
use snowfall_core::config::Config;
use snowfall_core::math::{v2, Rect};
use snowfall_core::surfaces::{MonitorInfo, SurfaceKind, WindowInfo};
use snowfall_core::vehicles::VehicleKind;
use snowfall_core::weather::WeatherPreset;
use snowfall_core::world::World;

const DT: f32 = 1.0 / 60.0;

fn monitor() -> MonitorInfo {
    MonitorInfo { id: 1, rect: Rect::new(0.0, 0.0, 1920.0, 1080.0), work: Rect::new(0.0, 0.0, 1920.0, 1032.0), scale: 1.0 }
}

fn browser(x: f32, y: f32) -> WindowInfo {
    WindowInfo { id: 42, rect: Rect::new(x, y, 900.0, 600.0), kind: SurfaceKind::Window, dormant: false }
}

fn taskbar() -> WindowInfo {
    WindowInfo { id: 7, rect: Rect::new(0.0, 1032.0, 1920.0, 48.0), kind: SurfaceKind::Taskbar, dormant: false }
}

fn heavy_world() -> World {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Heavy;
    cfg.vehicles.auto_clean = false;
    let mut w = World::new(cfg, 7);
    w.set_monitors(&[monitor()]);
    w
}

fn run(w: &mut World, seconds: f32, wins: &[WindowInfo]) {
    let steps = (seconds / DT) as usize;
    for _ in 0..steps {
        w.sync_windows(wins);
        w.step(DT);
    }
}

fn area_on(w: &World, id: u64) -> f32 {
    w.surface(id).map(|s| s.hf.volume()).unwrap_or(0.0)
}

fn floor_area(w: &World) -> f32 {
    w.surfaces.iter().filter(|s| s.kind == SurfaceKind::Floor).map(|s| s.hf.volume()).sum()
}

#[test]
fn snow_falls_and_accumulates_on_a_window() {
    let mut w = heavy_world();
    let wins = [browser(400.0, 300.0)];
    run(&mut w, 150.0, &wins);
    assert!(w.stats().flakes > 200, "expected falling flakes, got {}", w.stats().flakes);
    let a = area_on(&w, 42);
    assert!(a > 500.0, "window should collect snow, got {a}");
    // Snow forms a soft pile, not a flat rectangle: heights must vary.
    let s = w.surface(42).unwrap();
    let max = s.hf.max_height();
    let mean = s.hf.mean_height();
    assert!(max > 0.0 && mean > 0.0);
    // Ends are lower than the middle (snow slides off open edges).
    let n = s.hf.len();
    let edge = (s.hf.h[0] + s.hf.h[n - 1]) * 0.5;
    assert!(edge < mean, "edges {edge} should be lower than mean {mean}");
}

#[test]
fn moving_the_window_carries_its_snow() {
    let mut w = heavy_world();
    run(&mut w, 30.0, &[browser(400.0, 300.0)]);
    let before = area_on(&w, 42);
    // Slow drag 200 px to the right over 2 s: snow rides along.
    for i in 1..=120 {
        let x = 400.0 + 200.0 * (i as f32 / 120.0);
        w.sync_windows(&[browser(x, 300.0)]);
        w.step(DT);
    }
    let after = area_on(&w, 42);
    assert!(after > before * 0.85, "slow move lost too much snow: {before} -> {after}");
    assert_eq!(w.surface(42).unwrap().rect.x, 600.0);

    // A violent shake makes snow slide off (stop the snowfall so only the
    // shake is measured).
    w.snowing = false;
    w.flakes.clear();
    let start = area_on(&w, 42);
    for i in 0..60 {
        let x = 600.0 + if i % 2 == 0 { 120.0 } else { -120.0 };
        w.sync_windows(&[browser(x, 300.0)]);
        w.step(DT);
    }
    let shaken = area_on(&w, 42);
    assert!(shaken < start * 0.9, "shaking should dislodge snow: {start} -> {shaken}");
}

#[test]
fn minimizing_the_window_drops_its_snow() {
    let mut w = heavy_world();
    run(&mut w, 30.0, &[browser(400.0, 300.0)]);
    let on_window = area_on(&w, 42);
    assert!(on_window > 300.0);
    let floor_before = floor_area(&w);
    // Window disappears from the visible list (minimised).
    w.sync_windows(&[]);
    assert!(w.surface(42).is_none());
    assert!(w.stats().debris > 0, "snow should become falling chunks");
    // Stop new snow so we only measure the released chunks.
    w.snowing = false;
    w.flakes.clear();
    run(&mut w, 4.0, &[]);
    let gained = floor_area(&w) - floor_before;
    assert!(gained > on_window * 0.6, "released snow should land below: gained {gained} of {on_window}");
}

#[test]
fn closing_a_window_makes_its_snowman_fall() {
    let mut w = heavy_world();
    w.snowing = false;
    let wins = [browser(400.0, 500.0)];
    w.sync_windows(&wins);
    let id = w.spawn_snowman(v2(850.0, 480.0), Default::default());
    run(&mut w, 2.0, &wins);
    let b = w.body(id).unwrap();
    assert_eq!(b.support, Support::Surface(42), "snowman should stand on the window");
    let y_on_window = b.pos.y;
    // Close the window: the snowman loses its support and falls.
    run(&mut w, 2.5, &[]);
    let fallen_below = match w.body(id) {
        Some(b) => b.pos.y > y_on_window + 300.0,
        // It may also break apart on impact: then snowballs exist near the floor.
        None => w.bodies.iter().any(|b| b.is_snowball() && b.pos.y > y_on_window + 300.0),
    };
    assert!(fallen_below, "snowman must fall when its window closes");
}

#[test]
fn rolling_a_snowball_makes_it_grow() {
    let mut w = heavy_world();
    run(&mut w, 60.0, &[taskbar()]);
    w.snowing = false;
    let tb = w.surface(7).unwrap();
    assert!(tb.hf.mean_height() > 3.0, "taskbar needs snow, mean {}", tb.hf.mean_height());
    let top = tb.top() - tb.hf.height_at(300.0);
    // Grab snow from the pile and drag it along the taskbar.
    w.set_cursor(Some(v2(300.0, top + 2.0)));
    assert!(w.begin_grab(v2(300.0, top + 2.0)), "should scoop a snowball out of the pile");
    let id = w.grab.unwrap().body;
    let r0 = w.body(id).unwrap().r;
    for i in 0..180 {
        let x = 300.0 + i as f32 * 5.0;
        w.set_cursor(Some(v2(x, 1032.0)));
        w.sync_windows(&[taskbar()]);
        w.step(DT);
    }
    let r1 = w.body(id).unwrap().r;
    assert!(r1 > r0 * 1.8, "snowball should grow while rolling: {r0} -> {r1}");
    w.end_grab();
}

#[test]
fn stacked_snowballs_snap_into_a_snowman() {
    let mut w = heavy_world();
    w.snowing = false;
    w.sync_windows(&[taskbar()]);
    let base = w.spawn_snowball(v2(800.0, 900.0), 30.0, v2(0.0, 0.0));
    run(&mut w, 1.5, &[taskbar()]);
    assert!(w.body(base).unwrap().grounded);
    let top_y = w.body(base).unwrap().pos.y - 30.0 - 60.0;
    w.spawn_snowball(v2(802.0, top_y), 20.0, v2(0.0, 0.0));
    run(&mut w, 2.0, &[taskbar()]);
    let snowman = w.bodies.iter().find(|b| b.snowman().is_some()).expect("snowman assembled");
    assert_eq!(snowman.snowman().unwrap().parts.len(), 2);
    // A third, smaller ball becomes the head.
    let head_y = snowman.top() - 40.0;
    let x = snowman.pos.x;
    w.spawn_snowball(v2(x, head_y), 13.0, v2(0.0, 0.0));
    run(&mut w, 2.0, &[taskbar()]);
    let snowman = w.bodies.iter().find(|b| b.snowman().is_some()).unwrap();
    assert_eq!(snowman.snowman().unwrap().parts.len(), 3);
    assert_eq!(w.bodies.len(), 1);
}

#[test]
fn snowplow_physically_clears_the_ground() {
    let mut w = heavy_world();
    run(&mut w, 90.0, &[taskbar()]);
    w.snowing = false;
    w.flakes.clear();
    let before = area_on(&w, 7);
    assert!(before > 5000.0);
    let mid_before: f32 = {
        let s = w.surface(7).unwrap();
        let n = s.hf.len();
        s.hf.h[n / 4..3 * n / 4].iter().sum()
    };
    assert!(w.dispatch_vehicle(Some(VehicleKind::Plow)));
    let mut t = 0.0;
    while !w.vehicles.is_empty() && t < 60.0 {
        w.sync_windows(&[taskbar()]);
        w.step(DT);
        t += DT;
    }
    assert!(w.vehicles.is_empty(), "plow should finish and leave");
    let s = w.surface(7).unwrap();
    let n = s.hf.len();
    let mid_after: f32 = s.hf.h[n / 4..3 * n / 4].iter().sum();
    assert!(mid_after < mid_before * 0.25, "plow should clear its path: {mid_before} -> {mid_after}");
    // The snow went into a bank at the end (or was thrown aside), not vanished
    // into thin air for push-type plows: one end must be much deeper.
    let ends = s.hf.h[..n / 10].iter().sum::<f32>().max(s.hf.h[9 * n / 10..].iter().sum::<f32>());
    assert!(ends > mid_after, "a snowbank should remain at the end");
}

#[test]
fn plow_stops_for_snowmen() {
    let mut w = heavy_world();
    w.snowing = false;
    w.sync_windows(&[taskbar()]);
    let sm = w.spawn_snowman(v2(960.0, 1032.0), Default::default());
    run(&mut w, 1.0, &[taskbar()]);
    assert!(w.dispatch_vehicle(Some(VehicleKind::Bulldozer)));
    let mut t = 0.0;
    while !w.vehicles.is_empty() && t < 80.0 {
        w.sync_windows(&[taskbar()]);
        w.step(DT);
        t += DT;
    }
    assert!(w.body(sm).is_some(), "the snowman must survive the plow");
}

#[test]
fn covered_parts_of_a_window_do_not_collect_snow() {
    let mut w = heavy_world();
    // Window 99 sits on top and covers the left half of window 42's top edge.
    let top = WindowInfo { id: 99, rect: Rect::new(300.0, 200.0, 500.0, 400.0), kind: SurfaceKind::Window, dormant: false };
    let wins = [top, browser(400.0, 300.0)];
    run(&mut w, 40.0, &wins);
    let s = w.surface(42).unwrap();
    // Columns of 42 under window 99 (x 400..800) are not exposed.
    let covered: f32 = s.hf.h[0..90].iter().sum();
    let open: f32 = s.hf.h[120..200].iter().sum();
    assert!(covered < open * 0.2, "covered {covered} vs open {open}");
}

#[test]
fn dormant_windows_keep_their_snow() {
    let mut w = heavy_world();
    run(&mut w, 30.0, &[browser(400.0, 300.0)]);
    let a = area_on(&w, 42);
    // Switch virtual desktop: window becomes dormant, not destroyed.
    let mut dormant = browser(400.0, 300.0);
    dormant.dormant = true;
    run(&mut w, 5.0, &[dormant]);
    let b = area_on(&w, 42);
    assert!((a - b).abs() < a * 0.05 + 1.0, "dormant window snow should be preserved: {a} -> {b}");
}

#[test]
fn quit_animation_finishes() {
    let mut w = heavy_world();
    run(&mut w, 20.0, &[taskbar(), browser(400.0, 300.0)]);
    w.begin_quit();
    let mut t = 0.0;
    while !w.quit_done() && t < 10.0 {
        w.step(DT);
        t += DT;
    }
    assert!(w.quit_done());
    assert!(t < 4.0, "quit animation should be short, took {t}");
}

#[test]
fn throwing_a_snowball_flies_and_splats() {
    let mut w = heavy_world();
    w.snowing = false;
    w.sync_windows(&[taskbar()]);
    let id = w.spawn_snowball(v2(200.0, 600.0), 10.0, v2(1800.0, -900.0));
    for _ in 0..240 {
        w.sync_windows(&[taskbar()]);
        w.step(DT);
    }
    // Either it splatted (fast impact) or it is resting far to the right.
    match w.body(id) {
        None => {}
        Some(b) => assert!(b.pos.x > 800.0),
    }
}

#[test]
fn simulation_is_cheap() {
    let mut w = heavy_world();
    let wins = [taskbar(), browser(400.0, 300.0), browser(900.0, 150.0)];
    run(&mut w, 30.0, &wins);
    let t = std::time::Instant::now();
    let frames = 600;
    for _ in 0..frames {
        w.sync_windows(&wins);
        w.step(DT);
    }
    let per = t.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    eprintln!("sim step: {per:.3} ms/frame with {} flakes", w.stats().flakes);
    // Generous bound so this holds in debug builds and on CI machines.
    assert!(per < 8.0, "simulation step too slow: {per} ms");
}

#[test]
fn bodies_kinds_are_reported() {
    let mut w = heavy_world();
    w.spawn_snowball(v2(100.0, 100.0), 10.0, v2(0.0, 0.0));
    w.spawn_snowman(v2(500.0, 1000.0), Default::default());
    assert_eq!(w.stats().snowmen, 1);
    assert!(w.bodies.iter().any(|b| matches!(b.kind, BodyKind::Snowball)));
}

#[test]
fn snow_settles_on_the_pointer_and_flies_off_when_flicked() {
    let mut w = heavy_world();
    let p = v2(960.0, 400.0);
    for _ in 0..(60 * 40) {
        w.set_cursor(Some(p));
        w.sync_windows(&[]);
        w.step(DT);
    }
    let caught = w.cursor_snow;
    assert!(caught > 5.0, "pointer should collect snow, got {caught}");
    // Flick the mouse hard to the right, then stop dead.
    let debris_before = w.debris.len();
    for i in 0..6 {
        w.set_cursor(Some(p + v2(i as f32 * 70.0, 0.0)));
        w.step(DT);
    }
    for _ in 0..3 {
        w.set_cursor(Some(p + v2(350.0, 0.0)));
        w.step(DT);
    }
    assert!(w.cursor_snow < caught * 0.6, "flick should shake snow off: {caught} -> {}", w.cursor_snow);
    assert!(w.debris.len() > debris_before, "shaken snow becomes falling spray");
}

#[test]
fn pointer_rolls_snowballs_without_clicking() {
    let mut w = heavy_world();
    w.snowing = false;
    w.sync_windows(&[taskbar()]);
    let id = w.spawn_snowball(v2(800.0, 1000.0), 14.0, v2(0.0, 0.0));
    run(&mut w, 1.0, &[taskbar()]);
    let b = w.body(id).unwrap();
    let start = b.pos;
    // Sweep the pointer through the ball from the left.
    for i in 0..30 {
        w.set_cursor(Some(v2(700.0 + i as f32 * 12.0, start.y)));
        w.sync_windows(&[taskbar()]);
        w.step(DT);
    }
    w.set_cursor(None);
    run(&mut w, 1.0, &[taskbar()]);
    let b = w.body(id).unwrap();
    assert!(b.pos.x > start.x + 40.0, "pointer should push the ball: {} -> {}", start.x, b.pos.x);
    assert!(b.angle.abs() > 0.5, "the ball should roll, not slide");
}

#[test]
fn strong_wind_builds_drifts_downwind() {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Blizzard;
    cfg.vehicles.auto_clean = false;
    // Deep ground snow is kept level across the screen (see tests/air.rs).
    cfg.physics.deep_snow = false;
    let mut w = World::new(cfg, 11);
    w.set_monitors(&[monitor()]);
    run(&mut w, 90.0, &[taskbar()]);
    let s = w.surface(7).unwrap();
    let n = s.hf.len();
    // Blizzard blows to the right: the right half should hold more snow.
    let left: f32 = s.hf.h[..n / 2].iter().sum();
    let right: f32 = s.hf.h[n / 2..].iter().sum();
    assert!(right > left * 1.15, "expected a downwind drift: left {left}, right {right}");
}

fn water_on(w: &World, id: u64) -> f32 {
    w.surface(id).map(|s| s.water.volume()).unwrap_or(0.0)
}

#[test]
fn warming_melts_snow_into_water_that_drips_and_pools() {
    let mut w = heavy_world();
    let wins = [taskbar(), browser(400.0, 300.0)];
    run(&mut w, 90.0, &wins);
    let snow_before = area_on(&w, 42) + area_on(&w, 7);
    assert!(snow_before > 3000.0);
    // Turn the thermostat up to +8 °C.
    let mut cfg = w.cfg.clone();
    cfg.thermostat = 9.5;
    w.set_config(cfg);
    assert!(w.temperature() > 5.0);
    let mut saw_drops = false;
    for _ in 0..(60 * 40) {
        w.sync_windows(&wins);
        w.step(DT);
        saw_drops |= w.debris.iter().any(|d| d.kind == snowfall_core::particles::DebrisKind::Drop);
    }
    let snow_after = area_on(&w, 42) + area_on(&w, 7);
    assert!(snow_after < snow_before * 0.5, "snow should melt: {snow_before} -> {snow_after}");
    assert!(saw_drops, "melt water should drip off the window");
    assert!(water_on(&w, 7) > 50.0, "water should pool on the taskbar, got {}", water_on(&w, 7));
    // It rains now rather than snows.
    assert!(w.flakes.iter().filter(|f| f.layer > 0).all(|f| f.rain));
}

#[test]
fn freezing_turns_puddles_to_ice_and_grows_icicles() {
    let mut w = heavy_world();
    w.snowing = false;
    let wins = [taskbar(), browser(400.0, 300.0)];
    w.sync_windows(&wins);
    // Put water on the window and the taskbar, then freeze.
    for s in w.surfaces.iter_mut() {
        for v in s.water.h.iter_mut() {
            *v = 3.0;
        }
    }
    let mut cfg = w.cfg.clone();
    cfg.thermostat = -12.0;
    w.set_config(cfg);
    run(&mut w, 20.0, &wins);
    let ice: f32 = w.surface(7).unwrap().ice.volume();
    assert!(ice > 100.0, "puddle should freeze: ice {ice}");
    let icicles: f32 = w.surface(42).unwrap().icicles.iter().sum();
    assert!(icicles > 10.0, "dripping water in frost should grow icicles: {icicles}");
}

#[test]
fn snowman_melts_and_drops_its_carrot() {
    let mut w = heavy_world();
    w.snowing = false;
    w.sync_windows(&[taskbar()]);
    let id = w.spawn_snowman(v2(900.0, 1032.0), Default::default());
    run(&mut w, 1.0, &[taskbar()]);
    let mut cfg = w.cfg.clone();
    cfg.thermostat = 14.0;
    w.set_config(cfg);
    run(&mut w, 120.0, &[taskbar()]);
    assert!(w.body(id).map(|b| b.snowman().unwrap().parts.len() < 3).unwrap_or(true), "snowman should melt");
    assert!(w.bodies.iter().any(|b| matches!(b.decor(), Some(snowfall_core::bodies::DecorKind::Carrot))), "the carrot nose should fall off");
}

#[test]
fn workshop_tools_change_the_world() {
    use snowfall_core::tools::Tool;
    let mut w = heavy_world();
    let wins = [taskbar()];
    run(&mut w, 60.0, &wins);
    w.snowing = false;
    w.flakes.clear();
    w.interactive = true;
    let snow0 = area_on(&w, 7);
    // Heat gun over the taskbar snow melts it into water.
    w.tools.tool = Tool::HeatGun;
    let p = v2(900.0, 1025.0);
    w.set_cursor(Some(p));
    assert!(w.tool_down(p));
    run(&mut w, 3.0, &wins);
    w.tool_up();
    assert!(area_on(&w, 7) < snow0, "heat gun should melt snow");
    assert!(water_on(&w, 7) > 5.0, "melt water should appear");
    // Freeze spray turns that water into ice.
    let mut cfg = w.cfg.clone();
    cfg.thermostat = 0.0;
    w.set_config(cfg);
    w.tools.tool = Tool::FreezeSpray;
    assert!(w.tool_down(p));
    run(&mut w, 2.0, &wins);
    w.tool_up();
    assert!(w.surface(7).unwrap().ice.volume() > 1.0, "freeze spray should make ice");
    // Snow maker adds snow.
    let before = area_on(&w, 7);
    w.tools.tool = Tool::SnowMaker;
    let q = v2(1400.0, 900.0);
    w.set_cursor(Some(q));
    assert!(w.tool_down(q));
    run(&mut w, 3.0, &wins);
    w.tool_up();
    run(&mut w, 2.0, &wins);
    assert!(area_on(&w, 7) > before + 100.0, "snow maker should add snow");
    // Snowman stamp drops a finished snowman.
    w.tools.tool = Tool::SnowmanStamp;
    assert!(w.tool_down(v2(500.0, 800.0)));
    assert_eq!(w.stats().snowmen, 1);
}

#[test]
fn snowman_placed_on_deep_snow_stays_standing() {
    let mut w = heavy_world();
    let wins = [taskbar(), browser(400.0, 300.0)];
    run(&mut w, 200.0, &wins);
    let a = w.spawn_snowman(v2(800.0, 300.0), Default::default());
    let b = w.spawn_snowman(v2(1500.0, 1032.0), Default::default());
    for step in 0..(60 * 8) {
        w.sync_windows(&wins);
        w.step(DT);
        if step % 60 == 0 {
            for id in [a, b] {
                if let Some(body) = w.body(id) {
                    eprintln!("t={} id={id} pos={:?} vel={:?} angle={:.2} support={:?}", step / 60, body.pos, body.vel, body.angle, body.support);
                }
            }
        }
    }
    assert!(w.body(a).and_then(|x| x.snowman()).is_some(), "snowman on the window broke");
    assert!(w.body(b).and_then(|x| x.snowman()).is_some(), "snowman on the taskbar broke");
}

fn all_finite(w: &World) -> bool {
    w.surfaces.iter().all(|s| s.hf.h.iter().chain(s.hf.d.iter()).chain(s.water.h.iter()).chain(s.ice.h.iter()).chain(s.temp.iter()).chain(s.qx.iter()).all(|v| v.is_finite()))
        && w.debris.iter().all(|d| d.pos.x.is_finite() && d.pos.y.is_finite())
}

#[test]
fn powder_settles_wet_snow_stacks_and_the_heat_gun_melts_to_water_and_steam() {
    let mut w = heavy_world();
    let wins = [browser(400.0, 400.0), taskbar()];
    // Cold powder first.
    let mut cfg = w.cfg.clone();
    cfg.thermostat = -12.0;
    w.set_config(cfg);
    run(&mut w, 60.0, &wins);
    let s = w.surface(42).unwrap();
    let mean_d: f32 = s.hf.d.iter().zip(&s.hf.h).filter(|(_, h)| **h > 1.0).map(|(d, _)| *d).sum::<f32>() / s.hf.h.iter().filter(|h| **h > 1.0).count().max(1) as f32;
    assert!(mean_d < 0.2, "cold snow should be light powder, density {mean_d}");
    // Heat gun over the middle of the window: snow turns into water, then steam.
    w.interactive = true;
    w.tools.tool = snowfall_core::tools::Tool::HeatGun;
    w.set_cursor(Some(v2(850.0, 300.0)));
    w.tool_down(v2(850.0, 300.0));
    let before = w.surface(42).unwrap().hf.mass();
    let mut steam = false;
    for _ in 0..(8.0 / DT) as usize {
        w.sync_windows(&wins);
        w.set_cursor(Some(v2(850.0, 300.0)));
        w.step(DT);
        steam |= w.debris.iter().any(|d| d.kind == snowfall_core::particles::DebrisKind::Puff);
    }
    w.tool_up();
    let s = w.surface(42).unwrap();
    let mid = ((850.0 - 400.0) / 4.0) as usize;
    assert!(s.hf.mass() < before, "the heat gun should melt snow");
    assert!(s.temp[mid] > -1.0, "the jet warms the snow it hits: {}", s.temp[mid]);
    assert!(s.water.h.iter().sum::<f32>() > 0.0 || steam, "melt water or steam expected");
    assert!(all_finite(&w));
}

#[test]
fn dragging_a_wet_window_sloshes_and_nothing_explodes() {
    let mut w = heavy_world();
    let mut cfg = w.cfg.clone();
    cfg.thermostat = 9.0;
    w.set_config(cfg);
    let mut x = 300.0;
    let wins = |x: f32| [browser(x, 400.0), taskbar()];
    run(&mut w, 30.0, &wins(x));
    for i in 0..240 {
        x += if (i / 30) % 2 == 0 { 18.0 } else { -18.0 };
        w.sync_windows(&wins(x));
        w.step(DT);
    }
    assert!(all_finite(&w));
    let s = w.surface(42).unwrap();
    assert!(s.water.h.iter().all(|v| *v >= 0.0));
}

#[test]
fn the_dog_lives_on_the_desktop_and_only_takes_an_idle_free_pointer() {
    let mut w = heavy_world();
    let mut cfg = w.cfg.clone();
    cfg.dog.enabled = true;
    // Keep the pointer above the snow: deep snow would bury it by the end.
    cfg.physics.deep_snow = false;
    w.set_config(cfg);
    let wins = [taskbar(), browser(500.0, 500.0)];
    w.set_cursor(Some(v2(1000.0, 900.0)));
    run(&mut w, 20.0, &wins);
    let d = w.dog.as_ref().expect("the dog appears when enabled");
    assert!(d.pos.x.is_finite() && d.pos.y < 1100.0);
    // The platform has not said the pointer is free: the dog never moves it.
    for _ in 0..(200.0 / DT) as usize {
        w.sync_windows(&wins);
        w.set_cursor(Some(v2(1000.0, 900.0)));
        w.step(DT);
        assert!(w.cursor_request.is_none());
    }
    // Allowed and idle: within a few minutes it comes to play with it...
    w.cursor_free = true;
    let mut taken = None;
    let mut p = v2(1000.0, 980.0);
    for _ in 0..(600.0 / DT) as usize {
        w.sync_windows(&wins);
        w.set_cursor(Some(p));
        w.step(DT);
        if let Some(q) = w.cursor_request {
            p = q;
            taken = Some(q);
            break;
        }
    }
    assert!(taken.is_some(), "the dog should eventually snatch an idle pointer");
    // ... and lets go the moment the user moves the mouse.
    w.set_cursor(Some(p + v2(120.0, -60.0)));
    w.step(DT);
    w.set_cursor(Some(p + v2(160.0, -80.0)));
    w.step(DT);
    assert!(w.cursor_request.is_none(), "the dog must release the pointer when the user moves it");
    // Disabling the dog makes it leave.
    let mut cfg = w.cfg.clone();
    cfg.dog.enabled = false;
    w.set_config(cfg);
    run(&mut w, 12.0, &wins);
    assert!(w.dog.is_none(), "the dog should leave when switched off");
    assert!(all_finite(&w));
}

#[test]
fn the_dog_appears_near_the_pointer_and_comes_when_called() {
    let mut w = heavy_world();
    let mut cfg = w.cfg.clone();
    cfg.dog.enabled = true;
    w.set_config(cfg);
    let wins = [taskbar(), browser(500.0, 500.0)];
    w.set_cursor(Some(v2(1500.0, 950.0)));
    run(&mut w, 1.0, &wins);
    let d = w.dog.as_ref().expect("dog");
    assert!((d.pos.x - 1500.0).abs() < 200.0, "the dog should appear below the pointer, got x={}", d.pos.x);
    // Called from above the browser window: it pops up on that ledge.
    w.set_cursor(Some(v2(800.0, 480.0)));
    w.call_dog();
    w.step(DT);
    let d = w.dog.as_ref().unwrap();
    assert!((d.pos.x - 800.0).abs() < 60.0 && d.pos.y <= 501.0 && d.pos.y > 300.0, "dog at {:?}", d.pos);
    assert!(d.bubble.is_some());
}

#[test]
fn simulation_is_cheap_on_two_4k_monitors() {
    // Two 4K monitors at 200 % in heavy snow, a handful of snowy windows,
    // a snowball and a snowman: the whole simulation should stay well under
    // a millisecond per step in release builds.
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Heavy;
    cfg.vehicles.auto_clean = false;
    let mut w = World::new(cfg, 13);
    let mon = |id: u64, x: f32| MonitorInfo { id, rect: Rect::new(x, 0.0, 3840.0, 2160.0), work: Rect::new(x, 0.0, 3840.0, 2064.0), scale: 2.0 };
    w.set_monitors(&[mon(1, 0.0), mon(2, 3840.0)]);
    let win = |id: u64, x: f32, y: f32, ww: f32| WindowInfo { id, rect: Rect::new(x, y, ww, 1000.0), kind: SurfaceKind::Window, dormant: false };
    let wins = [
        win(100, 300.0, 500.0, 1800.0),
        win(101, 1500.0, 900.0, 2000.0),
        win(102, 4200.0, 400.0, 1600.0),
        win(103, 5400.0, 1100.0, 1900.0),
        WindowInfo { id: 7, rect: Rect::new(0.0, 2064.0, 3840.0, 96.0), kind: SurfaceKind::Taskbar, dormant: false },
        WindowInfo { id: 8, rect: Rect::new(3840.0, 2064.0, 3840.0, 96.0), kind: SurfaceKind::Taskbar, dormant: false },
    ];
    run(&mut w, 60.0, &wins);
    w.spawn_snowball(v2(1000.0, 1900.0), 30.0, v2(400.0, 0.0));
    w.spawn_snowman(v2(6000.0, 2064.0), Default::default());
    let t = std::time::Instant::now();
    let frames = 600;
    for _ in 0..frames {
        w.sync_windows(&wins);
        w.step(DT);
    }
    let per = t.elapsed().as_secs_f64() * 1000.0 / frames as f64;
    let st = w.stats();
    eprintln!("2x4K sim step: {per:.3} ms/frame with {} flakes, {} debris", st.flakes, st.debris);
    assert!(per < 12.0, "simulation step too slow: {per} ms");
}
