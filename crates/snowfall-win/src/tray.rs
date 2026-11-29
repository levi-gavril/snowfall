//! Notification-area (system tray) icon, its context menu, and native
//! popup menus shown on a thread of their own.
//!
//! A Win32 popup menu runs a modal message loop on the thread that shows
//! it. On the main thread that loop would stop the frame loop, freezing
//! the snow for as long as the menu is open, so menus are shown by
//! [`popup_menu_async`] on a short-lived thread with its own hidden window
//! (menus belong to a thread) and only the chosen id comes back.

use crate::system::UiThread;
use crate::util::WStr;
use snowfall_core::bodies::DecorKind;
use snowfall_core::config::DogConfig;
use snowfall_core::dog_menu;
use snowfall_core::engine::Command;
use snowfall_core::interaction::MenuItem;
use snowfall_core::snowman::Hat;
use snowfall_core::weather::WeatherPreset;
use std::sync::Once;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_TRAY: u32 = WM_APP + 1;

pub struct Tray {
    hwnd: HWND,
    added: bool,
    icon: HICON,
}

/// State shown in the menu: a snapshot taken when it opens, because the
/// menu itself runs on another thread.
#[derive(Clone, Debug)]
pub struct MenuState {
    pub snowing: bool,
    pub weather: WeatherPreset,
    pub interactive: bool,
    pub dock: bool,
    pub startup: bool,
    pub wallpaper_applied: bool,
    pub hotkey: String,
    pub temperature: f32,
    /// The dog's settings (its sub-menu shows and changes them).
    pub dog: DogConfig,
}

fn copy_tip(dst: &mut [u16], s: &str) {
    for (i, c) in s.encode_utf16().take(dst.len() - 1).enumerate() {
        dst[i] = c;
    }
}

impl Tray {
    pub fn new(hwnd: HWND, icon: HICON) -> Self {
        let mut t = Tray { hwnd, added: false, icon };
        t.add();
        t
    }

    fn data(&self) -> NOTIFYICONDATAW {
        let mut d = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.icon,
            ..Default::default()
        };
        copy_tip(&mut d.szTip, "Snowfall");
        d
    }

    /// (Re)add the icon, e.g. after Explorer restarted.
    pub fn add(&mut self) {
        let mut d = self.data();
        unsafe {
            self.added = Shell_NotifyIconW(NIM_ADD, &d).as_bool();
            d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
        }
    }

    pub fn set_tip(&self, text: &str) {
        let mut d = self.data();
        copy_tip(&mut d.szTip, text);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }

    pub fn notify(&self, title: &str, text: &str) {
        let mut d = self.data();
        d.uFlags |= NIF_INFO;
        copy_tip(&mut d.szInfoTitle, title);
        copy_tip(&mut d.szInfo, text);
        d.dwInfoFlags = NIIF_USER | NIIF_NOSOUND;
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
        }
    }
}

fn item(label: &str, id: u32, checked: bool, enabled: bool) -> MenuItem {
    MenuItem { enabled, ..MenuItem::action(label, id, checked) }
}

/// The tray menu for a state snapshot. Ids map back through [`command_for`].
pub fn menu_items(s: &MenuState) -> Vec<MenuItem> {
    let weather = WeatherPreset::ALL.iter().enumerate().map(|(i, p)| item(p.name(), 10 + i as u32, *p == s.weather, true)).collect();
    let temperature = vec![
        item(&format!("Now: {:+.0} °C", s.temperature), 60, false, false),
        item("Warmer (+2 °C)\tCtrl+Alt+Up", 61, false, true),
        item("Colder (−2 °C)\tCtrl+Alt+Down", 62, false, true),
        item("Reset to the weather's temperature", 63, false, true),
    ];
    let decorations = decorations().iter().enumerate().map(|(i, (name, _))| item(name, 40 + i as u32, false, true)).collect();
    vec![
        item(if s.snowing { "Pause snowfall" } else { "Resume snowfall" }, 1, false, true),
        MenuItem::sub("Change weather", weather),
        MenuItem::sub(format!("Temperature ({:+.0} °C)", s.temperature), temperature),
        MenuItem::separator(),
        item("Snowman Workshop (tools)…", 29, false, true),
        item(&format!("Interactive mode\t{}", s.hotkey), 30, s.interactive, true),
        item("Build a snowman", 31, false, true),
        item("Send snowplow", 32, false, true),
        item("Clear all snow", 33, false, true),
        MenuItem::sub("Dog", dog_menu::items(&s.dog)),
        MenuItem::sub("Drop a decoration", decorations),
        MenuItem::separator(),
        item("Liquid Glass Dock", 35, s.dock, true),
        item("Apply winter wallpaper…", 36, false, true),
        item("Restore my wallpaper", 37, false, s.wallpaper_applied),
        item("Open settings…", 38, false, true),
        item("Start with Windows", 39, s.startup, true),
        MenuItem::separator(),
        item("Quit Snowfall", 50, false, true),
    ]
}

/// The command for a tray menu id (0, a dismissed menu, gives `None`).
pub fn command_for(id: u32) -> Option<Command> {
    let id = id as usize;
    match id {
        1 => Some(Command::TogglePause),
        10..=19 if id - 10 < WeatherPreset::ALL.len() => Some(Command::SetWeather(WeatherPreset::ALL[id - 10])),
        100..=149 => dog_menu::command(id as u32),
        29 => Some(Command::Workshop),
        30 => Some(Command::ToggleInteractive),
        61 => Some(Command::Warmer),
        62 => Some(Command::Colder),
        63 => Some(Command::ResetTemperature),
        31 => Some(Command::BuildSnowman),
        32 => Some(Command::SendPlow),
        33 => Some(Command::ClearSnow),
        40..=47 => decorations().get(id - 40).map(|(_, k)| Command::AddDecoration(*k)),
        35 => Some(Command::ToggleDock),
        36 => Some(Command::ApplyWallpaper),
        37 => Some(Command::RestoreWallpaper),
        38 => Some(Command::OpenSettings),
        39 => Some(Command::ToggleStartup),
        50 => Some(Command::Quit),
        _ => None,
    }
}

pub fn decorations() -> Vec<(&'static str, DecorKind)> {
    vec![
        ("Little Christmas tree", DecorKind::Tree),
        ("Gift box", DecorKind::Gift),
        ("Lantern", DecorKind::Lantern),
        ("Candy cane", DecorKind::CandyCane),
        ("Top hat", DecorKind::Hat(Hat::TopHat)),
        ("Santa hat", DecorKind::Hat(Hat::Santa)),
        ("Carrot", DecorKind::Carrot),
        ("Scarf", DecorKind::Scarf),
    ]
}

impl Drop for Tray {
    fn drop(&mut self) {
        if self.added {
            let d = self.data();
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &d);
            }
        }
    }
}

// ------------------------------------------------------------ popup menus

/// Native popup menu for a menu model. The strings are kept in `keep`
/// until the menu is destroyed. Destroying the returned menu destroys its
/// sub-menus too.
pub(crate) fn build_menu(items: &[MenuItem], keep: &mut Vec<WStr>) -> Option<HMENU> {
    unsafe {
        let m = CreatePopupMenu().ok()?;
        for it in items {
            if it.separator {
                let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
                continue;
            }
            let w = WStr::new(&it.label);
            if !it.children.is_empty() {
                if let Some(sub) = build_menu(&it.children, keep) {
                    let _ = AppendMenuW(m, MF_POPUP, sub.0 as usize, w.pcwstr());
                }
            } else {
                let mut f = MF_STRING;
                if it.checked {
                    f |= MF_CHECKED;
                }
                if !it.enabled {
                    f |= MF_GRAYED;
                }
                let _ = AppendMenuW(m, f, it.id as usize, w.pcwstr());
            }
            keep.push(w);
        }
        Some(m)
    }
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// A hidden window on the calling thread to own its popup menu.
fn create_host() -> Option<HWND> {
    static REGISTER: Once = Once::new();
    unsafe {
        let hinst = GetModuleHandleW(None).ok()?;
        let class = WStr::new("SnowfallPopupHost");
        REGISTER.call_once(|| {
            let wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(host_proc), hInstance: hinst.into(), lpszClassName: class.pcwstr(), ..Default::default() };
            RegisterClassExW(&wc);
        });
        CreateWindowExW(WS_EX_TOOLWINDOW, class.pcwstr(), PCWSTR::null(), WS_POPUP, 0, 0, 0, 0, None, None, Some(hinst.into()), None).ok()
    }
}

/// Show the menu and wait for a choice (runs the menu's modal loop).
fn track_popup(menu: HMENU, host: HWND, at: POINT) -> u32 {
    unsafe {
        // The menu only closes on clicks elsewhere if its window is in the
        // foreground; the WM_NULL afterwards is the documented companion
        // that lets the next menu behave too (Microsoft KB135788).
        let _ = SetForegroundWindow(host);
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, at.x, at.y, None, host, None).0 as u32;
        let _ = PostMessageW(Some(host), WM_NULL, WPARAM(0), LPARAM(0));
        id
    }
}

/// Build, track and tear down a menu on the calling thread.
fn run_popup(items: &[MenuItem], at: POINT, track: impl FnOnce(HMENU, HWND, POINT) -> u32) -> u32 {
    let Some(host) = create_host() else { return 0 };
    let mut keep = Vec::new();
    let id = match build_menu(items, &mut keep) {
        Some(menu) => {
            let id = track(menu, host, at);
            unsafe {
                let _ = DestroyMenu(menu);
            }
            id
        }
        None => 0,
    };
    unsafe {
        let _ = DestroyWindow(host);
    }
    id
}

fn popup_thread(items: Vec<MenuItem>, at: POINT, track: impl FnOnce(HMENU, HWND, POINT) -> u32 + Send + 'static, done: impl FnOnce(u32) + Send + 'static) -> Option<UiThread> {
    UiThread::spawn("snowfall-menu", false, move || done(run_popup(&items, at, track)))
}

/// Show a popup menu at `at` (screen pixels) on a thread of its own, so
/// the frame loop keeps running while it is open. `done` gets the chosen
/// id, or 0 if the menu was dismissed; it runs on the menu thread and must
/// only hand the id over (e.g. through a `system::Poster`), never touch the
/// engine or graphics. Returns `None` (and drops `done`) if no thread
/// could be started. Callers show one menu at a time.
pub fn popup_menu_async(items: Vec<MenuItem>, at: (i32, i32), done: impl FnOnce(u32) + Send + 'static) -> Option<UiThread> {
    popup_thread(items, POINT { x: at.0, y: at.1 }, track_popup, done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Mailbox;
    use std::time::Duration;
    use windows::Win32::System::Threading::GetCurrentThreadId;

    fn state(dog: bool) -> MenuState {
        let dog = DogConfig { enabled: dog, ..DogConfig::default() };
        MenuState { snowing: true, weather: WeatherPreset::ALL[2], interactive: false, dock: false, startup: false, wallpaper_applied: false, hotkey: "Ctrl+Alt+S".into(), temperature: -3.0, dog }
    }

    fn leaves(items: &[MenuItem], out: &mut Vec<MenuItem>) {
        for it in items {
            if it.children.is_empty() {
                if !it.separator {
                    out.push(it.clone());
                }
            } else {
                leaves(&it.children, out);
            }
        }
    }

    #[test]
    fn the_dog_has_a_sub_menu_of_its_own() {
        use snowfall_core::bodies::Toy;
        use snowfall_core::dog::Trick;
        for dog in [false, true] {
            let items = menu_items(&state(dog));
            let sub = items.iter().find(|i| i.label == "Dog").expect("a Dog sub-menu");
            assert!(items.iter().all(|i| !(70..=72).contains(&i.id)), "no loose dog items left in the main menu");
            let by_id = |id: u32| sub.children.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("item {id}"));
            assert_eq!(by_id(dog_menu::ON).checked, dog, "Dog on the desktop is ticked while it is");
            assert_eq!(by_id(dog_menu::WHISTLE).enabled, dog, "whistling needs the dog");
            assert_eq!(by_id(dog_menu::CALL).enabled, dog);
            let labels: Vec<&str> = sub.children.iter().map(|i| i.label.as_str()).collect();
            for want in ["Toys", "Tricks", "Treat", "Coat", "Nap time", "Plays with my pointer"] {
                assert!(labels.contains(&want), "{want} in {labels:?}");
            }
        }
        assert_eq!(command_for(dog_menu::WHISTLE), Some(Command::Whistle));
        assert_eq!(command_for(dog_menu::TOY + 3), Some(Command::DropToy(Toy::Frisbee)));
        assert_eq!(command_for(dog_menu::TRICK + 2), Some(Command::DogTrick(Trick::PlayDead)));
        assert_eq!(command_for(dog_menu::ON), Some(Command::ToggleDog));
    }

    #[test]
    fn every_item_id_is_unique_and_enabled_items_have_commands() {
        let mut all = Vec::new();
        leaves(&menu_items(&state(true)), &mut all);
        let mut ids: Vec<u32> = all.iter().map(|i| i.id).collect();
        ids.sort_unstable();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "duplicate menu ids");
        for it in all.iter().filter(|i| i.enabled) {
            assert!(command_for(it.id).is_some(), "no command for {:?} ({})", it.label, it.id);
        }
        assert_eq!(command_for(0), None, "a dismissed menu does nothing");
        assert_eq!(command_for(60), None, "the temperature read-out is not a command");
    }

    /// Runs the whole popup path on its own thread — hidden host window,
    /// native menu, result posted back — with a stand-in for the modal
    /// TrackPopupMenu call, so nothing appears on screen.
    #[test]
    fn menu_thread_builds_the_menu_and_reports_the_choice() {
        let main = unsafe { GetCurrentThreadId() };
        let mail: Mailbox<(u32, bool)> = Mailbox::new(None, 0);
        let post = mail.poster();
        let checks = mail.poster();
        let fake_track = move |menu: HMENU, host: HWND, at: POINT| unsafe {
            let mut pid = 0;
            let owner = GetWindowThreadProcessId(host, Some(&mut pid));
            let own_thread = owner == GetCurrentThreadId() && owner != main && !IsWindowVisible(host).as_bool();
            let grayed = |id: u32| GetMenuState(menu, id, MF_BYCOMMAND) & MF_GRAYED.0 != 0;
            let checked = |id: u32| GetMenuState(menu, id, MF_BYCOMMAND) & MF_CHECKED.0 != 0;
            let shape = GetMenuItemCount(Some(menu)) == menu_items(&state(true)).len() as i32 && GetMenuItemID(menu, 0) == 1 && !GetSubMenu(menu, 1).is_invalid();
            // MF_BYCOMMAND finds the dog's items inside its sub-menu.
            let flags = !grayed(dog_menu::WHISTLE) && checked(dog_menu::ON) && grayed(60) && GetMenuState(menu, 12, MF_BYCOMMAND) != u32::MAX;
            checks.post((0, own_thread && shape && flags && at.x == 5 && at.y == 7));
            dog_menu::WHISTLE
        };
        popup_thread(menu_items(&state(true)), POINT { x: 5, y: 7 }, fake_track, move |id| post.post((id, true))).expect("thread");
        let (_, ok) = mail.recv_timeout(Duration::from_secs(10)).expect("menu checks");
        assert!(ok, "menu built on its own thread with a hidden host and the right items");
        let (id, _) = mail.recv_timeout(Duration::from_secs(10)).expect("menu result");
        assert_eq!(command_for(id), Some(Command::Whistle));
    }

    #[test]
    fn dismissed_menu_reports_zero() {
        let mail: Mailbox<u32> = Mailbox::new(None, 0);
        let post = mail.poster();
        popup_thread(menu_items(&state(false)), POINT::default(), |_, _, _| 0, move |id| post.post(id)).expect("thread");
        assert_eq!(mail.recv_timeout(Duration::from_secs(10)), Some(0));
    }
}
