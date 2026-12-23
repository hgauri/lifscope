//! From measured means to the curves on the plot: background, smoothing, scaling, comparison and fits.
use crate::math::{self, ExpFit, GaussFit, Peak};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Background {
    None,
    Minimum,
    Region,
    Series,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Scale {
    Raw,
    Peak,
    Area,
    /// The value at the plane shown.
    Here,
    /// The first point (F/F₀ of a time series).
    First,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Compare {
    None,
    Difference,
    Ratio,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Fit {
    None,
    Gauss(u8),
    Exponential,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Options {
    pub background: Background,
    pub scale: Scale,
    pub compare: Compare,
    pub fit: Fit,
    pub smooth: bool,
    pub window: usize,
    pub sd: bool,
    pub log: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { background: Background::None, scale: Scale::Raw, compare: Compare::None, fit: Fit::None, smooth: false, window: 5, sd: false, log: false }
    }
}

#[derive(Clone, Debug)]
pub enum Fitted {
    Gauss(GaussFit),
    Exp(ExpFit),
}

impl Fitted {
    pub fn at(&self, x: f64) -> f64 {
        match self {
            Fitted::Gauss(g) => g.at(x),
            Fitted::Exp(e) => e.at(x),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Line {
    pub label: String,
    pub color: [u8; 3],
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub sd: Vec<f64>,
    pub peak: Peak,
    pub fit: Option<Fitted>,
    /// Difference or ratio of the first two lines, on its own scale.
    pub derived: bool,
    /// What to know about its numbers; mostly empty.
    pub note: String,
}

pub struct Raw<'a> {
    pub label: String,
    pub color: [u8; 3],
    pub x: &'a [f64],
    pub mean: &'a [f64],
    pub sd: &'a [f64],
    /// Background curve with its own positions.
    pub base: Option<(&'a [f64], &'a [f64])>,
}

/// Runs of points that have a value, smoothed one by one.
fn smoothed(y: &[f64], window: usize) -> Vec<f64> {
    y.chunk_by(|a, b| a.is_finite() == b.is_finite()).flat_map(|run| if run[0].is_finite() { math::savgol(run, window, 2) } else { run.to_vec() }).collect()
}

/// Apply the options to one measured curve; images without a value have none in it either. `here` is the position shown in the image.
pub fn build(raw: Raw, o: &Options, here: f64) -> Line {
    let x = raw.x.to_vec();
    let mut y = raw.mean.to_vec();
    match (o.background, raw.base) {
        (Background::Minimum, _) => {
            let m = y.iter().copied().fold(f64::INFINITY, f64::min);
            y.iter_mut().for_each(|v| *v -= m);
        }
        (Background::Region | Background::Series, Some((bx, by))) => {
            let ends = (bx[0], bx[bx.len() - 1]);
            y.iter_mut().zip(&x).for_each(|(v, x)| *v -= math::interp(x.clamp(ends.0, ends.1), bx, by).unwrap_or(0.0));
        }
        _ => {}
    }
    if o.smooth {
        y = smoothed(&y, o.window);
    }
    let measured = |y: &[f64]| -> (Vec<f64>, Vec<f64>) { x.iter().zip(y).filter(|p| p.1.is_finite()).map(|(x, y)| (*x, *y)).unzip() };
    let k = match o.scale {
        Scale::Raw => 1.0,
        Scale::Peak => y.iter().copied().fold(f64::MIN, f64::max),
        Scale::Area => {
            let (x, y) = measured(&y);
            math::area(&x, &y)
        }
        Scale::Here => math::interp(here, &x, &y).unwrap_or(1.0),
        Scale::First => y[0],
    };
    // without the value to divide by there is no curve; one that is 0 or less leaves the curve as it is
    let k = if k > 0.0 || k.is_nan() { k } else { 1.0 };
    y.iter_mut().for_each(|v| *v /= k);
    let sd = raw.sd.iter().map(|v| v / k).collect();
    let (mx, my) = measured(&y);
    let fit = match o.fit {
        _ if my.is_empty() => None,
        Fit::Gauss(n) => math::fit_gaussians(&mx, &my, n as usize).map(Fitted::Gauss),
        Fit::Exponential => math::fit_exponential(&mx, &my).map(Fitted::Exp),
        Fit::None => None,
    };
    let peak = if my.is_empty() { Peak { pos: f64::NAN, height: f64::NAN, fwhm: f64::NAN, centroid: f64::NAN } } else { math::peak(&mx, &my, 0.0) };
    Line { label: raw.label, color: raw.color, x, y, sd, peak, fit, derived: false, note: String::new() }
}

/// A − B or A / B on A's positions; NaN where B is not measured or close to 0.
pub fn compare(a: &Line, b: &Line, how: Compare) -> Option<Line> {
    let top = b.y.iter().fold(0f64, |m, v| m.max(v.abs()));
    let y: Vec<f64> = a
        .x
        .iter()
        .zip(&a.y)
        .map(|(x, ya)| match (math::interp(*x, &b.x, &b.y), how) {
            (Some(yb), Compare::Difference) => ya - yb,
            (Some(yb), Compare::Ratio) if yb.abs() > 1e-9 * top.max(1e-12) => ya / yb,
            _ => f64::NAN,
        })
        .collect();
    let sign = match how {
        Compare::Difference => "−",
        Compare::Ratio => "/",
        Compare::None => return None,
    };
    let clean: Vec<(f64, f64)> = a.x.iter().copied().zip(y.iter().copied()).filter(|p| p.1.is_finite()).collect();
    if clean.is_empty() {
        return None;
    }
    let (cx, cy): (Vec<f64>, Vec<f64>) = clean.into_iter().unzip();
    let peak = math::peak(&cx, &cy, 0.0);
    Some(Line { label: format!("{} {sign} {}", a.label, b.label), color: [235, 235, 235], x: a.x.clone(), y, sd: vec![], peak, fit: None, derived: true, note: String::new() })
}

/// A name that a spreadsheet would take for a formula gets an apostrophe in front. Numbers stay as they are.
fn harmless(s: &str) -> std::borrow::Cow<'_, str> {
    if s.starts_with(['=', '+', '-', '@', '\t', '\r']) && s.parse::<f64>().is_err() { format!("'{s}").into() } else { s.into() }
}

/// A tab-separated table for the clipboard, with no cell that a spreadsheet would run.
pub fn for_paste(table: &str) -> String {
    table.split_inclusive('\n').map(|l| l.split('\t').map(harmless).collect::<Vec<_>>().join("\t")).collect()
}

/// A name as a cell of a CSV file.
pub fn quote(s: &str) -> String {
    let s = &*harmless(s);
    if s.contains([',', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.into() }
}

/// The curves as a table. Curves measured at the same positions share the first column.
pub fn table(lines: &[Line], axis: &str, sep: char) -> String {
    let q = |s: &str| if sep == ',' { quote(s) } else { s.replace(['\t', '\n', '\r'], " ") };
    let mut groups: Vec<(&[f64], Vec<&Line>)> = vec![];
    for l in lines {
        match groups.iter_mut().find(|g| g.0 == l.x.as_slice()) {
            Some(g) => g.1.push(l),
            None => groups.push((&l.x, vec![l])),
        }
    }
    let mut head = vec![];
    for (_, ls) in &groups {
        head.push(q(axis));
        for l in ls {
            head.push(q(&l.label));
            if !l.sd.is_empty() {
                head.push(q(&format!("{} SD", l.label)));
            }
        }
    }
    let notes: Vec<String> = lines.iter().filter(|l| !l.note.is_empty()).map(|l| format!("{}: {}", l.label, l.note)).collect();
    if !notes.is_empty() {
        head.push("Note".into());
    }
    let s = sep.to_string();
    let mut out = head.join(&s) + "\n";
    let cell = |v: f64| if v.is_finite() { format!("{v}") } else { String::new() };
    for i in 0..groups.iter().map(|g| g.0.len()).max().unwrap_or(0) {
        let mut row = vec![];
        for (x, ls) in &groups {
            row.push(x.get(i).map_or(String::new(), |v| cell((v * 1e6).round() / 1e6)));
            for l in ls {
                row.push(l.y.get(i).map_or(String::new(), |v| cell(*v)));
                if !l.sd.is_empty() {
                    row.push(l.sd.get(i).map_or(String::new(), |v| cell(*v)));
                }
            }
        }
        if !notes.is_empty() {
            row.push(if i == 0 { q(&notes.join("; ")) } else { String::new() });
        }
        out += &(row.join(&s) + "\n");
    }
    out
}

/// Peak and fit results, one row per curve and fitted part, with a last column for notes where there are any.
pub fn peak_table(lines: &[Line], sep: char) -> String {
    if lines.iter().all(|l| l.note.is_empty()) {
        return peak_rows(lines, sep);
    }
    let q = |t: &str| if sep == ',' { quote(t) } else { t.into() };
    let head = peak_rows(&[], sep);
    let row = |r: &str, note: &str| format!("{r}{sep}{note}\n");
    let rows = lines.iter().flat_map(|l| peak_rows(std::slice::from_ref(l), sep).lines().skip(1).map(|r| row(r, &q(&l.note))).collect::<Vec<_>>());
    std::iter::once(row(head.trim_end(), "Note")).chain(rows).collect()
}

pub fn peak_rows(lines: &[Line], sep: char) -> String {
    let s = sep.to_string();
    let q = |t: &str| if sep == ',' { quote(t) } else { t.into() };
    let n = |v: f64| if v.is_finite() { format!("{v:.6}") } else { String::new() };
    let mut out = ["Curve", "Peak at", "Height", "FWHM", "Centroid", "Fit", "Fit centre or time constant", "Fit FWHM or half-time", "Fit area or amplitude", "R²"].join(&s) + "\n";
    for l in lines {
        // a single image has a value but no place on an axis
        let at = |v: f64| if l.x.len() > 1 { n(v) } else { String::new() };
        let p = [q(&l.label), at(l.peak.pos), n(l.peak.height), at(l.peak.fwhm), at(l.peak.centroid)].join(&s);
        match &l.fit {
            Some(Fitted::Gauss(g)) => {
                for (i, c) in g.parts.iter().enumerate() {
                    out += &([p.clone(), format!("Gaussian {}", i + 1), n(c.centre), n(c.fwhm), n(c.area), n(g.r2)].join(&s) + "\n");
                }
            }
            Some(Fitted::Exp(e)) => out += &([p, "Exponential".into(), n(e.tau), n(e.half_time()), n(e.amp), n(e.r2)].join(&s) + "\n"),
            None => out += &(p + &s.repeat(5) + "\n"),
        }
    }
    out
}
