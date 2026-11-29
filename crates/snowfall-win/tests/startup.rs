//! Round trip of the per-user startup entry in the real registry
//! (HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Snowfall).
//!
//! Ignored by default because it touches the signed-in user's registry.
//! Run it with `cargo test -p snowfall-win --test startup -- --ignored`.
//! It refuses to run if a Snowfall startup entry already exists, so it can
//! never change a real setting, and it removes the entry it creates.
#![cfg(windows)]

use snowfall_core::cli::Options;
use snowfall_win::system::{set_startup, startup_enabled, startup_entry};

#[test]
#[ignore = "writes to the current user's Run key"]
fn startup_entry_round_trip() {
    if let Some(existing) = startup_entry() {
        eprintln!("skipped: a Snowfall startup entry already exists ({existing}); leaving it alone");
        return;
    }
    assert!(!startup_enabled());

    assert!(set_startup(true), "creating the entry failed");
    let entry = startup_entry().expect("entry written");
    let cleanup_ok = set_startup(false);

    let exe = std::env::current_exe().unwrap().display().to_string();
    assert_eq!(entry, format!("\"{exe}\" --autostart"), "quoted path plus --autostart");
    assert!(Options::parse(["--autostart"]).autostart);
    assert!(cleanup_ok, "removing the entry failed");
    assert_eq!(startup_entry(), None, "entry removed");
    assert!(!startup_enabled());
    assert!(set_startup(false), "removing a missing entry is not an error");
}
