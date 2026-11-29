//! Apply-then-restore of the desktop wallpaper through IDesktopWallpaper.
//!
//! This changes the visible desktop background, so it never runs by
//! accident: it is ignored by default AND needs
//! `SNOWFALL_ALLOW_WALLPAPER_TEST=1`. CI runs it on a disposable runner:
//! `cargo test -p snowfall-win --test wallpaper -- --ignored`.
#![cfg(windows)]

use snowfall_win::system::{apply_wallpaper, backup_wallpaper, current_wallpapers, init_com, restore_wallpaper, wallpaper_policy};

const JPG: &[u8] = include_bytes!("../../../assets/wallpaper/snowfall-alpine-cabin-3840x2160.jpg");

fn explorer_running() -> bool {
    std::process::Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq explorer.exe", "/NH"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains("explorer.exe"))
        .unwrap_or(false)
}

#[test]
#[ignore = "changes the desktop wallpaper; for disposable CI machines"]
fn wallpaper_apply_and_restore() {
    if std::env::var("SNOWFALL_ALLOW_WALLPAPER_TEST").as_deref() != Ok("1") {
        eprintln!("skipped: set SNOWFALL_ALLOW_WALLPAPER_TEST=1 to allow changing the wallpaper");
        return;
    }
    init_com();
    let before = current_wallpapers().expect("read wallpapers");
    eprintln!("before: {before:?}");
    assert!(!before.is_empty(), "IDesktopWallpaper reports no monitors; nothing can be verified");

    let state = backup_wallpaper().expect("backup");
    assert_eq!(state.backup.len(), before.len(), "one backup entry per monitor");

    match apply_wallpaper(JPG, "snowfall-alpine-cabin-3840x2160.jpg") {
        Ok(()) => {
            // apply_wallpaper itself waits until Windows shows the new image.
            let applied = current_wallpapers().expect("read after apply");
            eprintln!("applied: {applied:?}");
            for (id, path) in &applied {
                assert!(path.to_lowercase().ends_with("snowfall-alpine-cabin-3840x2160.jpg"), "monitor {id} shows {path}");
            }
            restore_wallpaper(&state).expect("restore");
            let after = current_wallpapers().expect("read after restore");
            eprintln!("after: {after:?}");
            for ((id, saved), (_, now)) in state.backup.iter().zip(&after) {
                // A picture from Windows' theme cache is restored from Snowfall's
                // safe copy, so compare with what the backup recorded.
                assert!(now.eq_ignore_ascii_case(saved), "monitor {id}: expected {saved:?}, got {now:?}");
            }
            eprintln!("VERIFIED: wallpaper applied and the previous one restored");
        }
        Err(e) => {
            // Snowfall must notice the refusal instead of reporting success,
            // and the desktop must be left as it was.
            let policy = wallpaper_policy();
            let explorer = explorer_running();
            let _ = restore_wallpaper(&state);
            let after = current_wallpapers().expect("read after refusal");
            eprintln!("apply refused: {e}; policy: {policy:?}; explorer running: {explorer}; after: {after:?}");
            for ((id, was), (_, now)) in before.iter().zip(&after) {
                assert!(now.eq_ignore_ascii_case(was), "monitor {id} changed although the apply was refused: {was:?} -> {now:?}");
            }
            assert!(policy.is_some() || !explorer, "Windows refused the wallpaper change for an unknown reason");
            eprintln!("NOT VERIFIED HERE: this machine cannot change its wallpaper; only the refusal path was checked");
        }
    }
}
