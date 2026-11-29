//! Snow physics: impacts, slab avalanches, tracks and the sounds they make.

use snowfall_core::config::Config;
use snowfall_core::math::{v2, Rect};
use snowfall_core::particles::{Debris, DebrisKind};
use snowfall_core::surfaces::{MonitorInfo, SurfaceKind, WindowInfo, PRINT_ROLL, PRINT_TRACK};
use snowfall_core::vehicles::VehicleKind;
use snowfall_core::weather::{WeatherParams, WeatherPreset};
use snowfall_core::world::{Event, World};

const DT: f32 = 1.0 / 60.0;
const TASKBAR: u64 = 7;
const WIN: u64 = 42;

fn monitor() -> MonitorInfo {
    MonitorInfo { id: 1, rect: Rect::new(0.0, 0.0, 1920.0, 1080.0), work: Rect::new(0.0, 0.0, 1920.0, 1032.0), scale: 1.0 }
}

fn taskbar() -> WindowInfo {
    WindowInfo { id: TASKBAR, rect: Rect::new(0.0, 1032.0, 1920.0, 48.0), kind: SurfaceKind::Taskbar, dormant: false }
}

fn window(x: f32, y: f32) -> WindowInfo {
    WindowInfo { id: WIN, rect: Rect::new(x, y, 600.0, 300.0), kind: SurfaceKind::Window, dormant: false }
}

/// No snowfall, no wind, a fixed air temperature: only what a test does
/// moves snow around.
fn calm_world(temperature: f32) -> World {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Custom;
    cfg.custom_weather = WeatherParams { wind_speed: 0.0, gustiness: 0.0, turbulence: 0.0, melt_rate: 0.0, temperature, ..Default::default() };
    cfg.vehicles.auto_clean = false;
    cfg.snowing = false;
    let mut w = World::new(cfg, 3);
    w.set_monitors(&[monitor()]);
    w
}

fn step(w: &mut World, wins: &[WindowInfo], events: &mut Vec<Event>) {
    w.sync_windows(wins);
    w.step(DT);
    events.extend(w.drain_events());
}

fn run(w: &mut World, seconds: f32, wins: &[WindowInfo], events: &mut Vec<Event>) {
    for _ in 0..(seconds / DT) as usize {
        step(w, wins, events);
    }
}

fn index_of(w: &World, kind: SurfaceKind) -> usize {
    w.surfaces.iter().position(|s| s.kind == kind).unwrap()
}

/// Fill a surface with a uniform layer of snow.
fn fill(w: &mut World, si: usize, h: f32, d: f32, temp: f32) {
    let s = &mut w.surfaces[si];
    s.ensure_thermal(temp);
    s.hf.h.iter_mut().for_each(|v| *v = h);
    s.hf.d.iter_mut().for_each(|v| *v = d);
    s.temp.iter_mut().for_each(|v| *v = temp);
}

/// All snow in the world as water-equivalent mass: on surfaces and in flight.
fn total_mass(w: &World) -> f32 {
    let on: f32 = w.surfaces.iter().map(|s| s.hf.mass()).sum();
    let flying: f32 = w.debris.iter().filter(|d| matches!(d.kind, DebrisKind::Chunk | DebrisKind::Spray)).map(|d| d.area * d.dens).sum();
    on + flying
}

fn chunk(x: f32, y: f32, vy: f32, r: f32, dens: f32) -> Debris {
    Debris {
        pos: v2(x, y),
        vel: v2(0.0, vy),
        area: std::f32::consts::PI * r * r,
        r,
        kind: DebrisKind::Chunk,
        life: 30.0,
        max_life: 30.0,
        rot: 0.0,
        spin: 0.0,
        src: 0,
        ignore_t: 0.0,
        no_land: false,
        into_depth: false,
        seed: 1,
        dens,
    }
}

fn count(events: &[Event], f: impl Fn(&Event) -> bool) -> usize {
    events.iter().filter(|e| f(e)).count()
}

#[test]
fn a_chunk_bursts_in_powder_and_leaves_a_crater_without_losing_snow() {
    let mut w = calm_world(-12.0);
    let wins = [];
    w.sync_windows(&wins);
    let fl = index_of(&w, SurfaceKind::Floor);
    fill(&mut w, fl, 24.0, 0.07, -12.0);
    w.debris.push(chunk(960.0, 700.0, 400.0, 9.0, 0.12));
    let m0 = total_mass(&w);
    let mut events = Vec::new();
    let mut sprays = 0;
    let mut puffs = 0;
    let mut dip: f32 = 0.0;
    for _ in 0..(4.0 / DT) as usize {
        step(&mut w, &wins, &mut events);
        sprays = sprays.max(w.debris.iter().filter(|d| d.kind == DebrisKind::Spray).count());
        puffs = puffs.max(w.debris.iter().filter(|d| d.kind == DebrisKind::Puff).count());
        let s = &w.surfaces[fl];
        dip = dip.max(24.0 - s.hf.height_at(960.0));
    }
    assert!(sprays >= 3, "the clump should burst into spray, got {sprays}");
    assert!(puffs >= 5, "and a cloud of powder, got {puffs}");
    assert!(dip > 2.0, "a crater should open where it hit (dip {dip})");
    assert!(count(&events, |e| matches!(e, Event::Plop { .. })) >= 1, "landing plops");
    assert!(w.debris.iter().all(|d| d.kind != DebrisKind::Spray && d.kind != DebrisKind::Chunk), "everything thrown up has landed");
    let m1 = total_mass(&w);
    assert!((m1 - m0).abs() < m0 * 0.005, "mass {m0} -> {m1}");
}

#[test]
fn a_wet_clump_splats_and_sticks() {
    let mut w = calm_world(-0.5);
    let wins = [];
    w.sync_windows(&wins);
    let fl = index_of(&w, SurfaceKind::Floor);
    fill(&mut w, fl, 10.0, 0.3, -0.5);
    let c = chunk(960.0, 900.0, 300.0, 9.0, 0.45);
    let clump_mass = c.area * c.dens;
    w.debris.push(c);
    let m0 = total_mass(&w);
    let mut events = Vec::new();
    let mut bump: f32 = 0.0;
    for _ in 0..(1.5 / DT) as usize {
        step(&mut w, &wins, &mut events);
        bump = bump.max(w.surfaces[fl].hf.height_at(960.0) - 10.0);
    }
    assert!(bump > 7.0, "the clump should sit as a lump, bump {bump}");
    // Nearly all of it stays right where it hit.
    let s = &w.surfaces[fl];
    let base: f32 = 10.0 * 0.3 * 4.0;
    let near: f32 = (0..s.hf.len()).filter(|i| ((*i as f32 + 0.5) * 4.0 - 960.0).abs() < 32.0).map(|i| s.hf.h[i] * s.hf.d[i] * 4.0 - base).sum();
    assert!(near > clump_mass * 0.75, "stuck {near} of {clump_mass}");
    let plop = events.iter().find_map(|e| if let Event::Plop { amount, .. } = e { Some(*amount) } else { None });
    assert!(plop.unwrap_or(0.0) >= 0.4, "a wet clump plops loudly: {plop:?}");
    assert!((total_mass(&w) - m0).abs() < m0 * 0.005);
}

#[test]
fn heavy_settled_snow_breaks_off_as_a_sliding_slab() {
    let mut w = calm_world(-2.0);
    let wins = [window(500.0, 500.0)];
    w.sync_windows(&wins);
    let wi = w.surface_index(WIN).unwrap();
    fill(&mut w, wi, 45.0, 0.32, -2.0);
    let on_window = w.surfaces[wi].hf.mass();
    let m0 = total_mass(&w);
    let mut events = Vec::new();
    step(&mut w, &wins, &mut events);
    assert_eq!(count(&events, |e| matches!(e, Event::Avalanche { .. })), 1, "the overloaded slab lets go at once");
    // The slab is a train of blocks all sliding the same way (marked as
    // riding their ledge until they reach the edge).
    let riding = |d: &&Debris| d.kind == DebrisKind::Chunk && d.ignore_t > 1e8;
    let blocks: Vec<&Debris> = w.debris.iter().filter(riding).collect();
    assert!(blocks.len() >= 5, "slab blocks: {}", blocks.len());
    let dir = blocks[0].vel.x.signum();
    assert!(blocks.iter().all(|d| d.vel.x.signum() == dir && d.vel.x.abs() > 20.0));
    let released: f32 = blocks.iter().map(|d| d.area * d.dens).sum();
    assert!(released > on_window * 0.08, "a real slab, not a sluff: {released} of {on_window}");
    // The blocks ride the ledge for a moment, then pour off the edge.
    let edge = if dir > 0.0 { 1100.0 } else { 500.0 };
    for _ in 0..10 {
        step(&mut w, &wins, &mut events);
    }
    assert!(w.debris.iter().filter(riding).any(|d| d.pos.y < 500.0 && d.pos.x > 500.0 && d.pos.x < 1100.0), "still riding the ledge");
    run(&mut w, 4.0, &wins, &mut events);
    let floor = &w.surfaces[index_of(&w, SurfaceKind::Floor)];
    let below: f32 = (0..floor.hf.len()).filter(|i| ((*i as f32 + 0.5) * 4.0 - edge).abs() < 260.0).map(|i| floor.hf.h[i] * floor.hf.d[i] * 4.0).sum();
    assert!(below > released * 0.5, "the slab lands below its edge: {below} of {released}");
    // The other end, still overloaded, goes after the cool-down; every
    // gram is accounted for.
    assert!(count(&events, |e| matches!(e, Event::Avalanche { .. })) <= 3, "avalanche sounds are rate-limited");
    let m1 = total_mass(&w);
    assert!((m1 - m0).abs() < m0 * 0.01, "mass {m0} -> {m1}");
}

#[test]
fn powder_does_not_slab_but_a_jolt_releases_settled_snow() {
    // Deep, light powder only sluffs.
    let mut w = calm_world(-12.0);
    let wins = [window(500.0, 500.0)];
    w.sync_windows(&wins);
    let wi = w.surface_index(WIN).unwrap();
    fill(&mut w, wi, 45.0, 0.07, -12.0);
    let mut events = Vec::new();
    run(&mut w, 3.0, &wins, &mut events);
    assert_eq!(count(&events, |e| matches!(e, Event::Avalanche { .. })), 0, "powder has no slab to break");

    // A moderate settled pile holds...
    let mut w = calm_world(-2.0);
    w.sync_windows(&wins);
    let wi = w.surface_index(WIN).unwrap();
    fill(&mut w, wi, 18.0, 0.32, -2.0);
    let mut events = Vec::new();
    run(&mut w, 3.0, &wins, &mut events);
    assert_eq!(count(&events, |e| matches!(e, Event::Avalanche { .. })), 0, "a moderate pile is stable");
    // ... until the window is jerked sideways.
    let jerk = [window(560.0, 500.0)];
    step(&mut w, &jerk, &mut events);
    step(&mut w, &wins, &mut events);
    run(&mut w, 0.6, &wins, &mut events);
    assert!(count(&events, |e| matches!(e, Event::Avalanche { .. })) >= 1, "a jolt should release the slab");
}

#[test]
fn a_rolling_snowball_leaves_a_roll_mark() {
    let mut w = calm_world(-3.0);
    let wins = [taskbar()];
    w.sync_windows(&wins);
    let tb = w.surface_index(TASKBAR).unwrap();
    fill(&mut w, tb, 20.0, 0.25, -3.0);
    let id = w.spawn_snowball(v2(300.0, 1032.0 - 20.0 - 12.0), 12.0, v2(520.0, 0.0));
    let mut events = Vec::new();
    run(&mut w, 2.5, &wins, &mut events);
    let b = w.body(id).expect("ball");
    assert!(b.pos.x > 560.0, "the ball should roll a good way, x {}", b.pos.x);
    let s = &w.surfaces[tb];
    let path: Vec<usize> = ((330 / 4)..(540 / 4)).collect();
    let marked = path.iter().filter(|&&i| s.print_kind[i] == PRINT_ROLL && s.prints[i] > 0.3).count();
    assert!(marked * 10 >= path.len() * 8, "roll mark along the path: {marked} of {}", path.len());
    // Nowhere near the ball's path stays unmarked.
    assert!(s.prints[1500 / 4] == 0.0);
}

#[test]
fn a_plow_leaves_tyre_tracks() {
    let mut w = calm_world(-3.0);
    let wins = [taskbar()];
    w.sync_windows(&wins);
    let tb = w.surface_index(TASKBAR).unwrap();
    fill(&mut w, tb, 20.0, 0.25, -3.0);
    assert!(w.dispatch_vehicle(Some(VehicleKind::Plow)));
    let mut events = Vec::new();
    let mut t = 0.0;
    while !w.vehicles.is_empty() && t < 60.0 {
        step(&mut w, &wins, &mut events);
        t += DT;
    }
    assert!(w.vehicles.is_empty());
    let s = &w.surfaces[tb];
    let n = s.hf.len();
    let mid = n / 4..3 * n / 4;
    let tracked = mid.clone().filter(|&i| s.print_kind[i] == PRINT_TRACK && s.prints[i] > 0.3).count();
    assert!(tracked * 10 >= mid.len() * 9, "tracks over the cleared stretch: {tracked} of {}", mid.len());
}

#[test]
fn a_dragged_snowman_ploughs_a_groove() {
    let mut w = calm_world(-3.0);
    let wins = [taskbar()];
    w.sync_windows(&wins);
    let tb = w.surface_index(TASKBAR).unwrap();
    fill(&mut w, tb, 30.0, 0.25, -3.0);
    let id = w.spawn_snowman(v2(600.0, 1002.0), Default::default());
    let mut events = Vec::new();
    run(&mut w, 1.0, &wins, &mut events);
    let (pos, r) = {
        let b = w.body(id).unwrap();
        (b.pos, b.r)
    };
    w.interactive = true;
    w.set_cursor(Some(pos));
    assert!(w.begin_grab(pos), "grab the snowman");
    // Drag it along with its base 10 px above the taskbar, deep in the snow.
    let y = 1032.0 - 10.0 - r;
    for i in 0..90 {
        w.set_cursor(Some(v2(pos.x + i as f32 * 4.0, y)));
        step(&mut w, &wins, &mut events);
    }
    w.end_grab();
    assert!(w.body(id).and_then(|b| b.snowman()).is_some(), "the snowman survives the drag");
    let s = &w.surfaces[tb];
    let groove: Vec<usize> = ((660 / 4)..(900 / 4)).collect();
    let deep = groove.iter().filter(|&&i| s.hf.h[i] < 16.0).count();
    assert!(deep * 10 >= groove.len() * 8, "a groove down towards the base: {deep} of {}", groove.len());
    let marked = groove.iter().filter(|&&i| s.print_kind[i] == PRINT_ROLL && s.prints[i] > 0.2).count();
    assert!(marked * 10 >= groove.len() * 7, "pressed smooth: {marked} of {}", groove.len());
    // The snow was shoved, not deleted: a bank piles up ahead of the end.
    let ahead = ((pos.x + 360.0) / 4.0) as usize;
    let bank = s.hf.h[ahead..ahead + 12].iter().cloned().fold(0.0, f32::max);
    assert!(bank > 30.0, "a bow wave of snow ahead: {bank}");
}

#[test]
fn heat_gun_sizzles_and_freeze_spray_hisses_at_a_limited_rate() {
    let mut w = calm_world(-1.0);
    let wins = [taskbar()];
    w.sync_windows(&wins);
    let tb = w.surface_index(TASKBAR).unwrap();
    fill(&mut w, tb, 20.0, 0.25, -1.0);
    w.interactive = true;
    w.tools.tool = snowfall_core::tools::Tool::HeatGun;
    let p = v2(900.0, 1000.0);
    w.set_cursor(Some(p));
    assert!(w.tool_down(p));
    let mut events = Vec::new();
    run(&mut w, 3.0, &wins, &mut events);
    w.tool_up();
    let sizzles = count(&events, |e| matches!(e, Event::Sizzle { .. }));
    assert!((5..=22).contains(&sizzles), "sizzles while melting, rate-limited: {sizzles}");
    // Freeze the meltwater.
    w.tools.tool = snowfall_core::tools::Tool::FreezeSpray;
    let mut events = Vec::new();
    assert!(w.tool_down(p));
    run(&mut w, 2.0, &wins, &mut events);
    w.tool_up();
    let hisses: Vec<f32> = events.iter().filter_map(|e| if let Event::Hiss { amount, .. } = e { Some(*amount) } else { None }).collect();
    assert!((5..=13).contains(&hisses.len()), "hisses while spraying, rate-limited: {}", hisses.len());
    assert!(hisses.iter().any(|a| *a > 0.45), "louder while freezing water: {hisses:?}");
    // Nothing while idle.
    let mut events = Vec::new();
    run(&mut w, 1.0, &wins, &mut events);
    assert_eq!(count(&events, |e| matches!(e, Event::Sizzle { .. } | Event::Hiss { .. })), 0);
}

#[test]
fn drops_and_clumps_patter_instead_of_roaring() {
    let mut w = calm_world(3.0);
    let wins = [taskbar()];
    w.sync_windows(&wins);
    for i in 0..120 {
        w.spawn_drop(v2(100.0 + i as f32 * 14.0, 900.0), 3.0, 1.0, 0, 900.0);
    }
    let mut events = Vec::new();
    run(&mut w, 1.5, &wins, &mut events);
    let drips = count(&events, |e| matches!(e, Event::Drip { .. }));
    assert!((1..=4).contains(&drips), "120 drops landing together: {drips} drip sounds");
    // Drops trickling in one by one each get their drip.
    let mut events = Vec::new();
    for i in 0..10 {
        w.spawn_drop(v2(300.0 + i as f32 * 50.0, 980.0), 3.0, 1.0, 0, 980.0);
        run(&mut w, 0.25, &wins, &mut events);
    }
    assert!(count(&events, |e| matches!(e, Event::Drip { .. })) >= 9);
    // Sixty clumps at once: a few plops, not sixty.
    let mut w = calm_world(-6.0);
    w.sync_windows(&wins);
    for i in 0..60 {
        w.debris.push(chunk(100.0 + i as f32 * 28.0, 800.0, 200.0, 6.0, 0.2));
    }
    let mut events = Vec::new();
    run(&mut w, 1.5, &wins, &mut events);
    let plops = count(&events, |e| matches!(e, Event::Plop { .. }));
    assert!((1..=8).contains(&plops), "plops: {plops}");
}

#[test]
fn flakes_landing_in_deep_powder_kick_up_puffs() {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Custom;
    cfg.custom_weather = WeatherParams { intensity: 2.0, wind_speed: 0.0, gustiness: 0.0, temperature: -14.0, ..Default::default() };
    cfg.vehicles.auto_clean = false;
    let mut w = World::new(cfg, 5);
    w.set_monitors(&[monitor()]);
    w.sync_windows(&[]);
    let fl = index_of(&w, SurfaceKind::Floor);
    fill(&mut w, fl, 30.0, 0.07, -14.0);
    let mut puffs = 0;
    let mut events = Vec::new();
    for _ in 0..(20.0 / DT) as usize {
        step(&mut w, &[], &mut events);
        puffs += w.debris.iter().filter(|d| d.kind == DebrisKind::Puff && d.seed == 5 && d.life > d.max_life - DT * 1.5).count();
    }
    assert!(puffs > 10, "tiny powder puffs where flakes land: {puffs}");
}

#[test]
fn snow_collects_on_the_dock() {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Heavy;
    cfg.vehicles.auto_clean = false;
    let mut w = World::new(cfg, 9);
    w.set_monitors(&[monitor()]);
    let dock = WindowInfo { id: 77, rect: Rect::new(660.0, 960.0, 600.0, 64.0), kind: SurfaceKind::Dock, dormant: false };
    let wins = [dock, taskbar()];
    let mut events = Vec::new();
    run(&mut w, 90.0, &wins, &mut events);
    let s = w.surface(77).unwrap();
    assert!(s.hf.mean_height() > 12.0, "the dock should wear a visible snow cap: mean {}", s.hf.mean_height());
    let n = s.hf.len();
    assert!(s.hf.h[2] > 3.0 && s.hf.h[n - 3] > 3.0, "snow reaches the rounded ends: {} {}", s.hf.h[2], s.hf.h[n - 3]);
}

#[test]
fn heavy_snow_builds_slabs_that_let_go_on_their_own() {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Heavy;
    cfg.vehicles.auto_clean = false;
    let mut w = World::new(cfg, 21);
    w.set_monitors(&[monitor()]);
    let wins = [window(500.0, 400.0), taskbar()];
    let mut events = Vec::new();
    let mut first = None;
    for k in 0..(300.0 / DT) as usize {
        step(&mut w, &wins, &mut events);
        if first.is_none() && count(&events, |e| matches!(e, Event::Avalanche { .. })) > 0 {
            first = Some(k as f32 * DT);
        }
    }
    let n = count(&events, |e| matches!(e, Event::Avalanche { .. }));
    eprintln!("first slab after {first:?} s, {n} in 5 min");
    assert!(first.is_some(), "a heavily loaded ledge should shed a slab within five minutes");
    assert!(n < 60, "but not constantly: {n}");
}
