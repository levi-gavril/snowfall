//! Windows application: message pump, frame scheduling, overlays,
//! tray, hotkeys, power/session awareness and request handling.
//!
//! Everything that would run a modal loop on the main thread (menus,
//! message boxes, the file picker) runs on a popup thread instead
//! (`system::UiThread`) and posts its result back, so the snow never stops
//! while one is open. Modal loops Windows itself runs here (moving or
//! resizing the settings window) keep frames going through
//! [`modal_tick`].

use crate::audio_out::{AudioOut, SAMPLE_RATE};
use crate::gfx::{Gfx, ImageStore};
use crate::overlay::Overlay;
use crate::system::{self, Mailbox, UiThread};
use crate::tracker::{self, Tracker};
use crate::tray::{self, MenuState, Tray, WM_TRAY};
use crate::uia::AppControls;
use crate::util::{config_dir, now, WStr};
use crate::{logf, Assets, Options};
use snowfall_core::config::{Config, WallpaperState};
use snowfall_core::engine::{Command, Engine, Request};
use snowfall_core::interaction::ContextMenu;
use snowfall_core::math::{Rect, Vec2};
use snowfall_core::render::atlas;
use snowfall_core::ui::settings::UiAction;
use snowfall_core::wallpapers::Wallpaper;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{GUID, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{RegisterPowerSettingNotification, POWERBROADCAST_SETTING};
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows::Win32::System::SystemServices::{GUID_CONSOLE_DISPLAY_STATE, GUID_POWER_SAVING_STATUS};
use windows::Win32::System::Threading::{CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE, TIMER_ALL_ACCESS};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_SHOW: u32 = WM_APP + 2;
/// Posted to the message window when a popup thread has a result: it only
/// wakes the main loop, which then drains `App::popups`.
pub const WM_APP_POPUP: u32 = WM_APP + 3;
const HOTKEY_TOGGLE: i32 = 1;
const HOTKEY_PLOW: i32 = 2;
const HOTKEY_WARMER: i32 = 3;
const HOTKEY_COLDER: i32 = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppMsg {
    MouseDown,
    MouseUp,
    RightClick,
    DisplayChanged,
    TrayLeft,
    TrayRight,
    Hotkey(i32),
    Locked(bool),
    Suspended(bool),
    DisplayOn(bool),
    PowerChanged,
    ShowSettings,
    TaskbarCreated,
    SettingChange,
    EndSession,
}

thread_local! {
    static QUEUE: RefCell<VecDeque<AppMsg>> = const { RefCell::new(VecDeque::new()) };
    /// The app, only while `App::pump_messages` is dispatching (see
    /// [`modal_tick`]); null otherwise and while a modal tick runs.
    static MODAL_APP: Cell<*mut App> = const { Cell::new(std::ptr::null_mut()) };
}

/// Run one turn of the main loop (popup results, requests, a frame when
/// due) from inside a modal loop that Windows runs on the main thread,
/// such as moving or resizing the settings window; its window procedure
/// calls this from a timer. It only acts while `App::pump_messages` is
/// dispatching, and takes the app out of `MODAL_APP` while it runs, so a
/// modal loop entered from within that turn cannot re-enter.
pub fn modal_tick() {
    let app = MODAL_APP.with(|c| c.replace(std::ptr::null_mut()));
    if app.is_null() {
        return;
    }
    // SAFETY: `app` comes from the `&mut App` of `App::pump_messages`,
    // which is blocked in DispatchMessageW and does not touch the app until
    // it has cleared MODAL_APP; with the pointer taken out of the slot this
    // is the only access for the duration of the call. All on one thread.
    unsafe {
        let a = &mut *app;
        if !a.quit {
            a.step();
        }
    }
    MODAL_APP.with(|c| c.set(app));
}

/// Results posted back by popup threads.
enum Popup {
    /// Chosen tray menu id (0: dismissed).
    TrayMenu(u32),
    /// Chosen snowman menu id (0: dismissed).
    ContextMenu(u32),
    /// A dialog closed: `yes` for a confirmed question, `file` from the picker.
    Dialog { req: DialogReq, yes: bool, file: Option<String> },
    /// A wallpaper change finished.
    Wallpaper(WallpaperOutcome),
}

/// A dialog to show (one at a time, in order).
#[derive(Clone, Debug, PartialEq)]
enum DialogReq {
    Confirm(Prompt),
    Info(String),
    PickDockApp,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Prompt {
    ApplyWallpaper,
    ResetSettings,
}

impl Prompt {
    fn title_text(self) -> (&'static str, &'static str) {
        match self {
            Prompt::ApplyWallpaper => (
                "Apply winter wallpaper",
                "Snowfall will set your desktop background to its 4K winter wallpaper.\n\nYour current wallpaper is saved first so you can restore it at any time from the tray menu or Settings › Wallpaper.\n\nApply the winter wallpaper now?",
            ),
            Prompt::ResetSettings => ("Reset settings", "Reset all Snowfall settings to their defaults? Your saved snowman designs will be removed."),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum WallpaperOp {
    Apply,
    Restore,
}

#[derive(Debug)]
enum WallpaperOutcome {
    Applied(WallpaperState),
    Restored,
    Failed(&'static str),
}

/// Requests handled one at a time, in order. Asking again for something
/// that is running or already waiting is a no-op.
struct Serial<R> {
    current: Option<R>,
    waiting: VecDeque<R>,
}

impl<R: Clone + PartialEq> Serial<R> {
    fn new() -> Self {
        Serial { current: None, waiting: VecDeque::new() }
    }

    /// Queue `r`; false if the same request is running or waiting.
    fn push(&mut self, r: R) -> bool {
        if self.current.as_ref() == Some(&r) || self.waiting.contains(&r) {
            return false;
        }
        self.waiting.push_back(r);
        true
    }

    /// If nothing is running, start the next waiting request.
    fn start_next(&mut self) -> Option<R> {
        if self.current.is_some() {
            return None;
        }
        self.current = self.waiting.pop_front();
        self.current.clone()
    }

    fn finish(&mut self) {
        self.current = None;
    }

    fn busy(&self) -> bool {
        self.current.is_some()
    }
}

/// Back up the current wallpaper (unless ours is already applied) and
/// apply the winter one. Runs on a popup thread: Windows applies the
/// change through Explorer and `apply_wallpaper` waits up to 3 s for it.
fn apply_wallpaper_job(mut state: WallpaperState, wp: &'static Wallpaper) -> WallpaperOutcome {
    let fresh_backup = !state.applied;
    if fresh_backup {
        match system::backup_wallpaper() {
            Ok(b) => state = b,
            Err(e) => {
                logf!("wallpaper backup failed: {e:?}");
                return WallpaperOutcome::Failed("Snowfall could not read your current wallpaper, so it was left unchanged.");
            }
        }
    }
    match system::apply_wallpaper(wp.jpg, wp.file) {
        Ok(()) => {
            state.applied = true;
            WallpaperOutcome::Applied(state)
        }
        Err(e) => {
            logf!("wallpaper apply failed: {e:?}");
            if fresh_backup {
                // Undo anything that did change (fit mode, some monitors).
                let _ = system::restore_wallpaper(&state);
            }
            WallpaperOutcome::Failed(match system::wallpaper_policy() {
                Some(_) => "Your organisation manages the desktop background on this PC, so Snowfall left it unchanged.",
                None => "Windows did not apply the wallpaper change, so your desktop was left as it was.",
            })
        }
    }
}

/// Put the saved wallpaper back. Runs on a popup thread like the above.
fn restore_wallpaper_job(state: WallpaperState) -> WallpaperOutcome {
    match system::restore_wallpaper(&state) {
        Ok(()) => WallpaperOutcome::Restored,
        Err(e) => {
            logf!("wallpaper restore failed: {e:?}");
            WallpaperOutcome::Failed("Your previous wallpaper could not be restored automatically. You can pick it again in Windows Settings › Personalization.")
        }
    }
}
/// Cursor is over something grabbable (interactive mode).
pub static HOT_CURSOR: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn post(m: AppMsg) {
    QUEUE.with(|q| q.borrow_mut().push_back(m));
}

fn take_msgs() -> Vec<AppMsg> {
    QUEUE.with(|q| q.borrow_mut().drain(..).collect())
}

unsafe extern "system" fn msg_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            let ev = (lp.0 & 0xffff) as u32;
            match ev {
                WM_CONTEXTMENU | WM_RBUTTONUP => post(AppMsg::TrayRight),
                0x0400 /* NIN_SELECT */ | 0x0401 /* NIN_KEYSELECT */ | WM_LBUTTONUP => post(AppMsg::TrayLeft),
                _ => {}
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            post(AppMsg::Hotkey(wp.0 as i32));
            LRESULT(0)
        }
        WM_APP_SHOW => {
            post(AppMsg::ShowSettings);
            LRESULT(0)
        }
        WM_APP_POPUP => LRESULT(0),
        0x02B1 /* WM_WTSSESSION_CHANGE */ => {
            match wp.0 {
                7 => post(AppMsg::Locked(true)),
                8 => post(AppMsg::Locked(false)),
                _ => {}
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            match wp.0 as u32 {
                4 /* PBT_APMSUSPEND */ => post(AppMsg::Suspended(true)),
                7 | 0x12 /* resume */ => post(AppMsg::Suspended(false)),
                0xA /* PBT_APMPOWERSTATUSCHANGE */ => post(AppMsg::PowerChanged),
                0x8013 /* PBT_POWERSETTINGCHANGE */ => {
                    let s = &*(lp.0 as *const POWERBROADCAST_SETTING);
                    let data = *s.Data.as_ptr();
                    if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                        post(AppMsg::DisplayOn(data != 0));
                    } else if s.PowerSetting == GUID_POWER_SAVING_STATUS {
                        post(AppMsg::PowerChanged);
                    }
                }
                _ => {}
            }
            LRESULT(1)
        }
        WM_DISPLAYCHANGE => {
            post(AppMsg::DisplayChanged);
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            post(AppMsg::SettingChange);
            LRESULT(0)
        }
        WM_ENDSESSION => {
            if wp.0 != 0 {
                post(AppMsg::EndSession);
            }
            LRESULT(0)
        }
        _ => {
            let tc = TASKBAR_CREATED.load(Ordering::Relaxed);
            if tc != 0 && msg == tc {
                post(AppMsg::TaskbarCreated);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }
}

fn create_message_window() -> windows::core::Result<HWND> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let class = WStr::new(system::MSG_WINDOW_CLASS);
        let wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(msg_wndproc), hInstance: hinst.into(), lpszClassName: class.pcwstr(), ..Default::default() };
        RegisterClassExW(&wc);
        // A hidden top-level window (not message-only) so we receive
        // broadcasts such as WM_DISPLAYCHANGE and TaskbarCreated.
        let title = WStr::new("Snowfall");
        let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, class.pcwstr(), title.pcwstr(), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst.into()), None)?;
        let tc = WStr::new("TaskbarCreated");
        TASKBAR_CREATED.store(RegisterWindowMessageW(tc.pcwstr()), Ordering::Relaxed);
        Ok(hwnd)
    }
}

pub struct App {
    opts: Options,
    assets: Assets,
    msg_hwnd: HWND,
    gfx: Gfx,
    store: ImageStore,
    atlas: u32,
    engine: Engine,
    overlays: Vec<Overlay>,
    tracker: Tracker,
    /// Buttons and panels inside apps that hold snow (opt-in).
    controls: AppControls,
    tray: Option<Tray>,
    audio: Option<AudioOut>,
    cpu: system::CpuMeter,
    heavy_samples: u32,
    last_frame: f64,
    next_frame: f64,
    last_power: f64,
    last_cpu: f64,
    last_fullscreen: f64,
    last_topmost: f64,
    grab_overlay: Option<usize>,
    started: f64,
    bench: Option<snowfall_core::cli::Bench>,
    pub settings: Option<crate::settings_window::SettingsWindow>,
    pub dock: Option<crate::dock::Dock>,
    /// Results from popup threads (menus, dialogs, wallpaper changes).
    popups: Mailbox<Popup>,
    /// A tray or snowman menu is open (only one at a time).
    menu_open: bool,
    /// The snowman menu being shown, to apply its answer.
    context_menu: Option<ContextMenu>,
    dialogs: Serial<DialogReq>,
    /// Thread of the dialog that is up, to bring it forward when asked again.
    dialog_thread: Option<UiThread>,
    /// Wallpaper changes, one at a time: confirmation, then the change.
    wallpaper_ops: Serial<WallpaperOp>,
    quit: bool,
}

impl App {
    pub fn new(opts: Options, assets: Assets) -> windows::core::Result<Self> {
        let msg_hwnd = create_message_window()?;
        let config_path = config_dir().join("config.json");
        let mut cfg = if opts.fresh_config { Config::default() } else { Config::load(&config_path) };
        cfg.general.start_with_system = system::startup_enabled();
        let gfx = Gfx::new()?;
        let mut store = ImageStore::default();
        let atlas_id = store.add(&atlas::build_atlas());
        let seed = (now() * 1e6) as u64 ^ std::process::id() as u64;
        let mut engine = Engine::new(cfg, if opts.no_save { None } else { Some(config_path) }, seed);
        opts.apply(&mut engine);
        let tracker = Tracker::new();
        let icon = system::app_icon(32).unwrap_or_else(|| unsafe { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() });
        let tray = if opts.no_tray { None } else { Some(Tray::new(msg_hwnd, icon)) };
        unsafe {
            let _ = WTSRegisterSessionNotification(msg_hwnd, NOTIFY_FOR_THIS_SESSION);
            let _ = RegisterPowerSettingNotification(HANDLE(msg_hwnd.0), &GUID_CONSOLE_DISPLAY_STATE as *const GUID, REGISTER_NOTIFICATION_FLAGS(0));
            let _ = RegisterPowerSettingNotification(HANDLE(msg_hwnd.0), &GUID_POWER_SAVING_STATUS as *const GUID, REGISTER_NOTIFICATION_FLAGS(0));
        }
        let opts_bench = opts.bench_seconds.map(snowfall_core::cli::Bench::new);
        let mut app = App {
            opts,
            assets,
            msg_hwnd,
            gfx,
            store,
            atlas: atlas_id,
            engine,
            overlays: Vec::new(),
            tracker,
            controls: AppControls::new(),
            tray,
            audio: None,
            cpu: system::CpuMeter::default(),
            heavy_samples: 0,
            last_frame: now(),
            next_frame: now(),
            last_power: -100.0,
            last_cpu: -100.0,
            last_fullscreen: -100.0,
            last_topmost: 0.0,
            grab_overlay: None,
            started: now(),
            bench: opts_bench,
            settings: None,
            dock: None,
            popups: Mailbox::new(Some(msg_hwnd), WM_APP_POPUP),
            menu_open: false,
            context_menu: None,
            dialogs: Serial::new(),
            dialog_thread: None,
            wallpaper_ops: Serial::new(),
            quit: false,
        };
        app.rebuild_monitors();
        app.register_hotkeys();
        app.sync_audio();
        if app.engine.cfg.dock.enabled {
            app.set_dock(true);
        }
        if !app.engine.cfg.general.first_run_done && !app.opts.autostart && !app.opts.bench_seconds.is_some() {
            let mut c = app.engine.cfg.clone();
            c.general.first_run_done = true;
            app.engine.set_config(c);
            app.engine.world.hint("Welcome to Snowfall! Right-click the snowflake in the tray for options.", None, 7.0);
            if let Some(t) = &app.tray {
                t.notify("Snowfall is running", "Snow is falling on your desktop. Find Snowfall in the notification area.");
            }
        }
        logf!("Snowfall started: {} monitor(s)", app.overlays.len());
        Ok(app)
    }

    fn register_hotkeys(&mut self) {
        let ok1 = system::register_hotkey(self.msg_hwnd, HOTKEY_TOGGLE, &self.engine.cfg.interaction.toggle_hotkey);
        let ok2 = system::register_hotkey(self.msg_hwnd, HOTKEY_PLOW, &self.engine.cfg.interaction.plow_hotkey);
        let up = snowfall_core::config::Hotkey { ctrl: true, alt: true, shift: false, win: false, key: "Up".into() };
        let down = snowfall_core::config::Hotkey { key: "Down".into(), ..up.clone() };
        system::register_hotkey(self.msg_hwnd, HOTKEY_WARMER, &up);
        system::register_hotkey(self.msg_hwnd, HOTKEY_COLDER, &down);
        if !ok1 || !ok2 {
            logf!("hotkey registration: toggle={ok1} plow={ok2}");
        }
    }

    fn rebuild_monitors(&mut self) {
        let mons = crate::monitors::enumerate();
        let infos: Vec<_> = mons.iter().map(|m| m.info).collect();
        // Reuse overlays where possible.
        let mut old = std::mem::take(&mut self.overlays);
        for info in infos.iter() {
            if let Some(i) = old.iter().position(|o| o.mon.id == info.id) {
                let mut o = old.remove(i);
                if let Err(e) = o.set_monitor(&self.gfx, *info) {
                    logf!("overlay resize failed: {e:?}");
                }
                self.overlays.push(o);
            } else {
                match Overlay::new(&self.gfx, *info) {
                    Ok(o) => self.overlays.push(o),
                    Err(e) => logf!("overlay creation failed: {e:?}"),
                }
            }
        }
        drop(old);
        self.engine.set_monitors(&infos);
        tracker::invalidate();
    }

    fn recover_device(&mut self) {
        logf!("graphics device lost; recreating");
        match Gfx::new() {
            Ok(g) => {
                self.gfx = g;
                for o in self.overlays.iter_mut() {
                    if let Err(e) = o.attach(&self.gfx) {
                        logf!("overlay re-attach failed: {e:?}");
                    }
                }
                if let Some(s) = self.settings.as_mut() {
                    s.attach(&self.gfx);
                }
                if let Some(d) = self.dock.as_mut() {
                    d.attach(&self.gfx);
                }
            }
            Err(e) => {
                logf!("device recreation failed: {e:?}");
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        }
    }

    fn sync_audio(&mut self) {
        let want = self.engine.cfg.audio.enabled;
        if want && self.audio.is_none() {
            let synth = snowfall_core::audio::shared(SAMPLE_RATE, self.engine.cfg.audio.clone());
            self.engine.audio = Some(synth.clone());
            self.audio = Some(AudioOut::start(synth));
        } else if !want && self.audio.is_some() {
            self.audio = None;
            self.engine.audio = None;
        }
    }

    pub fn set_dock(&mut self, on: bool) {
        if on && self.dock.is_none() {
            match crate::dock::Dock::new(&self.gfx, &mut self.engine) {
                Ok(d) => {
                    self.tracker.own_surfaces.retain(|(_, k)| *k != snowfall_core::surfaces::SurfaceKind::Dock);
                    self.tracker.own_surfaces.push((d.surface_hwnd(), snowfall_core::surfaces::SurfaceKind::Dock));
                    self.dock = Some(d);
                    self.engine.dock_visible = true;
                }
                Err(e) => logf!("dock failed: {e:?}"),
            }
        } else if !on {
            if let Some(d) = self.dock.take() {
                let h = d.surface_hwnd();
                self.tracker.own_surfaces.retain(|(x, _)| *x != h);
            }
            self.engine.dock_visible = false;
        }
        tracker::invalidate();
    }

    pub fn open_settings(&mut self) {
        if let Some(s) = &self.settings {
            s.focus();
            return;
        }
        match crate::settings_window::SettingsWindow::open(&self.gfx, &self.assets, &mut self.store) {
            Ok(s) => {
                self.tracker.own_surfaces.push((s.hwnd.0 as isize, snowfall_core::surfaces::SurfaceKind::Window));
                self.settings = Some(s);
                tracker::invalidate();
            }
            Err(e) => logf!("settings window failed: {e:?}"),
        }
    }

    /// Moving the pointer is harmless right now: it is visible, no mouse
    /// button is held and the snow is showing on that monitor (no
    /// full-screen app). Only mouse buttons are read, never keys.
    fn pointer_free(&self, p: Vec2) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};
        unsafe {
            let mut ci = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
            if GetCursorInfo(&mut ci).is_err() || ci.flags.0 & CURSOR_SHOWING.0 == 0 {
                return false;
            }
            for b in [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON] {
                if (GetAsyncKeyState(b.0 as i32) as u16) & 0x8000 != 0 {
                    return false;
                }
            }
        }
        self.overlays.iter().any(|o| o.shown && o.mon.rect.contains(p))
    }

    fn cursor(&self) -> Option<Vec2> {
        let mut p = POINT::default();
        unsafe {
            if GetCursorPos(&mut p).is_ok() {
                return Some(Vec2::new(p.x as f32, p.y as f32));
            }
        }
        None
    }

    fn handle_msg(&mut self, m: AppMsg) -> bool {
        match m {
            AppMsg::MouseDown => {
                if let Some(p) = self.cursor() {
                    if self.engine.mouse_down(p) {
                        self.grab_overlay = self.overlays.iter().position(|o| o.mon.rect.contains(p));
                    }
                }
            }
            AppMsg::MouseUp => {
                if self.engine.pointer_captured() {
                    self.engine.mouse_up();
                }
                self.grab_overlay = None;
            }
            AppMsg::RightClick => self.show_context_menu(),
            AppMsg::DisplayChanged | AppMsg::SettingChange => {
                self.rebuild_monitors();
                if let Some(d) = self.dock.as_mut() {
                    d.reposition();
                }
            }
            AppMsg::TrayLeft => self.open_settings(),
            AppMsg::TrayRight => self.show_tray_menu(),
            AppMsg::Hotkey(HOTKEY_TOGGLE) => self.engine.command(Command::ToggleInteractive),
            AppMsg::Hotkey(HOTKEY_PLOW) => self.engine.command(Command::SendPlow),
            AppMsg::Hotkey(HOTKEY_WARMER) => self.engine.command(Command::Warmer),
            AppMsg::Hotkey(HOTKEY_COLDER) => self.engine.command(Command::Colder),
            AppMsg::Hotkey(_) => {}
            AppMsg::Locked(l) => self.engine.env.session_locked = l,
            AppMsg::Suspended(s) => {
                self.engine.env.suspended = s;
                if !s {
                    self.rebuild_monitors();
                    self.last_frame = now();
                }
            }
            AppMsg::DisplayOn(on) => self.engine.env.display_off = !on,
            AppMsg::PowerChanged => self.last_power = -100.0,
            AppMsg::ShowSettings => self.open_settings(),
            AppMsg::TaskbarCreated => {
                if let Some(t) = self.tray.as_mut() {
                    t.add();
                }
                tracker::invalidate();
            }
            AppMsg::EndSession => {
                self.engine.save_now();
                return false;
            }
        }
        true
    }

    // ------------------------------------------------------------ popups

    /// A tray or snowman menu, or a dialog, is open.
    fn popup_open(&self) -> bool {
        self.menu_open || self.dialogs.busy()
    }

    fn cursor_px(&self) -> (i32, i32) {
        self.cursor().map(|p| (p.x.round() as i32, p.y.round() as i32)).unwrap_or((0, 0))
    }

    /// Open the tray menu on its own thread (see `tray::popup_menu_async`).
    fn show_tray_menu(&mut self) {
        if self.menu_open || self.tray.is_none() {
            return;
        }
        let s = MenuState {
            snowing: self.engine.cfg.snowing,
            weather: self.engine.cfg.weather,
            interactive: self.engine.world.interactive,
            dock: self.engine.cfg.dock.enabled,
            startup: self.engine.cfg.general.start_with_system,
            wallpaper_applied: self.engine.cfg.wallpaper.applied,
            hotkey: self.engine.cfg.interaction.toggle_hotkey.label(),
            temperature: self.engine.world.temperature(),
            dog: self.engine.cfg.dog.clone(),
        };
        let post = self.popups.poster();
        self.menu_open = tray::popup_menu_async(tray::menu_items(&s), self.cursor_px(), move |id| post.post(Popup::TrayMenu(id))).is_some();
    }

    /// Open the menu for what is under the pointer, if anything: the dog's
    /// menu on the dog, the dressing-up menu on a snowman.
    fn show_context_menu(&mut self) {
        if self.menu_open {
            return;
        }
        let Some(p) = self.cursor() else { return };
        let Some(menu) = self.engine.context_menu(p) else { return };
        let post = self.popups.poster();
        if tray::popup_menu_async(menu.items.clone(), self.cursor_px(), move |id| post.post(Popup::ContextMenu(id))).is_some() {
            self.menu_open = true;
            self.context_menu = Some(menu);
        }
    }

    fn handle_popup(&mut self, p: Popup) {
        match p {
            Popup::TrayMenu(id) => {
                self.menu_open = false;
                if let Some(cmd) = tray::command_for(id) {
                    self.engine.command(cmd);
                }
            }
            Popup::ContextMenu(id) => {
                self.menu_open = false;
                // The snowman may have melted meanwhile; apply_menu then does nothing
                // (the dog's menu just asks the dog, if it is still there).
                if let Some(menu) = self.context_menu.take() {
                    self.engine.apply_menu(&menu, id);
                }
            }
            Popup::Dialog { req, yes, file } => {
                self.dialogs.finish();
                self.dialog_thread = None;
                self.dialog_closed(req, yes, file);
                self.show_next_dialog();
            }
            Popup::Wallpaper(outcome) => {
                self.wallpaper_done(outcome);
                self.wallpaper_ops.finish();
                self.pump_wallpaper();
            }
        }
    }

    /// Show a dialog on a popup thread, after any that are already up or
    /// waiting. Asking for one that is already up brings it to the front.
    fn ask(&mut self, req: DialogReq) {
        if self.dialogs.push(req) {
            self.show_next_dialog();
        } else if let Some(t) = &self.dialog_thread {
            t.bring_to_front();
        }
    }

    fn show_next_dialog(&mut self) {
        while let Some(req) = self.dialogs.start_next() {
            // Owned by the settings window when it is open, which keeps the
            // dialog above it and disables it meanwhile.
            let owner = self.settings.as_ref().map(|s| s.hwnd);
            let post = self.popups.poster();
            let r = req.clone();
            let thread = match &req {
                DialogReq::Confirm(p) => {
                    let (title, text) = p.title_text();
                    system::confirm_async(owner, title, text, move |yes| post.post(Popup::Dialog { req: r, yes, file: None }))
                }
                DialogReq::Info(text) => system::info_async(owner, "Snowfall", text, move || post.post(Popup::Dialog { req: r, yes: false, file: None })),
                DialogReq::PickDockApp => system::pick_app_file_async(owner, move |file| post.post(Popup::Dialog { req: r, yes: file.is_some(), file })),
            };
            if thread.is_some() {
                self.dialog_thread = thread;
                return;
            }
            // No thread for it: treat it as cancelled and go on.
            self.dialogs.finish();
            self.dialog_closed(req, false, None);
        }
    }

    fn dialog_closed(&mut self, req: DialogReq, yes: bool, file: Option<String>) {
        match req {
            DialogReq::Confirm(Prompt::ApplyWallpaper) => {
                if !(yes && self.start_wallpaper_job(WallpaperOp::Apply)) {
                    self.wallpaper_ops.finish();
                    self.pump_wallpaper();
                }
            }
            DialogReq::Confirm(Prompt::ResetSettings) => {
                if yes {
                    crate::settings_window::reset_settings(&mut self.engine);
                }
            }
            DialogReq::PickDockApp => {
                if let Some(path) = file {
                    crate::settings_window::add_dock_app(&mut self.engine, path);
                }
            }
            DialogReq::Info(_) => {}
        }
    }

    fn request_wallpaper(&mut self, op: WallpaperOp) {
        if self.wallpaper_ops.push(op) {
            self.pump_wallpaper();
        } else if let Some(t) = &self.dialog_thread {
            t.bring_to_front();
        }
    }

    /// Start the next wallpaper change if none is in progress. Applying
    /// asks first; the change itself then runs on a popup thread.
    fn pump_wallpaper(&mut self) {
        while let Some(op) = self.wallpaper_ops.start_next() {
            match op {
                WallpaperOp::Apply => {
                    self.ask(DialogReq::Confirm(Prompt::ApplyWallpaper));
                    return;
                }
                WallpaperOp::Restore => {
                    if self.engine.cfg.wallpaper.applied && self.start_wallpaper_job(WallpaperOp::Restore) {
                        return;
                    }
                    self.wallpaper_ops.finish();
                }
            }
        }
    }

    /// The wallpaper calls wait for Explorer (up to seconds), so they run
    /// on a popup thread with their own COM apartment.
    fn start_wallpaper_job(&mut self, op: WallpaperOp) -> bool {
        let state = self.engine.cfg.wallpaper.clone();
        let post = self.popups.poster();
        let spawned = match op {
            WallpaperOp::Apply => {
                let Some(wp) = snowfall_core::wallpapers::pick(self.assets.wallpapers, self.engine.cfg.wallpaper_choice) else { return false };
                UiThread::spawn("snowfall-wallpaper", true, move || post.post(Popup::Wallpaper(apply_wallpaper_job(state, wp))))
            }
            WallpaperOp::Restore => UiThread::spawn("snowfall-wallpaper", true, move || post.post(Popup::Wallpaper(restore_wallpaper_job(state)))),
        };
        spawned.is_some()
    }

    fn wallpaper_done(&mut self, outcome: WallpaperOutcome) {
        match outcome {
            WallpaperOutcome::Applied(state) => {
                let mut c = self.engine.cfg.clone();
                c.wallpaper = state;
                self.engine.set_config(c);
                self.engine.save_now();
            }
            WallpaperOutcome::Restored => {
                let mut c = self.engine.cfg.clone();
                c.wallpaper.applied = false;
                self.engine.set_config(c);
                self.engine.save_now();
            }
            WallpaperOutcome::Failed(msg) => self.ask(DialogReq::Info(msg.to_owned())),
        }
    }

    fn handle_requests(&mut self) -> bool {
        let reqs = std::mem::take(&mut self.engine.requests);
        for r in reqs {
            match r {
                Request::Exit => return false,
                Request::OpenSettings => self.open_settings(),
                Request::SetStartup(on) => {
                    if !system::set_startup(on) {
                        self.ask(DialogReq::Info("Snowfall could not change the startup setting.".to_owned()));
                    }
                    self.engine.startup_changed(system::startup_enabled());
                }
                Request::ApplyWallpaper => self.request_wallpaper(WallpaperOp::Apply),
                Request::RestoreWallpaper => self.request_wallpaper(WallpaperOp::Restore),
                Request::DockChanged(on) => self.set_dock(on),
                Request::InteractiveChanged(on) => {
                    if let Some(t) = &self.tray {
                        t.set_tip(if on { "Snowfall: interactive mode" } else { "Snowfall" });
                    }
                    if !on {
                        HOT_CURSOR.store(false, Ordering::Relaxed);
                        for o in self.overlays.iter_mut() {
                            o.set_input(false);
                        }
                    }
                }
                Request::ConfigChanged => {
                    self.sync_audio();
                    self.register_hotkeys();
                    if let Some(d) = self.dock.as_mut() {
                        d.config_changed(&self.engine.cfg);
                    }
                }
            }
        }
        true
    }

    /// Poll slow-changing environment state.
    fn poll_environment(&mut self, t: f64) {
        if t - self.last_power > 5.0 {
            self.last_power = t;
            let p = system::power_state();
            self.engine.env.on_battery = p.on_battery;
            self.engine.env.battery_saver = p.battery_saver;
        }
        if t - self.last_cpu > 2.0 {
            self.last_cpu = t;
            self.cpu.sample();
            self.engine.perf.cpu_percent = self.cpu.process * 100.0;
            if self.cpu.system > 0.9 {
                self.heavy_samples += 1;
            } else if self.cpu.system < 0.7 {
                self.heavy_samples = 0;
            }
            self.engine.env.heavy_load = self.heavy_samples >= 3;
        }
        if t - self.last_fullscreen > 0.5 {
            self.last_fullscreen = t;
            let rects: Vec<Rect> = self.overlays.iter().map(|o| o.mon.rect).collect();
            let full = if self.engine.cfg.performance.pause_on_fullscreen && !self.opts.ignore_fullscreen { self.tracker.fullscreen_rects(&rects) } else { Vec::new() };
            self.engine.env.fullscreen_monitors.clear();
            for o in self.overlays.iter_mut() {
                let hide = full.contains(&o.mon.rect);
                if hide {
                    self.engine.env.fullscreen_monitors.push(o.mon.id);
                }
                o.show(!hide);
            }
        }
        // One of our menus opened above the snow; keep it there until it
        // closes (a foreground change stays pending until then).
        if !self.menu_open && (self.tracker.foreground_changed || t - self.last_topmost > 3.0) {
            self.tracker.foreground_changed = false;
            self.last_topmost = t;
            for o in self.overlays.iter() {
                o.bring_to_top();
            }
            if let Some(d) = &self.dock {
                d.bring_to_top();
            }
        }
    }

    fn frame(&mut self) {
        let t0 = now();
        let dt = (t0 - self.last_frame).clamp(0.0, 0.1) as f32;
        let interval = (t0 - self.last_frame) as f32 * 1000.0;
        self.last_frame = t0;

        let windows_changed = self.tracker.refresh(t0);
        let ph = &self.engine.cfg.physics;
        let on = ph.snow_on_app_controls && ph.accumulate_on_windows;
        let hidden: Vec<Rect> = if on { self.overlays.iter().filter(|o| !o.shown).map(|o| o.mon.rect).collect() } else { Vec::new() };
        let controls_changed = self.controls.update(on, t0, &self.tracker.windows, &self.tracker.own_surfaces, &hidden);
        if windows_changed || controls_changed {
            let list = self.controls.merge(&self.tracker.windows);
            self.engine.sync_windows(&list);
            self.engine.wake();
        }
        self.poll_environment(t0);
        let cursor = self.cursor();
        // The dog leaves the pointer alone while the user works a menu or dialog.
        let free = !self.popup_open() && cursor.map(|p| self.pointer_free(p)).unwrap_or(false);
        self.engine.set_cursor_free(free);
        let ts = now();
        self.engine.update(dt, cursor);
        self.engine.perf.sim_ms = ((now() - ts) * 1000.0) as f32;
        // The dog is playing with the pointer: it goes where the dog carries it.
        if let Some(p) = self.engine.cursor_request() {
            unsafe {
                let _ = SetCursorPos(p.x.round() as i32, p.y.round() as i32);
            }
        }

        // Interactive mode (or the pet dog under the pointer): only grab the
        // mouse where there is something to grab; clicks pass through elsewhere.
        if self.engine.world.interactive || self.engine.world.dog.is_some() || !self.engine.world.bodies.is_empty() {
            let grabbing = self.engine.pointer_captured();
            let hot = cursor.map(|p| self.engine.interactive_at(p)).unwrap_or(false) || grabbing;
            HOT_CURSOR.store(hot, Ordering::Relaxed);
            for (i, o) in self.overlays.iter_mut().enumerate() {
                let on_this = cursor.map(|p| o.mon.rect.contains(p)).unwrap_or(false);
                o.set_input((hot && on_this) || (grabbing && self.grab_overlay == Some(i)));
            }
        } else if HOT_CURSOR.load(Ordering::Relaxed) || self.overlays.iter().any(|o| o.input) {
            HOT_CURSOR.store(false, Ordering::Relaxed);
            for o in self.overlays.iter_mut() {
                o.set_input(false);
            }
        }

        let tr = now();
        let atlas = self.atlas;
        for o in self.overlays.iter_mut() {
            if !o.shown {
                continue;
            }
            let view = o.mon.rect;
            let engine = &mut self.engine;
            o.render(&mut self.gfx, &self.store, |c| engine.render(c, view, atlas));
        }
        self.engine.perf.render_ms = ((now() - tr) * 1000.0) as f32;

        let mut deferred = Vec::new();
        if let Some(s) = self.settings.as_mut() {
            if !s.frame(&mut self.gfx, &mut self.store, &mut self.engine, atlas) {
                let h = s.hwnd.0 as isize;
                self.tracker.own_surfaces.retain(|(x, _)| *x != h);
                self.settings = None;
                tracker::invalidate();
            } else {
                deferred = std::mem::take(&mut s.deferred);
            }
        }
        for a in deferred {
            match a {
                UiAction::ResetSettings => self.ask(DialogReq::Confirm(Prompt::ResetSettings)),
                UiAction::AddDockApp => self.ask(DialogReq::PickDockApp),
                _ => {}
            }
        }
        if let Some(d) = self.dock.as_mut() {
            d.frame(&mut self.gfx, &mut self.store, &mut self.engine, atlas, dt);
        }

        if self.gfx.lost {
            self.recover_device();
        }
        let cpu_ms = ((now() - t0) * 1000.0) as f32;
        self.engine.perf.record(cpu_ms, interval);

        if let Some(b) = self.bench.as_mut() {
            if b.sample(now() - self.started, &self.engine) {
                self.engine.requests.push(Request::Exit);
            }
        }
    }

    /// Dispatch the pending window messages. Dispatching can enter a modal
    /// loop that Windows runs (moving or resizing the settings window);
    /// `MODAL_APP` lets [`modal_tick`] keep frames going from inside it.
    fn pump_messages(&mut self) {
        let mut quit = false;
        let me: *mut App = self;
        MODAL_APP.with(|c| c.set(me));
        // Nothing below may touch `self` until MODAL_APP is cleared again.
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    quit = true;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        MODAL_APP.with(|c| c.set(std::ptr::null_mut()));
        if quit {
            self.quit = true;
        }
    }

    /// One turn of the main loop after the message pump: queued window
    /// events, popup results, engine requests and, when due, a frame.
    /// Also run from [`modal_tick`]. False once the app should quit.
    fn step(&mut self) -> bool {
        for m in take_msgs() {
            if !self.handle_msg(m) {
                self.quit = true;
            }
        }
        while let Some(p) = self.popups.try_recv() {
            self.handle_popup(p);
        }
        if !self.handle_requests() {
            self.quit = true;
        }
        if self.quit {
            return false;
        }
        let t = now();
        let period = 1.0 / self.engine.target_fps().max(1) as f64;
        if self.engine.should_run() && t >= self.next_frame {
            self.frame();
            self.next_frame += period;
            if self.next_frame < t {
                self.next_frame = t + period * 0.5;
            }
        } else if !self.engine.should_run() {
            self.next_frame = t;
            self.last_frame = t;
        }
        true
    }

    pub fn run(&mut self) -> i32 {
        let timer = unsafe { CreateWaitableTimerExW(None, PCWSTR::null(), CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0).ok() };
        while !self.quit {
            let t = now();
            let active = self.engine.should_run();
            let wait_ms = if active {
                let until = (self.next_frame - t).max(0.0);
                if let Some(timer) = timer {
                    let due = -((until * 1e7) as i64).max(1);
                    unsafe {
                        let _ = SetWaitableTimer(timer, &due, 0, None, None, false);
                    }
                }
                ((until * 1000.0).ceil() as u32).saturating_add(2)
            } else {
                INFINITE
            };
            unsafe {
                let handles: Vec<HANDLE> = if active { timer.into_iter().collect() } else { Vec::new() };
                MsgWaitForMultipleObjectsEx(if handles.is_empty() { None } else { Some(&handles) }, wait_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
            self.pump_messages();
            if !self.step() {
                break;
            }
        }
        self.engine.save_now();
        if let Some(t) = timer {
            unsafe {
                let _ = CloseHandle(t);
            }
        }
        if let Some(b) = &self.bench {
            let mons = self
                .overlays
                .iter()
                .map(|o| format!("{}x{}@{:.0}%{}", o.mon.rect.w, o.mon.rect.h, o.mon.scale * 100.0, if o.shown { "" } else { " (snow hidden: fullscreen app)" }))
                .collect::<Vec<_>>()
                .join(", ");
            let report = b.report(&mons, &self.engine);
            let path = crate::util::local_dir().join("bench.txt");
            let _ = std::fs::write(&path, &report);
            println!("{report}");
        }
        logf!("Snowfall exiting");
        0
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.settings = None;
        self.dock = None;
        self.overlays.clear();
        self.tray = None;
        self.audio = None;
        unsafe {
            let _ = DestroyWindow(self.msg_hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serial_runs_one_at_a_time_in_order() {
        let mut s = Serial::new();
        assert!(s.push(DialogReq::Confirm(Prompt::ApplyWallpaper)));
        assert!(s.push(DialogReq::Info("a".into())));
        assert!(!s.busy());
        assert_eq!(s.start_next(), Some(DialogReq::Confirm(Prompt::ApplyWallpaper)));
        assert!(s.busy());
        assert_eq!(s.start_next(), None, "nothing else starts while one is up");
        s.finish();
        assert_eq!(s.start_next(), Some(DialogReq::Info("a".into())));
        s.finish();
        assert_eq!(s.start_next(), None);
        assert!(!s.busy());
    }

    #[test]
    fn serial_ignores_repeats_of_running_or_waiting_requests() {
        let mut s = Serial::new();
        assert!(s.push(WallpaperOp::Apply));
        assert_eq!(s.start_next(), Some(WallpaperOp::Apply));
        assert!(!s.push(WallpaperOp::Apply), "already running");
        assert!(s.push(WallpaperOp::Restore));
        assert!(!s.push(WallpaperOp::Restore), "already waiting");
        s.finish();
        assert!(s.push(WallpaperOp::Apply), "may run again once finished");
        assert_eq!(s.start_next(), Some(WallpaperOp::Restore));
        s.finish();
        assert_eq!(s.start_next(), Some(WallpaperOp::Apply));
    }
}
