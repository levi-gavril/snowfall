//! Liquid Glass companion dock (optional, independently toggleable).
//!
//! Two topmost tool windows: a *backdrop* window shaped like the capsule
//! with the system acrylic blur (the real desktop shows through blurred),
//! and a transparent *content* window rendered with Direct2D that draws
//! the glass highlights and the icons and handles input. Explorer and the
//! Windows taskbar are never modified.

use crate::gfx::{Affine, D2DCanvas, Gfx, ImageStore};
use crate::util::{from_wide, now, WStr};
use crate::{logf, system};
use snowfall_core::canvas::{Align, Canvas, FontWeight, ImageData, Paint, Stops, TextStyle};
use snowfall_core::config::{Config, PinnedApp};
use snowfall_core::engine::Engine;
use snowfall_core::math::{approach, v2, Color, Rect, Spring, Vec2};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Once;
use windows::core::{Interface, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, ID2D1Image};
use windows::Win32::Graphics::DirectComposition::{IDCompositionTarget, IDCompositionVisual};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;
use windows::Win32::Graphics::Dxgi::{IDXGISwapChain1, DXGI_PRESENT, DXGI_SWAP_CHAIN_FLAG};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CONTENT_CLASS: &str = "SnowfallDock";
const BACKDROP_CLASS: &str = "SnowfallDockGlass";

#[derive(Default)]
struct Events {
    pressed: bool,
    released: bool,
    right: bool,
}

thread_local! {
    static EV: RefCell<Events> = RefCell::new(Events::default());
}

unsafe extern "system" fn content_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            EV.with(|e| e.borrow_mut().pressed = true);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            EV.with(|e| e.borrow_mut().released = true);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            EV.with(|e| e.borrow_mut().right = true);
            LRESULT(0)
        }
        WM_CLOSE => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn backdrop_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(-1), // HTTRANSPARENT
        WM_ERASEBKGND => {
            let hdc = HDC(wp.0 as *mut _);
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            let b = CreateSolidBrush(COLORREF(0));
            FillRect(hdc, &r, b);
            let _ = DeleteObject(b.into());
            LRESULT(1)
        }
        WM_CLOSE => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn register() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        for (name, proc_) in [(CONTENT_CLASS, content_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), (BACKDROP_CLASS, backdrop_proc)] {
            let n = WStr::new(name);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(proc_),
                hInstance: hinst.into(),
                lpszClassName: n.pcwstr(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                ..Default::default()
            };
            RegisterClassExW(&wc);
            std::mem::forget(n);
        }
    });
}

#[repr(C)]
struct AccentPolicy {
    state: u32,
    flags: u32,
    gradient: u32,
    animation: u32,
}
#[repr(C)]
struct CompositionData {
    attrib: u32,
    data: *mut std::ffi::c_void,
    size: usize,
}

/// System acrylic blur behind a window. This uses the long-standing
/// `SetWindowCompositionAttribute` export; if unavailable the dock falls
/// back to a tinted glass without blur.
fn enable_blur(hwnd: HWND) -> bool {
    unsafe {
        let user32 = WStr::new("user32.dll");
        let Ok(m) = LoadLibraryW(user32.pcwstr()) else { return false };
        let Some(f) = GetProcAddress(m, windows::core::s!("SetWindowCompositionAttribute")) else { return false };
        let f: unsafe extern "system" fn(HWND, *mut CompositionData) -> BOOL = std::mem::transmute(f);
        // Plain gaussian blur (state 3) with no tint: outside the capsule shape it
        // is indistinguishable from the desktop, inside it frosts the glass.
        let mut policy = AccentPolicy { state: 3, flags: 0, gradient: 0x00_00_00_00, animation: 0 };
        let mut data = CompositionData { attrib: 19, data: &mut policy as *mut _ as *mut _, size: std::mem::size_of::<AccentPolicy>() };
        f(hwnd, &mut data).as_bool()
    }
}

struct Item {
    name: String,
    path: String,
    pinned: bool,
    icon: Option<u32>,
    windows: Vec<HWND>,
    scale: Spring,
    bounce: f32,
    x: f32,
}

pub struct Dock {
    content: HWND,
    backdrop: HWND,
    swap: Option<IDXGISwapChain1>,
    target: Option<ID2D1Bitmap1>,
    dtarget: Option<IDCompositionTarget>,
    visual: Option<IDCompositionVisual>,
    size: (u32, u32),
    items: Vec<Item>,
    icons: HashMap<String, Option<u32>>,
    mon: Rect,
    scale: f32,
    capsule: Rect,
    backdrop_rect: Rect,
    appear: Spring,
    hide: f32,
    hover: Option<usize>,
    press: Option<(usize, Vec2)>,
    dragging: Option<usize>,
    last_scan: f64,
    input: bool,
    blur: bool,
    shimmer: f32,
}

fn pid_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if ok {
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            None
        }
    }
}

struct RunningCtx {
    out: Vec<(String, HWND)>,
    own: u32,
}

unsafe extern "system" fn enum_running(hwnd: HWND, lp: LPARAM) -> BOOL {
    let ctx = &mut *(lp.0 as *mut RunningCtx);
    if !IsWindowVisible(hwnd).as_bool() {
        return BOOL(1);
    }
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    let owner = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
    if (ex & WS_EX_TOOLWINDOW.0 != 0 && ex & WS_EX_APPWINDOW.0 == 0) || (!owner.0.is_null() && ex & WS_EX_APPWINDOW.0 == 0) {
        return BOOL(1);
    }
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
    if cloaked != 0 {
        return BOOL(1);
    }
    if GetWindowTextLengthW(hwnd) == 0 {
        return BOOL(1);
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == ctx.own {
        return BOOL(1);
    }
    if let Some(mut path) = pid_path(pid) {
        // UWP apps live inside ApplicationFrameHost; use the hosted app's process.
        if path.to_lowercase().ends_with("applicationframehost.exe") {
            let mut child_pid = 0u32;
            let core = WStr::new("Windows.UI.Core.CoreWindow");
            if let Ok(child) = FindWindowExW(Some(hwnd), None, core.pcwstr(), PCWSTR::null()) {
                GetWindowThreadProcessId(child, Some(&mut child_pid));
                if let Some(p) = pid_path(child_pid) {
                    path = p;
                }
            }
        }
        ctx.out.push((path, hwnd));
    }
    BOOL(1)
}

fn resolve_lnk(path: &str) -> Option<String> {
    if !path.to_lowercase().ends_with(".lnk") {
        return None;
    }
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = link.cast().ok()?;
        let p = WStr::new(path);
        pf.Load(p.pcwstr(), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let s = from_wide(&buf);
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

fn norm(p: &str) -> String {
    p.trim_matches('"').replace('/', "\\").to_lowercase()
}

/// Large shell icon for a file/app as premultiplied RGBA.
fn shell_icon(path: &str, size: i32) -> Option<ImageData> {
    unsafe {
        let p = WStr::new(path);
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(p.pcwstr(), None).ok()?;
        let hbm = item.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let hdc = GetDC(None);
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; (size * size * 4) as usize];
        let lines = GetDIBits(hdc, hbm, 0, size as u32, Some(buf.as_mut_ptr() as *mut _), &mut bmi, DIB_RGB_COLORS);
        ReleaseDC(None, hdc);
        let _ = DeleteObject(hbm.into());
        if lines == 0 {
            return None;
        }
        let mut any_alpha = false;
        for px in buf.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            any_alpha |= px[3] != 0;
        }
        if !any_alpha {
            for px in buf.as_chunks_mut::<4>().0 {
                px[3] = 255;
            }
        }
        Some(ImageData { width: size as u32, height: size as u32, rgba: buf })
    }
}

/// Sensible default pins that exist on this machine.
pub fn default_pins() -> Vec<PinnedApp> {
    let mut v = Vec::new();
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into());
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into());
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let cands = [
        ("File Explorer", format!("{windir}\\explorer.exe")),
        ("Microsoft Edge", format!("{pf86}\\Microsoft\\Edge\\Application\\msedge.exe")),
        ("Google Chrome", format!("{pf}\\Google\\Chrome\\Application\\chrome.exe")),
        ("Firefox", format!("{pf}\\Mozilla Firefox\\firefox.exe")),
        ("Terminal", format!("{local}\\Microsoft\\WindowsApps\\wt.exe")),
        ("Notepad", format!("{windir}\\System32\\notepad.exe")),
        ("Calculator", format!("{windir}\\System32\\calc.exe")),
    ];
    for (n, p) in cands {
        if std::path::Path::new(&p).exists() {
            v.push(PinnedApp { name: n.into(), path: p });
        }
    }
    v
}

impl Dock {
    pub fn new(gfx: &Gfx, engine: &mut Engine) -> windows::core::Result<Self> {
        register();
        if engine.cfg.dock.pinned.is_none() {
            let mut cfg = engine.cfg.clone();
            cfg.dock.pinned = Some(default_pins());
            engine.set_config(cfg);
        }
        let (content, backdrop) = unsafe {
            let hinst = GetModuleHandleW(None)?;
            let c = WStr::new(CONTENT_CLASS);
            let b = WStr::new(BACKDROP_CLASS);
            let t = WStr::new("Snowfall Dock");
            // Not layered: window regions (the capsule shape) only apply to
            // non-layered windows. The content window above handles input.
            let backdrop = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE, b.pcwstr(), t.pcwstr(), WS_POPUP, 0, 0, 10, 10, None, None, Some(hinst.into()), None)?;
            let content = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
                c.pcwstr(),
                t.pcwstr(),
                WS_POPUP,
                0,
                0,
                10,
                10,
                None,
                None,
                Some(hinst.into()),
                None,
            )?;
            let _ = SetLayeredWindowAttributes(content, COLORREF(0), 255, LWA_ALPHA);
            (content, backdrop)
        };
        let blur = enable_blur(backdrop);
        unsafe {
            let pref = windows::Win32::Graphics::Dwm::DWMWCP_ROUND;
            let _ = windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(backdrop, windows::Win32::Graphics::Dwm::DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as *const _, 4);
        }
        let mut d = Dock {
            content,
            backdrop,
            swap: None,
            target: None,
            dtarget: None,
            visual: None,
            size: (0, 0),
            items: Vec::new(),
            icons: HashMap::new(),
            mon: Rect::default(),
            scale: 1.0,
            capsule: Rect::default(),
            backdrop_rect: Rect::default(),
            appear: Spring::new(0.0),
            hide: 0.0,
            hover: None,
            press: None,
            dragging: None,
            last_scan: -10.0,
            input: false,
            blur,
            shimmer: 0.0,
        };
        d.reposition();
        d.attach(gfx);
        unsafe {
            let _ = ShowWindow(backdrop, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(content, SW_SHOWNOACTIVATE);
        }
        logf!("dock created (blur={blur})");
        Ok(d)
    }

    /// The window that represents the dock surface for snow (the capsule).
    pub fn surface_hwnd(&self) -> isize {
        self.backdrop.0 as isize
    }

    fn primary() -> (Rect, Rect, f32) {
        let m = crate::monitors::enumerate();
        match m.first() {
            Some(p) => (p.info.rect, p.info.work, p.info.scale),
            None => (Rect::new(0.0, 0.0, 1920.0, 1080.0), Rect::new(0.0, 0.0, 1920.0, 1040.0), 1.0),
        }
    }

    pub fn reposition(&mut self) {
        let (rect, work, scale) = Self::primary();
        self.mon = work;
        self.scale = scale;
        let _ = rect;
        // Content window: wide enough for many icons plus magnification headroom.
        let w = (work.w * 0.9).min(1800.0 * scale);
        let h = 260.0 * scale;
        let x = work.center().x - w * 0.5;
        let y = work.bottom() - h;
        unsafe {
            let _ = SetWindowPos(self.content, Some(HWND_TOPMOST), x as i32, y as i32, w as i32, h as i32, SWP_NOACTIVATE);
        }
    }

    fn window_rect(&self) -> Rect {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.content, &mut r);
        }
        Rect::from_ltrb(r.left as f32, r.top as f32, r.right as f32, r.bottom as f32)
    }

    pub fn attach(&mut self, gfx: &Gfx) {
        self.target = None;
        self.visual = None;
        self.dtarget = None;
        self.swap = None;
        let r = self.window_rect();
        let (w, h) = (r.w.max(1.0) as u32, r.h.max(1.0) as u32);
        let Ok(swap) = gfx.create_swapchain(w, h) else { return };
        unsafe {
            if let (Ok(t), Ok(v)) = (gfx.dcomp.CreateTargetForHwnd(self.content, true), gfx.dcomp.CreateVisual()) {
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
    }

    pub fn bring_to_top(&self) {
        unsafe {
            let _ = SetWindowPos(self.backdrop, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let _ = SetWindowPos(self.content, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }

    pub fn config_changed(&mut self, _cfg: &Config) {
        self.last_scan = -10.0;
    }

    fn icon_for(&mut self, store: &mut ImageStore, path: &str) -> Option<u32> {
        let key = norm(path);
        if let Some(i) = self.icons.get(&key) {
            return *i;
        }
        let id = shell_icon(path, 128).map(|img| store.add(&img));
        self.icons.insert(key, id);
        id
    }

    fn scan(&mut self, cfg: &Config, store: &mut ImageStore) {
        let mut ctx = RunningCtx { out: Vec::new(), own: std::process::id() };
        unsafe {
            let _ = EnumWindows(Some(enum_running), LPARAM(&mut ctx as *mut _ as isize));
        }
        let pinned = cfg.dock.pinned.clone().unwrap_or_default();
        let mut items: Vec<Item> = Vec::new();
        for p in pinned.iter() {
            let target = resolve_lnk(&p.path).unwrap_or_else(|| p.path.clone());
            let key = norm(&target);
            let windows: Vec<HWND> = ctx.out.iter().filter(|(path, _)| norm(path) == key).map(|(_, h)| *h).collect();
            items.push(Item { name: p.name.clone(), path: p.path.clone(), pinned: true, icon: None, windows, scale: Spring::new(1.0), bounce: 0.0, x: 0.0 });
        }
        if cfg.dock.show_running {
            for (path, h) in ctx.out.iter() {
                let key = norm(path);
                if items.iter().any(|i| norm(&resolve_lnk(&i.path).unwrap_or_else(|| i.path.clone())) == key) {
                    continue;
                }
                if key.ends_with("explorer.exe") || key.contains("\\windows\\systemapps\\") || key.ends_with("textinputhost.exe") {
                    continue;
                }
                if let Some(it) = items.iter_mut().find(|i| !i.pinned && norm(&i.path) == key) {
                    it.windows.push(*h);
                    continue;
                }
                let name = std::path::Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                items.push(Item { name, path: path.clone(), pinned: false, icon: None, windows: vec![*h], scale: Spring::new(1.0), bounce: 0.0, x: 0.0 });
            }
        }
        // Keep animation state for items that persist.
        for it in items.iter_mut() {
            if let Some(old) = self.items.iter().find(|o| o.path == it.path) {
                it.scale = old.scale;
                it.bounce = old.bounce;
                it.x = old.x;
            }
            it.icon = self.icon_for(store, &it.path.clone());
        }
        self.items = items;
    }

    fn activate(&mut self, i: usize) {
        let it = &mut self.items[i];
        unsafe {
            if it.windows.is_empty() {
                let verb = WStr::new("open");
                let p = WStr::new(&it.path);
                let r = ShellExecuteW(None, verb.pcwstr(), p.pcwstr(), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
                if r.0 as isize <= 32 {
                    logf!("launch failed: {}", it.path);
                }
                it.bounce = 1.4;
                self.last_scan = now() - 0.6;
                return;
            }
            let fg = GetForegroundWindow();
            if it.windows.contains(&fg) && !IsIconic(fg).as_bool() {
                if it.windows.len() > 1 {
                    // Cycle to the next window of this app.
                    let idx = it.windows.iter().position(|w| *w == fg).unwrap_or(0);
                    let next = it.windows[(idx + 1) % it.windows.len()];
                    if IsIconic(next).as_bool() {
                        let _ = ShowWindow(next, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(next);
                } else {
                    let _ = ShowWindow(fg, SW_MINIMIZE);
                }
            } else {
                let w = it.windows[0];
                if IsIconic(w).as_bool() {
                    let _ = ShowWindow(w, SW_RESTORE);
                }
                let _ = SetForegroundWindow(w);
            }
        }
    }

    fn context_menu(&mut self, i: usize, engine: &mut Engine) {
        let (name, path, pinned, running) = {
            let it = &self.items[i];
            (it.name.clone(), it.path.clone(), it.pinned, !it.windows.is_empty())
        };
        unsafe {
            let Ok(m) = CreatePopupMenu() else { return };
            let mut keep = Vec::new();
            let mut add = |id: usize, text: &str, enabled: bool| {
                let w = WStr::new(text);
                let _ = AppendMenuW(m, if enabled { MF_STRING } else { MF_STRING | MF_GRAYED }, id, w.pcwstr());
                keep.push(w);
            };
            add(1, &name, false);
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            add(2, if running { "Open new window" } else { "Open" }, true);
            add(3, if pinned { "Unpin from dock" } else { "Pin to dock" }, true);
            if running {
                add(4, "Close all windows", true);
            }
            let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
            add(5, "Dock settings…", true);
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.content);
            let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_BOTTOMALIGN, pt.x, pt.y, None, self.content, None).0;
            let _ = DestroyMenu(m);
            drop(keep);
            match id {
                2 => {
                    let verb = WStr::new("open");
                    let p = WStr::new(&path);
                    ShellExecuteW(None, verb.pcwstr(), p.pcwstr(), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
                    self.items[i].bounce = 1.4;
                }
                3 => {
                    let mut cfg = engine.cfg.clone();
                    let list = cfg.dock.pinned.get_or_insert_with(Vec::new);
                    if pinned {
                        list.retain(|p| p.path != path);
                    } else {
                        list.push(PinnedApp { name, path });
                    }
                    engine.set_config(cfg);
                    self.last_scan = -10.0;
                }
                4 => {
                    for w in self.items[i].windows.clone() {
                        let _ = PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                5 => engine.command(snowfall_core::engine::Command::OpenSettings),
                _ => {}
            }
        }
    }

    fn icon_layout(&self, s: f32) -> (f32, f32, f32) {
        // (icon size, gap, padding) in physical pixels.
        (s, s * 0.22, s * 0.28)
    }

    pub fn frame(&mut self, gfx: &mut Gfx, store: &mut ImageStore, engine: &mut Engine, atlas: u32, dt: f32) {
        let _ = atlas;
        let cfg = engine.cfg.dock.clone();
        let t = now();
        if t - self.last_scan > 1.0 {
            self.last_scan = t;
            let c = engine.cfg.clone();
            self.scan(&c, store);
        }
        let win = self.window_rect();
        let mut pt = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut pt);
        }
        let cursor = v2(pt.x as f32, pt.y as f32);
        let local = cursor - win.origin();
        let s = cfg.icon_size * self.scale;
        let (base, gap, pad) = self.icon_layout(s);

        // Auto-hide: slide away unless the pointer is near the bottom edge.
        let near_edge = cursor.y >= self.mon.bottom() - 4.0 * self.scale && (cursor.x - self.mon.center().x).abs() < self.capsule.w * 0.6 + 40.0;
        let over = self.capsule.inset(-20.0).contains(local) || self.dragging.is_some();
        let hidden_target = if cfg.auto_hide && !near_edge && !over { 1.0 } else { 0.0 };
        self.hide = approach(self.hide, hidden_target, 9.0, dt);
        self.appear.step(1.0, 260.0, 26.0, dt);

        // Magnification springs.
        let n = self.items.len().max(1);
        let total_base = n as f32 * base + (n as f32 - 1.0) * gap + pad * 2.0;
        let cap_h = base + pad * 2.0;
        let cap_y = win.h - cap_h - 10.0 * self.scale + self.hide * (cap_h + 20.0 * self.scale);
        let in_band = local.y > cap_y - base * (cfg.magnification - 1.0) - 10.0 && local.y < win.h && self.hide < 0.5;
        let mut x = (win.w - total_base) * 0.5 + pad;
        let sigma = base * 1.35;
        for it in self.items.iter_mut() {
            let cx = x + base * 0.5;
            let target = if in_band && cfg.magnification > 1.01 {
                let d = local.x - cx;
                1.0 + (cfg.magnification - 1.0) * (-(d * d) / (2.0 * sigma * sigma)).exp()
            } else {
                1.0
            };
            it.scale.step(target, 420.0, 30.0, dt);
            it.bounce = (it.bounce - dt).max(0.0);
            x += base + gap;
        }
        // Positions with magnified widths (icons push their neighbours).
        let widths: Vec<f32> = self.items.iter().map(|i| base * i.scale.value).collect();
        let total: f32 = widths.iter().sum::<f32>() + (n as f32 - 1.0) * gap + pad * 2.0;
        let mut x = (win.w - total) * 0.5 + pad;
        for (it, w) in self.items.iter_mut().zip(widths.iter()) {
            it.x = x + w * 0.5;
            x += w + gap;
        }
        let cap_w = total.max(total_base);
        self.capsule = Rect::new((win.w - cap_w) * 0.5, cap_y, cap_w, cap_h);

        // Keep the blurred backdrop inside the capsule: the system blur
        // ignores window regions, so it covers the straight middle section
        // (with DWM's anti-aliased rounded corners) and the glass drawn on
        // top blends the rounded ends.
        let inner = self.capsule.inset_xy(self.capsule.h * 0.3, 1.5).translate(win.origin());
        let br = Rect::new(inner.x.round(), inner.y.round(), inner.w.round(), inner.h.round());
        if br != self.backdrop_rect {
            self.backdrop_rect = br;
            unsafe {
                let _ = SetWindowPos(self.backdrop, Some(self.content), br.x as i32, br.y as i32, br.w as i32, br.h as i32, SWP_NOACTIVATE);
            }
            crate::tracker::invalidate();
        }

        // Hover and input.
        self.hover = None;
        if self.capsule.inset(-4.0).contains(local) || local.y > cap_y - base && local.y < cap_y + cap_h {
            for (i, it) in self.items.iter().enumerate() {
                let w = base * it.scale.value;
                let r = Rect::new(it.x - w * 0.5 - gap * 0.5, cap_y + cap_h - pad - w - 4.0, w + gap, w + pad + 4.0);
                if r.contains(local) {
                    self.hover = Some(i);
                }
            }
        }
        let want_input = self.capsule.contains(local) || self.hover.is_some() || self.press.is_some();
        if want_input != self.input {
            self.input = want_input;
            unsafe {
                let ex = GetWindowLongPtrW(self.content, GWL_EXSTYLE);
                let tr = WS_EX_TRANSPARENT.0 as isize;
                SetWindowLongPtrW(self.content, GWL_EXSTYLE, if want_input { ex & !tr } else { ex | tr });
            }
        }
        let ev = EV.with(|e| std::mem::take(&mut *e.borrow_mut()));
        if ev.pressed {
            if let Some(i) = self.hover {
                self.press = Some((i, local));
            }
        }
        if let Some((i, start)) = self.press {
            if self.dragging.is_none() && (local.x - start.x).abs() > 10.0 * self.scale && self.items.get(i).map(|x| x.pinned).unwrap_or(false) {
                self.dragging = Some(i);
            }
        }
        if let Some(i) = self.dragging {
            // Live reorder among pinned items.
            let target = self.items.iter().enumerate().filter(|(_, it)| it.pinned).min_by(|a, b| (a.1.x - local.x).abs().partial_cmp(&(b.1.x - local.x).abs()).unwrap()).map(|(j, _)| j);
            if let Some(j) = target {
                if j != i {
                    let it = self.items.remove(i);
                    self.items.insert(j, it);
                    self.dragging = Some(j);
                    self.press = Some((j, local));
                }
            }
        }
        if ev.released {
            if let Some(_i) = self.dragging.take() {
                let mut c = engine.cfg.clone();
                c.dock.pinned = Some(self.items.iter().filter(|i| i.pinned).map(|i| PinnedApp { name: i.name.clone(), path: i.path.clone() }).collect());
                engine.set_config(c);
            } else if let Some((i, _)) = self.press {
                if self.hover == Some(i) {
                    self.activate(i);
                }
            }
            self.press = None;
        }
        if ev.right {
            if let Some(i) = self.hover {
                self.context_menu(i, engine);
            }
        }
        self.shimmer += dt;

        self.render(gfx, store, base, pad, dt);
    }

    fn render(&mut self, gfx: &mut Gfx, store: &ImageStore, base: f32, pad: f32, _dt: f32) {
        let (Some(target), Some(swap)) = (self.target.clone(), self.swap.clone()) else { return };
        let win = self.window_rect();
        if (win.w as u32, win.h as u32) != self.size {
            self.target = None;
            unsafe { gfx.ctx.SetTarget(None::<&ID2D1Image>) };
            unsafe {
                if swap.ResizeBuffers(0, win.w as u32, win.h as u32, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0)).is_ok() {
                    self.target = gfx.target_for(&swap).ok();
                    self.size = (win.w as u32, win.h as u32);
                }
            }
            return;
        }
        let a = self.appear.value.clamp(0.0, 1.0);
        let cap = self.capsule;
        let sc = self.scale;
        unsafe {
            gfx.ctx.SetTarget(&target);
            gfx.ctx.BeginDraw();
            gfx.ctx.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
        }
        {
            let mut c = D2DCanvas::new(gfx, store, Affine::IDENTITY);
            let r = cap.h * 0.5;
            // Soft shadow.
            c.fill_round_rect(cap.translate(v2(0.0, 6.0 * sc)).inset(-3.0 * sc), r + 3.0 * sc, &Paint::Solid(Color::rgba(0.0, 0.02, 0.1, 0.22 * a)));
            // Glass body: tint (or a frosted fill when blur is unavailable).
            let tint = if self.blur { 0.12 } else { 0.55 };
            c.fill_round_rect(
                cap,
                r,
                &Paint::Linear {
                    start: v2(0.0, cap.y),
                    end: v2(0.0, cap.bottom()),
                    stops: Stops::list(&[(0.0, Color::rgba(1.0, 1.0, 1.0, (tint + 0.18) * a)), (0.45, Color::rgba(0.85, 0.9, 1.0, tint * a)), (1.0, Color::rgba(0.55, 0.62, 0.85, (tint + 0.06) * a))]),
                },
            );
            // Refraction-like moving sheen.
            let sx = cap.x + ((self.shimmer * 0.08).fract() * 1.6 - 0.3) * cap.w;
            c.save();
            c.clip_rect(cap);
            c.fill_ellipse(
                v2(sx, cap.y + cap.h * 0.3),
                cap.h * 1.6,
                cap.h * 0.55,
                &Paint::Radial { center: v2(sx, cap.y + cap.h * 0.3), radius: v2(cap.h * 1.6, cap.h * 0.55), stops: Stops::two(Color::rgba(1.0, 1.0, 1.0, 0.14 * a), Color::rgba(1.0, 1.0, 1.0, 0.0)) },
            );
            // Top specular band.
            c.fill_round_rect(
                Rect::new(cap.x + r * 0.6, cap.y + 2.0 * sc, cap.w - r * 1.2, cap.h * 0.28),
                cap.h * 0.14,
                &Paint::Linear { start: v2(0.0, cap.y), end: v2(0.0, cap.y + cap.h * 0.3), stops: Stops::two(Color::rgba(1.0, 1.0, 1.0, 0.32 * a), Color::rgba(1.0, 1.0, 1.0, 0.0)) },
            );
            c.restore();
            // Glass rim: bright top edge, faint bottom.
            c.stroke_round_rect(
                cap.inset(0.75),
                r,
                1.5 * sc,
                &Paint::Linear { start: v2(0.0, cap.y), end: v2(0.0, cap.bottom()), stops: Stops::two(Color::rgba(1.0, 1.0, 1.0, 0.75 * a), Color::rgba(1.0, 1.0, 1.0, 0.18 * a)) },
            );

            // Icons.
            for (i, it) in self.items.iter().enumerate() {
                let w = base * it.scale.value;
                let bounce = if it.bounce > 0.0 { (it.bounce * 11.0).sin().abs() * it.bounce * 0.35 * base } else { 0.0 };
                let lift = if self.dragging == Some(i) { 8.0 * sc } else { 0.0 };
                let ir = Rect::new(it.x - w * 0.5, cap.bottom() - pad - w - bounce - lift, w, w);
                c.fill_ellipse(v2(ir.center().x, cap.bottom() - pad * 0.55), w * 0.36, w * 0.07, &Paint::Solid(Color::rgba(0.0, 0.0, 0.1, 0.18 * a)));
                match it.icon {
                    Some(img) => c.draw_image(img, ir, a),
                    None => {
                        c.fill_round_rect(ir, w * 0.24, &Paint::Linear { start: v2(0.0, ir.y), end: v2(0.0, ir.bottom()), stops: Stops::two(Color::hex(0x6ea8ff), Color::hex(0x3a5bd9)) });
                        let letter: String = it.name.chars().take(1).collect();
                        c.draw_text(&letter, ir, TextStyle::new(w * 0.45, FontWeight::Bold), Color::WHITE, Align::Center, Align::Center);
                    }
                }
                if !it.windows.is_empty() {
                    let dot = v2(it.x, cap.bottom() - pad * 0.3);
                    c.fill_ellipse(
                        dot,
                        3.0 * sc,
                        3.0 * sc,
                        &Paint::Radial { center: dot, radius: v2(6.0 * sc, 6.0 * sc), stops: Stops::two(Color::rgba(1.0, 1.0, 1.0, 0.95 * a), Color::rgba(0.7, 0.85, 1.0, 0.3 * a)) },
                    );
                }
            }
            // Tooltip.
            if let (Some(i), None) = (self.hover, self.dragging) {
                if let Some(it) = self.items.get(i) {
                    let st = TextStyle::new(13.0 * sc, FontWeight::Semibold);
                    let size = c.measure_text(&it.name, st);
                    let w = base * it.scale.value;
                    let tr = Rect::new(it.x - size.x * 0.5 - 12.0 * sc, cap.bottom() - pad - w - 38.0 * sc, size.x + 24.0 * sc, 28.0 * sc);
                    c.fill_round_rect(tr, 14.0 * sc, &Paint::Solid(Color::rgba(0.08, 0.1, 0.2, 0.82 * a)));
                    c.stroke_round_rect(tr.inset(0.5), 14.0 * sc, 1.0, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.22 * a)));
                    c.draw_text(&it.name, tr, st, Color::rgba(1.0, 1.0, 1.0, 0.95 * a), Align::Center, Align::Center);
                }
            }
        }
        unsafe {
            let _ = gfx.ctx.EndDraw(None, None);
            gfx.ctx.SetTarget(None::<&ID2D1Image>);
            let _ = swap.Present(0, DXGI_PRESENT(0));
        }
    }
}

impl Drop for Dock {
    fn drop(&mut self) {
        self.target = None;
        self.visual = None;
        self.dtarget = None;
        self.swap = None;
        unsafe {
            let _ = DestroyWindow(self.content);
            let _ = DestroyWindow(self.backdrop);
        }
    }
}

#[allow(dead_code)]
fn _unused(_: &mut dyn Canvas, _: Vec2) {}

#[allow(dead_code)]
fn _system_ref() {
    let _ = system::startup_enabled;
}
