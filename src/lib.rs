//! LifScope: Leica .lif files, Zeiss .czi files and image stacks: lambda scans, channels, z-stacks and time series.
// series are told apart by the address of their file, so what a file keeps in mind does not matter as a key
#![allow(clippy::type_complexity, clippy::mutable_key_type)]
pub mod app;
pub mod beads;
pub mod compare;
pub mod cover;
pub mod czi;
pub mod data;
#[cfg(any(debug_assertions, feature = "script"))]
mod demo;
pub mod diffusion;
pub mod export;
pub mod gpu;
pub mod keep;
pub mod lif;
pub mod lut;
pub mod math;
pub mod movie;
pub mod pictures;
pub mod profile;
pub mod sample;
mod theme;
pub mod tiff;
pub mod unmix;

/// Writes the sample, opens it, measures it and draws the graph, without a window: `lifscope --check` does this to show that
/// a build starts and works on this computer.
pub fn check() -> Result<(), String> {
    let p = std::env::temp_dir().join(format!("lifscope-check-{}.lif", std::process::id()));
    sample::write(&p).map_err(|e| e.to_string())?;
    let work = || {
        let file = std::sync::Arc::new(lif::Lif::open(&p)?);
        let s = data::SeriesRef { file, idx: 0 };
        let c = data::curve(&data::CurveKey { series: s.clone(), ch: 0, t: 0, roi: None });
        let x = s.get().axis_values();
        let line = profile::build(profile::Raw { label: s.get().name.clone(), color: [200; 3], x: &x, mean: &c.mean, sd: &c.sd, base: None }, &Default::default(), x[0]);
        let peak = line.peak.pos;
        let svg = export::figure_svg(&[line], &Default::default(), false, false, (120.0, 80.0));
        export::raster(&svg, 200)?;
        // the brighter of the two dyes made up for the sample
        if (400.0..600.0).contains(&peak) { Ok(()) } else { Err(format!("The peak of the sample is at {peak} nm")) }
    };
    let r = work();
    let _ = std::fs::remove_file(&p);
    r
}

/// The window icon: the bands of a lambda scan, tall where the light is.
pub fn icon() -> eframe::egui::IconData {
    let n = 64usize;
    let mut rgba = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let band = x / 8;
            let height = [14, 30, 50, 36, 22, 44, 58, 26][band];
            let c = if x % 8 < 7 && n - y <= height { math::wl_rgb(440.0 + 28.0 * band as f64) } else { [0.0; 3] };
            let at = (y * n + x) * 4;
            (0..3).for_each(|i| rgba[at + i] = (c[i] * 255.0) as u8);
            rgba[at + 3] = if c == [0.0; 3] { 0 } else { 255 };
        }
    }
    eframe::egui::IconData { rgba, width: n as u32, height: n as u32 }
}
