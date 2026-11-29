//! Event-driven tracking of visible top-level windows.
//!
//! `SetWinEventHook` (out-of-context, no DLL injection) notifies us about
//! window creation, destruction, show/hide, minimise, reorder, cloaking and
//! location changes. Location changes of already-known windows only
//! re-query that window; everything else triggers one `EnumWindows` pass
//! on the next frame. A slow safety rescan catches anything missed.
//!
//! Only geometry, z-order and class names are read; window titles and
//! contents are never accessed.

use crate::util::from_wide;
use snowfall_core::math::Rect;
use snowfall_core::surfaces::{SurfaceKind, WindowInfo};
use std::cell::RefCell;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::*;

const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
const EVENT_SYSTEM_MINIMIZEEND: u32 = 0x0017;
const EVENT_OBJECT_CREATE: u32 = 0x8000;
const EVENT_OBJECT_LOCATIONCHANGE: u32 = 0x800B;
const EVENT_OBJECT_CLOAKED: u32 = 0x8017;
const EVENT_OBJECT_UNCLOAKED: u32 = 0x8018;
const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;
const DWM_CLOAKED_SHELL: u32 = 0x2;

#[derive(Default)]
struct Pending {
    full: bool,
    moved: Vec<isize>,
    foreground: bool,
}

thread_local! {
    static PENDING: RefCell<Pending> = RefCell::new(Pending { full: true, ..Default::default() });
}

unsafe extern "system" fn on_event(_h: HWINEVENTHOOK, event: u32, hwnd: HWND, id_object: i32, id_child: i32, _thread: u32, _time: u32) {
    if id_object != 0 || id_child != 0 || hwnd.0.is_null() {
        return;
    }
    PENDING.with(|p| {
        let mut p = p.borrow_mut();
        match event {
            EVENT_OBJECT_LOCATIONCHANGE => {
                let h = hwnd.0 as isize;
                if !p.moved.contains(&h) && p.moved.len() < 256 {
                    p.moved.push(h);
                }
            }
            EVENT_SYSTEM_FOREGROUND => {
                p.foreground = true;
                p.full = true;
            }
            // Name/value/selection/state changes are very chatty and
            // irrelevant to geometry.
            0x800C..=0x8016 | 0x8005..=0x800A => {}
            _ => p.full = true,
        }
    });
}

/// Mark that a full rescan is needed (e.g. our own window changed).
pub fn invalidate() {
    PENDING.with(|p| p.borrow_mut().full = true);
}

pub struct Tracker {
    hooks: Vec<HWINEVENTHOOK>,
    own_pid: u32,
    /// Our own windows that should behave as surfaces (settings, dock).
    pub own_surfaces: Vec<(isize, SurfaceKind)>,
    pub windows: Vec<WindowInfo>,
    last_full: f64,
    /// Set when the foreground window changed since the last refresh.
    pub foreground_changed: bool,
}

struct EnumCtx<'a> {
    out: Vec<WindowInfo>,
    own_pid: u32,
    own: &'a [(isize, SurfaceKind)],
}

pub(crate) fn frame_rect(hwnd: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    unsafe {
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, std::mem::size_of::<RECT>() as u32).is_err() {
            GetWindowRect(hwnd, &mut r).ok()?;
        }
    }
    if r.right <= r.left || r.bottom <= r.top {
        return None;
    }
    Some(Rect::from_ltrb(r.left as f32, r.top as f32, r.right as f32, r.bottom as f32))
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    from_wide(&buf[..n.max(0) as usize])
}

fn cloak_state(hwnd: HWND) -> u32 {
    let mut cloaked: u32 = 0;
    unsafe {
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
    }
    cloaked
}

const IGNORED_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Windows.UI.Core.CoreWindow",
    "ApplicationManager_ImmersiveShellWindow",
    "Shell_InputSwitchTopLevelWindow",
    "EdgeUiInputTopWndClass",
    "EdgeUiInputWndClass",
    "NativeHWNDHost",
    "ForegroundStaging",
    "MultitaskingViewFrame",
    "TaskListThumbnailWnd",
    "XamlExplorerHostIslandWindow",
    "Xaml_WindowedPopupClass",
    "SnowfallOverlay",
    "SnowfallMessageWindow",
];

/// Inspect one window; returns a WindowInfo if it should be a surface.
fn classify(hwnd: HWND, own_pid: u32, own: &[(isize, SurfaceKind)]) -> Option<WindowInfo> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let id = hwnd.0 as isize;
        if let Some((_, kind)) = own.iter().find(|(h, _)| *h == id) {
            let rect = frame_rect(hwnd)?;
            return Some(WindowInfo { id: id as u64, rect, kind: *kind, dormant: false });
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == own_pid {
            return None;
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let class = class_name(hwnd);
        let kind = if class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd" {
            SurfaceKind::Taskbar
        } else {
            if IGNORED_CLASSES.contains(&class.as_str()) {
                return None;
            }
            // Click-through overlays (other apps' HUDs) are not surfaces.
            if ex & WS_EX_TRANSPARENT.0 != 0 {
                return None;
            }
            let tool = ex & WS_EX_TOOLWINDOW.0 != 0;
            let app = ex & WS_EX_APPWINDOW.0 != 0;
            let owner = GetWindow(hwnd, GW_OWNER).unwrap_or_default();
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            let captioned = style & WS_CAPTION.0 == WS_CAPTION.0;
            if tool && !app {
                return None;
            }
            if !owner.0.is_null() && !app && !captioned {
                return None;
            }
            if ex & WS_EX_LAYERED.0 != 0 {
                let mut alpha = 255u8;
                let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
                if GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)).is_ok() && flags.0 & LWA_ALPHA.0 != 0 && alpha < 40 {
                    return None;
                }
            }
            SurfaceKind::Window
        };
        let cloak = cloak_state(hwnd);
        let dormant = cloak & DWM_CLOAKED_SHELL != 0;
        if cloak != 0 && !dormant {
            return None;
        }
        let rect = frame_rect(hwnd)?;
        if kind == SurfaceKind::Window && (rect.w < 120.0 || rect.h < 60.0) {
            return None;
        }
        Some(WindowInfo { id: id as u64, rect, kind, dormant })
    }
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lp: LPARAM) -> BOOL {
    let ctx = &mut *(lp.0 as *mut EnumCtx);
    if let Some(w) = classify(hwnd, ctx.own_pid, ctx.own) {
        ctx.out.push(w);
    }
    BOOL(1)
}

impl Tracker {
    // Not `Default`: creating a tracker installs system event hooks.
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        let mut hooks = Vec::new();
        unsafe {
            for (a, b) in [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND), (EVENT_OBJECT_CREATE, EVENT_OBJECT_LOCATIONCHANGE), (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED)] {
                let h = SetWinEventHook(a, b, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
                if !h.0.is_null() {
                    hooks.push(h);
                }
            }
        }
        Tracker { hooks, own_pid: std::process::id(), own_surfaces: Vec::new(), windows: Vec::new(), last_full: -100.0, foreground_changed: true }
    }

    /// Process pending events. Returns true if the window list changed.
    pub fn refresh(&mut self, now: f64) -> bool {
        let (full, moved, fg) = PENDING.with(|p| {
            let mut p = p.borrow_mut();
            let r = (p.full, std::mem::take(&mut p.moved), p.foreground);
            p.full = false;
            p.foreground = false;
            r
        });
        self.foreground_changed |= fg;
        if full || now - self.last_full > 2.0 {
            self.last_full = now;
            let mut ctx = EnumCtx { out: Vec::with_capacity(self.windows.len() + 8), own_pid: self.own_pid, own: &self.own_surfaces };
            unsafe {
                let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut _ as isize));
            }
            if ctx.out != self.windows {
                self.windows = ctx.out;
                return true;
            }
            return false;
        }
        let mut changed = false;
        for h in moved {
            if let Some(i) = self.windows.iter().position(|w| w.id == h as u64) {
                let hwnd = HWND(h as *mut _);
                match classify(hwnd, self.own_pid, &self.own_surfaces) {
                    Some(w) => {
                        if w != self.windows[i] {
                            self.windows[i] = w;
                            changed = true;
                        }
                    }
                    None => {
                        // Became invisible/minimised mid-animation.
                        invalidate();
                    }
                }
            }
        }
        changed
    }

    /// Monitors (by rect) that currently show a fullscreen application.
    pub fn fullscreen_rects(&self, monitors: &[Rect]) -> Vec<Rect> {
        let mut out = Vec::new();
        unsafe {
            let fg = GetForegroundWindow();
            if fg.0.is_null() {
                return out;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            if pid == self.own_pid {
                return out;
            }
            let class = class_name(fg);
            if class == "Progman" || class == "WorkerW" || class == "Shell_TrayWnd" {
                return out;
            }
            let mut r = RECT::default();
            if GetWindowRect(fg, &mut r).is_err() {
                return out;
            }
            let wr = Rect::from_ltrb(r.left as f32, r.top as f32, r.right as f32, r.bottom as f32);
            let style = GetWindowLongPtrW(fg, GWL_STYLE) as u32;
            let has_caption = style & WS_CAPTION.0 == WS_CAPTION.0;
            let state = SHQueryUserNotificationState().unwrap_or_default();
            let d3d = state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE || state == QUNS_BUSY;
            for m in monitors {
                let covers = wr.x <= m.x + 1.0 && wr.y <= m.y + 1.0 && wr.right() >= m.right() - 1.0 && wr.bottom() >= m.bottom() - 1.0;
                if covers && (!has_caption || d3d) {
                    out.push(*m);
                }
            }
        }
        out
    }
}

impl Drop for Tracker {
    fn drop(&mut self) {
        for h in self.hooks.drain(..) {
            unsafe {
                let _ = UnhookWinEvent(h);
            }
        }
    }
}
