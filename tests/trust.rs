//! What a user relies on without seeing it: originals stay as they are, nothing is made up, and what is missing is said.
use lifscope::data::{self, CurveKey, Roi, SeriesRef, Shape};
use lifscope::lif::{Lif, MOSAIC, Pixel, X, Y, Z, Dim};
use lifscope::{czi, export, keep, movie, pictures, profile};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn made(name: &str) -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests")).join(name)
}

/// An empty folder that is removed in the end.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("lifscope-trust-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn copy(&self, name: &str) -> PathBuf {
        let to = self.0.join(Path::new(name).file_name().unwrap());
        std::fs::copy(made(name), &to).unwrap();
        to
    }
    fn sample(&self) -> PathBuf {
        let p = self.0.join("sample.lif");
        lifscope::sample::write(&p).unwrap();
        p
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn curve(file: &Arc<Lif>, idx: usize, ch: usize, roi: Option<Roi>) -> data::Curve {
    data::curve(&CurveKey { series: SeriesRef { file: file.clone(), idx }, ch, t: 0, roi })
}

fn line(c: &data::Curve, x: &[f64]) -> profile::Line {
    let l = profile::build(profile::Raw { label: "a".into(), color: [0; 3], x, mean: &c.mean, sd: &c.sd, base: None }, &Default::default(), 0.0);
    profile::Line { note: c.note.clone(), ..l }
}

#[test]
fn nothing_is_saved_over_an_open_original() {
    let d = Dir::new("originals");
    let stack = Lif::open(&d.sample()).unwrap();
    for name in ["images/gray.png", "images/photo.jpg", "images/plain_lzw.tif", "images/hyper_le.tif", "czi/hyper.czi"] {
        let p = d.copy(name);
        let before = std::fs::read(&p).unwrap();
        let open = if name.ends_with("czi") { czi::open(&p) } else { pictures::open(std::slice::from_ref(&p)) }.unwrap();
        // however the path is written
        let other = d.0.join(".").join("..").join(d.0.file_name().unwrap()).join(p.file_name().unwrap());
        for to in [&p, &other] {
            assert!(keep::is_original(to), "{name}");
            let tries = [
                keep::write(to, "x"),
                keep::write_table(to, "x"),
                export::save_picture(vec![255; 16], 2, 2, None, to),
                export::save_tiff(&stack, 1, to, |_| true),
                export::save_maps(to, (1, 1), &[("a".into(), vec![1.0])], None),
                movie::Movie::new(to, movie::Format::Gif, (2, 2), 5.0, None).map(drop),
            ];
            assert!(tries.iter().all(|r| r.as_ref().is_err_and(|e| e.contains("original"))), "{name}: {tries:?}");
        }
        assert_eq!(std::fs::read(&p).unwrap(), before, "{name}");
        drop(open);
        assert!(!keep::is_original(&p));
        keep::write(&p, "x").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"x");
    }
    // both files of a pair
    let pair = [d.copy("images/C1-split.tif"), d.copy("images/C2-split.tif")];
    let open = pictures::open(&pair).unwrap();
    assert!(pair.iter().all(|p| keep::is_original(p)));
    drop(open);
    let left: Vec<String> = std::fs::read_dir(&d.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".part")).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn an_export_that_fails_leaves_the_older_file() {
    let d = Dir::new("whole");
    let to = d.0.join("graph.svg");
    keep::write(&to, "old").unwrap();
    let f = Lif::open(&d.sample()).unwrap();
    assert_eq!(export::save_tiff(&f, 0, &to, |_| false), Err("Cancelled".into()));
    assert_eq!(std::fs::read(&to).unwrap(), b"old");
    export::save_figure("<svg/>", &to, 300.0).unwrap();
    assert_eq!(std::fs::read(&to).unwrap(), b"<svg/>");
    assert!(keep::write(&d.0.join("no folder").join("a.csv"), "x").is_err());
}

#[test]
fn a_stack_shows_lengths_only_where_the_file_has_them() {
    let d = Dir::new("sides");
    let f = Lif::open(&d.sample()).unwrap();
    let s = (*f.series[2]).clone();
    let ((w, h), n) = (s.size_px(), s.planes());
    let without = |ids: &[i32]| {
        let mut s = s.clone();
        s.dims.iter_mut().filter(|d| ids.contains(&d.id)).for_each(|d| d.unit = String::new());
        s
    };
    let look = |s: &lifscope::lif::Series| (data::sides(s, [10.0, 20.0, 30.0]), data::unscaled(s).is_some(), data::depth(s).1);
    assert_eq!(look(&s), (["x 10 µm", "y 20 µm", "z 30 µm"].map(String::from), false, "µm"));
    assert_eq!(look(&without(&[Z])), ([String::from("x 10 µm"), "y 20 µm".into(), format!("z {n} planes")], true, "planes"));
    let (sides, warned, unit) = look(&without(&[X, Y]));
    assert!(sides[0] == format!("x {w} px") && sides[1] == format!("y {h} px") && sides[2].ends_with("µm") && warned && unit == "µm", "{sides:?}");
    assert_eq!(look(&without(&[X, Y, Z])), ([format!("x {w} px"), format!("y {h} px"), format!("z {n} planes")], true, "planes"));
}

#[test]
fn damage_in_a_czi_file_leaves_values_empty_and_is_said() {
    let d = Dir::new("damage");
    let mut b = std::fs::read(made("czi/hyper.czi")).unwrap();
    let blocks: Vec<usize> = b.windows(14).enumerate().filter(|w| w.1 == b"ZISRAWSUBBLOCK").map(|w| w.0).collect();
    b[blocks[1]..blocks[1] + 14].fill(0);
    let p = d.0.join("damaged.czi");
    std::fs::write(&p, &b).unwrap();
    let (f, good) = (Arc::new(czi::open(&p).unwrap()), Arc::new(czi::open(&made("czi/hyper.czi")).unwrap()));
    let (mut lost, mut noted) = (0, 0);
    let s = f.series[0].clone();
    for ch in 0..s.channels.len() {
        for t in 0..s.times() {
            let of = |file: &Arc<Lif>| data::curve(&CurveKey { series: SeriesRef { file: file.clone(), idx: 0 }, ch, t, roi: None });
            let (c, want) = (of(&f), of(&good));
            noted += usize::from(c.note.contains("damaged (1 of 4 images)"));
            for (a, b) in c.mean.iter().zip(&want.mean) {
                if a.is_nan() && !b.is_nan() { lost += 1 } else { assert!(a == b || (a.is_nan() && b.is_nan())) }
            }
            if c.note.contains("damaged") {
                let text = profile::table(&[line(&c, &s.axis_values())], "z", ',');
                assert!(text.lines().next().unwrap().ends_with(",Note") && text.contains("damaged") && text.lines().any(|l| l.contains(",,,")), "{text}");
                assert!(!text.contains("NaN"));
                assert!(profile::peak_table(&[line(&c, &s.axis_values())], ',').contains("damaged"));
            }
        }
    }
    assert_eq!((lost, noted), (1, 1));
    assert!(s.damage().unwrap().contains("damaged") && good.series[0].damage().is_none());
    let tif = d.0.join("stack.tif");
    export::save_tiff(&f, 0, &tif, |_| true).unwrap();
    assert!(String::from_utf8_lossy(&std::fs::read(&tif).unwrap()).contains("damage=A block of pixels is damaged"));
    let again = pictures::open(std::slice::from_ref(&tif)).unwrap();
    assert_eq!((again.series[0].planes(), again.series[0].times()), (s.planes(), s.times()));
}

#[test]
fn series_that_a_cut_off_file_lost_are_named() {
    let d = Dir::new("cut");
    let whole = std::fs::read(d.sample()).unwrap();
    assert!(Lif::open(&d.0.join("sample.lif")).unwrap().warnings.is_empty());
    for (share, lost) in [(95, "1 of the 5"), (40, " of the 5")] {
        let p = d.0.join(format!("cut{share}.lif"));
        std::fs::write(&p, &whole[..whole.len() * share / 100]).unwrap();
        let f = Lif::open(&p).unwrap();
        let w = f.warnings.join(" ");
        assert!(!f.series.is_empty() && f.series.len() < 5 && w.contains(lost) && w.starts_with(&(5 - f.series.len()).to_string()), "{w}");
        for s in &f.series {
            assert!(!w.ends_with(&s.name), "{w}");
        }
    }
}

/// An uncompressed TIFF file with one image of one kind of number.
fn tiff(bits: u16, format: u16, w: u32, data: &[u8]) -> Vec<u8> {
    let tags: [(u16, u16, u32); 9] = [(256, 4, w), (257, 4, 1), (258, 3, bits as u32), (259, 3, 1), (262, 3, 1), (273, 4, 122), (277, 3, 1), (279, 4, data.len() as u32), (339, 3, format as u32)];
    let mut b = b"II*\0\x08\0\0\0".to_vec();
    b.extend((tags.len() as u16).to_le_bytes());
    for (tag, ty, v) in tags {
        b.extend(tag.to_le_bytes());
        b.extend(ty.to_le_bytes());
        b.extend(1u32.to_le_bytes());
        b.extend(v.to_le_bytes());
    }
    b.extend([0; 4]);
    assert_eq!(b.len(), 122);
    b.extend(data);
    b
}

#[test]
fn numbers_that_are_converted_are_said_to_be() {
    let d = Dir::new("numbers");
    let v = [16_777_215u32, 16_777_216, 16_777_217, 4_000_000_001];
    let p = d.0.join("u32.tif");
    std::fs::write(&p, tiff(32, 1, 4, &v.map(u32::to_le_bytes).concat())).unwrap();
    let f = pictures::open(std::slice::from_ref(&p)).unwrap();
    let got: Vec<f32> = f.series[0].plane(&f.map, 0, 0, 0).chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
    assert_eq!(got, [16_777_215.0, 16_777_216.0, 16_777_216.0, 4_000_000_000.0]); // exact up to 2^24, then the nearest
    let numbers = |f: &Lif| f.series[0].details.iter().find(|d| d.0 == "Numbers").map(|d| d.1.clone());
    assert!(numbers(&f).unwrap().contains("exact up to 16 777 216"));
    std::fs::write(d.0.join("f64.tif"), tiff(64, 3, 1, &0.1f64.to_le_bytes())).unwrap();
    assert!(numbers(&pictures::open(&[d.0.join("f64.tif")]).unwrap()).unwrap().starts_with("64-bit"));
    for exact in ["gray16.png", "float.tif", "hyper_le.tif", "signed.tif"] {
        assert_eq!(numbers(&pictures::open(&[made("images").join(exact)]).unwrap()), None, "{exact}");
    }
}

/// Mean and SD worked out the long way, over the pixels that some tile holds.
fn by_hand(v: &[f64]) -> (f64, f64) {
    let m = v.iter().sum::<f64>() / v.len() as f64;
    (m, (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt())
}

#[test]
fn what_was_never_recorded_does_not_count() {
    let f = Arc::new(czi::open(&made("czi/mosaic.czi")).unwrap());
    let mut open = 0;
    for idx in 0..f.series.len() {
        let s = &f.series[idx];
        let (w, h) = s.size_px();
        let there = |i: usize| s.recorded(&f.map, 0, 0, 0, (i % w, i / w));
        let px: Vec<f64> = s.plane(&f.map, 0, 0, 0).chunks_exact(s.pixel(0).bytes()).map(|b| if b.len() == 1 { b[0] as f64 } else { u16::from_le_bytes([b[0], b[1]]) as f64 }).collect();
        for roi in [None, Some(Roi { shape: Shape::Rect, x0: 0, y0: 0, x1: w as i32 / 2, y1: h as i32 }), Some(Roi { shape: Shape::Ellipse, x0: 3, y0: 2, x1: w as i32 - 1, y1: h as i32 - 2 })] {
            let inside: Vec<usize> = (0..w * h).filter(|i| roi.is_none_or(|r| r.contains((i % w) as f32 + 0.5, (i / w) as f32 + 0.5))).collect();
            let v: Vec<f64> = inside.iter().filter(|i| there(**i)).map(|i| px[*i]).collect();
            let c = curve(&f, idx, 0, roi);
            let want = by_hand(&v);
            assert!((c.mean[0] - want.0).abs() < 1e-9 * want.0 && (c.sd[0] - want.1).abs() < 1e-7 * want.1, "{idx}: {:?} instead of {want:?}", (c.mean[0], c.sd[0]));
            assert_eq!(c.note.contains("left out"), v.len() < inside.len(), "{}", c.note);
            open += inside.len() - v.len();
        }
    }
    assert!(open > 0);
}

#[test]
fn gaps_between_the_tiles_of_a_lif_mosaic_do_not_count() {
    let d = Dir::new("tiles");
    let mut f = Lif::open(&d.sample()).unwrap();
    let mut s = (*f.series[1]).clone();
    let (w, h) = s.size_px();
    let plain = Arc::new(Lif::open(&d.0.join("sample.lif")).unwrap());
    let want = curve(&plain, 1, 0, None);
    // the same tile twice, with 7 columns between them
    s.dims.push(Dim { id: MOSAIC, n: 2, origin: 0.0, length: 1.0, unit: String::new(), inc: 0 });
    s.mosaic = Some((vec![(0, 0), (0, w + 7)], (h, 2 * w + 7)));
    f.series[1] = Arc::new(s);
    let c = curve(&Arc::new(f), 1, 0, None);
    assert!((c.mean[0] - want.mean[0]).abs() < 1e-9 && (c.sd[0] - want.sd[0]).abs() < 1e-9);
    assert!(c.note.contains("left out") && want.note.is_empty());
}

#[test]
fn a_reduced_image_is_marked_in_every_export() {
    let d = Dir::new("reduced");
    let f = Arc::new(czi::open_within(&made("czi/mosaic.czi"), 2000.0).unwrap());
    assert_eq!(f.series[0].less.as_deref(), Some("reduced 2 times"));
    let c = curve(&f, 0, 0, None);
    assert!(profile::peak_table(&[line(&c, &[0.0])], ',').contains("reduced 2 times"));
    let p = d.0.join("reduced.tif");
    export::save_tiff(&f, 0, &p, |_| true).unwrap();
    assert!(String::from_utf8_lossy(&std::fs::read(p).unwrap()).contains("shown=reduced 2 times"));
}

#[test]
fn names_do_not_run_as_formulas() {
    for (name, cell) in [("=1+1", "'=1+1"), ("@x", "'@x"), ("+a,b", "\"'+a,b\""), ("-5", "-5"), ("-5 °C", "'-5 °C"), ("a\rb", "\"a\rb\""), ("Region 1", "Region 1")] {
        assert_eq!(profile::quote(name), cell);
    }
    let c = data::Curve { mean: vec![-1.5, 2.0], sd: vec![0.0, 0.5], note: String::new() };
    let l = profile::Line { label: "=cmd".into(), ..line(&c, &[-1.0, 2.0]) };
    assert_eq!(profile::table(std::slice::from_ref(&l), "x", ','), "x,'=cmd,'=cmd SD\n-1,-1.5,0\n2,2,0.5\n");
    assert_eq!(profile::for_paste(&profile::table(&[l], "x", '\t')), "x\t'=cmd\t'=cmd SD\n-1\t-1.5\t0\n2\t2\t0.5\n");
}

#[test]
fn a_missing_image_does_not_spoil_the_rest_of_the_curve() {
    let x: Vec<f64> = (0..40).map(|i| 500.0 + 2.0 * i as f64).collect();
    let y: Vec<f64> = x.iter().map(|x| 10.0 + 100.0 * (-0.5 * ((x - 540.0) / 8.0f64).powi(2)).exp()).collect();
    let mut gap = y.clone();
    gap[9] = f64::NAN;
    let build = |mean: &[f64], o: profile::Options| profile::build(profile::Raw { label: String::new(), color: [0; 3], x: &x, mean, sd: &[], base: None }, &o, x[9]);
    let o = profile::Options { fit: profile::Fit::Gauss(1), ..Default::default() };
    let (a, b) = (build(&y, o), build(&gap, o));
    assert!((a.peak.pos - b.peak.pos).abs() < 1e-9 && (a.peak.fwhm - b.peak.fwhm).abs() < 1e-9);
    let centre = |l: &profile::Line| match &l.fit { Some(profile::Fitted::Gauss(g)) => g.parts[0].centre, _ => f64::NAN };
    assert!((centre(&a) - 540.0).abs() < 1e-3 && (centre(&b) - 540.0).abs() < 1e-3);
    let smooth = build(&gap, profile::Options { smooth: true, ..Default::default() });
    assert_eq!(smooth.y.iter().filter(|v| v.is_nan()).count(), 1);
    // scaled to a value that is not there, there is no curve rather than an unscaled one
    let here = build(&gap, profile::Options { scale: profile::Scale::Here, ..Default::default() });
    assert!(here.y.iter().all(|v| v.is_nan()) && here.peak.height.is_nan());
    // a background without that image takes its neighbours along unharmed
    let l = profile::build(profile::Raw { label: String::new(), color: [0; 3], x: &x, mean: &y, sd: &[], base: Some((&x, &gap)) }, &profile::Options { background: profile::Background::Region, ..Default::default() }, 0.0);
    assert!(l.y.iter().enumerate().all(|(i, v)| if i == 9 { v.is_nan() } else { *v == 0.0 }));
}

#[test]
fn the_program_checks_itself() {
    lifscope::check().unwrap();
}

#[test]
fn pixel_kinds_are_as_expected() {
    // the made-up files these tests rely on
    let f = czi::open(&made("czi/hyper.czi")).unwrap();
    assert_eq!((f.series[0].planes(), f.series[0].times(), f.series[0].pixel(0)), (4, 3, Pixel::U16));
}

#[cfg(unix)]
#[test]
fn another_name_of_an_open_original_is_known() {
    let d = Dir::new("names");
    let (p, link, upper) = (d.0.join("scan.png"), d.0.join("link.png"), d.0.join("SCAN.png"));
    std::fs::copy(made("images/gray.png"), &p).unwrap();
    std::fs::hard_link(&p, &link).unwrap();
    let _open = lifscope::keep::Originals::new(&[&p]);
    assert!(lifscope::keep::is_original(&p) && lifscope::keep::is_original(&link));
    // the disk of a Mac does not tell upper from lower case, unlike that of Linux
    assert_eq!(lifscope::keep::is_original(&upper), upper.exists());
}
