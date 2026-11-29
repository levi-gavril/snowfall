//! Windows platform layer for Snowfall.
//!
//! * Overlays: one transparent, click-through, topmost window per monitor
//!   rendered with Direct2D through DirectComposition.
//! * Window tracking: `SetWinEventHook` + `EnumWindows` (no injection);
//!   optionally the positions of buttons and panels inside apps through UI
//!   Automation (geometry only, never text).
//! * Tray icon, global hotkeys, per-user startup, wallpaper management,
//!   power/session awareness, WASAPI audio, settings window and dock.
#![cfg(windows)]

pub mod app;
pub mod audio_out;
pub mod dock;
pub mod gfx;
pub mod monitors;
pub mod overlay;
pub mod settings_window;
pub mod system;
pub mod tracker;
pub mod tray;
pub mod uia;
pub mod util;

use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

/// Assets embedded in the executable by the app crate.
#[derive(Clone, Copy)]
pub struct Assets {
    /// Bundled 4K wallpapers; the first is the painted alpine cabin.
    pub wallpapers: &'static [snowfall_core::wallpapers::Wallpaper],
    /// 256×256 application icon (PNG) for in-app use.
    pub icon_png: &'static [u8],
}

pub use snowfall_core::cli::Options;
pub use snowfall_core::wallpapers::Wallpaper;

pub fn parse_args() -> Options {
    Options::from_env()
}

/// Entry point used by `Snowfall.exe` on Windows.
pub fn run(assets: Assets) -> i32 {
    let opts = parse_args();
    unsafe {
        if opts.bench_seconds.is_some() {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    util::init_log();
    let Some(_mutex) = system::acquire_single_instance(app::WM_APP_SHOW) else {
        return 0;
    };
    let open_settings = opts.open_settings;
    let page = opts.page;
    match app::App::new(opts, assets) {
        Ok(mut app) => {
            if open_settings {
                app.open_settings();
                if let (Some(p), Some(s)) = (page, app.settings.as_mut()) {
                    s.set_page(p);
                }
            }
            app.run()
        }
        Err(e) => {
            logf!("startup failed: {e:?}");
            system::info(None, "Snowfall", &format!("Snowfall could not start its graphics: {e}"));
            1
        }
    }
}
