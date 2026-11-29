//! macOS integration: paths, single instance, login item (LaunchAgent),
//! wallpaper via NSWorkspace, PNG decoding and simple alerts.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_app_kit::{NSAlert, NSBitmapImageRep, NSScreen, NSWorkspace};
use objc2_foundation::{NSData, NSDictionary, NSString, NSURL};
use snowfall_core::canvas::ImageData;
use snowfall_core::config::WallpaperState;
use std::path::PathBuf;

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

pub fn config_dir() -> PathBuf {
    home().join("Library/Application Support/Snowfall")
}

/// Returns a lock guard if we are the only running instance.
pub fn single_instance() -> Option<std::fs::File> {
    use std::os::unix::io::AsRawFd;
    let dir = config_dir();
    let _ = std::fs::create_dir_all(&dir);
    let f = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(dir.join("instance.lock")).ok()?;
    let r = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if r == 0 {
        Some(f)
    } else {
        None
    }
}

const AGENT: &str = "app.snowfall.Snowfall.plist";

fn agent_path() -> PathBuf {
    home().join("Library/LaunchAgents").join(AGENT)
}

pub fn startup_enabled() -> bool {
    agent_path().exists()
}

/// Per-user login item through a LaunchAgent (no admin rights needed).
pub fn set_startup(on: bool) -> bool {
    let path = agent_path();
    if !on {
        return std::fs::remove_file(&path).is_ok() || !path.exists();
    }
    let exe = xml_escape(&std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default());
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>app.snowfall.Snowfall</string>
  <key>ProgramArguments</key><array><string>{exe}</string><string>--autostart</string></array>
  <key>RunAtLoad</key><true/>
  <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#
    );
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(&path, plist).is_ok()
}

pub fn decode_png(bytes: &[u8]) -> Option<ImageData> {
    if bytes.is_empty() {
        return None;
    }
    unsafe {
        let data = NSData::with_bytes(bytes);
        let rep = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &data)?;
        let w = rep.pixelsWide() as u32;
        let h = rep.pixelsHigh() as u32;
        let spp = rep.samplesPerPixel() as usize;
        let bpr = rep.bytesPerRow() as usize;
        let ptr = rep.bitmapData();
        if ptr.is_null() || spp < 3 {
            return None;
        }
        let mut img = ImageData::new(w, h);
        for y in 0..h as usize {
            for x in 0..w as usize {
                let s = ptr.add(y * bpr + x * spp);
                let o = (y * w as usize + x) * 4;
                img.rgba[o] = *s;
                img.rgba[o + 1] = *s.add(1);
                img.rgba[o + 2] = *s.add(2);
                img.rgba[o + 3] = if spp >= 4 { *s.add(3) } else { 255 };
            }
        }
        img.premultiply();
        Some(img)
    }
}

pub fn confirm(mtm: MainThreadMarker, title: &str, text: &str) -> bool {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(text));
    alert.addButtonWithTitle(&NSString::from_str("Apply"));
    alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    alert.runModal() == 1000
}

fn screens(mtm: MainThreadMarker) -> Vec<Retained<NSScreen>> {
    let s = NSScreen::screens(mtm);
    (0..s.count()).map(|i| s.objectAtIndex(i)).collect()
}

pub fn backup_wallpaper(mtm: MainThreadMarker) -> WallpaperState {
    let ws = NSWorkspace::sharedWorkspace();
    let mut backup = Vec::new();
    for (i, s) in screens(mtm).iter().enumerate() {
        if let Some(url) = ws.desktopImageURLForScreen(s) {
            if let Some(p) = url.path() {
                backup.push((i.to_string(), p.to_string()));
            }
        }
    }
    WallpaperState { applied: false, backup, extra: String::new() }
}

pub fn apply_wallpaper(mtm: MainThreadMarker, jpg: &[u8], file: &str) -> bool {
    let dir = config_dir().join("wallpaper");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(file);
    if std::fs::write(&path, jpg).is_err() {
        return false;
    }
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.display().to_string()));
    let ws = NSWorkspace::sharedWorkspace();
    let opts: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::new();
    let mut ok = true;
    for s in screens(mtm) {
        ok &= unsafe { ws.setDesktopImageURL_forScreen_options_error(&url, &s, &opts) }.is_ok();
    }
    ok
}

pub fn restore_wallpaper(mtm: MainThreadMarker, st: &WallpaperState) -> bool {
    let ws = NSWorkspace::sharedWorkspace();
    let opts: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::new();
    let list = screens(mtm);
    let mut ok = true;
    for (idx, path) in &st.backup {
        let Ok(i) = idx.parse::<usize>() else { continue };
        let Some(s) = list.get(i) else { continue };
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        ok &= unsafe { ws.setDesktopImageURL_forScreen_options_error(&url, s, &opts) }.is_ok();
    }
    ok
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// This process's CPU use, as a share of all logical CPUs combined
/// (the same definition the Windows build reports).
#[derive(Default)]
pub struct CpuMeter {
    last: Option<(std::time::Instant, f64)>,
    pub process: f32,
}

impl CpuMeter {
    pub fn sample(&mut self) {
        // SAFETY: getrusage only writes into the zeroed struct we pass.
        let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut ru) } != 0 {
            return;
        }
        let tv = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 * 1e-6;
        let cpu = tv(ru.ru_utime) + tv(ru.ru_stime);
        let now = std::time::Instant::now();
        if let Some((t, c)) = self.last {
            let wall = now.duration_since(t).as_secs_f64();
            let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
            if wall > 0.0 {
                self.process = ((cpu - c) / (wall * n)).clamp(0.0, 1.0) as f32;
            }
        }
        self.last = Some((now, cpu));
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WarpPoint {
    x: f64,
    y: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWarpMouseCursorPosition(p: WarpPoint) -> i32;
    fn CGAssociateMouseAndMouseCursorPosition(connected: u32) -> i32;
}

/// Move the mouse pointer (global display coordinates, points, origin at
/// the top-left of the main display). Used only while the pet dog carries
/// the pointer; the user's own mouse movement always wins.
pub fn warp_cursor(x: f32, y: f32) {
    unsafe {
        CGWarpMouseCursorPosition(WarpPoint { x: x as f64, y: y as f64 });
        // Without this the pointer ignores the mouse for a moment after a warp.
        CGAssociateMouseAndMouseCursorPosition(1);
    }
}
