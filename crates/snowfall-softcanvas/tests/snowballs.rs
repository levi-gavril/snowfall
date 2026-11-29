//! Drawing rolled snowballs and hand-built snowmen. The gallery is written
//! to `target/render-tests/snowballs.png` for visual inspection; the
//! assertions check what each kind of snow does to the look.

use snowfall_core::bodies::BallLook;
use snowfall_core::canvas::{Canvas, Paint};
use snowfall_core::math::{v2, Color, Rect, Vec2};
use snowfall_core::render::snowman::{snowball, snowman};
use snowfall_core::snowman::{Hat, Snowman, SnowmanDesign};
use snowfall_softcanvas::SoftCanvas;

fn out_dir() -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/render-tests");
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Draw one snowball alone on a transparent canvas.
fn alone(look: BallLook, r: f32, angle: f32) -> SoftCanvas {
    let mut c = SoftCanvas::new(128, 128);
    snowball(&mut c, v2(64.0, 64.0), r, angle, look.pack(0x0003_1d5a), 1.0);
    c
}

/// Mean colour of the opaque pixels and the top and bottom rows they cover.
fn coverage(c: &SoftCanvas) -> (Color, usize, usize) {
    let px = c.to_rgba();
    let w = c.width() as usize;
    let (mut sum, mut n, mut top, mut bottom) = ([0.0f32; 3], 0.0f32, usize::MAX, 0usize);
    for (i, p) in px.as_chunks::<4>().0.iter().enumerate() {
        if p[3] > 200 {
            for k in 0..3 {
                sum[k] += p[k] as f32 / 255.0;
            }
            n += 1.0;
            top = top.min(i / w);
            bottom = bottom.max(i / w);
        }
    }
    (Color::rgba(sum[0] / n, sum[1] / n, sum[2] / n, 1.0), top, bottom)
}

#[test]
fn snow_kinds_show_on_a_rolled_ball() {
    let fresh = BallLook::default();
    let slush = BallLook { grey: 1.0, wet: 0.6, ..fresh };
    let (white, _, _) = coverage(&alone(fresh, 40.0, 0.3));
    let (grey, _, _) = coverage(&alone(slush, 40.0, 0.3));
    assert!(grey.luminance() < white.luminance() - 0.08, "slush greys the ball: {} vs {}", grey.luminance(), white.luminance());
    // Resting, its weight flattens it at the bottom (the bottom stays put).
    let (_, top_air, bottom_air) = coverage(&alone(fresh, 40.0, 0.3));
    let (_, top_rest, bottom_rest) = coverage(&alone(BallLook { resting: true, ..fresh }, 40.0, 0.3));
    assert!(top_rest > top_air, "a resting ball sits a little lower on top: {top_rest} vs {top_air}");
    assert!(bottom_rest.abs_diff(bottom_air) <= 1, "but stands on the same ground: {bottom_rest} vs {bottom_air}");
    // Its texture turns as it rolls.
    let a = alone(fresh, 40.0, 0.0).to_rgba();
    let b = alone(fresh, 40.0, 1.3).to_rgba();
    let changed = a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0.iter()).filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 12)).count();
    assert!(changed > 80, "rolling turns the spiral and seams: {changed} pixels changed");
    // Dry powder clings loosely around the rim: the silhouette grows fuzz.
    let (_, top_p, _) = coverage(&alone(BallLook { powder: 1.0, ..fresh }, 40.0, 0.3));
    let count = |c: &SoftCanvas| c.to_rgba().as_chunks::<4>().0.iter().filter(|p| p[3] > 40).count();
    assert!(count(&alone(BallLook { powder: 1.0, ..fresh }, 40.0, 0.3)) > count(&alone(fresh, 40.0, 0.3)), "powder fuzz around the rim");
    let _ = top_p;
}

#[test]
fn the_look_survives_the_drawing_seed() {
    let look = BallLook { grey: 0.4, wet: 0.8, powder: 0.3, resting: true };
    let seed = look.pack(0xdead_beef);
    let back = BallLook::unpack(seed);
    assert!((back.grey - 0.4).abs() < 0.04 && (back.wet - 0.8).abs() < 0.04 && (back.powder - 0.3).abs() < 0.08 && back.resting, "{back:?}");
    assert_eq!(seed & BallLook::SEED_MASK, 0xdead_beef & BallLook::SEED_MASK, "the random part stays");
    assert_eq!(BallLook::unpack(0x0001_2345), BallLook::default());
}

#[test]
fn gallery_of_rolled_balls_and_snowmen() {
    let mut c = SoftCanvas::new(1200, 520);
    c.fill_rect(Rect::new(0.0, 0.0, 1200.0, 520.0), &Paint::Solid(Color::hex(0x27305e)));
    c.fill_rect(Rect::new(0.0, 200.0, 1200.0, 6.0), &Paint::Solid(Color::hex(0x1c1f2b)));
    c.fill_rect(Rect::new(0.0, 480.0, 1200.0, 40.0), &Paint::Solid(Color::hex(0x1c1f2b)));
    let looks = [
        BallLook { resting: true, ..Default::default() },
        BallLook { powder: 1.0, resting: true, ..Default::default() },
        BallLook { wet: 1.0, resting: true, ..Default::default() },
        BallLook { grey: 0.9, wet: 0.6, resting: true, ..Default::default() },
        BallLook::default(),
    ];
    let mut x = 40.0;
    for (i, look) in looks.iter().enumerate() {
        for (k, r) in [10.0f32, 24.0, 44.0].into_iter().enumerate() {
            let p = v2(x + r, 200.0 - r);
            snowball(&mut c, p, r, (i * 3 + k) as f32 * 0.9, look.pack(i as u32 * 977 + k as u32), 1.0);
            x += r * 2.0 + 10.0;
        }
        x += 18.0;
    }
    let designs = [SnowmanDesign::default(), SnowmanDesign { hat: Hat::None, scarf: false, ..Default::default() }, SnowmanDesign { hat: Hat::Beanie, ..Default::default() }];
    for (i, d) in designs.iter().enumerate() {
        let look = [BallLook::default(), BallLook { grey: 0.7, ..Default::default() }, BallLook { wet: 0.8, ..Default::default() }][i];
        let mut sm = Snowman::new(vec![46.0, 33.0, 23.0], d.clone(), look.pack(i as u32 * 7 + 1));
        sm.since_built = 5.0;
        sm.snow_cap = [0.0, 1.0, 0.6][i];
        snowman(&mut c, v2(180.0 + i as f32 * 380.0, 480.0), &sm, 0.0, 1.0);
    }
    c.save_png(&out_dir().join("snowballs.png")).unwrap();
    let px = c.to_rgba();
    assert!(px.as_chunks::<4>().0.iter().filter(|p| p[0] > 220 && p[1] > 220).count() > 5000, "plenty of snow drawn");
    let _ = Vec2::ZERO;
}
