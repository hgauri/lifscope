//! Comparing images by one number each: replicates put together, and the chart as a figure.
use crate::math::{fmt, ticks};
use std::fmt::Write as _;

/// Shannon ionic radii of the trivalent rare earths for coordination number 9, in Å.
pub const RADII: [(&str, f64); 16] = [
    ("La", 1.216), ("Ce", 1.196), ("Pr", 1.179), ("Nd", 1.163), ("Pm", 1.144), ("Sm", 1.132), ("Eu", 1.120), ("Gd", 1.107),
    ("Tb", 1.095), ("Dy", 1.083), ("Ho", 1.072), ("Y", 1.075), ("Er", 1.062), ("Tm", 1.052), ("Yb", 1.042), ("Lu", 1.032),
];

/// The rare earth a name starts with: Tb for "Tb (P1)", "Tb3+" or "Tb 5 mM".
pub fn element(name: &str) -> Option<(&'static str, f64)> {
    let name = name.trim_start();
    let letters = name.chars().take_while(|c| c.is_ascii_alphabetic()).count();
    RADII.into_iter().find(|(e, _)| e.len() == letters && name.starts_with(e))
}

/// The group a name falls in by itself: its rare earth, else the name without what stands in brackets.
pub fn group_of(name: &str) -> String {
    let text = name.rsplit('/').next().unwrap_or(name).trim();
    let bare = text.split(" (").next().unwrap_or(text).trim();
    element(text).map_or(if bare.is_empty() { text } else { bare }.to_string(), |e| e.0.into())
}

/// One image or region, or one group of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: String,
    pub color: [u8; 3],
    pub mean: f64,
    /// Spread of the pixels in an image, or of the images in a group (n - 1).
    pub sd: f64,
    /// Where it stands on a numeric axis.
    pub x: Option<f64>,
    pub group: String,
    /// The values of a group; empty for a single image.
    pub values: Vec<f64>,
}

impl Item {
    pub fn sem(&self) -> f64 {
        if self.values.len() > 1 { self.sd / (self.values.len() as f64).sqrt() } else { f64::NAN }
    }
}

/// Replicates put together, in the order their groups first come up: the mean of the images' means and the spread between them.
pub fn grouped(items: &[Item]) -> Vec<Item> {
    let mut out: Vec<Item> = vec![];
    for i in items.iter().filter(|i| i.mean.is_finite()) {
        match out.iter_mut().find(|g| g.group == i.group) {
            Some(g) => {
                g.values.push(i.mean);
                g.x = g.x.or(i.x);
            }
            None => out.push(Item { label: i.group.clone(), values: vec![i.mean], ..i.clone() }),
        }
    }
    for g in &mut out {
        let n = g.values.len() as f64;
        g.mean = g.values.iter().sum::<f64>() / n;
        g.sd = if n > 1.0 { (g.values.iter().map(|v| (v - g.mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt() } else { f64::NAN };
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize, serde::Deserialize)]
pub enum Bar {
    None,
    Sd,
    Sem,
}

#[derive(Clone, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Chart {
    /// Points instead of bars.
    pub points: bool,
    pub bar: Bar,
    /// Every replicate as a dot.
    pub dots: bool,
    /// Placed by their values instead of side by side.
    pub by_value: bool,
    pub x: String,
    pub y: String,
}

impl Default for Chart {
    fn default() -> Self {
        Chart { points: false, bar: Bar::Sd, dots: true, by_value: false, x: String::new(), y: String::new() }
    }
}

/// Colours of the chart: letters, lines, ground, and whether the item colours are darkened for paper.
pub struct Ink {
    pub text: &'static str,
    pub grid: &'static str,
    pub paper: &'static str,
    pub darken: bool,
}

pub const PAPER: Ink = Ink { text: "#111111", grid: "#dddddd", paper: "#ffffff", darken: true };
pub const DARK: Ink = Ink { text: "#eeeeee", grid: "#3a3a3a", paper: "#161616", darken: false };
/// The ground of the graphs in the window.
pub const SCREEN: Ink = Ink { text: "#e6e9ef", grid: "#353a43", paper: "#191c21", darken: false };

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The chart, `w` by `h` points large. `reference` is drawn as a dashed line across instead of as a bar.
pub fn chart_svg(items: &[Item], reference: Option<&Item>, o: &Chart, y_name: &str, ink: &Ink, (w, h): (f64, f64)) -> String {
    let mut v: Vec<&Item> = items.iter().filter(|i| i.mean.is_finite() && (!o.by_value || i.x.is_some())).collect();
    if o.by_value {
        v.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap());
    }
    let Ink { text, grid, paper, darken } = ink;
    let hex = |c: [u8; 3]| {
        let c = if *darken { c.map(|v| (v as f32 * 0.72) as u8) } else { c };
        format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
    };
    let mut s = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}pt" height="{h}pt" viewBox="0 0 {w} {h}" font-family="IBM Plex Sans, Arial, sans-serif" font-size="8" fill="{text}"><rect width="100%" height="100%" fill="{paper}"/>"#);
    if v.is_empty() {
        let _ = write!(s, r#"<text x="{}" y="{}" text-anchor="middle">{}</text></svg>"#, w / 2.0, h / 2.0, if o.by_value { "None of them has an x value" } else { "Nothing to compare" });
        return s;
    }
    let bar = |i: &Item| match o.bar {
        Bar::None => 0.0,
        Bar::Sd => i.sd,
        Bar::Sem => i.sem(),
    };
    let bar = |i: &Item| Some(bar(i)).filter(|b| b.is_finite()).unwrap_or(0.0);
    let dots = |i: &Item| if o.dots && i.values.len() > 1 { i.values.clone() } else { vec![] };
    let ends = v.iter().flat_map(|i| [i.mean - bar(i), i.mean + bar(i)].into_iter().chain(dots(i))).chain(reference.map(|r| r.mean));
    let (lo, hi) = ends.fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
    let room = 0.1 * (hi - lo).max(hi.abs() * 1e-3).max(1e-12);
    // bars are read by their length, so they start at 0
    let (y0, y1) = if o.points { (lo - room, hi + room) } else { (if lo < 0.0 { lo - room } else { 0.0 }, if hi > 0.0 { hi + 0.1 * (hi - lo.min(0.0)) } else { 0.0 }) };
    let width = |t: &str| t.chars().count() as f64 * 4.3;
    let name = |i: &Item| if i.values.is_empty() { i.label.clone() } else { format!("{} (n = {})", i.label, i.values.len()) };
    let (left, right, top) = (46.0, w - 10.0, 12.0);
    let step = (right - left) / v.len() as f64;
    let longest = v.iter().map(|i| width(&name(i))).fold(0.0, f64::max);
    let tilt = !o.by_value && longest > step - 4.0;
    let below = if o.by_value { 34.0 } else if tilt { (longest * 0.72 + 14.0).min(h * 0.45) } else { 22.0 };
    let bottom = h - below;
    let (x0, x1) = v.iter().filter_map(|i| i.x).fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
    let pad = if x1 > x0 { (x1 - x0) * 0.08 } else { 1.0 };
    let (x0, x1) = (x0 - pad, x1 + pad);
    let px = |k: usize| if o.by_value { left + (v[k].x.unwrap() - x0) / (x1 - x0) * (right - left) } else { left + (k as f64 + 0.5) * step };
    let py = |y: f64| bottom - (y - y0) / (y1 - y0) * (bottom - top);
    let near = (1..v.len()).map(|k| px(k) - px(k - 1)).filter(|d| *d > 0.01).fold(step, f64::min);
    let wide = (near * 0.62).clamp(3.0, 46.0);
    for t in ticks(y0, y1, 5) {
        let _ = write!(s, r#"<path d="M{left} {0:.2}H{right}" stroke="{grid}" stroke-width=".6"/><text x="{1}" y="{2:.2}" text-anchor="end">{3}</text>"#, py(t), left - 5.0, py(t) + 2.8, fmt(t));
    }
    if let Some(r) = reference {
        let _ = write!(s, r#"<path d="M{left} {0:.2}H{right}" stroke="{text}" stroke-width="1" stroke-dasharray="4 2.5"/><text x="{1}" y="{2:.2}" text-anchor="end">{3}</text>"#, py(r.mean), right - 2.0, py(r.mean) - 3.0, esc(&r.label));
    }
    for (k, i) in v.iter().enumerate() {
        let (x, c) = (px(k), hex(i.color));
        if o.points {
            let _ = write!(s, r#"<circle cx="{x:.2}" cy="{:.2}" r="3" fill="{c}"/>"#, py(i.mean));
        } else {
            let (a, b) = (py(i.mean.max(0.0)), py(i.mean.min(0.0)));
            let _ = write!(s, r#"<rect x="{:.2}" y="{a:.2}" width="{wide:.2}" height="{:.2}" fill="{c}"/>"#, x - wide / 2.0, (b - a).max(0.4));
        }
        if bar(i) > 0.0 {
            let (a, b, cap) = (py(i.mean + bar(i)), py(i.mean - bar(i)), (wide * 0.22).clamp(1.5, 5.0));
            let _ = write!(s, r#"<path d="M{x:.2} {a:.2}V{b:.2}M{0:.2} {a:.2}H{1:.2}M{0:.2} {b:.2}H{1:.2}" stroke="{text}" stroke-width=".9" fill="none"/>"#, x - cap, x + cap);
        }
        let d = dots(i);
        for (j, y) in d.iter().enumerate() {
            let off = (j as f64 / (d.len() - 1) as f64 - 0.5) * wide * 0.5;
            let _ = write!(s, r#"<circle cx="{:.2}" cy="{:.2}" r="1.7" fill="{paper}" stroke="{text}" stroke-width=".8"/>"#, x + off, py(*y));
        }
        // a group is written with its spread where there is room
        let spread = Some(format!("{} ± {}", fmt(i.mean), fmt(bar(i)))).filter(|t| !i.values.is_empty() && bar(i) > 0.0 && width(t) < step);
        let value = spread.unwrap_or_else(|| fmt(i.mean));
        if !o.points && !o.by_value && width(&value) < step {
            let up = d.iter().copied().fold(i.mean + bar(i), f64::max).max(0.0);
            let _ = write!(s, r#"<text x="{x:.2}" y="{:.2}" text-anchor="middle">{value}</text>"#, py(up) - 3.5);
        }
        if o.by_value {
            // the name beside its point, above the error bar
            let up = d.iter().copied().fold(i.mean + bar(i), f64::max).max(if o.points { f64::MIN } else { 0.0 });
            let short = element(&i.label).map_or(i.label.as_str(), |e| e.0);
            let _ = write!(s, r#"<text x="{x:.2}" y="{:.2}" text-anchor="middle">{}</text>"#, py(up) - 4.0, esc(short));
        } else if tilt {
            let most = ((below - 12.0) / 0.72 / 4.3) as usize;
            let n = name(i);
            let n = if n.chars().count() > most { n.chars().take(most.saturating_sub(1)).collect::<String>() + "…" } else { n };
            let _ = write!(s, r#"<text transform="translate({:.2} {:.2}) rotate(-45)" text-anchor="end">{}</text>"#, x + 3.0, bottom + 9.0, esc(&n));
        } else {
            let _ = write!(s, r#"<text x="{x:.2}" y="{:.2}" text-anchor="middle">{}</text>"#, bottom + 12.0, esc(&name(i)));
        }
    }
    if o.by_value {
        for t in ticks(x0, x1, 6) {
            let x = left + (t - x0) / (x1 - x0) * (right - left);
            let _ = write!(s, r#"<path d="M{x:.2} {bottom:.2}v3" stroke="{text}" stroke-width=".7"/><text x="{x:.2}" y="{:.2}" text-anchor="middle">{}</text>"#, bottom + 12.0, fmt(t));
        }
        let ions = v.iter().all(|i| element(&i.label).is_some());
        let label = if !o.x.is_empty() { o.x.as_str() } else if ions { "Ionic radius (Å)" } else { "Value" };
        let _ = write!(s, r#"<text x="{:.2}" y="{:.2}" text-anchor="middle">{}</text>"#, (left + right) / 2.0, h - 6.0, esc(label));
    }
    let y_name = if o.y.is_empty() { y_name } else { &o.y };
    let _ = write!(s, r#"<path d="M{left} {top}V{bottom:.2}H{right}" fill="none" stroke="{text}" stroke-width=".7"/><text transform="translate(9 {:.2}) rotate(-90)" text-anchor="middle">{}</text></svg>"#, (top + bottom) / 2.0, esc(y_name));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, mean: f64) -> Item {
        Item { label: name.into(), color: [0; 3], mean, sd: 1.0, x: element(name).map(|e| e.1), group: group_of(name), values: vec![] }
    }

    #[test]
    fn names_give_groups_as_in_the_python_program() {
        for (name, group) in [("Tb (P1 Denoised)", "Tb"), ("Eu 5 mM", "Eu"), ("Eu3+ a", "Eu"), ("APO (P2 Denoised)", "APO"), ("Yeast", "Yeast"), ("Y (2)", "Y"), ("Image 3", "Image 3"), ("run/Dy (1)", "Dy")] {
            assert_eq!(group_of(name), group);
        }
    }

    #[test]
    fn replicates_are_put_together() {
        let g = grouped(&[item("Tb (1)", 10.0), item("Eu (1)", 3.0), item("Tb (2)", 14.0), item("Tb (3)", 12.0)]);
        assert_eq!(g.iter().map(|g| (g.label.as_str(), g.values.len(), g.mean)).collect::<Vec<_>>(), [("Tb", 3, 12.0), ("Eu", 1, 3.0)]);
        assert!((g[0].sd - 2.0).abs() < 1e-12 && (g[0].sem() - 2.0 / 3f64.sqrt()).abs() < 1e-12);
        assert!(g[1].sd.is_nan() && g[1].sem().is_nan()); // one image has no spread
        assert_eq!(g[0].x, Some(1.095));
    }

    #[test]
    fn the_chart_is_a_valid_picture() {
        let v = [item("Tb <1>", 10.0), item("Eu", -3.0), item("Other & more", 4.0)];
        for by_value in [false, true] {
            for points in [false, true] {
                let o = Chart { by_value, points, ..Default::default() };
                let svg = chart_svg(&grouped(&v), Some(&v[2]), &o, "Mean", &PAPER, (240.0, 160.0));
                assert!(!svg.contains("NaN") && !svg.contains("inf"), "{svg}");
                roxmltree::Document::parse(&svg).unwrap();
            }
        }
    }
}
