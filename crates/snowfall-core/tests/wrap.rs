//! The looping desktop: what the user throws flies off one side of the
//! whole desktop and comes back in on the other, on any layout of
//! monitors, without ever looping forever.

use snowfall_core::bodies::DecorKind;
use snowfall_core::config::Config;
use snowfall_core::dog::{DogState, DOG_SIZE};
use snowfall_core::math::{v2, Color, Rect, Vec2};
use snowfall_core::particles::DebrisKind;
use snowfall_core::snowman::SnowmanDesign;
use snowfall_core::surfaces::{MonitorInfo, SurfaceKind, WindowInfo};
use snowfall_core::weather::{WeatherParams, WeatherPreset};
use snowfall_core::world::World;

const DT: f32 = 1.0 / 60.0;

fn monitor(id: u64, x: f32, y: f32, w: f32, h: f32, scale: f32) -> MonitorInfo {
    MonitorInfo { id, rect: Rect::new(x, y, w, h), work: Rect::new(x, y, w, h - 48.0 * scale), scale }
}

/// Two 1920×1080 monitors side by side.
fn pair() -> [MonitorInfo; 2] {
    [monitor(1, 0.0, 0.0, 1920.0, 1080.0, 1.0), monitor(2, 1920.0, 0.0, 1920.0, 1080.0, 1.0)]
}

fn taskbars(monitors: &[MonitorInfo]) -> Vec<WindowInfo> {
    monitors
        .iter()
        .map(|m| WindowInfo { id: 100 + m.id, rect: Rect::new(m.rect.x, m.work.bottom(), m.rect.w, m.rect.bottom() - m.work.bottom()), kind: SurfaceKind::Taskbar, dormant: false })
        .collect()
}

/// No snowfall, no wind: only what a test throws moves.
fn calm_world(monitors: &[MonitorInfo], dog: bool) -> World {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Custom;
    cfg.custom_weather = WeatherParams { wind_speed: 0.0, gustiness: 0.0, turbulence: 0.0, melt_rate: 0.0, temperature: -5.0, ..Default::default() };
    cfg.vehicles.auto_clean = false;
    cfg.snowing = false;
    cfg.dog.enabled = dog;
    cfg.dog.steal_cursor = false;
    let mut w = World::new(cfg, 11);
    w.set_monitors(monitors);
    w.snowing = false;
    w.sync_windows(&taskbars(monitors));
    w
}

fn step(w: &mut World, wins: &[WindowInfo]) {
    w.sync_windows(wins);
    w.step(DT);
}

fn finite(p: Vec2) -> bool {
    p.x.is_finite() && p.y.is_finite()
}

fn on_a_monitor(w: &World, p: Vec2) -> bool {
    w.monitors.iter().any(|m| m.rect.contains(p))
}

#[test]
fn a_snowball_thrown_left_comes_back_in_on_the_right_moving_left() {
    let mons = pair();
    let wins = taskbars(&mons);
    let mut w = calm_world(&mons, false);
    // Grab a snowball and fling it to the left.
    let start = v2(420.0, 700.0);
    let id = w.spawn_snowball(start, 10.0, Vec2::ZERO);
    w.set_cursor(Some(start));
    assert!(w.begin_grab(start), "grabbed the snowball");
    for i in 1..=6 {
        w.set_cursor(Some(start - v2(45.0 * i as f32, 0.0)));
        step(&mut w, &wins);
    }
    w.end_grab();
    let b = w.body(id).expect("the snowball");
    assert!(b.thrown, "a released snowball is thrown");
    assert!(b.vel.x < -1500.0, "flung hard to the left: {:?}", b.vel);

    let mut prev = b.pos;
    let mut back = None;
    for frame in 0..120 {
        step(&mut w, &wins);
        let b = w.body(id).expect("the snowball is still there");
        assert!(finite(b.pos) && finite(b.vel));
        if b.pos.x - prev.x > 1000.0 {
            back = Some((frame, b.pos, b.vel));
            break;
        }
        assert!(b.vel.x < 0.0, "it never bounces off the left side: {:?}", b.vel);
        prev = b.pos;
    }
    let (frame, pos, vel) = back.expect("the snowball came back in on the other side");
    assert!(frame < 20, "it crossed straight away (frame {frame})");
    assert!(prev.x < 60.0, "it reached the left edge before it wrapped: {prev:?}");
    assert!(pos.x > 3780.0 && pos.x < 3860.0, "it comes in at the right edge of the desktop: {pos:?}");
    assert!(pos.y > 600.0 && pos.y < 1000.0, "at about the same height: {pos:?}");
    assert!(vel.x < -1500.0, "still flying left as fast: {vel:?}");
    // A puff of powder on both edges.
    let puffs = |lo: f32, hi: f32| w.debris.iter().filter(|d| d.kind == DebrisKind::Puff && d.pos.x > lo && d.pos.x < hi).count();
    assert!(puffs(-20.0, 40.0) >= 3, "a puff where it left");
    assert!(puffs(3780.0, 3860.0) >= 3, "a puff where it came back");

    // It flies on over the right monitor, lands and stops counting as thrown.
    for _ in 0..(5.0 / DT) as usize {
        step(&mut w, &wins);
    }
    let b = w.body(id).expect("the snowball landed in one piece");
    assert!(!b.thrown && b.grounded, "it landed: {:?}", b.pos);
    assert!(b.pos.x > 0.0 && b.pos.x < 3840.0 && b.pos.y < 1032.0, "it rests on the taskbars: {:?}", b.pos);
}

#[test]
fn the_crossing_maps_height_between_monitors_of_different_size() {
    // A small monitor on the left, a big one on the right, sitting higher.
    let mons = [monitor(1, 0.0, 0.0, 1920.0, 1080.0, 1.0), monitor(2, 1920.0, -360.0, 2560.0, 1440.0, 1.5)];
    let w = calm_world(&mons, false);
    // Half-way down the left monitor comes back half-way down the right one.
    let c = w.wrap_crossing(v2(-30.0, 540.0), -800.0, 12.0).expect("left the desktop");
    assert_eq!(c.dir, -1.0);
    assert_eq!(c.exit, v2(0.0, 540.0));
    assert!((c.entry.x - 4480.0).abs() < 0.01 && (c.entry.y - 360.0).abs() < 0.01, "{:?}", c.entry);
    assert_eq!((c.exit_scale, c.entry_scale), (1.0, 1.5));
    // The edges are glued: 18 past being out of sight on the left is 18
    // further in on the right (it straddles the edge).
    let to = v2(-30.0, 540.0) + c.shift;
    assert!((to.x - 4474.0).abs() < 0.01, "{to:?}");
    // Three quarters down the right one is three quarters down the left one.
    let c = w.wrap_crossing(v2(4500.0, 720.0), 500.0, 12.0).expect("left the desktop");
    assert!((c.entry.x - 0.0).abs() < 0.01 && (c.entry.y - 810.0).abs() < 0.01, "{:?}", c.entry);
    // Thrown high above the desktop it comes back high above, and falls in.
    let c = w.wrap_crossing(v2(-30.0, -500.0), -800.0, 12.0).expect("left the desktop");
    assert!(c.entry.y < -360.0, "{:?}", c.entry);
    // Still partly on screen, moving back in, or below every monitor: no crossing.
    assert!(w.wrap_crossing(v2(-5.0, 540.0), -800.0, 12.0).is_none());
    assert!(w.wrap_crossing(v2(-30.0, 540.0), 800.0, 12.0).is_none());
    assert!(w.wrap_crossing(v2(-30.0, 540.0), 0.0, 12.0).is_none());
    assert!(w.wrap_crossing(v2(-30.0, 1200.0), -800.0, 12.0).is_none());
    assert!(w.wrap_crossing(v2(f32::NAN, 540.0), -800.0, 12.0).is_none());
}

#[test]
fn stacked_monitors_loop_each_row_into_the_outer_edges() {
    // A big monitor with a smaller laptop screen below it, shifted right.
    let mons = [monitor(1, 0.0, 0.0, 2560.0, 1440.0, 1.0), monitor(2, 320.0, 1440.0, 1920.0, 1080.0, 1.25)];
    let w = calm_world(&mons, false);
    // Over the big monitor (the laptop is further in): nothing to cross yet.
    assert!(w.wrap_crossing(v2(300.0, 1000.0), -800.0, 12.0).is_none());
    // Off the left of the laptop: comes back in on the right edge of the
    // desktop (the big monitor), at the same relative height.
    let c = w.wrap_crossing(v2(300.0, 1800.0), -800.0, 12.0).expect("left the laptop");
    assert!((c.entry.x - 2560.0).abs() < 0.01 && (c.entry.y - 480.0).abs() < 0.01, "{:?}", c.entry);
    // Off the right of the laptop: in on the left of the big monitor.
    let c = w.wrap_crossing(v2(2260.0, 1980.0), 800.0, 12.0).expect("left the laptop");
    assert!((c.entry.x - 0.0).abs() < 0.01 && (c.entry.y - 720.0).abs() < 0.01, "{:?}", c.entry);
    // Wherever it comes back in, it is out of sight and flies onto a screen.
    let to = v2(2260.0, 1980.0) + c.shift;
    assert!(!on_a_monitor(&w, to) && to.x > -12.0, "{to:?}");
}

#[test]
fn a_thrown_dog_comes_back_from_the_left_and_lands() {
    let mons = pair();
    let wins = taskbars(&mons);
    let mut w = calm_world(&mons, true);
    step(&mut w, &wins);
    let (grip, k) = {
        let d = w.dog.as_ref().expect("the dog arrived");
        let k = d.scale * DOG_SIZE;
        (d.pos + v2(d.face * 8.0 * k, -26.0 * k), k)
    };
    w.set_cursor(Some(grip));
    assert!(w.dog_press(grip), "picked up the dog");
    // Carry it over to the right monitor...
    let mut p = grip;
    let to = v2(3520.0, 480.0);
    while (to - p).len() > 1.0 {
        let d = to - p;
        p += d * (60.0 / d.len()).min(1.0);
        w.set_cursor(Some(p));
        step(&mut w, &wins);
    }
    assert_eq!(w.dog.as_ref().unwrap().state, DogState::Held);
    // ...and fling it off the right side.
    for _ in 0..5 {
        p.x += 45.0;
        w.set_cursor(Some(p));
        step(&mut w, &wins);
    }
    w.dog_release();
    let d = w.dog.as_ref().unwrap();
    assert_eq!(d.state, DogState::Fall);
    assert!(d.vel.x > 1000.0, "thrown to the right: {:?}", d.vel);
    let seed = d.seed;

    let mut prev = d.pos;
    let mut back = None;
    for frame in 0..60 {
        step(&mut w, &wins);
        let d = w.dog.as_ref().expect("the dog is still there");
        assert!(finite(d.pos) && finite(d.vel));
        assert_ne!(d.state, DogState::Enter, "it is not sent back in as a new dog");
        if prev.x - d.pos.x > 2000.0 {
            back = Some((frame, d.pos, d.vel));
            break;
        }
        prev = d.pos;
    }
    let (frame, pos, vel) = back.expect("the dog came back in on the left");
    assert!(frame < 20, "it crossed straight away (frame {frame})");
    assert!(prev.x > 3700.0, "it reached the right edge first: {prev:?}");
    assert!(pos.x < 60.0 * k && pos.x > -60.0 * k, "it comes in at the left edge: {pos:?}");
    assert!(vel.x > 1000.0, "still flying right: {vel:?}");
    assert!(pos.y > 200.0 && pos.y < 1000.0, "at about the same height: {pos:?}");

    let mut landed = false;
    for _ in 0..(3.0 / DT) as usize {
        step(&mut w, &wins);
        let d = w.dog.as_ref().expect("the dog is still there");
        assert!(finite(d.pos));
        if !d.is_airborne() && d.support.is_some() {
            landed = true;
            break;
        }
    }
    let d = w.dog.as_ref().unwrap();
    assert!(landed, "the dog landed: {:?} {:?}", d.state, d.pos);
    assert_eq!(d.seed, seed, "the same dog");
    assert!(d.pos.x > 0.0 && d.pos.x < 1920.0, "on the left monitor: {:?}", d.pos);
    assert!((d.pos.y - 1032.0).abs() < 20.0, "on the taskbar: {:?}", d.pos);
}

#[test]
fn thrown_snow_wraps_too_and_none_is_lost() {
    let mons = pair();
    let wins = taskbars(&mons);
    let mut w = calm_world(&mons, false);
    let mass = |w: &World| -> f32 {
        let on: f32 = w.surfaces.iter().map(|s| s.hf.mass()).sum();
        let flying: f32 = w.debris.iter().filter(|d| matches!(d.kind, DebrisKind::Chunk | DebrisKind::Spray)).map(|d| d.area * d.dens).sum();
        on + flying
    };
    for k in 0..6 {
        w.spawn_spray(v2(8.0, 500.0 + k as f32 * 10.0), v2(-700.0, -150.0), 12.0, 1.0, 0, false);
        w.debris.last_mut().unwrap().dens = 0.3;
    }
    let before = mass(&w);
    for _ in 0..(3.0 / DT) as usize {
        step(&mut w, &wins);
    }
    assert!(w.debris.iter().all(|d| !matches!(d.kind, DebrisKind::Chunk | DebrisKind::Spray)), "all of it landed");
    let after = mass(&w);
    assert!((after - before).abs() < before * 0.02, "no snow lost off the side: {before} -> {after}");
    // It landed on the right side of the right monitor.
    let right: f32 = w
        .surfaces
        .iter()
        .filter(|s| s.rect.x >= 1920.0)
        .map(|s| s.hf.h.iter().enumerate().filter(|(i, _)| s.rect.x + *i as f32 * snowfall_core::world::CELL > 3000.0).map(|(_, h)| *h).sum::<f32>())
        .sum();
    assert!(right > 0.0, "the snow came down on the far right");
}

#[test]
fn a_rolling_snowball_still_bounces_off_the_side() {
    let mons = pair();
    let wins = taskbars(&mons);
    let mut w = calm_world(&mons, false);
    let id = w.spawn_snowball(v2(60.0, 1022.0), 10.0, v2(-900.0, 0.0));
    let mut min_x = f32::MAX;
    for _ in 0..60 {
        step(&mut w, &wins);
        let b = w.body(id).expect("the snowball");
        assert!(!b.thrown);
        assert!(b.pos.x < 1900.0, "it did not wrap: {:?}", b.pos);
        min_x = min_x.min(b.pos.x);
    }
    assert!(min_x >= 9.0, "it stopped at the side wall: {min_x}");
    assert!(w.body(id).unwrap().vel.x >= 0.0, "and bounced back");
}

#[test]
fn things_below_the_desktop_still_fall_away() {
    let mons = pair();
    let wins = taskbars(&mons);
    let mut w = calm_world(&mons, false);
    // Flying out sideways beneath every monitor: never comes back.
    let id = w.spawn_snowball(v2(-40.0, 1150.0), 10.0, v2(-900.0, 0.0));
    w.bodies.iter_mut().find(|b| b.id == id).unwrap().thrown = true;
    for _ in 0..60 {
        step(&mut w, &wins);
        if let Some(b) = w.body(id) {
            assert!(b.pos.x < 0.0, "it was not brought back: {:?}", b.pos);
        }
    }
    assert!(w.body(id).is_none(), "it fell away and was removed");

    // Quitting: everything thrown falls away instead of looping.
    let mut w = calm_world(&mons, false);
    for k in 0..8 {
        let x = if k % 2 == 0 { 30.0 } else { 3810.0 };
        let id = w.spawn_snowball(v2(x, 300.0 + 40.0 * k as f32), 12.0, v2(if k % 2 == 0 { -2000.0 } else { 2000.0 }, -300.0));
        w.bodies.iter_mut().find(|b| b.id == id).unwrap().thrown = true;
    }
    w.begin_quit();
    for _ in 0..(3.5 / DT) as usize {
        step(&mut w, &wins);
    }
    assert!(w.bodies.is_empty(), "all fell away: {}", w.bodies.len());
}

#[test]
fn nothing_goes_wild_with_lots_of_throwing_across_odd_monitors() {
    // Three monitors of different sizes, positions and scales.
    let mons = [monitor(1, 0.0, 0.0, 1920.0, 1080.0, 1.0), monitor(2, 1920.0, -300.0, 2560.0, 1440.0, 1.5), monitor(3, -1280.0, 400.0, 1280.0, 1024.0, 1.25)];
    let wins = taskbars(&mons);
    let mut w = calm_world(&mons, true);
    for k in 0..16 {
        let x = -1200.0 + k as f32 * 350.0;
        w.spawn_snowball(v2(x, 300.0), 6.0 + (k % 5) as f32 * 4.0, Vec2::ZERO);
    }
    for (k, kind) in [DecorKind::Gift, DecorKind::Carrot, DecorKind::Tree, DecorKind::Scarf].into_iter().enumerate() {
        w.spawn_decor(kind, v2(200.0 + k as f32 * 500.0, 200.0), Color::WHITE);
    }
    w.spawn_snowman(v2(900.0, 1032.0), SnowmanDesign::default());
    w.spawn_snowman(v2(3000.0, 1092.0), SnowmanDesign::default());
    let bounds = w.bounds;
    for frame in 0..(10.0 / DT) as usize {
        if frame % 60 == 0 {
            // Throw everything about, hard, in all directions.
            for i in 0..w.bodies.len() {
                let v = v2(w.rng.range(-3200.0, 3200.0), w.rng.range(-1400.0, 300.0));
                let b = &mut w.bodies[i];
                b.vel = v;
                b.spin = v.x * 0.01;
                b.thrown = true;
                b.support = snowfall_core::bodies::Support::None;
                b.grounded = false;
            }
            for _ in 0..10 {
                let p = v2(w.rng.range(-1200.0, 4400.0), w.rng.range(0.0, 900.0));
                let v = v2(w.rng.range(-1500.0, 1500.0), w.rng.range(-600.0, 0.0));
                w.spawn_spray(p, v, 8.0, 1.0, 0, false);
            }
            if let Some(d) = w.dog.as_mut() {
                if !d.is_airborne() {
                    d.vel = v2(if frame % 120 == 0 { 1500.0 } else { -1500.0 }, -700.0);
                    d.support = None;
                    d.state = DogState::Fall;
                }
            }
        }
        step(&mut w, &wins);
        for b in w.bodies.iter() {
            assert!(finite(b.pos) && finite(b.vel) && b.angle.is_finite() && b.r.is_finite(), "body went wild: {b:?}");
            assert!(b.pos.x > bounds.left() - 400.0 && b.pos.x < bounds.right() + 400.0, "body flew away: {:?}", b.pos);
        }
        for d in w.debris.iter() {
            assert!(finite(d.pos) && finite(d.vel), "debris went wild");
        }
        if let Some(d) = w.dog.as_ref() {
            assert!(finite(d.pos) && finite(d.vel), "the dog went wild");
        }
    }
    // Left alone, everything comes to rest on screen.
    for _ in 0..(6.0 / DT) as usize {
        step(&mut w, &wins);
    }
    assert!(!w.bodies.is_empty());
    for b in w.bodies.iter() {
        assert!(!b.thrown, "landed: {:?}", b.pos);
        assert!(on_a_monitor(&w, b.pos), "resting on screen: {:?}", b.pos);
    }
}
