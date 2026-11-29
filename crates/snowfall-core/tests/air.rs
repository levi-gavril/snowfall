//! Deep snow on the ground, road salt and the snow-clearing planes.

use snowfall_core::aircraft::{FxKind, MAX_FX, MAX_PAYLOADS, MAX_PLANES, START_LEVEL, STOP_LEVEL};
use snowfall_core::config::Config;
use snowfall_core::math::Rect;
use snowfall_core::particles::DebrisKind;
use snowfall_core::salt::MAX_GRAINS;
use snowfall_core::surfaces::{MonitorInfo, SurfaceKind, WindowInfo};
use snowfall_core::vehicles::VehicleKind;
use snowfall_core::weather::{WeatherParams, WeatherPreset};
use snowfall_core::world::{Event, World};

const DT: f32 = 1.0 / 60.0;
const H: f32 = 1080.0;

fn monitor() -> MonitorInfo {
    MonitorInfo { id: 1, rect: Rect::new(0.0, 0.0, 1920.0, H), work: Rect::new(0.0, 0.0, 1920.0, H - 48.0), scale: 1.0 }
}

fn taskbar() -> WindowInfo {
    WindowInfo { id: 7, rect: Rect::new(0.0, H - 48.0, 1920.0, 48.0), kind: SurfaceKind::Taskbar, dormant: false }
}

fn window() -> WindowInfo {
    WindowInfo { id: 42, rect: Rect::new(600.0, 300.0, 700.0, 400.0), kind: SurfaceKind::Window, dormant: false }
}

fn weather(params: WeatherParams) -> Config {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Custom;
    cfg.custom_weather = params;
    cfg.vehicles.auto_clean = false;
    cfg
}

/// No snowfall, no wind, no melting: only what a test does changes the snow.
fn calm(temperature: f32) -> Config {
    let mut cfg = weather(WeatherParams { wind_speed: 0.0, gustiness: 0.0, turbulence: 0.0, melt_rate: 0.0, temperature, ..Default::default() });
    cfg.snowing = false;
    cfg
}

fn world(cfg: Config, wins: &[WindowInfo]) -> World {
    let mut w = World::new(cfg, 11);
    w.set_monitors(&[monitor()]);
    w.sync_windows(wins);
    w.step(DT);
    w
}

fn run(w: &mut World, seconds: f32, wins: &[WindowInfo], events: &mut Vec<Event>) {
    for _ in 0..(seconds / DT) as usize {
        w.sync_windows(wins);
        w.step(DT);
        events.extend(w.drain_events());
    }
}

fn index_of(w: &World, kind: SurfaceKind) -> usize {
    w.surfaces.iter().position(|s| s.kind == kind).unwrap()
}

fn fill(w: &mut World, si: usize, h: f32, d: f32, temp: f32) {
    let s = &mut w.surfaces[si];
    s.ensure_thermal(temp);
    s.hf.h.iter_mut().for_each(|v| *v = h);
    s.hf.d.iter_mut().for_each(|v| *v = d);
    s.temp.iter_mut().for_each(|v| *v = temp);
}

/// Water-equivalent mass of all snow, ice and water on the surfaces plus
/// the snow carried by debris.
fn water_equivalent(w: &World) -> f32 {
    let on: f32 = w.surfaces.iter().map(|s| s.hf.mass() + (s.ice.h.iter().sum::<f32>() * 0.917 + s.water.h.iter().sum::<f32>()) * 4.0).sum();
    let fresh = w.surfaces.first().map(|s| s.hf.fresh).unwrap_or(0.3);
    let flying: f32 = w.debris.iter().filter(|d| matches!(d.kind, DebrisKind::Chunk | DebrisKind::Spray)).map(|d| d.area * if d.dens > 0.0 { d.dens } else { fresh }).sum();
    on + flying
}

fn finite(w: &World) -> bool {
    let surf = w.surfaces.iter().all(|s| {
        s.hf.h.iter().chain(s.hf.d.iter()).chain(s.water.h.iter()).chain(s.ice.h.iter()).chain(s.temp.iter()).all(|v| v.is_finite())
            && s.hf.h.iter().all(|v| *v >= 0.0)
            && s.water.h.iter().all(|v| *v >= 0.0)
    });
    let debris = w.debris.iter().all(|d| d.pos.x.is_finite() && d.pos.y.is_finite() && d.area.is_finite());
    let air = w.air.planes.iter().all(|p| p.pos.x.is_finite() && p.pos.y.is_finite() && p.pitch.is_finite())
        && w.air.payloads.iter().all(|p| p.pos.x.is_finite() && p.pos.y.is_finite() && p.rot.is_finite())
        && w.air.fx.iter().all(|f| f.pos.x.is_finite() && f.pos.y.is_finite() && f.r.is_finite());
    let salt = w.salt.grains.iter().all(|g| g.pos.x.is_finite() && g.pos.y.is_finite()) && w.salt.fields.iter().all(|f| f.salt.iter().all(|v| v.is_finite() && *v >= 0.0));
    surf && debris && air && salt
}

// ---------------------------------------------------------------------------
// Deep snow
// ---------------------------------------------------------------------------

#[test]
fn deep_snow_lets_the_ground_hold_half_the_screen() {
    let wins = [taskbar(), window()];
    let w = world(Config::default(), &wins);
    let tb = &w.surfaces[index_of(&w, SurfaceKind::Taskbar)];
    let fl = &w.surfaces[index_of(&w, SurfaceKind::Floor)];
    let win = &w.surfaces[index_of(&w, SurfaceKind::Window)];
    // Up to half the screen, measured from the bottom of the monitor.
    assert!((tb.max_depth - (H * 0.5 - 48.0)).abs() < 0.5, "taskbar cap {}", tb.max_depth);
    assert!((fl.max_depth - H * 0.5).abs() < 0.5, "floor cap {}", fl.max_depth);
    let normal = w.weather.current.max_depth;
    assert!(win.max_depth <= normal + 0.5, "windows keep their cap: {}", win.max_depth);

    let mut cfg = Config::default();
    cfg.physics.deep_snow = false;
    let w = world(cfg, &wins);
    let tb = &w.surfaces[index_of(&w, SurfaceKind::Taskbar)];
    assert!((tb.max_depth - normal).abs() < 0.5, "without deep snow the old cap stays: {}", tb.max_depth);
}

/// Heavy snowfall for a while: with deep snow the ground grows well past the
/// old cap (never past half the screen), without it it stops at the cap.
#[test]
fn deep_snow_piles_past_the_old_cap_only_when_on() {
    let wins = [taskbar()];
    let params = WeatherParams { intensity: 4.0, accumulation: 5.0, wind_speed: 0.0, gustiness: 0.0, max_depth: 40.0, melt_rate: 0.0, temperature: -6.0, ..Default::default() };
    let mut events = Vec::new();
    let mut tops = [0.0f32; 2];
    for (k, deep) in [true, false].into_iter().enumerate() {
        let mut cfg = weather(params);
        cfg.physics.deep_snow = deep;
        cfg.vehicles.planes = false;
        let mut w = world(cfg, &wins);
        let si = index_of(&w, SurfaceKind::Taskbar);
        // Start at the old cap, then let it snow.
        fill(&mut w, si, 40.0, 0.3, -6.0);
        run(&mut w, 40.0, &wins, &mut events);
        let s = &w.surfaces[index_of(&w, SurfaceKind::Taskbar)];
        tops[k] = s.hf.mean_height();
        assert!(s.hf.max_height() <= H * 0.5 - 48.0 + 1.0, "never past half the screen: {}", s.hf.max_height());
        assert!(finite(&w));
    }
    assert!(tops[0] > 40.0 * 1.4, "deep snow should keep piling up: {}", tops[0]);
    assert!(tops[1] <= 40.0 * 1.15, "the old cap holds without deep snow: {}", tops[1]);
}

fn halves(w: &World, si: usize) -> (f32, f32) {
    let s = &w.surfaces[si];
    let n = s.hf.len();
    (s.hf.h[..n / 2].iter().sum::<f32>(), s.hf.h[n / 2..].iter().sum::<f32>())
}

/// A steady gale over deep ground snow: drifts form locally, but the snow
/// does not all end up on the downwind side.
#[test]
fn deep_ground_snow_stays_level_in_a_steady_wind() {
    let wins = [taskbar()];
    let params = WeatherParams { wind_speed: 1.0, wind_dir: 1.0, gustiness: 0.0, turbulence: 0.0, melt_rate: 0.0, temperature: -12.0, ..Default::default() };
    let mut ratios = [0.0f32; 2];
    let mut events = Vec::new();
    for (k, deep) in [true, false].into_iter().enumerate() {
        let mut cfg = weather(params);
        cfg.snowing = false;
        cfg.physics.deep_snow = deep;
        cfg.vehicles.planes = false;
        let mut w = world(cfg, &wins);
        let si = index_of(&w, SurfaceKind::Taskbar);
        fill(&mut w, si, 60.0, 0.08, -12.0);
        let before = w.surfaces[si].hf.mass();
        run(&mut w, 120.0, &wins, &mut events);
        let si = index_of(&w, SurfaceKind::Taskbar);
        let (l, r) = halves(&w, si);
        ratios[k] = r / l.max(1.0);
        let s = &w.surfaces[si];
        let (lo, hi) = s.hf.h.iter().fold((f32::MAX, 0.0f32), |(a, b), h| (a.min(*h), b.max(*h)));
        let n = s.hf.len();
        println!("deep snow {deep}: halves {l:.0} / {r:.0}, heights {lo:.1}..{hi:.1}, profile {:?}", (0..16).map(|k| s.hf.h[k * n / 16] as i32).collect::<Vec<_>>());
        if deep {
            assert!(hi - lo > 2.0, "the wind should still shape drifts: {lo}..{hi}");
            assert!(s.hf.mass() > before * 0.9, "snow stays on the ground: {before} -> {}", s.hf.mass());
        }
    }
    assert!(ratios[0] < 1.25 && ratios[0] > 0.8, "deep snow stays balanced: right/left {}", ratios[0]);
    assert!(ratios[1] > ratios[0], "without the balance the downwind side gains more ({} vs {})", ratios[1], ratios[0]);
}

/// A long blizzard builds deep snow evenly across the whole width.
#[test]
fn a_blizzard_builds_deep_snow_evenly() {
    let wins = [taskbar()];
    let mut out = [(0.0f32, 0.0f32); 2];
    let mut events = Vec::new();
    for (k, deep) in [true, false].into_iter().enumerate() {
        let mut cfg = Config::default();
        cfg.weather = WeatherPreset::Blizzard;
        cfg.vehicles.auto_clean = false;
        cfg.vehicles.planes = false;
        cfg.physics.deep_snow = deep;
        let mut w = world(cfg, &wins);
        run(&mut w, 150.0, &wins, &mut events);
        let si = index_of(&w, SurfaceKind::Taskbar);
        let (l, r) = halves(&w, si);
        let s = &w.surfaces[si];
        let n = s.hf.len();
        println!("blizzard deep {deep}: left {l:.0} right {r:.0} profile {:?}", (0..16).map(|k| s.hf.h[k * n / 16] as i32).collect::<Vec<_>>());
        out[k] = (l, r);
        assert!(finite(&w));
    }
    let ratio = out[0].1 / out[0].0.max(1.0);
    assert!(ratio > 0.8 && ratio < 1.25, "deep snow builds up evenly: right/left {ratio}");
}

// ---------------------------------------------------------------------------
// Salt
// ---------------------------------------------------------------------------

#[test]
fn salt_melts_the_snow_where_it_lands() {
    let wins = [taskbar()];
    let mut w = world(calm(-4.0), &wins);
    let si = index_of(&w, SurfaceKind::Taskbar);
    fill(&mut w, si, 30.0, 0.3, -4.0);
    let mass0 = water_equivalent(&w);
    // A handful of grains thrown at x = 600.
    w.scatter_salt(snowfall_core::math::v2(600.0, 900.0), snowfall_core::math::v2(0.0, 50.0), snowfall_core::math::v2(30.0, 10.0), 60, 20.0, 1.0);
    let mut events = Vec::new();
    run(&mut w, 1.5, &wins, &mut events);
    assert!(w.salt.grains.is_empty(), "the grains have landed");
    assert!(w.salt.field(7).is_some(), "salt lies on the taskbar snow");
    run(&mut w, 4.5, &wins, &mut events);
    let s = &w.surfaces[index_of(&w, SurfaceKind::Taskbar)];
    let at = |x: f32| s.hf.height_at(x);
    let melted = 30.0 - at(600.0);
    assert!(melted > 5.0 && melted < 30.0, "the salted patch melts within seconds: {}", at(600.0));
    assert!((at(1500.0) - 30.0).abs() < 0.5, "unsalted snow stays: {}", at(1500.0));
    let c = (600.0 / 4.0) as usize;
    assert!(s.water.h[c] > 1.0, "into slush and water: {}", s.water.h[c]);
    assert!(s.snow_state(c).saturation > 0.2, "slushy: {:?}", s.snow_state(c));
    // Dissolving draws heat: the salted snow is colder than the air.
    assert!(s.temp[c] < -4.0, "salted snow cools: {}", s.temp[c]);
    let mass1 = water_equivalent(&w);
    assert!((mass1 - mass0).abs() < mass0 * 0.01, "melting conserves mass: {mass0} -> {mass1}");
    assert!(finite(&w));
}

#[test]
fn salt_cannot_melt_snow_below_the_eutectic_point() {
    let wins = [taskbar()];
    let mut w = world(calm(-25.0), &wins);
    let si = index_of(&w, SurfaceKind::Taskbar);
    fill(&mut w, si, 30.0, 0.3, -25.0);
    w.salt_surface(si, 600.0, 300.0, 40.0);
    let mut events = Vec::new();
    run(&mut w, 5.0, &wins, &mut events);
    let s = &w.surfaces[index_of(&w, SurfaceKind::Taskbar)];
    assert!((s.hf.height_at(600.0) - 30.0).abs() < 0.2, "too cold for salt: {}", s.hf.height_at(600.0));
}

#[test]
fn about_half_of_the_ground_trucks_spread_salt() {
    let wins = [taskbar()];
    let mut w = world(calm(-4.0), &wins);
    let mut salters = 0;
    for _ in 0..200 {
        w.dispatch_vehicle(Some(VehicleKind::Truck));
        let v = w.vehicles.pop().unwrap();
        salters += usize::from(w.is_salter(&v));
    }
    assert!((70..=130).contains(&salters), "{salters} of 200 trucks salt");
    let mut cfg = calm(-4.0);
    cfg.vehicles.salt = false;
    w.set_config(cfg);
    w.dispatch_vehicle(Some(VehicleKind::Truck));
    let v = w.vehicles.pop().unwrap();
    assert!(!w.is_salter(&v), "no salt trucks with the setting off");
}

#[test]
fn a_salting_truck_leaves_a_salted_trail() {
    let wins = [taskbar()];
    let mut w = world(calm(-4.0), &wins);
    let si = index_of(&w, SurfaceKind::Taskbar);
    fill(&mut w, si, 20.0, 0.3, -4.0);
    loop {
        w.dispatch_vehicle(Some(VehicleKind::Truck));
        let v = w.vehicles.last().unwrap().clone();
        if w.is_salter(&v) {
            break;
        }
        w.vehicles.pop();
    }
    let mut events = Vec::new();
    let mut flying = 0;
    for _ in 0..(8.0 / DT) as usize {
        w.sync_windows(&wins);
        w.step(DT);
        flying = flying.max(w.salt.grains.len());
        events.extend(w.drain_events());
    }
    assert!(flying > 5, "grains fly behind the truck");
    let f = w.salt.field(7).expect("salt on the taskbar");
    let salted = f.salt.iter().filter(|s| **s > 0.01).count();
    assert!(salted > 50, "a long salted trail: {salted} columns");
    assert!(finite(&w));
}

// ---------------------------------------------------------------------------
// Planes
// ---------------------------------------------------------------------------

fn deep_world(level: f32, planes: bool) -> (World, [WindowInfo; 1]) {
    let wins = [taskbar()];
    let mut cfg = calm(-4.0);
    cfg.vehicles.planes = planes;
    let mut w = world(cfg, &wins);
    let si = index_of(&w, SurfaceKind::Taskbar);
    fill(&mut w, si, level * H - 48.0, 0.35, -4.0);
    (w, wins)
}

#[test]
fn planes_come_when_the_snow_reaches_half_the_screen() {
    let (mut w, wins) = deep_world(0.48, true);
    assert!(w.ground_level(&monitor()) > START_LEVEL);
    let mut events = Vec::new();
    let mut seen = false;
    for _ in 0..(6.0 / DT) as usize {
        w.sync_windows(&wins);
        w.step(DT);
        events.extend(w.drain_events());
        seen |= w.air.planes.iter().any(|p| p.delay <= 0.0 && p.pos.y < H * 0.2);
    }
    assert!(seen, "a plane flies across the top of the monitor");
    assert!(events.iter().any(|e| matches!(e, Event::Plane { .. })));
    assert!(w.air.sorties >= 1);
}

#[test]
fn no_planes_below_half_or_with_the_setting_off() {
    let mut events = Vec::new();
    let (mut w, wins) = deep_world(0.4, true);
    run(&mut w, 20.0, &wins, &mut events);
    assert_eq!(w.air.sorties, 0, "snow at 40 % does not call the planes");
    let (mut w, wins) = deep_world(0.49, false);
    run(&mut w, 20.0, &wins, &mut events);
    assert!(w.air.planes.is_empty() && w.air.payloads.is_empty() && w.air.sorties == 0);
    assert!(!events.iter().any(|e| matches!(e, Event::Plane { .. } | Event::Blast { .. } | Event::Flame { .. })));
    // Turned off mid-raid: everything leaves at once.
    let (mut w, wins) = deep_world(0.49, true);
    run(&mut w, 4.0, &wins, &mut events);
    assert!(!w.air.planes.is_empty());
    let mut cfg = w.cfg.clone();
    cfg.vehicles.planes = false;
    w.set_config(cfg);
    run(&mut w, 0.1, &wins, &mut events);
    assert!(w.air.planes.is_empty() && w.air.payloads.is_empty() && w.air.fx.is_empty());
}

#[test]
fn a_blast_conserves_snow() {
    let (mut w, _) = deep_world(0.45, true);
    let si = index_of(&w, SurfaceKind::Taskbar);
    let before = water_equivalent(&w);
    let moved = w.blast(si, 900.0, 1.0);
    assert!(moved > 5_000.0, "a real crater: {moved}");
    let after = water_equivalent(&w);
    assert!((after - before).abs() < before * 0.002, "blast mass: {before} -> {after}");
    let s = &w.surfaces[si];
    assert!(s.hf.height_at(900.0) < s.hf.height_at(1300.0) - 50.0, "a crater opened");
    assert!(w.debris.iter().any(|d| d.kind == DebrisKind::Chunk), "chunks fly");
    assert!(w.debris.iter().any(|d| d.into_depth), "some snow flies off into the distance");
    assert!(w.drain_events().iter().any(|e| matches!(e, Event::Blast { .. })));
}

#[test]
fn a_flame_drop_melts_snow_into_water_and_steam() {
    let (mut w, wins) = deep_world(0.45, true);
    let si = index_of(&w, SurfaceKind::Taskbar);
    let h0 = w.surfaces[si].hf.height_at(500.0);
    let snow0 = w.surfaces[si].hf.mass();
    w.ignite(si, 500.0, 1.0);
    assert!(w.air.fx.iter().any(|f| f.kind == FxKind::Fire));
    let mut events = Vec::new();
    let mut steam = 0;
    for _ in 0..(3.0 / DT) as usize {
        w.sync_windows(&wins);
        w.step(DT);
        steam = steam.max(w.debris.iter().filter(|d| d.kind == DebrisKind::Puff).count());
        events.extend(w.drain_events());
    }
    let s = &w.surfaces[index_of(&w, SurfaceKind::Taskbar)];
    assert!(s.hf.height_at(500.0) < h0 - 30.0, "a pit melts: {} -> {}", h0, s.hf.height_at(500.0));
    assert!(s.hf.mass() < snow0 - 500.0, "snow became water");
    assert!(s.water.h.iter().sum::<f32>() > 50.0, "meltwater");
    assert!(steam > 0, "steam rises");
    assert!(events.iter().any(|e| matches!(e, Event::Flame { .. })));
    assert!(finite(&w));
}

/// A whole raid: sorties repeat until the snow is down to about a third,
/// everything stays finite and within its caps, and it stays cheap.
#[test]
fn a_raid_clears_the_snow_cheaply() {
    let (mut w, wins) = deep_world(0.49, true);
    let mut events = Vec::new();
    let mut worst = std::time::Duration::ZERO;
    let mut total = std::time::Duration::ZERO;
    let mut frames = 0u32;
    let mut cleared_at = None;
    for k in 0..(150.0 / DT) as usize {
        w.sync_windows(&wins);
        let t0 = std::time::Instant::now();
        w.step(DT);
        let el = t0.elapsed();
        total += el;
        worst = worst.max(el);
        frames += 1;
        events.extend(w.drain_events());
        assert!(w.air.planes.len() <= MAX_PLANES && w.air.payloads.len() <= MAX_PAYLOADS && w.air.fx.len() <= MAX_FX && w.salt.grains.len() <= MAX_GRAINS);
        assert!(w.debris.len() < 2800, "debris {}", w.debris.len());
        if k % 60 == 0 {
            assert!(finite(&w), "finite at {k}");
            if k % 600 == 0 {
                let s = &w.surfaces[index_of(&w, SurfaceKind::Taskbar)];
                let salt: f32 = w.salt.fields.iter().map(|f| f.total).sum();
                let dens = s.hf.mass() / s.hf.volume().max(1.0);
                println!("t {:>3}s level {:.3} sorties {} salt {salt:.0} water {:.0} density {dens:.3}", k / 60, w.ground_level(&monitor()), w.air.sorties, s.water.h.iter().sum::<f32>());
            }
            if cleared_at.is_none() && w.ground_level(&monitor()) <= STOP_LEVEL {
                cleared_at = Some(k as f32 * DT);
            }
        }
    }
    let level = w.ground_level(&monitor());
    let avg = total / frames;
    println!("raid: {} sorties, level {level:.3}, cleared at {cleared_at:?} s, avg step {avg:?}, worst {worst:?}", w.air.sorties);
    assert!(cleared_at.is_some(), "the planes bring the snow down to a third (level {level})");
    assert!(w.air.sorties >= 2, "sorties repeat: {}", w.air.sorties);
    assert!(events.iter().any(|e| matches!(e, Event::Blast { .. })));
    // They stop once the snow is down and stay away.
    let sorties = w.air.sorties;
    run(&mut w, 30.0, &wins, &mut events);
    assert_eq!(w.air.sorties, sorties, "no more sorties once the snow is down");
    assert!(avg.as_secs_f32() < 0.004, "a raid stays cheap: {avg:?} per step");
}

/// Planes over a heavy snowfall cost little on top of the snowfall itself.
#[test]
fn planes_add_little_to_the_frame_time() {
    let wins = [taskbar(), window()];
    let mut times = [0.0f64; 2];
    let mut peak = (0usize, 0usize, 0usize);
    for (k, planes) in [false, true].into_iter().enumerate() {
        let mut cfg = Config::default();
        cfg.weather = WeatherPreset::Heavy;
        cfg.vehicles.auto_clean = false;
        cfg.vehicles.planes = planes;
        let mut w = world(cfg, &wins);
        let si = index_of(&w, SurfaceKind::Taskbar);
        fill(&mut w, si, 0.49 * H - 48.0, 0.35, -2.0);
        let mut events = Vec::new();
        run(&mut w, 3.0, &wins, &mut events);
        let t0 = std::time::Instant::now();
        let frames = (25.0 / DT) as usize;
        for _ in 0..frames {
            w.sync_windows(&wins);
            w.step(DT);
            w.drain_events();
            if planes {
                peak = (peak.0.max(w.air.fx.len()), peak.1.max(w.salt.grains.len()), peak.2.max(w.debris.len()));
            }
        }
        times[k] = t0.elapsed().as_secs_f64() / frames as f64;
        if planes {
            assert!(w.air.sorties >= 1, "the raid happened");
        }
    }
    println!("heavy snowfall: {:.3} ms/step without planes, {:.3} ms/step with a raid (peak fx {}, grains {}, debris {})", times[0] * 1e3, times[1] * 1e3, peak.0, peak.1, peak.2);
    assert!(times[1] < times[0] * 1.6 + 0.0005, "a raid stays cheap: {:.3} vs {:.3} ms", times[1] * 1e3, times[0] * 1e3);
}

#[test]
fn a_taskbar_at_the_side_never_counts_as_deep_snow() {
    let side = WindowInfo { id: 8, rect: Rect::new(0.0, 0.0, 48.0, H), kind: SurfaceKind::Taskbar, dormant: false };
    let wins = [side];
    let mut w = world(calm(-4.0), &wins);
    let si = w.surfaces.iter().position(|s| s.id == 8).unwrap();
    assert!(w.surfaces[si].max_depth < 200.0, "no deep snow at the top of the screen: {}", w.surfaces[si].max_depth);
    fill(&mut w, si, 20.0, 0.3, -4.0);
    let mut events = Vec::new();
    run(&mut w, 8.0, &wins, &mut events);
    assert!(w.ground_level(&monitor()) < 0.1);
    assert_eq!(w.air.sorties, 0);
}
