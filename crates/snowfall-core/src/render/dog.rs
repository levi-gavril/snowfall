//! Drawing the pet dog: a low-poly, flat-shaded vector dog seen from the
//! side, mirrored to face left.
//!
//! The dog is a small rig. A torso is built between a hip and a shoulder
//! joint; four two-bone legs are solved with IK towards foot targets (a
//! lateral-sequence walk or a paired gallop, driven by `Dog::gait`); the
//! head sits on a neck pivot with a hinged jaw, springy ears and big glossy
//! eyes; the tail is a six-segment ribbon with a wag travelling from the
//! base to the tip. Every behaviour state picks a pose for the rig, and the
//! art is a set of flat polygons in two or three tones per part with
//! slightly darker facet edges.
//!
//! Local units: the origin is the ground point between the paws, +x is the
//! facing direction and y grows downwards; everything is scaled by
//! `DOG_SIZE * d.scale`.
//!
//! A toy it carries is drawn with the head, between the jaws.

use crate::bodies::Toy;
use crate::canvas::{Align, Canvas, FontWeight, Paint, Path, Stops, TextStyle};
use crate::config::DogCoat;
use crate::dog::{Carry, Dog, DogState, Fidget, GlassPrint, CHOMP_LIFE, DOG_SIZE, GLASS_PRINT_LIFE, SNAP_AIM, SNAP_BITE, SNAP_TIME};
use crate::math::{lerp, smoothstep, v2, Color, Rect, Vec2};
use std::f32::consts::{PI, TAU};

// ---------------------------------------------------------------------------
// Palette
// ---------------------------------------------------------------------------

struct Coat {
    kind: DogCoat,
    base: Color,
    light: Color,
    dark: Color,
    edge: Color,
    /// Chest, muzzle and other light markings.
    mark: Color,
    ear: Color,
    ear_in: Color,
    iris: Color,
    collar: Color,
}

impl Coat {
    fn upright_ears(&self) -> bool {
        matches!(self.kind, DogCoat::Husky | DogCoat::Corgi)
    }
}

fn coat(c: DogCoat) -> Coat {
    let h = Color::hex;
    match c {
        DogCoat::Golden => Coat {
            kind: c,
            base: h(0xe2a457),
            light: h(0xf3c785),
            dark: h(0xb87533),
            edge: h(0x7a4a1c),
            mark: h(0xf8e1b6),
            ear: h(0xc98640),
            ear_in: h(0xa96a2c),
            iris: h(0x6b4224),
            collar: h(0xd8433b),
        },
        DogCoat::Black => Coat {
            kind: c,
            base: h(0x34353e),
            light: h(0x4d4f5c),
            dark: h(0x1f2026),
            edge: h(0x0d0d11),
            mark: h(0x464855),
            ear: h(0x2a2b32),
            ear_in: h(0x1d1e23),
            iris: h(0xb57a3e),
            collar: h(0xf2962e),
        },
        DogCoat::Husky => Coat {
            kind: c,
            base: h(0x7d8796),
            light: h(0x9ea8b6),
            dark: h(0x545c6a),
            edge: h(0x343a45),
            mark: h(0xf2f4f8),
            ear: h(0x5f6775),
            ear_in: h(0xe9d6da),
            iris: h(0x62c6f2),
            collar: h(0xd8433b),
        },
        DogCoat::Dalmatian => Coat {
            kind: c,
            base: h(0xf4f2ec),
            light: h(0xffffff),
            dark: h(0xd3cfc6),
            edge: h(0x8f8a80),
            mark: h(0xffffff),
            ear: h(0x2a2a30),
            ear_in: h(0x1c1c21),
            iris: h(0x5a3a24),
            collar: h(0xd8433b),
        },
        DogCoat::Corgi => Coat {
            kind: c,
            base: h(0xe2883a),
            light: h(0xf3a65c),
            dark: h(0xb96328),
            edge: h(0x7c4016),
            mark: h(0xfcf4e8),
            ear: h(0xd77d32),
            ear_in: h(0xf6cdbb),
            iris: h(0x6b4224),
            collar: h(0x2f9bd6),
        },
    }
}

const SPOT: u32 = 0x24242a;
const EYE_DARK: u32 = 0x1b1515;
const NOSE: u32 = 0x231d1f;
const MOUTH_IN: u32 = 0x5a2330;
const TONGUE: u32 = 0xef7489;
const TONGUE_HI: u32 = 0xff9cad;

// ---------------------------------------------------------------------------
// Rig geometry (base units, see the module docs)
// ---------------------------------------------------------------------------

const HIP: Vec2 = v2(-14.0, -16.5);
const SHO: Vec2 = v2(12.0, -17.0);
const NECK: Vec2 = v2(18.0, -29.0);
/// The carry point in head space (standing: (39, -34)).
const MOUTH: Vec2 = v2(21.0, -5.0);
/// Neutral foot positions: near hind, far hind, near front, far front.
const FEET: [Vec2; 4] = [v2(-14.5, 0.0), v2(-12.0, 0.0), v2(12.5, 0.0), v2(15.0, 0.0)];
/// Leg segment lengths (upper, lower): hind, front.
const HIND_LEN: (f32, f32) = (8.5, 9.0);
const FORE_LEN: (f32, f32) = (9.0, 8.5);

/// Head points are authored in standing body coordinates; this moves them
/// into head space (origin at the neck pivot).
const fn hp(x: f32, y: f32) -> Vec2 {
    v2(x - NECK.x, y - NECK.y)
}

const SKULL: [Vec2; 9] = [hp(20.0, -36.0), hp(21.0, -44.5), hp(25.0, -50.5), hp(31.0, -51.5), hp(36.0, -48.5), hp(38.5, -44.5), hp(37.5, -36.0), hp(32.0, -32.0), hp(24.0, -31.5)];
const FOREHEAD: [Vec2; 6] = [hp(25.0, -50.5), hp(31.0, -51.5), hp(36.0, -48.5), hp(37.8, -45.6), hp(31.5, -47.8), hp(25.6, -47.4)];
const CHEEK: [Vec2; 6] = [hp(24.0, -31.5), hp(21.2, -35.2), hp(27.5, -37.4), hp(35.6, -37.2), hp(37.5, -36.0), hp(32.0, -32.0)];
const MUZZLE: [Vec2; 8] = [hp(36.5, -45.6), hp(41.5, -43.7), hp(44.5, -42.3), hp(46.0, -39.6), hp(45.3, -36.4), hp(41.0, -34.6), hp(36.0, -34.3), hp(34.6, -38.6)];
const MUZZLE_TOP: [Vec2; 5] = [hp(36.5, -45.6), hp(41.5, -43.7), hp(44.5, -42.3), hp(43.0, -40.9), hp(37.8, -42.4)];
const MUZZLE_LOW: [Vec2; 5] = [hp(45.3, -36.4), hp(41.0, -34.6), hp(36.0, -34.3), hp(36.8, -36.3), hp(43.6, -37.3)];
const NOSE_PTS: [Vec2; 6] = [hp(42.5, -43.0), hp(45.0, -42.7), hp(46.6, -40.4), hp(46.1, -38.8), hp(43.8, -38.5), hp(42.3, -40.5)];
const NOSE_HI: [Vec2; 4] = [hp(43.2, -42.4), hp(44.8, -42.2), hp(45.3, -41.3), hp(43.7, -41.5)];
const JAW_HINGE: Vec2 = hp(33.5, -35.0);
const JAW: [Vec2; 7] = [hp(33.5, -35.4), hp(40.8, -34.8), hp(42.0, -34.0), hp(41.2, -32.4), hp(38.5, -31.4), hp(34.5, -31.0), hp(31.0, -32.6)];
const EYE_C: Vec2 = hp(33.2, -43.3);
const BROW: [Vec2; 4] = [hp(30.4, -47.8), hp(34.9, -48.2), hp(35.5, -47.2), hp(30.8, -46.9)];
const EAR_FLOP_PIV: Vec2 = hp(26.5, -50.0);
const EAR_FLOP: [Vec2; 7] = [hp(23.0, -49.9), hp(29.6, -51.3), hp(30.8, -47.2), hp(29.6, -40.4), hp(27.0, -35.8), hp(23.4, -38.6), hp(21.6, -44.6)];
const EAR_FLOP_IN: [Vec2; 4] = [hp(29.2, -48.4), hp(29.9, -41.0), hp(27.1, -37.2), hp(25.8, -40.4)];
const EAR_UP_PIV: Vec2 = hp(26.4, -49.4);
const EAR_UP: [Vec2; 5] = [hp(22.4, -48.6), hp(23.4, -53.0), hp(25.2, -56.4), hp(28.8, -52.6), hp(30.4, -49.9)];
const EAR_UP_IN: [Vec2; 4] = [hp(24.2, -49.0), hp(25.1, -54.0), hp(27.6, -51.6), hp(28.6, -49.7)];

// ---------------------------------------------------------------------------
// Pose
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Debug)]
enum Eyes {
    Open,
    Wide,
    Happy,
    Closed,
    Squeeze,
    /// Seeing stars (bowled over).
    Dizzy,
    /// Half-closed and unimpressed.
    Lidded,
    /// Little crosses: playing dead.
    Dead,
}

#[derive(Clone, Copy, Debug)]
struct Pose {
    /// Whole-rig rotation about `piv`, then an offset.
    rot: f32,
    piv: Vec2,
    off: Vec2,
    /// Horizontal mirror of the rig (spinning).
    sx: f32,
    /// Vertical mirror of the rig about `piv` (rolled onto its back).
    sy: f32,
    hip: Vec2,
    sho: Vec2,
    arch: f32,
    belly: f32,
    thick: f32,
    breathe: f32,
    /// Leg roots relative to the hip / shoulder (near hind, far hind, near front, far front).
    root: [Vec2; 4],
    feet: [Vec2; 4],
    /// 1 = paw flat on the ground, 0 = following the leg.
    flat: [f32; 4],
    head: Vec2,
    head_ang: f32,
    /// Horizontal scale of the head: -1 looks back over the shoulder, and
    /// values in between turn it.
    head_sx: f32,
    jaw: f32,
    tongue: f32,
    tongue_swing: f32,
    eyes: Eyes,
    brow: f32,
    ear: f32,
    ear_flap: f32,
    /// Extra ear rotation (radians), e.g. flopping when upside down.
    ear_rot: f32,
    tail_up: f32,
    tail_curl: f32,
    tail_amp: f32,
    tail_len: f32,
    /// The tail goes round in circles instead of side to side.
    tail_whirl: f32,
    tail_front: bool,
    /// Draw the near hind leg over the head (scratching).
    leg_over: bool,
    blush: f32,
    clip: bool,
    tag_swing: f32,
}

impl Pose {
    fn stand() -> Self {
        Pose {
            rot: 0.0,
            piv: v2(0.0, -17.0),
            off: Vec2::ZERO,
            sx: 1.0,
            sy: 1.0,
            hip: HIP,
            sho: SHO,
            arch: 0.0,
            belly: 0.0,
            thick: 1.0,
            breathe: 0.0,
            root: [Vec2::ZERO, v2(1.8, -0.4), Vec2::ZERO, v2(1.8, -0.4)],
            feet: FEET,
            flat: [1.0; 4],
            head: NECK,
            head_ang: 0.0,
            head_sx: 1.0,
            jaw: 0.0,
            tongue: 0.0,
            tongue_swing: 0.15,
            eyes: Eyes::Open,
            brow: 0.0,
            ear: 0.0,
            ear_flap: 0.0,
            ear_rot: 0.0,
            tail_up: 0.55,
            tail_curl: 0.07,
            tail_amp: 0.3,
            tail_len: 1.0,
            tail_whirl: 0.0,
            tail_front: false,
            leg_over: false,
            blush: 0.0,
            clip: false,
            tag_swing: 0.0,
        }
    }

    /// Cross-fade from `a` to `b` (`t` 0..1); switches flip half-way.
    fn mix(a: &Pose, b: &Pose, t: f32) -> Pose {
        let f = |x: f32, y: f32| lerp(x, y, t);
        let v = |x: Vec2, y: Vec2| x.lerp(y, t);
        let v4 = |x: [Vec2; 4], y: [Vec2; 4]| [v(x[0], y[0]), v(x[1], y[1]), v(x[2], y[2]), v(x[3], y[3])];
        let late = if t < 0.5 { a } else { b };
        // Turn the short way round (a full roll ends where it started).
        let mut dr = (b.rot - a.rot) % TAU;
        if dr > PI {
            dr -= TAU;
        } else if dr < -PI {
            dr += TAU;
        }
        Pose {
            rot: a.rot + dr * t,
            piv: v(a.piv, b.piv),
            off: v(a.off, b.off),
            sx: f(a.sx, b.sx),
            sy: f(a.sy, b.sy),
            hip: v(a.hip, b.hip),
            sho: v(a.sho, b.sho),
            arch: f(a.arch, b.arch),
            belly: f(a.belly, b.belly),
            thick: f(a.thick, b.thick),
            breathe: f(a.breathe, b.breathe),
            root: v4(a.root, b.root),
            feet: v4(a.feet, b.feet),
            flat: [f(a.flat[0], b.flat[0]), f(a.flat[1], b.flat[1]), f(a.flat[2], b.flat[2]), f(a.flat[3], b.flat[3])],
            head: v(a.head, b.head),
            head_ang: f(a.head_ang, b.head_ang),
            head_sx: f(a.head_sx, b.head_sx),
            jaw: f(a.jaw, b.jaw),
            tongue: f(a.tongue, b.tongue),
            tongue_swing: f(a.tongue_swing, b.tongue_swing),
            eyes: late.eyes,
            brow: f(a.brow, b.brow),
            ear: f(a.ear, b.ear),
            ear_flap: f(a.ear_flap, b.ear_flap),
            ear_rot: f(a.ear_rot, b.ear_rot),
            tail_up: f(a.tail_up, b.tail_up),
            tail_curl: f(a.tail_curl, b.tail_curl),
            tail_amp: f(a.tail_amp, b.tail_amp),
            tail_len: f(a.tail_len, b.tail_len),
            tail_whirl: f(a.tail_whirl, b.tail_whirl),
            tail_front: late.tail_front,
            leg_over: late.leg_over,
            blush: f(a.blush, b.blush),
            clip: late.clip,
            tag_swing: f(a.tag_swing, b.tag_swing),
        }
    }

    /// Body-space point that the rig transform puts at `world` (rig space,
    /// before the whole-rig rotation): keeps a paw planted while the body
    /// tilts.
    fn unrot(&self, world: Vec2) -> Vec2 {
        self.piv + (world - self.piv - self.off).rotated(-self.rot)
    }
}

/// The clock a pose is computed for: the current state, or the one it is
/// blending out of.
#[derive(Clone, Copy)]
struct Clock {
    st: DogState,
    timer: f32,
    dur: f32,
}

impl Clock {
    /// Progress through the state, 0..1.
    fn u(&self) -> f32 {
        if self.dur > 0.05 {
            (self.timer / self.dur).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

/// Head pivot that puts the carry point at `m` with the head at `ang`.
fn head_at(m: Vec2, ang: f32) -> Vec2 {
    m - MOUTH.rotated(ang)
}

/// One foot over a gait cycle: stance from +reach to -reach on the ground,
/// then a lifted swing back to the front.
fn foot_cycle(p: f32, duty: f32, reach: f32, lift: f32) -> (Vec2, f32) {
    let p = p.rem_euclid(1.0);
    if p < duty {
        (v2(reach * (1.0 - 2.0 * p / duty), 0.0), 1.0)
    } else {
        let q = (p - duty) / (1.0 - duty);
        let e = q * q * (3.0 - 2.0 * q);
        let up = (PI * q).sin();
        (v2(-reach + 2.0 * reach * e, -lift * up), 1.0 - up)
    }
}

fn is_moving_state(s: DogState) -> bool {
    use DogState as S;
    matches!(s, S::Enter | S::Walk | S::Sniff | S::Zoomies | S::Chase(_) | S::StealNose(_) | S::Flee | S::Stalk | S::Carry | S::Return | S::Leave | S::Come | S::Fetch(_) | S::AirWalk | S::Nudge(_))
}

/// Walk, trot or gallop the legs and body. Returns true when galloping.
fn gait(p: &mut Pose, d: &Dog, sp: f32, w: f32) -> bool {
    let gallop = sp > 100.0;
    let trot = !gallop && sp > 58.0;
    if trot {
        // Diagonal pairs swing together, with a springy bounce.
        let c = d.gait * 5.0 / 40.0;
        let off = [0.0, 0.5, 0.5, 0.0];
        let lift = [3.8, 3.6, 4.8, 4.5];
        for i in 0..4 {
            let (f, fl) = foot_cycle(c + off[i], 0.48, 9.6 * w, lift[i] * w);
            p.feet[i] = FEET[i] + f;
            p.flat[i] = lerp(1.0, fl, w);
        }
        let bounce = (TAU * 2.0 * c).cos();
        p.hip.y -= 0.9 * bounce * w;
        p.sho.y -= 0.9 * bounce * w;
        let carrying = d.carrying != Carry::None;
        p.head.y -= 0.55 * bounce * w * if carrying { 0.15 } else { 1.0 };
        p.tail_up += 0.12 * w;
        p.ear_flap = (TAU * 2.0 * c + 0.6).sin() * 0.14 * w;
        p.tag_swing = (TAU * 2.0 * c).sin() * 0.4;
    } else if gallop {
        let c = d.gait * 5.0 / 56.0;
        let off = [0.0, 0.08, 0.48, 0.56];
        let lift = [5.0, 4.5, 7.5, 7.0];
        let base = [v2(-1.5, 0.0), v2(-1.5, 0.0), v2(1.5, 0.0), v2(1.5, 0.0)];
        for i in 0..4 {
            let (f, fl) = foot_cycle(c + off[i], 0.4, 11.0 * w, lift[i] * w);
            p.feet[i] = FEET[i] + base[i] * w + f;
            p.flat[i] = lerp(1.0, fl, w);
        }
        let ext = (TAU * (c - 0.1)).sin() * w;
        p.hip.x -= ext * 2.2 + 0.2 * w;
        p.sho.x += ext * 2.2 + 2.2 * w;
        p.arch -= ext * 2.6;
        let pitch = (TAU * (c - 0.35)).sin() * 1.8 * w;
        p.hip.y += pitch;
        p.sho.y -= pitch;
        let rise = (1.0 + (TAU * 2.0 * (c - 0.2)).cos()) * 0.9 * w;
        p.hip.y += 0.7 * w - rise;
        p.sho.y += 0.5 * w - rise;
        p.ear_flap = (TAU * 2.0 * c).sin() * 0.22 * w;
        p.tongue_swing = 0.8 + (TAU * 2.0 * c).sin() * 0.3;
        p.tail_up = lerp(p.tail_up, 0.22, w);
        p.tail_curl = lerp(p.tail_curl, -0.03, w);
        p.tail_amp *= 1.0 - 0.45 * w;
        p.tag_swing = (TAU * 2.0 * c).sin() * 0.7 - 0.5;
    } else {
        let c = d.gait * 5.0 / 26.0;
        let off = [0.0, 0.5, 0.25, 0.75];
        let lift = [3.0, 2.8, 3.8, 3.6];
        for i in 0..4 {
            let (f, fl) = foot_cycle(c + off[i], 0.62, 7.6 * w, lift[i] * w);
            p.feet[i] = FEET[i] + f;
            p.flat[i] = lerp(1.0, fl, w);
        }
        let bob = (TAU * 2.0 * c).cos() * 0.45 * w;
        p.hip.y += bob;
        p.sho.y -= bob;
        let carrying = d.carrying != Carry::None;
        p.head.y += (TAU * 2.0 * (c - 0.12)).cos() * 0.35 * w * if carrying { 0.1 } else { 1.0 };
        p.tag_swing = (TAU * 2.0 * c).sin() * 0.25;
    }
    gallop
}

/// The pose for the dog's current state, cross-faded from the previous
/// state's pose for a moment after every change.
fn pose(d: &Dog, k: &Coat, time: f32) -> Pose {
    let now = pose_at(d, Clock { st: d.state, timer: d.timer, dur: d.dur }, k, time);
    let (from, from_timer, from_dur, since) = d.blend();
    if from == d.state || since >= 0.5 {
        return now;
    }
    let was = pose_at(d, Clock { st: from, timer: from_timer, dur: from_dur }, k, time);
    // Rolling over (onto the back or back up) takes a little longer.
    let len = if was.sy * now.sy < 0.0 { 0.42 } else { 0.2 };
    let w = smoothstep(0.0, len, since);
    if w >= 1.0 {
        now
    } else {
        Pose::mix(&was, &now, w)
    }
}

fn pose_at(d: &Dog, ck: Clock, k: &Coat, time: f32) -> Pose {
    use DogState as S;
    let sb = (d.scale * DOG_SIZE).max(1e-3);
    let sp = d.speed.abs() / sb;
    let mut p = Pose::stand();
    p.tail_amp = (0.1 + d.wag_speed.max(0.0) * 0.024).min(0.7);
    p.breathe = (time * 2.3).sin() * 0.6;
    p.tag_swing = (time * 1.7).sin() * 0.15;
    let alert = matches!(d.bubble, Some(("!", _)) | Some(("?", _)));
    if alert {
        p.eyes = Eyes::Wide;
        p.brow = 1.0;
    }
    let mut standing = true;
    let mut pantable = true;
    let mut grounded = true;
    match ck.st {
        S::Idle => {
            p.off.x = (time * 0.6).sin() * 0.35;
            // An ear flick now and then.
            let ph = (time * 0.21 + (d.seed % 97) as f32 * 0.37).fract();
            if ph < 0.05 {
                p.ear += (ph / 0.05 * TAU * 2.0).sin() * 0.5;
            }
        }
        st if is_moving_state(st) => {
            let w = smoothstep(1.0, 18.0, sp);
            let gallop = gait(&mut p, d, sp, w);
            match st {
                S::Sniff => {
                    p.head_ang = 0.45 + (time * 37.0).sin() * 0.025;
                    p.head = head_at(v2(38.0, -24.0), 0.45);
                    p.ear += 0.25;
                    p.tail_up = 0.45;
                    if (time * 1.3).fract() < 0.5 {
                        p.eyes = Eyes::Open;
                    }
                }
                S::Stalk => {
                    p.hip.y += 3.5;
                    p.sho.y += 4.5;
                    p.head = NECK + v2(1.5, 4.0);
                    p.head_ang = 0.1;
                    p.ear += 0.5;
                    p.tail_up = 0.05;
                    p.tail_curl = 0.0;
                    p.tail_amp = 0.05;
                    p.brow = 0.6;
                    for f in p.feet.iter_mut() {
                        f.y *= 0.6;
                    }
                }
                S::Come => {
                    p.jaw = 0.45;
                    p.tongue = 0.85;
                    p.tail_up = lerp(0.8, p.tail_up, 0.5);
                }
                S::Zoomies => {
                    p.jaw = 0.55;
                    p.tongue = 1.0;
                    p.eyes = Eyes::Wide;
                }
                S::Chase(_) => {
                    p.jaw = 0.35;
                    p.tongue = 0.6;
                    p.eyes = Eyes::Wide;
                    p.brow = 0.8;
                }
                S::Leave => {
                    p.jaw = 0.3;
                    p.tongue = 0.5;
                }
                S::Flee => {
                    p.tail_up += 0.25;
                    p.brow = 0.7;
                }
                S::StealNose(_) => {
                    p.ear += 0.35;
                    p.brow = 0.8;
                }
                S::Carry | S::Return | S::Fetch(_) => {
                    p.jaw = 0.28;
                    p.tail_up += 0.3;
                    pantable = false;
                }
                S::AirWalk => {
                    // Careful, high steps on stairs nobody else can see.
                    p.tail_up += 0.2;
                    p.ear += 0.2;
                    p.brow = 0.3;
                    for f in p.feet.iter_mut() {
                        f.y *= 1.25;
                    }
                }
                S::Nudge(_) => {
                    // Nose down to the snowball, then a boop.
                    let boop = if d.phase == 1 { smoothstep(0.0, 0.08, ck.timer.min(ck.dur - ck.timer)) } else { 0.0 };
                    p.head_ang = 0.5 - 0.35 * boop;
                    p.head = head_at(v2(38.0 + 3.0 * boop, -21.0 - 2.0 * boop), p.head_ang);
                    p.ear += 0.3;
                    p.tail_up = 0.85;
                    p.tail_amp = p.tail_amp.max(0.6);
                    if d.phase == 1 {
                        p.eyes = Eyes::Happy;
                        p.jaw = 0.35;
                        p.tongue = 0.6;
                    }
                }
                _ => {}
            }
            if gallop && !matches!(st, S::Sniff | S::Stalk) {
                p.head_ang = -0.04;
                p.head = head_at(v2(39.0, -34.0), -0.04);
            }
        }
        S::Sit | S::Pet | S::Bark | S::Scratch => {
            sit(&mut p);
            match ck.st {
                S::Pet => {
                    // Eyes squeezed happy, ears flopped back, the whole rear
                    // end wiggling and the tail going round and round.
                    let wig = (time * 17.0).sin();
                    p.eyes = Eyes::Happy;
                    p.head_ang = -0.5 + wig * 0.05;
                    p.head = head_at(v2(27.0, -40.5), -0.5);
                    p.ear -= 0.9;
                    p.blush = 1.0;
                    p.jaw = 0.35;
                    p.tongue = 0.75;
                    p.tongue_swing = 0.15 + wig * 0.2;
                    p.piv = v2(-4.0, -2.0);
                    p.rot = wig * 0.035;
                    p.off.x = wig * 0.7;
                    p.tail_amp = 0.75;
                    p.tail_whirl = 1.0;
                    // Happy tippy-taps.
                    let tap = (time * 8.0).sin().max(0.0);
                    p.feet[2].y -= 2.5 * tap;
                    p.flat[2] = 1.0 - tap;
                    let tap2 = (time * 8.0 + PI).sin().max(0.0);
                    p.feet[3].y -= 2.0 * tap2;
                    p.flat[3] = 1.0 - tap2;
                }
                S::Bark => {
                    let b = (ck.timer * 2.3).fract();
                    let open = smoothstep(0.0, 0.08, b) * (1.0 - smoothstep(0.28, 0.55, b));
                    p.jaw = 0.9 * open;
                    p.tongue = 0.25 * open;
                    p.head_ang -= 0.26 * open;
                    p.head.y -= 1.6 * open;
                    p.sho.y -= 1.2 * open;
                    p.ear += 0.4;
                    p.eyes = Eyes::Wide;
                    p.brow = 1.0;
                    p.tail_up += 0.2;
                    pantable = false;
                }
                S::Scratch => {
                    p.hip += v2(-0.5, 0.3);
                    p.sho += v2(-1.0, 0.4);
                    p.head = v2(6.5, -25.0);
                    p.head_ang = 0.42 + (time * 31.0).sin() * 0.04;
                    p.eyes = Eyes::Happy;
                    p.jaw = 0.3;
                    p.tongue = 0.7;
                    p.blush = 0.6;
                    p.ear += 0.5 * (time * 31.0).sin();
                    p.leg_over = true;
                    p.root[0] = v2(3.0, -6.0);
                    let at = p.head + hp(23.0, -38.0).rotated(p.head_ang);
                    p.feet[0] = at + v2(-1.0, 1.0) * (time * 31.0).sin() * 1.6;
                    p.flat[0] = 0.0;
                    p.tail_amp = 0.2;
                    pantable = false;
                }
                _ => {}
            }
            standing = false;
        }
        S::Sleep => {
            lie_down(&mut p, time);
            standing = false;
            pantable = false;
        }
        S::Munch => {
            // Sitting, crunching away, eyes shut with joy.
            sit(&mut p);
            let ch = (time * 13.0).sin();
            p.jaw = 0.16 + 0.2 * ch.max(0.0);
            p.head_ang += ch * 0.04;
            p.eyes = Eyes::Happy;
            p.blush = 0.9;
            p.ear -= 0.3;
            p.tail_amp = 0.75;
            p.tail_whirl = 0.5;
            standing = false;
            pantable = false;
        }
        S::Beg(_) => {
            // Sitting up, eyes on the treat, mouth ready; front paws up in
            // a jump for it.
            sit(&mut p);
            p.head_ang = -0.55;
            p.head = head_at(v2(28.0, -45.0), -0.55);
            p.jaw = 0.5;
            p.tongue = 0.35;
            p.eyes = Eyes::Wide;
            p.brow = 0.8;
            p.ear += 0.45;
            p.tail_amp = p.tail_amp.max(0.6);
            let h = (d.hop / sb / 14.0).clamp(0.0, 1.0);
            p.feet[2] = p.feet[2].lerp(p.sho + v2(5.5, 10.0), h);
            p.feet[3] = p.feet[3].lerp(p.sho + v2(7.0, 9.5), h);
            p.flat[2] = 1.0 - h;
            p.flat[3] = 1.0 - h;
            if sp > 15.0 && h < 0.1 {
                // A quick shuffle under it.
                let (lift, ph) = (2.5, d.gait * 0.45);
                p.feet[2].y -= lift * ph.sin().max(0.0);
                p.feet[3].y -= lift * (ph + PI).sin().max(0.0);
            }
            standing = false;
            pantable = false;
        }
        S::Chew(_) => {
            // Lying down, the toy between the paws, gnawing at it.
            sphinx(&mut p);
            let ch = (time * 9.0).sin();
            p.head_ang = 0.12 + ch * 0.06;
            p.head = head_at(v2(33.0, -14.0 + 0.5 * ch), p.head_ang);
            p.eyes = Eyes::Happy;
            p.ear -= 0.2;
            p.jaw = 0.12 * ch.max(0.0);
            p.tail_amp = p.tail_amp.max(0.55);
            standing = false;
            pantable = false;
        }
        S::Tug(_) => {
            // Braced: rear end down, front paws dug in, pulling back with a
            // shake of the head.
            let tg = d.tug.clamp(0.0, 1.0);
            let shake = (time * 14.0).sin();
            p.hip = v2(-12.0, -10.5 + 1.5 * tg);
            p.sho = v2(10.5, -14.0);
            p.root[0] = v2(1.0, -2.0);
            p.root[1] = v2(2.5, -2.4);
            p.feet[0] = v2(-14.0, 0.0);
            p.feet[1] = v2(-12.0, 0.0);
            p.feet[2] = v2(21.0 + 2.0 * tg, 0.0);
            p.feet[3] = v2(23.0 + 2.0 * tg, 0.0);
            p.off.x = -2.5 * tg + shake * 0.5 * tg;
            p.piv = v2(0.0, -10.0);
            p.rot = -0.06 * tg;
            p.arch = -1.5;
            p.head_ang = 0.18 + shake * (0.08 + 0.1 * tg);
            p.head = head_at(v2(36.0, -27.0), p.head_ang);
            p.eyes = if tg > 0.6 { Eyes::Squeeze } else { Eyes::Wide };
            p.brow = -0.7;
            p.ear -= 0.35;
            p.jaw = 0.3;
            p.tail_up = 0.75;
            p.tail_amp = p.tail_amp.max(0.6);
            pantable = false;
        }
        S::PlayDead => {
            // Flop onto the back, legs stiff in the air, tongue lolling,
            // crosses for eyes... one peeks, then up it pops.
            let t = ck.timer;
            let end = ck.dur.max(1.0);
            let k = smoothstep(0.04, 0.32, t) * (1.0 - smoothstep(end - 0.45, end - 0.12, t));
            let mut dead = p;
            play_dead(&mut dead, time, t > end - 1.1 && t < end - 0.55);
            p = Pose::mix(&p, &dead, k);
            flop(&mut p, k);
            standing = false;
            grounded = k < 0.5;
            pantable = false;
        }
        S::RollOver => {
            // Down, over onto the back, on over to the other side and up.
            let u = ck.u();
            let base = p;
            let mut lie = p;
            sphinx(&mut lie);
            lie.eyes = Eyes::Happy;
            lie.head_ang = 0.1;
            lie.head = head_at(v2(33.0, -15.0), 0.1);
            let mut up = p;
            belly(&mut up, d, time);
            p = if u < 0.21 {
                Pose::mix(&base, &lie, smoothstep(0.0, 0.2, u))
            } else if u < 0.5 {
                Pose::mix(&lie, &up, smoothstep(0.22, 0.45, u))
            } else if u < 0.84 {
                Pose::mix(&up, &lie, smoothstep(0.6, 0.82, u))
            } else {
                Pose::mix(&lie, &base, smoothstep(0.85, 1.0, u))
            };
            let over = smoothstep(0.22, 0.45, u) * (1.0 - smoothstep(0.6, 0.82, u));
            flop(&mut p, over);
            standing = false;
            grounded = !(0.3..0.75).contains(&u);
            pantable = false;
        }
        S::Spin => {
            // Two quick turns on the spot with little hops.
            let ph = ck.u() * TAU * 2.0;
            let c = ph.cos();
            p.sx = c.signum() * c.abs().max(0.22);
            p.off.y = -2.5 * (ph * 2.0).sin().abs();
            p.eyes = Eyes::Happy;
            p.jaw = 0.45;
            p.tongue = 0.8;
            p.ear_flap = (ph * 2.0).sin() * 0.4;
            p.tail_up = 0.8;
            p.tail_amp = 0.7;
            p.tail_whirl = 0.6;
            for i in 0..4 {
                let (f, fl) = foot_cycle(time * 3.0 + [0.0, 0.5, 0.5, 0.0][i], 0.5, 2.5, 3.0);
                p.feet[i] = FEET[i] + f;
                p.flat[i] = fl;
            }
        }
        S::Grumpy => {
            // Head up off the paws, eyes half shut, ears back: not amused.
            lie_down(&mut p, time);
            let up = smoothstep(0.0, 0.35, ck.timer);
            p.head_ang = lerp(p.head_ang, -0.08, up);
            p.head = p.head.lerp(v2(10.0, -21.0), up);
            p.eyes = if up > 0.5 { Eyes::Lidded } else { Eyes::Closed };
            p.brow = -up;
            p.ear -= 0.7 * up;
            let huff = smoothstep(0.45, 0.5, ck.timer) * (1.0 - smoothstep(0.55, 0.8, ck.timer));
            p.head_ang -= 0.12 * huff;
            p.thick *= 1.0 + 0.04 * huff;
            standing = false;
            pantable = false;
        }
        S::Roll => {
            let wig = (time * 5.5).sin();
            p.rot = PI + wig * 0.16;
            p.piv = v2(2.0, -15.0);
            p.off = v2(0.0, 0.0);
            p.head = v2(21.0, -12.0);
            p.head_ang = -0.25 + wig * 0.1;
            p.eyes = Eyes::Happy;
            p.jaw = 0.5;
            p.tongue = 1.0;
            p.tongue_swing = -0.5;
            p.ear_rot = 1.1;
            p.tail_up = 0.1;
            p.tail_amp = 0.5;
            for i in 0..4 {
                let ph = time * 11.0 + [0.0, 1.9, 0.8, 2.7][i];
                let r = if i < 2 { p.hip } else { p.sho };
                p.feet[i] = r + p.root[i] + v2(ph.sin() * 3.5 + if i < 2 { -2.0 } else { 2.5 }, 12.5 + ph.cos() * 2.0);
                p.flat[i] = 0.0;
            }
            standing = false;
            grounded = false;
        }
        S::Shake => {
            let wob = (time * 42.0).sin();
            p.rot = wob * 0.07;
            p.piv = v2(0.0, -20.0);
            p.arch += wob * 2.6;
            p.head_ang = -0.08 - wob * 0.22;
            p.ear_flap = (time * 42.0 + 1.2).sin() * 0.9;
            p.eyes = Eyes::Squeeze;
            p.jaw = 0.25;
            p.tongue = 0.6;
            p.tongue_swing = (time * 42.0 + 2.0).sin() * 0.9;
            p.tail_amp = 0.5;
            p.tag_swing = wob * 1.2;
            p.feet[0].x -= 2.0;
            p.feet[1].x -= 1.5;
            p.feet[2].x += 2.0;
            p.feet[3].x += 1.5;
            pantable = false;
        }
        S::Catch => {
            let h = (d.hop / sb / 14.0).clamp(0.0, 1.0);
            p.head_ang = -0.55;
            p.head = NECK + v2(-1.0, -0.5);
            p.jaw = 0.75 * (time * 9.0).sin().max(0.0);
            p.ear += 0.4;
            p.eyes = Eyes::Wide;
            p.brow = 1.0;
            p.tail_up = 0.8;
            p.feet[2] = FEET[2].lerp(p.sho + v2(5.0, 11.0), h);
            p.feet[3] = FEET[3].lerp(p.sho + v2(7.0, 10.0), h);
            p.feet[0] = FEET[0].lerp(p.hip + v2(-3.0, 15.0), h);
            p.feet[1] = FEET[1].lerp(p.hip + v2(-1.0, 15.0), h);
            for f in p.flat.iter_mut() {
                *f = 1.0 - h;
            }
            p.sho.y -= 2.0 * h;
            pantable = false;
        }
        S::Jump | S::Fall | S::Pounce => {
            let vy = d.vel.y / d.scale.max(0.01);
            let pitch = (d.vel.y).atan2(d.vel.x.abs() + 220.0 * d.scale).clamp(-0.7, 0.7);
            p.rot = pitch * 0.6;
            p.piv = v2(0.0, -18.0);
            let r = smoothstep(-280.0, 280.0, vy);
            let l = d.legs_out.clamp(0.0, 1.0);
            let rise = [v2(-11.0, 12.5), v2(-9.0, 13.0), v2(7.5, 9.0), v2(9.0, 8.5)];
            let fall = [v2(4.0, 12.0), v2(5.5, 11.5), v2(5.5, 16.0), v2(7.5, 15.5)];
            for i in 0..4 {
                let base = if i < 2 { p.hip } else { p.sho };
                let air = base + rise[i].lerp(fall[i], r);
                p.feet[i] = FEET[i].lerp(air, l);
                p.flat[i] = 1.0 - l;
            }
            p.hip.x -= 1.5 * (1.0 - r);
            p.sho.x += 1.5 * (1.0 - r);
            p.ear += -0.4 * (1.0 - r) + 0.5 * r;
            p.tail_up = 0.3 + 0.4 * r;
            p.tail_amp *= 0.5;
            p.eyes = Eyes::Wide;
            if ck.st == S::Pounce {
                p.feet[2] = FEET[2].lerp(p.sho + v2(9.5, 7.5), l);
                p.feet[3] = FEET[3].lerp(p.sho + v2(11.0, 7.0), l);
                p.head_ang = 0.22;
                p.jaw = if d.carrying == Carry::None { 0.6 } else { 0.28 };
                p.brow = 1.0;
                p.ear += 0.5;
            } else if d.carrying == Carry::Carrot {
                p.jaw = 0.15;
            } else {
                p.jaw = 0.15 + 0.3 * r;
            }
            standing = false;
            grounded = false;
            pantable = false;
        }
        S::Held => {
            p.rot = (time * 2.3).sin() * 0.14;
            p.piv = v2(0.0, -18.6);
            p.hip = v2(-12.0, -14.0);
            p.sho = v2(11.0, -14.5);
            p.arch = -3.5;
            p.belly = 1.5;
            for i in 0..4 {
                let r = if i < 2 { p.hip } else { p.sho };
                let sw = (time * 3.2 + (i / 2) as f32 * 0.9 + (i % 2) as f32 * 0.3).sin() * 1.6;
                p.feet[i] = r + p.root[i] + v2(0.5 + sw, 15.6);
                p.flat[i] = 0.0;
            }
            p.head = NECK + v2(-0.5, 2.0);
            p.head_ang = 0.2 + (time * 2.3 + 1.0).sin() * 0.1;
            p.eyes = Eyes::Wide;
            p.brow = 0.8;
            p.jaw = 0.25;
            p.tongue = 0.5;
            p.ear += 0.15;
            p.tail_up = -0.15;
            p.tail_curl = 0.12;
            standing = false;
            grounded = false;
            pantable = false;
        }
        S::PlayBow => {
            let bounce = (time * 9.0).sin();
            p.hip = v2(-13.0, -17.0 + bounce * 0.6);
            p.sho = v2(11.0, -7.8);
            p.feet[2] = v2(26.5, -0.2);
            p.feet[3] = v2(28.0, -0.3);
            p.root[3] = v2(1.5, -0.6);
            p.head_ang = -0.1 + bounce * 0.04;
            p.head = head_at(v2(38.0, -24.0), -0.1);
            p.jaw = 0.45;
            p.tongue = 0.7;
            p.eyes = Eyes::Wide;
            p.brow = 0.6;
            p.ear += 0.5;
            p.tail_up = 0.95;
            p.tail_amp = p.tail_amp.max(0.7);
            p.off.x = bounce * 0.3;
        }
        S::ChaseTail => {
            let ph = time * 7.0;
            p.sx = ph.cos().signum() * ph.cos().abs().max(0.22);
            p.hip = v2(-10.0, -16.0);
            p.sho = v2(9.0, -16.5);
            p.arch = 4.0;
            p.head_sx = -1.0;
            p.head = v2(8.0, -30.0);
            p.head_ang = -0.45;
            p.jaw = 0.55;
            p.tongue = 0.3;
            p.eyes = Eyes::Wide;
            p.tail_up = 0.75;
            p.tail_curl = -0.02;
            p.tail_amp = 0.55;
            let c = time * 2.4;
            for i in 0..4 {
                let (f, fl) = foot_cycle(c + [0.0, 0.5, 0.5, 0.0][i], 0.5, 3.0, 3.2);
                p.feet[i] = FEET[i] + v2(if i < 2 { 3.0 } else { -2.5 }, 0.0) + f;
                p.flat[i] = fl;
            }
        }
        S::Dive => dive(&mut p, ck, time),
        S::Stretch => {
            let t = if ck.dur > 0.3 { (ck.timer / ck.dur).clamp(0.0, 1.0) } else { (time * 0.4).fract() };
            let a = smoothstep(0.0, 0.2, t) * (1.0 - smoothstep(0.45, 0.6, t));
            let b = smoothstep(0.55, 0.7, t) * (1.0 - smoothstep(0.9, 1.0, t));
            p.sho = SHO.lerp(v2(12.0, -6.5), a).lerp(v2(15.0, -18.0), b);
            p.hip = HIP.lerp(v2(-12.5, -11.5), b);
            p.feet[2] = FEET[2].lerp(v2(29.0, -0.2), a).lerp(v2(17.0, 0.0), b);
            p.feet[3] = FEET[3].lerp(v2(30.5, -0.3), a).lerp(v2(19.0, 0.0), b);
            p.feet[0] = FEET[0].lerp(v2(-27.5, -0.2), b);
            p.feet[1] = FEET[1].lerp(v2(-26.0, -0.3), b);
            let yawn = a * smoothstep(0.12, 0.25, t) * (1.0 - smoothstep(0.38, 0.5, t));
            p.jaw = yawn;
            p.tongue = 0.3 * yawn;
            p.head_ang = -0.3 * a - 0.15 * b - 0.2 * yawn;
            p.head = NECK.lerp(head_at(v2(38.0, -22.0), -0.3), a).lerp(NECK + v2(3.0, 0.5), b);
            p.eyes = if a > 0.3 || b > 0.3 { Eyes::Closed } else { Eyes::Open };
            p.ear -= 0.3 * (a + b);
            p.tail_up = 0.45 + 0.3 * a;
            p.tail_amp = 0.15;
            pantable = false;
        }
        S::Dig => {
            p.hip = v2(-13.0, -17.2);
            p.sho = v2(13.0, -11.0);
            let ph = time * 22.0;
            for (i, o) in [(2usize, 0.0f32), (3, PI)] {
                let a = ph + o;
                p.feet[i] = v2(20.0 + 6.0 * a.cos(), (-2.5 + 2.5 * a.sin()).min(0.0) - 0.2);
                p.flat[i] = 0.4;
            }
            p.feet[0].x -= 1.5;
            p.feet[1].x -= 1.0;
            p.head_ang = 0.75 + (time * 22.0).sin() * 0.03;
            p.head = v2(14.5, -19.5);
            p.ear += 0.2;
            p.tail_up = 0.75;
            p.tail_amp = p.tail_amp.max(0.45);
            p.brow = 0.5;
            pantable = false;
        }
        S::Dance => {
            // Up on the hind legs, front paws paddling, a big grin.
            let ph = time * 9.0;
            p.rot = -0.95 + ph.sin() * 0.05;
            p.piv = v2(-11.0, -9.0);
            p.hip = v2(-12.0, -14.5);
            p.sho = v2(12.0, -16.5);
            p.feet[0] = p.unrot(v2(-8.5, 0.0));
            p.feet[1] = p.unrot(v2(-6.0, 0.0));
            p.flat[0] = 0.0;
            p.flat[1] = 0.0;
            for (i, o) in [(2usize, 0.0f32), (3, PI)] {
                let a = ph + o;
                p.feet[i] = p.sho + v2(7.5 + 2.5 * a.cos(), 8.5 + 2.5 * a.sin());
                p.flat[i] = 0.0;
            }
            p.head_ang = 0.72 + ph.cos() * 0.06;
            p.head = NECK + v2(0.5, 1.0);
            p.eyes = Eyes::Happy;
            p.jaw = 0.5;
            p.tongue = 0.9;
            p.blush = 0.8;
            p.ear += 0.3;
            p.ear_flap = ph.sin() * 0.3;
            p.tail_up = -0.1;
            p.tail_amp = 0.7;
            p.tail_whirl = 0.6;
            standing = false;
            grounded = false;
        }
        S::Belly => {
            belly(&mut p, d, time);
            standing = false;
            grounded = false;
        }
        S::Snap => snap(&mut p, d, ck, time),
        S::Fidget(f) => fidget(&mut p, f, ck, time),
        S::Tumble => {
            tumble(&mut p, d, ck, time);
            standing = false;
            grounded = false;
            pantable = false;
        }
        S::Startle | S::Hurdle => {
            let h = (d.hop / sb / 16.0).clamp(0.0, 1.0);
            if ck.st == S::Startle {
                // Legs tucked, back up, eyes like saucers.
                p.feet[2] = FEET[2].lerp(p.sho + v2(6.0, 9.0), h);
                p.feet[3] = FEET[3].lerp(p.sho + v2(7.5, 8.5), h);
                p.feet[0] = FEET[0].lerp(p.hip + v2(-3.0, 11.0), h);
                p.feet[1] = FEET[1].lerp(p.hip + v2(-1.5, 11.0), h);
                p.arch += 3.5 * h;
                p.eyes = Eyes::Wide;
                p.brow = 1.0;
                p.ear += 0.8;
                p.jaw = 0.3;
                p.tail_up = 0.95;
                p.tail_amp = 0.08;
                p.head_ang = -0.15;
            } else {
                // A flying leap: front paws reaching, hind legs trailing.
                p.feet[2] = FEET[2].lerp(p.sho + v2(11.0, 6.5), h);
                p.feet[3] = FEET[3].lerp(p.sho + v2(12.5, 6.0), h);
                p.feet[0] = FEET[0].lerp(p.hip + v2(-11.0, 7.5), h);
                p.feet[1] = FEET[1].lerp(p.hip + v2(-9.5, 8.0), h);
                p.hip.x -= 1.5 * h;
                p.sho.x += 1.5 * h;
                p.eyes = Eyes::Happy;
                p.jaw = 0.45;
                p.tongue = 0.8;
                p.ear -= 0.4 * h;
                p.tail_up = 0.35;
            }
            for f in p.flat.iter_mut() {
                *f = 1.0 - h;
            }
            pantable = false;
        }
        _ => {}
    }

    // Shared secondary motion.
    p.ear += d.ear;
    p.head_ang += d.look - d.tilt * 0.4;
    if standing {
        p.hip.y -= d.lean * 10.0;
        p.sho.y += d.lean * 10.0;
    }
    if let Some(sk) = d.sky {
        if grounded && !matches!(ck.st, S::Sleep | S::Roll | S::Grumpy) {
            // On the invisible stairs: each paw on its own step, the body
            // along the slope.
            let wx = |lx: f32| d.pos.x + d.face * lx * sb;
            let base = d.pos.y;
            for f in p.feet.iter_mut() {
                f.y += (sk.step_at(wx(f.x)) - base) / sb;
            }
            let dh = (sk.ramp(wx(p.hip.x)) - base) / sb;
            let ds = (sk.ramp(wx(p.sho.x)) - base) / sb;
            p.hip.y += dh;
            p.sho.y += ds;
            p.head.y += ds;
        }
    }
    if k.kind == DogCoat::Corgi && grounded {
        // Short legs: the body sits lower, the head stays where it was.
        if p.hip.y < -10.0 {
            p.hip.y += 3.0;
        }
        if p.sho.y < -10.0 {
            p.sho.y += 3.0;
        }
        p.thick *= 1.12;
    }
    if d.carrying == Carry::Cursor {
        p.jaw = p.jaw.max(0.28);
        p.tongue = 0.0;
        pantable = false;
    } else if d.carrying == Carry::Carrot {
        p.jaw = p.jaw.clamp(0.12, 0.2);
        p.tongue = 0.0;
        pantable = false;
    }
    if let Some((t, _)) = d.toy {
        // Jaws round the toy (chewing works them a little more).
        let open = match t {
            Toy::Ball => 0.55,
            Toy::Squeaky => 0.5,
            Toy::Frisbee => 0.28,
            Toy::Bone | Toy::Stick => 0.22,
        };
        p.jaw = open + if matches!(ck.st, S::Chew(_)) { 0.12 * (time * 9.0).sin().max(0.0) } else { 0.0 };
        p.tongue = 0.0;
        pantable = false;
    }
    let pant = smoothstep(0.1, 0.5, d.pant);
    if pantable && pant > 0.0 {
        let huff = (time * 15.0).sin();
        p.jaw = p.jaw.max(0.42 * pant + 0.06 * huff * pant);
        p.tongue = p.tongue.max(0.95 * pant);
        if !is_moving_state(ck.st) {
            p.breathe = lerp(p.breathe, huff * 0.5, pant);
        }
    }
    if d.blink > 0.0 && matches!(p.eyes, Eyes::Open | Eyes::Wide) {
        p.eyes = Eyes::Closed;
    }
    if d.hearts > 0.3 && matches!(p.eyes, Eyes::Open) {
        p.eyes = Eyes::Happy;
    }
    p
}

/// Turning over onto the back (`k` 0 → 1): the body keeps some thickness
/// as it flips and lifts and leans into the roll.
fn flop(p: &mut Pose, k: f32) {
    let mid = (PI * k).sin();
    p.sy = if p.sy < 0.0 { -1.0 } else { 1.0 } * p.sy.abs().max(0.38);
    p.rot += 0.35 * mid;
    p.off.y -= 4.0 * mid;
}

/// Lying on its belly, head up, front paws stretched out ahead.
fn sphinx(p: &mut Pose) {
    p.hip = v2(-10.0, -7.5);
    p.sho = v2(9.0, -7.0);
    p.arch = 2.0;
    p.root = [v2(2.0, -2.0), v2(3.5, -2.4), Vec2::ZERO, v2(1.5, -0.4)];
    p.feet = [v2(-1.0, -0.4), v2(1.0, -0.4), v2(24.0, -0.4), v2(25.5, -0.6)];
    p.tail_up = 0.15;
    p.tail_curl = 0.02;
}

/// Playing dead: on its back with the legs stiff in the air, tongue out
/// of the side of the mouth and crosses for eyes (one peeks).
fn play_dead(p: &mut Pose, time: f32, peek: bool) {
    p.sy = -1.0;
    p.piv = v2(0.0, -15.5);
    p.rot = 0.0;
    p.off = Vec2::ZERO;
    p.arch = -1.0;
    p.belly = 1.4;
    for i in 0..4 {
        let r = if i < 2 { p.hip } else { p.sho };
        let splay = [-2.0, -0.5, 2.5, 4.0][i];
        p.feet[i] = r + p.root[i] + v2(splay, 16.6);
        p.flat[i] = 0.0;
    }
    p.head_ang = 0.3;
    p.head = head_at(v2(40.0, -14.5), 0.3);
    p.eyes = if peek { Eyes::Open } else { Eyes::Dead };
    p.brow = 0.0;
    p.jaw = 0.4;
    p.tongue = 1.0;
    p.tongue_swing = 1.7 + (time * 1.3).sin() * 0.05;
    p.ear_rot = 1.0;
    p.tail_up = -0.25;
    p.tail_curl = 0.0;
    p.tail_amp = 0.02;
    p.blush = 0.0;
}

fn sit(p: &mut Pose) {
    p.hip = v2(-7.5, -3.0);
    p.sho = v2(10.5, -16.2);
    p.root[0] = v2(3.0, -5.5);
    p.root[1] = v2(4.5, -5.8);
    p.feet = [v2(3.5, 0.0), v2(5.5, 0.0), v2(11.0, 0.0), v2(13.5, 0.0)];
    p.head_ang = -0.3;
    p.head = head_at(v2(27.0, -40.0), -0.3);
    p.tail_up = 0.72;
    p.tail_curl = -0.1;
    p.tail_amp *= 0.8;
}

/// Curled up, chin on the paws.
fn lie_down(p: &mut Pose, time: f32) {
    p.thick = 0.9 * (1.0 + (time * 1.6).sin() * 0.035);
    p.breathe = 0.0;
    p.arch = 3.0;
    p.hip = v2(-10.0, -7.5);
    p.sho = v2(8.5, -4.8);
    p.root = [v2(2.0, -2.0), v2(3.5, -2.4), Vec2::ZERO, v2(1.5, -0.4)];
    p.feet = [v2(-1.0, -0.4), v2(1.0, -0.4), v2(26.0, -0.4), v2(27.5, -0.6)];
    p.head_ang = 0.12 + (time * 1.6).sin() * 0.012;
    p.head = v2(27.5, -2.6) - hp(34.5, -31.0).rotated(p.head_ang);
    p.eyes = Eyes::Closed;
    p.ear -= 0.15;
    p.tail_front = true;
    p.tail_up = -1.35;
    p.tail_curl = -0.37;
    p.tail_amp = 0.03;
    p.tail_len = 1.1;
}

/// Rolled onto its back for a belly rub: the rig is mirrored top to bottom
/// about the middle of the body, so the back lies on the ground and the
/// paws are in the air.
fn belly(p: &mut Pose, d: &Dog, time: f32) {
    let wig = (time * 6.0).sin();
    p.sy = -1.0;
    p.piv = v2(0.0, -15.5);
    p.rot = wig * 0.05;
    p.off.x = wig * 0.6;
    p.arch = -1.0;
    p.belly = 1.6;
    for i in 0..4 {
        let ph = time * 4.0 + [0.0, 1.9, 0.8, 2.7][i];
        let r = if i < 2 { p.hip } else { p.sho };
        p.feet[i] = r + p.root[i] + v2(if i < 2 { 3.5 } else { 4.5 } + ph.sin() * 1.8, 13.0 + ph.cos() * 1.5);
        p.flat[i] = 0.0;
    }
    // The scratch reflex: a hind leg kicks like mad.
    let kick = d.kick.clamp(0.0, 1.0);
    if kick > 0.0 {
        let ph = time * 38.0;
        p.feet[0] += v2(ph.sin() * 4.0, -ph.cos().abs() * 3.0) * kick;
    }
    // Head thrown back on the floor, face upside down, tongue out.
    p.head_ang = 0.1 + wig * 0.05;
    p.head = head_at(v2(40.0, -15.5), p.head_ang);
    p.eyes = Eyes::Happy;
    p.jaw = 0.45;
    p.tongue = 1.0;
    p.tongue_swing = -1.2;
    p.blush = 1.0;
    p.ear_rot = 0.9;
    p.tail_up = 0.05;
    p.tail_amp = 0.8;
}

/// A playful snap at the pointer: crouch and aim, lunge with the jaws wide,
/// clap them shut, then a pleased grin.
fn snap(p: &mut Pose, d: &Dog, ck: Clock, time: f32) {
    let t = ck.timer;
    let aim = smoothstep(0.0, SNAP_AIM, t) * (1.0 - smoothstep(SNAP_BITE + 0.1, SNAP_TIME, t));
    let lunge = smoothstep(SNAP_AIM - 0.04, SNAP_BITE, t) * (1.0 - smoothstep(SNAP_BITE + 0.05, SNAP_BITE + 0.35, t));
    let g = d.gaze;
    let ga = g.y.atan2(g.x.max(0.25)).clamp(-0.7, 0.8);
    p.sho.y += 5.5 * aim;
    p.sho.x += 1.0 * aim;
    p.hip.y -= 1.5 * aim;
    p.feet[2].x += 2.5 * aim;
    p.feet[3].x += 2.5 * aim;
    // A wiggle of the rear end before it lunges.
    p.hip.x += (time * 22.0).sin() * aim * (1.0 - lunge) * 0.8;
    p.off.x = 7.0 * lunge;
    p.head = NECK + v2(2.0 + 4.0 * lunge, 5.0 * aim - 2.5 * lunge);
    p.head_ang = (ga * 0.8 + 0.1) * aim;
    let open = smoothstep(SNAP_AIM, SNAP_BITE - 0.02, t) * (1.0 - smoothstep(SNAP_BITE - 0.02, SNAP_BITE + 0.03, t));
    let grin = smoothstep(SNAP_BITE + 0.12, SNAP_BITE + 0.3, t) * 0.4;
    p.jaw = open.max(grin);
    p.tongue = grin * 1.2;
    p.eyes = if t > SNAP_BITE + 0.08 && t < SNAP_BITE + 0.35 { Eyes::Happy } else { Eyes::Wide };
    p.brow = aim;
    p.ear += 0.5 * aim;
    p.tail_up = lerp(0.55, 0.85, aim);
    p.tail_amp = if t < SNAP_AIM { 0.12 } else { p.tail_amp.max(0.6) };
}

/// The little things it does while standing about.
fn fidget(p: &mut Pose, f: Fidget, ck: Clock, time: f32) {
    let u = ck.u();
    match f {
        Fidget::Shift => {
            let sway = (TAU * u).sin();
            p.hip.x += 1.2 * sway;
            p.off.x = 0.5 * sway;
            let lift = smoothstep(0.25, 0.4, u) * (1.0 - smoothstep(0.45, 0.6, u));
            p.feet[0] += v2(1.5 * smoothstep(0.25, 0.6, u), -2.5 * lift);
            p.flat[0] = 1.0 - lift;
            let lift2 = smoothstep(0.55, 0.7, u) * (1.0 - smoothstep(0.75, 0.9, u));
            p.feet[3] += v2(-smoothstep(0.55, 0.9, u), -2.0 * lift2);
            p.flat[3] = 1.0 - lift2;
            p.head_ang += 0.05 * (PI * u).sin();
        }
        Fidget::SniffAir => {
            let up = smoothstep(0.0, 0.2, u) * (1.0 - smoothstep(0.85, 1.0, u));
            let twitch = if (time * 2.7).fract() < 0.55 { (time * 46.0).sin() * 0.035 } else { 0.0 };
            p.head = NECK + v2(0.5, -1.5) * up;
            p.head_ang = (-0.5 + twitch) * up;
            p.ear += 0.35 * up;
            p.eyes = if (0.3..0.7).contains(&u) { Eyes::Closed } else { Eyes::Open };
            p.jaw = 0.04;
        }
        Fidget::LookAround => {
            // Over the shoulder (the head turns), then a look up.
            let back = smoothstep(0.08, 0.22, u) * (1.0 - smoothstep(0.46, 0.6, u));
            let upw = smoothstep(0.62, 0.72, u) * (1.0 - smoothstep(0.88, 0.98, u));
            p.head_sx = 1.0 - 2.0 * back;
            p.head = NECK + v2(-3.5 * back, 0.5 * back - 1.0 * upw);
            p.head_ang = -0.25 * back - 0.55 * upw;
            p.ear += 0.25;
            p.tail_amp *= 1.0 + back;
        }
        Fidget::Sneeze => {
            let build = smoothstep(0.0, 0.4, u) * (1.0 - smoothstep(0.4, 0.45, u));
            let jerk = smoothstep(0.4, 0.43, u) * (1.0 - smoothstep(0.5, 0.65, u));
            let shake = smoothstep(0.55, 0.6, u) * (1.0 - smoothstep(0.85, 1.0, u));
            p.head_ang = -0.45 * build + 0.55 * jerk + (time * 32.0).sin() * 0.16 * shake;
            p.head = NECK + v2(0.0, -1.2 * build + 3.0 * jerk);
            p.sho.y += 1.8 * jerk;
            p.eyes = if build > 0.3 || jerk > 0.1 { Eyes::Squeeze } else { Eyes::Open };
            p.jaw = 0.18 * build + 0.35 * jerk;
            p.ear_flap = 0.8 * jerk + (time * 32.0).sin() * 0.5 * shake;
        }
        Fidget::PawLift => {
            let l = smoothstep(0.1, 0.25, u) * (1.0 - smoothstep(0.75, 0.9, u));
            p.feet[2] = FEET[2].lerp(p.sho + v2(8.5, 9.5), l) + v2(0.0, (time * 3.0).sin() * 0.6 * l);
            p.flat[2] = 1.0 - l;
            p.sho.y -= 0.8 * l;
            p.hip.y += 0.4 * l;
            p.head_ang -= 0.1 * l;
            p.brow = 0.6 * l;
            p.ear += 0.3 * l;
        }
        Fidget::Yawn => {
            let y = smoothstep(0.1, 0.35, u) * (1.0 - smoothstep(0.65, 0.85, u));
            p.jaw = y;
            p.tongue = 0.45 * y;
            p.tongue_swing = -0.3 * y;
            p.head_ang = -0.4 * y;
            p.head = NECK + v2(-0.5, -1.0) * y;
            p.eyes = if y > 0.3 { Eyes::Closed } else { Eyes::Open };
            p.ear -= 0.35 * y;
            p.sho.y += 0.6 * y;
        }
    }
}

/// Bowled over by a snowball: head over heels, lying there seeing stars,
/// then the rest of the way round and back on its feet.
fn tumble(p: &mut Pose, d: &Dog, ck: Clock, time: f32) {
    let t = ck.timer;
    let roll = smoothstep(0.0, 0.3, t);
    let back = smoothstep(1.0, 1.4, t);
    let k = roll * (1.0 - back);
    let sp = if d.spin < 0.0 { -1.0 } else { 1.0 };
    p.piv = v2(2.0, -15.0);
    p.rot = sp * PI * (roll + back);
    p.off.y = -9.0 * (PI * roll).sin() * (1.0 - back) - 7.0 * (PI * back).sin();
    p.thick = 1.0 - 0.08 * k;
    p.head = NECK.lerp(v2(21.0, -12.0), k);
    p.head_ang = -0.25 * k;
    for i in 0..4 {
        let r = if i < 2 { p.hip } else { p.sho };
        let tw = (time * 20.0 + i as f32 * 1.7).sin();
        let splay = v2(if i < 2 { -3.5 } else { 4.0 } + tw * 0.8, 12.5 + tw * 0.6);
        p.feet[i] = FEET[i].lerp(r + p.root[i] + splay, k.max(roll * 0.8));
        p.flat[i] = 1.0 - k;
    }
    p.eyes = if (0.25..1.15).contains(&t) { Eyes::Dizzy } else { Eyes::Squeeze };
    p.jaw = 0.4 * k;
    p.tongue = 0.9 * k;
    p.tongue_swing = 1.2;
    p.ear_rot = 1.0 * k;
    p.tail_amp = 0.1;
    p.tail_up = lerp(p.tail_up, 0.1, k);
}

fn dive(p: &mut Pose, ck: Clock, time: f32) {
    let t = if ck.dur > 0.3 { (ck.timer / ck.dur).clamp(0.0, 1.0) } else { 0.6 };
    p.piv = v2(0.0, -18.0);
    let deep = v2(10.0, 12.5);
    let ang = 1.25;
    p.ear += 0.4;
    p.tail_up = 0.7;
    p.tail_amp = p.tail_amp.max(0.6);
    if t < 0.15 {
        // Crouch, eyes on the spot.
        let k = smoothstep(0.0, 0.15, t);
        p.hip.y += 1.5 * k;
        p.sho.y += 4.0 * k;
        p.head_ang = 0.3 * k;
        p.head.y += 3.0 * k;
        p.brow = 1.0;
        p.eyes = Eyes::Wide;
        p.tail_amp *= 0.3;
    } else if t < 0.38 {
        // The leap: up and over, nose first.
        let k = (t - 0.15) / 0.23;
        let e = smoothstep(0.0, 1.0, k);
        p.off = v2(deep.x * e, -16.0 * (PI * k * 0.92).sin() + deep.y * smoothstep(0.6, 1.0, k));
        p.rot = ang * e;
        p.feet[2] = FEET[2].lerp(p.sho + v2(9.0, 8.0), smoothstep(0.0, 0.3, k));
        p.feet[3] = FEET[3].lerp(p.sho + v2(10.5, 7.5), smoothstep(0.0, 0.3, k));
        p.feet[0] = FEET[0].lerp(p.hip + v2(-10.0, 13.0), smoothstep(0.0, 0.3, k));
        p.feet[1] = FEET[1].lerp(p.hip + v2(-8.0, 13.5), smoothstep(0.0, 0.3, k));
        p.flat = [0.0; 4];
        p.eyes = Eyes::Wide;
        p.jaw = 0.4;
        p.clip = k > 0.5;
    } else if t < 0.86 {
        // Stuck head-first in the snow, hind legs paddling.
        p.off = deep;
        p.rot = ang + (time * 9.0).sin() * 0.07;
        for i in 0..2 {
            let ph = time * 15.0 + i as f32 * PI;
            p.feet[i] = p.hip + p.root[i] + v2(-3.0 + ph.sin() * 4.0, 13.0 + ph.cos() * 2.0);
            p.flat[i] = 0.0;
        }
        p.feet[2] = p.sho + v2(6.0, 10.0);
        p.feet[3] = p.sho + v2(7.0, 10.0);
        p.clip = true;
    } else {
        // Pop back out.
        let k = smoothstep(0.86, 1.0, t);
        p.off = deep * (1.0 - k);
        p.rot = ang * (1.0 - k);
        for i in 0..4 {
            let base = if i < 2 { p.hip + v2(-2.0, 15.0) } else { p.sho + v2(3.0, 15.0) };
            p.feet[i] = base.lerp(FEET[i], k);
            p.flat[i] = k;
        }
        p.eyes = if k < 0.5 { Eyes::Squeeze } else { Eyes::Open };
        p.clip = k < 0.5;
    }
}

// ---------------------------------------------------------------------------
// Drawing helpers
// ---------------------------------------------------------------------------

struct Pen<'a> {
    c: &'a mut dyn Canvas,
    a: f32,
    path: Path,
}

impl Pen<'_> {
    fn paint(&self, col: Color) -> Paint {
        Paint::Solid(col.mul_alpha(self.a))
    }
    fn fill(&mut self, pts: &[Vec2], col: Color) {
        self.path.clear();
        self.path.polygon(pts);
        let p = self.paint(col);
        self.c.fill_path(&self.path, &p);
    }
    fn fill_current(&mut self, col: Color) {
        let p = self.paint(col);
        self.c.fill_path(&self.path, &p);
    }
    fn stroke_current(&mut self, w: f32, col: Color) {
        let p = self.paint(col);
        self.c.stroke_path(&self.path, w, &p);
    }
    fn polyline(&mut self, pts: &[Vec2], w: f32, col: Color) {
        self.path.clear();
        self.path.move_to(pts[0]);
        for q in &pts[1..] {
            self.path.line_to(*q);
        }
        self.stroke_current(w, col);
    }
    fn outline(&mut self, pts: &[Vec2], w: f32, col: Color) {
        self.path.clear();
        self.path.polygon(pts);
        self.stroke_current(w, col);
    }
}

/// `x` kept at least `m` away from zero (a scale that never collapses).
fn signed_min(x: f32, m: f32) -> f32 {
    if x < 0.0 {
        x.min(-m)
    } else {
        x.max(m)
    }
}

fn rot_about(p: Vec2, c: Vec2, a: f32) -> Vec2 {
    c + (p - c).rotated(a)
}

fn ngon(c: Vec2, rx: f32, ry: f32, n: usize, phase: f32, out: &mut [Vec2]) {
    for (i, q) in out.iter_mut().enumerate().take(n) {
        let a = phase + i as f32 * TAU / n as f32;
        *q = c + v2(a.cos() * rx, a.sin() * ry);
    }
}

/// Two-bone IK: the middle joint bends towards +x for `bend` > 0 when the
/// leg points down.
fn ik(root: Vec2, target: Vec2, a: f32, b: f32, bend: f32) -> (Vec2, Vec2) {
    let d = target - root;
    let len = d.len();
    let dir = if len > 1e-4 { d * (1.0 / len) } else { v2(0.0, 1.0) };
    let dist = len.clamp((a - b).abs() + 0.05, a + b - 0.01);
    let cos_a = ((a * a + dist * dist - b * b) / (2.0 * a * dist)).clamp(-1.0, 1.0);
    let joint = root + dir.rotated(-bend * cos_a.acos()) * a;
    (joint, root + dir * dist)
}

struct LegLook {
    upper: Color,
    lower: Color,
    shade: Color,
    paw: Color,
    edge: Option<Color>,
    w: [f32; 3],
}

fn leg(pen: &mut Pen, root: Vec2, joint: Vec2, foot: Vec2, flat: f32, l: &LegLook) {
    let u1 = (joint - root).normalized();
    let u2 = (foot - joint).normalized();
    let p1 = u1.perp();
    let p2 = u2.perp();
    let [w0, w1, w2] = l.w;
    let upper = [
        root - u1 * (w0 * 0.4) + p1 * (w0 * 0.3),
        root + p1 * (w0 * 0.5),
        joint + u1 * (w1 * 0.3) + p1 * (w1 * 0.5),
        joint + u1 * (w1 * 0.3) - p1 * (w1 * 0.5),
        root - p1 * (w0 * 0.5),
        root - u1 * (w0 * 0.4) - p1 * (w0 * 0.3),
    ];
    pen.fill(&upper, l.upper);
    let top = joint - u2 * (w1 * 0.35);
    let lower = [top + p2 * (w1 * 0.5), foot + p2 * (w2 * 0.5), foot - p2 * (w2 * 0.5), top - p2 * (w1 * 0.5)];
    pen.fill(&lower, l.lower);
    pen.fill(&[top + p2 * (w1 * 0.5), foot + p2 * (w2 * 0.5), foot + p2 * (w2 * 0.05), top + p2 * (w1 * 0.02)], l.shade);
    // Paw: flat on the ground when planted, following the leg in the air.
    let seg = u2.y.atan2(u2.x) - PI * 0.5;
    let ang = seg * (1.0 - flat.clamp(0.0, 1.0));
    let pts = [v2(-2.3, -2.5), v2(1.0, -3.0), v2(3.4, -2.1), v2(4.5, -0.6), v2(3.9, 0.3), v2(-2.2, 0.3), v2(-2.9, -1.0)];
    let paw = pts.map(|q| foot + q.rotated(ang));
    pen.fill(&paw, l.paw);
    if let Some(e) = l.edge {
        pen.path.clear();
        pen.path.move_to(root + p1 * (w0 * 0.5)).line_to(joint + p1 * (w1 * 0.5)).line_to(foot + p2 * (w2 * 0.5));
        pen.path.move_to(root - p1 * (w0 * 0.5)).line_to(joint - p1 * (w1 * 0.5)).line_to(foot - p2 * (w2 * 0.5));
        pen.path.polygon(&paw);
        pen.stroke_current(0.55, e.with_alpha(0.45));
    }
}

#[derive(Clone, Copy)]
struct Torso {
    pts: [Vec2; 12],
    u: Vec2,
    n: Vec2,
}

impl Torso {
    fn new(p: &Pose) -> Torso {
        let d = p.sho - p.hip;
        let len = d.len().max(1.0);
        let u = d * (1.0 / len);
        let n = v2(u.y, -u.x);
        let k = p.thick;
        let b = p.breathe;
        let at = |o: Vec2, t: f32, h: f32| o + u * t + n * h;
        let mid = |f: f32, h: f32| p.hip.lerp(p.sho, f) + n * h;
        let pts = [
            at(p.hip, -3.0, 12.5 * k + b * 0.4),
            mid(0.5, (13.0 + p.arch) * k + b),
            at(p.sho, -2.0, 14.0 * k + b * 0.6),
            at(p.sho, 8.5, 6.0 * k + b * 0.5),
            at(p.sho, 7.0, -2.0 * k),
            at(p.sho, 1.0, -4.5 * k - b * 0.3),
            mid(0.45, (-3.5 + p.belly) * k - b * 0.5),
            at(p.hip, 6.0, -2.0 * k),
            at(p.hip, 1.0, -4.0 * k),
            at(p.hip, -7.0, 1.0 * k),
            at(p.hip, -8.5, 6.0 * k),
            at(p.hip, -6.0, 9.8 * k),
        ];
        Torso { pts, u, n }
    }
    fn at(&self, o: Vec2, t: f32, h: f32) -> Vec2 {
        o + self.u * t + self.n * h
    }
}

fn tail(pen: &mut Pen, k: &Coat, base: Vec2, body_ang: f32, p: &Pose, wag: f32) {
    let (len, width, feather) = match k.kind {
        DogCoat::Golden => (22.0, 2.9, true),
        DogCoat::Black => (20.0, 2.8, false),
        DogCoat::Husky => (21.0, 3.6, true),
        DogCoat::Dalmatian => (21.0, 2.0, false),
        DogCoat::Corgi => (11.0, 3.2, true),
    };
    let (up, curl) = if k.kind == DogCoat::Husky && p.tail_up > 0.3 { (p.tail_up + 0.4, p.tail_curl + 0.3) } else { (p.tail_up, p.tail_curl) };
    let len = len * p.tail_len;
    let segs = [0.2, 0.19, 0.17, 0.16, 0.15, 0.13];
    let half = [1.0, 0.95, 0.85, 0.72, 0.56, 0.36, 0.08];
    let mut pts = [Vec2::ZERO; 7];
    let mut dirs = [Vec2::ZERO; 7];
    pts[0] = base;
    let mut ang = PI + up + body_ang + p.tail_whirl * 0.35 * wag.cos();
    for i in 0..6 {
        ang += curl + p.tail_amp * 0.42 * (wag - i as f32 * 0.75).sin() * (0.55 + 0.1 * i as f32);
        let dir = v2(ang.cos(), ang.sin());
        dirs[i] = dir;
        pts[i + 1] = pts[i] + dir * (len * segs[i]);
    }
    dirs[6] = dirs[5];
    let mut outline = [Vec2::ZERO; 14];
    let mut under = [Vec2::ZERO; 14];
    for i in 0..7 {
        let side = if i == 0 { dirs[0].perp() } else { (dirs[i - 1] + dirs[i]).normalized().perp() };
        let fl = if feather && i % 2 == 1 && i < 6 { 1.3 } else { 1.0 };
        let w = width * half[i];
        // `side` points to the left of the tail direction, which is
        // downwards for a tail streaming back.
        outline[i] = pts[i] - side * w;
        outline[13 - i] = pts[i] + side * (w * fl);
        under[i] = pts[i] + side * (w * 0.1);
        under[13 - i] = pts[i] + side * (w * fl);
    }
    pen.fill(&outline, k.base);
    let ucol = match k.kind {
        DogCoat::Golden => k.mark.lerp(k.light, 0.4),
        DogCoat::Husky | DogCoat::Corgi => k.mark,
        _ => k.light,
    };
    pen.fill(&under, ucol);
    if k.kind == DogCoat::Dalmatian {
        let mut sp = [Vec2::ZERO; 5];
        pen.path.clear();
        for (i, r) in [(2usize, 1.1f32), (4, 0.9)] {
            ngon(pts[i], r, r * 0.9, 5, i as f32, &mut sp);
            pen.path.polygon(&sp);
        }
        pen.fill_current(Color::hex(SPOT));
    }
    pen.outline(&outline, 0.55, k.edge.with_alpha(0.4));
}

// ---------------------------------------------------------------------------
// The rig
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct HeadXf {
    o: Vec2,
    ang: f32,
    /// Horizontal scale of the head (negative: looking back).
    sx: f32,
}

impl HeadXf {
    fn at(&self, p: Vec2) -> Vec2 {
        let q = v2(p.x * self.sx, p.y);
        self.o + q.rotated(self.ang)
    }
}

fn rig(pen: &mut Pen, d: &Dog, k: &Coat, p: &Pose) {
    let t = Torso::new(p);
    let body_ang = t.u.y.atan2(t.u.x);
    let corgi = k.kind == DogCoat::Corgi;
    let lk = if corgi { 0.8 } else { 1.0 };
    let mut legs = [(Vec2::ZERO, Vec2::ZERO, Vec2::ZERO); 4];
    for (i, l) in legs.iter_mut().enumerate() {
        let hind = i < 2;
        let root = if hind { p.hip } else { p.sho } + p.root[i];
        let (a, b) = if hind { HIND_LEN } else { FORE_LEN };
        let (j, f) = ik(root, p.feet[i], a * lk, b * lk, if hind { -1.0 } else { 1.0 });
        *l = (root, j, f);
    }
    let far = k.base.darken(0.2);
    let socks = matches!(k.kind, DogCoat::Husky | DogCoat::Corgi);
    let far_look = |front: bool| LegLook {
        upper: far,
        lower: if socks { k.mark.darken(0.14) } else { far },
        shade: if socks { k.mark.darken(0.24) } else { far.darken(0.15) },
        paw: if socks { k.mark.darken(0.12) } else { k.base.darken(0.12) },
        edge: None,
        w: if front { [5.0, 3.8, 3.3] } else { [5.6, 3.6, 3.3] },
    };
    let near_look = |front: bool| LegLook {
        upper: k.base,
        lower: if socks { k.mark } else { k.base },
        shade: if socks { k.mark.darken(0.1) } else { k.dark },
        paw: if socks || k.kind == DogCoat::Dalmatian { k.mark } else { k.light },
        edge: Some(k.edge),
        w: if front { [5.4, 4.0, 3.5] } else { [6.2, 3.8, 3.5] },
    };

    let tail_base = t.pts[11];
    if !p.tail_front {
        tail(pen, k, tail_base, body_ang, p, d.wag);
    }
    for i in [1usize, 3] {
        let (r, j, f) = legs[i];
        leg(pen, r, j, f, p.flat[i], &far_look(i == 3));
    }

    // Torso.
    let tp = t.pts;
    pen.fill(&tp, k.base);
    let (hip, sho, kk) = (p.hip, p.sho, p.thick);
    let mid = |f: f32, h: f32| hip.lerp(sho, f) + t.n * h;
    let back = [tp[0], tp[1], tp[2], t.at(sho, -2.0, 10.2 * kk), mid(0.5, (9.3 + p.arch) * kk), t.at(hip, -2.0, 8.8 * kk)];
    if k.kind == DogCoat::Husky {
        pen.fill(&[tp[11], tp[0], tp[1], tp[2], t.at(sho, -3.0, 8.0 * kk), mid(0.5, (7.5 + p.arch) * kk), t.at(hip, -4.0, 6.5 * kk)], k.dark);
    } else {
        pen.fill(&back, k.light);
    }
    let belly_col = if matches!(k.kind, DogCoat::Husky | DogCoat::Corgi) { k.mark.darken(0.06) } else { k.dark };
    pen.fill(&[tp[4], tp[5], tp[6], tp[7], t.at(hip, 5.0, 1.0 * kk), mid(0.45, -0.6 * kk), t.at(sho, 1.0, -1.6 * kk), t.at(sho, 5.5, -0.4 * kk)], belly_col);
    pen.fill(&[tp[3], tp[4], t.at(sho, 4.0, -1.2 * kk), t.at(sho, 3.0, 5.4 * kk)], k.mark);
    if k.kind == DogCoat::Dalmatian {
        let mut sp = [Vec2::ZERO; 6];
        pen.path.clear();
        for (f, h, r) in [(0.12f32, 8.5f32, 2.2f32), (0.4, 10.5, 1.7), (0.68, 7.5, 2.3), (0.3, 2.5, 1.6), (0.88, 11.5, 1.4), (0.55, 3.5, 1.9), (-0.12, 4.0, 1.5)] {
            ngon(mid(f, h * kk), r, r * 0.85, 6, f * 7.0, &mut sp);
            pen.path.polygon(&sp);
        }
        pen.fill_current(Color::hex(SPOT));
    }
    // Snow on its back.
    if d.snow_on > 0.05 && d.state != DogState::Roll {
        let sn = d.snow_on.min(1.0);
        let span = 0.3 + 0.55 * sn.sqrt();
        let th = 1.2 + 3.2 * sn;
        let along = |f: f32| {
            let f = 0.5 + (f - 0.5) * span;
            if f < 0.5 {
                tp[0].lerp(tp[1], f * 2.0)
            } else {
                tp[1].lerp(tp[2], f * 2.0 - 1.0)
            }
        };
        let mut cap = [Vec2::ZERO; 10];
        let lump = [0.25, 0.85, 1.0, 0.7, 0.2];
        for i in 0..5 {
            let f = i as f32 / 4.0;
            cap[i] = along(f) - t.n * 0.6;
            cap[9 - i] = along(f) + t.n * (th * lump[i]);
        }
        pen.fill(&cap, Color::hex(0xdbe6f6));
        for i in 0..5 {
            cap[i] = along(i as f32 / 4.0) + t.n * (th * lump[i] * 0.45);
        }
        pen.fill(&cap, Color::hex(0xffffff));
    }
    pen.outline(&tp, 0.6, k.edge.with_alpha(0.45));

    // Neck.
    let hx = HeadXf { o: p.head, ang: p.head_ang, sx: signed_min(p.head_sx, 0.1) };
    let nk = [tp[2], hx.at(hp(22.0, -45.0)), hx.at(hp(20.5, -37.5)), hx.at(hp(25.0, -32.0)), tp[3]];
    pen.fill(&nk, k.base);
    pen.fill(&[nk[3], tp[3], tp[3].lerp(tp[2], 0.32), nk[3].lerp(nk[2], 0.4)], k.mark);
    pen.polyline(&[tp[2], hx.at(hp(22.0, -45.0))], 0.6, k.edge.with_alpha(0.4));

    // Near hind leg and haunch.
    if !p.leg_over {
        let (r, j, f) = legs[0];
        leg(pen, r, j, f, p.flat[0], &near_look(false));
    }
    let haunch = [t.at(hip, -7.5, 8.5 * kk), t.at(hip, 0.5, 11.0 * kk), t.at(hip, 6.5, 6.0 * kk), t.at(hip, 5.5, -1.5 * kk), t.at(hip, 0.0, -5.0 * kk), t.at(hip, -6.0, -2.5 * kk)];
    pen.fill(&haunch, k.base.darken(0.05));
    pen.fill(&[haunch[0], haunch[1], t.at(hip, 4.0, 7.2 * kk), t.at(hip, -3.5, 6.0 * kk)], k.light.lerp(k.base, 0.35));
    pen.polyline(&[haunch[1], haunch[2], haunch[3], haunch[4]], 0.55, k.edge.with_alpha(0.35));
    // Near front leg and the shoulder over it.
    let (r, j, f) = legs[2];
    leg(pen, r, j, f, p.flat[2], &near_look(true));
    let shoulder = [t.at(sho, -4.5, 8.5 * kk), t.at(sho, 3.0, 10.0 * kk), t.at(sho, 7.0, 4.0 * kk), t.at(sho, 4.5, -3.0 * kk), t.at(sho, -1.0, -3.5 * kk), t.at(sho, -5.0, 2.0 * kk)];
    pen.fill(&shoulder, k.base.lerp(k.light, 0.18));
    pen.polyline(&[shoulder[2], shoulder[3], shoulder[4]], 0.5, k.edge.with_alpha(0.3));

    // Collar and tag.
    let axis = ((nk[1] - tp[2]) + (nk[3] - tp[3])).normalized();
    let top0 = tp[2].lerp(nk[1], 0.62);
    // The bottom of the collar is square to the neck, not to the body.
    let edge = nk[3] - tp[3];
    let along = edge.dot(axis);
    let f = if along.abs() > 1e-3 { ((top0 - tp[3]).dot(axis) / along).clamp(0.2, 0.95) } else { 0.6 };
    let bot0 = tp[3].lerp(nk[3], f);
    let side = (bot0 - top0).normalized();
    let band = [top0 - axis * 1.5 - side * 0.5, top0 + axis * 1.5 - side * 0.5, bot0 + axis * 1.5 + side * 0.6, bot0 - axis * 1.5 + side * 0.6];
    pen.fill(&band, k.collar);
    pen.fill(&[band[0], band[1], band[1].lerp(band[2], 0.35), band[0].lerp(band[3], 0.35)], k.collar.lighten(0.25));
    let anchor = bot0 + side * 0.6;
    let tag_dir = v2(0.0, if p.sy < 0.0 { -1.0 } else { 1.0 }).rotated(p.tag_swing - p.rot);
    let tc = anchor + tag_dir * 2.6;
    let mut hex = [Vec2::ZERO; 6];
    ngon(tc, 1.75, 1.75, 6, p.tag_swing + PI / 6.0, &mut hex);
    pen.fill(&hex, Color::hex(0xf2c14e));
    pen.fill(&[hex[3], hex[4], hex[5], tc], Color::hex(0xffe08a));

    head(pen, d, k, p, hx);

    if p.leg_over {
        let (r, j, f) = legs[0];
        leg(pen, r, j, f, p.flat[0], &near_look(false));
        pen.fill(&haunch, k.base.darken(0.05));
    }
    if p.tail_front {
        tail(pen, k, tail_base, body_ang, p, d.wag);
    }
}

fn eye(pen: &mut Pen, k: &Coat, mode: Eyes, brow: f32, gaze: Vec2) {
    let ink = Color::hex(EYE_DARK);
    let c = EYE_C;
    match mode {
        Eyes::Open | Eyes::Wide | Eyes::Lidded => {
            let s = if mode == Eyes::Wide { 1.1 } else { 1.0 };
            let mut o = [Vec2::ZERO; 8];
            ngon(c + gaze * 0.25, 2.9 * s, 3.4 * s, 8, PI / 8.0, &mut o);
            pen.fill(&o, ink);
            // Iris: the lower facets, lit from below; it moves to look
            // where the dog looks.
            let g = gaze * 0.75;
            let iris = [o[7], o[0], o[1], o[2], o[3], o[4]].map(|q| c + (q - c) * 0.8 + v2(0.0, 0.45) + g);
            pen.fill(&iris, k.iris);
            pen.path.clear();
            pen.path.polygon(&[c + v2(0.3, -2.5) * s, c + v2(1.9, -2.1) * s, c + v2(1.8, -0.7) * s, c + v2(0.4, -1.1) * s]);
            pen.path.polygon(&[c + v2(-1.6, 1.4) * s, c + v2(-0.7, 1.7) * s, c + v2(-1.2, 2.4) * s]);
            pen.fill_current(Color::WHITE);
        }
        Eyes::Happy => pen.polyline(&[c + v2(-2.6, 1.2), c + v2(-1.6, -0.6), c + v2(0.0, -1.3), c + v2(1.6, -0.6), c + v2(2.6, 1.2)], 1.25, ink),
        Eyes::Closed => pen.polyline(&[c + v2(-2.5, -0.1), c + v2(-1.0, 1.0), c + v2(1.0, 1.0), c + v2(2.5, -0.1)], 1.0, ink),
        Eyes::Squeeze => pen.polyline(&[c + v2(-2.2, -1.8), c + v2(2.0, 0.0), c + v2(-2.2, 1.8)], 1.1, ink),
        Eyes::Dead => {
            pen.polyline(&[c + v2(-2.2, -2.2), c + v2(2.2, 2.2)], 1.15, ink);
            pen.polyline(&[c + v2(-2.2, 2.2), c + v2(2.2, -2.2)], 1.15, ink);
        }
        Eyes::Dizzy => {
            let mut sp = [Vec2::ZERO; 11];
            for (i, q) in sp.iter_mut().enumerate() {
                let f = i as f32 / 10.0;
                let a = f * TAU * 1.6;
                *q = c + v2(a.cos(), a.sin()) * (0.3 + 2.6 * f);
            }
            pen.polyline(&sp, 0.8, ink);
        }
    }
    if mode == Eyes::Lidded {
        // A heavy upper lid, its edge slanting down at the front.
        pen.fill(&[c + v2(-3.6, -4.2), c + v2(3.6, -4.2), c + v2(3.6, 0.6), c + v2(-3.6, -0.5)], k.base.darken(0.06));
        pen.polyline(&[c + v2(-3.0, -0.4), c + v2(3.0, 0.5)], 1.0, ink);
    }
    let lift = v2(0.0, -1.3 * brow);
    let b = BROW.map(|q| rot_about(q + lift, c, -0.12 * brow));
    let col = match k.kind {
        DogCoat::Husky => k.mark,
        DogCoat::Black => k.light,
        DogCoat::Dalmatian => k.dark,
        _ => k.dark,
    };
    pen.fill(&b, col);
}

fn ear(k: &Coat, p: &Pose, far: bool) -> ([Vec2; 7], [Vec2; 4], usize) {
    let e = p.ear;
    let fl = if far { 0.7 } else { 1.0 };
    let shift = if far { v2(3.6, -0.9) } else { Vec2::ZERO };
    if k.upright_ears() {
        let big = if k.kind == DogCoat::Corgi { 1.22 } else { 1.0 };
        // Upright ears fold back flat when it rolls over.
        let mut a = if e < 0.0 { e * 0.85 } else { e * 0.2 } + p.ear_flap * 0.3 * fl - p.ear_rot * 1.2;
        if far {
            a += 0.12;
        }
        let piv = EAR_UP_PIV + shift;
        let f = |q: Vec2| rot_about(piv + (q - EAR_UP_PIV) * big, piv, a);
        let mut o = [Vec2::ZERO; 7];
        for (i, q) in EAR_UP.iter().enumerate() {
            o[i] = f(*q);
        }
        (o, EAR_UP_IN.map(f), 5)
    } else {
        let mut a = if e < 0.0 { -e * 1.3 } else { -e * 0.35 } + p.ear_flap * fl + p.ear_rot;
        if far {
            a -= 0.15;
        }
        let lift = v2(0.0, -e.max(0.0) * 1.6);
        let piv = EAR_FLOP_PIV + shift + lift;
        let squash = 1.0 - 0.22 * e.clamp(0.0, 1.0);
        let f = |q: Vec2| {
            let r = q - EAR_FLOP_PIV;
            rot_about(piv + v2(r.x, r.y * squash), piv, a)
        };
        (EAR_FLOP.map(f), EAR_FLOP_IN.map(f), 7)
    }
}

fn head(pen: &mut Pen, d: &Dog, k: &Coat, p: &Pose, hx: HeadXf) {
    pen.c.save();
    pen.c.translate(hx.o);
    pen.c.rotate(hx.ang);
    if hx.sx != 1.0 {
        pen.c.scale(hx.sx, 1.0);
    }
    let tilt = d.tilt;
    // Far ear, behind the skull.
    {
        let mut q = *p;
        q.ear -= tilt * 1.2;
        let (o, _, n) = ear(k, &q, true);
        pen.fill(&o[..n], k.ear.darken(0.25));
    }
    pen.fill(&SKULL, k.base);
    pen.fill(&FOREHEAD, k.light);
    match k.kind {
        DogCoat::Husky => {
            pen.fill(
                &[hp(38.5, -44.5), hp(37.5, -36.0), hp(32.0, -32.0), hp(24.0, -31.5), hp(22.2, -35.0), hp(27.0, -38.6), hp(30.4, -40.0), hp(32.4, -39.4), hp(35.2, -40.0), hp(37.0, -43.2)],
                k.mark,
            );
        }
        DogCoat::Corgi => {
            pen.fill(&CHEEK, k.dark.lerp(k.base, 0.4));
            pen.fill(&[hp(36.0, -48.5), hp(38.5, -44.5), hp(37.5, -36.0), hp(32.0, -32.0), hp(27.0, -32.0), hp(31.5, -35.6), hp(35.6, -37.8), hp(36.4, -44.0), hp(34.6, -48.9)], k.mark);
        }
        DogCoat::Dalmatian => {
            pen.fill(&CHEEK, k.dark);
            let mut sp = [Vec2::ZERO; 5];
            pen.path.clear();
            for (c, r) in [(hp(27.5, -46.5), 1.5f32), (hp(23.5, -40.5), 1.3), (hp(35.5, -39.5), 0.9)] {
                ngon(c, r, r * 0.85, 5, r, &mut sp);
                pen.path.polygon(&sp);
            }
            pen.fill_current(Color::hex(SPOT));
        }
        _ => pen.fill(&CHEEK, k.dark.lerp(k.base, 0.35)),
    }
    pen.outline(&SKULL, 0.6, k.edge.with_alpha(0.45));

    // Mouth: the jaw hinges open, showing a dark mouth and the tongue.
    let ja = p.jaw.clamp(0.0, 1.0) * 0.55;
    let jaw = JAW.map(|q| rot_about(q, JAW_HINGE, ja));
    if ja > 0.01 {
        pen.fill(&[JAW_HINGE, hp(36.0, -34.6), hp(41.0, -34.9), hp(44.8, -35.8), jaw[2], jaw[1], rot_about(hp(36.0, -35.2), JAW_HINGE, ja)], Color::hex(MOUTH_IN));
    }
    let jaw_col = match k.kind {
        DogCoat::Husky | DogCoat::Corgi => k.mark.darken(0.08),
        DogCoat::Golden => k.mark.lerp(k.base, 0.5),
        _ => k.dark,
    };
    // A round toy sits in the mouth, behind the lower jaw.
    let held = d.toy.filter(|(t, _)| matches!(t, Toy::Ball | Toy::Squeaky));
    if let Some((t, col)) = held {
        mouth_toy(pen, t, col, ja, d.wag);
    }
    pen.fill(&jaw, jaw_col);
    if d.carrying == Carry::Carrot {
        crate::render::snowman::carrot(pen.c, hp(35.5, -34.6), 13.0, 2.7, 0.22, pen.a);
    }
    // A long one is held across the teeth.
    if let Some((t, col)) = d.toy.filter(|(t, _)| !matches!(t, Toy::Ball | Toy::Squeaky)) {
        mouth_toy(pen, t, col, ja, d.wag);
    }
    if p.tongue > 0.02 {
        let tl = p.tongue.clamp(0.0, 1.0);
        let lip = rot_about(hp(42.4, -34.1), JAW_HINGE, ja);
        let dir = v2(0.0, 1.0).rotated(p.tongue_swing + ja);
        let side = dir.perp();
        let len = 1.0 + 6.0 * tl;
        let r0 = rot_about(hp(36.5, -35.0), JAW_HINGE, ja);
        let r1 = rot_about(hp(41.8, -34.9), JAW_HINGE, ja);
        let tip = lip + dir * len;
        let pts = [r0, r1, lip - side * 1.1, lip + dir * (len * 0.75) - side * 1.15, tip - side * 0.35, tip + dir * 0.4 + side * 0.4, lip + dir * (len * 0.8) + side * 1.0, lip + side * 1.2];
        pen.fill(&pts, Color::hex(TONGUE));
        pen.fill(&[r1, lip - side * 1.1, lip + dir * (len * 0.75) - side * 1.15, lip + dir * (len * 0.7)], Color::hex(TONGUE_HI));
    }
    // Muzzle and nose.
    let (mcol, mtop, mlow) = match k.kind {
        DogCoat::Husky | DogCoat::Corgi | DogCoat::Dalmatian => (k.mark, Color::WHITE, k.mark.darken(0.1)),
        DogCoat::Golden => (k.mark.lerp(k.base, 0.45), k.mark, k.base),
        DogCoat::Black => (k.base, k.light, k.dark),
    };
    pen.fill(&MUZZLE, mcol);
    pen.fill(&MUZZLE_TOP, mtop);
    pen.fill(&MUZZLE_LOW, mlow);
    pen.polyline(&MUZZLE[..7], 0.6, k.edge.with_alpha(0.45));
    if ja > 0.15 {
        pen.fill(&[hp(40.6, -34.9), hp(41.9, -35.0), hp(41.3, -33.5)], Color::WHITE);
    }
    pen.polyline(&[hp(35.2, -36.2), hp(36.6, -34.7), if ja > 0.01 { hp(37.5, -34.5) } else { hp(41.6, -34.6) }], 0.7, k.edge.with_alpha(0.75));
    pen.fill(&NOSE_PTS, Color::hex(NOSE));
    pen.fill(&NOSE_HI, Color::hex(0x6a5f66));

    // The gaze, from the dog's frame into head space.
    let mut g = d.gaze.rotated(-hx.ang);
    g.x *= hx.sx.signum();
    g.y *= p.sy.signum();
    eye(pen, k, p.eyes, p.brow, g.clamp_len(1.0));
    if p.blush > 0.0 {
        let mut b = [Vec2::ZERO; 6];
        ngon(hp(30.2, -39.4), 2.0, 1.1, 6, 0.0, &mut b);
        pen.fill(&b, Color::rgba(1.0, 0.45, 0.55, 0.45 * p.blush));
    }
    // Near ear.
    {
        let mut q = *p;
        q.ear += tilt * 1.4;
        let (o, inner, n) = ear(k, &q, false);
        pen.fill(&o[..n], k.ear);
        pen.fill(&inner, k.ear_in);
        if k.kind == DogCoat::Dalmatian {
            let mut sp = [Vec2::ZERO; 5];
            ngon(o[0].lerp(o[4], 0.6), 1.0, 0.9, 5, 0.3, &mut sp);
            pen.fill(&sp, Color::hex(0x55555c));
        }
        pen.outline(&o[..n], 0.55, k.edge.with_alpha(0.5));
    }
    // A little snow on the head.
    if d.snow_on > 0.45 && d.state != DogState::Roll {
        let h = (d.snow_on - 0.45) * 5.0;
        pen.fill(
            &[hp(24.5, -50.2), hp(26.0, -51.0 - h * 0.7), hp(28.5, -51.6 - h), hp(31.0, -52.0 - h * 0.8), hp(33.5, -50.6 - h * 0.3), hp(34.5, -49.6), hp(31.0, -51.2), hp(26.0, -50.4)],
            Color::WHITE,
        );
    }
    pen.c.restore();
}

/// The toy in its mouth, in head space; `ja` is how far the jaw is open
/// (radians), `phase` turns a frisbee's rim marks.
fn mouth_toy(pen: &mut Pen, t: Toy, col: Color, ja: f32, phase: f32) {
    // The same size as lying in the snow.
    let k = crate::bodies::TOY_SIZE / DOG_SIZE;
    let gap = rot_about(hp(40.5, -34.4), JAW_HINGE, ja * 0.5);
    pen.c.save();
    match t {
        Toy::Frisbee => {
            // Gripped by the rim, the disc hanging face-on below the jaw.
            pen.c.translate(gap + v2(2.5, 9.6));
            crate::render::toys::frisbee_held(pen.c, k * 0.85, col, pen.a);
        }
        _ => {
            let (at, size, ang) = match t {
                Toy::Ball => (gap + v2(4.0, 1.4), 0.95, 0.0),
                Toy::Squeaky => (gap + v2(5.0, 0.8), 0.9, 0.2),
                Toy::Bone => (gap + v2(-1.5, 0.3), 1.0, 0.06),
                _ => (gap + v2(-0.5, 0.2), 1.0, 0.05),
            };
            pen.c.translate(at);
            crate::render::toys::toy(pen.c, t, k * size, col, ang, phase * 0.05, pen.a);
        }
    }
    pen.c.restore();
}

fn star(pen: &mut Pen, c: Vec2, r: f32, col: Color) {
    let mut pts = [Vec2::ZERO; 10];
    for (i, q) in pts.iter_mut().enumerate() {
        let ang = -PI * 0.5 + i as f32 * PI / 5.0;
        let rr = if i % 2 == 0 { r } else { r * 0.45 };
        *q = c + v2(ang.cos() * rr, ang.sin() * rr);
    }
    pen.fill(&pts, col);
}

/// Frosty paw prints the dog left on the screen glass while walking on
/// air: a pad and four toes in translucent white over a soft blue shadow,
/// with a few frost specks. They pop in as the paw presses and fade away.
pub fn glass_prints(c: &mut dyn Canvas, prints: &[GlassPrint], view: Rect, a: f32) {
    if prints.is_empty() || a <= 0.0 {
        return;
    }
    let area = view.inset(-30.0);
    let mut path = Path::with_capacity(64);
    for g in prints.iter() {
        if !area.contains(g.pos) {
            continue;
        }
        let life = (g.age / GLASS_PRINT_LIFE).clamp(0.0, 1.0);
        let fade = smoothstep(0.0, 0.06, g.age) * (1.0 - smoothstep(0.5, 1.0, life)) * if g.far { 0.75 } else { 1.0 };
        if fade <= 0.01 {
            continue;
        }
        let pop = 1.0 + 0.35 * (1.0 - smoothstep(0.0, 0.2, g.age));
        let u = g.size * 0.1 * pop;
        path.clear();
        // Main pad, then the toes in an arc ahead of it.
        path.ellipse(v2(-1.4 * u, 0.0), 2.3 * u, 2.9 * u);
        for (x, y, r) in [(1.9f32, -1.05f32, 0.95f32), (1.9, 1.05, 0.95), (0.9, -2.75, 0.85), (0.9, 2.75, 0.85)] {
            path.ellipse(v2(x * u, y * u), r * u, r * 0.85 * u);
        }
        // Frost specks.
        for i in 0..3u32 {
            let h = crate::math::hash_f(g.seed.wrapping_add(i * 7919));
            let h2 = crate::math::hash_f(g.seed.wrapping_add(i * 104_729 + 3));
            let q = v2((h - 0.5) * 8.0 * u, (h2 - 0.5) * 9.0 * u);
            let r = 0.35 * u;
            path.polygon(&[q + v2(r, 0.0), q + v2(0.0, r), q - v2(r, 0.0), q - v2(0.0, r)]);
        }
        c.save();
        c.translate(g.pos);
        c.rotate(g.ang);
        c.save();
        c.translate(v2(0.5 * u, 0.9 * u).rotated(-g.ang));
        c.scale(1.12, 1.12);
        c.fill_path(&path, &Paint::Solid(Color::rgba(0.36, 0.55, 0.92, 0.26 * fade * a)));
        c.restore();
        c.fill_path(&path, &Paint::Solid(Color::rgba(0.95, 0.98, 1.0, 0.8 * fade * a)));
        c.restore();
    }
}

fn heart(pen: &mut Pen, c: Vec2, r: f32) {
    let pts = [v2(0.0, 1.15), v2(-0.95, 0.2), v2(-1.08, -0.38), v2(-0.78, -0.86), v2(-0.3, -0.92), v2(0.0, -0.55), v2(0.3, -0.92), v2(0.78, -0.86), v2(1.08, -0.38), v2(0.95, 0.2)].map(|q| c + q * r);
    pen.fill(&pts, Color::hex(0xef4a68));
    pen.fill(&[pts[2], pts[3], pts[4], c + v2(-0.45, -0.35) * r], Color::hex(0xff93a6));
}

/// Draw the dog.
pub fn draw(c: &mut dyn Canvas, d: &Dog, time: f32, a: f32) {
    let k = coat(d.coat);
    let sb = d.scale * DOG_SIZE;
    let p = pose(d, &k, time);
    let airborne = d.is_airborne();
    let mut pen = Pen { c, a, path: Path::with_capacity(32) };
    let lying = matches!(d.state, DogState::Sleep | DogState::Roll | DogState::Belly | DogState::Tumble | DogState::Grumpy | DogState::PlayDead | DogState::RollOver | DogState::Chew(_));

    // Soft shadow on the ground (only a faint one on the invisible stairs).
    if !airborne && d.state != DogState::Dive {
        let shrink = 1.0 / (1.0 + d.hop / (sb * 30.0));
        let (rx, cx) = if lying { (33.0, 4.0) } else { (28.0, 2.0) };
        let centre = d.pos + v2(d.face * cx * sb, -0.3 * sb);
        let glass = if d.in_sky() { 0.45 } else { 1.0 };
        let ink = |al: f32| Color::rgba(0.04, 0.06, 0.16, al * a * shrink * glass);
        pen.c.fill_ellipse(
            centre,
            rx * sb * shrink,
            4.4 * sb * shrink,
            &Paint::Radial { center: centre, radius: v2(rx * sb * shrink, 4.4 * sb * shrink), stops: Stops::three(ink(0.3), 0.55, ink(0.16), ink(0.0)) },
        );
    }

    let fx = d.turn.signum() * d.turn.abs().max(0.25);
    let sq = d.squash.clamp(0.0, 1.0);
    pen.c.save();
    pen.c.translate(d.pos - v2(0.0, d.hop));
    pen.c.scale(sb * fx * (1.0 + 0.12 * sq), sb * (1.0 - 0.22 * sq));
    pen.c.save();
    if p.clip {
        pen.c.clip_rect(Rect::new(-120.0, -160.0, 260.0, 160.6));
    }
    pen.c.translate(p.piv + p.off);
    pen.c.rotate(p.rot);
    if p.sx != 1.0 || p.sy != 1.0 {
        pen.c.scale(signed_min(p.sx, 0.06), signed_min(p.sy, 0.06));
    }
    pen.c.translate(-p.piv);
    rig(&mut pen, d, &k, &p);
    pen.c.restore();
    if d.state == DogState::Dive {
        dive_snow(&mut pen, d, time);
    }
    if d.state == DogState::Shake {
        // Motion arcs: the whole coat is flapping.
        let j = (time * 42.0).sin() * 0.8;
        pen.path.clear();
        for (c, r, a0, a1) in [(v2(-6.0, -24.0), 21.0, 2.5f32, 3.6f32), (v2(4.0, -24.0), 21.0, -0.55, 0.45), (v2(-2.0, -22.0), 16.0, -2.25, -1.55)] {
            for i in 0..4 {
                let a = a0 + (a1 - a0) * i as f32 / 3.0;
                let q = c + v2(a.cos() * (r + j), a.sin() * (r + j));
                if i == 0 {
                    pen.path.move_to(q);
                } else {
                    pen.path.line_to(q);
                }
            }
        }
        pen.stroke_current(0.9, Color::rgba(1.0, 1.0, 1.0, 0.75));
    }
    pen.c.restore();

    // Paws sunk in soft snow: a little drift in front of the legs.
    if !airborne && d.sink > 1.0 * d.scale && !matches!(d.state, DogState::Roll | DogState::Sleep | DogState::Dive) {
        let h = (d.sink / sb * 1.15).min(11.0);
        let prof = [(-31.0f32, 0.0f32), (-26.0, 0.45), (-19.0, 0.9), (-12.0, 1.0), (-5.0, 0.72), (2.0, 0.92), (9.0, 1.05), (16.0, 0.85), (23.0, 0.52), (29.0, 0.15), (32.0, 0.0)];
        let mut top = [Vec2::ZERO; 11];
        for (i, (x, f)) in prof.iter().enumerate() {
            top[i] = d.pos + v2(x * sb * d.face, (0.6 - h * f) * sb);
        }
        pen.fill(&top, Color::hex(0xdfe8f6));
        let mut lit = [Vec2::ZERO; 18];
        lit[..9].copy_from_slice(&top[1..10]);
        for i in 0..9 {
            let (_, f) = prof[i + 1];
            lit[17 - i] = top[i + 1] + v2(0.0, h * f * 0.5 * sb);
        }
        pen.fill(&lit, Color::WHITE);
    }

    let pos = d.pos - v2(0.0, d.hop);
    let s = d.scale;
    // Hearts after a pat.
    if d.hearts > 0.0 {
        for i in 0..3 {
            let ph = ((1.0 - d.hearts) * 1.4 + i as f32 * 0.33).fract();
            let al = (1.0 - ph) * d.hearts.min(1.0);
            if al <= 0.02 {
                continue;
            }
            let q = pos + v2(d.face * 20.0 * sb + (i as f32 - 1.0) * 10.0 * s + (time * 3.0 + i as f32).sin() * 3.0 * s, (-48.0 - ph * 40.0) * sb);
            let save = pen.a;
            pen.a = a * al;
            heart(&mut pen, q, (3.0 + ph * 2.0) * s);
            pen.a = save;
        }
    }
    // A burst of hearts flying out after a pat.
    if d.burst > 0.0 {
        let u = 1.0 - d.burst.min(1.0);
        let e = 1.0 - (1.0 - u).powi(3);
        let head = pos + v2(d.face * 28.0 * sb, -44.0 * sb);
        let save = pen.a;
        pen.a = a * (d.burst * 1.6).min(1.0);
        for i in 0..6 {
            let ang = -PI * 0.5 + (i as f32 - 2.5) * 0.42 + ((d.seed as usize + i) % 5) as f32 * 0.03;
            let r = (10.0 + 34.0 * e) * sb;
            let q = head + v2(ang.cos() * r, ang.sin() * r - 12.0 * u * sb);
            heart(&mut pen, q, (2.2 + 2.6 * (PI * u).sin()) * s);
        }
        pen.a = save;
    }
    // Stars circling the head of a bowled-over dog.
    if d.state == DogState::Tumble && (0.3..1.2).contains(&d.timer) {
        let fx = d.turn.signum() * d.turn.abs().max(0.25);
        let local = p.piv + p.off + (p.head + v2(8.0, -14.0) - p.piv).rotated(p.rot);
        let ctr = pos + v2(local.x * sb * fx, local.y * sb) - v2(0.0, 10.0 * sb);
        let fade = smoothstep(0.3, 0.45, d.timer) * (1.0 - smoothstep(1.0, 1.2, d.timer));
        let save = pen.a;
        pen.a = a * fade;
        for i in 0..3 {
            let ang = time * 7.0 + i as f32 * TAU / 3.0;
            let q = ctr + v2(ang.cos() * 11.0 * sb, ang.sin() * 3.5 * sb);
            star(&mut pen, q, 3.0 * s * (1.0 + 0.25 * ang.sin()), Color::hex(0xffd84a));
        }
        pen.a = save;
    }
    // Where a snap's teeth met: a little bite mark and a sparkle.
    if let Some((at, age)) = d.chomp {
        let u = (age / CHOMP_LIFE).clamp(0.0, 1.0);
        let pop = smoothstep(0.0, 0.18, u);
        let save = pen.a;
        pen.a = a * (1.0 - smoothstep(0.45, 1.0, u));
        let r1 = (4.0 + 7.0 * pop) * s * (1.0 - 0.3 * u);
        let mut st = [Vec2::ZERO; 8];
        for (i, q) in st.iter_mut().enumerate() {
            let ang = i as f32 * PI / 4.0 + 0.2;
            let r = if i % 2 == 0 { r1 } else { 1.3 * s };
            *q = at + v2(ang.cos() * r, ang.sin() * r);
        }
        pen.fill(&st, Color::rgba(1.0, 1.0, 1.0, 0.95));
        pen.path.clear();
        for row in [-1.0f32, 1.0] {
            for j in 0..3 {
                let x = (j as f32 - 1.0) * 3.2 * s;
                let y = row * (3.5 + 2.5 * pop) * s;
                pen.path.polygon(&[at + v2(x - 1.1 * s, y), at + v2(x + 1.1 * s, y), at + v2(x, y - row * 2.2 * s)]);
            }
        }
        for i in 0..5 {
            let ang = i as f32 * TAU / 5.0 + 0.6;
            let q = at + v2(ang.cos(), ang.sin()) * (7.0 + 12.0 * u) * s;
            let r = 1.1 * s * (1.0 - u);
            pen.path.polygon(&[q + v2(r, 0.0), q + v2(0.0, r), q - v2(r, 0.0), q - v2(0.0, r)]);
        }
        pen.fill_current(Color::rgba(0.82, 0.92, 1.0, 0.9));
        pen.a = save;
    }
    // Speech bubble.
    if let Some((text, life)) = d.bubble {
        let fade = life.min(0.3) / 0.3;
        let st = TextStyle::new(12.5 * s, FontWeight::Semibold);
        let size = pen.c.measure_text(text, st);
        let w = size.x.max(8.0 * s) + 14.0 * s;
        let h = size.y.max(10.0 * s) + 8.0 * s;
        let top = pos + v2(d.face * 26.0 * sb, -64.0 * sb);
        let r = Rect::new(top.x - w * 0.5, top.y - h * 0.5, w, h);
        pen.c.fill_round_rect(r, h * 0.5, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.95 * fade * a)));
        pen.c.stroke_round_rect(r, h * 0.5, 1.0 * s, &Paint::Solid(Color::rgba(0.1, 0.13, 0.25, 0.25 * fade * a)));
        let mut tail = Path::new();
        tail.polygon(&[v2(top.x - 3.0 * s, r.bottom() - 1.0), v2(top.x + 3.0 * s, r.bottom() - 1.0), v2(top.x - d.face * 5.0 * s, r.bottom() + 6.0 * s)]);
        pen.c.fill_path(&tail, &Paint::Solid(Color::rgba(1.0, 1.0, 1.0, 0.95 * fade * a)));
        let col = if text == "♥" { Color::rgba(0.9, 0.2, 0.3, fade * a) } else { Color::rgba(0.12, 0.14, 0.24, fade * a) };
        pen.c.draw_text(text, r, st, col, Align::Center, Align::Center);
    }
    if d.state == DogState::Sleep {
        for i in 0..3 {
            let ph = (time * 0.5 + i as f32 / 3.0).fract();
            let q = pos + v2((20.0 + ph * 10.0) * sb * d.face, (-26.0 - ph * 22.0) * sb);
            pen.c.draw_text(
                "z",
                Rect::new(q.x - 8.0 * s, q.y - 8.0 * s, 16.0 * s, 16.0 * s),
                TextStyle::new((9.0 + ph * 6.0) * s, FontWeight::Bold),
                Color::rgba(1.0, 1.0, 1.0, (1.0 - ph) * 0.9 * a),
                Align::Center,
                Align::Center,
            );
        }
    }
}

/// The hole and spray where the dog dived head-first into the snow.
fn dive_snow(pen: &mut Pen, d: &Dog, time: f32) {
    let t = if d.dur > 0.3 { (d.timer / d.dur).clamp(0.0, 1.0) } else { 0.6 };
    let k = smoothstep(0.3, 0.4, t) * (1.0 - smoothstep(0.9, 1.0, t));
    if k <= 0.0 {
        return;
    }
    let cx = 12.0;
    let h = 7.5 * k;
    let rim =
        [v2(cx - 19.0, 0.6), v2(cx - 14.0, -h * 0.45), v2(cx - 8.0, -h * 1.0), v2(cx - 2.0, -h * 0.8), v2(cx + 4.0, -h * 0.95), v2(cx + 10.0, -h * 0.7), v2(cx + 15.0, -h * 0.3), v2(cx + 19.0, 0.6)];
    pen.fill(&rim, Color::hex(0xdbe5f5));
    pen.fill(&[rim[1], rim[2], rim[3], rim[4], rim[5], rim[6], v2(cx + 11.0, -h * 0.25), v2(cx - 11.0, -h * 0.3)], Color::WHITE);
    // Flying chips of snow while the hind legs paddle.
    let mut chip = [Vec2::ZERO; 4];
    pen.path.clear();
    for i in 0..7 {
        let ph = (time * 2.2 + i as f32 * 0.37).fract();
        let dir = -1.0 + (i as f32 * 0.29).fract() * 2.0;
        let q = v2(cx + dir * (4.0 + ph * 14.0), -h - ph * 16.0 + ph * ph * 14.0);
        let r = 1.3 * (1.0 - ph * 0.6) * k;
        ngon(q, r, r * 0.8, 4, i as f32 + ph * 4.0, &mut chip);
        pen.path.polygon(&chip);
    }
    pen.fill_current(Color::rgba(1.0, 1.0, 1.0, 0.9));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::NullCanvas;
    use crate::config::Config;
    use crate::surfaces::{MonitorInfo, SurfaceKind, WindowInfo};
    use crate::world::World;

    fn dog() -> Dog {
        let mut cfg = Config::default();
        cfg.dog.enabled = true;
        let mut w = World::new(cfg, 5);
        w.set_monitors(&[MonitorInfo { id: 1, rect: Rect::new(0.0, 0.0, 1920.0, 1080.0), work: Rect::new(0.0, 0.0, 1920.0, 1032.0), scale: 1.0 }]);
        let wins = [WindowInfo { id: 7, rect: Rect::new(0.0, 1032.0, 1920.0, 48.0), kind: SurfaceKind::Taskbar, dormant: false }];
        for _ in 0..3 {
            w.sync_windows(&wins);
            w.step(1.0 / 60.0);
        }
        let mut d = w.dog.clone().expect("dog");
        d.bubble = None;
        d.look = 0.0;
        d.tilt = 0.0;
        d.lean = 0.0;
        d.ear = 0.0;
        d
    }

    const ALL: [DogState; 53] = [
        DogState::Enter,
        DogState::Idle,
        DogState::Sit,
        DogState::Walk,
        DogState::Sniff,
        DogState::Dig,
        DogState::Zoomies,
        DogState::Catch,
        DogState::Roll,
        DogState::Shake,
        DogState::Sleep,
        DogState::Bark,
        DogState::Jump,
        DogState::Fall,
        DogState::Chase(1),
        DogState::StealNose(1),
        DogState::Flee,
        DogState::Stalk,
        DogState::Pounce,
        DogState::Carry,
        DogState::Return,
        DogState::Pet,
        DogState::Held,
        DogState::Leave,
        DogState::Come,
        DogState::PlayBow,
        DogState::ChaseTail,
        DogState::Dive,
        DogState::Stretch,
        DogState::Scratch,
        DogState::Fetch(1),
        DogState::Snap,
        DogState::Fidget(Fidget::Shift),
        DogState::Fidget(Fidget::SniffAir),
        DogState::Fidget(Fidget::LookAround),
        DogState::Fidget(Fidget::Sneeze),
        DogState::Fidget(Fidget::PawLift),
        DogState::Fidget(Fidget::Yawn),
        DogState::Dance,
        DogState::Belly,
        DogState::AirWalk,
        DogState::Tumble,
        DogState::Startle,
        DogState::Hurdle,
        DogState::Nudge(1),
        DogState::Grumpy,
        DogState::Chew(1),
        DogState::Tug(1),
        DogState::PlayDead,
        DogState::RollOver,
        DogState::Spin,
        DogState::Beg(1),
        DogState::Munch,
    ];

    #[test]
    fn the_mouth_in_the_art_is_where_the_dog_carries_things() {
        let mut d = dog();
        for coat in DogCoat::ALL {
            d.coat = coat;
            let k = super::coat(coat);
            for st in [
                DogState::Idle,
                DogState::Carry,
                DogState::Return,
                DogState::Flee,
                DogState::Fetch(1),
                DogState::Sit,
                DogState::Bark,
                DogState::Pet,
                DogState::Sniff,
                DogState::PlayBow,
                DogState::Chew(1),
                DogState::Tug(1),
                DogState::Beg(1),
                DogState::Munch,
            ] {
                for (speed, gait) in [(0.0, 0.0), (70.0, 3.0), (280.0, 7.0)] {
                    d.state = st;
                    d.speed = speed;
                    d.gait = gait;
                    d.timer = 0.0;
                    let p = pose(&d, &k, 1.0);
                    let hx = HeadXf { o: p.head, ang: p.head_ang, sx: p.head_sx };
                    let m = hx.at(MOUTH);
                    let want = (d.mouth() - d.pos) * (1.0 / (d.scale * DOG_SIZE));
                    assert!((m - want).len() < 3.5, "{coat:?} {st:?} at speed {speed}: mouth drawn at {m:?}, carried at {want:?}");
                }
            }
        }
    }

    #[test]
    fn poses_blend_smoothly_between_states() {
        let mut d = dog();
        let k = super::coat(DogCoat::Golden);
        for (a, b) in [
            (DogState::Sit, DogState::Belly),
            (DogState::Belly, DogState::Sit),
            (DogState::Tumble, DogState::Shake),
            (DogState::Walk, DogState::Dance),
            (DogState::Idle, DogState::Fidget(Fidget::LookAround)),
        ] {
            d.from = a;
            d.from_timer = 1.4;
            d.from_dur = 1.45;
            d.state = b;
            d.timer = 0.0;
            d.dur = 2.0;
            let mut prev: Option<Pose> = None;
            for i in 0..=12 {
                d.since = i as f32 * 0.04;
                let p = pose(&d, &k, 1.0);
                assert!(p.rot.is_finite() && p.sy.is_finite() && p.head.x.is_finite(), "{a:?} -> {b:?}");
                assert!(p.rot.abs() < 7.0, "{a:?} -> {b:?}: rot {}", p.rot);
                if let Some(q) = prev {
                    // No pops: the body moves only a little per step of the blend.
                    assert!((p.sho - q.sho).len() < 6.0 && (p.head - q.head).len() < 12.0, "{a:?} -> {b:?} jumps at {i}");
                }
                prev = Some(p);
                let mut c = NullCanvas::default();
                draw(&mut c, &d, 1.0, 1.0);
            }
            // Done blending: exactly the new pose.
            d.since = 5.0;
            let p = pose(&d, &k, 1.0);
            let q = pose_at(&d, Clock { st: b, timer: d.timer, dur: d.dur }, &k, 1.0);
            assert!((p.sho - q.sho).len() < 1e-4);
        }
    }

    #[test]
    fn glass_prints_draw_and_fade() {
        let prints: Vec<GlassPrint> = (0..40).map(|i| GlassPrint { pos: v2(100.0 + i as f32 * 12.0, 500.0), ang: 0.2, size: 10.0, age: i as f32 * 0.3, far: i % 2 == 0, seed: i }).collect();
        let mut c = NullCanvas::default();
        glass_prints(&mut c, &prints, Rect::new(0.0, 0.0, 1920.0, 1080.0), 1.0);
        // Two fills a print (shadow and frost), none for the faded ones.
        let live = prints.iter().filter(|g| g.age < GLASS_PRINT_LIFE * 0.999).count();
        assert!(c.calls <= 2 * live && c.calls >= live, "{} calls for {live} prints", c.calls);
        let mut off = NullCanvas::default();
        glass_prints(&mut off, &prints, Rect::new(2000.0, 0.0, 100.0, 100.0), 1.0);
        assert_eq!(off.calls, 0, "prints outside the view are skipped");
    }

    #[test]
    fn every_state_draws_within_budget_and_finite() {
        let mut d = dog();
        for coat in DogCoat::ALL {
            d.coat = coat;
            for st in ALL {
                for f in 0..8 {
                    d.state = st;
                    d.timer = f as f32 * 0.3;
                    d.dur = 2.0;
                    d.gait = f as f32 * 1.7;
                    d.speed = if f % 2 == 0 { 70.0 } else { 300.0 };
                    d.snow_on = 0.8;
                    d.sink = 6.0;
                    d.hearts = 1.0;
                    d.hop = if st == DogState::Catch { 12.0 } else { 0.0 };
                    d.vel = v2(200.0, -300.0 + f as f32 * 100.0);
                    d.carrying = if f % 3 == 0 { Carry::Carrot } else { Carry::None };
                    d.toy = if f % 3 == 1 { Some((Toy::ALL[f % 5], Toy::ALL[f % 5].color(f as u32))) } else { None };
                    d.tug = f as f32 / 7.0;
                    // Every overlay at once: hearts bursting, a bite sparkle,
                    // eyes following the pointer, a kicking leg.
                    d.burst = 0.6;
                    d.chomp = Some((d.pos + v2(50.0, -50.0), 0.1));
                    d.gaze = v2(0.6, -0.4);
                    d.kick = 1.0;
                    d.spin = if f % 2 == 0 { 1.0 } else { -1.0 };
                    d.bubble = if f % 4 == 1 { Some(("!", 1.0)) } else { None };
                    let k = super::coat(coat);
                    let p = pose(&d, &k, f as f32 * 0.37);
                    for q in p.feet.iter().chain([p.hip, p.sho, p.head].iter()) {
                        assert!(q.x.is_finite() && q.y.is_finite(), "{st:?}");
                    }
                    let mut c = NullCanvas::default();
                    draw(&mut c, &d, f as f32 * 0.37, 1.0);
                    assert!(c.calls <= 120, "{coat:?} {st:?} uses {} draw calls", c.calls);
                }
            }
        }
    }
}
