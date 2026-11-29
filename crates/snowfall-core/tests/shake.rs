//! Shaking a snowy window: shake energy builds up from repeated reversals
//! and the snow lets go in escalating bursts.

use std::collections::HashSet;

use snowfall_core::config::Config;
use snowfall_core::math::Rect;
use snowfall_core::particles::DebrisKind;
use snowfall_core::surfaces::{MonitorInfo, SurfaceKind, WindowInfo};
use snowfall_core::weather::{WeatherParams, WeatherPreset};
use snowfall_core::world::{Event, World};

const WIN: u64 = 42;
const X0: f32 = 660.0;
const Y0: f32 = 400.0;

fn monitor() -> MonitorInfo {
    MonitorInfo { id: 1, rect: Rect::new(0.0, 0.0, 1920.0, 1080.0), work: Rect::new(0.0, 0.0, 1920.0, 1032.0), scale: 1.0 }
}

fn window(x: f32) -> WindowInfo {
    WindowInfo { id: WIN, rect: Rect::new(x.round(), Y0, 600.0, 300.0), kind: SurfaceKind::Window, dormant: false }
}

/// No snowfall, no wind, a fixed air temperature: only the shaking moves
/// snow around.
fn calm_world(temperature: f32) -> World {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Custom;
    cfg.custom_weather = WeatherParams { wind_speed: 0.0, gustiness: 0.0, turbulence: 0.0, melt_rate: 0.0, temperature, ..Default::default() };
    cfg.vehicles.auto_clean = false;
    cfg.snowing = false;
    let mut w = World::new(cfg, 11);
    w.set_monitors(&[monitor()]);
    w.sync_windows(&[window(X0)]);
    w
}

fn win(w: &World) -> usize {
    w.surface_index(WIN).unwrap()
}

/// Cover the window with a uniform layer of snow.
fn fill(w: &mut World, h: f32, d: f32, temp: f32) {
    let wi = win(w);
    let s = &mut w.surfaces[wi];
    s.ensure_thermal(temp);
    s.hf.h.iter_mut().for_each(|v| *v = h);
    s.hf.d.iter_mut().for_each(|v| *v = d);
    s.temp.iter_mut().for_each(|v| *v = temp);
}

fn snow_on_window(w: &World) -> f32 {
    w.surfaces[win(w)].hf.volume()
}

/// All snow in the world as water-equivalent mass: on surfaces and in flight.
fn snow_mass(w: &World) -> f32 {
    let on: f32 = w.surfaces.iter().map(|s| s.hf.mass()).sum();
    let flying: f32 = w.debris.iter().filter(|d| matches!(d.kind, DebrisKind::Chunk | DebrisKind::Spray)).map(|d| d.area * d.dens).sum();
    on + flying
}

/// All liquid water: on surfaces and in flight.
fn water(w: &World) -> f32 {
    let on: f32 = w.surfaces.iter().map(|s| s.water.h.iter().sum::<f32>() * 4.0).sum();
    let flying: f32 = w.debris.iter().filter(|d| d.kind == DebrisKind::Drop).map(|d| d.area).sum();
    on + flying
}

/// A piece of debris the census saw leaving the window.
#[derive(Clone, Copy, Debug)]
struct Seen {
    kind: DebrisKind,
    r: f32,
    area: f32,
}

/// What happened during a run.
#[derive(Default)]
struct Log {
    events: Vec<Event>,
    /// Snow volume knocked off the window at each reversal of the shake.
    bursts: Vec<f32>,
    /// Debris that left the window (first sighting).
    seen: Vec<Seen>,
    ids: HashSet<u32>,
    mass_err: f32,
}

impl Log {
    fn count(&self, f: impl Fn(&Event) -> bool) -> usize {
        self.events.iter().filter(|e| f(e)).count()
    }
    fn whooshes(&self) -> Vec<f32> {
        self.events.iter().filter_map(|e| if let Event::Whoosh { amount } = e { Some(*amount) } else { None }).collect()
    }
    fn seen(&self, kind: DebrisKind) -> Vec<Seen> {
        self.seen.iter().copied().filter(|s| s.kind == kind).collect()
    }
}

/// Move the window along `path` (x at time t), syncing and stepping at
/// `hz`, for `seconds`.
fn drive(w: &mut World, log: &mut Log, hz: f32, seconds: f32, path: impl Fn(f32) -> f32) {
    let dt = 1.0 / hz;
    let m0 = snow_mass(w);
    let mut prev_x = path(0.0).round();
    let mut prev_dx = 0.0f32;
    for k in 1..=(seconds * hz) as usize {
        let x = path(k as f32 * dt).round();
        let dx = x - prev_x;
        let before = snow_on_window(w);
        w.sync_windows(&[window(x)]);
        if dx != 0.0 && prev_dx != 0.0 && dx.signum() != prev_dx.signum() {
            log.bursts.push(before - snow_on_window(w));
        }
        if dx != 0.0 {
            prev_dx = dx;
        }
        prev_x = x;
        // Snow from the window carries its id; drops and ice shards come
        // from nowhere else in these tests.
        for d in w.debris.iter() {
            let ours = d.src == WIN || (d.src == 0 && matches!(d.kind, DebrisKind::Ice | DebrisKind::Drop));
            if ours && log.ids.insert(d.seed) {
                log.seen.push(Seen { kind: d.kind, r: d.r, area: d.area });
            }
        }
        w.step(dt);
        log.events.extend(w.drain_events());
        log.mass_err = log.mass_err.max((snow_mass(w) - m0).abs() / m0.max(1e-3));
    }
}

/// A hard shake: 5 Hz, 100 px either way.
fn hard(t: f32) -> f32 {
    X0 + 100.0 * (std::f32::consts::TAU * 5.0 * t).sin()
}

fn still(_: f32) -> f32 {
    X0
}

#[test]
fn sustained_shaking_releases_settled_snow_in_growing_bursts_of_big_slabs() {
    let mut w = calm_world(-4.0);
    fill(&mut w, 18.0, 0.3, -4.0);
    let mut log = Log::default();
    drive(&mut w, &mut log, 60.0, 0.5, still);
    let start = snow_on_window(&w);
    let m0 = snow_mass(&w);
    drive(&mut w, &mut log, 60.0, 3.0, hard);
    let b = &log.bursts;
    eprintln!("bursts: {:?}", b.iter().map(|v| v.round()).collect::<Vec<_>>());
    eprintln!("start {start} left {} whoosh {:?}", snow_on_window(&w), log.whooshes());
    assert!(b.len() >= 25, "reversals: {}", b.len());
    // Escalation: the first reversals only knock off the cornices, the
    // pile comes apart as the shaking goes on.
    let first: f32 = b[..2].iter().sum();
    let later: f32 = b[3..7].iter().sum::<f32>() / 2.0;
    assert!(later > first * 1.5, "bursts should grow: first {first}, later {later}");
    // A hard shake clears the window almost completely.
    let left = snow_on_window(&w);
    assert!(left < start * 0.08, "hardly anything should be left: {start} -> {left}");
    assert!(w.surfaces[win(&w)].shake > 2.5, "shake energy {}", w.surfaces[win(&w)].shake);

    // Settled snow comes off in big coherent blocks, not as a spray.
    let chunks = log.seen(DebrisKind::Chunk);
    let chunk_area: f32 = chunks.iter().map(|c| c.area).sum();
    let big_area: f32 = chunks.iter().filter(|c| c.r >= 8.0).map(|c| c.area).sum();
    let spray_area: f32 = log.seen(DebrisKind::Spray).iter().map(|c| c.area).sum();
    eprintln!("chunks {} area {chunk_area} big {big_area} spray {spray_area}", chunks.len());
    assert!(big_area > chunk_area * 0.7, "mostly big blocks: {big_area} of {chunk_area}");
    assert!(spray_area < chunk_area * 0.15, "hardly any spray: {spray_area} vs {chunk_area}");
    assert!(chunks.len() < 200, "a few big pieces, not lots of small ones: {}", chunks.len());

    // Sounds: whooshes that grow with the shaking, rate-limited.
    let wh = log.whooshes();
    assert!(wh.len() >= 4 && wh.len() <= (3.0 / 0.12) as usize + 1, "whooshes: {}", wh.len());
    assert!(wh[wh.len() - 1] > wh[0] + 0.3, "whoosh grows with the energy: {wh:?}");
    let avalanches = log.count(|e| matches!(e, Event::Avalanche { .. }));
    assert!((1..=6).contains(&avalanches), "avalanches: {avalanches}");

    // Everything that left lands somewhere: no snow is lost.
    drive(&mut w, &mut log, 60.0, 3.0, still);
    let m1 = snow_mass(&w);
    assert!(log.mass_err < 0.02, "mass drifted by {}", log.mass_err);
    assert!((m1 - m0).abs() < m0 * 0.02, "mass {m0} -> {m1}");
    let floor = &w.surfaces[w.surfaces.iter().position(|s| s.kind == SurfaceKind::Floor).unwrap()];
    assert!(floor.hf.mass() > m0 * 0.8, "the snow lands on the floor: {} of {m0}", floor.hf.mass());
}

#[test]
fn cornices_drop_first() {
    let mut w = calm_world(-2.0);
    fill(&mut w, 16.0, 0.32, -2.0);
    let mut log = Log::default();
    drive(&mut w, &mut log, 60.0, 0.3, still);
    let s = &w.surfaces[win(&w)];
    let n = s.hf.len();
    let ends0: f32 = s.hf.h[..12].iter().chain(s.hf.h[n - 12..].iter()).sum();
    let mid0: f32 = s.hf.h[n / 2 - 12..n / 2 + 12].iter().sum();
    // Three reversals of a hard shake.
    drive(&mut w, &mut log, 60.0, 0.32, hard);
    let s = &w.surfaces[win(&w)];
    let ends: f32 = s.hf.h[..12].iter().chain(s.hf.h[n - 12..].iter()).sum();
    let mid: f32 = s.hf.h[n / 2 - 12..n / 2 + 12].iter().sum();
    eprintln!("ends {ends0} -> {ends}, middle {mid0} -> {mid}");
    assert!(ends < ends0 * 0.6, "the cornices broke off: {ends0} -> {ends}");
    assert!(mid > mid0 * 0.8, "the middle still holds: {mid0} -> {mid}");
}

#[test]
fn powder_explodes_into_drifting_spray_clouds() {
    let mut w = calm_world(-12.0);
    fill(&mut w, 30.0, 0.07, -12.0);
    let mut log = Log::default();
    let start = snow_on_window(&w);
    let m0 = snow_mass(&w);
    drive(&mut w, &mut log, 60.0, 2.5, hard);
    let left = snow_on_window(&w);
    assert!(left < start * 0.1, "powder is shaken off: {start} -> {left}");
    let spray: f32 = log.seen(DebrisKind::Spray).iter().map(|c| c.area).sum();
    let chunks: f32 = log.seen(DebrisKind::Chunk).iter().map(|c| c.area).sum();
    eprintln!("spray {spray} chunks {chunks}");
    assert!(spray > chunks * 2.0, "powder flies as spray: {spray} vs {chunks}");
    let puffs = w.debris.iter().filter(|d| d.kind == DebrisKind::Puff).count();
    assert!(puffs > 20, "a cloud of powder hangs in the air: {puffs}");
    drive(&mut w, &mut log, 60.0, 4.0, still);
    assert!(log.mass_err < 0.02, "mass drifted by {}", log.mass_err);
    assert!((snow_mass(&w) - m0).abs() < m0 * 0.02);
}

#[test]
fn icicles_snap_off_as_ice_shards_long_ones_first() {
    let mut w = calm_world(-6.0);
    fill(&mut w, 2.0, 0.3, -6.0);
    let wi = win(&w);
    let n = w.surfaces[wi].icicles.len();
    for i in 0..n {
        if i % 3 == 0 {
            w.surfaces[wi].icicles[i] = if i < n / 2 { 40.0 } else { 6.0 };
        }
    }
    let total = |w: &World, r: std::ops::Range<usize>| w.surfaces[win(w)].icicles[r].iter().sum::<f32>();
    let long0 = total(&w, 0..n / 2);
    let short0 = total(&w, n / 2..n);
    let mut log = Log::default();
    drive(&mut w, &mut log, 60.0, 0.25, hard);
    let long = total(&w, 0..n / 2);
    let short = total(&w, n / 2..n);
    eprintln!("long {long0} -> {long}, short {short0} -> {short}");
    assert!(long / long0 < short / short0, "long icicles snap first: {long}/{long0} vs {short}/{short0}");
    drive(&mut w, &mut log, 60.0, 2.0, hard);
    let left = total(&w, 0..n);
    assert!(left < (long0 + short0) * 0.15, "a hard shake breaks the icicles off: {left}");
    let shards = log.seen(DebrisKind::Ice);
    assert!(shards.len() >= 8, "ice shards: {}", shards.len());
    assert!(log.count(|e| matches!(e, Event::Crunch { .. })) >= 2, "icicles crack as they snap");
}

#[test]
fn standing_water_splashes_off_as_drops() {
    let run = |shake: bool| {
        let mut w = calm_world(1.0);
        let wi = win(&w);
        w.surfaces[wi].ensure_thermal(1.0);
        w.surfaces[wi].water.h.iter_mut().for_each(|v| *v = 1.2);
        let w0 = water(&w);
        let mut log = Log::default();
        drive(&mut w, &mut log, 60.0, 1.5, if shake { hard } else { still });
        let on = w.surfaces[win(&w)].water.h.iter().sum::<f32>() * 4.0;
        let drops = log.seen(DebrisKind::Drop).len();
        drive(&mut w, &mut log, 60.0, 2.0, still);
        (w0, on, drops, water(&w))
    };
    let (w0, on_still, _, _) = run(false);
    let (_, on_shaken, drops, w1) = run(true);
    eprintln!("water {w0}: still {on_still}, shaken {on_shaken}, drops {drops}, after {w1}");
    assert!(on_shaken < w0 * 0.25, "shaking splashes the water off: {w0} -> {on_shaken}");
    assert!(on_shaken < on_still * 0.4, "much more than just standing: {on_still} vs {on_shaken}");
    assert!(drops >= 20, "splashing drops: {drops}");
    assert!((w1 - w0).abs() < w0 * 0.1, "water is conserved: {w0} -> {w1}");
}

#[test]
fn a_gentle_slow_drag_does_not_trigger_shake_bursts() {
    let mut w = calm_world(-4.0);
    fill(&mut w, 18.0, 0.3, -4.0);
    let wi = win(&w);
    w.surfaces[wi].icicles.iter_mut().step_by(4).for_each(|l| *l = 30.0);
    let mut log = Log::default();
    drive(&mut w, &mut log, 60.0, 0.5, still);
    let start = snow_on_window(&w);
    // A slow drag to the right and back, then a lazy sway to and fro.
    drive(&mut w, &mut log, 60.0, 4.0, |t| X0 + 250.0 * (1.0 - (std::f32::consts::PI * t / 2.0).cos()) * 0.5);
    drive(&mut w, &mut log, 60.0, 4.0, |t| X0 + 150.0 * (std::f32::consts::PI * t).sin());
    let left = snow_on_window(&w);
    let s = &w.surfaces[win(&w)];
    eprintln!("start {start} left {left} shake {}", s.shake);
    assert!(s.shake < 0.1, "no shake energy builds up: {}", s.shake);
    assert!(left > start * 0.97, "the snow rides along: {start} -> {left}");
    assert_eq!(log.count(|e| matches!(e, Event::Whoosh { .. } | Event::Avalanche { .. })), 0);
    assert!(log.seen(DebrisKind::Ice).is_empty(), "the icicles hold");
    assert!(s.icicles.iter().step_by(4).all(|l| *l > 29.0));
}

#[test]
fn shaking_feels_the_same_at_60_and_240_hz() {
    let run = |hz: f32| {
        let mut w = calm_world(-4.0);
        fill(&mut w, 18.0, 0.3, -4.0);
        let start = snow_on_window(&w);
        let mut log = Log::default();
        drive(&mut w, &mut log, hz, 0.6, hard);
        let e = w.surfaces[win(&w)].shake;
        drive(&mut w, &mut log, hz, 0.6, hard);
        (e, snow_on_window(&w) / start)
    };
    let (e60, left60) = run(60.0);
    let (e240, left240) = run(240.0);
    eprintln!("60 Hz: energy {e60}, left {left60}; 240 Hz: energy {e240}, left {left240}");
    assert!((e60 - e240).abs() < 0.25 * e60.max(e240), "energy {e60} vs {e240}");
    assert!(left60 < 0.6 && left240 < 0.6, "both shake the snow off: {left60}, {left240}");
    assert!((left60 - left240).abs() < 0.2, "same feel at both rates: {left60} vs {left240}");
}
