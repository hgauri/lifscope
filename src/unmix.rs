//! Linear unmixing of a lambda scan: how much of every reference spectrum each pixel holds, and ways to find or judge references.
use crate::beads::quantile;
use crate::data::{Roi, SeriesRef};
use crate::math::interp;
use rayon::prelude::*;
use std::collections::HashMap;

/// A lambda scan in memory: for every wavelength one image.
pub struct Scan {
    pub w: usize,
    pub h: usize,
    pub xs: Vec<f64>,
    pub planes: Vec<Vec<f32>>,
    /// Pixels that some image does not hold, because they were never recorded or are damaged. Empty if there are none.
    pub lost: Vec<bool>,
}

pub fn scan(s: &SeriesRef, ch: usize, t: usize) -> Scan {
    let (w, h) = s.get().size_px();
    let planes = (0..s.get().planes()).into_par_iter().map(|k| crate::beads::image(s, ch, k, t).v).collect();
    let mut lost = vec![];
    for k in 0..s.get().planes() {
        if let Some(m) = s.get().plane_and_marks(&s.file.map, ch, k, t).1 {
            lost.resize(w * h, false);
            lost.iter_mut().zip(m).for_each(|(l, m)| *l |= m != crate::cover::RECORDED);
        }
    }
    Scan { w, h, xs: s.get().axis_values(), planes, lost }
}

impl Scan {
    pub fn pixels(&self) -> usize {
        self.w * self.h
    }

    fn whole(&self, p: usize) -> bool {
        !self.lost.get(p).is_some_and(|l| *l)
    }

    pub fn total(&self) -> Vec<f64> {
        (0..self.pixels()).into_par_iter().map(|p| self.planes.iter().map(|q| q[p] as f64).sum()).collect()
    }

    /// Mean spectrum of the 3 × 3 pixels around a point.
    pub fn around(&self, x: usize, y: usize) -> Vec<f64> {
        let (xs, ys) = (x.saturating_sub(1)..(x + 2).min(self.w), y.saturating_sub(1)..(y + 2).min(self.h));
        let n = (xs.len() * ys.len()) as f64;
        self.planes.iter().map(|p| ys.clone().flat_map(|y| xs.clone().map(move |x| p[y * self.w + x] as f64)).sum::<f64>() / n).collect()
    }
}

/// A reference on the wavelengths of a scan, 0 outside its own range. With the width of the detection band given, one that is
/// sampled more finely than that is averaged over the band that starts at each wavelength.
pub fn resample(xs: &[f64], rx: &[f64], ry: &[f64], width: Option<f64>) -> Vec<f64> {
    if let Some(wide) = width.filter(|w| *w > 0.0 && rx.len() > 2)
        && crate::beads::median(rx.windows(2).map(|w| w[1] - w[0]).collect()) < 0.8 * wide {
            let mut sum = vec![0.0];
            for i in 1..rx.len() {
                sum.push(sum[i - 1] + 0.5 * (ry[i] + ry[i - 1]) * (rx[i] - rx[i - 1]));
            }
            let at = |v: f64| if v <= rx[0] { 0.0 } else { interp(v, rx, &sum).unwrap_or(sum[sum.len() - 1]) };
            return xs.iter().map(|x| (at(x + wide) - at(*x)) / wide).collect();
        }
    xs.iter().map(|x| interp(*x, rx, ry).unwrap_or(0.0)).collect()
}

/// Scaled to a highest value of 1.
pub fn unit_peak(y: &[f64]) -> Vec<f64> {
    let top = y.iter().fold(0.0f64, |a, v| a.max(v.abs()));
    y.iter().map(|v| if top > 0.0 { v / top } else { *v }).collect()
}

/// Eigenvalues, largest first, and eigenvectors (as rows) of a symmetric n × n matrix, by Jacobi rotations.
pub fn eigen(a: &[f64], n: usize) -> (Vec<f64>, Vec<Vec<f64>>) {
    let mut a = a.to_vec();
    let mut v: Vec<Vec<f64>> = (0..n).map(|i| (0..n).map(|j| f64::from(i == j)).collect()).collect();
    let size: f64 = a.iter().map(|x| x * x).sum();
    for _ in 0..60 {
        let off: f64 = (0..n).flat_map(|i| (0..i).map(move |j| (i, j))).map(|(i, j)| a[i * n + j].powi(2)).sum();
        if off <= 1e-26 * size {
            break;
        }
        for p in 0..n {
            for q in p + 1..n {
                let g = a[p * n + q];
                if g == 0.0 {
                    continue;
                }
                let theta = (a[q * n + q] - a[p * n + p]) / (2.0 * g);
                let t = if theta >= 0.0 { 1.0 } else { -1.0 } / (theta.abs() + (theta * theta + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..n {
                    let (x, y) = (a[k * n + p], a[k * n + q]);
                    (a[k * n + p], a[k * n + q]) = (c * x - s * y, s * x + c * y);
                }
                for k in 0..n {
                    let (x, y) = (a[p * n + k], a[q * n + k]);
                    (a[p * n + k], a[q * n + k]) = (c * x - s * y, s * x + c * y);
                }
                let (low, high) = v.split_at_mut(q);
                for (x, y) in low[p].iter_mut().zip(&mut high[0]) {
                    (*x, *y) = (c * *x - s * *y, s * *x + c * *y);
                }
            }
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|i, j| a[j * n + j].total_cmp(&a[i * n + i]));
    (order.iter().map(|i| a[i * n + i]).collect(), order.iter().map(|i| v[*i].clone()).collect())
}

/// Pseudo-inverse of a symmetric matrix, so that two equal references share the amount instead of failing.
fn pseudo_inverse(a: &[f64], n: usize) -> Vec<f64> {
    let (l, v) = eigen(a, n);
    let least = l[0].abs() * 1e-13 * n as f64;
    let mut out = vec![0.0; n * n];
    for (l, v) in l.iter().zip(&v).filter(|e| *e.0 > least) {
        for i in 0..n {
            for j in 0..n {
                out[i * n + j] += v[i] * v[j] / l;
            }
        }
    }
    out
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn gram(rows: &[Vec<f64>]) -> Vec<f64> {
    rows.iter().flat_map(|a| rows.iter().map(move |b| dot(a, b))).collect()
}

/// Least squares for many right-hand sides that share their references.
struct Solver {
    n: usize,
    gram: Vec<f64>,
    nonneg: bool,
    /// The inverse for every set of references in use that has come up.
    known: HashMap<u32, (Vec<usize>, Vec<f64>)>,
}

impl Solver {
    fn new(rows: &[Vec<f64>], nonneg: bool) -> Solver {
        Solver { n: rows.len(), gram: gram(rows), nonneg, known: HashMap::new() }
    }

    /// Amounts from the products of the data with every reference. With only positive amounts allowed, the most negative one is
    /// left out and the rest solved again until none is.
    fn solve(&mut self, aty: &[f64], out: &mut [f64]) {
        let n = self.n;
        let mut set = (1u32 << n) - 1;
        loop {
            out.fill(0.0);
            if set == 0 {
                return;
            }
            let gram = &self.gram;
            let (ids, inv) = self.known.entry(set).or_insert_with(|| {
                let ids: Vec<usize> = (0..n).filter(|i| set >> i & 1 == 1).collect();
                let g: Vec<f64> = ids.iter().flat_map(|i| ids.iter().map(move |j| gram[i * n + j])).collect();
                let inv = pseudo_inverse(&g, ids.len());
                (ids, inv)
            });
            let m = ids.len();
            for (a, i) in ids.iter().enumerate() {
                out[*i] = ids.iter().enumerate().map(|(b, j)| inv[a * m + b] * aty[*j]).sum();
            }
            if !self.nonneg {
                return;
            }
            let worst = (0..n).min_by(|a, b| out[*a].total_cmp(&out[*b])).unwrap();
            if out[worst] >= -1e-12 {
                out.iter_mut().for_each(|v| *v = v.max(0.0));
                return;
            }
            set &= !(1 << worst);
        }
    }
}

/// Which pixels are fitted.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Skip {
    /// Those with less summed signal than this share of the brightest.
    pub below: f64,
    /// Those that reach this count in any image.
    pub full: Option<f64>,
    /// Those outside a region.
    pub roi: Option<Roi>,
}

pub fn mask(s: &Scan, skip: &Skip) -> Vec<bool> {
    let least = if skip.below > 0.0 { skip.below * quantile(&s.total().iter().map(|v| *v as f32).collect::<Vec<_>>(), 0.999) } else { f64::MIN };
    let total = s.total();
    (0..s.pixels())
        .into_par_iter()
        .map(|p| {
            total[p] >= least
                && s.whole(p)
                && skip.full.is_none_or(|f| s.planes.iter().all(|q| (q[p] as f64) < f))
                && skip.roi.is_none_or(|r| r.contains((p % s.w) as f32 + 0.5, (p / s.w) as f32 + 0.5))
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct Unmixed {
    /// Amount of every reference in every pixel.
    pub maps: Vec<Vec<f32>>,
    /// Root mean square of what the references do not explain.
    pub rest: Vec<f32>,
    pub r2: f64,
    pub fitted: usize,
}

const AT_ONCE: usize = 4096;

pub fn unmix(s: &Scan, refs: &[Vec<f64>], nonneg: bool, mask: &[bool]) -> Result<Unmixed, String> {
    if refs.is_empty() || refs.len() > s.planes.len().min(16) {
        return Err("There must be at least one reference and no more than wavelengths".into());
    }
    let (n, l) = (refs.len(), s.planes.len());
    let pick: Vec<usize> = (0..s.pixels()).filter(|p| mask[*p]).collect();
    let mean = s.planes.par_iter().map(|q| pick.iter().map(|p| q[*p] as f64).sum::<f64>()).sum::<f64>() / (pick.len() * l).max(1) as f64;
    type Part = (Vec<f32>, Vec<f32>, f64, f64);
    let parts: Vec<Part> = pick
        .par_chunks(AT_ONCE)
        .map_init(
            || Solver::new(refs, nonneg),
            |solver, ids| {
                let (mut amounts, mut rest, mut left, mut all) = (Vec::with_capacity(ids.len() * n), Vec::with_capacity(ids.len()), 0.0, 0.0);
                let (mut y, mut c) = (vec![0.0; l], vec![0.0; n]);
                for p in ids {
                    y.iter_mut().zip(&s.planes).for_each(|(y, q)| *y = q[*p] as f64);
                    let aty: Vec<f64> = refs.iter().map(|r| dot(r, &y)).collect();
                    solver.solve(&aty, &mut c);
                    let miss: f64 = (0..l).map(|k| (y[k] - (0..n).map(|i| c[i] * refs[i][k]).sum::<f64>()).powi(2)).sum();
                    left += miss;
                    all += y.iter().map(|v| (v - mean).powi(2)).sum::<f64>();
                    amounts.extend(c.iter().map(|v| *v as f32));
                    rest.push((miss / l as f64).sqrt() as f32);
                }
                (amounts, rest, left, all)
            },
        )
        .collect();
    let mut out = Unmixed { maps: vec![vec![0.0; s.pixels()]; n], rest: vec![0.0; s.pixels()], r2: 1.0, fitted: pick.len() };
    let (mut left, mut all) = (0.0, 0.0);
    for (ids, (amounts, rest, a, b)) in pick.chunks(AT_ONCE).zip(parts) {
        for (j, p) in ids.iter().enumerate() {
            (0..n).for_each(|i| out.maps[i][*p] = amounts[j * n + i]);
            out.rest[*p] = rest[j];
        }
        (left, all) = (left + a, all + b);
    }
    if all > 0.0 {
        out.r2 = 1.0 - left / all;
    }
    Ok(out)
}

/// Amounts in one spectrum and what they add up to.
pub fn fit(y: &[f64], refs: &[Vec<f64>], nonneg: bool) -> (Vec<f64>, Vec<f64>) {
    let mut c = vec![0.0; refs.len()];
    Solver::new(refs, nonneg).solve(&refs.iter().map(|r| dot(r, y)).collect::<Vec<_>>(), &mut c);
    let sum = (0..y.len()).map(|k| c.iter().zip(refs).map(|(c, r)| c * r[k]).sum()).collect();
    (c, sum)
}

/// Angle between two spectra in degrees: 0 for the same shape, whatever the brightness.
pub fn angle(a: &[f64], b: &[f64]) -> f64 {
    let n = (dot(a, a) * dot(b, b)).sqrt();
    if n > 0.0 { (dot(a, b) / n).clamp(-1.0, 1.0).acos().to_degrees() } else { 90.0 }
}

/// Mean spectrum of the brightest share of the pixels.
pub fn brightest(s: &Scan, percent: f64) -> (Vec<f64>, usize) {
    let total = s.total();
    let mut sorted = total.clone();
    sorted.par_sort_by(f64::total_cmp);
    let at = (sorted.len() - 1) as f64 * (1.0 - percent.clamp(0.1, 100.0) / 100.0);
    let (i, f) = (at as usize, at.fract());
    let least = sorted[i] + (sorted[(i + 1).min(sorted.len() - 1)] - sorted[i]) * f;
    let ids: Vec<usize> = (0..total.len()).filter(|p| total[*p] >= least && s.whole(*p)).collect();
    (s.planes.par_iter().map(|q| ids.iter().map(|p| q[*p] as f64).sum::<f64>() / ids.len() as f64).collect(), ids.len())
}

/// The nearest reference by shape in every pixel, or none when even that is further than `most` degrees.
pub fn classify(s: &Scan, refs: &[Vec<f64>], mask: &[bool], most: Option<f64>) -> Vec<Option<u8>> {
    (0..s.pixels())
        .into_par_iter()
        .map(|p| {
            let y: Vec<f64> = s.planes.iter().map(|q| q[p] as f64).collect();
            if !mask[p] || dot(&y, &y) == 0.0 {
                return None;
            }
            let (i, a) = refs.iter().map(|r| angle(r, &y)).enumerate().min_by(|a, b| a.1.total_cmp(&b.1))?;
            most.is_none_or(|m| a <= m).then_some(i as u8)
        })
        .collect()
}

/// Sum over the pixels of the products of every two wavelengths, L × L.
fn products(columns: &[Vec<f64>], l: usize, mean: &[f64]) -> Vec<f64> {
    let add = |mut a: Vec<f64>, b: Vec<f64>| {
        a.iter_mut().zip(b).for_each(|(a, b)| *a += b);
        a
    };
    let mut m = columns
        .par_chunks(AT_ONCE)
        .map(|c| {
            let mut m = vec![0.0; l * l];
            for y in c {
                for i in 0..l {
                    for j in 0..=i {
                        m[i * l + j] += (y[i] - mean[i]) * (y[j] - mean[j]);
                    }
                }
            }
            m
        })
        .reduce(|| vec![0.0; l * l], add);
    for i in 0..l {
        for j in 0..i {
            m[j * l + i] = m[i * l + j];
        }
    }
    m
}

fn columns(s: &Scan, ids: &[usize]) -> Vec<Vec<f64>> {
    ids.par_iter().map(|p| s.planes.iter().map(|q| q[*p] as f64).collect()).collect()
}

/// Share of the variance in every principal component of the pixel spectra, and how many hold 99 % of it.
pub fn components(s: &Scan, mask: &[bool]) -> (Vec<f64>, usize) {
    let y = columns(s, &(0..s.pixels()).filter(|p| mask[*p]).collect::<Vec<_>>());
    let l = s.planes.len();
    let mean: Vec<f64> = (0..l).map(|k| y.iter().map(|y| y[k]).sum::<f64>() / y.len().max(1) as f64).collect();
    let (v, _) = eigen(&products(&y, l, &mean), l);
    let sum: f64 = v.iter().map(|v| v.max(0.0)).sum();
    let share: Vec<f64> = v.iter().map(|v| if sum > 0.0 { v.max(0.0) / sum } else { 0.0 }).collect();
    let mut so_far = 0.0;
    let n = share.iter().take_while(|v| { let more = so_far < 0.99; so_far += **v; more }).count();
    (share, n)
}

/// Even random numbers from 0 to 1, the same on every run.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Vertex component analysis (Nascimento and Bioucas-Dias 2005): the most extreme spectra of the image, taking it that every
/// species occurs by itself somewhere. Each is averaged over the pixels most like it. In the order of their peaks.
pub fn purest(s: &Scan, n: usize, mask: &[bool]) -> Result<Vec<Vec<f64>>, String> {
    let l = s.planes.len();
    if n == 0 || n > l {
        return Err("There cannot be more spectra than wavelengths".into());
    }
    let total = s.total();
    let bright: Vec<f32> = (0..total.len()).filter(|p| mask[*p]).map(|p| total[p] as f32).collect();
    if bright.len() < n {
        return Err("Too few pixels".into());
    }
    let least = 0.02 * quantile(&bright, 0.999);
    let y = columns(s, &(0..total.len()).filter(|p| mask[*p] && total[*p] >= least).collect::<Vec<_>>());
    if y.len() < n {
        return Err("Too few pixels".into());
    }
    let (_, axes) = eigen(&products(&y, l, &vec![0.0; l]), l);
    let mut x: Vec<Vec<f64>> = y.par_iter().map(|y| axes[..n].iter().map(|a| dot(a, y)).collect()).collect();
    let mean: Vec<f64> = (0..n).map(|i| x.iter().map(|x| x[i]).sum::<f64>() / x.len() as f64).collect();
    x.par_iter_mut().for_each(|x| {
        let d = dot(&mean, x).max(1e-12);
        x.iter_mut().for_each(|v| *v /= d);
    });
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15);
    let mut basis: Vec<Vec<f64>> = vec![];
    let mut first = vec![0.0; n];
    first[n - 1] = 1.0;
    let mut picked = vec![];
    for i in 0..n {
        // a random direction at right angles to everything found so far
        let mut f: Vec<f64> = (0..n).map(|_| dice.next()).collect();
        for b in if i == 0 { std::slice::from_ref(&first) } else { &basis } {
            let d = dot(&f, b);
            f.iter_mut().zip(b).for_each(|(f, b)| *f -= d * b);
        }
        let k = (0..x.len()).into_par_iter().max_by(|a, b| dot(&f, &x[*a]).abs().total_cmp(&dot(&f, &x[*b]).abs())).unwrap();
        picked.push(k);
        let mut b = x[k].clone();
        for o in &basis {
            let d = dot(&b, o);
            b.iter_mut().zip(o).for_each(|(b, o)| *b -= d * o);
        }
        let size = dot(&b, &b).sqrt().max(1e-12);
        b.iter_mut().for_each(|v| *v /= size);
        basis.push(b);
    }
    let count = 20.max(y.len() / 1000).min(y.len());
    let mut out: Vec<Vec<f64>> = picked
        .into_iter()
        .map(|k| {
            let mut near: Vec<(f64, usize)> = y.par_iter().enumerate().map(|(i, v)| (angle(v, &y[k]), i)).collect();
            near.par_sort_by(|a, b| a.0.total_cmp(&b.0));
            (0..l).map(|j| (near[..count].iter().map(|n| y[n.1][j]).sum::<f64>() / count as f64).max(0.0)).collect()
        })
        .collect();
    let top = |y: &Vec<f64>| (0..l).rev().max_by(|a, b| y[*a].total_cmp(&y[*b])).unwrap();
    out.sort_by_key(top);
    Ok(out)
}

/// Multivariate curve resolution by non-negative alternating regression (the scheme of NIST pyMCR): amounts and spectra are fitted
/// in turn, from the spectra given. Refined on at most 60 000 pixels spread over the image.
pub fn refine(s: &Scan, start: &[Vec<f64>], mask: &[bool], step: impl Fn(f32) -> bool) -> Result<Vec<Vec<f64>>, String> {
    let ids: Vec<usize> = (0..s.pixels()).filter(|p| mask[*p]).collect();
    let every = ids.len().div_ceil(60_000).max(1);
    // a stride that shares no factor with the width of the image leaves no pattern
    let y = columns(s, &ids.iter().copied().step_by(every).collect::<Vec<_>>());
    if y.is_empty() {
        return Err("Too few pixels".into());
    }
    let (n, l) = (start.len(), s.planes.len());
    let mut spectra: Vec<Vec<f64>> = start.iter().map(|r| unit_peak(&r.iter().map(|v| v.max(0.0)).collect::<Vec<_>>())).collect();
    let mut before = f64::INFINITY;
    for round in 0..60 {
        if !step(round as f32 / 60.0) {
            return Err("Cancelled".into());
        }
        let amounts: Vec<Vec<f64>> = y
            .par_iter()
            .map_init(
                || Solver::new(&spectra, true),
                |solver, y| {
                    let mut c = vec![0.0; n];
                    solver.solve(&spectra.iter().map(|r| dot(r, y)).collect::<Vec<_>>(), &mut c);
                    c
                },
            )
            .collect();
        let by: Vec<Vec<f64>> = (0..n).map(|i| amounts.iter().map(|c| c[i]).collect()).collect();
        let mut solver = Solver::new(&by, true);
        let mut c = vec![0.0; n];
        let mut next = vec![vec![0.0; l]; n];
        for k in 0..l {
            solver.solve(&by.iter().map(|a| a.iter().zip(&y).map(|(a, y)| a * y[k]).sum()).collect::<Vec<f64>>(), &mut c);
            (0..n).for_each(|i| next[i][k] = c[i]);
        }
        let miss: f64 = y.par_iter().zip(&amounts).map(|(y, c)| (0..l).map(|k| (y[k] - (0..n).map(|i| c[i] * next[i][k]).sum::<f64>()).powi(2)).sum::<f64>()).sum();
        spectra = next.iter().map(|r| unit_peak(r)).collect();
        if (before - miss).abs() <= 1e-6 * miss.max(1e-12) {
            break;
        }
        before = miss;
    }
    Ok(spectra)
}

/// Every map in its colour, scaled to its own brightest pixels and added.
pub fn overlay(maps: &[(&[f32], [u8; 3])]) -> Vec<u8> {
    let tops: Vec<f32> = maps.iter().map(|m| quantile(m.0, 0.998) as f32).collect();
    let n = maps.first().map_or(0, |m| m.0.len());
    (0..n)
        .into_par_iter()
        .flat_map_iter(|p| {
            let mut c = [0f32; 3];
            for ((m, color), top) in maps.iter().zip(&tops).filter(|m| *m.1 > 0.0) {
                let v = (m[p] / top).clamp(0.0, 1.0) / 255.0;
                (0..3).for_each(|i| c[i] += v * color[i] as f32);
            }
            c.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
        })
        .collect()
}

/// Spectra from a text file: wavelengths in the first column, one spectrum in every other. A heading names them; columns of
/// standard deviations and lines without a wavelength are left out.
pub fn read_spectra(text: &str) -> Vec<(String, Vec<f64>, Vec<f64>)> {
    let cells = |l: &str| l.split([',', ';', '\t']).map(|c| c.trim().trim_matches('"').to_string()).collect::<Vec<_>>();
    let mut rows: Vec<Vec<f64>> = vec![];
    let mut head: Vec<String> = vec![];
    for l in text.trim_start_matches('\u{feff}').lines().map(cells) {
        match l[0].parse::<f64>() {
            Ok(x) if x.is_finite() => rows.push(l.iter().map(|c| c.parse().unwrap_or(f64::NAN)).collect()),
            _ if rows.is_empty() && l.len() > 1 => head = l,
            _ => {}
        }
    }
    rows.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let n = rows.iter().map(Vec::len).max().unwrap_or(0);
    (1..n)
        .filter(|c| !head.get(*c).is_some_and(|h| h.ends_with(" SD")))
        .filter_map(|c| {
            let (x, y): (Vec<f64>, Vec<f64>) = rows.iter().filter_map(|r| Some((r[0], r.get(c).copied().filter(|v| v.is_finite())?))).unzip();
            // the wavelengths repeated for another curve are no spectrum
            (x.len() > 1 && x != y).then(|| (head.get(c).cloned().unwrap_or_default(), x, y))
        })
        .collect()
}
