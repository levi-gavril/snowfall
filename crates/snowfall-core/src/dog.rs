//! A pet dog that lives on the desktop: it walks along windows and the
//! taskbar, sinks into powder and leaves real paw prints, digs holes (the
//! snow flies back between its hind legs), dives head-first into deep
//! powder after mice, gets the zoomies, chases its tail, snaps at
//! snowflakes, rolls in the snow and shakes it off, fetches small
//! snowballs, sometimes steals a snowman's carrot nose (and buries it),
//! barks at plows, sleeps and stretches. A whistle brings it running.
//!
//! If the user allows it (and the platform says it is safe right now), it
//! occasionally "steals" the idle mouse pointer: it jumps up, catches the
//! pointer in its mouth, runs around with it and brings it back to where
//! it was. Any real mouse movement makes it let go immediately.
//!
//! It loves attention: a click is a pat (happy wiggle, a little dance on
//! the hind legs, rolling over for a belly rub, and zoomies when the pats
//! keep coming). A pointer waved in front of its nose gets snapped at,
//! playfully and only for show: snapping never touches the pointer.
//! Snowballs rolled or thrown at it bowl it over, get booped along, jumped
//! or dodged. Every few minutes it climbs an invisible staircase and
//! wanders about the open screen, leaving frosty paw prints on the glass.
//!
//! The dog menu adds toys (a ball, a bone, a squeaky duck, a frisbee, a
//! stick) that it fetches, chews, plays tug with and brings back to the
//! pointer; tricks on request (sit, roll over, play dead, spin, dig,
//! zoomies, a play bow); treats caught in the air; naps; and a whistle
//! blown at a point that brings it to exactly that spot.

use crate::bodies::{DecorKind, Support, Toy, TREAT_COLOR};
use crate::config::DogCoat;
use crate::math::{smoothstep, v2, Color, Rect, Vec2};
use crate::surfaces::{SurfaceKind, PRINT_DIG, PRINT_PAW, PRINT_ROLL, PRINT_TRACK};
use crate::world::{Event, World, CELL, GRAVITY};

/// Little things it does while standing about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fidget {
    /// Shifts its weight and resettles a paw.
    Shift,
    /// Nose up, sniffing the air.
    SniffAir,
    /// Looks back over its shoulder, then up.
    LookAround,
    Sneeze,
    /// Lifts a front paw, head tilted.
    PawLift,
    Yawn,
}

impl Fidget {
    pub const ALL: [Fidget; 6] = [Fidget::Shift, Fidget::SniffAir, Fidget::LookAround, Fidget::Sneeze, Fidget::PawLift, Fidget::Yawn];

    fn time(self) -> f32 {
        match self {
            Fidget::Shift => 1.5,
            Fidget::SniffAir => 1.9,
            Fidget::LookAround => 2.3,
            Fidget::Sneeze => 1.5,
            Fidget::PawLift => 1.6,
            Fidget::Yawn => 1.7,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DogState {
    Enter,
    Idle,
    Sit,
    Walk,
    Sniff,
    Dig,
    Zoomies,
    Catch,
    Roll,
    Shake,
    Sleep,
    Bark,
    /// Leaping to another ledge.
    Jump,
    Fall,
    Chase(u32),
    StealNose(u32),
    /// Running off with a stolen carrot.
    Flee,
    Stalk,
    Pounce,
    Carry,
    Return,
    Pet,
    Held,
    Leave,
    /// Running over because it was called.
    Come,
    /// Front down, rear up, tail wagging: "let's play!"
    PlayBow,
    /// Spinning after its own tail.
    ChaseTail,
    /// Leaping up and diving head-first into deep powder (mousing).
    Dive,
    /// A long stretch (after a nap).
    Stretch,
    /// Scratching behind an ear with a hind paw.
    Scratch,
    /// Bringing a snowball back to the pointer.
    Fetch(u32),
    /// A playful snap at a pointer waved in front of its nose (for show:
    /// the pointer is never touched).
    Snap,
    Fidget(Fidget),
    /// Petted again: a happy little dance on the hind legs.
    Dance,
    /// Rolled over for a belly rub.
    Belly,
    /// Walking up or down an invisible staircase over the open screen.
    AirWalk,
    /// Bowled over by a fast snowball.
    Tumble,
    /// A startled hop out of the way of a big snowball.
    Startle,
    /// Hopping over a rolling snowball.
    Hurdle,
    /// Booping a slow snowball along with its nose.
    Nudge(u32),
    /// Woken up by a snowball, and not pleased about it.
    Grumpy,
    /// Lying down with a toy between its paws, chewing it.
    Chew(u32),
    /// Tug of war with the pointer over a toy.
    Tug(u32),
    /// Flopped over, legs in the air, tongue out (a trick).
    PlayDead,
    /// Rolling right over (a trick).
    RollOver,
    /// A quick twirl on the spot (a trick).
    Spin,
    /// Eyes on a tossed treat, ready to catch it.
    Beg(u32),
    /// Crunching a treat.
    Munch,
}

/// Tricks the dog does when asked (the dog menu).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Trick {
    Sit,
    RollOver,
    PlayDead,
    Spin,
    Dig,
    Zoomies,
    PlayBow,
}

impl Trick {
    pub const ALL: [Trick; 7] = [Trick::Sit, Trick::RollOver, Trick::PlayDead, Trick::Spin, Trick::Dig, Trick::Zoomies, Trick::PlayBow];

    pub fn name(self) -> &'static str {
        match self {
            Trick::Sit => "Sit",
            Trick::RollOver => "Roll over",
            Trick::PlayDead => "Play dead",
            Trick::Spin => "Spin",
            Trick::Dig => "Dig",
            Trick::Zoomies => "Zoomies",
            Trick::PlayBow => "Play bow",
        }
    }
}

/// Something asked of the dog from the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    Trick(Trick),
    Nap,
}

/// A whistle blown at a point: drawn there for a moment, with sound waves
/// and little music notes.
#[derive(Clone, Copy, Debug)]
pub struct WhistleFx {
    pub pos: Vec2,
    /// Seconds since it was blown.
    pub age: f32,
    pub seed: u32,
}

/// How long the whistle stays on screen.
pub const WHISTLE_FX_LIFE: f32 = 1.2;
/// How long the tricks take.
pub const PLAY_DEAD_TIME: f32 = 3.4;
pub const ROLL_OVER_TIME: f32 = 2.1;
pub const SPIN_TIME: f32 = 1.25;
pub const MUNCH_TIME: f32 = 1.5;

/// An invisible staircase the dog walks on while it roams the open screen:
/// the body follows a straight line from `from` to `to`, the paws stand on
/// steps along it.
#[derive(Clone, Copy, Debug)]
pub struct Sky {
    pub from: Vec2,
    pub to: Vec2,
    /// Length of one step (world units).
    pub tread: f32,
    /// The work area of the monitor it roams (it stays inside it).
    pub area: Rect,
    /// Flights of steps left before it heads back down.
    pub legs: u8,
    /// Heading down to a ledge.
    pub down: bool,
    /// Where it means to come down: (surface, point on it).
    pub target: Option<(u64, Vec2)>,
    /// World time it stepped into the air.
    pub since: f64,
    /// The near paws make the next pair of prints (else the far ones).
    pub near: bool,
}

impl Sky {
    /// Distance along the flight and the flight's length.
    fn along(&self, x: f32) -> (f32, f32) {
        let dir = if self.to.x >= self.from.x { 1.0 } else { -1.0 };
        ((x - self.from.x) * dir, (self.to.x - self.from.x).abs())
    }

    /// Height (world y) of the body's line at world x.
    pub fn ramp(&self, x: f32) -> f32 {
        let (u, len) = self.along(x);
        if len < 1.0 {
            return self.to.y;
        }
        self.from.y + (self.to.y - self.from.y) * (u / len).clamp(0.0, 1.0)
    }

    /// Height (world y) of the step a paw at world x stands on. The risers
    /// are steep but smooth, so a swinging paw never pops.
    pub fn step_at(&self, x: f32) -> f32 {
        let (u, len) = self.along(x);
        if len < 1.0 || self.tread <= 0.0 {
            return self.to.y;
        }
        // Treads centred on whole steps, risers half-way between.
        let q = u / self.tread;
        let m = q.floor();
        let k = (m + smoothstep(0.42, 0.58, q - m)) * self.tread;
        self.from.y + (self.to.y - self.from.y) * (k / len).clamp(0.0, 1.0)
    }
}

/// A frosty paw print left on the screen glass while walking on air.
#[derive(Clone, Copy, Debug)]
pub struct GlassPrint {
    pub pos: Vec2,
    /// Direction the toes point (radians, 0 = +x).
    pub ang: f32,
    /// Width of the print (world units).
    pub size: f32,
    /// Seconds since the paw touched the glass.
    pub age: f32,
    /// Made by a far-side paw (drawn a little smaller and fainter).
    pub far: bool,
    pub seed: u32,
}

/// How long a glass paw print lasts, and how many are kept at most.
pub const GLASS_PRINT_LIFE: f32 = 10.0;
pub const GLASS_PRINTS_MAX: usize = 96;

/// Clicks closer together than this count as one petting session.
const PET_COMBO: f64 = 3.5;
/// A snap: aiming at the pointer, the bite, the whole thing.
pub const SNAP_AIM: f32 = 0.3;
pub const SNAP_BITE: f32 = 0.42;
pub const SNAP_TIME: f32 = 0.95;
/// How long the bite sparkle at the pointer lasts.
pub const CHOMP_LIFE: f32 = 0.55;
/// Steepest invisible staircase (rise over run), and the longest trip.
const SKY_SLOPE: f32 = 0.6;
const SKY_TRIP: f64 = 55.0;

/// How much bigger the dog is drawn than its base proportions. The art in
/// `render::dog` and the hit box / mouth below both use it.
pub const DOG_SIZE: f32 = 1.4;

/// Where the front and hind paws touch the ground, in base units ahead of
/// [`Dog::pos`] (multiply by `scale * DOG_SIZE`, mirrored by `face`).
pub const FRONT_PAW: f32 = 15.0;
pub const HIND_PAW: f32 = -14.0;

const CARROT: u32 = 0xf07b1d;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carry {
    None,
    Cursor,
    Carrot,
}

/// World times before which a trick is not repeated (keeps the dog lively
/// but not hyperactive).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Cooldowns {
    tail: f64,
    dive: f64,
    scratch: f64,
    zoom: f64,
    bow: f64,
    dig: f64,
    surprise: f64,
    /// Balls that merely roll by (wind-made rollers) are chased now and then.
    chase: f64,
    snap: f64,
    /// The next walk on air.
    sky: f64,
    /// Reacting to a snowball rolling or flying at it.
    ball: f64,
    /// Fetching a toy that is lying about, unasked.
    toy: f64,
}

#[derive(Clone, Debug)]
pub struct Dog {
    /// Point on the ground between the paws.
    pub pos: Vec2,
    pub vel: Vec2,
    /// +1 facing right, -1 facing left.
    pub face: f32,
    /// Smoothed facing for drawing the turn.
    pub turn: f32,
    pub scale: f32,
    pub coat: DogCoat,
    pub state: DogState,
    pub timer: f32,
    pub dur: f32,
    pub target_x: f32,
    pub support: Option<u64>,
    /// Walk-cycle phase.
    pub gait: f32,
    pub wag: f32,
    pub wag_speed: f32,
    /// Snow on its back, 0..1.
    pub snow_on: f32,
    /// How deep the paws are in the snow.
    pub sink: f32,
    pub pant: f32,
    pub blink: f32,
    pub hearts: f32,
    pub bubble: Option<(&'static str, f32)>,
    pub carrying: Carry,
    pub legs_out: f32,
    /// Height of a little hop in place (catching flakes, diving, play bow).
    pub hop: f32,
    /// Smoothed horizontal speed in world units per second (signed).
    pub speed: f32,
    pub(crate) prev_x: f32,
    /// Lean into acceleration, radians (+ = nose down in the facing direction).
    pub lean: f32,
    /// Ear angle from a spring: negative = blown back, positive = perked up.
    pub ear: f32,
    pub(crate) ear_v: f32,
    /// Head pitch towards the pointer, radians (+ = looking down).
    pub look: f32,
    /// Landing squash, 0..1 (decays quickly).
    pub squash: f32,
    /// Cute head tilt, radians.
    pub tilt: f32,
    pub(crate) tilt_t: f32,
    pub(crate) hop_v: f32,
    pub(crate) step_acc: f32,
    pub(crate) zoom_left: u32,
    pub(crate) press: Option<(Vec2, f64, bool)>,
    pub(crate) cursor_home: Vec2,
    pub(crate) cursor_set: Option<Vec2>,
    pub(crate) next_snatch: f64,
    pub(crate) idle_cursor: f32,
    pub(crate) last_cursor: Option<Vec2>,
    pub(crate) gone: bool,
    /// The bubble text that has already made its sound.
    pub(crate) voiced: Option<&'static str>,
    pub seed: u32,
    /// Snowball held in the mouth while fetching (kept at [`Dog::mouth`]).
    pub ball: Option<u32>,
    /// Running over because of a whistle: full gallop, a leap at the end,
    /// hearts on arrival.
    pub whistled: bool,
    /// Step of a multi-part trick. Dive: 0 listening, 1 leaping, 2 head
    /// buried in the snow. Dig: 0 digging, 1 covering a buried carrot.
    pub phase: u8,
    /// World x of the hole the front paws are digging (or of the crater
    /// the head dived into).
    pub dig_x: f32,
    /// The last paw that touched the ground was a front paw.
    pub paw_front: bool,
    pub(crate) arrive: bool,
    pub(crate) prev_state: DogState,
    pub(crate) beat: f32,
    pub(crate) wiggle: f32,
    pub(crate) wiggle_dir: f32,
    pub(crate) fetch_home: Vec2,
    pub(crate) bury: bool,
    /// Carrots it buried: (surface, x relative to the surface).
    pub(crate) buried: Vec<(u64, f32)>,
    pub(crate) cool: Cooldowns,
    /// Walking on air (goose-style roaming), if it is.
    pub sky: Option<Sky>,
    /// Walking pace (1 = a walk; more is a trot).
    pub pace: f32,
    /// Pats in the current petting session, and when the last one came.
    pub pets: u32,
    pub(crate) last_pet: f64,
    /// Burst of hearts after a pat, 1 → 0.
    pub burst: f32,
    /// Hind leg kicking during a belly rub, 1 → 0.
    pub kick: f32,
    /// Bite sparkle left by a snap: (world point, age in seconds).
    pub chomp: Option<(Vec2, f32)>,
    /// Where the eyes look: a direction in the dog's own frame (+x ahead,
    /// +y down), length 0..1.
    pub gaze: Vec2,
    /// Interest in a pointer moving in front of its nose, 0..1.
    pub(crate) attn: f32,
    pub(crate) snaps: u8,
    /// Which way it was bowled over (+1 = rolling forwards).
    pub spin: f32,
    /// The snowball it last reacted to (it may go after it).
    pub(crate) ball_seen: Option<u32>,
    /// The state it is blending out of, that state's clock when it ended,
    /// and seconds since the change (the renderer cross-fades poses).
    pub(crate) from: DogState,
    pub(crate) from_timer: f32,
    pub(crate) from_dur: f32,
    pub(crate) since: f32,
    /// Diving for a pointer buried in the snow.
    pub(crate) pointer_dive: bool,
    /// The toy in its mouth (drawn with the head), and its colour.
    pub toy: Option<(Toy, Color)>,
    /// A toy (or treat) it is keen to go and get.
    pub want: Option<u32>,
    /// Doing a trick it was asked for (it is not cut short).
    pub trick: bool,
    /// A trick (or a nap) asked for while it could not do it (in the air).
    pub(crate) queued: Option<Ask>,
    /// Leaps made to get to a toy (or back to the pointer with it); after
    /// a couple it pops over instead.
    pub(crate) hops: u8,
    /// How hard it is pulling in a tug of war, 0..1.
    pub tug: f32,
    /// Whistled to this point (it runs to it rather than to the pointer).
    pub call_to: Option<Vec2>,
}

impl Dog {
    fn set(&mut self, s: DogState, dur: f32) {
        self.trick = false;
        if s != self.state {
            self.from = self.state;
            self.from_timer = self.timer;
            self.from_dur = self.dur;
            self.since = 0.0;
        }
        self.state = s;
        self.timer = 0.0;
        self.dur = dur;
    }

    /// Where the mouth is (what it carries sits here).
    pub fn mouth(&self) -> Vec2 {
        let s = self.scale * DOG_SIZE;
        let (fx, up) = match self.state {
            DogState::Dig | DogState::Sniff | DogState::Dive | DogState::PlayBow | DogState::Nudge(_) => (38.0, -24.0),
            DogState::Sit | DogState::Pet | DogState::Bark | DogState::Munch => (27.0, -40.0),
            DogState::Chew(_) => (33.0, -14.0),
            DogState::Tug(_) => (36.0, -27.0),
            DogState::Beg(_) => (28.0, -45.0),
            DogState::Snap => (45.0, -31.0),
            DogState::Dance => (30.0, -58.0),
            _ => (39.0, -34.0),
        };
        self.pos + v2(self.face * fx * s, up * s - self.hop)
    }

    /// Standing on an invisible step in mid-air.
    pub fn in_sky(&self) -> bool {
        self.sky.is_some()
    }

    /// The state the renderer blends out of, that state's clock, and how
    /// far the blend has got (seconds).
    pub fn blend(&self) -> (DogState, f32, f32, f32) {
        (self.from, self.from_timer + self.since, self.from_dur, self.since)
    }

    /// World x where the front (or hind) paws touch the ground.
    pub fn paw_x(&self, front: bool) -> f32 {
        self.pos.x + self.face * if front { FRONT_PAW } else { HIND_PAW } * self.scale * DOG_SIZE
    }

    /// Rough hit box for clicks.
    pub fn contains(&self, p: Vec2) -> bool {
        let s = self.scale * DOG_SIZE;
        let c = self.pos + v2(self.face * 8.0 * s, -26.0 * s - self.hop);
        (p.x - c.x).abs() < 38.0 * s && (p.y - c.y).abs() < 27.0 * s
    }

    pub fn is_airborne(&self) -> bool {
        matches!(self.state, DogState::Jump | DogState::Fall | DogState::Pounce | DogState::Held)
    }
}

const WALK: f32 = 70.0;
const RUN: f32 = 280.0;
const ZOOM: f32 = 430.0;

/// Mousing dive: seconds spent listening, take-off speed, seconds with
/// the head in the snow.
const DIVE_LISTEN: f32 = 0.9;
const DIVE_HOP: f32 = 470.0;
const DIVE_BURIED: f32 = 0.75;

/// How long the whole dive takes at monitor scale `s`.
fn dive_time(s: f32) -> f32 {
    DIVE_LISTEN + 2.0 * DIVE_HOP * s / GRAVITY + DIVE_BURIED
}

/// A little hop in place (or a bounce on the invisible stairs).
fn hop_step(d: &mut Dog, dt: f32) {
    if d.hop > 0.0 || d.hop_v > 0.0 {
        d.hop_v -= GRAVITY * dt;
        d.hop += d.hop_v * dt;
        if d.hop <= 0.0 {
            d.hop = 0.0;
            d.hop_v = 0.0;
        }
    }
}

/// When (seconds) and where (world x) something flying at `p` with
/// velocity `v` comes down through height `y`, if it does.
fn falls_to(p: Vec2, v: Vec2, y: f32) -> Option<(f32, f32)> {
    let disc = v.y * v.y + 2.0 * GRAVITY * (y - p.y);
    if disc < 0.0 {
        return None;
    }
    let t = (-v.y + disc.sqrt()) / GRAVITY;
    (t >= 0.0).then_some((t, p.x + v.x * t))
}

/// Jump to snap something out of the air: a hop that gets the mouth up
/// to it just as it comes down there. True if it jumped.
fn dog_jump_for(d: &mut Dog, p: Vec2, v: Vec2, k: f32) -> bool {
    if d.hop > 0.0 {
        return false;
    }
    let m = d.mouth();
    let h = 30.0 * k;
    let up = (2.0 * h / GRAVITY).sqrt();
    let Some((t, x)) = falls_to(p, v, m.y - h) else { return false };
    if t > up + 0.03 || (x - m.x).abs() > 30.0 * k {
        return false;
    }
    d.hop_v = (2.0 * GRAVITY * h).sqrt();
    d.hop = 0.01;
    d.ear_v += 5.0;
    true
}

/// The ledge the dog stands on this frame.
#[derive(Clone, Copy)]
struct Ground {
    sid: u64,
    si: usize,
    x0: f32,
    x1: f32,
    /// Snow depth and powderiness under the dog.
    snow: f32,
    powder: f32,
}

impl World {
    pub fn dog_at(&self, p: Vec2) -> bool {
        self.dog.as_ref().map(|d| !d.gone && d.contains(p)).unwrap_or(false)
    }

    /// Mouse pressed on the dog (pet on click, carry on drag).
    pub fn dog_press(&mut self, p: Vec2) -> bool {
        let time = self.time;
        let Some(d) = self.dog.as_mut() else { return false };
        if !d.contains(p) {
            return false;
        }
        d.press = Some((p, time, false));
        true
    }

    pub fn dog_pressed(&self) -> bool {
        self.dog.as_ref().map(|d| d.press.is_some()).unwrap_or(false)
    }

    pub fn dog_release(&mut self) {
        let vel = self.cursor.vel;
        let Some(mut d) = self.dog.take() else { return };
        match d.press.take() {
            Some((_, _, true)) => {
                d.vel = v2(vel.x.clamp(-1500.0, 1500.0), vel.y.clamp(-1500.0, 900.0));
                d.support = None;
                d.sky = None;
                d.set(DogState::Fall, 0.0);
            }
            Some((_, _, false)) => self.dog_petted(&mut d),
            None => {}
        }
        self.dog = Some(d);
    }

    /// A pat. Pats in quick succession escalate: a happy wiggle, a dance
    /// on the hind legs, rolling over for a belly rub, then zoomies.
    fn dog_petted(&mut self, d: &mut Dog) {
        let now = self.time;
        let s = d.scale;
        if now - d.last_pet > PET_COMBO {
            d.pets = 0;
        }
        d.pets += 1;
        d.last_pet = now;
        d.hearts = 1.0;
        d.burst = 1.0;
        // Ears flop back, the tail goes round and round.
        d.ear_v -= 7.0;
        d.wag_speed = 34.0;
        d.attn = 0.0;
        // No snapping at the hand that pats it.
        d.cool.snap = d.cool.snap.max(now + 2.5);
        let x = d.pos.x;
        if d.is_airborne() {
            d.bubble = Some(("♥", 1.2));
            d.voiced = None;
            return;
        }
        let n = d.pets;
        if d.state == DogState::Belly {
            // A good scratch: the hind leg kicks.
            d.kick = 1.0;
            d.dur = d.dur.max(d.timer + 2.2).min(d.timer + 4.0);
            if n >= 7 {
                self.dog_pet_zoomies(d);
            } else if n % 2 == 0 {
                self.events.push(Event::Yip { x });
            } else {
                d.bubble = Some(("♥", 1.0));
                d.voiced = None;
            }
            return;
        }
        let hop = |d: &mut Dog, v: f32| {
            if d.hop <= 0.0 {
                d.hop_v = v * s;
                d.hop = 0.01;
            }
        };
        match n {
            1 if self.rng.chance(0.75) => {
                d.set(DogState::Pet, 1.7);
                d.bubble = Some(("♥", 1.3));
                d.voiced = None;
                hop(d, 130.0);
            }
            1 | 2 => {
                d.set(DogState::Dance, 1.7);
                self.events.push(Event::Yip { x });
                hop(d, 170.0);
            }
            3 | 4 if self.rng.chance(0.65) => {
                d.set(DogState::Belly, 3.2);
                d.bubble = Some(("♥", 1.3));
                d.voiced = None;
            }
            3 | 4 => {
                d.set(DogState::Dance, 1.7);
                self.events.push(Event::Yip { x });
                hop(d, 190.0);
            }
            _ => self.dog_pet_zoomies(d),
        }
    }

    /// Too much love: a burst of zoomies (or a dance, without room to run).
    fn dog_pet_zoomies(&mut self, d: &mut Dog) {
        let s = d.scale;
        let room = d.sky.is_none() && d.support.and_then(|id| self.surface(id)).map(|f| f.rect.w > 340.0 * s).unwrap_or(false);
        self.events.push(Event::Yip { x: d.pos.x });
        d.pets = 0;
        if room {
            d.zoom_left = self.rng.range_i(3, 6) as u32;
            d.target_x = d.pos.x + d.face * 120.0 * s;
            d.cool.zoom = self.time + 30.0;
            d.hearts = 1.0;
            d.set(DogState::Zoomies, 6.0);
        } else {
            d.set(DogState::Dance, 1.9);
        }
    }

    /// Call the dog over to the pointer. On the same ledge it runs over;
    /// anywhere else it pops up on the ground below the pointer.
    pub fn call_dog(&mut self) {
        if self.cursor.valid {
            let c = self.cursor.pos;
            self.dog_call(c, false);
        }
    }

    /// Call the dog over to `c`: a whistle sends it to exactly that spot,
    /// a call has it follow the pointer along the ledge.
    fn dog_call(&mut self, c: Vec2, whistle: bool) {
        let spot = self.dog_spot(c);
        let Some(mut d) = self.dog.take() else { return };
        let same = match (d.support, spot) {
            (Some(a), Some((b, _, _))) => a == b && !d.is_airborne(),
            _ => false,
        };
        if spot.is_some() {
            // Down from the sky, whatever it was doing up there.
            d.sky = None;
        }
        if same {
            // Drops whatever it has (the pointer is let go, not moved).
            self.dog_drop_all(&mut d);
            d.target_x = c.x;
            d.whistled = whistle;
            d.call_to = if whistle { Some(c) } else { None };
            d.arrive = false;
            d.set(DogState::Come, 10.0);
        } else if let Some((sid, x, y)) = spot {
            self.dog_drop_all(&mut d);
            let s = d.scale;
            self.spawn_puffs(d.pos - v2(0.0, 14.0 * s), 10, 120.0, s);
            d.pos = v2(x, y);
            d.prev_x = x;
            d.vel = Vec2::ZERO;
            d.support = Some(sid);
            d.set(DogState::Sit, if whistle { 2.5 } else { 2.0 });
            if whistle {
                d.hearts = 1.0;
            }
            self.spawn_puffs(d.pos - v2(0.0, 10.0 * s), 14, 140.0, s);
        }
        d.bubble = Some(("Woof!", 1.2));
        d.wag_speed = if whistle { 26.0 } else { 22.0 };
        self.dog = Some(d);
    }

    /// Ground below a point: (surface, x, top). Prefers the closest ledge
    /// under the point, then the taskbar or floor of its monitor.
    fn dog_spot(&self, p: Vec2) -> Option<(u64, f32, f32)> {
        let m = self.monitor_at(p).or_else(|| self.monitors.first())?;
        let s = m.scale;
        let mut best: Option<(u64, f32, f32)> = None;
        for f in self.surfaces.iter() {
            if !f.active() || f.rect.w < 80.0 * s || !m.rect.intersects(&f.rect) {
                continue;
            }
            let x = p.x.clamp(f.rect.x + 30.0 * s, f.x1() - 30.0 * s).clamp(m.rect.x + 30.0 * s, m.rect.right() - 30.0 * s);
            if x < f.rect.x || x >= f.x1() || (x - p.x).abs() > 40.0 * s {
                continue;
            }
            let lx = x - f.rect.x;
            if f.hf.cell_of(lx).map(|i| !f.exposed[i]).unwrap_or(true) {
                continue;
            }
            let top = f.rect.y - f.hf.height_at(lx);
            if top >= p.y - 4.0 && best.map(|(_, _, t)| top < t).unwrap_or(true) {
                best = Some((f.id, x, top));
            }
        }
        best.or_else(|| {
            let g = self
                .surfaces
                .iter()
                .filter(|f| f.active() && matches!(f.kind, SurfaceKind::Taskbar | SurfaceKind::Floor) && m.rect.intersects(&f.rect))
                .min_by(|a, b| a.rect.y.partial_cmp(&b.rect.y).unwrap())?;
            let x = p.x.clamp(g.rect.x.max(m.rect.x) + 40.0 * s, g.x1().min(m.rect.right()) - 40.0 * s);
            Some((g.id, x, g.rect.y - g.hf.height_at(x - g.rect.x)))
        })
    }

    fn spawn_dog(&mut self) {
        // Appear with a puff on the ground below the pointer (or on the
        // first monitor's taskbar), so it is easy to find.
        let Some(m) = self.monitors.first().copied() else { return };
        let probe = if self.cursor.valid { self.cursor.pos } else { v2(m.rect.x + 300.0 * m.scale, m.rect.y + 10.0) };
        let s = self.monitor_at(probe).map(|mm| mm.scale).unwrap_or(m.scale);
        let (x, y, sid) = match self.dog_spot(probe) {
            Some((id, x, y)) => (x, y, Some(id)),
            None => (m.rect.x + 40.0 * s, m.work.bottom(), None),
        };
        self.spawn_puffs(v2(x, y - 10.0 * s), 16, 150.0, s);
        let seed = self.rng.next_u32();
        let now = self.time;
        self.dog = Some(Dog {
            pos: v2(x, y),
            vel: Vec2::ZERO,
            face: 1.0,
            turn: 1.0,
            scale: s,
            coat: self.cfg.dog.coat,
            state: DogState::Enter,
            timer: 0.0,
            dur: 2.5,
            target_x: x + 120.0 * s,
            support: sid,
            gait: 0.0,
            wag: 0.0,
            wag_speed: 10.0,
            snow_on: 0.0,
            sink: 0.0,
            pant: 0.0,
            blink: 0.0,
            hearts: 0.0,
            bubble: Some(("Woof!", 1.6)),
            carrying: Carry::None,
            legs_out: 0.0,
            hop: 0.0,
            hop_v: 0.0,
            speed: 0.0,
            prev_x: x,
            lean: 0.0,
            ear: 0.0,
            ear_v: 0.0,
            look: 0.0,
            squash: 0.0,
            tilt: 0.0,
            tilt_t: 0.0,
            step_acc: 0.0,
            zoom_left: 0,
            press: None,
            cursor_home: Vec2::ZERO,
            cursor_set: None,
            next_snatch: now + 45.0 + self.rng.range(0.0, 60.0) as f64,
            idle_cursor: 0.0,
            last_cursor: None,
            gone: false,
            voiced: None,
            seed,
            ball: None,
            whistled: false,
            phase: 0,
            dig_x: x,
            paw_front: false,
            arrive: false,
            prev_state: DogState::Enter,
            beat: 0.0,
            wiggle: 0.0,
            wiggle_dir: 0.0,
            fetch_home: v2(x, y),
            bury: false,
            buried: Vec::new(),
            // Settle in before the first tricks.
            cool: Cooldowns {
                tail: now + 60.0,
                dive: now + 10.0,
                scratch: now + 20.0,
                zoom: now + 15.0,
                bow: now + 5.0,
                dig: now,
                surprise: now + 120.0,
                chase: now,
                snap: now + 3.0,
                sky: now + 100.0 + self.rng.range(0.0, 120.0) as f64,
                ball: now,
                toy: now + 40.0,
            },
            sky: None,
            pace: 1.0,
            pets: 0,
            last_pet: -100.0,
            burst: 0.0,
            kick: 0.0,
            chomp: None,
            gaze: Vec2::ZERO,
            attn: 0.0,
            snaps: 0,
            spin: 1.0,
            ball_seen: None,
            from: DogState::Enter,
            from_timer: 0.0,
            from_dur: 0.0,
            since: 10.0,
            pointer_dive: false,
            toy: None,
            want: None,
            trick: false,
            queued: None,
            hops: 0,
            tug: 0.0,
            call_to: None,
        });
    }

    fn surface_top(&self, sid: u64, x: f32) -> Option<(f32, f32, f32)> {
        let s = self.surface(sid)?;
        if !s.active() || x < s.rect.x - 2.0 || x > s.x1() + 2.0 {
            return None;
        }
        let lx = (x - s.rect.x).clamp(0.0, s.rect.w - 0.01);
        let snow = s.hf.height_at(lx);
        let top = s.rect.y - snow - s.ice.height_at(lx);
        let powder = s.hf.cell_of(lx).map(|i| s.snow_state(i).powder).unwrap_or(0.0);
        Some((top, snow, powder))
    }

    /// Snow under world x on surface `si`: (depth, powder 0..1, density).
    fn snow_at(&self, si: usize, x: f32) -> (f32, f32, f32) {
        let Some(sf) = self.surfaces.get(si) else { return (0.0, 0.0, 0.3) };
        let lx = x - sf.rect.x;
        match sf.hf.cell_of(lx) {
            Some(i) if sf.exposed.get(i).copied().unwrap_or(false) => (sf.hf.height_at(lx), sf.snow_state(i).powder, sf.hf.d[i]),
            _ => (0.0, 0.0, 0.3),
        }
    }

    /// Deepest snow in [a, b) on surface `si`.
    fn snow_max_in(&self, si: usize, a: f32, b: f32) -> f32 {
        let Some(sf) = self.surfaces.get(si) else { return 0.0 };
        let n = sf.hf.len();
        let i0 = (((a - sf.rect.x) / CELL).floor().max(0.0) as usize).min(n);
        let i1 = (((b - sf.rect.x) / CELL).ceil().max(0.0) as usize).min(n);
        sf.hf.h[i0..i1.max(i0)].iter().cloned().fold(0.0, f32::max)
    }

    /// How strongly the snow at world x smells of footprints (0..1).
    fn prints_at(&self, si: usize, x: f32) -> f32 {
        let Some(sf) = self.surfaces.get(si) else { return 0.0 };
        sf.hf.cell_of(x - sf.rect.x).and_then(|i| sf.prints.get(i).copied()).unwrap_or(0.0)
    }

    /// Scoop up to `per_cell` of snow from each column within `half` of
    /// world x. Returns the area taken and its mean density, so it can be
    /// put down again elsewhere without changing the snow's mass.
    fn dog_take(&mut self, si: usize, x: f32, half: f32, per_cell: f32) -> (f32, f32) {
        self.dog_carve(si, x, half, 0.0, per_cell)
    }

    /// Put `area` of snow of density `dens` down around world x. Returns
    /// what did not fit.
    fn dog_put(&mut self, si: usize, x: f32, area: f32, radius: f32, dens: f32) -> f32 {
        let Some(sf) = self.surfaces.get_mut(si) else { return area };
        if area <= 0.0 {
            return 0.0;
        }
        let w = sf.hf.width();
        let lx = (x - sf.rect.x).clamp(0.0, (w - 0.01).max(0.0));
        let cap = sf.max_depth * 2.0;
        sf.quiet = 0.0;
        sf.hf.deposit_dens(lx, area, radius, cap, dens)
    }

    /// Throw snow the dog dug up. It keeps the density of the snow it came
    /// from; if there is no room for more flying snow it lands right away.
    fn dog_spray(&mut self, si: usize, at: Vec2, vel: Vec2, area: f32, dens: f32, s: f32) {
        if area <= 0.0 {
            return;
        }
        let n0 = self.debris.len();
        self.spawn_spray(at, vel, area, s, 0, false);
        if self.debris.len() > n0 {
            if let Some(db) = self.debris.last_mut() {
                db.dens = dens;
            }
        } else {
            self.dog_put(si, at.x + vel.x * 0.3, area, 6.0 * s, dens);
        }
    }

    /// Press a mark into the snow. Packed snow gives way less.
    fn dog_print(&mut self, si: usize, x: f32, half: f32, strength: f32, kind: u8) {
        let Some(sf) = self.surfaces.get(si) else { return };
        let Some(i) = sf.hf.cell_of(x - sf.rect.x) else { return };
        if !sf.exposed.get(i).copied().unwrap_or(false) {
            return;
        }
        let give = ((0.62 - sf.hf.d[i]) / 0.4).clamp(0.15, 1.0);
        self.stamp_print(si, x, half, (strength * give).clamp(0.0, 1.0), kind);
    }

    /// One paw touches down while walking or running.
    fn dog_footfall(&mut self, si: usize, d: &Dog, running: bool, s: f32) {
        let k = s * DOG_SIZE;
        let x = d.paw_x(d.paw_front);
        let (snow, powder, _) = self.snow_at(si, x);
        if snow < 0.6 * s {
            return;
        }
        // Deeper, crisper prints in powder; galloping leaves long tracks.
        let (half, kind, base) = if running { (4.5 * k, PRINT_TRACK, 0.55) } else { (3.5 * k, PRINT_PAW, 0.4) };
        self.dog_print(si, x, half, base + 0.45 * powder, kind);
        let amount = (0.15 + 0.85 * (d.sink / (11.0 * s)).min(1.0)) * if running { 1.0 } else { 0.6 };
        self.events.push(Event::Paw { amount, x });
        // Galloping through deep snow kicks some of it up behind.
        if running && !d.paw_front && d.sink > 4.0 * s {
            let (area, dens) = self.dog_take(si, x, 3.0 * k, 0.5 * s);
            let vel = v2(-d.face * self.rng.range(40.0, 120.0), -self.rng.range(60.0, 160.0)) * s;
            self.dog_spray(si, v2(x, d.pos.y - 6.0 * s), vel, area, dens, s);
        }
    }

    /// All four paws come down after a jump.
    fn dog_land_prints(&mut self, si: usize, d: &Dog, impact: f32, s: f32) {
        let k = s * DOG_SIZE;
        let strength = (impact / 900.0).clamp(0.3, 1.0);
        let mut any = false;
        for front in [true, false] {
            let x = d.paw_x(front);
            if self.snow_at(si, x).0 > 0.6 * s {
                self.dog_print(si, x, 4.0 * k, strength, PRINT_PAW);
                any = true;
            }
        }
        if any {
            self.events.push(Event::Paw { amount: strength * 0.8, x: d.pos.x });
        }
    }

    pub(crate) fn update_dog(&mut self, dt: f32) {
        self.cursor_request = None;
        // Frosty prints on the glass fade away.
        for g in self.glass_prints.iter_mut() {
            g.age += dt;
        }
        self.glass_prints.retain(|g| g.age < GLASS_PRINT_LIFE);
        if let Some(fx) = self.whistle_fx.as_mut() {
            fx.age += dt;
        }
        if self.whistle_fx.map(|fx| fx.age >= WHISTLE_FX_LIFE).unwrap_or(false) {
            self.whistle_fx = None;
        }
        let stay = self.cfg.dog.enabled && self.quitting.is_none();
        if stay && self.dog.is_none() && !self.monitors.is_empty() && !self.surfaces.is_empty() {
            self.spawn_dog();
        }
        let Some(mut d) = self.dog.take() else { return };
        if !stay && d.state != DogState::Leave && !d.is_airborne() {
            self.dog_drop_all(&mut d);
            d.set(DogState::Leave, 4.0);
        }
        d.coat = self.cfg.dog.coat;
        self.step_dog(&mut d, dt);
        if d.gone {
            self.dog_release_ball(&mut d, Vec2::ZERO);
        } else {
            self.dog = Some(d);
        }
    }

    fn step_dog(&mut self, d: &mut Dog, dt: f32) {
        let s = self.scale_at(d.pos);
        d.scale = s;
        self.dog_state_changed(d);
        d.timer += dt;
        d.since += dt;
        d.burst = (d.burst - dt * 1.3).max(0.0);
        d.kick = (d.kick - dt * 1.2).max(0.0);
        if let Some((_, age)) = d.chomp.as_mut() {
            *age += dt;
        }
        if d.chomp.map(|(_, age)| age > CHOMP_LIFE).unwrap_or(false) {
            d.chomp = None;
        }
        d.wag += d.wag_speed * dt;
        let relaxed_wag = if self.cfg.weather == crate::weather::WeatherPreset::Relax { 6.0 } else { 8.0 };
        d.wag_speed += (relaxed_wag - d.wag_speed) * (1.5 * dt).min(1.0);
        d.hearts = (d.hearts - dt * 0.6).max(0.0);
        d.pant = (d.pant - dt * 0.15).max(0.0);
        d.blink -= dt;
        if d.blink < -3.5 - (d.seed % 7) as f32 * 0.4 {
            d.blink = 0.15;
        }
        // A new speech bubble comes with a sound.
        match d.bubble {
            Some((text, _)) if d.voiced != Some(text) => {
                match text {
                    "Woof!" => self.events.push(Event::Bark { x: d.pos.x }),
                    "♥" => self.events.push(Event::Whine { x: d.pos.x }),
                    _ => {}
                }
                d.voiced = Some(text);
            }
            Some(_) => {}
            None => d.voiced = None,
        }
        if let Some((_, life)) = d.bubble.as_mut() {
            *life -= dt;
        }
        if d.bubble.map(|(_, l)| l <= 0.0).unwrap_or(false) {
            d.bubble = None;
        }
        d.turn += (d.face - d.turn) * (10.0 * dt).min(1.0);
        if self.snowing && !d.is_airborne() && d.state != DogState::Sleep {
            d.snow_on = (d.snow_on + self.weather.current.intensity * 0.012 * dt).min(1.0);
        }

        // Mouse: drag the dog around.
        let start_drag = match d.press {
            Some((p0, _, false)) => self.cursor.valid && (self.cursor.pos - p0).len() > 6.0 * s,
            _ => false,
        };
        if start_drag {
            if let Some(p) = d.press.as_mut() {
                p.2 = true;
            }
            d.support = None;
            d.sky = None;
            self.dog_drop_all(d);
            d.set(DogState::Held, 0.0);
        }
        if d.state == DogState::Held {
            if self.cursor.valid {
                d.pos = self.cursor.pos + v2(0.0, 26.0 * s);
            }
            d.legs_out = 1.0;
            d.wag_speed = 18.0;
            self.dog_state_changed(d);
            return;
        }

        self.dog_cursor_watch(d, dt);

        // Riding along with a moving window.
        if let Some(sid) = d.support {
            if let Some(sf) = self.surface(sid) {
                if sf.moved != Vec2::ZERO {
                    d.pos += sf.moved;
                    d.dig_x += sf.moved.x;
                }
            }
        }

        if d.is_airborne() {
            self.dog_air(d, dt, s);
        } else {
            self.dog_ground_step(d, dt, s);
        }
        // Thrown off the side of the desktop: like everything thrown, it
        // comes back in on the other side (the world loops sideways).
        if d.state == DogState::Fall && self.cfg.dog.enabled && self.quitting.is_none() {
            self.dog_wrap(d, s);
        }
        // Fell off the bottom of the world: come back on the ground.
        if d.pos.y > self.bounds.bottom() + 200.0 || d.pos.x < self.bounds.left() - 400.0 || d.pos.x > self.bounds.right() + 400.0 {
            if d.state == DogState::Leave {
                d.gone = true;
                return;
            }
            self.dog_release_ball(d, Vec2::ZERO);
            let (seed, buried, cool) = (d.seed, std::mem::take(&mut d.buried), d.cool);
            self.spawn_dog();
            if let Some(nd) = self.dog.take() {
                *d = Dog { seed, buried, cool, ..nd };
            }
        }
        self.dog_secondary_motion(d, dt);
        self.dog_state_changed(d);
        self.dog_hold_ball(d);
        if d.carrying == Carry::Cursor && d.cursor_set.is_some() {
            let m = d.mouth();
            d.cursor_set = Some(m);
            self.cursor_request = Some(m);
        }
    }

    /// Things that happen whenever the dog starts doing something new.
    fn dog_state_changed(&mut self, d: &mut Dog) {
        if d.state == d.prev_state {
            return;
        }
        d.prev_state = d.state;
        let s = d.scale;
        let k = s * DOG_SIZE;
        // Only fetching keeps a snowball in the mouth (a toy is also kept
        // while chewing, tugging or jumping down with it); only running off
        // with a carrot (or burying it) keeps that.
        let keep_toy = matches!(d.state, DogState::Tug(_)) || (d.toy.is_some() && matches!(d.state, DogState::Chew(_) | DogState::Jump | DogState::Fall));
        if d.ball.is_some() && !matches!(d.state, DogState::Fetch(_)) && !keep_toy {
            let v = v2(d.speed, -40.0 * s);
            self.dog_release_ball(d, v);
        }
        if d.carrying == Carry::Carrot && !matches!(d.state, DogState::Jump | DogState::Fall | DogState::Flee | DogState::Dig | DogState::StealNose(_)) {
            self.dog_drop_carrot(d);
        }
        if d.state != DogState::Jump {
            d.arrive = false;
        }
        if d.state != DogState::Come {
            d.whistled = false;
            d.call_to = None;
        }
        if !matches!(d.state, DogState::Tug(_)) {
            d.tug = 0.0;
        }
        if d.state != DogState::Dig {
            d.bury = false;
        }
        if d.is_airborne() {
            // Off the invisible stairs.
            d.sky = None;
        }
        if d.state != DogState::Snap {
            d.snaps = 0;
        }
        if d.state != DogState::Dive {
            d.pointer_dive = false;
        }
        d.beat = 0.0;
        d.phase = 0;
        match d.state {
            DogState::Snap => d.ear_v += 5.0,
            DogState::Belly => d.wag_speed = 30.0,
            DogState::Grumpy => {
                d.ear_v -= 6.0;
                d.wag_speed = 0.0;
            }
            DogState::Fidget(Fidget::SniffAir) => d.ear_v += 3.0,
            DogState::Fidget(Fidget::Yawn) => d.pant = 0.0,
            DogState::Shake if d.snow_on > 0.08 => self.events.push(Event::Shake { x: d.pos.x }),
            DogState::Dig => d.dig_x = d.paw_x(true) + d.face * 1.0 * k,
            DogState::PlayBow => {
                d.ear_v += 6.0;
                d.wag_speed = 26.0;
            }
            // A big yawn while stretching.
            DogState::Stretch => d.pant = d.pant.max(0.9),
            DogState::Dive => d.ear_v += 8.0,
            DogState::ChaseTail => d.wag_speed = 30.0,
            DogState::Scratch => d.ear_v -= 4.0,
            _ => {}
        }
    }

    /// Let go of everything it carries: the pointer is released where it
    /// is, a carrot drops into the snow, a snowball falls.
    fn dog_drop_all(&mut self, d: &mut Dog) {
        d.cursor_set = None;
        if d.carrying == Carry::Carrot {
            self.dog_drop_carrot(d);
        }
        d.carrying = Carry::None;
        let v = v2(d.speed, 0.0);
        self.dog_release_ball(d, v);
    }

    fn dog_drop_carrot(&mut self, d: &mut Dog) {
        let at = d.mouth();
        let id = self.spawn_decor(DecorKind::Carrot, at, Color::hex(CARROT));
        if let Some(i) = self.body_index(id) {
            self.bodies[i].vel = v2(d.face * 40.0, -60.0) * d.scale;
        }
        d.carrying = Carry::None;
    }

    fn dog_release_ball(&mut self, d: &mut Dog, vel: Vec2) {
        d.toy = None;
        let Some(id) = d.ball.take() else { return };
        if let Some(i) = self.body_index(id) {
            let b = &mut self.bodies[i];
            if !b.held {
                b.vel = vel;
            }
            b.sleep = 0.0;
            b.support = Support::None;
            b.grounded = false;
        }
    }

    /// Keep the fetched snowball (or toy) in the mouth. A toy pulled away
    /// by the pointer stays in the mouth too: that is a tug of war.
    fn dog_hold_ball(&mut self, d: &mut Dog) {
        let Some(id) = d.ball else { return };
        let toy = d.toy.is_some() || matches!(d.state, DogState::Tug(_));
        let keep = matches!(d.state, DogState::Fetch(_)) || (toy && matches!(d.state, DogState::Chew(_) | DogState::Tug(_) | DogState::Jump | DogState::Fall));
        if !keep {
            self.dog_release_ball(d, Vec2::ZERO);
            return;
        }
        let grabbed = self.grab.map(|g| g.body == id).unwrap_or(false);
        if toy && grabbed && !matches!(d.state, DogState::Tug(_)) && !d.is_airborne() {
            self.dog_tug_start(d, id);
        }
        let m = d.mouth();
        let k = d.scale * DOG_SIZE;
        match self.body_index(id) {
            Some(i) if matches!(d.state, DogState::Tug(_)) => {
                // Held between the teeth and the hand.
                let hand = self.grab.filter(|g| g.body == id).map(|g| self.cursor.pos + g.offset).unwrap_or(m);
                let pull = hand - m;
                let b = &mut self.bodies[i];
                let half = b.toy().map(|t| t.extent().0 * b.scale).unwrap_or(b.r);
                let dir = if pull.len() > 1e-3 { pull * (1.0 / pull.len()) } else { v2(-d.face, 0.0) };
                b.pos = m + dir * half.min(pull.len().max(4.0 * k));
                b.angle = dir.y.atan2(dir.x);
                b.vel = Vec2::ZERO;
                b.support = Support::None;
                b.grounded = false;
                b.sleep = 0.0;
            }
            Some(i) if !grabbed && !self.bodies[i].held => {
                let b = &mut self.bodies[i];
                let r = b.r;
                if let Some(t) = b.toy() {
                    // Where the dog draws it with its head (so a click on it
                    // lands): a frisbee hangs below the jaw, a ball or the
                    // duck pokes out in front, a bone or a stick lies across.
                    let (off, ang) = match t {
                        Toy::Frisbee => (v2(d.face * 3.5, 13.0), std::f32::consts::FRAC_PI_2),
                        Toy::Ball => (v2(d.face * 5.5, 2.0), 0.0),
                        Toy::Squeaky => (v2(d.face * 7.0, 1.0), 0.0),
                        Toy::Bone | Toy::Stick => (v2(0.0, 0.5), 0.0),
                    };
                    b.pos = m + off * k;
                    b.angle = ang;
                    b.spin = 0.0;
                } else {
                    b.pos = m + v2(d.face * r * 0.45, r * 0.3);
                }
                b.vel = Vec2::ZERO;
                b.support = Support::None;
                b.grounded = false;
                b.sleep = 0.0;
            }
            _ => {
                d.ball = None;
                d.toy = None;
            }
        }
    }

    /// The pointer took hold of the toy in its mouth: tug of war!
    fn dog_tug_start(&mut self, d: &mut Dog, id: u32) {
        if self.cursor.valid {
            let dx = self.cursor.pos.x - d.pos.x;
            if dx.abs() > 2.0 * d.scale {
                d.face = dx.signum();
            }
        }
        d.toy = None;
        d.ball = Some(id);
        d.bubble = Some(("Grr", 1.2));
        d.voiced = Some("Grr");
        d.ear_v += 5.0;
        d.wag_speed = 30.0;
        d.set(DogState::Tug(id), 30.0);
        self.events.push(Event::Snuffle { x: d.pos.x });
    }

    /// Track whether the user is using the mouse; let go of the pointer
    /// the moment they move it.
    fn dog_cursor_watch(&mut self, d: &mut Dog, dt: f32) {
        d.wiggle = (d.wiggle - dt * 0.9).max(0.0);
        if !self.cursor.valid {
            d.last_cursor = None;
            return;
        }
        let p = self.cursor.pos;
        let s = d.scale;
        let prev = d.last_cursor;
        let moved = prev.map(|q| (p - q).len() > 1.5).unwrap_or(false);
        d.last_cursor = Some(p);
        let ours = d.cursor_set.map(|q| (p - q).len() < 6.0 * s).unwrap_or(false);
        if moved && !ours {
            d.idle_cursor = 0.0;
            // Waving the pointer back and forth near the dog invites it to play.
            if let Some(q) = prev {
                let dx = p.x - q.x;
                if dx.abs() > 2.0 * s {
                    let k = s * DOG_SIZE;
                    let head = d.pos + v2(d.face * 30.0 * k, -40.0 * k);
                    let dir = dx.signum();
                    if (p - head).len() < 260.0 * k && d.wiggle_dir != 0.0 && dir != d.wiggle_dir {
                        d.wiggle = (d.wiggle + 1.0).min(6.0);
                    }
                    d.wiggle_dir = dir;
                }
            }
            if d.cursor_set.is_some() || d.pointer_dive || matches!(d.state, DogState::Stalk | DogState::Pounce | DogState::Carry | DogState::Return) {
                // The user took the pointer back.
                d.cursor_set = None;
                d.pointer_dive = false;
                if d.carrying == Carry::Cursor {
                    d.carrying = Carry::None;
                }
                if !d.is_airborne() {
                    d.set(DogState::Sit, 1.6);
                }
                d.bubble = Some(("?", 1.4));
                d.next_snatch = self.time + 600.0;
            }
        } else if !moved {
            d.idle_cursor += dt;
        }
        if !self.cursor_free && d.cursor_set.is_some() {
            d.cursor_set = None;
            d.carrying = Carry::None;
        }
    }

    fn dog_air(&mut self, d: &mut Dog, dt: f32, s: f32) {
        let prev = d.pos;
        d.vel.y += GRAVITY * dt;
        d.pos += d.vel * dt;
        d.legs_out = (d.legs_out + dt * 4.0).min(1.0);
        if d.vel.x.abs() > 20.0 {
            d.face = d.vel.x.signum();
        }
        // Catch the pointer mid-jump.
        if d.state == DogState::Pounce && d.carrying == Carry::None && self.cursor.valid && (d.mouth() - self.cursor.pos).len() < 22.0 * DOG_SIZE * s {
            d.carrying = Carry::Cursor;
            d.cursor_set = Some(d.mouth());
            d.bubble = Some(("!", 1.0));
        }
        if d.vel.y > 0.0 {
            if let Some((si, top)) = crate::particles::find_landing(&self.surfaces, d.pos.x, prev.y, d.pos.y, None) {
                let sid = self.surfaces[si].id;
                d.pos.y = top;
                d.support = Some(sid);
                let impact = d.vel.y;
                d.squash = (impact / 900.0).clamp(0.0, 1.0);
                d.ear_v -= impact * 0.01;
                d.vel = Vec2::ZERO;
                d.legs_out = 0.0;
                if impact > 350.0 {
                    let deep = self.surface_top(sid, d.pos.x).map(|(_, h, _)| h).unwrap_or(0.0);
                    if deep > 4.0 * s {
                        self.spawn_puffs(d.pos, 8, 90.0 + impact * 0.1, s);
                        d.snow_on = (d.snow_on + 0.2).min(1.0);
                    }
                }
                if impact > 150.0 {
                    self.dog_land_prints(si, d, impact, s);
                }
                match d.state {
                    DogState::Jump if d.arrive => self.dog_arrive(d),
                    // Still bringing a toy back.
                    DogState::Jump | DogState::Fall if d.toy.is_some() && d.ball.is_some() => {
                        let id = d.ball.unwrap_or(0);
                        d.set(DogState::Fetch(id), 12.0);
                    }
                    DogState::Pounce if d.carrying == Carry::Cursor => {
                        d.set(DogState::Carry, 3.0 + self.rng.range(0.0, 1.5));
                        d.target_x = d.pos.x + d.face * self.rng.range(150.0, 320.0) * s;
                        d.pant = 1.0;
                    }
                    DogState::Pounce => {
                        d.set(DogState::Sit, 1.5);
                        d.bubble = Some(("?", 1.2));
                        d.next_snatch = self.time + 180.0;
                    }
                    DogState::Jump if d.carrying == Carry::Carrot => d.set(DogState::Flee, 3.0),
                    _ => d.set(DogState::Shake, if d.snow_on > 0.3 { 0.9 } else { 0.01 }),
                }
                // Asked for a trick (or a nap) on the way down.
                if let Some(ask) = d.queued.take() {
                    self.dog_ask(d, ask);
                }
            }
        }
    }

    /// Flying (thrown or falling) past the side of the desktop: come back
    /// in on the other side with a puff of powder on both edges and the
    /// ears blown back.
    fn dog_wrap(&mut self, d: &mut Dog, s: f32) {
        let k = s * DOG_SIZE;
        let centre = d.pos + v2(d.face * 8.0 * k, -26.0 * k - d.hop);
        let Some(c) = self.wrap_crossing(centre, d.vel.x, 40.0 * k) else { return };
        d.pos += c.shift;
        d.prev_x += c.shift.x;
        d.dig_x += c.shift.x;
        d.target_x += c.shift.x;
        d.ear_v -= 5.0;
        self.spawn_wrap_puff(c.exit, -c.dir, 24.0 * k, 12, c.exit_scale);
        self.spawn_wrap_puff(c.entry, c.dir, 24.0 * k, 12, c.entry_scale);
        self.events.push(Event::Whoosh { amount: (d.vel.len() / 2500.0).clamp(0.2, 0.5) });
    }

    /// Arrived at the pointer after a whistle: hearts, and a play bow or a
    /// happy sit.
    fn dog_arrive(&mut self, d: &mut Dog) {
        if self.cursor.valid {
            let dx = self.cursor.pos.x - d.pos.x;
            if dx.abs() > 4.0 * d.scale {
                d.face = dx.signum();
            }
        }
        d.hearts = 1.0;
        d.wag_speed = 26.0;
        d.ear_v += 6.0;
        d.pant = 1.0;
        d.whistled = false;
        d.arrive = false;
        if self.rng.chance(0.5) {
            d.set(DogState::PlayBow, 2.0);
        } else {
            d.set(DogState::Sit, 3.0);
            d.bubble = Some(("♥", 1.2));
        }
    }

    fn dog_ground_step(&mut self, d: &mut Dog, dt: f32, s: f32) {
        if d.sky.is_some() {
            self.dog_sky_step(d, dt, s);
            return;
        }
        let Some(sid) = d.support else {
            d.set(DogState::Fall, 0.0);
            return;
        };
        let (Some((top, snow, powder)), Some(si)) = (self.surface_top(sid, d.pos.x), self.surface_index(sid)) else {
            // Walked off the end or the window went away.
            d.support = None;
            d.vel = v2(d.face * 60.0 * s, -40.0 * s);
            d.set(DogState::Fall, 0.0);
            return;
        };
        let k = s * DOG_SIZE;
        d.pos.y = top;
        hop_step(d, dt);
        // Soft snow swallows the paws: deep in powder, barely in wet snow.
        let sink_target = (snow * (0.25 + 0.45 * powder)).min(11.0 * s);
        d.sink += (sink_target - d.sink) * (6.0 * dt).min(1.0);
        let (x0, x1, kind) = {
            let sf = &self.surfaces[si];
            (sf.rect.x, sf.x1(), sf.kind)
        };
        let g = Ground { sid, si, x0, x1, snow, powder };
        let walls = matches!(kind, SurfaceKind::Floor | SurfaceKind::Taskbar);
        let margin = 26.0 * s;
        let lo = x0 + margin;
        let hi = (x1 - margin).max(lo);

        // A snowball rolling or flying at it.
        if self.dog_ball_react(d, Some(g), s) {
            return;
        }
        // Things worth reacting to, unless busy.
        let busy = matches!(
            d.state,
            DogState::Carry
                | DogState::Return
                | DogState::Stalk
                | DogState::Flee
                | DogState::StealNose(_)
                | DogState::Pet
                | DogState::Leave
                | DogState::Enter
                | DogState::Come
                | DogState::Fetch(_)
                | DogState::Dance
                | DogState::Belly
                | DogState::Snap
                | DogState::Tumble
                | DogState::Startle
                | DogState::Hurdle
                | DogState::Nudge(_)
                | DogState::Grumpy
                | DogState::Chew(_)
                | DogState::Tug(_)
                | DogState::PlayDead
                | DogState::RollOver
                | DogState::Spin
                | DogState::Beg(_)
                | DogState::Munch
        ) || (d.state == DogState::Dive && d.phase > 0)
            || d.trick;
        if !busy && !matches!(d.state, DogState::Chase(_)) {
            let now = self.time;
            if let Some(id) = self.dog_ball_target(d, s).filter(|&id| now >= d.cool.chase || self.body(id).map(|b| b.vel.len() > 500.0 * s).unwrap_or(false)) {
                d.cool.chase = now + 8.0;
                d.fetch_home = if self.cursor.valid { self.cursor.pos } else { d.pos };
                d.set(DogState::Chase(id), 7.0);
                d.bubble = Some(("!", 0.8));
                d.ear_v += 6.0;
            }
            // A toy (or a treat) for it: go and get it.
            if let Some(id) = d.want.filter(|_| !matches!(d.state, DogState::Chase(_))) {
                match self.body(id).map(|b| (b.pos, b.held)) {
                    Some((bp, false)) => {
                        if (bp.x - d.pos.x).abs() > 4.0 * s {
                            d.face = (bp.x - d.pos.x).signum();
                        }
                        d.fetch_home = if self.cursor.valid { self.cursor.pos } else { d.pos };
                        d.bubble = Some(("!", 0.8));
                        d.ear_v += 6.0;
                        d.wag_speed = d.wag_speed.max(24.0);
                        d.set(DogState::Chase(id), 10.0);
                    }
                    // In the user's hand: waiting for the throw.
                    Some(_) => {}
                    None => d.want = None,
                }
            }
        }
        // The pointer wiggling close by: "let's play!"
        if d.wiggle >= 3.0 && matches!(d.state, DogState::Idle | DogState::Sit | DogState::Walk | DogState::Sniff | DogState::Scratch | DogState::Stretch | DogState::Catch | DogState::Fidget(_)) {
            d.wiggle = 0.0;
            if self.cursor.valid && (self.cursor.pos.x - d.pos.x).abs() > 10.0 * s {
                d.face = (self.cursor.pos.x - d.pos.x).signum();
            }
            d.cool.bow = self.time + 6.0;
            d.set(DogState::PlayBow, 1.8);
        }
        // The pointer moving about in front of its nose: snap at it.
        self.dog_snap_check(d, dt);

        let mut speed = 0.0;
        match d.state {
            DogState::Pet | DogState::Dance | DogState::Belly | DogState::Snap | DogState::Fidget(_) | DogState::Startle | DogState::Hurdle | DogState::Grumpy => self.dog_play_step(d, dt, s),
            DogState::Tumble => {
                // Bowled along a little way, then lying there seeing stars.
                let nx = d.pos.x + (d.target_x - d.pos.x) * (7.0 * dt).min(1.0);
                d.pos.x = nx.clamp(lo, hi);
                self.dog_play_step(d, dt, s);
            }
            DogState::Nudge(id) => speed = self.dog_nudge_step(d, id, s),
            DogState::Walk => {
                let dx = d.target_x - d.pos.x;
                if dx.abs() > 6.0 * s {
                    d.face = dx.signum();
                    speed = WALK * d.pace;
                } else {
                    d.timer = d.dur;
                }
            }
            DogState::Enter | DogState::Sniff | DogState::Return | DogState::Leave | DogState::Come => {
                if d.state == DogState::Leave {
                    d.target_x = if d.face > 0.0 { self.bounds.right() + 300.0 } else { self.bounds.left() - 300.0 };
                }
                // Whistled to a spot: run to exactly there. Called: keep
                // heading for the pointer if it moves along the ledge.
                if let (DogState::Come, Some(p)) = (d.state, d.call_to) {
                    d.target_x = p.x.clamp(lo, hi);
                } else if d.state == DogState::Come && self.cursor.valid && self.cursor.pos.x >= x0 && self.cursor.pos.x <= x1 {
                    d.target_x = self.cursor.pos.x.clamp(lo, hi);
                }
                let dx = d.target_x - d.pos.x;
                if d.state == DogState::Come && d.whistled && dx.abs() < 70.0 * k && dx.abs() > 22.0 * k {
                    // Leap the last bit.
                    let vy = -(2.0 * GRAVITY * 22.0 * k).sqrt();
                    let t = 2.0 * -vy / GRAVITY;
                    d.face = dx.signum();
                    d.vel = v2(dx / t, vy);
                    d.support = None;
                    d.arrive = true;
                    d.set(DogState::Jump, 0.0);
                    for front in [false, true] {
                        let x = d.paw_x(front);
                        if self.snow_at(si, x).0 > 0.6 * s {
                            self.dog_print(si, x, 4.0 * k, 0.7, PRINT_TRACK);
                        }
                    }
                    return;
                }
                if dx.abs() > 6.0 * s {
                    d.face = dx.signum();
                    speed = match d.state {
                        // Nose down on a trail: slow and thorough.
                        DogState::Sniff => {
                            if self.prints_at(si, d.pos.x + d.face * 38.0 * k) > 0.2 {
                                d.wag_speed = d.wag_speed.max(12.0);
                                WALK * 0.32
                            } else {
                                WALK * 0.5
                            }
                        }
                        DogState::Return => RUN * 0.6,
                        DogState::Come if d.whistled => {
                            d.pant = 1.0;
                            d.wag_speed = 24.0;
                            ZOOM
                        }
                        DogState::Come => RUN * 0.8,
                        DogState::Leave => RUN * 0.8,
                        _ => WALK,
                    };
                } else if d.state == DogState::Return {
                    self.dog_drop_cursor(d);
                } else if d.state == DogState::Come {
                    if d.whistled {
                        self.dog_arrive(d);
                    } else {
                        d.wag_speed = 22.0;
                        d.set(DogState::Sit, 3.0);
                    }
                } else if d.state != DogState::Leave {
                    d.timer = d.dur;
                }
                if d.state == DogState::Return && d.timer > 6.0 {
                    self.dog_drop_cursor(d);
                }
                if d.state == DogState::Leave && d.timer > d.dur {
                    self.spawn_puffs(d.pos - v2(0.0, 14.0 * s), 12, 120.0, s);
                    d.gone = true;
                    return;
                }
            }
            DogState::Zoomies | DogState::Carry | DogState::Flee => {
                let dx = d.target_x - d.pos.x;
                if dx.abs() < 14.0 * s {
                    let w = (x1 - x0 - 2.0 * margin).max(40.0 * s);
                    let span = (w * 0.45).min(380.0 * s);
                    d.target_x = d.pos.x - d.face * self.rng.range(span * 0.5, span);
                    d.zoom_left = d.zoom_left.saturating_sub(1);
                }
                d.face = (d.target_x - d.pos.x).signum();
                speed = if d.state == DogState::Zoomies { ZOOM } else { RUN };
                d.pant = 1.0;
                if d.state == DogState::Zoomies {
                    d.wag_speed = d.wag_speed.max(20.0);
                    if d.zoom_left == 0 {
                        d.timer = d.dur;
                    }
                    // Now and then a bounce of pure joy.
                    if d.hop <= 0.0 && self.rng.chance(dt * 0.9) {
                        d.hop_v = self.rng.range(200.0, 290.0) * s;
                        d.hop = 0.01;
                        d.ear_v += 3.0;
                    }
                }
                if d.state == DogState::Carry && d.timer > d.dur {
                    d.target_x = d.cursor_home.x;
                    d.set(DogState::Return, 0.0);
                }
                if d.state == DogState::Flee && d.timer > d.dur {
                    if snow > 4.0 * s && self.rng.chance(0.55) {
                        // Hide the loot: dig a hole, drop it in, cover it up.
                        d.set(DogState::Dig, 2.8);
                        d.bury = true;
                    } else {
                        // Drop the stolen carrot (it lands in the snow).
                        self.dog_drop_carrot(d);
                        d.set(DogState::Dig, 1.2);
                    }
                }
            }
            DogState::Chase(id) if self.body(id).map(|b| b.toy().is_some() || b.is_treat()).unwrap_or(false) => speed = self.dog_chase_prize(d, id, s),
            DogState::Chase(id) => match self.body(id).map(|b| (b.pos, b.r, b.vel, b.held)) {
                Some((bp, br, bv, false)) if d.timer < d.dur => {
                    let rel = bp.x - d.pos.x;
                    if br < 10.5 * s {
                        // Small enough to carry: get the mouth to it and pick it up.
                        let ahead = rel * d.face;
                        let reach = 39.0 * k + br + 6.0 * s;
                        let low = bp.y > d.pos.y - 60.0 * k && bp.y < d.pos.y + 12.0 * s;
                        if ahead < -4.0 * s {
                            d.face = rel.signum();
                            speed = RUN * 0.5;
                        } else if ahead > reach - 8.0 * s {
                            speed = RUN * ((ahead - reach) / (90.0 * s)).clamp(0.35, 1.0);
                        } else if low && bv.len() < 700.0 * s && self.grab.map(|gr| gr.body != id).unwrap_or(true) {
                            d.ball = Some(id);
                            d.fetch_home = if self.cursor.valid { self.cursor.pos } else { d.fetch_home };
                            d.wag_speed = 24.0;
                            d.ear_v += 4.0;
                            self.events.push(Event::Crunch { amount: 0.15, x: bp.x });
                            d.set(DogState::Fetch(id), 14.0);
                        }
                        d.wag_speed = d.wag_speed.max(18.0);
                    } else {
                        d.face = rel.signum();
                        if rel.abs() > br + 16.0 * s {
                            speed = RUN;
                        } else if let Some(i) = self.body_index(id) {
                            // Too big to carry: nose it along.
                            let b = &mut self.bodies[i];
                            b.vel.x = d.face * (160.0 * s).max(bv.x.abs());
                            b.vel.y -= 40.0 * s;
                            b.sleep = 0.0;
                            d.wag_speed = 20.0;
                            d.timer += 0.8;
                        }
                    }
                }
                _ => d.timer = d.dur,
            },
            DogState::Fetch(id) => {
                let ok = d.ball == Some(id) && self.body(id).map(|b| !b.held).unwrap_or(false);
                if d.toy.is_some() && self.grab.map(|gr| gr.body == id).unwrap_or(false) {
                    // The pointer grabbed the toy: tug of war!
                    self.dog_tug_start(d, id);
                } else if ok && d.toy.is_some() && d.timer > 0.2 && self.dog_fetch_over(d, s) {
                    // Off to the pointer's ledge with it.
                } else if !ok {
                    // The ball is gone (or the user took it).
                    d.ball = None;
                    d.bubble = Some(("?", 1.2));
                    d.set(DogState::Sit, 1.4);
                } else if d.timer >= d.dur {
                    d.set(DogState::Sit, 1.5);
                } else {
                    // Trot proudly back to the pointer and drop it there.
                    let goal = if self.cursor.valid { self.cursor.pos.x } else { d.fetch_home.x }.clamp(lo, hi);
                    let ahead = (goal - d.pos.x) * d.face;
                    d.wag_speed = d.wag_speed.max(22.0);
                    d.pant = d.pant.max(0.7);
                    if ahead < -12.0 * k {
                        d.face = -d.face;
                        speed = RUN * 0.5;
                    } else if ahead > 34.0 * k {
                        speed = RUN * ((ahead - 34.0 * k) / (120.0 * s)).clamp(0.3, 0.75);
                    } else {
                        let toy = d.toy.is_some();
                        let v = if toy { v2(d.face * 45.0, -70.0) } else { v2(d.face * 70.0, -90.0) } * s;
                        self.dog_release_ball(d, v);
                        if toy {
                            // Delivered. Again?
                            if d.want == Some(id) {
                                d.want = None;
                            }
                            d.hops = 0;
                            d.cool.toy = self.time + 30.0;
                            d.wag_speed = 32.0;
                            if self.cursor.valid && (self.cursor.pos.x - d.pos.x).abs() > 4.0 * s {
                                d.face = (self.cursor.pos.x - d.pos.x).signum();
                            }
                        }
                        d.hearts = 0.6;
                        d.cool.bow = self.time + 6.0;
                        d.set(DogState::PlayBow, 2.2);
                    }
                }
            }
            DogState::StealNose(id) => {
                let head = self.body(id).and_then(|b| {
                    let sm = b.snowman()?;
                    if sm.design.nose != crate::snowman::Nose::Carrot {
                        return None;
                    }
                    let (c, n) = b.circles();
                    Some(c[n.max(1) - 1])
                });
                match head {
                    Some((hp, hr)) if d.timer < 10.0 => {
                        let dx = hp.x - d.pos.x;
                        d.face = dx.signum();
                        if dx.abs() > hr + 24.0 * s {
                            speed = WALK * 1.4;
                        } else {
                            let rise = d.pos.y - hp.y;
                            if rise < 240.0 * s {
                                // Jump up and grab it.
                                let h = (rise - 10.0 * s).max(20.0 * s);
                                d.vel = v2(d.face * 40.0 * s, -(2.0 * GRAVITY * h).sqrt());
                                d.support = None;
                                d.carrying = Carry::Carrot;
                                if let Some(i) = self.body_index(id) {
                                    if let Some(sm) = self.bodies[i].snowman_mut() {
                                        sm.design.nose = crate::snowman::Nose::None;
                                    }
                                }
                                self.events.push(Event::Accessory { x: hp.x });
                                d.bubble = Some(("!", 1.0));
                                d.target_x = d.pos.x - d.face * 300.0 * s;
                                d.set(DogState::Jump, 0.0);
                                return;
                            }
                            d.timer = 99.0;
                        }
                    }
                    _ => d.set(DogState::Idle, 1.0),
                }
            }
            DogState::Stalk => {
                if !self.cursor.valid || !self.cursor_free || d.timer > 20.0 {
                    d.set(DogState::Sit, 1.5);
                    d.next_snatch = self.time + 300.0;
                } else {
                    let c = self.cursor.pos;
                    // Line the mouth up under the pointer.
                    let dx = c.x - d.pos.x - d.face * 39.0 * DOG_SIZE * s;
                    let lined_up = dx.abs() <= 8.0 * s;
                    // Judge the reach from the snow it will stand on below the
                    // pointer (drifts elsewhere do not matter), and once more
                    // from where it is when it is about to leap.
                    let under = self.surface_top(sid, c.x.clamp(x0, (x1 - 0.01).max(x0)));
                    let rise = if lined_up { d.pos.y } else { under.map(|t| t.0).unwrap_or(d.pos.y) } - c.y;
                    let inside = c.x >= x0 + 10.0 * s && c.x <= x1 - 10.0 * s;
                    // A pointer resting a little way down in the snow is a
                    // mouse to dive for.
                    let buried = inside && under.map(|(t, h, _)| h > 3.0 * s && c.y > t - 2.0 * s && c.y < t + 45.0 * s).unwrap_or(false);
                    let lead = 22.0 * k + 75.0 * s * (2.0 * DIVE_HOP * s / GRAVITY);
                    let spot = [c.x - lead, c.x + lead].into_iter().filter(|x| (lo..=hi).contains(x)).min_by(|a, b| (a - d.pos.x).abs().total_cmp(&(b - d.pos.x).abs()));
                    if buried && spot.is_some() {
                        let tx = spot.unwrap_or(d.pos.x);
                        if (tx - d.pos.x).abs() > 6.0 * s {
                            d.face = (tx - d.pos.x).signum();
                            speed = if (tx - d.pos.x).abs() > 120.0 * s { RUN * 0.55 } else { WALK * 1.3 };
                        } else {
                            // Ears up, listening... then the pounce.
                            d.face = (c.x - d.pos.x).signum();
                            d.cursor_home = c;
                            d.pointer_dive = true;
                            d.cool.dive = self.time + 25.0;
                            d.set(DogState::Dive, dive_time(s));
                        }
                    // A pointer sunk into the snow (or too high) is out of reach.
                    } else if !inside || rise < 2.0 * s || rise > 260.0 * s {
                        // Out of reach: bark at it instead.
                        d.face = (c.x - d.pos.x).signum();
                        d.bubble = Some(("Woof!", 1.2));
                        d.set(DogState::Bark, 1.4);
                        d.next_snatch = self.time + 240.0;
                    } else if !lined_up {
                        d.face = (c.x - d.pos.x).signum();
                        // Trot over, then creep up the last bit.
                        speed = if dx.abs() > 120.0 * s { RUN * 0.55 } else { WALK * 1.3 };
                    } else if d.timer > 0.0 && rise < 30.0 * k {
                        // Low over the snow: no need to jump, just snap it up.
                        d.cursor_home = c;
                        d.carrying = Carry::Cursor;
                        d.cursor_set = Some(d.mouth());
                        d.bubble = Some(("!", 1.0));
                        d.ear_v += 4.0;
                        d.pant = 1.0;
                        d.target_x = d.pos.x + d.face * self.rng.range(150.0, 320.0) * s;
                        d.set(DogState::Carry, 3.0 + self.rng.range(0.0, 1.5));
                    } else if d.timer > 0.0 {
                        // Wiggle, then leap.
                        d.cursor_home = c;
                        let h = (rise - 34.0 * DOG_SIZE * s + 24.0 * s).max(24.0 * s);
                        d.vel = v2(d.face * 30.0 * s, -(2.0 * GRAVITY * h).sqrt());
                        d.support = None;
                        d.set(DogState::Pounce, 0.0);
                        return;
                    }
                }
            }
            DogState::Dig => self.dog_dig_step(d, g, dt, s),
            DogState::Catch => {
                // Hop and snap at falling flakes (no new hop right at the end,
                // or the state would never finish).
                if d.hop <= 0.0 && d.timer % 0.7 < dt && d.timer < d.dur - 0.3 {
                    d.hop_v = self.rng.range(260.0, 420.0) * s;
                    d.hop = 0.01;
                    let m = d.mouth() - v2(0.0, 50.0 * s);
                    if let Some(k) = self.flakes.iter().position(|f| (f.pos - m).len() < 70.0 * s) {
                        self.flakes.swap_remove(k);
                        d.wag_speed = 20.0;
                    }
                }
                if d.timer >= d.dur && d.hop > 0.0 {
                    d.timer = d.dur - 0.01;
                }
            }
            DogState::Roll => {
                d.snow_on = (d.snow_on + dt * 0.4).min(1.0);
                d.wag_speed = d.wag_speed.max(16.0);
                d.beat += dt;
                if d.beat >= 0.25 {
                    d.beat = 0.0;
                    // Wriggling on its back flattens a body-sized patch.
                    self.dog_print(si, d.pos.x, 16.0 * k, 0.4, PRINT_ROLL);
                    if snow > 2.0 * s {
                        self.events.push(Event::Crunch { amount: 0.12, x: d.pos.x });
                    }
                }
            }
            DogState::Shake => self.dog_shake_step(d, dt, s),
            DogState::Sleep => {
                d.wag_speed = 0.0;
                // A nap it was asked for is not cut short straight away.
                if self.cursor.valid && (self.cursor.pos - d.pos).len() < 60.0 * s && d.idle_cursor < 0.5 && !(d.trick && d.timer < 5.0) {
                    d.timer = d.dur;
                }
            }
            DogState::PlayBow => {
                d.wag_speed = d.wag_speed.max(24.0);
                if self.cursor.valid && (self.cursor.pos.x - d.pos.x).abs() > 30.0 * s && d.timer > 0.3 {
                    d.face = (self.cursor.pos.x - d.pos.x).signum();
                }
                // One little bounce on the front paws.
                d.beat += dt;
                if d.beat > 0.7 && d.hop <= 0.0 {
                    d.beat = -100.0;
                    d.hop_v = 170.0 * s;
                    d.hop = 0.01;
                    d.ear_v += 3.0;
                }
            }
            DogState::ChaseTail => {
                // Spin round and round: turn about faster and faster.
                d.wag_speed = 30.0;
                d.pant = d.pant.max(0.6);
                d.beat += dt;
                let period = 0.24 - 0.08 * (d.timer / d.dur.max(0.1)).min(1.0);
                if d.beat >= period {
                    d.beat = 0.0;
                    d.face = -d.face;
                    d.ear_v -= 3.0;
                    d.paw_front = !d.paw_front;
                    if self.snow_at(si, d.paw_x(d.paw_front)).0 > 0.6 * s {
                        self.dog_print(si, d.paw_x(d.paw_front), 3.5 * k, 0.35, PRINT_PAW);
                    }
                }
            }
            DogState::Scratch => {
                d.wag_speed = 5.0;
                d.beat += dt;
                if d.beat >= 0.09 {
                    // The ear flaps with each scratch.
                    d.beat = 0.0;
                    d.paw_front = !d.paw_front;
                    d.ear_v += if d.paw_front { 6.0 } else { -6.0 };
                    if d.snow_on > 0.05 && self.rng.chance(0.3) {
                        let at = d.pos + v2(d.face * 22.0 * k, -36.0 * k);
                        let vel = v2(self.rng.range(-80.0, 80.0), -self.rng.range(40.0, 120.0)) * s;
                        self.spawn_spray(at, vel, 0.6 * s * s, s, 0, false);
                        d.snow_on = (d.snow_on - 0.03).max(0.0);
                    }
                }
            }
            DogState::Stretch => d.wag_speed = 3.0,
            DogState::Dive => self.dog_dive_step(d, g, dt, s),
            DogState::Chew(id) => self.dog_chew_step(d, id, dt),
            DogState::Tug(id) => self.dog_tug_step(d, id, g, dt, s),
            DogState::PlayDead | DogState::RollOver | DogState::Spin => self.dog_trick_step(d, g, s),
            DogState::Beg(id) => speed = self.dog_beg_step(d, id, s),
            DogState::Munch => self.dog_munch_step(d, dt),
            _ => {}
        }

        // Deep powder slows the dog down: it bounds through it.
        if speed > 0.0 {
            let drag = 1.0 - 0.45 * (d.sink / (11.0 * s)).min(1.0);
            let v = speed * s * drag;
            let nx = d.pos.x + d.face * v * dt;
            let lo = if walls { x0 + margin } else { x0 - 30.0 * s };
            let hi = if walls { x1 - margin } else { x1 + 30.0 * s };
            if walls && (nx < lo || nx > hi) && d.state != DogState::Leave {
                d.target_x = d.pos.x;
                d.timer = d.timer.max(d.dur);
            } else {
                d.pos.x = nx;
            }
            // A little hop up onto a drift (or a step) just ahead.
            if d.hop <= 0.0 && speed >= WALK * 0.9 && d.state != DogState::Leave {
                if let Some((ahead, _, _)) = self.surface_top(sid, d.pos.x + d.face * 16.0 * k) {
                    let rise = d.pos.y - ahead;
                    if rise > 5.0 * s && rise < 40.0 * s {
                        d.hop_v = (2.0 * GRAVITY * (rise + 6.0 * s)).sqrt();
                        d.hop = 0.01;
                        d.ear_v += 2.0;
                    }
                }
            }
            d.gait += dt * v / (7.0 * s);
            d.step_acc += v * dt;
            // One paw touches down per stride, front and hind in turn.
            let running = speed >= RUN * 0.6;
            let stride = if running { 13.0 } else { 9.0 } * k;
            if d.step_acc > stride {
                d.step_acc = 0.0;
                d.paw_front = !d.paw_front;
                self.dog_footfall(si, d, running, s);
                if let Some(sf) = self.surfaces.get_mut(si) {
                    sf.quiet = 0.0;
                }
            }
        }

        if d.timer >= d.dur && !matches!(d.state, DogState::Return | DogState::Leave | DogState::Carry | DogState::Stalk) {
            self.dog_think(d, g, s);
        }
    }

    /// Digging: the front paws scrape snow out of a hole and throw it back
    /// between the hind legs (a small heap forms behind). When burying a
    /// carrot, the hole is filled in again halfway through.
    fn dog_dig_step(&mut self, d: &mut Dog, g: Ground, dt: f32, s: f32) {
        let k = s * DOG_SIZE;
        let half = 6.0 * k;
        let hole = self.snow_max_in(g.si, d.dig_x - half, d.dig_x + half);
        if d.timer >= d.dur {
            return;
        }
        d.gait += dt * 22.0;
        d.wag_speed = d.wag_speed.max(14.0);
        if d.bury && d.carrying == Carry::Carrot && (d.timer > d.dur * 0.5 || hole <= 0.4 * s) {
            if self.snow_at(g.si, d.pos.x).0 < 2.0 * s {
                // Nothing to hide it in after all.
                self.dog_drop_carrot(d);
                d.bury = false;
            } else {
                // In it goes.
                d.carrying = Carry::None;
                d.phase = 1;
                d.buried.push((g.sid, d.dig_x - g.x0));
                if d.buried.len() > 4 {
                    d.buried.remove(0);
                }
                self.events.push(Event::Plop { amount: 0.25, x: d.dig_x });
            }
        }
        d.beat += dt;
        if d.beat < 0.0 {
            return;
        }
        // Scratchy, uneven rhythm.
        d.beat = -self.rng.range(0.07, 0.13);
        d.paw_front = !d.paw_front;
        if d.phase == 1 {
            // Push the walls of the hole back in.
            let side = if d.paw_front { 1.0 } else { -1.0 };
            let from = d.dig_x + side * 12.0 * k;
            let (area, dens) = self.dog_take(g.si, from, 5.0 * k, 0.8 * s);
            let left = self.dog_put(g.si, d.dig_x, area, 5.0 * k, dens);
            self.dog_put(g.si, from, left, 5.0 * k, dens);
            if area > 0.0 {
                self.events.push(Event::Dig { x: d.dig_x });
            }
            return;
        }
        if hole <= 0.4 * s {
            // Down to the bare ledge (asked to dig, it keeps scraping).
            if !d.trick {
                d.timer = d.dur;
            }
            return;
        }
        let (area, dens) = self.dog_take(g.si, d.dig_x, half, 1.1 * s);
        if area <= 0.0 {
            return;
        }
        // A third piles up just behind the hind paws ...
        let behind = d.pos.x + d.face * (HIND_PAW - 7.0) * k;
        let heap = area * 0.3;
        let over = self.dog_put(g.si, behind, heap, 6.0 * k, dens);
        // ... the rest flies back between the hind legs in arcs.
        let rest = area - heap + over;
        let at = v2(d.pos.x + d.face * 6.0 * k, d.pos.y - 7.0 * k);
        let v1 = v2(-d.face * self.rng.range(150.0, 320.0), -self.rng.range(110.0, 250.0)) * s;
        let v2_ = v2(-d.face * self.rng.range(90.0, 220.0), -self.rng.range(160.0, 300.0)) * s;
        self.dog_spray(g.si, at, v1, rest * 0.6, dens, s);
        self.dog_spray(g.si, at - v2(0.0, 2.0 * s), v2_, rest * 0.4, dens, s);
        self.events.push(Event::Dig { x: d.dig_x });
        if d.paw_front {
            self.dog_print(g.si, d.dig_x, half, 0.15, PRINT_DIG);
        }
    }

    /// Mousing: listen, leap high, dive head-first into the powder, then
    /// pop out and shake.
    fn dog_dive_step(&mut self, d: &mut Dog, g: Ground, dt: f32, s: f32) {
        let k = s * DOG_SIZE;
        match d.phase {
            0 => {
                // Frozen, listening: the tail goes still.
                d.wag_speed = 1.0;
                if d.timer > DIVE_LISTEN.min(d.dur * 0.5) {
                    d.phase = 1;
                    d.hop_v = DIVE_HOP * s;
                    d.hop = 0.01;
                    d.ear_v -= 4.0;
                    let x = d.paw_x(false);
                    if self.snow_at(g.si, x).0 > 0.6 * s {
                        self.dog_print(g.si, x, 4.0 * k, 0.8, PRINT_PAW);
                        self.events.push(Event::Paw { amount: 0.7, x });
                    }
                }
            }
            1 => {
                let lo = g.x0 + 26.0 * s;
                let hi = (g.x1 - 26.0 * s).max(lo);
                d.pos.x = (d.pos.x + d.face * 75.0 * s * dt).clamp(lo, hi);
                if d.hop <= 0.0 || d.timer > d.dur {
                    self.dog_dive_plunge(d, g, s);
                    d.phase = 2;
                    d.beat = 0.0;
                    // Exactly this long under, however the flight went.
                    d.dur = d.timer + DIVE_BURIED;
                }
            }
            _ => {
                // Head in the snow, tail in the air, wagging, snout rooting
                // about: the powder that slumps back is flicked out again.
                d.wag_speed = 18.0;
                let before = d.beat;
                d.beat += dt;
                if (before / 0.12).floor() != (d.beat / 0.12).floor() {
                    let level = g.snow * 0.3;
                    let (area, dens) = self.dog_carve(g.si, d.dig_x, 8.0 * k, level, 3.0 * s);
                    let top = self.surface_top(g.sid, d.dig_x).map(|t| t.0).unwrap_or(d.pos.y);
                    for side in [-1.0f32, 1.0] {
                        let vel = v2(side * self.rng.range(60.0, 160.0), -self.rng.range(120.0, 240.0)) * s;
                        self.dog_spray(g.si, v2(d.dig_x + side * 6.0 * k, top - 10.0 * k), vel, area * 0.5, dens, s);
                    }
                }
                if d.timer >= d.dur {
                    d.snow_on = d.snow_on.max(0.7);
                    if !self.dog_dive_grab(d, s) {
                        d.set(DogState::Shake, 1.0);
                    }
                }
            }
        }
    }

    /// Lower the snow within `half` of world x towards `level`, at most
    /// `max_per_cell` per column. Returns the area removed and its density.
    fn dog_carve(&mut self, si: usize, x: f32, half: f32, level: f32, max_per_cell: f32) -> (f32, f32) {
        let Some(sf) = self.surfaces.get_mut(si) else { return (0.0, 0.3) };
        let n = sf.hf.len();
        let lx = x - sf.rect.x;
        let a = (((lx - half) / CELL).floor().max(0.0) as usize).min(n);
        let b = (((lx + half) / CELL).ceil().max(0.0) as usize).min(n);
        let (mut vol, mut mass) = (0.0, 0.0);
        for i in a..b.max(a) {
            if !sf.exposed.get(i).copied().unwrap_or(false) {
                continue;
            }
            let r = (sf.hf.h[i] - level).clamp(0.0, max_per_cell);
            sf.hf.h[i] -= r;
            vol += r;
            mass += r * sf.hf.d[i];
        }
        if vol > 0.0 {
            sf.quiet = 0.0;
        }
        (vol * CELL, if vol > 0.0 { mass / vol } else { sf.hf.fresh })
    }

    /// Out of the snow after diving for a buried pointer: it comes up with
    /// the pointer in its mouth, but only if the user has not touched the
    /// mouse meanwhile and the platform still says moving it is harmless.
    fn dog_dive_grab(&mut self, d: &mut Dog, s: f32) -> bool {
        let ok = std::mem::take(&mut d.pointer_dive)
            && self.cfg.dog.steal_cursor
            && self.cursor_free
            && self.cursor.valid
            && !self.interactive
            && self.grab.is_none()
            && d.idle_cursor > 1.0
            && (self.cursor.pos - d.cursor_home).len() < 3.0 * s;
        if !ok {
            return false;
        }
        d.carrying = Carry::Cursor;
        d.cursor_set = Some(d.mouth());
        d.bubble = Some(("!", 1.0));
        d.ear_v += 4.0;
        d.pant = 1.0;
        d.target_x = d.pos.x + d.face * self.rng.range(150.0, 320.0) * s;
        d.set(DogState::Carry, 3.0 + self.rng.range(0.0, 1.5));
        true
    }

    /// The head-first landing punches a crater and sprays powder around.
    fn dog_dive_plunge(&mut self, d: &mut Dog, g: Ground, s: f32) {
        let k = s * DOG_SIZE;
        let nose = d.pos.x + d.face * 22.0 * k;
        // The crater is remembered so the snout can keep rooting in it.
        d.dig_x = nose;
        let (h, _, _) = self.snow_at(g.si, nose);
        let top = self.surface_top(g.sid, nose).map(|t| t.0).unwrap_or(d.pos.y);
        let (area, dens) = self.dog_carve(g.si, nose, 9.0 * k, h * 0.3, 22.0 * k);
        if area > 0.0 {
            // Part of it forms a rim, the rest flies.
            let rim = area * 0.3;
            let mut fly = area - rim;
            for side in [-1.0f32, 1.0] {
                fly += self.dog_put(g.si, nose + side * 13.0 * k, rim * 0.5, 5.0 * k, dens);
            }
            let n = 8;
            for _ in 0..n {
                let a = self.rng.range(-2.7, -0.45);
                let sp = self.rng.range(120.0, 300.0) * s;
                self.dog_spray(g.si, v2(nose, top - 4.0 * s), v2(a.cos() * sp, a.sin() * sp), fly / n as f32, dens, s);
            }
            self.dog_print(g.si, nose, 9.0 * k, 0.5, PRINT_DIG);
        }
        self.spawn_puffs(v2(nose, top), 14, 150.0, s);
        self.events.push(Event::Plop { amount: 0.9, x: nose });
        self.events.push(Event::Dig { x: nose });
        d.snow_on = (d.snow_on + 0.6).min(1.0);
        d.squash = 0.6;
    }

    /// Springs and smoothing the renderer uses for lively motion.
    fn dog_secondary_motion(&mut self, d: &mut Dog, dt: f32) {
        let s = d.scale.max(0.1);
        let dt = dt.max(1e-4);
        let vx = if d.is_airborne() { d.vel.x } else { (d.pos.x - d.prev_x) / dt };
        d.prev_x = d.pos.x;
        let vx = vx.clamp(-2000.0 * s, 2000.0 * s);
        let acc = (vx - d.speed) / dt;
        d.speed += (vx - d.speed) * (8.0 * dt).min(1.0);
        let lean_target = (acc * d.face / (3000.0 * s)).clamp(-0.22, 0.22);
        d.lean += (lean_target - d.lean) * (6.0 * dt).min(1.0);
        // Ears: blown back when running, perked up when alert, springy.
        let alert = matches!(d.bubble, Some(("!", _)) | Some(("?", _)))
            || matches!(d.state, DogState::Stalk | DogState::Bark | DogState::PlayBow)
            || (d.state == DogState::Dive && d.phase == 0)
            || d.whistled
            || d.arrive;
        let target = -(d.speed.abs() / (RUN * s)).min(1.3) * 0.9 + if alert { 0.6 } else { 0.0 };
        d.ear_v += ((target - d.ear) * 90.0 - d.ear_v * 9.0) * dt;
        d.ear += d.ear_v * dt;
        // Watch the pointer when resting (and keenly when it teases).
        let keen = d.state == DogState::Snap || d.attn > 0.1;
        let watching = keen || matches!(d.state, DogState::Idle | DogState::Sit | DogState::Pet | DogState::Bark | DogState::Stalk | DogState::PlayBow | DogState::Dance);
        let k = s * DOG_SIZE;
        let head = d.pos + v2(d.face * 33.0 * k, -44.0 * k - d.hop);
        let to = if self.cursor.valid { self.cursor.pos - head } else { Vec2::ZERO };
        let seen = self.cursor.valid && to.len() < 700.0 * s && to.x * d.face > -40.0 * s;
        let want = if watching && seen {
            (to.y / to.len().max(1.0)).clamp(-0.5, 0.6) * if keen { 0.9 } else { 0.6 }
        } else if let (Some(sk), DogState::AirWalk) = (d.sky, d.state) {
            // Eyes on the steps: up ahead when climbing, down when descending.
            ((sk.to.y - sk.from.y) / (sk.to.x - sk.from.x).abs().max(1.0)).clamp(-0.6, 0.6) * 0.45
        } else {
            0.0
        };
        d.look += (want - d.look) * (if keen { 9.0 } else { 5.0 } * dt).min(1.0);
        // The eyes follow the pointer when it is close by.
        let gaze = if (watching || to.len() < 160.0 * k) && seen && d.state != DogState::Sleep {
            let n = to.len().max(1.0);
            v2(to.x * d.face / n, to.y / n) * smoothstep(8.0 * k, 40.0 * k, n)
        } else {
            Vec2::ZERO
        };
        d.gaze += (gaze - d.gaze) * (12.0 * dt).min(1.0);
        d.squash *= (-7.0 * dt).exp();
        // Now and then a curious head tilt while resting.
        d.tilt_t -= dt;
        let tilt_target = if watching && d.tilt_t > 0.0 && d.tilt_t < 1.4 { 0.28 } else { 0.0 };
        if d.tilt_t < -4.0 - (d.seed % 5) as f32 {
            d.tilt_t = 1.6;
        }
        d.tilt += (tilt_target - d.tilt) * (7.0 * dt).min(1.0);
    }

    /// Whistle: the dog perks its ears, drops whatever it has and comes
    /// galloping to the pointer (popping up on the right ledge if it is
    /// far away), leaping the last bit.
    pub fn whistle_for_dog(&mut self) {
        if self.cursor.valid {
            let p = self.cursor.pos;
            self.whistle_at(p);
        } else {
            self.events.push(Event::Whistle);
        }
    }

    /// Blow the whistle at `p`: a whistle with sound waves and music notes
    /// shows there for a moment and the dog runs to exactly that spot (on
    /// the ledge under it), popping up there if it is somewhere else.
    pub fn whistle_at(&mut self, p: Vec2) {
        self.events.push(Event::Whistle);
        let seed = self.rng.next_u32();
        self.whistle_fx = Some(WhistleFx { pos: p, age: 0.0, seed });
        let time = self.time;
        let Some(d) = self.dog.as_mut() else { return };
        d.ear_v += 14.0;
        d.bubble = Some(("!", 0.9));
        // No pointer games right after being called.
        d.next_snatch = d.next_snatch.max(time + 120.0);
        if d.state == DogState::Held || d.state == DogState::Leave {
            return;
        }
        d.want = None;
        d.queued = None;
        self.dog_call(p, true);
    }

    fn dog_drop_cursor(&mut self, d: &mut Dog) {
        // Put the pointer back exactly where it was taken from.
        if d.cursor_set.is_some() {
            self.cursor_request = Some(d.cursor_home);
        }
        d.cursor_set = None;
        d.carrying = Carry::None;
        d.wag_speed = 24.0;
        d.bubble = Some(("♥", 1.2));
        d.next_snatch = self.time + 240.0 + self.rng.range(0.0, 300.0) as f64;
        d.set(DogState::Sit, 2.5);
    }

    fn dog_ball_target(&self, d: &Dog, s: f32) -> Option<u32> {
        self.bodies
            .iter()
            .filter(|b| b.is_snowball() && !b.held && Some(b.id) != d.ball && b.vel.len() > 120.0 * s && (b.pos - d.pos).len() < 700.0 * s && (b.pos.y - d.pos.y).abs() < 160.0 * s)
            // One coming straight at it is not chased: it gets dodged, jumped or bowls it over.
            .filter(|b| !((b.pos.x - d.pos.x).signum() * b.vel.x < -60.0 * s && (b.pos.x - d.pos.x).abs() < 450.0 * s && (b.pos.y - d.pos.y).abs() < 70.0 * s + b.r))
            .min_by(|a, b| (a.pos - d.pos).len().partial_cmp(&(b.pos - d.pos).len()).unwrap())
            .map(|b| b.id)
    }

    /// Where a trail of prints (or a buried carrot) leads, if anywhere.
    fn dog_scent(&self, d: &Dog, g: Ground, s: f32) -> Option<f32> {
        let k = s * DOG_SIZE;
        // A buried carrot smells best.
        if let Some(x) = d.buried.iter().filter(|(bs, _)| *bs == g.sid).map(|(_, lx)| g.x0 + lx).find(|x| (x - d.pos.x).abs() < 500.0 * k) {
            let dir = if x >= d.pos.x { 1.0 } else { -1.0 };
            return Some(x - dir * FRONT_PAW * k);
        }
        let sf = self.surfaces.get(g.si)?;
        let n = sf.prints.len().min(sf.hf.len()) as isize;
        let c = ((d.pos.x - g.x0) / CELL) as isize;
        let skip = (25.0 * k / CELL) as isize;
        let span = (420.0 * s / CELL) as isize;
        let side = |dir: isize| {
            let (mut sum, mut far) = (0.0f32, None);
            for off in skip..=span {
                let i = c + dir * off;
                if i < 0 || i >= n {
                    break;
                }
                let i = i as usize;
                if sf.prints[i] > 0.1 && sf.hf.h[i] > 0.5 {
                    sum += sf.prints[i];
                    far = Some(i);
                }
            }
            (sum, far)
        };
        let (l, r) = (side(-1), side(1));
        let (sum, far) = if l.0 > r.0 { l } else { r };
        if sum < 1.0 {
            return None;
        }
        far.map(|i| g.x0 + (i as f32 + 0.5) * CELL)
    }

    /// Finished digging: maybe something was down there.
    fn dog_dig_done(&mut self, d: &mut Dog, g: Ground, s: f32) -> bool {
        let k = s * DOG_SIZE;
        if d.carrying == Carry::Carrot {
            self.dog_drop_carrot(d);
        }
        if std::mem::take(&mut d.bury) {
            d.wag_speed = 22.0;
            return false;
        }
        let found = d.buried.iter().position(|&(bs, lx)| bs == g.sid && (g.x0 + lx - d.dig_x).abs() < 26.0 * k);
        let carrots = self.bodies.iter().filter(|b| b.decor() == Some(DecorKind::Carrot)).count();
        let surprise = found.is_none() && self.time >= d.cool.surprise && carrots < 3 && self.rng.chance(0.04);
        if found.is_none() && !surprise {
            return false;
        }
        if let Some(i) = found {
            d.buried.remove(i);
        } else {
            d.cool.surprise = self.time + 900.0;
        }
        let top = self.surface_top(g.sid, d.dig_x).map(|t| t.0).unwrap_or(d.pos.y);
        let id = self.spawn_decor(DecorKind::Carrot, v2(d.dig_x, top - 6.0 * s), Color::hex(CARROT));
        if let Some(i) = self.body_index(id) {
            self.bodies[i].vel = v2(-d.face * 50.0, -340.0) * s;
        }
        self.spawn_puffs(v2(d.dig_x, top), 10, 130.0, s);
        self.events.push(Event::Accessory { x: d.dig_x });
        d.bubble = Some(("!", 1.2));
        d.wag_speed = 28.0;
        d.ear_v += 8.0;
        d.cool.bow = self.time + 6.0;
        d.set(DogState::PlayBow, 1.6);
        true
    }

    fn dog_think(&mut self, d: &mut Dog, g: Ground, s: f32) {
        let k = s * DOG_SIZE;
        let now = self.time;
        let relax = self.cfg.weather == crate::weather::WeatherPreset::Relax;
        // Pointer snatching: the user has not touched the mouse for a while.
        if self.cfg.dog.steal_cursor && self.cursor_free && !self.interactive && self.grab.is_none() && self.cursor.valid && d.idle_cursor > 8.0 && self.time >= d.next_snatch {
            d.set(DogState::Stalk, 0.0);
            d.bubble = Some(("!", 0.8));
            return;
        }
        // What naturally follows what just ended.
        match d.state {
            DogState::Sleep => {
                d.set(DogState::Stretch, self.rng.range(1.3, 1.9));
                return;
            }
            DogState::Stretch if d.snow_on > 0.15 => {
                d.set(DogState::Shake, 0.9);
                return;
            }
            DogState::Dig => {
                if self.dog_dig_done(d, g, s) {
                    return;
                }
            }
            DogState::PlayBow if !relax && now >= d.cool.zoom && g.x1 - g.x0 > 320.0 * s && self.rng.chance(0.5) => {
                // Play! A short burst of zoomies.
                d.zoom_left = self.rng.range_i(2, 4) as u32;
                d.target_x = d.pos.x + d.face * 120.0 * s;
                d.cool.zoom = now + 40.0;
                d.set(DogState::Zoomies, 5.0);
                return;
            }
            DogState::ChaseTail if self.rng.chance(0.6) => {
                // A little dizzy.
                d.bubble = Some(("?", 1.2));
                d.tilt_t = 1.4;
                d.set(DogState::Sit, 2.0);
                return;
            }
            DogState::Snap | DogState::Tumble | DogState::Startle | DogState::Hurdle | DogState::Nudge(_) | DogState::Grumpy | DogState::Belly | DogState::Dance => {
                if self.dog_play_done(d) {
                    return;
                }
            }
            DogState::Shake if d.ball_seen.is_some() => {
                // Up again: after that snowball!
                let id = d.ball_seen.take().unwrap_or(0);
                match self.body(id).map(|b| (b.pos, b.held)) {
                    Some((bp, false)) if (bp - d.pos).len() < 900.0 * s && self.rng.chance(0.7) => {
                        d.face = (bp.x - d.pos.x).signum();
                        d.fetch_home = if self.cursor.valid { self.cursor.pos } else { d.pos };
                        d.cool.chase = now + 8.0;
                        d.bubble = Some(("!", 0.8));
                        d.set(DogState::Chase(id), 7.0);
                    }
                    Some((bp, false)) => {
                        d.face = (bp.x - d.pos.x).signum();
                        d.bubble = Some(("Woof!", 1.0));
                        d.set(DogState::Bark, 1.2);
                    }
                    _ => d.set(DogState::Sit, 1.5),
                }
                return;
            }
            _ => {}
        }
        if d.snow_on > 0.6 {
            d.set(DogState::Shake, 0.9);
            return;
        }
        // A plow on this surface nearby: bark at it.
        if self.vehicles.iter().any(|v| v.surface == g.sid && (v.x - d.pos.x).abs() < 380.0 * s) && self.rng.chance(0.7) {
            d.face = self.vehicles.iter().find(|v| v.surface == g.sid).map(|v| (v.x - d.pos.x).signum()).unwrap_or(d.face);
            d.bubble = Some(("Woof!", 1.0));
            d.set(DogState::Bark, 1.2);
            return;
        }
        let snowman = self
            .bodies
            .iter()
            .filter(|b| b.snowman().map(|sm| sm.design.nose == crate::snowman::Nose::Carrot).unwrap_or(false) && (b.pos.x - d.pos.x).abs() < 900.0 * s && b.support == Support::Surface(g.sid))
            .map(|b| b.id)
            .next();
        let deep = g.snow > 6.0 * s;
        let deep_powder = g.snow > 9.0 * s && g.powder > 0.4;
        // Calm weather, calm dog.
        let calm = if relax { 0.45 } else { 1.0 };
        let scent = self.dog_scent(d, g, s);
        let near_pointer = self.cursor.valid && d.idle_cursor < 3.0 && (self.cursor.pos - d.pos).len() < 400.0 * k;
        let treasure_here = d.buried.iter().any(|&(bs, lx)| bs == g.sid && (g.x0 + lx - d.paw_x(true)).abs() < 20.0 * k);
        let mut opts: Vec<(DogState, f32)> =
            vec![(DogState::Idle, if relax { 2.2 } else { 1.5 }), (DogState::Sit, if relax { 3.0 } else { 2.0 }), (DogState::Walk, 3.0), (DogState::Sniff, if scent.is_some() { 1.6 } else { 0.9 })];
        if deep {
            if now >= d.cool.dig {
                opts.push((DogState::Dig, if treasure_here { 8.0 } else { 1.3 }));
            }
            opts.push((DogState::Roll, 0.6));
            if now >= d.cool.zoom {
                opts.push((DogState::Zoomies, 0.45 * calm));
            }
        }
        if deep_powder && now >= d.cool.dive {
            opts.push((DogState::Dive, 0.8 * calm));
        }
        if self.snowing && self.flakes.len() > 40 {
            opts.push((DogState::Catch, 0.9 * calm));
        }
        if let Some(id) = snowman {
            opts.push((DogState::StealNose(id), 0.25));
        }
        opts.push((DogState::Sleep, if relax { 3.0 } else { 0.4 }));
        opts.push((DogState::Jump, 0.9 * calm));
        if now >= d.cool.scratch {
            opts.push((DogState::Scratch, 0.35));
        }
        if now >= d.cool.tail {
            opts.push((DogState::ChaseTail, 0.12 * calm));
        }
        if near_pointer && now >= d.cool.bow {
            opts.push((DogState::PlayBow, 0.5));
        }
        opts.push((DogState::Fidget(Fidget::Shift), 2.2));
        // A toy lying about on this ledge: bring it over to play.
        if now >= d.cool.toy && self.cursor.valid {
            let c = self.cursor.pos;
            let toy = self
                .bodies
                .iter()
                .filter(|b| b.toy().is_some() && !b.held && b.grounded && b.support == Support::Surface(g.sid) && (b.pos.x - d.pos.x).abs() < 700.0 * s && (b.pos.x - c.x).abs() > 220.0 * s)
                .map(|b| b.id)
                .next();
            if let Some(id) = toy {
                opts.push((DogState::Chase(id), 0.6 * calm));
            }
        }
        if now >= d.cool.sky {
            opts.push((DogState::AirWalk, 1.6 * calm));
        }
        let total: f32 = opts.iter().map(|o| o.1).sum();
        let mut pick = self.rng.range(0.0, total);
        let mut choice = DogState::Idle;
        for (st, w) in opts {
            if pick < w {
                choice = st;
                break;
            }
            pick -= w;
        }
        let r = &mut self.rng;
        let lo = g.x0 + 30.0 * s;
        let hi = (g.x1 - 30.0 * s).max(lo + 1.0);
        match choice {
            DogState::Sniff if scent.is_some() => {
                d.target_x = scent.unwrap_or(d.pos.x).clamp(lo, hi);
                d.set(choice, 8.0);
            }
            DogState::Walk => {
                // A stroll, a walk or a bouncy trot.
                d.pace = [0.75, 1.0, 1.0, 1.25, 1.65, 1.9][r.range_i(0, 6) as usize];
                d.target_x = (d.pos.x + r.range(-420.0, 420.0) * s).clamp(lo, hi);
                d.set(choice, 9.0);
            }
            DogState::Sniff => {
                d.target_x = (d.pos.x + r.range(-420.0, 420.0) * s).clamp(lo, hi);
                d.set(choice, 9.0);
            }
            DogState::Fidget(_) => {
                let f = Fidget::ALL[r.range_i(0, Fidget::ALL.len() as i32) as usize];
                d.set(DogState::Fidget(f), f.time());
            }
            DogState::AirWalk => {
                if !self.dog_sky_start(d, s) {
                    d.cool.sky = now + 60.0;
                    d.set(DogState::Sit, 2.0);
                }
            }
            DogState::Zoomies => {
                d.zoom_left = r.range_i(3, 7) as u32;
                d.target_x = d.pos.x + d.face * 120.0 * s;
                d.cool.zoom = now + if relax { 120.0 } else { 45.0 };
                d.set(choice, 8.0);
            }
            DogState::Dig => {
                d.cool.dig = now + 6.0;
                d.set(choice, r.range(1.5, 3.0));
            }
            DogState::Roll => d.set(choice, r.range(1.8, 3.0)),
            DogState::Catch => d.set(choice, r.range(3.0, 5.0)),
            DogState::Sleep => {
                d.set(choice, r.range(12.0, 30.0) * if relax { 2.0 } else { 1.0 });
                d.bubble = None;
            }
            DogState::StealNose(_) => d.set(choice, 10.0),
            DogState::Chase(_) => {
                d.cool.toy = now + 45.0;
                d.fetch_home = if self.cursor.valid { self.cursor.pos } else { d.pos };
                d.bubble = Some(("!", 0.8));
                d.set(choice, 9.0);
            }
            DogState::Jump => {
                if !self.dog_leap(d, s) {
                    d.set(DogState::Sit, 2.0);
                }
            }
            DogState::Dive => {
                d.cool.dive = now + if relax { 60.0 } else { 25.0 };
                d.set(choice, dive_time(s));
            }
            DogState::Scratch => {
                d.cool.scratch = now + 50.0;
                d.set(choice, r.range(1.4, 2.4));
            }
            DogState::ChaseTail => {
                d.cool.tail = now + 150.0;
                d.set(choice, r.range(1.8, 3.0));
            }
            DogState::PlayBow => {
                d.cool.bow = now + 25.0;
                if self.cursor.valid && (self.cursor.pos.x - d.pos.x).abs() > 10.0 * s {
                    d.face = (self.cursor.pos.x - d.pos.x).signum();
                }
                d.set(choice, 1.8);
            }
            DogState::Sit => d.set(choice, r.range(2.0, 6.0)),
            _ => d.set(choice, r.range(1.2, 3.5)),
        }
    }

    /// Leap onto another ledge within reach (or down to one below).
    fn dog_leap(&mut self, d: &mut Dog, s: f32) -> bool {
        let mut cands: Vec<(f32, f32)> = Vec::new();
        for sf in self.surfaces.iter() {
            if !sf.active() || Some(sf.id) == d.support || sf.rect.w < 90.0 * s {
                continue;
            }
            let tx = (d.pos.x).clamp(sf.rect.x + 30.0 * s, sf.x1() - 30.0 * s);
            let tx = tx + (tx - d.pos.x).signum() * 20.0 * s;
            if tx < sf.rect.x + 20.0 * s || tx > sf.x1() - 20.0 * s {
                continue;
            }
            let lx = tx - sf.rect.x;
            if sf.hf.cell_of(lx).map(|i| !sf.exposed[i]).unwrap_or(true) {
                continue;
            }
            let top = sf.rect.y - sf.hf.height_at(lx);
            let dx = (tx - d.pos.x).abs();
            let rise = d.pos.y - top;
            if dx < 320.0 * s && rise < 230.0 * s && rise > -500.0 * s && self.monitor_at(v2(tx, top - 10.0)).is_some() {
                cands.push((tx, top));
            }
        }
        if cands.is_empty() {
            return false;
        }
        let (tx, top) = cands[self.rng.range_i(0, cands.len() as i32) as usize];
        let rise = d.pos.y - top;
        let apex = rise.max(0.0) + 50.0 * s;
        let vy = -(2.0 * GRAVITY * apex).sqrt();
        // Time to come down from the apex to the target height.
        let t_up = -vy / GRAVITY;
        let t_down = (2.0 * (apex - rise).max(1.0) / GRAVITY).sqrt();
        let vx = (tx - d.pos.x) / (t_up + t_down);
        d.vel = v2(vx, vy);
        d.face = if vx != 0.0 { vx.signum() } else { d.face };
        d.support = None;
        d.set(DogState::Jump, 0.0);
        true
    }

    /// Shaking the snow off its coat.
    fn dog_shake_step(&mut self, d: &mut Dog, dt: f32, s: f32) {
        if d.snow_on > 0.05 {
            let n = (d.snow_on * 14.0) as usize + 2;
            for _ in 0..n.min(4) {
                let a = self.rng.range(-std::f32::consts::PI, 0.0);
                let sp = self.rng.range(80.0, 220.0) * s;
                let at = d.pos + v2(self.rng.range(-16.0, 16.0) * s, -24.0 * s - d.hop);
                self.spawn_spray(at, v2(a.cos() * sp, a.sin() * sp), 1.2 * s * s, s, 0, false);
            }
            d.snow_on = (d.snow_on - dt * 1.8).max(0.0);
        }
    }

    /// The pointer is being moved about just in front of the dog's nose
    /// (by the user: never while the dog itself holds it).
    fn dog_pointer_teasing(&self, d: &Dog) -> bool {
        if !self.cursor.valid || d.press.is_some() || self.grab.is_some() || d.idle_cursor > 0.25 || d.cursor_set.is_some() || d.carrying != Carry::None {
            return false;
        }
        let k = d.scale * DOG_SIZE;
        let p = self.cursor.pos;
        let mouth = d.pos + v2(d.face * 39.0 * k, -34.0 * k - d.hop);
        (p - mouth).len() < 75.0 * k && (p.x - d.pos.x) * d.face > 4.0 * k
    }

    /// A pointer moving about in front of the nose gets a playful snap.
    /// Snapping is only for show: it never sets `cursor_set` or
    /// `cursor_request`, so the pointer stays wherever the user puts it.
    fn dog_snap_check(&mut self, d: &mut Dog, dt: f32) {
        let teasing = self.dog_pointer_teasing(d);
        d.attn = (d.attn + if teasing { dt * 2.6 } else { -dt * 1.2 }).clamp(0.0, 1.0);
        let calm = (matches!(d.state, DogState::Idle | DogState::Sit | DogState::Walk | DogState::Sniff | DogState::Fidget(_) | DogState::AirWalk | DogState::Scratch | DogState::Stretch)
            || (d.state == DogState::PlayBow && d.timer > 0.4))
            && !d.trick;
        // Waving it back and forth asks for a play bow first.
        let waving = d.wiggle >= 2.0 && d.state != DogState::PlayBow;
        if teasing && calm && !waving && d.attn >= 0.55 && self.time >= d.cool.snap && d.ball.is_none() {
            d.set(DogState::Snap, SNAP_TIME);
        }
    }

    /// Pats, dances, belly rubs, snaps, fidgets and snowball mishaps: the
    /// same on a ledge and up on the invisible stairs.
    fn dog_play_step(&mut self, d: &mut Dog, dt: f32, s: f32) {
        let k = s * DOG_SIZE;
        match d.state {
            DogState::Pet => d.wag_speed = d.wag_speed.max(28.0),
            DogState::Dance => {
                d.wag_speed = d.wag_speed.max(30.0);
                d.pant = d.pant.max(0.6);
                d.beat += dt;
                if d.hop <= 0.0 && d.beat > 0.28 && d.timer < d.dur - 0.3 {
                    d.beat = 0.0;
                    d.hop_v = 150.0 * s;
                    d.hop = 0.01;
                    d.ear_v += 3.0;
                }
                // A happy twirl half-way through.
                if d.phase == 0 && d.timer > d.dur * 0.5 {
                    d.phase = 1;
                    d.face = -d.face;
                }
            }
            DogState::Belly => {
                d.wag_speed = d.wag_speed.max(22.0);
                d.pant = d.pant.max(0.5);
            }
            DogState::Snap => {
                d.wag_speed = if d.timer < SNAP_AIM { 4.0 } else { d.wag_speed.max(26.0) };
                if d.timer < SNAP_AIM && self.cursor.valid {
                    let dx = self.cursor.pos.x - d.pos.x;
                    if dx.abs() > 10.0 * k {
                        d.face = dx.signum();
                    }
                }
                if d.phase == 0 && d.timer >= SNAP_BITE {
                    // Chomp! A sparkle where the teeth met (at the pointer
                    // if it is still there); the pointer itself is untouched.
                    d.phase = 1;
                    let m = d.mouth();
                    let at = if self.cursor.valid && (self.cursor.pos - m).len() < 45.0 * k { self.cursor.pos } else { m };
                    d.chomp = Some((at, 0.0));
                    d.ear_v += 4.0;
                    d.squash = d.squash.max(0.2);
                    self.events.push(Event::Chomp { x: m.x });
                }
            }
            DogState::Fidget(Fidget::SniffAir) => {
                if (d.phase == 0 && d.timer > 0.15) || (d.phase == 1 && d.timer > 1.05) {
                    d.phase += 1;
                    self.events.push(Event::Snuffle { x: d.pos.x });
                }
            }
            DogState::Fidget(Fidget::Sneeze) => {
                if d.phase == 0 && d.timer > 0.62 {
                    d.phase = 1;
                    let nose = d.pos + v2(d.face * 45.0 * k, -27.0 * k - d.hop);
                    self.spawn_puffs(nose, 3, 50.0, s);
                    d.squash = 0.35;
                    d.ear_v += 7.0;
                    self.events.push(Event::Sneeze { x: d.pos.x });
                }
            }
            DogState::Tumble => d.wag_speed = if d.timer < 0.95 { 1.0 } else { 16.0 },
            DogState::Grumpy => {
                d.wag_speed = 0.0;
                if d.phase == 0 && d.timer > 0.45 {
                    // A huff.
                    d.phase = 1;
                    self.events.push(Event::Snuffle { x: d.pos.x });
                }
            }
            DogState::Hurdle => d.wag_speed = d.wag_speed.max(24.0),
            _ => {}
        }
    }

    /// What follows a snap, a tumble, a dodge or a belly rub. True if it
    /// picked the next thing to do.
    fn dog_play_done(&mut self, d: &mut Dog) -> bool {
        let now = self.time;
        let sky = d.sky.is_some();
        match d.state {
            DogState::Snap => {
                if self.dog_pointer_teasing(d) && d.snaps < 2 {
                    // Again!
                    d.snaps += 1;
                    d.timer = 0.12;
                    d.phase = 0;
                    return true;
                }
                d.cool.snap = now + self.rng.range(6.0, 11.0) as f64;
                d.attn = 0.0;
                d.wag_speed = 24.0;
                if d.wiggle >= 2.0 {
                    d.set(DogState::PlayBow, 1.8);
                } else {
                    // Rather pleased with itself.
                    d.tilt_t = 1.4;
                    d.set(DogState::Sit, self.rng.range(1.8, 3.2));
                }
            }
            DogState::Tumble => {
                d.snow_on = d.snow_on.max(0.45);
                d.set(DogState::Shake, 0.9);
            }
            DogState::Startle => {
                d.bubble = Some(("?", 1.1));
                d.tilt_t = 1.4;
                d.set(DogState::Sit, 1.6);
            }
            DogState::Hurdle | DogState::Nudge(_) => {
                let id = match d.state {
                    DogState::Nudge(id) => Some(id),
                    _ => d.ball_seen,
                };
                let ball = id.and_then(|id| self.body(id).map(|b| (id, b.pos, b.held)));
                match ball {
                    Some((id, bp, false)) if !sky && self.rng.chance(0.55) => {
                        d.ball_seen = None;
                        d.face = (bp.x - d.pos.x).signum();
                        d.fetch_home = if self.cursor.valid { self.cursor.pos } else { d.pos };
                        d.cool.chase = now + 8.0;
                        d.set(DogState::Chase(id), 6.0);
                    }
                    _ => {
                        d.cool.bow = now + 6.0;
                        d.set(DogState::PlayBow, 1.8);
                    }
                }
            }
            DogState::Grumpy => {
                if self.rng.chance(0.6) {
                    d.set(DogState::Sleep, self.rng.range(8.0, 20.0));
                } else {
                    d.set(DogState::Shake, 0.9);
                }
            }
            DogState::Belly => {
                if d.snow_on > 0.15 {
                    d.set(DogState::Shake, 0.9);
                } else {
                    d.set(DogState::Sit, 2.0);
                }
            }
            _ => return false,
        }
        true
    }

    /// Walk up to a slow snowball and boop it along with the nose. Returns
    /// the walking speed.
    fn dog_nudge_step(&mut self, d: &mut Dog, id: u32, s: f32) -> f32 {
        let k = s * DOG_SIZE;
        match self.body(id).map(|b| (b.pos, b.r, b.held)) {
            Some((bp, br, false)) if d.timer < d.dur => {
                let rel = bp.x - d.pos.x;
                d.wag_speed = d.wag_speed.max(22.0);
                if d.phase == 0 {
                    if rel.abs() > 1.0 * s {
                        d.face = rel.signum();
                    }
                    if rel.abs() > 33.0 * k + br {
                        return WALK * 1.2;
                    }
                    // Boop!
                    d.phase = 1;
                    let push = self.rng.range(130.0, 210.0) * (11.0 * s / br.max(1.0)).clamp(0.45, 1.0);
                    if let Some(i) = self.body_index(id) {
                        let b = &mut self.bodies[i];
                        b.vel.x = d.face * push * s;
                        b.vel.y -= 50.0 * s;
                        b.sleep = 0.0;
                    }
                    self.events.push(Event::Crunch { amount: 0.1, x: bp.x });
                    d.ear_v += 3.0;
                    d.dur = d.timer + 0.75;
                }
                0.0
            }
            _ => {
                d.timer = d.timer.max(d.dur);
                0.0
            }
        }
    }

    /// A snowball rolling or flying at the dog: a fast one bowls it over, a
    /// big one makes it hop out of the way, a rolling one is jumped over or
    /// booped along, and one that hits it asleep wakes it up grumpy. True if
    /// it reacted (and is now doing something else).
    fn dog_ball_react(&mut self, d: &mut Dog, g: Option<Ground>, s: f32) -> bool {
        let now = self.time;
        if now < d.cool.ball || d.is_airborne() || matches!(d.state, DogState::Tumble | DogState::Startle | DogState::Hurdle | DogState::Leave | DogState::Enter) {
            return false;
        }
        let k = s * DOG_SIZE;
        let c = d.pos + v2(d.face * 6.0 * k, -18.0 * k - d.hop);
        let busy_with = match d.state {
            DogState::Fetch(id) | DogState::Nudge(id) => Some(id),
            _ => None,
        };
        let mut pick: Option<(u32, Vec2, Vec2, f32, bool)> = None;
        let mut best = f32::MAX;
        for b in self.bodies.iter() {
            if !b.is_snowball() || b.held || Some(b.id) == d.ball || Some(b.id) == busy_with || self.grab.map(|gr| gr.body == b.id).unwrap_or(false) {
                continue;
            }
            let rel = b.pos - c;
            if rel.x.abs() > 300.0 * k || rel.y.abs() > 120.0 * k + b.r {
                continue;
            }
            let hit = rel.x.abs() < 27.0 * k + b.r && rel.y > -(20.0 * k + b.r) && rel.y < 18.0 * k + b.r * 0.5 && b.vel.len() > 40.0 * s;
            // Rolling at it along the ledge, arriving in a moment.
            let closing = -rel.x.signum() * b.vel.x;
            let soon = closing > 90.0 * s && rel.x.abs() - b.r - 27.0 * k < closing * 0.38 && rel.y.abs() < 24.0 * k + b.r;
            if (hit || soon) && rel.len() < best {
                best = rel.len();
                pick = Some((b.id, b.pos, b.vel, b.r, hit));
            }
        }
        let Some((id, bp, bv, br, hit)) = pick else { return false };
        let speed = bv.len();
        let big = br > 17.0 * s;
        let side = if bp.x >= d.pos.x { 1.0 } else { -1.0 };
        let x = d.pos.x;
        let bounce = |w: &mut World| {
            if let Some(i) = w.body_index(id) {
                let b = &mut w.bodies[i];
                b.vel = v2(-b.vel.x * 0.3, -b.vel.x.abs() * 0.15 - 60.0 * s);
                b.sleep = 0.0;
            }
        };
        if d.sky.is_some() {
            if !(hit && speed > 300.0 * s) {
                return false;
            }
            // Knocked clean off the invisible stairs.
            self.dog_drop_all(d);
            d.sky = None;
            d.support = None;
            d.vel = v2(bv.x * 0.35, -160.0 * s);
            d.bubble = Some(("!", 0.9));
            d.ball_seen = Some(id);
            d.cool.ball = now + 1.2;
            self.spawn_puffs(c, 8, 120.0, s);
            self.events.push(Event::Yip { x });
            bounce(self);
            d.set(DogState::Fall, 0.0);
            return true;
        }
        if d.state == DogState::Sleep {
            if !hit {
                // Fast asleep: it never sees it coming.
                return false;
            }
            d.face = side;
            d.ball_seen = Some(id);
            d.cool.ball = now + 1.5;
            d.snow_on = (d.snow_on + 0.15).min(1.0);
            d.bubble = Some(("Grr", 1.4));
            self.spawn_puffs(c + v2(side * 14.0 * k, 0.0), 5, 90.0, s);
            self.events.push(Event::Plop { amount: 0.35, x });
            bounce(self);
            d.set(DogState::Grumpy, 2.4);
            return true;
        }
        if hit && speed > 300.0 * s {
            // Bowled over!
            self.dog_drop_all(d);
            d.spin = if bv.x * d.face >= 0.0 { 1.0 } else { -1.0 };
            d.target_x = d.pos.x + bv.x.signum() * (14.0 + speed / s * 0.03).min(48.0) * k;
            d.squash = 1.0;
            d.snow_on = (d.snow_on + 0.35).min(1.0);
            d.bubble = Some(("!", 0.8));
            d.ear_v -= 10.0;
            d.hearts = 0.0;
            d.ball_seen = Some(id);
            d.cool.ball = now + 1.8;
            self.spawn_puffs(c + v2(side * 12.0 * k, 0.0), 10, 150.0, s);
            self.events.push(Event::Yip { x });
            self.events.push(Event::Plop { amount: 0.6, x });
            if let Some(g) = g {
                if self.snow_at(g.si, d.pos.x).0 > 1.0 * s {
                    self.dog_print(g.si, d.pos.x, 14.0 * k, 0.45, PRINT_ROLL);
                }
            }
            bounce(self);
            d.set(DogState::Tumble, 1.45);
            return true;
        }
        if big && !hit {
            // Whoa! Hop clear of it.
            let h = (2.0 * br + 14.0 * s).min(110.0 * s);
            d.hop_v = (2.0 * GRAVITY * h).sqrt();
            d.hop = 0.01;
            d.face = side;
            d.bubble = Some(("!", 0.9));
            d.ear_v += 9.0;
            d.ball_seen = Some(id);
            d.cool.ball = now + 1.2;
            self.events.push(Event::Yip { x });
            d.set(DogState::Startle, 2.0 * d.hop_v / GRAVITY + 0.45);
            return true;
        }
        if hit && g.is_some() {
            // Slow enough to play with: boop it along.
            d.face = side;
            d.ball_seen = Some(id);
            d.cool.ball = now + 1.0;
            d.set(DogState::Nudge(id), 2.5);
            return true;
        }
        // A small one rolling along at a playful pace (a fast one is too
        // quick to see coming: that one bowls it over).
        let rolling = bp.y > d.pos.y - br - 14.0 * s && speed < 300.0 * s;
        if !hit && rolling && d.ball_seen != Some(id) {
            d.ball_seen = Some(id);
            if self.rng.chance(0.55) {
                // Over it, for fun.
                let h = 2.0 * br + 12.0 * s;
                d.hop_v = (2.0 * GRAVITY * h).sqrt();
                d.hop = 0.01;
                d.ear_v += 4.0;
                d.wag_speed = 26.0;
                d.cool.ball = now + 0.9;
                d.set(DogState::Hurdle, 2.0 * d.hop_v / GRAVITY + 0.3);
                return true;
            }
        }
        false
    }

    /// Step off the ledge onto an invisible staircase going up into the
    /// open screen. False if there is no room (or no monitor) for it.
    fn dog_sky_start(&mut self, d: &mut Dog, s: f32) -> bool {
        let Some(m) = self.monitor_at(d.pos).copied() else { return false };
        if !m.rect.contains(d.pos - v2(0.0, 4.0)) {
            return false;
        }
        let k = s * DOG_SIZE;
        let a = m.work;
        if d.pos.y - (a.y + 110.0 * s) < 170.0 * s || a.w < 500.0 * s {
            return false;
        }
        let legs = self.rng.range_i(2, 5) as u8;
        d.sky = Some(Sky { from: d.pos, to: d.pos, tread: 16.0 * k, area: a, legs, down: false, target: None, since: self.time, near: true });
        if !self.dog_sky_leg(d, s, true) {
            d.sky = None;
            return false;
        }
        self.dog_drop_all(d);
        d.support = None;
        d.ear_v += 5.0;
        d.wag_speed = 20.0;
        d.cool.sky = self.time + 300.0;
        true
    }

    /// Plan the next flight of invisible steps (`up`: the first one, which
    /// climbs). It never heads for the pointer.
    fn dog_sky_leg(&mut self, d: &mut Dog, s: f32, up: bool) -> bool {
        let Some(mut sky) = d.sky else { return false };
        let a = sky.area;
        let (xa, xb) = (a.x + 70.0 * s, a.right() - 70.0 * s);
        let (ya, yb) = (a.y + 110.0 * s, a.bottom() - 60.0 * s);
        if xb - xa < 200.0 * s || yb <= ya {
            return false;
        }
        let cursor = if self.cursor.valid { Some(self.cursor.pos) } else { None };
        for _ in 0..12 {
            // More room on one side: it goes that way more often.
            let (room_l, room_r) = ((d.pos.x - xa).max(0.0), (xb - d.pos.x).max(0.0));
            let dir = if self.rng.f32() * (room_l + room_r) < room_r { 1.0 } else { -1.0 };
            let gx = (d.pos.x + dir * self.rng.range(200.0, 560.0) * s).clamp(xa, xb);
            let dx = gx - d.pos.x;
            if dx.abs() < 140.0 * s {
                continue;
            }
            let slope = if up {
                self.rng.range(0.32, 0.55)
            } else {
                match self.rng.range_i(0, 3) {
                    0 => 0.0,
                    1 => self.rng.range(0.25, 0.5),
                    _ => -self.rng.range(0.25, 0.5),
                }
            };
            let gy = (d.pos.y - slope * dx.abs()).clamp(ya, yb);
            if up && d.pos.y - gy < 100.0 * s {
                continue;
            }
            let goal = v2(gx, gy);
            if let Some(c) = cursor {
                if (c - goal).len() < 220.0 * s || (c - d.pos.lerp(goal, 0.5)).len() < 140.0 * s {
                    continue;
                }
            }
            sky.from = d.pos;
            sky.to = goal;
            sky.legs = sky.legs.saturating_sub(1);
            d.sky = Some(sky);
            d.pace = self.rng.range(0.85, 1.15);
            d.set(DogState::AirWalk, 60.0);
            return true;
        }
        false
    }

    /// One frame up on the invisible stairs.
    fn dog_sky_step(&mut self, d: &mut Dog, dt: f32, s: f32) {
        // The monitors changed under it, or it is going home: down it drops.
        if !self.in_any_monitor(d.pos - v2(0.0, 4.0)) || d.state == DogState::Leave {
            d.sky = None;
            d.vel = Vec2::ZERO;
            d.set(DogState::Fall, 0.0);
            return;
        }
        hop_step(d, dt);
        d.sink += -d.sink * (6.0 * dt).min(1.0);
        if self.dog_ball_react(d, None, s) {
            return;
        }
        self.dog_snap_check(d, dt);
        match d.state {
            DogState::AirWalk => self.dog_sky_walk(d, dt, s),
            DogState::Pet | DogState::Dance | DogState::Belly | DogState::Snap | DogState::Fidget(_) => self.dog_play_step(d, dt, s),
            DogState::Shake => self.dog_shake_step(d, dt, s),
            DogState::Sit | DogState::Idle | DogState::Bark | DogState::PlayBow | DogState::Scratch | DogState::Stretch => {}
            // Nothing else to be done in mid-air.
            _ => d.set(DogState::Idle, 1.0),
        }
        if d.sky.is_some() && d.timer >= d.dur {
            self.dog_sky_think(d, s);
        }
    }

    /// Walk the current flight of steps; land on a ledge it comes down
    /// onto, or jump the last bit at the bottom.
    fn dog_sky_walk(&mut self, d: &mut Dog, dt: f32, s: f32) {
        let Some(mut sky) = d.sky else { return };
        let k = s * DOG_SIZE;
        let dir = if sky.to.x >= sky.from.x { 1.0 } else { -1.0 };
        d.face = dir;
        let v = WALK * d.pace * s;
        let prev = d.pos;
        let mut nx = d.pos.x + dir * v * dt;
        let done = (nx - sky.to.x) * dir >= 0.0;
        if done {
            nx = sky.to.x;
        }
        d.pos = v2(nx, sky.ramp(nx));
        d.gait += dt * v / (7.0 * s);
        d.step_acc += v * dt;
        if d.step_acc > 9.0 * k {
            d.step_acc = 0.0;
            d.paw_front = !d.paw_front;
            if d.paw_front {
                sky.near = !sky.near;
            }
            self.dog_glass_print(d, &sky, s);
        }
        d.sky = Some(sky);
        if d.pos.y > prev.y {
            if let Some((si, top)) = self.dog_sky_floor(d.pos.x, prev.y, d.pos.y) {
                self.dog_sky_land(d, si, top, s);
                return;
            }
        }
        if done {
            if sky.down {
                // The stairs end above the ledge: jump the rest.
                self.dog_sky_jump(d, s);
            } else {
                d.timer = d.dur;
            }
        }
    }

    /// A frosty print where a paw touched the glass.
    fn dog_glass_print(&mut self, d: &Dog, sky: &Sky, s: f32) {
        let k = s * DOG_SIZE;
        let far = !sky.near;
        let x = d.paw_x(d.paw_front) + d.face * if far { 2.5 } else { 0.0 } * k;
        let y = sky.step_at(x) - if far { 2.4 } else { 0.8 } * k;
        let slope = ((sky.to.y - sky.from.y) / (sky.to.x - sky.from.x).abs().max(1.0)).clamp(-0.7, 0.7);
        let jitter = (self.rng.f32() - 0.5) * 0.3;
        let seed = self.rng.next_u32();
        let size = 9.0 * k * if far { 0.82 } else { 1.0 };
        self.glass_prints.push(GlassPrint { pos: v2(x, y), ang: (slope * 0.5).atan2(d.face) + jitter, size, age: 0.0, far, seed });
        if self.glass_prints.len() > GLASS_PRINTS_MAX {
            let extra = self.glass_prints.len() - GLASS_PRINTS_MAX;
            self.glass_prints.drain(..extra);
        }
    }

    /// The highest ledge top crossed going down from `y0` to `y1` at world x.
    fn dog_sky_floor(&self, x: f32, y0: f32, y1: f32) -> Option<(usize, f32)> {
        let mut best: Option<(usize, f32)> = None;
        for (i, sf) in self.surfaces.iter().enumerate() {
            if !sf.active() || x < sf.rect.x + 4.0 || x > sf.x1() - 4.0 {
                continue;
            }
            let Some(top) = sf.snow_top_at(x) else { continue };
            if top >= y0 - 0.5 && top <= y1 + 0.5 && best.map(|(_, t)| top < t).unwrap_or(true) {
                best = Some((i, top));
            }
        }
        best
    }

    /// Back on solid ground (well, a window) after a walk on air.
    fn dog_sky_land(&mut self, d: &mut Dog, si: usize, top: f32, s: f32) {
        d.sky = None;
        d.support = Some(self.surfaces[si].id);
        d.pos.y = top;
        d.vel = Vec2::ZERO;
        d.squash = 0.3;
        self.dog_sky_rest(d);
        self.dog_land_prints(si, d, 320.0, s);
        if d.snow_on > 0.3 {
            d.set(DogState::Shake, 0.9);
        } else {
            d.set(DogState::Fidget(Fidget::LookAround), Fidget::LookAround.time());
        }
    }

    /// The next walk on air is a few minutes away.
    fn dog_sky_rest(&mut self, d: &mut Dog) {
        let relax = self.cfg.weather == crate::weather::WeatherPreset::Relax;
        d.cool.sky = self.time + self.rng.range(200.0, 420.0) as f64 * if relax { 1.6 } else { 1.0 };
    }

    /// Leap from the stairs down to the ledge it was heading for.
    fn dog_sky_jump(&mut self, d: &mut Dog, s: f32) {
        let k = s * DOG_SIZE;
        let target = d.sky.and_then(|sk| sk.target).map(|(_, p)| p).unwrap_or(d.pos + v2(d.face * 80.0 * s, 200.0 * s));
        d.sky = None;
        self.dog_sky_rest(d);
        let up = 16.0 * k;
        let vy = -(2.0 * GRAVITY * up).sqrt();
        let t = -vy / GRAVITY + (2.0 * (up + (target.y - d.pos.y).max(0.0)) / GRAVITY).sqrt();
        let vx = ((target.x - d.pos.x) / t.max(0.1)).clamp(-600.0 * s, 600.0 * s);
        d.vel = v2(vx, vy);
        if vx.abs() > 10.0 * s {
            d.face = vx.signum();
        }
        d.support = None;
        d.ear_v += 5.0;
        d.set(DogState::Jump, 0.0);
    }

    /// Head back down to a ledge below: down the stairs, jumping the last
    /// bit when they cannot get there (or just for fun).
    fn dog_sky_descend(&mut self, d: &mut Dog, s: f32) {
        let Some(mut sky) = d.sky else { return };
        let mon = self.monitor_at(d.pos).map(|m| m.rect).unwrap_or(sky.area);
        let mut cands: Vec<(u64, Vec2)> = Vec::new();
        for sf in self.surfaces.iter() {
            if !sf.active() || sf.rect.w < 110.0 * s {
                continue;
            }
            let x0 = sf.rect.x.max(mon.x) + 40.0 * s;
            let x1 = sf.x1().min(mon.right()) - 40.0 * s;
            if x1 <= x0 {
                continue;
            }
            // Somewhere it can walk down to without the stairs getting too steep.
            let reach = (sf.rect.y - d.pos.y).max(0.0) / SKY_SLOPE;
            for x in [(d.pos.x + d.face * reach).clamp(x0, x1), (d.pos.x - d.face * reach).clamp(x0, x1)] {
                let Some(top) = sf.snow_top_at(x) else { continue };
                if top > d.pos.y + 30.0 * s && mon.contains(v2(x, top - 10.0 * s)) {
                    cands.push((sf.id, v2(x, top)));
                    break;
                }
            }
        }
        if cands.is_empty() {
            d.sky = None;
            d.vel = Vec2::ZERO;
            d.set(DogState::Fall, 0.0);
            return;
        }
        let (sid, t) = cands[self.rng.range_i(0, cands.len() as i32) as usize];
        let dx = t.x - d.pos.x;
        let dy = t.y - d.pos.y;
        let mut end = v2(t.x, d.pos.y + dy.min(dx.abs() * SKY_SLOPE));
        if dy > 140.0 * s && self.rng.chance(0.35) {
            // Part of the way down, then a leap.
            end = d.pos.lerp(end, 0.55);
        }
        sky.target = Some((sid, t));
        sky.down = true;
        sky.legs = 0;
        if (end.x - d.pos.x).abs() < 12.0 * s {
            // Right above it: just jump.
            d.sky = Some(sky);
            self.dog_sky_jump(d, s);
            return;
        }
        sky.from = d.pos;
        sky.to = end;
        d.sky = Some(sky);
        d.pace = 1.0;
        d.set(DogState::AirWalk, 60.0);
    }

    /// Up on the stairs and done with something: look around, then on to
    /// the next flight, or back down after a while.
    fn dog_sky_think(&mut self, d: &mut Dog, s: f32) {
        let Some(sky) = d.sky else { return };
        if matches!(d.state, DogState::Snap | DogState::Belly) && self.dog_play_done(d) {
            return;
        }
        if sky.down {
            // Interrupted on the way down: carry on.
            d.set(DogState::AirWalk, 60.0);
            return;
        }
        if sky.legs == 0 || self.time - sky.since > SKY_TRIP {
            self.dog_sky_descend(d, s);
            return;
        }
        let walked = d.state == DogState::AirWalk;
        let opts = [(0u8, if walked { 1.2 } else { 3.0 }), (1, 1.3), (2, 1.0), (3, 1.6), (4, 0.2)];
        let total: f32 = opts.iter().map(|o| o.1).sum();
        let mut pick = self.rng.range(0.0, total);
        let mut choice = 0;
        for (c, w) in opts {
            if pick < w {
                choice = c;
                break;
            }
            pick -= w;
        }
        match choice {
            0 => {
                if !self.dog_sky_leg(d, s, false) {
                    self.dog_sky_descend(d, s);
                }
            }
            1 => d.set(DogState::Sit, self.rng.range(1.5, 3.5)),
            3 => {
                let f = Fidget::ALL[self.rng.range_i(0, Fidget::ALL.len() as i32) as usize];
                d.set(DogState::Fidget(f), f.time());
            }
            4 => {
                d.bubble = Some(("Woof!", 1.0));
                d.set(DogState::Bark, 1.2);
            }
            _ => d.set(DogState::Idle, self.rng.range(1.0, 2.5)),
        }
    }
}

// ---------------------------------------------------------------------------
// The dog menu: toys, tricks, treats and naps
// ---------------------------------------------------------------------------

impl World {
    /// Drop a toy near `near` (the pointer) or, without one, next to the
    /// dog. It falls onto whatever is below and the dog goes to get it.
    pub fn drop_toy(&mut self, t: Toy, near: Option<Vec2>) -> Option<u32> {
        let by_dog = self.dog.as_ref().filter(|d| !d.gone).map(|d| d.pos + v2(d.face * 150.0, -90.0) * (d.scale * DOG_SIZE));
        let base = near.or(by_dog).unwrap_or_else(|| self.bounds.center());
        let m = self.monitor_at(base).or_else(|| self.monitors.first()).copied()?;
        let s = m.scale;
        let x = base.x.clamp(m.rect.x + 30.0 * s, m.rect.right() - 30.0 * s);
        let y = (base.y - 24.0 * s).clamp(m.rect.y + 10.0 * s, m.rect.bottom() - 30.0 * s);
        let color = t.color(self.rng.next_u32());
        let id = self.spawn_decor(DecorKind::Toy(t), v2(x, y), color);
        let (vx, spin) = (self.rng.range(-50.0, 50.0) * s, self.rng.range(-3.0, 3.0));
        if let Some(i) = self.body_index(id) {
            let b = &mut self.bodies[i];
            b.vel = v2(vx, -140.0 * s);
            b.spin = if t == Toy::Ball { 0.0 } else { spin };
        }
        if t == Toy::Squeaky {
            self.events.push(Event::Squeak { x });
        }
        self.dog_fetch_this(id);
        Some(id)
    }

    /// The dog is keen to get this toy (or treat): dropped from the menu or
    /// thrown by the user. It comes down off the invisible stairs for it.
    pub fn dog_fetch_this(&mut self, id: u32) {
        let Some(d) = self.dog.as_mut() else { return };
        if d.gone || matches!(d.state, DogState::Leave | DogState::Held) {
            return;
        }
        d.want = Some(id);
        d.hops = 0;
        d.ear_v += 6.0;
        if d.state == DogState::Sleep {
            // Toy time beats nap time.
            d.set(DogState::Stretch, 1.0);
        }
        if d.sky.is_some() {
            d.sky = None;
            d.support = None;
            d.vel = Vec2::ZERO;
            d.set(DogState::Fall, 0.0);
        }
    }

    /// The pointer is over the toy in the dog's mouth (grab it for a tug
    /// of war).
    pub fn dog_toy_at(&self, p: Vec2) -> bool {
        let Some(id) = self.dog.as_ref().filter(|d| d.toy.is_some()).and_then(|d| d.ball) else { return false };
        self.body(id).map(|b| b.contains(p, 5.0 * b.scale)).unwrap_or(false)
    }

    /// Do a trick (from the dog menu). Up on the invisible stairs or in
    /// mid-air it comes down first.
    pub fn dog_trick(&mut self, t: Trick) {
        self.dog_request(Ask::Trick(t));
    }

    /// Nap time: it curls up and sleeps for a good while.
    pub fn dog_nap(&mut self) {
        self.dog_request(Ask::Nap);
    }

    fn dog_request(&mut self, ask: Ask) {
        let Some(mut d) = self.dog.take() else { return };
        if !d.gone && !matches!(d.state, DogState::Held | DogState::Leave) {
            if d.sky.is_some() {
                self.dog_drop_all(&mut d);
                d.sky = None;
                d.support = None;
                d.vel = Vec2::ZERO;
                d.set(DogState::Fall, 0.0);
                d.queued = Some(ask);
            } else if d.is_airborne() {
                d.queued = Some(ask);
            } else {
                self.dog_ask(&mut d, ask);
            }
        }
        self.dog = Some(d);
    }

    pub(crate) fn dog_ask(&mut self, d: &mut Dog, ask: Ask) {
        let now = self.time;
        let s = d.scale;
        self.dog_drop_all(d);
        d.attn = 0.0;
        d.wiggle = 0.0;
        d.cool.snap = d.cool.snap.max(now + 6.0);
        let Ask::Trick(t) = ask else {
            // Nap time.
            d.wag_speed = 4.0;
            d.bubble = None;
            let dur = self.rng.range(45.0, 75.0);
            d.set(DogState::Sleep, dur);
            d.trick = true;
            return;
        };
        if self.cursor.valid && (self.cursor.pos.x - d.pos.x).abs() > 20.0 * s {
            d.face = (self.cursor.pos.x - d.pos.x).signum();
        }
        d.ear_v += 5.0;
        d.wag_speed = d.wag_speed.max(22.0);
        match t {
            Trick::Sit => {
                d.tilt_t = 1.4;
                d.set(DogState::Sit, 4.0);
            }
            Trick::RollOver => d.set(DogState::RollOver, ROLL_OVER_TIME),
            Trick::PlayDead => d.set(DogState::PlayDead, PLAY_DEAD_TIME),
            Trick::Spin => d.set(DogState::Spin, SPIN_TIME),
            Trick::Dig => {
                d.cool.dig = now + 6.0;
                d.set(DogState::Dig, 2.6);
            }
            Trick::Zoomies => {
                let room = d.support.and_then(|id| self.surface(id)).map(|f| f.rect.w > 340.0 * s).unwrap_or(false);
                if room {
                    d.zoom_left = self.rng.range_i(3, 6) as u32;
                    d.target_x = d.pos.x + d.face * 120.0 * s;
                    d.cool.zoom = now + 30.0;
                    d.hearts = 1.0;
                    d.set(DogState::Zoomies, 6.0);
                } else {
                    d.set(DogState::Spin, SPIN_TIME);
                }
            }
            Trick::PlayBow => {
                d.cool.bow = now + 6.0;
                d.set(DogState::PlayBow, 2.2);
            }
        }
        d.trick = true;
    }

    /// Toss the dog a treat: it comes flying in from the side, the dog
    /// jumps up, catches it in the air and crunches it happily.
    pub fn dog_treat(&mut self) -> Option<u32> {
        let mut d = self.dog.take()?;
        if d.gone || matches!(d.state, DogState::Held | DogState::Leave) {
            self.dog = Some(d);
            return None;
        }
        let s = d.scale;
        let k = s * DOG_SIZE;
        if d.sky.is_some() {
            self.dog_drop_all(&mut d);
            d.sky = None;
            d.support = None;
            d.vel = Vec2::ZERO;
            d.set(DogState::Fall, 0.0);
        }
        let airborne = d.is_airborne();
        if !airborne {
            self.dog_drop_all(&mut d);
        }
        // From the pointer's side (or wherever there is room).
        let mon = self.monitor_at(d.pos - v2(0.0, 10.0)).or_else(|| self.monitors.first()).map(|m| m.rect).unwrap_or(self.bounds);
        let mut side = if self.cursor.valid && (self.cursor.pos.x - d.pos.x).abs() > 30.0 * s { (self.cursor.pos.x - d.pos.x).signum() } else { d.face };
        let reach = 170.0 * k;
        if (side > 0.0 && d.pos.x + reach > mon.right() - 10.0) || (side < 0.0 && d.pos.x - reach < mon.x + 10.0) {
            side = -side;
        }
        if !airborne {
            d.face = side;
        }
        let catch = d.pos + v2(side * 28.0 * k, -78.0 * k);
        let start = d.pos + v2(side * reach, -130.0 * k);
        let start = v2(start.x, start.y.max(mon.y + 20.0 * s));
        let t = 0.8;
        let vel = (catch - start) * (1.0 / t) - v2(0.0, 0.5 * GRAVITY * t);
        let id = self.spawn_decor(DecorKind::Treat, start, Color::hex(TREAT_COLOR));
        if let Some(i) = self.body_index(id) {
            let b = &mut self.bodies[i];
            b.vel = vel;
            b.spin = -side * 8.0;
        }
        d.bubble = Some(("!", 0.8));
        d.ear_v += 8.0;
        d.wag_speed = 28.0;
        if airborne {
            d.want = Some(id);
        } else {
            d.set(DogState::Beg(id), 3.5);
        }
        self.dog = Some(d);
        Some(id)
    }

    /// Put a toy in the dog's mouth (it draws it with its head).
    fn dog_take_toy(&mut self, d: &mut Dog, id: u32) -> bool {
        let Some((t, c)) = self.body(id).and_then(|b| b.toy().map(|t| (t, b.color))) else { return false };
        d.ball = Some(id);
        d.toy = Some((t, c));
        true
    }

    /// Got it: a toy goes in the mouth (a chew first, now and then), a
    /// treat is eaten.
    fn dog_got_prize(&mut self, d: &mut Dog, id: u32, treat: bool) {
        if d.want == Some(id) {
            d.want = None;
        }
        if treat {
            self.dog_eat_treat(d, id);
            return;
        }
        if !self.dog_take_toy(d, id) {
            return;
        }
        let x = d.pos.x;
        let squeaky = matches!(d.toy, Some((Toy::Squeaky, _)));
        self.events.push(if squeaky { Event::Squeak { x } } else { Event::Chomp { x } });
        d.hops = 0;
        d.fetch_home = if self.cursor.valid { self.cursor.pos } else { d.fetch_home };
        d.wag_speed = 28.0;
        d.ear_v += 4.0;
        d.bubble = None;
        if d.hop <= 0.0 && self.rng.chance(0.45) {
            let dur = self.rng.range(1.5, 2.5);
            d.set(DogState::Chew(id), dur);
        } else {
            d.set(DogState::Fetch(id), 14.0);
        }
    }

    fn dog_eat_treat(&mut self, d: &mut Dog, id: u32) {
        if let Some(i) = self.body_index(id) {
            self.bodies.remove(i);
        }
        if self.grab.map(|g| g.body == id).unwrap_or(false) {
            self.grab = None;
        }
        if d.want == Some(id) {
            d.want = None;
        }
        self.events.push(Event::Munch { x: d.pos.x });
        d.hearts = 1.0;
        d.burst = 0.5;
        d.wag_speed = 34.0;
        d.ear_v += 4.0;
        d.squash = d.squash.max(0.15);
        d.set(DogState::Munch, MUNCH_TIME);
    }

    /// Get over to the ledge under `p` (a toy lying there, the pointer): a
    /// leap if it is in reach, otherwise it pops up over there in a puff of
    /// snow. False if it is on that ledge already (or there is none).
    fn dog_go_to(&mut self, d: &mut Dog, p: Vec2, s: f32) -> bool {
        let Some((sid, _, _)) = self.dog_spot(p) else { return false };
        if Some(sid) == d.support || d.sky.is_some() {
            return false;
        }
        let Some(rect) = self.surface(sid).map(|f| f.rect) else { return false };
        let k = s * DOG_SIZE;
        let side = if p.x >= d.pos.x { 1.0 } else { -1.0 };
        let lo = rect.x + 26.0 * s;
        let tx = (p.x - side * 30.0 * k).clamp(lo, (rect.right() - 26.0 * s).max(lo));
        let Some((top, _, _)) = self.surface_top(sid, tx) else { return false };
        let dx = tx - d.pos.x;
        let rise = d.pos.y - top;
        d.hops = d.hops.saturating_add(1);
        if d.hops <= 2 && dx.abs() < 330.0 * s && rise < 210.0 * s && rise > -520.0 * s {
            let apex = rise.max(0.0) + 50.0 * s;
            let vy = -(2.0 * GRAVITY * apex).sqrt();
            let t = -vy / GRAVITY + (2.0 * (apex - rise).max(1.0) / GRAVITY).sqrt();
            d.vel = v2(dx / t, vy);
            if dx.abs() > 2.0 * s {
                d.face = dx.signum();
            }
            d.support = None;
            d.set(DogState::Jump, 0.0);
            self.events.push(Event::Paw { amount: 0.5, x: d.pos.x });
        } else {
            // Too far to jump: it pops up over there.
            self.spawn_puffs(d.pos - v2(0.0, 14.0 * s), 10, 120.0, s);
            d.pos = v2(tx, top);
            d.prev_x = tx;
            d.vel = Vec2::ZERO;
            d.support = Some(sid);
            d.face = side;
            self.spawn_puffs(d.pos - v2(0.0, 10.0 * s), 12, 140.0, s);
        }
        true
    }

    /// Bringing a toy back to a pointer over another ledge: get over there
    /// first. True if it is on its way.
    fn dog_fetch_over(&mut self, d: &mut Dog, s: f32) -> bool {
        if !self.cursor.valid {
            return false;
        }
        let c = self.cursor.pos;
        match self.dog_spot(c) {
            Some((sid, _, _)) if Some(sid) != d.support => self.dog_go_to(d, c, s),
            _ => false,
        }
    }

    /// Going after a toy (or a treat): run to it, leap or pop over to the
    /// ledge it lies on, jump for it in the air, pick it up. Returns the
    /// running speed.
    fn dog_chase_prize(&mut self, d: &mut Dog, id: u32, s: f32) -> f32 {
        let k = s * DOG_SIZE;
        let Some((bp, br, bv, held, grounded, support, treat)) = self.body(id).map(|b| (b.pos, b.r, b.vel, b.held, b.grounded, b.support, b.is_treat())) else {
            if d.want == Some(id) {
                d.want = None;
            }
            d.timer = d.timer.max(d.dur);
            return 0.0;
        };
        if held {
            // Picked up by the user: sit and wait for the throw.
            if self.cursor.valid && (self.cursor.pos.x - d.pos.x).abs() > 8.0 * k {
                d.face = (self.cursor.pos.x - d.pos.x).signum();
            }
            d.wag_speed = 26.0;
            d.set(DogState::Sit, 1.0);
            return 0.0;
        }
        if d.timer >= d.dur {
            // Gave up on it.
            if d.want == Some(id) {
                d.want = None;
            }
            return 0.0;
        }
        let m = d.mouth();
        if (bp - m).len() < 15.0 * k + br && bv.len() < 1500.0 * s {
            self.dog_got_prize(d, id, treat);
            return 0.0;
        }
        let rest = grounded && bv.len() < 80.0 * s;
        if let (true, Support::Surface(sid)) = (rest, support) {
            if Some(sid) != d.support && self.dog_go_to(d, bp, s) {
                return 0.0;
            }
        }
        let rel = bp.x - d.pos.x;
        let ahead = rel * d.face;
        let reach = 39.0 * k;
        let low = bp.y > d.pos.y - 60.0 * k && bp.y < d.pos.y + 14.0 * s;
        d.wag_speed = d.wag_speed.max(20.0);
        if !grounded && !low {
            // In flight: run to where it is coming down, and jump for it
            // just as it gets there.
            if dog_jump_for(d, bp, bv, k) {
                return 0.0;
            }
            let down = falls_to(bp, bv, m.y).map(|(_, x)| x).unwrap_or(bp.x);
            let lead = (down - bp.x).clamp(-400.0 * s, 400.0 * s);
            let go = (bp.x + lead - d.pos.x) * d.face - reach;
            if go < -reach - 4.0 * s {
                d.face = -d.face;
                return RUN * 0.45;
            }
            return if go > 6.0 * s { RUN * (go / (120.0 * s)).clamp(0.3, 1.0) } else { 0.0 };
        }
        if ahead < -4.0 * s {
            d.face = rel.signum();
            return RUN * 0.5;
        }
        if ahead > reach - 8.0 * s || !low {
            if rest && !low {
                // Somewhere it cannot get to: give up.
                if d.want == Some(id) {
                    d.want = None;
                }
                d.timer = d.dur;
                return 0.0;
            }
            return RUN * ((ahead - reach) / (90.0 * s)).clamp(0.35, 1.0);
        }
        // Right there: pick it up.
        self.dog_got_prize(d, id, treat);
        0.0
    }

    /// Lying down with the toy between its paws, chewing (a squeaky toy
    /// squeaks at every bite).
    fn dog_chew_step(&mut self, d: &mut Dog, id: u32, dt: f32) {
        if self.grab.map(|g| g.body == id).unwrap_or(false) {
            self.dog_tug_start(d, id);
            return;
        }
        if d.ball != Some(id) || self.body(id).is_none() {
            d.ball = None;
            d.toy = None;
            d.bubble = Some(("?", 1.2));
            d.set(DogState::Sit, 1.4);
            return;
        }
        d.wag_speed = d.wag_speed.max(18.0);
        d.beat += dt;
        if d.beat >= 0.36 {
            d.beat = 0.0;
            let x = d.pos.x;
            if matches!(d.toy, Some((Toy::Squeaky, _))) {
                self.events.push(Event::Squeak { x });
            } else if self.rng.chance(0.5) {
                self.events.push(Event::Chomp { x });
            }
        }
        if d.timer >= d.dur {
            d.set(DogState::Fetch(id), 14.0);
        }
    }

    /// Tug of war: it hangs on, pulls back and growls; pulled far it gets
    /// dragged along with its paws skidding. Let go of, it has won (and
    /// trots off with the toy); pulled really hard, it lets go and asks for
    /// a throw.
    fn dog_tug_step(&mut self, d: &mut Dog, id: u32, g: Ground, dt: f32, s: f32) {
        let k = s * DOG_SIZE;
        if self.body(id).is_none() {
            d.ball = None;
            d.toy = None;
            d.set(DogState::Sit, 1.2);
            return;
        }
        let Some(gr) = self.grab.filter(|gr| gr.body == id) else {
            // Let go of: it is all the dog's! A victory chew, then back with it.
            if self.dog_take_toy(d, id) {
                d.hearts = 0.7;
                d.wag_speed = 34.0;
                self.events.push(Event::Yip { x: d.pos.x });
                d.set(DogState::Chew(id), 1.1);
            } else {
                d.ball = None;
                d.set(DogState::Sit, 1.2);
            }
            return;
        };
        let hand = self.cursor.pos + gr.offset;
        let pull = hand - d.mouth();
        if pull.x.abs() > 8.0 * k {
            d.face = pull.x.signum();
        }
        let stretch = (pull.len() - 16.0 * k).max(0.0);
        d.tug = (stretch / (50.0 * k)).clamp(0.0, 1.0);
        d.wag_speed = d.wag_speed.max(26.0);
        // Pulled far, it gets dragged along, paws skidding in the snow.
        let drag = ((stretch - 20.0 * k).max(0.0) * 3.0 * dt).min(320.0 * s * dt);
        if drag > 0.0 && pull.x.abs() > 1.0 {
            let lo = g.x0 + 26.0 * s;
            let hi = (g.x1 - 26.0 * s).max(lo);
            d.pos.x = (d.pos.x + pull.x.signum() * drag).clamp(lo, hi);
            d.step_acc += drag;
            if d.step_acc > 10.0 * k {
                d.step_acc = 0.0;
                for front in [true, false] {
                    let x = d.paw_x(front);
                    if self.snow_at(g.si, x).0 > 0.6 * s {
                        self.dog_print(g.si, x, 4.0 * k, 0.5, PRINT_TRACK);
                    }
                }
            }
        }
        d.beat += dt;
        if d.beat > 1.1 {
            d.beat = 0.0;
            if self.rng.chance(0.6) {
                d.bubble = Some(("Grr", 0.9));
                d.voiced = Some("Grr");
                self.events.push(Event::Snuffle { x: d.pos.x });
            }
        }
        // Pulled really hard (or after a long while): the pointer wins.
        if stretch > 140.0 * k || d.timer > 14.0 {
            d.ball = None;
            d.toy = None;
            d.want = Some(id);
            d.hearts = 0.5;
            d.cool.bow = self.time + 4.0;
            self.events.push(Event::Yip { x: d.pos.x });
            d.set(DogState::PlayBow, 1.8);
        }
    }

    /// Play dead, roll over, spin: the tricks it does on request.
    fn dog_trick_step(&mut self, d: &mut Dog, g: Ground, s: f32) {
        let k = s * DOG_SIZE;
        let x = d.pos.x;
        let snowy = self.snow_at(g.si, x).0 > 1.0 * s;
        match d.state {
            DogState::PlayDead => {
                d.wag_speed = if d.timer < d.dur - 0.6 { 0.0 } else { 30.0 };
                if d.phase == 0 && d.timer > 0.32 {
                    // Flop!
                    d.phase = 1;
                    d.squash = 0.45;
                    self.events.push(Event::Plop { amount: 0.4, x });
                    if snowy {
                        self.dog_print(g.si, x, 16.0 * k, 0.45, PRINT_ROLL);
                        self.spawn_puffs(d.pos, 6, 90.0, s);
                    }
                }
                if d.phase == 1 && d.timer > d.dur - 0.45 {
                    // ... and back up with a bounce.
                    d.phase = 2;
                    d.hop_v = 240.0 * s;
                    d.hop = 0.01;
                    d.ear_v += 8.0;
                    self.events.push(Event::Yip { x });
                }
                if d.timer >= d.dur {
                    d.hearts = 1.0;
                    d.cool.bow = self.time + 6.0;
                    d.set(DogState::PlayBow, 1.6);
                }
            }
            DogState::RollOver => {
                d.wag_speed = d.wag_speed.max(22.0);
                let u = d.timer / d.dur.max(0.1);
                if (d.phase == 0 && u > 0.3) || (d.phase == 1 && u > 0.62) {
                    d.phase += 1;
                    if snowy {
                        self.dog_print(g.si, x, 15.0 * k, 0.4, PRINT_ROLL);
                        self.events.push(Event::Crunch { amount: 0.15, x });
                        d.snow_on = (d.snow_on + 0.15).min(1.0);
                    }
                }
                if d.timer >= d.dur {
                    d.hearts = 0.9;
                    d.tilt_t = 1.4;
                    d.set(DogState::Sit, 1.8);
                }
            }
            _ => {
                // A twirl: two turns on the spot.
                d.wag_speed = d.wag_speed.max(28.0);
                let half_turns = (d.timer / d.dur.max(0.1) * 4.0) as u8;
                if half_turns != d.phase && half_turns < 4 {
                    d.phase = half_turns;
                    let px = d.paw_x(half_turns % 2 == 0);
                    if self.snow_at(g.si, px).0 > 0.6 * s {
                        self.dog_print(g.si, px, 3.5 * k, 0.35, PRINT_PAW);
                    }
                }
                if d.timer >= d.dur {
                    d.hearts = 0.9;
                    d.set(DogState::Sit, 1.6);
                }
            }
        }
    }

    /// Eyes on a tossed treat: get under it and snap it out of the air (or
    /// go and find it if it lands). Returns the walking speed.
    fn dog_beg_step(&mut self, d: &mut Dog, id: u32, s: f32) -> f32 {
        let k = s * DOG_SIZE;
        let Some((bp, br, bv, held, grounded)) = self.body(id).map(|b| (b.pos, b.r, b.vel, b.held, b.grounded)) else {
            d.bubble = Some(("?", 1.2));
            d.set(DogState::Sit, 1.5);
            return 0.0;
        };
        d.wag_speed = d.wag_speed.max(24.0);
        if held {
            // The user has it: sit nicely and wait.
            d.timer = d.timer.min(d.dur - 0.5);
            return 0.0;
        }
        let m = d.mouth();
        if (bp - m).len() < 16.0 * k + br {
            self.dog_eat_treat(d, id);
            return 0.0;
        }
        if grounded || d.timer >= d.dur {
            // Missed: off it goes to find it.
            d.want = Some(id);
            d.set(DogState::Chase(id), 6.0);
            return 0.0;
        }
        if d.hop > 0.0 || dog_jump_for(d, bp, bv, k) {
            return 0.0;
        }
        // Shuffle under where it is coming down.
        let Some((_, x)) = falls_to(bp, bv, m.y) else { return 0.0 };
        if (x - d.pos.x) * d.face < 0.0 {
            d.face = -d.face;
        }
        if (x - m.x) * d.face > 12.0 * k {
            WALK * 1.6
        } else {
            0.0
        }
    }

    /// Crunching a treat: hearts and a happy tail.
    fn dog_munch_step(&mut self, d: &mut Dog, dt: f32) {
        d.wag_speed = d.wag_speed.max(30.0);
        d.beat += dt;
        if d.beat >= 0.3 && d.timer < d.dur - 0.25 {
            d.beat = 0.0;
            self.events.push(Event::Munch { x: d.pos.x });
        }
        if d.timer >= d.dur {
            d.hearts = 1.0;
            d.bubble = Some(("♥", 1.3));
            d.voiced = None;
            d.tilt_t = 1.4;
            d.set(DogState::Sit, 2.5);
        }
    }
}
