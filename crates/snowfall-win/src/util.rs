//! Small Win32 helpers: wide strings, per-user paths and a tiny logger.

use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use windows::core::PCWSTR;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Keep the buffer alive while the PCWSTR is used.
pub struct WStr(pub Vec<u16>);
impl WStr {
    pub fn new(s: &str) -> Self {
        WStr(wide(s))
    }
    pub fn pcwstr(&self) -> PCWSTR {
        PCWSTR(self.0.as_ptr())
    }
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(PathBuf::from)
}

/// %APPDATA%\Snowfall (roaming configuration).
pub fn config_dir() -> PathBuf {
    env_dir("APPDATA").unwrap_or_else(std::env::temp_dir).join("Snowfall")
}

/// %LOCALAPPDATA%\Snowfall (logs, wallpaper copy, backups).
pub fn local_dir() -> PathBuf {
    env_dir("LOCALAPPDATA").unwrap_or_else(std::env::temp_dir).join("Snowfall")
}

static LOG: Mutex<Option<std::fs::File>> = Mutex::new(None);

pub fn init_log() {
    let dir = local_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("snowfall.log");
    // Keep the log small: start fresh when it grows beyond 1 MB.
    if std::fs::metadata(&path).map(|m| m.len() > 1_000_000).unwrap_or(false) {
        let _ = std::fs::rename(&path, dir.join("snowfall.old.log"));
    }
    if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        *LOG.lock().unwrap() = Some(f);
    }
    std::panic::set_hook(Box::new(|info| {
        log(&format!("PANIC: {info}"));
    }));
}

pub fn log(msg: &str) {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    if let Ok(mut g) = LOG.lock() {
        if let Some(f) = g.as_mut() {
            let _ = writeln!(f, "[{secs}] {msg}");
        }
    }
    if cfg!(debug_assertions) {
        eprintln!("{msg}");
    }
}

#[macro_export]
macro_rules! logf {
    ($($t:tt)*) => { $crate::util::log(&format!($($t)*)) };
}

/// High resolution monotonic seconds.
pub fn now() -> f64 {
    use std::sync::OnceLock;
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64()
}
