//! Monitor enumeration with per-monitor DPI.

use snowfall_core::math::Rect;
use snowfall_core::surfaces::MonitorInfo;
use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

#[derive(Clone, Debug)]
pub struct Monitor {
    pub handle: isize,
    pub info: MonitorInfo,
    pub primary: bool,
}

fn rect(r: RECT) -> Rect {
    Rect::from_ltrb(r.left as f32, r.top as f32, r.right as f32, r.bottom as f32)
}

unsafe extern "system" fn enum_proc(hmon: HMONITOR, _hdc: HDC, _rc: *mut RECT, data: LPARAM) -> BOOL {
    let list = &mut *(data.0 as *mut Vec<Monitor>);
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmon, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        // Stable id from the device name (\\.\DISPLAY1 ...).
        let name = crate::util::from_wide(&mi.szDevice);
        let mut id: u64 = 0xcbf2_9ce4_8422_2325;
        for b in name.bytes() {
            id ^= b as u64;
            id = id.wrapping_mul(0x0100_0000_01b3);
        }
        list.push(Monitor {
            handle: hmon.0 as isize,
            info: MonitorInfo { id, rect: rect(mi.monitorInfo.rcMonitor), work: rect(mi.monitorInfo.rcWork), scale: dx as f32 / 96.0 },
            primary: mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    BOOL(1)
}

/// All monitors, primary first.
pub fn enumerate() -> Vec<Monitor> {
    let mut list: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(enum_proc), LPARAM(&mut list as *mut _ as isize));
    }
    list.sort_by_key(|m| !m.primary);
    list
}
