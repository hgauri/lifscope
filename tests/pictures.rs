//! Every kind of TIFF, PNG and JPEG file against the pixels it was written with (tests/images, made with tifffile and Pillow).
use lifscope::lif::{Kind, Lif, Pixel};
use lifscope::pictures;
use std::path::PathBuf;

fn image(name: &str) -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/images")).join(name)
}

fn open(name: &str) -> Lif {
    let mut files = vec![image(name)];
    if name.starts_with("C1-") {
        files.push(image(&name.replace("C1", "C2")));
    }
    let groups = pictures::groups(files);
    assert_eq!(groups.len(), 1);
    pictures::open(&groups[0]).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn values(f: &Lif, c: usize, z: usize, t: usize) -> Vec<f64> {
    let s = &f.series[0];
    let raw = if s.kind() == Kind::Time { s.plane(&f.map, c, t, 0) } else { s.plane(&f.map, c, z, t) };
    match s.pixel(c) {
        Pixel::U8 => raw.iter().map(|v| *v as f64).collect(),
        Pixel::U16 => raw.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]]) as f64).collect(),
        Pixel::F32 => raw.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64).collect(),
    }
}

#[test]
fn every_format_gives_the_pixels_it_was_written_with() {
    let expected: serde_json::Value = serde_json::from_str(include_str!("images/expected.json")).unwrap();
    for (name, e) in expected.as_object().unwrap() {
        let f = open(name);
        let s = &f.series[0];
        let shape: Vec<usize> = e["shape"].as_array().unwrap().iter().map(|v| v.as_u64().unwrap() as usize).collect();
        let [nt, nz, nc, h, w] = shape[..] else { panic!("{name}") };
        assert_eq!((s.size_px(), s.channels.len()), ((w, h), nc), "{name}");
        assert_eq!(s.planes() * s.times(), nt * nz, "{name}");
        for i in 0..nt * nz * nc {
            let v = values(&f, i % nc, i / nc % nz, i / nc / nz);
            let near = |a: f64, b: &serde_json::Value, by: f64| {
                let b = b.as_f64().unwrap();
                assert!((a - b).abs() <= by + b.abs() * 1e-5, "{name}, plane {i}: {a} instead of {b}");
            };
            // two JPEG readers may round a pixel differently
            let loose = if name.ends_with("jpg") { 2.0 } else { 0.0 };
            near(v.iter().sum(), &e["sums"][i], loose * 0.25 * (w * h) as f64);
            near(v[3 * w + 5], &e["corner"][i], loose);
        }
    }
}

#[test]
fn calibration_comes_from_the_file() {
    for name in ["hyper_be.tif", "hyper_le.tif", "one_ifd.tif"] {
        let f = open(name);
        let s = &f.series[0];
        assert_eq!((s.kind(), s.unit(), s.times()), (Kind::Stack, "µm", 2), "{name}");
        assert!((s.pixel_um().unwrap() - 0.25).abs() < 1e-9 && (s.axis_values()[2] - 1.0).abs() < 1e-9, "{name}");
        assert_eq!(s.dim(lifscope::lif::T).unwrap().values(), [0.0, 2.5]);
    }
    let f = open("ome.tif");
    let s = &f.series[0];
    assert!((s.pixel_um().unwrap() - 0.2).abs() < 1e-9 && (s.axis_values()[1] - 1.5).abs() < 1e-9);
    assert_eq!(s.channels[1].detector.as_deref(), Some("Eu"));
    let f = open("plain_lzw.tif");
    let s = &f.series[0];
    assert_eq!((s.kind(), s.unit(), s.pixel_um(), s.axis_values()[0]), (Kind::Time, "", None, 1.0)); // numbered, nothing invented
    let f = open("C1-split.tif");
    assert_eq!((f.series[0].name.as_str(), f.series[0].axis_values()[2]), ("split", 6.0));
}

#[test]
fn colours_come_from_the_file() {
    let names = |n: &str| open(n).series[0].channels.iter().map(|c| c.lut.clone()).collect::<Vec<_>>();
    assert_eq!(names("palette_lzw.tif"), ["Green"]);
    assert_eq!(names("luts.tif"), ["Cyan", "Magenta"]);
    assert_eq!(names("rgb_lzw.tif"), ["Photo red", "Photo green", "Photo blue"]);
    assert_eq!(names("gray16.png"), ["Gray"]);
}

#[test]
fn damaged_images_give_a_message() {
    for name in ["hyper_be.tif", "plain_lzw.tif", "gray.png", "photo.jpg"] {
        let bytes = std::fs::read(image(name)).unwrap();
        for keep in [0, 3, 40, bytes.len() / 2, bytes.len() - 60] {
            let p = std::env::temp_dir().join(format!("lifscope-cut-{}-{keep}-{name}", std::process::id()));
            std::fs::write(&p, &bytes[..keep]).unwrap();
            let _ = pictures::open(std::slice::from_ref(&p)); // a message or fewer planes, never a crash
            std::fs::remove_file(p).unwrap();
        }
    }
}

#[test]
fn a_saved_stack_opens_again() {
    let f = open("hyper_be.tif");
    let p = std::env::temp_dir().join(format!("lifscope-again-{}.tif", std::process::id()));
    lifscope::export::save_tiff(&f, 0, &p, |_| true).unwrap();
    let g = pictures::open(std::slice::from_ref(&p)).unwrap();
    assert_eq!(values(&f, 1, 2, 1), values(&g, 1, 2, 1));
    assert_eq!(g.series[0].pixel_um(), f.series[0].pixel_um());
    drop(g);
    std::fs::remove_file(p).unwrap();
}
