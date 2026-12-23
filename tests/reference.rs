//! The maths against stored reference values, computed by the earlier Python program (reference.json), and the reader against a generated .lif.
use lifscope::data::{self, CurveKey, PlaneKey, Roi, SeriesRef, Shape};
use lifscope::lif::{Kind, Lif, Pixel};
use lifscope::{math, profile};
use serde_json::Value;
use std::sync::Arc;

fn reference() -> Value {
    serde_json::from_str(include_str!("reference.json")).unwrap()
}
fn list(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect()
}
fn close(a: &[f64], b: &[f64], rel: f64) {
    assert_eq!(a.len(), b.len());
    for (a, b) in a.iter().zip(b) {
        assert!((a.is_nan() && b.is_nan()) || (a - b).abs() <= rel * b.abs().max(1e-6), "{a} is not {b}");
    }
}

#[test]
fn smoothing_matches() {
    let r = reference();
    close(&math::savgol(&list(&r["y"]), 5, 2), &list(&r["savgol5"]), 1e-9);
    close(&math::savgol(&list(&r["y"]), 7, 2), &list(&r["savgol7"]), 1e-9);
}

#[test]
fn peaks_and_areas_match() {
    let r = reference();
    let (x, y) = (list(&r["x"]), list(&r["y"]));
    let p = math::peak(&x, &y, 0.0);
    close(&[p.pos, p.height, p.fwhm, p.centroid], &list(&r["peak"]), 1e-9);
    close(&[math::area(&x, &y), math::line_area(&x, &y, 550.0, 15.0).unwrap()], &[r["area"].as_f64().unwrap(), r["line_area"].as_f64().unwrap()], 1e-9);
    assert_eq!(math::line_area(&x, &y, 700.0, 5.0), None);
}

#[test]
fn fits_match() {
    let r = reference();
    let g = math::fit_gaussians(&list(&r["x"]), &list(&r["y"]), 2).unwrap();
    let mut got: Vec<f64> = g.parts.iter().flat_map(|c| [c.centre, c.fwhm, c.area]).collect();
    got.extend([g.baseline, g.r2]);
    close(&got, &list(&r["gauss"]), 1e-4);
    let e = math::fit_exponential(&list(&r["t"]), &list(&r["e"])).unwrap();
    close(&[e.last, e.amp, e.tau, e.half_time(), e.r2], &list(&r["exp"]), 1e-4);
}

#[test]
fn ratio_and_colours_match() {
    let r = reference();
    let line = |x: &str, y: &str| {
        let (x, y) = (list(&r[x]), list(&r[y]));
        profile::build(profile::Raw { label: "a".into(), color: [0; 3], x: &x, mean: &y, sd: &y, base: None }, &Default::default(), 0.0)
    };
    let d = profile::compare(&line("x", "y"), &line("xb", "yb"), profile::Compare::Ratio).unwrap();
    close(&d.y, &list(&r["ratio"]), 1e-9);
    for (w, v) in [390.0, 430.0, 470.0, 500.0, 550.0, 600.0, 720.0].iter().zip(r["wl"].as_array().unwrap()) {
        close(&math::wl_rgb(*w).map(f64::from), &list(v), 1e-6);
    }
}

fn sample(name: &str) -> Arc<Lif> {
    let p = std::env::temp_dir().join(format!("lifscope-test-{}-{name}.lif", std::process::id()));
    lifscope::sample::write(&p).unwrap();
    let f = Lif::open(&p).unwrap();
    #[cfg(not(windows))]
    std::fs::remove_file(p).unwrap();
    Arc::new(f)
}

#[test]
fn reads_every_kind_of_series() {
    let f = sample("kinds");
    let kinds: Vec<Kind> = f.series.iter().map(|s| s.kind()).collect();
    assert_eq!(kinds, [Kind::Lambda, Kind::Image, Kind::Stack, Kind::Time, Kind::Time]);
    let s = &f.series[0];
    assert_eq!((s.planes(), s.size_px(), s.pixel(0)), (30, (256, 256), Pixel::U16));
    close(&[s.axis_values()[0], s.axis_values()[29], s.pixel_um().unwrap()], &[410.0, 700.0, 0.5], 1e-9);
    assert_eq!((s.ex.as_deref(), s.em.as_deref()), (Some("405"), Some("410–710")));
    assert_eq!(f.series[1].channels[1].window, Some((520.0, 600.0)));
    assert_eq!(f.series[3].axis_values()[59], 118.0);
}

#[test]
fn curves_find_the_two_dyes() {
    let file = sample("curves");
    let key = CurveKey { series: SeriesRef { file, idx: 0 }, ch: 0, t: 0, roi: None };
    let c = data::curve(&key);
    let x = key.series.get().axis_values();
    let g = math::fit_gaussians(&x, &c.mean, 2).unwrap();
    assert!((g.parts[0].centre - 445.0).abs() < 12.0 && (g.parts[1].centre - 555.0).abs() < 12.0, "{g:?}");
}

#[test]
fn region_statistics_are_exact() {
    let (w, h) = (40usize, 30usize);
    let px: Vec<u8> = (0..w * h).map(|i| (i * 7 % 251) as u8).collect();
    for shape in [Shape::Rect, Shape::Ellipse] {
        let roi = Roi { shape, x0: 5, y0: 4, x1: 28, y1: 21 };
        let v: Vec<f64> = (0..w * h).filter(|i| roi.contains((i % w) as f32 + 0.5, (i / w) as f32 + 0.5)).map(|i| px[i] as f64).collect();
        let m = v.iter().sum::<f64>() / v.len() as f64;
        let sd = (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
        let got = data::stats(&px, Pixel::U8, (w, h), Some(roi));
        close(&[got.0, got.1], &[m, sd], 1e-9);
        let wide: Vec<u8> = px.iter().flat_map(|v| (*v as u16).to_le_bytes()).collect();
        assert_eq!(data::stats(&wide, Pixel::U16, (w, h), Some(roi)), got);
    }
}

#[test]
fn a_moved_region_stays_inside() {
    let r = Roi { shape: Shape::Rect, x0: 5, y0: 5, x1: 15, y1: 15 };
    let m = r.moved(100, -100, (40, 30));
    assert_eq!((m.x0, m.y0, m.x1, m.y1), (30, 0, 40, 10));
}

#[test]
fn reduced_planes_keep_the_mean() {
    let file = sample("reduce");
    let at = |reduce| data::plane(&PlaneKey { series: SeriesRef { file: file.clone(), idx: 2 }, ch: 1, k: 30, t: 0, reduce });
    let (full, small) = (at(1), at(4));
    assert_eq!((small.w, small.h), (40, 40));
    let mean = |p: &data::Plane| data::stats(&p.data, p.kind, (p.w, p.h), None).0;
    assert!((mean(&full) - mean(&small)).abs() < 0.3);
}

#[test]
fn damaged_files_give_a_message() {
    let p = std::env::temp_dir().join(format!("lifscope-bad-{}.lif", std::process::id()));
    lifscope::sample::write(&p).unwrap();
    let bytes = std::fs::read(&p).unwrap();
    std::fs::write(&p, &bytes[..bytes.len() / 2]).unwrap();
    assert!(Lif::open(&p).unwrap().series.len() < 5); // cut off: the complete series still open
    std::fs::write(&p, &bytes[..600]).unwrap();
    assert!(Lif::open(&p).is_err());
    std::fs::write(&p, b"not a lif file at all").unwrap();
    assert!(Lif::open(&p).err().unwrap().contains("not a Leica"));
    std::fs::remove_file(p).unwrap();
}

#[test]
fn one_time_per_frame() {
    use lifscope::lif::per_frame;
    let want = Some(vec![0.0, 1.3, 2.6]);
    assert_eq!(per_frame(vec![0.0, 1.3, 2.6], 3), want);
    assert_eq!(per_frame(vec![0.0, 0.0, 1.3, 1.3, 2.6, 2.6], 3), want); // frame by frame
    assert_eq!(per_frame(vec![0.0, 1.3, 2.6, 0.0, 1.3, 2.6], 3), want); // channel by channel
    assert_eq!(per_frame(vec![0.0, 1.0], 3), None);
    assert_eq!(per_frame(vec![0.0; 6], 3), None);
}
