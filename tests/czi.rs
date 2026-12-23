//! Zeiss .czi files against czifile. The files in tests/czi are made up, one for every packing and layout;
//! expected.json holds what czifile 2026.12.12 reads from them.
use lifscope::czi;
use lifscope::lif::{Kind, Lif, Pixel, T, Z};
use std::path::PathBuf;

fn path(name: &str) -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/czi")).join(name)
}

fn open(name: &str) -> Lif {
    czi::open(&path(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn values(f: &Lif, series: usize, c: usize, k: usize, t: usize) -> Vec<f64> {
    let s = &f.series[series];
    let raw = s.plane(&f.map, c, k, t);
    match s.pixel(c) {
        Pixel::U8 => raw.iter().map(|v| *v as f64).collect(),
        Pixel::U16 => raw.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]]) as f64).collect(),
        Pixel::F32 => raw.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64).collect(),
    }
}

/// The sum of the pixels, and one that changes when they move.
fn sums(v: &[f64]) -> [f64; 2] {
    [v.iter().sum(), v.iter().enumerate().map(|(i, x)| x * (i % 97) as f64).sum()]
}

#[test]
fn every_packing_and_layout_gives_the_pixels_czifile_reads() {
    let expected: serde_json::Value = serde_json::from_str(include_str!("czi/expected.json")).unwrap();
    for (name, series) in expected.as_object().unwrap() {
        let f = open(name);
        let lambda = f.series[0].kind() == Kind::Lambda;
        let series = series.as_array().unwrap();
        assert_eq!(f.series.len(), series.len() + usize::from(lambda), "{name}");
        for (i, e) in series.iter().enumerate() {
            let s = &f.series[i];
            assert_eq!(s.size_px(), (e["size"][0].as_u64().unwrap() as usize, e["size"][1].as_u64().unwrap() as usize), "{name}");
            let samples = e["n"][3].as_u64().unwrap() as usize;
            for (key, want) in e["planes"].as_object().unwrap() {
                let at: Vec<usize> = key.split(',').map(|v| v.parse().unwrap()).collect();
                let [c, z, t, sample] = at[..] else { panic!("{name}") };
                let got = match s.kind() {
                    // the transmission channel comes first in the file and is a series of its own here
                    Kind::Lambda if c == 0 => values(&f, 1, 0, t, 0),
                    Kind::Lambda => values(&f, 0, 0, c - 1, t),
                    Kind::Time => values(&f, i, c * samples + sample, t, 0),
                    _ => values(&f, i, c * samples + sample, z, t),
                };
                // two JPEG readers may round a pixel differently
                let loose = if matches!((name.as_str(), c), ("packings8.czi", 2) | ("colour.czi", 1)) { got.len() as f64 * 0.5 } else { 0.0 };
                for (by, (a, b)) in [1.0, 48.0].iter().zip(sums(&got).iter().zip(want.as_array().unwrap())) {
                    let b = b.as_f64().unwrap();
                    assert!((a - b).abs() <= loose * by + b.abs() * 1e-6, "{name}, series {i}, {key}: {a} instead of {b}");
                }
            }
        }
        assert!(f.series.iter().skip(1).all(|s| s.blocks.as_ref().unwrap().trouble.lock().unwrap().is_none()), "{name}");
    }
}

#[test]
fn a_spectral_scan_is_a_lambda_scan() {
    let f = open("lambda.czi");
    let s = &f.series[0];
    assert_eq!((s.kind(), s.unit(), s.planes(), s.times(), s.channels.len()), (Kind::Lambda, "nm", 12, 2, 1));
    let x = s.axis_values();
    assert!((x[0] - 500.0).abs() < 1e-6 && (x[11] - 598.0).abs() < 0.2, "{x:?}");
    assert!((s.band.unwrap() - 8.9).abs() < 0.2);
    assert_eq!(s.ex.as_deref(), Some("405"));
    assert_eq!((f.series[1].kind(), f.series[1].channels[0].detector.as_deref()), (Kind::Time, Some("T-PMT")));
}

#[test]
fn times_steps_and_names_come_from_the_file() {
    let f = open("hyper.czi");
    let s = &f.series[0];
    assert_eq!((s.kind(), s.planes(), s.times(), s.unit()), (Kind::Stack, 4, 3, "µm"));
    assert!((s.pixel_um().unwrap() - 0.25).abs() < 1e-9 && (s.dim(Z).unwrap().step_um().unwrap() - 0.5).abs() < 1e-9);
    // the file counts its frames from 2, and in days
    let t = s.stamps.as_ref().unwrap();
    assert!(t.iter().zip([0.0, 2.5, 7.0]).all(|(a, b)| (a - b).abs() < 1e-3), "{t:?}");
    assert_eq!(s.dim(T).unwrap().unit, "s");
    assert_eq!(s.channels.iter().map(|c| c.detector.as_deref().unwrap()).collect::<Vec<_>>(), ["Eu", "Tb"]);
    assert!(s.details.iter().any(|d| d.0 == "Not recorded" && d.1.starts_with("1 ")));
    let names = |n| open(n).series.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    assert_eq!(names("mosaic.czi"), ["B2, P1", "B3, P1"]);
    assert_eq!(names("phases.czi"), ["phases, phase 1", "phases, phase 2", "phases, phase 3"]);
    // nothing is made up where the file says nothing
    assert_eq!(open("packings8.czi").series[0].pixel_um(), None);
}

#[test]
fn an_image_that_is_too_large_opens_from_its_reduced_copy() {
    let f = czi::open_within(&path("mosaic.czi"), 2000.0).unwrap();
    let s = &f.series[0];
    assert_eq!(s.size_px(), (44, 22));
    assert!((s.pixel_um().unwrap() - 0.5).abs() < 1e-9);
    assert!(s.details.iter().any(|d| d.0 == "Resolution" && d.1.contains("reduced 2 times")));
    let e = czi::open_within(&path("colour.czi"), 100.0).err().unwrap();
    assert!(e.contains("too large"), "{e}");
}

#[test]
fn what_cannot_be_read_is_said() {
    let e = czi::open(&path("unreadable.czi")).err().unwrap();
    assert!(e.contains("cannot be read"), "{e}");
    // a file cut off or damaged anywhere opens in part or gives a message, but never stops the program
    let dir = std::env::temp_dir().join(format!("lifscope czi {}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let to = dir.join("damaged.czi");
    for name in ["mosaic.czi", "packings16.czi", "lambda.czi", "phases.czi"] {
        let whole = std::fs::read(path(name)).unwrap();
        for i in 0..150 {
            let mut b = whole.clone();
            if i % 3 == 0 {
                b.truncate(whole.len() * i / 150);
            } else {
                (0..12).for_each(|k| b[(i * 7919 + k * 104_729 * (i + 1)) % whole.len()] ^= 1 << (k % 8));
            }
            std::fs::write(&to, &b).unwrap();
            if let Ok(f) = czi::open(&to) {
                for s in &f.series {
                    for ch in 0..s.channels.len() {
                        let (w, h) = s.size_px();
                        assert_eq!(s.plane(&f.map, ch, s.planes() - 1, s.times() - 1).len(), w * h * s.pixel(ch).bytes());
                    }
                }
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
    // a block that is damaged leaves the rest and says so
    let mut b = std::fs::read(path("packings16.czi")).unwrap();
    let at = b.windows(4).position(|w| w == [0x28, 0xb5, 0x2f, 0xfd]).unwrap();
    b[at] = 0;
    let to = std::env::temp_dir().join(format!("lifscope {}.czi", std::process::id()));
    std::fs::write(&to, &b).unwrap();
    let f = czi::open(&to).unwrap();
    let s = &f.series[0];
    assert!(values(&f, 0, 3, 0, 0).iter().all(|v| *v == 0.0) && values(&f, 0, 0, 0, 0).iter().any(|v| *v > 0.0));
    assert!(s.blocks.as_ref().unwrap().trouble.lock().unwrap().as_ref().unwrap().contains("cannot be unpacked"));
    drop(f);
    std::fs::remove_file(&to).unwrap();
}

#[test]
fn the_value_under_the_pointer_is_the_one_in_the_image() {
    for name in ["mosaic.czi", "colour.czi", "coarse.czi", "fine.czi", "stackblock.czi", "numbers.czi", "lambda.czi"] {
        let f = open(name);
        for s in &f.series {
            let (w, h) = s.size_px();
            for ch in 0..s.channels.len() {
                let (k, bpp) = (s.planes() / 2, s.pixel(ch).bytes());
                let plane = s.plane(&f.map, ch, k, 0);
                for (i, want) in plane.chunks_exact(bpp).enumerate() {
                    assert_eq!(*s.one(&f.map, ch, k, 0, (i % w, i / w)).unwrap(), *want, "{name}, channel {ch}, pixel {i} of {w} × {h}");
                }
            }
        }
    }
}
