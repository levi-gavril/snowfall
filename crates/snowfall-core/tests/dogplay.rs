//! Playing with the dog: pats that escalate, snapping at a teasing pointer
//! (without ever touching it), walking on air with frosty prints on the
//! glass, and snowballs rolled or thrown at it.

use snowfall_core::config::Config;
use snowfall_core::dog::{Dog, DogState, GlassPrint, Sky, DOG_SIZE, GLASS_PRINTS_MAX, GLASS_PRINT_LIFE};
use snowfall_core::math::{v2, Rect, Vec2};
use snowfall_core::surfaces::{MonitorInfo, SurfaceKind, WindowInfo};
use snowfall_core::weather::WeatherPreset;
use snowfall_core::world::{Event, World};

const DT: f32 = 1.0 / 60.0;
const TASKBAR: u64 = 7;

fn monitor(id: u64, x: f32) -> MonitorInfo {
    MonitorInfo { id, rect: Rect::new(x, 0.0, 1920.0, 1080.0), work: Rect::new(x, 0.0, 1920.0, 1032.0), scale: 1.0 }
}

fn taskbar() -> WindowInfo {
    WindowInfo { id: TASKBAR, rect: Rect::new(0.0, 1032.0, 1920.0, 48.0), kind: SurfaceKind::Taskbar, dormant: false }
}

fn window(id: u64, x: f32, y: f32, w: f32, h: f32) -> WindowInfo {
    WindowInfo { id, rect: Rect::new(x, y, w, h), kind: SurfaceKind::Window, dormant: false }
}

/// No snowfall, the dog switched on (pointer games as asked).
fn play_world(seed: u64, steal: bool) -> World {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Heavy;
    cfg.snowing = false;
    cfg.vehicles.auto_clean = false;
    cfg.dog.enabled = true;
    cfg.dog.steal_cursor = steal;
    let mut w = World::new(cfg, seed);
    w.set_monitors(&[monitor(1, 0.0)]);
    w.snowing = false;
    w.sync_windows(&[taskbar()]);
    w
}

fn step(w: &mut World, wins: &[WindowInfo], cursor: Option<Vec2>) -> Vec<Event> {
    w.sync_windows(wins);
    if cursor.is_some() {
        w.set_cursor(cursor);
    }
    w.step(DT);
    w.drain_events()
}

fn dog(w: &World) -> &Dog {
    w.dog.as_ref().expect("the dog is there")
}

fn force(w: &mut World, state: DogState, dur: f32) {
    let d = w.dog.as_mut().expect("the dog is there");
    d.state = state;
    d.timer = 0.0;
    d.dur = dur;
}

fn finite(d: &Dog) -> bool {
    [d.pos.x, d.pos.y, d.vel.x, d.vel.y, d.face, d.turn, d.speed, d.lean, d.ear, d.look, d.squash, d.tilt, d.hop, d.gait, d.wag, d.timer, d.burst, d.kick, d.gaze.x, d.gaze.y]
        .iter()
        .all(|v| v.is_finite())
}

/// Settle the dog on the taskbar (it appears below the pointer, mid-screen),
/// sitting, with the pointer resting high above it.
fn settled(w: &mut World) -> Vec2 {
    let far = v2(1000.0, 300.0);
    for _ in 0..40 {
        step(w, &[taskbar()], Some(far));
    }
    force(w, DogState::Sit, 60.0);
    for _ in 0..5 {
        step(w, &[taskbar()], Some(far));
    }
    dog(w).pos
}

fn click(w: &mut World, at: Vec2) -> bool {
    w.set_cursor(Some(at));
    let hit = w.dog_press(at);
    w.dog_release();
    hit
}

#[test]
fn petting_makes_it_happy_and_more_pats_escalate_to_zoomies() {
    let mut w = play_world(5, false);
    let pos = settled(&mut w);
    let body = pos + v2(dog(&w).face * 10.0 * DOG_SIZE, -24.0 * DOG_SIZE);
    assert!(click(&mut w, body), "a click on the dog lands");
    let d = dog(&w);
    assert!(matches!(d.state, DogState::Pet | DogState::Dance), "a pat makes it wiggle or dance: {:?}", d.state);
    assert!(d.hearts > 0.9 && d.burst > 0.9, "hearts burst out");
    assert_eq!(d.pets, 1);
    let mut events = Vec::new();
    for _ in 0..20 {
        events.extend(step(&mut w, &[taskbar()], Some(body)));
    }
    assert!(events.iter().any(|e| matches!(e, Event::Whine { .. } | Event::Yip { .. })), "it whines or yips happily: {events:?}");
    assert!(dog(&w).wag_speed > 20.0, "the tail goes like mad");

    // Keep patting: a dance, a roll onto its back for a belly rub, then zoomies.
    let mut seen = vec![dog(&w).state];
    let mut yips = 0;
    for _ in 0..8 {
        let p = dog(&w).pos + v2(0.0, -20.0 * DOG_SIZE);
        if !click(&mut w, p) {
            continue;
        }
        seen.push(dog(&w).state);
        for _ in 0..30 {
            let ev = step(&mut w, &[taskbar()], Some(p));
            yips += ev.iter().filter(|e| matches!(e, Event::Yip { .. })).count();
            assert!(finite(dog(&w)));
        }
        if dog(&w).state == DogState::Zoomies {
            break;
        }
    }
    assert!(seen.contains(&DogState::Dance) || seen.contains(&DogState::Belly), "pats escalate: {seen:?}");
    assert!(seen.contains(&DogState::Zoomies) || dog(&w).state == DogState::Zoomies, "lots of pats end in zoomies: {seen:?}");
    assert!(yips >= 1, "happy yips along the way");
    assert!(w.cursor_request.is_none(), "petting never moves the pointer");

    // A pause, and it starts counting again.
    for _ in 0..(6.0 / DT) as usize {
        step(&mut w, &[taskbar()], Some(v2(200.0, 300.0)));
    }
    let p = dog(&w).pos + v2(0.0, -20.0 * DOG_SIZE);
    if click(&mut w, p) {
        assert_eq!(dog(&w).pets, 1, "a new petting session");
    }
}

#[test]
fn a_belly_rub_makes_the_leg_kick() {
    let mut w = play_world(8, false);
    settled(&mut w);
    force(&mut w, DogState::Belly, 3.0);
    step(&mut w, &[taskbar()], None);
    let p = dog(&w).pos + v2(0.0, -14.0 * DOG_SIZE);
    assert!(click(&mut w, p));
    let d = dog(&w);
    assert_eq!(d.state, DogState::Belly, "it stays on its back for more");
    assert!(d.kick > 0.9, "and the hind leg kicks");
}

#[test]
fn snapping_at_a_teasing_pointer_never_takes_it() {
    let mut w = play_world(9, true);
    w.cursor_free = true;
    let pos = settled(&mut w);
    let face = dog(&w).face;
    let k = DOG_SIZE;
    let nose = pos + v2(face * 52.0 * k, -36.0 * k);
    let mut snaps = 0;
    let mut chomps = 0;
    let mut sparkle = false;
    let mut prev = DogState::Sit;
    for i in 0..(25.0 / DT) as usize {
        // Little circles just in front of its nose, never still.
        let a = i as f32 * 0.25;
        let p = nose + v2(a.cos() * 14.0, a.sin() * 10.0);
        let ev = step(&mut w, &[taskbar()], Some(p));
        assert!(w.cursor_request.is_none(), "a snap must never move the pointer (frame {i})");
        let d = dog(&w);
        assert!(!matches!(d.state, DogState::Stalk | DogState::Pounce | DogState::Carry | DogState::Return), "no pointer games while the user moves it: {:?}", d.state);
        assert!(finite(d));
        if d.state == DogState::Snap && prev != DogState::Snap {
            snaps += 1;
        }
        sparkle |= d.chomp.is_some();
        chomps += ev.iter().filter(|e| matches!(e, Event::Chomp { .. })).count();
        prev = d.state;
    }
    assert!(snaps >= 1 && chomps >= 1, "it snaps at the pointer ({snaps} snaps, {chomps} chomps)");
    assert!(sparkle, "a bite sparkle where the teeth met");
    assert!(chomps <= 25, "with a cool-down between bouts, not non-stop: {chomps}");
}

#[test]
fn a_still_pointer_by_the_nose_is_not_snapped_at() {
    let mut w = play_world(10, false);
    let pos = settled(&mut w);
    let p = pos + v2(dog(&w).face * 50.0 * DOG_SIZE, -34.0 * DOG_SIZE);
    for _ in 0..(6.0 / DT) as usize {
        let ev = step(&mut w, &[taskbar()], Some(p));
        assert!(!ev.iter().any(|e| matches!(e, Event::Chomp { .. })));
        assert_ne!(dog(&w).state, DogState::Snap);
    }
}

/// Send the dog up an invisible staircase from where it stands.
fn send_up(w: &mut World, to: Vec2, legs: u8) {
    let time = w.time;
    let mon = w.monitor_at(dog(w).pos).map(|m| m.work).unwrap();
    let d = w.dog.as_mut().unwrap();
    d.support = None;
    d.sky = Some(Sky { from: d.pos, to, tread: 16.0 * DOG_SIZE, area: mon, legs, down: false, target: None, since: time, near: true });
    d.state = DogState::AirWalk;
    d.timer = 0.0;
    d.dur = 60.0;
}

#[test]
fn walking_on_air_leaves_frosty_prints_that_fade_and_it_comes_back_down() {
    let mut w = play_world(11, false);
    let wins = [taskbar(), window(2, 1100.0, 600.0, 700.0, 432.0)];
    w.sync_windows(&wins);
    let start = settled(&mut w);
    let goal = v2(start.x + 450.0, start.y - 230.0);
    send_up(&mut w, goal, 1);
    let mut top = start.y;
    let mut rose = false;
    let mut most = 0;
    let mut landed = None;
    for i in 0..(70.0 / DT) as usize {
        step(&mut w, &wins, Some(v2(150.0, 150.0)));
        let d = dog(&w);
        assert!(finite(d), "finite at frame {i}: {d:?}");
        top = top.min(d.pos.y);
        if d.sky.is_some() {
            rose |= d.pos.y < start.y - 100.0;
            // Inside the monitor, and still easy to click.
            assert!(Rect::new(0.0, 0.0, 1920.0, 1080.0).contains(d.pos), "walks off the screen: {:?}", d.pos);
            assert!(w.dog_at(d.pos + v2(d.face * 8.0 * DOG_SIZE, -22.0 * DOG_SIZE)), "clickable while up there");
        }
        most = most.max(w.glass_prints.len());
        assert!(w.glass_prints.len() <= GLASS_PRINTS_MAX);
        if d.sky.is_none() && d.support.is_some() && !d.is_airborne() {
            landed = Some(i as f32 * DT);
            break;
        }
    }
    assert!(rose, "it climbed the invisible stairs (highest {top}, started {})", start.y);
    let t = landed.expect("the dog comes back down to a ledge");
    assert!(t < 65.0, "and not too late: {t}");
    assert!(most >= 10, "frosty prints on the glass on the way: {most}");
    // The prints climb with the stairs, and alternate near and far paws.
    assert!(w.glass_prints.iter().any(|g| g.pos.y < start.y - 60.0), "prints up in the air");
    assert!(w.glass_prints.iter().any(|g| g.far) && w.glass_prints.iter().any(|g| !g.far));
    let support = dog(&w).support.unwrap();
    assert!(support == TASKBAR || support == 2, "back on a real ledge");
    // Ten seconds later they have melted away.
    for _ in 0..((GLASS_PRINT_LIFE + 0.5) / DT) as usize {
        step(&mut w, &wins, Some(v2(150.0, 150.0)));
        assert!(w.glass_prints.iter().all(|g| g.age < GLASS_PRINT_LIFE));
    }
    if dog(&w).sky.is_none() {
        assert!(w.glass_prints.is_empty(), "every print fades out: {}", w.glass_prints.len());
    }
}

#[test]
fn glass_prints_are_capped() {
    let mut w = play_world(12, false);
    let start = settled(&mut w);
    // A wall of fresh prints, then a few more steps on air.
    for i in 0..(GLASS_PRINTS_MAX * 2) {
        w.glass_prints.push(GlassPrint { pos: v2(100.0 + i as f32, 500.0), ang: 0.0, size: 10.0, age: 0.0, far: false, seed: i as u32 });
    }
    send_up(&mut w, v2(start.x + 400.0, start.y - 200.0), 1);
    for _ in 0..90 {
        step(&mut w, &[taskbar()], Some(v2(150.0, 150.0)));
    }
    assert!(w.glass_prints.len() <= GLASS_PRINTS_MAX, "{} prints", w.glass_prints.len());
    assert!(w.glass_prints.iter().any(|g| g.pos.x > start.x - 100.0 && g.pos.y < start.y), "the newest are kept");
}

#[test]
fn now_and_then_it_walks_on_air_by_itself_and_stays_on_its_monitor() {
    // Two monitors; the dog lives on the second one.
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Heavy;
    cfg.snowing = false;
    cfg.vehicles.auto_clean = false;
    cfg.dog.enabled = true;
    cfg.dog.steal_cursor = false;
    let mut w = World::new(cfg, 21);
    w.set_monitors(&[monitor(1, 0.0), monitor(2, 1920.0)]);
    w.snowing = false;
    let wins = [WindowInfo { id: 8, rect: Rect::new(1920.0, 1032.0, 1920.0, 48.0), kind: SurfaceKind::Taskbar, dormant: false }, window(3, 2300.0, 500.0, 800.0, 532.0)];
    let pointer = v2(2600.0, 300.0);
    w.set_cursor(Some(pointer));
    let mut went_up = false;
    let mut came_down = false;
    for i in 0..(700.0 / DT) as usize {
        step(&mut w, &wins, Some(pointer));
        let d = dog(&w);
        assert!(finite(d), "finite at {i}");
        if let Some(sk) = d.sky {
            went_up = true;
            assert!(d.pos.x >= 1920.0 && d.pos.x <= 3840.0 && d.pos.y >= 0.0 && d.pos.y <= 1080.0, "stays on its monitor: {:?}", d.pos);
            if !sk.down {
                assert!((sk.to - pointer).len() > 200.0, "never heads for the pointer: {:?}", sk.to);
            }
        } else if went_up && d.support.is_some() {
            came_down = true;
        }
        if went_up && came_down {
            break;
        }
    }
    assert!(went_up, "it should go for a walk on air within a few minutes");
    assert!(came_down, "and come back to a ledge");
}

#[test]
fn a_fast_snowball_bowls_the_dog_over_and_it_gets_up_again() {
    let mut w = play_world(13, false);
    let pos = settled(&mut w);
    let id = w.spawn_snowball(pos + v2(-300.0, -9.0), 8.0, v2(1000.0, 0.0));
    let mut tumbled = false;
    let mut yip = false;
    let mut up_again = None;
    for i in 0..(6.0 / DT) as usize {
        let ev = step(&mut w, &[taskbar()], Some(v2(200.0, 300.0)));
        yip |= ev.iter().any(|e| matches!(e, Event::Yip { .. }));
        let d = dog(&w);
        assert!(finite(d));
        if d.state == DogState::Tumble {
            tumbled = true;
        } else if tumbled && up_again.is_none() {
            up_again = Some((i, d.state));
        }
    }
    assert!(tumbled, "the snowball should bowl the dog over");
    assert!(yip, "with a yelp");
    let (_, after) = up_again.expect("it gets back up");
    assert!(matches!(after, DogState::Shake | DogState::Chase(_) | DogState::Bark | DogState::Sit), "and shakes it off: {after:?}");
    let d = dog(&w);
    assert_eq!(d.support, Some(TASKBAR), "still on its ledge");
    assert!(!matches!(d.state, DogState::Tumble));
    assert!(w.body(id).is_some(), "the snowball is still about");
}

#[test]
fn a_slow_snowball_is_booped_or_jumped_and_a_big_one_dodged() {
    let mut w = play_world(14, false);
    let pos = settled(&mut w);
    w.spawn_snowball(pos + v2(-130.0, -7.0), 6.0, v2(210.0, 0.0));
    let mut played = None;
    for _ in 0..(3.0 / DT) as usize {
        step(&mut w, &[taskbar()], Some(v2(200.0, 300.0)));
        let st = dog(&w).state;
        if matches!(st, DogState::Nudge(_) | DogState::Hurdle | DogState::Tumble) {
            played = Some(st);
            break;
        }
    }
    let st = played.expect("a rolling snowball gets a reaction");
    assert!(matches!(st, DogState::Nudge(_) | DogState::Hurdle), "a slow one is played with, not a tumble: {st:?}");

    let mut w = play_world(15, false);
    let pos = settled(&mut w);
    w.spawn_snowball(pos + v2(-320.0, -30.0), 30.0, v2(420.0, 0.0));
    let mut dodged = false;
    for _ in 0..(3.0 / DT) as usize {
        step(&mut w, &[taskbar()], Some(v2(200.0, 300.0)));
        dodged |= dog(&w).state == DogState::Startle && dog(&w).hop > 0.0;
    }
    assert!(dodged, "a big ball makes it hop out of the way");
}

#[test]
fn a_snowball_wakes_a_sleeping_dog_grumpily() {
    let mut w = play_world(16, false);
    let pos = settled(&mut w);
    force(&mut w, DogState::Sleep, 60.0);
    step(&mut w, &[taskbar()], None);
    w.spawn_snowball(pos + v2(-60.0, -8.0), 7.0, v2(240.0, 0.0));
    let mut grumpy = false;
    for _ in 0..(2.0 / DT) as usize {
        step(&mut w, &[taskbar()], None);
        grumpy |= dog(&w).state == DogState::Grumpy;
    }
    assert!(grumpy, "woken up, and not pleased");
}

#[test]
fn idle_fidgets_and_new_sounds_happen_over_a_quiet_spell() {
    let mut w = play_world(17, false);
    let mut fidgets = std::collections::HashSet::new();
    let mut sounds = 0;
    for _ in 0..(240.0 / DT) as usize {
        let ev = step(&mut w, &[taskbar()], Some(v2(100.0, 100.0)));
        sounds += ev.iter().filter(|e| matches!(e, Event::Sneeze { .. } | Event::Snuffle { .. })).count();
        if let DogState::Fidget(f) = dog(&w).state {
            fidgets.insert(format!("{f:?}"));
        }
        assert!(finite(dog(&w)));
    }
    assert!(fidgets.len() >= 3, "a few different fidgets: {fidgets:?}");
    assert!(sounds >= 1, "a sniff or a sneeze now and then");
}
