//! Snowfall — a living, interactive winter desktop.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Bundled wallpapers (the first is painted by Snowfall's own code).
#[cfg(any(windows, target_os = "macos"))]
static WALLPAPERS: &[snowfall_core::wallpapers::Wallpaper] = &[snowfall_core::wallpapers::Wallpaper {
    name: "Alpine cabin",
    file: "snowfall-alpine-cabin-3840x2160.jpg",
    jpg: include_bytes!("../../assets/wallpaper/snowfall-alpine-cabin-3840x2160.jpg"),
    thumb_png: include_bytes!("../../assets/wallpaper/snowfall-alpine-cabin-thumb.png"),
    about: "3840 × 2160 · painted for Snowfall: a warmly lit log cabin, snow-covered pines, distant mountains and string lights under a midnight-blue sky.",
}];

#[cfg(windows)]
fn main() {
    let assets = snowfall_win::Assets { wallpapers: WALLPAPERS, icon_png: include_bytes!("../../assets/icon/icon-256.png") };
    std::process::exit(snowfall_win::run(assets));
}

#[cfg(target_os = "macos")]
fn main() {
    let assets = snowfall_mac::Assets { wallpapers: WALLPAPERS, icon_png: include_bytes!("../../assets/icon/icon-256.png") };
    std::process::exit(snowfall_mac::run(assets));
}

#[cfg(not(any(windows, target_os = "macos")))]
fn main() {
    eprintln!("Snowfall supports Windows and macOS.");
}
