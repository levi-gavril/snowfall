//! The dog menu: its items and commands, toys the dog fetches, chews,
//! plays tug with and brings back to the pointer, tricks on request,
//! treats caught in the air, naps, and a whistle blown at a point (from
//! the menu or the workshop toolbar).

use snowfall_core::bodies::{DecorKind, Toy};
use snowfall_core::config::{Config, DogCoat, DogConfig};
use snowfall_core::dog::{Dog, DogState, Trick, DOG_SIZE, WHISTLE_FX_LIFE};
use snowfall_core::dog_menu;
use snowfall_core::engine::{Command, Engine};
use snowfall_core::interaction::{MenuItem, MenuKind};
use snowfall_core::math::{v2, Rect, Vec2};
use snowfall_core::surfaces::{MonitorInfo, SurfaceKind, WindowInfo};
use snowfall_core::weather::WeatherPreset;
use snowfall_core::world::{Event, World};

const DT: f32 = 1.0 / 60.0;
const TASKBAR: u64 = 7;
/// Top of the (snowless) taskbar.
const GROUND: f32 = 1032.0;

fn monitor() -> MonitorInfo {
    MonitorInfo { id: 1, rect: Rect::new(0.0, 0.0, 1920.0, 1080.0), work: Rect::new(0.0, 0.0, 1920.0, 1032.0), scale: 1.0 }
}

fn taskbar() -> WindowInfo {
    WindowInfo { id: TASKBAR, rect: Rect::new(0.0, GROUND, 1920.0, 48.0), kind: SurfaceKind::Taskbar, dormant: false }
}

fn window(id: u64, x: f32, y: f32, w: f32, h: f32) -> WindowInfo {
    WindowInfo { id, rect: Rect::new(x, y, w, h), kind: SurfaceKind::Window, dormant: false }
}

fn config(dog: bool) -> Config {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Heavy;
    cfg.snowing = false;
    cfg.vehicles.auto_clean = false;
    cfg.dog.enabled = dog;
    cfg.dog.steal_cursor = false;
    cfg
}

fn world(seed: u64) -> World {
    let mut w = World::new(config(true), seed);
    w.set_monitors(&[monitor()]);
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

fn finite(d: &Dog) -> bool {
    [d.pos.x, d.pos.y, d.vel.x, d.vel.y, d.face, d.turn, d.speed, d.lean, d.ear, d.look, d.squash, d.tilt, d.hop, d.gait, d.wag, d.timer, d.tug, d.gaze.x, d.gaze.y].iter().all(|v| v.is_finite())
}

/// The dog sitting on the taskbar below `at` (where the pointer rests).
fn settled(w: &mut World, at: Vec2) -> Vec2 {
    for _ in 0..40 {
        step(w, &[taskbar()], Some(at));
    }
    let d = w.dog.as_mut().expect("the dog is there");
    d.state = DogState::Sit;
    d.timer = 0.0;
    d.dur = 60.0;
    d.bubble = None;
    for _ in 0..5 {
        step(w, &[taskbar()], Some(at));
    }
    dog(w).pos
}

fn leaves(items: &[MenuItem], out: &mut Vec<MenuItem>) {
    for it in items {
        if it.children.is_empty() {
            if !it.separator && it.id != 0 {
                out.push(it.clone());
            }
        } else {
            leaves(&it.children, out);
        }
    }
}

#[test]
fn menu_items_map_to_their_commands() {
    for enabled in [false, true] {
        let cfg = DogConfig { enabled, coat: DogCoat::Dalmatian, steal_cursor: !enabled };
        let items = dog_menu::items(&cfg);
        let mut all = Vec::new();
        leaves(&items, &mut all);
        let mut ids: Vec<u32> = all.iter().map(|i| i.id).collect();
        ids.sort_unstable();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "dog menu ids are unique");
        assert!(ids.iter().all(|id| (dog_menu::FIRST..=dog_menu::LAST).contains(id)), "{ids:?}");
        for it in all.iter() {
            assert!(dog_menu::command(it.id).is_some(), "no command for {:?}", it.label);
        }
        let get = |id: u32| all.iter().find(|i| i.id == id).unwrap();
        assert_eq!(get(dog_menu::ON).checked, enabled, "Dog on the desktop is ticked while it is");
        assert!(get(dog_menu::ON).enabled, "it can always be switched on");
        assert_eq!(get(dog_menu::POINTER).checked, !enabled);
        for (i, c) in DogCoat::ALL.iter().enumerate() {
            let it = get(dog_menu::COAT + i as u32);
            assert_eq!(it.checked, *c == DogCoat::Dalmatian, "only the current coat is ticked");
            assert!(it.enabled);
        }
        // Things to ask of the dog need the dog.
        for id in [dog_menu::CALL, dog_menu::WHISTLE, dog_menu::TREAT, dog_menu::NAP, dog_menu::TOY, dog_menu::TRICK + 2] {
            assert_eq!(get(id).enabled, enabled, "{}", get(id).label);
        }
        let subs: Vec<&str> = items.iter().filter(|i| !i.children.is_empty()).map(|i| i.label.as_str()).collect();
        assert_eq!(subs, ["Toys", "Tricks", "Coat"]);
    }
    assert_eq!(dog_menu::command(dog_menu::ON), Some(Command::ToggleDog));
    assert_eq!(dog_menu::command(dog_menu::CALL), Some(Command::CallDog));
    assert_eq!(dog_menu::command(dog_menu::WHISTLE), Some(Command::Whistle));
    assert_eq!(dog_menu::command(dog_menu::TREAT), Some(Command::DogTreat));
    assert_eq!(dog_menu::command(dog_menu::NAP), Some(Command::DogNap));
    assert_eq!(dog_menu::command(dog_menu::POINTER), Some(Command::ToggleDogPointer));
    for (i, t) in Toy::ALL.iter().enumerate() {
        assert_eq!(dog_menu::command(dog_menu::TOY + i as u32), Some(Command::DropToy(*t)));
    }
    for (i, t) in Trick::ALL.iter().enumerate() {
        assert_eq!(dog_menu::command(dog_menu::TRICK + i as u32), Some(Command::DogTrick(*t)));
    }
    for (i, c) in DogCoat::ALL.iter().enumerate() {
        assert_eq!(dog_menu::command(dog_menu::COAT + i as u32), Some(Command::SetDogCoat(*c)));
    }
    assert_eq!(dog_menu::command(dog_menu::TOY + 5), None);
    assert_eq!(dog_menu::command(0), None);
    assert_eq!(dog_menu::command(99), None);
    assert_eq!(dog_menu::command(150), None);
}

fn engine() -> Engine {
    let mut e = Engine::new(config(false), None, 4);
    e.set_monitors(&[monitor()]);
    e.world.snowing = false;
    e.sync_windows(&[taskbar()]);
    e
}

fn run(e: &mut Engine, frames: usize, cursor: Vec2) {
    for _ in 0..frames {
        e.sync_windows(&[taskbar()]);
        e.update(DT, Some(cursor));
    }
}

#[test]
fn the_engine_runs_dog_commands_and_a_right_click_on_the_dog_opens_its_menu() {
    let mut e = engine();
    let c = v2(900.0, 950.0);
    e.command(Command::SetDogCoat(DogCoat::Husky));
    assert_eq!(e.cfg.dog.coat, DogCoat::Husky);
    let steal = e.cfg.dog.steal_cursor;
    e.command(Command::ToggleDogPointer);
    assert_eq!(e.cfg.dog.steal_cursor, !steal);
    assert!(!e.cfg.dog.enabled);
    // Asking for a toy brings the dog.
    run(&mut e, 2, c);
    e.command(Command::DropToy(Toy::Ball));
    assert!(e.cfg.dog.enabled, "a toy brings the dog");
    assert!(e.world.bodies.iter().any(|b| b.toy() == Some(Toy::Ball)), "the ball is there");
    run(&mut e, 60, c);
    let d = e.world.dog.as_ref().expect("the dog came");
    assert_eq!(d.coat, DogCoat::Husky);
    // A right-click on the dog: its menu, the same as in the tray.
    let k = d.scale * DOG_SIZE;
    let on_dog = d.pos + v2(d.face * 8.0 * k, -26.0 * k);
    let menu = e.context_menu(on_dog).expect("the dog has a menu");
    assert_eq!(menu.kind, MenuKind::Dog);
    assert_eq!(menu.items[0].label, "Dog");
    let mut all = Vec::new();
    leaves(&menu.items, &mut all);
    let mut tray = Vec::new();
    leaves(&dog_menu::items(&e.cfg.dog), &mut tray);
    assert_eq!(all, tray, "the same items as the tray's dog menu");
    assert!(e.context_menu(v2(200.0, 200.0)).is_none(), "nothing to right-click on in empty space");
    // Choosing a trick from it.
    e.apply_menu(&menu, dog_menu::TRICK + 2);
    assert_eq!(e.world.dog.as_ref().unwrap().state, DogState::PlayDead);
    // Nap time and a treat through commands.
    run(&mut e, 300, c);
    e.command(Command::DogNap);
    assert_eq!(e.world.dog.as_ref().unwrap().state, DogState::Sleep);
    e.command(Command::DogTreat);
    assert!(matches!(e.world.dog.as_ref().unwrap().state, DogState::Beg(_)), "a treat wakes it up for a catch");
    // Switching it off from its own menu.
    e.apply_menu(&menu, dog_menu::ON);
    assert!(!e.cfg.dog.enabled);
}

#[test]
fn a_ball_dropped_far_away_is_fetched_and_brought_back_to_the_pointer() {
    let mut w = world(11);
    let c = v2(1400.0, 960.0);
    let home = settled(&mut w, c);
    assert!((home.x - c.x).abs() < 120.0, "the dog sits by the pointer, at {}", home.x);
    let id = w.drop_toy(Toy::Ball, Some(v2(500.0, 900.0))).expect("a ball");
    assert_eq!(dog(&w).want, Some(id), "the dog wants it");
    let (mut chased, mut picked, mut dropped) = (false, false, false);
    let mut farthest = f32::MAX;
    for _ in 0..(20.0 / DT) as usize {
        step(&mut w, &[taskbar()], Some(c));
        let d = dog(&w);
        assert!(finite(d));
        let b = w.body(id).expect("the ball is never lost");
        chased |= d.state == DogState::Chase(id);
        farthest = farthest.min(d.pos.x);
        if d.ball == Some(id) && d.toy.map(|t| t.0) == Some(Toy::Ball) {
            picked = true;
            assert!((b.pos - d.mouth()).len() < 20.0, "held in the mouth");
        }
        if picked && d.ball.is_none() {
            dropped = true;
            break;
        }
    }
    assert!(chased, "it runs after the ball");
    assert!(picked, "and picks it up");
    assert!(farthest < 700.0, "it went all the way over, got to {farthest}");
    assert!(dropped, "and drops it again");
    assert_eq!(dog(&w).state, DogState::PlayBow, "then asks for another throw");
    for _ in 0..90 {
        step(&mut w, &[taskbar()], Some(c));
    }
    let b = w.body(id).unwrap();
    assert!((b.pos.x - c.x).abs() < 150.0, "the ball is brought back near the pointer, at {}", b.pos.x);
    assert!(b.pos.y < GROUND && b.pos.y > GROUND - 40.0, "lying on the taskbar");
}

#[test]
fn every_toy_is_fetched_and_the_squeaky_one_squeaks() {
    let mut chewed = false;
    for (i, t) in Toy::ALL.iter().enumerate() {
        let mut w = world(20 + i as u64);
        let c = v2(1300.0, 960.0);
        settled(&mut w, c);
        let id = w.drop_toy(*t, Some(v2(650.0, 800.0))).expect("a toy");
        let mut squeaks = 0;
        let mut picked = false;
        let mut back = false;
        for _ in 0..(25.0 / DT) as usize {
            let ev = step(&mut w, &[taskbar()], Some(c));
            squeaks += ev.iter().filter(|e| matches!(e, Event::Squeak { .. })).count();
            let d = dog(&w);
            assert!(finite(d), "{t:?}");
            chewed |= matches!(d.state, DogState::Chew(_));
            picked |= d.toy.map(|x| x.0) == Some(*t);
            if picked && d.ball.is_none() {
                back = true;
                break;
            }
        }
        assert!(picked, "{t:?} is picked up");
        assert!(back, "{t:?} is brought back");
        for _ in 0..90 {
            step(&mut w, &[taskbar()], Some(c));
        }
        let b = w.body(id).expect("the toy is still there");
        assert!((b.pos.x - c.x).abs() < 170.0, "{t:?} lies near the pointer, at {}", b.pos.x);
        if *t == Toy::Squeaky {
            assert!(squeaks >= 2, "dropped and bitten, the duck squeaks ({squeaks})");
        } else {
            assert_eq!(squeaks, 0, "{t:?} does not squeak");
        }
    }
    assert!(chewed, "now and then it lies down to chew a toy first");
}

fn toy_world() -> World {
    let mut w = World::new(config(false), 2);
    w.set_monitors(&[monitor()]);
    w.snowing = false;
    w.sync_windows(&[taskbar()]);
    w
}

/// Throw a toy from the left and report where it first comes to rest on
/// the taskbar (x), and how high it bounced after first touching down.
fn throw(t: Toy, vel: Vec2) -> (f32, f32) {
    let mut w = toy_world();
    let id = w.spawn_decor(DecorKind::Toy(t), v2(150.0, 700.0), t.color(0));
    {
        let b = w.bodies.iter_mut().find(|b| b.id == id).unwrap();
        b.vel = vel;
        b.thrown = true;
        b.spin = 6.0;
    }
    let mut landed = None;
    let mut bounce = f32::MAX;
    for _ in 0..(12.0 / DT) as usize {
        step(&mut w, &[taskbar()], None);
        let b = w.body(id).expect("still there");
        assert!(b.pos.x.is_finite() && b.pos.y.is_finite() && b.angle.is_finite());
        if b.grounded && landed.is_none() {
            landed = Some(b.pos.x);
        }
        if landed.is_some() {
            bounce = bounce.min(b.pos.y);
        }
    }
    let b = w.body(id).unwrap();
    assert!(b.vel.len() < 5.0, "{t:?} comes to rest");
    if t != Toy::Ball && t != Toy::Squeaky {
        let flat = (b.angle / std::f32::consts::PI).round() * std::f32::consts::PI;
        assert!((b.angle - flat).abs() < 0.05, "{t:?} settles lying flat, angle {}", b.angle);
    }
    (landed.expect("it lands"), GROUND - b.r - bounce)
}

#[test]
fn a_frisbee_glides_a_ball_bounces_and_sticks_tumble_down() {
    let v = v2(700.0, -250.0);
    let (frisbee, _) = throw(Toy::Frisbee, v);
    let (stick, _) = throw(Toy::Stick, v);
    let (bone, _) = throw(Toy::Bone, v);
    assert!(frisbee > stick + 300.0, "the frisbee glides much further: {frisbee} vs {stick}");
    assert!(frisbee > bone + 300.0, "{frisbee} vs {bone}");
    let (_, up) = throw(Toy::Ball, v2(0.0, 300.0));
    assert!(up > 60.0, "the ball bounces back up {up} px");
    let (_, up) = throw(Toy::Stick, v2(0.0, 300.0));
    assert!(up < 25.0, "a stick barely bounces ({up} px)");
}

/// The dog carrying a toy (a bone, held by the dog at `c`).
fn carrying(w: &mut World, c: Vec2) -> u32 {
    settled(w, c);
    let id = w.drop_toy(Toy::Bone, Some(c + v2(-300.0, -100.0))).unwrap();
    for _ in 0..(12.0 / DT) as usize {
        step(w, &[taskbar()], Some(c));
        if dog(w).toy.is_some() {
            return id;
        }
    }
    panic!("the dog never picked the bone up");
}

#[test]
fn grabbing_the_toy_in_its_mouth_starts_a_tug_of_war() {
    let mut w = world(31);
    let c = v2(1200.0, 960.0);
    let id = carrying(&mut w, c);
    // Grab the toy right out of its mouth.
    let at = w.body(id).unwrap().pos;
    assert!(w.dog_toy_at(at), "the toy in the mouth can be grabbed");
    w.set_cursor(Some(at));
    assert!(w.begin_grab(at));
    step(&mut w, &[taskbar()], Some(at));
    assert_eq!(dog(&w).state, DogState::Tug(id), "tug of war!");
    assert_eq!(dog(&w).ball, Some(id), "it hangs on");
    // A gentle pull: it hangs on and pulls back.
    let x0 = dog(&w).pos.x;
    let dir = if dog(&w).face > 0.0 { 1.0 } else { -1.0 };
    let mut hand = at;
    for i in 0..60 {
        hand = at + v2(dir * i as f32 * 1.2, 0.0);
        step(&mut w, &[taskbar()], Some(hand));
        assert_eq!(dog(&w).state, DogState::Tug(id));
    }
    assert!(dog(&w).tug > 0.3, "it pulls back ({})", dog(&w).tug);
    assert!((dog(&w).pos.x - x0) * dir > 5.0, "and gets dragged a little");
    let b = w.body(id).unwrap();
    assert!((b.pos - dog(&w).mouth()).len() < 40.0, "the toy stays between its teeth and the hand");
    // Let go: the dog has won and trots off with it.
    w.end_grab();
    let mut kept = true;
    for _ in 0..30 {
        step(&mut w, &[taskbar()], Some(hand));
        kept &= dog(&w).ball == Some(id);
    }
    assert!(kept && dog(&w).toy.is_some(), "the dog keeps the toy: {:?}", dog(&w).state);
    // Grab it again and pull hard: it lets go and wants it thrown.
    let at = w.body(id).unwrap().pos;
    w.set_cursor(Some(at));
    assert!(w.begin_grab(at));
    step(&mut w, &[taskbar()], Some(at));
    assert_eq!(dog(&w).state, DogState::Tug(id));
    let mut let_go = false;
    for i in 0..40 {
        step(&mut w, &[taskbar()], Some(at + v2(-dir * i as f32 * 12.0, -(i as f32) * 6.0)));
        if dog(&w).ball.is_none() {
            let_go = true;
            break;
        }
    }
    assert!(let_go, "pulled hard, it lets go");
    assert_eq!(dog(&w).state, DogState::PlayBow, "... and asks for a throw");
    assert_eq!(dog(&w).want, Some(id));
    // The throw: off it goes after it.
    w.cursor.vel = v2(-dir * 900.0, -300.0);
    w.end_grab();
    let mut chased = false;
    for _ in 0..(4.0 / DT) as usize {
        step(&mut w, &[taskbar()], None);
        chased |= dog(&w).state == DogState::Chase(id);
    }
    assert!(chased, "the thrown toy is chased");
}

#[test]
fn tricks_on_request_are_done_and_the_dog_carries_on_after() {
    let expect = [
        (Trick::Sit, DogState::Sit),
        (Trick::RollOver, DogState::RollOver),
        (Trick::PlayDead, DogState::PlayDead),
        (Trick::Spin, DogState::Spin),
        (Trick::Dig, DogState::Dig),
        (Trick::Zoomies, DogState::Zoomies),
        (Trick::PlayBow, DogState::PlayBow),
    ];
    for (i, (trick, state)) in expect.iter().enumerate() {
        let mut w = world(40 + i as u64);
        let c = v2(900.0, 960.0);
        settled(&mut w, c);
        w.dog_trick(*trick);
        assert_eq!(dog(&w).state, *state, "{trick:?}");
        assert!(dog(&w).trick, "{trick:?} is a requested trick");
        let mut events = Vec::new();
        let mut lasted = 0.0;
        for _ in 0..(9.0 / DT) as usize {
            events.extend(step(&mut w, &[taskbar()], Some(c)));
            let d = dog(&w);
            assert!(finite(d), "{trick:?}");
            if d.state == *state && d.trick {
                lasted += DT;
            }
        }
        let d = dog(&w);
        assert!(lasted > 1.0, "{trick:?} is done properly, not cut short ({lasted} s)");
        assert!(!d.trick, "{trick:?} is over");
        assert_eq!(d.support, Some(TASKBAR), "{trick:?}: still on the taskbar");
        assert!((d.pos.y - GROUND).abs() < 2.0);
        if *trick == Trick::PlayDead {
            assert!(events.iter().any(|e| matches!(e, Event::Plop { .. })), "it flops over");
            assert!(events.iter().any(|e| matches!(e, Event::Yip { .. })), "and pops back up");
        }
    }
}

#[test]
fn a_treat_is_caught_in_the_air_and_crunched() {
    let mut caught = 0;
    for seed in 0..4u64 {
        let mut w = world(50 + seed);
        let c = v2(700.0 + seed as f32 * 200.0, 960.0);
        settled(&mut w, c);
        let id = w.dog_treat().expect("a treat");
        assert!(matches!(dog(&w).state, DogState::Beg(t) if t == id), "it watches the treat");
        let mut last = None;
        let mut munches = 0;
        let mut munching = false;
        for _ in 0..(5.0 / DT) as usize {
            let ev = step(&mut w, &[taskbar()], Some(c));
            munches += ev.iter().filter(|e| matches!(e, Event::Munch { .. })).count();
            munching |= dog(&w).state == DogState::Munch;
            assert!(finite(dog(&w)));
            match w.body(id) {
                Some(b) => last = Some((b.pos, b.grounded)),
                None => break,
            }
        }
        assert!(w.body(id).is_none(), "the treat is eaten");
        let (p, grounded) = last.expect("it flew first");
        if !grounded && p.y < GROUND - 30.0 {
            caught += 1;
        }
        assert!(munching, "crunch crunch");
        for _ in 0..(3.0 / DT) as usize {
            munches += step(&mut w, &[taskbar()], Some(c)).iter().filter(|e| matches!(e, Event::Munch { .. })).count();
        }
        assert!(munches >= 3, "it crunches it ({munches})");
        assert!(dog(&w).hearts > 0.3 || dog(&w).state == DogState::Sit, "and is happy about it");
    }
    assert!(caught >= 3, "it catches the treats in the air ({caught} of 4)");
}

#[test]
fn nap_time_it_curls_up_and_sleeps_and_is_not_woken_at_once() {
    let mut w = world(61);
    let c = v2(900.0, 960.0);
    let pos = settled(&mut w, c);
    w.dog_nap();
    assert_eq!(dog(&w).state, DogState::Sleep);
    assert!(dog(&w).dur >= 45.0, "a proper nap");
    // The pointer that chose "Nap time" wanders about close by.
    for i in 0..(3.0 / DT) as usize {
        step(&mut w, &[taskbar()], Some(pos + v2((i as f32 * 0.3).sin() * 30.0, -20.0)));
        assert_eq!(dog(&w).state, DogState::Sleep, "still asleep");
    }
}

#[test]
fn a_whistle_at_a_point_brings_the_dog_to_exactly_that_spot() {
    let mut w = world(71);
    let start = settled(&mut w, v2(400.0, 960.0));
    let spot = v2(1500.0, 990.0);
    w.whistle_at(spot);
    assert!(w.events.contains(&Event::Whistle));
    let fx = w.whistle_fx.expect("the whistle shows");
    assert_eq!(fx.pos, spot);
    assert_eq!(dog(&w).state, DogState::Come);
    let mut arrived = None;
    let mut fx_gone = None;
    for i in 0..(7.0 / DT) as usize {
        // The pointer wanders off: the dog still goes to the whistle.
        step(&mut w, &[taskbar()], Some(v2(300.0 + i as f32, 500.0)));
        if fx_gone.is_none() && w.whistle_fx.is_none() {
            fx_gone = Some(i as f32 * DT);
        }
        let d = dog(&w);
        assert!(finite(d));
        if arrived.is_none() && matches!(d.state, DogState::PlayBow | DogState::Sit) && (d.pos.x - spot.x).abs() < 60.0 {
            arrived = Some(i as f32 * DT);
        }
    }
    let t = arrived.expect("the dog gets to the whistle");
    assert!(t < 6.0, "quickly ({t} s from {})", start.x);
    assert!((dog(&w).pos.x - spot.x).abs() < 60.0, "and stays there, at {}", dog(&w).pos.x);
    let gone = fx_gone.expect("the whistle goes away");
    assert!((gone - WHISTLE_FX_LIFE).abs() < 0.1, "after {gone} s");

    // Whistling over a window far away: it pops up on it, under the point.
    let wins = [taskbar(), window(5, 1000.0, 400.0, 700.0, 500.0)];
    for _ in 0..30 {
        step(&mut w, &wins, Some(v2(300.0, 500.0)));
    }
    let spot = v2(1250.0, 380.0);
    w.whistle_at(spot);
    for _ in 0..90 {
        step(&mut w, &wins, Some(v2(300.0, 500.0)));
    }
    let d = dog(&w);
    assert_eq!(d.support, Some(5), "on the window under the whistle");
    assert!((d.pos.x - spot.x).abs() < 60.0, "right under it: {}", d.pos.x);
}

#[test]
fn the_workshop_whistle_blows_where_you_click() {
    let mut e = engine();
    e.command(Command::ToggleDog);
    let c = v2(400.0, 950.0);
    run(&mut e, 40, c);
    e.command(Command::Workshop);
    run(&mut e, 30, c);
    // Find the whistle on the toolbar.
    let r = e.toolbar.rect;
    let mut button = None;
    let mut x = r.x;
    while x < r.right() {
        let p = v2(x, r.center().y);
        if e.toolbar.item_at(p) == Some(snowfall_core::toolbar::Item::Whistle) {
            button = Some(p);
            break;
        }
        x += 4.0;
    }
    let button = button.expect("a whistle on the toolbar");
    assert!(e.mouse_down(button));
    e.mouse_up();
    assert!(e.toolbar.whistle, "the whistle is picked");
    let spot = v2(1300.0, 980.0);
    assert!(e.interactive_at(spot), "it works anywhere on the screen");
    assert!(e.mouse_down(spot));
    e.mouse_up();
    assert_eq!(e.world.whistle_fx.map(|f| f.pos), Some(spot), "the whistle shows where it was clicked");
    run(&mut e, 1, spot);
    assert!(e.last_events().contains(&Event::Whistle));
    run(&mut e, (6.0 / DT) as usize, spot);
    let d = e.world.dog.as_ref().unwrap();
    assert!((d.pos.x - spot.x).abs() < 60.0, "the dog came to the spot: {}", d.pos.x);
    // Picking a tool puts the whistle away.
    let tool = v2(r.x + 30.0, r.center().y);
    e.mouse_down(tool);
    e.mouse_up();
    assert!(!e.toolbar.whistle);
}

#[test]
fn a_busy_session_of_toys_tricks_and_treats_stays_finite() {
    let mut cfg = config(true);
    cfg.snowing = true;
    cfg.dog.steal_cursor = true;
    let mut w = World::new(cfg, 77);
    w.set_monitors(&[monitor()]);
    let frames = (60.0 / DT) as usize;
    let mut held: Option<u32> = None;
    for f in 0..frames {
        let t = f as f32 * DT;
        let wins = [taskbar(), window(9, 300.0 + 200.0 * (t * 0.5).sin(), 500.0, 600.0, 400.0)];
        w.sync_windows(&wins);
        let near = w.dog.as_ref().map(|d| d.pos).unwrap_or(v2(900.0, 900.0));
        let pointer = near + v2(150.0 * (t * 0.7).sin(), -120.0);
        w.set_cursor(Some(pointer));
        w.cursor_free = true;
        match f % 600 {
            30 => {
                w.drop_toy(Toy::ALL[(f / 600) % 5], Some(pointer));
            }
            150 => w.dog_trick(Trick::ALL[(f / 600) % 7]),
            300 => {
                w.dog_treat();
            }
            420 => w.whistle_at(pointer + v2(200.0, 0.0)),
            480 => {
                if let Some(id) = w.dog.as_ref().and_then(|d| d.ball) {
                    let at = w.body(id).map(|b| b.pos).unwrap_or(pointer);
                    w.set_cursor(Some(at));
                    if w.begin_grab(at) {
                        held = Some(id);
                    }
                }
            }
            540 if held.take().is_some() => {
                w.cursor.vel = v2(700.0, -400.0);
                w.end_grab();
            }
            _ => {}
        }
        if f % 900 == 899 {
            w.dog_nap();
        }
        w.step(DT);
        w.drain_events();
        if let Some(d) = w.dog.as_ref() {
            assert!(finite(d), "the dog went non-finite at {t}: {d:?}");
        }
        for b in w.bodies.iter() {
            assert!(b.pos.x.is_finite() && b.pos.y.is_finite() && b.vel.x.is_finite() && b.angle.is_finite(), "a body went non-finite at {t}");
        }
    }
    assert!(w.dog.is_some());
}
