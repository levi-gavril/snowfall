//! Audio: wind, bells and engines are synthesised at runtime; the dog's
//! barks and the snow itself (footsteps, shovel, digging, packing, clumps
//! landing, a slab sliding off) are short recordings (public-domain / CC0,
//! listed in `assets/sounds/LICENSES.md`) embedded in the binary. Snow
//! recordings are played as short slices from random offsets, re-pitched
//! by up to ±10 %, never the same slice twice in a row, and coloured by
//! the kind of snow being touched (soft powder, squeaky packed snow,
//! squelching slush).
//!
//! The platform owns an output stream (WASAPI / CoreAudio) and calls
//! [`Synth::render`] from its audio thread. The engine feeds it one-shot
//! effects and continuous parameters through [`SharedSynth`].
//!
//! Every effect has a [`Rule`]: a minimum gap between triggers and a cap on
//! how many instances may sound at once (the oldest is faded out to make
//! room, or the new one is dropped). Spray-like effects (heat, freeze
//! spray, digging) are loops that each trigger keeps alive for a moment,
//! so they sound the same whether the caller triggers them once or every
//! frame. The mix goes through a peak limiter and a soft clipper, so the
//! output never leaves -1..1.

use crate::config::AudioConfig;
use crate::math::Rng;
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sfx {
    Crunch(f32),
    Thud(f32),
    SnowmanBuilt,
    Accessory,
    Splat(f32),
    Honk,
    Beep,
    Jingle,
    Whoosh(f32),
    /// The dog barks (recorded).
    Bark,
    /// A happy little whine (recorded).
    Whine,
    /// A paw step in snow; `f32` is loudness 0..1.
    Paw(f32),
    /// Paws scraping snow (keeps scraping while re-triggered).
    Dig,
    /// A dog shaking its coat.
    Shake,
    /// A two-note whistle to call the dog.
    Whistle,
    /// A soft clump landing; size/loudness 0..1.
    Plop(f32),
    /// Heat on snow/water; loudness 0..1 (keeps sizzling while re-triggered).
    Sizzle(f32),
    /// Freeze spray; loudness 0..1 (keeps spraying while re-triggered).
    Hiss(f32),
    /// A water drop.
    Drip,
    /// A sliding slab of snow; loudness 0..1.
    Avalanche(f32),
    /// A short, high, happy yip (a recorded bark, sped up and cut short).
    Yip,
    /// Teeth clacking shut: a playful snap.
    Chomp,
    /// A little dog sneeze: a sharp intake, then "tchoo".
    Sneeze,
    /// Three or four quick sniffs.
    Snuffle,
    /// A shovel digging into snow; loudness 0..1 (keeps digging, a stroke
    /// at a time, while re-triggered).
    Shovel(f32),
    /// Loose snow flung through the air or pouring down: a soft powder
    /// swish; amount 0..1.
    Swish(f32),
    /// Snow squeezed and packed (a snowball being made or growing); 0..1.
    Pack(f32),
}

/// How often an effect may start and how many may sound at once.
#[derive(Clone, Copy, Debug)]
struct Rule {
    /// Minimum time between two triggers, seconds.
    gap: f32,
    /// Most instances sounding at once.
    cap: usize,
    /// When full: fade out the oldest instance (`true`) or drop the new one.
    steal: bool,
}

/// One tag per [`Sfx`] kind, plus one for ambience voices (never capped).
const TAGS: usize = 28;
const TAG_AMBIENT: u8 = 27;
const MAX_VOICES: usize = 256;
const NEVER: u64 = u64::MAX;
/// Peak level the bus limiter holds the mix to (before the soft clipper).
const LIMIT: f32 = 0.72;

impl Sfx {
    fn tag(self) -> u8 {
        match self {
            Sfx::Crunch(_) => 0,
            Sfx::Thud(_) => 1,
            Sfx::SnowmanBuilt => 2,
            Sfx::Accessory => 3,
            Sfx::Splat(_) => 4,
            Sfx::Honk => 5,
            Sfx::Beep => 6,
            Sfx::Jingle => 7,
            Sfx::Whoosh(_) => 8,
            Sfx::Bark => 9,
            Sfx::Whine => 10,
            Sfx::Paw(_) => 11,
            Sfx::Dig => 12,
            Sfx::Shake => 13,
            Sfx::Whistle => 14,
            Sfx::Plop(_) => 15,
            Sfx::Sizzle(_) => 16,
            Sfx::Hiss(_) => 17,
            Sfx::Drip => 18,
            Sfx::Avalanche(_) => 19,
            Sfx::Yip => 20,
            Sfx::Chomp => 21,
            Sfx::Sneeze => 22,
            Sfx::Snuffle => 23,
            Sfx::Shovel(_) => 24,
            Sfx::Swish(_) => 25,
            Sfx::Pack(_) => 26,
        }
    }

    fn rule(self) -> Rule {
        let r = |gap, cap, steal| Rule { gap, cap, steal };
        match self {
            Sfx::Crunch(_) => r(0.02, 6, true),
            Sfx::Thud(_) | Sfx::Splat(_) => r(0.03, 4, true),
            Sfx::SnowmanBuilt => r(0.25, 2, false),
            Sfx::Accessory => r(0.06, 3, true),
            Sfx::Honk => r(0.3, 1, false),
            Sfx::Beep => r(0.12, 2, false),
            Sfx::Jingle => r(0.2, 2, true),
            Sfx::Whoosh(_) => r(0.1, 2, true),
            Sfx::Bark => r(0.15, 2, true),
            Sfx::Whine => r(0.4, 1, false),
            Sfx::Paw(_) => r(0.06, 3, true),
            // Individual scrapes, scheduled by the dig loop.
            Sfx::Dig => r(0.0, 3, true),
            Sfx::Shake => r(0.7, 1, false),
            Sfx::Whistle => r(0.4, 1, false),
            Sfx::Plop(_) => r(0.035, 4, true),
            Sfx::Drip => r(0.045, 4, true),
            Sfx::Avalanche(_) => r(0.4, 2, true),
            Sfx::Yip => r(0.12, 2, true),
            Sfx::Chomp => r(0.15, 1, true),
            Sfx::Sneeze => r(0.8, 1, false),
            Sfx::Snuffle => r(0.35, 1, false),
            // Individual strokes, scheduled by the shovel loop.
            Sfx::Shovel(_) => r(0.0, 2, true),
            Sfx::Swish(_) => r(0.15, 2, true),
            Sfx::Pack(_) => r(0.3, 2, true),
            // Loops: a trigger only keeps them alive.
            Sfx::Sizzle(_) | Sfx::Hiss(_) => r(0.0, 1, false),
        }
    }

    /// Amounts clamped to 0..1; NaN becomes 0.
    fn sanitized(self) -> Self {
        let c = |a: f32| if a.is_finite() { a.clamp(0.0, 1.0) } else { 0.0 };
        match self {
            Sfx::Crunch(a) => Sfx::Crunch(c(a)),
            Sfx::Thud(a) => Sfx::Thud(c(a)),
            Sfx::Splat(a) => Sfx::Splat(c(a)),
            Sfx::Whoosh(a) => Sfx::Whoosh(c(a)),
            Sfx::Paw(a) => Sfx::Paw(c(a)),
            Sfx::Plop(a) => Sfx::Plop(c(a)),
            Sfx::Sizzle(a) => Sfx::Sizzle(c(a)),
            Sfx::Hiss(a) => Sfx::Hiss(c(a)),
            Sfx::Avalanche(a) => Sfx::Avalanche(c(a)),
            Sfx::Shovel(a) => Sfx::Shovel(c(a)),
            Sfx::Swish(a) => Sfx::Swish(c(a)),
            Sfx::Pack(a) => Sfx::Pack(c(a)),
            other => other,
        }
    }
}

/// A decoded recording: mono samples at `rate` Hz.
#[derive(Clone, Debug, Default)]
pub struct Clip {
    pub rate: f32,
    pub data: Vec<f32>,
}

/// Decode a PCM WAV file (8/16/24-bit integer or 32-bit float, any channel
/// count; channels are mixed to mono). Returns `None` if it is not one.
pub fn parse_wav(bytes: &[u8]) -> Option<Clip> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let u16le = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]);
    let u32le = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let mut i = 12;
    let (mut fmt, mut chans, mut rate, mut bits) = (0u16, 0u16, 0u32, 0u16);
    while i + 8 <= bytes.len() {
        let id = &bytes[i..i + 4];
        let len = u32le(&bytes[i + 4..i + 8]) as usize;
        let body = &bytes[i + 8..(i + 8).saturating_add(len).min(bytes.len())];
        if id == b"fmt " && body.len() >= 16 {
            fmt = u16le(&body[0..2]);
            chans = u16le(&body[2..4]);
            rate = u32le(&body[4..8]);
            bits = u16le(&body[14..16]);
            if fmt == 0xFFFE && body.len() >= 26 {
                fmt = u16le(&body[24..26]);
            }
        } else if id == b"data" {
            if chans == 0 || rate == 0 || !(fmt == 1 || fmt == 3) {
                return None;
            }
            let bps = (bits / 8) as usize;
            let frame = bps * chans as usize;
            if frame == 0 {
                return None;
            }
            let mut data = Vec::with_capacity(body.len() / frame);
            for f in body.chunks_exact(frame) {
                let mut sum = 0.0f32;
                for c in f.chunks_exact(bps) {
                    sum += match (fmt, bits) {
                        (1, 8) => (c[0] as f32 - 128.0) / 128.0,
                        (1, 16) => i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0,
                        (1, 24) => (((c[2] as i32) << 24 | (c[1] as i32) << 16 | (c[0] as i32) << 8) >> 8) as f32 / 8_388_608.0,
                        (3, 32) => f32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                        _ => return None,
                    };
                }
                let s = sum / chans as f32;
                data.push(if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 });
            }
            return Some(Clip { rate: rate as f32, data });
        }
        i = i.saturating_add(8 + len + (len & 1));
    }
    None
}

/// Drop the quiet lead-in of a recording (keeps a few ms before the onset).
fn trim_lead(c: &mut Clip) {
    let peak = c.data.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if let Some(on) = c.data.iter().position(|v| v.abs() > peak * 0.12) {
        let keep = (0.004 * c.rate) as usize;
        c.data.drain(..on.saturating_sub(keep));
    }
}

/// RMS of `len` samples of `d` from `start` (0 past the end).
fn rms_at(d: &[f32], start: usize, len: usize) -> f32 {
    let end = (start + len.max(1)).min(d.len());
    if start >= end {
        return 0.0;
    }
    (d[start..end].iter().map(|x| x * x).sum::<f32>() / (end - start) as f32).sqrt()
}

/// A gain that brings a slice of RMS `rms` to a common loudness.
fn even_gain(rms: f32) -> f32 {
    if rms > 1e-4 {
        (0.1 / rms).clamp(0.4, 2.5)
    } else {
        0.0
    }
}

/// One playable piece of a recording: clip index, first sample, gain that
/// evens out the loudness of the pieces.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slice {
    clip: usize,
    start: usize,
    gain: f32,
}

/// The whole recording as one slice (single events: a shovel stroke, a clump).
fn whole(id: usize, c: &Clip) -> Vec<Slice> {
    let gain = even_gain(rms_at(&c.data, 0, (0.2 * c.rate) as usize));
    if gain > 0.0 {
        vec![Slice { clip: id, start: 0, gain }]
    } else {
        Vec::new()
    }
}

/// Every place where something starts in a recording (a crunch, a heel
/// then a toe, a scrape): the envelope jumps up to near its loudest.
fn onsets(id: usize, c: &Clip, min_gap: f32) -> Vec<Slice> {
    let hop = ((0.005 * c.rate) as usize).max(1);
    let env: Vec<f32> = (0..c.data.len() / hop).map(|i| rms_at(&c.data, i * hop, hop)).collect();
    let max = env.iter().fold(0.0f32, |m, v| m.max(*v));
    let back = (0.04 * c.rate / hop as f32) as usize;
    let gap = (min_gap * c.rate / hop as f32) as usize;
    let mut out: Vec<Slice> = Vec::new();
    let mut last: Option<usize> = None;
    for i in 0..env.len() {
        let before = env[i.saturating_sub(back)..i].iter().fold(f32::MAX, |m, v| m.min(*v));
        let rises = i == 0 || env[i] > before * 2.5;
        if env[i] >= max * 0.3 && rises && last.map_or(true, |l| i - l >= gap) {
            let start = (i * hop).saturating_sub((0.003 * c.rate) as usize);
            let gain = even_gain(rms_at(&c.data, start, (0.12 * c.rate) as usize));
            if gain > 0.0 {
                out.push(Slice { clip: id, start, gain });
                last = Some(i);
            }
        }
    }
    out
}

/// Windows of a texture recording (creaks, squeezing) that are loud
/// enough to use, every 20 ms.
fn windows(id: usize, c: &Clip, win: f32) -> Vec<Slice> {
    let win = (win * c.rate) as usize;
    let hop = ((0.02 * c.rate) as usize).max(1);
    let mut v = Vec::new();
    let mut s = 0;
    while win > 0 && s + win <= c.data.len() {
        v.push((s, rms_at(&c.data, s, win)));
        s += hop;
    }
    let max = v.iter().fold(0.0f32, |m, x| m.max(x.1));
    v.retain(|x| x.1 >= max * 0.45 && x.1 > 1e-4);
    v.into_iter().map(|(start, rms)| Slice { clip: id, start, gain: even_gain(rms) }).collect()
}

/// Recordings of one kind of sound and the slices of them worth playing.
#[derive(Clone, Debug, Default)]
struct Bank {
    slices: Vec<Slice>,
    /// How many different recordings the slices come from.
    clips: usize,
    /// The slice played last.
    last: Option<usize>,
}

impl Bank {
    fn new(slices: Vec<Slice>) -> Self {
        let mut ids: Vec<usize> = slices.iter().map(|s| s.clip).collect();
        ids.dedup();
        Self { clips: ids.len(), slices, last: None }
    }

    fn is_empty(&self) -> bool {
        self.slices.is_empty()
    }

    /// Whether slice `k` may follow the last one: never the same slice
    /// twice in a row and, with several recordings, never the same
    /// recording twice in a row either.
    fn fresh(&self, k: usize) -> bool {
        match self.last {
            None => true,
            Some(l) if self.clips > 1 => self.slices[k].clip != self.slices[l].clip,
            Some(l) => k != l || self.slices.len() == 1,
        }
    }

    /// A random slice (see [`Bank::fresh`]). No allocation: it runs on the
    /// audio thread too.
    fn pick(&mut self, rng: &mut Rng) -> Option<Slice> {
        let n = (0..self.slices.len()).filter(|&k| self.fresh(k)).count();
        if n == 0 {
            return None;
        }
        let want = rng.range_i(0, n as i32) as usize;
        let k = (0..self.slices.len()).filter(|&k| self.fresh(k)).nth(want)?;
        self.last = Some(k);
        Some(self.slices[k])
    }

    /// The slice nearest to position `at` (0 = first .. 1 = last), or its
    /// neighbour if that one was played last (clumps are ordered small to
    /// big).
    fn pick_at(&mut self, at: f32) -> Option<Slice> {
        let n = self.slices.len();
        if n == 0 {
            return None;
        }
        let mut k = ((at.clamp(0.0, 1.0) * (n - 1) as f32).round() as usize).min(n - 1);
        if n > 1 && self.last == Some(k) {
            k = if k + 1 < n && (k == 0 || at * (n - 1) as f32 > k as f32) { k + 1 } else { k - 1 };
        }
        self.last = Some(k);
        Some(self.slices[k])
    }
}

/// How the snow being touched colours its sounds.
#[derive(Clone, Copy, Debug)]
struct Tone {
    /// Pitch factor: squeaky packed snow a little higher, slush lower.
    pitch: f32,
    /// Low-pass cutoff in Hz (0 = open): powder and slush are muffled.
    lp: f32,
    powder: f32,
    wet: f32,
    slush: f32,
}

/// Continuous sound drivers, updated every frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ambience {
    /// 0..1 wind strength.
    pub wind: f32,
    /// 0..1 gust.
    pub gust: f32,
    /// 0..1 snowball rolling speed.
    pub rolling: f32,
    /// 0..1.5 vehicle engine activity (0 = none).
    pub engine: f32,
    /// The snow being worked (under the rolling ball, the shovel or the
    /// pointer), as weights 0..1: light dry powder...
    pub powder: f32,
    /// ...moist, sticky snow that packs...
    pub wet: f32,
    /// ...and water-logged slush. All zero: settled, crunchy snow.
    pub slush: f32,
    /// 0..1 how hard the workshop shovel is digging into snow right now.
    pub shovel: f32,
    /// Snow on the shovel, 0..1 of a full load; a sudden drop is a fling.
    pub load: f32,
    /// Snow packed into snowballs (grows as they are made and rolled
    /// bigger), in units of a small hand-made snowball.
    pub packed: f32,
    /// Where the snow being worked is, -1 (left) .. 1 (right).
    pub pan: f32,
}

/// Growth of [`Ambience::packed`] that makes one packing sound.
const PACK_STEP: f32 = 1.0;

/// Flush values too small to matter, so filters never crawl through
/// denormals (which are very slow on x86).
#[inline]
fn flush(x: f32) -> f32 {
    if x.abs() < 1e-18 {
        0.0
    } else {
        x
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Svf {
    low: f32,
    band: f32,
}

impl Svf {
    /// Chamberlin state-variable filter; returns (low, band, high).
    /// Stable while `f * f + 2 * f * q < 4`; all callers stay well inside.
    #[inline]
    fn process(&mut self, x: f32, f: f32, q: f32) -> (f32, f32, f32) {
        let high = x - self.low - q * self.band;
        self.band = flush(self.band + f * high);
        self.low = flush(self.low + f * self.band);
        (self.low, self.band, high)
    }
}

#[inline]
fn svf_coef(freq: f32, sr: f32) -> f32 {
    (2.0 * (PI * freq.min(sr * 0.22) / sr).sin()).min(1.2)
}

#[inline]
fn smooth01(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[inline]
fn wrap(p: &mut f32) {
    if *p >= 1.0 {
        *p -= p.floor();
    }
}

/// Per-sample coefficient of a one-pole smoother with time constant `secs`.
#[inline]
fn one_pole(secs: f32, sr: f32) -> f32 {
    1.0 - (-1.0 / (secs * sr).max(1.0)).exp()
}

/// Catmull-Rom interpolation of `d` at fractional index `pos`.
#[inline]
fn hermite(d: &[f32], pos: f32) -> f32 {
    let i = pos as usize;
    let t = pos - i as f32;
    let at = |k: usize| d.get(k).copied().unwrap_or(0.0);
    let xm1 = if i > 0 { at(i - 1) } else { 0.0 };
    let (x0, x1, x2) = (at(i), at(i + 1), at(i + 2));
    let c1 = 0.5 * (x1 - xm1);
    let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
    let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
    ((c3 * t + c2) * t + c1) * t + x0
}

/// Amplitude shape over a voice's life.
#[derive(Clone, Copy, Debug)]
enum Env {
    /// Exponential decay to about -60 dB at the end (percussive).
    Exp,
    /// Smooth attack and release as fractions of the length; flat between.
    Asr(f32, f32),
    /// Rises to a peak at this fraction of the length, then fades out.
    Swell(f32),
}

impl Env {
    #[inline]
    fn at(self, t: f32) -> f32 {
        match self {
            Env::Exp => 1.0,
            Env::Asr(a, r) => {
                let up = if a > 0.0 { smooth01(t / a) } else { 1.0 };
                let down = if r > 0.0 { smooth01((1.0 - t) / r) } else { 1.0 };
                up.min(down)
            }
            Env::Swell(p) => {
                if t < p {
                    smooth01(t / p)
                } else {
                    let x = ((1.0 - t) / (1.0 - p).max(1e-3)).clamp(0.0, 1.0);
                    x * x
                }
            }
        }
    }
}

enum VoiceKind {
    /// Short band-passed noise grain.
    Grain { f: f32, q: f32, svf: Svf },
    /// Pitched sine with exponential pitch drop (thuds).
    Thump { freq: f32, drop: f32, phase: f32, noise: f32, svf: Svf },
    /// Inharmonic bell partials.
    Bell { freqs: [f32; 4], amps: [f32; 4], phases: [f32; 4] },
    /// Two-tone horn made of a few harmonics.
    Horn { freq: f32, phase: f32 },
    /// Pure beep.
    Beep { freq: f32, phase: f32 },
    /// Band-passed noise swept from `from` to `to` (or there and back when `arc`).
    Sweep { from: f32, to: f32, arc: bool, svf: Svf },
    /// A recording from `pos` up to `end`, at `step` source samples per
    /// output sample, through a gentle two-pole low-pass (`lp` is the
    /// one-pole coefficient; 1 = open).
    Sample { clip: usize, pos: f32, step: f32, end: f32, lp: f32, z: [f32; 2] },
    /// A synthesised "woof": a buzzy voice with falling pitch through a
    /// throat-like formant.
    Woof { freq: f32, drop: f32, phase: f32, svf: Svf, svf2: Svf },
    /// A lip whistle: near-sine gliding to `to` with vibrato and breath.
    Whistle { phase: f32, f: f32, to: f32, k: f32, droop: f32, vib: f32, vib_inc: f32, vib_depth: f32, breath: Svf, air: Svf, jit: f32, jit_to: f32 },
    /// A claw scrape: gritty band-passed noise sweeping down.
    Scrape { from: f32, to: f32, q: f32, svf: Svf, svf2: Svf, grit: f32 },
    /// Fur flapping: noise pulsed `rate` times a second, brighter on each flap.
    Flutter { phase: f32, rate: f32, svf: Svf, body: Svf },
    /// Deep rumble: low-passed brown noise with a slow, random wobble.
    Rumble { brown: f32, lp1: Svf, lp2: Svf, wob: f32, wob_to: f32 },
    /// A water drop: a sine whose pitch shoots up to `to`.
    Plink { phase: f32, f: f32, to: f32, k: f32 },
}

struct Voice {
    kind: VoiceKind,
    amp: f32,
    /// Per-sample amplitude multiplier (for [`Env::Exp`]).
    decay: f32,
    env: Env,
    /// Remaining samples.
    left: u32,
    total: u32,
    delay: u32,
    pan: f32,
    attack: u32,
    /// Which effect kind started it, and which trigger.
    tag: u8,
    inst: u32,
    /// Samples left of a forced fade-out (0 = none): the voice was stolen.
    fade: u32,
}

/// A loop that triggers keep alive: it plays at `level` until `until`
/// (sample clock), and `env` follows that smoothly.
#[derive(Clone, Copy, Debug, Default)]
struct Hold {
    level: f32,
    until: u64,
    env: f32,
    pan: f32,
    target_pan: f32,
}

impl Hold {
    fn refresh(&mut self, clock: u64, level: f32, pan: f32, hold: u32) {
        if self.env < 1e-3 {
            self.pan = pan;
        }
        self.level = level;
        self.target_pan = pan;
        self.until = clock + hold as u64;
    }

    #[inline]
    fn active(&self, clock: u64) -> bool {
        clock < self.until
    }

    #[inline]
    fn step(&mut self, clock: u64, up: f32, down: f32) -> f32 {
        let target = if self.active(clock) { self.level } else { 0.0 };
        let k = if target > self.env { up } else { down };
        self.env += (target - self.env) * k;
        // The exponential release would trail on for ever; end it once inaudible.
        if target == 0.0 && self.env < 0.01 {
            self.env = 0.0;
        }
        self.pan += (self.target_pan - self.pan) * 0.0005;
        self.env
    }

    fn stop(&mut self) {
        *self = Hold::default();
    }
}

/// State of the freeze-spray loop.
#[derive(Clone, Copy, Debug, Default)]
struct SprayGen {
    hl: Svf,
    hr: Svf,
    /// Two one-pole low-passes per side (the SVF is no good that close to Nyquist).
    ll: [f32; 2],
    lr: [f32; 2],
    open: f32,
    flut: f32,
    flut_to: f32,
    wob: f32,
}

/// State of the sizzle loop.
#[derive(Clone, Copy, Debug, Default)]
struct SizzleGen {
    band_l: Svf,
    band_r: Svf,
    click: Svf,
    cf: f32,
    cq: f32,
    cpan: f32,
    flick: f32,
    flick_to: f32,
}

pub struct Synth {
    sr: f32,
    pub cfg: AudioConfig,
    amb: Ambience,
    smooth: Ambience,
    voices: Vec<Voice>,
    rng: Rng,
    wind_l: Svf,
    wind_r: Svf,
    whistle: Svf,
    brown_l: f32,
    brown_r: f32,
    roll: Svf,
    eng_phase: f32,
    eng_mod: f32,
    eng_svf: Svf,
    lfo: f32,
    crunch_acc: f32,
    master_gain: f32,
    /// Bus limiter envelope.
    lim: f32,
    /// Samples rendered so far (the time base for rate limits and loops).
    clock: u64,
    /// When each effect kind last started.
    last_start: [u64; TAGS],
    next_inst: u32,
    /// Tag and instance given to voices pushed right now.
    cur: (u8, u32),
    spray: Hold,
    spray_gen: SprayGen,
    sizzle: Hold,
    sizzle_gen: SizzleGen,
    dig: Hold,
    dig_next: u64,
    dig_paw: bool,
    /// The shovel loop: strokes into the snow while it is kept alive.
    shovel: Hold,
    shovel_next: u64,
    shovel_strokes: u32,
    /// Snowball growth not yet heard as a packing sound.
    pack_acc: f32,
    /// Whether [`Synth::set_ambience`] has been called (changes are only
    /// meaningful from the second call on).
    amb_seen: bool,
    clips: Vec<Clip>,
    barks: Vec<usize>,
    whine: Option<usize>,
    last_bark: Option<usize>,
    /// Footsteps in settled snow (every crunch in them).
    steps: Bank,
    /// A step into deep powder.
    powder: Bank,
    /// Shovel strokes (whole recordings).
    shovel_bank: Bank,
    /// Hand-digging scrapes.
    scrapes: Bank,
    /// Snow squeezed between hands.
    pack: Bank,
    /// Clumps landing, small to big.
    clumps: Bank,
    /// Creaky snow under a rolling snowball.
    creak: Bank,
    whump: Option<usize>,
    swish: Option<usize>,
}

impl Synth {
    pub fn new(sample_rate: u32, cfg: AudioConfig) -> Self {
        Self {
            sr: sample_rate.max(8000) as f32,
            cfg,
            amb: Ambience::default(),
            smooth: Ambience::default(),
            voices: Vec::with_capacity(MAX_VOICES),
            rng: Rng::new(0x5a0d),
            wind_l: Svf::default(),
            wind_r: Svf::default(),
            whistle: Svf::default(),
            brown_l: 0.0,
            brown_r: 0.0,
            roll: Svf::default(),
            eng_phase: 0.0,
            eng_mod: 0.0,
            eng_svf: Svf::default(),
            lfo: 0.0,
            crunch_acc: 0.0,
            master_gain: 0.0,
            lim: 0.0,
            clock: 0,
            last_start: [NEVER; TAGS],
            next_inst: 0,
            cur: (TAG_AMBIENT, 0),
            spray: Hold::default(),
            spray_gen: SprayGen::default(),
            sizzle: Hold::default(),
            sizzle_gen: SizzleGen::default(),
            dig: Hold::default(),
            dig_next: 0,
            dig_paw: false,
            shovel: Hold::default(),
            shovel_next: 0,
            shovel_strokes: 0,
            pack_acc: 0.0,
            amb_seen: false,
            clips: Vec::new(),
            barks: Vec::new(),
            whine: None,
            last_bark: None,
            steps: Bank::default(),
            powder: Bank::default(),
            shovel_bank: Bank::default(),
            scrapes: Bank::default(),
            pack: Bank::default(),
            clumps: Bank::default(),
            creak: Bank::default(),
            whump: None,
            swish: None,
        }
        .with_recordings()
    }

    /// Decode the embedded recordings once.
    fn with_recordings(mut self) -> Self {
        use crate::sounds as snd;
        for wav in snd::BARKS {
            if let Some(mut c) = parse_wav(wav) {
                trim_lead(&mut c);
                self.clips.push(c);
                self.barks.push(self.clips.len() - 1);
            }
        }
        self.whine = self.load(snd::WHINE);
        // Slice every recording of a kind into one bank.
        let bank = |s: &mut Self, wavs: &[&[u8]], slicer: &dyn Fn(usize, &Clip) -> Vec<Slice>| {
            let mut slices = Vec::new();
            for wav in wavs {
                if let Some(id) = s.load(Some(wav)) {
                    slices.extend(slicer(id, &s.clips[id]));
                }
            }
            Bank::new(slices)
        };
        let opt = |w: Option<&'static [u8]>| -> Vec<&'static [u8]> { w.into_iter().collect() };
        self.steps = bank(&mut self, snd::STEPS, &|id, c| onsets(id, c, 0.09));
        self.powder = bank(&mut self, &opt(snd::POWDER_STEP), &|id, c| onsets(id, c, 0.09));
        self.shovel_bank = bank(&mut self, snd::SHOVEL, &whole);
        self.scrapes = bank(&mut self, &opt(snd::DIG), &|id, c| onsets(id, c, 0.12));
        self.pack = bank(&mut self, snd::PACK, &|id, c| windows(id, c, 0.15));
        self.clumps = bank(&mut self, snd::CLUMPS, &whole);
        self.creak = bank(&mut self, &opt(snd::ROLL), &|id, c| windows(id, c, 0.12));
        self.whump = self.load(snd::WHUMP);
        self.swish = self.load(snd::SWISH);
        self
    }

    /// Decode one recording into `clips`.
    fn load(&mut self, wav: Option<&[u8]>) -> Option<usize> {
        let c = parse_wav(wav?)?;
        self.clips.push(c);
        Some(self.clips.len() - 1)
    }

    /// Number of embedded recordings that decoded.
    pub fn recordings(&self) -> usize {
        self.clips.len()
    }

    /// Voices currently allocated (sounding or waiting to start).
    pub fn active_voices(&self) -> usize {
        self.voices.len()
    }

    /// Update the continuous drivers (once per frame). Besides the loops,
    /// this hears what changes between frames: the shovel digging, its
    /// load being flung, and snowballs being made or rolled bigger.
    pub fn set_ambience(&mut self, a: Ambience) {
        let c = |v: f32, hi: f32| if v.is_finite() { v.clamp(0.0, hi) } else { 0.0 };
        let a = Ambience {
            wind: c(a.wind, 1.0),
            gust: c(a.gust, 1.0),
            rolling: c(a.rolling, 1.0),
            engine: c(a.engine, 1.5),
            powder: c(a.powder, 1.0),
            wet: c(a.wet, 1.0),
            slush: c(a.slush, 1.0),
            shovel: c(a.shovel, 1.0),
            load: c(a.load, 1.0),
            packed: c(a.packed, 1.0e6),
            pan: if a.pan.is_finite() { a.pan.clamp(-1.0, 1.0) } else { 0.0 },
        };
        let prev = std::mem::replace(&mut self.amb, a);
        let seen = std::mem::replace(&mut self.amb_seen, true);
        if a.shovel > 0.01 {
            self.trigger(Sfx::Shovel(a.shovel), a.pan);
        }
        if !seen {
            return;
        }
        // The load left the shovel at once: it was flung.
        if prev.load > 0.05 && a.load < prev.load * 0.4 {
            self.shovel.stop();
            self.trigger(Sfx::Swish(prev.load), a.pan);
        }
        // Snowballs made or growing: snow being packed. A huge jump is not
        // growth (sound was off for a while, say) and is ignored.
        let grow = a.packed - prev.packed;
        if grow > 0.0 && grow < 25.0 {
            self.pack_acc += grow;
            if self.pack_acc >= PACK_STEP {
                let amount = (0.35 + 0.25 * self.pack_acc).min(1.0);
                self.pack_acc = 0.0;
                self.trigger(Sfx::Pack(amount), a.pan);
            }
        }
    }

    fn secs(&self, s: f32) -> u32 {
        (s * self.sr) as u32
    }

    /// Volumes clamped to 0..1 (the config may come straight from disk).
    fn clean_cfg(&mut self) {
        let c = &mut self.cfg;
        for v in [&mut c.master, &mut c.wind, &mut c.crunch, &mut c.rolling, &mut c.snowman, &mut c.engine, &mut c.dog, &mut c.tools] {
            *v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.5 };
        }
    }

    fn push(&mut self, kind: VoiceKind, amp: f32, seconds: f32, delay: f32, pan: f32) {
        self.push_env(kind, amp, seconds, delay, pan, Env::Exp);
    }

    fn push_env(&mut self, kind: VoiceKind, amp: f32, seconds: f32, delay: f32, pan: f32, env: Env) {
        if self.voices.len() >= MAX_VOICES || !(amp > 1e-5 && amp.is_finite()) {
            return;
        }
        let total = self.secs(seconds).max(1);
        // Exponential decay reaching ~-60 dB at the end.
        let decay = if matches!(env, Env::Exp) { (-6.9 / total as f32).exp() } else { 1.0 };
        let pan = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 };
        let (tag, inst) = self.cur;
        self.voices.push(Voice { kind, amp, decay, env, left: total, total, delay: self.secs(delay.max(0.0)), pan, attack: self.secs(0.002).max(1), tag, inst, fade: 0 });
    }

    fn grain(&mut self, f: f32, q: f32, amp: f32, len: f32, delay: f32, pan: f32) {
        let f = svf_coef(f, self.sr);
        self.push(VoiceKind::Grain { f, q, svf: Svf::default() }, amp, len, delay, pan);
    }

    fn thump(&mut self, freq: f32, drop: f32, noise: f32, amp: f32, len: f32, delay: f32, pan: f32) {
        self.push(VoiceKind::Thump { freq, drop, phase: 0.0, noise, svf: Svf::default() }, amp, len, delay, pan);
    }

    /// Play `len` source samples of a recording from `start` (all of it when
    /// `len` is `None`), with a fade-out over the last `fade` of it.
    #[allow(clippy::too_many_arguments)]
    fn push_clip(&mut self, clip: usize, amp: f32, pitch: f32, pan: f32, delay: f32, start: usize, len: Option<usize>, fade: f32) {
        let attack = if start > 0 { 0.03 } else { 0.0 };
        self.push_clip_lp(clip, amp, pitch, pan, delay, start, len, (attack, fade), 0.0);
    }

    /// [`Synth::push_clip`] with an attack and a fade-out (fractions of the
    /// length) and a low-pass at `lp` Hz (0 = open).
    #[allow(clippy::too_many_arguments)]
    fn push_clip_lp(&mut self, clip: usize, amp: f32, pitch: f32, pan: f32, delay: f32, start: usize, len: Option<usize>, (attack, fade): (f32, f32), lp: f32) {
        let Some(c) = self.clips.get(clip) else { return };
        if c.data.len() < 4 || start >= c.data.len() - 2 {
            return;
        }
        let end = len.map_or(c.data.len() - 1, |n| (start + n).min(c.data.len() - 1));
        let step = c.rate / self.sr * pitch.clamp(0.25, 4.0);
        let seconds = (end - start) as f32 / step / self.sr;
        let lp = if lp > 0.0 { 1.0 - (-TAU * lp.min(self.sr * 0.45) / self.sr).exp() } else { 1.0 };
        let kind = VoiceKind::Sample { clip, pos: start as f32, step, end: end as f32, lp, z: [0.0; 2] };
        let env = Env::Asr(attack.clamp(0.0, 0.9), fade.max(0.004 / seconds.max(1e-3)).min(1.0));
        self.push_env(kind, amp, seconds, delay, pan, env);
    }

    /// Play a slice of a bank's recording: `secs` long (`None`: to the end),
    /// at `pitch`, starting up to `jitter` seconds late (a random offset).
    #[allow(clippy::too_many_arguments)]
    fn play_slice(&mut self, sl: Slice, amp: f32, pitch: f32, pan: f32, delay: f32, secs: Option<f32>, jitter: f32, shape: (f32, f32), lp: f32) {
        let Some(rate) = self.clips.get(sl.clip).map(|c| c.rate) else { return };
        let start = sl.start + (self.rng.range(0.0, jitter.max(0.0)) * rate) as usize;
        let len = secs.map(|s| (s * rate) as usize);
        self.push_clip_lp(sl.clip, amp * sl.gain, pitch, pan, delay, start, len, shape, lp);
    }

    /// How the snow being worked sounds right now (see [`Ambience`]).
    fn tone(&self) -> Tone {
        let (p, w, s) = (self.amb.powder, self.amb.wet, self.amb.slush);
        let pitch = (1.0 - 0.06 * p + 0.05 * w * (1.0 - s) - 0.2 * s).clamp(0.7, 1.15);
        // Powder is soft and muffled; slush is dull.
        let open = 9000.0;
        let lp = if p.max(s) > 0.02 { (open - (open - 1700.0) * p).min(open - (open - 1000.0) * s) } else { 0.0 };
        Tone { pitch, lp, powder: p, wet: w, slush: s }
    }

    /// A random pitch factor within ±10 % of `centre`.
    fn vary(&mut self, centre: f32) -> f32 {
        centre * self.rng.range(0.9, 1.1)
    }

    /// Distinct live instances with `tag`, and the oldest of them.
    fn instances(&self, tag: u8) -> (usize, Option<u32>) {
        let mut ids = [0u32; 16];
        let mut n = 0;
        let mut oldest: Option<u32> = None;
        for v in &self.voices {
            if v.tag != tag || v.fade > 0 || ids[..n].contains(&v.inst) {
                continue;
            }
            if n < ids.len() {
                ids[n] = v.inst;
                n += 1;
            }
            let age = |i: u32| self.next_inst.wrapping_sub(i);
            if oldest.map_or(true, |o| age(v.inst) > age(o)) {
                oldest = Some(v.inst);
            }
        }
        (n, oldest)
    }

    /// Fade out (quickly) every voice of one trigger.
    fn release(&mut self, inst: u32) {
        let fade = self.secs(0.012).max(1);
        self.voices.retain_mut(|v| {
            if v.inst != inst {
                return true;
            }
            if v.delay > 0 {
                return false;
            }
            if v.fade == 0 || v.fade > fade {
                v.fade = fade;
            }
            true
        });
    }

    /// Apply the effect's [`Rule`]; on success, the voices pushed next
    /// belong to a new instance of it.
    fn admit(&mut self, sfx: Sfx) -> bool {
        let tag = sfx.tag();
        let rule = sfx.rule();
        let last = self.last_start[tag as usize];
        if last != NEVER && self.clock.saturating_sub(last) < (rule.gap * self.sr) as u64 {
            return false;
        }
        let (n, oldest) = self.instances(tag);
        if n >= rule.cap {
            match oldest {
                Some(o) if rule.steal => self.release(o),
                _ => return false,
            }
        }
        self.last_start[tag as usize] = self.clock;
        self.next_inst = self.next_inst.wrapping_add(1);
        self.cur = (tag, self.next_inst);
        true
    }

    /// A random bark, never the same as the previous one.
    fn pick_bark(&mut self) -> usize {
        let n = self.barks.len();
        let k = match self.last_bark {
            Some(l) if n > 1 => (l + 1 + self.rng.range_i(0, n as i32 - 1) as usize) % n,
            _ => self.rng.range_i(0, n as i32) as usize,
        };
        self.last_bark = Some(k);
        k
    }

    /// Trigger a one-shot effect. `pan` is -1 (left) .. 1 (right).
    pub fn trigger(&mut self, sfx: Sfx, pan: f32) {
        if !self.cfg.enabled {
            return;
        }
        self.clean_cfg();
        let sfx = sfx.sanitized();
        let pan = if pan.is_finite() { pan.clamp(-1.0, 1.0) } else { 0.0 };
        // Loops: a trigger keeps them going for a moment.
        match sfx {
            Sfx::Hiss(a) => {
                let hold = self.secs(0.17);
                self.spray.refresh(self.clock, 0.35 + 0.65 * a, pan, hold);
                return;
            }
            Sfx::Sizzle(a) => {
                let hold = self.secs(0.22);
                self.sizzle.refresh(self.clock, 0.35 + 0.65 * a, pan, hold);
                return;
            }
            Sfx::Dig => {
                if !self.dig.active(self.clock) {
                    self.dig_next = self.clock;
                }
                let hold = self.secs(0.42);
                self.dig.refresh(self.clock, 1.0, pan, hold);
                return;
            }
            Sfx::Shovel(a) => {
                if !self.shovel.active(self.clock) {
                    self.shovel_next = self.clock;
                    self.shovel_strokes = 0;
                }
                // Long enough to bridge a frame that took no snow.
                let hold = self.secs(0.12);
                self.shovel.refresh(self.clock, a.max(0.05), pan, hold);
                return;
            }
            _ => {}
        }
        if self.admit(sfx) {
            self.play(sfx, pan);
        }
    }

    fn play(&mut self, sfx: Sfx, pan: f32) {
        match sfx {
            Sfx::Bark if self.barks.is_empty() => {
                let vol = 0.55 * self.cfg.dog;
                let f0 = self.rng.range(380.0, 470.0);
                let drop = (0.62f32).powf(1.0 / self.secs(0.16) as f32);
                self.push(VoiceKind::Woof { freq: f0, drop, phase: 0.0, svf: Svf::default(), svf2: Svf::default() }, vol, 0.16, 0.0, pan);
                if self.rng.chance(0.4) {
                    let f1 = f0 * self.rng.range(0.95, 1.05);
                    self.push(VoiceKind::Woof { freq: f1, drop, phase: 0.0, svf: Svf::default(), svf2: Svf::default() }, vol * 0.85, 0.15, 0.24, pan);
                }
            }
            Sfx::Bark => {
                let vol = 0.75 * self.cfg.dog * self.rng.range(0.88, 1.0);
                let pitch = self.rng.range(0.94, 1.06);
                let k = self.pick_bark();
                self.push_clip(self.barks[k], vol, pitch, pan, 0.0, 0, None, 0.0);
                // Now and then a "woof-woof".
                if self.rng.chance(0.3) {
                    let k2 = self.pick_bark();
                    let gap = self.rng.range(0.24, 0.34);
                    let p2 = pitch * self.rng.range(0.97, 1.04);
                    let v2 = vol * self.rng.range(0.78, 0.92);
                    self.push_clip(self.barks[k2], v2, p2, pan, gap, 0, None, 0.0);
                }
            }
            Sfx::Whine => {
                if let Some(c) = self.whine {
                    let pitch = self.rng.range(0.97, 1.04);
                    let vol = 0.42 * self.cfg.dog;
                    self.push_clip(c, vol, pitch, pan, 0.0, 0, None, 0.15);
                }
            }
            Sfx::Paw(a) => self.paw_step(a, pan),
            Sfx::Shake => self.shake(pan),
            Sfx::Whistle => self.whistle(pan),
            Sfx::Plop(a) => self.plop(a, pan),
            Sfx::Avalanche(a) => self.avalanche(a, pan),
            Sfx::Drip => self.drip(pan),
            Sfx::Yip => self.yip(pan),
            Sfx::Chomp => self.chomp(pan),
            Sfx::Sneeze => self.sneeze(pan),
            Sfx::Snuffle => self.snuffle(pan),
            // Loops are handled in `trigger`.
            Sfx::Dig | Sfx::Sizzle(_) | Sfx::Hiss(_) | Sfx::Shovel(_) => {}
            Sfx::Crunch(a) => self.crunch(a, pan, self.cfg.crunch, 0.0),
            Sfx::Swish(a) => self.swish_sound(a, pan),
            Sfx::Pack(a) => self.pack_sound(a, pan),
            Sfx::Thud(a) => {
                let vol = (0.35 + 0.65 * a) * self.cfg.crunch;
                let f = self.rng.range(70.0, 105.0);
                self.thump(f, 0.99985, 0.5, vol * 0.8, 0.22, 0.0, pan);
                // The snow it lands in.
                if !self.clumps.is_empty() {
                    self.clump(a, vol * 0.3, pan, 0.0);
                } else {
                    self.crunch_grains(a * 0.4, pan, self.cfg.crunch);
                }
            }
            Sfx::Splat(a) => {
                let vol = (0.4 + 0.6 * a) * self.cfg.crunch;
                if self.clumps.is_empty() {
                    self.push(VoiceKind::Sweep { from: 1800.0, to: 500.0, arc: false, svf: Svf::default() }, vol * 0.7, 0.16, 0.0, pan);
                    self.thump(120.0, 0.9998, 0.8, vol * 0.6, 0.12, 0.0, pan);
                    self.crunch_grains(a, pan, self.cfg.crunch);
                } else {
                    // A snowball bursting: the hit, the clump it breaks into,
                    // and a little crunch of packed snow giving way.
                    self.thump(120.0, 0.9998, 0.8, vol * 0.25, 0.1, 0.0, pan);
                    let hit = self.clumps.slices[0];
                    let p = self.vary(1.05 - 0.1 * a);
                    self.play_slice(hit, vol * 0.5, p, pan, 0.0, None, 0.0, (0.0, 0.3), 0.0);
                    self.clump(0.3 + 0.6 * a, vol * 0.35, pan, 0.01);
                    self.crunch(a * 0.6, pan, self.cfg.crunch * 0.6, 0.02);
                }
            }
            Sfx::SnowmanBuilt => {
                let v = self.cfg.snowman;
                self.thump(260.0, 0.9996, 0.0, 0.35 * v, 0.12, 0.0, pan);
                // Rising magical arpeggio C6 E6 G6 C7 E7.
                let notes = [1046.5f32, 1318.5, 1568.0, 2093.0, 2637.0];
                for (i, f) in notes.iter().enumerate() {
                    let det = 1.0 + self.rng.range(-0.002, 0.002);
                    let freqs = [f * det, f * 2.0 * det, f * 3.01, f * 4.2];
                    let amps = [1.0, 0.35, 0.12, 0.05];
                    let p = pan + (i as f32 - 2.0) * 0.18;
                    self.push(VoiceKind::Bell { freqs, amps, phases: [0.0; 4] }, 0.13 * v, 1.3, 0.06 + i as f32 * 0.075, p);
                }
            }
            Sfx::Accessory => {
                let v = self.cfg.snowman;
                for (i, f) in [1760.0f32, 2349.3].iter().enumerate() {
                    let freqs = [*f, f * 2.0, f * 2.76, f * 5.4];
                    self.push(VoiceKind::Bell { freqs, amps: [1.0, 0.3, 0.2, 0.06], phases: [0.0; 4] }, 0.12 * v, 0.7, i as f32 * 0.07, pan);
                }
            }
            Sfx::Honk => {
                let v = self.cfg.engine;
                self.push(VoiceKind::Horn { freq: 466.0, phase: 0.0 }, 0.18 * v, 0.13, 0.0, pan);
                self.push(VoiceKind::Horn { freq: 554.0, phase: 0.0 }, 0.18 * v, 0.16, 0.17, pan);
            }
            Sfx::Beep => {
                let v = self.cfg.engine;
                self.push(VoiceKind::Beep { freq: 1180.0, phase: 0.0 }, 0.1 * v, 0.16, 0.0, pan);
            }
            Sfx::Jingle => {
                let v = self.cfg.engine.max(self.cfg.snowman);
                for k in 0..9 {
                    let base = self.rng.range(2300.0, 3600.0);
                    let freqs = [base, base * 2.76, base * 5.4, base * 8.93];
                    let amps = [1.0, 0.6, 0.35, 0.2];
                    let d = k as f32 * 0.055 + self.rng.range(0.0, 0.02);
                    let p = pan + self.rng.range(-0.3, 0.3);
                    self.push(VoiceKind::Bell { freqs, amps, phases: [0.0; 4] }, 0.06 * v, 0.35, d, p);
                }
            }
            Sfx::Whoosh(a) => {
                // Air rushing past a thrown snowball: a band of noise that swells up and back.
                let v = self.cfg.wind.max(0.3) * (0.4 + 0.6 * a);
                let to = 1500.0 + 900.0 * a;
                self.push_env(VoiceKind::Sweep { from: 300.0, to, arc: true, svf: Svf::default() }, 0.55 * v, 0.34, 0.0, pan, Env::Swell(0.45));
            }
        }
    }

    /// A cluster of tiny bright grains: snow crunching.
    fn crunch_grains(&mut self, a: f32, pan: f32, vol: f32) {
        let n = (6.0 + a * 26.0) as usize;
        for _ in 0..n {
            let f = self.rng.range(1400.0, 5200.0);
            let amp = self.rng.range(0.15, 0.55) * (0.4 + a) * vol;
            let d = self.rng.range(0.0, 0.06 + a * 0.14);
            let len = self.rng.range(0.004, 0.02);
            let q = self.rng.range(0.5, 1.0);
            let p = pan + self.rng.range(-0.2, 0.2);
            self.grain(f, q, amp, len, d, p);
        }
    }

    /// Snow crunching: a slice of a real footstep (packed, squeaky snow:
    /// of snow squeezed in the hands; deep powder: of a soft powder step),
    /// longer and fuller the bigger `a` is. Slush adds a squelch.
    fn crunch(&mut self, a: f32, pan: f32, vol: f32, delay: f32) {
        let t = self.tone();
        let v = (0.3 + 0.7 * a) * vol * self.rng.range(0.8, 1.0);
        let use_pack = t.wet * (1.0 - t.slush) > 0.5 && !self.pack.is_empty();
        let use_powder = t.powder > 0.5 && !self.powder.is_empty() && self.rng.chance(0.6);
        let bank = if use_pack {
            &mut self.pack
        } else if use_powder {
            &mut self.powder
        } else {
            &mut self.steps
        };
        let Some(sl) = bank.pick(&mut self.rng) else {
            self.crunch_grains(a, pan, vol);
            return;
        };
        let secs = 0.09 + 0.26 * a + if use_pack { 0.08 } else { 0.0 };
        let pitch = self.vary(t.pitch * if use_pack { 1.05 } else { 1.0 });
        let p = pan + self.rng.range(-0.08, 0.08);
        let jitter = if use_pack { 0.0 } else { 0.006 };
        // Squeezed snow is louder than a footstep slice of the same length.
        let gain = if use_pack { 0.3 } else { 0.6 };
        self.play_slice(sl, v * gain, pitch, p, delay, Some(secs), jitter, (0.02, 0.5), t.lp);
        if t.slush > 0.3 {
            let d = delay + self.rng.range(0.0, 0.03);
            self.squelch(v * 0.25 * t.slush, pan, d);
        }
    }

    /// Wet slush giving way: a short, low, gurgling squelch.
    fn squelch(&mut self, v: f32, pan: f32, delay: f32) {
        let f = self.rng.range(650.0, 950.0);
        let len = self.rng.range(0.07, 0.12);
        self.push_env(VoiceKind::Sweep { from: f, to: f * 0.35, arc: false, svf: Svf::default() }, v, len, delay, pan, Env::Asr(0.15, 0.5));
        let g = self.rng.range(85.0, 120.0);
        self.thump(g, 0.9996, 0.6, v * 0.3, 0.06, delay, pan);
    }

    /// A clump of snow landing: the recording that matches its size (`a`
    /// 0..1), smaller ones a little higher.
    fn clump(&mut self, a: f32, v: f32, pan: f32, delay: f32) {
        let t = self.tone();
        let at = a + self.rng.range(-0.2, 0.2);
        let Some(sl) = self.clumps.pick_at(at) else { return };
        let pitch = self.vary(t.pitch * (1.18 - 0.3 * a));
        let lp = if t.lp > 0.0 { t.lp * 1.5 } else { 0.0 };
        self.play_slice(sl, v * 0.82, pitch, pan, delay, None, 0.0, (0.0, 0.35), lp);
    }

    /// Loose powder flung off the shovel (or pouring): a soft swish.
    fn swish_sound(&mut self, a: f32, pan: f32) {
        let v = (0.3 + 0.7 * a) * self.cfg.crunch;
        let Some(c) = self.swish else {
            let to = 1400.0 + 800.0 * a;
            self.push_env(VoiceKind::Sweep { from: 500.0, to, arc: true, svf: Svf::default() }, v * 0.35, 0.3, 0.0, pan, Env::Swell(0.35));
            return;
        };
        let rate = self.clips[c].rate;
        // A bigger load: a longer, lower swish.
        let pitch = self.vary(1.12 - 0.2 * a);
        let start = (self.rng.range(0.0, 0.08) * rate) as usize;
        let len = ((0.4 + 0.35 * a) * rate) as usize;
        let lp = self.tone().lp;
        // (Where the flung snow lands, the world sends its own plops.)
        self.push_clip_lp(c, v * 0.62, pitch, pan, 0.0, start, Some(len), (0.12, 0.55), lp);
    }

    /// Snow pressed together in the hands (or onto a growing snowball):
    /// a squeaky squeeze.
    fn pack_sound(&mut self, a: f32, pan: f32) {
        let t = self.tone();
        let v = (0.3 + 0.6 * a) * self.cfg.crunch;
        let Some(sl) = self.pack.pick(&mut self.rng) else {
            self.crunch_grains(a * 0.6, pan, self.cfg.crunch);
            return;
        };
        let secs = 0.16 + 0.24 * a;
        let pitch = self.vary(t.pitch * (1.06 - 0.1 * t.powder));
        let delay = self.rng.range(0.03, 0.09);
        self.play_slice(sl, v * 0.5, pitch, pan, delay, Some(secs), 0.0, (0.08, 0.45), t.lp);
        if t.slush > 0.3 {
            self.squelch(v * 0.4 * t.slush, pan, delay);
        }
    }

    /// A paw step: a short, re-pitched slice of a real footstep in snow.
    fn paw_step(&mut self, a: f32, pan: f32) {
        let vol = (0.3 + 0.6 * a) * self.cfg.dog * self.rng.range(0.75, 1.0);
        let t = self.tone();
        let powder = t.powder > 0.4 && !self.powder.is_empty() && self.rng.chance(0.4 + 0.5 * t.powder);
        let picked = if powder { self.powder.pick(&mut self.rng) } else { self.steps.pick(&mut self.rng) };
        match picked {
            Some(sl) => {
                // A dog is lighter than a person: higher, shorter crunches.
                let pitch = self.vary(1.28 * t.pitch);
                let secs = self.rng.range(0.09, 0.16);
                let p = pan + self.rng.range(-0.05, 0.05);
                // Powder is soft, but still heard.
                let gain = if powder { 0.85 } else { 0.55 };
                self.play_slice(sl, vol * gain, pitch, p, 0.0, Some(secs), 0.008, (0.0, 0.55), t.lp);
                if t.slush > 0.4 {
                    self.squelch(vol * 0.25 * t.slush, p, 0.0);
                }
            }
            None => {
                for _ in 0..self.rng.range_i(5, 9) {
                    let f = self.rng.range(1500.0, 4200.0);
                    let amp = self.rng.range(0.12, 0.3) * vol;
                    let d = self.rng.range(0.0, 0.035);
                    let len = self.rng.range(0.004, 0.012);
                    self.grain(f, 0.7, amp, len, d, pan);
                }
                let f = self.rng.range(150.0, 200.0);
                self.thump(f, 0.9995, 0.5, 0.12 * vol, 0.04, 0.0, pan);
            }
        }
    }

    /// One claw scrape of the dig loop (plus a little snow thrown back).
    fn scrape(&mut self) {
        if !self.admit(Sfx::Dig) {
            return;
        }
        self.dig_paw = !self.dig_paw;
        let side = if self.dig_paw { 1.0 } else { -1.0 };
        let pan = self.dig.pan + side * 0.06;
        let v = 0.4 * self.cfg.dog * self.rng.range(0.75, 1.0);
        if let Some(sl) = self.scrapes.pick(&mut self.rng) {
            // A real scrape of snow, quick and a little higher (small paws),
            // the two front paws slightly apart in pitch.
            let t = self.tone();
            let pitch = self.vary(1.15 * t.pitch) * (1.0 + side * 0.04);
            let secs = self.rng.range(0.14, 0.2);
            self.play_slice(sl, v * 0.95, pitch, pan, 0.0, Some(secs), 0.01, (0.05, 0.4), t.lp);
            // A little snow thrown back between the hind legs.
            for _ in 0..self.rng.range_i(1, 4) {
                let f = self.rng.range(2000.0, 5500.0);
                let d = self.rng.range(0.04, 0.12);
                let amp = v * self.rng.range(0.08, 0.2);
                let len = self.rng.range(0.004, 0.012);
                let p = pan - side * self.rng.range(0.05, 0.2);
                self.grain(f, 0.8, amp, len, d, p);
            }
            return;
        }
        let pitch = self.rng.range(0.8, 1.25) * (1.0 + side * 0.07);
        let from = 2600.0 * pitch;
        let to = from * self.rng.range(0.42, 0.62);
        let q = self.rng.range(0.45, 0.75);
        let len = self.rng.range(0.055, 0.09);
        self.push_env(VoiceKind::Scrape { from, to, q, svf: Svf::default(), svf2: Svf::default(), grit: 0.0 }, v, len, 0.0, pan, Env::Asr(0.12, 0.5));
        let f = self.rng.range(120.0, 170.0);
        self.thump(f, 0.9996, 0.4, v * 0.22, 0.05, 0.0, pan);
        for _ in 0..self.rng.range_i(2, 5) {
            let f = self.rng.range(2000.0, 5500.0);
            let d = self.rng.range(0.03, 0.11);
            let amp = v * self.rng.range(0.12, 0.3);
            let len = self.rng.range(0.004, 0.012);
            let p = pan - side * self.rng.range(0.05, 0.2);
            self.grain(f, 0.8, amp, len, d, p);
        }
    }

    /// One stroke of the shovel loop: the blade pushed into the snow, the
    /// "chk" and the scrape after it. A different recording each time,
    /// re-pitched, the later ones from a slightly later point and quieter.
    fn shovel_stroke(&mut self) {
        let a = self.shovel.level;
        if !self.admit(Sfx::Shovel(a)) {
            return;
        }
        let first = self.shovel_strokes == 0;
        self.shovel_strokes += 1;
        let t = self.tone();
        let v = (0.3 + 0.6 * a) * self.cfg.crunch * self.rng.range(0.85, 1.0);
        let pan = self.shovel.pan;
        let Some(sl) = self.shovel_bank.pick(&mut self.rng) else {
            self.crunch_grains(0.3 + 0.5 * a, pan, self.cfg.crunch);
            return;
        };
        let pitch = self.vary(t.pitch);
        if first {
            self.play_slice(sl, v * 0.85, pitch, pan, 0.0, None, 0.0, (0.0, 0.3), t.lp);
        } else {
            let amp = v * self.rng.range(0.55, 0.75);
            self.play_slice(sl, amp, pitch, pan, 0.0, None, 0.03, (0.02, 0.3), t.lp);
        }
        if t.slush > 0.3 {
            self.squelch(v * 0.4 * t.slush, pan, 0.02);
        }
    }

    /// One grain of the rolling snowball: a short piece of real snow
    /// under it, picked by the kind of snow: soft powder steps, crunching
    /// settled snow, creaky packed snow, or dull slush with a squelch now
    /// and then.
    fn roll_grain(&mut self) {
        let r = self.smooth.rolling.min(1.0);
        let t = self.tone();
        let v = (0.3 + 0.7 * r) * self.cfg.rolling * self.rng.range(0.7, 1.0);
        let powder = t.powder > 0.5 && !self.powder.is_empty() && self.rng.chance(t.powder * 0.8);
        let creak = (t.wet > 0.5 || t.slush > 0.5) && !self.creak.is_empty();
        let picked = if powder {
            self.powder.pick(&mut self.rng)
        } else if creak {
            self.creak.pick(&mut self.rng)
        } else if !self.steps.is_empty() {
            self.steps.pick(&mut self.rng)
        } else {
            self.creak.pick(&mut self.rng)
        };
        let Some(sl) = picked else {
            let f = self.rng.range(1800.0, 4800.0);
            let amp = self.rng.range(0.1, 0.3) * self.cfg.rolling;
            self.grain(f, 0.8, amp, 0.008, 0.0, self.amb.pan);
            return;
        };
        // Faster: brighter, shorter pieces. Squeaky packed snow creaks higher.
        let pitch = self.vary(t.pitch * (0.92 + 0.16 * r) * (1.0 + 0.06 * t.wet * (1.0 - t.slush)));
        let secs = self.rng.range(0.09, 0.16) * (1.2 - 0.3 * r);
        let pan = self.amb.pan + self.rng.range(-0.05, 0.05);
        // Footstep crunches are denser than the creaks: a little quieter.
        let gain = if creak || powder { 0.6 } else { 0.45 };
        self.play_slice(sl, v * gain, pitch, pan, 0.0, Some(secs), 0.02, (0.3, 0.4), t.lp);
        if t.slush > 0.4 && self.rng.chance(0.3 * t.slush) {
            self.squelch(v * 0.35 * t.slush, pan, 0.0);
        }
    }

    fn shake(&mut self, pan: f32) {
        let v = 0.38 * self.cfg.dog;
        let len = self.rng.range(0.55, 0.68);
        let rate = self.rng.range(8.5, 11.0);
        self.push_env(VoiceKind::Flutter { phase: 0.0, rate, svf: Svf::default(), body: Svf::default() }, v, len, 0.0, pan, Env::Swell(0.3));
        // Snow and droplets flicked off the coat.
        for _ in 0..self.rng.range_i(10, 17) {
            let f = self.rng.range(2500.0, 6500.0);
            let d = self.rng.range(0.05, len);
            let amp = v * self.rng.range(0.08, 0.25);
            let l = self.rng.range(0.003, 0.008);
            let p = pan + self.rng.range(-0.3, 0.3);
            self.grain(f, 0.8, amp, l, d, p);
        }
        // The ears flap last.
        for k in 0..2 {
            let f = self.rng.range(95.0, 130.0);
            self.thump(f, 0.9995, 0.7, v * 0.35, 0.045, len - 0.03 + k as f32 * 0.075, pan);
        }
    }

    fn whistle(&mut self, pan: f32) {
        let v = 0.2 * self.cfg.dog;
        let p = self.rng.range(0.95, 1.06);
        let t2 = self.rng.range(0.25, 0.29);
        let sr = self.sr;
        // (start, length, from Hz, to Hz, droop at the end, vibrato depth, vibrato Hz)
        let notes = [(0.0, 0.19, 1800.0, 2500.0, 0.03, 0.006, 5.5), (t2, 0.3, 1850.0, 2650.0, 0.06, 0.011, 6.2)];
        for (start, len, from, to, droop, depth, rate) in notes {
            // The "f" of "fwee": a puff of breath just before the tone.
            let f = svf_coef(3800.0, sr);
            self.push_env(VoiceKind::Grain { f, q: 0.9, svf: Svf::default() }, v * 0.3, 0.05, start, pan, Env::Asr(0.3, 0.6));
            let kind = VoiceKind::Whistle {
                phase: 0.0,
                f: from * p,
                to: to * p,
                k: one_pole(0.045, sr),
                droop,
                vib: 0.0,
                vib_inc: rate / sr,
                vib_depth: depth,
                breath: Svf::default(),
                air: Svf::default(),
                jit: 0.0,
                jit_to: 0.0,
            };
            self.push_env(kind, v, len, start + 0.015, pan, Env::Asr(0.1, 0.22));
        }
    }

    /// A clump landing: a real clump of the right size; with slush a
    /// squelch, with powder a soft puff (it is muffled by the tone).
    fn plop(&mut self, a: f32, pan: f32) {
        let v = (0.35 + 0.65 * a) * self.cfg.crunch;
        if !self.clumps.is_empty() {
            self.clump(a, v, pan, 0.0);
            let slush = self.tone().slush;
            if slush > 0.3 {
                self.squelch(v * 0.35 * slush, pan, 0.005);
            }
            return;
        }
        let f = (170.0 - 70.0 * a) * self.rng.range(0.9, 1.1);
        self.thump(f, 0.9997, 0.6, v * 0.6, 0.09 + 0.08 * a, 0.0, pan);
        self.push(VoiceKind::Sweep { from: 1500.0, to: 250.0, arc: false, svf: Svf::default() }, v * 0.6, 0.07 + 0.06 * a, 0.0, pan);
        let tail = 0.08 + 0.3 * a;
        for _ in 0..(5.0 + 18.0 * a) as usize {
            let x = self.rng.f32();
            let d = 0.012 + x * x * tail;
            let f = self.rng.range(1200.0, 4500.0);
            let amp = self.rng.range(0.12, 0.35) * v * (1.0 - 0.7 * x * x);
            let len = self.rng.range(0.003, 0.01);
            let q = self.rng.range(0.6, 1.0);
            let p = pan + self.rng.range(-0.15, 0.15);
            self.grain(f, q, amp, len, d, p);
        }
    }

    /// A slab sliding off: deep rumble under a rushing whoosh that swells
    /// and fades, with chunks and crunches along the way.
    fn avalanche(&mut self, a: f32, pan: f32) {
        let v = (0.4 + 0.6 * a) * self.cfg.crunch;
        if let Some(c) = self.whump {
            // A real slab letting go: it crumbles, slides and lands with a
            // "whump"; bigger slabs a little deeper. A low rumble under it
            // gives it weight.
            let pitch = self.vary(1.04 - 0.08 * a).max(0.9);
            self.push_clip_lp(c, v * 0.9, pitch, pan, 0.0, 0, None, (0.0, 0.25), 0.0);
            let len = 1.5 / pitch;
            self.push_env(VoiceKind::Rumble { brown: 0.0, lp1: Svf::default(), lp2: Svf::default(), wob: 0.6, wob_to: 0.8 }, v * 0.08, len, 0.05, pan, Env::Swell(0.6));
            return;
        }
        let len = 1.35 + 0.4 * a;
        let sweep = |from, to| VoiceKind::Sweep { from, to, arc: true, svf: Svf::default() };
        self.push_env(VoiceKind::Rumble { brown: 0.0, lp1: Svf::default(), lp2: Svf::default(), wob: 0.6, wob_to: 0.8 }, v * 0.12, len, 0.0, pan, Env::Swell(0.22));
        // The roar has to carry on small laptop speakers too, so most of it sits above the rumble.
        self.push_env(sweep(220.0, 520.0), v * 1.6, len * 0.95, 0.02, pan, Env::Swell(0.28));
        self.push_env(sweep(500.0, 1800.0), v * 0.6, len * 0.9, 0.05, pan, Env::Swell(0.35));
        self.push_env(sweep(2500.0, 4500.0), v * 0.12, len * 0.8, 0.1, pan, Env::Swell(0.4));
        // The "whumpf" as the slab lets go.
        let f = self.rng.range(65.0, 85.0);
        self.thump(f, 0.99985, 0.8, v * 0.35, 0.25, 0.0, pan);
        self.crunch_grains(0.25 + 0.3 * a, pan, v * 0.6);
        for _ in 0..self.rng.range_i(3, 7) {
            let d = self.rng.range(0.08, len * 0.75);
            let f = self.rng.range(60.0, 110.0);
            let p = pan + self.rng.range(-0.2, 0.2);
            let amp = v * self.rng.range(0.15, 0.35);
            self.thump(f, 0.99985, 0.6, amp, 0.15, d, p);
        }
        for _ in 0..(25.0 + 30.0 * a) as usize {
            // Denser around the peak of the slide.
            let x = (self.rng.f32() + self.rng.f32()) * 0.5;
            let d = 0.05 + x * len * 0.85;
            let f = self.rng.range(1500.0, 5000.0);
            let amp = v * self.rng.range(0.05, 0.16);
            let l = self.rng.range(0.004, 0.015);
            let p = pan + self.rng.range(-0.3, 0.3);
            self.grain(f, 0.8, amp, l, d, p);
        }
    }

    /// A yip: a bark sped up and cut short (now and then a "yip-yip").
    fn yip(&mut self, pan: f32) {
        let vol = 0.55 * self.cfg.dog * self.rng.range(0.85, 1.0);
        let n = if self.rng.chance(0.3) { 2 } else { 1 };
        for i in 0..n {
            let delay = i as f32 * self.rng.range(0.13, 0.17);
            if self.barks.is_empty() {
                let f0 = self.rng.range(780.0, 920.0);
                let drop = (0.7f32).powf(1.0 / self.secs(0.09).max(1) as f32);
                self.push(VoiceKind::Woof { freq: f0, drop, phase: 0.0, svf: Svf::default(), svf2: Svf::default() }, vol * 0.8, 0.09, delay, pan);
            } else {
                let k = self.pick_bark();
                let c = self.barks[k];
                let pitch = self.rng.range(1.45, 1.7) * if i == 1 { 1.05 } else { 1.0 };
                let len = (self.rng.range(0.16, 0.2) * self.clips[c].rate) as usize;
                self.push_clip(c, vol * if i == 1 { 0.8 } else { 1.0 }, pitch, pan, delay, 0, Some(len), 0.45);
            }
        }
    }

    /// Jaws snapping shut: two quick tooth clicks over a soft knock.
    fn chomp(&mut self, pan: f32) {
        let v = 0.5 * self.cfg.dog * self.rng.range(0.85, 1.0);
        let f = self.rng.range(2600.0, 3400.0);
        self.grain(f, 0.45, v, 0.007, 0.0, pan);
        let f2 = f * self.rng.range(0.85, 0.95);
        self.grain(f2, 0.5, v * 0.7, 0.006, 0.011, pan);
        let thump = self.rng.range(190.0, 240.0);
        self.thump(thump, 0.9993, 0.3, v * 0.45, 0.05, 0.0, pan);
        // A little lip smack after.
        self.push_env(VoiceKind::Sweep { from: 1500.0, to: 500.0, arc: false, svf: Svf::default() }, v * 0.25, 0.04, 0.03, pan, Env::Asr(0.2, 0.6));
    }

    /// A sneeze: a short sharp breath in, then a bright burst of air.
    fn sneeze(&mut self, pan: f32) {
        let v = 0.42 * self.cfg.dog;
        let p = self.rng.range(0.9, 1.12);
        self.push_env(VoiceKind::Sweep { from: 700.0 * p, to: 2000.0 * p, arc: false, svf: Svf::default() }, v * 0.35, 0.2, 0.0, pan, Env::Swell(0.85));
        let at = 0.22 + self.rng.range(0.0, 0.03);
        self.push_env(VoiceKind::Sweep { from: 3200.0 * p, to: 800.0 * p, arc: false, svf: Svf::default() }, v * 1.1, 0.14, at, pan, Env::Asr(0.04, 0.7));
        self.thump(170.0 * p, 0.9994, 0.6, v * 0.35, 0.06, at, pan);
        for _ in 0..self.rng.range_i(4, 8) {
            let f = self.rng.range(2500.0, 6000.0);
            let d = at + self.rng.range(0.0, 0.1);
            let amp = v * self.rng.range(0.1, 0.25);
            let len = self.rng.range(0.003, 0.008);
            self.grain(f, 0.8, amp, len, d, pan);
        }
    }

    /// Quick sniffs: short puffs of breath through the nose.
    fn snuffle(&mut self, pan: f32) {
        let v = 0.32 * self.cfg.dog;
        let n = self.rng.range_i(3, 5);
        let gap = self.rng.range(0.075, 0.095);
        for i in 0..n {
            let f = self.rng.range(1500.0, 2300.0);
            let d = i as f32 * gap + self.rng.range(0.0, 0.01);
            let amp = v * self.rng.range(0.75, 1.0);
            self.push_env(VoiceKind::Sweep { from: f * 1.25, to: f * 0.8, arc: false, svf: Svf::default() }, amp, 0.05, d, pan, Env::Asr(0.25, 0.55));
        }
    }

    /// A water drop: tiny click, then a quick upward "plink".
    fn drip(&mut self, pan: f32) {
        let v = 0.38 * self.cfg.tools;
        let sr = self.sr;
        let f0 = self.rng.range(950.0, 1600.0);
        let len = self.rng.range(0.08, 0.12);
        let click = self.rng.range(5000.0, 7000.0);
        self.grain(click, 0.6, v * 0.25, 0.0025, 0.0, pan);
        let k = one_pole(self.rng.range(0.006, 0.01), sr);
        let to = f0 * self.rng.range(1.6, 2.1);
        self.push(VoiceKind::Plink { phase: 0.0, f: f0 * 0.6, to, k }, v, len, 0.001, pan);
        if self.rng.chance(0.35) {
            let f1 = f0 * self.rng.range(1.4, 1.8);
            let d = self.rng.range(0.012, 0.03);
            self.push(VoiceKind::Plink { phase: 0.0, f: f1 * 0.6, to: f1 * 1.7, k }, v * 0.4, len * 0.7, d, pan);
        }
    }

    /// Render interleaved samples. Supports mono and stereo (extra
    /// channels are filled with the left/right mix).
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        let channels = channels.max(1);
        let frames = out.len() / channels;
        self.clean_cfg();
        let target_gain = if self.cfg.enabled { self.cfg.master } else { 0.0 };
        if target_gain <= 0.0 && self.master_gain < 1e-4 {
            out.iter_mut().for_each(|s| *s = 0.0);
            self.voices.clear();
            self.spray.stop();
            self.sizzle.stop();
            self.dig.stop();
            self.shovel.stop();
            self.master_gain = 0.0;
            self.lim = 0.0;
            self.clock += frames as u64;
            return;
        }
        let sr = self.sr;
        let k_smooth = one_pole(0.25, sr);
        let fade_len = self.secs(0.012).max(1) as f32;
        let (k_lim_up, k_lim_down) = (one_pole(0.0005, sr), one_pole(0.15, sr));
        let (k_spray_up, k_spray_down, k_open) = (one_pole(0.008, sr), one_pole(0.06, sr), one_pole(0.03, sr));
        let k_top = 1.0 - (-TAU * 7000.0 / sr).exp();
        let (k_sizzle_up, k_sizzle_down) = (one_pole(0.015, sr), one_pole(0.07, sr));
        for fi in 0..frames {
            self.master_gain += (target_gain - self.master_gain) * (1.0 / (0.05 * sr));
            // Smooth ambience parameters.
            self.smooth.wind = flush(self.smooth.wind + (self.amb.wind - self.smooth.wind) * k_smooth);
            self.smooth.gust = flush(self.smooth.gust + (self.amb.gust - self.smooth.gust) * k_smooth);
            self.smooth.rolling = flush(self.smooth.rolling + (self.amb.rolling - self.smooth.rolling) * k_smooth * 4.0);
            self.smooth.engine = flush(self.smooth.engine + (self.amb.engine - self.smooth.engine) * k_smooth);
            self.lfo += 0.07 / sr;
            wrap(&mut self.lfo);

            let mut l = 0.0f32;
            let mut r = 0.0f32;

            // Wind: brown noise through a wandering band-pass, plus a faint whistle.
            if self.cfg.wind > 0.0 {
                let wl = self.rng.f32() * 2.0 - 1.0;
                let wr = self.rng.f32() * 2.0 - 1.0;
                self.brown_l = (self.brown_l + wl * 0.02) * 0.998;
                self.brown_r = (self.brown_r + wr * 0.02) * 0.998;
                let w = self.smooth.wind;
                let g = self.smooth.gust;
                let wobble = (self.lfo * TAU).sin() * 0.5 + 0.5;
                let fc = 220.0 + 520.0 * w + 600.0 * g + 160.0 * wobble;
                let f = svf_coef(fc, sr);
                let (_, bl, _) = self.wind_l.process(self.brown_l * 6.0 + wl * 0.05, f, 0.9);
                let (_, br, _) = self.wind_r.process(self.brown_r * 6.0 + wr * 0.05, svf_coef(fc * 1.07, sr), 0.9);
                let amp = self.cfg.wind * (0.05 + 0.45 * w + 0.4 * g);
                l += bl * amp;
                r += br * amp;
                if w > 0.4 {
                    let (_, wb, _) = self.whistle.process(wl * 0.4, svf_coef(1300.0 + 900.0 * g, sr), 0.05);
                    let wa = (w - 0.4) * 0.05 * self.cfg.wind;
                    l += wb * wa;
                    r += wb * wa * 0.8;
                }
            }

            // Rolling snowball: a low rumble under grains of the snow it
            // rolls over (recorded, a few overlapping at a time).
            if self.smooth.rolling > 0.01 && self.cfg.rolling > 0.0 {
                let n = self.rng.f32() * 2.0 - 1.0;
                let (lo, _, _) = self.roll.process(n, svf_coef(180.0 + 260.0 * self.smooth.rolling, sr), 0.7);
                let real = !(self.creak.is_empty() && self.powder.is_empty() && self.steps.is_empty());
                let a = self.smooth.rolling.min(1.0) * if real { 0.2 } else { 0.5 } * self.cfg.rolling;
                l += lo * a;
                r += lo * a;
                let rate = if real { 6.0 + 9.0 * self.smooth.rolling } else { 60.0 };
                self.crunch_acc += self.smooth.rolling * rate / sr;
            }

            // Engine: harmonic buzz with a putt-putt modulation.
            if self.smooth.engine > 0.005 && self.cfg.engine > 0.0 {
                let e = self.smooth.engine;
                let f0 = 34.0 + 26.0 * e.min(1.2);
                self.eng_phase += f0 / sr;
                wrap(&mut self.eng_phase);
                self.eng_mod += f0 * 0.5 / sr;
                wrap(&mut self.eng_mod);
                let mut s = 0.0;
                for h in 1..=6 {
                    s += (self.eng_phase * TAU * h as f32).sin() / h as f32;
                }
                let putt = 0.55 + 0.45 * (self.eng_mod * TAU).sin().max(0.0);
                let (lo, _, _) = self.eng_svf.process(s * putt + (self.rng.f32() - 0.5) * 0.25, svf_coef(420.0, sr), 0.8);
                let a = 0.22 * e.min(1.0) * self.cfg.engine;
                l += lo * a;
                r += lo * a;
            }

            // Freeze spray: bright fluttering noise; the nozzle "opens" as it starts.
            let e = self.spray.step(self.clock, k_spray_up, k_spray_down);
            if e > 1e-4 {
                let g = &mut self.spray_gen;
                if self.spray.active(self.clock) {
                    g.open += (1.0 - g.open) * k_open;
                } else if e < 0.01 {
                    g.open = 0.0;
                }
                if self.rng.f32() < 0.012 {
                    g.flut_to = self.rng.f32();
                }
                g.flut += (g.flut_to - g.flut) * 0.03;
                g.wob += 7.0 / sr;
                wrap(&mut g.wob);
                let am = 1.0 - 0.35 * g.flut - 0.08 * (g.wob * TAU).sin();
                let fc = 1500.0 + 3800.0 * g.open;
                let (_, _, hl) = g.hl.process(self.rng.f32() * 2.0 - 1.0, svf_coef(fc, sr), 0.7);
                let (_, _, hr) = g.hr.process(self.rng.f32() * 2.0 - 1.0, svf_coef(fc * 1.06, sr), 0.7);
                // Take the fizz off the very top.
                for (y, x) in [(&mut g.ll, hl), (&mut g.lr, hr)] {
                    y[0] = flush(y[0] + (x - y[0]) * k_top);
                    y[1] = flush(y[1] + (y[0] - y[1]) * k_top);
                }
                let (hl, hr) = (g.ll[1] * 1.3, g.lr[1] * 1.3);
                let a = e * am * (0.35 + 0.65 * g.open) * 0.3 * self.cfg.tools;
                let (pl, pr) = pan_gains(self.spray.pan);
                l += hl * a * pl;
                r += hr * a * pr;
            }

            // Sizzle: crackles over a flickering band of hiss.
            let e = self.sizzle.step(self.clock, k_sizzle_up, k_sizzle_down);
            if e > 1e-4 {
                let g = &mut self.sizzle_gen;
                if self.rng.f32() < 0.004 {
                    g.flick_to = self.rng.range(0.25, 1.0);
                }
                g.flick += (g.flick_to - g.flick) * 0.004;
                let (_, bl, _) = g.band_l.process(self.rng.f32() * 2.0 - 1.0, svf_coef(5200.0, sr), 0.9);
                let (_, br, _) = g.band_r.process(self.rng.f32() * 2.0 - 1.0, svf_coef(5600.0, sr), 0.9);
                let rate = 70.0 + 230.0 * self.sizzle.level;
                let mut imp = 0.0;
                if self.rng.f32() < rate / sr {
                    let big = self.rng.chance(0.07);
                    g.cf = svf_coef(if big { self.rng.range(900.0, 1800.0) } else { self.rng.range(2500.0, 7500.0) }, sr);
                    g.cq = if big { 0.18 } else { 0.3 };
                    imp = self.rng.range(0.4, 1.0) * if big { 2.0 } else { 1.0 } * self.rng.sign();
                    g.cpan = self.rng.range(-0.35, 0.35);
                }
                let (_, cb, _) = g.click.process(imp, g.cf, g.cq);
                let a = e * 0.4 * self.cfg.tools;
                let (pl, pr) = pan_gains(self.sizzle.pan);
                let (cl, cr) = pan_gains((self.sizzle.pan + g.cpan).clamp(-1.0, 1.0));
                l += (bl * g.flick * 0.3 * pl + cb * 0.9 * cl) * a;
                r += (br * g.flick * 0.3 * pr + cb * 0.9 * cr) * a;
            }

            // One-shot voices.
            let mut i = 0;
            while i < self.voices.len() {
                let v = &mut self.voices[i];
                if v.delay > 0 {
                    v.delay -= 1;
                    i += 1;
                    continue;
                }
                let elapsed = v.total - v.left;
                let t = elapsed as f32 / v.total as f32;
                let attack = if elapsed < v.attack { elapsed as f32 / v.attack as f32 } else { 1.0 };
                let s = match &mut v.kind {
                    VoiceKind::Grain { f, q, svf } => {
                        let n = self.rng.f32() * 2.0 - 1.0;
                        svf.process(n, *f, *q).1
                    }
                    VoiceKind::Thump { freq, drop, phase, noise, svf } => {
                        *phase += *freq / sr;
                        wrap(phase);
                        *freq *= *drop;
                        let n = (self.rng.f32() * 2.0 - 1.0) * *noise;
                        let (lo, _, _) = svf.process(n, svf_coef(500.0, sr), 1.0);
                        (*phase * TAU).sin() + lo
                    }
                    VoiceKind::Bell { freqs, amps, phases } => {
                        let mut s = 0.0;
                        for k in 0..4 {
                            phases[k] += freqs[k] / sr;
                            wrap(&mut phases[k]);
                            // Higher partials decay faster.
                            let pk = (v.left as f32 / v.total as f32).powf(k as f32 * 0.8);
                            s += (phases[k] * TAU).sin() * amps[k] * pk;
                        }
                        s
                    }
                    VoiceKind::Horn { freq, phase } => {
                        *phase += *freq / sr;
                        wrap(phase);
                        let p = *phase * TAU;
                        p.sin() + 0.45 * (2.0 * p).sin() + 0.25 * (3.0 * p).sin()
                    }
                    VoiceKind::Beep { freq, phase } => {
                        *phase += *freq / sr;
                        wrap(phase);
                        (*phase * TAU).sin()
                    }
                    VoiceKind::Sweep { from, to, arc, svf } => {
                        let x = if *arc { (t * PI).sin() } else { t };
                        let fc = *from + (*to - *from) * x;
                        let n = self.rng.f32() * 2.0 - 1.0;
                        svf.process(n, svf_coef(fc, sr), 0.6).1
                    }
                    VoiceKind::Woof { freq, drop, phase, svf, svf2 } => {
                        *phase += *freq / sr;
                        wrap(phase);
                        *freq *= *drop;
                        let saw = 2.0 * *phase - 1.0;
                        let breath = (self.rng.f32() * 2.0 - 1.0) * 0.35;
                        let (_, b1, _) = svf.process(saw + breath, svf_coef(780.0, sr), 0.45);
                        let (_, b2, _) = svf2.process(saw * 0.6 + breath, svf_coef(1900.0, sr), 0.6);
                        b1 * 1.3 + b2 * 0.5
                    }
                    VoiceKind::Sample { clip, pos, step, end, lp, z } => {
                        let s = if *pos < *end { hermite(&self.clips[*clip].data, *pos) } else { 0.0 };
                        *pos += *step;
                        if *lp < 1.0 {
                            z[0] = flush(z[0] + (s - z[0]) * *lp);
                            z[1] = flush(z[1] + (z[0] - z[1]) * *lp);
                            z[1]
                        } else {
                            s
                        }
                    }
                    VoiceKind::Whistle { phase, f, to, k, droop, vib, vib_inc, vib_depth, breath, air, jit, jit_to } => {
                        *f += (*to - *f) * *k;
                        *vib += *vib_inc;
                        wrap(vib);
                        // Vibrato grows in; the pitch sags a little as the breath runs out.
                        let depth = *vib_depth * (t * 4.0).min(1.0);
                        let sag = 1.0 - *droop * smooth01((t - 0.65) / 0.35);
                        let fi = *f * sag * (1.0 + depth * (*vib * TAU).sin());
                        *phase += fi / sr;
                        wrap(phase);
                        if self.rng.f32() < 0.002 {
                            *jit_to = self.rng.range(-1.0, 1.0);
                        }
                        *jit += (*jit_to - *jit) * 0.002;
                        let p = *phase * TAU;
                        let tone = p.sin() + 0.035 * (2.0 * p).sin();
                        let n = self.rng.f32() * 2.0 - 1.0;
                        let (_, b, _) = breath.process(n, svf_coef(fi, sr), 0.1);
                        let (_, _, h) = air.process(n, svf_coef(3500.0, sr), 0.9);
                        tone * (1.0 + 0.08 * *jit) + b * 0.12 + h * 0.035
                    }
                    VoiceKind::Scrape { from, to, q, svf, svf2, grit } => {
                        let fc = *from + (*to - *from) * t;
                        if self.rng.f32() < 0.06 {
                            *grit = self.rng.range(0.2, 1.0);
                        } else {
                            *grit *= 0.97;
                        }
                        let n = self.rng.f32() * 2.0 - 1.0;
                        let (_, b1, _) = svf.process(n, svf_coef(fc, sr), *q);
                        let (_, b2, _) = svf2.process(b1, svf_coef(fc * 1.3, sr), 0.9);
                        b2 * (0.3 + *grit)
                    }
                    VoiceKind::Flutter { phase, rate, svf, body } => {
                        *phase += *rate * (1.0 - 0.25 * t) / sr;
                        wrap(phase);
                        let m = (*phase * PI).sin();
                        let flap = m * m * m * m;
                        let n = self.rng.f32() * 2.0 - 1.0;
                        let (_, b, _) = svf.process(n, svf_coef(700.0 + 2200.0 * flap, sr), 0.75);
                        let (lo, _, _) = body.process(n, svf_coef(220.0, sr), 0.9);
                        b * (0.15 + flap) + lo * flap * 1.5
                    }
                    VoiceKind::Rumble { brown, lp1, lp2, wob, wob_to } => {
                        let n = self.rng.f32() * 2.0 - 1.0;
                        *brown = flush((*brown + n * 0.04) * 0.996);
                        let (l1, _, _) = lp1.process(*brown * 4.0 + n * 0.1, svf_coef(200.0, sr), 0.8);
                        let (l2, _, _) = lp2.process(l1, svf_coef(120.0, sr), 0.9);
                        if self.rng.f32() < 0.0006 {
                            *wob_to = self.rng.range(0.35, 1.0);
                        }
                        *wob += (*wob_to - *wob) * 0.0012;
                        l2 * *wob + l1 * 0.3
                    }
                    VoiceKind::Plink { phase, f, to, k } => {
                        *f += (*to - *f) * *k;
                        *phase += *f / sr;
                        wrap(phase);
                        (*phase * TAU).sin()
                    }
                };
                let mut kill = false;
                let fade = if v.fade > 0 {
                    v.fade -= 1;
                    kill = v.fade == 0;
                    (v.fade as f32 + 1.0) / fade_len
                } else {
                    1.0
                };
                let a = v.amp * attack * v.env.at(t) * fade.min(1.0);
                let (pl, pr) = pan_gains(v.pan);
                l += s * a * pl;
                r += s * a * pr;
                v.amp *= v.decay;
                v.left -= 1;
                if v.left == 0 || kill {
                    self.voices.swap_remove(i);
                } else {
                    i += 1;
                }
            }
            if self.crunch_acc >= 1.0 {
                self.crunch_acc -= 1.0;
                self.cur = (TAG_AMBIENT, 0);
                self.roll_grain();
            }
            // Digging: a scrape about eight times a second while it lasts.
            if self.dig.active(self.clock) && self.clock >= self.dig_next {
                let gap = self.rng.range(0.105, 0.145);
                self.dig_next = self.clock + self.secs(gap) as u64;
                self.scrape();
            }
            // Shovelling: a stroke every half second or so, quicker the
            // harder it digs.
            if self.shovel.active(self.clock) && self.clock >= self.shovel_next {
                let first = self.shovel_strokes == 0;
                let gap = if first { self.rng.range(0.42, 0.5) } else { self.rng.range(0.45, 0.65) * (1.2 - 0.3 * self.shovel.level) };
                self.shovel_next = self.clock + self.secs(gap) as u64;
                self.shovel_stroke();
            }

            // Limit, soft clip and output.
            let g = self.master_gain;
            let (mut lo, mut ro) = (l * g, r * g);
            if !(lo.is_finite() && ro.is_finite()) {
                self.reset_dsp();
                lo = 0.0;
                ro = 0.0;
            }
            let peak = lo.abs().max(ro.abs());
            let k = if peak > self.lim { k_lim_up } else { k_lim_down };
            self.lim = flush(self.lim + (peak - self.lim) * k);
            let lg = if self.lim > LIMIT { LIMIT / self.lim } else { 1.0 };
            let lo = soft_clip(lo * lg);
            let ro = soft_clip(ro * lg);
            let base = fi * channels;
            if channels == 1 {
                out[base] = (lo + ro) * 0.5;
            } else {
                out[base] = lo;
                out[base + 1] = ro;
                for c in 2..channels {
                    out[base + c] = (lo + ro) * 0.5;
                }
            }
            self.clock += 1;
        }
        // Any trailing samples that do not make a whole frame.
        out[frames * channels..].iter_mut().for_each(|s| *s = 0.0);
    }

    /// Recover from a numerical blow-up: silence everything and start clean.
    fn reset_dsp(&mut self) {
        self.voices.clear();
        self.wind_l = Svf::default();
        self.wind_r = Svf::default();
        self.whistle = Svf::default();
        self.roll = Svf::default();
        self.eng_svf = Svf::default();
        self.brown_l = 0.0;
        self.brown_r = 0.0;
        self.spray_gen = SprayGen::default();
        self.sizzle_gen = SizzleGen::default();
        self.lim = 0.0;
    }
}

/// Equal-power pan gains for -1 (left) .. 1 (right).
#[inline]
fn pan_gains(pan: f32) -> (f32, f32) {
    (((1.0 - pan) * 0.5).sqrt(), ((1.0 + pan) * 0.5).sqrt())
}

#[inline]
fn soft_clip(x: f32) -> f32 {
    let y = if x.abs() < 0.6 { x } else { x.signum() * (0.6 + (1.0 - (-(x.abs() - 0.6) * 2.5).exp()) * 0.38) };
    y.clamp(-1.0, 1.0)
}

/// Thread-safe handle shared between the engine and the audio thread.
pub type SharedSynth = Arc<Mutex<Synth>>;

pub fn shared(sample_rate: u32, cfg: AudioConfig) -> SharedSynth {
    Arc::new(Mutex::new(Synth::new(sample_rate, cfg)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: u32 = 48_000;

    fn cfg_on() -> AudioConfig {
        AudioConfig { enabled: true, ..Default::default() }
    }

    /// A synth with no wind, its master gain already ramped up.
    fn quiet_synth() -> Synth {
        let mut s = Synth::new(SR, AudioConfig { wind: 0.0, ..cfg_on() });
        let mut warm = vec![0.0f32; 9600];
        s.render(&mut warm, 2);
        s
    }

    fn run(s: &mut Synth, secs: f32) -> Vec<f32> {
        let mut buf = vec![0.0f32; (secs * SR as f32) as usize * 2];
        s.render(&mut buf, 2);
        buf
    }

    fn peak(b: &[f32]) -> f32 {
        b.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    fn rms(b: &[f32]) -> f32 {
        (b.iter().map(|v| v * v).sum::<f32>() / b.len().max(1) as f32).sqrt()
    }

    fn all_sfx(a: f32) -> [Sfx; 27] {
        [
            Sfx::Crunch(a),
            Sfx::Thud(a),
            Sfx::SnowmanBuilt,
            Sfx::Accessory,
            Sfx::Splat(a),
            Sfx::Honk,
            Sfx::Beep,
            Sfx::Jingle,
            Sfx::Whoosh(a),
            Sfx::Bark,
            Sfx::Whine,
            Sfx::Paw(a),
            Sfx::Dig,
            Sfx::Shake,
            Sfx::Whistle,
            Sfx::Plop(a),
            Sfx::Sizzle(a),
            Sfx::Hiss(a),
            Sfx::Drip,
            Sfx::Avalanche(a),
            Sfx::Yip,
            Sfx::Chomp,
            Sfx::Sneeze,
            Sfx::Snuffle,
            Sfx::Shovel(a),
            Sfx::Swish(a),
            Sfx::Pack(a),
        ]
    }

    #[test]
    fn silent_when_disabled() {
        let mut s = Synth::new(SR, AudioConfig::default());
        for sfx in all_sfx(1.0) {
            s.trigger(sfx, 0.0);
        }
        s.set_ambience(Ambience { wind: 1.0, gust: 1.0, rolling: 1.0, engine: 1.0, ..Default::default() });
        let mut buf = vec![1.0f32; 4800];
        s.render(&mut buf, 2);
        assert!(buf.iter().all(|v| *v == 0.0));
        assert_eq!(s.active_voices(), 0);
    }

    #[test]
    fn wav_parser_reads_pcm16_stereo() {
        let mut w = Vec::new();
        let data: [i16; 4] = [16384, 16384, -16384, -16384];
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36u32 + 8).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&22050u32.to_le_bytes());
        w.extend_from_slice(&(22050u32 * 4).to_le_bytes());
        w.extend_from_slice(&4u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&8u32.to_le_bytes());
        for s in data {
            w.extend_from_slice(&s.to_le_bytes());
        }
        let c = parse_wav(&w).expect("valid wav");
        assert_eq!(c.rate, 22050.0);
        assert_eq!(c.data.len(), 2);
        assert!((c.data[0] - 0.5).abs() < 1e-3 && (c.data[1] + 0.5).abs() < 1e-3);
        assert!(parse_wav(b"not a wav file at all").is_none());
        // A chunk length that runs past the end must not panic.
        let mut bad = w.clone();
        bad[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        let _ = parse_wav(&bad);
    }

    #[test]
    fn embedded_recordings_decode_and_play() {
        use crate::sounds as snd;
        let mut s = quiet_synth();
        let singles = [snd::WHINE, snd::POWDER_STEP, snd::DIG, snd::WHUMP, snd::SWISH, snd::ROLL].iter().filter(|w| w.is_some()).count();
        let banks = snd::BARKS.len() + snd::STEPS.len() + snd::SHOVEL.len() + snd::PACK.len() + snd::CLUMPS.len();
        assert_eq!(s.recordings(), singles + banks, "every recording decodes");
        assert_eq!(s.barks.len(), 3, "all three barks decode");
        assert!(s.whine.is_some() && s.whump.is_some() && s.swish.is_some());
        // Enough distinct pieces of each kind of snow to vary.
        assert!(s.steps.slices.len() >= 5, "footstep crunches: {}", s.steps.slices.len());
        assert_eq!(s.steps.clips, 4);
        assert!(!s.powder.is_empty());
        assert_eq!(s.shovel_bank.slices.len(), 3);
        assert!((3..=6).contains(&s.scrapes.slices.len()), "dig scrapes: {}", s.scrapes.slices.len());
        assert!(s.pack.slices.len() >= 10, "packing windows: {}", s.pack.slices.len());
        assert_eq!(s.clumps.slices.len(), 3);
        assert!(s.creak.slices.len() >= 10, "rolling creak windows: {}", s.creak.slices.len());
        for b in [&s.steps, &s.powder, &s.shovel_bank, &s.scrapes, &s.pack, &s.clumps, &s.creak] {
            for sl in &b.slices {
                assert!(sl.start < s.clips[sl.clip].data.len() && (0.4..=2.5).contains(&sl.gain), "{sl:?}");
            }
        }
        // Leading silence was trimmed: every bark starts loud within 30 ms.
        for &b in &s.barks {
            let c = &s.clips[b];
            let first = c.data.iter().take((0.03 * c.rate) as usize).fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(first > 0.05, "bark {b} starts quietly");
        }
        s.trigger(Sfx::Bark, 0.0);
        let p = peak(&run(&mut s, 1.0));
        assert!(p > 0.05 && p <= 1.0, "bark peak {p}");
    }

    #[test]
    fn every_effect_is_audible_bounded_and_ends() {
        for amount in [1.0, 0.15] {
            for sfx in all_sfx(amount) {
                let mut s = quiet_synth();
                s.trigger(sfx, 0.3);
                let buf = run(&mut s, 2.5);
                let p = peak(&buf);
                let min = if amount > 0.5 { 0.01 } else { 0.003 };
                assert!(p > min, "{sfx:?} is too quiet: {p}");
                assert!(p <= 1.0, "{sfx:?} clips: {p}");
                assert!(buf.iter().all(|v| v.is_finite() && !v.is_subnormal()), "{sfx:?} produced bad samples");
                // Everything is over well within 2.5 s.
                let tail = &buf[buf.len() - 4800..];
                assert!(peak(tail) < 1e-3, "{sfx:?} still sounding: {}", peak(tail));
                assert_eq!(s.active_voices(), 0, "{sfx:?} left voices behind");
            }
        }
    }

    #[test]
    fn everything_at_once_stays_bounded() {
        let mut s = Synth::new(SR, AudioConfig { master: 1.0, wind: 1.0, crunch: 1.0, rolling: 1.0, snowman: 1.0, engine: 1.0, dog: 1.0, tools: 1.0, ..cfg_on() });
        s.set_ambience(Ambience { wind: 1.0, gust: 1.0, rolling: 1.0, engine: 1.5, wet: 1.0, slush: 1.0, shovel: 1.0, load: 1.0, packed: 3.0, ..Default::default() });
        let mut out = Vec::new();
        for round in 0..40 {
            for sfx in all_sfx(1.0) {
                s.trigger(sfx, if round % 2 == 0 { -1.0 } else { 1.0 });
            }
            out.extend(run(&mut s, 0.025));
            assert!(s.active_voices() <= MAX_VOICES);
        }
        out.extend(run(&mut s, 2.0));
        assert!(out.iter().all(|v| v.is_finite() && v.abs() <= 1.0), "peak {}", peak(&out));
        assert!(peak(&out) > 0.3, "the mix should be loud: {}", peak(&out));
    }

    #[test]
    fn garbage_input_is_harmless() {
        let mut s = quiet_synth();
        s.cfg.dog = f32::NAN;
        s.cfg.crunch = f32::INFINITY;
        s.set_ambience(Ambience {
            wind: f32::NAN,
            gust: -3.0,
            rolling: f32::INFINITY,
            engine: f32::NAN,
            powder: f32::NAN,
            wet: -1.0,
            slush: f32::INFINITY,
            shovel: f32::NAN,
            load: f32::INFINITY,
            packed: f32::NAN,
            pan: f32::NAN,
        });
        for sfx in [Sfx::Plop(f32::NAN), Sfx::Avalanche(f32::INFINITY), Sfx::Paw(-5.0), Sfx::Hiss(f32::NAN), Sfx::Bark] {
            s.trigger(sfx, f32::NAN);
        }
        let buf = run(&mut s, 1.0);
        assert!(buf.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        // Odd buffer sizes and channel counts.
        let mut odd = vec![0.5f32; 1001];
        s.render(&mut odd, 2);
        assert_eq!(odd[1000], 0.0);
        let mut six = vec![0.0f32; 600];
        s.render(&mut six, 6);
        assert!(six.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn paw_steps_are_rate_limited_and_capped() {
        let mut s = quiet_synth();
        let tag = Sfx::Paw(1.0).tag();
        s.trigger(Sfx::Paw(1.0), 0.0);
        s.trigger(Sfx::Paw(1.0), 0.0);
        assert_eq!(s.instances(tag).0, 1, "a second step within 60 ms is dropped");
        run(&mut s, 0.03);
        s.trigger(Sfx::Paw(1.0), 0.0);
        assert_eq!(s.instances(tag).0, 1, "still within 60 ms");
        run(&mut s, 0.035);
        s.trigger(Sfx::Paw(1.0), 0.0);
        assert_eq!(s.instances(tag).0, 2, "allowed after 60 ms");
        // A frantic stream of steps never stacks more than three.
        for _ in 0..30 {
            s.trigger(Sfx::Paw(1.0), 0.0);
            run(&mut s, 0.016);
            assert!(s.instances(tag).0 <= 3);
        }
    }

    #[test]
    fn caps_hold_for_every_effect() {
        let mut s = quiet_synth();
        for _ in 0..60 {
            for sfx in all_sfx(1.0) {
                s.trigger(sfx, 0.0);
            }
            run(&mut s, 0.01);
            for sfx in all_sfx(1.0) {
                let n = s.instances(sfx.tag()).0;
                assert!(n <= sfx.rule().cap, "{sfx:?}: {n} at once");
            }
        }
    }

    #[test]
    fn barks_vary_and_never_repeat() {
        let mut s = quiet_synth();
        let mut played = Vec::new();
        let mut doubles = 0;
        for _ in 0..60 {
            let before = s.next_inst;
            s.trigger(Sfx::Bark, 0.0);
            assert_eq!(s.next_inst, before + 1);
            let mut barks: Vec<(u32, usize)> = s
                .voices
                .iter()
                .filter(|v| v.inst == s.next_inst)
                .filter_map(|v| match v.kind {
                    VoiceKind::Sample { clip, .. } => Some((v.delay, clip)),
                    _ => None,
                })
                .collect();
            barks.sort();
            doubles += (barks.len() == 2) as usize;
            assert!((1..=2).contains(&barks.len()));
            played.extend(barks.iter().map(|b| b.1));
            run(&mut s, 0.8);
        }
        assert!(played.windows(2).all(|w| w[0] != w[1]), "same bark twice in a row: {played:?}");
        for &k in &s.barks {
            assert!(played.contains(&k), "bark {k} never used");
        }
        assert!((5..40).contains(&doubles), "double barks: {doubles} of 60");
    }

    #[test]
    fn loops_sustain_while_triggered_and_then_stop() {
        for sfx in [Sfx::Hiss(0.7), Sfx::Sizzle(0.7), Sfx::Dig] {
            let mut s = quiet_synth();
            let mut out = Vec::new();
            // 1.5 s of triggers once per 60 fps frame.
            for _ in 0..90 {
                s.trigger(sfx, 0.0);
                out.extend(run(&mut s, 1.0 / 60.0));
                assert!(s.instances(Sfx::Dig.tag()).0 <= 3);
            }
            // Steady: every 100 ms window after the start is clearly audible.
            for w in out[9600..].chunks(9600) {
                assert!(rms(w) > 0.004, "{sfx:?} drops out: {}", rms(w));
            }
            let after = run(&mut s, 1.0);
            assert!(peak(&after[after.len() * 6 / 10..]) < 1e-3, "{sfx:?} keeps going");
        }
    }

    #[test]
    fn digging_scrapes_about_eight_times_a_second() {
        let mut s = quiet_synth();
        let first = s.next_inst;
        for _ in 0..120 {
            s.trigger(Sfx::Dig, 0.0);
            run(&mut s, 1.0 / 60.0);
        }
        let scrapes = s.next_inst - first;
        assert!((13..=19).contains(&scrapes), "{scrapes} scrapes in 2 s");
    }

    /// The strongest frequency (20 Hz steps) between `lo` and `hi` in `w`.
    fn dominant(w: &[f32], lo: f32, hi: f32) -> f32 {
        let mut best = (0.0, lo);
        let mut f = lo;
        while f <= hi {
            let k = 2.0 * (TAU * f / SR as f32).cos();
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for x in w {
                let s0 = x + k * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let p = s1 * s1 + s2 * s2 - k * s1 * s2;
            if p > best.0 {
                best = (p, f);
            }
            f += 20.0;
        }
        best.1
    }

    #[test]
    fn whistle_glides_up_through_the_right_range() {
        let mut s = quiet_synth();
        s.trigger(Sfx::Whistle, 0.0);
        let buf = run(&mut s, 0.7);
        let left: Vec<f32> = buf.iter().step_by(2).copied().collect();
        let at = |a: f32, b: f32| &left[(a * SR as f32) as usize..(b * SR as f32) as usize];
        let early = dominant(at(0.02, 0.045), 1000.0, 3500.0);
        let late = dominant(at(0.13, 0.17), 1000.0, 3500.0);
        assert!((1600.0..2250.0).contains(&early), "starts at {early} Hz");
        assert!((2250.0..2800.0).contains(&late), "reaches {late} Hz");
        assert!(late > early + 250.0, "glides up: {early} -> {late}");
        // Two notes with a gap between them.
        let gap = rms(at(0.21, 0.245));
        let note2 = rms(at(0.35, 0.45));
        assert!(note2 > gap * 4.0, "no gap between the notes: {gap} vs {note2}");
        let late2 = dominant(at(0.4, 0.45), 1000.0, 3500.0);
        assert!((2300.0..2900.0).contains(&late2), "second note at {late2} Hz");
    }

    #[test]
    fn stolen_voices_fade_out_quickly() {
        let mut s = quiet_synth();
        let sfx = Sfx::Avalanche(1.0);
        let mut ids = Vec::new();
        for _ in 0..2 {
            s.trigger(sfx, 0.0);
            ids.push(s.next_inst);
            run(&mut s, 0.41);
        }
        assert_eq!(s.instances(sfx.tag()).0, 2);
        s.trigger(sfx, 0.0);
        // The oldest slide fades rather than stopping dead, and its pending voices are dropped.
        assert!(s.voices.iter().any(|v| v.inst == ids[0]));
        assert!(s.voices.iter().filter(|v| v.inst == ids[0]).all(|v| v.fade > 0 && v.delay == 0));
        assert_eq!(s.instances(sfx.tag()).0, 2);
        run(&mut s, 0.013);
        assert!(!s.voices.iter().any(|v| v.inst == ids[0]), "stolen voice still there");
    }

    #[test]
    fn ambience_wind_and_engine() {
        let mut s = Synth::new(SR, cfg_on());
        s.set_ambience(Ambience { wind: 0.8, gust: 0.5, rolling: 0.0, engine: 1.0, ..Default::default() });
        let buf = run(&mut s, 1.0);
        assert!(rms(&buf) > 0.003, "ambience too quiet: {}", rms(&buf));
        assert!(buf.iter().all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn quiet_after_ambience_stops_without_denormals() {
        let mut s = Synth::new(SR, cfg_on());
        s.set_ambience(Ambience { wind: 1.0, gust: 1.0, rolling: 1.0, engine: 1.0, ..Default::default() });
        run(&mut s, 0.5);
        s.set_ambience(Ambience::default());
        s.trigger(Sfx::Avalanche(1.0), 0.0);
        s.trigger(Sfx::Hiss(1.0), 0.0);
        let buf = run(&mut s, 20.0);
        assert!(buf.iter().all(|v| !v.is_subnormal()));
        for x in [s.smooth.wind, s.smooth.gust, s.smooth.rolling, s.smooth.engine, s.spray.env, s.sizzle.env, s.lim, s.roll.low, s.roll.band, s.eng_svf.low, s.eng_svf.band] {
            assert!(!x.is_subnormal() && x.is_finite(), "state {x}");
        }
    }

    #[test]
    fn banks_never_play_the_same_slice_twice_in_a_row() {
        let s = quiet_synth();
        let mut rng = Rng::new(7);
        for mut b in [s.steps.clone(), s.powder.clone(), s.shovel_bank.clone(), s.scrapes.clone(), s.pack.clone(), s.clumps.clone(), s.creak.clone()] {
            let mut last: Option<Slice> = None;
            let mut seen: Vec<Slice> = Vec::new();
            for _ in 0..400 {
                let sl = b.pick(&mut rng).expect("bank has slices");
                if let (Some(l), true) = (last, b.slices.len() > 1) {
                    assert_ne!(sl, l, "the same slice twice in a row");
                    if b.clips > 1 {
                        assert_ne!(sl.clip, l.clip, "the same recording twice in a row");
                    }
                }
                if !seen.contains(&sl) {
                    seen.push(sl);
                }
                last = Some(sl);
            }
            // Every slice gets its turn.
            assert_eq!(seen.len(), b.slices.len(), "only {} of {} slices used", seen.len(), b.slices.len());
        }
        // Clumps by size: small ones for small amounts, big for big; still
        // never the same one twice in a row.
        let mut c = s.clumps.clone();
        let mut last = None;
        for i in 0..40 {
            let at = (i % 5) as f32 / 4.0;
            let sl = c.pick_at(at).unwrap();
            assert_ne!(Some(sl), last);
            last = Some(sl);
        }
        let mut c = s.clumps.clone();
        assert_eq!(c.pick_at(0.0).unwrap(), c.slices[0]);
        let mut c = s.clumps.clone();
        assert_eq!(c.pick_at(1.0).unwrap(), c.slices[2]);
    }

    /// The recordings started by the latest trigger.
    fn clips_of_last(s: &Synth) -> Vec<usize> {
        s.voices
            .iter()
            .filter(|v| v.inst == s.next_inst)
            .filter_map(|v| match v.kind {
                VoiceKind::Sample { clip, .. } => Some(clip),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn snow_effects_vary_and_never_repeat_back_to_back() {
        for sfx in [Sfx::Paw(0.7), Sfx::Crunch(0.6), Sfx::Plop(0.5), Sfx::Pack(0.6)] {
            let mut s = quiet_synth();
            let mut played = Vec::new();
            for i in 0..30 {
                // Plops of every size.
                let sfx = if let Sfx::Plop(_) = sfx { Sfx::Plop((i % 4) as f32 / 3.0) } else { sfx };
                let before = s.next_inst;
                s.trigger(sfx, 0.0);
                assert_eq!(s.next_inst, before + 1, "{sfx:?} was dropped");
                let clips = clips_of_last(&s);
                assert_eq!(clips.len(), 1, "{sfx:?} plays one recording: {clips:?}");
                played.push(clips[0]);
                run(&mut s, 0.45);
            }
            let mut distinct = played.clone();
            distinct.sort();
            distinct.dedup();
            assert!(played.windows(2).all(|w| w[0] != w[1]), "{sfx:?} repeated a recording: {played:?}");
            assert!(distinct.len() >= 2, "{sfx:?} never varies: {played:?}");
        }
        // The dog's digging uses real scrapes.
        let mut s = quiet_synth();
        let dig = s.scrapes.slices[0].clip;
        let mut scrapes = 0;
        for _ in 0..60 {
            s.trigger(Sfx::Dig, 0.0);
            run(&mut s, 1.0 / 60.0);
            scrapes += clips_of_last(&s).iter().filter(|&&c| c == dig).count().min(1);
        }
        assert!(scrapes >= 5, "the dog's scrapes are recordings: {scrapes}");
    }

    #[test]
    fn snow_pitch_varies_by_up_to_ten_percent() {
        let base = 22_050.0 / SR as f32;
        for (sfx, centre) in [(Sfx::Crunch(0.5), 1.0), (Sfx::Paw(0.5), 1.28)] {
            let mut s = quiet_synth();
            let mut pitches = Vec::new();
            for _ in 0..60 {
                s.trigger(sfx, 0.0);
                for v in s.voices.iter().filter(|v| v.inst == s.next_inst) {
                    if let VoiceKind::Sample { step, .. } = v.kind {
                        pitches.push(step / base / centre);
                    }
                }
                run(&mut s, 0.1);
            }
            let lo = pitches.iter().fold(f32::MAX, |m, v| m.min(*v));
            let hi = pitches.iter().fold(0.0f32, |m, v| m.max(*v));
            assert!(lo >= 0.899 && hi <= 1.101, "{sfx:?} pitch {lo}..{hi}");
            assert!(hi - lo > 0.1, "{sfx:?} pitch hardly varies: {lo}..{hi}");
        }
    }

    #[test]
    fn crunches_follow_the_kind_of_snow() {
        let clips = |b: &Bank| b.slices.iter().map(|s| s.clip).collect::<Vec<_>>();
        let probe = quiet_synth();
        let (steps, pack, powder) = (clips(&probe.steps), clips(&probe.pack), clips(&probe.powder));
        let play = |feel: Ambience| {
            let mut s = quiet_synth();
            s.set_ambience(feel);
            let mut used = Vec::new();
            let mut squelches = 0;
            for _ in 0..24 {
                s.trigger(Sfx::Crunch(0.5), 0.0);
                used.extend(clips_of_last(&s));
                squelches += s.voices.iter().filter(|v| v.inst == s.next_inst && matches!(v.kind, VoiceKind::Sweep { .. })).count();
                run(&mut s, 0.1);
            }
            (used, squelches)
        };
        let (crisp, sq) = play(Ambience::default());
        assert!(crisp.iter().all(|c| steps.contains(c)) && sq == 0, "crisp snow crunches like footsteps");
        let (wet, _) = play(Ambience { wet: 1.0, ..Default::default() });
        assert!(wet.iter().all(|c| pack.contains(c)), "sticky snow squeaks like a snowball being packed");
        let (soft, _) = play(Ambience { powder: 1.0, ..Default::default() });
        let n = soft.iter().filter(|c| powder.contains(c)).count();
        assert!((6..24).contains(&n), "powder mostly sounds soft: {n} of 24");
        let (_, sq) = play(Ambience { wet: 1.0, slush: 1.0, ..Default::default() });
        assert_eq!(sq, 24, "slush squelches");
    }

    /// Share of the energy above about 1.5 kHz (a crude brightness).
    fn brightness(b: &[f32]) -> f32 {
        let k = 1.0 - (-TAU * 1500.0 / SR as f32).exp();
        let mut lp = 0.0f32;
        let (mut hi, mut all) = (0.0f32, 0.0f32);
        for &x in b.iter().step_by(2) {
            lp += (x - lp) * k;
            hi += (x - lp) * (x - lp);
            all += x * x;
        }
        hi / all.max(1e-12)
    }

    #[test]
    fn rolling_sounds_like_the_snow_it_rolls_on() {
        let roll = |feel: Ambience| {
            let mut s = quiet_synth();
            s.set_ambience(Ambience { rolling: 0.8, ..feel });
            run(&mut s, 0.4);
            run(&mut s, 2.0)
        };
        let crisp = roll(Ambience::default());
        let powder = roll(Ambience { powder: 1.0, ..Default::default() });
        let slush = roll(Ambience { wet: 1.0, slush: 1.0, ..Default::default() });
        for (name, b) in [("crisp", &crisp), ("powder", &powder), ("slush", &slush)] {
            assert!(rms(b) > 0.002, "{name} rolling is too quiet: {}", rms(b));
            assert!(b.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        }
        let (bc, bp, bs) = (brightness(&crisp), brightness(&powder), brightness(&slush));
        assert!(bp < bc * 0.85, "powder should be softer than crisp snow: {bp} vs {bc}");
        assert!(bs < bc * 0.85, "slush should be duller than crisp snow: {bs} vs {bc}");
    }

    #[test]
    fn shovel_digs_while_driven_and_flings_its_load() {
        let mut s = quiet_synth();
        s.set_ambience(Ambience::default());
        let first = s.next_inst;
        let mut out = Vec::new();
        // 2 s of digging at 60 fps, the load building up.
        for f in 0..120 {
            s.set_ambience(Ambience { shovel: 0.7, load: f as f32 / 120.0, ..Default::default() });
            out.extend(run(&mut s, 1.0 / 60.0));
            assert!(s.instances(Sfx::Shovel(0.0).tag()).0 <= 2);
        }
        let strokes = s.next_inst - first;
        assert!((3..=6).contains(&strokes), "{strokes} shovel strokes in 2 s");
        // It keeps sounding while it digs.
        for w in out.chunks(48_000) {
            assert!(rms(w) > 0.0015, "the shovel drops out: {}", rms(w));
        }
        // The load leaves the shovel at once: a swish.
        let before = s.next_inst;
        s.set_ambience(Ambience { load: 0.0, ..Default::default() });
        assert_eq!(s.next_inst, before + 1, "a swish when the load is flung");
        assert!(s.voices.iter().any(|v| v.tag == Sfx::Swish(0.0).tag()));
        // No more strokes once it stops digging, and then it is quiet.
        let after = run(&mut s, 2.0);
        assert_eq!(s.next_inst, before + 1);
        assert!(peak(&after[after.len() - 4800..]) < 1e-3, "still sounding");
        assert_eq!(s.active_voices(), 0);
        // Emptying slowly (not a fling) is silent.
        s.set_ambience(Ambience { load: 0.5, ..Default::default() });
        s.set_ambience(Ambience { load: 0.45, ..Default::default() });
        assert_eq!(s.next_inst, before + 1);
    }

    #[test]
    fn growing_snowballs_sound_packed() {
        let mut s = quiet_synth();
        let tag = Sfx::Pack(0.0).tag();
        s.set_ambience(Ambience::default());
        // A snowball scooped up: one packing sound.
        let n0 = s.next_inst;
        s.set_ambience(Ambience { packed: 1.0, ..Default::default() });
        assert_eq!(s.next_inst, n0 + 1);
        assert!(s.voices.iter().any(|v| v.tag == tag));
        run(&mut s, 1.0);
        // Rolled bigger for 3 s: a few more, spaced out, never a stream.
        let n1 = s.next_inst;
        for f in 0..180 {
            s.set_ambience(Ambience { packed: 1.0 + f as f32 * 0.05, ..Default::default() });
            run(&mut s, 1.0 / 60.0);
            assert!(s.instances(tag).0 <= 2);
        }
        let packs = s.next_inst - n1;
        assert!((3..=10).contains(&packs), "{packs} packing sounds in 3 s");
        // Shrinking (melting, smashing) is silent; so is a huge jump.
        run(&mut s, 1.0);
        let n2 = s.next_inst;
        s.set_ambience(Ambience { packed: 2.0, ..Default::default() });
        s.set_ambience(Ambience { packed: 200.0, ..Default::default() });
        assert_eq!(s.next_inst, n2);
        // The very first call only sets the baseline.
        let mut fresh = quiet_synth();
        let n = fresh.next_inst;
        fresh.set_ambience(Ambience { packed: 5.0, ..Default::default() });
        assert_eq!(fresh.next_inst, n);
    }

    #[test]
    fn new_snow_sounds_are_rate_limited() {
        for (sfx, gap) in [(Sfx::Swish(0.8), 0.15), (Sfx::Pack(0.8), 0.3)] {
            let mut s = quiet_synth();
            let n0 = s.next_inst;
            s.trigger(sfx, 0.0);
            s.trigger(sfx, 0.0);
            assert_eq!(s.next_inst, n0 + 1, "{sfx:?}: a second one at once is dropped");
            run(&mut s, gap * 0.8);
            s.trigger(sfx, 0.0);
            assert_eq!(s.next_inst, n0 + 1, "{sfx:?}: still too soon");
            run(&mut s, gap * 0.3);
            s.trigger(sfx, 0.0);
            assert_eq!(s.next_inst, n0 + 2, "{sfx:?}: allowed after {gap} s");
            for _ in 0..20 {
                s.trigger(sfx, 0.0);
                run(&mut s, gap + 0.01);
                assert!(s.instances(sfx.tag()).0 <= sfx.rule().cap);
            }
        }
    }

    /// Loudest 100 ms (RMS) of an effect over a few takes.
    fn loudest(sfx: Sfx, feel: Ambience) -> f32 {
        let mut m = 0.0f32;
        for _ in 0..6 {
            let mut s = quiet_synth();
            s.set_ambience(feel);
            s.trigger(sfx, 0.0);
            let b = run(&mut s, 2.3);
            m = m.max(b.chunks(9600).map(rms).fold(0.0f32, f32::max));
        }
        m
    }

    #[test]
    fn real_snow_is_no_louder_than_the_old_synthesised_snow() {
        // The loudest 100 ms each effect reached with the synthesised snow,
        // at the default volumes.
        let before = [
            (Sfx::Crunch(1.0), 0.0125),
            (Sfx::Crunch(0.15), 0.0073),
            (Sfx::Thud(1.0), 0.0601),
            (Sfx::Splat(1.0), 0.0380),
            (Sfx::Paw(1.0), 0.0130),
            (Sfx::Plop(1.0), 0.0401),
            (Sfx::Plop(0.15), 0.0127),
            (Sfx::Avalanche(1.0), 0.0813),
            (Sfx::Avalanche(0.15), 0.0355),
            // New ones: no louder than a big plop.
            (Sfx::Shovel(1.0), 0.0401),
            (Sfx::Swish(1.0), 0.0401),
            (Sfx::Pack(1.0), 0.0401),
        ];
        let feels = [Ambience::default(), Ambience { powder: 1.0, ..Default::default() }, Ambience { wet: 1.0, ..Default::default() }, Ambience { wet: 1.0, slush: 1.0, ..Default::default() }];
        for (sfx, max) in before {
            for feel in feels {
                let l = loudest(sfx, feel);
                assert!(l <= max * 1.1, "{sfx:?} in {feel:?} is louder than before: {l} > {max}");
            }
        }
        // The dig loop and the rolling snowball, held.
        let mut s = quiet_synth();
        let mut b = Vec::new();
        for _ in 0..90 {
            s.trigger(Sfx::Dig, 0.0);
            b.extend(run(&mut s, 1.0 / 60.0));
        }
        let dig = b.chunks(9600).map(rms).fold(0.0f32, f32::max);
        assert!(dig <= 0.035, "digging is louder than before: {dig}");
        for feel in feels {
            let mut s = quiet_synth();
            s.set_ambience(Ambience { rolling: 1.0, ..feel });
            run(&mut s, 1.0);
            let r = rms(&run(&mut s, 2.0));
            assert!(r <= 0.0215 * 1.1, "rolling in {feel:?} is louder than before: {r}");
        }
    }

    /// Prints the loudness of each snow effect (for tuning against the
    /// limits above): `cargo test -p snowfall-core print_snow_levels -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn print_snow_levels() {
        let feels = [
            ("crisp", Ambience::default()),
            ("powder", Ambience { powder: 1.0, ..Default::default() }),
            ("wet", Ambience { wet: 1.0, ..Default::default() }),
            ("slush", Ambience { wet: 1.0, slush: 1.0, ..Default::default() }),
        ];
        for sfx in [
            Sfx::Crunch(1.0),
            Sfx::Crunch(0.15),
            Sfx::Thud(1.0),
            Sfx::Splat(1.0),
            Sfx::Paw(1.0),
            Sfx::Plop(1.0),
            Sfx::Plop(0.15),
            Sfx::Avalanche(1.0),
            Sfx::Avalanche(0.15),
            Sfx::Shovel(1.0),
            Sfx::Swish(1.0),
            Sfx::Pack(1.0),
        ] {
            let row: Vec<String> = feels.iter().map(|(n, f)| format!("{n} {:.4}", loudest(sfx, *f))).collect();
            println!("{sfx:?}: {}", row.join("  "));
        }
        for (n, f) in feels {
            let mut s = quiet_synth();
            s.set_ambience(Ambience { rolling: 1.0, ..f });
            run(&mut s, 1.0);
            println!("rolling {n}: {:.4}", rms(&run(&mut s, 2.0)));
        }
    }

    /// Writes one WAV per effect (and a few loops) for listening:
    /// `SNOWFALL_SFX_PREVIEW=<dir> cargo test -p snowfall-core write_sfx_previews -- --ignored`
    /// (defaults to `scratch/sounds` in the repository).
    #[test]
    #[ignore]
    fn write_sfx_previews() {
        let dir = std::env::var("SNOWFALL_SFX_PREVIEW").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scratch/sounds"));
        std::fs::create_dir_all(&dir).unwrap();
        let save = |name: &str, buf: &[f32]| {
            let mut w = Vec::new();
            let bytes = (buf.len() * 2) as u32;
            w.extend_from_slice(b"RIFF");
            w.extend_from_slice(&(36 + bytes).to_le_bytes());
            w.extend_from_slice(b"WAVEfmt ");
            w.extend_from_slice(&16u32.to_le_bytes());
            w.extend_from_slice(&1u16.to_le_bytes());
            w.extend_from_slice(&2u16.to_le_bytes());
            w.extend_from_slice(&SR.to_le_bytes());
            w.extend_from_slice(&(SR * 4).to_le_bytes());
            w.extend_from_slice(&4u16.to_le_bytes());
            w.extend_from_slice(&16u16.to_le_bytes());
            w.extend_from_slice(b"data");
            w.extend_from_slice(&bytes.to_le_bytes());
            for v in buf {
                w.extend_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
            }
            std::fs::write(dir.join(format!("{name}.wav")), w).unwrap();
        };
        let names = [
            "crunch",
            "thud",
            "snowman",
            "accessory",
            "splat",
            "honk",
            "beep",
            "jingle",
            "whoosh",
            "bark",
            "whine",
            "paw",
            "dig",
            "shake",
            "whistle",
            "plop",
            "sizzle",
            "hiss",
            "drip",
            "avalanche",
            "yip",
            "chomp",
            "sneeze",
            "snuffle",
            "shovel",
            "swish",
            "pack",
        ];
        for (sfx, name) in all_sfx(0.8).into_iter().zip(names) {
            let mut s = quiet_synth();
            let mut out = run(&mut s, 0.1);
            // Three takes of each, so the variation is audible.
            for _ in 0..3 {
                s.trigger(sfx, 0.0);
                out.extend(run(&mut s, if matches!(sfx, Sfx::Avalanche(_)) { 2.2 } else { 1.0 }));
            }
            save(name, &out);
        }
        // Held loops and sequences, triggered at 60 fps like the engine does.
        let seq = |name: &str, secs: f32, every: f32, sfx: &dyn Fn(usize) -> Option<Sfx>| {
            let mut s = quiet_synth();
            let mut out = Vec::new();
            let frames = (secs * 60.0) as usize;
            let mut next = 0.0;
            for f in 0..frames {
                let t = f as f32 / 60.0;
                if t >= next {
                    if let Some(x) = sfx(f) {
                        s.trigger(x, 0.0);
                    }
                    next += every;
                }
                out.extend(run(&mut s, 1.0 / 60.0));
            }
            out.extend(run(&mut s, 1.0));
            save(name, &out);
        };
        seq("loop-dig", 2.0, 0.0, &|_| Some(Sfx::Dig));
        seq("loop-hiss", 1.5, 0.0, &|_| Some(Sfx::Hiss(0.8)));
        seq("loop-sizzle", 1.5, 0.0, &|_| Some(Sfx::Sizzle(0.8)));
        seq("seq-paws-running", 2.5, 0.15, &|_| Some(Sfx::Paw(0.9)));
        seq("seq-drips", 2.5, 0.2, &|_| Some(Sfx::Drip));
        seq("seq-barks", 6.0, 0.9, &|_| Some(Sfx::Bark));
        seq("seq-plops", 2.5, 0.1, &|f| Some(Sfx::Plop((f % 7) as f32 / 6.0)));
        seq("seq-avalanches", 6.6, 2.2, &|f| Some(Sfx::Avalanche([0.3, 0.7, 1.0][(f / 132).min(2)])));
        seq("seq-splats", 2.5, 0.4, &|f| Some(Sfx::Splat((f % 5) as f32 / 4.0)));
        // Snow sounds in each kind of snow: crisp settled snow, powder,
        // sticky packing snow, slush.
        let feels = [
            ("crisp", Ambience::default()),
            ("powder", Ambience { powder: 1.0, ..Default::default() }),
            ("packed", Ambience { wet: 1.0, ..Default::default() }),
            ("slush", Ambience { wet: 1.0, slush: 1.0, ..Default::default() }),
        ];
        // A scene: `frame` sets the ambience / triggers effects, 60 times a second.
        let scene = |name: &str, secs: f32, frame: &dyn Fn(&mut Synth, usize)| {
            let mut s = quiet_synth();
            let mut out = Vec::new();
            for f in 0..(secs * 60.0) as usize {
                frame(&mut s, f);
                out.extend(run(&mut s, 1.0 / 60.0));
            }
            s.set_ambience(Ambience::default());
            out.extend(run(&mut s, 1.0));
            save(name, &out);
        };
        for (kind, feel) in feels {
            // A snowball rolled faster and slower.
            scene(&format!("seq-rolling-{kind}"), 4.0, &|s, f| {
                let t = f as f32 / 240.0;
                s.set_ambience(Ambience { rolling: (t * std::f32::consts::PI).sin().max(0.0), ..feel });
            });
            scene(&format!("seq-paws-{kind}"), 2.5, &|s, f| {
                s.set_ambience(feel);
                if f % 9 == 0 {
                    s.trigger(Sfx::Paw(0.8), 0.0);
                }
            });
            scene(&format!("seq-crunches-{kind}"), 3.0, &|s, f| {
                s.set_ambience(feel);
                if f % 20 == 0 {
                    s.trigger(Sfx::Crunch([0.15, 0.4, 0.7, 1.0][(f / 20) % 4]), 0.0);
                }
            });
            scene(&format!("seq-shovel-{kind}"), 5.0, &|s, f| {
                // Dig for 1.6 s, fling, pause; twice.
                let t = (f % 150) as f32 / 60.0;
                let digging = t < 1.6;
                let load = if digging { (t / 1.6).min(1.0) } else { 0.0 };
                s.set_ambience(Ambience { shovel: if digging { 0.75 } else { 0.0 }, load, ..feel });
                if f % 150 == 96 {
                    s.trigger(Sfx::Whoosh(0.6), 0.0);
                }
            });
            scene(&format!("seq-snowball-growing-{kind}"), 5.0, &|s, f| {
                // Scooped up, then rolled bigger and bigger.
                let t = f as f32 / 60.0;
                let packed = if t < 0.5 { 0.0 } else { 1.0 + (t - 0.5) * 2.0 };
                let rolling = if t < 1.0 { 0.0 } else { 0.45 + 0.25 * (t * 2.0).sin() };
                s.set_ambience(Ambience { packed, rolling, ..feel });
            });
            scene(&format!("seq-plops-{kind}"), 2.5, &|s, f| {
                s.set_ambience(feel);
                if f % 8 == 0 {
                    s.trigger(Sfx::Plop(((f / 8) % 6) as f32 / 5.0), 0.0);
                }
            });
        }
    }
}
