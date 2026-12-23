//! Diffusion of a dye into a bead from its radial profiles I(r, t).
//!
//! Fick's second law in a sphere of radius a, with the dye entering from the surface. Written with x = r / a and
//! tau = D t / a²; kappa = D / a² is the rate in 1 / s. Solutions after Crank, The Mathematics of Diffusion (1975), chapter 6.
//! The analysis follows Watkins and Anseth, Macromolecules 2005, 38, 1326 and Eydelnant et al., Nat. Commun. 2014, 5, 3355.
use crate::math::interp;
use std::f64::consts::PI;

/// A profile fit below this R² is not trusted.
pub const RELIABLE: f64 = 0.8;
/// Where kappa is searched, in 1 / s.
const RANGE: (f64, f64) = (1e-6, 1.0);

/// How full a sphere is that starts empty and has a constant concentration at its surface.
pub fn uptake(tau: f64) -> f64 {
    if tau <= 0.0 {
        0.0
    } else if tau < 1e-3 {
        6.0 * (tau / PI).sqrt() - 3.0 * tau // the series would need many terms
    } else {
        1.0 - 6.0 / (PI * PI) * (1..=120).map(|n| (n * n) as f64).map(|n| (-tau * n * PI * PI).exp() / n).sum::<f64>()
    }
}

/// D t / a² of the half-filled sphere, 0.0305.
pub fn tau_half() -> f64 {
    let (mut lo, mut hi) = (1e-4, 1.0);
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        if uptake(mid) < 0.5 { lo = mid } else { hi = mid }
    }
    0.5 * (lo + hi)
}

/// Concentration in the sphere for every frame, on evenly spaced nodes `x`. It starts as `c0`, and the last node is held at `cb`,
/// one value per frame, `dt` seconds apart. Solved for u = x C by implicit Euler with `sub` steps a frame.
pub fn simulate(kappa: f64, c0: &[f64], cb: &[f64], dt: f64, x: &[f64], sub: usize) -> Vec<Vec<f64>> {
    let n = x.len();
    let h = x[1] - x[0];
    let lam = kappa * dt / sub as f64 / (h * h);
    let (edge, diag) = (x[n - 1], 1.0 + 2.0 * lam);
    // the matrix never changes, so its elimination is done once
    let mut up = vec![0.0; n];
    let mut den = vec![1.0; n];
    for i in 1..n - 1 {
        den[i] = diag + lam * up[i - 1];
        up[i] = -lam / den[i];
    }
    let mut u: Vec<f64> = x.iter().zip(c0).map(|(x, c)| x * c).collect();
    let mut out = vec![c0.to_vec()];
    for k in 1..cb.len() {
        for s in 0..sub {
            u[0] = 0.0;
            for i in 1..n - 1 {
                u[i] = (u[i] + lam * u[i - 1]) / den[i];
            }
            u[n - 1] = edge * (cb[k - 1] + (cb[k] - cb[k - 1]) * (s + 1) as f64 / sub as f64);
            for i in (1..n - 1).rev() {
                u[i] -= up[i] * u[i + 1];
            }
        }
        let mut c: Vec<f64> = u.iter().zip(x).map(|(u, x)| u / x.max(1e-300)).collect();
        c[0] = 2.0 * c[1] - c[2];
        out.push(c);
    }
    out
}

/// Lowest value of a function over a wide range: a coarse grid of powers, then golden-section search.
fn lowest(f: impl Fn(f64) -> f64, grid: usize, refine: usize) -> (f64, f64) {
    let (a, b) = (RANGE.0.log10(), RANGE.1.log10());
    let at: Vec<f64> = (0..grid).map(|i| 10f64.powf(a + (b - a) * i as f64 / (grid - 1) as f64)).collect();
    let v: Vec<f64> = at.iter().map(|k| f(*k)).collect();
    let j = (0..grid).min_by(|a, b| v[*a].total_cmp(&v[*b])).unwrap();
    let (mut a, mut b) = (at[j.saturating_sub(1)], at[(j + 1).min(grid - 1)]);
    for _ in 0..refine {
        let (m1, m2) = (a * (b / a).powf(0.382), a * (b / a).powf(0.618));
        if f(m1) < f(m2) { b = m2 } else { a = m1 }
    }
    let k = (a * b).sqrt();
    (k, f(k))
}

/// Mean of five neighbours; the ends repeat.
fn smooth(y: &[f64]) -> Vec<f64> {
    if y.len() < 5 {
        return y.to_vec();
    }
    (0..y.len()).map(|i| (0..5).map(|j| y[(i + j).saturating_sub(2).min(y.len() - 1)]).sum::<f64>() / 5.0).collect()
}

/// Rings without a pixel (the innermost of a small bead) take the value between their neighbours.
fn fill(row: &[f64], xc: &[f64]) -> Option<Vec<f64>> {
    let (x, y): (Vec<f64>, Vec<f64>) = xc.iter().zip(row).filter(|v| v.1.is_finite()).map(|(a, b)| (*a, *b)).unzip();
    if x.len() == row.len() {
        return Some(row.to_vec());
    }
    (x.len() >= 3).then(|| xc.iter().map(|v| clamped(*v, &x, &y)).collect())
}

fn clamped(v: f64, x: &[f64], y: &[f64]) -> f64 {
    interp(v.clamp(x[0], x[x.len() - 1]), x, y).unwrap_or(f64::NAN)
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Options {
    /// The ring whose intensity stands for the dye at the surface, in bead radii.
    pub surface: f64,
    /// How far out model and data are compared.
    pub fit_to: f64,
    pub rings: usize,
}

impl Default for Options {
    fn default() -> Self {
        Options { surface: 0.9, fit_to: 0.85, rings: 40 }
    }
}

/// The fits of one bead. Rates are kappa = D / R² in 1 / s; NaN where there is none.
#[derive(Clone, Debug)]
pub struct Fit {
    /// Seconds from the start of the range.
    pub t: Vec<f64>,
    pub x: Vec<f64>,
    pub data: Vec<Vec<f64>>,
    pub model: Vec<Vec<f64>>,
    /// How full it is, measured and after the curve fit.
    pub filled: Vec<f64>,
    pub curve: Vec<f64>,
    /// Whether dye went in; a bead that is loaded already or losing dye is not fitted.
    pub fills: bool,
    pub t_half: f64,
    pub k_half: f64,
    pub k_curve: f64,
    pub k_profile: f64,
    pub r2_curve: f64,
    pub r2_profile: f64,
    pub reliable: bool,
    /// What the measured surface ring was multiplied by, 1 to 2: it reads low where the edge is blurred.
    pub scale: f64,
}

/// Diffusion into one bead: `data` is a row per frame with a value per ring, `xc` the middle of the rings in bead radii.
/// Nothing when fewer than ten frames can be used.
pub fn analyse(t: &[f64], data: &[Vec<f64>], xc: &[f64], o: &Options) -> Option<Fit> {
    let good: Vec<(f64, Vec<f64>)> = t.iter().zip(data).filter_map(|(t, row)| Some((*t, fill(row, xc)?))).collect();
    if good.len() < 10 {
        return None;
    }
    let start = good[0].0;
    let (t, data): (Vec<f64>, Vec<Vec<f64>>) = good.into_iter().map(|(t, r)| (t - start, r)).unzip();
    let n = t.len();
    let dt = crate::beads::median(t.windows(2).map(|w| w[1] - w[0]).collect());
    let x: Vec<f64> = (0..46).map(|i| o.surface * i as f64 / 45.0).collect();
    let prof: Vec<Vec<f64>> = data.iter().map(|r| x.iter().map(|v| clamped(*v, xc, r)).collect()).collect();
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    // a ring stands for a shell, so the rings weigh as x²
    let weight: f64 = xc.iter().filter(|x| **x <= 1.0).map(|x| x * x).sum();
    let v: Vec<f64> = data.iter().map(|r| r.iter().zip(xc).filter(|v| *v.1 <= 1.0).map(|(c, x)| c * x * x).sum::<f64>() / weight).collect();
    let (v0, v1) = (v[0], mean(&v[n - 5..]));
    let nan = f64::NAN;
    let mut out = Fit { t, x, data: prof, model: vec![], filled: vec![nan; n], curve: vec![], fills: v1 - v0 > 0.3 * v1.abs() && v1 > 0.0, t_half: nan, k_half: nan, k_curve: nan, k_profile: nan, r2_curve: nan, r2_profile: nan, reliable: false, scale: 1.0 };
    if !out.fills {
        return Some(out);
    }
    let m: Vec<f64> = v.iter().map(|v| (v - v0) / (v1 - v0)).collect();
    if let Some(j) = m.iter().position(|v| *v >= 0.5).filter(|j| *j > 0) {
        out.t_half = out.t[j - 1] + (0.5 - m[j - 1]) / (m[j] - m[j - 1]) * (out.t[j] - out.t[j - 1]);
        out.k_half = tau_half() / out.t_half;
    }
    let spread = |v: &[f64]| {
        let a = mean(v);
        Some(v.iter().map(|v| (v - a).powi(2)).sum::<f64>()).filter(|s| *s > 0.0).unwrap_or(1.0)
    };
    let (k, s) = lowest(|k| out.t.iter().zip(&m).map(|(t, m)| (uptake(k * t) - m).powi(2)).sum(), 41, 22);
    (out.k_curve, out.r2_curve) = (k, 1.0 - s / spread(&m));
    out.curve = out.t.iter().map(|t| uptake(k * t)).collect();
    let used = out.x.iter().filter(|x| **x <= o.fit_to).count();
    let surface = smooth(&out.data.iter().map(|r| r[r.len() - 1]).collect::<Vec<_>>());
    // at the end the inside is as high as the surface, so the surface is scaled up to it, never down
    let top = (0..used).map(|i| out.data[n - 5..].iter().map(|r| r[i]).sum::<f64>() / 5.0).fold(f64::MIN, f64::max);
    out.scale = (top / mean(&surface[n - 5..]).max(1e-9)).clamp(1.0, 2.0);
    let surface: Vec<f64> = surface.iter().map(|v| v * out.scale).collect();
    let flat: Vec<f64> = out.data.iter().flat_map(|r| r[..used].iter().copied()).collect();
    let miss = |k: f64| simulate(k, &out.data[0], &surface, dt, &out.x, 4).iter().zip(&out.data).flat_map(|(a, b)| a[..used].iter().zip(&b[..used])).map(|(a, b)| (a - b).powi(2)).sum::<f64>();
    let (k, s) = lowest(miss, 31, 18);
    out.model = simulate(k, &out.data[0], &surface, dt, &out.x, 8);
    (out.k_profile, out.r2_profile, out.filled) = (k, 1.0 - s / spread(&flat), m);
    out.reliable = out.r2_profile >= RELIABLE && RANGE.0 * 10.0 < k && k < RANGE.1 / 10.0;
    Some(out)
}
