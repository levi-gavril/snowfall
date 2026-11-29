//! The one ground vehicle and its drive along the bottom of the whole
//! desktop: across monitor bezels, ramps, drops and monitor edges.

use snowfall_core::config::Config;
use snowfall_core::math::Rect;
use snowfall_core::particles::DebrisKind;
use snowfall_core::surfaces::{MonitorInfo, SurfaceKind, WindowInfo};
use snowfall_core::vehicles::{Link, VehicleKind};
use snowfall_core::weather::{WeatherParams, WeatherPreset};
use snowfall_core::world::World;

const DT: f32 = 1.0 / 60.0;
const TB1: u64 = 7;
const TB2: u64 = 8;

fn monitor(id: u64, x: f32, y: f32) -> MonitorInfo {
    MonitorInfo { id, rect: Rect::new(x, y, 1920.0, 1080.0), work: Rect::new(x, y, 1920.0, 1032.0), scale: 1.0 }
}

fn taskbar(id: u64, x: f32, bottom: f32, h: f32) -> WindowInfo {
    WindowInfo { id, rect: Rect::new(x, bottom - h, 1920.0, h), kind: SurfaceKind::Taskbar, dormant: false }
}

/// No snowfall, no wind, no melting, deep snow allowed: only the vehicles
/// move snow around.
fn calm_world(monitors: &[MonitorInfo]) -> World {
    let mut cfg = Config::default();
    cfg.vehicles.salt = false;
    cfg.vehicles.planes = false;
    cfg.weather = WeatherPreset::Custom;
    cfg.custom_weather = WeatherParams { wind_speed: 0.0, gustiness: 0.0, turbulence: 0.0, melt_rate: 0.0, temperature: -4.0, max_depth: 400.0, ..Default::default() };
    cfg.vehicles.auto_clean = false;
    cfg.snowing = false;
    let mut w = World::new(cfg, 11);
    w.set_monitors(monitors);
    w
}

/// Every ground leg gets a uniform layer of snow `h` deep.
fn snow_on_ground(w: &mut World, h: f32) {
    for l in w.ground_route() {
        let si = w.surface_index(l.sid).unwrap();
        let s = &mut w.surfaces[si];
        s.ensure_thermal(-4.0);
        let a = ((l.x0 - s.rect.x) / 4.0) as usize;
        let b = (((l.x1 - s.rect.x) / 4.0) as usize).min(s.hf.len());
        for i in a..b {
            s.hf.h[i] = h;
            s.hf.d[i] = DENS;
            s.temp[i] = -4.0;
        }
    }
}

/// Snow over world x in [a, b) on the ground leg there.
fn snow_between(w: &World, a: f32, b: f32) -> f32 {
    w.ground_route()
        .iter()
        .map(|l| {
            let s = w.surface(l.sid).unwrap();
            let (x0, x1) = (a.max(l.x0), b.min(l.x1));
            if x1 > x0 {
                s.hf.area_in(x0 - s.rect.x, x1 - s.rect.x)
            } else {
                0.0
            }
        })
        .sum()
}

/// Density of the test snow.
const DENS: f32 = 0.25;

/// All snow accounted for as mass (tyre tracks pack snow denser without
/// losing any): on surfaces, carried, and in flight. Spray thrown off the
/// road into the distance is taken out of the world and added to `thrown`.
fn accounted(w: &mut World, thrown: &mut f32) -> f32 {
    *thrown += w.debris.iter().filter(|d| d.into_depth).map(|d| d.area).sum::<f32>();
    w.debris.retain(|d| !d.into_depth);
    let on: f32 = w.surfaces.iter().map(|s| s.hf.mass()).sum();
    let carried: f32 = w.vehicles.iter().map(|v| v.load).sum();
    let flying: f32 = w.debris.iter().filter(|d| matches!(d.kind, DebrisKind::Chunk | DebrisKind::Spray)).map(|d| d.area).sum();
    on + (carried + flying + *thrown) * DENS
}

fn ground_vehicles(w: &World) -> usize {
    w.vehicles.iter().filter(|v| v.on_tour()).count()
}

fn vehicle_ok(w: &World) -> bool {
    w.vehicles.iter().all(|v| [v.x, v.y, v.v, v.vy, v.tilt, v.load, v.scale, v.tour.ride].iter().all(|f| f.is_finite()) && v.tour.clip.map_or(true, |r| r.x.is_finite() && r.w.is_finite()))
}

struct Trip {
    /// Ground legs (surface ids) driven on, in order.
    legs: Vec<u64>,
    max_x: f32,
    /// Largest frame-to-frame jump of y while on the ground.
    max_dy: f32,
    airborne: bool,
    clipped: bool,
    seconds: f32,
}

fn drive(w: &mut World, wins: &[WindowInfo], max_seconds: f32, mut each: impl FnMut(&mut World)) -> Trip {
    let mut trip = Trip { legs: Vec::new(), max_x: f32::MIN, max_dy: 0.0, airborne: false, clipped: false, seconds: 0.0 };
    let mut last: Option<(f32, f32, bool)> = None;
    while !w.vehicles.is_empty() && trip.seconds < max_seconds {
        w.sync_windows(wins);
        w.step(DT);
        trip.seconds += DT;
        assert!(vehicle_ok(w), "vehicle state must stay finite");
        assert!(ground_vehicles(w) <= 1, "never more than one ground vehicle");
        if let Some(v) = w.vehicles.iter().find(|v| v.on_tour()) {
            if trip.legs.last() != Some(&v.tour.leg) {
                trip.legs.push(v.tour.leg);
            }
            trip.max_x = trip.max_x.max(v.x);
            trip.airborne |= v.tour.air;
            trip.clipped |= v.tour.clip.is_some() && v.x > 1000.0;
            if let Some((lx, ly, lair)) = last {
                // Ignore entries through a monitor edge (x jumps) and flight.
                if !lair && !v.tour.air && (v.x - lx).abs() < 20.0 {
                    trip.max_dy = trip.max_dy.max((v.y - ly).abs());
                }
            }
            last = Some((v.x, v.y, v.tour.air));
        }
        each(w);
    }
    trip
}

#[test]
fn the_route_runs_left_to_right_across_monitors() {
    let mut w = calm_world(&[monitor(1, 0.0, 0.0), monitor(2, 1920.0, 0.0)]);
    w.sync_windows(&[taskbar(TB1, 0.0, 1080.0, 48.0), taskbar(TB2, 1920.0, 1080.0, 40.0)]);
    let route = w.ground_route();
    assert_eq!(route.len(), 2, "{route:?}");
    assert_eq!((route[0].sid, route[1].sid), (TB1, TB2));
    assert_eq!(route[0].y, 1032.0);
    assert_eq!(route[1].y, 1040.0);
    assert_eq!(snowfall_core::vehicles::link(&route[0], &route[1]), Link::Ramp);
    // A side taskbar is not ground: the floor under it is.
    let mut w = calm_world(&[monitor(1, 0.0, 0.0)]);
    w.sync_windows(&[WindowInfo { id: 9, rect: Rect::new(0.0, 0.0, 62.0, 1080.0), kind: SurfaceKind::Taskbar, dormant: false }]);
    let route = w.ground_route();
    assert_eq!(route.len(), 1);
    assert_eq!(route[0].y, 1080.0);
}

#[test]
fn a_truck_crosses_to_the_second_monitor_and_clears_both() {
    let wins = [taskbar(TB1, 0.0, 1080.0, 48.0), taskbar(TB2, 1920.0, 1080.0, 40.0)];
    let mut w = calm_world(&[monitor(1, 0.0, 0.0), monitor(2, 1920.0, 0.0)]);
    w.sync_windows(&wins);
    snow_on_ground(&mut w, 30.0);
    let m1 = snow_between(&w, 200.0, 1700.0);
    let m2 = snow_between(&w, 2100.0, 3600.0);
    assert!(m1 > 40_000.0 && m2 > 40_000.0);
    assert!(w.dispatch_vehicle(Some(VehicleKind::Truck)));
    let start = w.vehicles[0].x;
    assert!(start < 0.0, "drives in from the left edge of the leftmost monitor, x {start}");
    let trip = drive(&mut w, &wins, 120.0, |_| {});
    assert!(w.vehicles.is_empty(), "the truck finishes and leaves ({:.0}s)", trip.seconds);
    assert_eq!(trip.legs, vec![TB1, TB2], "taskbar 1 then taskbar 2");
    assert!(trip.max_x > 3840.0, "it leaves on the far right, max x {}", trip.max_x);
    assert!(trip.max_dy < 4.0, "a smooth ramp between the taskbar heights, not a jump: {}", trip.max_dy);
    let m1_after = snow_between(&w, 200.0, 1700.0);
    let m2_after = snow_between(&w, 2100.0, 3600.0);
    assert!(m1_after < m1 * 0.1, "monitor 1 cleared: {m1} -> {m1_after}");
    assert!(m2_after < m2 * 0.1, "monitor 2 cleared: {m2} -> {m2_after}");
}

#[test]
fn a_plow_drops_down_onto_a_lower_floor_without_losing_snow() {
    // Taskbar on the first monitor only: the second monitor's ground is its floor, 48 below.
    let wins = [taskbar(TB1, 0.0, 1080.0, 48.0)];
    let mut w = calm_world(&[monitor(1, 0.0, 0.0), monitor(2, 1920.0, 0.0)]);
    w.sync_windows(&wins);
    let route = w.ground_route();
    assert_eq!(route.len(), 2);
    assert_eq!(route[1].y, 1080.0);
    snow_on_ground(&mut w, 8.0);
    let m1 = snow_between(&w, 200.0, 1700.0);
    let m2 = snow_between(&w, 2100.0, 3400.0);
    let mut thrown = 0.0;
    let total0 = accounted(&mut w, &mut thrown);
    assert!(w.dispatch_vehicle(Some(VehicleKind::Plow)));
    let mut worst: f32 = 0.0;
    let trip = drive(&mut w, &wins, 120.0, |w| {
        let x = w.vehicles.first().map(|v| v.x).unwrap_or(f32::MAX);
        if x < 3300.0 {
            let now = accounted(w, &mut thrown);
            worst = worst.max((now - total0).abs() / total0);
        }
    });
    assert!(w.vehicles.is_empty());
    assert!(trip.legs.len() == 2 && trip.legs[0] == TB1, "{:?}", trip.legs);
    assert!(trip.airborne, "drives off the taskbar's end and drops onto the floor");
    assert!(trip.max_dy < 4.0, "no jumps on the ground: {}", trip.max_dy);
    assert!(worst < 0.03, "snow conserved over the bezel: worst drift {:.1}%", worst * 100.0);
    assert!(snow_between(&w, 200.0, 1700.0) < m1 * 0.2);
    assert!(snow_between(&w, 2100.0, 3400.0) < m2 * 0.2);
    // The pushed snow ends up in a bank at the far right edge.
    let bank = snow_between(&w, 3600.0, 3840.0);
    assert!(bank > snow_between(&w, 2100.0, 3400.0) * 2.0, "a snowbank on the right: {bank}");
}

#[test]
fn a_step_up_onto_a_taskbar_is_hopped() {
    // No taskbar on the first monitor, one on the second: 48 up at the bezel.
    let wins = [taskbar(TB2, 1920.0, 1080.0, 48.0)];
    let mut w = calm_world(&[monitor(1, 0.0, 0.0), monitor(2, 1920.0, 0.0)]);
    w.sync_windows(&wins);
    let route = w.ground_route();
    assert_eq!(snowfall_core::vehicles::link(&route[0], &route[1]), Link::Hop);
    snow_on_ground(&mut w, 10.0);
    let m2 = snow_between(&w, 2100.0, 3400.0);
    assert!(w.dispatch_vehicle(Some(VehicleKind::Plow)));
    let mut on_top = false;
    let trip = drive(&mut w, &wins, 120.0, |w| {
        if let Some(v) = w.vehicles.first() {
            on_top |= v.tour.leg == TB2 && !v.tour.air && (v.y - 1032.0).abs() < 1.0;
            if v.x > 1920.0 + v.length() {
                assert!(v.y < 1033.0, "up on the taskbar, y {}", v.y);
            }
        }
    });
    assert!(w.vehicles.is_empty());
    assert!(trip.airborne && on_top, "hopped up onto the taskbar");
    assert_eq!(trip.legs.last(), Some(&TB2));
    assert!(trip.max_dy < 4.0, "no jumps on the ground: {}", trip.max_dy);
    assert!(snow_between(&w, 2100.0, 3400.0) < m2 * 0.2);
}

#[test]
fn sending_again_reuses_the_one_ground_vehicle() {
    let wins = [taskbar(TB1, 0.0, 1080.0, 48.0), taskbar(TB2, 1920.0, 1080.0, 40.0)];
    let mut w = calm_world(&[monitor(1, 0.0, 0.0), monitor(2, 1920.0, 0.0)]);
    w.sync_windows(&wins);
    snow_on_ground(&mut w, 20.0);
    assert!(w.dispatch_vehicle(Some(VehicleKind::Bulldozer)));
    for _ in 0..120 {
        w.sync_windows(&wins);
        w.step(DT);
    }
    let id = w.vehicles[0].id;
    // "Send snowplow" twice more and the plow tool on the ground.
    assert!(w.dispatch_vehicle(None));
    assert!(w.dispatch_vehicle(Some(VehicleKind::Truck)));
    assert_eq!(w.vehicles.len(), 1, "no second ground vehicle");
    assert_eq!(w.vehicles[0].id, id);
    assert_eq!(w.vehicles[0].kind, VehicleKind::Bulldozer);
    assert_eq!(w.vehicles[0].tour.laps_left, 2);
    // It loops: off the far right and back in from the left, twice.
    let mut wraps = 0;
    let mut last_x = w.vehicles[0].x;
    let trip = drive(&mut w, &wins, 300.0, |w| {
        if let Some(v) = w.vehicles.first() {
            if v.x < last_x - 2000.0 {
                wraps += 1;
            }
            last_x = v.x;
        }
    });
    assert!(w.vehicles.is_empty(), "done after its laps ({:.0}s)", trip.seconds);
    assert_eq!(wraps, 2, "came round from the left edge for each queued lap");
}

#[test]
fn the_scheduler_never_sends_a_second_ground_vehicle() {
    let wins = [taskbar(TB1, 0.0, 1080.0, 48.0)];
    let mut cfg = Config::default();
    cfg.vehicles.salt = false;
    cfg.vehicles.planes = false;
    cfg.weather = WeatherPreset::Heavy;
    cfg.vehicles.auto_clean = true;
    cfg.vehicles.min_interval_minutes = 0.5;
    cfg.vehicles.clear_windows = false;
    let mut w = World::new(cfg, 5);
    w.set_monitors(&[monitor(1, 0.0, 0.0), monitor(2, 1920.0, 0.0)]);
    let mut sent = 0;
    let mut most = 0;
    for k in 0..(240.0 / DT) as usize {
        w.sync_windows(&wins);
        w.step(DT);
        for e in w.drain_events() {
            if e == snowfall_core::world::Event::PlowStarted {
                sent += 1;
            }
        }
        // Manual sends on top of the automatic runs.
        if sent >= 1 && k % 500 == 0 {
            w.dispatch_vehicle(None);
        }
        most = most.max(ground_vehicles(&w));
        assert!(ground_vehicles(&w) <= 1);
        assert!(vehicle_ok(&w));
    }
    assert!(sent >= 1, "heavy snow brings the plow out");
    assert_eq!(most, 1);
}

#[test]
fn the_automatic_plow_comes_out_early() {
    let wins = [taskbar(TB1, 0.0, 1080.0, 48.0)];
    let mut cfg = Config::default();
    cfg.vehicles.salt = false;
    cfg.vehicles.planes = false;
    cfg.weather = WeatherPreset::Custom;
    cfg.custom_weather = WeatherParams { wind_speed: 0.0, gustiness: 0.0, turbulence: 0.0, melt_rate: 0.0, temperature: -4.0, max_depth: 100.0, ..Default::default() };
    cfg.snowing = false;
    cfg.vehicles.auto_clean = true;
    cfg.vehicles.threshold = 0.55;
    let mut w = World::new(cfg, 5);
    w.set_monitors(&[monitor(1, 0.0, 0.0)]);
    w.sync_windows(&wins);
    // Well under the threshold (55 of 100), but past the early trigger.
    snow_on_ground(&mut w, 32.0);
    for _ in 0..(40.0 / DT) as usize {
        w.sync_windows(&wins);
        w.step(DT);
        if !w.vehicles.is_empty() {
            return;
        }
    }
    panic!("the plow should start before the ground is deep");
}

#[test]
fn monitors_that_do_not_meet_are_crossed_through_their_edges() {
    // A gap between the monitors and the second one lower down.
    let mut w = calm_world(&[monitor(1, 0.0, 0.0), monitor(2, 2100.0, 200.0)]);
    w.sync_windows(&[]);
    let route = w.ground_route();
    assert_eq!(route.len(), 2);
    assert_eq!(snowfall_core::vehicles::link(&route[0], &route[1]), Link::Portal);
    snow_on_ground(&mut w, 20.0);
    let m2 = snow_between(&w, 2300.0, 3800.0);
    assert!(w.dispatch_vehicle(Some(VehicleKind::Plow)));
    let mut seen_y2 = false;
    let trip = drive(&mut w, &[], 120.0, |w| {
        if let Some(v) = w.vehicles.first() {
            if v.x > 2100.0 && v.x < 3900.0 {
                seen_y2 |= (v.y - 1280.0).abs() < 2.0;
            }
            // Never drawn floating in the gap between the monitors.
            if v.x > 1920.0 + v.length() && v.x < 2100.0 - v.length() {
                let clip = v.tour.clip.expect("hidden while in the gap");
                assert!(clip.right() <= 1920.5 || clip.left() >= 2099.5, "{clip:?}");
            }
        }
    });
    assert!(w.vehicles.is_empty());
    assert!(trip.clipped, "clipped at the monitor edges");
    assert!(seen_y2, "drove along the second monitor's floor");
    assert!(snow_between(&w, 2300.0, 3500.0) < m2 * 0.2, "and cleared it");
}

#[test]
fn a_big_step_down_is_a_drop_with_a_landing() {
    let mut w = calm_world(&[monitor(1, 0.0, 0.0), monitor(2, 1920.0, 300.0)]);
    w.sync_windows(&[]);
    let route = w.ground_route();
    assert_eq!(snowfall_core::vehicles::link(&route[0], &route[1]), Link::Drop);
    snow_on_ground(&mut w, 12.0);
    let m2 = snow_between(&w, 2200.0, 3500.0);
    assert!(w.dispatch_vehicle(Some(VehicleKind::Truck)));
    let mut landed = false;
    let trip = drive(&mut w, &[], 120.0, |w| {
        if let Some(v) = w.vehicles.first() {
            if v.x > 2100.0 && !v.tour.air && (v.y - 1380.0).abs() < 2.0 {
                landed = true;
            }
            assert!(v.y <= 1380.5, "never below the lower floor: {}", v.y);
        }
    });
    assert!(trip.airborne, "drove off the step");
    assert!(landed, "landed on the lower monitor's floor");
    assert!(w.vehicles.is_empty());
    assert!(snow_between(&w, 2200.0, 3500.0) < m2 * 0.2);
    // Going the other way the same step is climbed through the edges.
    assert_eq!(snowfall_core::vehicles::link(&route[1], &route[0]), Link::Portal);
}

#[test]
fn deep_snow_is_cut_layer_by_layer_without_tunnelling() {
    let mut w = calm_world(&[monitor(1, 0.0, 0.0)]);
    w.sync_windows(&[]);
    snow_on_ground(&mut w, 420.0);
    let before = snow_between(&w, 300.0, 1600.0) / 1300.0;
    assert!(w.dispatch_vehicle(Some(VehicleKind::Bulldozer)));
    let mut rode: f32 = 0.0;
    let trip = drive(&mut w, &[], 200.0, |w| {
        if let Some(v) = w.vehicles.first() {
            if v.x > 400.0 && v.x < 1500.0 {
                rode = rode.max(1080.0 - v.y);
                // The wheels sit on the snow left under them, never inside it.
                let s = w.surface(v.tour.leg).unwrap();
                let under = s.hf.height_at(v.x - s.rect.x);
                assert!(1080.0 - v.y > under - 30.0, "riding at {} over snow {}", 1080.0 - v.y, under);
            }
        }
    });
    assert!(w.vehicles.is_empty(), "never stuck: one pass in {:.0}s", trip.seconds);
    assert!(rode > 200.0, "rides on the deep snow: {rode}");
    let after = snow_between(&w, 300.0, 1600.0) / 1300.0;
    assert!(after < before - 60.0, "took off a thick layer: {before} -> {after}");
    assert!(after > 150.0, "but no tunnel down to the ground: {after}");
}

#[test]
fn window_mini_plows_still_run_beside_the_ground_vehicle() {
    let win = WindowInfo { id: 42, rect: Rect::new(400.0, 300.0, 900.0, 500.0), kind: SurfaceKind::Window, dormant: false };
    let wins = [win, taskbar(TB1, 0.0, 1080.0, 48.0)];
    let mut w = calm_world(&[monitor(1, 0.0, 0.0), monitor(2, 1920.0, 0.0)]);
    w.sync_windows(&wins);
    snow_on_ground(&mut w, 10.0);
    assert!(w.dispatch_vehicle(None));
    assert!(w.dispatch_window_plow(42));
    assert_eq!(w.vehicles.len(), 2);
    assert_eq!(ground_vehicles(&w), 1);
    let mut t = 0.0;
    while !w.vehicles.is_empty() && t < 150.0 {
        w.sync_windows(&wins);
        w.step(DT);
        t += DT;
        assert!(vehicle_ok(&w));
        assert!(ground_vehicles(&w) <= 1);
    }
    assert!(w.vehicles.is_empty(), "both finish");
}
