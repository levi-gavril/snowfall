//! Building a snowman by rolling snow: what a ball picks up depends on
//! the snow it rolls through, stacking needs a smaller ball on a bigger
//! one, and no snow is made or lost on the way.

use snowfall_core::bodies::{BallLook, BodyKind, PACKED};
use snowfall_core::config::Config;
use snowfall_core::math::{v2, Rect, Vec2};
use snowfall_core::particles::DebrisKind;
use snowfall_core::surfaces::{MonitorInfo, SurfaceKind, WindowInfo, PRINT_ROLL};
use snowfall_core::weather::{WeatherParams, WeatherPreset};
use snowfall_core::world::{Event, World, CELL};

const DT: f32 = 1.0 / 60.0;
const TASKBAR: u64 = 7;
const TOP: f32 = 1032.0;

fn taskbar() -> WindowInfo {
    WindowInfo { id: TASKBAR, rect: Rect::new(0.0, TOP, 1920.0, 48.0), kind: SurfaceKind::Taskbar, dormant: false }
}

/// No snowfall, no wind, no melting, a fixed air temperature.
fn world(temperature: f32) -> World {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Custom;
    cfg.custom_weather = WeatherParams { wind_speed: 0.0, gustiness: 0.0, turbulence: 0.0, melt_rate: 0.0, temperature, ..Default::default() };
    cfg.vehicles.auto_clean = false;
    cfg.snowing = false;
    cfg.physics.melting = false;
    let mut w = World::new(cfg, 5);
    w.set_monitors(&[MonitorInfo { id: 1, rect: Rect::new(0.0, 0.0, 1920.0, 1080.0), work: Rect::new(0.0, 0.0, 1920.0, TOP), scale: 1.0 }]);
    w.snowing = false;
    w.sync_windows(&[taskbar()]);
    w
}

/// An even layer of snow on the taskbar: depth, density, water (fraction
/// of the depth) and temperature.
fn blanket(w: &mut World, h: f32, d: f32, water: f32, temp: f32) {
    let s = w.surfaces.iter_mut().find(|s| s.id == TASKBAR).unwrap();
    s.ensure_thermal(temp);
    for i in 0..s.hf.len() {
        s.hf.h[i] = h;
        s.hf.d[i] = d;
        s.water.h[i] = h * water;
        s.temp[i] = temp;
    }
}

fn step(w: &mut World, events: &mut Vec<Event>) {
    w.sync_windows(&[taskbar()]);
    w.step(DT);
    events.extend(w.drain_events());
}

/// All the snow there is (water-equivalent): lying, flying, and packed
/// into snowballs and snowmen.
fn snow_mass(w: &World) -> f32 {
    let lying: f32 = w.surfaces.iter().map(|s| s.hf.mass() + (s.water.h.iter().sum::<f32>() + 0.917 * s.ice.h.iter().sum::<f32>()) * s.hf.cell).sum();
    let fresh = w.surfaces.iter().find(|s| s.id == TASKBAR).map(|s| s.hf.fresh).unwrap_or(0.3);
    let flying: f32 = w.debris.iter().filter(|d| matches!(d.kind, DebrisKind::Spray | DebrisKind::Chunk)).map(|d| d.area * if d.dens > 0.0 { d.dens } else { fresh }).sum();
    let packed: f32 = w
        .bodies
        .iter()
        .map(|b| match &b.kind {
            BodyKind::Snowball => std::f32::consts::PI * b.r * b.r * b.dens,
            BodyKind::Snowman(s) => s.parts.iter().map(|r| std::f32::consts::PI * r * r).sum::<f32>() * b.dens,
            BodyKind::Decor(_) => 0.0,
        })
        .sum();
    lying + flying + packed
}

/// Put a ball down on the snow at `x`, grab it and roll it to the right
/// for `frames` frames at 5 px per frame. Returns its id.
fn roll(w: &mut World, x: f32, r: f32, frames: usize, events: &mut Vec<Event>) -> u32 {
    let top = w.ground_y_at(x, 0.0).unwrap();
    let id = w.spawn_snowball(v2(x, top - r), r, Vec2::ZERO);
    for _ in 0..20 {
        step(w, events);
    }
    let p = w.body(id).unwrap().pos;
    w.set_cursor(Some(p));
    assert!(w.begin_grab(p), "grabbed the ball");
    for i in 0..frames {
        let b = w.body(id).unwrap();
        // Press it into the snow while pushing it along.
        w.set_cursor(Some(v2(p.x + 5.0 * (i + 1) as f32, b.pos.y + b.r * 0.3)));
        step(w, events);
    }
    w.end_grab();
    id
}

#[test]
fn wet_snow_packs_on_fast_and_powder_barely_sticks() {
    let mut events = Vec::new();
    // Sticky snow right at the melting point.
    let mut wet = world(-0.3);
    blanket(&mut wet, 14.0, 0.3, 0.03, -0.3);
    let st = wet.surfaces.iter().find(|s| s.id == TASKBAR).unwrap().snow_state(100);
    assert!(st.cohesion > 0.4, "sticky snow: {st:?}");
    let id = roll(&mut wet, 300.0, 10.0, 150, &mut events);
    let wet_ball = wet.body(id).unwrap().clone();

    // Cold, dry powder.
    let mut dry = world(-12.0);
    blanket(&mut dry, 14.0, 0.07, 0.0, -12.0);
    let st = dry.surfaces.iter().find(|s| s.id == TASKBAR).unwrap().snow_state(100);
    assert!(st.powder > 0.8, "powder: {st:?}");
    let id = roll(&mut dry, 300.0, 10.0, 150, &mut events);
    let dry_ball = dry.body(id).unwrap().clone();

    assert!(wet_ball.r > 18.0, "wet snow builds a big ball: r {}", wet_ball.r);
    assert!(wet_ball.r > dry_ball.r * 1.4, "far bigger than in powder: {} vs {}", wet_ball.r, dry_ball.r);
    assert!(wet_ball.look.wet > 0.4 && wet_ball.look.powder < 0.1, "smooth and packed: {:?}", wet_ball.look);
    assert!(dry_ball.look.powder > 0.5, "powder clings loosely: {:?}", dry_ball.look);
    // The ball pressed a rolled track into the snow.
    let s = wet.surfaces.iter().find(|s| s.id == TASKBAR).unwrap();
    let marked = (90..220).filter(|&i| s.prints[i] > 0.1 && s.print_kind[i] == PRINT_ROLL).count();
    assert!(marked > 80, "a rolled track: {marked}");
    // The look rides along in the drawing seed.
    let seen = BallLook::unpack(wet_ball.seed);
    assert!((seen.wet - wet_ball.look.wet).abs() < 0.07);
}

#[test]
fn slush_makes_a_heavy_grey_ball() {
    let mut events = Vec::new();
    let mut w = world(0.5);
    blanket(&mut w, 12.0, 0.45, 0.5, 0.0);
    let st = w.surfaces.iter().find(|s| s.id == TASKBAR).unwrap().snow_state(100);
    assert!(st.slush > 0.5, "slush: {st:?}");
    let before = snow_mass(&w) + std::f32::consts::PI * 10.0 * 10.0 * PACKED;
    let id = roll(&mut w, 300.0, 10.0, 150, &mut events);
    let after = snow_mass(&w);
    assert!((after - before).abs() < before * 0.002, "its water comes along too, nothing lost: {before} -> {after}");
    let b = w.body(id).unwrap();
    assert!(b.look.grey > 0.4, "grey: {:?}", b.look);
    assert!(b.dens > PACKED + 0.05, "heavy: {}", b.dens);
    assert!(b.mass() > b.r * b.r, "heavier than a ball of fresh snow");
}

#[test]
fn rolling_and_smashing_a_ball_keeps_all_the_snow() {
    let mut events = Vec::new();
    for (temp, d, water) in [(-0.3, 0.3, 0.03), (-12.0, 0.07, 0.0), (-3.0, 0.2, 0.0)] {
        let mut w = world(temp);
        blanket(&mut w, 14.0, d, water, temp);
        // The snow lying about plus the little ball it starts from.
        let before = snow_mass(&w) + std::f32::consts::PI * 10.0 * 10.0 * PACKED;
        let id = roll(&mut w, 300.0, 10.0, 120, &mut events);
        for _ in 0..120 {
            step(&mut w, &mut events);
        }
        let mid = snow_mass(&w);
        assert!((mid - before).abs() < before * 0.002, "rolling at {temp} °C keeps the snow: {before} -> {mid} (ball {:?})", w.body(id).map(|b| (b.r, b.dens)));
        // Smash it: its snow goes back down.
        w.splat_body(id, false);
        for _ in 0..(3.0 / DT) as usize {
            step(&mut w, &mut events);
        }
        let after = snow_mass(&w);
        assert!((after - before).abs() < before * 0.002, "smashing at {temp} °C keeps the snow: {before} -> {after}");
    }
}

#[test]
fn the_top_ball_must_be_smaller_and_settles_with_a_crunch() {
    let mut events = Vec::new();
    let mut w = world(-2.0);
    // A ball too big for the one below it rolls off.
    let base = w.spawn_snowball(v2(800.0, TOP - 26.0), 25.0, Vec2::ZERO);
    for _ in 0..30 {
        step(&mut w, &mut events);
    }
    let top_y = w.body(base).unwrap().pos.y - 25.0 - 32.0;
    let big = w.spawn_snowball(v2(800.5, top_y), 28.0, Vec2::ZERO);
    for _ in 0..(3.0 / DT) as usize {
        step(&mut w, &mut events);
    }
    assert!(w.bodies.iter().all(|b| b.snowman().is_none()), "no snowman from a big ball on a small one");
    let b = w.body(big).unwrap();
    assert!(b.pos.y > TOP - 40.0, "it rolled off onto the ground: {:?}", b.pos);
    assert!(w.hints.iter().any(|h| h.text.contains("smaller")), "and the user is told why");

    // A smaller one settles into it with a crunch and a few crumbs.
    let mut w = world(-2.0);
    let base = w.spawn_snowball(v2(800.0, TOP - 26.0), 25.0, Vec2::ZERO);
    for _ in 0..30 {
        step(&mut w, &mut events);
    }
    events.clear();
    let top_y = w.body(base).unwrap().pos.y - 25.0 - 26.0;
    w.spawn_snowball(v2(801.0, top_y), 17.0, Vec2::ZERO);
    let before = snow_mass(&w);
    let mut crumbs = 0;
    for _ in 0..(2.0 / DT) as usize {
        step(&mut w, &mut events);
        crumbs = crumbs.max(w.debris.iter().filter(|d| d.kind == DebrisKind::Spray).count());
    }
    let sm = w.bodies.iter().find(|b| b.snowman().is_some()).expect("a snowman");
    assert_eq!(sm.snowman().unwrap().parts.len(), 2);
    assert!(events.iter().any(|e| matches!(e, Event::SnowmanBuilt { .. })));
    assert!(events.iter().any(|e| matches!(e, Event::Crunch { .. })), "it settles with a crunch");
    assert!(crumbs >= 2, "crumbs squeeze out of the joint");
    let after = snow_mass(&w);
    assert!((after - before).abs() < before * 0.01, "no snow made or lost: {before} -> {after}");

    // Knocked over, the snowman breaks into balls and chunks: still all the snow.
    let id = sm.id;
    w.break_snowman(id);
    for _ in 0..(3.0 / DT) as usize {
        step(&mut w, &mut events);
    }
    let broken = snow_mass(&w);
    assert!((broken - before).abs() < before * 0.01, "breaking keeps the snow: {before} -> {broken}");
}

#[test]
fn a_snowball_rests_flattened_but_not_while_held_or_flying() {
    let mut events = Vec::new();
    let mut w = world(-2.0);
    let id = w.spawn_snowball(v2(500.0, 600.0), 15.0, Vec2::ZERO);
    step(&mut w, &mut events);
    assert!(!BallLook::unpack(w.body(id).unwrap().seed).resting, "falling");
    for _ in 0..90 {
        step(&mut w, &mut events);
    }
    assert!(BallLook::unpack(w.body(id).unwrap().seed).resting, "resting on the taskbar");
    let p = w.body(id).unwrap().pos;
    w.set_cursor(Some(p));
    assert!(w.begin_grab(p));
    w.set_cursor(Some(p - v2(0.0, 100.0)));
    step(&mut w, &mut events);
    assert!(!BallLook::unpack(w.body(id).unwrap().seed).resting, "held up in the air");
    let _ = CELL;
}
