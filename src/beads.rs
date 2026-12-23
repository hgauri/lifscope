//! Round particles: finding them by their outlines (a gradient Hough transform), following them through time,
//! and measuring them where they are. A pixel (column, row) has its centre at (column + 0.5, row + 0.5).
use crate::cover;
use crate::data::SeriesRef;
use crate::lif::Pixel;
use rayon::prelude::*;
use std::f64::consts::TAU;

/// One plane as numbers.
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub v: Vec<f32>,
}

pub fn image(s: &SeriesRef, ch: usize, k: usize, t: usize) -> Image {
    let series = s.get();
    let (w, h) = series.size_px();
    let raw = series.plane(&s.file.map, ch, k, t);
    let v = match series.pixel(ch) {
        Pixel::U8 => raw.iter().map(|v| *v as f32).collect(),
        Pixel::U16 => raw.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]]) as f32).collect(),
        Pixel::F32 => raw.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).map(|v| if v.is_finite() { v } else { 0.0 }).collect(),
    };
    Image { w, h, v }
}

/// One plane for measuring: NaN where nothing was recorded, infinite where the file is damaged.
fn measurable(s: &SeriesRef, ch: usize, k: usize, t: usize) -> Image {
    let mut a = image(s, ch, k, t);
    if let Some(m) = s.get().plane_and_marks(&s.file.map, ch, k, t).1 {
        a.v.iter_mut().zip(m).for_each(|(v, m)| match m {
            cover::GAP => *v = f32::NAN,
            cover::DAMAGED => *v = f32::INFINITY,
            _ => {}
        });
    }
    a
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle {
    pub x: f64,
    pub y: f64,
    pub r: f64,
    /// Share of the outline that shows an edge.
    pub score: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Search {
    /// Smallest and largest radius in pixels; without it the typical size is found first.
    pub radii: Option<(f64, f64)>,
    /// Share of a circle's outline that must show an edge.
    pub coverage: f64,
    /// Also those cut by the edge of the image.
    pub cut: bool,
}

impl Default for Search {
    fn default() -> Self {
        Search { radii: None, coverage: 0.45, cut: false }
    }
}

const LOCAL: f64 = 0.05;
const EDGES: f64 = 0.15;

fn blur(a: &Image, sigma: f64) -> Image {
    let (w, h) = (a.w, a.h);
    if sigma <= 0.0 {
        return Image { w, h, v: a.v.clone() };
    }
    let r = ((3.0 * sigma + 0.5) as usize).max(1);
    let mut k: Vec<f32> = (0..=2 * r).map(|i| (-0.5 * ((i as f32 - r as f32) / sigma as f32).powi(2)).exp()).collect();
    let sum: f32 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= sum);
    let mut mid = vec![0f32; w * h];
    for (y, out) in mid.chunks_exact_mut(w).enumerate() {
        for (i, g) in k.iter().enumerate() {
            let yy = (y + i).saturating_sub(r).min(h - 1);
            out.iter_mut().zip(&a.v[yy * w..(yy + 1) * w]).for_each(|(o, v)| *o += g * v);
        }
    }
    let mut v = vec![0f32; w * h];
    let mut row = vec![0f32; w + 2 * r];
    for (out, src) in v.chunks_exact_mut(w).zip(mid.chunks_exact(w)) {
        row[..r].fill(src[0]);
        row[r..r + w].copy_from_slice(src);
        row[r + w..].fill(src[w - 1]);
        for (i, g) in k.iter().enumerate() {
            out.iter_mut().zip(&row[i..i + w]).for_each(|(o, v)| *o += g * v);
        }
    }
    Image { w, h, v }
}

/// A wide blur, made on a reduced copy and spread out again: the result is smooth anyway.
fn blur_wide(a: &Image, sigma: f64) -> Image {
    let f = (sigma / 6.0).floor() as usize;
    if f < 2 {
        return blur(a, sigma);
    }
    let (w, h) = (a.w, a.h);
    let (sw, sh) = (w.div_ceil(f), h.div_ceil(f));
    let mut small = vec![0f32; sw * sh];
    for (i, o) in small.iter_mut().enumerate() {
        let (x0, y0) = (i % sw * f, i / sw * f);
        let sum: f32 = (0..f * f).map(|j| a.v[(y0 + j / f).min(h - 1) * w + (x0 + j % f).min(w - 1)]).sum();
        *o = sum / (f * f) as f32;
    }
    let small = blur(&Image { w: sw, h: sh, v: small }, sigma / f as f64);
    let place = |i: usize, n: usize| {
        let p = (i as f64 + 0.5) / f as f64 - 0.5;
        let a = (p.floor().max(0.0) as usize).min(n - 1);
        (a, (a + 1).min(n - 1), (p - a as f64).clamp(0.0, 1.0) as f32)
    };
    let xs: Vec<_> = (0..w).map(|x| place(x, sw)).collect();
    let mut v = vec![0f32; w * h];
    for (y, out) in v.chunks_exact_mut(w).enumerate() {
        let (y0, y1, fy) = place(y, sh);
        let (a, b) = (&small.v[y0 * sw..(y0 + 1) * sw], &small.v[y1 * sw..(y1 + 1) * sw]);
        for (o, (x0, x1, fx)) in out.iter_mut().zip(&xs) {
            *o = (a[*x0] * (1.0 - fx) + a[*x1] * fx) * (1.0 - fy) + (b[*x0] * (1.0 - fx) + b[*x1] * fx) * fy;
        }
    }
    Image { w, h, v }
}

/// The value below which a share of all values lies, between the two nearest ones.
pub(crate) fn quantile(v: &[f32], q: f64) -> f64 {
    let mut v = v.to_vec();
    let at = (v.len() - 1) as f64 * q;
    let i = at as usize;
    let (_, a, rest) = v.select_nth_unstable_by(i, f32::total_cmp);
    let a = *a as f64;
    let b = rest.iter().copied().min_by(f32::total_cmp).map_or(a, |b| b as f64);
    a + (b - a) * (at - i as f64)
}

pub(crate) fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return f64::NAN;
    }
    v.sort_by(f64::total_cmp);
    let m = v.len() / 2;
    if v.len() % 2 == 1 { v[m] } else { (v[m - 1] + v[m]) / 2.0 }
}

/// Gradient of the smoothed image, divided by its local average so that a faint rim counts nearly as much as a strong one,
/// and the pixels that count as edges.
struct Edges {
    w: usize,
    h: usize,
    gx: Vec<f32>,
    gy: Vec<f32>,
    mag: Vec<f32>,
    edge: Vec<bool>,
}

fn edges(a: &Image, sigma: f64) -> Edges {
    let (w, h) = (a.w, a.h);
    let b = blur(a, sigma);
    let at = |x: usize, y: usize| b.v[y * w + x];
    let slope = |i: usize, n: usize, v: &dyn Fn(usize) -> f32| {
        if n < 2 {
            0.0
        } else if i == 0 {
            v(1) - v(0)
        } else if i == n - 1 {
            v(n - 1) - v(n - 2)
        } else {
            (v(i + 1) - v(i - 1)) / 2.0
        }
    };
    let mut gx: Vec<f32> = (0..w * h).map(|i| slope(i % w, w, &|x| at(x, i / w))).collect();
    let mut gy: Vec<f32> = (0..w * h).map(|i| slope(i / w, h, &|y| at(i % w, y))).collect();
    let mut mag: Vec<f32> = gx.iter().zip(&gy).map(|(a, b)| a.hypot(*b)).collect();
    let floor = LOCAL * quantile(&mag, 0.95);
    let mean = blur_wide(&Image { w, h, v: mag.clone() }, 0.07 * w.min(h) as f64);
    for i in 0..w * h {
        let k = mean.v[i] + floor as f32 + 1e-9;
        gx[i] /= k;
        gy[i] /= k;
        mag[i] /= k;
    }
    let top = mag.iter().copied().fold(0f32, f32::max) as f64;
    let least = quantile(&mag, 1.0 - EDGES).max(1e-6 * top + 1e-12);
    let edge = mag.iter().map(|m| *m as f64 >= least).collect();
    Edges { w, h, gx, gy, mag, edge }
}

const ANGLES: usize = 72;

fn directions(n: usize) -> Vec<(f64, f64)> {
    (0..n).map(|i| (TAU * i as f64 / n as f64).sin_cos()).map(|(s, c)| (c, s)).collect()
}

impl Edges {
    fn pixel(&self, x: f64, y: f64) -> Option<usize> {
        let (x, y) = ((x - 0.5).round_ties_even(), (y - 0.5).round_ties_even());
        (x >= 0.0 && y >= 0.0 && x < self.w as f64 && y < self.h as f64).then(|| y as usize * self.w + x as usize)
    }

    /// Share of the outline with an edge that points along the radius, within 2 pixels, and the share inside the image.
    fn coverage(&self, dirs: &[(f64, f64)], [x, y, r]: [f64; 3]) -> (f64, f64) {
        let (mut sum, mut inside) = (0f64, 0usize);
        for (c, s) in dirs {
            let (mut best, mut seen) = (0f64, false);
            for d in -2..=2 {
                let rad = r + d as f64;
                let Some(i) = self.pixel(x + rad * c, y + rad * s) else { continue };
                seen = true;
                if self.edge[i] {
                    let dot = (self.gx[i] as f64 * c + self.gy[i] as f64 * s).abs() / (self.mag[i] as f64).max(1e-9);
                    if dot >= 0.7 {
                        best = best.max(1.0 - 0.3 * (d as f64).abs());
                    }
                }
            }
            sum += best;
            inside += usize::from(seen);
        }
        (if inside > 0 { sum / inside as f64 } else { 0.0 }, inside as f64 / dirs.len() as f64)
    }

    /// Moves a circle to the best place nearby.
    fn polish(&self, dirs: &[(f64, f64)], mut c: [f64; 3], steps: &[f64], rounds: usize, moves: &[[f64; 3]]) -> ([f64; 3], f64) {
        let mut best = self.coverage(dirs, c).0;
        for st in steps {
            for _ in 0..rounds {
                let mut better = false;
                for m in moves {
                    let t = [c[0] + m[0] * st, c[1] + m[1] * st, c[2] + m[2] * st];
                    let v = self.coverage(dirs, t).0;
                    if v > best + 1e-9 {
                        (c, best, better) = (t, v, true);
                    }
                }
                if !better {
                    break;
                }
            }
        }
        (c, best)
    }

    /// How much better the outline scores than circles 4 pixels inside and outside it.
    fn contrast(&self, dirs: &[(f64, f64)], [x, y, r]: [f64; 3], cov: f64) -> f64 {
        cov - 0.5 * (self.coverage(dirs, [x, y, (r - 4.0).max(1.0)]).0 + self.coverage(dirs, [x, y, r + 4.0]).0)
    }

    /// Share of the inside that is edge: a bead is plain inside, a circle around several beads is not.
    fn inner(&self, [x, y, r]: [f64; 3]) -> f64 {
        let mut n = 0;
        for shell in 0..8 {
            let rad = r * (shell as f64 + 0.5) / 8.0 * 0.85;
            for (c, s) in directions(36) {
                let px = (x + rad * c - 0.5).round_ties_even().clamp(0.0, self.w as f64 - 1.0) as usize;
                let py = (y + rad * s - 0.5).round_ties_even().clamp(0.0, self.h as f64 - 1.0) as usize;
                n += usize::from(self.edge[py * self.w + px]);
            }
        }
        n as f64 / 288.0
    }

    /// Every edge pixel votes for the centres one radius away along its gradient, both ways. The best radius for every centre.
    fn votes(&self, radii: &[f64]) -> (Vec<f32>, Vec<u16>) {
        let top = self.edge.iter().zip(&self.mag).filter(|e| *e.0).map(|e| *e.1).fold(0f32, f32::max);
        let voters: Vec<[f64; 5]> = (0..self.edge.len())
            .filter(|i| self.edge[*i])
            .map(|i| {
                let m = self.mag[i] as f64;
                [(i % self.w) as f64 + 0.5, (i / self.w) as f64 + 0.5, self.gx[i] as f64 / m, self.gy[i] as f64 / m, (m / top as f64).sqrt()]
            })
            .collect();
        let one = |r: f64| {
            let mut acc = vec![0f64; self.w * self.h];
            for v in &voters {
                for s in [r, -r] {
                    if let Some(i) = self.pixel(v[0] + s * v[2], v[1] + s * v[3]) {
                        acc[i] += v[4];
                    }
                }
            }
            let mut b = blur(&Image { w: self.w, h: self.h, v: acc.iter().map(|v| *v as f32).collect() }, 1.2);
            b.v.iter_mut().for_each(|v| *v /= r.max(1.0) as f32);
            b.v
        };
        let mut best = vec![f32::MIN; self.w * self.h];
        let mut which = vec![0u16; self.w * self.h];
        // a few radii at a time, so that a large image does not fill the memory
        for (g, part) in radii.chunks(8).enumerate() {
            let maps: Vec<Vec<f32>> = part.par_iter().map(|r| one(*r)).collect();
            for (j, m) in maps.iter().enumerate() {
                for i in 0..m.len() {
                    if m[i] > best[i] {
                        (best[i], which[i]) = (m[i], (g * 8 + j) as u16);
                    }
                }
            }
        }
        (best, which)
    }

    /// The strongest centres, each with its best radius, no two right next to each other: score, x, y, r.
    fn peaks(&self, radii: &[f64], most: usize, apart: usize) -> Vec<[f64; 4]> {
        let (score, which) = self.votes(radii);
        let mut order: Vec<usize> = (0..score.len()).collect();
        let n = (most * 40).min(order.len());
        let by = |a: &usize, b: &usize| score[*b].total_cmp(&score[*a]).then(b.cmp(a));
        if n < order.len() {
            order.select_nth_unstable_by(n, by);
            order.truncate(n);
        }
        order.sort_by(by);
        let mut taken = vec![false; score.len()];
        let mut out = vec![];
        for i in order {
            if taken[i] {
                continue;
            }
            let (x, y) = (i % self.w, i / self.w);
            for yy in y.saturating_sub(apart)..(y + apart + 1).min(self.h) {
                taken[yy * self.w + x.saturating_sub(apart)..yy * self.w + (x + apart + 1).min(self.w)].fill(true);
            }
            out.push([score[i] as f64, x as f64 + 0.5, y as f64 + 0.5, radii[which[i] as usize]]);
            if out.len() >= most {
                break;
            }
        }
        out
    }
}

fn moves(keep: impl Fn(&[f64; 3]) -> bool) -> Vec<[f64; 3]> {
    let mut out = vec![];
    for x in [-1.0, 0.0, 1.0] {
        for y in [-1.0, 0.0, 1.0] {
            for r in [-1.0, 0.0, 1.0] {
                let m = [x, y, r];
                if m != [0.0; 3] && keep(&m) {
                    out.push(m);
                }
            }
        }
    }
    out
}

/// Round particles of an image, the clearest first. They may touch but not overlap.
pub fn detect(a: &Image, how: &Search) -> Vec<Circle> {
    let (w, h) = (a.w, a.h);
    let (lo, hi) = a.v.iter().fold((f32::MAX, f32::MIN), |(l, t), v| (l.min(*v), t.max(*v)));
    if hi <= lo || w.min(h) < 8 {
        return vec![];
    }
    let side = w.min(h) as f64;
    let mut maps = edges(a, 2.0);
    let (rmin, rmax) = match how.radii {
        Some((a, b)) => (a.min(b).max(1.0), a.max(b).max(2.0)),
        None => {
            // from 2.5 % of the image on: dust and noise are not particles
            let (from, to, step) = ((0.025 * side).floor().max(4.0), (0.28 * side).floor() + 1.0, (0.006 * side).floor().max(2.0));
            let radii: Vec<f64> = (0..).map(|i| from + i as f64 * step).take_while(|r| *r < to).collect();
            let top = maps.peaks(&radii, 25, 2);
            let Some(best) = top.first().map(|p| p[0]) else { return vec![] };
            let mid = median(top.iter().filter(|p| p[0] >= 0.5 * best).map(|p| p[3]).collect());
            (0.7 * mid, 1.35 * mid)
        }
    };
    let sigma = (0.08 * 0.5 * (rmin + rmax)).clamp(1.0, 2.5);
    if (sigma - 2.0).abs() > 0.2 {
        maps = edges(a, sigma);
    }
    let n = (((rmax - rmin) / 0.5) as usize + 1).clamp(5, 40);
    let radii: Vec<f64> = (0..n).map(|i| rmin + (rmax - rmin) * i as f64 / (n - 1) as f64).collect();
    let cut = |c: &[f64; 3]| {
        let ([x, y, r], (w, h)) = (c, (w as f64, h as f64));
        x - r < -0.15 * r || y - r < -0.15 * r || x + r > w + 0.15 * r || y + r > h + 0.15 * r
    };
    let dirs = directions(ANGLES);
    let all = moves(|_| true);
    let mut found: Vec<Circle> = maps
        .peaks(&radii, 900, ((rmin * 0.15) as usize).max(2))
        .into_par_iter()
        .map(|p| [p[1], p[2], p[3]])
        .filter(|c| how.cut || !cut(c))
        .filter(|c| maps.coverage(&dirs, *c).0 >= 0.6 * how.coverage)
        .filter_map(|c| {
            let (mut c, cov) = maps.polish(&dirs, c, &[3.0, 1.0], 3, &all);
            // a thick rim has two edges: the outer one is the boundary
            let r = c[2];
            for i in 1..=8 {
                let out = r + 0.5 * i as f64;
                if maps.coverage(&dirs, [c[0], c[1], out]).0 >= 0.9 * cov {
                    c[2] = out;
                }
            }
            let good = cov >= how.coverage
                && maps.coverage(&dirs, c).1 >= 0.5
                && maps.contrast(&dirs, c, cov) >= 0.1
                && maps.inner(c) <= 0.15
                && c[2] >= rmin * 0.85
                && c[2] <= rmax * 1.15
                && (how.cut || !cut(&c));
            good.then_some(Circle { x: c[0], y: c[1], r: c[2], score: cov })
        })
        .collect();
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Circle> = vec![];
    for c in found {
        if kept.iter().all(|k| (c.x - k.x).hypot(c.y - k.y) >= 0.9 * (c.r + k.r)) {
            kept.push(c);
        }
    }
    if kept.len() >= 5 {
        // particles of one kind have one size
        let mid = median(kept.iter().take((kept.len() / 2).max(5)).map(|c| c.r).collect());
        kept.retain(|c| (c.r / mid - 1.0).abs() <= 0.15);
    }
    kept
}

/// Numbered from the top left, row by row.
pub fn reading_order(v: &mut Vec<Circle>) {
    v.sort_by(|a, b| a.y.total_cmp(&b.y));
    let r = median(v.iter().map(|c| c.r).collect());
    let mut rows: Vec<Vec<Circle>> = vec![];
    for c in v.drain(..) {
        match rows.last_mut() {
            // still level with the middle of the row
            Some(row) if c.y - row.iter().map(|c| c.y).sum::<f64>() / row.len() as f64 <= r => row.push(c),
            _ => rows.push(vec![c]),
        }
    }
    for mut row in rows {
        row.sort_by(|a, b| a.x.total_cmp(&b.x));
        v.append(&mut row);
    }
}

/// Where a particle is in every frame: x, y, r, or nothing where it could not be followed.
pub type Track = Vec<Option<[f64; 3]>>;

/// Follows particles found in frame `t0` forward and backward. A track ends for good when the outline is lost, the particle
/// moves by more than 0.6 of its radius in one frame, its radius changes by more than a quarter, or it runs into another track:
/// taking up the nearest outline later would put a different particle under the same name.
/// `step` is told after every frame and stops the work by answering false.
pub fn track(frame: impl Fn(usize) -> Image + Sync, n: usize, found: &[Circle], t0: usize, step: impl Fn() -> bool + Sync) -> Option<Vec<Track>> {
    let mut start: Vec<[f64; 3]> = found.iter().map(|c| [c.x, c.y, c.r]).collect();
    if start.is_empty() {
        return Some(vec![]);
    }
    let sigma = (0.08 * median(start.iter().map(|c| c[2]).collect())).clamp(1.0, 2.5);
    let dirs = directions(ANGLES);
    let (place, size, both) = (moves(|m| m[2] == 0.0 && m[0].abs() + m[1].abs() == 1.0), moves(|m| m[0] == 0.0 && m[1] == 0.0), moves(|m| m.iter().map(|v| v.abs()).sum::<f64>() == 1.0));
    // the radius of the first frame by the score used in all the others, so that it does not jump there
    let maps = edges(&frame(t0), sigma);
    start.par_iter_mut().for_each(|c| {
        let r = maps.polish(&dirs, *c, &[1.0, 0.5], 4, &size).0[2];
        if (r / c[2] - 1.0).abs() <= 0.25 {
            c[2] = r;
        }
    });
    let walk = |frames: Vec<usize>| -> Option<Vec<(usize, Vec<Option<[f64; 3]>>)>> {
        let mut now: Vec<Option<[f64; 3]>> = start.iter().copied().map(Some).collect();
        let mut out = vec![];
        for t in frames {
            if !step() {
                return None;
            }
            if now.iter().all(Option::is_none) {
                continue;
            }
            let maps = edges(&frame(t), sigma);
            let mut next: Vec<Option<([f64; 3], f64)>> = now
                .par_iter()
                .enumerate()
                .map(|(i, was)| {
                    let was = (*was)?;
                    let (c, _) = maps.polish(&dirs, was, &[4.0, 2.0, 0.7], 5, &place);
                    let (c, cov) = maps.polish(&dirs, c, &[1.0, 0.5], 4, &both);
                    let r0 = start[i][2];
                    let good = cov >= (0.6 * found[i].score).max(0.3)
                        && maps.contrast(&dirs, c, cov) >= 0.05
                        && (c[0] - was[0]).hypot(c[1] - was[1]) <= 0.6 * r0
                        && (c[2] / r0 - 1.0).abs() <= 0.25;
                    good.then_some((c, cov))
                })
                .collect();
            for a in 0..next.len() {
                for b in a + 1..next.len() {
                    if let (Some((p, u)), Some((q, v))) = (next[a], next[b])
                        && (p[0] - q[0]).hypot(p[1] - q[1]) < 0.7 * (p[2] + q[2]) {
                            next[if u < v { a } else { b }] = None;
                        }
                }
            }
            now = next.into_iter().map(|c| c.map(|c| c.0)).collect();
            out.push((t, now.clone()));
        }
        Some(out)
    };
    let (ahead, back) = rayon::join(|| walk((t0 + 1..n).collect()), || walk((0..t0).rev().collect()));
    let mut tracks = vec![vec![None; n]; start.len()];
    for (i, t) in tracks.iter_mut().enumerate() {
        t[t0] = Some(start[i]);
    }
    for (t, at) in ahead?.into_iter().chain(back?) {
        for (track, c) in tracks.iter_mut().zip(at) {
            track[t] = c;
        }
    }
    Some(tracks)
}

/// The particles of a series: where they were found and, once followed, where they are in every frame.
#[derive(Clone, Debug)]
pub struct Beads {
    pub ch: usize,
    /// The plane and time point they were found in.
    pub k: usize,
    pub t: usize,
    pub found: Vec<Circle>,
    pub tracks: Option<Vec<Track>>,
}

impl Beads {
    pub fn at(&self, i: usize, k: usize) -> Option<[f64; 3]> {
        match &self.tracks {
            Some(t) => t[i][k],
            None => Some([self.found[i].x, self.found[i].y, self.found[i].r]),
        }
    }

    /// Radius for a frame. Where the bead was not followed it is the median of the other frames, and the answer says so.
    pub fn radius(&self, i: usize, k: usize) -> (f64, bool) {
        if let Some(c) = self.at(i, k) {
            return (c[2], true);
        }
        let known: Vec<f64> = self.tracks.iter().flat_map(|t| t[i].iter().flatten().map(|c| c[2])).collect();
        (if known.is_empty() { self.found[i].r } else { median(known) }, false)
    }

    /// Share of the frames in which the bead was followed.
    pub fn followed(&self, i: usize, frames: std::ops::RangeInclusive<usize>) -> Option<f64> {
        let t = self.tracks.as_ref()?;
        Some(t[i][frames.clone()].iter().flatten().count() as f64 / frames.count() as f64)
    }
}

/// Mean and SD of the pixels whose centres lie inside a circle.
pub fn disc(a: &Image, [x, y, r]: [f64; 3]) -> (f64, f64) {
    let (mut n, mut s, mut s2) = (0f64, 0f64, 0f64);
    for py in ((y - r).floor().max(0.0) as usize)..((y + r).ceil().max(0.0) as usize + 1).min(a.h) {
        for px in ((x - r).floor().max(0.0) as usize)..((x + r).ceil().max(0.0) as usize + 1).min(a.w) {
            if (px as f64 + 0.5 - x).powi(2) + (py as f64 + 0.5 - y).powi(2) <= r * r {
                let v = a.v[py * a.w + px] as f64;
                if v.is_nan() {
                    continue;
                }
                n += 1.0;
                s += v;
                s2 += v * v;
            }
        }
    }
    if n == 0.0 || s.is_infinite() {
        return (f64::NAN, f64::NAN);
    }
    let mean = s / n;
    (mean, (s2 / n - mean * mean).max(0.0).sqrt())
}

/// Mean intensity in rings of equal width around a centre, out to `far` pixels; NaN for a ring without a pixel.
pub fn rings(a: &Image, (x, y): (f64, f64), far: f64, n: usize) -> Vec<f64> {
    let (mut sum, mut count) = (vec![0f64; n], vec![0f64; n]);
    for py in ((y - far).floor().max(0.0) as usize)..((y + far).ceil().max(0.0) as usize + 1).min(a.h) {
        for px in ((x - far).floor().max(0.0) as usize)..((x + far).ceil().max(0.0) as usize + 1).min(a.w) {
            let d = (px as f64 + 0.5 - x).hypot(py as f64 + 0.5 - y);
            let k = (d / far * n as f64) as usize;
            let v = a.v[py * a.w + px] as f64;
            if k < n && !v.is_nan() {
                sum[k] += v;
                count[k] += 1.0;
            }
        }
    }
    sum.iter().zip(&count).map(|(s, c)| if *c > 0.0 && s.is_finite() { s / c } else { f64::NAN }).collect()
}

/// What was measured in every bead and plane of one channel.
pub struct Measured {
    /// By bead, then by plane; NaN where the bead was not followed.
    pub mean: Vec<Vec<f64>>,
    pub sd: Vec<Vec<f64>>,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Rings {
    pub n: usize,
    /// How far out, in bead radii.
    pub far: f64,
}

impl Rings {
    /// The middle of every ring in bead radii.
    pub fn axis(&self) -> Vec<f64> {
        (0..self.n).map(|i| (i as f64 + 0.5) / self.n as f64 * self.far).collect()
    }
}

/// Mean and SD inside `share` of every bead's radius, in every plane of a channel.
pub fn measure(s: &SeriesRef, b: &Beads, ch: usize, share: f64) -> Measured {
    let planes: Vec<Vec<(f64, f64)>> = (0..s.get().planes())
        .into_par_iter()
        .map(|k| {
            let a = measurable(s, ch, k, b.t);
            (0..b.found.len()).map(|i| b.at(i, k).map_or((f64::NAN, f64::NAN), |[x, y, r]| disc(&a, [x, y, r * share]))).collect()
        })
        .collect();
    let by = |f: &dyn Fn(&(f64, f64)) -> f64| (0..b.found.len()).map(|i| planes.iter().map(|p| f(&p[i])).collect()).collect();
    Measured { mean: by(&|v| v.0), sd: by(&|v| v.1) }
}

/// The radial profile of every bead in every plane: by bead, plane and ring.
pub fn radial(s: &SeriesRef, b: &Beads, ch: usize, how: Rings) -> Vec<Vec<Vec<f64>>> {
    let planes: Vec<Vec<Vec<f64>>> = (0..s.get().planes())
        .into_par_iter()
        .map(|k| {
            let a = measurable(s, ch, k, b.t);
            (0..b.found.len()).map(|i| b.at(i, k).map_or(vec![f64::NAN; how.n], |[x, y, r]| rings(&a, (x, y), how.far * r, how.n))).collect()
        })
        .collect();
    (0..b.found.len()).map(|i| planes.iter().map(|p| p[i].clone()).collect()).collect()
}
