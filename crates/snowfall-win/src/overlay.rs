//! Transparent, click-through, topmost overlay window (one per monitor)
//! rendered with Direct2D into a DirectComposition swap chain.

use crate::app::{post, AppMsg, HOT_CURSOR};
use crate::gfx::{Affine, D2DCanvas, Gfx, ImageStore};
use crate::util::WStr;
use snowfall_core::surfaces::MonitorInfo;
use std::sync::atomic::Ordering;
use std::sync::Once;
use windows::core::{Interface, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, ID2D1Image};
use windows::Win32::Graphics::DirectComposition::{IDCompositionTarget, IDCompositionVisual};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;
use windows::Win32::Graphics::Dxgi::{IDXGISwapChain1, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_PRESENT, DXGI_SWAP_CHAIN_FLAG};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "SnowfallOverlay";

pub struct Overlay {
    pub hwnd: HWND,
    pub mon: MonitorInfo,
    swap: Option<IDXGISwapChain1>,
    target: Option<ID2D1Bitmap1>,
    dtarget: Option<IDCompositionTarget>,
    visual: Option<IDCompositionVisual>,
    pub shown: bool,
    pub input: bool,
    size: (u32, u32),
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
            ..Default::default()
        };
        RegisterClassExW(&wc);
        std::mem::forget(name);
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_SETCURSOR => {
            if HOT_CURSOR.load(Ordering::Relaxed) {
                if let Ok(c) = LoadCursorW(None, IDC_HAND) {
                    SetCursor(Some(c));
                }
                LRESULT(1)
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            post(AppMsg::MouseDown);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            post(AppMsg::MouseUp);
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            post(AppMsg::MouseUp);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            post(AppMsg::RightClick);
            LRESULT(0)
        }
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            post(AppMsg::DisplayChanged);
            LRESULT(0)
        }
        WM_CLOSE => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

impl Overlay {
    pub fn new(gfx: &Gfx, mon: MonitorInfo) -> Result<Self> {
        register();
        let r = mon.rect;
        let hwnd = unsafe {
            let hinst = GetModuleHandleW(None)?;
            let class = WStr::new(CLASS);
            let title = WStr::new("Snowfall overlay");
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class.pcwstr(),
                title.pcwstr(),
                WS_POPUP,
                r.x as i32,
                r.y as i32,
                r.w as i32,
                r.h as i32,
                None,
                None,
                Some(hinst.into()),
                None,
            )?
        };
        unsafe {
            // Required for layered windows to become visible; per-pixel
            // alpha comes from the composition swap chain.
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
        }
        let mut o = Overlay { hwnd, mon, swap: None, target: None, dtarget: None, visual: None, shown: false, input: false, size: (0, 0) };
        o.attach(gfx)?;
        o.show(true);
        Ok(o)
    }

    /// (Re)create the swap chain and composition tree for a device.
    pub fn attach(&mut self, gfx: &Gfx) -> Result<()> {
        self.target = None;
        self.visual = None;
        self.dtarget = None;
        self.swap = None;
        let (w, h) = (self.mon.rect.w.max(1.0) as u32, self.mon.rect.h.max(1.0) as u32);
        let swap = gfx.create_swapchain(w, h)?;
        unsafe {
            let dtarget = gfx.dcomp.CreateTargetForHwnd(self.hwnd, true)?;
            let visual = gfx.dcomp.CreateVisual()?;
            visual.SetContent(&swap)?;
            dtarget.SetRoot(&visual)?;
            gfx.dcomp.Commit()?;
            self.dtarget = Some(dtarget);
            self.visual = Some(visual);
        }
        self.target = Some(gfx.target_for(&swap)?);
        self.swap = Some(swap);
        self.size = (w, h);
        Ok(())
    }

    /// Follow a monitor that moved or changed resolution.
    pub fn set_monitor(&mut self, gfx: &Gfx, mon: MonitorInfo) -> Result<()> {
        let r = mon.rect;
        self.mon = mon;
        unsafe {
            SetWindowPos(self.hwnd, Some(HWND_TOPMOST), r.x as i32, r.y as i32, r.w as i32, r.h as i32, SWP_NOACTIVATE)?;
        }
        let (w, h) = (r.w.max(1.0) as u32, r.h.max(1.0) as u32);
        if (w, h) != self.size {
            self.target = None;
            unsafe { gfx.ctx.SetTarget(None::<&ID2D1Image>) };
            if let Some(swap) = &self.swap {
                unsafe { swap.ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))? };
                self.target = Some(gfx.target_for(swap)?);
                self.size = (w, h);
            }
        }
        Ok(())
    }

    pub fn show(&mut self, on: bool) {
        if self.shown == on {
            return;
        }
        self.shown = on;
        unsafe {
            let _ = ShowWindow(self.hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }

    /// Accept mouse input (interactive mode, over snow) or pass it through.
    pub fn set_input(&mut self, on: bool) {
        if self.input == on {
            return;
        }
        self.input = on;
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let t = WS_EX_TRANSPARENT.0 as isize;
            let nex = if on { ex & !t } else { ex | t };
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, nex);
        }
    }

    pub fn bring_to_top(&self) {
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
        }
    }

    /// Draw a frame. The closure receives a canvas in world coordinates
    /// translated so the monitor's top-left is the origin.
    pub fn render(&mut self, gfx: &mut Gfx, store: &ImageStore, f: impl FnOnce(&mut D2DCanvas)) {
        let (Some(target), Some(swap)) = (self.target.clone(), self.swap.clone()) else { return };
        unsafe {
            gfx.ctx.SetTarget(&target);
            gfx.ctx.BeginDraw();
            gfx.ctx.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
            {
                let mut c = D2DCanvas::new(gfx, store, Affine::IDENTITY);
                f(&mut c);
            }
            let r = gfx.ctx.EndDraw(None, None);
            gfx.ctx.SetTarget(None::<&ID2D1Image>);
            if let Err(e) = r {
                if e.code() == D2DERR_RECREATE_TARGET {
                    gfx.lost = true;
                }
            }
            let hr = swap.Present(0, DXGI_PRESENT(0));
            if hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET {
                gfx.lost = true;
            }
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.target = None;
        self.visual = None;
        self.dtarget = None;
        self.swap = None;
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

#[allow(dead_code)]
fn _iface_check(s: &IDXGISwapChain1) -> bool {
    s.cast::<IDXGISwapChain1>().is_ok()
}
