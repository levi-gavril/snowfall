//! Snowman designs (customisation) and the live snowman entity state.

use crate::math::{Color, Rng, Vec2};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Hat {
    None,
    TopHat,
    Santa,
    Beanie,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Nose {
    Carrot,
    Button,
    None,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Eyes {
    Coal,
    Buttons,
    Sleepy,
    Sparkly,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Expression {
    Happy,
    Grin,
    Surprised,
    Content,
    Wink,
    Grumpy,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Arms {
    Sticks,
    Mittens,
    None,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Glasses {
    None,
    Round,
    Shades,
    Stars,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BodySize {
    Small,
    Medium,
    Large,
}

impl BodySize {
    /// Bottom ball radius in DIPs for snowmen spawned from the menu.
    pub fn base_radius(self) -> f32 {
        match self {
            BodySize::Small => 22.0,
            BodySize::Medium => 30.0,
            BodySize::Large => 40.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnowmanDesign {
    pub hat: Hat,
    pub hat_color: Color,
    pub scarf: bool,
    pub scarf_color: Color,
    pub scarf_stripe: Color,
    pub nose: Nose,
    pub eyes: Eyes,
    pub expression: Expression,
    pub buttons: u8,
    pub arms: Arms,
    pub mitten_color: Color,
    pub glasses: Glasses,
    pub snow_tint: Color,
    pub size: BodySize,
    pub cheeks: bool,
}

impl Default for SnowmanDesign {
    fn default() -> Self {
        Self {
            hat: Hat::TopHat,
            hat_color: Color::hex(0x1b1e2b),
            scarf: true,
            scarf_color: Color::hex(0xd93a3a),
            scarf_stripe: Color::hex(0xfff3e0),
            nose: Nose::Carrot,
            eyes: Eyes::Coal,
            expression: Expression::Happy,
            buttons: 3,
            arms: Arms::Sticks,
            mitten_color: Color::hex(0x2f7dd1),
            glasses: Glasses::None,
            snow_tint: Color::hex(0xffffff),
            size: BodySize::Medium,
            cheeks: true,
        }
    }
}

pub const PALETTE: [u32; 12] = [0xd93a3a, 0xe8873a, 0xf2c14e, 0x5bb66d, 0x2e8b6e, 0x2f7dd1, 0x5a5fd6, 0x9b59d0, 0xe36fa8, 0x1b1e2b, 0xf4f1ea, 0x8a5a3c];
pub const SNOW_TINTS: [u32; 6] = [0xffffff, 0xf1f6ff, 0xfff7ef, 0xeef9f4, 0xf6f0ff, 0xfff0f4];

impl SnowmanDesign {
    /// A randomised but tasteful design (used for surprise snowmen).
    pub fn random(rng: &mut Rng) -> Self {
        let pick = |rng: &mut Rng| Color::hex(PALETTE[rng.range_i(0, PALETTE.len() as i32) as usize]);
        let hats = [Hat::TopHat, Hat::Santa, Hat::Beanie, Hat::None];
        let exprs = [Expression::Happy, Expression::Grin, Expression::Content, Expression::Wink, Expression::Surprised];
        let glasses = [Glasses::None, Glasses::None, Glasses::None, Glasses::Round, Glasses::Shades, Glasses::Stars];
        Self {
            hat: hats[rng.range_i(0, 4) as usize],
            hat_color: pick(rng),
            scarf: rng.chance(0.8),
            scarf_color: pick(rng),
            scarf_stripe: Color::hex(0xfff3e0),
            nose: if rng.chance(0.9) { Nose::Carrot } else { Nose::Button },
            eyes: [Eyes::Coal, Eyes::Coal, Eyes::Buttons, Eyes::Sparkly][rng.range_i(0, 4) as usize],
            expression: exprs[rng.range_i(0, exprs.len() as i32) as usize],
            buttons: rng.range_i(0, 4) as u8,
            arms: if rng.chance(0.75) { Arms::Sticks } else { Arms::Mittens },
            mitten_color: pick(rng),
            glasses: glasses[rng.range_i(0, glasses.len() as i32) as usize],
            snow_tint: Color::hex(0xffffff),
            size: BodySize::Medium,
            cheeks: rng.chance(0.7),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NamedDesign {
    pub name: String,
    pub design: SnowmanDesign,
}

/// Live snowman entity data (the physical body lives in `bodies`).
#[derive(Clone, Debug)]
pub struct Snowman {
    /// Ball radii from bottom to top (2 or 3 parts).
    pub parts: Vec<f32>,
    pub design: SnowmanDesign,
    pub blink: f32,
    next_blink: f32,
    pub wave: f32,
    next_wave: f32,
    pub time: f32,
    /// Seconds since assembly (drives the "pop" and sparkle).
    pub since_built: f32,
    pub seed: u32,
    /// 0..1 fresh snow collected on the hat / head while it snows.
    pub snow_cap: f32,
}

/// Vertical overlap between stacked balls (fraction of radii sum).
pub const STACK: f32 = 0.82;

impl Snowman {
    pub fn new(parts: Vec<f32>, design: SnowmanDesign, seed: u32) -> Self {
        Self {
            parts,
            design,
            blink: 0.0,
            next_blink: 2.0 + (seed % 7) as f32 * 0.4,
            wave: 0.0,
            next_wave: 6.0 + (seed % 11) as f32,
            time: (seed % 1000) as f32 * 0.37,
            since_built: 0.0,
            seed,
            snow_cap: 0.0,
        }
    }

    /// Centres of each ball relative to the ground contact point.
    pub fn part_centers(&self) -> Vec<Vec2> {
        let mut out = Vec::with_capacity(self.parts.len());
        let mut y = 0.0;
        for (i, r) in self.parts.iter().enumerate() {
            if i == 0 {
                y = -r;
            } else {
                y -= (self.parts[i - 1] + r) * STACK;
            }
            out.push(Vec2::new(0.0, y));
        }
        out
    }

    pub fn height(&self) -> f32 {
        let c = self.part_centers();
        match (c.last(), self.parts.last()) {
            (Some(p), Some(r)) => -p.y + r,
            _ => 0.0,
        }
    }

    pub fn bottom_radius(&self) -> f32 {
        self.parts.first().copied().unwrap_or(10.0)
    }

    pub fn head_radius(&self) -> f32 {
        self.parts.last().copied().unwrap_or(10.0)
    }

    pub fn update(&mut self, dt: f32, idle_anim: bool) {
        self.time += dt;
        self.since_built += dt;
        if !idle_anim {
            self.blink = 0.0;
            self.wave = 0.0;
            return;
        }
        // Blink: quick close/open.
        self.next_blink -= dt;
        if self.next_blink <= 0.0 {
            self.blink = 0.16;
            let h = crate::math::hash_f(self.seed ^ (self.time * 10.0) as u32);
            self.next_blink = 2.5 + h * 4.5;
        }
        if self.blink > 0.0 {
            self.blink = (self.blink - dt).max(0.0);
        }
        // Wave: occasional 1.6 s arm wave.
        self.next_wave -= dt;
        if self.next_wave <= 0.0 {
            self.wave = 1.6;
            let h = crate::math::hash_f(self.seed.wrapping_mul(31) ^ (self.time * 7.0) as u32);
            self.next_wave = 9.0 + h * 14.0;
        }
        if self.wave > 0.0 {
            self.wave = (self.wave - dt).max(0.0);
        }
    }

    /// 0..1 eyelid closure.
    pub fn eye_closure(&self) -> f32 {
        if self.blink > 0.0 {
            let t = 1.0 - self.blink / 0.16;
            1.0 - (t * 2.0 - 1.0).abs()
        } else {
            0.0
        }
    }

    /// Arm angle offset for the waving arm, radians.
    pub fn wave_angle(&self) -> f32 {
        if self.wave > 0.0 {
            let t = 1.6 - self.wave;
            let env = (t / 0.25).min(1.0) * (self.wave / 0.25).min(1.0);
            (-0.9 + (t * 11.0).sin() * 0.35) * env
        } else {
            0.0
        }
    }
}

/// Actions available from the snowman context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnowmanAction {
    Hat(Hat),
    HatColor(u32),
    ToggleScarf,
    ScarfColor(u32),
    Nose(Nose),
    Eyes(Eyes),
    Expression(Expression),
    Buttons(u8),
    Arms(Arms),
    Glasses(Glasses),
    SnowTint(u32),
    ToggleCheeks,
    Randomize,
    SaveDesign,
    ApplyFavorite,
    Knock,
    Remove,
}

impl SnowmanDesign {
    pub fn apply(&mut self, a: SnowmanAction, rng: &mut Rng) {
        match a {
            SnowmanAction::Hat(h) => self.hat = h,
            SnowmanAction::HatColor(c) => self.hat_color = Color::hex(c),
            SnowmanAction::ToggleScarf => self.scarf = !self.scarf,
            SnowmanAction::ScarfColor(c) => {
                self.scarf = true;
                self.scarf_color = Color::hex(c)
            }
            SnowmanAction::Nose(n) => self.nose = n,
            SnowmanAction::Eyes(e) => self.eyes = e,
            SnowmanAction::Expression(e) => self.expression = e,
            SnowmanAction::Buttons(b) => self.buttons = b.min(5),
            SnowmanAction::Arms(a) => self.arms = a,
            SnowmanAction::Glasses(g) => self.glasses = g,
            SnowmanAction::SnowTint(c) => self.snow_tint = Color::hex(c),
            SnowmanAction::ToggleCheeks => self.cheeks = !self.cheeks,
            SnowmanAction::Randomize => {
                let size = self.size;
                *self = SnowmanDesign::random(rng);
                self.size = size;
            }
            _ => {}
        }
    }
}

pub fn hat_name(h: Hat) -> &'static str {
    match h {
        Hat::None => "No hat",
        Hat::TopHat => "Top hat",
        Hat::Santa => "Santa hat",
        Hat::Beanie => "Beanie",
    }
}
pub fn expression_name(e: Expression) -> &'static str {
    match e {
        Expression::Happy => "Happy",
        Expression::Grin => "Big grin",
        Expression::Surprised => "Surprised",
        Expression::Content => "Content",
        Expression::Wink => "Wink",
        Expression::Grumpy => "Grumpy",
    }
}
pub fn eyes_name(e: Eyes) -> &'static str {
    match e {
        Eyes::Coal => "Coal eyes",
        Eyes::Buttons => "Button eyes",
        Eyes::Sleepy => "Sleepy eyes",
        Eyes::Sparkly => "Sparkly eyes",
    }
}
pub fn glasses_name(g: Glasses) -> &'static str {
    match g {
        Glasses::None => "No glasses",
        Glasses::Round => "Round glasses",
        Glasses::Shades => "Sunglasses",
        Glasses::Stars => "Star glasses",
    }
}
pub fn arms_name(a: Arms) -> &'static str {
    match a {
        Arms::Sticks => "Stick arms",
        Arms::Mittens => "Arms with mittens",
        Arms::None => "No arms",
    }
}
pub fn nose_name(n: Nose) -> &'static str {
    match n {
        Nose::Carrot => "Carrot nose",
        Nose::Button => "Button nose",
        Nose::None => "No nose",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_stack_upwards() {
        let s = Snowman::new(vec![30.0, 22.0, 15.0], SnowmanDesign::default(), 1);
        let c = s.part_centers();
        assert_eq!(c.len(), 3);
        assert!(c[0].y > c[1].y && c[1].y > c[2].y);
        assert!(s.height() > 90.0 && s.height() < 140.0);
    }

    #[test]
    fn idle_animation_blinks() {
        let mut s = Snowman::new(vec![30.0, 20.0], SnowmanDesign::default(), 3);
        let mut blinked = false;
        for _ in 0..1000 {
            s.update(0.016, true);
            blinked |= s.eye_closure() > 0.5;
        }
        assert!(blinked);
    }

    #[test]
    fn design_roundtrips_through_json() {
        let mut rng = Rng::new(9);
        let d = SnowmanDesign::random(&mut rng);
        let s = serde_json::to_string(&d).unwrap();
        let back: SnowmanDesign = serde_json::from_str(&s).unwrap();
        assert_eq!(d, back);
    }
}
