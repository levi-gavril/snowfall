//! OS integration: single instance, per-user startup, wallpaper, power
//! state, CPU load, hotkeys, simple dialogs and the popup threads that keep
//! modal UI off the frame loop. Everything here uses supported per-user
//! APIs; nothing requires administrator rights.

use crate::util::{from_wide, local_dir, WStr};
use snowfall_core::config::{Hotkey, WallpaperState};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use windows::core::{Result, BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, GetCurrentThreadId, GetProcessTimes, GetSystemTimes};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper, DESKTOP_WALLPAPER_POSITION, DWPOS_FILL};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const MUTEX_NAME: &str = "Local\\Snowfall.SingleInstance.v1";
pub const MSG_WINDOW_CLASS: &str = "SnowfallMessageWindow";
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "Snowfall";

/// Returns the mutex handle if we are the first instance; `None` if
/// another instance already runs (it has been asked to show settings).
pub fn acquire_single_instance(show_msg: u32) -> Option<HANDLE> {
    unsafe {
        let name = WStr::new(MUTEX_NAME);
        let h = CreateMutexW(None, true, name.pcwstr()).ok()?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let class = WStr::new(MSG_WINDOW_CLASS);
            if let Ok(other) = FindWindowW(class.pcwstr(), PCWSTR::null()) {
                let _ = PostMessageW(Some(other), show_msg, WPARAM(0), LPARAM(0));
            }
            let _ = CloseHandle(h);
            return None;
        }
        Some(h)
    }
}

// ---------------------------------------------------------------- startup

fn exe_path() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()
}

/// The raw command line of Snowfall's per-user startup entry, if any.
pub fn startup_entry() -> Option<String> {
    let key = WStr::new(RUN_KEY);
    let val = WStr::new(RUN_VALUE);
    let mut buf = [0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    unsafe {
        let r = RegGetValueW(HKEY_CURRENT_USER, key.pcwstr(), val.pcwstr(), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len));
        if r != ERROR_SUCCESS {
            return None;
        }
    }
    Some(from_wide(&buf))
}

pub fn startup_enabled() -> bool {
    // Only count it as enabled if it points at this executable.
    startup_entry().is_some_and(|v| v.to_lowercase().contains(&exe_path().to_lowercase()))
}

pub fn set_startup(on: bool) -> bool {
    let key = WStr::new(RUN_KEY);
    let val = WStr::new(RUN_VALUE);
    unsafe {
        if on {
            let cmd = format!("\"{}\" --autostart", exe_path());
            let data: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
            let r = RegSetKeyValueW(HKEY_CURRENT_USER, key.pcwstr(), val.pcwstr(), REG_SZ.0, Some(data.as_ptr() as *const _), (data.len() * 2) as u32);
            r == ERROR_SUCCESS
        } else {
            let r = RegDeleteKeyValueW(HKEY_CURRENT_USER, key.pcwstr(), val.pcwstr());
            r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND
        }
    }
}

// -------------------------------------------------------------- wallpaper

fn take_pwstr(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn wallpaper_api() -> Result<IDesktopWallpaper> {
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

fn monitor_ids(api: &IDesktopWallpaper) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let n = api.GetMonitorDevicePathCount().unwrap_or(0);
        for i in 0..n {
            if let Ok(p) = api.GetMonitorDevicePathAt(i) {
                out.push(take_pwstr(p));
            }
        }
    }
    out
}

/// Initialise COM on the calling thread (single-threaded apartment).
pub fn init_com() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
}

/// The wallpaper image currently shown on each monitor, as
/// (monitor device path, image path). The path is empty for a solid colour.
pub fn current_wallpapers() -> Result<Vec<(String, String)>> {
    let api = wallpaper_api()?;
    Ok(monitor_ids(&api)
        .into_iter()
        .map(|id| {
            let w = WStr::new(&id);
            let path = unsafe { api.GetWallpaper(w.pcwstr()).map(take_pwstr).unwrap_or_default() };
            (id, path)
        })
        .collect())
}

/// Wait until Windows reports the expected image on the given monitors.
/// `expect` holds (monitor id, image path); monitors not listed are ignored.
/// Windows applies wallpaper changes through Explorer, so allow a moment.
fn wait_for_wallpapers(expect: &[(String, String)], timeout: std::time::Duration) -> bool {
    let start = std::time::Instant::now();
    loop {
        if let Ok(now) = current_wallpapers() {
            let ok = expect.iter().all(|(id, want)| now.iter().any(|(nid, p)| nid == id && p.eq_ignore_ascii_case(want)));
            if ok && !expect.is_empty() {
                return true;
            }
        }
        if start.elapsed() >= timeout {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

fn reg_string(root: HKEY, key: &str, value: &str) -> Option<String> {
    let (k, v) = (WStr::new(key), WStr::new(value));
    let mut buf = [0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe { RegGetValueW(root, k.pcwstr(), v.pcwstr(), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len)) };
    (r == ERROR_SUCCESS).then(|| from_wide(&buf))
}

fn reg_dword(root: HKEY, key: &str, value: &str) -> Option<u32> {
    let (k, v) = (WStr::new(key), WStr::new(value));
    let mut out = 0u32;
    let mut len = 4u32;
    let r = unsafe { RegGetValueW(root, k.pcwstr(), v.pcwstr(), RRF_RT_REG_DWORD, None, Some(&mut out as *mut u32 as *mut _), Some(&mut len)) };
    (r == ERROR_SUCCESS).then_some(out)
}

/// If the desktop background is locked by Group Policy (typical on work
/// PCs), a short description of the policy that does it.
pub fn wallpaper_policy() -> Option<String> {
    const SYSTEM: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\System";
    const ACTIVE: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\ActiveDesktop";
    for (root, name) in [(HKEY_CURRENT_USER, "user"), (HKEY_LOCAL_MACHINE, "machine")] {
        if let Some(w) = reg_string(root, SYSTEM, "Wallpaper").filter(|w| !w.is_empty()) {
            return Some(format!("{name} policy sets the wallpaper to {w}"));
        }
        if reg_dword(root, ACTIVE, "NoChangingWallPaper") == Some(1) {
            return Some(format!("{name} policy prevents changing the wallpaper"));
        }
    }
    None
}

fn not_applied() -> windows::core::Error {
    windows::core::Error::new(E_ACCESSDENIED, "Windows did not apply the wallpaper change")
}

/// Save the current wallpaper(s) so they can be restored later. Files
/// living in Windows' transient theme cache are copied to a safe place.
pub fn backup_wallpaper() -> Result<WallpaperState> {
    let api = wallpaper_api()?;
    let dir = local_dir().join("wallpaper-backup");
    let _ = std::fs::create_dir_all(&dir);
    let mut backup = Vec::new();
    for (i, id) in monitor_ids(&api).into_iter().enumerate() {
        let w = WStr::new(&id);
        let path = unsafe { api.GetWallpaper(w.pcwstr()).map(take_pwstr).unwrap_or_default() };
        let mut keep = path.clone();
        let lower = path.to_lowercase();
        let transient = lower.contains("\\microsoft\\windows\\themes\\") || !std::path::Path::new(&path).exists();
        if !path.is_empty() && transient && std::path::Path::new(&path).exists() {
            let dst = dir.join(format!("monitor{i}.jpg"));
            if std::fs::copy(&path, &dst).is_ok() {
                keep = dst.display().to_string();
            }
        }
        backup.push((id, keep));
    }
    let pos = unsafe { api.GetPosition().map(|p| p.0).unwrap_or(DWPOS_FILL.0) };
    let bg = unsafe { api.GetBackgroundColor().map(|c| c.0).unwrap_or(0) };
    Ok(WallpaperState { applied: false, backup, extra: format!("pos={pos};bg={bg}") })
}

/// Write the bundled wallpaper to disk and apply it to all monitors.
pub fn apply_wallpaper(jpg: &[u8], file: &str) -> Result<()> {
    let dir = local_dir().join("wallpaper");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(file);
    std::fs::write(&path, jpg).map_err(|_| windows::core::Error::from_hresult(E_FAIL))?;
    let api = wallpaper_api()?;
    let path = path.display().to_string();
    let p = WStr::new(&path);
    unsafe {
        api.SetPosition(DWPOS_FILL)?;
        api.SetWallpaper(PCWSTR::null(), p.pcwstr())?;
    }
    // SetWallpaper can report success while nothing changes (for example
    // when a policy locks the background), so check what Windows now shows.
    let expect: Vec<(String, String)> = monitor_ids(&api).into_iter().map(|id| (id, path.clone())).collect();
    if wait_for_wallpapers(&expect, std::time::Duration::from_secs(3)) {
        Ok(())
    } else {
        Err(not_applied())
    }
}

pub fn restore_wallpaper(state: &WallpaperState) -> Result<()> {
    let api = wallpaper_api()?;
    let ids = monitor_ids(&api);
    let mut pos = DWPOS_FILL.0;
    let mut bg = None;
    for part in state.extra.split(';') {
        if let Some(v) = part.strip_prefix("pos=") {
            pos = v.parse().unwrap_or(pos);
        }
        if let Some(v) = part.strip_prefix("bg=") {
            bg = v.parse::<u32>().ok();
        }
    }
    unsafe {
        if let Some(c) = bg {
            let _ = api.SetBackgroundColor(COLORREF(c));
        }
        let _ = api.SetPosition(DESKTOP_WALLPAPER_POSITION(pos));
        // Restore every monitor even if one fails; report the first error.
        let mut first_err = None;
        let mut any_picture = false;
        for (id, path) in &state.backup {
            if !ids.contains(id) || path.is_empty() {
                continue;
            }
            any_picture = true;
            let i = WStr::new(id);
            let p = WStr::new(path);
            if let Err(e) = api.SetWallpaper(i.pcwstr(), p.pcwstr()) {
                first_err.get_or_insert(e);
            }
        }
        if !any_picture && !state.backup.is_empty() {
            // The user had a solid colour and no picture: switch the picture off.
            if let Err(e) = api.Enable(false) {
                first_err.get_or_insert(e);
            }
        }
        if let Some(e) = first_err {
            return Err(e);
        }
    }
    let expect: Vec<(String, String)> = state.backup.iter().filter(|(id, p)| ids.contains(id) && !p.is_empty()).cloned().collect();
    if expect.is_empty() || wait_for_wallpapers(&expect, std::time::Duration::from_secs(3)) {
        Ok(())
    } else {
        Err(not_applied())
    }
}

// ------------------------------------------------------------------ power

pub struct PowerState {
    pub on_battery: bool,
    pub battery_saver: bool,
}

pub fn power_state() -> PowerState {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe {
        if GetSystemPowerStatus(&mut s).is_ok() {
            return PowerState { on_battery: s.ACLineStatus == 0, battery_saver: s.SystemStatusFlag == 1 };
        }
    }
    PowerState { on_battery: false, battery_saver: false }
}

fn ft(f: FILETIME) -> u64 {
    ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
}

/// Measures system-wide and own-process CPU usage between calls.
#[derive(Default)]
pub struct CpuMeter {
    last: Option<(u64, u64, u64, u64)>,
    pub system: f32,
    pub process: f32,
}

impl CpuMeter {
    pub fn sample(&mut self) {
        unsafe {
            let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
            if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_err() {
                return;
            }
            let (mut c, mut e, mut pk, mut pu) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
            let _ = GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut pk, &mut pu);
            let now = (ft(idle), ft(kernel) + ft(user), ft(pk) + ft(pu), 0u64);
            if let Some(prev) = self.last {
                let total = now.1.saturating_sub(prev.1);
                let idle_d = now.0.saturating_sub(prev.0);
                if total > 0 {
                    self.system = (1.0 - idle_d as f32 / total as f32).clamp(0.0, 1.0);
                    // Process share of all logical CPUs combined.
                    self.process = (now.2.saturating_sub(prev.2) as f32 / total as f32).clamp(0.0, 1.0);
                }
            }
            self.last = Some(now);
        }
    }
}

// ---------------------------------------------------------------- hotkeys

pub fn hotkey_vk(key: &str) -> Option<u32> {
    let k = key.trim().to_uppercase();
    match k.as_str() {
        "UP" => return Some(VK_UP.0 as u32),
        "DOWN" => return Some(VK_DOWN.0 as u32),
        "LEFT" => return Some(VK_LEFT.0 as u32),
        "RIGHT" => return Some(VK_RIGHT.0 as u32),
        _ => {}
    }
    if k.len() == 1 {
        let c = k.chars().next()?;
        if c.is_ascii_alphanumeric() {
            return Some(c as u32);
        }
    }
    if let Some(n) = k.strip_prefix('F') {
        let n: u32 = n.parse().ok()?;
        if (1..=12).contains(&n) {
            return Some(VK_F1.0 as u32 + n - 1);
        }
    }
    None
}

pub fn register_hotkey(hwnd: HWND, id: i32, hk: &Hotkey) -> bool {
    let Some(vk) = hotkey_vk(&hk.key) else { return false };
    let mut mods = MOD_NOREPEAT;
    if hk.ctrl {
        mods |= MOD_CONTROL;
    }
    if hk.alt {
        mods |= MOD_ALT;
    }
    if hk.shift {
        mods |= MOD_SHIFT;
    }
    if hk.win {
        mods |= MOD_WIN;
    }
    unsafe {
        let _ = UnregisterHotKey(Some(hwnd), id);
        RegisterHotKey(Some(hwnd), id, mods, vk).is_ok()
    }
}

// ---------------------------------------------------------- popup threads

/// A modal popup (menu, message box, file dialog) or slow shell call on a
/// short-lived thread of its own.
///
/// Win32 menus and dialogs run a modal message loop on the thread that
/// shows them. On the main thread that loop would stop the frame loop, and
/// the snow would freeze for as long as they are open. A job on a
/// `UiThread` uses only plain data, USER32 and COM objects it creates
/// itself (never the engine or the graphics device, which belong to the
/// main thread) and hands its result back through a [`Poster`].
pub struct UiThread {
    tid: Arc<AtomicU32>,
}

impl UiThread {
    /// Run `job` on a new thread. With `com` the thread first joins a
    /// single-threaded COM apartment (shell dialogs, IDesktopWallpaper).
    /// `None`, with `job` dropped unrun, if no thread could be started.
    pub fn spawn(name: &str, com: bool, job: impl FnOnce() + Send + 'static) -> Option<UiThread> {
        let tid = Arc::new(AtomicU32::new(0));
        let shared = tid.clone();
        let spawned = std::thread::Builder::new().name(name.to_owned()).spawn(move || {
            shared.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
            let com_ok = com && unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
            job();
            if com_ok {
                unsafe { CoUninitialize() };
            }
        });
        match spawned {
            Ok(_) => Some(UiThread { tid }),
            Err(e) => {
                crate::logf!("could not start the {name} thread: {e}");
                None
            }
        }
    }

    /// Bring the thread's visible window (its dialog) to the front, e.g.
    /// when the user asks again for something that is already open.
    pub fn bring_to_front(&self) {
        unsafe extern "system" fn first_visible(h: HWND, lp: LPARAM) -> BOOL {
            if IsWindowVisible(h).as_bool() {
                *(lp.0 as *mut HWND) = h;
                return false.into();
            }
            true.into()
        }
        let tid = self.tid.load(Ordering::Acquire);
        if tid == 0 {
            return;
        }
        let mut found = HWND::default();
        unsafe {
            let _ = EnumThreadWindows(tid, Some(first_visible), LPARAM(&mut found as *mut HWND as isize));
            if !found.0.is_null() {
                let _ = SetForegroundWindow(found);
            }
        }
    }
}

/// Results from popup threads for the main thread: a channel, plus a
/// posted window message that wakes the main loop (it sleeps in
/// MsgWaitForMultipleObjectsEx) as soon as a result arrives. The receiver
/// only drains the channel, so the wake message itself carries nothing.
pub struct Mailbox<T> {
    tx: Sender<T>,
    rx: Receiver<T>,
    wake: isize,
    msg: u32,
}

impl<T: Send> Mailbox<T> {
    /// `wake` (a window of the receiving thread) gets `msg` posted for
    /// every result; `None` for no wake-up (tests).
    pub fn new(wake: Option<HWND>, msg: u32) -> Self {
        let (tx, rx) = channel();
        Mailbox { tx, rx, wake: hwnd_to_send(wake), msg }
    }

    pub fn poster(&self) -> Poster<T> {
        Poster { tx: self.tx.clone(), wake: self.wake, msg: self.msg }
    }

    pub fn try_recv(&self) -> Option<T> {
        self.rx.try_recv().ok()
    }

    pub fn recv_timeout(&self, timeout: std::time::Duration) -> Option<T> {
        self.rx.recv_timeout(timeout).ok()
    }
}

/// The sending end of a [`Mailbox`]; can be moved to any thread.
pub struct Poster<T> {
    tx: Sender<T>,
    wake: isize,
    msg: u32,
}

impl<T> Clone for Poster<T> {
    fn clone(&self) -> Self {
        Poster { tx: self.tx.clone(), wake: self.wake, msg: self.msg }
    }
}

impl<T> Poster<T> {
    pub fn post(&self, value: T) {
        if self.tx.send(value).is_ok() {
            if let Some(h) = hwnd_from_send(self.wake) {
                unsafe {
                    let _ = PostMessageW(Some(h), self.msg, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
}

/// Window handles cross to popup threads as plain integers (`HWND` is not
/// `Send`); they are only used there as a dialog owner or post target.
fn hwnd_to_send(h: Option<HWND>) -> isize {
    h.map(|h| h.0 as isize).unwrap_or(0)
}

fn hwnd_from_send(h: isize) -> Option<HWND> {
    (h != 0).then_some(HWND(h as *mut _))
}

// ---------------------------------------------------------------- dialogs

/// Yes/No message box. Blocks the calling thread; on the main thread use
/// [`confirm_async`] instead so the snow keeps falling.
pub fn confirm(owner: Option<HWND>, title: &str, text: &str) -> bool {
    let t = WStr::new(title);
    let m = WStr::new(text);
    unsafe { MessageBoxW(owner, m.pcwstr(), t.pcwstr(), MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND) == IDYES }
}

/// Information message box. Blocks the calling thread; on the main thread
/// use [`info_async`] instead (this one is for startup failures, before
/// there is any snow).
pub fn info(owner: Option<HWND>, title: &str, text: &str) {
    let t = WStr::new(title);
    let m = WStr::new(text);
    unsafe {
        MessageBoxW(owner, m.pcwstr(), t.pcwstr(), MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND);
    }
}

/// [`confirm`] on a popup thread. `owner` (a main-thread window, usually
/// the settings window) is disabled while the box is up, as with a
/// same-thread dialog. `done(yes)` runs on the popup thread.
pub fn confirm_async(owner: Option<HWND>, title: &str, text: &str, done: impl FnOnce(bool) + Send + 'static) -> Option<UiThread> {
    let (owner, title, text) = (hwnd_to_send(owner), title.to_owned(), text.to_owned());
    UiThread::spawn("snowfall-dialog", false, move || done(confirm(hwnd_from_send(owner), &title, &text)))
}

/// [`info`] on a popup thread; `done` runs there once it is closed.
pub fn info_async(owner: Option<HWND>, title: &str, text: &str, done: impl FnOnce() + Send + 'static) -> Option<UiThread> {
    let (owner, title, text) = (hwnd_to_send(owner), title.to_owned(), text.to_owned());
    UiThread::spawn("snowfall-dialog", false, move || {
        info(hwnd_from_send(owner), &title, &text);
        done();
    })
}

/// [`pick_app_file`] on a popup thread with its own COM apartment.
pub fn pick_app_file_async(owner: Option<HWND>, done: impl FnOnce(Option<String>) + Send + 'static) -> Option<UiThread> {
    let owner = hwnd_to_send(owner);
    UiThread::spawn("snowfall-file-dialog", true, move || done(pick_app_file(hwnd_from_send(owner))))
}

/// The application icon from the executable's resources at a given size.
pub fn app_icon(size: i32) -> Option<HICON> {
    unsafe {
        let hinst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok()?;
        // MAKEINTRESOURCE(1): the icon resource id written by build.rs.
        #[allow(clippy::manual_dangling_ptr)]
        let id = PCWSTR(1usize as *const u16);
        let h = LoadImageW(Some(hinst.into()), id, IMAGE_ICON, size, size, LR_DEFAULTCOLOR).ok()?;
        Some(HICON(h.0))
    }
}

/// Let the user pick an application or shortcut to pin to the dock.
/// Blocks the calling thread (see [`pick_app_file_async`]), which must be
/// in a single-threaded COM apartment.
pub fn pick_app_file(owner: Option<HWND>) -> Option<String> {
    use windows::Win32::System::Com::CLSCTX_INPROC_SERVER;
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let n1 = WStr::new("Apps and shortcuts");
        let s1 = WStr::new("*.exe;*.lnk;*.url");
        let n2 = WStr::new("All files");
        let s2 = WStr::new("*.*");
        let specs = [COMDLG_FILTERSPEC { pszName: n1.pcwstr(), pszSpec: s1.pcwstr() }, COMDLG_FILTERSPEC { pszName: n2.pcwstr(), pszSpec: s2.pcwstr() }];
        let _ = dlg.SetFileTypes(&specs);
        let title = WStr::new("Pin an app to the Snowfall dock");
        let _ = dlg.SetTitle(title.pcwstr());
        dlg.Show(owner).ok()?;
        let item = dlg.GetResult().ok()?;
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        Some(take_pwstr(p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn ui_thread_runs_the_job_elsewhere_in_a_com_apartment() {
        let main = unsafe { GetCurrentThreadId() };
        let mail: Mailbox<(u32, bool)> = Mailbox::new(None, 0);
        let post = mail.poster();
        UiThread::spawn("snowfall-test", true, move || {
            // S_FALSE: the thread is already in the apartment UiThread set up.
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            if hr.is_ok() {
                unsafe { CoUninitialize() };
            }
            post.post((unsafe { GetCurrentThreadId() }, hr == S_FALSE));
        })
        .expect("thread");
        let (tid, in_sta) = mail.recv_timeout(Duration::from_secs(10)).expect("result");
        assert_ne!(tid, main);
        assert!(in_sta);
    }

    /// A result posted from another thread wakes the receiving thread's
    /// message loop through its window, then comes out of the mailbox.
    #[test]
    fn poster_wakes_the_receiving_window() {
        const WAKE: u32 = WM_APP + 3;
        let class = WStr::new("STATIC");
        let hwnd = unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), class.pcwstr(), PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None) }.expect("message-only window");
        let mail: Mailbox<u32> = Mailbox::new(Some(hwnd), WAKE);
        let post = mail.poster();
        assert_eq!(mail.try_recv(), None);
        std::thread::spawn(move || post.post(42));
        let start = Instant::now();
        let mut woken = false;
        while !woken && start.elapsed() < Duration::from_secs(10) {
            unsafe {
                MsgWaitForMultipleObjectsEx(None, 100, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
                    woken |= msg.message == WAKE;
                }
            }
        }
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        assert!(woken, "wake message arrived");
        assert_eq!(mail.try_recv(), Some(42));
        assert_eq!(mail.try_recv(), None);
    }
}
