//! The world tells the audio what the snow is doing: the shovel digging
//! and flinging, snowballs being packed, and what kind of snow it is.

use snowfall_core::audio::{Ambience, Synth};
use snowfall_core::config::{AudioConfig, Config};
use snowfall_core::math::{v2, Rect};
use snowfall_core::surfaces::{MonitorInfo, SurfaceKind, WindowInfo};
use snowfall_core::tools::Tool;
use snowfall_core::weather::WeatherPreset;
use snowfall_core::world::{Event, World};

const DT: f32 = 1.0 / 60.0;

fn taskbar() -> WindowInfo {
    WindowInfo { id: 7, rect: Rect::new(0.0, 1032.0, 1920.0, 48.0), kind: SurfaceKind::Taskbar, dormant: false }
}

/// A world with a good layer of snow on the taskbar and nothing falling.
fn snowy_world() -> World {
    let mut cfg = Config::default();
    cfg.weather = WeatherPreset::Heavy;
    cfg.vehicles.auto_clean = false;
    let mut w = World::new(cfg, 11);
    w.set_monitors(&[MonitorInfo { id: 1, rect: Rect::new(0.0, 0.0, 1920.0, 1080.0), work: Rect::new(0.0, 0.0, 1920.0, 1032.0), scale: 1.0 }]);
    for _ in 0..(60.0 / DT) as usize {
        w.sync_windows(&[taskbar()]);
        w.step(DT);
    }
    w.snowing = false;
    w.flakes.clear();
    w.drain_events();
    w
}

fn step(w: &mut World, frames: usize) {
    for _ in 0..frames {
        w.sync_windows(&[taskbar()]);
        w.step(DT);
    }
}

fn in_range(a: &Ambience) -> bool {
    [a.powder, a.wet, a.slush, a.shovel, a.load].iter().all(|v| (0.0..=1.0).contains(v)) && (-1.0..=1.0).contains(&a.pan) && a.packed >= 0.0
}

#[test]
fn the_shovel_drives_the_dig_and_fling_sounds() {
    let mut w = snowy_world();
    w.interactive = true;
    w.tools.tool = Tool::Shovel;
    let top = w.surface(7).map(|s| s.rect.y - s.hf.height_at(1300.0)).unwrap();
    assert!(1032.0 - top > 3.0, "the taskbar should be snowy: top at {top}");
    let p = v2(1300.0, top + 2.0);
    w.set_cursor(Some(p));
    let idle = w.snow_ambience();
    assert_eq!(idle.shovel, 0.0, "not digging before the button goes down");
    assert!(in_range(&idle));
    assert!(w.tool_down(p));
    let mut dug = 0;
    let mut last_load = 0.0;
    for f in 0..30 {
        // Dragged along through the pile, as people dig.
        let x = 1300.0 + f as f32 * 8.0;
        let top = w.surface(7).map(|s| s.rect.y - s.hf.height_at(x)).unwrap();
        w.set_cursor(Some(v2(x, top + 2.0)));
        step(&mut w, 1);
        let a = w.snow_ambience();
        assert!(in_range(&a), "{a:?}");
        if a.shovel > 0.0 {
            dug += 1;
        }
        assert!(a.load >= last_load, "the load only grows while digging");
        last_load = a.load;
    }
    // A deep pile fills the shovel in a few frames: one stroke's worth.
    assert!(dug >= 2, "the shovel should be heard digging: {dug} of 30 frames");
    assert!(last_load > 0.5, "snow on the shovel: {last_load}");
    w.drain_events();
    // Release: the load is flung (a whoosh, and the load is gone).
    w.cursor.vel = v2(900.0, -300.0);
    w.tool_up();
    assert!(w.drain_events().iter().any(|e| matches!(e, Event::Whoosh { .. })));
    let after = w.snow_ambience();
    assert_eq!(after.load, 0.0);
    assert_eq!(after.shovel, 0.0);

    // Fed through the synth frame by frame, that is a few shovel strokes,
    // then a swish when the load leaves.
    let mut s = Synth::new(48_000, AudioConfig { enabled: true, ..Default::default() });
    let mut buf = vec![0.0f32; 1600];
    let feed = [Ambience { shovel: 0.8, load: 0.2, ..idle }, Ambience { shovel: 0.8, load: 0.6, ..idle }, Ambience { shovel: 0.0, load: 0.0, ..idle }];
    for a in feed {
        s.set_ambience(a);
        s.render(&mut buf, 2);
    }
    assert!(s.active_voices() >= 2, "a stroke and a swish should be sounding: {}", s.active_voices());
}

#[test]
fn snowballs_and_snow_kind_reach_the_audio() {
    let mut w = snowy_world();
    let before = w.snow_ambience().packed;
    let top = w.surface(7).map(|s| s.rect.y - s.hf.height_at(800.0)).unwrap();
    w.spawn_snowball(v2(800.0, top - 12.0), 12.0, v2(0.0, 0.0));
    let after = w.snow_ambience();
    assert!(after.packed > before + 1.0, "a new snowball is snow packed: {before} -> {}", after.packed);
    // Fresh snow from a heavy fall: some weight on one of the kinds, all in range.
    w.set_cursor(Some(v2(800.0, top + 1.0)));
    let a = w.snow_ambience();
    assert!(in_range(&a), "{a:?}");
    // Far warmer air with nothing to look at: slushy.
    let mut warm = snowy_world();
    let mut cfg = warm.cfg.clone();
    cfg.thermostat = 20.0;
    warm.set_config(cfg);
    warm.set_cursor(Some(v2(800.0, 200.0)));
    let a = warm.snow_ambience();
    assert!(in_range(&a));
    assert!(a.slush > 0.5 && a.powder == 0.0, "warm air means slush: {a:?}");
}
