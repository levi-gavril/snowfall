//! Short recordings embedded in the binary (public domain / CC0; sources
//! and licences are listed in `assets/sounds/LICENSES.md`).
//!
//! All of them are 16-bit PCM mono WAV at 22050 Hz, trimmed to a single
//! event and peak-normalised to -3 dBFS. [`crate::audio::Synth`] decodes
//! them once at start-up.

macro_rules! wav {
    ($name:literal) => {
        include_bytes!(concat!("../../../assets/sounds/", $name, ".wav"))
    };
}

/// Single dog barks; the synth picks one at random, never the same twice in a row.
pub const BARKS: &[&[u8]] = &[wav!("bark-1"), wav!("bark-2"), wav!("bark-3")];
/// A happy whine.
pub const WHINE: Option<&[u8]> = Some(wav!("whine"));
/// Boots stepping into settled snow (a crunch, sometimes heel then toe).
/// Paw steps and snow crunches are short, re-pitched slices of these.
pub const STEPS: &[&[u8]] = &[wav!("crunch"), wav!("step-1"), wav!("step-2"), wav!("step-3")];
/// A soft, muffled step into deep powder.
pub const POWDER_STEP: Option<&[u8]> = Some(wav!("powder-step"));
/// A shovel blade pushed into snow: the "chk" and the scrape after it
/// (the third is old, icy snow).
pub const SHOVEL: &[&[u8]] = &[wav!("shovel-1"), wav!("shovel-2"), wav!("shovel-3")];
/// Digging in snow by hand: three quick scrapes, played one at a time.
pub const DIG: Option<&[u8]> = Some(wav!("dig"));
/// A snowball squeezed and packed between two hands.
pub const PACK: &[&[u8]] = &[wav!("pack-1"), wav!("pack-2")];
/// Snow landing in snow, smallest first: a snowball hit, a clump, a heavy clod.
pub const CLUMPS: &[&[u8]] = &[wav!("clump-1"), wav!("clump-2"), wav!("clump-3")];
/// A heavy mass of snow letting go: a crumbling slide, then the "whump".
pub const WHUMP: Option<&[u8]> = Some(wav!("whump"));
/// Loose powder pouring and settling: a soft "shhh".
pub const SWISH: Option<&[u8]> = Some(wav!("swish"));
/// A big snowball rolled over creaky, packed snow.
pub const ROLL: Option<&[u8]> = Some(wav!("roll"));

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::parse_wav;

    /// Decode `wav` and check that it is a sane, single short event.
    fn check(name: &str, wav: &[u8], min_s: f32, max_s: f32) {
        let c = parse_wav(wav).unwrap_or_else(|| panic!("{name} does not decode"));
        assert_eq!(c.rate, 22_050.0, "{name} sample rate");
        let secs = c.data.len() as f32 / c.rate;
        assert!((min_s..=max_s).contains(&secs), "{name} is {secs:.3} s long");
        assert!(c.data.iter().all(|v| v.is_finite()), "{name} has non-finite samples");
        let peak = c.data.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((0.3..=1.0).contains(&peak), "{name} peak {peak}");
        // Normalised to -3 dBFS.
        assert!((peak - 0.708).abs() < 0.02, "{name} is not at -3 dBFS: {peak}");
        let rms = (c.data.iter().map(|v| v * v).sum::<f32>() / c.data.len() as f32).sqrt();
        assert!(rms > 0.01, "{name} is nearly silent (rms {rms})");
        let mean = c.data.iter().sum::<f32>() / c.data.len() as f32;
        assert!(mean.abs() < 0.01, "{name} has a DC offset of {mean}");
        // It should end quietly (the files have a fade-out), so it never clicks.
        let tail = &c.data[c.data.len() - 8..];
        assert!(tail.iter().all(|v| v.abs() < 0.05), "{name} ends abruptly");
    }

    #[test]
    fn barks_decode() {
        assert_eq!(BARKS.len(), 3);
        for (i, wav) in BARKS.iter().enumerate() {
            check(&format!("bark-{}", i + 1), wav, 0.1, 0.8);
        }
    }

    #[test]
    fn whine_decodes() {
        check("whine", WHINE.expect("whine embedded"), 0.4, 1.5);
    }

    #[test]
    fn snow_recordings_decode() {
        assert_eq!(STEPS.len(), 4);
        for (i, wav) in STEPS.iter().enumerate() {
            check(&format!("step {i}"), wav, 0.3, 1.0);
        }
        check("powder-step", POWDER_STEP.expect("powder step embedded"), 0.3, 1.0);
        assert_eq!(SHOVEL.len(), 3);
        for (i, wav) in SHOVEL.iter().enumerate() {
            check(&format!("shovel-{}", i + 1), wav, 0.3, 1.0);
        }
        check("dig", DIG.expect("dig embedded"), 0.5, 1.0);
        assert_eq!(PACK.len(), 2);
        for (i, wav) in PACK.iter().enumerate() {
            check(&format!("pack-{}", i + 1), wav, 0.4, 1.0);
        }
        assert_eq!(CLUMPS.len(), 3);
        for (i, wav) in CLUMPS.iter().enumerate() {
            check(&format!("clump-{}", i + 1), wav, 0.3, 1.0);
        }
        // The slide is the only one allowed to run longer than a second.
        check("whump", WHUMP.expect("whump embedded"), 1.0, 2.0);
        check("swish", SWISH.expect("swish embedded"), 0.4, 1.0);
        check("roll", ROLL.expect("roll embedded"), 0.5, 1.0);
    }

    #[test]
    fn clumps_get_heavier() {
        // Bigger clumps sound deeper: more of their energy is low down.
        let low_share = |wav: &[u8]| {
            let c = parse_wav(wav).unwrap();
            // A one-pole low-pass at ~400 Hz against the full signal.
            let k = 1.0 - (-std::f32::consts::TAU * 400.0 / c.rate).exp();
            let mut lp = 0.0f32;
            let (mut lo, mut all) = (0.0f32, 0.0f32);
            for &x in &c.data {
                lp += (x - lp) * k;
                lo += lp * lp;
                all += x * x;
            }
            lo / all.max(1e-9)
        };
        let shares: Vec<f32> = CLUMPS.iter().map(|w| low_share(w)).collect();
        assert!(shares[2] > shares[0], "the big clod should be deeper than the snowball hit: {shares:?}");
    }
}
