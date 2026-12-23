//! TIFF files: the pages, how they are laid out (ImageJ and OME notes), and their pixels.
//! Uncompressed pages are used straight from the mapped file, the others are unpacked into memory.
use crate::lif::{Bytes, Channel, Dim, Lif, Pixel, Series, T, X, Y, Z};
use crate::pictures::{full_of, size_details};
use memmap2::Mmap;
use rayon::prelude::*;
use std::collections::HashSet;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use tiff::decoder::{Decoder, DecodingResult, Limits};

/// What unpacked images may take in memory.
const MOST: u64 = 8 << 30;

#[derive(Clone, Copy)]
struct Order {
    big: bool,
    /// BigTIFF, with 64-bit offsets.
    wide: bool,
}

/// A checked little- or big-endian number of 1 to 8 bytes.
fn number(b: &[u8], at: usize, n: usize, big: bool) -> Option<u64> {
    let v = b.get(at..at.checked_add(n)?)?;
    let add = |a: u64, x: &u8| a << 8 | *x as u64;
    Some(if big { v.iter().fold(0, add) } else { v.iter().rev().fold(0, add) })
}

#[derive(Clone, Debug, Default)]
struct Page {
    /// Its place in the file's chain of pages.
    index: usize,
    w: usize,
    h: usize,
    bits: usize,
    /// 1 unsigned, 2 signed, 3 floating point.
    format: u64,
    samples: usize,
    photometric: u64,
    /// Where the pixels start, if they lie in one piece as recorded.
    raw: Option<usize>,
    /// Where the value of the photometric tag is.
    photometric_at: usize,
    palette: Vec<u64>,
    text: String,
    per_unit: Option<f64>,
    unit: u64,
    luts: Vec<[u8; 3]>,
}

impl Page {
    fn same(&self, o: &Page) -> bool {
        (self.w, self.h, self.bits, self.format, self.samples, self.photometric) == (o.w, o.h, o.bits, o.format, o.samples, o.photometric)
    }
    /// How the pixels are kept in memory. Types the viewer has no use for become 32-bit float.
    fn kind(&self) -> Pixel {
        match (self.bits, self.format) {
            (..=8, 1) => Pixel::U8,
            (9..=16, 1) => Pixel::U16,
            _ => Pixel::F32,
        }
    }
    /// What becomes of the numbers, where 32-bit floating point does not hold them exactly.
    fn converted(&self) -> Option<&'static str> {
        match (self.bits, self.format) {
            (32.., 1 | 2) => Some(crate::pictures::FROM_WHOLE),
            (64, _) => Some(crate::pictures::FROM_DOUBLE),
            _ => None,
        }
    }
    /// Samples that are channels: transparency is not one.
    fn channels(&self) -> usize {
        match (self.photometric, self.samples) {
            (2, _) => 3,
            (0 | 1, 2) => 1, // grey with transparency
            (_, n) => n,
        }
    }
    fn colour(&self) -> bool {
        matches!(self.photometric, 2 | 6)
    }
    fn plane_bytes(&self) -> usize {
        self.w * self.h * self.kind().bytes()
    }
}

fn read_page(b: &[u8], o: Order, at: usize) -> Option<(Page, u64)> {
    let (head, entry, ptr) = if o.wide { (8, 20, 8) } else { (2, 12, 4) };
    let n = number(b, at, head, o.big)? as usize;
    let mut p = Page { bits: 1, format: 1, samples: 1, photometric: 1, unit: 2, ..Default::default() };
    let (mut offsets, mut counts, mut packed, mut planar, mut tiled, mut smaller) = (vec![], vec![], 1, 1, false, false);
    let (mut meta_counts, mut meta) = (vec![], vec![]);
    for i in 0..n.min(4096) {
        let e = at + head + i * entry;
        let (tag, ty) = (number(b, e, 2, o.big)?, number(b, e + 2, 2, o.big)?);
        let count = usize::try_from(number(b, e + 4, ptr, o.big)?).ok()?;
        let size = match ty {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 | 13 => 4,
            5 | 10 | 12 | 16 | 17 | 18 => 8,
            _ => continue,
        };
        let field = e + 4 + ptr;
        let long = count.checked_mul(size)?;
        let from = if long <= ptr { field } else { number(b, field, ptr, o.big)? as usize };
        let Some(raw) = from.checked_add(long).and_then(|end| b.get(from..end)) else { continue };
        let all = || (0..count).filter_map(|i| number(raw, i * size, size, o.big)).collect::<Vec<u64>>();
        let one = || number(raw, 0, size, o.big);
        match tag {
            254 => smaller = one()? & 1 == 1,
            256 => p.w = one()? as usize,
            257 => p.h = one()? as usize,
            258 => p.bits = one()? as usize,
            259 => packed = one()?,
            262 => (p.photometric, p.photometric_at) = (one()?, from),
            270 => p.text = String::from_utf8_lossy(raw).trim_end_matches('\0').into(),
            273 => offsets = all(),
            277 => p.samples = one()? as usize,
            279 => counts = all(),
            282 if ty == 5 => p.per_unit = number(raw, 0, 4, o.big).zip(number(raw, 4, 4, o.big)).filter(|(a, b)| *a > 0 && *b > 0).map(|(a, b)| a as f64 / b as f64),
            284 => planar = one()?,
            296 => p.unit = one()?,
            320 => p.palette = all(),
            322 | 324 => tiled = true,
            339 => p.format = one()?.min(3),
            50838 => meta_counts = all(),
            50839 => meta = raw.to_vec(),
            _ => {}
        }
    }
    p.luts = imagej_luts(&meta_counts, &meta);
    let row = p.w.checked_mul(p.samples)?.checked_mul(p.bits)?;
    let need = (row / 8).checked_mul(p.h)?;
    let one_piece = !offsets.is_empty() && (0..offsets.len() - 1).all(|i| counts.get(i).is_some_and(|c| offsets[i].checked_add(*c) == Some(offsets[i + 1])));
    let whole = matches!((p.bits, p.format), (8 | 16 | 32 | 64, _));
    if packed == 1 && !tiled && whole && one_piece && (planar == 1 || p.samples == 1) && matches!(p.photometric, 1..=3) {
        let start = offsets[0] as usize;
        p.raw = start.checked_add(need).filter(|e| *e <= b.len()).map(|_| start);
    }
    let next = number(b, at + head + n * entry, ptr, o.big).unwrap_or(0);
    if smaller {
        p.w = 0; // a preview of another page
    }
    Some((p, next))
}

/// The colour at the top of every lookup table ImageJ keeps for the channels of a composite.
fn imagej_luts(counts: &[u64], meta: &[u8]) -> Vec<[u8; 3]> {
    let Some(head) = counts.first().map(|c| *c as usize).and_then(|n| meta.get(..n)) else { return vec![] };
    let big = head.starts_with(b"IJIJ");
    if !big && !head.starts_with(b"JIJI") {
        return vec![];
    }
    let mut out = vec![];
    let (mut at, mut block) = (head.len(), 1);
    for kind in head[4..].chunks_exact(8) {
        for _ in 0..number(kind, 4, 4, big).unwrap_or(0) {
            let Some(n) = counts.get(block).map(|c| *c as usize) else { return out };
            if matches!(&kind[..4], b"luts" | b"stul")
                && let Some(l) = meta.get(at..at + n).filter(|l| l.len() == 768) {
                    out.push([l[255], l[511], l[767]]);
                }
            (at, block) = (at + n, block + 1);
        }
    }
    out
}

/// The plain colour a lookup table runs to, or gray.
pub(crate) fn lut_name(top: [f64; 3]) -> &'static str {
    const PURE: [(&str, [f64; 3]); 8] = [("Orange", [1.0, 0.5, 0.0]), ("Gray", [1.0, 1.0, 1.0]), ("Red", [1.0, 0.0, 0.0]), ("Green", [0.0, 1.0, 0.0]), ("Blue", [0.0, 0.0, 1.0]), ("Cyan", [0.0, 1.0, 1.0]), ("Magenta", [1.0, 0.0, 1.0]), ("Yellow", [1.0, 1.0, 0.0])];
    let long = |v: [f64; 3]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
    let along = |v: [f64; 3]| (0..3).map(|i| v[i] * top[i]).sum::<f64>() / (long(v) * long(top)).max(1e-9);
    PURE.iter().max_by(|a, b| along(a.1).total_cmp(&along(b.1))).filter(|p| along(p.1) > 0.9).map_or("Gray", |p| p.0)
}

/// Channels, planes and time points with their steps, as far as the file says.
#[derive(Default, Debug, PartialEq)]
struct Layout {
    n: [usize; 3],
    /// How far apart in pages: channel, z, t.
    step: [usize; 3],
    pixel_um: Option<f64>,
    z_um: Option<f64>,
    dt: Option<f64>,
    names: Vec<String>,
}

fn um(unit: &str) -> Option<f64> {
    match unit.trim().to_lowercase().replace("\\u00b5", "µ").as_str() {
        "micron" | "microns" | "um" | "µm" | "μm" | "micrometer" | "micrometre" => Some(1.0),
        "nm" | "nanometer" | "nanometre" => Some(1e-3),
        "mm" | "millimeter" | "millimetre" => Some(1e3),
        "cm" | "centimeter" => Some(1e4),
        "m" | "meter" => Some(1e6),
        "å" | "angstrom" => Some(1e-4),
        _ => None,
    }
}

fn layout(p: &Page, pages: usize) -> Layout {
    if p.text.contains("<OME")
        && let Some(l) = ome(&p.text, pages) {
            return l;
        }
    let get = |k: &str| p.text.lines().find_map(|l| l.split_once('=').filter(|(a, _)| a.trim() == k)).map(|(_, v)| v.trim().to_string());
    let count = |k: &str| get(k).and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1);
    let real = |k: &str| get(k).and_then(|v| v.parse::<f64>().ok()).filter(|v| *v != 0.0 && v.is_finite());
    let imagej = p.text.starts_with("ImageJ");
    let (c, z, t) = (count("channels"), count("slices"), count("frames"));
    let n = if imagej && c.checked_mul(z).and_then(|v| v.checked_mul(t)) == Some(pages) { [c, z, t] } else { [1, 1, pages] };
    let unit = get("unit").and_then(|u| um(&u));
    let size = p.per_unit.map(|r| 1.0 / r);
    let pixel_um = match (unit, p.unit) {
        (Some(k), _) => size.map(|s| s * k),
        (None, _) if imagej => None,
        // print settings such as 72 or 300 dots per inch say nothing about the specimen
        (None, 2) => size.map(|s| s * 25400.0).filter(|s| *s < 20.0),
        (None, 3) => size.map(|s| s * 10000.0).filter(|s| *s < 20.0),
        _ => None,
    };
    Layout { n, step: [1, n[0], n[0] * n[1]], pixel_um, z_um: real("spacing").zip(unit).map(|(a, k)| a.abs() * k), dt: real("finterval"), names: vec![] }
}

fn ome(text: &str, pages: usize) -> Option<Layout> {
    let doc = roxmltree::Document::parse(text.trim_start_matches('\u{feff}')).ok()?;
    let px = doc.descendants().find(|n| n.has_tag_name("Pixels") || n.tag_name().name() == "Pixels")?;
    let size = |k: &str| px.attribute(k).and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1);
    let n = [size("SizeC"), size("SizeZ"), size("SizeT")];
    // several samples in a page count as channels there
    let samples = px.children().filter(|c| c.tag_name().name() == "Channel").filter_map(|c| c.attribute("SamplesPerPixel")?.parse::<usize>().ok()).max().unwrap_or(1).max(1);
    let n = [n[0].div_ceil(samples), n[1], n[2]];
    if n[0].checked_mul(n[1])?.checked_mul(n[2])? != pages {
        return None;
    }
    let mut step = [0; 3];
    let mut far = 1;
    for c in px.attribute("DimensionOrder").unwrap_or("XYCZT").chars().skip(2) {
        if let Some(i) = "CZT".find(c) {
            step[i] = far;
            far *= n[i];
        }
    }
    let long = |k: &str| {
        let v: f64 = px.attribute(k)?.parse().ok()?;
        Some(v * um(px.attribute(format!("{k}Unit").as_str()).unwrap_or("µm"))?).filter(|v| *v > 0.0)
    };
    let dt = px.attribute("TimeIncrement").and_then(|v| v.parse::<f64>().ok()).filter(|v| *v > 0.0).and_then(|v| match px.attribute("TimeIncrementUnit").unwrap_or("s") {
        "s" => Some(v),
        "ms" => Some(v / 1e3),
        "min" => Some(v * 60.0),
        "h" => Some(v * 3600.0),
        _ => None,
    });
    let names = px.children().filter(|c| c.tag_name().name() == "Channel").map(|c| c.attribute("Name").unwrap_or("").to_string()).collect();
    Some(Layout { n, step, pixel_um: long("PhysicalSizeX"), z_um: long("PhysicalSizeZ"), dt, names })
}

/// Samples of any type to the kind kept in memory.
fn convert(raw: &[u8], bits: usize, format: u64, big: bool, out: &mut [u8]) {
    macro_rules! go {
        ($ty:ty, $to:ty) => {{
            const N: usize = size_of::<$ty>();
            for (o, b) in out.chunks_exact_mut(size_of::<$to>()).zip(raw.chunks_exact(N)) {
                let b: [u8; N] = b.try_into().unwrap();
                let v = if big { <$ty>::from_be_bytes(b) } else { <$ty>::from_le_bytes(b) };
                o.copy_from_slice(&(v as $to).to_le_bytes());
            }
        }};
    }
    match (bits, format) {
        (8, 2) => go!(i8, f32),
        (8, _) => out.copy_from_slice(&raw[..out.len()]),
        (16, 1) => go!(u16, u16),
        (16, 2) => go!(i16, f32),
        (32, 1) => go!(u32, f32),
        (32, 2) => go!(i32, f32),
        (32, _) => go!(f32, f32),
        (64, 1) => go!(u64, f32),
        (64, 2) => go!(i64, f32),
        (64, _) => go!(f64, f32),
        _ => {}
    }
}

/// Every channel of a page one after the other in `out`.
fn unpack<'a>(b: &'a [u8], o: Order, p: &Page, dec: &mut Option<Decoder<Cursor<&'a [u8]>>>, out: &mut [u8]) -> Result<(), String> {
    let (nc, bpp, n) = (p.channels(), p.kind().bytes(), p.w * p.h);
    let mut spread = |all: &[u8]| {
        for (i, px) in all.chunks_exact(bpp * p.samples).take(n).enumerate() {
            for c in 0..nc {
                let to = (c * n + i) * bpp;
                out[to..to + bpp].copy_from_slice(&px[c * bpp..(c + 1) * bpp]);
            }
        }
    };
    if let Some(at) = p.raw {
        let mut all = vec![0; n * p.samples * bpp];
        convert(&b[at..at + n * p.samples * p.bits / 8], p.bits, p.format, o.big, &mut all);
        spread(&all);
        return Ok(());
    }
    let bad = |e: tiff::TiffError| format!("Page {} cannot be read: {e}", p.index + 1);
    if dec.is_none() {
        let mut limits = Limits::default();
        limits.decoding_buffer_size = MOST as usize;
        limits.intermediate_buffer_size = MOST as usize;
        limits.ifd_value_size = 1 << 28;
        *dec = Some(Decoder::new(Cursor::new(b)).map_err(bad)?.with_limits(limits));
    }
    let d = dec.as_mut().unwrap();
    d.seek_to_image(p.index).map_err(bad)?;
    let mut res = DecodingResult::U8(vec![]);
    let lay = d.read_image_to_buffer(&mut res).map_err(bad)?;
    let (raw, format): (&[u8], u64) = match &res {
        DecodingResult::U8(v) => (v, 1),
        DecodingResult::U16(v) => (bytemuck::cast_slice(v), 1),
        DecodingResult::U32(v) => (bytemuck::cast_slice(v), 1),
        DecodingResult::U64(v) => (bytemuck::cast_slice(v), 1),
        DecodingResult::I8(v) => (bytemuck::cast_slice(v), 2),
        DecodingResult::I16(v) => (bytemuck::cast_slice(v), 2),
        DecodingResult::I32(v) => (bytemuck::cast_slice(v), 2),
        DecodingResult::I64(v) => (bytemuck::cast_slice(v), 2),
        DecodingResult::F32(v) => (bytemuck::cast_slice(v), 3),
        DecodingResult::F64(v) => (bytemuck::cast_slice(v), 3),
        DecodingResult::F16(v) => {
            let v: Vec<u8> = v.iter().flat_map(|x| x.to_f32().to_le_bytes()).collect();
            spread(&v);
            return Ok(());
        }
    };
    if p.bits < 8 {
        // several pixels to a byte, every row starting with a new one
        let row = (p.w * p.bits).div_ceil(8);
        for (i, o) in out.iter_mut().take(n).enumerate() {
            let (x, y) = (i % p.w, i / p.w);
            let byte = *raw.get(y * row + x * p.bits / 8).ok_or("A page ends too early")?;
            *o = byte >> (8 - p.bits - x * p.bits % 8) & ((1 << p.bits) - 1);
        }
        return Ok(());
    }
    if !matches!(p.bits, 8 | 16 | 32 | 64) {
        return Err(format!("Images with {} bits per pixel cannot be read", p.bits));
    }
    let planar = lay.planes > 1;
    if raw.len() < n * if planar { nc } else { p.samples } * p.bits / 8 {
        return Err(format!("Page {} ends too early", p.index + 1));
    }
    if planar {
        convert(raw, p.bits, format, false, out);
    } else {
        let mut all = vec![0; n * p.samples * bpp];
        convert(raw, p.bits, format, false, &mut all);
        spread(&all);
    }
    Ok(())
}

pub fn open(path: &Path) -> Result<Lif, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("Cannot open the file: {e}"))?;
    // SAFETY: the file is only read, as with .lif files.
    let map = unsafe { Mmap::map(&file) }.map_err(|e| format!("Cannot read the file: {e}"))?;
    let big = match map.get(..2) {
        Some(b"II") => false,
        Some(b"MM") => true,
        _ => return Err("This is not a TIFF file".into()),
    };
    let wide = number(&map, 2, 2, big) == Some(43);
    let o = Order { big, wide };
    let mut at = if wide { number(&map, 8, 8, big) } else { number(&map, 4, 4, big) }.unwrap_or(0);
    let mut pages: Vec<Page> = vec![];
    let mut seen = HashSet::new();
    let mut index = 0;
    while at != 0 && seen.insert(at) {
        let Some((mut p, next)) = read_page(&map, o, at as usize) else { break };
        p.index = index;
        index += 1;
        if p.w > 0 && p.h > 0 && p.samples > 0 {
            pages.push(p);
        }
        at = next;
    }
    let first = pages.first().ok_or("The file holds no images that can be read")?.clone();
    if pages.len() == 1
        && let (Some(start), Some(n)) = (first.raw, first.text.starts_with("ImageJ").then(|| first.text.lines().find_map(|l| l.strip_prefix("images=")?.trim().parse::<usize>().ok())).flatten()) {
            // a stack over 4 GB: ImageJ describes only its first image and the others follow it
            let step = first.w * first.h * first.samples * first.bits / 8;
            if n > 1 && n.checked_mul(step).and_then(|l| l.checked_add(start)).is_some_and(|end| end <= map.len()) {
                pages = (0..n).map(|i| Page { raw: Some(start + i * step), ..if i == 0 { first.clone() } else { Page { text: String::new(), ..first.clone() } } }).collect();
            }
        }
    // pages of another size or type are series of their own
    let mut groups: Vec<Vec<Page>> = vec![];
    for p in pages {
        match groups.iter_mut().find(|g| g[0].same(&p)) {
            Some(g) => g.push(p),
            None => groups.push(vec![p]),
        }
    }
    for g in &groups {
        if !matches!(g[0].photometric, 0..=3 | 6) {
            return Err("Its colours are stored in a way that cannot be read (only gray, palette and RGB images can)".into());
        }
    }
    let direct = |p: &Page| p.raw.is_some() && matches!((p.bits, p.format), (8 | 16, 1) | (32, 3)) && (p.bits == 8 || !big);
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut starts: Vec<Vec<usize>> = vec![];
    let bytes = if groups.iter().flatten().all(direct) {
        for g in &groups {
            starts.push(g.iter().map(|p| p.raw.unwrap()).collect());
        }
        Bytes::Map(map)
    } else {
        let total: u64 = groups.iter().flatten().map(|p| p.plane_bytes() as u64 * p.channels() as u64).sum();
        if total > MOST {
            return Err(format!("Unpacked it would take {:.0} GB of memory; save it uncompressed to open it", total as f64 / 1e9));
        }
        let mut data: Vec<u8> = Vec::new();
        data.try_reserve_exact(total as usize).map_err(|_| "There is not enough memory to unpack it")?;
        data.resize(total as usize, 0);
        // the library reads no palettes, but the numbers of a palette image are read like those of a gray one
        let mut copy = vec![];
        if groups.iter().flatten().any(|p| p.photometric == 3 && p.raw.is_none()) {
            copy = map.to_vec();
            for p in groups.iter().flatten().filter(|p| p.photometric == 3) {
                copy[p.photometric_at + if big { 1 } else { 0 }] = 1;
            }
        }
        let source: &[u8] = if copy.is_empty() { &map } else { &copy };
        let mut rest: &mut [u8] = &mut data;
        let mut jobs: Vec<(&Page, &mut [u8])> = vec![];
        let mut at = 0;
        for g in &groups {
            let one = g[0].plane_bytes() * g[0].channels();
            starts.push((0..g.len()).map(|i| at + i * one).collect());
            at += g.len() * one;
            for p in g {
                let (a, b) = std::mem::take(&mut rest).split_at_mut(one);
                jobs.push((p, a));
                rest = b;
            }
        }
        let part = jobs.len().div_ceil(rayon::current_num_threads() * 4).max(1);
        jobs.par_chunks_mut(part).try_for_each(|jobs| {
            let mut dec = None;
            jobs.iter_mut().try_for_each(|(p, out)| unpack(source, o, p, &mut dec, out))
        })?;
        Bytes::Own(data)
    };
    let mapped = matches!(bytes, Bytes::Map(_));
    let mut series = vec![];
    for (i, (g, at)) in groups.iter().zip(starts).enumerate() {
        let p = &g[0];
        let mut l = layout(p, g.len());
        let (nc, bpp, inside) = (p.channels(), p.kind().bytes(), p.plane_bytes());
        if l.n[0] * nc > 64 {
            l = Layout { n: [1, 1, g.len()], step: [1, 1, 1], ..l };
        }
        let mut places = Vec::with_capacity(g.len() * nc);
        for t in 0..l.n[2] {
            for z in 0..l.n[1] {
                for c in 0..l.n[0] {
                    let page = at[c * l.step[0] + z * l.step[1] + t * l.step[2]];
                    places.extend((0..nc).map(|b| page + b * if mapped { bpp } else { inside }));
                }
            }
        }
        let (sx, sy) = if mapped { (p.samples * bpp, p.samples * bpp * p.w) } else { (bpp, bpp * p.w) };
        let many = l.n[0] * nc;
        let channels = (0..many)
            .map(|c| {
                let lut = if p.colour() {
                    ["Photo red", "Photo green", "Photo blue"][c % nc % 3]
                } else if p.photometric == 3 {
                    let n = p.palette.len() / 3;
                    if n == 0 { "Gray" } else { lut_name([p.palette[n - 1], p.palette[2 * n - 1], p.palette[3 * n - 1]].map(|v| v as f64)) }
                } else if let Some(t) = p.luts.get(c) {
                    lut_name(t.map(f64::from))
                } else if many == 1 {
                    "Gray"
                } else {
                    ["Red", "Green", "Blue", "Gray", "Cyan", "Magenta", "Yellow"][c % 7]
                };
                let name = l.names.get(c).filter(|n| !n.is_empty()).cloned();
                Channel { float: p.kind() == Pixel::F32, resolution: if p.kind() == Pixel::F32 { 32 } else { p.bits as u32 }, inc: 0, lut: lut.into(), detector: name, window: None, full: None }
            })
            .collect();
        let space = |id, n: usize, inc| match l.pixel_um {
            Some(u) => Dim { id, n, origin: 0.0, length: (n - 1) as f64 * u * 1e-6, unit: "m".into(), inc },
            None => Dim { id, n, origin: 0.0, length: (n - 1) as f64, unit: String::new(), inc },
        };
        let mut dims = vec![space(X, p.w, sx), space(Y, p.h, sy)];
        // without a step the planes are numbered from 1
        let along = |id, n: usize, step: Option<f64>, unit: &str| match step {
            Some(s) => Dim { id, n, origin: 0.0, length: (n - 1) as f64 * s, unit: unit.into(), inc: 0 },
            None => Dim { id, n, origin: 1.0, length: (n - 1) as f64, unit: String::new(), inc: 0 },
        };
        if l.n[1] > 1 {
            dims.push(along(Z, l.n[1], l.z_um.map(|z| z * 1e-6), "m"));
        }
        if l.n[2] > 1 {
            dims.push(along(T, l.n[2], l.dt, "s"));
        }
        let name = if i == 0 { stem.clone() } else { format!("{stem}, {} × {} px", p.w, p.h) };
        let mut s = Series { name: name.clone(), path: name, dims, channels, offset: 0, size: bytes.len(), ex: None, em: None, band: None, stamps: None, details: vec![], mosaic: None, starts: Some(places), blocks: None, less: None };
        if !s.in_bounds(bytes.len()) {
            return Err("The file ends too early; it may be cut off".into());
        }
        full_of(&mut s, &bytes);
        s.details = size_details(&s, "TIFF");
        if let Some(n) = p.converted() {
            s.details.push(("Numbers".into(), n.into()));
        }
        series.push(Arc::new(s));
    }
    Ok(Lif { path: path.into(), series, map: bytes, picture: true, warnings: vec![], originals: crate::keep::Originals::new(&[path]) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibration_is_never_made_up() {
        let page = |text: &str, per_unit, unit| Page { text: text.into(), per_unit, unit, ..Default::default() };
        assert_eq!(layout(&page("", Some(300.0), 2), 5), Layout { n: [1, 1, 5], step: [1, 1, 1], ..Default::default() });
        assert_eq!(layout(&page("ImageJ=1.53t\nimages=6\nchannels=2\nslices=3\n", Some(1.0), 1), 6).pixel_um, None);
        let l = layout(&page("ImageJ=1.53t\nimages=12\nchannels=2\nslices=3\nframes=2\nunit=micron\nspacing=0.5\nfinterval=2.5\n", Some(4.0), 1), 12);
        assert_eq!((l.n, l.step, l.pixel_um, l.z_um, l.dt), ([2, 3, 2], [1, 2, 6], Some(0.25), Some(0.5), Some(2.5)));
        let l = layout(&page(r#"<OME><Image><Pixels DimensionOrder="XYZCT" SizeC="2" SizeZ="3" SizeT="1" PhysicalSizeX="100" PhysicalSizeXUnit="nm"><Channel Name="DAPI"/><Channel Name="Eu"/></Pixels></Image></OME>"#, None, 2), 6);
        assert_eq!((l.step[0], l.step[1], l.pixel_um, l.names.len()), (3, 1, Some(0.1), 2));
    }
}
