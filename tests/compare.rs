//! Replicates against the earlier Python program (compare.json), and movies read back.
use lifscope::compare::{Item, element, group_of, grouped};
use lifscope::data::{CurveKey, Roi, SeriesRef, Shape, curve};
use lifscope::lif::Lif;
use lifscope::movie::{Format, Movie};
use serde_json::Value;
use std::sync::Arc;

#[test]
fn replicates_match_python() {
    let r: Value = serde_json::from_str(include_str!("compare.json")).unwrap();
    let list = |k: &str| r[k].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect::<Vec<_>>();
    let p = std::env::temp_dir().join(format!("lifscope-compare-{}.lif", std::process::id()));
    lifscope::sample::write(&p).unwrap();
    let s = SeriesRef { file: Arc::new(Lif::open(&p).unwrap()), idx: 4 };
    let of = |k: &str| {
        let v: Vec<i32> = list(k).iter().map(|v| *v as i32).collect();
        curve(&CurveKey { series: s.clone(), ch: 0, t: 0, roi: Some(Roi { shape: Shape::Rect, x0: v[0], y0: v[1], x1: v[2], y1: v[3] }) })
    };
    let (c, b) = (of("rect"), of("bg"));
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9 * b.abs().max(1.0), "{a} instead of {b}");
    let mut items = vec![];
    for (i, k) in list("frames").iter().map(|k| *k as usize).enumerate() {
        let name = r["names"][i].as_str().unwrap();
        near(c.mean[k] - b.mean[k], list("mean")[i]);
        near(c.sd[k], list("sd")[i]);
        items.push(Item { label: name.into(), color: [0; 3], mean: c.mean[k] - b.mean[k], sd: c.sd[k], x: element(name).map(|e| e.1), group: group_of(name), values: vec![] });
    }
    let groups = grouped(&items);
    let want = r["groups"].as_array().unwrap();
    assert_eq!(groups.len(), want.len());
    for (g, w) in groups.iter().zip(want) {
        assert_eq!(g.label, w["name"].as_str().unwrap());
        assert_eq!(g.values.len() as u64, w["n"].as_u64().unwrap());
        near(g.mean, w["mean"].as_f64().unwrap());
        near(g.sd, w["sd"].as_f64().unwrap());
        near(g.sem(), w["sem"].as_f64().unwrap());
        assert_eq!(g.x, w["x"].as_f64());
    }
    drop(s);
    std::fs::remove_file(p).unwrap();
}

/// Files on their way to a path.
fn unfinished(p: &std::path::Path) -> usize {
    let stem = p.file_stem().unwrap().to_string_lossy().into_owned() + ".";
    std::fs::read_dir(p.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(&stem) && n.contains(".part.")).count()
}

/// Frames of odd size, each brighter than the one before.
fn write(p: &std::path::Path, f: Format) {
    let mut m = Movie::new(p, f, (33, 21), 5.0, None).unwrap();
    for i in 0..4u8 {
        m.add([60 * i, 60 * i, 60 * i, 255].repeat(33 * 21)).unwrap();
    }
    m.finish().unwrap();
}

#[test]
fn gif_and_avi_hold_every_frame() {
    use image::AnimationDecoder;
    let p = std::env::temp_dir().join(format!("lifscope-movie-{}", std::process::id()));
    let (gif, avi) = (p.with_extension("gif"), p.with_extension("avi"));
    write(&gif, Format::Gif);
    let d = image::codecs::gif::GifDecoder::new(std::io::BufReader::new(std::fs::File::open(&gif).unwrap())).unwrap();
    let frames = d.into_frames().collect_frames().unwrap();
    assert_eq!(frames.iter().map(|f| f.buffer().get_pixel(10, 10).0[0]).collect::<Vec<_>>(), [0, 60, 120, 180]);
    assert_eq!(frames[0].delay().numer_denom_ms(), (200, 1));

    write(&avi, Format::Avi);
    let b = std::fs::read(&avi).unwrap();
    let u = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    assert_eq!(u(4) + 8, b.len());
    // the index names every picture; positions count from the word movi
    let index = 220 + u(216);
    assert_eq!(&b[index..index + 4], b"idx1");
    assert_eq!(u(index + 4), 4 * 16);
    for i in 0..4 {
        let (from, n) = (220 + u(index + 8 + 16 * i + 8), u(index + 8 + 16 * i + 12));
        assert_eq!(&b[from..from + 4], b"00dc");
        let j = image::load_from_memory(&b[from + 8..from + 8 + n]).unwrap().to_rgb8();
        assert_eq!(j.dimensions(), (33, 21));
        assert!(j.get_pixel(10, 10).0[0].abs_diff(60 * i as u8) < 3);
    }
    assert_eq!(unfinished(&avi), 0);
    std::fs::remove_file(gif).unwrap();
    std::fs::remove_file(avi).unwrap();
}

#[test]
fn an_unfinished_movie_leaves_nothing_behind() {
    let p = std::env::temp_dir().join(format!("lifscope-stopped-{}.avi", std::process::id()));
    let mut m = Movie::new(&p, Format::Avi, (8, 8), 5.0, None).unwrap();
    m.add(vec![255; 8 * 8 * 4]).unwrap();
    assert_eq!(unfinished(&p), 1);
    drop(m);
    assert!(!p.exists() && unfinished(&p) == 0);
}
