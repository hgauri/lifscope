//! Finding, following and measuring beads and the diffusion fits against the earlier Python program (beads.json), on the built-in sample.
use lifscope::beads::{self, Beads, Rings, Search};
use lifscope::data::SeriesRef;
use lifscope::diffusion;
use lifscope::lif::Lif;
use serde_json::Value;
use std::sync::Arc;

fn reference() -> Value {
    serde_json::from_str(include_str!("beads.json")).unwrap()
}

fn sample(name: &str) -> SeriesRef {
    let p = std::env::temp_dir().join(format!("lifscope-beads-{}-{name}.lif", std::process::id()));
    lifscope::sample::write(&p).unwrap();
    let file = Arc::new(Lif::open(&p).unwrap());
    #[cfg(not(windows))]
    std::fs::remove_file(p).unwrap();
    SeriesRef { file, idx: 4 }
}

fn near(a: f64, b: &Value, by: f64, what: &str) {
    match b.as_f64() {
        Some(b) => assert!((a - b).abs() <= by, "{what}: {a} instead of {b}"),
        None => assert!(!a.is_finite(), "{what}: {a} instead of nothing"),
    }
}

fn follows_like_the_python_program(name: &str, ch: usize) {
    let (s, r) = (sample(name), &reference()[name]);
    let t0 = r["t0"].as_u64().unwrap() as usize;
    let mut found = beads::detect(&beads::image(&s, ch, t0, 0), &Search::default());
    let want = r["found"].as_array().unwrap();
    assert_eq!(found.len(), want.len());
    // in the order of the Python program, which counts by height alone
    let by = |w: &Value, c: &beads::Circle| (c.x - w[0].as_f64().unwrap()).hypot(c.y - w[1].as_f64().unwrap());
    found = want.iter().map(|w| *found.iter().min_by(|a, b| by(w, a).total_cmp(&by(w, b))).unwrap()).collect();
    for (i, (c, w)) in found.iter().zip(want).enumerate() {
        for (j, v) in [c.x, c.y, c.r].into_iter().enumerate() {
            near(v, &w[j], 0.51, &format!("bead {i}, value {j}"));
        }
        near(c.score, &w[3], 0.03, "score");
    }
    let n = s.get().planes();
    let tracks = beads::track(|t| beads::image(&s, ch, t, 0), n, &found, t0, || true).unwrap();
    for (i, t) in tracks.iter().enumerate() {
        let mut off = vec![];
        for (k, at) in t.iter().enumerate() {
            let w = &r["tracks"][i][k];
            let edge = k > 0 && r["tracks"][i][k - 1].is_null() != w.is_null() || k + 1 < n && r["tracks"][i][k + 1].is_null() != w.is_null();
            assert!(edge || at.is_none() == w.is_null(), "bead {i}, frame {k}: {at:?} instead of {w}");
            if let (Some(c), false) = (at, w.is_null()) {
                off.push((c[0] - w[0].as_f64().unwrap()).hypot(c[1] - w[1].as_f64().unwrap()));
                near(c[2], &w[2], 1.01, &format!("radius of bead {i} in frame {k}"));
            }
        }
        off.sort_by(f64::total_cmp);
        assert!(off[off.len() / 2] < 0.3 && off[off.len() - 1] < 1.6, "bead {i}: {off:?}");
    }
}

#[test]
fn follows_beads_in_transmitted_light() {
    follows_like_the_python_program("light", 1);
}

#[test]
fn follows_beads_in_fluorescence() {
    follows_like_the_python_program("dye", 0);
}

/// Measured along the tracks of the Python program, so that only the measuring is compared.
#[test]
fn curves_profiles_and_fits_match() {
    let (s, r) = (sample("fits"), &reference()["dye"]);
    let tracks: Vec<beads::Track> = r["tracks"].as_array().unwrap().iter().map(|t| t.as_array().unwrap().iter().map(|c| (!c.is_null()).then(|| [0, 1, 2].map(|i| c[i].as_f64().unwrap()))).collect()).collect();
    let found = r["found"].as_array().unwrap().iter().map(|c| beads::Circle { x: c[0].as_f64().unwrap(), y: c[1].as_f64().unwrap(), r: c[2].as_f64().unwrap(), score: 1.0 }).collect();
    let b = Beads { ch: 0, k: 20, t: 0, found, tracks: Some(tracks) };
    let how = Rings { n: 40, far: 1.0 };
    let (m, rings) = (beads::measure(&s, &b, 0, 0.85), beads::radial(&s, &b, 0, how));
    let times = s.get().axis_values();
    for i in 0..b.found.len() {
        for k in 0..60 {
            let w = &r["curve"][i][k];
            near(m.mean[i][k], &w[0], 0.05, &format!("mean of bead {i} in frame {k}"));
            near(m.sd[i][k], &w[1], 0.05, "SD");
        }
        for (j, v) in rings[i][30].iter().enumerate() {
            near(*v, &r["ring"][i][j], 1e-4, &format!("ring {j} of bead {i}"));
        }
        let (f, w) = (diffusion::analyse(&times, &rings[i], &how.axis(), &Default::default()).unwrap(), &r["fits"][i]);
        for (j, v) in [f.t_half, f.k_half, f.k_curve, f.k_profile, f.r2_curve, f.r2_profile, f.scale].into_iter().enumerate() {
            near(v, &w[j], 1e-3 * w[j].as_f64().unwrap_or(1.0).abs(), &format!("fit value {j} of bead {i}"));
        }
        assert_eq!((f.fills, f.reliable), (w[7].as_bool().unwrap(), w[8].as_bool().unwrap()));
    }
}

#[test]
fn a_sphere_fills_as_calculated() {
    assert!((diffusion::tau_half() - 0.0305).abs() < 1e-4);
    // the numerical sphere against the series solution
    let x: Vec<f64> = (0..=60).map(|i| i as f64 / 60.0).collect();
    let c = diffusion::simulate(0.004, &[0.0; 61], &[1.0; 81], 1.0, &x, 40);
    let weight: f64 = x.iter().map(|x| x * x).sum();
    for t in [20, 40, 80] {
        let mean = c[t].iter().zip(&x).map(|(c, x)| c * x * x).sum::<f64>() / weight;
        assert!((mean - diffusion::uptake(0.004 * t as f64)).abs() < 0.02, "{mean}");
    }
}

#[test]
fn beads_are_numbered_row_by_row() {
    let c = |x: f64, y: f64| beads::Circle { x, y, r: 10.0, score: 1.0 };
    let mut v = vec![c(50.0, 9.0), c(20.0, 12.0), c(80.0, 11.0), c(22.0, 33.0), c(52.0, 30.0)];
    beads::reading_order(&mut v);
    assert_eq!(v.iter().map(|c| c.x).collect::<Vec<_>>(), [20.0, 50.0, 80.0, 22.0, 52.0]);
}
