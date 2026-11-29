//! Small, dependency-free math toolkit: vectors, rectangles, colors,
//! a deterministic PRNG, value noise, easing and springs.

use serde::{Deserialize, Serialize};
use std::ops::{Add, AddAssign, Div, Mul, MulAssign, Neg, Sub, SubAssign};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

#[inline]
pub const fn v2(x: f32, y: f32) -> Vec2 {
    Vec2 { x, y }
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 { x: 0.0, y: 0.0 };
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    #[inline]
    pub fn len(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
    #[inline]
    pub fn len_sq(self) -> f32 {
        self.x * self.x + self.y * self.y
    }
    #[inline]
    pub fn dot(self, o: Vec2) -> f32 {
        self.x * o.x + self.y * o.y
    }
    #[inline]
    pub fn normalized(self) -> Vec2 {
        let l = self.len();
        if l > 1e-6 {
            self * (1.0 / l)
        } else {
            Vec2::ZERO
        }
    }
    #[inline]
    pub fn perp(self) -> Vec2 {
        v2(-self.y, self.x)
    }
    #[inline]
    pub fn lerp(self, o: Vec2, t: f32) -> Vec2 {
        self + (o - self) * t
    }
    #[inline]
    pub fn rotated(self, a: f32) -> Vec2 {
        let (s, c) = a.sin_cos();
        v2(self.x * c - self.y * s, self.x * s + self.y * c)
    }
    #[inline]
    pub fn clamp_len(self, max: f32) -> Vec2 {
        let l = self.len();
        if l > max && l > 0.0 {
            self * (max / l)
        } else {
            self
        }
    }
}

impl Add for Vec2 {
    type Output = Vec2;
    #[inline]
    fn add(self, o: Vec2) -> Vec2 {
        v2(self.x + o.x, self.y + o.y)
    }
}
impl Sub for Vec2 {
    type Output = Vec2;
    #[inline]
    fn sub(self, o: Vec2) -> Vec2 {
        v2(self.x - o.x, self.y - o.y)
    }
}
impl Mul<f32> for Vec2 {
    type Output = Vec2;
    #[inline]
    fn mul(self, s: f32) -> Vec2 {
        v2(self.x * s, self.y * s)
    }
}
impl Div<f32> for Vec2 {
    type Output = Vec2;
    #[inline]
    fn div(self, s: f32) -> Vec2 {
        v2(self.x / s, self.y / s)
    }
}
impl Neg for Vec2 {
    type Output = Vec2;
    #[inline]
    fn neg(self) -> Vec2 {
        v2(-self.x, -self.y)
    }
}
impl AddAssign for Vec2 {
    #[inline]
    fn add_assign(&mut self, o: Vec2) {
        self.x += o.x;
        self.y += o.y;
    }
}
impl SubAssign for Vec2 {
    #[inline]
    fn sub_assign(&mut self, o: Vec2) {
        self.x -= o.x;
        self.y -= o.y;
    }
}
impl MulAssign<f32> for Vec2 {
    #[inline]
    fn mul_assign(&mut self, s: f32) {
        self.x *= s;
        self.y *= s;
    }
}

/// Axis-aligned rectangle (origin top-left, y grows downwards).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    #[inline]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    #[inline]
    pub fn from_ltrb(l: f32, t: f32, r: f32, b: f32) -> Self {
        Self { x: l, y: t, w: r - l, h: b - t }
    }
    #[inline]
    pub fn left(&self) -> f32 {
        self.x
    }
    #[inline]
    pub fn top(&self) -> f32 {
        self.y
    }
    #[inline]
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    #[inline]
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    #[inline]
    pub fn center(&self) -> Vec2 {
        v2(self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
    #[inline]
    pub fn contains(&self, p: Vec2) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
    }
    #[inline]
    pub fn intersects(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
    pub fn intersection(&self, o: &Rect) -> Option<Rect> {
        let l = self.x.max(o.x);
        let t = self.y.max(o.y);
        let r = self.right().min(o.right());
        let b = self.bottom().min(o.bottom());
        if r > l && b > t {
            Some(Rect::from_ltrb(l, t, r, b))
        } else {
            None
        }
    }
    pub fn union(&self, o: &Rect) -> Rect {
        Rect::from_ltrb(self.x.min(o.x), self.y.min(o.y), self.right().max(o.right()), self.bottom().max(o.bottom()))
    }
    #[inline]
    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0))
    }
    #[inline]
    pub fn inset_xy(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, (self.w - 2.0 * dx).max(0.0), (self.h - 2.0 * dy).max(0.0))
    }
    #[inline]
    pub fn translate(&self, d: Vec2) -> Rect {
        Rect::new(self.x + d.x, self.y + d.y, self.w, self.h)
    }
    #[inline]
    pub fn origin(&self) -> Vec2 {
        v2(self.x, self.y)
    }
    #[inline]
    pub fn size(&self) -> Vec2 {
        v2(self.w, self.h)
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }
    /// Split off `amount` from the left side, returning (left, rest).
    pub fn split_left(&self, amount: f32) -> (Rect, Rect) {
        let a = amount.min(self.w);
        (Rect::new(self.x, self.y, a, self.h), Rect::new(self.x + a, self.y, self.w - a, self.h))
    }
    pub fn split_top(&self, amount: f32) -> (Rect, Rect) {
        let a = amount.min(self.h);
        (Rect::new(self.x, self.y, self.w, a), Rect::new(self.x, self.y + a, self.w, self.h - a))
    }
}

/// Linear-ish sRGB color with straight (non-premultiplied) alpha, 0..1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Default for Color {
    fn default() -> Self {
        Color::WHITE
    }
}

impl Color {
    pub const WHITE: Color = Color { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    pub const BLACK: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
    pub const TRANSPARENT: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    #[inline]
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
    #[inline]
    pub fn rgb8(r: u8, g: u8, b: u8) -> Self {
        Self { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 }
    }
    /// `0xRRGGBB`
    #[inline]
    pub fn hex(v: u32) -> Self {
        Self::rgb8((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }
    #[inline]
    pub fn hexa(v: u32, a: f32) -> Self {
        Self::hex(v).with_alpha(a)
    }
    #[inline]
    pub fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }
    #[inline]
    pub fn mul_alpha(self, k: f32) -> Self {
        Self { a: self.a * k, ..self }
    }
    pub fn lerp(self, o: Color, t: f32) -> Color {
        Color { r: self.r + (o.r - self.r) * t, g: self.g + (o.g - self.g) * t, b: self.b + (o.b - self.b) * t, a: self.a + (o.a - self.a) * t }
    }
    pub fn lighten(self, t: f32) -> Color {
        self.lerp(Color::WHITE.with_alpha(self.a), t)
    }
    pub fn darken(self, t: f32) -> Color {
        self.lerp(Color::BLACK.with_alpha(self.a), t)
    }
    pub fn to_u32(self) -> u32 {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        (c(self.r) << 16) | (c(self.g) << 8) | c(self.b)
    }
    pub fn luminance(self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }
}

// ---------------------------------------------------------------------------
// Scalar helpers
// ---------------------------------------------------------------------------

#[inline]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
#[inline]
pub fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}
#[inline]
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp01((x - e0) / (e1 - e0));
    t * t * (3.0 - 2.0 * t)
}
#[inline]
pub fn inv_lerp(a: f32, b: f32, v: f32) -> f32 {
    if (b - a).abs() < 1e-9 {
        0.0
    } else {
        (v - a) / (b - a)
    }
}
/// Frame-rate independent exponential approach of `cur` towards `target`.
#[inline]
pub fn approach(cur: f32, target: f32, rate: f32, dt: f32) -> f32 {
    target + (cur - target) * (-rate * dt).exp()
}
#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = clamp01(t);
    1.0 - (1.0 - t).powi(3)
}
#[inline]
pub fn ease_in_out(t: f32) -> f32 {
    let t = clamp01(t);
    t * t * (3.0 - 2.0 * t)
}
/// Overshooting ease used for "pop" animations.
#[inline]
pub fn ease_out_back(t: f32) -> f32 {
    let t = clamp01(t);
    let c1 = 1.70158;
    let c3 = c1 + 1.0;
    1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}

/// Critically-damped-ish spring used by UI and dock animations.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
}

impl Spring {
    pub fn new(v: f32) -> Self {
        Self { value: v, velocity: 0.0 }
    }
    /// `stiffness` ~ 100..600, `damping` ~ 10..40.
    pub fn step(&mut self, target: f32, stiffness: f32, damping: f32, dt: f32) -> f32 {
        // Semi-implicit Euler with sub-stepping for stability at low frame rates.
        let steps = ((dt / (1.0 / 240.0)).ceil() as usize).clamp(1, 16);
        let h = dt / steps as f32;
        for _ in 0..steps {
            let force = (target - self.value) * stiffness - self.velocity * damping;
            self.velocity += force * h;
            self.value += self.velocity * h;
        }
        self.value
    }
    pub fn settled(&self, target: f32) -> bool {
        (self.value - target).abs() < 1e-3 && self.velocity.abs() < 1e-3
    }
}

// ---------------------------------------------------------------------------
// Deterministic PRNG (PCG32)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
    inc: u64,
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut r = Rng { state: 0, inc: (seed << 1) | 1 };
        r.next_u32();
        r.state = r.state.wrapping_add(seed ^ 0x853c_49e6_748f_ea9b);
        r.next_u32();
        r
    }
    #[inline]
    pub fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old.wrapping_mul(6364136223846793005).wrapping_add(self.inc);
        let xorshifted = (((old >> 18) ^ old) >> 27) as u32;
        let rot = (old >> 59) as u32;
        xorshifted.rotate_right(rot)
    }
    /// Uniform in [0, 1).
    #[inline]
    pub fn f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16_777_216.0)
    }
    #[inline]
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f32()
    }
    #[inline]
    pub fn range_i(&mut self, a: i32, b_exclusive: i32) -> i32 {
        if b_exclusive <= a {
            return a;
        }
        a + (self.next_u32() % (b_exclusive - a) as u32) as i32
    }
    #[inline]
    pub fn chance(&mut self, p: f32) -> bool {
        self.f32() < p
    }
    #[inline]
    pub fn sign(&mut self) -> f32 {
        if self.next_u32() & 1 == 0 {
            -1.0
        } else {
            1.0
        }
    }
    /// Approximately normal (sum of uniforms), mean 0, sd ~1.
    pub fn normal(&mut self) -> f32 {
        (self.f32() + self.f32() + self.f32() + self.f32() - 2.0) * 1.732
    }
    /// Biased towards small values: good for flake sizes.
    pub fn pow_range(&mut self, a: f32, b: f32, pow: f32) -> f32 {
        a + (b - a) * self.f32().powf(pow)
    }
}

// ---------------------------------------------------------------------------
// Hashing and value noise
// ---------------------------------------------------------------------------

#[inline]
pub fn hash32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}
#[inline]
pub fn hash2(x: i32, y: i32) -> u32 {
    hash32((x as u32).wrapping_mul(0x9E37_79B1) ^ hash32(y as u32 ^ 0x68E3_1DA4))
}
#[inline]
pub fn hash_f(x: u32) -> f32 {
    (hash32(x) >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// 1D value noise in [-1, 1].
pub fn noise1(x: f32) -> f32 {
    let i = x.floor();
    let f = x - i;
    let a = hash_f(i as i32 as u32);
    let b = hash_f((i as i32 + 1) as u32);
    let t = f * f * (3.0 - 2.0 * f);
    (a + (b - a) * t) * 2.0 - 1.0
}

/// 2D value noise in [-1, 1].
pub fn noise2(x: f32, y: f32) -> f32 {
    let ix = x.floor();
    let iy = y.floor();
    let fx = x - ix;
    let fy = y - iy;
    let (ix, iy) = (ix as i32, iy as i32);
    let h = |a: i32, b: i32| (hash2(a, b) >> 8) as f32 * (1.0 / 16_777_216.0);
    let v00 = h(ix, iy);
    let v10 = h(ix + 1, iy);
    let v01 = h(ix, iy + 1);
    let v11 = h(ix + 1, iy + 1);
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let a = v00 + (v10 - v00) * sx;
    let b = v01 + (v11 - v01) * sx;
    (a + (b - a) * sy) * 2.0 - 1.0
}

/// Fractal 1D noise.
pub fn fbm1(x: f32, octaves: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut freq = 1.0;
    let mut norm = 0.0;
    for o in 0..octaves {
        sum += noise1(x * freq + o as f32 * 17.13) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.03;
    }
    sum / norm
}

pub fn fbm2(x: f32, y: f32, octaves: u32) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut freq = 1.0;
    let mut norm = 0.0;
    for o in 0..octaves {
        sum += noise2(x * freq + o as f32 * 31.7, y * freq - o as f32 * 11.3) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.01;
    }
    sum / norm
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_is_deterministic_and_in_range() {
        let mut a = Rng::new(42);
        let mut b = Rng::new(42);
        for _ in 0..1000 {
            let x = a.f32();
            assert_eq!(x, b.f32());
            assert!((0.0..1.0).contains(&x));
        }
    }

    #[test]
    fn noise_is_bounded_and_continuous() {
        let mut prev = noise1(0.0);
        for i in 1..2000 {
            let x = i as f32 * 0.01;
            let n = noise1(x);
            assert!((-1.0..=1.0).contains(&n));
            assert!((n - prev).abs() < 0.1, "noise jumped at {x}");
            prev = n;
        }
        for i in 0..100 {
            let n = noise2(i as f32 * 0.37, i as f32 * 0.11);
            assert!((-1.0..=1.0).contains(&n));
        }
    }

    #[test]
    fn rect_ops() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(5.0, 5.0, 10.0, 10.0);
        assert!(a.intersects(&b));
        assert_eq!(a.intersection(&b), Some(Rect::new(5.0, 5.0, 5.0, 5.0)));
        assert!(a.contains(v2(9.9, 0.0)));
        assert!(!a.contains(v2(10.0, 0.0)));
    }

    #[test]
    fn spring_converges() {
        let mut s = Spring::new(0.0);
        for _ in 0..240 {
            s.step(1.0, 300.0, 30.0, 1.0 / 60.0);
        }
        assert!((s.value - 1.0).abs() < 0.01);
    }
}
