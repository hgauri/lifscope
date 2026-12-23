//! Files: figures (SVG, PNG), pictures (PNG) and ImageJ TIFF stacks.
use crate::data::Plane;
use crate::keep;
use crate::lif::{Kind, Lif, Pixel, T, Z};
use crate::math::{fmt, ticks};
use crate::profile::Line;
use resvg::{tiny_skia, usvg};
use std::fmt::Write as _;
use std::io::{BufWriter, Seek, Write};
use std::path::Path;
use std::sync::Arc;

pub static REGULAR: &[u8] = include_bytes!("../assets/IBMPlexSans-Regular.ttf");
pub static SEMIBOLD: &[u8] = include_bytes!("../assets/IBMPlexSans-SemiBold.ttf");

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// What the graph shows besides its curves.
#[derive(Clone, Default)]
pub struct Labels {
    pub x: String,
    pub y: String,
    /// The right-hand axis, for a difference or ratio.
    pub y2: String,
    /// Marker lines: position, text, colour.
    pub marks: Vec<(f64, String, [u8; 3])>,
}

/// Range of the values with a little room, and starting at 0 when they nearly do.
pub fn y_range(lines: &[&Line], sd: bool) -> (f64, f64) {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for l in lines {
        for (i, v) in l.y.iter().enumerate().filter(|v| v.1.is_finite()) {
            let e = if sd { l.sd.get(i).copied().unwrap_or(0.0) } else { 0.0 };
            lo = lo.min(v - e);
            hi = hi.max(v + e);
        }
    }
    if !lo.is_finite() {
        return (0.0, 1.0);
    }
    if lo >= 0.0 && lo < 0.5 * hi {
        lo = 0.0;
    }
    let room = if hi > lo { (hi - lo) * 0.08 } else { hi.abs().max(1.0) * 0.1 };
    (if lo == 0.0 { 0.0 } else { lo - room }, hi + room)
}

/// The graph for a page: dark on white (or light on dark), in millimetres.
pub fn figure_svg(lines: &[Line], labels: &Labels, sd: bool, dark: bool, (w_mm, h_mm): (f64, f64)) -> String {
    let (w, h) = (w_mm * 72.0 / 25.4, h_mm * 72.0 / 25.4);
    let (ink, soft, paper) = if dark { ("#eeeeee", "#8a8a8a", "#161616") } else { ("#111111", "#777777", "#ffffff") };
    let shade = |c: [u8; 3]| if dark { c } else { c.map(|v| (v as f32 * 0.62) as u8) }; // screen colours are too light on paper
    let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let (own, other): (Vec<&Line>, Vec<&Line>) = lines.iter().partition(|l| !l.derived || labels.y2.is_empty()); // without a second axis a dashed curve is a model
    let named: Vec<&Line> = lines.iter().filter(|l| !l.label.is_empty()).collect();
    let rows = named.len().div_ceil(2);
    let (left, right) = (46.0, if other.is_empty() { 10.0 } else { 44.0 });
    let (top, bottom) = (8.0 + rows as f64 * 11.0 + if labels.marks.is_empty() { 0.0 } else { 11.0 }, h - 32.0);
    let (x0, x1) = lines.iter().flat_map(|l| &l.x).fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    let pad = if x1 > x0 { (x1 - x0) * 0.02 } else { 1.0 };
    let (x0, x1) = (x0 - pad, x1 + pad);
    let px = |v: f64| left + (v - x0) / (x1 - x0) * (w - left - right);
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w_mm}mm" height="{h_mm}mm" viewBox="0 0 {w:.2} {h:.2}" font-family="IBM Plex Sans, Arial, sans-serif" font-size="8" fill="{ink}"><rect width="100%" height="100%" fill="{paper}"/>"#
    );
    let mut frame = |set: &[&Line], label: &str, second: bool| {
        if set.is_empty() {
            return;
        }
        let (y0, y1) = y_range(set, sd);
        let py = |v: f64| bottom - (v - y0) / (y1 - y0) * (bottom - top);
        let (edge, dir, anchor) = if second { (w - right, 1.0, "start") } else { (left, -1.0, "end") };
        for t in ticks(y0, y1, 5) {
            let y = py(t);
            let _ = write!(s, r#"<path d="M{edge:.2} {y:.2}h{}" stroke="{ink}" stroke-width=".7"/><text x="{:.2}" y="{:.2}" text-anchor="{anchor}">{}</text>"#, 3.0 * dir, edge + 5.0 * dir, y + 2.8, fmt(t));
        }
        let (lx, ly) = (if second { w - 6.0 } else { 9.0 }, (top + bottom) / 2.0);
        let _ = write!(s, r#"<text transform="translate({lx:.2} {ly:.2}) rotate(-90)" text-anchor="middle">{}</text>"#, esc(label));
        for l in set {
            let c = hex(shade(l.color));
            let pts: Vec<(f64, f64, f64)> = l.x.iter().zip(&l.y).enumerate().filter(|(_, (_, y))| y.is_finite()).map(|(i, (x, y))| (px(*x), *y, l.sd.get(i).copied().unwrap_or(0.0))).collect();
            if sd && !l.sd.is_empty() {
                let up = pts.iter().map(|p| format!("{:.2} {:.2}", p.0, py(p.1 + p.2)));
                let down = pts.iter().rev().map(|p| format!("{:.2} {:.2}", p.0, py(p.1 - p.2)));
                let _ = write!(s, r#"<path d="M{}Z" fill="{c}" fill-opacity=".18"/>"#, up.chain(down).collect::<Vec<_>>().join("L"));
            }
            let path = pts.iter().map(|p| format!("{:.2} {:.2}", p.0, py(p.1))).collect::<Vec<_>>().join("L");
            let dash = if l.derived { r#" stroke-dasharray="4 2""# } else { "" };
            let _ = write!(s, r#"<path d="M{path}" fill="none" stroke="{c}" stroke-width="1.2" stroke-linejoin="round"{dash}/>"#);
            if pts.len() <= 60 && !l.derived {
                pts.iter().for_each(|p| {
                    let _ = write!(s, r#"<circle cx="{:.2}" cy="{:.2}" r="1.5" fill="{c}"/>"#, p.0, py(p.1));
                });
            }
            if let Some(f) = &l.fit {
                let (a, b) = (l.x[0], l.x[l.x.len() - 1]);
                let path = (0..=200).map(|i| a + (b - a) * i as f64 / 200.0).map(|x| format!("{:.2} {:.2}", px(x), py(f.at(x)))).collect::<Vec<_>>().join("L");
                let _ = write!(s, r#"<path d="M{path}" fill="none" stroke="{ink}" stroke-width=".7" stroke-dasharray="2 1.5"/>"#);
            }
        }
    };
    frame(&own, &labels.y, false);
    frame(&other, &labels.y2, true);
    let _ = write!(s, r#"<path d="M{left} {top}V{bottom}H{:.2}{}" fill="none" stroke="{ink}" stroke-width=".7"/>"#, w - right, if other.is_empty() { String::new() } else { format!("V{top}") });
    for t in ticks(x0, x1, 7) {
        let _ = write!(s, r#"<path d="M{0:.2} {bottom:.2}v3" stroke="{ink}" stroke-width=".7"/><text x="{0:.2}" y="{1:.2}" text-anchor="middle">{2}</text>"#, px(t), bottom + 12.0, fmt(t));
    }
    let _ = write!(s, r#"<text x="{:.2}" y="{:.2}" text-anchor="middle">{}</text>"#, (left + w - right) / 2.0, h - 6.0, esc(&labels.x));
    let mut last = f64::MIN;
    for (v, text, c) in labels.marks.iter().filter(|m| m.0 >= x0 && m.0 <= x1) {
        let x = px(*v);
        let _ = write!(s, r#"<path d="M{x:.2} {top:.2}V{bottom:.2}" stroke="{}" stroke-width=".5" stroke-dasharray="1.5 1.5"/>"#, hex(shade(*c)));
        if x - last > 30.0 {
            let _ = write!(s, r#"<text x="{x:.2}" y="{:.2}" font-size="6.5" text-anchor="middle" fill="{soft}">{}</text>"#, top - 3.0, esc(text));
            last = x;
        }
    }
    for (i, l) in named.iter().enumerate() {
        let (x, y) = (left + (i % 2) as f64 * (w - left - right) / 2.0, 11.0 + (i / 2) as f64 * 11.0);
        let _ = write!(s, r#"<path d="M{x:.2} {0:.2}h10" stroke="{1}" stroke-width="1.6"/><text x="{2:.2}" y="{y:.2}">{3}</text>"#, y - 2.7, hex(shade(l.color)), x + 14.0, esc(&l.label));
    }
    s + "</svg>"
}

fn tree(svg: &str) -> Result<usvg::Tree, String> {
    let mut opt = usvg::Options { font_family: "IBM Plex Sans".into(), ..Default::default() };
    let db = Arc::make_mut(&mut opt.fontdb);
    db.load_font_data(REGULAR.to_vec());
    db.load_font_data(SEMIBOLD.to_vec());
    usvg::Tree::from_str(svg, &opt).map_err(|e| e.to_string())
}

fn save_png(map: &tiny_skia::Pixmap, path: &Path, dpi: Option<f64>) -> Result<(), String> {
    let bytes = map.encode_png().map_err(|e| e.to_string())?;
    // the resolution goes in a pHYs chunk right after the 33 bytes of signature and header
    let mut out = bytes[..33].to_vec();
    if let Some(dpi) = dpi {
        let mut chunk = b"pHYs".to_vec();
        let ppm = (dpi / 0.0254).round() as u32;
        chunk.extend([ppm.to_be_bytes(), ppm.to_be_bytes()].concat());
        chunk.push(1);
        out.extend(9u32.to_be_bytes());
        out.extend(&chunk);
        out.extend(crc32(&chunk).to_be_bytes());
    }
    out.extend(&bytes[33..]);
    keep::write(path, out)
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB88320 } else { c >> 1 }))
}

/// The drawing as pixels (RGBA, premultiplied), `w` wide.
pub fn raster(svg: &str, w: u32) -> Result<(usize, usize, Vec<u8>), String> {
    let tree = tree(svg)?;
    let k = w as f32 / tree.size().width();
    let mut map = tiny_skia::Pixmap::new(w, (tree.size().height() * k).round() as u32).ok_or("Nothing to draw")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut map.as_mut());
    Ok((map.width() as usize, map.height() as usize, map.take()))
}

/// Writes the figure as .svg or .png, by the ending of the name.
pub fn save_figure(svg: &str, path: &Path, dpi: f64) -> Result<(), String> {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        return keep::write(path, svg);
    }
    let tree = tree(svg)?;
    let k = dpi as f32 / 96.0;
    let size = tree.size();
    let mut map = tiny_skia::Pixmap::new((size.width() * k).round() as u32, (size.height() * k).round() as u32).ok_or("The figure is too large")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(k, k), &mut map.as_mut());
    save_png(&map, path, Some(dpi))
}

/// A picture in full resolution through its colour table, channels added, as RGBA.
pub fn colourise(layers: &[(&Plane, [[u8; 3]; 256], (f32, f32))]) -> Vec<u8> {
    let n = layers.first().map_or(0, |l| l.0.w * l.0.h);
    let mut out = vec![0u8; n * 4];
    out.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    for (p, lut, (lo, hi)) in layers {
        let k = 255.0 / (hi - lo).max(1e-9);
        let bpp = p.kind.bytes();
        for (o, b) in out.chunks_exact_mut(4).zip(p.data.chunks_exact(bpp)) {
            let v = match p.kind {
                Pixel::U8 => b[0] as f32,
                Pixel::U16 => u16::from_le_bytes([b[0], b[1]]) as f32,
                Pixel::F32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            };
            let c = lut[((v - lo) * k + 0.5).clamp(0.0, 255.0) as usize];
            (0..3).for_each(|i| o[i] = o[i].saturating_add(c[i]));
        }
    }
    out
}

/// A round length for a scale bar about a fifth of the width.
pub fn bar_length(width_um: f64) -> f64 {
    let raw = width_um / 5.0;
    let mag = 10f64.powf(raw.log10().floor());
    [5.0, 2.0, 1.0].into_iter().map(|m| m * mag).find(|v| *v <= raw).unwrap_or(mag)
}

pub fn um_text(um: f64) -> String {
    if um >= 1000.0 { format!("{} mm", fmt(um / 1000.0)) } else if um < 1.0 { format!("{} nm", fmt(um * 1000.0)) } else { format!("{} µm", fmt(um)) }
}

/// Saves RGBA pixels as PNG, with a scale bar when the pixel size is given.
pub fn save_picture(rgba: Vec<u8>, w: usize, h: usize, pixel_um: Option<f64>, path: &Path) -> Result<(), String> {
    let size = tiny_skia::IntSize::from_wh(w as u32, h as u32).ok_or("The picture is empty")?;
    let mut map = tiny_skia::Pixmap::from_vec(rgba, size).ok_or("The picture is damaged")?;
    if pixel_um.is_some() {
        note(&mut map, &Notes { pixel_um, ..Default::default() })?;
    }
    save_png(&map, path, None)
}

/// What is written on a picture.
#[derive(Clone, Default)]
pub struct Notes {
    /// For the scale bar.
    pub pixel_um: Option<f64>,
    /// Time, depth or wavelength, at the top left.
    pub stamp: String,
    /// Names in their colours, at the top right.
    pub names: Vec<(String, [u8; 3])>,
}

fn note(map: &mut tiny_skia::Pixmap, n: &Notes) -> Result<(), String> {
    let (w, h) = (map.width() as usize, map.height() as usize);
    let u = (w.min(h) as f64 / 100.0).max(1.0);
    let mut svg = format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" fill="#fff" font-family="IBM Plex Sans" font-weight="600" font-size="{}">"##, 4.5 * u);
    if let Some(px) = n.pixel_um {
        let um = bar_length(px * w as f64);
        let len = um / px;
        let (right, low) = (w as f64 - 3.0 * u, h as f64 - 4.0 * u);
        let _ = write!(svg, r#"<rect x="{0}" y="{low}" width="{len}" height="{u}"/><text x="{1}" y="{2}" text-anchor="middle">{3}</text>"#, right - len, right - len / 2.0, low - 1.5 * u, um_text(um));
    }
    if !n.stamp.is_empty() {
        let _ = write!(svg, r#"<text x="{}" y="{}">{}</text>"#, 3.0 * u, 6.5 * u, esc(&n.stamp));
    }
    for (i, (name, c)) in n.names.iter().enumerate() {
        let _ = write!(svg, r##"<text x="{}" y="{}" text-anchor="end" fill="#{:02x}{:02x}{:02x}">{}</text>"##, w as f64 - 3.0 * u, (6.5 + 5.5 * i as f64) * u, c[0], c[1], c[2], esc(name));
    }
    resvg::render(&tree(&(svg + "</svg>"))?, tiny_skia::Transform::identity(), &mut map.as_mut());
    Ok(())
}

/// RGBA pixels with notes written on them.
pub fn annotate(rgba: Vec<u8>, w: usize, h: usize, n: &Notes) -> Result<Vec<u8>, String> {
    let size = tiny_skia::IntSize::from_wh(w as u32, h as u32).ok_or("The picture is empty")?;
    let mut map = tiny_skia::Pixmap::from_vec(rgba, size).ok_or("The picture is damaged")?;
    note(&mut map, n)?;
    Ok(map.take())
}

/// The whole series as recorded, as a TIFF hyperstack that ImageJ / Fiji opens with its channels, planes, times and pixel size.
pub fn save_tiff(file: &Lif, idx: usize, path: &Path, progress: impl FnMut(f32) -> bool) -> Result<(), String> {
    let s = &file.series[idx];
    let kind = s.pixel(0);
    if (0..s.channels.len()).any(|c| s.pixel(c) != kind) {
        return Err("The channels have different bit depths, which one TIFF stack cannot hold".into());
    }
    let (w, h) = s.size_px();
    let (nc, nk, nt) = (s.channels.len(), s.planes(), s.times());
    let (n, bytes) = (nc * nk * nt, w * h * kind.bytes());
    let (slices, frames) = if s.kind() == Kind::Time { (1, nk) } else { (nk, nt) };
    if n as u64 * (bytes as u64 + 200) + 4096 > u32::MAX as u64 {
        return Err("The series is larger than 4 GB, the limit of a TIFF file".into());
    }
    let um = s.pixel_um();
    let mut text = format!("ImageJ=1.53t\nimages={n}\nchannels={nc}\nslices={slices}\nframes={frames}\nhyperstack=true\n{}", if nc > 1 { "mode=composite\n" } else { "" });
    if um.is_some() {
        text += "unit=micron\n";
    }
    if let Some(dz) = s.dim(Z).filter(|_| s.kind() == Kind::Stack).and_then(|d| d.step_um()) {
        let _ = writeln!(text, "spacing={dz:.6}");
    }
    if frames > 1 {
        let t = if s.kind() == Kind::Time { s.axis_values() } else { s.dim(T).map(|d| d.values()).unwrap_or_default() };
        let _ = writeln!(text, "finterval={:.6}", (t[t.len() - 1] - t[0]) / (t.len() - 1) as f64);
    }
    if let Some(l) = &s.less {
        let _ = writeln!(text, "shown={l}");
    }
    if s.blocks.is_some() {
        let _ = writeln!(text, "damage={ROOM}");
    }
    text += "loop=false\n\0";
    // ImageJ's order: channel fastest, then slice, then frame
    write_tiff(path, (w, h), kind, n, &text, um, |i| s.plane(&file.map, i % nc, i / nc % nk, i / nc / nk).to_vec(), || s.damage(), progress)
}

/// Images of numbers under their names, as a stack of 32-bit floats.
pub fn save_maps(path: &Path, (w, h): (usize, usize), maps: &[(String, Vec<f32>)], um: Option<f64>) -> Result<(), String> {
    let n = maps.len();
    if n as u64 * (w * h * 4 + 200) as u64 > u32::MAX as u64 {
        return Err("The maps are larger than 4 GB, the limit of a TIFF file".into());
    }
    let mut text = format!("ImageJ=1.53t\nimages={n}\nslices={n}\n{}", if um.is_some() { "unit=micron\n" } else { "" });
    for (i, m) in maps.iter().enumerate() {
        let _ = writeln!(text, "map{}={}", i + 1, m.0.replace('\n', " "));
    }
    text += "loop=false\n\0";
    write_tiff(path, (w, h), Pixel::F32, n, &text, um, |i| maps[i].1.iter().flat_map(|v| v.to_le_bytes()).collect(), || None, |_| true)
}

/// Space in the notes of a TIFF file for what is only known once all images were read.
const ROOM: &str = "                                                                                                                        ";

#[allow(clippy::too_many_arguments)]
fn write_tiff(path: &Path, (w, h): (usize, usize), kind: Pixel, n: usize, text: &str, um: Option<f64>, plane: impl Fn(usize) -> Vec<u8>, last: impl Fn() -> Option<String>, mut progress: impl FnMut(f32) -> bool) -> Result<(), String> {
    let bytes = w * h * kind.bytes();
    let part = keep::Part::new(path)?;
    let write = || -> Result<bool, std::io::Error> {
        let mut f = BufWriter::with_capacity(1 << 20, std::fs::File::create(part.file())?);
        // header, description, resolution, then for every image its directory and pixels
        let res_at = 8 + text.len().next_multiple_of(2);
        let first = res_at + 8;
        let ifd = 2 + 13 * 12 + 4;
        f.write_all(b"II*\0")?;
        f.write_all(&(first as u32).to_le_bytes())?;
        f.write_all(text.as_bytes())?;
        f.write_all(&vec![0; res_at - 8 - text.len()])?;
        let per_um = um.map_or(1.0, |u| 1.0 / u);
        f.write_all(&((per_um * 1e6).round() as u32).to_le_bytes())?;
        f.write_all(&1_000_000u32.to_le_bytes())?;
        let stride = (ifd + bytes).next_multiple_of(2);
        for i in 0..n {
            let at = first + i * stride;
            let tags: [(u16, u16, u32, u32); 13] = [
                (256, 4, 1, w as u32),
                (257, 4, 1, h as u32),
                (258, 3, 1, kind.bytes() as u32 * 8),
                (259, 3, 1, 1),
                (262, 3, 1, 1),
                (270, 2, text.len() as u32, 8),
                (273, 4, 1, (at + ifd) as u32),
                (277, 3, 1, 1),
                (278, 4, 1, h as u32),
                (279, 4, 1, bytes as u32),
                (282, 5, 1, res_at as u32),
                (283, 5, 1, res_at as u32),
                (339, 3, 1, if kind == Pixel::F32 { 3 } else { 1 }),
            ];
            f.write_all(&(tags.len() as u16).to_le_bytes())?;
            for (tag, ty, count, value) in tags {
                f.write_all(&tag.to_le_bytes())?;
                f.write_all(&ty.to_le_bytes())?;
                f.write_all(&count.to_le_bytes())?;
                f.write_all(&value.to_le_bytes())?;
            }
            f.write_all(&(if i + 1 < n { (at + stride) as u32 } else { 0 }).to_le_bytes())?;
            f.write_all(&plane(i))?;
            f.write_all(&vec![0; stride - ifd - bytes])?;
            if !progress((i + 1) as f32 / n as f32) {
                return Ok(false);
            }
        }
        // what was found on the way goes where room was left for it
        if let (Some(at), Some(t)) = (text.find(ROOM), last()) {
            let mut t: String = t.chars().filter(|c| c.is_ascii() && !c.is_ascii_control()).take(ROOM.len()).collect();
            t += &" ".repeat(ROOM.len() - t.len());
            f.seek(std::io::SeekFrom::Start(8 + at as u64))?;
            f.write_all(t.as_bytes())?;
        }
        f.flush()?;
        Ok(true)
    };
    let mut write = write;
    match write() {
        Ok(true) => part.done(),
        Ok(false) => Err("Cancelled".into()),
        Err(e) => Err(e.to_string()),
    }
}
