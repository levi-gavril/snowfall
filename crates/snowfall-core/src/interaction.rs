//! Cursor interaction: passive sweeping, interactive grabbing, scooping
//! snowballs out of piles, throwing, context menus and the snowman builder.

use crate::bodies::{BodyKind, DecorKind, Support, Toy};
use crate::math::{v2, Color, Vec2};
use crate::snowman::{Arms, Expression, Eyes, Glasses, Hat, Nose, SnowmanAction, PALETTE, SNOW_TINTS};
use crate::world::{Event, Grab, World, CELL};

/// What is under the cursor in interactive mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    None,
    Body(u32),
    Pile { surface: u64, x: f32 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub label: String,
    /// 0 for separators and sub-menu headers.
    pub id: u32,
    pub checked: bool,
    pub enabled: bool,
    pub separator: bool,
    pub children: Vec<MenuItem>,
}

impl MenuItem {
    pub fn action(label: impl Into<String>, id: u32, checked: bool) -> Self {
        Self { label: label.into(), id, checked, enabled: true, separator: false, children: vec![] }
    }
    pub fn sub(label: impl Into<String>, children: Vec<MenuItem>) -> Self {
        Self { label: label.into(), id: 0, checked: false, enabled: true, separator: false, children }
    }
    pub fn separator() -> Self {
        Self { label: String::new(), id: 0, checked: false, enabled: false, separator: true, children: vec![] }
    }
    pub fn header(label: impl Into<String>) -> Self {
        Self { label: label.into(), id: 0, checked: false, enabled: false, separator: false, children: vec![] }
    }
}

/// Whose context menu it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuKind {
    #[default]
    Snowman,
    /// The dog's menu (its ids are [`crate::dog_menu`] ids).
    Dog,
}

/// What a right-click at a point opens a menu for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextTarget {
    Snowman(u32),
    Dog,
}

/// A context menu built by the core and displayed natively by the platform.
#[derive(Clone, Debug, Default)]
pub struct ContextMenu {
    pub target: u32,
    pub items: Vec<MenuItem>,
    pub kind: MenuKind,
    actions: Vec<SnowmanAction>,
}

impl ContextMenu {
    /// A menu whose ids are commands of their own (the dog's menu).
    pub fn of(kind: MenuKind, items: Vec<MenuItem>) -> Self {
        Self { target: 0, items, kind, actions: Vec::new() }
    }
    fn add(&mut self, a: SnowmanAction) -> u32 {
        self.actions.push(a);
        self.actions.len() as u32
    }
    pub fn action_for(&self, id: u32) -> Option<SnowmanAction> {
        if id == 0 {
            None
        } else {
            self.actions.get(id as usize - 1).copied()
        }
    }
}

fn color_name(c: u32) -> &'static str {
    match c {
        0xd93a3a => "Red",
        0xe8873a => "Orange",
        0xf2c14e => "Gold",
        0x5bb66d => "Green",
        0x2e8b6e => "Pine",
        0x2f7dd1 => "Blue",
        0x5a5fd6 => "Indigo",
        0x9b59d0 => "Purple",
        0xe36fa8 => "Pink",
        0x1b1e2b => "Black",
        0xf4f1ea => "Cream",
        0x8a5a3c => "Brown",
        0xffffff => "Pure white",
        0xf1f6ff => "Frosty blue",
        0xfff7ef => "Warm white",
        0xeef9f4 => "Mint",
        0xf6f0ff => "Lavender",
        0xfff0f4 => "Rose",
        _ => "Colour",
    }
}

impl World {
    /// Update the cursor position (call every frame; `None` when unknown).
    pub fn set_cursor(&mut self, p: Option<Vec2>) {
        let now = self.time as f32;
        match p {
            Some(p) => {
                let c = &mut self.cursor;
                if !c.valid {
                    c.pos = p;
                    c.prev = p;
                    c.history = [(p, now); 6];
                }
                c.prev = c.pos;
                c.pos = p;
                c.valid = true;
                c.hist_i = (c.hist_i + 1) % c.history.len();
                c.history[c.hist_i] = (p, now);
                // Velocity over the last ~80 ms.
                let mut oldest = c.history[c.hist_i];
                for (q, t) in c.history.iter() {
                    if now - *t <= 0.09 && *t < oldest.1 {
                        oldest = (*q, *t);
                    }
                }
                let dt = now - oldest.1;
                c.vel = if dt > 1e-3 { (p - oldest.0) * (1.0 / dt) } else { c.vel * 0.8 };
            }
            None => {
                self.cursor.valid = false;
                self.cursor.vel = Vec2::ZERO;
            }
        }
    }

    /// Snow on the pointer melts slowly and flies off when the mouse is
    /// flicked: the snow keeps its momentum while the pointer stops/turns.
    fn update_cursor_snow(&mut self, dt: f32) {
        let c = self.cursor;
        if !c.valid || !self.cfg.interaction.cursor_snow || self.quitting.is_some() {
            self.cursor_snow = 0.0;
            self.cursor_prev_vel = c.vel;
            return;
        }
        if self.cursor_snow > 0.0 {
            let cs = self.scale_at(c.pos);
            self.cursor_snow = (self.cursor_snow - 0.5 * cs * cs * dt).max(0.0);
            let speed = c.vel.len();
            let accel = (c.vel - self.cursor_prev_vel).len() / dt.max(1e-3);
            let thr = 1500.0 * cs;
            let jolt = (speed - thr).max(0.0) / thr + (accel - 30_000.0 * cs).max(0.0) / (70_000.0 * cs);
            if jolt > 0.0 {
                let spill = self.cursor_snow * (jolt * 0.6).min(1.0);
                if spill > 0.8 * cs * cs {
                    self.cursor_snow -= spill;
                    let at = c.pos + v2(4.0 * cs, -3.0 * cs);
                    let n = ((spill / (6.0 * cs * cs)) as usize).clamp(1, 8);
                    for _ in 0..n {
                        let vel = self.cursor_prev_vel * 0.55 + v2(self.rng.range(-60.0, 60.0), -self.rng.range(0.0, 120.0)) * cs;
                        self.spawn_spray(at, vel, spill / n as f32, cs, 0, false);
                    }
                    self.spawn_puffs(at, 3, 80.0, cs);
                }
            }
        }
        self.cursor_prev_vel = c.vel;
    }

    /// Passive cursor effects on accumulated snow.
    pub(crate) fn update_cursor_physics(&mut self, dt: f32) {
        self.update_cursor_snow(dt);
        let push = self.cfg.interaction.cursor_push * self.weather.current.interaction;
        if !self.cursor.valid || push <= 0.0 || self.grab.is_some() || self.quitting.is_some() {
            return;
        }
        let c = self.cursor;
        let seg = c.pos - c.prev;
        let len = seg.len();
        if len < 1.0 {
            return;
        }
        let scale = self.scale_at(c.pos);
        let speed = c.vel.len();
        let min_speed = 170.0 * scale * (1.6 - push);
        if speed < min_speed {
            return;
        }
        let strength = ((speed - min_speed) / (900.0 * scale)).clamp(0.15, 1.0) * push.min(1.0);
        let steps = ((len / CELL).ceil() as usize).clamp(1, 64);
        let rad = 7.0 * scale;
        let dirx = if seg.x.abs() > 0.1 { seg.x.signum() } else { 0.0 };
        let mut total_removed = 0.0;
        let mut sprays: Vec<(Vec2, f32, f32)> = Vec::new();
        for si in 0..self.surfaces.len() {
            let s = &self.surfaces[si];
            if !s.active() || s.hf.max_height() < 1.0 {
                continue;
            }
            let top_band = s.rect.y - s.hf.max_height() - rad;
            if c.pos.y.max(c.prev.y) < top_band || c.pos.y.min(c.prev.y) > s.rect.y + 2.0 {
                continue;
            }
            let x0 = s.rect.x;
            let platform_y = s.rect.y;
            for k in 0..=steps {
                let q = c.prev + seg * (k as f32 / steps as f32);
                let lx = q.x - x0;
                let s = &mut self.surfaces[si];
                let Some(ci) = s.hf.cell_of(lx) else { continue };
                if !s.exposed[ci] {
                    continue;
                }
                let h = s.hf.h[ci];
                let depth_here = platform_y - q.y; // cursor height above platform
                if depth_here >= h + rad * 0.3 || depth_here < -2.0 {
                    continue;
                }
                let level = (depth_here - rad * 0.4).max(0.0);
                let target = h + (level - h) * strength;
                let removed = s.hf.carve_to(lx - rad, lx + rad, target);
                if removed <= 0.0 {
                    continue;
                }
                s.quiet = 0.0;
                // Most is shoved ahead, the rest flies.
                let ahead = lx + dirx * rad * 2.6;
                let keep = removed * 0.6;
                let cap = s.max_depth * 1.3;
                let over = s.hf.deposit(ahead, keep, rad * 1.4, cap);
                sprays.push((v2(q.x, platform_y - target), removed - keep + over, s.scale));
                total_removed += removed;
            }
        }
        let cv = c.vel;
        for (p, area, sc) in sprays {
            if area <= 0.5 {
                continue;
            }
            let n = ((area / (12.0 * sc * sc)) as usize).clamp(1, 4);
            for _ in 0..n {
                let vel = v2(cv.x * 0.45 + self.rng.range(-40.0, 40.0) * sc, -self.rng.range(60.0, 200.0) * sc + cv.y.min(0.0) * 0.3);
                self.spawn_spray(p, vel, area / n as f32, sc, 0, false);
            }
        }
        if total_removed > 4.0 * scale * scale {
            self.events.push(Event::Crunch { amount: (total_removed / (400.0 * scale * scale)).clamp(0.05, 1.0), x: c.pos.x });
        }
    }

    /// What is under a point. Bodies (drawn in front) win over piles.
    pub fn hit_test(&self, p: Vec2) -> Hit {
        let pad = 4.0 * self.scale_at(p);
        for b in self.bodies.iter().rev() {
            if b.contains(p, pad) {
                return Hit::Body(b.id);
            }
        }
        for s in self.surfaces.iter() {
            if !s.active() {
                continue;
            }
            if p.x < s.rect.x || p.x >= s.x1() {
                continue;
            }
            let lx = p.x - s.rect.x;
            let Some(ci) = s.hf.cell_of(lx) else { continue };
            if !s.exposed[ci] {
                continue;
            }
            let h = s.hf.height_at(lx);
            if h < 3.0 * s.scale {
                continue;
            }
            if p.y >= s.rect.y - h - pad && p.y <= s.rect.y + 2.0 {
                return Hit::Pile { surface: s.id, x: p.x };
            }
        }
        Hit::None
    }

    /// A snowball, snowman or decoration under the pointer that can be
    /// grabbed outside the workshop (snow piles stay click-through).
    pub fn passive_body_at(&self, p: Vec2) -> bool {
        matches!(self.hit_test(p), Hit::Body(_))
    }

    /// True if the point is over something interactive.
    pub fn is_interactive_at(&self, p: Vec2) -> bool {
        self.grab.is_some() || self.hit_test(p) != Hit::None
    }

    /// Mouse button pressed at `p` (interactive mode).
    pub fn begin_grab(&mut self, p: Vec2) -> bool {
        self.last_interaction = self.time;
        match self.hit_test(p) {
            Hit::Body(id) => {
                let Some(i) = self.body_index(id) else { return false };
                let b = &mut self.bodies[i];
                b.held = true;
                b.support = Support::None;
                b.sleep = 0.0;
                let offset = b.pos - p;
                if b.toy() == Some(Toy::Squeaky) {
                    // Squeezed.
                    let x = b.pos.x;
                    self.events.push(Event::Squeak { x });
                }
                self.grab = Some(Grab { body: id, offset, start_pos: p, start_time: self.time, scooped: None });
                if b.snowman().is_some() {
                    self.hint("Drop it on a window or the taskbar. Right-click to dress it up.", Some(p), 3.0);
                }
                true
            }
            Hit::Pile { surface, x } => {
                let Some(si) = self.surface_index(surface) else { return false };
                let scale = self.surfaces[si].scale;
                let r0 = 7.0 * scale;
                let need = std::f32::consts::PI * r0 * r0;
                let s = &mut self.surfaces[si];
                let lx = x - s.rect.x;
                let st = s.hf.cell_of(lx).map(|i| s.snow_state(i)).unwrap_or_default();
                let m0 = s.hf.mass();
                let mut got = 0.0;
                let mut w = 8.0 * scale;
                while got < need && w < 40.0 * scale {
                    got += s.hf.take(lx - w, lx + w, (need - got) / (2.0 * w) * CELL, 0.0);
                    w += 6.0 * scale;
                }
                let mass = (m0 - s.hf.mass()).max(0.0);
                let d_in = if got > 0.0 { (mass / got).clamp(crate::heightfield::MIN_DENSITY, crate::heightfield::MAX_DENSITY) } else { s.hf.fresh };
                let top = s.rect.y - s.hf.height_at(lx);
                s.quiet = 0.0;
                if got < need * 0.25 {
                    // Not enough snow; give it back.
                    s.hf.deposit_dens(lx, got, 8.0 * scale, s.max_depth * 1.5, d_in);
                    return false;
                }
                // Squeezed together in the hand it packs denser.
                let dens = (d_in * 1.6).clamp(0.25, 0.45).max(d_in);
                let r = (mass / dens / std::f32::consts::PI).sqrt().max(4.0 * scale);
                let id = self.spawn_snowball(v2(x, top - r), r, Vec2::ZERO);
                if let Some(i) = self.body_index(id) {
                    let b = &mut self.bodies[i];
                    b.held = true;
                    b.dens = mass / (std::f32::consts::PI * r * r);
                    b.look = crate::bodies::BallLook { grey: st.slush, wet: st.cohesion.max(st.slush * 0.6), powder: st.powder, resting: false };
                }
                self.grab = Some(Grab { body: id, offset: v2(0.0, -r * 0.2), start_pos: p, start_time: self.time, scooped: Some((surface, x)) });
                self.events.push(Event::Crunch { amount: 0.35, x });
                if self.bodies.iter().filter(|b| b.is_snowball()).count() <= 1 {
                    self.hint("Roll it along the snow to make it grow, then stack a smaller one on top!", Some(p), 4.5);
                }
                true
            }
            Hit::None => false,
        }
    }

    /// Mouse released: throw with the cursor's momentum, or smash a pile
    /// on a quick click.
    pub fn end_grab(&mut self) {
        self.last_interaction = self.time;
        let Some(g) = self.grab.take() else { return };
        let Some(i) = self.body_index(g.body) else { return };
        let quick = (self.time - g.start_time) < 0.22 && (self.cursor.pos - g.start_pos).len() < 6.0;
        if let (true, Some((sid, x))) = (quick, g.scooped) {
            // Quick click on a pile: break it apart in a burst.
            let b = self.bodies.remove(i);
            let ball = std::f32::consts::PI * b.r * b.r;
            let mut mass = ball * b.dens;
            let mut area = ball;
            if let Some(si) = self.surface_index(sid) {
                let s = &mut self.surfaces[si];
                let lx = x - s.rect.x;
                let m0 = s.hf.mass();
                area += s.hf.take(lx - 18.0 * s.scale, lx + 18.0 * s.scale, 6.0 * s.scale, 0.0);
                mass += (m0 - s.hf.mass()).max(0.0);
            }
            // The burst carries all of the snow (mass is kept).
            let dens = (mass / area.max(1e-3)).clamp(crate::heightfield::MIN_DENSITY, crate::heightfield::MAX_DENSITY);
            let n = ((area / (14.0 * b.scale * b.scale)) as usize).clamp(4, 26);
            for _ in 0..n {
                let a = self.rng.range(-2.6, -0.5);
                let sp = self.rng.range(120.0, 380.0) * b.scale;
                self.spawn_snow(b.pos, v2(a.cos() * sp, a.sin() * sp), area / n as f32, b.scale, dens);
            }
            self.spawn_puffs(b.pos, 10, 160.0, b.scale);
            self.events.push(Event::Splat { amount: 0.5, x: b.pos.x });
            return;
        }
        // Let go in a tug of war: the dog keeps the toy.
        if self.dog.as_ref().map(|d| d.state == crate::dog::DogState::Tug(g.body)).unwrap_or(false) {
            let b = &mut self.bodies[i];
            b.held = false;
            b.vel = Vec2::ZERO;
            return;
        }
        let prize = self.bodies[i].toy().is_some() || self.bodies[i].is_treat();
        let throw = self.cfg.interaction.throw_strength;
        let b = &mut self.bodies[i];
        b.held = false;
        // In flight it loops round the sides of the desktop until it lands.
        b.thrown = true;
        let max = 3200.0 * b.scale;
        b.vel = (self.cursor.vel * throw).clamp_len(max);
        if b.snowman().is_some() {
            b.vel = b.vel.clamp_len(900.0 * b.scale);
            b.spin = b.vel.x * 0.002;
        } else if b.decor().is_some() {
            b.spin = b.vel.x * 0.01;
        }
        b.sleep = 0.0;
        if b.vel.len() > 900.0 * b.scale {
            self.events.push(Event::Whoosh { amount: (b.vel.len() / max).clamp(0.2, 1.0) });
        }
        // A toy (or treat) thrown: the dog is off after it.
        if prize {
            self.dog_fetch_this(g.body);
        }
    }

    /// What under the cursor has a context menu: the dog, or a snowman.
    pub fn context_target(&self, p: Vec2) -> Option<ContextTarget> {
        if self.dog_at(p) {
            return Some(ContextTarget::Dog);
        }
        match self.hit_test(p) {
            Hit::Body(id) => self.body(id).filter(|b| b.snowman().is_some()).map(|b| ContextTarget::Snowman(b.id)),
            _ => None,
        }
    }

    /// Build the customisation menu for a snowman.
    pub fn snowman_menu(&self, id: u32) -> Option<ContextMenu> {
        let b = self.body(id)?;
        let s = b.snowman()?;
        let d = &s.design;
        let mut m = ContextMenu { target: id, ..Default::default() };
        let mut items = vec![MenuItem::header("Snowman")];
        items.push(MenuItem::separator());

        let mut hats = Vec::new();
        for h in [Hat::TopHat, Hat::Santa, Hat::Beanie, Hat::None] {
            let id = m.add(SnowmanAction::Hat(h));
            hats.push(MenuItem::action(crate::snowman::hat_name(h), id, d.hat == h));
        }
        hats.push(MenuItem::separator());
        for c in PALETTE {
            let id = m.add(SnowmanAction::HatColor(c));
            hats.push(MenuItem::action(format!("{} hat", color_name(c)), id, d.hat_color.to_u32() == c));
        }
        items.push(MenuItem::sub("Hat", hats));

        let mut scarf = vec![{
            let id = m.add(SnowmanAction::ToggleScarf);
            MenuItem::action("Wear scarf", id, d.scarf)
        }];
        scarf.push(MenuItem::separator());
        for c in PALETTE {
            let id = m.add(SnowmanAction::ScarfColor(c));
            scarf.push(MenuItem::action(color_name(c), id, d.scarf && d.scarf_color.to_u32() == c));
        }
        items.push(MenuItem::sub("Scarf", scarf));

        let mut face = Vec::new();
        for e in [Expression::Happy, Expression::Grin, Expression::Content, Expression::Wink, Expression::Surprised, Expression::Grumpy] {
            let id = m.add(SnowmanAction::Expression(e));
            face.push(MenuItem::action(crate::snowman::expression_name(e), id, d.expression == e));
        }
        face.push(MenuItem::separator());
        for e in [Eyes::Coal, Eyes::Buttons, Eyes::Sleepy, Eyes::Sparkly] {
            let id = m.add(SnowmanAction::Eyes(e));
            face.push(MenuItem::action(crate::snowman::eyes_name(e), id, d.eyes == e));
        }
        face.push(MenuItem::separator());
        for n in [Nose::Carrot, Nose::Button, Nose::None] {
            let id = m.add(SnowmanAction::Nose(n));
            face.push(MenuItem::action(crate::snowman::nose_name(n), id, d.nose == n));
        }
        let id = m.add(SnowmanAction::ToggleCheeks);
        face.push(MenuItem::action("Rosy cheeks", id, d.cheeks));
        items.push(MenuItem::sub("Face", face));

        let mut glasses = Vec::new();
        for g in [Glasses::None, Glasses::Round, Glasses::Shades, Glasses::Stars] {
            let id = m.add(SnowmanAction::Glasses(g));
            glasses.push(MenuItem::action(crate::snowman::glasses_name(g), id, d.glasses == g));
        }
        items.push(MenuItem::sub("Glasses", glasses));

        let mut body = Vec::new();
        for a in [Arms::Sticks, Arms::Mittens, Arms::None] {
            let id = m.add(SnowmanAction::Arms(a));
            body.push(MenuItem::action(crate::snowman::arms_name(a), id, d.arms == a));
        }
        body.push(MenuItem::separator());
        for n in 0..=4u8 {
            let id = m.add(SnowmanAction::Buttons(n));
            body.push(MenuItem::action(format!("{n} buttons"), id, d.buttons == n));
        }
        body.push(MenuItem::separator());
        for c in SNOW_TINTS {
            let id = m.add(SnowmanAction::SnowTint(c));
            body.push(MenuItem::action(format!("{} snow", color_name(c)), id, d.snow_tint.to_u32() == c));
        }
        items.push(MenuItem::sub("Body", body));

        items.push(MenuItem::separator());
        let id = m.add(SnowmanAction::Randomize);
        items.push(MenuItem::action("Surprise me", id, false));
        let id = m.add(SnowmanAction::SaveDesign);
        items.push(MenuItem::action("Save this design as favourite", id, false));
        let id = m.add(SnowmanAction::ApplyFavorite);
        items.push(MenuItem::action("Apply favourite design", id, false));
        items.push(MenuItem::separator());
        let id = m.add(SnowmanAction::Knock);
        items.push(MenuItem::action("Knock it over", id, false));
        let id = m.add(SnowmanAction::Remove);
        items.push(MenuItem::action("Melt this snowman", id, false));
        m.items = items;
        Some(m)
    }

    /// Apply a context menu choice. Returns the design to save when the
    /// user chose "save as favourite".
    pub fn apply_snowman_action(&mut self, target: u32, a: SnowmanAction) -> Option<crate::snowman::SnowmanDesign> {
        let favorite = self.cfg.snowmen.design.clone();
        let i = self.body_index(target)?;
        let x = self.bodies[i].pos.x;
        match a {
            SnowmanAction::Knock => {
                let b = &mut self.bodies[i];
                b.support = Support::None;
                b.grounded = false;
                b.vel = v2(self.rng.sign() * 160.0, -260.0) * b.scale;
                b.spin = b.vel.x.signum() * 5.0;
                b.angle = b.vel.x.signum() * 0.4;
                return None;
            }
            SnowmanAction::Remove => {
                let b = self.bodies.remove(i);
                self.spawn_puffs(b.pos, 20, 120.0, b.scale);
                self.events.push(Event::Whoosh { amount: 0.4 });
                return None;
            }
            SnowmanAction::SaveDesign => {
                return self.bodies[i].snowman().map(|s| s.design.clone());
            }
            SnowmanAction::ApplyFavorite => {
                if let Some(s) = self.bodies[i].snowman_mut() {
                    let size = s.design.size;
                    s.design = favorite;
                    s.design.size = size;
                    s.since_built = 0.6;
                }
            }
            other => {
                let mut rng = self.rng.clone();
                if let Some(s) = self.bodies[i].snowman_mut() {
                    s.design.apply(other, &mut rng);
                    s.since_built = 0.7;
                }
                self.rng = rng;
            }
        }
        self.events.push(Event::Accessory { x });
        None
    }

    /// The ground surface under a point and its snow top.
    pub fn ground_below(&self, p: Vec2) -> Option<(u64, f32)> {
        crate::particles::find_landing(&self.surfaces, p.x, p.y, self.bounds.bottom() + 2.0, None).map(|(i, top)| (self.surfaces[i].id, top))
    }

    /// "Build a snowman" from the tray: assembles one with real physics
    /// near `near` (or the centre of the primary monitor).
    pub fn auto_build_snowman(&mut self, near: Option<Vec2>) -> bool {
        let snowmen = self.bodies.iter().filter(|b| b.snowman().is_some()).count();
        if snowmen as u32 >= self.cfg.snowmen.max_snowmen {
            self.hint("That's a lot of snowmen! Melt one from its right-click menu first.", near, 3.5);
            return false;
        }
        let Some(m) = self.monitor_at(near.unwrap_or(v2(self.bounds.center().x, self.bounds.top() + 10.0))).copied() else {
            return false;
        };
        let x = near.map(|p| p.x).unwrap_or(m.rect.center().x).clamp(m.rect.left() + 120.0 * m.scale, m.rect.right() - 120.0 * m.scale);
        let probe = v2(x, m.rect.top() + 40.0 * m.scale);
        let Some((_, top)) = self.ground_below(probe) else { return false };
        let size = self.cfg.snowmen.design.size.base_radius() * m.scale;
        let design = self.cfg.snowmen.design.clone();
        let id = self.spawn_snowman(v2(x, top - 260.0 * m.scale), design);
        if let Some(b) = self.bodies.iter_mut().find(|b| b.id == id) {
            b.vel = v2(0.0, 80.0);
            if let BodyKind::Snowman(s) = &mut b.kind {
                s.since_built = -0.4;
            }
        }
        let _ = size;
        self.spawn_puffs(v2(x, top - 200.0 * m.scale), 16, 150.0, m.scale);
        true
    }

    /// Drop a decoration from above near `near`.
    pub fn drop_decoration(&mut self, kind: DecorKind, near: Option<Vec2>) {
        let base = near.unwrap_or(self.bounds.center());
        let Some(m) = self.monitor_at(base).copied() else { return };
        let x = base.x + self.rng.range(-80.0, 80.0) * m.scale;
        let color = match kind {
            DecorKind::Gift => Color::hex(PALETTE[self.rng.range_i(0, 9) as usize]),
            DecorKind::Hat(Hat::Santa) => Color::hex(0xd93a3a),
            DecorKind::Hat(_) => Color::hex(0x1b1e2b),
            DecorKind::Scarf => Color::hex(PALETTE[self.rng.range_i(0, 9) as usize]),
            _ => Color::WHITE,
        };
        let id = self.spawn_decor(kind, v2(x, m.rect.top() - 30.0 * m.scale), color);
        let _ = id;
    }

    /// Seconds since the user last interacted in interactive mode.
    pub fn idle_interaction(&self) -> f32 {
        (self.time - self.last_interaction) as f32
    }

    pub fn note_interaction(&mut self) {
        self.last_interaction = self.time;
    }
}
