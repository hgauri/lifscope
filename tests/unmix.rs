//! Spectral unmixing against the earlier Python program (unmix.json), on the lambda scan of the built-in sample.
use lifscope::data::{Roi, SeriesRef, Shape};
use lifscope::lif::Lif;
use lifscope::unmix::{self, Scan, Skip, Unmixed};
use serde_json::Value;
use std::sync::Arc;

fn reference() -> Value {
    serde_json::from_str(include_str!("unmix.json")).unwrap()
}

fn sample(name: &str) -> (Scan, Option<f64>) {
    let p = std::env::temp_dir().join(format!("lifscope-unmix-{}-{name}.lif", std::process::id()));
    lifscope::sample::write(&p).unwrap();
    let s = SeriesRef { file: Arc::new(Lif::open(&p).unwrap()), idx: 0 };
    let out = (unmix::scan(&s, 0, 0), s.get().band);
    drop(s);
    std::fs::remove_file(p).unwrap();
    out
}

fn list(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect()
}

fn near(a: &[f64], b: &[f64], by: f64, what: &str) {
    assert_eq!(a.len(), b.len(), "{what}");
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        assert!((a - b).abs() <= by * b.abs().max(1.0), "{what} {i}: {a} instead of {b}");
    }
}

fn gauss(c: f64, w: f64) -> (Vec<f64>, Vec<f64>) {
    (400..760).map(|x| (x as f64, (-0.5 * ((x as f64 - c) / w).powi(2)).exp())).unzip()
}

fn refs(s: &Scan, band: Option<f64>, r: &Value) -> Vec<Vec<f64>> {
    let mut out = vec![];
    for (i, f) in r["fine"].as_array().unwrap().iter().enumerate() {
        let (x, y) = gauss(f[1].as_f64().unwrap(), f[2].as_f64().unwrap());
        let y = unmix::resample(&s.xs, &x, &y, band);
        near(&y, &list(&r["resampled"][i]), 1e-9, "resampled");
        out.push(unmix::unit_peak(&y));
    }
    out
}

fn same(got: &Unmixed, want: &Value, r: &Value, w: usize) {
    assert_eq!(got.fitted as u64, want["n"].as_u64().unwrap());
    near(&[got.r2], &[want["r2"].as_f64().unwrap()], 1e-9, "R²");
    let at: Vec<usize> = r["points"].as_array().unwrap().iter().map(|p| p[1].as_u64().unwrap() as usize * w + p[0].as_u64().unwrap() as usize).collect();
    near(&at.iter().map(|p| got.rest[*p] as f64).collect::<Vec<_>>(), &list(&want["resid"]), 1e-5, "rest");
    for (i, m) in got.maps.iter().enumerate() {
        near(&at.iter().map(|p| m[*p] as f64).collect::<Vec<_>>(), &list(&want["maps"][i]), 1e-5, "map");
        near(&[m.iter().map(|v| *v as f64).sum()], &[want["sums"][i].as_f64().unwrap()], 1e-6, "sum");
    }
}

#[test]
fn amounts_match() {
    let (r, (s, band)) = (reference(), sample("amounts"));
    assert_eq!(band, Some(10.0));
    let refs = refs(&s, band, &r);
    let (x, y): (Vec<f64>, Vec<f64>) = (0..15).map(|i| (405.0 + 20.0 * i as f64, 1.0 + 2.0 * i as f64 / 14.0)).unzip();
    near(&unmix::resample(&s.xs, &x, &y, band), &list(&r["coarse"]), 1e-9, "a coarse reference");
    let all = vec![true; s.pixels()];
    let got = unmix::unmix(&s, &refs, true, &all).unwrap();
    same(&got, &r["nonneg"], &r, s.w);
    same(&unmix::unmix(&s, &refs, false, &all).unwrap(), &r["free"], &r, s.w);
    let roi = Roi { shape: Shape::Rect, x0: 30, y0: 20, x1: 200, y1: 220 };
    same(&unmix::unmix(&s, &refs, true, &unmix::mask(&s, &Skip { below: 0.1, full: None, roi: Some(roi) })).unwrap(), &r["masked"], &r, s.w);
    let colors = [[255, 190, 70], [105, 180, 255], [120, 220, 150]];
    let rgb = unmix::overlay(&got.maps.iter().map(Vec::as_slice).zip(colors).collect::<Vec<_>>());
    for (p, want) in r["points"].as_array().unwrap().iter().zip(r["overlay"].as_array().unwrap()) {
        let at = 3 * (p[1].as_u64().unwrap() as usize * s.w + p[0].as_u64().unwrap() as usize);
        near(&rgb[at..at + 3].iter().map(|v| *v as f64).collect::<Vec<_>>(), &list(want), 0.01, "overlay");
    }
}

#[test]
fn shapes_and_components_match() {
    let (r, (s, band)) = (reference(), sample("shapes"));
    let refs = refs(&s, band, &r);
    let all = vec![true; s.pixels()];
    for a in r["angles"].as_array().unwrap() {
        let i = |k: usize| a[k].as_u64().unwrap() as usize;
        near(&[unmix::angle(&refs[i(0)], &refs[i(1)])], &[a[2].as_f64().unwrap()], 1e-9, "angle");
    }
    let (y, n) = unmix::brightest(&s, 25.0);
    assert_eq!(n as u64, r["bright"][1].as_u64().unwrap());
    near(&y, &list(&r["bright"][0]), 1e-9, "brightest");
    let (share, n) = unmix::components(&s, &all);
    assert_eq!(n as u64, r["pca"][1].as_u64().unwrap());
    near(&share[..6], &list(&r["pca"][0]), 1e-7, "components");
    let class = unmix::classify(&s, &refs, &all, Some(30.0));
    let count: Vec<f64> = [None, Some(0), Some(1), Some(2)].iter().map(|c| class.iter().filter(|v| *v == c).count() as f64).collect();
    near(&count, &list(&r["classes"]), 1e-3, "classes");
}

/// The search starts in random directions, so the spectra agree only closely.
#[test]
fn spectra_found_without_references_match() {
    let (r, (s, _)) = (reference(), sample("found"));
    let all = vec![true; s.pixels()];
    let found = unmix::purest(&s, 2, &all).unwrap();
    for (i, y) in found.iter().enumerate() {
        assert!(unmix::angle(y, &list(&r["vca"][i])) < 1.5, "{}", unmix::angle(y, &list(&r["vca"][i])));
    }
    let better = unmix::refine(&s, &found, &all, |_| true).unwrap();
    for (i, y) in better.iter().enumerate() {
        assert!(unmix::angle(y, &list(&r["mcr"][i])) < 1.5, "{}", unmix::angle(y, &list(&r["mcr"][i])));
    }
    assert!((unmix::unmix(&s, &better, true, &all).unwrap().r2 - r["mcr_r2"].as_f64().unwrap()).abs() < 1e-3);
}

#[test]
fn equal_references_share_the_amount() {
    let r = vec![vec![0.0, 1.0, 0.5], vec![0.0, 1.0, 0.5]];
    let (c, sum) = unmix::fit(&[0.0, 4.0, 2.0], &r, true);
    near(&c, &[2.0, 2.0], 1e-9, "amounts");
    near(&sum, &[0.0, 4.0, 2.0], 1e-9, "sum");
}

#[test]
fn reads_spectra_from_text() {
    let got = unmix::read_spectra("\u{feff}wavelength;EGFP;EGFP SD;\"mCherry\"\n500;2;0.1;\n\n490; 1.5;9;1\n510;1;1;3\n# note\n");
    assert_eq!(got.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), ["EGFP", "mCherry"]);
    assert_eq!((&got[0].1, &got[0].2), (&vec![490.0, 500.0, 510.0], &vec![1.5, 2.0, 1.0]));
    assert_eq!((&got[1].1, &got[1].2), (&vec![490.0, 510.0], &vec![1.0, 3.0]));
    assert_eq!(unmix::read_spectra("400 1").len() + unmix::read_spectra("a,b\n1,2").len(), 0);
}
