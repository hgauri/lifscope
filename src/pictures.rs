//! Image files other than .lif: PNG, JPEG and TIFF. Each becomes a file with one series, so everything else works on it as usual.
use crate::lif::{Bytes, Channel, Dim, Lif, Pixel, Series, T, X, Y, Z, natural_key};
use crate::keep::Originals;
use image::{ColorType, DynamicImage, ImageDecoder};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What is said of numbers that 32-bit floating point does not hold exactly.
pub const FROM_WHOLE: &str = "whole numbers of 32 bits or more, converted to 32-bit floating point (exact up to 16 777 216)";
pub const FROM_DOUBLE: &str = "64-bit floating point, converted to 32-bit (about 7 digits)";

pub const ENDINGS: [&str; 5] = ["tif", "tiff", "png", "jpg", "jpeg"];

pub fn is_picture(p: &Path) -> bool {
    p.extension().is_some_and(|e| ENDINGS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn is_tiff(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("tif") || e.eq_ignore_ascii_case("tiff"))
}

/// The channel number and the rest of a name such as `C2-beads.tif`, as ImageJ saves split channels.
fn channel_of(p: &Path) -> Option<(usize, String)> {
    let name = p.file_name()?.to_str()?;
    let (n, rest) = name.strip_prefix(['C', 'c'])?.split_once('-')?;
    is_tiff(p).then_some((n.parse().ok()?, rest.into()))
}

/// Files that belong together: `C1-name.tif` and `C2-name.tif` are the channels of one series.
pub fn groups(mut paths: Vec<PathBuf>) -> Vec<Vec<PathBuf>> {
    paths.sort_by_cached_key(|p| natural_key(&p.to_string_lossy()));
    let mut out: Vec<Vec<PathBuf>> = vec![];
    for p in paths {
        let mate = channel_of(&p).and_then(|(_, rest)| out.iter_mut().find(|g| g[0].parent() == p.parent() && channel_of(&g[0]).is_some_and(|c| c.1 == rest)));
        match mate {
            Some(g) => g.push(p),
            None => out.push(vec![p]),
        }
    }
    out
}

/// Opens one image file, or several that are the channels of one series.
pub fn open(paths: &[PathBuf]) -> Result<Lif, String> {
    let one = |p: &PathBuf| if is_tiff(p) { crate::tiff::open(p) } else { photo(p) };
    let mut files: Vec<Lif> = paths.iter().map(one).collect::<Result<_, _>>()?;
    if files.len() < 2 {
        return files.pop().ok_or("No file".into());
    }
    let name = |f: &Lif| f.file_name();
    let first = &files[0].series[0];
    let shape = |s: &Series| (s.size_px(), s.planes(), s.times(), s.kind());
    if let Some(odd) = files.iter().find(|f| f.series.len() > 1 || shape(&f.series[0]) != shape(first)) {
        return Err(format!("{} does not match {} (size or number of frames), so they cannot be the channels of one series", name(odd), name(&files[0])));
    }
    let mut s = (**first).clone();
    s.channels = files.iter().flat_map(|f| f.series[0].channels.clone()).collect();
    let many = s.channels.len();
    if many > 1 && s.channels.iter().all(|c| c.lut == "Gray") {
        s.channels.iter_mut().enumerate().for_each(|(i, c)| c.lut = ["Red", "Green", "Blue", "Gray", "Cyan", "Magenta", "Yellow"][i % 7].into());
    }
    let (planes, times) = (s.planes(), s.times());
    // one after the other in memory: frame by frame, plane by plane, channel by channel
    let mut from = vec![];
    for t in 0..times {
        for k in 0..planes {
            from.extend(files.iter().flat_map(|f| (0..f.series[0].channels.len()).map(move |c| (f, c, k, t))));
        }
    }
    let read: Vec<_> = from.par_iter().map(|(f, c, k, t)| f.series[0].plane(&f.map, *c, *k, *t)).collect();
    let mut data = Vec::new();
    data.try_reserve_exact(read.iter().map(|p| p.len()).sum()).map_err(|_| "There is not enough memory to put the channels together")?;
    let mut starts = vec![];
    for p in &read {
        // every plane starts where numbers of its type may
        data.resize(usize::next_multiple_of(data.len(), 4), 0);
        starts.push(data.len());
        data.extend_from_slice(p);
    }
    drop(read);
    // the pixels are now one after the other; the channels may still differ in type
    s.starts = Some(starts);
    s.dims[0].inc = 0;
    s.dims[1].inc = 0;
    s.size = data.len();
    let whole = channel_of(&paths[0]).map_or(s.name.clone(), |c| Path::new(&c.1).file_stem().unwrap_or_default().to_string_lossy().into_owned());
    (s.name, s.path) = (whole.clone(), whole);
    s.details = size_details(&s, "TIFF, one file per channel");
    s.details.extend(files.iter().flat_map(|f| &f.series[0].details).find(|d| d.0 == "Numbers").cloned());
    Ok(Lif { path: paths[0].clone(), series: vec![Arc::new(s)], map: Bytes::Own(data), picture: true, warnings: vec![], originals: Originals::new(paths) })
}

/// A PNG or JPEG file.
fn photo(path: &Path) -> Result<Lif, String> {
    let bad = |e: image::ImageError| format!("The image cannot be read: {e}");
    let mut reader = image::ImageReader::open(path).map_err(|e| format!("Cannot open the file: {e}"))?.with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(4 << 30);
    reader.limits(limits);
    let format = reader.format();
    let mut dec = reader.into_decoder().map_err(bad)?;
    let turn = dec.orientation().map_err(bad)?;
    let color = dec.original_color_type();
    let mut im = DynamicImage::from_decoder(dec).map_err(bad)?;
    im.apply_orientation(turn);
    let (w, h) = (im.width() as usize, im.height() as usize);
    let wide = matches!(im.color(), ColorType::L16 | ColorType::La16 | ColorType::Rgb16 | ColorType::Rgba16);
    let samples = im.color().channel_count() as usize;
    let nc = if samples < 3 { 1 } else { 3 };
    let bpp = if wide { 2 } else { 1 };
    let raw = im.as_bytes();
    // a gray picture saved in colour is still gray
    let gray = nc == 3 && raw.chunks_exact(samples * bpp).all(|p| p[..bpp] == p[bpp..2 * bpp] && p[..bpp] == p[2 * bpp..3 * bpp]);
    let nc = if gray { 1 } else { nc };
    let n = w * h * bpp;
    let mut data = vec![0u8; n * nc];
    data.par_chunks_mut(n).enumerate().for_each(|(c, out)| {
        for (o, p) in out.chunks_exact_mut(bpp).zip(raw.chunks_exact(samples * bpp)) {
            o.copy_from_slice(&p[c * bpp..(c + 1) * bpp]);
        }
    });
    let channels = (0..nc)
        .map(|c| Channel { float: false, resolution: bpp as u32 * 8, inc: c * n, lut: if nc == 1 { "Gray" } else { ["Photo red", "Photo green", "Photo blue"][c] }.into(), detector: None, window: None, full: None })
        .collect();
    let dim = |id, n: usize, inc| Dim { id, n, origin: 0.0, length: (n - 1) as f64, unit: String::new(), inc };
    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut s = Series { name: name.clone(), path: name, dims: vec![dim(X, w, bpp), dim(Y, h, bpp * w)], channels, offset: 0, size: data.len(), ex: None, em: None, band: None, stamps: None, details: vec![], mosaic: None, starts: None, blocks: None, less: None };
    s.details = size_details(&s, if format == Some(image::ImageFormat::Jpeg) { "JPEG" } else { "PNG" });
    if color.channel_count() == 4 || color.channel_count() == 2 {
        s.details.push(("Transparency".into(), "left out".into()));
    }
    Ok(Lif { path: path.into(), series: vec![Arc::new(s)], map: Bytes::Own(data), picture: true, warnings: vec![], originals: Originals::new(&[path]) })
}

/// Numbers in floating point have no full scale: the largest one found stands for it.
pub(crate) fn full_of(s: &mut Series, bytes: &[u8]) {
    for c in 0..s.channels.len() {
        if s.pixel(c) != Pixel::F32 {
            continue;
        }
        let (nk, nt) = (s.planes(), s.times());
        let top = (0..nk * nt)
            .into_par_iter()
            .map(|i| s.plane(bytes, c, i % nk, i / nk).chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).filter(|v| v.is_finite()).fold(0f32, f32::max))
            .reduce(|| 0.0, f32::max);
        s.channels[c].full = Some(if top > 0.0 { top as f64 } else { 1.0 });
    }
}

pub(crate) fn size_details(s: &Series, format: &str) -> Vec<(String, String)> {
    let (w, h) = s.size_px();
    let mut out: Vec<(String, String)> = vec![("Format".into(), format.into()), ("Size".into(), format!("{w} × {h} px"))];
    let mut add = |k: &str, v: String| out.push((k.into(), v));
    match s.pixel_um() {
        Some(px) => {
            add("Field of view", format!("{:.1} × {:.1} µm", px * w as f64, px * h as f64));
            add("Pixel size", format!("{px:.3} µm"));
        }
        None => add("Pixel size", "not in the file".into()),
    }
    if let Some(d) = s.dim(Z) {
        add("Depth", d.step_um().map_or(format!("{} planes, spacing not in the file", d.n), |z| format!("{} planes, {z:.2} µm apart", d.n)));
    }
    if let Some(d) = s.dim(T) {
        add("Time", if d.unit == "s" { format!("{} frames, {} s apart", d.n, crate::math::fmt(d.length / (d.n - 1) as f64)) } else { format!("{} frames, interval not in the file", d.n) });
    }
    if s.channels.len() > 1 {
        add("Channels", s.channels.len().to_string());
    }
    out
}

/// The images of a folder and its subfolders, in natural order.
pub fn find(folder: &Path) -> Vec<PathBuf> {
    crate::lif::find_files(folder, is_picture)
}
