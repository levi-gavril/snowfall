//! Behaviour tests for the pet dog: paw prints, digging, diving, the
//! whistle, fetch, play bows and a long busy run with moving windows.

use snowfall_core::config::Config;
use snowfall_core::dog::{Dog, DogState, DOG_SIZE};
use snowfall_core::math::{v2, Rect, Vec2};
use snowfall_core::particles::DebrisKind;
use snowfall_core::surfaces::{MonitorInfo, SurfaceKind, WindowInfo, PRINT_DIG, PRINT_PAW};
use snowfall_core::weather::WeatherPreset;
use snowfall_core::world::{Event, World, CELL};

const DT: f32 = 1.0 / 60.0;
const TASKBAR: u64 = 7;

fn monitor() -> MonitorInfo {
    MonitorInfo { id: 1, rect: Rect::new(0.0, 0.0, 1920.0, 1080.0), work: Rect::new(0.0, 0.0, 1920.0, 1032.0), scale: 1.0 }
}

fn taskbar() -> WindowInfo {
    WindowInfo { id: TASKBAR, rect: Rect::new(0.0, 1032.0, 1920.0, 48.0), kind: SurfaceKind::Taskbar, dormant: false }
}

fn window(id: u64, x: f32, y: f32, w: f32, h: f32) -> WindowInfo {
    WindowInfo { id, rect: Rect::new(x, y, w, h), kind: SurfaceKind::Window, dormant: false }
}

/// A desktop with only a taskbar, no snowfall and the dog switched on
/// (pointer games off unless a test turns them on).
fn dog_world(preset: WeatherPreset) -> World {
    let mut cfg = Config::default();
    cfg.weather = preset;
    cfg.snowing = false;
    cfg.vehicles.auto_clean = false;
    cfg.dog.enabled = true;
    cfg.dog.steal_cursor = false;
    let mut w = World::new(cfg, 3);
    w.set_monitors(&[monitor()]);
    w.snowing = false;
    w.sync_windows(&[taskbar()]);
    w
}

/// An even layer of snow on the taskbar.
fn blanket(w: &mut World, depth: f32, dens: f32) {
    let s = w.surfaces.iter_mut().find(|s| s.id == TASKBAR).unwrap();
    for i in 0..s.hf.len() {
        s.hf.h[i] = depth;
        s.hf.d[i] = dens;
    }
}

fn step(w: &mut World, cursor: Option<Vec2>) {
    w.sync_windows(&[taskbar()]);
    if cursor.is_some() {
        w.set_cursor(cursor);
    }
    w.step(DT);
}

fn dog(w: &World) -> &Dog {
    w.dog.as_ref().expect("the dog is there")
}

/// Make the dog do something right now.
fn force(w: &mut World, state: DogState, dur: f32) {
    let d = w.dog.as_mut().expect("the dog is there");
    d.state = state;
    d.timer = 0.0;
    d.dur = dur;
}

/// Water-equivalent mass of all snow: lying on surfaces and in flight.
fn snow_mass(w: &World) -> f32 {
    let lying: f32 = w.surfaces.iter().map(|s| s.hf.mass()).sum();
    let fresh = w.surfaces.iter().find(|s| s.id == TASKBAR).map(|s| s.hf.fresh).unwrap_or(0.3);
    let flying: f32 = w.debris.iter().filter(|d| matches!(d.kind, DebrisKind::Spray | DebrisKind::Chunk)).map(|d| d.area * if d.dens > 0.0 { d.dens } else { fresh }).sum();
    lying + flying
}

fn count(events: &[Event], f: impl Fn(&Event) -> bool) -> usize {
    events.iter().filter(|e| f(e)).count()
}

fn dog_is_finite(d: &Dog) -> bool {
    [
        d.pos.x,
        d.pos.y,
        d.vel.x,
        d.vel.y,
        d.face,
        d.turn,
        d.speed,
        d.lean,
        d.ear,
        d.look,
        d.squash,
        d.tilt,
        d.hop,
        d.sink,
        d.gait,
        d.wag,
        d.wag_speed,
        d.target_x,
        d.dig_x,
        d.snow_on,
        d.pant,
        d.hearts,
        d.timer,
        d.legs_out,
    ]
    .iter()
    .all(|v| v.is_finite())
}

fn world_is_finite(w: &World) -> bool {
    w.surfaces.iter().all(|s| s.hf.h.iter().chain(s.hf.d.iter()).chain(s.water.h.iter()).chain(s.ice.h.iter()).chain(s.temp.iter()).chain(s.prints.iter()).all(|v| v.is_finite()))
        && w.debris.iter().all(|d| d.pos.x.is_finite() && d.pos.y.is_finite() && d.area.is_finite())
        && w.bodies.iter().all(|b| b.pos.x.is_finite() && b.pos.y.is_finite() && b.r.is_finite())
}

#[test]
fn paw_prints_appear_where_the_dog_walks_in_snow() {
    let mut w = dog_world(WeatherPreset::Heavy);
    blanket(&mut w, 14.0, 0.1);
    let c = v2(600.0, 1000.0);
    for _ in 0..30 {
        step(&mut w, Some(c));
    }
    w.set_cursor(None);
    let start = dog(&w).pos.x;
    assert!((start - 600.0).abs() < 200.0, "the dog should appear below the pointer, x={start}");
    let goal = start + 500.0;
    force(&mut w, DogState::Walk, 30.0);
    w.dog.as_mut().unwrap().target_x = goal;
    let mut paws = 0;
    for _ in 0..(12.0 / DT) as usize {
        step(&mut w, None);
        paws += count(&w.drain_events(), |e| matches!(e, Event::Paw { .. }));
        if (dog(&w).pos.x - goal).abs() < 8.0 {
            break;
        }
    }
    assert!((dog(&w).pos.x - goal).abs() < 20.0, "the dog should have walked over, at {}", dog(&w).pos.x);
    assert!(paws > 20, "every paw in the snow makes a sound, got {paws}");

    let s = w.surface(TASKBAR).unwrap();
    let cell = |x: f32| ((x - s.rect.x) / CELL) as usize;
    let (a, b) = (cell(start + 60.0), cell(goal - 60.0));
    let marked: Vec<usize> = (a..b).filter(|&i| s.prints[i] > 0.05 && s.print_kind[i] == PRINT_PAW).collect();
    assert!(marked.len() * 3 > b - a, "a trail of paw prints should follow the dog: {} of {} columns", marked.len(), b - a);
    // Pressed snow is lower and denser than the untouched snow far away.
    let far = cell(1700.0);
    assert_eq!(s.prints[far], 0.0, "no prints where the dog never went");
    let trail_h = marked.iter().map(|&i| s.hf.h[i]).sum::<f32>() / marked.len() as f32;
    let trail_d = marked.iter().map(|&i| s.hf.d[i]).sum::<f32>() / marked.len() as f32;
    assert!(trail_h < s.hf.h[far] * 0.95, "prints are pressed down: {trail_h} vs {}", s.hf.h[far]);
    assert!(trail_d > s.hf.d[far] * 1.05, "pressed snow is denser: {trail_d} vs {}", s.hf.d[far]);
    assert!(world_is_finite(&w));
}

#[test]
fn digging_makes_a_hole_and_keeps_the_snow() {
    let mut w = dog_world(WeatherPreset::Relax);
    blanket(&mut w, 16.0, 0.12);
    let c = v2(900.0, 1000.0);
    for _ in 0..5 {
        step(&mut w, Some(c));
    }
    w.set_cursor(None);
    let m0 = snow_mass(&w);
    force(&mut w, DogState::Dig, 3.0);
    let mut digs = 0;
    let mut flying = 0;
    for _ in 0..(3.2 / DT) as usize {
        step(&mut w, None);
        digs += count(&w.drain_events(), |e| matches!(e, Event::Dig { .. }));
        flying = flying.max(w.debris.iter().filter(|d| d.kind == DebrisKind::Spray).count());
        if dog(&w).state != DogState::Dig {
            break;
        }
    }
    let (hole_x, face, pos) = (dog(&w).dig_x, dog(&w).face, dog(&w).pos);
    assert!((hole_x - (pos.x + face * 16.0 * DOG_SIZE)).abs() < 4.0, "the hole is under the front paws");
    // Lie down so nothing else disturbs the snow while the thrown snow lands.
    force(&mut w, DogState::Sleep, 100.0);
    for _ in 0..(3.0 / DT) as usize {
        step(&mut w, None);
    }
    assert!(digs >= 12, "digging scratches audibly, got {digs} sounds");
    assert!(flying >= 4, "snow should fly back from the paws, saw {flying} clumps in the air");

    let s = w.surface(TASKBAR).unwrap();
    let cell = |x: f32| ((x - s.rect.x) / CELL) as usize;
    let hole = (cell(hole_x - 6.0)..=cell(hole_x + 6.0)).map(|i| s.hf.h[i]).fold(f32::MAX, f32::min);
    assert!(hole < 16.0 * 0.6, "digging should leave a hole, deepest point {hole}");
    assert!((cell(hole_x - 6.0)..=cell(hole_x + 6.0)).any(|i| s.print_kind[i] == PRINT_DIG), "the hole is marked as dug");
    // The snow went somewhere behind the dog.
    let (b0, b1) = if face > 0.0 { (pos.x - 220.0, pos.x - 10.0) } else { (pos.x + 10.0, pos.x + 220.0) };
    let heap = (cell(b0)..cell(b1)).map(|i| s.hf.h[i]).fold(0.0, f32::max);
    assert!(heap > 16.5, "thrown snow piles up behind, highest {heap}");
    let m1 = snow_mass(&w);
    assert!((m1 - m0).abs() < m0 * 0.02, "digging moves snow but keeps its mass: {m0} -> {m1}");
}

#[test]
fn mousing_dive_punches_a_crater_in_deep_powder() {
    let mut w = dog_world(WeatherPreset::Heavy);
    blanket(&mut w, 30.0, 0.08);
    let c = v2(1000.0, 980.0);
    for _ in 0..5 {
        step(&mut w, Some(c));
    }
    w.set_cursor(None);
    let m0 = snow_mass(&w);
    force(&mut w, DogState::Dive, 10.0);
    let mut peak: f32 = 0.0;
    let mut plops = 0;
    let mut buried = false;
    let mut nose = 0.0;
    for _ in 0..(5.0 / DT) as usize {
        step(&mut w, None);
        let d = dog(&w);
        peak = peak.max(d.hop);
        buried |= d.state == DogState::Dive && d.phase == 2;
        if d.state == DogState::Dive {
            nose = d.pos.x + d.face * 22.0 * DOG_SIZE;
        }
        let shaking = d.state == DogState::Shake;
        plops += count(&w.drain_events(), |e| matches!(e, Event::Plop { .. }));
        if shaking {
            break;
        }
    }
    assert!(peak > 40.0, "the dog leaps high before diving, peak {peak}");
    assert!(buried && plops >= 1, "it lands head-first in the snow");
    assert_eq!(dog(&w).state, DogState::Shake, "then pops out and shakes");
    let crater_at = |w: &World| {
        let s = w.surface(TASKBAR).unwrap();
        let cell = |x: f32| ((x - s.rect.x) / CELL) as usize;
        (cell(nose - 8.0)..=cell(nose + 8.0)).map(|i| s.hf.h[i]).fold(f32::MAX, f32::min)
    };
    let fresh = crater_at(&w);
    assert!(fresh < 30.0 * 0.6, "a crater where the head went in, depth left {fresh}");
    force(&mut w, DogState::Sleep, 100.0);
    for _ in 0..(3.0 / DT) as usize {
        step(&mut w, None);
    }
    // Powder slumps back in, but a dip remains.
    let settled = crater_at(&w);
    assert!(settled < 30.0 * 0.9, "the crater softens but stays, depth left {settled}");
    let m1 = snow_mass(&w);
    assert!((m1 - m0).abs() < m0 * 0.03, "the crater's snow is sprayed around, not lost: {m0} -> {m1}");
}

#[test]
fn a_whistle_brings_the_dog_running_to_the_pointer() {
    let mut w = dog_world(WeatherPreset::Heavy);
    blanket(&mut w, 8.0, 0.1);
    let far = v2(300.0, 1000.0);
    for _ in 0..30 {
        step(&mut w, Some(far));
    }
    force(&mut w, DogState::Sit, 60.0);
    for _ in 0..10 {
        step(&mut w, Some(far));
    }
    assert!((dog(&w).pos.x - 300.0).abs() < 200.0);
    let c = v2(1500.0, 990.0);
    w.set_cursor(Some(c));
    w.whistle_for_dog();
    assert!(w.events.contains(&Event::Whistle));
    assert!(dog(&w).whistled && dog(&w).state == DogState::Come, "it comes running");
    let mut arrived = None;
    let mut leapt = false;
    let mut fastest: f32 = 0.0;
    for i in 0..(6.0 / DT) as usize {
        step(&mut w, Some(c));
        let d = dog(&w);
        leapt |= d.state == DogState::Jump;
        fastest = fastest.max(d.speed.abs());
        if matches!(d.state, DogState::PlayBow | DogState::Sit) && d.hearts > 0.0 && (d.pos.x - c.x).abs() < 90.0 {
            arrived = Some(i as f32 * DT);
            break;
        }
    }
    let t = arrived.expect("the dog should reach the pointer and be happy about it");
    assert!(t < 5.0, "it should come quickly, took {t} s");
    assert!(leapt, "it leaps the last bit");
    assert!(fastest > 250.0, "a full gallop, top speed {fastest}");
    assert_eq!(dog(&w).support, Some(TASKBAR));
    assert!(w.cursor_request.is_none(), "a whistle never moves the pointer");
}

#[test]
fn the_dog_fetches_a_small_thrown_snowball_back_to_the_pointer() {
    let mut w = dog_world(WeatherPreset::Heavy);
    let c = v2(700.0, 980.0);
    for _ in 0..30 {
        step(&mut w, Some(c));
    }
    force(&mut w, DogState::Sit, 60.0);
    step(&mut w, Some(c));
    let id = w.spawn_snowball(v2(700.0, 900.0), 7.0, v2(800.0, -300.0));
    let mut fetched = false;
    let mut farthest: f32 = 0.0;
    let mut dropped = false;
    for _ in 0..(20.0 / DT) as usize {
        step(&mut w, Some(c));
        let d = dog(&w);
        let b = w.body(id).expect("the snowball survives");
        farthest = farthest.max(b.pos.x);
        if d.state == DogState::Fetch(id) && d.ball == Some(id) {
            fetched = true;
            assert!((b.pos - d.mouth()).len() < 2.0 * b.r, "the ball is held in the mouth");
        }
        if fetched && d.ball.is_none() {
            dropped = true;
            break;
        }
    }
    assert!(fetched, "the dog should pick the snowball up");
    assert!(dropped, "and drop it again");
    assert!(farthest > 1000.0, "the ball flew off first, farthest {farthest}");
    assert_eq!(dog(&w).state, DogState::PlayBow, "then asks for another throw");
    for _ in 0..60 {
        step(&mut w, Some(c));
    }
    let b = w.body(id).unwrap();
    assert!((b.pos.x - c.x).abs() < 150.0, "the ball is brought back near the pointer, at {}", b.pos.x);
}

#[test]
fn wiggling_the_pointer_near_the_dog_invites_a_play_bow() {
    let mut w = dog_world(WeatherPreset::Heavy);
    let c = v2(900.0, 980.0);
    for _ in 0..30 {
        step(&mut w, Some(c));
    }
    force(&mut w, DogState::Sit, 60.0);
    step(&mut w, Some(c));
    let head = dog(&w).pos + v2(dog(&w).face * 40.0, -60.0);
    let mut bowed = false;
    for i in 0..120 {
        let p = head + v2(if (i / 4) % 2 == 0 { 30.0 } else { -30.0 }, 0.0);
        step(&mut w, Some(p));
        bowed |= dog(&w).state == DogState::PlayBow;
    }
    assert!(bowed, "waving the pointer about should make the dog play-bow");
}

#[test]
fn a_long_busy_day_with_moving_windows_stays_finite() {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Heavy;
    cfg.dog.enabled = true;
    cfg.dog.steal_cursor = true;
    let mut w = World::new(cfg, 99);
    w.set_monitors(&[monitor()]);
    let mut pointer = v2(960.0, 900.0);
    let frames = (100.0 / DT) as usize;
    for f in 0..frames {
        let t = f as f32 * DT;
        // One window glides around, another resizes and is sometimes minimised,
        // and now and then the first one gets shaken hard.
        let shake = if (t as i32) % 23 == 0 {
            if f % 2 == 0 {
                90.0
            } else {
                -90.0
            }
        } else {
            0.0
        };
        let mut wins = vec![taskbar(), window(42, 300.0 + 250.0 * (t * 0.7).sin() + shake, 450.0 + 120.0 * (t * 0.45).cos(), 700.0, 450.0)];
        if (t as i32 / 9) % 3 != 2 {
            wins.push(window(43, 1150.0, 650.0 + 40.0 * (t * 1.3).sin(), 350.0 + 200.0 * (t * 0.3).sin().abs(), 300.0));
        }
        w.sync_windows(&wins);
        // The pointer rests, wiggles by the dog, or follows the dog when it is carried.
        let near = w.dog.as_ref().map(|d| d.pos).unwrap_or(pointer);
        pointer = match w.cursor_request {
            Some(q) => q,
            None if (t as i32 / 6) % 2 == 0 => v2(960.0, 900.0),
            None => near + v2(60.0 * (t * 25.0).sin(), -80.0),
        };
        w.set_cursor(Some(pointer));
        w.cursor_free = (t as i32 / 20) % 2 == 0;
        if f % 300 == 150 {
            // Throw a small snowball past the dog.
            let p = near + v2(-40.0, -90.0);
            w.spawn_snowball(p, 6.0, v2(500.0, -250.0));
        }
        if f % 660 == 400 {
            w.whistle_for_dog();
        }
        if f % 1020 == 700 {
            w.call_dog();
        }
        if f % 780 == 500 {
            // Pick the dog up, carry it a bit and drop it.
            let p = near + v2(0.0, -30.0);
            if w.dog_press(p) {
                for i in 0..20 {
                    w.set_cursor(Some(p + v2(i as f32 * 8.0, -(i as f32) * 6.0)));
                    w.sync_windows(&wins);
                    w.step(DT);
                }
                w.dog_release();
            }
        }
        w.step(DT);
        if let Some(d) = w.dog.as_ref() {
            assert!(dog_is_finite(d), "dog went non-finite at t={t}: {d:?}");
        }
        if f % 60 == 0 {
            assert!(world_is_finite(&w), "world went non-finite at t={t}");
        }
        w.drain_events();
    }
    assert!(w.dog.is_some());
    assert!(world_is_finite(&w));
}
