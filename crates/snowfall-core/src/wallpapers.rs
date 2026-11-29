//! Desktop wallpapers bundled with Snowfall. The first one is painted by
//! Snowfall's own code; any others are licensed photographs (their
//! licences are listed in `assets/wallpaper/LICENSES.md`).

use crate::canvas::ImageId;

/// A bundled wallpaper (embedded by the app crate).
#[derive(Clone, Copy, Debug)]
pub struct Wallpaper {
    /// Short name shown in Settings.
    pub name: &'static str,
    /// File name used when it is written to disk and applied.
    pub file: &'static str,
    /// The full-size JPEG.
    pub jpg: &'static [u8],
    /// A small PNG preview for Settings.
    pub thumb_png: &'static [u8],
    /// One or two sentences for Settings, including any credit.
    pub about: &'static str,
}

/// What the Settings page needs to show one wallpaper.
#[derive(Clone, Copy, Debug)]
pub struct WallpaperView {
    pub name: &'static str,
    pub thumb: Option<ImageId>,
    pub about: &'static str,
}

/// The wallpaper to apply for a saved choice (falls back to the first).
pub fn pick(list: &'static [Wallpaper], choice: usize) -> Option<&'static Wallpaper> {
    list.get(choice).or_else(|| list.first())
}
