//! Curve maths, checked against stored reference values (tests/reference.rs).

/// Approximate visible colour of a wavelength, 0..1.
pub fn wl_rgb(nm: f64) -> [f32; 3] {
    let w = nm.clamp(380.0, 780.0);
    let (r, g, b) = match w {
        w if w < 440.0 => (-(w - 440.0) / 60.0, 0.0, 1.0),
        w if w < 490.0 => (0.0, (w - 440.0) / 50.0, 1.0),
        w if w < 510.0 => (0.0, 1.0, -(w - 510.0) / 20.0),
        w if w < 580.0 => ((w - 510.0) / 70.0, 1.0, 0.0),
        w if w < 645.0 => (1.0, -(w - 645.0) / 65.0, 0.0),
        _ => (1.0, 0.0, 0.0),
    };
    let f = if w < 420.0 {
        0.3 + 0.7 * (w - 380.0) / 40.0
    } else if w > 700.0 {
        0.3 + 0.7 * (780.0 - w) / 80.0
    } else {
        1.0
    };
    [(r * f) as f32, (g * f) as f32, (b * f) as f32]
}

/// Linear interpolation on increasing `xs`; `None` outside their range.
pub fn interp(at: f64, xs: &[f64], ys: &[f64]) -> Option<f64> {
    let n = xs.len();
    if n == 0 || at < xs[0] || at > xs[n - 1] {
        return None;
    }
    let i = xs.partition_point(|x| *x <= at);
    if i >= n {
        return Some(ys[n - 1]);
    }
    let (a, b) = (i - 1, i);
    if at == xs[a] {
        return Some(ys[a]); // whatever its neighbour is, even without a value
    }
    Some(ys[a] + (ys[b] - ys[a]) * (at - xs[a]) / (xs[b] - xs[a]))
}

/// Gaussian elimination with partial pivoting; `a` is row-major n × n.
pub fn solve(mut a: Vec<f64>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for i in 0..n {
        let p = (i..n).max_by(|p, q| a[p * n + i].abs().total_cmp(&a[q * n + i].abs()))?;
        if a[p * n + i].abs() < 1e-300 {
            return None;
        }
        if p != i {
            for k in 0..n {
                a.swap(p * n + k, i * n + k);
            }
            b.swap(p, i);
        }
        for r in i + 1..n {
            let f = a[r * n + i] / a[i * n + i];
            for k in i..n {
                a[r * n + k] -= f * a[i * n + k];
            }
            b[r] -= f * b[i];
        }
    }
    for i in (0..n).rev() {
        b[i] = (b[i] - (i + 1..n).map(|k| a[i * n + k] * b[k]).sum::<f64>()) / a[i * n + i];
    }
    b.iter().all(|v| v.is_finite()).then_some(b)
}

/// Savitzky-Golay smoothing; the ends use the polynomial of the first / last whole window.
pub fn savgol(y: &[f64], window: usize, order: usize) -> Vec<f64> {
    let n = y.len();
    let window = (window | 1).min(if n % 2 == 1 { n } else { n.saturating_sub(1) });
    if window < 3 || order >= window {
        return y.to_vec();
    }
    let half = window / 2;
    let m = order + 1;
    // polynomial through one window (positions scaled to -1..1), read at any position
    let fit = |w: &[f64]| -> Vec<f64> {
        let mut a = vec![0.0; m * m];
        let mut b = vec![0.0; m];
        for (i, v) in w.iter().enumerate() {
            let x = (i as f64 - half as f64) / half as f64;
            for r in 0..m {
                for c in 0..m {
                    a[r * m + c] += x.powi((r + c) as i32);
                }
                b[r] += v * x.powi(r as i32);
            }
        }
        solve(a, b).unwrap_or_else(|| vec![0.0; m])
    };
    let eval = |p: &[f64], i: usize| {
        let x = (i as f64 - half as f64) / half as f64;
        p.iter().rev().fold(0.0, |s, c| s * x + c)
    };
    let (first, last) = (fit(&y[..window]), fit(&y[n - window..]));
    (0..n)
        .map(|i| {
            if i < half {
                eval(&first, i)
            } else if i >= n - half {
                eval(&last, i + window - n)
            } else {
                eval(&fit(&y[i - half..=i + half]), half)
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Peak {
    pub pos: f64,
    pub height: f64,
    pub fwhm: f64,
    pub centroid: f64,
}

fn argmax(y: &[f64]) -> usize {
    let mut k = 0;
    for i in 1..y.len() {
        if y[i] > y[k] {
            k = i;
        }
    }
    k
}

/// Highest point (refined with a parabola), width at half height and centroid.
pub fn peak(x: &[f64], y: &[f64], base: f64) -> Peak {
    let n = y.len();
    let k = argmax(y);
    let mut pos = x[k];
    if k > 0 && k + 1 < n {
        let den = y[k - 1] - 2.0 * y[k] + y[k + 1];
        if den < 0.0 {
            pos += 0.25 * (y[k - 1] - y[k + 1]) / den * (x[k + 1] - x[k - 1]);
        }
    }
    let half = base + (y[k] - base) / 2.0;
    let mut fwhm = f64::NAN;
    if y[k] > base {
        let left = (1..=k).rev().find(|&i| y[i - 1] < half).map(|i| x[i - 1] + (half - y[i - 1]) / (y[i] - y[i - 1]) * (x[i] - x[i - 1]));
        let right = (k..n - 1).find(|&i| y[i + 1] < half).map(|i| x[i] + (y[i] - half) / (y[i] - y[i + 1]) * (x[i + 1] - x[i]));
        if let (Some(l), Some(r)) = (left, right) {
            fwhm = r - l;
        }
    }
    let (mut s, mut sx) = (0.0, 0.0);
    for (x, y) in x.iter().zip(y) {
        let w = (y - base).max(0.0);
        s += w;
        sx += w * x;
    }
    Peak { pos, height: y[k], fwhm, centroid: if s > 0.0 { sx / s } else { f64::NAN } }
}

/// Levenberg-Marquardt least squares. `model` returns the values and the Jacobian by columns; `fix` keeps parameters in range.
fn levenberg(y: &[f64], mut p: Vec<f64>, iters: usize, model: impl Fn(&[f64], bool) -> (Vec<f64>, Vec<Vec<f64>>), fix: impl Fn(&mut [f64])) -> (Vec<f64>, f64) {
    let m = p.len();
    let resid = |q: &[f64]| -> Vec<f64> { y.iter().zip(model(q, false).0).map(|(a, b)| a - b).collect() };
    let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    let mut r = resid(&p);
    let mut sse = dot(&r, &r);
    let mut lam = 1e-2;
    for _ in 0..iters {
        let jac = model(&p, true).1;
        let g: Vec<f64> = jac.iter().map(|c| dot(c, &r)).collect();
        let mut a = vec![0.0; m * m];
        for i in 0..m {
            for k in 0..m {
                a[i * m + k] = dot(&jac[i], &jac[k]);
            }
        }
        let (mut improved, mut done) = (false, false);
        for _ in 0..12 {
            let mut damped = a.clone();
            for i in 0..m {
                damped[i * m + i] += lam * (a[i * m + i] + 1e-12);
            }
            let Some(step) = solve(damped, g.clone()) else {
                lam *= 10.0;
                continue;
            };
            let mut q: Vec<f64> = p.iter().zip(&step).map(|(a, b)| a + b).collect();
            fix(&mut q);
            let r2 = resid(&q);
            let s2 = dot(&r2, &r2);
            if s2 < sse {
                done = sse - s2 < 1e-12 * sse.max(1e-30);
                (p, r, sse, lam, improved) = (q, r2, s2, (lam / 3.0).max(1e-9), true);
                break;
            }
            lam *= 4.0;
        }
        if !improved || done {
            break;
        }
    }
    (p, sse)
}

fn r_squared(y: &[f64], sse: f64) -> f64 {
    let mean = y.iter().sum::<f64>() / y.len() as f64;
    let total: f64 = y.iter().map(|v| (v - mean).powi(2)).sum();
    if total > 0.0 { 1.0 - sse / total } else { 0.0 }
}

#[derive(Clone, Debug)]
pub struct Gaussian {
    pub amp: f64,
    pub centre: f64,
    pub fwhm: f64,
    pub area: f64,
}

#[derive(Clone, Debug)]
pub struct GaussFit {
    pub parts: Vec<Gaussian>,
    pub baseline: f64,
    pub r2: f64,
}

impl GaussFit {
    pub fn at(&self, x: f64) -> f64 {
        self.baseline + self.parts.iter().map(|g| g.amp * (-0.5 * ((x - g.centre) / (g.fwhm / 2.3548)).powi(2)).exp()).sum::<f64>()
    }
}

/// `n` Gaussians on a constant baseline.
pub fn fit_gaussians(x: &[f64], y: &[f64], n: usize) -> Option<GaussFit> {
    let len = y.len();
    if len < 3 * n + 2 {
        return None;
    }
    let mut steps: Vec<f64> = x.windows(2).map(|w| w[1] - w[0]).collect();
    steps.sort_by(f64::total_cmp);
    let mid = steps.len() / 2;
    let dx = if steps.len() % 2 == 1 { steps[mid] } else { (steps[mid - 1] + steps[mid]) / 2.0 }.abs();
    let sm = if len >= 7 { savgol(y, 5, 2) } else { y.to_vec() };
    let mut peaks: Vec<usize> = (1..len - 1).filter(|&i| sm[i] >= sm[i - 1] && sm[i] > sm[i + 1]).collect();
    if peaks.is_empty() {
        peaks.push(argmax(y));
    }
    peaks.sort_by(|a, b| sm[*b].total_cmp(&sm[*a]));
    let mut picks: Vec<usize> = vec![];
    for i in peaks {
        if picks.len() < n && picks.iter().all(|j| i.abs_diff(*j) >= 3) {
            picks.push(i);
        }
    }
    while picks.len() < n {
        picks.push((picks[picks.len() - 1] + (len / (2 * n)).max(3)).min(len - 1)); // too few maxima: spread the guesses out
    }
    let base = y.iter().copied().fold(f64::MAX, f64::min);
    let width = (x[len - 1] - x[0]) / (4 * n + 2) as f64;
    let mut p = vec![base];
    for i in picks {
        p.extend([(y[i] - base).max(1e-9), x[i], width]);
    }
    let model = |q: &[f64], jac: bool| {
        let mut out = vec![q[0]; len];
        let mut j = if jac { vec![vec![1.0; len]] } else { vec![] };
        for c in q[1..].chunks_exact(3) {
            let (a, mu, s) = (c[0], c[1], c[2]);
            let e: Vec<f64> = x.iter().map(|x| (-0.5 * ((x - mu) / s).powi(2)).exp()).collect();
            out.iter_mut().zip(&e).for_each(|(o, e)| *o += a * e);
            if jac {
                j.push(e.clone());
                j.push(e.iter().zip(x).map(|(e, x)| a * e * (x - mu) / (s * s)).collect());
                j.push(e.iter().zip(x).map(|(e, x)| a * e * (x - mu).powi(2) / s.powi(3)).collect());
            }
        }
        (out, j)
    };
    let (p, sse) = levenberg(y, p, 100, model, |q| {
        for c in q[1..].chunks_exact_mut(3) {
            c[0] = c[0].max(0.0);
            c[1] = c[1].clamp(x[0], x[len - 1]);
            c[2] = c[2].abs().max(0.2 * dx);
        }
    });
    let mut parts: Vec<Gaussian> = p[1..]
        .chunks_exact(3)
        .map(|c| Gaussian { amp: c[0], centre: c[1], fwhm: 2.3548 * c[2], area: c[0] * c[2] * (2.0 * std::f64::consts::PI).sqrt() })
        .collect();
    parts.sort_by(|a, b| a.centre.total_cmp(&b.centre));
    Some(GaussFit { parts, baseline: p[0], r2: r_squared(y, sse) })
}

/// C + A exp(-(t - t0) / tau). A negative amplitude is a rise.
#[derive(Clone, Copy, Debug)]
pub struct ExpFit {
    pub last: f64,
    pub amp: f64,
    pub tau: f64,
    pub t0: f64,
    pub r2: f64,
}

impl ExpFit {
    pub fn at(&self, t: f64) -> f64 {
        self.last + self.amp * (-(t - self.t0) / self.tau).exp()
    }
    pub fn half_time(&self) -> f64 {
        self.tau * std::f64::consts::LN_2
    }
}

pub fn fit_exponential(t: &[f64], y: &[f64]) -> Option<ExpFit> {
    let n = y.len();
    if n < 4 || t[n - 1] <= t[0] {
        return None;
    }
    let tail = (n / 10).max(3);
    let c0 = y[n - tail..].iter().sum::<f64>() / tail as f64;
    let a0 = if y[0] == c0 { 1e-6 } else { y[0] - c0 };
    let model = |q: &[f64], jac: bool| {
        let tau = q[2].clamp(-30.0, 30.0).exp();
        let e: Vec<f64> = t.iter().map(|v| (-(v - t[0]) / tau).exp()).collect();
        let j = if jac {
            vec![vec![1.0; n], e.clone(), e.iter().zip(t).map(|(e, v)| q[1] * e * (v - t[0]) / tau).collect()]
        } else {
            vec![]
        };
        (e.iter().map(|e| q[0] + q[1] * e).collect(), j)
    };
    let (p, sse) = levenberg(y, vec![c0, a0, ((t[n - 1] - t[0]) / 3.0).ln()], 300, model, |_| {});
    Some(ExpFit { last: p[0], amp: p[1], tau: p[2].clamp(-30.0, 30.0).exp(), t0: t[0], r2: r_squared(y, sse) })
}

/// Trapezoid area under |y|.
pub fn area(x: &[f64], y: &[f64]) -> f64 {
    x.windows(2).zip(y.windows(2)).map(|(x, y)| (x[1] - x[0]) * (y[0].abs() + y[1].abs()) / 2.0).sum()
}

/// Area of an emission line: `centre ± half`, above the straight line between the ends of that window.
pub fn line_area(x: &[f64], y: &[f64], centre: f64, half: f64) -> Option<f64> {
    let n = x.len();
    if n < 2 {
        return None;
    }
    let slack = (x[n - 1] - x[0]) / (n - 1) as f64;
    if centre - half < x[0] - slack || centre + half > x[n - 1] + slack {
        return None;
    }
    let step = 2.0 * half / 40.0;
    let v: Vec<f64> = (0..41).map(|i| interp((centre - half + step * i as f64).clamp(x[0], x[n - 1]), x, y).unwrap_or(0.0)).collect();
    let net = |i: usize| v[i] - (v[0] + (v[40] - v[0]) * i as f64 / 40.0);
    Some((0..40).map(|i| (net(i) + net(i + 1)) / 2.0 * step).sum())
}

/// Typical emission lines of the trivalent lanthanides in solution, in nm, with their lower level.
pub const IONS: &[(&str, [u8; 3], &[(f64, &str)])] = &[
    ("Pr", [217, 164, 65], &[(488.0, "³H₄"), (607.0, "³H₄"), (645.0, "³F₂")]),
    ("Sm", [255, 140, 66], &[(563.0, "⁶H₅/₂"), (598.0, "⁶H₇/₂"), (645.0, "⁶H₉/₂"), (708.0, "⁶H₁₁/₂")]),
    ("Eu", [255, 92, 92], &[(579.0, "⁷F₀"), (592.0, "⁷F₁"), (615.0, "⁷F₂"), (652.0, "⁷F₃"), (697.0, "⁷F₄")]),
    ("Tb", [95, 208, 138], &[(490.0, "⁷F₆"), (545.0, "⁷F₅"), (586.0, "⁷F₄"), (621.0, "⁷F₃")]),
    ("Dy", [242, 224, 74], &[(483.0, "⁶H₁₅/₂"), (575.0, "⁶H₁₃/₂"), (664.0, "⁶H₁₁/₂")]),
    ("Ho", [255, 158, 203], &[(545.0, "⁵I₈"), (650.0, "⁵I₈"), (750.0, "⁵I₇")]),
    ("Er", [255, 122, 217], &[(525.0, "⁴I₁₅/₂"), (550.0, "⁴I₁₅/₂"), (660.0, "⁴I₁₅/₂")]),
    ("Tm", [92, 184, 255], &[(452.0, "³F₄"), (478.0, "³H₆"), (650.0, "³F₄")]),
];

/// Evenly spaced round tick positions covering `lo..hi`, about `want` of them.
pub fn ticks(lo: f64, hi: f64, want: usize) -> Vec<f64> {
    let span = hi - lo;
    if !(span.is_finite() && span > 0.0) {
        return vec![];
    }
    let raw = span / want.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 5.0, 10.0].into_iter().map(|m| m * mag).find(|s| *s >= raw * 0.999).unwrap_or(10.0 * mag);
    let first = (lo / step - 1e-9).ceil() as i64;
    (first..).map(|i| i as f64 * step).take_while(|v| *v <= hi + step * 1e-9).collect()
}

/// A tick or measured value with as many digits as it needs.
pub fn fmt(v: f64) -> String {
    if !v.is_finite() {
        return "–".into();
    }
    let a = v.abs();
    let digits = if a >= 1000.0 || a == 0.0 { 0 } else if a >= 100.0 { 1 } else if a >= 1.0 { 2 } else { 3 };
    if a > 0.0 && a < 1e-3 {
        return format!("{v:.1e}");
    }
    let s = format!("{v:.digits$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').replace('-', "−") } else { s.replace('-', "−") }
}
