//! Leica .lif files: the XML header, the series it lists, and planes read straight from the memory-mapped file.
use crate::cover;
use crate::keep::Originals;
use memmap2::Mmap;
use roxmltree::{Document, Node};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const X: i32 = 1;
pub const Y: i32 = 2;
pub const Z: i32 = 3;
pub const T: i32 = 4;
pub const LAMBDA_EM: i32 = 5;
pub const LAMBDA_EX: i32 = 9;
pub const MOSAIC: i32 = 10;

#[derive(Clone, Debug)]
pub struct Dim {
    pub id: i32,
    pub n: usize,
    pub origin: f64,
    pub length: f64,
    pub unit: String,
    pub inc: usize,
}

impl Dim {
    pub fn is_lambda(&self) -> bool {
        self.id == LAMBDA_EM || self.id == LAMBDA_EX
    }

    /// Physical coordinates: nm for wavelengths, µm for space, seconds for time.
    pub fn values(&self) -> Vec<f64> {
        let step = if self.n > 1 { self.length / (self.n - 1) as f64 } else { 0.0 };
        let k = match (self.unit.as_str(), self.is_lambda()) {
            ("m", true) => 1e9,
            ("m", false) => 1e6,
            _ => 1.0,
        };
        (0..self.n).map(|i| (self.origin + step * i as f64) * k).collect()
    }

    /// Distance between two neighbouring samples in µm (space only).
    pub fn step_um(&self) -> Option<f64> {
        (self.unit == "m" && self.n > 1 && self.length != 0.0).then(|| (self.length / (self.n - 1) as f64).abs() * 1e6)
    }
}

#[derive(Clone, Debug)]
pub struct Channel {
    pub float: bool,
    pub resolution: u32,
    pub inc: usize,
    pub lut: String,
    /// Detector name and detection window, when the file records one detector per channel.
    pub detector: Option<String>,
    pub window: Option<(f64, f64)>,
    /// The highest value, where the type of the numbers does not say it.
    pub full: Option<f64>,
}

/// How a series is browsed: the dimension its planes are laid out along.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Lambda,
    Stack,
    Time,
    Image,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pixel {
    U8,
    U16,
    F32,
}

impl Pixel {
    pub fn bytes(self) -> usize {
        match self {
            Pixel::U8 => 1,
            Pixel::U16 => 2,
            Pixel::F32 => 4,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Series {
    pub name: String,
    pub path: String,
    pub dims: Vec<Dim>,
    pub channels: Vec<Channel>,
    pub offset: usize,
    pub size: usize,
    pub ex: Option<String>,
    pub em: Option<String>,
    /// Width of the detection band in nm of an emission lambda scan: the image at w holds the light from w to w + this.
    pub band: Option<f64>,
    pub stamps: Option<Vec<f64>>,
    pub details: Vec<(String, String)>,
    /// Stitched layout of a tile scan: top-left pixel of every tile, then the whole (height, width).
    pub mosaic: Option<(Vec<(usize, usize)>, (usize, usize))>,
    /// Where every plane starts, channel by channel, then z, then t, if they are not evenly spaced.
    pub starts: Option<Vec<usize>>,
    /// The blocks the planes of a .czi file are made of.
    pub blocks: Option<Arc<crate::czi::Blocks>>,
    /// Why less is shown than was recorded, in a few words.
    pub less: Option<String>,
}

impl Series {
    pub fn dim(&self, id: i32) -> Option<&Dim> {
        self.dims.iter().find(|d| d.id == id)
    }

    pub fn kind(&self) -> Kind {
        let many = |id| self.dim(id).is_some_and(|d| d.n > 1);
        if self.dims.iter().any(|d| d.is_lambda()) {
            Kind::Lambda
        } else if many(Z) {
            Kind::Stack
        } else if many(T) {
            Kind::Time
        } else {
            Kind::Image
        }
    }

    /// The dimension the planes run along (None for a single image).
    pub fn axis(&self) -> Option<&Dim> {
        match self.kind() {
            Kind::Lambda => self.dim(LAMBDA_EM).or_else(|| self.dim(LAMBDA_EX)),
            Kind::Stack => self.dim(Z),
            Kind::Time => self.dim(T),
            Kind::Image => None,
        }
    }

    pub fn axis_values(&self) -> Vec<f64> {
        match self.axis() {
            Some(d) if d.id == T && self.stamps.is_some() => self.stamps.clone().unwrap(),
            Some(d) => d.values(),
            None => vec![0.0],
        }
    }

    pub fn planes(&self) -> usize {
        self.axis().map_or(1, |d| d.n)
    }

    /// The unit of the axis; empty when the file gives no step and the planes are only numbered.
    pub fn unit(&self) -> &'static str {
        match self.axis() {
            Some(d) if d.is_lambda() => "nm",
            Some(d) if d.id == Z && d.unit == "m" => "µm",
            Some(d) if d.id == T && (d.unit == "s" || self.stamps.is_some()) => "s",
            _ => "",
        }
    }

    /// Time points of a series whose planes run along another axis.
    pub fn times(&self) -> usize {
        if self.kind() == Kind::Time { 1 } else { self.dim(T).map_or(1, |d| d.n) }
    }

    /// Seconds since the first time point, if the file says.
    pub fn time_of(&self, t: usize) -> Option<f64> {
        let d = self.dim(T)?;
        let v = self.stamps.clone().or_else(|| (d.unit == "s" && d.length > 0.0).then(|| d.values()))?;
        Some(v.get(t)? - v[0])
    }

    pub fn tile_size(&self) -> (usize, usize) {
        (self.dim(X).map_or(1, |d| d.n), self.dim(Y).map_or(1, |d| d.n))
    }

    pub fn size_px(&self) -> (usize, usize) {
        self.mosaic.as_ref().map_or_else(|| self.tile_size(), |(_, (h, w))| (*w, *h))
    }

    pub fn pixel_um(&self) -> Option<f64> {
        self.dim(X)?.step_um()
    }

    pub fn pixel(&self, ch: usize) -> Pixel {
        let c = &self.channels[ch];
        if c.float {
            Pixel::F32
        } else if c.resolution <= 8 {
            Pixel::U8
        } else {
            Pixel::U16
        }
    }

    /// Highest value the detector can record.
    pub fn full_scale(&self, ch: usize) -> f64 {
        let c = &self.channels[ch];
        if let Some(v) = c.full {
            v
        } else if c.float {
            1.0
        } else { 
            ((1u64 << c.resolution.clamp(1, 16)) - 1) as f64
        }
    }

    /// One image: channel, position along the axis, time point. Borrowed from the file when the pixels lie in order there.
    pub fn plane<'a>(&self, map: &'a [u8], ch: usize, k: usize, t: usize) -> Cow<'a, [u8]> {
        if let Some(b) = &self.blocks {
            let (z, t) = self.depth_and_time(k, t);
            return b.plane(map, ch, k, z, t);
        }
        let Some((places, (h, w))) = &self.mosaic else { return self.tile(map, ch, k, t, 0) };
        let bpp = self.pixel(ch).bytes();
        let (tw, th) = self.tile_size();
        let mut out = vec![0u8; w * h * bpp];
        for (m, &(r, c)) in places.iter().enumerate() {
            let tile = self.tile(map, ch, k, t, m);
            for y in 0..th {
                let to = ((r + y) * w + c) * bpp;
                out[to..to + tw * bpp].copy_from_slice(&tile[y * tw * bpp..(y + 1) * tw * bpp]);
            }
        }
        Cow::Owned(out)
    }

    /// One image, and which of its pixels were never recorded or are damaged (`cover`), unless all of them are there.
    pub fn plane_and_marks<'a>(&self, map: &'a [u8], ch: usize, k: usize, t: usize) -> (Cow<'a, [u8]>, Option<Vec<u8>>) {
        if let Some(b) = &self.blocks {
            let (z, t) = self.depth_and_time(k, t);
            return b.plane_and_marks(map, ch, k, z, t);
        }
        let marks = self.mosaic.as_ref().and_then(|(places, (h, w))| {
            let (tw, th) = self.tile_size();
            let parts: Vec<cover::Rect> = places.iter().map(|(r, c)| [*c, *r, tw, th]).collect();
            (!cover::full(&parts, (*w, *h))).then(|| {
                let mut m = vec![cover::GAP; w * h];
                parts.iter().for_each(|p| cover::paint(&mut m, (*w, *h), *p, cover::RECORDED));
                m
            })
        });
        (self.plane(map, ch, k, t), marks)
    }

    /// What could not be read of this series so far.
    pub fn damage(&self) -> Option<String> {
        self.blocks.as_ref()?.trouble.lock().unwrap().clone()
    }

    /// Whether the file holds this pixel (always said to be so for the mosaics of .lif files).
    pub fn recorded(&self, map: &[u8], ch: usize, k: usize, t: usize, at: (usize, usize)) -> bool {
        let (z, t) = self.depth_and_time(k, t);
        self.blocks.as_ref().is_none_or(|b| b.pixel(map, ch, k, z, t, at).1)
    }

    fn depth_and_time(&self, k: usize, t: usize) -> (usize, usize) {
        let at = |id, i: usize| i.min(self.dim(id).map_or(1, |d| d.n) - 1);
        match self.kind() {
            Kind::Stack => (at(Z, k), at(T, t)),
            Kind::Time => (0, at(T, k)),
            _ => (0, at(T, t)),
        }
    }

    /// The bytes of one pixel, without putting the plane together. None for the mosaics of .lif files.
    pub fn one<'a>(&self, map: &'a [u8], ch: usize, k: usize, t: usize, (x, y): (usize, usize)) -> Option<Cow<'a, [u8]>> {
        if let Some(b) = &self.blocks {
            let (z, t) = self.depth_and_time(k, t);
            return Some(Cow::Owned(b.pixel(map, ch, k, z, t, (x, y)).0));
        }
        if self.mosaic.is_some() {
            return None;
        }
        let (at, bpp) = (y * self.tile_size().0 + x, self.pixel(ch).bytes());
        Some(match self.tile(map, ch, k, t, 0) {
            Cow::Borrowed(p) => Cow::Borrowed(&p[at * bpp..(at + 1) * bpp]),
            Cow::Owned(p) => Cow::Owned(p[at * bpp..(at + 1) * bpp].to_vec()),
        })
    }

    fn tile<'a>(&self, map: &'a [u8], ch: usize, k: usize, t: usize, m: usize) -> Cow<'a, [u8]> {
        let axis = self.axis().map(|d| d.id);
        let mut start = self.offset + self.channels[ch].inc;
        let (mut iz, mut it) = (0, 0);
        for d in &self.dims {
            let i = if Some(d.id) == axis {
                k
            } else if d.id == T {
                t
            } else if d.id == MOSAIC {
                m
            } else {
                0
            };
            start += i.min(d.n - 1) * d.inc;
            match d.id {
                Z => iz = i.min(d.n - 1),
                T => it = i.min(d.n - 1),
                _ => {}
            }
        }
        if let Some(v) = &self.starts {
            start = v[(it * self.dim(Z).map_or(1, |d| d.n) + iz) * self.channels.len() + ch];
        }
        let bpp = self.pixel(ch).bytes();
        let (w, h) = self.tile_size();
        // a step of 0 stands for pixels right after each other
        let step = |id, close| self.dim(id).map(|d| d.inc).filter(|i| *i > 0).unwrap_or(close);
        let (sx, sy) = (step(X, bpp), step(Y, w * bpp));
        if sx == bpp && (sy == w * bpp || h == 1) {
            return Cow::Borrowed(&map[start..start + w * h * bpp]);
        }
        let mut out = vec![0u8; w * h * bpp];
        for y in 0..h {
            let row = &mut out[y * w * bpp..(y + 1) * w * bpp];
            if sx == bpp {
                row.copy_from_slice(&map[start + y * sy..start + y * sy + w * bpp]);
            } else {
                for x in 0..w {
                    let at = start + y * sy + x * sx;
                    row[x * bpp..(x + 1) * bpp].copy_from_slice(&map[at..at + bpp]);
                }
            }
        }
        Cow::Owned(out)
    }

    /// Every byte the dimensions can reach lies inside the memory block (a damaged header must not read past it).
    pub(crate) fn in_bounds(&self, file_len: usize) -> bool {
        if let Some(v) = &self.starts {
            let (w, h) = self.tile_size();
            let step = |id| self.dim(id).map_or(0, |d| d.inc);
            let each = self.channels.len() * [Z, T].iter().map(|i| self.dim(*i).map_or(1, |d| d.n)).product::<usize>();
            return v.len() == each && v.iter().enumerate().all(|(i, at)| at + (w - 1) * step(X) + (h - 1) * step(Y) + self.pixel(i % self.channels.len()).bytes() <= file_len);
        }
        let reach = |c: usize| self.dims.iter().try_fold(self.channels[c].inc, |s, d| s.checked_add((d.n - 1).checked_mul(d.inc)?));
        self.offset.checked_add(self.size).is_some_and(|end| end <= file_len)
            && self.dims.iter().all(|d| d.n > 0)
            && (0..self.channels.len()).all(|c| reach(c).is_some_and(|r| r + self.pixel(c).bytes() <= self.size))
    }
}

/// The bytes the planes are read from: the file itself, or images unpacked into memory.
pub enum Bytes {
    Map(Mmap),
    Own(Vec<u8>),
}

impl std::ops::Deref for Bytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Bytes::Map(m) => m,
            Bytes::Own(v) => v,
        }
    }
}

/// An opened file with its series.
pub struct Lif {
    pub path: PathBuf,
    pub series: Vec<Arc<Series>>,
    pub map: Bytes,
    /// A PNG, JPEG, TIFF or .czi file rather than a .lif.
    pub picture: bool,
    /// What the file should hold but does not, to be said when it opens.
    pub warnings: Vec<String>,
    /// Keeps exports from being saved over it.
    pub originals: Originals,
}

struct Reader<'a>(&'a [u8], usize);

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self.1.checked_add(n).filter(|e| *e <= self.0.len()).ok_or("The file ends too early; it may be cut off")?;
        let s = &self.0[self.1..end];
        self.1 = end;
        Ok(s)
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> Result<i64, String> {
        Ok(i64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn text(&mut self) -> Result<String, String> {
        let n = usize::try_from(self.i32()?).map_err(|_| "Damaged .lif header")?;
        let raw = self.take(n.checked_mul(2).ok_or("Damaged .lif header")?)?;
        Ok(String::from_utf16_lossy(&raw.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Vec<_>>()))
    }
}

impl Lif {
    pub fn open(path: &Path) -> Result<Lif, String> {
        let file = File::open(path).map_err(|e| format!("Cannot open the file: {e}"))?;
        // SAFETY: the file is only read; Leica files are written once and not changed while they are being viewed.
        let map = unsafe { Mmap::map(&file) }.map_err(|e| format!("Cannot read the file: {e}"))?;
        let mut r = Reader(&map, 0);
        if r.i32()? != 0x70 {
            return Err("This is not a Leica .lif file".into());
        }
        r.i32()?;
        if r.take(1)? != b"\x2a" {
            return Err("Damaged .lif header".into());
        }
        let xml = r.text()?;
        let xml = xml.trim_start_matches('\u{feff}').trim_end_matches('\0');
        let doc = Document::parse(xml).map_err(|e| format!("Damaged .lif header: {e}"))?;
        let v2 = num::<i32>(doc.root_element(), "Version").unwrap_or(2) >= 2;
        let mut blocks = HashMap::new();
        // the head of a memory block: its name and size
        let head = |r: &mut Reader| -> Result<(String, usize), String> {
            if r.i32()? != 0x70 {
                return Err("trailing bytes".into());
            }
            r.i32()?;
            r.take(1)?;
            let size = if v2 { r.i64()? } else { r.i32()? as i64 };
            r.take(1)?;
            Ok((r.text()?, usize::try_from(size).map_err(|_| "Damaged .lif memory block")?))
        };
        // what cannot be read ends the list: the blocks before it are still good
        while let Ok((id, size)) = head(&mut r) {
            blocks.insert(id, (r.1, size));
            match r.1.checked_add(size) {
                Some(next) if next <= map.len() => r.1 = next,
                _ => break, // a copy that was cut off: series before this one still open
            }
        }
        let (mut series, mut lost) = (vec![], vec![]);
        for el in doc.descendants().filter(|n| n.has_tag_name("Element") && lists_images(*n)) {
            match parse_series(el, &blocks).filter(|s| s.in_bounds(map.len())) {
                Some(s) => series.push(Arc::new(s)),
                None => lost.push(el.attribute("Name").unwrap_or("without a name").to_string()),
            }
        }
        let warnings = if lost.is_empty() { vec![] } else { vec![missing(&lost, series.len())] };
        Ok(Lif { path: path.into(), series, map: Bytes::Map(map), picture: false, warnings, originals: Originals::new(&[path]) })
    }

    pub fn file_name(&self) -> String {
        self.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into())
    }
}

fn num<N: std::str::FromStr>(n: Node, key: &str) -> Option<N> {
    n.attribute(key)?.trim().parse().ok()
}

fn child<'a, 'i>(n: Node<'a, 'i>, tag: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(tag))
}

/// Whether the header says that images were recorded for this element.
fn lists_images(el: Node) -> bool {
    child(el, "Data").and_then(|d| child(d, "Image")).is_some() && child(el, "Memory").and_then(|m| num::<u64>(m, "Size")).is_some_and(|n| n > 0)
}

fn missing(lost: &[String], there: usize) -> String {
    let more = lost.len().saturating_sub(5);
    let names = lost[..lost.len() - more].join(", ") + &if more > 0 { format!(" and {more} more") } else { String::new() };
    format!("{} of the {} series the file lists cannot be read, because it is cut off or damaged: {names}", lost.len(), lost.len() + there)
}

fn parse_series(el: Node, blocks: &HashMap<String, (usize, usize)>) -> Option<Series> {
    let data = child(el, "Data")?;
    let img = child(data, "Image")?;
    let mem = child(el, "Memory")?;
    if num::<u64>(mem, "Size").unwrap_or(0) == 0 {
        return None;
    }
    let &(offset, size) = blocks.get(mem.attribute("MemoryBlockID")?)?;
    let find = |tag: &'static str| img.descendants().filter(move |n| n.has_tag_name(tag));
    let dims: Vec<Dim> = find("DimensionDescription")
        .map(|d| {
            Some(Dim {
                id: num(d, "DimID")?,
                n: num(d, "NumberOfElements")?,
                origin: num(d, "Origin").unwrap_or(0.0),
                length: num(d, "Length").unwrap_or(0.0),
                unit: d.attribute("Unit").unwrap_or("").into(),
                inc: num(d, "BytesInc")?,
            })
        })
        .collect::<Option<_>>()?;
    let mut channels: Vec<Channel> = find("ChannelDescription")
        .map(|c| {
            Some(Channel {
                float: num::<i32>(c, "DataType") == Some(1),
                resolution: num(c, "Resolution")?,
                inc: num(c, "BytesInc")?,
                lut: c.attribute("LUTName").unwrap_or("").into(),
                detector: None,
                window: None,
                full: None,
            })
        })
        .collect::<Option<_>>()?;
    if channels.is_empty() || !dims.iter().any(|d| d.id == X) {
        return None;
    }
    let detectors = detectors(el);
    let active: Vec<_> = detectors.iter().filter(|d| d.active).collect();
    if active.len() == channels.len() {
        for (c, d) in channels.iter_mut().zip(&active) {
            c.detector = Some(d.name.clone());
            c.window = d.window;
        }
    }
    if el.attribute("Name").is_some_and(|n| n.contains("_DyeSep")) {
        // LAS X still lists the detectors, but the channels now hold separated dyes, which it does not name
        for (i, c) in channels.iter_mut().enumerate().filter(|(_, c)| !c.detector.as_ref().is_some_and(|d| d.contains("Trans"))) {
            c.detector = Some(format!("Dye {}", i + 1));
            c.window = None;
        }
    }
    let mut names: Vec<&str> = el.ancestors().filter(|n| n.has_tag_name("Element")).filter_map(|n| n.attribute("Name")).collect();
    if names.len() > 1 {
        names.pop(); // the project root
    }
    names.reverse();
    let mosaic = mosaic_layout(img, &dims);
    let frames = dims.iter().find(|d| d.id == T).map_or(1, |d| d.n);
    let mut s = Series {
        name: el.attribute("Name").unwrap_or("").into(),
        path: names.join("/"),
        dims,
        channels,
        offset,
        size,
        ex: excitation(data),
        em: emission(data),
        band: data.descendants().find(|n| n.has_tag_name("LambdaEmission") && n.attribute("ValidLambdaDetectionDefinition") == Some("1")).and_then(|n| num(n, "LambdaDetectionBandWidth")).filter(|w| *w > 0.0),
        stamps: stamps(img).and_then(|v| per_frame(v, frames)),
        details: vec![],
        mosaic,
        starts: None,
        blocks: None,
        less: None,
    };
    if let Some(m) = s.dim(MOSAIC).filter(|m| m.n > 1 && s.mosaic.is_none()) {
        s.less = Some(format!("only the first of {} tiles", m.n));
    }
    s.details = details(el, &s, &active);
    if let Some(l) = &s.less {
        s.details.push(("Shown".into(), format!("{l}, because the tiles could not be put together or make more than 400 megapixels")));
    }
    Some(s)
}

fn nm(v: &str) -> String {
    v.trim().parse::<f64>().map_or_else(|_| v.into(), |f| format!("{}", (f * 10.0).round() / 10.0))
}

fn attr_nm(n: Node, key: &str) -> Option<String> {
    n.attribute(key).map(nm)
}

fn excitation(data: Node) -> Option<String> {
    for n in data.descendants().filter(|n| n.has_tag_name("LambdaExcitation")) {
        if n.attribute("ValidLambdaExcitationDefinition") == Some("1") {
            return Some(format!("{}–{}", attr_nm(n, "LambdaExcitationBegin")?, attr_nm(n, "LambdaExcitationEnd")?));
        }
    }
    let lines: Vec<f64> = lasers(data).into_iter().map(|l| l.0).collect();
    (!lines.is_empty()).then(|| lines.iter().map(|l| format!("{l}")).collect::<Vec<_>>().join("/"))
}

/// Laser lines in use with their intensity in percent, by wavelength.
fn lasers(n: Node) -> Vec<(f64, f64)> {
    let mut out: BTreeMap<u64, (f64, f64)> = BTreeMap::new();
    for l in n.descendants().filter(|n| n.has_tag_name("LaserLineSetting")) {
        if let (Some(line), Some(p)) = (num::<f64>(l, "LaserLine"), num::<f64>(l, "IntensityDev"))
            && p > 0.0 && line > 0.0 {
                out.insert((line * 100.0) as u64, (line, p));
            }
    }
    out.into_values().collect()
}

fn emission(data: Node) -> Option<String> {
    for n in data.descendants().filter(|n| n.has_tag_name("LambdaEmission")) {
        if n.attribute("ValidLambdaDetectionDefinition") == Some("1") {
            return Some(format!("{}–{}", attr_nm(n, "LambdaDetectionBegin")?, attr_nm(n, "LambdaDetectionEnd")?));
        }
    }
    let on: Vec<_> = data.descendants().filter(|n| n.has_tag_name("Detector") && n.attribute("IsActive") == Some("1")).filter_map(|n| n.attribute("Channel")).collect();
    let band = data.descendants().find(|n| n.has_tag_name("MultiBand") && n.attribute("Channel").is_some_and(|c| on.contains(&c)))?;
    Some(format!("{}–{}", attr_nm(band, "LeftWorld")?, attr_nm(band, "RightWorld")?))
}

struct Detector {
    name: String,
    gain: Option<f64>,
    active: bool,
    window: Option<(f64, f64)>,
}

fn detectors(el: Node) -> Vec<Detector> {
    // child series carry their own records, so only this element's Data and Attachments are searched
    let scopes: Vec<Node> = el.children().filter(|c| c.has_tag_name("Data") || c.has_tag_name("Attachment")).collect();
    let all = || scopes.iter().flat_map(|s| s.descendants());
    let mut bands: HashMap<&str, (f64, f64)> = HashMap::new();
    for b in all().filter(|n| n.has_tag_name("MultiBand")) {
        if let (Some(c), Some(l), Some(r)) = (b.attribute("Channel"), num(b, "LeftWorld"), num(b, "RightWorld")) {
            bands.entry(c).or_insert((l, r));
        }
    }
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for d in all().filter(|n| n.has_tag_name("Detector")) {
        let key = (d.attribute("Name"), d.attribute("Channel"));
        if seen.contains(&key) {
            continue; // the record is repeated for every sequence
        }
        seen.push(key);
        out.push(Detector {
            name: key.0.or(d.attribute("Type")).unwrap_or("Detector").into(),
            gain: num(d, "Gain"),
            active: d.attribute("IsActive").unwrap_or("1") == "1",
            window: key.1.and_then(|c| bands.get(c).copied()),
        });
    }
    out
}

/// Seconds since the first frame, from the list of hexadecimal FILETIMEs.
fn stamps(img: Node) -> Option<Vec<f64>> {
    let text = child(img, "TimeStampList")?.text()?;
    let v: Vec<u64> = text.split_whitespace().map(|t| u64::from_str_radix(t, 16).ok()).collect::<Option<_>>()?;
    (v.len() > 1).then(|| v.iter().map(|x| (*x as i128 - v[0] as i128) as f64 / 1e7).collect())
}

/// One time per frame. Leica writes a stamp for every channel (and plane) of a frame, frame by frame or channel by channel.
pub fn per_frame(v: Vec<f64>, frames: usize) -> Option<Vec<f64>> {
    if frames < 2 || !v.len().is_multiple_of(frames) {
        return None;
    }
    let rising = |v: &[f64]| v.windows(2).all(|w| w[0] <= w[1]);
    let every: Vec<f64> = if rising(&v) { v.iter().copied().step_by(v.len() / frames).collect() } else { v[..frames].to_vec() };
    (rising(&every) && every[frames - 1] > every[0]).then_some(every)
}

fn mosaic_layout(img: Node, dims: &[Dim]) -> Option<(Vec<(usize, usize)>, (usize, usize))> {
    let m = dims.iter().find(|d| d.id == MOSAIC)?;
    let info = img.children().find(|n| n.has_tag_name("Attachment") && n.attribute("Name") == Some("TileScanInfo"))?;
    let mut pos: Vec<(f64, f64)> = info.descendants().filter(|n| n.has_tag_name("Tile")).filter_map(|t| Some((num(t, "PosX")?, num(t, "PosY")?))).collect();
    if pos.len() < 2 || pos.len() != m.n {
        return None;
    }
    let (dx, dy) = (dims.iter().find(|d| d.id == X)?, dims.iter().find(|d| d.id == Y)?);
    let step = |d: &Dim| d.length / (d.n.max(2) - 1) as f64 * if d.unit == "m" { 1.0 } else { 1e-6 };
    let (sx, sy) = (step(dx), step(dy));
    if sx <= 0.0 || sy <= 0.0 {
        return None;
    }
    let flag = |k| info.attribute(k) == Some("1");
    if flag("SwapXY") {
        pos.iter_mut().for_each(|p| *p = (p.1, p.0));
    }
    let place = |v: Vec<f64>, flip: bool, s: f64| -> Vec<usize> {
        let (lo, hi) = v.iter().fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
        v.iter().map(|x| ((if flip { hi - x } else { x - lo }) / s).round_ties_even() as usize).collect()
    };
    let cols = place(pos.iter().map(|p| p.0).collect(), flag("FlipX"), sx);
    let rows = place(pos.iter().map(|p| p.1).collect(), flag("FlipY"), sy);
    let (h, w) = (rows.iter().max()? + dy.n, cols.iter().max()? + dx.n);
    if h as f64 * w as f64 > 400e6 {
        return None; // not a sensible mosaic: show the first tile as it is
    }
    Some((rows.into_iter().zip(cols).collect(), (h, w)))
}

fn details(el: Node, s: &Series, active: &[&Detector]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    let mut add = |k: &str, v: String| out.push((k.into(), v));
    let (w, h) = s.size_px();
    add("Size", format!("{w} × {h} px"));
    if let Some(px) = s.pixel_um() {
        add("Field of view", format!("{:.1} × {:.1} µm", px * w as f64, px * h as f64));
        add("Pixel size", format!("{px:.3} µm"));
    }
    for d in &s.dims {
        let v = d.values();
        if d.n < 2 {
            continue;
        }
        let (a, b) = (v[0], v[d.n - 1]);
        match d.id {
            LAMBDA_EM => add("Emission", format!("{} bands, {a:.0}–{b:.0} nm", d.n)),
            LAMBDA_EX => add("Excitation", format!("{} steps, {a:.0}–{b:.0} nm", d.n)),
            Z => add("Depth", format!("{} planes, {:.2} µm apart", d.n, (v[1] - v[0]).abs())),
            T => add("Time", format!("{} frames", d.n)),
            MOSAIC => add("Mosaic", format!("{} tiles", d.n)),
            _ => {}
        }
    }
    let scopes: Vec<Node> = el.children().filter(|c| c.has_tag_name("Data") || c.has_tag_name("Attachment")).collect();
    let mut settings: HashMap<String, &str> = HashMap::new();
    for n in scopes.iter().flat_map(|s| s.descendants()) {
        match n.tag_name().name() {
            "ATLConfocalSettingDefinition" | "ATLSettingDefinition" => {
                for a in n.attributes() {
                    settings.entry(a.name().to_lowercase()).or_insert(a.value());
                }
            }
            _ => {}
        }
    }
    let get = |k: &str| settings.get(k).copied().filter(|v| !v.is_empty());
    let short = |v: &str| v.parse::<f64>().map_or_else(|_| v.to_string(), |f| format!("{}", (f * 1000.0).round() / 1000.0));
    if let Some(o) = get("objectivename") {
        add("Objective", o.split_whitespace().collect::<Vec<_>>().join(" "));
    }
    for (label, key, unit) in [("Pinhole", "pinholeairy", " AU"), ("Zoom", "zoom", ""), ("Scan speed", "scanspeed", " Hz"), ("Line average", "lineaverage", ""), ("Frame average", "frameaverage", "")] {
        if let Some(v) = get(key) {
            add(label, format!("{}{unit}", short(v)));
        }
    }
    for (line, p) in scopes.iter().flat_map(|n| lasers(*n)).collect::<Vec<_>>().iter().take(8) {
        add("Laser", format!("{line} nm at {} %", (p * 100.0).round() / 100.0));
    }
    for d in active {
        let mut t = d.window.map_or(String::new(), |(a, b)| format!("{}–{} nm", (a * 10.0).round() / 10.0, (b * 10.0).round() / 10.0));
        if let Some(g) = d.gain {
            t += &format!("{}gain {}", if t.is_empty() { "" } else { ", " }, (g * 10.0).round() / 10.0);
        }
        add(&d.name, t);
    }
    out
}

/// Files of a folder and its subfolders in natural order; hidden folders and the viewer's own exports are skipped.
pub fn find_files(folder: &Path, keep: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut todo = vec![folder.to_path_buf()];
    while let Some(dir) = todo.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_lowercase();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if !name.starts_with('.') && name != "export" {
                    todo.push(p);
                }
            } else if keep(&p) && !name.starts_with('.') && out.len() < 2000 {
                out.push(p);
            }
        }
    }
    out.sort_by_cached_key(|p| natural_key(&p.to_string_lossy()));
    out
}

/// Sort key that puts "Series2" before "Series10" and ignores case.
pub fn natural_key(text: &str) -> Vec<(u64, String)> {
    let mut out: Vec<(u64, String)> = vec![];
    let mut digits = String::new();
    let mut word = String::new();
    let mut flush = |d: &mut String, w: &mut String| {
        if !d.is_empty() || !w.is_empty() {
            out.push((d.parse().unwrap_or(if d.is_empty() { 0 } else { u64::MAX }), std::mem::take(w)));
            d.clear();
        }
    };
    for c in text.chars() {
        if c.is_ascii_digit() {
            if !word.is_empty() {
                flush(&mut digits, &mut word);
            }
            digits.push(c);
        } else {
            word.extend(c.to_lowercase());
        }
    }
    flush(&mut digits, &mut word);
    out
}
