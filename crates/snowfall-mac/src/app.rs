//! macOS application: overlay windows on every screen, a menu bar item,
//! window tracking through CGWindowList, interactive input and the
//! settings window.

use crate::cgcanvas::{CgCanvas, ImageCache};
use crate::system;
use crate::Assets;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFString, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::*;
use objc2_foundation::*;
use snowfall_core::cli::{Bench, Options};
use snowfall_core::config::Config;
use snowfall_core::dog_menu;
use snowfall_core::engine::{Command, Engine, Request};
use snowfall_core::interaction::MenuItem;
use snowfall_core::math::{Rect, Vec2};
use snowfall_core::render::atlas;
use snowfall_core::surfaces::{MonitorInfo, SurfaceKind, WindowInfo};
use snowfall_core::ui::settings::{draw_settings, LiveStats, Preview, SettingsCtx, UiAction};
use snowfall_core::ui::{Input, Theme, UiState};
use snowfall_core::weather::WeatherPreset;
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Instant;

/// The id picked in a right-click popup (its items report here, so picks
/// in sub-menus count too).
static POPUP_TAG: AtomicIsize = AtomicIsize::new(0);

pub struct ViewIvars {
    kind: Cell<u8>,
    index: Cell<usize>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "SnowfallView"]
    #[ivars = ViewIvars]
    pub struct SnowView;

    impl SnowView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _r: NSRect) {
            let kind = self.ivars().kind.get();
            let index = self.ivars().index.get();
            with_app(|a| a.draw(kind, index));
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _e: &NSEvent) {
            let kind = self.ivars().kind.get();
            with_app(|a| a.mouse(kind, MouseEv::Down));
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _e: &NSEvent) {
            let kind = self.ivars().kind.get();
            with_app(|a| a.mouse(kind, MouseEv::Up));
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, _e: &NSEvent) {
            let kind = self.ivars().kind.get();
            with_app(|a| a.mouse(kind, MouseEv::Right));
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, e: &NSEvent) {
            let d = e.scrollingDeltaY() as f32;
            let kind = self.ivars().kind.get();
            with_app(|a| a.mouse(kind, MouseEv::Wheel(d)));
        }
    }
);

impl SnowView {
    fn new(mtm: MainThreadMarker, frame: NSRect, kind: u8, index: usize) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ViewIvars { kind: Cell::new(kind), index: Cell::new(index) });
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SnowfallMenuTarget"]
    pub struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(menuAction:))]
        fn menu_action(&self, sender: &NSMenuItem) {
            let tag = sender.tag();
            with_app(|a| a.menu_action(tag));
        }

        #[unsafe(method(popupAction:))]
        fn popup_action(&self, sender: &NSMenuItem) {
            POPUP_TAG.store(sender.tag(), Ordering::Relaxed);
        }
    }
);

impl MenuTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

#[derive(Clone, Copy, Debug)]
enum MouseEv {
    Down,
    Up,
    Right,
    Wheel(f32),
}

struct Overlay {
    window: Retained<NSWindow>,
    view: Retained<SnowView>,
    mon: MonitorInfo,
    ignoring: bool,
}

struct SettingsWin {
    window: Retained<NSWindow>,
    view: Retained<SnowView>,
    ui: UiState,
    input: Input,
    preview: Preview,
    last: Instant,
}

pub struct MacApp {
    mtm: MainThreadMarker,
    engine: Engine,
    cache: ImageCache,
    atlas: u32,
    thumbs: Vec<snowfall_core::wallpapers::WallpaperView>,
    icon: Option<u32>,
    assets: Assets,
    overlays: Vec<Overlay>,
    status: Option<Retained<NSStatusItem>>,
    target: Retained<MenuTarget>,
    settings: Option<SettingsWin>,
    known: Vec<WindowInfo>,
    last_poll: Instant,
    last_frame: Instant,
    last_menu: Instant,
    primary_h: f64,
    audio: Option<crate::audio::AudioOut>,
    screens_sig: Vec<(i64, i64, i64, i64)>,
    opts: Options,
    bench: Option<Bench>,
    started: Instant,
    /// Milliseconds spent drawing the overlays since the last frame.
    render_acc_ms: f32,
    cpu: system::CpuMeter,
    last_cpu: Instant,
}

thread_local! {
    static APP: RefCell<Option<MacApp>> = const { RefCell::new(None) };
}

/// Run `f` with the application state. Re-entrant calls (e.g. AppKit
/// calling back into a view while we hold the state) are skipped.
fn with_app(f: impl FnOnce(&mut MacApp)) {
    APP.with(|a| {
        if let Ok(mut g) = a.try_borrow_mut() {
            if let Some(app) = g.as_mut() {
                f(app);
            }
        }
    });
}

fn rect_from_ns(f: NSRect, primary_h: f64) -> Rect {
    // Cocoa global (bottom-left origin) -> Quartz/world (top-left origin).
    Rect::new(f.origin.x as f32, (primary_h - (f.origin.y + f.size.height)) as f32, f.size.width as f32, f.size.height as f32)
}

impl MacApp {
    fn new(mtm: MainThreadMarker, assets: Assets, opts: Options) -> Self {
        let cfg_path = system::config_dir().join("config.json");
        let mut cfg = if opts.fresh_config { Config::default() } else { Config::load(&cfg_path) };
        cfg.general.start_with_system = system::startup_enabled();
        let seed = std::process::id() as u64 ^ 0x5eed;
        let mut engine = Engine::new(cfg, if opts.no_save { None } else { Some(cfg_path) }, seed);
        opts.apply(&mut engine);
        let mut cache = ImageCache::default();
        let atlas = cache.add(atlas::build_atlas());
        let thumbs: Vec<snowfall_core::wallpapers::WallpaperView> =
            assets.wallpapers.iter().map(|w| snowfall_core::wallpapers::WallpaperView { name: w.name, thumb: system::decode_png(w.thumb_png).map(|i| cache.add(i)), about: w.about }).collect();
        let icon = system::decode_png(assets.icon_png).map(|i| cache.add(i));
        let target = MenuTarget::new(mtm);
        let mut app = MacApp {
            mtm,
            engine,
            cache,
            atlas,
            thumbs,
            icon,
            assets,
            overlays: Vec::new(),
            status: None,
            target,
            settings: None,
            known: Vec::new(),
            last_poll: Instant::now(),
            last_frame: Instant::now(),
            last_menu: Instant::now(),
            primary_h: 0.0,
            audio: None,
            screens_sig: Vec::new(),
            bench: opts.bench_seconds.map(Bench::new),
            opts,
            started: Instant::now(),
            render_acc_ms: 0.0,
            cpu: system::CpuMeter::default(),
            last_cpu: Instant::now(),
        };
        app.rebuild_screens();
        if !app.opts.no_tray {
            app.build_status_item();
        }
        app.sync_audio();
        app
    }

    fn rebuild_screens(&mut self) {
        let screens = NSScreen::screens(self.mtm);
        let n = screens.count();
        if n == 0 {
            return;
        }
        let primary = screens.objectAtIndex(0);
        self.primary_h = primary.frame().size.height;
        let mut infos = Vec::new();
        let mut sig = Vec::new();
        for i in 0..n {
            let s = screens.objectAtIndex(i);
            let f = s.frame();
            let v = s.visibleFrame();
            sig.push((f.origin.x as i64, f.origin.y as i64, f.size.width as i64, f.size.height as i64));
            infos.push((MonitorInfo { id: i as u64 + 1, rect: rect_from_ns(f, self.primary_h), work: rect_from_ns(v, self.primary_h), scale: 1.0 }, f));
        }
        self.screens_sig = sig;
        self.overlays.clear();
        for (i, (info, frame)) in infos.iter().enumerate() {
            let style = NSWindowStyleMask::Borderless;
            let window = unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(self.mtm), *frame, style, NSBackingStoreType::Buffered, false) };
            unsafe { window.setReleasedWhenClosed(false) };
            window.setOpaque(false);
            window.setBackgroundColor(Some(&NSColor::clearColor()));
            window.setHasShadow(false);
            // Above normal windows and the Dock, below the menu bar's popups.
            window.setLevel(25);
            window.setIgnoresMouseEvents(true);
            window.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::IgnoresCycle | NSWindowCollectionBehavior::FullScreenNone,
            );
            let view = SnowView::new(self.mtm, NSRect::new(NSPoint::new(0.0, 0.0), frame.size), 0, i);
            window.setContentView(Some(&view));
            window.orderFrontRegardless();
            self.overlays.push(Overlay { window, view, mon: *info, ignoring: true });
        }
        let mons: Vec<MonitorInfo> = infos.iter().map(|(m, _)| *m).collect();
        self.engine.set_monitors(&mons);
    }

    fn build_status_item(&mut self) {
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(-1.0);
        if let Some(button) = item.button(self.mtm) {
            button.setTitle(&NSString::from_str("❄︎"));
        }
        item.setMenu(Some(&self.build_menu()));
        self.status = Some(item);
    }

    fn build_menu(&self) -> Retained<NSMenu> {
        let mtm = self.mtm;
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Snowfall"));
        let target = &self.target;
        let add = |m: &NSMenu, title: &str, tag: isize, checked: bool, enabled: bool| {
            let it = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), Some(sel!(menuAction:)), &NSString::from_str("")) };
            it.setTag(tag);
            unsafe { it.setTarget(Some(target)) };
            it.setState(if checked { 1 } else { 0 });
            it.setEnabled(enabled);
            m.addItem(&it);
        };
        let cfg = &self.engine.cfg;
        add(&menu, if cfg.snowing { "Pause snowfall" } else { "Resume snowfall" }, 1, false, true);
        let weather = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Weather"));
        for (i, p) in WeatherPreset::ALL.iter().enumerate() {
            add(&weather, p.name(), 10 + i as isize, *p == cfg.weather, true);
        }
        let wi = NSMenuItem::new(mtm);
        wi.setTitle(&NSString::from_str("Change weather"));
        wi.setSubmenu(Some(&weather));
        menu.addItem(&wi);
        let t = self.engine.world.temperature();
        let temp = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Temperature"));
        add(&temp, "Warmer (+2 °C)", 61, false, true);
        add(&temp, "Colder (−2 °C)", 62, false, true);
        add(&temp, "Reset to the weather's temperature", 63, false, true);
        let ti = NSMenuItem::new(mtm);
        ti.setTitle(&NSString::from_str(&format!("Temperature ({t:+.0} °C)")));
        ti.setSubmenu(Some(&temp));
        menu.addItem(&ti);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add(&menu, "Snowman Workshop (tools)…", 29, false, true);
        add(&menu, "Interactive mode", 30, self.engine.world.interactive, true);
        add(&menu, "Build a snowman", 31, false, true);
        add(&menu, "Send snowplow", 32, false, true);
        add(&menu, "Clear all snow", 33, false, true);
        let di = NSMenuItem::new(mtm);
        di.setTitle(&NSString::from_str("Dog"));
        di.setSubmenu(Some(&self.model_menu(&dog_menu::items(&cfg.dog), sel!(menuAction:))));
        menu.addItem(&di);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add(&menu, "Apply winter wallpaper…", 36, false, true);
        add(&menu, "Restore my wallpaper", 37, false, cfg.wallpaper.applied);
        add(&menu, "Open settings…", 38, false, true);
        add(&menu, "Start at login", 39, cfg.general.start_with_system, true);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add(&menu, "Quit Snowfall", 50, false, true);
        menu
    }

    /// A native menu for a core menu model: every item sends `action` to
    /// the menu target with its id as the tag.
    fn model_menu(&self, items: &[MenuItem], action: Sel) -> Retained<NSMenu> {
        let mtm = self.mtm;
        let m = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(""));
        m.setAutoenablesItems(false);
        for it in items {
            if it.separator {
                m.addItem(&NSMenuItem::separatorItem(mtm));
                continue;
            }
            let sends = if it.children.is_empty() && it.id != 0 { Some(action) } else { None };
            let mi = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(&it.label), sends, &NSString::from_str("")) };
            mi.setTag(it.id as isize);
            unsafe { mi.setTarget(Some(&self.target)) };
            mi.setState(if it.checked { 1 } else { 0 });
            mi.setEnabled(it.enabled || !it.children.is_empty());
            if !it.children.is_empty() {
                mi.setSubmenu(Some(&self.model_menu(&it.children, action)));
            }
            m.addItem(&mi);
        }
        m
    }

    fn menu_action(&mut self, tag: isize) {
        let cmd = match tag {
            1 => Some(Command::TogglePause),
            10..=19 if ((tag - 10) as usize) < WeatherPreset::ALL.len() => Some(Command::SetWeather(WeatherPreset::ALL[(tag - 10) as usize])),
            100..=149 => dog_menu::command(tag as u32),
            29 => Some(Command::Workshop),
            30 => Some(Command::ToggleInteractive),
            31 => Some(Command::BuildSnowman),
            32 => Some(Command::SendPlow),
            33 => Some(Command::ClearSnow),
            36 => Some(Command::ApplyWallpaper),
            37 => Some(Command::RestoreWallpaper),
            38 => Some(Command::OpenSettings),
            39 => Some(Command::ToggleStartup),
            50 => Some(Command::Quit),
            61 => Some(Command::Warmer),
            62 => Some(Command::Colder),
            63 => Some(Command::ResetTemperature),
            _ => None,
        };
        if let Some(c) = cmd {
            self.engine.command(c);
        }
        self.handle_requests();
        if let Some(s) = &self.status {
            s.setMenu(Some(&self.build_menu()));
        }
    }

    fn cursor_world(&self) -> Vec2 {
        let p = NSEvent::mouseLocation();
        Vec2::new(p.x as f32, (self.primary_h - p.y) as f32)
    }

    /// Visible windows from CGWindowList (front to back). Reads only
    /// geometry, so no Screen Recording or Accessibility permission is needed.
    fn poll_windows(&mut self) -> Vec<WindowInfo> {
        let own = std::process::id() as i64;
        let mut out = Vec::new();
        let opts = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
        let Some(arr) = CGWindowListCopyWindowInfo(opts, kCGNullWindowID) else { return out };
        let arr: &CFArray = &arr;
        unsafe {
            for i in 0..arr.count() {
                let d = arr.value_at_index(i) as *const CFDictionary;
                if d.is_null() {
                    continue;
                }
                let d = &*d;
                let num = |key: &CFString| -> Option<f64> {
                    let v = d.value(key as *const CFString as *const _) as *const CFNumber;
                    if v.is_null() {
                        return None;
                    }
                    let mut out: f64 = 0.0;
                    if (*v).value(objc2_core_foundation::CFNumberType::Float64Type, &mut out as *mut f64 as *mut _) {
                        Some(out)
                    } else {
                        None
                    }
                };
                let layer = num(kCGWindowLayer).unwrap_or(1.0) as i64;
                let pid = num(kCGWindowOwnerPID).unwrap_or(0.0) as i64;
                let id = num(kCGWindowNumber).unwrap_or(0.0) as u64;
                let alpha = num(kCGWindowAlpha).unwrap_or(1.0);
                if layer != 0 || pid == own || alpha < 0.1 {
                    continue;
                }
                let b = d.value(kCGWindowBounds as *const CFString as *const _) as *const CFDictionary;
                if b.is_null() {
                    continue;
                }
                let mut rect = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(0.0, 0.0));
                if !CGRectMakeWithDictionaryRepresentation(Some(&*b), &mut rect) {
                    continue;
                }
                if rect.size.width < 120.0 || rect.size.height < 60.0 {
                    continue;
                }
                out.push(WindowInfo { id, rect: Rect::new(rect.origin.x as f32, rect.origin.y as f32, rect.size.width as f32, rect.size.height as f32), kind: SurfaceKind::Window, dormant: false });
            }
        }
        // Space switch heuristic: if most known windows vanished at once
        // the user changed Space; keep their snow (dormant) for later.
        let vanished: Vec<&WindowInfo> = self.known.iter().filter(|k| !k.dormant && !out.iter().any(|o| o.id == k.id)).collect();
        if self.known.len() >= 3 && vanished.len() * 2 > self.known.iter().filter(|k| !k.dormant).count() {
            for v in vanished {
                out.push(WindowInfo { dormant: true, ..*v });
            }
        } else {
            for k in self.known.iter().filter(|k| k.dormant) {
                if !out.iter().any(|o| o.id == k.id) {
                    out.push(*k);
                }
            }
        }
        out
    }

    fn tick(&mut self) {
        let now = Instant::now();
        // The timer fires at 60 Hz; follow the engine's own pacing (a slow
        // heartbeat when nothing moves, lower rates on battery or load).
        let since = now.duration_since(self.last_frame).as_secs_f32();
        let period = 1.0 / self.engine.target_fps().max(1) as f32;
        if !self.engine.should_run() || since + 0.004 < period {
            if now.duration_since(self.last_poll).as_secs_f32() > 0.25 {
                // Keep watching windows so a change wakes the animation.
                self.last_poll = now;
                let wins = self.poll_windows();
                if wins != self.known {
                    self.known = wins.clone();
                    self.engine.sync_windows(&wins);
                    self.engine.wake();
                }
            }
            return;
        }
        let dt = since.clamp(0.0, 0.1);
        self.last_frame = now;
        if now.duration_since(self.last_cpu).as_secs_f32() >= 1.0 {
            self.last_cpu = now;
            self.cpu.sample();
            self.engine.perf.cpu_percent = self.cpu.process * 100.0;
        }

        // Screen layout changes.
        let screens = NSScreen::screens(self.mtm);
        let mut sig = Vec::new();
        for i in 0..screens.count() {
            let f = screens.objectAtIndex(i).frame();
            sig.push((f.origin.x as i64, f.origin.y as i64, f.size.width as i64, f.size.height as i64));
        }
        if sig != self.screens_sig {
            self.rebuild_screens();
        }

        if now.duration_since(self.last_poll).as_secs_f32() > 1.0 / 15.0 {
            self.last_poll = now;
            let wins = self.poll_windows();
            if wins != self.known {
                self.known = wins.clone();
                self.engine.sync_windows(&wins);
                self.engine.wake();
            }
        }
        let cursor = self.cursor_world();
        // The dog may only play with the pointer while no button is held.
        self.engine.set_cursor_free(NSEvent::pressedMouseButtons() == 0);
        let ts = Instant::now();
        self.engine.update(dt, Some(cursor));
        if let Some(p) = self.engine.cursor_request() {
            system::warp_cursor(p.x, p.y);
        }
        let sim_ms = ts.elapsed().as_secs_f32() * 1000.0;
        // Drawing happens later in AppKit's display pass; account the
        // previous frame's drawing time to this frame.
        let render_ms = std::mem::take(&mut self.render_acc_ms);
        self.engine.perf.sim_ms = sim_ms;
        self.engine.perf.render_ms = render_ms;
        self.engine.perf.record(sim_ms + render_ms, since * 1000.0);
        if let Some(b) = self.bench.as_mut() {
            if b.sample(self.started.elapsed().as_secs_f64(), &self.engine) {
                self.engine.requests.push(Request::Exit);
            }
        }

        // Interactive mode (or the pet dog under the pointer): accept clicks
        // only where there is something to grab.
        let captured = self.engine.pointer_captured();
        for o in self.overlays.iter_mut() {
            let want = captured || (o.mon.rect.contains(cursor) && self.engine.interactive_at(cursor));
            if want == o.ignoring {
                o.ignoring = !want;
                o.window.setIgnoresMouseEvents(!want);
            }
            o.view.setNeedsDisplay(true);
        }
        if let Some(s) = &self.settings {
            if !s.window.isVisible() {
                self.settings = None;
                self.engine.save_now();
            } else {
                s.view.setNeedsDisplay(true);
            }
        }
        if now.duration_since(self.last_menu).as_secs_f32() > 2.0 {
            self.last_menu = now;
            if let Some(s) = &self.status {
                s.setMenu(Some(&self.build_menu()));
            }
        }
        self.handle_requests();
    }

    fn handle_requests(&mut self) {
        let reqs = std::mem::take(&mut self.engine.requests);
        for r in reqs {
            match r {
                Request::Exit => {
                    self.engine.save_now();
                    self.write_bench_report();
                    self.audio = None;
                    let app = NSApplication::sharedApplication(self.mtm);
                    app.terminate(None);
                }
                Request::OpenSettings => self.open_settings(),
                Request::SetStartup(on) => {
                    system::set_startup(on);
                    self.engine.startup_changed(system::startup_enabled());
                }
                Request::ApplyWallpaper => {
                    if system::confirm(self.mtm, "Apply the winter wallpaper?", "Snowfall saves your current desktop picture first so you can restore it at any time.") {
                        let mut state = self.engine.cfg.wallpaper.clone();
                        if !state.applied {
                            state = system::backup_wallpaper(self.mtm);
                        }
                        let wp = snowfall_core::wallpapers::pick(self.assets.wallpapers, self.engine.cfg.wallpaper_choice);
                        if wp.map(|w| system::apply_wallpaper(self.mtm, w.jpg, w.file)).unwrap_or(false) {
                            state.applied = true;
                            let mut c = self.engine.cfg.clone();
                            c.wallpaper = state;
                            self.engine.set_config(c);
                        }
                    }
                }
                Request::RestoreWallpaper => {
                    if system::restore_wallpaper(self.mtm, &self.engine.cfg.wallpaper) {
                        let mut c = self.engine.cfg.clone();
                        c.wallpaper.applied = false;
                        self.engine.set_config(c);
                    }
                }
                Request::DockChanged(_) => {}
                Request::InteractiveChanged(_) => {}
                Request::ConfigChanged => self.sync_audio(),
            }
        }
    }

    fn write_bench_report(&self) {
        let Some(b) = &self.bench else { return };
        let screens = NSScreen::screens(self.mtm);
        let mons = (0..screens.count())
            .map(|i| {
                let s = screens.objectAtIndex(i);
                let f = s.frame();
                format!("{}x{}pt@{:.0}x", f.size.width, f.size.height, s.backingScaleFactor())
            })
            .collect::<Vec<_>>()
            .join(", ");
        let report = b.report(&mons, &self.engine);
        let _ = std::fs::create_dir_all(system::config_dir());
        let _ = std::fs::write(system::config_dir().join("bench.txt"), &report);
        use std::io::Write;
        let mut out = std::io::stdout();
        let _ = out.write_all(report.as_bytes());
        let _ = out.flush();
    }

    fn sync_audio(&mut self) {
        let want = self.engine.cfg.audio.enabled;
        if want && self.audio.is_none() {
            let synth = snowfall_core::audio::shared(crate::audio::SAMPLE_RATE, self.engine.cfg.audio.clone());
            self.engine.audio = Some(synth.clone());
            self.audio = crate::audio::AudioOut::start(synth);
        } else if !want && self.audio.is_some() {
            self.audio = None;
            self.engine.audio = None;
        }
    }

    #[allow(deprecated)] // `activate` needs macOS 14; keep supporting older systems.
    fn open_settings(&mut self) {
        let app = NSApplication::sharedApplication(self.mtm);
        if let Some(s) = &self.settings {
            s.window.makeKeyAndOrderFront(None);
            app.activateIgnoringOtherApps(true);
            return;
        }
        let frame = NSRect::new(NSPoint::new(200.0, 200.0), NSSize::new(1100.0, 760.0));
        let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable | NSWindowStyleMask::Resizable | NSWindowStyleMask::FullSizeContentView;
        let window = unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(self.mtm), frame, style, NSBackingStoreType::Buffered, false) };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&NSString::from_str("Snowfall Settings"));
        window.setTitlebarAppearsTransparent(true);
        let fx = NSVisualEffectView::new(self.mtm);
        fx.setMaterial(NSVisualEffectMaterial::UnderWindowBackground);
        fx.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        fx.setState(NSVisualEffectState::Active);
        window.setContentView(Some(&fx));
        let view = SnowView::new(self.mtm, fx.bounds(), 1, 0);
        view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
        fx.addSubview(&view);
        window.center();
        window.makeKeyAndOrderFront(None);
        app.activateIgnoringOtherApps(true);
        self.settings = Some(SettingsWin { window, view, ui: UiState::default(), input: Input::default(), preview: Preview::new(), last: Instant::now() });
    }

    fn mouse(&mut self, kind: u8, ev: MouseEv) {
        if kind == 0 {
            let p = self.cursor_world();
            match ev {
                MouseEv::Down => {
                    self.engine.mouse_down(p);
                }
                MouseEv::Up => self.engine.mouse_up(),
                MouseEv::Right => {
                    if let Some(menu) = self.engine.context_menu(p) {
                        if let Some(id) = self.popup(&menu) {
                            self.engine.apply_menu(&menu, id);
                        }
                    }
                }
                MouseEv::Wheel(_) => {}
            }
        } else if let Some(s) = self.settings.as_mut() {
            match ev {
                MouseEv::Down => {
                    s.input.pressed = true;
                    s.input.down = true;
                }
                MouseEv::Up => {
                    s.input.released = true;
                    s.input.down = false;
                }
                MouseEv::Wheel(d) => s.input.wheel += d / 8.0,
                MouseEv::Right => {}
            }
        }
    }

    /// Show a native popup menu (a snowman's or the dog's); returns the
    /// chosen id, also from a sub-menu.
    fn popup(&self, menu: &snowfall_core::interaction::ContextMenu) -> Option<u32> {
        let m = self.model_menu(&menu.items, sel!(popupAction:));
        let p = NSEvent::mouseLocation();
        POPUP_TAG.store(0, Ordering::Relaxed);
        let chosen = m.popUpMenuPositioningItem_atLocation_inView(None, p, None);
        let picked = POPUP_TAG.swap(0, Ordering::Relaxed);
        if picked > 0 {
            return Some(picked as u32);
        }
        if !chosen {
            return None;
        }
        let hl = m.highlightedItem()?;
        let tag = hl.tag();
        if tag > 0 {
            Some(tag as u32)
        } else {
            None
        }
    }

    fn draw(&mut self, kind: u8, index: usize) {
        let Some(ns_ctx) = NSGraphicsContext::currentContext() else { return };
        let cg = ns_ctx.CGContext();
        if kind == 0 {
            let Some(o) = self.overlays.get(index) else { return };
            let view = o.mon.rect;
            let t0 = Instant::now();
            let mut c = CgCanvas::new(&cg, &mut self.cache);
            CGContext::clear_rect(Some(&cg), CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(view.w as CGFloat, view.h as CGFloat)));
            self.engine.render(&mut c, view, self.atlas);
            self.render_acc_ms += t0.elapsed().as_secs_f32() * 1000.0;
        } else {
            self.draw_settings(&cg);
        }
    }

    fn draw_settings(&mut self, cg: &CGContext) {
        let Some(s) = self.settings.as_mut() else { return };
        let now = Instant::now();
        s.input.dt = now.duration_since(s.last).as_secs_f32().clamp(0.0, 0.1);
        s.last = now;
        let p = NSEvent::mouseLocation();
        let wp = s.window.convertPointFromScreen(p);
        let vp = s.view.convertPoint_fromView(wp, None);
        let b = s.view.bounds();
        s.input.mouse = Vec2::new(vp.x as f32, vp.y as f32);
        s.input.mouse_valid = vp.x >= 0.0 && vp.y >= 0.0 && vp.x <= b.size.width && vp.y <= b.size.height;
        s.preview.update(&self.engine.cfg, s.input.dt);
        let dark = s.window.effectiveAppearance().name().to_string().to_lowercase().contains("dark");
        let mut theme = if dark { Theme::dark() } else { Theme::light() };
        theme.window = theme.window.mul_alpha(0.25);
        let e = &self.engine;
        let stats = LiveStats {
            fps: e.perf.fps(),
            avg_ms: e.perf.avg_cpu_ms(),
            p95_ms: e.perf.p95_cpu_ms(),
            sim_ms: e.perf.sim_ms,
            render_ms: e.perf.render_ms,
            flakes: e.world.flakes.len(),
            quality: e.world.quality,
            cpu_percent: e.perf.cpu_percent,
            snowmen: e.world.stats().snowmen,
            snow_area: e.world.stats().snow_area,
            water_area: e.world.surfaces.iter().map(|s| s.water.volume()).sum(),
            temperature: e.world.temperature(),
            interactive: e.world.interactive,
            monitors: e.world.monitors.len(),
        };
        let mut cfg = self.engine.cfg.clone();
        let size = Vec2::new(b.size.width as f32, b.size.height as f32);
        let version = env!("CARGO_PKG_VERSION");
        let actions = {
            let mut ctx = SettingsCtx { stats, atlas: self.atlas, wallpapers: &self.thumbs, icon: self.icon, version, os_name: "macOS", preview: &mut s.preview };
            let mut c = CgCanvas::new(cg, &mut self.cache);
            draw_settings(&mut c, &s.input, theme, &mut s.ui, size, &mut cfg, &mut ctx)
        };
        s.input.pressed = false;
        s.input.released = false;
        s.input.wheel = 0.0;
        if cfg != self.engine.cfg {
            self.engine.set_config(cfg);
        }
        for a in actions {
            match a {
                UiAction::Command(c) => self.engine.command(c),
                UiAction::ResetSettings => {
                    let mut c = Config::default();
                    c.wallpaper = self.engine.cfg.wallpaper.clone();
                    c.general.first_run_done = true;
                    self.engine.set_config(c);
                }
                UiAction::RestoreEverything => {
                    self.engine.command(Command::RestoreWallpaper);
                    if self.engine.cfg.general.start_with_system {
                        self.engine.command(Command::ToggleStartup);
                    }
                }
                UiAction::OpenDataFolder => {
                    let url = NSURL::fileURLWithPath(&NSString::from_str(&system::config_dir().display().to_string()));
                    NSWorkspace::sharedWorkspace().openURL(&url);
                }
                UiAction::AddDockApp | UiAction::ResetDockPins => {}
            }
        }
    }
}

pub fn run(assets: Assets) -> i32 {
    let Some(mtm) = MainThreadMarker::new() else { return 1 };
    let Some(_lock) = system::single_instance() else { return 0 };
    let opts = Options::from_env();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let (open_settings, page) = (opts.open_settings, opts.page);
    let mut state = MacApp::new(mtm, assets, opts);
    if open_settings {
        state.open_settings();
        if let (Some(p), Some(s)) = (page, state.settings.as_mut()) {
            s.ui.set_page(p);
        }
    }
    APP.with(|a| *a.borrow_mut() = Some(state));
    // An animation the user is looking at: opt out of App Nap, which would
    // otherwise throttle this background app's timer.
    let _activity = NSProcessInfo::processInfo()
        .beginActivityWithOptions_reason(NSActivityOptions::UserInitiatedAllowingIdleSystemSleep | NSActivityOptions::LatencyCritical, &NSString::from_str("Animating snow on the desktop"));
    let block = block2::RcBlock::new(|_t: NonNull<NSTimer>| {
        with_app(|a| a.tick());
    });
    let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(1.0 / 60.0, true, &block) };
    // Common modes: keep animating while a menu is open or a window is dragged.
    unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
    app.run();
    APP.with(|a| {
        if let Some(mut s) = a.borrow_mut().take() {
            s.engine.save_now();
        }
    });
    0
}

#[allow(dead_code)]
fn _unused(_: &AnyObject) {}
