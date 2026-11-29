//! Snow on buttons and panels inside apps (opt-in, experimental).
//!
//! When `physics.snow_on_app_controls` is on, a background thread with its
//! own COM apartment asks UI Automation for the layout of a few visible
//! windows (the foreground window first) and reports the top edges of
//! buttons, tabs, toolbars and panels. They are handed to the core as
//! extra window surfaces placed just in front of their window in the
//! z-order, so the snow simulation treats them as small ledges.
//!
//! Privacy: only the bounding rectangle, control type, off-screen flag and
//! runtime id of an element are requested (one cached round trip per
//! node). Names, values, text, titles and process names are never
//! requested; the runtime id is hashed into a surface id at once. Nothing
//! is logged, stored on disk or sent anywhere.
//!
//! Cost: a scan walks the tree breadth first, one cross-process call per
//! container, and stops at a depth, call, node and time budget. Each
//! window is rescanned every few seconds at most (Chromium and Electron
//! windows half as often, because querying them keeps their accessibility
//! tree switched on), slow or unresponsive windows back off for up to a
//! minute, and a scan never starts while the app is not drawing frames.
//! Turning the setting off ends the thread and releases UI Automation.

use crate::tracker::frame_rect;
use snowfall_core::math::{v2, Rect};
use snowfall_core::surfaces::{subtract_intervals, SurfaceKind, WindowInfo};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

/// Top byte of every app-control surface id (HWNDs stay far below it and
/// the floors use `0xF1`).
pub const ID_TAG: u64 = 0xA5 << 56;

// UI Automation control type ids (UIA_*ControlTypeId).
pub const CT_BUTTON: i32 = 50000;
pub const CT_TAB: i32 = 50018;
pub const CT_TAB_ITEM: i32 = 50019;
pub const CT_TOOL_BAR: i32 = 50021;
pub const CT_CUSTOM: i32 = 50025;
pub const CT_GROUP: i32 = 50026;
pub const CT_DOCUMENT: i32 = 50030;
pub const CT_SPLIT_BUTTON: i32 = 50031;
pub const CT_WINDOW: i32 = 50032;
pub const CT_PANE: i32 = 50033;
pub const CT_APP_BAR: i32 = 50040;

/// Ledges per window and in total (the foreground window comes first).
pub const MAX_PER_WINDOW: usize = 40;
pub const MAX_TOTAL: usize = 60;
/// Windows scanned (foreground first, then the z-order).
const MAX_WINDOWS: usize = 5;

/// Control types whose top edge can hold snow.
pub fn is_ledge_type(ct: i32) -> bool {
    matches!(ct, CT_BUTTON | CT_SPLIT_BUTTON | CT_TAB_ITEM | CT_TOOL_BAR | CT_PANE | CT_GROUP)
}

/// Control types worth descending into. Lists, trees, grids, tables, menus,
/// text and the buttons themselves are skipped: they are either leaves for
/// our purpose or hold many small items.
pub fn is_container(ct: i32) -> bool {
    matches!(ct, CT_WINDOW | CT_PANE | CT_GROUP | CT_TOOL_BAR | CT_TAB | CT_CUSTOM | CT_DOCUMENT | CT_APP_BAR)
}

/// Stable surface id for a UI element: FNV-1a over the window handle and
/// the element's UIA runtime id, tagged with [`ID_TAG`].
pub fn ledge_id(hwnd: isize, runtime_id: &[i32]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: u8| {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    for b in (hwnd as u64).to_le_bytes() {
        eat(b);
    }
    for v in runtime_id {
        for b in v.to_le_bytes() {
            eat(b);
        }
    }
    (h & 0x00FF_FFFF_FFFF_FFFF) | ID_TAG
}

/// One element found by a scan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    pub id: u64,
    /// Screen rect at scan time.
    pub rect: Rect,
    pub ctype: i32,
    /// Intersection of the window and every ancestor's rect: anything
    /// sticking out of it is scrolled or clipped away.
    pub clip: Rect,
}

/// A ledge, relative to its window's frame origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ledge {
    pub id: u64,
    pub rect: Rect,
    pub ctype: i32,
}

fn inside(r: &Rect, outer: &Rect, tol: f32) -> bool {
    r.x >= outer.x - tol && r.y >= outer.y - tol && r.right() <= outer.right() + tol && r.bottom() <= outer.bottom() + tol
}

fn overlap_x(a: &Rect, b: &Rect) -> f32 {
    (a.right().min(b.right()) - a.x.max(b.x)).max(0.0)
}

/// Whether a candidate is a plausible ledge inside `window` (screen rect)
/// at DPI scale `s`.
pub fn accept(c: &Candidate, window: &Rect, s: f32) -> bool {
    if !is_ledge_type(c.ctype) {
        return false;
    }
    let r = c.rect;
    let (min_w, min_h) = match c.ctype {
        CT_BUTTON | CT_SPLIT_BUTTON | CT_TAB_ITEM => (40.0 * s, 14.0 * s),
        _ => (60.0 * s, 16.0 * s),
    };
    if r.w < min_w || r.h < min_h {
        return false;
    }
    // Fully inside the window and not scrolled or clipped by an ancestor.
    if !inside(&r, window, 1.0) || !inside(&r, &c.clip, 1.0) {
        return false;
    }
    // The window's own top edge already holds snow; skip the title band.
    if r.y < window.y + 14.0 * s {
        return false;
    }
    // A pane filling the window is the window itself.
    if r.w >= window.w * 0.96 && r.h >= window.h * 0.8 {
        return false;
    }
    true
}

/// Pick the ledges of one window from a scan: filter, drop nested
/// duplicates that share a top edge (keeping the wider), cap the count
/// (wider first) and order them lowest top edge first. That order is the
/// z-order handed to the core: a ledge never sits behind one whose top is
/// above it, so ledges never hide each other's top edges.
pub fn select_ledges(window: &Rect, s: f32, cands: &[Candidate], max: usize) -> Vec<Ledge> {
    let mut ok: Vec<&Candidate> = cands.iter().filter(|c| accept(c, window, s)).collect();
    ok.sort_by(|a, b| b.rect.w.total_cmp(&a.rect.w).then(a.rect.y.total_cmp(&b.rect.y)));
    let mut kept: Vec<&Candidate> = Vec::new();
    for c in ok {
        if kept.len() >= max {
            break;
        }
        let dup = kept.iter().any(|k| k.id == c.id || ((k.rect.y - c.rect.y).abs() <= 3.0 * s && overlap_x(&k.rect, &c.rect) > 0.5 * c.rect.w.min(k.rect.w)));
        if !dup {
            kept.push(c);
        }
    }
    let mut out: Vec<Ledge> = kept.iter().map(|c| Ledge { id: c.id, rect: c.rect.translate(v2(-window.x, -window.y)), ctype: c.ctype }).collect();
    out.sort_by(|a, b| b.rect.y.total_cmp(&a.rect.y).then(a.rect.x.total_cmp(&b.rect.x)));
    out
}

/// Whether the strip just above `r` is entirely hidden by `front` windows.
fn edge_covered(r: &Rect, front: &[WindowInfo]) -> bool {
    let y = r.y - 1.0;
    let cuts: Vec<(f32, f32)> = front.iter().filter(|w| !w.dormant && w.rect.y <= y && w.rect.bottom() > y).map(|w| (w.rect.x, w.rect.right())).collect();
    if cuts.is_empty() {
        return false;
    }
    subtract_intervals(r.x, r.right(), &cuts).iter().map(|(a, b)| b - a).sum::<f32>() < 4.0
}

/// The latest ledges of one window.
#[derive(Clone, Debug, PartialEq)]
struct Found {
    /// Frame size when scanned; the ledges are only valid at that size.
    size: (f32, f32),
    ledges: Vec<Ledge>,
}

/// What the worker reports after a scan whose result changed.
#[derive(Debug)]
struct Scan {
    hwnd: isize,
    found: Found,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    hwnd: isize,
    foreground: bool,
}

enum Cmd {
    Targets(Vec<Target>),
    /// The app dropped what it knew about a window: report it again.
    Forget(isize),
    Stop,
}

struct Worker {
    tx: Sender<Cmd>,
    rx: Receiver<Scan>,
    /// `now()` of the app's latest frame, in milliseconds.
    beat: Arc<AtomicU64>,
}

/// App-side state: owns the worker while the setting is on and merges its
/// results into the tracker's window list.
#[derive(Default)]
pub struct AppControls {
    worker: Option<Worker>,
    found: HashMap<isize, Found>,
    /// Ledges handed to the core in the last merge.
    emitted: HashSet<u64>,
    targets: Vec<Target>,
    last_targets: f64,
    /// When starting the worker last failed (retry later).
    failed_at: Option<f64>,
}

impl AppControls {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn running(&self) -> bool {
        self.worker.is_some()
    }

    /// Start or stop the worker to match `enabled`, keep it informed and
    /// collect its results. `own` are Snowfall's own windows, `hidden` the
    /// monitors whose snow is hidden for a fullscreen app. Returns true if
    /// the set of controls changed (merge and sync again).
    pub fn update(&mut self, enabled: bool, now: f64, windows: &[WindowInfo], own: &[(isize, SurfaceKind)], hidden: &[Rect]) -> bool {
        if !enabled {
            let had = self.worker.is_some() || !self.found.is_empty();
            self.stop();
            self.failed_at = None;
            return had;
        }
        if self.worker.is_none() {
            if self.failed_at.is_some_and(|t| now - t < 30.0) {
                return false;
            }
            match spawn_worker() {
                Some(w) => self.worker = Some(w),
                None => {
                    self.failed_at = Some(now);
                    return false;
                }
            }
        }
        let mut changed = false;
        let mut dead = false;
        if let Some(w) = &self.worker {
            w.beat.store((now * 1000.0) as u64, Ordering::Relaxed);
            loop {
                match w.rx.try_recv() {
                    Ok(scan) => {
                        if self.found.get(&scan.hwnd) != Some(&scan.found) {
                            self.found.insert(scan.hwnd, scan.found);
                            changed = true;
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        dead = true;
                        break;
                    }
                }
            }
        }
        if dead {
            // UI Automation could not start (or the thread ended): try again later.
            let had = !self.found.is_empty();
            self.stop();
            self.failed_at = Some(now);
            return had;
        }
        // Forget windows that closed, minimised or hid.
        let gone: Vec<isize> = self.found.keys().copied().filter(|h| !windows.iter().any(|w| w.id == *h as u64)).collect();
        for h in gone {
            self.found.remove(&h);
            changed = true;
            if let Some(w) = &self.worker {
                let _ = w.tx.send(Cmd::Forget(h));
            }
        }
        if now - self.last_targets >= 0.25 {
            self.last_targets = now;
            let fg = foreground();
            let t = pick_targets(windows, own, hidden, fg);
            if t != self.targets {
                self.targets = t.clone();
                if let Some(w) = &self.worker {
                    let _ = w.tx.send(Cmd::Targets(t));
                }
            }
        }
        changed
    }

    /// The tracker's window list with each window's ledges inserted just
    /// in front of it, moved along with the window. A window whose size
    /// changed since its scan shows no ledges until it is scanned again.
    /// Ledges whose top edge is hidden behind other windows are only kept
    /// if they were already showing (so their snow does not fall).
    pub fn merge(&mut self, windows: &[WindowInfo]) -> Vec<WindowInfo> {
        if self.found.is_empty() {
            self.emitted.clear();
            return windows.to_vec();
        }
        let mut out = Vec::with_capacity(windows.len() + MAX_TOTAL);
        let mut emitted = HashSet::with_capacity(self.emitted.len());
        for (i, w) in windows.iter().enumerate() {
            if w.kind == SurfaceKind::Window {
                if let Some(f) = self.found.get(&(w.id as isize)) {
                    if (w.rect.w - f.size.0).abs() <= 1.0 && (w.rect.h - f.size.1).abs() <= 1.0 {
                        for l in &f.ledges {
                            if emitted.len() >= MAX_TOTAL {
                                break;
                            }
                            let r = l.rect.translate(w.rect.origin());
                            if !self.emitted.contains(&l.id) && edge_covered(&r, &windows[..i]) {
                                continue;
                            }
                            emitted.insert(l.id);
                            out.push(WindowInfo { id: l.id, rect: r, kind: SurfaceKind::Window, dormant: w.dormant });
                        }
                    }
                }
            }
            out.push(*w);
        }
        self.emitted = emitted;
        out
    }

    /// End the worker (it finishes its current call, releases UI
    /// Automation and leaves COM) and forget all ledges.
    pub fn stop(&mut self) {
        if let Some(w) = self.worker.take() {
            let _ = w.tx.send(Cmd::Stop);
        }
        self.found.clear();
        self.emitted.clear();
        self.targets.clear();
        self.last_targets = f64::NEG_INFINITY;
    }
}

impl Drop for AppControls {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Windows to scan: visible app windows that are not ours, not on a
/// monitor hidden for a fullscreen app and not completely behind another
/// window; the foreground window first.
fn pick_targets(windows: &[WindowInfo], own: &[(isize, SurfaceKind)], hidden: &[Rect], fg: isize) -> Vec<Target> {
    let mut out: Vec<Target> = Vec::new();
    for (i, w) in windows.iter().enumerate() {
        if w.kind != SurfaceKind::Window || w.dormant || own.iter().any(|(h, _)| *h as u64 == w.id) {
            continue;
        }
        if hidden.iter().any(|m| m.contains(w.rect.center())) {
            continue;
        }
        if windows[..i].iter().any(|o| !o.dormant && inside(&w.rect, &o.rect, 0.0)) {
            continue;
        }
        out.push(Target { hwnd: w.id as isize, foreground: w.id == fg as u64 });
    }
    if let Some(p) = out.iter().position(|t| t.foreground) {
        let t = out.remove(p);
        out.insert(0, t);
    }
    out.truncate(MAX_WINDOWS);
    out
}

fn foreground() -> isize {
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow().0 as isize }
}

// ---------------------------------------------------------------------
// Worker thread
// ---------------------------------------------------------------------

/// Limits of one window scan.
#[derive(Clone, Copy, Debug)]
struct Budget {
    depth: u32,
    /// Cross-process calls (one per container whose children are read).
    calls: u32,
    nodes: u32,
    seconds: f64,
}

const BUDGET: Budget = Budget { depth: 20, calls: 140, nodes: 2000, seconds: 0.05 };
/// Chromium and Electron: fewer calls (each one keeps their accessibility
/// tree alive and is served on their UI thread).
const BUDGET_CHROMIUM: Budget = Budget { depth: 24, calls: 100, nodes: 1500, seconds: 0.05 };
/// Seconds between scans of one window.
const INTERVAL_FOREGROUND: f64 = 1.5;
const INTERVAL_BACKGROUND: f64 = 4.0;
const CHROMIUM_FACTOR: f64 = 2.0;
/// A window that answered this slowly (one call) is left alone for a minute.
const SLOW_CALL: f64 = 0.25;
const CONNECTION_TIMEOUT_MS: u32 = 1000;
const TRANSACTION_TIMEOUT_MS: u32 = 500;

#[derive(Debug, Default)]
struct Outcome {
    cands: Vec<Candidate>,
    /// Ids of every element looked at.
    visited: HashSet<u64>,
    truncated: bool,
    calls: u32,
    nodes: u32,
    seconds: f64,
    /// Slowest single call.
    worst_call: f64,
    /// The window's root element could not be reached.
    failed: bool,
}

/// One window the worker looks after.
struct Slot {
    hwnd: isize,
    foreground: bool,
    chromium: bool,
    next: f64,
    /// Consecutive slow scans (each doubles the interval).
    slow: u32,
    /// Consecutive scans that found nothing new (each adds an interval, up to two).
    same: u32,
    /// Last reported result.
    sent: Option<Found>,
    /// Ledges reported last time, and how many truncated scans missed them.
    kept: Vec<(Ledge, u8)>,
    pending_size: (f32, f32),
    pending_since: f64,
}

fn spawn_worker() -> Option<Worker> {
    let (tx, crx) = channel::<Cmd>();
    let (stx, rx) = channel::<Scan>();
    let beat = Arc::new(AtomicU64::new((crate::util::now() * 1000.0) as u64));
    let b = beat.clone();
    std::thread::Builder::new().name("snowfall-uia".into()).spawn(move || worker_main(crx, stx, b)).ok()?;
    Some(Worker { tx, rx, beat })
}

fn is_chromium(hwnd: isize) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetClassNameW;
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(windows::Win32::Foundation::HWND(hwnd as *mut _), &mut buf) }.max(0) as usize;
    let prefix: Vec<u16> = "Chrome_WidgetWin_".encode_utf16().collect();
    buf[..n].starts_with(&prefix)
}

fn worker_main(rx: Receiver<Cmd>, tx: Sender<Scan>, beat: Arc<AtomicU64>) {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return;
        }
    }
    if let Some(uia) = unsafe { Uia::new() } {
        worker_loop(&uia, &rx, &tx, &beat);
    }
    unsafe { CoUninitialize() };
}

fn worker_loop(uia: &Uia, rx: &Receiver<Cmd>, tx: &Sender<Scan>, beat: &AtomicU64) {
    use crate::util::now;
    let own_pid = std::process::id();
    let mut slots: Vec<Slot> = Vec::new();
    let mut rest_until = 0.0f64;
    let mut wait = 0.2f64;
    loop {
        let first = match rx.recv_timeout(Duration::from_secs_f64(wait.clamp(0.02, 1.0))) {
            Ok(c) => Some(c),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let mut cmds: Vec<Cmd> = first.into_iter().collect();
        cmds.extend(rx.try_iter());
        let t = now();
        for c in cmds {
            match c {
                Cmd::Stop => return,
                Cmd::Targets(list) => {
                    slots.retain(|s| list.iter().any(|x| x.hwnd == s.hwnd));
                    for x in &list {
                        match slots.iter_mut().find(|s| s.hwnd == x.hwnd) {
                            Some(s) => {
                                if x.foreground && !s.foreground {
                                    s.next = s.next.min(t);
                                    s.same = 0;
                                }
                                s.foreground = x.foreground;
                            }
                            None => slots.push(Slot {
                                hwnd: x.hwnd,
                                foreground: x.foreground,
                                chromium: is_chromium(x.hwnd),
                                next: t,
                                slow: 0,
                                same: 0,
                                sent: None,
                                kept: Vec::new(),
                                pending_size: (0.0, 0.0),
                                pending_since: t,
                            }),
                        }
                    }
                }
                Cmd::Forget(h) => {
                    if let Some(s) = slots.iter_mut().find(|s| s.hwnd == h) {
                        s.sent = None;
                        s.kept.clear();
                        s.same = 0;
                        s.next = s.next.min(t + 0.3);
                    }
                }
            }
        }
        // The app is not drawing (locked, asleep, display off): stay idle.
        if t * 1000.0 - beat.load(Ordering::Relaxed) as f64 > 2500.0 || slots.is_empty() {
            wait = 0.5;
            continue;
        }
        // A window that was resized is rescanned once its size settles.
        for s in slots.iter_mut() {
            let Some(r) = frame_rect(windows::Win32::Foundation::HWND(s.hwnd as *mut _)) else { continue };
            let size = (r.w, r.h);
            if size != s.pending_size {
                s.pending_size = size;
                s.pending_since = t;
            } else if s.sent.as_ref().is_some_and(|f| f.size != size) && t - s.pending_since > 0.35 && s.slow < 5 {
                s.next = s.next.min(t);
            }
        }
        if t < rest_until {
            wait = rest_until - t;
            continue;
        }
        let pick = slots.iter().enumerate().filter(|(_, s)| s.next <= t).min_by(|a, b| b.1.foreground.cmp(&a.1.foreground).then(a.1.next.total_cmp(&b.1.next))).map(|(i, _)| i);
        let Some(i) = pick else {
            wait = slots.iter().map(|s| s.next - t).fold(1.0, f64::min);
            continue;
        };
        let s = &mut slots[i];
        let base = if s.foreground { INTERVAL_FOREGROUND } else { INTERVAL_BACKGROUND } * if s.chromium { CHROMIUM_FACTOR } else { 1.0 };
        let res = unsafe { scan_slot(uia, s, own_pid) };
        let spent = now() - t;
        let mut next = base * (1u32 << s.slow) as f64;
        match res {
            Scanned::Found(found) => {
                if s.sent.as_ref() == Some(&found) {
                    // Nothing changed: look less often, up to three intervals.
                    s.same = (s.same + 1).min(2);
                } else {
                    s.same = 0;
                    s.sent = Some(found.clone());
                    if tx.send(Scan { hwnd: s.hwnd, found }).is_err() {
                        return;
                    }
                }
                next *= 1.0 + s.same as f64;
            }
            Scanned::Retry => next = 0.4,
            Scanned::Skip => {}
        }
        s.next = now() + next.min(60.0);
        // Never busy more than a third of the time.
        rest_until = now() + (spent * 2.0).max(0.1);
        wait = 0.0;
    }
}

enum Scanned {
    Found(Found),
    /// The window moved or resized during the scan.
    Retry,
    /// Not scannable now (hidden, hung, ours, or UI Automation failed).
    Skip,
}

/// Scan one window and fold the result into its slot, adjusting its
/// back-off level (`slot.slow`).
unsafe fn scan_slot(uia: &Uia, s: &mut Slot, own_pid: u32) -> Scanned {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, IsHungAppWindow, IsIconic, IsWindowVisible};
    let hwnd = HWND(s.hwnd as *mut _);
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || IsHungAppWindow(hwnd).as_bool() {
        s.slow = (s.slow + 1).min(5);
        return Scanned::Skip;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let Some(frame) = frame_rect(hwnd).filter(|_| pid != own_pid && pid != 0) else {
        s.slow = 5;
        return Scanned::Skip;
    };
    let scale = (GetDpiForWindow(hwnd).max(96) as f32 / 96.0).clamp(1.0, 4.0);
    let budget = if s.chromium { BUDGET_CHROMIUM } else { BUDGET };
    let out = uia.scan(s.hwnd, frame, scale, &budget);
    s.slow = if out.worst_call > SLOW_CALL || out.failed {
        // Unresponsive or not accessible: keep what we had, leave it alone for a minute.
        5
    } else if out.seconds > budget.seconds * 3.0 {
        // Stopping at the budget is normal; overshooting it this far is not.
        (s.slow + 1).min(5)
    } else {
        0
    };
    if out.failed {
        return Scanned::Skip;
    }
    if frame_rect(hwnd) != Some(frame) {
        return Scanned::Retry;
    }
    let mut cands = out.cands;
    // Ledges a truncated scan did not reach stay for two more scans.
    if out.truncated {
        for (l, miss) in s.kept.iter() {
            if *miss < 2 && !out.visited.contains(&l.id) {
                cands.push(Candidate { id: l.id, rect: l.rect.translate(frame.origin()), ctype: l.ctype, clip: frame });
            }
        }
    }
    let ledges = select_ledges(&frame, scale, &cands, MAX_PER_WINDOW);
    let old = std::mem::take(&mut s.kept);
    s.kept = ledges.iter().map(|l| (*l, old.iter().find(|(o, _)| o.id == l.id && !out.visited.contains(&l.id)).map(|(_, m)| m + 1).unwrap_or(0))).collect();
    Scanned::Found(Found { size: (frame.w, frame.h), ledges })
}

/// UI Automation client objects (owned by the worker thread).
struct Uia {
    auto: windows::Win32::UI::Accessibility::IUIAutomation,
    cache: windows::Win32::UI::Accessibility::IUIAutomationCacheRequest,
    /// Ledge and container types that are on screen.
    filter: windows::Win32::UI::Accessibility::IUIAutomationCondition,
}

impl Uia {
    unsafe fn new() -> Option<Self> {
        use windows::core::Interface;
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
        use windows::Win32::UI::Accessibility::*;
        let auto: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).or_else(|_| CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)).ok()?;
        if let Ok(a2) = auto.cast::<IUIAutomation2>() {
            let _ = a2.SetConnectionTimeout(CONNECTION_TIMEOUT_MS);
            let _ = a2.SetTransactionTimeout(TRANSACTION_TIMEOUT_MS);
        }
        let cache = auto.CreateCacheRequest().ok()?;
        // Geometry and type only: never names, values or text.
        for p in [UIA_BoundingRectanglePropertyId, UIA_ControlTypePropertyId, UIA_IsOffscreenPropertyId, UIA_RuntimeIdPropertyId] {
            cache.AddProperty(p).ok()?;
        }
        // Children are filtered on the app's side, so long lists of text,
        // items or off-screen rows are never marshalled to us.
        let mut types: Vec<Option<IUIAutomationCondition>> = Vec::new();
        for ct in [CT_BUTTON, CT_SPLIT_BUTTON, CT_TAB_ITEM, CT_TOOL_BAR, CT_PANE, CT_GROUP, CT_WINDOW, CT_TAB, CT_CUSTOM, CT_DOCUMENT, CT_APP_BAR] {
            types.push(Some(auto.CreatePropertyCondition(UIA_ControlTypePropertyId, &variant_i4(ct)).ok()?));
        }
        let types = auto.CreateOrConditionFromNativeArray(&types).ok()?;
        let onscreen = auto.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &variant_bool(false)).ok()?;
        let filter = auto.CreateAndCondition(&types, &onscreen).ok()?;
        Some(Uia { auto, cache, filter })
    }

    /// Breadth-first walk of a window's element tree within `b`.
    unsafe fn scan(&self, hwnd: isize, frame: Rect, s: f32, b: &Budget) -> Outcome {
        use crate::util::now;
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Accessibility::{IUIAutomationElement, TreeScope_Children};
        let t0 = now();
        let mut out = Outcome::default();
        let call = now();
        let root = self.auto.ElementFromHandleBuildCache(HWND(hwnd as *mut _), &self.cache);
        out.worst_call = now() - call;
        let Ok(root) = root else {
            out.failed = true;
            out.seconds = now() - t0;
            return out;
        };
        let mut queue: VecDeque<(IUIAutomationElement, u32, Rect)> = VecDeque::new();
        queue.push_back((root, 0, frame));
        while let Some((el, depth, clip)) = queue.pop_front() {
            if out.calls >= b.calls || out.nodes >= b.nodes || now() - t0 >= b.seconds || out.worst_call > SLOW_CALL {
                out.truncated = true;
                break;
            }
            let call = now();
            let kids = el.FindAllBuildCache(TreeScope_Children, &self.filter, &self.cache);
            out.worst_call = out.worst_call.max(now() - call);
            out.calls += 1;
            let Ok(kids) = kids else { continue };
            let n = kids.Length().unwrap_or(0).clamp(0, 300);
            for i in 0..n {
                let Ok(k) = kids.GetElement(i) else { continue };
                out.nodes += 1;
                let Some((id, rect, ct, off)) = read_cached(&k, hwnd) else { continue };
                out.visited.insert(id);
                if off || rect.w < 1.0 || rect.h < 1.0 {
                    continue;
                }
                let Some(vis) = rect.intersection(&clip) else { continue };
                if is_ledge_type(ct) {
                    out.cands.push(Candidate { id, rect, ctype: ct, clip });
                }
                if is_container(ct) && depth + 1 < b.depth && vis.w >= 40.0 * s && vis.h >= 14.0 * s {
                    queue.push_back((k, depth + 1, vis));
                }
            }
        }
        out.seconds = now() - t0;
        out
    }
}

fn variant_i4(v: i32) -> windows::Win32::System::Variant::VARIANT {
    let mut var = windows::Win32::System::Variant::VARIANT::default();
    unsafe {
        (*var.Anonymous.Anonymous).vt = windows::Win32::System::Variant::VT_I4;
        (*var.Anonymous.Anonymous).Anonymous.lVal = v;
    }
    var
}

fn variant_bool(v: bool) -> windows::Win32::System::Variant::VARIANT {
    let mut var = windows::Win32::System::Variant::VARIANT::default();
    unsafe {
        (*var.Anonymous.Anonymous).vt = windows::Win32::System::Variant::VT_BOOL;
        (*var.Anonymous.Anonymous).Anonymous.boolVal = windows::Win32::Foundation::VARIANT_BOOL(if v { -1 } else { 0 });
    }
    var
}

/// Cached id, rect, control type and off-screen flag of an element.
unsafe fn read_cached(el: &windows::Win32::UI::Accessibility::IUIAutomationElement, hwnd: isize) -> Option<(u64, Rect, i32, bool)> {
    let r = el.CachedBoundingRectangle().ok()?;
    let ct = el.CachedControlType().ok()?.0;
    let off = el.CachedIsOffscreen().map(|b| b.as_bool()).unwrap_or(false);
    let id = cached_runtime_id(el, hwnd)?;
    Some((id, Rect::from_ltrb(r.left as f32, r.top as f32, r.right as f32, r.bottom as f32), ct, off))
}

/// The element's runtime id, hashed with its window handle.
unsafe fn cached_runtime_id(el: &windows::Win32::UI::Accessibility::IUIAutomationElement, hwnd: isize) -> Option<u64> {
    use windows::Win32::System::Ole::{SafeArrayAccessData, SafeArrayGetLBound, SafeArrayGetUBound, SafeArrayUnaccessData};
    use windows::Win32::System::Variant::{VariantClear, VARENUM, VT_ARRAY, VT_I4};
    use windows::Win32::UI::Accessibility::UIA_RuntimeIdPropertyId;
    let mut v = el.GetCachedPropertyValue(UIA_RuntimeIdPropertyId).ok()?;
    let mut id = None;
    let inner = &v.Anonymous.Anonymous;
    if inner.vt == VARENUM(VT_ARRAY.0 | VT_I4.0) {
        let psa = inner.Anonymous.parray;
        if !psa.is_null() {
            if let (Ok(lo), Ok(hi)) = (SafeArrayGetLBound(psa, 1), SafeArrayGetUBound(psa, 1)) {
                let n = (hi - lo + 1).clamp(0, 64) as usize;
                let mut data: *mut core::ffi::c_void = std::ptr::null_mut();
                if n > 0 && SafeArrayAccessData(psa, &mut data).is_ok() {
                    if !data.is_null() {
                        id = Some(ledge_id(hwnd, std::slice::from_raw_parts(data as *const i32, n)));
                    }
                    let _ = SafeArrayUnaccessData(psa);
                }
            }
        }
    }
    let _ = VariantClear(&mut v);
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIN: Rect = Rect::new(100.0, 100.0, 1000.0, 700.0);

    fn cand(id: u64, x: f32, y: f32, w: f32, h: f32, ctype: i32) -> Candidate {
        Candidate { id, rect: Rect::new(x, y, w, h), ctype, clip: WIN }
    }

    fn win(id: u64, rect: Rect) -> WindowInfo {
        WindowInfo { id, rect, kind: SurfaceKind::Window, dormant: false }
    }

    #[test]
    fn ids_are_stable_tagged_and_distinct() {
        let a = ledge_id(0x1234, &[42, 7, 9]);
        assert_eq!(a, ledge_id(0x1234, &[42, 7, 9]));
        assert_eq!(a >> 56, 0xA5);
        assert_ne!(a, ledge_id(0x1235, &[42, 7, 9]), "same element in another window");
        assert_ne!(a, ledge_id(0x1234, &[42, 7, 10]));
        assert_ne!(a, ledge_id(0x1234, &[42, 7]));
        assert_ne!(a >> 56, snowfall_core::surfaces::FLOOR_ID_BASE >> 56);
        // Real window handles never reach the tag.
        assert!(a > 0xFFFF_FFFF_FFFF);
    }

    #[test]
    fn only_ledge_types_of_reasonable_size_inside_the_window() {
        let ok = cand(1, 200.0, 300.0, 120.0, 30.0, CT_BUTTON);
        assert!(accept(&ok, &WIN, 1.0));
        assert!(!accept(&cand(1, 200.0, 300.0, 120.0, 30.0, 50020), &WIN, 1.0), "text is not a ledge");
        assert!(!accept(&cand(1, 200.0, 300.0, 30.0, 30.0, CT_BUTTON), &WIN, 1.0), "icon button too narrow");
        assert!(accept(&cand(1, 200.0, 300.0, 44.0, 20.0, CT_BUTTON), &WIN, 1.0));
        assert!(!accept(&cand(1, 200.0, 300.0, 44.0, 20.0, CT_PANE), &WIN, 1.0), "panes need 60 px");
        assert!(!accept(&cand(1, 200.0, 300.0, 44.0, 20.0, CT_BUTTON), &WIN, 1.5), "scaled by DPI");
        assert!(!accept(&cand(1, 200.0, 300.0, 120.0, 8.0, CT_TOOL_BAR), &WIN, 1.0), "too flat");
        assert!(!accept(&cand(1, 1050.0, 300.0, 120.0, 30.0, CT_BUTTON), &WIN, 1.0), "sticks out of the window");
        assert!(!accept(&cand(1, 200.0, 780.0, 120.0, 30.0, CT_BUTTON), &WIN, 1.0), "below the window");
        assert!(!accept(&cand(1, 200.0, 105.0, 120.0, 30.0, CT_TAB_ITEM), &WIN, 1.0), "in the title band");
        assert!(!accept(&cand(1, 100.0, 130.0, 1000.0, 670.0, CT_PANE), &WIN, 1.0), "the window's own client pane");
        let mut clipped = ok;
        clipped.clip = Rect::new(100.0, 320.0, 1000.0, 400.0);
        assert!(!accept(&clipped, &WIN, 1.0), "scrolled out of its list");
    }

    #[test]
    fn nested_rects_sharing_a_top_edge_keep_the_wider() {
        let cands = [
            cand(1, 200.0, 300.0, 600.0, 40.0, CT_TOOL_BAR),
            cand(2, 210.0, 301.0, 80.0, 36.0, CT_BUTTON),
            cand(3, 300.0, 300.0, 80.0, 38.0, CT_BUTTON),
            cand(4, 200.0, 300.0, 600.0, 40.0, CT_PANE),  // same rect as the toolbar
            cand(5, 210.0, 400.0, 80.0, 30.0, CT_BUTTON), // lower: its own ledge
        ];
        let l = select_ledges(&WIN, 1.0, &cands, 40);
        let ids: Vec<u64> = l.iter().map(|l| l.id).collect();
        assert_eq!(ids.len(), 2, "{ids:?}");
        assert!(ids.contains(&1) && ids.contains(&5));
        // Relative to the window.
        let t = l.iter().find(|l| l.id == 1).unwrap();
        assert_eq!(t.rect, Rect::new(100.0, 200.0, 600.0, 40.0));
    }

    #[test]
    fn ledges_are_ordered_lowest_first_so_none_hides_another() {
        let cands = [cand(1, 150.0, 200.0, 800.0, 400.0, CT_GROUP), cand(2, 200.0, 500.0, 100.0, 30.0, CT_BUTTON), cand(3, 600.0, 350.0, 100.0, 30.0, CT_BUTTON)];
        let l = select_ledges(&WIN, 1.0, &cands, 40);
        let ids: Vec<u64> = l.iter().map(|l| l.id).collect();
        assert_eq!(ids, vec![2, 3, 1]);
        // In the core's occlusion test a surface only hides later ones whose
        // top it straddles: check no earlier ledge straddles a later top.
        for (i, a) in l.iter().enumerate() {
            for b in &l[i + 1..] {
                assert!(!(a.rect.top() <= b.rect.top() - 0.5 && a.rect.bottom() > b.rect.top() - 0.5));
            }
        }
    }

    #[test]
    fn cap_keeps_the_widest() {
        let cands: Vec<Candidate> = (0..10).map(|i| cand(i, 120.0, 200.0 + i as f32 * 40.0, 60.0 + i as f32 * 10.0, 30.0, CT_BUTTON)).collect();
        let l = select_ledges(&WIN, 1.0, &cands, 3);
        let mut ids: Vec<u64> = l.iter().map(|l| l.id).collect();
        ids.sort();
        assert_eq!(ids, vec![7, 8, 9]);
    }

    fn controls_with(hwnd: isize, size: (f32, f32), ledges: Vec<Ledge>) -> AppControls {
        let mut c = AppControls::new();
        c.found.insert(hwnd, Found { size, ledges });
        c
    }

    #[test]
    fn merge_puts_ledges_just_in_front_of_their_window_and_follows_it() {
        let a = win(10, Rect::new(0.0, 0.0, 400.0, 300.0));
        let b = win(20, Rect::new(500.0, 50.0, 800.0, 600.0));
        let l1 = Ledge { id: ledge_id(20, &[1]), rect: Rect::new(10.0, 100.0, 200.0, 30.0), ctype: CT_PANE };
        let l2 = Ledge { id: ledge_id(20, &[2]), rect: Rect::new(10.0, 50.0, 100.0, 30.0), ctype: CT_BUTTON };
        let mut c = controls_with(20, (800.0, 600.0), vec![l1, l2]);
        let m = c.merge(&[a, b]);
        let ids: Vec<u64> = m.iter().map(|w| w.id).collect();
        assert_eq!(ids, vec![10, l1.id, l2.id, 20]);
        assert_eq!(m[1].rect, Rect::new(510.0, 150.0, 200.0, 30.0));
        assert_eq!(m[1].kind, SurfaceKind::Window);
        // The window moves: its ledges move with it.
        let moved = win(20, Rect::new(520.0, 80.0, 800.0, 600.0));
        let m = c.merge(&[a, moved]);
        assert_eq!(m[1].rect, Rect::new(530.0, 180.0, 200.0, 30.0));
        // Resized: no ledges until rescanned.
        let resized = win(20, Rect::new(520.0, 80.0, 700.0, 600.0));
        assert_eq!(c.merge(&[a, resized]).len(), 2);
        // On another virtual desktop: the ledges sleep with it.
        let mut dormant = b;
        dormant.dormant = true;
        assert!(c.merge(&[a, dormant]).iter().all(|w| w.dormant || w.id == 10));
    }

    #[test]
    fn covered_ledges_are_not_added_but_known_ones_stay() {
        let front = win(10, Rect::new(500.0, 0.0, 400.0, 400.0));
        let back = win(20, Rect::new(500.0, 50.0, 800.0, 600.0));
        let hidden = Ledge { id: ledge_id(20, &[1]), rect: Rect::new(10.0, 100.0, 200.0, 30.0), ctype: CT_PANE };
        let mut c = controls_with(20, (800.0, 600.0), vec![hidden]);
        assert_eq!(c.merge(&[front, back]).len(), 2, "hidden behind the front window");
        // Visible once: it stays when covered later, keeping its snow.
        assert_eq!(c.merge(&[back]).len(), 2);
        assert_eq!(c.merge(&[front, back]).len(), 3);
    }

    #[test]
    fn merge_caps_the_total() {
        let ledges: Vec<Ledge> = (0..50).map(|i| Ledge { id: ledge_id(20, &[i]), rect: Rect::new(10.0, 40.0 + i as f32 * 10.0, 100.0, 20.0), ctype: CT_BUTTON }).collect();
        let mut c = controls_with(20, (800.0, 900.0), ledges.clone());
        c.found.insert(30, Found { size: (800.0, 900.0), ledges: ledges.iter().map(|l| Ledge { id: l.id ^ 1, ..*l }).collect() });
        let m = c.merge(&[win(20, Rect::new(0.0, 0.0, 800.0, 900.0)), win(30, Rect::new(900.0, 0.0, 800.0, 900.0))]);
        assert_eq!(m.len(), 2 + MAX_TOTAL);
        assert_eq!(m.iter().take(51).filter(|w| w.id >> 56 == 0xA5).count(), 50, "the front window's ledges come first");
    }

    #[test]
    fn targets_skip_own_hidden_and_covered_windows_and_lead_with_the_foreground() {
        let w = [
            win(1, Rect::new(0.0, 0.0, 800.0, 600.0)),
            win(2, Rect::new(100.0, 100.0, 300.0, 200.0)), // inside window 1: covered
            win(3, Rect::new(900.0, 0.0, 400.0, 400.0)),   // ours
            win(4, Rect::new(2000.0, 0.0, 400.0, 400.0)),  // on a fullscreen monitor
            win(5, Rect::new(700.0, 500.0, 400.0, 400.0)),
            WindowInfo { id: 6, rect: Rect::new(0.0, 1040.0, 1920.0, 40.0), kind: SurfaceKind::Taskbar, dormant: false },
        ];
        let t = pick_targets(&w, &[(3, SurfaceKind::Window)], &[Rect::new(1920.0, 0.0, 1920.0, 1080.0)], 5);
        assert_eq!(t, vec![Target { hwnd: 5, foreground: true }, Target { hwnd: 1, foreground: false }]);
    }

    #[test]
    fn disabled_controls_change_nothing() {
        let mut c = AppControls::new();
        let w = [win(1, Rect::new(0.0, 0.0, 800.0, 600.0))];
        assert!(!c.update(false, 1.0, &w, &[], &[]));
        assert!(!c.running());
        assert_eq!(c.merge(&w), w.to_vec());
    }
}
