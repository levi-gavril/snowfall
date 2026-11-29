//! 1D height-field snow accumulation.
//!
//! Accumulated snow on a platform is not simulated as individual flakes;
//! instead each platform stores a column height per `cell` world units.
//! Snow is added by deposits, removed by carving/taking, relaxed by an
//! angle-of-repose solver (so it forms soft mounds and slides off steep
//! edges) and can be shifted or resized when the supporting window moves.
//! Every operation is mass-conserving: snow that leaves the field is
//! returned to the caller so it can become falling chunks.
//!
//! Each cell also carries the snow's density `d` (relative to water):
//! fresh powder is ~0.08, settled snow ~0.3, wet snow ~0.5. Density moves
//! with the snow (deposits and slides mix it by volume), so a column of
//! powder that settles or gets wet keeps its mass while its height drops,
//! like real snow.

#[derive(Clone, Debug)]
pub struct Heightfield {
    pub cell: f32,
    pub h: Vec<f32>,
    /// Snow density per cell (water = 1). Only meaningful where `h > 0`.
    pub d: Vec<f32>,
    /// Density given to newly deposited snow.
    pub fresh: f32,
    scratch: Vec<f32>,
    scratch_d: Vec<f32>,
    flip: bool,
}

/// Lightest and heaviest snow the model allows.
pub const MIN_DENSITY: f32 = 0.05;
pub const MAX_DENSITY: f32 = 0.85;

/// Snow that slid off the ends during a settle step (volumes, units²).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shed {
    pub left: f32,
    pub right: f32,
}

#[inline]
fn mix(h: f32, d: f32, add: f32, d_add: f32) -> f32 {
    let t = h.max(0.0) + add;
    if t <= 1e-6 {
        d_add
    } else {
        ((h.max(0.0) * d + add * d_add) / t).clamp(MIN_DENSITY, MAX_DENSITY)
    }
}

impl Heightfield {
    pub fn new(width: f32, cell: f32) -> Self {
        let n = ((width / cell).ceil().max(1.0)) as usize;
        let fresh = 0.3;
        Self { cell, h: vec![0.0; n], d: vec![fresh; n], fresh, scratch: vec![0.0; n], scratch_d: vec![fresh; n], flip: false }
    }

    /// Water-equivalent mass of all snow (units²).
    pub fn mass(&self) -> f32 {
        self.h.iter().zip(self.d.iter()).map(|(h, d)| h * d).sum::<f32>() * self.cell
    }

    /// Density at cell `i` (fresh density if out of range).
    #[inline]
    pub fn density(&self, i: usize) -> f32 {
        self.d.get(i).copied().unwrap_or(self.fresh)
    }

    /// Move `m` height units of snow from cell `i` to cell `j`, carrying
    /// its density along.
    #[inline]
    pub fn transfer(&mut self, i: usize, j: usize, m: f32) {
        let m = m.min(self.h[i]).max(0.0);
        if m <= 0.0 {
            return;
        }
        self.d[j] = mix(self.h[j], self.d[j], m, self.d[i]);
        self.h[i] -= m;
        self.h[j] += m;
    }

    /// Densify cell `i` to `new_d`, keeping its mass (the column sinks).
    pub fn densify(&mut self, i: usize, new_d: f32) {
        let new_d = new_d.clamp(MIN_DENSITY, MAX_DENSITY);
        if self.h[i] > 0.0 && new_d > self.d[i] {
            self.h[i] *= self.d[i] / new_d;
            self.d[i] = new_d;
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.h.len()
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.h.is_empty()
    }
    #[inline]
    pub fn width(&self) -> f32 {
        self.h.len() as f32 * self.cell
    }
    pub fn volume(&self) -> f32 {
        self.h.iter().sum::<f32>() * self.cell
    }
    pub fn max_height(&self) -> f32 {
        self.h.iter().cloned().fold(0.0, f32::max)
    }
    pub fn mean_height(&self) -> f32 {
        if self.h.is_empty() {
            0.0
        } else {
            self.h.iter().sum::<f32>() / self.h.len() as f32
        }
    }
    pub fn clear(&mut self) {
        self.h.iter_mut().for_each(|v| *v = 0.0);
    }

    #[inline]
    pub fn cell_of(&self, x: f32) -> Option<usize> {
        if x < 0.0 {
            return None;
        }
        let i = (x / self.cell) as usize;
        if i < self.h.len() {
            Some(i)
        } else {
            None
        }
    }

    #[inline]
    pub fn cell_center(&self, i: usize) -> f32 {
        (i as f32 + 0.5) * self.cell
    }

    /// Linearly interpolated height at local x (0 outside the field).
    pub fn height_at(&self, x: f32) -> f32 {
        let n = self.h.len();
        if n == 0 || x < 0.0 || x >= self.width() {
            return 0.0;
        }
        let fx = x / self.cell - 0.5;
        if fx <= 0.0 {
            return self.h[0];
        }
        let i = fx as usize;
        if i + 1 >= n {
            return self.h[n - 1];
        }
        let t = fx - i as f32;
        self.h[i] * (1.0 - t) + self.h[i + 1] * t
    }

    /// Local slope dh/dx at x (positive = rising to the right).
    pub fn slope_at(&self, x: f32) -> f32 {
        let d = self.cell;
        (self.height_at(x + d) - self.height_at(x - d)) / (2.0 * d)
    }

    /// Deposit an area of snow (units²) centred at `x`, spread over a tent
    /// of half-width `radius`. Cells never exceed `cap`. Returns the area
    /// that did not fit.
    pub fn deposit(&mut self, x: f32, area: f32, radius: f32, cap: f32) -> f32 {
        let fresh = self.fresh;
        self.deposit_dens(x, area, radius, cap, fresh)
    }

    /// [`deposit`](Self::deposit) with an explicit density for the new snow.
    pub fn deposit_dens(&mut self, x: f32, area: f32, radius: f32, cap: f32, dens: f32) -> f32 {
        let n = self.h.len();
        if n == 0 || area <= 0.0 {
            return area.max(0.0);
        }
        let radius = radius.max(self.cell * 0.5);
        let i0 = (((x - radius) / self.cell).floor().max(0.0)) as usize;
        let i1 = ((((x + radius) / self.cell).ceil()) as usize).min(n);
        if i0 >= i1 {
            return area;
        }
        // Tent weights.
        let mut wsum = 0.0;
        for i in i0..i1 {
            let d = (self.cell_center(i) - x).abs();
            wsum += (1.0 - d / (radius + self.cell)).max(0.05);
        }
        let mut overflow = 0.0;
        for i in i0..i1 {
            let d = (self.cell_center(i) - x).abs();
            let w = (1.0 - d / (radius + self.cell)).max(0.05) / wsum;
            let add = area * w / self.cell;
            let nh = self.h[i] + add;
            let stored = if nh > cap {
                overflow += (nh - cap.max(self.h[i])) * self.cell;
                (cap - self.h[i]).max(0.0)
            } else {
                add
            };
            if stored > 0.0 {
                self.d[i] = mix(self.h[i], self.d[i], stored, dens);
                self.h[i] += stored;
            }
        }
        overflow
    }

    /// Lower every cell in [x0, x1) to at most `level`, returning the
    /// removed area.
    pub fn carve_to(&mut self, x0: f32, x1: f32, level: f32) -> f32 {
        let (a, b) = self.range(x0, x1);
        let level = level.max(0.0);
        let mut removed = 0.0;
        for i in a..b {
            if self.h[i] > level {
                removed += self.h[i] - level;
                self.h[i] = level;
            }
        }
        removed * self.cell
    }

    /// Remove up to `per_cell` height from each cell in [x0, x1), never
    /// going below `keep`. Returns removed area.
    pub fn take(&mut self, x0: f32, x1: f32, per_cell: f32, keep: f32) -> f32 {
        let (a, b) = self.range(x0, x1);
        let mut removed = 0.0;
        for i in a..b {
            let avail = (self.h[i] - keep).max(0.0);
            let r = avail.min(per_cell);
            self.h[i] -= r;
            removed += r;
        }
        removed * self.cell
    }

    /// Scale cells in [x0, x1) by `factor` (compaction), returning the
    /// area lost to compression (not returned to the world).
    pub fn compact(&mut self, x0: f32, x1: f32, factor: f32, min_h: f32) -> f32 {
        let (a, b) = self.range(x0, x1);
        let mut lost = 0.0;
        for i in a..b {
            if self.h[i] > min_h {
                let nh = (self.h[i] * factor).max(min_h);
                lost += self.h[i] - nh;
                // Packed snow gets denser.
                self.d[i] = (self.d[i] * self.h[i] / nh.max(1e-3)).clamp(MIN_DENSITY, MAX_DENSITY);
                self.h[i] = nh;
            }
        }
        lost * self.cell
    }

    /// Punch a bowl-shaped crater of half-width `radius` and up to `depth`
    /// into the snow at `x`. The displaced snow keeps its density: the
    /// share `1 - eject` is piled into a rim just outside the bowl and the
    /// rest is returned as `(volume, density)` so the caller can throw it
    /// as spray. Mass is conserved (rim snow that does not fit under `cap`
    /// is added to the ejected share).
    pub fn crater(&mut self, x: f32, radius: f32, depth: f32, eject: f32, cap: f32) -> (f32, f32) {
        let n = self.h.len();
        if n == 0 || depth <= 0.0 || radius <= 0.0 {
            return (0.0, 0.0);
        }
        let (a, b) = self.range(x - radius, x + radius);
        let mut vol = 0.0;
        let mut mass = 0.0;
        for i in a..b {
            let dx = (self.cell_center(i) - x) / radius;
            let bowl = depth * (1.0 - dx * dx).max(0.0);
            let take = bowl.min(self.h[i] * 0.9).max(0.0);
            if take > 0.0 {
                self.h[i] -= take;
                vol += take;
                mass += take * self.d[i];
            }
        }
        if vol <= 0.0 {
            return (0.0, 0.0);
        }
        let dens = (mass / vol).clamp(MIN_DENSITY, MAX_DENSITY);
        let vol = vol * self.cell;
        let rim = vol * (1.0 - eject.clamp(0.0, 1.0));
        let mut out = vol - rim;
        for side in [-1.0f32, 1.0] {
            out += self.deposit_dens(x + side * radius * 1.25, rim * 0.5, radius * 0.45, cap, dens);
        }
        (out, dens)
    }

    /// Area of snow currently in [x0, x1).
    pub fn area_in(&self, x0: f32, x1: f32) -> f32 {
        let (a, b) = self.range(x0, x1);
        self.h[a..b].iter().sum::<f32>() * self.cell
    }

    fn range(&self, x0: f32, x1: f32) -> (usize, usize) {
        let n = self.h.len();
        let a = ((x0 / self.cell).floor().max(0.0) as usize).min(n);
        let b = ((x1 / self.cell).ceil().max(0.0) as usize).min(n);
        (a, b.max(a))
    }

    /// Angle-of-repose relaxation plus light diffusion.
    ///
    /// * `repose` – maximum stable height difference between neighbours.
    /// * `rate` – fraction of the excess moved per call (0..1).
    /// * `diffusion` – smoothing coefficient (0..0.25).
    /// * `walls` – whether the (left, right) ends are walls; otherwise the
    ///   void beyond an end is treated as height 0 and snow above
    ///   `edge_hold` slides off and is reported in [`Shed`].
    pub fn settle(&mut self, repose: f32, rate: f32, diffusion: f32, walls: (bool, bool), edge_hold: f32) -> Shed {
        let n = self.h.len();
        let rep = vec![repose; n];
        self.settle_var(&rep, &[], rate, diffusion, walls, (edge_hold, edge_hold))
    }

    /// Settle with a per-cell angle of repose and mobility, so wet sticky
    /// snow can stand in steep walls while powder slumps and slush flows.
    ///
    /// * `rep[i]` – stable height difference for cell `i`; a pair of cells
    ///   uses the weaker of the two.
    /// * `mob[i]` – optional per-cell multiplier of `rate` (empty = 1).
    /// * `edge_hold` – how much the (left, right) end can overhang before
    ///   it sheds (cornice strength).
    pub fn settle_var(&mut self, rep: &[f32], mob: &[f32], rate: f32, diffusion: f32, walls: (bool, bool), edge_hold: (f32, f32)) -> Shed {
        let n = self.h.len();
        let mut shed = Shed::default();
        if n == 0 {
            return shed;
        }
        let rate = rate.clamp(0.0, 1.0);
        let rep_at = |i: usize| rep.get(i).copied().unwrap_or(1.0);
        let mob_at = |i: usize| if mob.is_empty() { 1.0 } else { mob.get(i).copied().unwrap_or(1.0) };
        self.flip = !self.flip;
        for step in 0..n.saturating_sub(1) {
            let i = if self.flip { step } else { n - 2 - step };
            let j = i + 1;
            let r = rep_at(i).min(rep_at(j));
            let k = (rate * mob_at(i).max(mob_at(j))).min(1.0);
            let d = self.h[i] - self.h[j];
            if d > r {
                self.transfer(i, j, (d - r) * 0.5 * k);
            } else if d < -r {
                self.transfer(j, i, (-d - r) * 0.5 * k);
            }
        }
        // Ends: snow sticks a little (cornice) then slides off.
        if !walls.0 {
            let ex = self.h[0] - (rep_at(0) + edge_hold.0);
            if ex > 0.0 {
                let m = ex * 0.5 * (rate * mob_at(0)).min(1.0);
                self.h[0] -= m;
                shed.left += m * self.cell;
            }
        }
        if !walls.1 {
            let ex = self.h[n - 1] - (rep_at(n - 1) + edge_hold.1);
            if ex > 0.0 {
                let m = ex * 0.5 * (rate * mob_at(n - 1)).min(1.0);
                self.h[n - 1] -= m;
                shed.right += m * self.cell;
            }
        }
        if diffusion > 0.0 && n > 2 {
            // Flux form, so density travels with the snow.
            let k = diffusion.min(0.25);
            self.scratch.resize(n, 0.0);
            self.scratch.copy_from_slice(&self.h);
            for i in 0..n - 1 {
                let f = k * (self.scratch[i] - self.scratch[i + 1]);
                if f > 0.0 {
                    self.transfer(i, i + 1, f);
                } else if f < 0.0 {
                    self.transfer(i + 1, i, -f);
                }
            }
        }
        shed
    }

    /// Uniform melting by `amount` height units. Returns melted area.
    pub fn melt(&mut self, amount: f32) -> f32 {
        if amount <= 0.0 {
            return 0.0;
        }
        let mut m = 0.0;
        for v in self.h.iter_mut() {
            if *v > 0.0 {
                let d = v.min(amount);
                *v -= d;
                m += d;
            }
        }
        m * self.cell
    }

    /// Clamp every cell to `cap`, returning the excess area.
    pub fn enforce_cap(&mut self, cap: f32) -> f32 {
        let mut ex = 0.0;
        for v in self.h.iter_mut() {
            if *v > cap {
                ex += *v - cap;
                *v = cap;
            }
        }
        ex * self.cell
    }

    /// Shift contents by `k` whole cells (positive = to the right).
    /// Returns (area pushed out of the left end, area out of the right end).
    pub fn shift_cells(&mut self, k: i32) -> (f32, f32) {
        let n = self.h.len() as i32;
        if k == 0 || n == 0 {
            return (0.0, 0.0);
        }
        let mut out_l = 0.0;
        let mut out_r = 0.0;
        self.scratch.resize(n as usize, 0.0);
        self.scratch.iter_mut().for_each(|v| *v = 0.0);
        let fresh = self.fresh;
        self.scratch_d.resize(n as usize, fresh);
        self.scratch_d.iter_mut().for_each(|v| *v = fresh);
        for i in 0..n {
            let j = i + k;
            let v = self.h[i as usize];
            if j < 0 {
                out_l += v;
            } else if j >= n {
                out_r += v;
            } else {
                self.scratch[j as usize] = v;
                self.scratch_d[j as usize] = self.d[i as usize];
            }
        }
        std::mem::swap(&mut self.h, &mut self.scratch);
        std::mem::swap(&mut self.d, &mut self.scratch_d);
        (out_l * self.cell, out_r * self.cell)
    }

    /// Resize to `new_width`, keeping snow at the same absolute positions.
    /// `left_delta` is how far the left edge moved (new_x0 - old_x0).
    /// Returns the cells that no longer fit as (old local x, area).
    pub fn resize(&mut self, new_width: f32, left_delta: f32) -> Vec<(f32, f32)> {
        let new_n = ((new_width / self.cell).ceil().max(1.0)) as usize;
        let k = (left_delta / self.cell).round() as i64;
        let old = std::mem::take(&mut self.h);
        let old_d = std::mem::take(&mut self.d);
        let mut nh = vec![0.0f32; new_n];
        let mut nd = vec![self.fresh; new_n];
        let mut lost = Vec::new();
        for (i, v) in old.iter().enumerate() {
            let j = i as i64 - k;
            if j >= 0 && (j as usize) < new_n {
                nh[j as usize] = *v;
                nd[j as usize] = old_d.get(i).copied().unwrap_or(self.fresh);
            } else if *v > 0.01 {
                lost.push(((i as f32 + 0.5) * self.cell, *v * self.cell));
            }
        }
        self.h = nh;
        self.d = nd;
        self.scratch = vec![0.0; new_n];
        self.scratch_d = vec![self.fresh; new_n];
        lost
    }

    /// Contiguous runs of cells with height above `min_h`: (start, end_exclusive).
    pub fn runs(&self, min_h: f32) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        let mut start = None;
        for (i, v) in self.h.iter().enumerate() {
            if *v > min_h {
                if start.is_none() {
                    start = Some(i);
                }
            } else if let Some(s) = start.take() {
                out.push((s, i));
            }
        }
        if let Some(s) = start {
            out.push((s, self.h.len()));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f32, b: f32, eps: f32) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn deposit_conserves_mass() {
        let mut hf = Heightfield::new(400.0, 4.0);
        let mut total = 0.0;
        for i in 0..500 {
            let x = (i * 37 % 400) as f32;
            let of = hf.deposit(x, 3.0, 6.0, 1000.0);
            total += 3.0 - of;
        }
        assert!(approx(hf.volume(), total, 0.01 * total));
    }

    #[test]
    fn deposit_respects_cap() {
        let mut hf = Heightfield::new(40.0, 4.0);
        let of = hf.deposit(20.0, 10_000.0, 8.0, 10.0);
        assert!(hf.max_height() <= 10.0 + 1e-4);
        assert!(of > 0.0);
        assert!(approx(hf.volume() + of, 10_000.0, 1.0));
    }

    #[test]
    fn settle_forms_mound_and_conserves_with_walls() {
        let mut hf = Heightfield::new(200.0, 4.0);
        hf.h[25] = 200.0;
        let v0 = hf.volume();
        for _ in 0..2000 {
            let s = hf.settle(3.0, 0.8, 0.02, (true, true), 0.0);
            assert_eq!(s, Shed::default());
        }
        assert!(approx(hf.volume(), v0, v0 * 1e-4));
        // Slopes bounded by repose (+ small diffusion tolerance).
        for i in 0..hf.len() - 1 {
            assert!((hf.h[i] - hf.h[i + 1]).abs() <= 3.2, "slope too steep at {i}");
        }
        // Peak should remain near the centre.
        let peak = hf.h.iter().enumerate().max_by(|a, b| a.1.partial_cmp(b.1).unwrap()).unwrap().0;
        assert!((20..=30).contains(&peak));
    }

    #[test]
    fn open_edges_shed_snow() {
        let mut hf = Heightfield::new(40.0, 4.0);
        for v in hf.h.iter_mut() {
            *v = 30.0;
        }
        let v0 = hf.volume();
        let mut shed = 0.0;
        for _ in 0..500 {
            let s = hf.settle(2.0, 0.8, 0.0, (false, false), 1.0);
            shed += s.left + s.right;
        }
        assert!(shed > 0.0);
        assert!(approx(hf.volume() + shed, v0, v0 * 1e-3));
        // Edges must be lower than the middle.
        assert!(hf.h[0] < hf.h[5]);
    }

    #[test]
    fn shift_reports_lost_snow() {
        let mut hf = Heightfield::new(40.0, 4.0);
        hf.h[9] = 5.0;
        hf.h[0] = 2.0;
        let (l, r) = hf.shift_cells(1);
        assert_eq!(l, 0.0);
        assert!(approx(r, 20.0, 1e-4));
        assert_eq!(hf.h[1], 2.0);
        let (l, _) = hf.shift_cells(-3);
        assert!(approx(l, 8.0, 1e-4));
    }

    #[test]
    fn resize_keeps_absolute_positions() {
        let mut hf = Heightfield::new(40.0, 4.0);
        hf.h[5] = 7.0;
        hf.h[0] = 1.0;
        // Left edge moves right by 8 units, width shrinks to 32.
        let lost = hf.resize(32.0, 8.0);
        assert_eq!(hf.len(), 8);
        assert_eq!(hf.h[3], 7.0);
        assert_eq!(lost.len(), 1);
        assert!(approx(lost[0].1, 4.0, 1e-4));
    }

    #[test]
    fn density_travels_with_snow_and_mass_is_kept() {
        let mut hf = Heightfield::new(200.0, 4.0);
        hf.fresh = 0.1;
        hf.deposit(40.0, 400.0, 8.0, 1000.0);
        hf.deposit_dens(160.0, 400.0, 8.0, 1000.0, 0.5);
        let m0 = hf.mass();
        let v0 = hf.volume();
        // The wet half is cohesive.
        let mut rep = vec![2.0; hf.len()];
        for r in rep.iter_mut().skip(25) {
            *r = 5.0;
        }
        for _ in 0..3000 {
            hf.settle_var(&rep, &[], 0.6, 0.02, (true, true), (0.0, 0.0));
        }
        assert!(approx(hf.mass(), m0, m0 * 1e-3), "mass {} vs {}", hf.mass(), m0);
        assert!(approx(hf.volume(), v0, v0 * 1e-3));
        // Powder stays light on the left, wet snow heavy on the right.
        assert!(hf.d[5] < 0.2 && hf.d[45] > 0.4, "{} {}", hf.d[5], hf.d[45]);
        // Cohesive snow stands steeper.
        let steep = |a: usize, b: usize| (a..b).map(|i| (hf.h[i] - hf.h[i + 1]).abs()).fold(0.0, f32::max);
        assert!(steep(27, 48) > steep(0, 22), "{} {}", steep(27, 48), steep(0, 22));
    }

    #[test]
    fn densify_keeps_mass() {
        let mut hf = Heightfield::new(40.0, 4.0);
        hf.fresh = 0.1;
        hf.deposit(20.0, 200.0, 20.0, 1000.0);
        let m0 = hf.mass();
        for i in 0..hf.len() {
            hf.densify(i, 0.4);
        }
        assert!(approx(hf.mass(), m0, m0 * 1e-4));
        assert!(hf.volume() < 200.0 * 0.3);
    }

    #[test]
    fn crater_conserves_mass_and_builds_a_rim() {
        let mut hf = Heightfield::new(200.0, 4.0);
        hf.h.iter_mut().for_each(|v| *v = 20.0);
        hf.d.iter_mut().for_each(|d| *d = 0.1);
        let m0 = hf.mass();
        let (vol, dens) = hf.crater(100.0, 12.0, 10.0, 0.4, 1000.0);
        assert!(vol > 0.0 && (dens - 0.1).abs() < 1e-4);
        // The thrown share plus what stayed is all the snow there was.
        assert!(approx(hf.mass() + vol * dens, m0, m0 * 1e-4), "{} + {} vs {m0}", hf.mass(), vol * dens);
        let centre = hf.height_at(100.0);
        let rim = hf.height_at(100.0 + 15.0).max(hf.height_at(100.0 - 15.0));
        assert!(centre < 14.0 && rim > 20.0, "bowl {centre}, rim {rim}");
    }

    #[test]
    fn carve_and_take() {
        let mut hf = Heightfield::new(40.0, 4.0);
        hf.h.iter_mut().for_each(|v| *v = 10.0);
        let r = hf.carve_to(0.0, 8.0, 4.0);
        assert!(approx(r, 2.0 * 6.0 * 4.0, 1e-3));
        let t = hf.take(8.0, 16.0, 3.0, 0.0);
        assert!(approx(t, 2.0 * 3.0 * 4.0, 1e-3));
        assert_eq!(hf.runs(0.5).len(), 1);
    }
}
