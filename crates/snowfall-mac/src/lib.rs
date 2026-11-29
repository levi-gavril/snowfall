//! macOS platform layer for Snowfall.
//!
//! * One borderless, click-through overlay window per screen at status
//!   window level, joined to all Spaces, drawn with CoreGraphics.
//! * Window tracking with `CGWindowListCopyWindowInfo` (geometry only — no
//!   Accessibility or Screen Recording permission is required).
//! * Menu bar item, settings window with an NSVisualEffectView backdrop,
//!   NSWorkspace wallpaper management, LaunchAgent login item, AudioQueue.
#![cfg(target_os = "macos")]

mod app;
mod audio;
mod cgcanvas;
mod system;

pub use snowfall_core::wallpapers::Wallpaper;

/// Assets embedded in the executable by the app crate.
#[derive(Clone, Copy)]
pub struct Assets {
    /// Bundled 4K wallpapers; the first is the painted alpine cabin.
    pub wallpapers: &'static [snowfall_core::wallpapers::Wallpaper],
    pub icon_png: &'static [u8],
}

/// Entry point used by `Snowfall.app` on macOS.
pub fn run(assets: Assets) -> i32 {
    app::run(assets)
}
