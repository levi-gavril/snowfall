//! The settings window: a Win32 window with the Windows 11 Mica backdrop,
//! rendering the shared settings UI with Direct2D via DirectComposition.

use crate::gfx::{Affine, D2DCanvas, Gfx, ImageStore};
use crate::util::{local_dir, now, WStr};
use crate::{system, Assets};
use snowfall_core::config::{Config, Theme as ThemePref};
use snowfall_core::engine::Engine;
use snowfall_core::math::Vec2;
use snowfall_core::ui::settings::{draw_settings, LiveStats, Preview, SettingsCtx, UiAction};
use snowfall_core::ui::{Input, Theme, UiState};
use std::cell::RefCell;
use std::sync::Once;
use windows::core::{Result, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, ID2D1Image};
use windows::Win32::Graphics::DirectComposition::{IDCompositionTarget, IDCompositionVisual};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;
use windows::Win32::Graphics::Dxgi::{IDXGISwapChain1, DXGI_PRESENT, DXGI_SWAP_CHAIN_FLAG};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "SnowfallSettings";
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Timer that keeps frames coming while Windows runs a modal loop for this
/// window (moving or resizing it, or its system menu).
const MODAL_TIMER: usize = 1;

#[derive(Default)]
struct Events {
    mouse: Option<(i32, i32)>,
    left: bool,
    down: bool,
    pressed: bool,
    released: bool,
    wheel: f32,
    resized: bool,
    closed: bool,
    dpi: Option<u32>,
}

thread_local! {
    static EV: RefCell<Events> = RefCell::new(Events::default());
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let x = (lp.0 & 0xffff) as i16 as i32;
    let y = ((lp.0 >> 16) & 0xffff) as i16 as i32;
    match msg {
        WM_MOUSEMOVE => {
            EV.with(|e| {
                let mut e = e.borrow_mut();
                if e.mouse.is_none() {
                    let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut tme);
                }
                e.mouse = Some((x, y));
                e.left = false;
            });
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            EV.with(|e| {
                let mut e = e.borrow_mut();
                e.left = true;
                e.mouse = None;
            });
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            EV.with(|e| {
                let mut e = e.borrow_mut();
                e.mouse = Some((x, y));
                e.down = true;
                e.pressed = true;
            });
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            EV.with(|e| {
                let mut e = e.borrow_mut();
                e.mouse = Some((x, y));
                e.down = false;
                e.released = true;
            });
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let d = ((wp.0 >> 16) & 0xffff) as i16 as f32 / 120.0;
            EV.with(|e| e.borrow_mut().wheel += d);
            LRESULT(0)
        }
        WM_SIZE => {
            EV.with(|e| e.borrow_mut().resized = true);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let r = &*(lp.0 as *const RECT);
            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            EV.with(|e| {
                let mut e = e.borrow_mut();
                e.dpi = Some((wp.0 & 0xffff) as u32);
                e.resized = true;
            });
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lp.0 as *mut MINMAXINFO);
            let s = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
            mmi.ptMinTrackSize = POINT { x: (880.0 * s) as i32, y: (600.0 * s) as i32 };
            LRESULT(0)
        }
        WM_CLOSE => {
            EV.with(|e| e.borrow_mut().closed = true);
            LRESULT(0)
        }
        // Dragging or resizing the window (and its system menu) runs a
        // modal loop inside DefWindowProc, so the app's own loop stops.
        // That loop still dispatches timer messages; each tick runs the
        // app's frame loop once (see app::modal_tick).
        WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => {
            SetTimer(Some(hwnd), MODAL_TIMER, USER_TIMER_MINIMUM, None);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_EXITSIZEMOVE | WM_EXITMENULOOP => {
            let _ = KillTimer(Some(hwnd), MODAL_TIMER);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_TIMER if wp.0 == MODAL_TIMER => {
            crate::app::modal_tick();
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let _ = windows::Win32::Graphics::Gdi::ValidateRect(Some(hwnd), None);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let name = WStr::new(CLASS);
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: name.pcwstr(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: system::app_icon(32).unwrap_or_default(),
            hIconSm: system::app_icon(16).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassExW(&wc);
        std::mem::forget(name);
    });
}

pub struct SettingsWindow {
    pub hwnd: HWND,
    swap: Option<IDXGISwapChain1>,
    target: Option<ID2D1Bitmap1>,
    dtarget: Option<IDCompositionTarget>,
    visual: Option<IDCompositionVisual>,
    size: (u32, u32),
    scale: f32,
    ui: UiState,
    input: Input,
    preview: Preview,
    thumbs: Vec<snowfall_core::wallpapers::WallpaperView>,
    icon: Option<u32>,
    last: f64,
    dark: bool,
    last_theme_check: f64,
    mica: bool,
    /// Actions that need a dialog (reset confirmation, file picker). The
    /// app shows those on a popup thread and applies the answer with
    /// [`reset_settings`] / [`add_dock_app`].
    pub deferred: Vec<UiAction>,
}

/// Reset every setting to its default (after the user confirmed), keeping
/// the wallpaper backup and the startup entry state.
pub fn reset_settings(engine: &mut Engine) {
    let mut cfg = Config::default();
    cfg.wallpaper = engine.cfg.wallpaper.clone();
    cfg.general.start_with_system = engine.cfg.general.start_with_system;
    cfg.general.first_run_done = true;
    engine.set_config(cfg);
}

/// Pin a picked application or shortcut to the dock.
pub fn add_dock_app(engine: &mut Engine, path: String) {
    let name = std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| path.clone());
    let mut cfg = engine.cfg.clone();
    cfg.dock.pinned.get_or_insert_with(Vec::new).push(snowfall_core::config::PinnedApp { name, path });
    engine.set_config(cfg);
}

fn system_prefers_dark() -> bool {
    use windows::Win32::System::Registry::*;
    let key = WStr::new("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let val = WStr::new("AppsUseLightTheme");
    let mut data: u32 = 1;
    let mut len = 4u32;
    unsafe {
        if RegGetValueW(HKEY_CURRENT_USER, key.pcwstr(), val.pcwstr(), RRF_RT_REG_DWORD, None, Some(&mut data as *mut _ as *mut _), Some(&mut len)) != ERROR_SUCCESS {
            return true;
        }
    }
    data == 0
}

impl SettingsWindow {
    pub fn open(gfx: &Gfx, assets: &Assets, store: &mut ImageStore) -> Result<Self> {
        register();
        let hwnd = unsafe {
            let hinst = GetModuleHandleW(None)?;
            let class = WStr::new(CLASS);
            let title = WStr::new("Snowfall Settings");
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let mon = windows::Win32::Graphics::Gdi::MonitorFromPoint(pt, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY);
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = windows::Win32::UI::HiDpi::GetDpiForMonitor(mon, windows::Win32::UI::HiDpi::MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let s = dx as f32 / 96.0;
            let (w, h) = ((1140.0 * s) as i32, (800.0 * s) as i32);
            let mut mi = windows::Win32::Graphics::Gdi::MONITORINFO { cbSize: std::mem::size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32, ..Default::default() };
            let _ = windows::Win32::Graphics::Gdi::GetMonitorInfoW(mon, &mut mi);
            let wa = mi.rcWork;
            let x = wa.left + ((wa.right - wa.left) - w) / 2;
            let y = wa.top + ((wa.bottom - wa.top) - h) / 2;
            CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | WS_EX_APPWINDOW, class.pcwstr(), title.pcwstr(), WS_OVERLAPPEDWINDOW, x, y, w, h, None, None, Some(hinst.into()), None)?
        };
        let dark = system_prefers_dark();
        let mica = unsafe {
            let dm: BOOL = dark.into();
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dm as *const _ as *const _, 4);
            let backdrop = DWMSBT_MAINWINDOW;
            let ok = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop as *const _ as *const _, 4).is_ok();
            let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
            ok
        };
        let decode = |bytes: &[u8]| if bytes.is_empty() { None } else { crate::gfx::decode_image(bytes) };
        let thumbs: Vec<snowfall_core::wallpapers::WallpaperView> =
            assets.wallpapers.iter().map(|w| snowfall_core::wallpapers::WallpaperView { name: w.name, thumb: decode(w.thumb_png).map(|i| store.add(&i)), about: w.about }).collect();
        let icon = decode(assets.icon_png).map(|i| store.add(&i));
        let mut w = SettingsWindow {
            hwnd,
            swap: None,
            target: None,
            dtarget: None,
            visual: None,
            size: (0, 0),
            scale: 1.0,
            ui: UiState::default(),
            input: Input::default(),
            preview: Preview::new(),
            thumbs,
            icon,
            last: now(),
            dark,
            last_theme_check: now(),
            mica,
            deferred: Vec::new(),
        };
        EV.with(|e| *e.borrow_mut() = Events::default());
        w.attach(gfx);
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        Ok(w)
    }

    fn client_size(&self) -> (u32, u32) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        ((r.right - r.left).max(1) as u32, (r.bottom - r.top).max(1) as u32)
    }

    pub fn attach(&mut self, gfx: &Gfx) {
        self.target = None;
        self.visual = None;
        self.dtarget = None;
        self.swap = None;
        let (w, h) = self.client_size();
        let Ok(swap) = gfx.create_swapchain(w, h) else { return };
        unsafe {
            if let (Ok(t), Ok(v)) = (gfx.dcomp.CreateTargetForHwnd(self.hwnd, true), gfx.dcomp.CreateVisual()) {
                let _ = v.SetContent(&swap);
                let _ = t.SetRoot(&v);
                let _ = gfx.dcomp.Commit();
                self.dtarget = Some(t);
                self.visual = Some(v);
            }
        }
        self.target = gfx.target_for(&swap).ok();
        self.swap = Some(swap);
        self.size = (w, h);
        self.scale = unsafe { GetDpiForWindow(self.hwnd).max(96) } as f32 / 96.0;
    }

    pub fn set_page(&mut self, p: usize) {
        self.ui.set_page(p);
    }

    pub fn focus(&self) {
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    fn resize(&mut self, gfx: &Gfx) {
        let (w, h) = self.client_size();
        self.scale = unsafe { GetDpiForWindow(self.hwnd).max(96) } as f32 / 96.0;
        if (w, h) == self.size {
            return;
        }
        self.target = None;
        unsafe { gfx.ctx.SetTarget(None::<&ID2D1Image>) };
        if let Some(swap) = &self.swap {
            unsafe {
                if swap.ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0)).is_ok() {
                    self.target = gfx.target_for(swap).ok();
                    self.size = (w, h);
                }
            }
        }
    }

    /// Process input, draw, apply changes. Returns false once closed.
    pub fn frame(&mut self, gfx: &mut Gfx, store: &mut ImageStore, engine: &mut Engine, atlas: u32) -> bool {
        let ev = EV.with(|e| std::mem::take(&mut *e.borrow_mut()));
        if ev.closed {
            engine.save_now();
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
            return false;
        }
        // Carry persistent button state across frames.
        if let Some((x, y)) = ev.mouse {
            self.input.mouse = Vec2::new(x as f32 / self.scale, y as f32 / self.scale);
            self.input.mouse_valid = true;
        }
        if ev.left {
            self.input.mouse_valid = false;
        }
        if ev.pressed {
            self.input.down = true;
        }
        if ev.released {
            self.input.down = false;
        }
        self.input.pressed = ev.pressed;
        self.input.released = ev.released;
        self.input.wheel = ev.wheel;
        if ev.resized || ev.dpi.is_some() {
            self.resize(gfx);
        }
        let t = now();
        self.input.dt = (t - self.last).clamp(0.0, 0.1) as f32;
        self.last = t;
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                return true;
            }
        }
        engine.wake();

        if t - self.last_theme_check > 1.0 {
            self.last_theme_check = t;
            let dark = match engine.cfg.general.theme {
                ThemePref::System => system_prefers_dark(),
                ThemePref::Dark => true,
                ThemePref::Light => false,
            };
            if dark != self.dark {
                self.dark = dark;
                unsafe {
                    let dm: BOOL = dark.into();
                    let _ = DwmSetWindowAttribute(self.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dm as *const _ as *const _, 4);
                }
            }
        }
        let mut theme = if self.dark { Theme::dark() } else { Theme::light() };
        if !self.mica {
            // No Mica (Windows 10): paint an opaque frosted background instead.
            theme.window = if self.dark { snowfall_core::math::Color::hex(0x141a2e) } else { snowfall_core::math::Color::hex(0xeef2fb) };
        }

        self.preview.update(&engine.cfg, self.input.dt);
        let stats = LiveStats {
            fps: engine.perf.fps(),
            avg_ms: engine.perf.avg_cpu_ms(),
            p95_ms: engine.perf.p95_cpu_ms(),
            sim_ms: engine.perf.sim_ms,
            render_ms: engine.perf.render_ms,
            flakes: engine.world.flakes.len(),
            quality: engine.world.quality,
            cpu_percent: engine.perf.cpu_percent,
            snowmen: engine.world.stats().snowmen,
            snow_area: engine.world.stats().snow_area,
            water_area: engine.world.surfaces.iter().map(|s| s.water.volume()).sum(),
            temperature: engine.world.temperature(),
            interactive: engine.world.interactive,
            monitors: engine.world.monitors.len(),
        };
        let mut cfg = engine.cfg.clone();
        let mut actions = Vec::new();
        if let (Some(target), Some(swap)) = (self.target.clone(), self.swap.clone()) {
            let size = Vec2::new(self.size.0 as f32 / self.scale, self.size.1 as f32 / self.scale);
            let version = env!("CARGO_PKG_VERSION");
            let mut ctx = SettingsCtx { stats, atlas, wallpapers: &self.thumbs, icon: self.icon, version, os_name: "Windows", preview: &mut self.preview };
            unsafe {
                gfx.ctx.SetTarget(&target);
                gfx.ctx.BeginDraw();
                gfx.ctx.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
                {
                    let mut c = D2DCanvas::new(gfx, store, Affine::scale(self.scale, self.scale));
                    actions = draw_settings(&mut c, &self.input, theme, &mut self.ui, size, &mut cfg, &mut ctx);
                }
                let r = gfx.ctx.EndDraw(None, None);
                gfx.ctx.SetTarget(None::<&ID2D1Image>);
                if let Err(e) = r {
                    if e.code() == D2DERR_RECREATE_TARGET {
                        gfx.lost = true;
                    }
                }
                let _ = swap.Present(0, DXGI_PRESENT(0));
            }
        }
        if cfg != engine.cfg {
            engine.set_config(cfg);
        }
        for a in actions {
            self.handle(a, engine);
        }
        true
    }

    fn handle(&mut self, a: UiAction, engine: &mut Engine) {
        match a {
            UiAction::Command(c) => engine.command(c),
            // Modal dialogs would stop the frame loop here; the app shows
            // them on a popup thread instead.
            UiAction::AddDockApp | UiAction::ResetSettings => self.deferred.push(a),
            UiAction::ResetDockPins => {
                let mut cfg = engine.cfg.clone();
                cfg.dock.pinned = Some(crate::dock::default_pins());
                engine.set_config(cfg);
            }
            UiAction::RestoreEverything => {
                if engine.cfg.wallpaper.applied {
                    engine.command(snowfall_core::engine::Command::RestoreWallpaper);
                }
                let mut cfg = engine.cfg.clone();
                cfg.dock.enabled = false;
                engine.set_config(cfg);
                if engine.cfg.general.start_with_system {
                    engine.command(snowfall_core::engine::Command::ToggleStartup);
                }
            }
            UiAction::OpenDataFolder => {
                let dir = local_dir();
                let _ = std::fs::create_dir_all(&dir);
                let p = WStr::new(&dir.display().to_string());
                let verb = WStr::new("open");
                unsafe {
                    ShellExecuteW(Some(self.hwnd), verb.pcwstr(), p.pcwstr(), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
                }
            }
        }
    }
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        self.target = None;
        self.visual = None;
        self.dtarget = None;
        self.swap = None;
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}
