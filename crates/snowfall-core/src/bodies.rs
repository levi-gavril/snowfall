//! Rigid bodies: snowballs, snowmen, loose decorations and the dog's toys.
//!
//! Bodies are circles (snowmen are a rigid stack of circles). They rest on
//! the snow surface of platforms, roll and grow by collecting snow, stack
//! on each other, snap into snowmen and break apart on hard impacts. Toys
//! each fly their own way: a ball bounces and rolls, a frisbee glides on
//! its lift, a bone or a stick tumbles end over end.

use crate::math::{approach, v2, Color, Vec2};
use crate::particles::find_landing;
use crate::snowman::{Glasses, Hat, Nose, Snowman, SnowmanDesign};
use crate::surfaces::MonitorInfo;
use crate::world::{Event, World, CELL, GRAVITY};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    None,
    Surface(u64),
    Body(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecorKind {
    Hat(Hat),
    Carrot,
    Scarf,
    Glasses(Glasses),
    Gift,
    Tree,
    Lantern,
    CandyCane,
    /// One of the dog's toys.
    Toy(Toy),
    /// A dog biscuit tossed to the dog.
    Treat,
}

/// The dog's toys (from the dog menu).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Toy {
    /// A tennis ball: bounces and rolls.
    Ball,
    Bone,
    /// A rubber duck that squeaks when squeezed.
    Squeaky,
    /// Flies on its lift and glides down.
    Frisbee,
    Stick,
}

impl Toy {
    pub const ALL: [Toy; 5] = [Toy::Ball, Toy::Bone, Toy::Squeaky, Toy::Frisbee, Toy::Stick];

    pub fn name(self) -> &'static str {
        match self {
            Toy::Ball => "Ball",
            Toy::Bone => "Bone",
            Toy::Squeaky => "Squeaky toy",
            Toy::Frisbee => "Frisbee",
            Toy::Stick => "Stick",
        }
    }

    /// Collision radius in DIPs. Long, flat toys lie low: their circle is
    /// as thick as they are, the shape itself is [`Toy::extent`].
    pub fn radius(self) -> f32 {
        TOY_SIZE
            * match self {
                Toy::Ball => 7.5,
                Toy::Bone => 4.5,
                Toy::Squeaky => 7.0,
                Toy::Frisbee => 3.6,
                Toy::Stick => 3.4,
            }
    }

    /// Half length (along its angle) and half thickness, DIPs.
    pub fn extent(self) -> (f32, f32) {
        let (l, t) = match self {
            Toy::Ball => (7.5, 7.5),
            Toy::Bone => (12.5, 4.8),
            Toy::Squeaky => (10.0, 7.2),
            Toy::Frisbee => (12.5, 3.8),
            Toy::Stick => (17.0, 3.6),
        };
        (l * TOY_SIZE, t * TOY_SIZE)
    }

    /// The toy's colour (the art adds its own shades).
    pub fn color(self, pick: u32) -> Color {
        match self {
            Toy::Ball => Color::hex(0xc9df3c),
            Toy::Bone => Color::hex(0xf2e6cc),
            Toy::Squeaky => Color::hex(0xffcc33),
            Toy::Frisbee => Color::hex([0xff5a3c, 0x2f9bd6, 0x8f5ad6, 0x37b37e][pick as usize % 4]),
            Toy::Stick => Color::hex(0x8a5a36),
        }
    }

    /// How much the wind carries it.
    fn light(self) -> f32 {
        match self {
            Toy::Ball => 0.35,
            Toy::Bone => 0.4,
            Toy::Squeaky => 0.5,
            Toy::Frisbee => 0.45,
            Toy::Stick => 0.5,
        }
    }
}

/// How much bigger toys are than their art's base size.
pub const TOY_SIZE: f32 = 1.15;

/// Colour of a dog biscuit.
pub const TREAT_COLOR: u32 = 0xc98a4b;

impl DecorKind {
    pub fn is_accessory(self) -> bool {
        matches!(self, DecorKind::Hat(_) | DecorKind::Carrot | DecorKind::Scarf | DecorKind::Glasses(_))
    }
    /// Collision radius in DIPs.
    pub fn radius(self) -> f32 {
        match self {
            DecorKind::Hat(_) => 11.0,
            DecorKind::Carrot => 7.0,
            DecorKind::Scarf => 9.0,
            DecorKind::Glasses(_) => 8.0,
            DecorKind::Gift => 12.0,
            DecorKind::Tree => 18.0,
            DecorKind::Lantern => 11.0,
            DecorKind::CandyCane => 10.0,
            DecorKind::Toy(t) => t.radius(),
            DecorKind::Treat => 3.6,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            DecorKind::Hat(_) => "Hat",
            DecorKind::Carrot => "Carrot",
            DecorKind::Scarf => "Scarf",
            DecorKind::Glasses(_) => "Glasses",
            DecorKind::Gift => "Gift box",
            DecorKind::Tree => "Little tree",
            DecorKind::Lantern => "Lantern",
            DecorKind::CandyCane => "Candy cane",
            DecorKind::Toy(t) => t.name(),
            DecorKind::Treat => "Treat",
        }
    }
}

#[derive(Clone, Debug)]
pub enum BodyKind {
    Snowball,
    Snowman(Box<Snowman>),
    Decor(DecorKind),
}

#[derive(Clone, Debug)]
pub struct Body {
    pub id: u32,
    pub kind: BodyKind,
    /// Centre of the (bottom) ball.
    pub pos: Vec2,
    pub vel: Vec2,
    /// Radius of the (bottom) ball.
    pub r: f32,
    pub angle: f32,
    pub spin: f32,
    pub support: Support,
    pub held: bool,
    pub grounded: bool,
    /// Seconds at rest.
    pub sleep: f32,
    pub age: f32,
    pub color: Color,
    pub scale: f32,
    /// Rolling speed this frame (for audio).
    pub roll: f32,
    /// Drawing seed. The low bits are random; for a snowball the top bits
    /// carry its [`BallLook`] (the renderer only gets the seed).
    pub seed: u32,
    /// Surface to ignore briefly after being knocked off it.
    pub ignore: Option<(u64, f32)>,
    /// In flight after being thrown (or flicked) by the user: it flies
    /// through the sides of the desktop and comes back in on the other
    /// side instead of bouncing off them. Cleared when it lands.
    pub thrown: bool,
    /// Water-equivalent density of a snowball's packed snow: a
    /// hand-packed ball is about [`PACKED`], one rolled through slush is
    /// much heavier. Its snow mass is `π r² dens`, all of which goes back
    /// into the snow when it smashes.
    pub dens: f32,
    /// What a rolled snowball is made of (drawn from it).
    pub look: BallLook,
}

/// Density of a freshly packed snowball.
pub const PACKED: f32 = 0.38;

/// How a rolled snowball looks, from the snow it picked up: the outer
/// layers show what it last rolled through.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BallLook {
    /// Grey of slush rolled into it, 0..1.
    pub grey: f32,
    /// Wet, sticky snow packed smooth and glossy, 0..1.
    pub wet: f32,
    /// Dry powder clinging loosely to the outside (crumbly, fuzzy), 0..1.
    pub powder: f32,
    /// Resting on something: flattened a little at the contact patch.
    pub resting: bool,
}

impl BallLook {
    /// Bits of a drawing seed that stay random (see [`Body::seed`]).
    pub const SEED_MASK: u32 = (1 << 20) - 1;

    /// Pack into the top 12 bits of a drawing seed.
    pub fn pack(self, seed: u32) -> u32 {
        let q = |v: f32, max: f32| (v.clamp(0.0, 1.0) * max).round() as u32;
        (seed & Self::SEED_MASK) | (q(self.grey, 15.0) << 20) | (q(self.wet, 15.0) << 24) | (q(self.powder, 7.0) << 28) | ((self.resting as u32) << 31)
    }

    /// The look packed into a drawing seed.
    pub fn unpack(seed: u32) -> Self {
        BallLook { grey: ((seed >> 20) & 15) as f32 / 15.0, wet: ((seed >> 24) & 15) as f32 / 15.0, powder: ((seed >> 28) & 7) as f32 / 7.0, resting: seed >> 31 != 0 }
    }

    /// Mix in a fraction `k` of new snow of another look (by mass).
    fn mix(&mut self, o: BallLook, k: f32) {
        let k = k.clamp(0.0, 1.0);
        self.grey += (o.grey - self.grey) * k;
        self.wet += (o.wet - self.wet) * k;
        self.powder += (o.powder - self.powder) * k;
    }
}

/// Something thrown crossing the side of the desktop. The world loops
/// sideways: what flies off the left edge comes back in on the right edge
/// (and vice versa), at the same height relative to the monitors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crossing {
    /// Where it left, on the edge it crossed.
    pub exit: Vec2,
    /// Where it comes back in, on the opposite edge.
    pub entry: Vec2,
    /// What to add to its position (and to anything that moves with it).
    pub shift: Vec2,
    /// Direction it keeps flying in: -1 left, +1 right.
    pub dir: f32,
    /// Monitor scale at the exit and at the entry.
    pub exit_scale: f32,
    pub entry_scale: f32,
}

impl Body {
    pub fn snowman(&self) -> Option<&Snowman> {
        match &self.kind {
            BodyKind::Snowman(s) => Some(s),
            _ => None,
        }
    }
    pub fn snowman_mut(&mut self) -> Option<&mut Snowman> {
        match &mut self.kind {
            BodyKind::Snowman(s) => Some(s),
            _ => None,
        }
    }
    pub fn is_snowball(&self) -> bool {
        matches!(self.kind, BodyKind::Snowball)
    }
    pub fn decor(&self) -> Option<DecorKind> {
        match self.kind {
            BodyKind::Decor(d) => Some(d),
            _ => None,
        }
    }
    /// The dog toy this is, if it is one.
    pub fn toy(&self) -> Option<Toy> {
        match self.kind {
            BodyKind::Decor(DecorKind::Toy(t)) => Some(t),
            _ => None,
        }
    }
    pub fn is_treat(&self) -> bool {
        matches!(self.kind, BodyKind::Decor(DecorKind::Treat))
    }
    pub fn mass(&self) -> f32 {
        match &self.kind {
            BodyKind::Snowball => self.r * self.r * (self.dens / PACKED).clamp(0.5, 2.5),
            BodyKind::Snowman(s) => s.parts.iter().map(|r| r * r).sum::<f32>() * 1.2,
            BodyKind::Decor(_) => self.r * self.r * 0.35,
        }
    }
    /// World-space collision circles (centre, radius).
    pub fn circles(&self) -> ([(Vec2, f32); 3], usize) {
        let mut out = [(Vec2::ZERO, 0.0); 3];
        match &self.kind {
            BodyKind::Snowman(s) => {
                let c = s.part_centers();
                let base = c[0];
                let n = c.len().min(3);
                for k in 0..n {
                    let off = (c[k] - base).rotated(self.angle);
                    out[k] = (self.pos + off, s.parts[k]);
                }
                (out, n)
            }
            _ => {
                out[0] = (self.pos, self.r);
                (out, 1)
            }
        }
    }
    pub fn bottom(&self) -> f32 {
        self.pos.y + self.r
    }
    /// Top of the highest circle.
    pub fn top(&self) -> f32 {
        let (c, n) = self.circles();
        c[..n].iter().map(|(p, r)| p.y - r).fold(f32::MAX, f32::min)
    }
    pub fn contains(&self, p: Vec2, pad: f32) -> bool {
        if let Some(t) = self.toy() {
            // Toys are hit by their shape, not their (thin) circle.
            let k = self.r / t.radius().max(0.1);
            let (hl, ht) = t.extent();
            let q = (p - self.pos).rotated(-self.angle);
            return q.x.abs() <= hl * k + pad && q.y.abs() <= ht * k + pad;
        }
        let (c, n) = self.circles();
        c[..n].iter().any(|(q, r)| (p - *q).len() <= r + pad)
    }
}

pub const MAX_SNOWBALL: f32 = 90.0;

impl World {
    pub fn body_index(&self, id: u32) -> Option<usize> {
        self.bodies.iter().position(|b| b.id == id)
    }

    pub fn body(&self, id: u32) -> Option<&Body> {
        self.bodies.iter().find(|b| b.id == id)
    }

    fn new_body(&mut self, kind: BodyKind, pos: Vec2, r: f32, scale: f32) -> Body {
        let id = self.alloc_id();
        Body {
            id,
            kind,
            pos,
            vel: Vec2::ZERO,
            r,
            angle: 0.0,
            spin: 0.0,
            support: Support::None,
            held: false,
            grounded: false,
            sleep: 0.0,
            age: 0.0,
            color: Color::WHITE,
            scale,
            roll: 0.0,
            seed: self.rng.next_u32() & BallLook::SEED_MASK,
            ignore: None,
            thrown: false,
            dens: PACKED,
            look: BallLook::default(),
        }
    }

    /// Has something at `p` (reaching `reach` to either side), flying with
    /// horizontal speed `vx`, left the side of the desktop? Then it comes
    /// back in on the opposite side: the world loops sideways.
    ///
    /// It has left once it is wholly past the outermost monitor on that
    /// side that is not entirely above it (it could still fall onto
    /// anything below), so nothing vanishes while it is on screen and
    /// irregular layouts of monitors work. It comes back in past the
    /// outermost monitor on the other side, its height mapped
    /// proportionally from the monitor it left into that one, so it
    /// re-enters on screen even if the two differ in size or position.
    /// The two edges are glued together: it comes back in exactly as far
    /// as it went out past being out of sight. Nothing below every
    /// monitor ever comes back (it falls away as before).
    pub fn wrap_crossing(&self, p: Vec2, vx: f32, reach: f32) -> Option<Crossing> {
        if vx.is_nan() || vx.abs() <= 1e-3 || !p.x.is_finite() || !p.y.is_finite() {
            return None;
        }
        let dir = vx.signum();
        let reach = if reach.is_finite() { reach.max(1.0) } else { 1.0 };
        let vdist = |m: &MonitorInfo| (m.rect.top() - p.y).max(p.y - m.rect.bottom()).max(0.0);
        // The outermost monitor by `out` (bigger = further out), the one
        // nearest in height among equals.
        let pick = |out: &dyn Fn(&MonitorInfo) -> f32, below_only: bool| {
            let mut best: Option<&MonitorInfo> = None;
            for m in self.monitors.iter() {
                if m.rect.w <= 0.0 || m.rect.h <= 0.0 || (below_only && m.rect.bottom() <= p.y) {
                    continue;
                }
                best = match best {
                    Some(b) if out(b) > out(m) + 0.5 || (out(b) >= out(m) - 0.5 && vdist(b) <= vdist(m)) => Some(b),
                    _ => Some(m),
                };
            }
            best
        };
        let e = *pick(&|m| if dir < 0.0 { -m.rect.left() } else { m.rect.right() }, true)?;
        let edge = if dir < 0.0 { e.rect.left() } else { e.rect.right() };
        let beyond = (p.x - edge) * dir;
        if beyond <= reach {
            return None;
        }
        let t = *pick(&|m| if dir < 0.0 { m.rect.right() } else { -m.rect.left() }, false)?;
        let k = (p.y - e.rect.top()) / e.rect.h;
        let y = t.rect.top() + k * t.rect.h;
        let far = if dir < 0.0 { t.rect.right() } else { t.rect.left() };
        let over = (beyond - reach).min(t.rect.w * 0.5);
        let to = v2(far - dir * (reach - over), y);
        Some(Crossing { exit: v2(edge, p.y), entry: v2(far, y), shift: to - p, dir, exit_scale: e.scale, entry_scale: t.scale })
    }

    /// Thrown bodies that have left the side of the desktop come back in
    /// on the other side, keeping their speed and spin, with a puff of
    /// powder where they leave and where they come back.
    fn wrap_thrown_bodies(&mut self, events: &mut Vec<Event>) {
        if self.quitting.is_some() || self.monitors.is_empty() {
            return;
        }
        let mut crossings: Vec<(usize, Crossing, f32)> = Vec::new();
        for (bi, b) in self.bodies.iter().enumerate() {
            if !b.thrown || b.held {
                continue;
            }
            let (c, n) = b.circles();
            let reach = c[..n].iter().map(|(q, r)| (q.x - b.pos.x).abs() + r).fold(b.r, f32::max) + 2.0 * b.scale;
            if let Some(x) = self.wrap_crossing(b.pos, b.vel.x, reach) {
                crossings.push((bi, x, reach));
            }
        }
        for (bi, x, reach) in crossings {
            let b = &mut self.bodies[bi];
            b.pos += x.shift;
            b.support = Support::None;
            b.grounded = false;
            b.sleep = 0.0;
            let speed = b.vel.len();
            // The puff covers the whole body (a snowman is tall).
            let (top, bottom) = (b.top(), b.bottom());
            let mid = v2(0.0, (top + bottom) * 0.5 - b.pos.y);
            let half = (bottom - top) * 0.5;
            let n = ((reach / (3.0 * b.scale)) as usize).clamp(5, 14);
            self.spawn_wrap_puff(x.exit + mid, -x.dir, half, n, x.exit_scale);
            self.spawn_wrap_puff(x.entry + mid, x.dir, half, n, x.entry_scale);
            events.push(Event::Whoosh { amount: (speed / 3000.0).clamp(0.15, 0.5) });
        }
    }

    pub fn spawn_snowball(&mut self, pos: Vec2, r: f32, vel: Vec2) -> u32 {
        let scale = self.scale_at(pos);
        let mut b = self.new_body(BodyKind::Snowball, pos, r, scale);
        b.vel = vel;
        let id = b.id;
        self.bodies.push(b);
        id
    }

    /// Spawn a finished snowman standing with its bottom at `ground`.
    pub fn spawn_snowman(&mut self, ground: Vec2, design: SnowmanDesign) -> u32 {
        let scale = self.scale_at(ground);
        let r0 = design.size.base_radius() * scale;
        let parts = vec![r0, r0 * 0.74, r0 * 0.54];
        let seed = self.rng.next_u32() & BallLook::SEED_MASK;
        let sm = Snowman::new(parts, design, seed);
        let mut b = self.new_body(BodyKind::Snowman(Box::new(sm)), v2(ground.x, ground.y - r0), r0, scale);
        b.vel = v2(0.0, 30.0);
        let id = b.id;
        self.bodies.push(b);
        self.events.push(Event::SnowmanBuilt { x: ground.x });
        id
    }

    pub fn spawn_decor(&mut self, kind: DecorKind, pos: Vec2, color: Color) -> u32 {
        let scale = self.scale_at(pos);
        let mut b = self.new_body(BodyKind::Decor(kind), pos, kind.radius() * scale, scale);
        b.color = color;
        b.spin = self.rng.range(-2.0, 2.0);
        let id = b.id;
        self.bodies.push(b);
        id
    }

    /// Ground under a body: (surface index, ground y for the body's bottom).
    fn body_ground(&self, x: f32, r: f32, prev_bottom: f32, new_bottom: f32, ignore: Option<u64>) -> Option<(usize, f32)> {
        let mut best: Option<(usize, f32)> = None;
        let tol = r * 0.5 + 3.0;
        for (i, s) in self.surfaces.iter().enumerate() {
            if !s.active() || Some(s.id) == ignore {
                continue;
            }
            if x < s.rect.x || x >= s.x1() || !s.exposed_at(x) {
                continue;
            }
            let lx = x - s.rect.x;
            let h = s.hf.height_at(lx);
            let sink = h.min(r * 0.22);
            let g = s.rect.y - h + sink - s.ice.height_at(lx);
            // Arriving from above, or already sitting inside the snow band
            // (e.g. placed into a deep pile): either way the snow supports it.
            let inside_band = prev_bottom <= s.rect.y + 2.0;
            if (prev_bottom <= g + tol || inside_band) && new_bottom >= g {
                match best {
                    Some((_, bg)) if bg <= g => {}
                    _ => best = Some((i, g)),
                }
            }
        }
        best
    }

    /// Roll snowball `bi` a distance `dist` over the snow of surface `si`
    /// at world x: it picks up a layer of what it rolls over and grows in
    /// spiral layers. Wet, sticky snow packs on and the ball grows fast;
    /// dry powder barely sticks and mostly crumbles off again; slush packs
    /// on heavy and grey. Mass is conserved: what does not stick sprays off
    /// or stays on the ground, and the ball's packed density keeps track of
    /// the rest. Returns the new radius.
    fn roll_collect(&mut self, bi: usize, si: usize, x: f32, dist: f32) -> f32 {
        let growth = self.cfg.interaction.growth_rate * crate::thermal::stickiness(self.temperature());
        let (r, dens0) = (self.bodies[bi].r, self.bodies[bi].dens);
        let s = &mut self.surfaces[si];
        let lx = x - s.rect.x;
        let half = (r * 0.55).max(CELL);
        let a = ((lx - half) / CELL).floor().max(0.0) as usize;
        let b = (((lx + half) / CELL).ceil().max(0.0) as usize).min(s.hf.len());
        let mid = ((lx / CELL).max(0.0) as usize).min(s.hf.len().saturating_sub(1));
        let st = s.snow_state(mid);
        let stick = 0.45 + 0.75 * st.cohesion - 0.25 * st.powder + 0.2 * st.slush;
        let k = (0.35 * growth * stick * dist / r.max(1.0)).min(0.9);
        let mut vol = 0.0;
        let mut mass = 0.0;
        for i in a..b {
            let take = s.hf.h[i] * k;
            s.hf.h[i] -= take;
            vol += take;
            mass += take * s.hf.d[i];
            // Packing: the trail is visibly pressed down.
            let packed = 1.0 - k * 0.35;
            s.hf.densify(i, s.hf.d[i] / packed);
        }
        // Water standing in slush that the ball could soak up.
        let wet_avail: f32 = if st.slush > 0.2 { (a..b).map(|i| s.water.h[i]).sum::<f32>() * (k * 0.5).min(0.5) * CELL } else { 0.0 };
        s.quiet = 0.0;
        let top = s.rect.y - s.hf.height_at(lx);
        let scale = s.scale;
        let (vol, mass) = (vol * CELL, mass * CELL);
        if mass <= 1e-6 {
            return r;
        }
        let d_in = (mass / vol).clamp(crate::heightfield::MIN_DENSITY, crate::heightfield::MAX_DENSITY);
        // How much of it sticks: nearly all of wet or settled snow, little
        // of dry powder.
        let keep = (0.5 + 1.8 * (d_in - 0.1) + 0.5 * st.cohesion + 0.3 * st.slush - 0.3 * st.powder).clamp(0.12, 1.0);
        // Pressed on under the ball's weight it packs denser (slush is heavy).
        let d_layer = (d_in * (1.45 + 0.25 * st.cohesion)).clamp(0.22 + 0.3 * st.slush, 0.42 + 0.3 * st.slush).max(d_in);
        let pi = std::f32::consts::PI;
        let max_r = MAX_SNOWBALL * scale;
        let area0 = pi * r * r;
        let area1 = (area0 + mass * keep / d_layer).min((pi * max_r * max_r).max(area0));
        let m_added = (area1 - area0) * d_layer;
        let spill = (mass - m_added).max(0.0);
        // Slush brings its water along, as much as the new layer's pores
        // hold: the ball gets heavier.
        let pores = (area1 - area0) * crate::thermal::porosity(d_layer) * 0.6;
        let room = (crate::heightfield::MAX_DENSITY * area1 - dens0 * area0 - m_added).max(0.0);
        let water = wet_avail.min(pores).min(room);
        if water > 0.0 {
            let s = &mut self.surfaces[si];
            let f = (water / wet_avail).min(1.0) * (k * 0.5).min(0.5);
            for i in a..b {
                s.water.h[i] -= s.water.h[i] * f;
            }
        }
        {
            let b = &mut self.bodies[bi];
            b.dens = (dens0 * area0 + m_added + water) / area1.max(1e-3);
            // The outer layers show what it last rolled through.
            let k_look = ((area1 - area0) / (area1 - area0 + 0.08 * area0).max(1e-3)).min(1.0) * 0.6;
            b.look.mix(BallLook { grey: st.slush, wet: st.cohesion.max(st.slush * 0.6), powder: st.powder, resting: true }, k_look);
        }
        if spill > 0.0 {
            let spill_area = spill / d_in;
            if spill_area > 1.5 * scale * scale && dist > 0.5 * scale {
                // Snow that would not stick crumbles off the ball.
                let n = if st.powder > 0.5 { 2 } else { 1 };
                for _ in 0..n {
                    let at = v2(x + self.rng.range(-0.4, 0.4) * r, top - r * 0.6);
                    let vel = v2(self.rng.range(-50.0, 50.0), -self.rng.range(30.0, 90.0)) * scale;
                    self.spawn_snow(at, vel, spill_area / n as f32, scale, d_in);
                }
                if st.powder > 0.5 && self.rng.chance(0.3) {
                    self.spawn_puffs(v2(x, top), 2, 40.0, scale);
                }
            } else {
                // A few crumbs: they stay where they fell.
                let s = &mut self.surfaces[si];
                let cap = s.max_depth * 1.5;
                let over = s.hf.deposit_dens(lx, spill_area, r * 0.6, cap, d_in);
                if over > 0.0 {
                    s.hf.deposit_dens(lx, over, r * 2.5 + 20.0 * scale, cap * 1.3, d_in);
                }
            }
        }
        (area1 / pi).sqrt()
    }

    pub(crate) fn update_bodies(&mut self, dt: f32) {
        if self.bodies.is_empty() {
            return;
        }
        let sens = self.cfg.physics.slide_sensitivity;
        let quitting = self.quitting.is_some();
        let idle_anim = self.cfg.snowmen.idle_animations;
        let wind = self.weather.wind;
        let snowfall = if self.snowing { self.weather.current.intensity * self.weather.current.accumulation * 0.006 } else { 0.0 };
        let melt = if self.cfg.physics.melting { self.weather.current.melt_rate * 0.01 } else { 0.0 };

        // 1. Ride along with moving windows; fast drags knock things off.
        for b in self.bodies.iter_mut() {
            b.age += dt;
            if let Some((_, t)) = b.ignore.as_mut() {
                *t -= dt;
            }
            if b.ignore.map(|(_, t)| t <= 0.0).unwrap_or(false) {
                b.ignore = None;
            }
            if let BodyKind::Snowman(s) = &mut b.kind {
                s.update(dt, idle_anim);
                if snowfall > 0.0 {
                    s.snow_cap = (s.snow_cap + snowfall * dt).min(1.0);
                } else if melt > 0.0 {
                    s.snow_cap = (s.snow_cap - melt * dt).max(0.0);
                }
            }
            if b.held {
                continue;
            }
            if let Support::Surface(sid) = b.support {
                if let Some(s) = self.surfaces.iter().find(|s| s.id == sid) {
                    if s.moved != Vec2::ZERO {
                        b.pos += s.moved;
                        b.sleep = 0.0;
                        let thr = if b.snowman().is_some() { 1500.0 } else { 1000.0 } * b.scale * (1.5 - sens);
                        if s.vel.x.abs() > thr && sens > 0.0 {
                            b.support = Support::None;
                            b.grounded = false;
                            b.vel = s.vel * 0.45 + v2(0.0, -120.0 * b.scale);
                            b.spin -= s.vel.x.signum() * 2.5;
                            b.ignore = Some((sid, 0.15));
                        }
                    }
                }
            }
        }

        // 2. Held body follows the cursor (snowballs roll along snow).
        if let Some(g) = self.grab {
            if let Some(bi) = self.body_index(g.body) {
                let target = self.cursor.pos + g.offset;
                let prev = self.bodies[bi].pos;
                let r = self.bodies[bi].r;
                let mut np = prev.lerp(target, 1.0 - (-28.0 * dt).exp());
                let mut contact = None;
                if self.bodies[bi].is_snowball() {
                    if let Some((si, gy)) = self.body_ground(np.x, r, np.y + r - r * 0.9, np.y + r + r * 1.5, None) {
                        if np.y + r > gy {
                            np.y = gy - r;
                            contact = Some(si);
                        }
                    }
                }
                let dx = np.x - prev.x;
                let mut nr = r;
                if let Some(si) = contact {
                    if dx.abs() > 0.2 {
                        nr = self.roll_collect(bi, si, np.x, dx.abs());
                        np.y -= nr - r;
                        self.roll_print(si, np.x, nr, dx.abs());
                    }
                } else if self.bodies[bi].snowman().is_some() && dx.abs() > 0.3 {
                    // Dragged through a pile, the base ploughs a groove.
                    self.drag_groove(np.x, np.y + r, r, dx);
                }
                let b = &mut self.bodies[bi];
                b.r = nr;
                b.vel = (np - prev) * (1.0 / dt.max(1e-4));
                b.pos = np;
                b.roll = if contact.is_some() { dx.abs() / dt.max(1e-4) } else { 0.0 };
                if b.is_snowball() {
                    b.angle += dx / nr.max(1.0);
                } else {
                    b.angle = approach(b.angle, (b.vel.x * 0.0006).clamp(-0.4, 0.4), 10.0, dt);
                }
                b.support = Support::None;
                b.grounded = contact.is_some();
                b.sleep = 0.0;
            } else {
                self.grab = None;
            }
        }

        // 3. Integrate free bodies and resolve ground contact.
        let mut splats: Vec<u32> = Vec::new();
        let mut breaks: Vec<u32> = Vec::new();
        let mut events: Vec<Event> = Vec::new();
        let mut puffs: Vec<(Vec2, usize, f32, f32)> = Vec::new();
        let mut rolls: Vec<(usize, usize, f32)> = Vec::new();
        let mut craters: Vec<(usize, f32, f32, f32, f32)> = Vec::new();
        let bounds = self.bounds;
        for bi in 0..self.bodies.len() {
            if self.bodies[bi].held {
                continue;
            }
            let (pos, vel, r, ignore) = {
                let b = &self.bodies[bi];
                (b.pos, b.vel, b.r, b.ignore.map(|(id, _)| id))
            };
            let mut vel = vel;
            vel.y += GRAVITY * dt;
            let toy = self.bodies[bi].toy();
            let sc = self.bodies[bi].scale;
            // Aerodynamic drag towards the wind: light objects blow around.
            let (light, reach) = match &self.bodies[bi].kind {
                BodyKind::Decor(DecorKind::Toy(t)) => (t.light(), t.extent().0 * sc),
                BodyKind::Decor(DecorKind::Treat) => (0.0, r),
                BodyKind::Decor(_) => (1.4, r),
                BodyKind::Snowball => (0.6, r),
                BodyKind::Snowman(_) => (0.0, r),
            };
            if light > 0.0 {
                let k = (light * 6.0 / reach.max(2.0) * dt).min(0.2);
                // Toys lying about stay put (a ball would roll off forever).
                let on_ground = if toy.is_some() { 0.0 } else { 0.25 };
                vel.x += (wind - vel.x) * k * if self.bodies[bi].grounded { on_ground } else { 1.0 };
            }
            // A frisbee in flight rides on its lift and glides down.
            if toy == Some(Toy::Frisbee) && !self.bodies[bi].grounded {
                let sp = vel.x.abs();
                let lift = ((sp - 150.0 * sc) / (650.0 * sc)).clamp(0.0, 0.85);
                vel.y -= GRAVITY * dt * lift;
                if vel.y > 0.0 && lift > 0.0 {
                    vel.y = vel.y.min(sp * 0.26 + 40.0 * sc);
                }
                vel.x *= 1.0 - 0.3 * dt;
            }
            if vel.y > 1800.0 {
                vel.y = 1800.0;
            }
            let mut np = pos + vel * dt;
            let ground = if quitting { None } else { self.body_ground(np.x, r, pos.y + r, np.y + r, ignore) };
            let b = &mut self.bodies[bi];
            b.roll = 0.0;
            match ground {
                Some((si, gy)) => {
                    let impact = vel.y;
                    np.y = gy - r;
                    let sid = self.surfaces[si].id;
                    let slope = self.surfaces[si].hf.slope_at(np.x - self.surfaces[si].rect.x);
                    b.support = Support::Surface(sid);
                    let was_grounded = b.grounded;
                    b.grounded = true;
                    b.thrown = false;
                    if impact > 0.0 {
                        vel.y = -impact * 0.1;
                        if vel.y.abs() < 40.0 {
                            vel.y = 0.0;
                        }
                    }
                    match &b.kind {
                        BodyKind::Snowball => {
                            if impact > 1000.0 * b.scale && r < 40.0 * b.scale {
                                splats.push(b.id);
                            } else if impact > 260.0 * b.scale && !was_grounded {
                                events.push(Event::Thud { amount: (impact / 1400.0 * r / (20.0 * b.scale)).clamp(0.1, 1.0), x: np.x });
                                puffs.push((v2(np.x, gy), 4, 80.0, b.scale));
                                craters.push((si, np.x, r, impact, b.scale));
                            }
                            // Roll downhill and with friction (ice is slippery).
                            let lx = np.x - self.surfaces[si].rect.x;
                            let icy = self.surfaces[si].ice.height_at(lx) > 0.5 && self.surfaces[si].hf.height_at(lx) < 0.5;
                            vel.x += slope * GRAVITY * 0.35 * dt;
                            vel.x = approach(vel.x, 0.0, if icy { 0.08 } else { 1.1 }, dt);
                            if vel.x.abs() > 3.0 {
                                rolls.push((bi, si, vel.x.abs() * dt));
                            }
                            b.angle += vel.x * dt / r.max(1.0);
                            b.roll = vel.x.abs();
                        }
                        BodyKind::Snowman(_) => {
                            if !was_grounded && (impact > 720.0 * b.scale || b.angle.abs() > 1.05) {
                                breaks.push(b.id);
                            } else if !was_grounded && impact > 200.0 * b.scale {
                                events.push(Event::Thud { amount: (impact / 900.0).clamp(0.2, 1.0), x: np.x });
                                puffs.push((v2(np.x, gy), 6, 90.0, b.scale));
                            }
                            vel.x = approach(vel.x, 0.0, 7.0, dt);
                            // Wobble upright.
                            b.spin += (-b.angle * 45.0 - b.spin * 7.0) * dt;
                        }
                        BodyKind::Decor(DecorKind::Toy(t)) => {
                            let (t, sc) = (*t, b.scale);
                            let pi = std::f32::consts::PI;
                            match t {
                                Toy::Ball => {
                                    // Bouncy, and it rolls (downhill too).
                                    if impact > 90.0 * sc {
                                        vel.y = -impact * 0.58;
                                        if impact > 300.0 * sc {
                                            events.push(Event::Thud { amount: (impact / 2400.0).clamp(0.05, 0.3), x: np.x });
                                        }
                                    }
                                    vel.x += slope * GRAVITY * 0.3 * dt;
                                    vel.x = approach(vel.x, 0.0, 0.8, dt);
                                    b.spin = vel.x / r.max(1.0);
                                }
                                Toy::Squeaky => {
                                    if impact > 120.0 * sc {
                                        vel.y = -impact * 0.35;
                                    }
                                    if impact > 320.0 * sc && !was_grounded {
                                        events.push(Event::Squeak { x: np.x });
                                    }
                                    vel.x = approach(vel.x, 0.0, 4.0, dt);
                                    b.spin = approach(b.spin, 0.0, 8.0, dt);
                                    let up = (b.angle / std::f32::consts::TAU).round() * std::f32::consts::TAU;
                                    b.angle = approach(b.angle, up, 5.0, dt);
                                }
                                Toy::Bone | Toy::Stick | Toy::Frisbee => {
                                    // Lands with a clatter, flips over and settles flat.
                                    let frisbee = t == Toy::Frisbee;
                                    if impact > 140.0 * sc && !was_grounded {
                                        vel.y = -impact * if frisbee { 0.1 } else { 0.2 };
                                        b.spin = -b.spin * 0.45 + vel.x / (r * 4.0).max(1.0);
                                        if impact > 300.0 * sc {
                                            events.push(Event::Thud { amount: (impact / 3000.0).clamp(0.05, 0.25), x: np.x });
                                        }
                                    } else {
                                        let flat = (b.angle / pi).round() * pi;
                                        b.angle = approach(b.angle, flat, 7.0, dt);
                                        b.spin = approach(b.spin, 0.0, 9.0, dt);
                                    }
                                    vel.x = approach(vel.x, 0.0, if frisbee { 2.2 } else { 3.5 }, dt);
                                }
                            }
                        }
                        BodyKind::Decor(_) => {
                            vel.x = approach(vel.x, 0.0, 5.0, dt);
                            b.spin = approach(b.spin, 0.0, 8.0, dt);
                            b.angle = approach(b.angle, 0.0, 4.0, dt);
                        }
                    }
                }
                None => {
                    if b.support != Support::None && matches!(b.support, Support::Surface(_)) {
                        b.support = Support::None;
                    }
                    if !matches!(b.support, Support::Body(_)) {
                        b.grounded = false;
                    }
                    vel.x = approach(vel.x, 0.0, 0.15, dt);
                    if toy == Some(Toy::Frisbee) {
                        // Flat in flight, nose a little up or down with the glide.
                        let tilt = (vel.y / (vel.x.abs() + 80.0 * b.scale)).atan() * 0.5 * if vel.x < 0.0 { -1.0 } else { 1.0 };
                        let flat = (b.angle / std::f32::consts::PI).round() * std::f32::consts::PI;
                        b.angle = approach(b.angle, flat + tilt, 6.0, dt);
                        b.spin = 0.0;
                    }
                }
            }
            b.angle += b.spin * dt;
            if !b.grounded {
                b.spin = approach(b.spin, 0.0, 0.3, dt);
            }
            // Side walls of the virtual desktop. Thrown things fly through
            // them and come back in on the other side (see
            // `wrap_thrown_bodies`).
            let walls = !b.thrown || quitting;
            if walls && np.x - r < bounds.left() {
                np.x = bounds.left() + r;
                vel.x = vel.x.abs() * 0.35;
            } else if walls && np.x + r > bounds.right() {
                np.x = bounds.right() - r;
                vel.x = -vel.x.abs() * 0.35;
            }
            b.vel = vel;
            b.pos = np;
            if vel.len_sq() < 16.0 && b.grounded {
                b.sleep += dt;
            } else {
                b.sleep = 0.0;
            }
        }
        for (bi, si, dist) in rolls {
            let (x, r) = (self.bodies[bi].pos.x, self.bodies[bi].r);
            let nr = self.roll_collect(bi, si, x, dist);
            let b = &mut self.bodies[bi];
            b.pos.y -= nr - r;
            b.r = nr;
            self.roll_print(si, x, nr, dist);
        }

        for (si, x, r, impact, scale) in craters {
            self.crater(si, x, r, impact, scale);
        }

        // The desktop loops sideways for thrown things.
        self.wrap_thrown_bodies(&mut events);

        // The pointer is a physical object: it shoves, rolls and topples.
        self.cursor_push_bodies(dt, &mut events);

        // 4. Body-body contacts.
        self.resolve_contacts(&mut events, &mut splats);

        // 5. Snap snowballs into snowmen, equip accessories.
        self.assemble(&mut events);

        self.events.extend(events);
        for (p, n, s, sc) in puffs {
            self.spawn_puffs(p, n, s, sc);
        }
        for id in splats {
            self.splat_body(id, false);
        }
        for id in breaks {
            self.break_snowman(id);
        }
        let bottom = bounds.bottom();
        self.bodies.retain(|b| b.pos.y - b.r * 4.0 < bottom + 200.0);
        // The renderer gets a snowball's look with its drawing seed.
        for b in self.bodies.iter_mut() {
            if b.is_snowball() {
                b.look.resting = b.grounded && !b.held && b.support != Support::None;
                b.seed = b.look.pack(b.seed);
            }
        }
    }

    /// A rolling ball presses a smooth band into the snow behind it.
    fn roll_print(&mut self, si: usize, x: f32, r: f32, dist: f32) {
        let half = (r * 0.42).max(CELL * 0.5);
        // Strength by how much new ground the ball covered this frame, so
        // the band is evenly marked at any speed.
        let k = (dist / (2.0 * half)).min(1.0) * 0.8;
        if k > 0.01 {
            self.stamp_print(si, x, half, k, crate::surfaces::PRINT_ROLL);
        }
    }

    /// The base of a snowman dragged through snow ploughs a groove: the
    /// snow in its way is shoved ahead into a little bow wave (some flies
    /// off) and the bottom of the groove is pressed smooth.
    fn drag_groove(&mut self, x: f32, bottom: f32, r: f32, dx: f32) {
        let Some(si) = self.surfaces.iter().position(|s| {
            let lx = x - s.rect.x;
            s.active() && s.exposed_at(x) && bottom > s.rect.y - s.hf.height_at(lx) + 0.5 && bottom < s.rect.y + 2.0
        }) else {
            return;
        };
        let dir = dx.signum();
        let (removed, top, scale) = {
            let s = &mut self.surfaces[si];
            let lx = x - s.rect.x;
            let half = (r * 0.45).max(CELL);
            let d = s.hf.d[s.hf.cell_of(lx).unwrap_or(0)];
            let level = (s.rect.y - bottom).max(0.0);
            let removed = s.hf.carve_to(lx - half, lx + half, level);
            let cap = s.max_depth * 1.4;
            let over = s.hf.deposit_dens(lx + dir * (half + r * 0.35), removed * 0.75, r * 0.4, cap, d);
            s.quiet = 0.0;
            (removed * 0.25 + over, s.rect.y - s.hf.height_at(lx + dir * half), s.scale)
        };
        if removed > 0.5 * scale * scale {
            let n = ((removed / (6.0 * scale * scale)) as usize).clamp(1, 4);
            for _ in 0..n {
                let vel = v2(dir * self.rng.range(40.0, 140.0), -self.rng.range(60.0, 160.0)) * scale;
                self.spawn_spray(v2(x + dir * r * 0.6, top), vel, removed / n as f32, scale, 0, false);
            }
            if self.rng.chance(0.2) {
                self.events.push(Event::Crunch { amount: (removed / (60.0 * scale * scale)).clamp(0.1, 0.5), x });
            }
        } else if removed > 0.0 {
            let s = &mut self.surfaces[si];
            s.hf.deposit(x - s.rect.x + dir * r * 0.8, removed, r * 0.4, s.max_depth * 1.5);
        }
        let k = (dx.abs() / (r * 0.9)).min(1.0) * 0.7;
        self.stamp_print(si, x, (r * 0.45).max(CELL * 0.5), k, crate::surfaces::PRINT_ROLL);
    }

    /// A heavy landing punches a crater and splashes snow over the rim.
    fn crater(&mut self, si: usize, x: f32, r: f32, impact: f32, scale: f32) {
        let (removed, top) = {
            let s = &mut self.surfaces[si];
            let lx = x - s.rect.x;
            let h = s.hf.height_at(lx);
            let depth = (r * 0.45 * (impact / (900.0 * scale)).min(1.5)).min(h * 0.8);
            if depth < 0.5 {
                return;
            }
            let removed = s.hf.carve_to(lx - r * 0.75, lx + r * 0.75, h - depth);
            // Part of it forms a rim.
            for side in [-1.0f32, 1.0] {
                s.hf.deposit(lx + side * r * 1.05, removed * 0.25, r * 0.35, s.max_depth * 1.4);
            }
            s.quiet = 0.0;
            (removed * 0.5, s.rect.y - h)
        };
        let n = ((removed / (8.0 * scale * scale)) as usize).clamp(2, 14);
        for _ in 0..n {
            let a = self.rng.range(-2.8, -0.35);
            let sp = self.rng.range(90.0, 240.0) * scale * (impact / (700.0 * scale)).clamp(0.5, 1.6);
            self.spawn_spray(v2(x, top), v2(a.cos() * sp, a.sin() * sp), removed / n as f32, scale, 0, false);
        }
    }

    fn cursor_push_bodies(&mut self, _dt: f32, events: &mut Vec<Event>) {
        let c = self.cursor;
        if !c.valid || self.grab.is_some() || !self.cfg.interaction.cursor_pushes_objects || self.quitting.is_some() {
            return;
        }
        let cs = self.scale_at(c.pos);
        let cr = 7.0 * cs;
        let cv = c.vel.clamp_len(4000.0 * cs);
        for b in self.bodies.iter_mut() {
            if b.held {
                continue;
            }
            let (circles, n) = b.circles();
            for k in 0..n {
                let (p, r) = circles[k];
                let d = p - c.pos;
                let dist = d.len();
                if dist >= r + cr || dist < 1e-3 {
                    continue;
                }
                let nrm = d * (1.0 / dist);
                let pen = r + cr - dist;
                let rel = (cv - b.vel).dot(nrm);
                let (push, give) = match &b.kind {
                    BodyKind::Snowball => (1.0, 1.0),
                    BodyKind::Decor(_) => (1.0, 1.1),
                    BodyKind::Snowman(_) => (0.25, 0.3),
                };
                b.pos += nrm * (pen * push);
                if rel > 0.0 {
                    b.vel += nrm * (rel * give);
                    b.sleep = 0.0;
                    if nrm.y < -0.5 {
                        b.grounded = false;
                        b.support = Support::None;
                    }
                    // A hard flick sends it flying like a throw (it stops
                    // counting as thrown as soon as it touches the ground).
                    if rel > 600.0 * cs {
                        b.thrown = true;
                    }
                    if let BodyKind::Snowman(_) = &b.kind {
                        // Hard enough and it tips over.
                        if rel > 900.0 * cs {
                            b.spin += cv.x.signum() * (rel / (500.0 * cs)).min(5.0);
                            b.support = Support::None;
                            b.grounded = false;
                            b.vel.y -= 120.0 * cs;
                        } else {
                            b.spin += cv.x.signum() * rel / (3000.0 * cs);
                        }
                    }
                    if rel > 500.0 * cs {
                        events.push(Event::Thud { amount: (rel / (2500.0 * cs)).clamp(0.05, 0.6), x: p.x });
                    }
                }
                break;
            }
        }
    }

    fn resolve_contacts(&mut self, events: &mut Vec<Event>, splats: &mut Vec<u32>) {
        let n = self.bodies.len();
        let mut hat_knocks: Vec<(usize, Vec2)> = Vec::new();
        for _iter in 0..2 {
            for i in 0..n {
                for j in (i + 1)..n {
                    let (ci, ni) = self.bodies[i].circles();
                    let (cj, nj) = self.bodies[j].circles();
                    // Cheap reject.
                    let di = self.bodies[i].pos - self.bodies[j].pos;
                    let reach = self.bodies[i].r * 3.5 + self.bodies[j].r * 3.5;
                    if di.len_sq() > reach * reach {
                        continue;
                    }
                    for a in 0..ni {
                        for bb in 0..nj {
                            let (pa, ra) = ci[a];
                            let (pb, rb) = cj[bb];
                            let d = pb - pa;
                            let dist = d.len();
                            let min = ra + rb;
                            if dist >= min || dist < 1e-4 {
                                continue;
                            }
                            let nrm = d * (1.0 / dist);
                            let pen = min - dist;
                            let (bi_, bj_) = (&self.bodies[i], &self.bodies[j]);
                            let inv_i = if bi_.held { 0.0 } else { 1.0 / bi_.mass().max(1.0) };
                            let inv_j = if bj_.held { 0.0 } else { 1.0 / bj_.mass().max(1.0) };
                            let sum = inv_i + inv_j;
                            if sum <= 0.0 {
                                continue;
                            }
                            let rel = (bj_.vel - bi_.vel).dot(nrm);
                            // Thrown snowball hitting a snowman's head knocks its hat off.
                            let speed = (bj_.vel - bi_.vel).len();
                            let thrown_hit = speed > 650.0 * bi_.scale;
                            if thrown_hit {
                                if bi_.is_snowball() && bj_.snowman().is_some() && bb == nj - 1 {
                                    hat_knocks.push((j, bi_.vel));
                                    splats.push(bi_.id);
                                } else if bj_.is_snowball() && bi_.snowman().is_some() && a == ni - 1 {
                                    hat_knocks.push((i, bj_.vel));
                                    splats.push(bj_.id);
                                }
                            }
                            let corr = nrm * (pen * 0.8 / sum);
                            self.bodies[i].pos -= corr * inv_i;
                            self.bodies[j].pos += corr * inv_j;
                            if rel < 0.0 {
                                let e = 0.12;
                                let imp = -(1.0 + e) * rel / sum;
                                self.bodies[i].vel -= nrm * (imp * inv_i);
                                self.bodies[j].vel += nrm * (imp * inv_j);
                                if -rel > 300.0 {
                                    events.push(Event::Thud { amount: (-rel / 1200.0).clamp(0.1, 0.8), x: pa.x });
                                }
                            }
                            // Stacking: whoever is above rests on the other.
                            if nrm.y < -0.6 && !self.bodies[j].held {
                                let id = self.bodies[i].id;
                                let vx = self.bodies[i].vel.x;
                                let bj = &mut self.bodies[j];
                                bj.support = Support::Body(id);
                                bj.grounded = true;
                                bj.vel.x = approach(bj.vel.x, vx, 6.0, 1.0 / 60.0);
                                if bj.vel.y > 0.0 {
                                    bj.vel.y *= 0.3;
                                }
                            } else if nrm.y > 0.6 && !self.bodies[i].held {
                                let id = self.bodies[j].id;
                                let vx = self.bodies[j].vel.x;
                                let bi = &mut self.bodies[i];
                                bi.support = Support::Body(id);
                                bi.grounded = true;
                                bi.vel.x = approach(bi.vel.x, vx, 6.0, 1.0 / 60.0);
                                if bi.vel.y > 0.0 {
                                    bi.vel.y *= 0.3;
                                }
                            }
                        }
                    }
                }
            }
        }
        for (si, v) in hat_knocks {
            let (hat, color, pos, scale) = {
                let b = &self.bodies[si];
                let Some(s) = b.snowman() else { continue };
                if s.design.hat == Hat::None {
                    continue;
                }
                let (c, nc) = b.circles();
                let head = c[nc - 1];
                (s.design.hat, s.design.hat_color, head.0 - v2(0.0, head.1 * 1.3), b.scale)
            };
            if let Some(s) = self.bodies[si].snowman_mut() {
                s.design.hat = Hat::None;
            }
            let id = self.spawn_decor(DecorKind::Hat(hat), pos, color);
            if let Some(b) = self.bodies.iter_mut().find(|b| b.id == id) {
                b.vel = v * 0.4 + v2(0.0, -380.0 * scale);
                b.spin = v.x.signum() * 7.0;
                b.thrown = true;
            }
            events.push(Event::Accessory { x: pos.x });
        }
    }

    fn assemble(&mut self, events: &mut Vec<Event>) {
        let max = self.cfg.snowmen.max_snowmen as usize;
        let mut snowmen = self.bodies.iter().filter(|b| b.snowman().is_some()).count();
        let mut remove: Vec<u32> = Vec::new();
        // Crumbs pressed out of a joint: where, area, density, scale.
        let mut crumbs: Vec<(Vec2, f32, f32, f32)> = Vec::new();
        let n = self.bodies.len();
        for j in 0..n {
            let (top_id, top_r, top_pos, sup, ok) = {
                let b = &self.bodies[j];
                let ok = !b.held && b.vel.len() < 140.0 * b.scale && !remove.contains(&b.id);
                (b.id, b.r, b.pos, b.support, ok)
            };
            if !ok {
                continue;
            }
            let Support::Body(base_id) = sup else { continue };
            let Some(i) = self.body_index(base_id) else { continue };
            if self.bodies[i].held || remove.contains(&base_id) {
                continue;
            }
            match (&self.bodies[j].kind, &self.bodies[i].kind) {
                (BodyKind::Snowball, BodyKind::Snowball) => {
                    let base_r = self.bodies[i].r;
                    let dx = top_pos.x - self.bodies[i].pos.x;
                    if top_r >= base_r * 0.98 {
                        self.roll_off(j, dx);
                        continue;
                    }
                    if top_r > base_r * 0.3 && dx.abs() < base_r * 0.5 {
                        if snowmen >= max {
                            continue;
                        }
                        let design = if self.cfg.snowmen.auto_decorate {
                            self.cfg.snowmen.design.clone()
                        } else {
                            SnowmanDesign {
                                hat: Hat::None,
                                scarf: false,
                                nose: Nose::None,
                                glasses: Glasses::None,
                                buttons: 0,
                                arms: crate::snowman::Arms::None,
                                cheeks: false,
                                ..SnowmanDesign::default()
                            }
                        };
                        // Set down on the base, the top ball settles into it
                        // with a crunch and a few crumbs squeeze out of the joint.
                        let (top_r, crumb, top_dens, top_look, sc) = Self::press_joint(&self.bodies[j]);
                        let (base_dens, mut look, base_pos) = (self.bodies[i].dens, self.bodies[i].look, self.bodies[i].pos);
                        let (mb, mt) = (base_r * base_r * base_dens, top_r * top_r * top_dens);
                        look.mix(top_look, mt / (mb + mt).max(1e-3));
                        look.resting = false;
                        let seed = look.pack(self.rng.next_u32());
                        let sm = Snowman::new(vec![base_r, top_r], design, seed);
                        let base = &mut self.bodies[i];
                        base.kind = BodyKind::Snowman(Box::new(sm));
                        base.angle = 0.0;
                        base.spin = 0.0;
                        base.vel = Vec2::ZERO;
                        base.dens = (mb + mt) / (base_r * base_r + top_r * top_r);
                        base.look = look;
                        remove.push(top_id);
                        snowmen += 1;
                        crumbs.push((base_pos - v2(0.0, base_r * 0.86), crumb, top_dens, sc));
                        events.push(Event::SnowmanBuilt { x: top_pos.x });
                        events.push(Event::Crunch { amount: (top_r / (30.0 * sc)).clamp(0.15, 0.7), x: top_pos.x });
                    }
                }
                (BodyKind::Snowball, BodyKind::Snowman(sm)) => {
                    if sm.parts.len() >= 3 {
                        continue;
                    }
                    let head_r = sm.head_radius();
                    let (c, nc) = self.bodies[i].circles();
                    let head = c[nc - 1].0;
                    let on_head = (top_pos.x - head.x).abs() < head_r * 0.6 && top_pos.y < head.y;
                    if on_head && top_r >= head_r * 0.98 {
                        self.roll_off(j, top_pos.x - head.x);
                        continue;
                    }
                    if on_head && top_r >= head_r * 0.3 {
                        let (top_r, crumb, top_dens, top_look, sc) = Self::press_joint(&self.bodies[j]);
                        let base = &mut self.bodies[i];
                        let parts: f32 = base.snowman().map(|s| s.parts.iter().map(|r| r * r).sum()).unwrap_or(0.0);
                        let (mb, mt) = (parts * base.dens, top_r * top_r * top_dens);
                        base.look.mix(top_look, mt / (mb + mt).max(1e-3));
                        base.look.resting = false;
                        base.dens = (mb + mt) / (parts + top_r * top_r).max(1e-3);
                        let look = base.look;
                        if let BodyKind::Snowman(sm) = &mut base.kind {
                            sm.parts.push(top_r);
                            sm.since_built = 0.0;
                            sm.seed = look.pack(sm.seed);
                        }
                        remove.push(top_id);
                        crumbs.push((head - v2(0.0, head_r * 0.86), crumb, top_dens, sc));
                        events.push(Event::SnowmanBuilt { x: top_pos.x });
                        events.push(Event::Crunch { amount: (top_r / (30.0 * sc)).clamp(0.15, 0.6), x: top_pos.x });
                    }
                }
                _ => {}
            }
        }
        // Accessories touching a snowman's head get equipped.
        for j in 0..n {
            let Some(kind) = self.bodies[j].decor() else { continue };
            if !kind.is_accessory() || self.bodies[j].held || remove.contains(&self.bodies[j].id) {
                continue;
            }
            let p = self.bodies[j].pos;
            let rj = self.bodies[j].r;
            let color = self.bodies[j].color;
            let target = self.bodies.iter().position(|b| {
                if let Some(_s) = b.snowman() {
                    let (c, nc) = b.circles();
                    let (hp, hr) = c[nc - 1];
                    (p - hp).len() < hr + rj * 1.2
                } else {
                    false
                }
            });
            if let Some(ti) = target {
                let x = self.bodies[ti].pos.x;
                if let Some(s) = self.bodies[ti].snowman_mut() {
                    match kind {
                        DecorKind::Hat(h) => {
                            s.design.hat = h;
                            s.design.hat_color = color;
                        }
                        DecorKind::Carrot => s.design.nose = Nose::Carrot,
                        DecorKind::Scarf => {
                            s.design.scarf = true;
                            s.design.scarf_color = color;
                        }
                        DecorKind::Glasses(g) => s.design.glasses = g,
                        _ => {}
                    }
                    s.since_built = 0.6;
                }
                remove.push(self.bodies[j].id);
                events.push(Event::Accessory { x });
            }
        }
        for (at, area, dens, sc) in crumbs {
            let n = 4;
            for k in 0..n {
                let side = if k % 2 == 0 { -1.0 } else { 1.0 };
                let vel = v2(side * self.rng.range(30.0, 90.0), -self.rng.range(10.0, 60.0)) * sc;
                let from = at + v2(side * self.rng.range(4.0, 10.0) * sc, 0.0);
                self.spawn_snow(from, vel, area / n as f32, sc, dens);
            }
            self.spawn_puffs(at, 3, 40.0, sc);
        }
        if !remove.is_empty() {
            self.bodies.retain(|b| !remove.contains(&b.id));
            if let Some(g) = self.grab {
                if remove.contains(&g.body) {
                    self.grab = None;
                }
            }
        }
    }

    /// A ball set down on another settles into it: a few crumbs (about 3 %
    /// of its snow) squeeze out of the joint. Returns its new radius, the
    /// crumbs' area, its density, look and scale.
    fn press_joint(b: &Body) -> (f32, f32, f32, BallLook, f32) {
        let r = b.r * 0.985;
        let crumb = std::f32::consts::PI * (b.r * b.r - r * r);
        (r, crumb, b.dens, b.look, b.scale)
    }

    /// A ball too big for the one it was put on does not balance: it rolls
    /// off to the side it leans to.
    fn roll_off(&mut self, j: usize, dx: f32) {
        let b = &mut self.bodies[j];
        let dir = if dx.abs() > 0.5 {
            dx.signum()
        } else if b.seed & 1 == 0 {
            1.0
        } else {
            -1.0
        };
        b.vel.x += dir * 9.0 * b.scale;
        b.spin += dir * 0.3;
        b.sleep = 0.0;
        let at = b.pos;
        const HINT: &str = "The top ball has to be smaller than the one below it.";
        if !self.hints.iter().any(|h| h.text == HINT) {
            self.hint(HINT, Some(at), 3.0);
        }
    }

    /// Smash a snowball into snow (deposits where it lands).
    pub fn splat_body(&mut self, id: u32, off_screen: bool) {
        let Some(i) = self.body_index(id) else { return };
        let b = self.bodies.remove(i);
        if self.grab.map(|g| g.body == id).unwrap_or(false) {
            self.grab = None;
        }
        let area = std::f32::consts::PI * b.r * b.r;
        // A snowball's snow goes back with its own density (mass is kept).
        let dens = if b.is_snowball() { b.dens } else { 0.0 };
        let n = ((area / (40.0 * b.scale * b.scale)) as usize).clamp(3, 18);
        for _ in 0..n {
            let a = self.rng.range(-std::f32::consts::PI, 0.0);
            let s = self.rng.range(60.0, 260.0) * b.scale;
            let vel = v2(a.cos() * s, a.sin() * s) + b.vel * 0.15;
            if off_screen {
                self.spawn_spray(b.pos, vel + v2(0.0, 200.0), area / n as f32, b.scale, 0, false);
                if let Some(d) = self.debris.last_mut() {
                    d.no_land = true;
                }
            } else {
                self.spawn_snow(b.pos, vel, area / n as f32, b.scale, dens);
            }
        }
        self.spawn_puffs(b.pos, 8, 140.0, b.scale);
        self.events.push(Event::Splat { amount: (b.r / (30.0 * b.scale)).clamp(0.2, 1.0), x: b.pos.x });
    }

    /// Break a snowman into its balls and loose accessories.
    pub fn break_snowman(&mut self, id: u32) {
        let Some(i) = self.body_index(id) else { return };
        let b = self.bodies.remove(i);
        if self.grab.map(|g| g.body == id).unwrap_or(false) {
            self.grab = None;
        }
        let BodyKind::Snowman(sm) = &b.kind else {
            self.bodies.insert(i, b);
            return;
        };
        let (c, nc) = b.circles();
        let look = BallLook { resting: false, ..BallLook::unpack(sm.seed) };
        for (p, r) in c.iter().take(nc) {
            let vel = v2(self.rng.range(-160.0, 160.0), -self.rng.range(80.0, 260.0)) * b.scale + b.vel * 0.3;
            let id = self.spawn_snowball(*p, *r * 0.92, vel);
            let spin = self.rng.range(-4.0, 4.0);
            if let Some(nb) = self.bodies.iter_mut().find(|x| x.id == id) {
                nb.ignore = None;
                nb.spin = spin;
                nb.dens = b.dens;
                nb.look = look;
            }
            // The rest of its snow breaks off in chunks.
            let lost = std::f32::consts::PI * r * r * (1.0 - 0.92 * 0.92);
            for _ in 0..3 {
                let a = self.rng.range(-std::f32::consts::PI, 0.0);
                let sp = self.rng.range(60.0, 180.0) * b.scale;
                self.spawn_snow(*p, v2(a.cos() * sp, a.sin() * sp) + b.vel * 0.2, lost / 3.0, b.scale, b.dens);
            }
        }
        let head = c[nc - 1];
        let d = &sm.design;
        let mut drops: Vec<(DecorKind, Color)> = Vec::new();
        if d.hat != Hat::None {
            drops.push((DecorKind::Hat(d.hat), d.hat_color));
        }
        if d.nose == Nose::Carrot {
            drops.push((DecorKind::Carrot, Color::hex(0xf07b1d)));
        }
        if d.scarf {
            drops.push((DecorKind::Scarf, d.scarf_color));
        }
        if d.glasses != Glasses::None {
            drops.push((DecorKind::Glasses(d.glasses), Color::hex(0x1b1e2b)));
        }
        for (kind, color) in drops {
            let id = self.spawn_decor(kind, head.0 + v2(0.0, -head.1), color);
            if let Some(nb) = self.bodies.iter_mut().find(|x| x.id == id) {
                nb.vel = v2(self.rng.range(-200.0, 200.0), -self.rng.range(200.0, 420.0)) * b.scale;
            }
        }
        self.spawn_puffs(b.pos, 14, 180.0, b.scale);
        self.events.push(Event::Splat { amount: 1.0, x: b.pos.x });
    }

    /// Landing snow for a body that has no specific surface (used by tests).
    pub fn ground_y_at(&self, x: f32, from_y: f32) -> Option<f32> {
        find_landing(&self.surfaces, x, from_y, self.bounds.bottom() + 1.0, None).map(|(_, t)| t)
    }
}
